//! An isolated, session-only rendering of Jam. The sample sidebar is never
//! connected to a Desktop and the pane cards have no command destination.
mod dialogs;
mod panel;
mod sample;
mod tabs;
mod workspaces;

use crate::{notifications::Notifications, pane_card::PaneCard, sidebar::Sidebar, usage::Usage};
use adw::prelude::*;
use dialogs::Dialog;
use gtk::{Orientation, glib};
use sample::{Options, REMOTE, REMOTE_TREE, TREES};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

/// Keep the session rooted so its terminal widgets survive the preview. Only
/// the visible page receives window allocations, focus and pointer events.
pub(super) fn host(window: &adw::ApplicationWindow, session: &impl IsA<gtk::Widget>) -> gtk::Stack {
    let pages = gtk::Stack::builder()
        .hhomogeneous(false)
        .vhomogeneous(false)
        .transition_type(gtk::StackTransitionType::Crossfade)
        .transition_duration(180)
        .build();
    pages.add_named(session, Some("session"));
    pages.connect_transition_running_notify(|pages| {
        if !pages.is_transition_running()
            && !active(pages)
            && let Some(preview) = pages.child_by_name("preview")
        {
            pages.remove(&preview);
        }
    });
    // This runs before the normal window-placement handler.
    window.connect_close_request(glib::clone!(
        #[weak]
        pages,
        #[upgrade_or]
        glib::Propagation::Proceed,
        move |_| active(&pages).into()
    ));
    pages
}

pub(super) fn active(pages: &gtk::Stack) -> bool {
    pages.visible_child_name().as_deref() == Some("preview")
}

pub(super) fn open(pages: &gtk::Stack, restore_focus: impl Fn() + 'static) {
    if pages.child_by_name("preview").is_some() {
        return;
    }
    let (content, scene) = Scene::new(glib::clone!(
        #[weak]
        pages,
        move || {
            pages.set_visible_child_name("session");
            if !pages.is_transition_running()
                && let Some(preview) = pages.child_by_name("preview")
            {
                pages.remove(&preview);
            }
            restore_focus();
        }
    ));
    let overlay = gtk::Overlay::new();
    overlay.set_child(Some(&content));
    panel::install(&overlay, &scene);
    pages.add_named(&overlay, Some("preview"));
    pages.set_visible_child(&overlay);
}

type ControlRule = Box<dyn Fn(Options)>;

struct Scene {
    rules: RefCell<Vec<ControlRule>>,
    dialogs: dialogs::Surface,
    chip: gtk::Button,
    tabs: tabs::Tabs,
    names: RefCell<std::collections::HashMap<String, String>>,
    parents: RefCell<std::collections::HashMap<String, Option<String>>>,
    offline: crate::machines::Unavailable,
    options: Cell<Options>,
    sidebar: Sidebar,
    columns: adw::OverlaySplitView,
    usage: Rc<Usage>,
    card: PaneCard,
    second: PaneCard,
    text: gtk::Label,
    contents: gtk::Stack,
    split: gtk::Paned,
    split_animation: Cell<Option<gtk::TickCallbackId>>,
    notices: Notifications,
}

impl Scene {
    fn new(exit_preview: impl Fn() + 'static) -> (gtk::Overlay, Rc<Self>) {
        let sidebar = Sidebar::new();
        let usage = Usage::new(vec!["claude".into(), "codex".into()]);
        sidebar.footer.prepend(&usage.view);
        sidebar.local.preview_actions();
        let header = crate::window::workspace_header(&sidebar.toggle);
        let settings =
            crate::window::toolbar_button("jam-settings-symbolic", "Settings", "debug.settings");
        let exit = gtk::Button::with_label("Exit UI Debug");
        exit.connect_clicked(move |_| exit_preview());
        let chip = crate::updates::upgrade_chip();
        chip.set_action_name(Some("debug.upgrade"));
        header.pack_end(&exit);
        header.pack_end(&settings);
        header.pack_end(&chip);
        let tabs = tabs::Tabs::new();
        header.pack_start(&tabs.strip.page);
        let view = adw::ToolbarView::new();
        view.add_top_bar(&header);

        let options = Options::default();
        let text = terminal();
        let contents = gtk::Stack::builder()
            .transition_type(gtk::StackTransitionType::Crossfade)
            .transition_duration(140)
            .build();
        contents.add_named(&text, Some("terminal"));
        let spinner = gtk::Spinner::builder()
            .spinning(true)
            .halign(gtk::Align::Center)
            .valign(gtk::Align::Center)
            .build();
        contents.add_named(&spinner, Some("starting"));
        for (key, title, caption, button) in [
            (
                "shell",
                "Session stopped",
                "Start a new shell to continue in this folder.",
                "Start Shell",
            ),
            (
                "coordinator",
                "Coordinator stopped",
                "Resume the saved conversation to continue.",
                "Resume",
            ),
            (
                "agent",
                "Agent stopped",
                "Resume the saved conversation to continue.",
                "Resume",
            ),
        ] {
            let (page, description, controls) = crate::coordinator::stopped_page(title);
            description.set_label(caption);
            controls.append(
                &gtk::Button::builder()
                    .label(button)
                    .action_name("debug.resume")
                    .build(),
            );
            if key == "coordinator" {
                controls.append(
                    &gtk::Button::builder()
                        .label("Recover Conversation…")
                        .action_name("debug.recovery")
                        .build(),
                );
            }
            contents.add_named(&page, Some(key));
        }
        let card = PaneCard::new(None, &options.pane(), contents.upcast_ref());

        let output = terminal();
        output.set_text("❯ cargo test\n\nrunning 3 tests\n\ntest result: ok.\n\n❯ ");
        let second = PaneCard::new(
            None,
            &options.split_shell(options.selected()),
            output.upcast_ref(),
        );

        second.view.set_visible(false);
        let split = gtk::Paned::builder()
            .orientation(Orientation::Horizontal)
            .start_child(&card.view)
            .end_child(&second.view)
            .resize_start_child(true)
            .resize_end_child(true)
            .margin_start(5)
            .margin_end(5)
            .margin_bottom(5)
            .css_classes(["jam-split"])
            .build();
        let offline = crate::machines::Unavailable::new("Build server");
        offline.on_reconnect(glib::clone!(
            #[weak]
            split,
            move || {
                let _ = split.activate_action("debug.reconnect", None);
            }
        ));
        let pages = gtk::Stack::builder()
            .transition_type(gtk::StackTransitionType::Crossfade)
            .transition_duration(180)
            .build();
        pages.add_named(&split, Some("panes"));
        pages.add_named(&offline.view, Some("offline"));
        view.set_content(Some(&pages));
        let detail = gtk::Overlay::new();
        detail.set_child(Some(&view));
        let size = gtk::DrawingArea::new();
        size.set_can_target(false);
        chip.set_tooltip_text(Some("Upgrade available"));
        chip.update_property(&[gtk::accessible::Property::Label("Upgrade available")]);
        size.connect_resize(glib::clone!(
            #[weak]
            chip,
            move |_, width, _| {
                if width < 620 {
                    chip.set_icon_name("software-update-available-symbolic");
                } else {
                    chip.set_label(if width < 710 {
                        "Upgrade"
                    } else {
                        "Upgrade available"
                    });
                }
            }
        ));
        detail.add_overlay(&size);
        let notices = Notifications::install(None, &detail, &size);
        let columns = adw::OverlaySplitView::builder()
            .sidebar(&sidebar.view)
            .content(&detail)
            .min_sidebar_width(196.)
            .sidebar_width_fraction(1.)
            .sidebar_width_unit(adw::LengthUnit::Px)
            .build();
        sidebar.bind_toggle(&columns);
        let content = gtk::Overlay::new();
        content.set_child(Some(&columns));
        let scene = Rc::new(Self {
            dialogs: dialogs::Surface::new(&content),
            chip,
            tabs,
            names: Default::default(),
            parents: Default::default(),
            offline,
            rules: RefCell::default(),
            options: Cell::new(options),
            sidebar,
            usage,
            card,
            second,
            text,
            contents,
            split,
            split_animation: Cell::new(None),
            notices,
            columns: columns.clone(),
        });
        scene.connect(&content);
        scene.render();
        (content, scene)
    }

    fn connect(self: &Rc<Self>, content: &gtk::Overlay) {
        use gtk::gio;
        self.bind_popovers(content);
        self.bind_workspace_menu();
        for (view, second) in [(&self.card.view, false), (&self.second.view, true)] {
            let click = gtk::GestureClick::new();
            click.set_propagation_phase(gtk::PropagationPhase::Capture);
            click.connect_pressed(glib::clone!(
                #[weak(rename_to=scene)]
                self,
                move |_, _, _, _| scene.change(|o| o.second_focused = second)
            ));
            view.add_controller(click);
        }
        let sample = gio::SimpleActionGroup::new();
        let win = gio::SimpleActionGroup::new();
        for (name, dialog) in [
            ("settings", Dialog::Settings),
            ("dismiss", Dialog::None),
            ("recovery", Dialog::Recovery),
            ("inspect", Dialog::Inspect),
            ("progress", Dialog::Progress),
            ("new_workspace", Dialog::Workspace),
            ("add_remote", Dialog::AddMachine),
        ] {
            let action = gio::SimpleAction::new(name, None);
            action.connect_activate(glib::clone!(
                #[weak(rename_to=scene)]
                self,
                move |_, _| if dialog.popover() {
                    scene.toggle(dialog);
                } else {
                    scene.show(dialog);
                }
            ));
            if matches!(name, "new_workspace" | "add_remote") {
                win.add_action(&action);
            } else {
                sample.add_action(&action);
            }
        }
        for name in [
            "split_right",
            "split_down",
            "close_pane",
            "resume",
            "reconnect",
            "upgrade",
        ] {
            let action = gio::SimpleAction::new(name, None);
            action.connect_activate(glib::clone!(
                #[weak(rename_to=scene)]
                self,
                move |_, _| {
                    match name {
                        "resume" => scene.change(|o| o.status = "Working"),
                        "reconnect" => scene.change(|o| o.remote = "Connected"),
                        "upgrade" => scene.upgrade("Downloading"),
                        "split_right" | "split_down" => scene.change(|o| {
                            o.split = true;
                            o.vertical = name == "split_down";
                        }),
                        "close_pane" if scene.options.get().tree == "Coordinator" => {
                            scene.show(Dialog::CloseCoordinator)
                        }
                        "close_pane" => scene.close_sample_pane(),
                        _ => {}
                    }
                }
            ));
            sample.add_action(&action);
        }
        let menu = gio::SimpleAction::new(
            "machine_menu",
            Some(&<(bool, f64, f64)>::static_variant_type()),
        );
        menu.connect_activate(glib::clone!(
            #[weak(rename_to=scene)]
            self,
            move |_, value| {
                if let Some((local, x, y)) = value.and_then(|v| v.get::<(bool, f64, f64)>()) {
                    scene.machine_menu(if local { "" } else { REMOTE }, Some((x, y)));
                }
            }
        ));
        sample.add_action(&menu);
        let rename = gio::SimpleAction::new("rename_workspace", Some(glib::VariantTy::STRING));
        rename.connect_activate(glib::clone!(
            #[weak(rename_to=scene)]
            self,
            move |_, value| {
                let Some(id) = value.and_then(|v| v.str()).map(str::to_owned) else {
                    return;
                };
                scene.sidebar.preview_rename(
                    &id,
                    glib::clone!(
                        #[weak]
                        scene,
                        #[strong]
                        id,
                        move |name| {
                            if name.is_empty() {
                                scene.names.borrow_mut().remove(&id);
                            } else {
                                scene.names.borrow_mut().insert(id.clone(), name.to_owned());
                            }
                            glib::idle_add_local_once(glib::clone!(
                                #[weak]
                                scene,
                                move || scene.render()
                            ));
                        }
                    ),
                );
            }
        ));
        sample.add_action(&rename);
        self.bind_tabs(&win);
        content.insert_action_group("win", Some(&win));
        content.insert_action_group("debug", Some(&sample));
        let keys = gtk::EventControllerKey::new();
        keys.connect_key_pressed(glib::clone!(
            #[weak(rename_to=scene)]
            self,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_, key, _, _| {
                if key == gtk::gdk::Key::Escape {
                    scene.show(Dialog::None);
                    return glib::Propagation::Stop;
                }
                glib::Propagation::Proceed
            }
        ));
        content.add_controller(keys);
        self.usage.on_preview_details(glib::clone!(
            #[weak(rename_to=scene)]
            self,
            move |provider| {
                scene.toggle(if provider == jam_core::usage::Provider::Claude {
                    Dialog::Claude
                } else {
                    Dialog::Codex
                });
            }
        ));
        self.sidebar.on_preview_select(glib::clone!(
            #[weak(rename_to=scene)]
            self,
            move |id| scene.change(|o| {
                o.tree = match id {
                    "jam" => "jam",
                    "coordinator" => "Coordinator",
                    REMOTE_TREE => "release",
                    _ => TREES.into_iter().find(|tree| *tree == id).unwrap_or(o.tree),
                }
            })
        ));
    }

    fn change(self: &Rc<Self>, edit: impl FnOnce(&mut Options)) {
        let mut next = self.options.get();
        edit(&mut next);
        if next.tree != self.options.get().tree {
            if next.tree == "Coordinator" {
                next.coordinator = true;
            }
            if next.tree == "release" && next.remote == "Hidden" {
                next.remote = "Connected";
            }
        }
        next.normalize();
        self.tabs.switch_tree(self.options.get(), &mut next);
        if next.tree == "Coordinator" {
            next.split = false;
        }
        next.second_focused &= next.split;
        let old = self.options.replace(next);
        if old == next {
            return;
        }
        if old.vertical != next.vertical || old.split != next.split {
            self.split.set_orientation(if next.vertical {
                Orientation::Vertical
            } else {
                Orientation::Horizontal
            });
            self.show_split(next.split);
        }
        self.render();
        self.update_dialog(old, next);
    }

    fn show_split(&self, open: bool) {
        if let Some(tick) = self.split_animation.take() {
            tick.remove();
        }
        let split = &self.split;
        let second = split.end_child().unwrap();
        let width = if split.orientation() == Orientation::Vertical {
            split.height()
        } else {
            split.width()
        };
        let from = if second.get_visible() {
            split.position()
        } else {
            width
        };
        second.set_visible(true);
        let to = if open { width / 2 } else { width };
        let duration = if split.is_mapped() { 200 } else { 0 };
        self.split_animation.set(crate::motion::animate_cancellable(
            split,
            duration,
            glib::clone!(
                #[weak]
                split,
                move |p| {
                    split.set_position(from + (f64::from(to - from) * p).round() as i32);
                    if p >= 1. && !open {
                        second.set_visible(false);
                    }
                }
            ),
        ));
    }

    fn render(self: &Rc<Self>) {
        let opts = self.options.get();
        for update in self.rules.borrow().iter() {
            update(opts);
        }
        self.chip.set_visible(opts.stage == "Available");
        let remote = opts.tree == "release";
        self.sidebar
            .preview_remote(REMOTE, (opts.remote != "Hidden").then_some(opts.remote));
        let disconnected = remote && !self.sidebar.connected(REMOTE);
        if let Some(pages) = self.split.parent().and_downcast::<gtk::Stack>() {
            pages.set_visible_child_name(if disconnected { "offline" } else { "panes" });
        }
        if disconnected {
            self.offline.update(opts.remote);
        }
        let pane = opts.pane();
        self.card.update(None, &pane);
        if opts.split {
            self.second.update(None, &opts.split_shell(opts.selected()));
        }
        for (view, second) in [(&self.card.view, false), (&self.second.view, true)] {
            if opts.second_focused == second {
                view.add_css_class("selected");
            } else {
                view.remove_css_class("selected");
            }
        }
        self.contents.set_visible_child_name(match opts.status {
            "Starting" => "starting",
            "Stopped" if opts.tree == "Coordinator" => "coordinator",
            "Stopped" if opts.agent == "Shell" => "shell",
            "Stopped" => "agent",
            _ => "terminal",
        });
        let mut state = self.sample_state(pane);
        self.sync_tabs(&mut state);
        self.text.set_label(&match opts.tree {
            "Coordinator" => "Claude · Coordinator\n\n› Review the worktree changes and assign follow-up tasks.\n\n  search    Working\n  sidebar   Blocked\n  docs      Done".to_owned(),
            "release" if opts.agent == "Shell" => "demo@build:~/Projects/release $ ".into(),
            "release" => "demo@build:~/Projects/release $ git status\nOn branch main\n\nNothing to commit, working tree clean.\n\ndemo@build:~/Projects/release $ ".to_owned(),
            _ if opts.agent == "Shell" => "❯ ".into(),
            tree => format!("❯ git status\nOn branch {}\n\n❯ cargo build\n   Compiling jam-core\n   Compiling jam-render\n    Finished dev profile\n\n❯ ", if tree=="jam" {"main".to_owned()} else {format!("feature/{tree}")}),
        });
        self.columns.set_max_sidebar_width(opts.width.into());
        self.sidebar.sync(&state, opts.selected(), &[]);
        for tree in TREES.into_iter().chain(["jam", REMOTE_TREE]) {
            let selected = tree == opts.selected();
            self.sidebar.preview_summary(
                tree,
                &if selected {
                    opts.summary()
                } else {
                    Default::default()
                },
            );
            self.sidebar.show_operation(
                tree,
                (selected && opts.operation).then_some("Creating workspace"),
            );
        }
        self.usage.update(
            "",
            if remote { "Build server" } else { "Local" },
            Some(opts.reports()),
        );
        if disconnected {
            self.usage.update("", "Build server", None);
        }
    }
}

fn terminal() -> gtk::Label {
    gtk::Label::builder()
        .xalign(0.)
        .yalign(0.)
        .css_classes(["monospace", "jam-sample-terminal"])
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .build()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_brand_tracks_focus_independently_of_activity() {
        use crate::activity::{Status, tab_provider};
        let opts = Options::default();
        let mut state = opts.state(opts.pane());
        let mut shell = opts.pane();
        shell.id = "shell".into();
        shell.agent_provider = None;
        state.panes.push(shell);
        let mut tab = state
            .workspaces
            .iter()
            .find(|w| w.id == opts.selected())
            .unwrap()
            .tabs[0]
            .clone();
        tab.root = jam_core::Node::Split {
            vertical: false,
            ratio: 0.5,
            a: Box::new(tab.root),
            b: Box::new(jam_core::Node::Leaf("shell".into())),
        };
        assert_eq!(tab_provider(&tab, &state, Some("search")), Some("codex"));
        assert_eq!(tab_provider(&tab, &state, Some("shell")), None);
        assert_eq!(tab_provider(&tab, &state, Some("missing")), None);
        assert_eq!(Status::tab(&tab, &state), Some(Status::Working));
    }

    fn descendant(
        root: &impl IsA<gtk::Widget>,
        matches: &impl Fn(&gtk::Widget) -> bool,
    ) -> Option<gtk::Widget> {
        std::iter::successors(root.first_child(), gtk::Widget::next_sibling).find_map(|child| {
            if matches(&child) {
                Some(child)
            } else {
                descendant(&child, matches)
            }
        })
    }

    #[gtk::test]
    fn workspace_menu_uses_clicked_sample_and_rejects_offline_rows() {
        adw::init().unwrap();
        let window = adw::ApplicationWindow::builder()
            .default_width(1200)
            .default_height(800)
            .build();
        let (columns, scene) = Scene::new(|| {});
        let overlay = gtk::Overlay::new();
        overlay.set_child(Some(&columns));
        window.set_content(Some(&overlay));
        window.present();
        let drain = || while glib::MainContext::default().iteration(false) {};
        drain();
        let row = |id: &str| {
            descendant(&scene.sidebar.view, &|w| {
                w.is::<gtk::ListBoxRow>() && w.widget_name() == id
            })
            .and_downcast::<gtk::ListBoxRow>()
            .unwrap()
        };
        assert!(!row("machine:sample-build").is_activatable());
        let target = row("sidebar");
        let list = target.parent().and_downcast::<gtk::ListBox>().unwrap();
        let context = list
            .observe_controllers()
            .snapshot()
            .into_iter()
            .filter_map(|controller| controller.downcast::<gtk::GestureClick>().ok())
            .find(|gesture| gesture.button() == 3)
            .unwrap();
        let open = |target: &gtk::ListBoxRow| {
            let y = f64::from(target.compute_bounds(&list).unwrap().y()) + 8.;
            context.emit_by_name::<()>("released", &[&1i32, &100f64, &y]);
            drain();
        };
        open(&target);
        let popup = overlay
            .last_child()
            .and_downcast::<gtk::PopoverMenu>()
            .unwrap();
        for name in [
            "Rename",
            "New Worktree…",
            "Open Worktree…",
            "Move to Workspace…",
            "Convert to Workspace",
            "Close Workspace",
            "Delete Checkout…",
        ] {
            assert!(
                descendant(&popup, &|w| w
                    .downcast_ref::<gtk::Label>()
                    .is_some_and(|l| l.text() == name))
                .is_some(),
                "missing {name}"
            );
        }
        popup
            .activate_action("tint.select", Some(&"#EAA45D".to_variant()))
            .unwrap();
        drain();
        assert!(target.has_css_class("jam-own-tint"));
        assert!(!row("search").has_css_class("jam-own-tint"));
        assert_eq!(scene.options.get().tree, "search");
        let remote = row(REMOTE_TREE);
        scene.change(|o| o.remote = "Offline");
        assert!(!remote.is_activatable() && !remote.is_selectable() && remote.can_target());
        list.emit_by_name::<()>("row-activated", &[&remote]);
        assert_eq!(scene.options.get().tree, "search");
        open(&remote);
        assert!(!overlay.last_child().unwrap().is::<gtk::PopoverMenu>());
        scene.change(|o| o.remote = "Connected");
        assert!(remote.is_activatable() && remote.is_selectable());
        list.emit_by_name::<()>("row-activated", &[&remote]);
        scene.change(|o| o.remote = "Updating…");
        assert_eq!(scene.options.get().tree, "release");
        assert!(!remote.is_activatable());
        window.destroy();
    }

    #[gtk::test]
    fn sample_controls_update_real_rows_without_a_session() {
        adw::init().unwrap();
        let window = adw::ApplicationWindow::builder().build();
        let (columns, scene) = Scene::new(|| {});
        assert!(!scene.split.end_child().unwrap().get_visible());
        let overlay = gtk::Overlay::new();
        overlay.set_child(Some(&columns));
        panel::install(&overlay, &scene);
        window.set_content(Some(&overlay));
        let controls = overlay.last_child().unwrap();
        assert!(controls.has_css_class("jam-debug-panel"));
        assert_eq!(
            scene.tabs.indicator().visible_child_name().as_deref(),
            Some("working")
        );
        scene.change(|o| o.tree = "docs");
        assert_eq!(scene.options.get().agent, "Claude");
        assert_eq!(scene.options.get().status, "Done");
        scene.change(|o| {
            o.progress = "Steps";
            o.status = "Blocked";
            o.links = 8;
            o.usage = "Login required";
            o.remote = "Offline";
            o.split = true;
            o.review = "GitLab";
            o.operation = true;
        });
        assert!(!scene.sidebar.connected(REMOTE));
        assert_eq!(
            scene.tabs.indicator().visible_child_name().as_deref(),
            Some("blocked")
        );
        assert!(scene.split.end_child().unwrap().get_visible());
        let symbol = scene
            .tabs
            .indicator()
            .parent()
            .unwrap()
            .next_sibling()
            .and_downcast::<gtk::Stack>()
            .unwrap();
        assert_eq!(symbol.tooltip_text().as_deref(), Some("Claude"));
        scene.change(|o| o.second_focused = true);
        assert_eq!(
            symbol
                .visible_child()
                .and_downcast::<gtk::Image>()
                .unwrap()
                .icon_name()
                .as_deref(),
            Some("utilities-terminal-symbolic")
        );
        assert_eq!(
            scene.tabs.indicator().visible_child_name().as_deref(),
            Some("blocked")
        );
        scene.change(|o| o.second_focused = false);
        assert_eq!(symbol.tooltip_text().as_deref(), Some("Claude"));
        assert_eq!(overlay.last_child().as_ref(), Some(&controls));
        let options = scene.options.get();
        let pane = options.pane();
        assert_eq!(pane.progress.len(), 2);
        assert_eq!(pane.links.len(), 8);
        assert!(options.reports()[0].display_error().is_some());
        assert_eq!(
            options.summary().review.unwrap().provider,
            jam_core::reviews::Provider::Gitlab
        );
        let state = options.state(pane);
        assert_eq!(
            state
                .workspaces
                .iter()
                .filter(|w| w.linked_checkout)
                .count(),
            3
        );
        scene.change(|o| {
            o.status = "Recovery paused";
            o.remote = "Hidden";
            o.coordinator = false;
            o.usage = "Hidden";
        });
        let options = scene.options.get();
        assert!(!scene.sidebar.known_endpoint(REMOTE));
        assert!(options.pane().links.is_empty());
        assert!(options.reports().is_empty());
        assert!(
            options.state(options.pane()).workspaces[0]
                .coordinator
                .is_none()
        );
        scene.change(|o| o.status = "Stopped");
        assert_eq!(
            scene.contents.visible_child_name().as_deref(),
            Some("agent")
        );
        scene.change(|o| o.agent = "Shell");
        assert_eq!(
            scene.contents.visible_child_name().as_deref(),
            Some("shell")
        );
        scene.change(|o| o.status = "Starting");
        assert_eq!(
            scene.contents.visible_child_name().as_deref(),
            Some("starting")
        );
        assert!(!scene.dialogs.blocks_input());
        // Exercise the same entry points that the sidebar, gear and pane use.
        scene.change(|o| *o = Options::default());
        for (selection, id) in [
            ("Coordinator", "coordinator"),
            ("release", REMOTE_TREE),
            ("jam", "jam"),
        ] {
            scene.change(|o| o.tree = selection);
            let opts = scene.options.get();
            let pane = opts.pane();
            assert_eq!(pane.id, id);
            assert!(opts.state(pane).panes.iter().any(|p| p.id == id));
            assert_eq!(opts.selected(), id);
        }
        scene.change(|o| {
            o.tree = "release";
            o.remote = "Offline";
        });
        assert_eq!(
            scene
                .split
                .parent()
                .and_downcast::<gtk::Stack>()
                .unwrap()
                .visible_child_name()
                .as_deref(),
            Some("offline")
        );
        columns.activate_action("debug.reconnect", None).unwrap();
        assert_eq!(scene.options.get().remote, "Connected");
        scene.change(|o| o.remote = "Hidden");
        assert_eq!(scene.options.get().tree, "search");
        columns.activate_action("win.new_tab", None).unwrap();
        assert!(!scene.dialogs.blocks_input());
        assert_eq!(scene.tabs.active_name(), "Tab 1");
        assert_eq!(scene.options.get().agent, "Shell");
        scene.change(|o| o.tree = "sidebar");
        assert_eq!(scene.options.get().agent, "Claude");
        assert_eq!(scene.options.get().status, "Blocked");
        scene.change(|o| o.tree = "jam");
        scene.change(|o| o.tree = "search");
        assert_eq!(scene.tabs.active_name(), "Tab 1");
        scene.tabs.first_button().emit_clicked();
        assert_eq!(scene.tabs.active_name(), "Development");
        assert_eq!(scene.options.get().agent, "Codex");
        columns.activate_action("debug.settings", None).unwrap();
        assert!(scene.dialogs.blocks_input());
        for &(_, dialogs) in Dialog::groups() {
            for &(_, dialog) in dialogs {
                scene.show(dialog);
                assert_eq!(
                    scene.dialogs.blocks_input(),
                    !dialog.popover()
                        && !matches!(dialog, Dialog::Machine | Dialog::Local | Dialog::Links),
                    "{dialog:?}"
                );
                assert_eq!(overlay.last_child().as_ref(), Some(&controls));
            }
        }
        for state in [
            "Loading",
            "Saving",
            "Conflict",
            "Save error",
            "Invalid template",
            "Models loading",
            "Models failed",
            "No agents",
            "Normal",
        ] {
            scene.change(|o| o.settings_state = state);
            assert!(scene.dialogs.blocks_input());
        }
        for state in [
            "Meters",
            "Checking",
            "Login required",
            "Expired login",
            "Unknown account",
            "No limits",
            "Stale",
            "Rate limited",
            "Error",
        ] {
            scene.change(|o| {
                o.usage = state;
                o.provider = "Both";
            });
            let reports = scene.options.get().reports();
            assert_eq!(reports.len(), 2);
            assert_ne!(reports[0].provider, reports[1].provider);
            scene.show(Dialog::Claude);
            scene.show(Dialog::Codex);
        }
        fn checked(widget: &gtk::Widget) -> usize {
            usize::from(widget.has_css_class("jam-stage-check") && widget.get_visible())
                + std::iter::successors(widget.first_child(), gtk::Widget::next_sibling)
                    .map(|w| checked(&w))
                    .sum::<usize>()
        }
        for stage in dialogs::STAGES {
            scene.upgrade(stage);
            assert_eq!(scene.options.get().stage, *stage);
            assert_eq!(checked(&controls), 1);
            assert_eq!(overlay.last_child().as_ref(), Some(&controls));
        }
        scene.show(Dialog::None);
        assert!(!scene.dialogs.blocks_input());
        let weak = Rc::downgrade(&scene);
        window.destroy();
        drop((controls, scene, columns, overlay, window));
        while glib::MainContext::default().iteration(false) {}
        assert!(weak.upgrade().is_none());
    }
}
