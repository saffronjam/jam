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

struct SplitPreview {
    tab: String,
    pane: String,
    path: Vec<bool>,
    original: Node,
    split: gtk::Paned,
}
pub(super) struct Desktop {
    pub(super) daemon: PathBuf,
    theme_css: gtk::CssProvider,
    pub(super) tints: crate::tint::Tints,
    preview: RefCell<Option<(crate::theme::Theme, String)>>,
    cards: RefCell<HashMap<String, crate::pane_card::PaneCard>>,
    rendered: RefCell<Option<(String, Node)>>,
    stopped: RefCell<Vec<String>>,
    recovering_shells: RefCell<std::collections::HashSet<String>>,
    pub(super) removing: RefCell<std::collections::HashSet<String>>,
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
    pub(super) sidebar: crate::sidebar::Sidebar,
    pub(super) view: adw::ToolbarView,
    pub(super) creations: crate::creation::Creations,
    tabs: gtk::Box,
    toasts: adw::ToastOverlay,
    config_error: adw::Banner,
    session: Session,
    pub(super) layout: RefCell<State>,
    states: RefCell<std::collections::BTreeMap<String, State>>,
    pub(super) workspace: RefCell<String>,
    empty_machine: RefCell<Option<String>>,
    drawers: RefCell<HashMap<String, Rc<crate::preview::Drawer>>>,
    tab: RefCell<String>,
    focus: RefCell<HashMap<String, String>>,
    panes: RefCell<HashMap<String, TerminalPane>>,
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
        (f64::from(width) * 0.56).round() as i32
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

pub fn open(app: &adw::Application, directory: Option<PathBuf>, daemon: PathBuf) {
    let window = adw::ApplicationWindow::builder()
        .application(app)
        .title("Jam")
        .default_width(960)
        .default_height(620)
        .build();
    let header = adw::HeaderBar::new();
    header.set_title_widget(Some(&gtk::Box::new(Orientation::Horizontal, 0)));

    let updates = crate::updates::Updates::new();
    header.pack_end(&updates.view);
    let view = adw::ToolbarView::new();
    window.add_css_class("jam-desktop");
    view.add_top_bar(&header);
    let tabs = gtk::Box::new(Orientation::Horizontal, 2);
    tabs.set_margin_start(6);
    tabs.set_margin_end(6);
    let strip = gtk::Box::new(Orientation::Horizontal, 3);

    let new_tab = gtk::Button::builder()
        .icon_name("list-add-symbolic")
        .has_frame(false)
        .tooltip_text("New Tab")
        .action_name("win.new_tab")
        .build();
    new_tab.update_property(&[gtk::accessible::Property::Label("New Tab")]);
    tabs.bind_property("visible", &new_tab, "visible")
        .sync_create()
        .build();

    let scroll = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::External)
        .vscrollbar_policy(gtk::PolicyType::Never)
        .propagate_natural_width(true)
        .child(&tabs)
        .build();
    strip.append(&scroll);
    strip.append(&new_tab);
    let find = crate::find::FindBar::new();
    view.add_top_bar(&find.bar);
    let config_error = adw::Banner::new("Could not load settings");
    view.add_top_bar(&config_error);
    let toasts = adw::ToastOverlay::new();
    let sidebar = crate::sidebar::Sidebar::new();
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
    detail_size.connect_resize(glib::clone!(
        #[weak]
        scroll,
        #[weak(rename_to=upgrade)]
        updates.view,
        move |_, width, _| {
            let cap = ((width as f64 * 0.62) as i32).min(width - upgrade.width() - 102);
            scroll.set_max_content_width(cap.max(80));
        }
    ));
    detail.add_overlay(&detail_size);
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
    let start = Rc::new(Cell::new(236));
    drag.connect_drag_begin(glib::clone!(
        #[weak]
        sidebar_host,
        #[strong]
        start,
        move |_, _, _| start.set(sidebar_host.width())
    ));
    drag.connect_drag_update(glib::clone!(
        #[weak]
        columns,
        #[strong]
        preferred,
        move |_, dx, _| {
            let width =
                (start.get() + dx.round() as i32).clamp(196, (columns.width() - 360).max(196));
            preferred.set(width);
            columns.set_max_sidebar_width(f64::from(width));
        }
    ));
    drag.connect_drag_end(move |_, _, _| {
        if let Err(error) =
            crate::updates::save_preference("workspaceSidebarWidth", &preferred.get().to_string())
        {
            glib::g_warning!("Jam", "Could not save sidebar width: {error}");
        }
    });
    divider.add_controller(drag);
    let toggle = gtk::ToggleButton::builder()
        .icon_name("sidebar-show-symbolic")
        .tooltip_text("Show Sidebar")
        .build();
    columns
        .bind_property("show-sidebar", &toggle, "active")
        .bidirectional()
        .sync_create()
        .build();
    header.pack_start(&toggle);
    header.pack_start(&strip);
    // Collapse to an overlay on small windows; keep the terminal reachable.
    let breakpoint =
        adw::Breakpoint::new(adw::BreakpointCondition::parse("max-width: 620sp").unwrap());
    breakpoint.add_setter(&columns, "collapsed", Some(&true.to_value()));
    breakpoint.add_setter(&columns, "show-sidebar", Some(&false.to_value()));
    window.add_breakpoint(breakpoint);
    toasts.set_child(Some(&columns));
    let overlay = gtk::Overlay::new();
    overlay.set_child(Some(&toasts));
    overlay.add_overlay(&size);
    window.set_content(Some(&overlay));
    let (session, mut events) = Session::open(directory, daemon.clone());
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
        daemon,
        theme_css,
        tints: crate::tint::Tints::new(&gtk::prelude::WidgetExt::display(&window)),
        preview: Default::default(),
        cards: Default::default(),
        find,
        sidebar,
        rendered: Default::default(),
        stopped: Default::default(),
        recovering_shells: Default::default(),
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
        tabs,
        toasts,
        config_error,
        session,
        creations: Default::default(),
        layout: Default::default(),
        states: Default::default(),
        workspace: Default::default(),
        empty_machine: Default::default(),
        drawers: Default::default(),
        tab: Default::default(),
        focus: Default::default(),
        panes: Default::default(),
    });
    scroll.hadjustment().connect_changed(glib::clone!(
        #[weak]
        desktop,
        move |_| {
            // The adjustment changes while GTK is allocating the viewport. Read
            // chip bounds after allocation, including during insertion animations.
            glib::idle_add_local_once(move || {
                let buttons = desktop.tab_buttons.borrow();
                if let Some((_, _, selected)) = buttons
                    .iter()
                    .find(|(id, _, _)| id == &*desktop.tab.borrow())
                {
                    crate::tabs::reveal(selected, &desktop.tabs);
                }
            });
        }
    ));
    desktop.updates.connect(
        &desktop,
        desktop.session.config.borrow().automatic_check_updates,
    );
    desktop.sidebar.connect(&desktop);
    let settings = gtk::Button::builder()
        .icon_name("preferences-system-symbolic")
        .tooltip_text("Settings")
        .action_name("win.settings")
        .build();
    settings.update_property(&[gtk::accessible::Property::Description("settings.open")]);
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
                drawer.attach(&split);
                desktop.drawers.borrow_mut().insert(tab, drawer);
                animate_drawer(&split, true, &desktop.drawer_generation);
            }
        }
    ));
    window.add_action(&preview);
    let copied = gio::SimpleAction::new("copied", None);
    copied.connect_activate(glib::clone!(
        #[weak]
        desktop,
        move |_, _| {
            let toast = adw::Toast::new("Copied to clipboard");
            toast.set_timeout(1);
            desktop.toasts.add_toast(toast);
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
    let palette = crate::palette::install(&desktop, &window, &header);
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
            if window.visible_dialog().is_some()
                || focus.is_some_and(|w| {
                    w.is::<gtk::Editable>()
                        || w.is::<TerminalPane>()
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
                Event::ReorderFailed(error) => desktop.reorder_failed(&error),
                Event::CreateFailed(error) => {
                    desktop.end_preview();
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
                        desktop.end_preview();
                    }
                    desktop.select(target);
                }
            }
        }
        drop(monitor);
    });
    window.connect_destroy(move |_| updates.abort());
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
                desktop.request(Request::State);
            }
        }
    ));
    Some(monitor)
}

impl Desktop {
    pub(super) fn set_machine_connected(&self, endpoint: &str, connected: bool) {
        if endpoint.is_empty() {
            return;
        }
        self.creations.set_machine_connected(endpoint, connected);
        for (id, pane) in self.panes.borrow().iter() {
            if jam_client::endpoint::of(id) == endpoint {
                pane.set_sensitive(connected);
            }
        }
    }

    pub(super) fn refresh_state(self: &Rc<Self>, endpoint: &str, state: State, replaced: bool) {
        if replaced {
            self.states.borrow_mut().remove(endpoint);
            self.recovering_shells
                .borrow_mut()
                .retain(|id| jam_client::endpoint::of(id) != endpoint);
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
        self.session.agent_panes.replace(
            combined
                .panes
                .iter()
                .filter(|p| p.agent_provider.is_some() || p.agent_role.is_some())
                .map(|p| p.id.clone())
                .collect(),
        );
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
        eprintln!("Jam: {error}");
        if error.starts_with("Could not load settings") {
            self.config_error.set_tooltip_text(Some(error));
            self.config_error.set_revealed(true);
        } else {
            let message = match error {
                "pane is stopped or missing" => "This terminal session is no longer running.",
                other => other,
            };
            self.toasts.add_toast(adw::Toast::new(message));
        }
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
    fn reorder_failed(self: &Rc<Self>, error: &str) {
        self.sidebar.record_visible_order();
        self.select(Selection::Keep);
        self.error(error);
    }

    pub(super) fn reorder_workspaces(self: &Rc<Self>, workspaces: Vec<String>) {
        if let Err(e) = self.session.send(Request::ReorderWorkspaces { workspaces }) {
            self.reorder_failed(&e.to_string());
        }
    }
    pub(super) fn request(&self, request: Request) {
        if let Err(e) = self.session.send(request) {
            self.error(&e.to_string());
        }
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
        match name {
            "find" => self.find.open(self),
            "find_next" => self.find.step(1),
            "find_previous" => self.find.step(-1),
            "settings" => {
                if let Some(window) = self.view.root().and_downcast::<adw::ApplicationWindow>() {
                    let weak = Rc::downgrade(self);
                    if let Err(e) = crate::settings::open(
                        &window,
                        &self.workspace.borrow(),
                        self,
                        move |cfg, warm| {
                            if let Some(d) = weak.upgrade() {
                                d.apply_config(cfg, warm);
                            }
                        },
                    ) {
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
                        Ok(()) => self.preview(None),
                        Err(e) => self.error(&e.to_string()),
                    }
                }
            }
            "open_workspace" => {
                crate::creation::open_directory(self, self.current_endpoint());
            }
            "new_workspace" => {
                crate::creation::begin(
                    self,
                    "~",
                    Request::NewWorkspace {
                        path: String::new(),
                    },
                );
            }
            "new_worktree" => crate::creation::new_worktree(self),
            "open_worktree" => crate::creation::open_worktree(self),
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
    pub(super) fn pane_action(self: &Rc<Self>, id: &str, name: &str) {
        if self.starting.get() || self.removing.borrow().contains(&*self.workspace.borrow()) {
            return;
        }
        if self
            .layout
            .borrow()
            .workspaces
            .iter()
            .filter_map(crate::coordinator::pane)
            .any(|coord| coord == id)
            && name != "close_pane"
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
            match self.session.send(Request::Split {
                pane: pane.clone(),
                vertical,
            }) {
                Ok(()) => self.preview(Some((&pane, vertical))),
                Err(e) => self.error(&e.to_string()),
            }
        }
    }

    fn preview(&self, split: Option<(&str, bool)>) {
        if self.starting.get() {
            return;
        }
        let waiting = gtk::Box::builder()
            .orientation(Orientation::Vertical)
            .spacing(8)
            .valign(gtk::Align::Center)
            .halign(gtk::Align::Center)
            .focusable(true)
            .build();
        let spinner = gtk::Spinner::new();
        spinner.start();
        waiting.append(&spinner);
        waiting.append(&gtk::Label::new(Some("Starting terminal")));
        let placeholder = gtk::Box::new(Orientation::Vertical, 0);
        placeholder.add_css_class("jam-pane");
        placeholder.set_overflow(gtk::Overflow::Hidden);
        let title = gtk::Label::builder().label("Terminal").xalign(0.).build();
        title.add_css_class("jam-pane-header");
        placeholder.append(&title);
        waiting.set_vexpand(true);
        placeholder.append(&waiting);
        if let Some((id, vertical)) = split {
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
            track_divider(&split, &tab_id, &self.session);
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
            let labels = self.tab_buttons.borrow();
            let title = (1..)
                .map(|n| format!("Tab {n}"))
                .find(|name| !labels.iter().any(|(_, s, _)| s == name))
                .unwrap();
            let button = gtk::Button::with_label(&title);
            button.set_sensitive(false);
            self.tabs.append(&button);
            self.pending_tab.replace(Some(button));
            self.view.set_content(Some(&placeholder));
        }
        self.starting.set(true);
        waiting.grab_focus();
    }
    fn end_preview(&self) {
        if self.starting.replace(false) {
            self.rendered.take();
            if let Some(pending) = self.pending_tab.take() {
                self.tabs.remove(&pending);
            }
        }
    }
    pub(super) fn binding_label(&self, command: &str) -> String {
        self.session
            .config
            .borrow()
            .bindings
            .get(command)
            .map(|v| v.join(", "))
            .unwrap_or_default()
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
        let Some(w) = layout.workspaces.iter().find(|w| &w.id == &*current) else {
            return false;
        };
        if self.starting.get() || self.removing.borrow().contains(&w.id) {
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
                    layout.workspaces.first()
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
            let button = gtk::Button::with_label("New Workspace");
            button.set_action_name(Some("win.new_workspace"));
            button.set_halign(gtk::Align::Center);
            button.set_valign(gtk::Align::Center);
            self.view.set_content(Some(&button));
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
        if self.removing.borrow().contains(&w.id) {
            self.rendered.take();
            self.update_strip(None);
            let page = adw::StatusPage::builder()
                .title("Closing workspace")
                .description(&w.name)
                .build();
            self.view.set_content(Some(&page));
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
                .or_else(|| w.tabs.first())
        });
        self.tab
            .replace(tab.map(|t| t.id.clone()).unwrap_or_default());
        self.update_strip(Some(w));
        let focused = self
            .focus
            .borrow()
            .get(&*self.tab.borrow())
            .cloned()
            .or_else(|| coordinator.as_ref().map(|t| t.id.clone()))
            .or_else(|| w.active_pane.clone());
        self.pane_status(focused.as_deref());
        self.focus.borrow_mut().retain(|id, _| {
            layout.workspaces.iter().any(|ws| {
                crate::coordinator::pane(ws) == Some(id.as_str())
                    || ws.tabs.iter().any(|t| &t.id == id)
            })
        });
        let Some(t) = tab else {
            self.rendered.take();
            self.view
                .set_content(Some(&gtk::Label::new(Some("No open terminal"))));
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
        let mut recovering = self.recovering_shells.borrow_mut();
        recovering.retain(|id| layout.panes.iter().any(|p| &p.id == id && p.exited));
        for pane in &layout.panes {
            // A restored layout has no live PTY generation. A shell the user
            // exited in this daemon still has one and stays stopped.
            if pane.exited
                && pane.session_generation.is_none()
                && pane.agent_role.is_none()
                && pane.agent_provider.is_none()
                && t.root.contains(&pane.id)
                && self.sidebar.connected(jam_client::endpoint::of(&pane.id))
                && recovering.insert(pane.id.clone())
            {
                self.request(Request::Restart {
                    pane: pane.id.clone(),
                });
            }
        }
        drop(recovering);
        let stopped: Vec<_> = layout
            .panes
            .iter()
            .filter(|p| (p.exited || p.status == "recovery_failed") && t.root.contains(&p.id))
            .map(|p| p.id.clone())
            .collect();
        if *self.stopped.borrow() != stopped {
            self.stopped.replace(stopped);
            self.rendered.take();
        }
        for pane in &layout.panes {
            if let Some(card) = self.cards.borrow().get(&pane.id) {
                card.update(self, pane);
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
            self.error(&e.to_string());
            return;
        }
        self.rendered.replace(Some((t.id.clone(), t.root.clone())));
        self.find.set_scope(self.visible_panes());
    }

    fn update_strip(self: &Rc<Self>, workspace: Option<&Workspace>) {
        let tabs = workspace.map_or(&[][..], |w| w.tabs.as_slice());
        self.tabs
            .set_visible(tabs.iter().any(|t| t.root != Node::Empty));
        let mut buttons = self.tab_buttons.borrow_mut();
        let next_workspace = workspace.map_or("", |w| w.id.as_str());
        let same_workspace = self.strip_workspace.borrow().as_str() == next_workspace;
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
                        crate::chip::retire(&self.tabs, slot);
                    } else {
                        self.tabs.remove(&slot);
                    }
                }
                false
            });
            for tab in tabs {
                let item = if let Some(index) = retained.iter().position(|(id, _, _)| id == &tab.id)
                {
                    retained.remove(index)
                } else {
                    let button = crate::tabs::append(&self.tabs, self, tab, same_workspace);
                    let slot = button.ancestor(gtk::Revealer::static_type()).unwrap();
                    let previous = buttons
                        .last()
                        .and_then(|(_, _, b)| b.ancestor(gtk::Revealer::static_type()));
                    self.tabs.reorder_child_after(&slot, previous.as_ref());
                    (tab.id.clone(), tab.name.clone(), button)
                };
                buttons.push(item);
            }
            // On an explicit reorder, retiring slots keep their positions until they collapse.
            let order: Vec<_> =
                std::iter::successors(self.tabs.first_child(), |c| c.next_sibling())
                    .filter(|c| c.is_sensitive())
                    .collect();
            let desired: Vec<_> = buttons
                .iter()
                .filter_map(|(_, _, b)| b.ancestor(gtk::Revealer::static_type()))
                .collect();
            if order != desired {
                let mut previous = None;
                for slot in desired {
                    self.tabs.reorder_child_after(&slot, previous.as_ref());
                    previous = Some(slot);
                }
            }
        }
        let selected = self.tab.borrow();
        for ((id, name, button), tab) in buttons.iter_mut().zip(tabs) {
            self.tints.apply(button, tab.tint.as_deref());
            if name != &tab.name {
                if let Some(label) = button
                    .child()
                    .and_then(|c| c.last_child())
                    .and_downcast::<gtk::Label>()
                {
                    label.set_text(&tab.name);
                }
                button.set_tooltip_text(Some(&tab.name));
                button.update_property(&[gtk::accessible::Property::Label(&tab.name)]);
                name.clone_from(&tab.name);
            }
            if let Some(indicator) = button
                .child()
                .and_then(|c| c.first_child())
                .and_downcast::<gtk::Stack>()
            {
                crate::activity::update(
                    &indicator,
                    crate::activity::Status::tab(tab, &self.layout.borrow()),
                );
            }
            if id == &*selected && !button.has_css_class("raised") {
                button.remove_css_class("flat");
                button.add_css_class("raised");
                crate::tabs::reveal(button, &self.tabs);
            } else if id != &*selected && !button.has_css_class("flat") {
                button.remove_css_class("raised");
                button.add_css_class("flat");
            }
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
                        &self.stopped.borrow(),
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
        hidden.retain(|(key, _)| state.panes.iter().any(|p| &p.id == key));
        let stopped = self.stopped.borrow();
        for (key, pane) in panes.extract_if(|key, _| !ids.contains(key) || stopped.contains(key)) {
            if state.panes.iter().any(|p| p.id == key && !p.exited) {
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
        let widget = build(&tab.root, &tab.id, self, &mut panes, &stopped)?;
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
            split.set_position((self.view.width() as f32 * 0.56) as i32);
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

fn build(
    root: &Node,
    tab: &str,
    desktop: &Rc<Desktop>,
    panes: &mut HashMap<String, TerminalPane>,
    stopped: &[String],
) -> anyhow::Result<gtk::Widget> {
    let session = &desktop.session;
    let content: gtk::Widget = match root {
        Node::Empty => {
            let empty = gtk::Box::new(Orientation::Horizontal, 0);
            crate::pane_card::dock_destination(
                &empty,
                desktop,
                jam_core::PaneDestination::Tab {
                    tab: tab.to_owned(),
                },
            );
            empty.upcast()
        }
        Node::Leaf(id) if stopped.contains(id) => {
            if let Some(pane) = desktop
                .layout
                .borrow()
                .panes
                .iter()
                .find(|p| &p.id == id && p.agent_role.is_some())
            {
                crate::coordinator::stopped(desktop, pane)
            } else {
                let page = adw::StatusPage::builder()
                    .title("Session stopped")
                    .description("Start a new shell to continue in this folder.")
                    .icon_name("media-playback-pause-symbolic")
                    .build();
                let restart = gtk::Button::with_label("Start Shell");
                restart.set_halign(gtk::Align::Center);
                let session = session.clone();
                let pane = id.clone();
                restart.connect_clicked(move |button| {
                    if let Err(error) = session.send(Request::Restart { pane: pane.clone() }) {
                        button.set_tooltip_text(Some(&error.to_string()));
                    }
                });
                page.set_child(Some(&restart));
                page.upcast()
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
            split.set_start_child(Some(&build(a, tab, desktop, panes, stopped)?));
            split.set_end_child(Some(&build(b, tab, desktop, panes, stopped)?));
            track_divider(&split, tab, session);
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
        let card = crate::pane_card::PaneCard::new(desktop, pane, &content);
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

fn track_divider(split: &gtk::Paned, tab: &str, session: &Session) {
    let initial = Cell::new(None);
    let session = session.clone();
    let tab = tab.to_owned();
    let events = gtk::EventControllerLegacy::new();
    events.set_propagation_phase(gtk::PropagationPhase::Capture);
    events.connect_event(glib::clone!(
        #[weak]
        split,
        #[upgrade_or]
        glib::Propagation::Proceed,
        move |_, event| {
            use gtk::gdk::EventType;
            match event.event_type() {
                EventType::ButtonPress | EventType::TouchBegin => {
                    initial.set(Some(split.position()))
                }
                EventType::ButtonRelease | EventType::TouchEnd => {
                    if initial
                        .take()
                        .is_some_and(|start| start != split.position())
                    {
                        let extent = if split.orientation() == Orientation::Vertical {
                            split.height()
                        } else {
                            split.width()
                        };
                        if extent > 1 {
                            let ratio = (split.position() as f32 / extent as f32).clamp(0.1, 0.9);
                            if let Err(e) = session.send(Request::Ratio {
                                tab: tab.clone(),
                                path: divider_path(&split),
                                ratio,
                            }) {
                                split.set_tooltip_text(Some(&e.to_string()));
                            }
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
