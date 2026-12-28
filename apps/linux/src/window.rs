use crate::{
    session::{Event, Selection, Session},
    terminal::TerminalPane,
};
use adw::prelude::*;
use futures_util::StreamExt;
use gtk::{Orientation, gio, glib};
use jam_core::{Node, Request, State, Tab, Workspace};
use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, VecDeque},
    path::PathBuf,
    rc::Rc,
};

#[derive(Clone)]
pub(super) struct LayoutDrag {
    endpoint: String,
    generation: u64,
    revision: Option<u64>,
    previous: Selection,
}

enum TerminalCreation<'a> {
    NewTab,
    EmptyTab,
    Split(&'a str, bool),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum RestartAttempt {
    Pending(u64),
    Finished,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum InactivePane {
    Restarting,
    Stopped,
}

struct SplitPreview {
    tab: String,
    pane: String,
    path: Vec<bool>,
    original: Node,
    split: gtk::Paned,
}
pub(super) struct Desktop {
    pub(super) daemon: PathBuf,
    launch_directory: Option<PathBuf>,
    theme_css: gtk::CssProvider,
    pub(super) tints: crate::tint::Tints,
    preview: RefCell<Option<(crate::theme::Theme, String)>>,
    cards: RefCell<HashMap<String, crate::pane_card::PaneCard>>,
    rendered: RefCell<Option<(String, Node)>>,
    inactive: RefCell<HashMap<String, InactivePane>>,
    restarts: RefCell<HashMap<String, RestartAttempt>>,
    restart_sequence: Cell<u64>,
    pub(super) removing: RefCell<HashMap<String, gtk::Spinner>>,
    pub(super) pending_coordinators: RefCell<std::collections::HashSet<String>>,
    starting: Cell<bool>,
    split_preview: RefCell<Option<SplitPreview>>,
    closing_split: glib::WeakRef<gtk::Paned>,
    hidden_panes: RefCell<VecDeque<(String, TerminalPane)>>,
    trim_scheduled: Cell<bool>,
    drawer_generation: Rc<Cell<u64>>,
    strip_workspace: RefCell<String>,
    pending_tab: RefCell<Option<gtk::Button>>,
    tab_buttons: RefCell<Vec<(String, String, gtk::Button)>>,
    find: Rc<crate::find::FindBar>,
    pub(super) updates: Rc<crate::updates::Updates>,
    pub(super) usage: Rc<crate::usage::Usage>,
    pub(super) palette: crate::palette::Palette,
    pub(super) sidebar: crate::sidebar::Sidebar,
    pub(super) view: adw::ToolbarView,
    pub(super) pages: gtk::Stack,
    pub(super) creations: crate::creation::Creations,
    tabs: gtk::Stack,
    strip: RefCell<crate::tabs::Strip>,
    pub(super) notifications: crate::notifications::Notifications,
    config_error: adw::Banner,
    pub(super) session: Session,
    pub(super) layout: RefCell<State>,
    generations: RefCell<HashMap<String, u64>>,
    states: RefCell<std::collections::BTreeMap<String, State>>,
    pub(super) workspace: RefCell<String>,
    empty_machine: RefCell<Option<String>>,
    drawers: RefCell<HashMap<String, Rc<crate::preview::Drawer>>>,
    tab: RefCell<String>,
    focus: RefCell<HashMap<String, String>>,
    panes: RefCell<HashMap<String, TerminalPane>>,
}

fn discard_inactive_strips(stack: &gtk::Stack) {
    let current = stack.visible_child();
    let mut child = stack.first_child();
    while let Some(widget) = child {
        child = widget.next_sibling();
        if Some(&widget) != current.as_ref() {
            stack.remove(&widget);
        }
    }
}

fn drawer_divider(width: i32) -> i32 {
    width
        - ((f64::from(width) * 0.36).round() as i32)
            .clamp(150, 560)
            .min((width - 150).max(0))
}

fn animate_drawer(split: &gtk::Paned, opening: bool, generation: &Rc<Cell<u64>>) {
    let generation = Rc::clone(generation);
    let token = generation.get().wrapping_add(1);
    generation.set(token);
    let Some(child) = split.end_child() else {
        return;
    };
    let width = split.width();
    let from = if opening { width } else { split.position() };
    let to = if opening {
        drawer_divider(width)
    } else {
        width
    };
    let value = child.clone();
    crate::motion::animate(
        split,
        200,
        glib::clone!(
            #[weak]
            split,
            move |p| {
                if generation.get() != token || split.end_child().as_ref() != Some(&value) {
                    return;
                }
                split.set_position(from + ((to - from) as f64 * p).round() as i32);
                if p >= 1. && !opening {
                    split.set_end_child(None::<&gtk::Widget>);
                }
            }
        ),
    );
}

pub(super) fn workspace_header(toggle: &gtk::ToggleButton) -> adw::HeaderBar {
    let header = adw::HeaderBar::new();
    header.set_decoration_layout(Some(":minimize,maximize,close"));
    header.set_title_widget(Some(&gtk::Box::new(Orientation::Horizontal, 0)));
    header.pack_start(toggle);
    header
}

pub fn open(app: &adw::Application, directory: Option<PathBuf>, daemon: PathBuf) {
    let window = adw::ApplicationWindow::builder()
        .application(app)
        .title("Jam")
        .width_request(800)
        .height_request(520)
        .default_width(960)
        .default_height(620)
        .build();
    let sidebar = crate::sidebar::Sidebar::new();
    let header = workspace_header(&sidebar.toggle);
    let updates = crate::updates::Updates::new();
    header.pack_end(&updates.view);
    let view = adw::ToolbarView::new();
    window.add_css_class("jam-desktop");
    view.add_top_bar(&header);
    let tabs = gtk::Stack::builder()
        .hhomogeneous(true)
        .vhomogeneous(false)
        .transition_type(gtk::StackTransitionType::Crossfade)
        .transition_duration(120)
        .build();
    let strip = crate::tabs::Strip::new();
    tabs.add_child(&strip.page);
    tabs.connect_transition_running_notify(|stack| {
        if !stack.is_transition_running() {
            discard_inactive_strips(stack);
        }
    });
    let find = crate::find::FindBar::new();

    let config_error = adw::Banner::new("Could not load settings");
    view.add_top_bar(&config_error);
    let sidebar_host = gtk::Overlay::new();
    sidebar_host.set_child(Some(&sidebar.view));
    let divider = gtk::Box::new(Orientation::Vertical, 0);
    divider.set_halign(gtk::Align::End);
    divider.set_width_request(7);
    divider.set_cursor_from_name(Some("col-resize"));
    sidebar_host.add_overlay(&divider);
    let preferred = Rc::new(Cell::new(
        crate::updates::read_preference("workspaceSidebarWidth")
            .trim()
            .parse::<i32>()
            .unwrap_or(236)
            .max(196),
    ));
    let detail = gtk::Overlay::new();
    detail.set_child(Some(&view));
    let detail_size = gtk::DrawingArea::new();
    detail_size.set_can_target(false);
    detail.add_overlay(&detail_size);
    detail.add_overlay(&find.bar);
    view.connect_top_bar_height_notify(glib::clone!(
        #[weak]
        find,
        move |view| find.bar.set_margin_top(view.top_bar_height() + 40)
    ));
    let columns = adw::OverlaySplitView::builder()
        .min_sidebar_width(196.)
        .max_sidebar_width(f64::from(preferred.get()))
        .sidebar_width_unit(adw::LengthUnit::Px)
        .sidebar_width_fraction(1.)
        .sidebar(&sidebar_host)
        .content(&detail)
        .build();
    let size = gtk::DrawingArea::new();
    size.set_can_target(false);
    size.connect_resize(glib::clone!(
        #[weak]
        columns,
        #[strong]
        preferred,
        move |_, width, _| {
            let maximum = preferred.get().min((width - 360).max(196));
            columns.set_max_sidebar_width(f64::from(maximum));
        }
    ));
    let drag = gtk::GestureDrag::new();
    let start = Rc::new(Cell::new(None));
    drag.set_propagation_phase(gtk::PropagationPhase::Capture);
    drag.connect_drag_begin(glib::clone!(
        #[weak]
        divider,
        #[weak]
        columns,
        #[weak]
        sidebar_host,
        #[strong]
        start,
        move |gesture, x, y| {
            let on_handle = divider.compute_bounds(&columns).is_some_and(|bounds| {
                bounds.contains_point(&gtk::graphene::Point::new(x as f32, y as f32))
            });
            start.set(on_handle.then(|| sidebar_host.width()));
            gesture.set_state(if on_handle {
                gtk::EventSequenceState::Claimed
            } else {
                gtk::EventSequenceState::Denied
            });
        }
    ));
    drag.connect_drag_update(glib::clone!(
        #[weak]
        columns,
        #[strong]
        preferred,
        #[strong]
        start,
        move |_, dx, _| {
            if let Some(initial) = start.get() {
                let width =
                    (initial + dx.round() as i32).clamp(196, (columns.width() - 360).max(196));
                preferred.set(width);
                columns.set_max_sidebar_width(f64::from(width));
            }
        }
    ));
    drag.connect_drag_end(move |_, _, _| {
        if start.take().is_none() {
            return;
        }
        if let Err(error) =
            crate::updates::save_preference("workspaceSidebarWidth", &preferred.get().to_string())
        {
            jam_log::warn!("Could not save sidebar width: {error}");
        }
    });
    columns.add_controller(drag);
    sidebar.bind_toggle(&columns);
    header.pack_start(&tabs);
    // Collapse to an overlay on small windows; keep the terminal reachable.
    let breakpoint =
        adw::Breakpoint::new(adw::BreakpointCondition::parse("max-width: 620sp").unwrap());
    breakpoint.add_setter(&columns, "collapsed", Some(&true.to_value()));
    breakpoint.add_setter(&columns, "show-sidebar", Some(&false.to_value()));
    window.add_breakpoint(breakpoint);
    let overlay = gtk::Overlay::new();
    let pages = crate::ui_debug::host(&window, &columns);
    overlay.set_child(Some(&pages));
    overlay.add_overlay(&size);
    let notifications =
        crate::notifications::Notifications::install(Some(&window), &detail, &detail_size);
    window.set_content(Some(&overlay));
    let (session, mut events) = Session::open(directory.clone(), daemon.clone());
    let usage = crate::usage::Usage::new(session.config.borrow().enabled_agents.clone());
    sidebar.footer.prepend(&usage.view);
    let theme_css = gtk::CssProvider::new();
    gtk::style_context_add_provider_for_display(
        &gtk::prelude::WidgetExt::display(&window),
        &theme_css,
        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );
    let desktop = Rc::new(Desktop {
        updates,
        usage,
        palette: Default::default(),
        daemon,
        launch_directory: directory,
        theme_css,
        tints: crate::tint::Tints::new(&gtk::prelude::WidgetExt::display(&window)),
        preview: Default::default(),
        cards: Default::default(),
        find,
        sidebar,
        rendered: Default::default(),
        inactive: Default::default(),
        restarts: Default::default(),
        restart_sequence: Default::default(),
        removing: Default::default(),
        pending_coordinators: Default::default(),
        split_preview: Default::default(),
        closing_split: Default::default(),
        starting: Default::default(),
        hidden_panes: Default::default(),
        trim_scheduled: Default::default(),
        drawer_generation: Default::default(),
        strip_workspace: Default::default(),
        pending_tab: Default::default(),
        tab_buttons: Default::default(),
        view,
        pages,
        tabs,
        strip: RefCell::new(strip),
        notifications,
        config_error,
        session,
        creations: Default::default(),
        layout: Default::default(),
        generations: Default::default(),
        states: Default::default(),
        workspace: Default::default(),
        empty_machine: Default::default(),
        drawers: Default::default(),
        tab: Default::default(),
        focus: Default::default(),
        panes: Default::default(),
    });
    detail_size.connect_resize(glib::clone!(
        #[weak]
        desktop,
        move |_, width, height| {
            if let Some(drawer) = desktop.drawer_for(&desktop.tab.borrow()) {
                drawer.resize_expanded(width, height);
            }
        }
    ));
    desktop.watch_tab_scroll(&desktop.strip.borrow().scroll);
    desktop.updates.connect(
        &desktop,
        desktop.session.config.borrow().automatic_check_updates,
    );
    desktop.sidebar.connect(&desktop);
    let settings = gtk::Button::builder()
        .icon_name("jam-settings-symbolic")
        .css_classes(["flat", "jam-settings-action"])
        .action_name("win.settings")
        .build();
    settings.update_property(&[
        gtk::accessible::Property::Label("Settings"),
        gtk::accessible::Property::Description("settings.open"),
    ]);
    header.pack_end(&settings);
    let focus = gio::SimpleAction::new("focus-pane", Some(glib::VariantTy::STRING));
    focus.connect_activate(glib::clone!(
        #[weak]
        desktop,
        move |_, value| {
            if let Some(id) = value.and_then(|v| v.str()) {
                desktop
                    .focus
                    .borrow_mut()
                    .insert(desktop.tab.borrow().clone(), id.to_owned());
                desktop.pane_status(Some(id));
                // Refresh the focused split immediately, even when the daemon's
                // next layout snapshot has not arrived yet.
                let layout = desktop.layout.borrow();
                if let Some(workspace) = layout
                    .workspaces
                    .iter()
                    .find(|w| w.id == *desktop.workspace.borrow())
                    && let Some(tab) = workspace
                        .tabs
                        .iter()
                        .find(|t| t.id == *desktop.tab.borrow() && t.root.contains(id))
                    && let Some((_, _, button)) = desktop
                        .tab_buttons
                        .borrow()
                        .iter()
                        .find(|(key, _, _)| *key == tab.id)
                {
                    let provider = crate::activity::tab_provider(tab, &layout, Some(id));
                    crate::tabs::set_symbol(button, provider, true);
                    if workspace.linked_checkout {
                        desktop.sidebar.worktree_symbol(&workspace.id, provider);
                    }
                }
            }
        }
    ));
    window.add_action(&focus);
    let preview = gio::SimpleAction::new(
        "preview-file",
        Some(&<(String, String, u64, u64)>::static_variant_type()),
    );
    preview.connect_activate(glib::clone!(
        #[weak]
        desktop,
        move |_, args| {
            let Some((pane, path, line, column)) =
                args.and_then(|v| v.get::<(String, String, u64, u64)>())
            else {
                return;
            };
            let tab = desktop.tab.borrow().clone();
            if let Some(split) = desktop.view.content().and_downcast::<gtk::Paned>() {
                let location = jam_client::links::Location {
                    path,
                    line: (line > 0).then_some(line),
                    column: (column > 0).then_some(column),
                };
                let drawer = crate::preview::Drawer::new(&desktop, tab.clone(), pane, location);
                if let Some(old) = desktop.drawer_for(&tab).filter(|d| d.is_expanded()) {
                    old.dismiss_expanded();
                    drawer.follow_expanded();
                }
                let opening = split.end_child().is_none();
                drawer.attach(&split);
                desktop.drawers.borrow_mut().insert(tab, drawer);
                if opening {
                    animate_drawer(&split, true, &desktop.drawer_generation);
                }
            }
        }
    ));
    window.add_action(&preview);
    let copied = gio::SimpleAction::new("copied", None);
    copied.connect_activate(glib::clone!(
        #[weak]
        desktop,
        move |_, _| {
            desktop.notifications.copied("Copied to clipboard");
        }
    ));
    window.add_action(&copied);
    desktop.apply_appearance();
    let manager = adw::StyleManager::default();
    let observe = manager.connect_dark_notify(glib::clone!(
        #[weak]
        desktop,
        move |_| {
            desktop.apply_theme();
        }
    ));
    let observe = RefCell::new(Some(observe));
    window.connect_destroy(move |_| {
        if let Some(id) = observe.take() {
            manager.disconnect(id);
        }
    });
    let path = jam_core::config::path();
    let monitor = path.parent().and_then(|dir| {
        std::fs::create_dir_all(dir).ok()?;
        gio::File::for_path(dir)
            .monitor_directory(
                gio::FileMonitorFlags::WATCH_MOVES,
                None::<&gio::Cancellable>,
            )
            .ok()
    });
    if let Some(monitor) = &monitor {
        monitor.connect_changed(glib::clone!(
            #[weak]
            desktop,
            move |_, file, target, _| {
                if std::iter::once(file)
                    .chain(target)
                    .filter_map(|f| f.path())
                    .any(|p| p == path)
                {
                    match jam_core::config::load() {
                        Ok(config) => desktop.apply_config(config, crate::settings::saved_theme()),
                        Err(e) => desktop.error(&format!("Could not load settings: {e}")),
                    }
                }
            }
        ));
    }
    let close_find = gio::SimpleAction::new("close-find", None);
    close_find.connect_activate(glib::clone!(
        #[weak]
        desktop,
        move |_, _| {
            desktop.find.close();
            desktop.restore_focus();
        }
    ));
    window.add_action(&close_find);
    let palette = crate::palette::install(&desktop, &window);
    for (name, _) in crate::palette::COMMANDS {
        let action = gio::SimpleAction::new(name, None);
        let weak = Rc::downgrade(&desktop);
        action.connect_activate(move |_, _| {
            if let Some(desktop) = weak.upgrade() {
                desktop.command(name);
            }
        });
        window.add_action(&action);
    }
    window.add_action(&palette);
    crate::rename::install(&window);
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    keys.connect_key_pressed(glib::clone!(
        #[weak]
        window,
        #[weak]
        desktop,
        #[upgrade_or]
        glib::Propagation::Proceed,
        move |_, key, _, state| {
            let focus = gtk::prelude::RootExt::focus(&window);
            if crate::ui_debug::active(&desktop.pages)
                || window.visible_dialog().is_some()
                || focus.is_some_and(|w| {
                    w.is::<gtk::Editable>()
                        || w.is::<TerminalPane>()
                        || w.is::<gtk::Popover>()
                        || w.ancestor(gtk::Popover::static_type()).is_some()
                })
            {
                return glib::Propagation::Proceed;
            }
            let Some(chord) = crate::terminal::shortcut_chord(key, state) else {
                return glib::Propagation::Proceed;
            };
            let action = crate::terminal::bound_action(&desktop.session.config.borrow(), &chord);
            if let Some(action) = action
                && gtk::prelude::WidgetExt::activate_action(&window, &format!("win.{action}"), None)
                    .is_ok()
            {
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        }
    ));
    window.add_controller(keys);
    let updates = glib::spawn_future_local(async move {
        let mut layout_monitor = None;
        while let Some(event) = events.next().await {
            match event {
                Event::Error(error) => desktop.error(&error),
                Event::StartFailed(error) => {
                    if desktop.notifications.showing_warning(&error) {
                        continue;
                    }
                    desktop.notifications.warning(
                        &error,
                        Some(Box::new(glib::clone!(
                            #[weak]
                            desktop,
                            move || {
                                if let Err(e) = desktop.session.retry_start() {
                                    desktop.error(&e.to_string());
                                }
                            }
                        ))),
                    );
                }
                Event::CreateFailed(error) => {
                    desktop.finish_preview(false);
                    desktop.select(Selection::Keep);
                    desktop.error(&error);
                }
                Event::Layout(endpoint, layout, target) => {
                    if layout_monitor.is_none() {
                        layout_monitor = watch_layout(&desktop);
                    }
                    desktop.merge(&endpoint, *layout);
                    if desktop.starting.get() {
                        if matches!(target, Selection::Keep) {
                            continue;
                        }
                        desktop.finish_preview(matches!(target, Selection::Tab(_)));
                    }
                    desktop.select(target);
                }
            }
        }
        drop(monitor);
    });
    window.connect_destroy(move |_| updates.abort());
    crate::placement::restore(&window);
    window.present();
}

fn watch_layout(desktop: &Rc<Desktop>) -> Option<gio::FileMonitor> {
    let dir = jam_core::state_dir();
    let path = dir.join("layout.json");
    let remotes = dir.join("remotes.json");
    let monitor = gio::File::for_path(dir)
        .monitor_directory(
            gio::FileMonitorFlags::WATCH_MOVES,
            None::<&gio::Cancellable>,
        )
        .ok()?;
    // One wake can wait while the current snapshot is fetched and applied.
    // An atomic layout save describes the whole layout, including earlier changes.
    let (wake, changes) = futures_channel::mpsc::channel(0);
    let wake = RefCell::new(wake);
    desktop.sidebar.local.observe_local_layout(desktop, changes);
    monitor.connect_changed(glib::clone!(
        #[weak]
        desktop,
        move |_, file, target, _| {
            let paths: Vec<_> = std::iter::once(file)
                .chain(target)
                .filter_map(|f| f.path())
                .collect();
            if paths.contains(&remotes) {
                desktop.sidebar.load_machines(&desktop);
            }
            if paths.contains(&path) {
                let _ = wake.borrow_mut().try_send(());
            }
        }
    ));
    Some(monitor)
}

impl Desktop {
    pub(super) fn update_machine_availability(&self, endpoint: &str) {
        self.sidebar.update_activity(&self.layout.borrow());
        if !endpoint.is_empty()
            && !self.sidebar.connected(endpoint)
            && jam_client::endpoint::of(&self.workspace.borrow()) == endpoint
            && self.creations.selected().is_empty()
            && let Some(machine) = self.sidebar.machine(endpoint)
        {
            self.rendered.take();
            self.view.set_content(Some(machine.unavailable()));
        }
    }

    pub(super) fn set_machine_connected(&self, endpoint: &str, connected: bool) {
        if endpoint.is_empty() {
            return;
        }
        if !connected {
            self.invalidate_drags(endpoint);
        }
        self.update_machine_availability(endpoint);
        self.creations.set_machine_connected(endpoint, connected);
        for (id, pane) in self.panes.borrow().iter() {
            if jam_client::endpoint::of(id) == endpoint {
                pane.set_sensitive(connected);
            }
        }
    }

    pub(super) fn refresh_state(self: &Rc<Self>, endpoint: &str, state: State, replaced: bool) {
        if replaced {
            self.invalidate_drags(endpoint);
            self.states.borrow_mut().remove(endpoint);
            self.restarts
                .borrow_mut()
                .retain(|id, _| jam_client::endpoint::of(id) != endpoint);
        }
        self.merge(endpoint, state);
        if !self.starting.get() {
            self.select(Selection::Keep);
        }
    }
    pub(super) fn merge(&self, endpoint: &str, layout: State) {
        let mut states = self.states.borrow_mut();
        if states
            .get(endpoint)
            .is_some_and(|last| last.revision > layout.revision)
        {
            return;
        }
        states.insert(endpoint.into(), layout);
        self.combine(&states);
    }
    pub(super) fn forget_state(&self, endpoint: &str) {
        self.invalidate_drags(endpoint);
        self.restarts
            .borrow_mut()
            .retain(|id, _| jam_client::endpoint::of(id) != endpoint);
        let mut states = self.states.borrow_mut();
        states.remove(endpoint);
        if self.empty_machine.borrow().as_deref() == Some(endpoint) {
            self.empty_machine.take();
        }
        self.combine(&states);
    }
    fn combine(&self, states: &std::collections::BTreeMap<String, State>) {
        let mut combined = State::default();
        for state in states.values() {
            combined.workspaces.extend_from_slice(&state.workspaces);
            combined.panes.extend_from_slice(&state.panes);
        }
        for w in combined
            .workspaces
            .iter_mut()
            .filter(|w| w.auto_name == Some(true))
        {
            let Some(home) = self.sidebar.home(jam_client::endpoint::of(&w.id)) else {
                continue;
            };
            let mut candidates = combined
                .panes
                .iter()
                .filter(|p| p.workspace == w.id && p.agent_role.as_deref() != Some("coordinator"));
            let active = candidates
                .clone()
                .find(|p| Some(&p.id) == w.active_pane.as_ref())
                .or_else(|| candidates.next());
            let cwd = active
                .map(|p| p.cwd.as_str())
                .or(w.last_cwd.as_deref())
                .unwrap_or(&w.path);
            let path = if cwd.starts_with("file://") {
                gio::File::for_uri(cwd).path()
            } else {
                Some(PathBuf::from(cwd))
            };
            if path.is_some_and(|p| gio::File::for_path(p).equal(&gio::File::for_path(home))) {
                w.name = "~".into();
            }
        }
        self.hidden_panes.borrow_mut().retain(|(id, pane)| {
            let keep = combined.panes.iter().any(|p| &p.id == id && !p.exited);
            if !keep {
                pane.stop_rendering();
            }
            keep
        });
        if let Some(local) = states.get("") {
            combined.revision = local.revision;
            combined.workspace_model = local.workspace_model;
        }
        self.drawers.borrow_mut().retain(|id, _| {
            combined.workspaces.iter().any(|w| {
                w.tabs.iter().any(|t| &t.id == id)
                    || crate::coordinator::pane(w) == Some(id.as_str())
            })
        });
        self.layout.replace(combined);
    }
    fn pane_status(self: &Rc<Self>, id: Option<&str>) {
        for (key, card) in self.cards.borrow().iter() {
            if Some(key.as_str()) == id {
                card.view.add_css_class("selected");
            } else {
                card.view.remove_css_class("selected");
            }
        }
    }
    pub(super) fn host_settings(&self) -> jam_core::config::HostSettings {
        self.session.config.borrow().clone().into()
    }
    pub(super) fn drawer_for(&self, tab: &str) -> Option<Rc<crate::preview::Drawer>> {
        self.drawers.borrow().get(tab).cloned()
    }
    pub(super) fn close_preview(&self, tab: &str) {
        self.drawers.borrow_mut().remove(tab);
        if *self.tab.borrow() == tab
            && let Some(split) = self.view.content().and_downcast::<gtk::Paned>()
        {
            animate_drawer(&split, false, &self.drawer_generation);
            self.restore_focus();
        }
    }
    pub(super) fn provider_enabled(&self, id: &str) -> bool {
        self.session
            .config
            .borrow()
            .enabled_agents
            .iter()
            .any(|p| p == id)
    }
    pub(super) fn deletion_enabled(&self) -> bool {
        self.session.config.borrow().allow_workspace_deletion
    }
    pub(super) fn error(&self, error: &str) {
        if self.session.local_server_restarting() && error == jam_core::server::UPGRADE_IN_PROGRESS
        {
            return;
        }
        jam_log::warn!("{error}");
        if error.starts_with("Could not load settings") {
            self.config_error.set_tooltip_text(Some(error));
            self.config_error.set_revealed(true);
        } else {
            self.notifications.warning(error, None);
        }
    }

    pub(super) fn error_with_retry(&self, error: &str, retry: impl Fn() + 'static) {
        jam_log::warn!("{error}");
        self.notifications.warning(error, Some(Box::new(retry)));
    }

    fn apply_appearance(&self) {
        let appearance = self
            .preview
            .borrow()
            .as_ref()
            .map(|(_, scheme)| scheme.clone())
            .unwrap_or_else(|| self.session.config.borrow().appearance.clone());
        crate::theme::set_appearance(&appearance);
        self.apply_theme();
    }
    pub(super) fn current_theme(&self) -> crate::theme::Theme {
        self.preview
            .borrow()
            .as_ref()
            .map(|(theme, _)| *theme)
            .unwrap_or_else(|| self.session.theme.get())
    }
    fn apply_theme(&self) {
        let Some(window) = self.view.root().and_downcast::<gtk::Window>() else {
            return;
        };
        let theme = self.current_theme();
        theme.apply(&window, &self.theme_css);
        for drawer in self.drawers.borrow().values() {
            drawer.apply_theme(theme);
        }
        for pane in self.panes.borrow().values() {
            pane.theme_colors(theme);
        }
    }
    pub(super) fn preview_theme(&self, value: Option<(crate::theme::Theme, String)>) {
        self.preview.replace(value);
        self.apply_appearance();
    }
    fn apply_config(&self, config: jam_core::config::Config, theme: crate::theme::Theme) {
        self.request(Request::Configure {
            settings: config.clone().into(),
        });
        self.updates.configure(config.automatic_check_updates);
        self.usage.configure(config.enabled_agents.clone());
        self.session.config.replace(config);
        self.session.theme.set(theme);
        self.apply_appearance();
        self.config_error.set_revealed(false);
    }
    fn invalidate_drags(&self, endpoint: &str) {
        *self
            .generations
            .borrow_mut()
            .entry(endpoint.to_owned())
            .or_default() += 1;
    }

    fn selection(&self) -> Selection {
        if let Some(id) = self.current_pane() {
            Selection::Pane(id)
        } else if !self.tab.borrow().is_empty() {
            Selection::Tab(self.tab.borrow().clone())
        } else {
            Selection::Workspace(self.workspace.borrow().clone())
        }
    }

    pub(super) fn begin_drag(&self, id: &str) -> Option<LayoutDrag> {
        let endpoint = jam_client::endpoint::of(id);
        if !self.sidebar.connected(endpoint) {
            return None;
        }
        let revision = self.states.borrow().get(endpoint)?.revision;
        Some(LayoutDrag {
            endpoint: endpoint.into(),
            generation: self
                .generations
                .borrow()
                .get(endpoint)
                .copied()
                .unwrap_or_default(),
            revision: self
                .sidebar
                .supports(endpoint, "layout_revision")
                .then_some(revision),
            previous: self.selection(),
        })
    }

    pub(super) fn cancel_drag(self: &Rc<Self>, drag: &LayoutDrag) {
        self.sidebar.record_visible_order();
        self.select(drag.previous.clone());
    }

    fn current_drag(&self, drag: &LayoutDrag) -> bool {
        self.sidebar.connected(&drag.endpoint)
            && self
                .generations
                .borrow()
                .get(&drag.endpoint)
                .copied()
                .unwrap_or_default()
                == drag.generation
    }

    pub(super) fn commit_drag(self: &Rc<Self>, drag: LayoutDrag, request: Request) -> bool {
        if !self.current_drag(&drag) {
            self.cancel_drag(&drag);
            return false;
        }
        let target = match &request {
            Request::MovePane { pane, .. } => Selection::Pane(pane.clone()),
            Request::MoveTab { tab, .. } => Selection::Tab(tab.clone()),
            _ => Selection::Keep,
        };
        let request = match drag.revision {
            Some(revision) => Request::Guarded {
                revision,
                request: Box::new(request),
            },
            None => request,
        };
        let reply = match self.session.drag(drag.endpoint.clone(), request) {
            Ok(reply) => reply,
            Err(error) => {
                self.cancel_drag(&drag);
                self.error(&error.to_string());
                return false;
            }
        };
        let desktop = Rc::clone(self);
        let preview = self.selection();
        glib::spawn_future_local(async move {
            let reply = reply.await;
            let unchanged = desktop.selection() == preview;
            if !desktop.current_drag(&drag) || reply.is_err() {
                desktop.sidebar.record_visible_order();
                desktop.select(if unchanged {
                    drag.previous
                } else {
                    Selection::Keep
                });
                return;
            }
            let reply = reply.unwrap();
            if let Some(layout) = reply.layout {
                desktop.merge(&drag.endpoint, layout);
            }
            let selection = if let Some(error) = reply.error {
                desktop.sidebar.record_visible_order();
                desktop.error(&error);
                drag.previous
            } else {
                target
            };
            desktop.select(if unchanged {
                selection
            } else {
                Selection::Keep
            });
        });
        true
    }

    pub(super) fn move_tab(
        self: &Rc<Self>,
        drag: LayoutDrag,
        tab: &str,
        workspace: &str,
        index: usize,
    ) -> bool {
        if !self.commit_drag(
            drag,
            Request::MoveTab {
                tab: tab.into(),
                workspace: workspace.into(),
                index,
            },
        ) {
            return false;
        }
        // Put the real chip into the previewed slot on release. The next
        // layout reconciles this order, including a rejected move.
        if workspace == self.strip_workspace.borrow().as_str() {
            let mut buttons = self.tab_buttons.borrow_mut();
            if let Some(old) = buttons.iter().position(|(id, _, _)| id == tab)
                && old != index
                && index < buttons.len()
            {
                let item = buttons.remove(old);
                buttons.insert(index, item);
                let slot = buttons[index]
                    .2
                    .ancestor(gtk::Revealer::static_type())
                    .unwrap();
                let previous = index
                    .checked_sub(1)
                    .and_then(|i| buttons[i].2.ancestor(gtk::Revealer::static_type()));
                if let Some(row) = slot.parent().and_downcast::<gtk::Box>() {
                    row.reorder_child_after(&slot, previous.as_ref());
                }
            }
        }
        true
    }
    pub(super) fn request(&self, request: Request) {
        if let Err(e) = self.session.send(request) {
            self.error(&e.to_string());
        }
    }

    fn begin_restart(self: &Rc<Self>, pane: &str, agent: Option<String>) {
        if matches!(
            self.restarts.borrow().get(pane),
            Some(RestartAttempt::Pending(_))
        ) {
            return;
        }
        let sequence = self.restart_sequence.get().wrapping_add(1);
        self.restart_sequence.set(sequence);
        self.restarts
            .borrow_mut()
            .insert(pane.into(), RestartAttempt::Pending(sequence));
        let reply = match self.session.restart(pane, agent) {
            Ok(reply) => reply,
            Err(error) => {
                self.restarts
                    .borrow_mut()
                    .insert(pane.into(), RestartAttempt::Finished);
                self.error(&error.to_string());
                return;
            }
        };
        let pane = pane.to_owned();
        glib::spawn_future_local(glib::clone!(
            #[weak(rename_to=desktop)]
            self,
            async move {
                let result = reply
                    .await
                    .map_err(anyhow::Error::from)
                    .and_then(|state| state);
                if desktop.restarts.borrow().get(&pane) != Some(&RestartAttempt::Pending(sequence))
                {
                    return;
                }
                desktop
                    .restarts
                    .borrow_mut()
                    .insert(pane.clone(), RestartAttempt::Finished);
                match result {
                    Ok(state) => desktop.merge(jam_client::endpoint::of(&pane), state),
                    Err(error) => desktop.error(&error.to_string()),
                }
                if !desktop.starting.get() {
                    desktop.select(Selection::Keep);
                }
            }
        ));
    }

    pub(super) fn resume(self: &Rc<Self>, pane: &str, agent: Option<String>) {
        self.begin_restart(pane, agent);
        self.select(Selection::Keep);
    }
    fn current_pane(&self) -> Option<String> {
        self.panes
            .borrow()
            .iter()
            .find(|(_, p)| p.has_focus())
            .map(|(id, _)| id.clone())
            .or_else(|| self.focus.borrow().get(&*self.tab.borrow()).cloned())
    }
    pub(super) fn visible_panes(&self) -> Vec<TerminalPane> {
        let layout = self.layout.borrow();
        let mut ids = Vec::new();
        if let Some(tab) = layout
            .workspaces
            .iter()
            .flat_map(|w| &w.tabs)
            .find(|t| t.id == *self.tab.borrow())
        {
            tab.root.ids(&mut ids);
        } else if layout
            .workspaces
            .iter()
            .filter_map(crate::coordinator::pane)
            .any(|id| id == *self.tab.borrow())
        {
            ids.push(self.tab.borrow().clone());
        }
        let panes = self.panes.borrow();
        ids.iter().filter_map(|id| panes.get(id).cloned()).collect()
    }

    pub(super) fn restore_focus(&self) {
        if let Some(id) = self.current_pane()
            && let Some(pane) = self.panes.borrow().get(&id)
        {
            pane.grab_focus();
        }
    }
    pub(super) fn command(self: &Rc<Self>, name: &str) {
        if crate::ui_debug::active(&self.pages) {
            return;
        }
        match name {
            "find" => self.find.open(self),
            "find_next" => self.find.step(1),
            "find_previous" => self.find.step(-1),
            "settings" => {
                if let Some(window) = self.view.root().and_downcast::<adw::ApplicationWindow>() {
                    let weak = Rc::downgrade(self);
                    if let Err(e) = crate::settings::open(&window, self, move |cfg, warm| {
                        if let Some(d) = weak.upgrade() {
                            d.apply_config(cfg, warm);
                        }
                    }) {
                        self.error(&format!("Could not load settings: {e}"));
                    }
                }
            }
            "new_tab" => {
                if !self.workspace.borrow().is_empty() {
                    let request = Request::NewTab {
                        workspace: self.workspace.borrow().clone(),
                    };
                    match self.session.send(request) {
                        Ok(()) => self.preview(TerminalCreation::NewTab),
                        Err(e) => self.error(&e.to_string()),
                    }
                }
            }
            "open_workspace" => {
                crate::creation::open_directory(self, self.current_endpoint());
            }
            "new_workspace" => crate::creation::new_workspace(self, self.current_endpoint()),
            "new_worktree" => {
                let id = self.workspace.borrow().clone();
                crate::creation::new_worktree(self, id);
            }
            "open_worktree" => {
                let id = self.workspace.borrow().clone();
                crate::creation::open_worktree(self, id);
            }
            "add_remote" => crate::machines::editor(self, None),
            "agent_integrations" => crate::integrations::open(&self.view),
            "close_workspace" => {
                let id = self.workspace.borrow().clone();
                crate::removal::close(self, &id)
            }
            "split_right" | "split_down" | "close_pane" => {
                if let Some(id) = self.current_pane() {
                    self.pane_action(&id, name);
                }
            }
            _ => {}
        }
    }

    pub(super) fn focus_card(&self, id: &str) {
        self.focus
            .borrow_mut()
            .insert(self.tab.borrow().clone(), id.to_owned());
        if let Some(pane) = self.panes.borrow().get(id) {
            pane.grab_focus();
        }
    }
    fn confirm_coordinator_close(self: &Rc<Self>, owner: &Workspace, pane: &str) {
        if self.removing.borrow().contains_key(&owner.id) {
            return;
        }
        let pane = pane.to_owned();
        let dialog = crate::removal::confirmation(
            "Close coordinator?",
            &format!("This closes the coordinator session in “{}”.", owner.name),
            "Close",
        );
        let owner = owner.id.clone();
        dialog.connect_response(
            None,
            glib::clone!(
                #[weak(rename_to=desktop)]
                self,
                move |_, response| {
                    if response == "confirm"
                        && desktop
                            .layout
                            .borrow()
                            .workspaces
                            .iter()
                            .any(|w| w.id == owner && crate::coordinator::pane(w) == Some(&pane))
                        && !desktop.removing.borrow().contains_key(&owner)
                    {
                        if desktop.tab.borrow().as_str() == pane {
                            desktop.select(Selection::Workspace(owner.clone()));
                        }
                        desktop.restore_focus();
                        desktop.request(Request::Close { pane: pane.clone() });
                    } else {
                        desktop.restore_focus();
                    }
                }
            ),
        );
        dialog.present(Some(&self.view));
    }

    pub(super) fn pane_action(self: &Rc<Self>, id: &str, name: &str) {
        if name == "close_pane"
            && let Some(owner) = self
                .layout
                .borrow()
                .workspaces
                .iter()
                .find(|w| crate::coordinator::pane(w) == Some(id))
        {
            self.confirm_coordinator_close(owner, id);
            return;
        }
        if self.starting.get()
            || self
                .removing
                .borrow()
                .contains_key(&*self.workspace.borrow())
        {
            return;
        }
        let pane = id.to_owned();
        if name == "close_pane" {
            let next = self
                .rendered
                .borrow()
                .as_ref()
                .and_then(|(_, root)| neighbour(root, &pane));
            if self.current_pane().as_deref() == Some(id)
                && let Some(next) = next
            {
                // Route modifier releases and subsequent typing to the survivor
                // before the daemon removes the focused PTY.
                self.focus_card(&next);
            }
            self.request(Request::Close { pane });
        } else {
            let vertical = name == "split_down";
            if !self
                .cards
                .borrow()
                .get(id)
                .is_some_and(|card| card.can_split(vertical))
            {
                return;
            }
            match self.session.send(Request::Split {
                pane: pane.clone(),
                vertical,
            }) {
                Ok(()) => self.preview(TerminalCreation::Split(&pane, vertical)),
                Err(e) => self.error(&e.to_string()),
            }
        }
    }

    fn preview(self: &Rc<Self>, creation: TerminalCreation<'_>) {
        if self.starting.get() {
            return;
        }
        let placeholder = gtk::Box::new(Orientation::Vertical, 0);
        placeholder.set_focusable(true);
        placeholder.add_css_class("jam-pane");
        placeholder.set_overflow(gtk::Overflow::Hidden);
        let title = gtk::Label::builder().label("Terminal").xalign(0.).build();
        title.add_css_class("jam-pane-header");
        placeholder.append(&title);
        placeholder.append(&starting_feedback("Starting terminal"));
        if let TerminalCreation::Split(id, vertical) = creation {
            let cards = self.cards.borrow();
            let Some(card) = cards.get(id) else {
                return;
            };
            let frame = &card.view;
            let Some((tab_id, original)) = self.rendered.borrow().clone() else {
                return;
            };
            let mut path = Vec::new();
            let mut node = &original;
            while let Node::Split { a, b, .. } = node {
                let second = !a.contains(id);
                path.push(second);
                node = if second { b } else { a };
            }
            if !node.contains(id) {
                return;
            }
            let split = gtk::Paned::new(if vertical {
                Orientation::Vertical
            } else {
                Orientation::Horizontal
            });
            split.add_css_class("jam-split");
            let extent = if vertical {
                frame.height()
            } else {
                frame.width()
            };
            if !replace_pane_widget(frame.upcast_ref(), split.upcast_ref()) {
                return;
            }
            frame.set_margin_top(1);
            frame.set_margin_bottom(1);
            frame.set_margin_start(1);
            frame.set_margin_end(1);
            split.set_start_child(Some(frame));
            split.set_end_child(Some(&placeholder));
            split.set_shrink_end_child(true);
            track_divider(&split, &tab_id, self);
            crate::motion::animate(
                &split,
                200,
                glib::clone!(
                    #[weak]
                    split,
                    move |progress| {
                        let current = if vertical {
                            split.height()
                        } else {
                            split.width()
                        };
                        let full = if current > 1 { current } else { extent };
                        split
                            .set_position((f64::from(full) * (1. - 0.5 * progress)).round() as i32);
                    }
                ),
            );
            self.split_preview.replace(Some(SplitPreview {
                tab: tab_id,
                pane: id.into(),
                path,
                original,
                split,
            }));
        } else {
            if matches!(creation, TerminalCreation::NewTab) {
                self.preview_tab_chip();
            }
            let canvas = gtk::Box::new(Orientation::Vertical, 0);
            canvas.add_css_class("jam-pane-canvas");
            placeholder.set_margin_top(6);
            placeholder.set_margin_bottom(6);
            placeholder.set_margin_start(6);
            placeholder.set_margin_end(6);
            placeholder.set_vexpand(true);
            canvas.append(&placeholder);
            self.view.set_content(Some(&canvas));
        }
        self.starting.set(true);
        placeholder.grab_focus();
    }
    fn preview_tab_chip(&self) {
        let labels = self.tab_buttons.borrow();
        for (_, _, button) in labels.iter() {
            button.remove_css_class("raised");
            button.add_css_class("flat");
        }
        let title = crate::tabs::next_name(labels.iter().map(|(_, name, _)| name.as_str()));
        let strip = self.strip.borrow();
        let row = &strip.row;
        let button = crate::tabs::mount(row, &title, true);
        button.add_css_class("raised");
        button.set_can_target(false);
        button.set_focusable(false);
        self.pending_tab.replace(Some(button));
        self.tabs.set_visible(true);
        strip.add.set_visible(true);
    }

    fn finish_preview(&self, adopt_chip: bool) {
        if self.starting.replace(false) {
            self.rendered.take();
            if !adopt_chip {
                self.discard_pending_tab();
            }
        }
    }

    fn discard_pending_tab(&self) {
        if let Some(pending) = self.pending_tab.take()
            && let Some(slot) = pending.ancestor(gtk::Revealer::static_type())
            && let Some(row) = slot.parent().and_downcast::<gtk::Box>()
        {
            row.remove(&slot);
        }
    }
    pub(super) fn binding_label(&self, command: &str) -> String {
        crate::terminal::effective_bindings(&self.session.config.borrow(), command)
    }
    pub(super) fn command_enabled(&self, name: &str) -> bool {
        if matches!(
            name,
            "settings" | "agent_integrations" | "open_workspace" | "new_workspace" | "add_remote"
        ) {
            return true;
        }
        let current = self.workspace.borrow();
        let layout = self.layout.borrow();
        let Some(w) = layout.workspaces.iter().find(|w| w.id == *current) else {
            return false;
        };
        if self.starting.get() || self.removing.borrow().contains_key(&w.id) {
            return false;
        }
        let machine = jam_client::endpoint::of(&w.id);
        match name {
            "new_worktree" | "open_worktree" => {
                self.sidebar.supports(machine, "workspace_containers")
                    && w.context.as_ref().is_some_and(|c| {
                        c.ready
                            && c.repository.is_some()
                            && (name == "open_worktree" || c.create_disabled_reason.is_none())
                    })
            }
            "split_right" | "split_down" => self
                .current_pane()
                .and_then(|id| {
                    self.cards
                        .borrow()
                        .get(&id)
                        .map(|c| c.can_split(name == "split_down"))
                })
                .unwrap_or(false),
            "close_pane" | "find" | "find_next" | "find_previous" => self.current_pane().is_some(),
            _ => true,
        }
    }
    pub(super) fn navigation(
        &self,
    ) -> Vec<(String, String, Option<crate::activity::Status>, Selection)> {
        let layout = self.layout.borrow();
        let mut rows = Vec::new();
        for w in &layout.workspaces {
            rows.push((
                w.name.clone(),
                w.path.clone(),
                None,
                Selection::Workspace(w.id.clone()),
            ));
            if let Some(id) = crate::coordinator::pane(w) {
                let status = layout
                    .panes
                    .iter()
                    .find(|p| p.id == id)
                    .and_then(crate::activity::Status::pane);
                rows.push((
                    "Coordinator".into(),
                    w.name.clone(),
                    status,
                    Selection::Pane(id.into()),
                ));
            }
            for t in &w.tabs {
                rows.push((
                    t.name.clone(),
                    w.name.clone(),
                    None,
                    Selection::Tab(t.id.clone()),
                ));
                let mut ids = Vec::new();
                t.root.ids(&mut ids);
                for id in ids {
                    let pane = layout.panes.iter().find(|p| p.id == id);
                    let status = pane.and_then(crate::activity::Status::pane);
                    let title = pane.map_or("Terminal", |p| p.title.as_str());
                    let clean = if status.is_some()
                        && title
                            .chars()
                            .next()
                            .is_some_and(|c| "⠋⠙⠹⠸⠼⠴⠦⠧⠇⠏⠁⠂⠄⡀⢀⠠⠐⠈✢✳✶✻✽✺✴◐◓◑◒".contains(c))
                    {
                        title
                            .split_once(char::is_whitespace)
                            .map_or(title, |(_, rest)| rest.trim_start())
                    } else {
                        title
                    };
                    rows.push((
                        clean.into(),
                        format!("{} / {}", w.name, t.name),
                        status,
                        Selection::Pane(id),
                    ));
                }
            }
        }
        rows
    }

    pub(super) fn current_endpoint(&self) -> String {
        self.empty_machine
            .borrow()
            .clone()
            .unwrap_or_else(|| jam_client::endpoint::of(&self.workspace.borrow()).to_owned())
    }

    pub(super) fn select_machine(self: &Rc<Self>, endpoint: &str) {
        self.workspace.borrow_mut().clear();
        self.empty_machine.replace(Some(endpoint.to_owned()));
        self.select(Selection::Keep);
    }

    pub(super) fn select(self: &Rc<Self>, target: Selection) {
        self.render_selection(target);
        self.palette.refresh_commands(self);
    }

    fn render_selection(self: &Rc<Self>, target: Selection) {
        if self.creations.select(&target) {
            self.rendered.take();
            self.sidebar.sync(
                &self.layout.borrow(),
                &self.creations.selected(),
                &self.creations.rows(),
            );
            self.creations.present(self);
            return;
        }
        let layout = self.layout.borrow();
        let current = self.workspace.borrow().clone();
        if let Selection::Workspace(id) | Selection::Pane(id) | Selection::Tab(id) = &target
            && !self.sidebar.connected(jam_client::endpoint::of(id))
        {
            return;
        }
        let workspace = layout
            .workspaces
            .iter()
            .find(|w| match &target {
                Selection::Workspace(id) => &w.id == id,
                Selection::Tab(id) => w.tabs.iter().any(|t| &t.id == id),
                Selection::Pane(id) => {
                    crate::coordinator::pane(w) == Some(id.as_str())
                        || w.tabs.iter().any(|t| t.root.contains(id))
                }
                Selection::Keep => w.id == current,
            })
            .or_else(|| {
                if let Some(endpoint) = self.empty_machine.borrow().as_ref() {
                    layout
                        .workspaces
                        .iter()
                        .find(|w| jam_client::endpoint::of(&w.id) == endpoint)
                } else {
                    layout
                        .workspaces
                        .iter()
                        .find(|w| self.sidebar.connected(jam_client::endpoint::of(&w.id)))
                }
            });
        let Some(w) = workspace else {
            self.rendered.take();
            self.sidebar.sync(&layout, "", &self.creations.rows());
            self.workspace.borrow_mut().clear();
            self.tab.borrow_mut().clear();
            self.cards.borrow_mut().clear();
            self.panes.borrow_mut().clear();
            self.focus.borrow_mut().clear();
            self.update_strip(None);
            let endpoint = self.empty_machine.borrow().clone().unwrap_or_default();
            if endpoint.is_empty() && layout.workspaces.is_empty() {
                self.empty_state("", None, "Open Terminal", true, |d| {
                    let path = d.launch_directory.clone().unwrap_or_else(glib::home_dir);
                    crate::creation::begin(
                        d,
                        &path.to_string_lossy(),
                        Request::CreateWorkspace {
                            path: path.to_string_lossy().into(),
                            name: String::new(),
                        },
                    );
                });
            } else if self.sidebar.known_endpoint(&endpoint) {
                let message = self.sidebar.connection_message(&endpoint);
                if self.sidebar.connected(&endpoint) {
                    self.empty_state(
                        "No workspaces",
                        message.as_deref(),
                        "New Workspace",
                        true,
                        |d| d.command("new_workspace"),
                    );
                } else {
                    let name = self
                        .sidebar
                        .remote_name(&endpoint)
                        .unwrap_or_else(|| endpoint.clone());
                    let connecting = message.as_deref() == Some("Connecting…");
                    self.empty_state(
                        &name,
                        message.as_deref(),
                        if connecting { "" } else { "Reconnect" },
                        !connecting,
                        move |d| d.sidebar.connect_remote(&endpoint),
                    );
                }
            } else {
                self.empty_state("No workspace selected", None, "", false, |_| {});
            }
            return;
        };
        self.empty_machine.take();
        let coordinator = crate::coordinator::pane(w)
            .filter(|pane| match &target {
                Selection::Pane(id) => id == pane,
                Selection::Keep => self.tab.borrow().as_str() == *pane,
                _ => false,
            })
            .map(|id| Tab {
                tint: None,
                id: id.into(),
                name: "Coordinator".into(),
                agent_role: Some("coordinator".into()),
                root: Node::Leaf(id.into()),
            });
        let selected_row = coordinator
            .as_ref()
            .map_or(w.id.as_str(), |t| t.id.as_str());
        self.sidebar
            .sync(&layout, selected_row, &self.creations.rows());
        self.usage.select(jam_client::endpoint::of(&w.id));
        self.workspace.replace(w.id.clone());
        if let Some(spinner) = self.removing.borrow().get(&w.id) {
            self.rendered.take();
            self.update_strip(None);
            self.view.set_content(Some(spinner));
            return;
        }
        let current_tab = self.tab.borrow().clone();
        let tab = coordinator.as_ref().or_else(|| {
            w.tabs
                .iter()
                .find(|t| match &target {
                    Selection::Tab(id) => &t.id == id,
                    Selection::Pane(id) => t.root.contains(id),
                    Selection::Workspace(_) => {
                        w.active_pane.as_ref().is_some_and(|p| t.root.contains(p))
                    }
                    Selection::Keep => t.id == current_tab,
                })
                .or_else(|| {
                    if !matches!(target, Selection::Keep) || w.id != current {
                        return None;
                    }
                    // The strip still has the displayed order from before the close.
                    let index = self
                        .tab_buttons
                        .borrow()
                        .iter()
                        .position(|(id, _, _)| id == &current_tab)?;
                    w.tabs.get(index).or_else(|| w.tabs.last())
                })
                // Coordinators have no tab in the strip. Return to the ordinary
                // tab the workspace kept active while its coordinator was open.
                .or_else(|| {
                    w.tabs
                        .iter()
                        .find(|t| w.active_pane.as_ref().is_some_and(|p| t.root.contains(p)))
                })
                .or_else(|| w.tabs.first())
        });
        self.tab
            .replace(tab.map(|t| t.id.clone()).unwrap_or_default());
        self.update_strip(Some(w));
        let endpoint = jam_client::endpoint::of(&w.id);
        if !self.sidebar.connected(endpoint)
            && let Some(machine) = self.sidebar.machine(endpoint)
        {
            self.rendered.take();
            self.view.set_content(Some(machine.unavailable()));
            return;
        }
        let focused = self
            .focus
            .borrow()
            .get(&*self.tab.borrow())
            .cloned()
            .or_else(|| coordinator.as_ref().map(|t| t.id.clone()))
            .or_else(|| w.active_pane.clone());
        self.pane_status(focused.as_deref());
        self.focus.borrow_mut().retain(|id, pane| {
            layout.workspaces.iter().any(|ws| {
                (id == pane && crate::coordinator::pane(ws) == Some(id.as_str()))
                    || ws.tabs.iter().any(|t| &t.id == id && t.root.contains(pane))
            })
        });
        let Some(t) = tab else {
            self.rendered.take();
            self.empty_state("No terminals", None, "New Tab", true, |d| {
                d.command("new_tab")
            });
            self.cards.borrow_mut().clear();
            self.panes.borrow_mut().clear();
            return;
        };
        if !matches!(target, Selection::Keep)
            && self
                .view
                .root()
                .and_downcast::<gtk::Window>()
                .is_some_and(|window| window.is_active())
        {
            let mut ids = Vec::new();
            t.root.ids(&mut ids);
            let selected = match &target {
                Selection::Pane(id) => Some(id),
                _ => focused
                    .as_ref()
                    .filter(|id| t.root.contains(id))
                    .or(ids.first()),
            };
            if let Some(id) = selected
                && layout
                    .panes
                    .iter()
                    .any(|p| p.id == *id && !p.exited && p.status != "recovery_failed")
                && self.sidebar.connected(jam_client::endpoint::of(id))
            {
                self.request(Request::Acknowledge {
                    pane: id.to_owned(),
                });
            }
        }
        self.restarts.borrow_mut().retain(|id, _| {
            layout
                .panes
                .iter()
                .any(|p| &p.id == id && (p.exited || p.status == "recovery_failed"))
        });
        for pane in &layout.panes {
            // A restored layout has no live PTY generation. A shell the user
            // exited in this daemon still has one and stays stopped.
            if pane.exited
                && pane.session_generation.is_none()
                && pane.agent_role.is_none()
                && pane.agent_provider.is_none()
                && pane.launch_error.is_none()
                && t.root.contains(&pane.id)
                && self.sidebar.connected(jam_client::endpoint::of(&pane.id))
                && !self.restarts.borrow().contains_key(&pane.id)
            {
                self.begin_restart(&pane.id, None);
            }
        }
        let inactive: HashMap<_, _> = layout
            .panes
            .iter()
            .filter(|p| p.exited && t.root.contains(&p.id))
            .map(|p| {
                let pending = match self.restarts.borrow().get(&p.id) {
                    Some(RestartAttempt::Pending(_)) => true,
                    Some(RestartAttempt::Finished) => false,
                    None => p.status == "Recovering…" && p.launch_error.is_none(),
                };
                (
                    p.id.clone(),
                    if pending {
                        InactivePane::Restarting
                    } else {
                        InactivePane::Stopped
                    },
                )
            })
            .collect();
        if *self.inactive.borrow() != inactive {
            self.inactive.replace(inactive);
            self.rendered.take();
        }
        for pane in &layout.panes {
            if let Some(card) = self.cards.borrow().get(&pane.id) {
                card.update(Some(self), pane);
            }
        }
        if self
            .rendered
            .borrow()
            .as_ref()
            .is_some_and(|(id, root)| id == &t.id && root == &t.root)
        {
            if !matches!(target, Selection::Keep) {
                if let Selection::Pane(id) = target {
                    self.focus.borrow_mut().insert(t.id.clone(), id);
                }
                self.restore_focus();
            }
            return;
        }
        let preferred = match target {
            Selection::Pane(id) => Some(id),
            _ => self.focus.borrow().get(&t.id).cloned(),
        };
        if let Err(e) = self.show(t, preferred.as_ref().or(w.active_pane.as_ref())) {
            self.error_with_retry(
                &e.to_string(),
                glib::clone!(
                    #[weak(rename_to = desktop)]
                    self,
                    move || desktop.select(Selection::Keep)
                ),
            );
            return;
        }
        self.rendered.replace(Some((t.id.clone(), t.root.clone())));
        self.find.set_scope(self.visible_panes());
    }

    fn empty_state(
        self: &Rc<Self>,
        title: &str,
        message: Option<&str>,
        action: &str,
        enabled: bool,
        activate: impl Fn(&Rc<Self>) + 'static,
    ) {
        let name = format!("empty-{title}-{message:?}-{action}-{enabled}");
        if self
            .view
            .content()
            .is_some_and(|w| w.widget_name() == name.as_str())
        {
            return;
        }
        let empty = gtk::Box::new(Orientation::Vertical, 12);
        empty.set_halign(gtk::Align::Center);
        empty.set_valign(gtk::Align::Center);
        empty.set_widget_name(&name);
        if message == Some("Connecting…") {
            let spinner = gtk::Spinner::new();
            spinner.start();
            empty.append(&spinner);
        }
        if !title.is_empty() {
            let label = gtk::Label::new(Some(title));
            label.add_css_class("title-2");
            empty.append(&label);
        }
        if let Some(message) = message {
            let label = gtk::Label::new(Some(message));
            label.add_css_class("dim-label");
            empty.append(&label);
        }
        if !action.is_empty() {
            let button = gtk::Button::with_label(action);
            button.set_halign(gtk::Align::Center);
            button.set_sensitive(enabled);
            let owner = Rc::downgrade(self);
            button.connect_clicked(move |_| {
                if let Some(d) = owner.upgrade() {
                    activate(&d);
                }
            });
            empty.append(&button);
        }
        self.clear_content_focus();
        self.view.set_content(Some(&empty));
    }

    fn clear_content_focus(&self) {
        if let Some(root) = self.view.root()
            && let Some(focus) = root.focus()
            && self
                .view
                .content()
                .is_some_and(|c| focus == c || focus.is_ancestor(&c))
        {
            root.set_focus(None::<&gtk::Widget>);
        }
    }

    fn watch_tab_scroll(self: &Rc<Self>, scroll: &gtk::ScrolledWindow) {
        scroll.hadjustment().connect_changed(glib::clone!(
            #[weak(rename_to=desktop)]
            self,
            move |_| {
                // Allocation updates the adjustment before it positions the chips.
                glib::idle_add_local_once(move || {
                    let buttons = desktop.tab_buttons.borrow();
                    if let Some((_, _, selected)) = buttons
                        .iter()
                        .find(|(id, _, _)| id == &*desktop.tab.borrow())
                    {
                        crate::tabs::reveal(selected, &desktop.strip.borrow().row);
                    }
                });
            }
        ));
    }

    pub(super) fn update_strip(self: &Rc<Self>, workspace: Option<&Workspace>) {
        let tabs = workspace.map_or(&[][..], |w| w.tabs.as_slice());
        let mut buttons = self.tab_buttons.borrow_mut();
        let next_workspace = workspace.map_or("", |w| w.id.as_str());
        let same_workspace = self.strip_workspace.borrow().as_str() == next_workspace;
        if !same_workspace {
            let strip = crate::tabs::Strip::new();
            self.watch_tab_scroll(&strip.scroll);
            self.tabs.add_child(&strip.page);
            self.strip.replace(strip);
            buttons.clear();
        }
        let strip = self.strip.borrow();
        strip
            .add
            .set_visible(tabs.iter().any(|t| t.root != Node::Empty));
        let row = strip.row.clone();
        let coordinator_selected =
            workspace.and_then(crate::coordinator::pane) == Some(self.tab.borrow().as_str());
        // Preserve the outgoing slot through the last close. A retained empty
        // tab still has a chip even though it has no toolbar plus button.
        self.tabs.set_visible(
            !coordinator_selected
                && (!tabs.is_empty() || (same_workspace && row.first_child().is_some())),
        );
        if !same_workspace {
            self.discard_pending_tab();
        }
        if !same_workspace
            || !buttons
                .iter()
                .map(|(id, _, _)| id)
                .eq(tabs.iter().map(|tab| &tab.id))
        {
            self.strip_workspace.replace(next_workspace.into());
            let mut retained = std::mem::take(&mut *buttons);
            retained.retain(|(id, _, button)| {
                if same_workspace && tabs.iter().any(|t| &t.id == id) {
                    return true;
                }
                if let Some(slot) = button
                    .ancestor(gtk::Revealer::static_type())
                    .and_downcast::<gtk::Revealer>()
                {
                    if same_workspace {
                        crate::chip::retire(&row, slot);
                    } else {
                        row.remove(&slot);
                    }
                }
                false
            });
            for tab in tabs {
                let item = if let Some(index) = retained.iter().position(|(id, _, _)| id == &tab.id)
                {
                    retained.remove(index)
                } else {
                    let button = if tab.id == *self.tab.borrow() {
                        self.pending_tab.take()
                    } else {
                        None
                    }
                    .unwrap_or_else(|| crate::tabs::mount(&row, &tab.name, same_workspace));
                    // A preview chip already looks selected. Adopt it through
                    // normal selection so its final slot is scrolled into view.
                    button.remove_css_class("raised");
                    button.set_focusable(true);
                    button.set_can_target(true);
                    let label = button
                        .child()
                        .unwrap()
                        .last_child()
                        .unwrap()
                        .downcast::<gtk::Label>()
                        .unwrap();
                    label.set_text(&tab.name);
                    button.set_tooltip_text(Some(&tab.name));
                    button.update_property(&[gtk::accessible::Property::Label(&tab.name)]);
                    crate::tabs::bind(&button, self, tab);
                    let slot = button.ancestor(gtk::Revealer::static_type()).unwrap();
                    let previous = buttons
                        .last()
                        .and_then(|(_, _, b)| b.ancestor(gtk::Revealer::static_type()));
                    row.reorder_child_after(&slot, previous.as_ref());
                    (tab.id.clone(), tab.name.clone(), button)
                };
                buttons.push(item);
            }
            // On an explicit reorder, retiring slots keep their positions until they collapse.
            let order: Vec<_> = std::iter::successors(row.first_child(), |c| c.next_sibling())
                .filter(|c| !c.has_css_class("retiring"))
                .collect();
            let desired: Vec<_> = buttons
                .iter()
                .filter_map(|(_, _, b)| b.ancestor(gtk::Revealer::static_type()))
                .collect();
            if order != desired {
                let mut previous = None;
                for slot in desired {
                    row.reorder_child_after(&slot, previous.as_ref());
                    previous = Some(slot);
                }
            }
        }
        if !same_workspace {
            self.tabs.set_visible_child(&strip.page);
            if !self.tabs.is_transition_running() {
                discard_inactive_strips(&self.tabs);
            }
        }
        let selected = self.tab.borrow();
        for ((id, name, button), tab) in buttons.iter_mut().zip(tabs) {
            self.tints.apply(button, tab.tint.as_deref());
            crate::tabs::update(
                &row,
                button,
                name,
                tab,
                id == &*selected,
                &self.layout.borrow(),
                self.focus
                    .borrow()
                    .get(id)
                    .map(String::as_str)
                    .filter(|id| tab.root.contains(id))
                    .or_else(|| workspace.and_then(|w| w.active_pane.as_deref())),
            );
        }
    }

    fn animate_removed_pane(self: &Rc<Self>, tab: &Tab, preferred: Option<&String>) -> bool {
        let rendered = self.rendered.borrow();
        let Some((id, previous)) = rendered.as_ref() else {
            return false;
        };
        if id != &tab.id {
            return false;
        }
        let Some(removed) = removed_split_leaf(previous, &tab.root) else {
            return false;
        };
        if self
            .layout
            .borrow()
            .panes
            .iter()
            .any(|pane| pane.id == removed)
        {
            return false;
        }
        let Some(frame) = self
            .cards
            .borrow()
            .get(removed)
            .map(|card| card.view.clone())
        else {
            return false;
        };
        let Some(split) = frame
            .parent()
            .and_downcast::<gtk::Paned>()
            .filter(|w| w.is_mapped())
        else {
            return false;
        };
        let close_start = split.start_child().as_ref() == Some(frame.upcast_ref());
        let start = f64::from(split.position());
        let focus = preferred
            .filter(|id| tab.root.contains(id))
            .cloned()
            .or_else(|| neighbour(previous, removed));
        let removed = removed.to_owned();
        drop(rendered);
        if let Some(pane) = self.panes.borrow().get(&removed) {
            pane.stop_rendering();
        }
        frame.set_sensitive(false);
        if let Some(focus) = focus {
            self.focus_card(&focus);
        }
        self.closing_split.set(Some(&split));
        crate::motion::animate(
            &split,
            200,
            glib::clone!(
                #[weak]
                split,
                #[weak(rename_to = desktop)]
                self,
                move |progress| {
                    if desktop.closing_split.upgrade().as_ref() != Some(&split) {
                        return;
                    }
                    let end = if close_start {
                        0
                    } else if split.orientation() == Orientation::Vertical {
                        split.height()
                    } else {
                        split.width()
                    };
                    split
                        .set_position((start + (f64::from(end) - start) * progress).round() as i32);
                    frame.set_opacity(1. - progress);
                    if progress == 1. && split.is_mapped() {
                        desktop.closing_split.set(None);
                        let sibling = if close_start {
                            split.end_child()
                        } else {
                            split.start_child()
                        };
                        if let Some(sibling) = sibling {
                            let root = split.root();
                            let restore = root
                                .as_ref()
                                .and_then(|r| r.focus())
                                .is_some_and(|focus| focus.is_ancestor(&split));
                            if restore && let Some(root) = &root {
                                root.set_focus(None::<&gtk::Widget>);
                            }
                            split.set_start_child(None::<&gtk::Widget>);
                            split.set_end_child(None::<&gtk::Widget>);
                            if replace_pane_widget(split.upcast_ref(), &sibling) {
                                desktop.cards.borrow_mut().remove(&removed);
                                desktop.panes.borrow_mut().remove(&removed);
                                if restore || root.as_ref().is_some_and(|r| r.focus().is_none()) {
                                    desktop.restore_focus();
                                }
                                return;
                            }
                        }
                        desktop.rendered.take();
                        desktop.select(Selection::Keep);
                    }
                }
            ),
        );
        true
    }

    fn show(self: &Rc<Self>, tab: &Tab, preferred: Option<&String>) -> anyhow::Result<()> {
        if let Some(preview) = self.split_preview.take()
            && preview.tab == tab.id
            && preview.split.is_mapped()
        {
            let current = preview
                .path
                .iter()
                .try_fold(&tab.root, |node, &right| match node {
                    Node::Split { a, b, .. } => Some(if right { b.as_ref() } else { a.as_ref() }),
                    _ => None,
                });
            let mut expected = preview.original;
            let original = preview
                .path
                .iter()
                .try_fold(&mut expected, |node, &right| match node {
                    Node::Split { a, b, .. } => Some(if right { b.as_mut() } else { a.as_mut() }),
                    _ => None,
                });
            if let Some(original) = original
                && let Some(current @ Node::Split { a, b, vertical, .. }) = current
                && matches!(&**a, Node::Leaf(id) if id == &preview.pane)
                && let Node::Leaf(created) = &**b
                && *vertical == (preview.split.orientation() == Orientation::Vertical)
            {
                *original = current.clone();
                if expected == tab.root {
                    let child = build(
                        b,
                        &tab.id,
                        self,
                        &mut self.panes.borrow_mut(),
                        &self.inactive.borrow(),
                    )?;
                    preview.split.set_end_child(Some(&child));
                    let focus = preferred.unwrap_or(created);
                    self.focus_card(focus);
                    return Ok(());
                }
            }
        }
        // A second structural change supersedes an in-flight collapse. Rebuild from
        // the latest daemon tree before animating any subsequent removal.
        let collapsing = self.closing_split.upgrade().is_some_and(|w| w.is_mapped());
        self.closing_split.set(None);
        if !collapsing && self.animate_removed_pane(tab, preferred) {
            return Ok(());
        }
        let mut ids = Vec::new();
        tab.root.ids(&mut ids);
        let focus = preferred
            .filter(|p| ids.contains(p))
            .or_else(|| ids.first())
            .cloned();
        if focus.is_none() {
            self.clear_content_focus();
        }
        let mut panes = self.panes.borrow_mut();
        self.view.set_content(None::<&gtk::Widget>);
        for pane in panes.values() {
            if let Some(body) = pane.parent().and_downcast::<gtk::Box>() {
                body.remove(pane);
            }
        }
        self.cards.borrow_mut().clear();
        let mut hidden = self.hidden_panes.borrow_mut();
        let state = self.layout.borrow();
        let live = |id: &str| state.panes.iter().any(|p| p.id == id && !p.exited);
        hidden.retain(|(key, _)| live(key));
        let inactive = self.inactive.borrow();
        for (key, pane) in
            panes.extract_if(|key, _| !ids.contains(key) || inactive.contains_key(key))
        {
            if live(&key) {
                hidden.push_back((key, pane));
            }
        }
        for id in &ids {
            if let Some(i) = hidden.iter().position(|(key, _)| key == id)
                && let Some((key, pane)) = hidden.remove(i)
            {
                pane.apply_colors();
                panes.insert(key, pane);
            }
        }
        if hidden.len() > 2 && !self.trim_scheduled.replace(true) {
            glib::timeout_add_local_once(
                std::time::Duration::from_secs(5),
                glib::clone!(
                    #[weak(rename_to=desktop)]
                    self,
                    move || {
                        desktop.trim_scheduled.set(false);
                        let mut hidden = desktop.hidden_panes.borrow_mut();
                        while hidden.len() > 2 {
                            if let Some((_, pane)) = hidden.pop_front() {
                                pane.stop_rendering();
                            }
                        }
                    }
                ),
            );
        }
        let widget = build(&tab.root, &tab.id, self, &mut panes, &inactive)?;
        for (id, pane) in panes.iter() {
            pane.set_sensitive(self.sidebar.connected(jam_client::endpoint::of(id)));
        }
        let split = gtk::Paned::new(Orientation::Horizontal);
        let canvas = gtk::Box::new(Orientation::Vertical, 0);
        canvas.add_css_class("jam-pane-canvas");
        let inset = if matches!(tab.root, Node::Leaf(_)) {
            6
        } else {
            5
        };
        widget.set_margin_top(inset);
        widget.set_margin_bottom(inset);
        widget.set_margin_start(inset);
        widget.set_margin_end(inset);
        canvas.append(&widget);
        widget.set_vexpand(true);
        split.set_start_child(Some(&canvas));
        split.set_resize_start_child(true);
        split.set_shrink_start_child(false);
        if let Some(drawer) = self.drawers.borrow().get(&tab.id) {
            drawer.attach(&split);
            split.set_position(drawer_divider(self.view.width()));
        }
        self.view.set_content(Some(&split));
        if let Some(id) = focus {
            if let Some(card) = self.cards.borrow().get(&id) {
                card.view.add_css_class("selected");
            }
            self.focus.borrow_mut().insert(tab.id.clone(), id.clone());
            if let Some(pane) = panes.get(&id) {
                pane.grab_focus();
            }
        }
        Ok(())
    }
}
/// Identify a single removed leaf whose sibling was promoted in the same tab.
fn removed_split_leaf<'a>(before: &'a Node, after: &Node) -> Option<&'a str> {
    let Node::Split { a, b, vertical, .. } = before else {
        return None;
    };
    if b.as_ref() == after
        && let Node::Leaf(id) = a.as_ref()
    {
        return Some(id);
    }
    if a.as_ref() == after
        && let Node::Leaf(id) = b.as_ref()
    {
        return Some(id);
    }
    let Node::Split {
        a: next_a,
        b: next_b,
        vertical: next_vertical,
        ..
    } = after
    else {
        return None;
    };
    if vertical != next_vertical {
        return None;
    }
    if a == next_a {
        removed_split_leaf(b, next_b)
    } else if b == next_b {
        removed_split_leaf(a, next_a)
    } else {
        None
    }
}

fn neighbour(root: &Node, pane: &str) -> Option<String> {
    let Node::Split { a, b, .. } = root else {
        return None;
    };
    let (side, other) = if a.contains(pane) {
        (a, b)
    } else if b.contains(pane) {
        (b, a)
    } else {
        return None;
    };
    neighbour(side, pane).or_else(|| {
        let mut ids = Vec::new();
        other.ids(&mut ids);
        ids.into_iter().next()
    })
}

fn starting_feedback(label: &'static str) -> gtk::Revealer {
    let feedback = gtk::Box::new(Orientation::Vertical, 8);
    feedback.set_valign(gtk::Align::Center);
    feedback.set_halign(gtk::Align::Center);
    feedback.append(&gtk::Spinner::builder().spinning(true).build());
    feedback.append(&gtk::Label::new(Some(label)));
    delayed_pane_content(feedback.upcast(), 200)
}

fn delayed_pane_content(content: gtk::Widget, delay_ms: u64) -> gtk::Revealer {
    let waiting = gtk::Revealer::builder()
        .transition_type(gtk::RevealerTransitionType::Crossfade)
        .transition_duration(150)
        .vexpand(true)
        .build();
    glib::timeout_add_local_once(
        std::time::Duration::from_millis(delay_ms),
        glib::clone!(
            #[weak]
            waiting,
            move || {
                if waiting.root().is_some() {
                    waiting.set_child(Some(&content));
                    waiting.set_reveal_child(true);
                }
            }
        ),
    );
    waiting
}

fn build(
    root: &Node,
    tab: &str,
    desktop: &Rc<Desktop>,
    panes: &mut HashMap<String, TerminalPane>,
    inactive: &HashMap<String, InactivePane>,
) -> anyhow::Result<gtk::Widget> {
    let session = &desktop.session;
    let content: gtk::Widget = match root {
        Node::Empty => {
            let empty = gtk::CenterBox::new();
            let body = gtk::Box::new(Orientation::Vertical, 12);
            body.set_valign(gtk::Align::Center);
            let label = gtk::Label::new(Some("No terminals"));
            label.add_css_class("dim-label");
            body.append(&label);
            let button = gtk::Button::with_label("New Terminal");
            let id = tab.to_owned();
            let owner = Rc::downgrade(desktop);
            button.connect_clicked(move |_| {
                if let Some(d) = owner.upgrade() {
                    match d.session.send(Request::NewPane { tab: id.clone() }) {
                        Ok(()) => d.preview(TerminalCreation::EmptyTab),
                        Err(e) => d.error(&e.to_string()),
                    }
                }
            });
            body.append(&button);
            empty.set_center_widget(Some(&body));
            crate::pane_card::dock_destination(
                &empty,
                desktop,
                jam_core::PaneDestination::Tab {
                    tab: tab.to_owned(),
                },
            );
            empty.upcast()
        }
        Node::Leaf(id) if inactive.contains_key(id) => {
            let layout = desktop.layout.borrow();
            let pane = layout
                .panes
                .iter()
                .find(|p| &p.id == id)
                .ok_or_else(|| anyhow::anyhow!("Missing inactive pane"))?;
            if inactive[id] == InactivePane::Restarting {
                let label = if pane.agent_role.is_some() {
                    "Resuming agent…"
                } else {
                    "Starting shell…"
                };
                starting_feedback(label).upcast()
            } else {
                let page = crate::coordinator::stopped(desktop, pane);
                // On workspace entry a stopped agent snapshot can arrive just
                // before the daemon reports recovery. Keep the pane quiet then.
                if pane.agent_role.is_some()
                    && pane.launch_error.is_none()
                    && pane.status != "recovery_failed"
                {
                    delayed_pane_content(page, 350).upcast()
                } else {
                    page
                }
            }
        }
        Node::Leaf(id) => {
            if !panes.contains_key(id) {
                panes.insert(id.clone(), TerminalPane::new(id, session.clone())?);
            }
            panes[id].clone().upcast()
        }
        Node::Split {
            vertical,
            ratio,
            a,
            b,
        } => {
            let orientation = if *vertical {
                Orientation::Vertical
            } else {
                Orientation::Horizontal
            };
            let split = gtk::Paned::new(orientation);
            split.add_css_class("jam-split");
            split.set_start_child(Some(&build(a, tab, desktop, panes, inactive)?));
            split.set_end_child(Some(&build(b, tab, desktop, panes, inactive)?));
            track_divider(&split, tab, desktop);
            let ratio = ratio.clamp(0.05, 0.95);
            split.add_tick_callback(move |w, _| {
                let extent = if orientation == Orientation::Vertical {
                    w.height()
                } else {
                    w.width()
                };
                if extent <= 1 {
                    return glib::ControlFlow::Continue;
                }
                w.set_position((extent as f32 * ratio).round() as i32);
                glib::ControlFlow::Break
            });
            split.upcast()
        }
    };
    if let Node::Leaf(id) = root
        && let Some(pane) = desktop.layout.borrow().panes.iter().find(|p| &p.id == id)
    {
        let card = crate::pane_card::PaneCard::new(Some(desktop), pane, &content);
        let frame = card.view.clone();
        desktop.cards.borrow_mut().insert(id.clone(), card);
        return Ok(frame.upcast());
    }
    Ok(content)
}

// Keep unaffected terminal surfaces mounted while changing one split.
fn replace_pane_widget(old: &gtk::Widget, new: &gtk::Widget) -> bool {
    if let Some(parent) = old.parent().and_downcast::<gtk::Paned>() {
        if parent.start_child().as_ref() == Some(old) {
            parent.set_start_child(Some(new));
        } else {
            parent.set_end_child(Some(new));
        }
    } else if let Some(canvas) = old.parent().and_downcast::<gtk::Box>() {
        canvas.remove(old);
        let inset = if new.is::<gtk::Paned>() { 5 } else { 6 };
        new.set_margin_top(inset);
        new.set_margin_bottom(inset);
        new.set_margin_start(inset);
        new.set_margin_end(inset);
        new.set_vexpand(true);
        canvas.append(new);
    } else {
        return false;
    }
    true
}

// A surviving divider can change ancestry when its neighbour is closed.
fn divider_path(split: &gtk::Paned) -> Vec<bool> {
    let mut path = Vec::new();
    let mut child = split.clone();
    while let Some(parent) = child.parent().and_downcast::<gtk::Paned>() {
        path.push(parent.end_child().as_ref() == Some(child.upcast_ref()));
        child = parent;
    }
    path.reverse();
    path
}

fn track_divider(split: &gtk::Paned, tab: &str, desktop: &Rc<Desktop>) {
    let initial = Cell::new(None);
    let tab = tab.to_owned();
    let events = gtk::EventControllerLegacy::new();
    events.set_propagation_phase(gtk::PropagationPhase::Capture);
    events.connect_event(glib::clone!(
        #[weak]
        split,
        #[weak]
        desktop,
        #[upgrade_or]
        glib::Propagation::Proceed,
        move |_, event| {
            use gtk::gdk::EventType;
            match event.event_type() {
                EventType::ButtonPress | EventType::TouchBegin => initial.set(
                    desktop
                        .begin_drag(&tab)
                        .map(|drag| (split.position(), divider_path(&split), drag)),
                ),
                EventType::ButtonRelease | EventType::TouchEnd => {
                    if let Some((start, path, drag)) = initial.take()
                        && start != split.position()
                    {
                        let extent = if split.orientation() == Orientation::Vertical {
                            split.height()
                        } else {
                            split.width()
                        };
                        if extent > 1 {
                            let ratio = (split.position() as f32 / extent as f32).clamp(0.1, 0.9);
                            desktop.commit_drag(
                                drag,
                                Request::Ratio {
                                    tab: tab.clone(),
                                    path,
                                    ratio,
                                },
                            );
                        }
                    }
                }
                EventType::TouchCancel => initial.set(None),
                _ => {}
            }
            glib::Propagation::Proceed
        }
    ));
    split.add_controller(events);
}
