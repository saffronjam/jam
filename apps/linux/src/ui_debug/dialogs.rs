//! Mock actions only. Native popovers and adw::Dialog live above a window's
//! overlay, so present the samples inside the scene, below the movable panel.
use super::{Options, Scene};
use crate::usage::text;
use adw::prelude::*;
use gtk::{Orientation, glib};
use std::{cell::Cell, rc::Rc};

pub(super) const STAGES: &[&str] = &[
    "Idle",
    "Checking",
    "Up to date",
    "Available",
    "Required",
    "Staging",
    "Downloading",
    "Verifying",
    "Ready",
    "Applying",
    "Complete",
    "Error",
    "Interrupted",
    "Recovery",
    "Recovering",
    "Recovered",
];

#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Dialog {
    None,
    Settings,
    Upgrade,
    Usage,
    Claude,
    Codex,
    Reset,
    Resetting,
    ResetError,
    ResetDone,
    ResetUsed,
    Local,
    Machine,
    AddMachine,
    EditMachine,
    Inspect,
    Trust,
    Password,
    Restart,
    ServerUpdate,
    Takeover,
    RemoveMachine,
    Persistence,
    Recovery,
    CloseCoordinator,
    Integrations,
    Progress,
    Links,
    Workspace,
    Folder,
    Worktree,
    OpenTree,
    Move,
    RenameLink,
    CloseWorkspace,
    CloseGroup,
    Delete,
    Force,
    Palette,
    Find,
    File,
    Tint,
    CreationError,
}

type Group = (&'static str, &'static [(&'static str, Dialog)]);
impl Dialog {
    pub(super) fn popover(self) -> bool {
        use Dialog::*;
        matches!(
            self,
            Usage
                | Claude
                | Codex
                | Reset
                | Resetting
                | ResetError
                | ResetDone
                | ResetUsed
                | Progress
        )
    }
    pub fn groups() -> &'static [Group] {
        use Dialog::*;
        &[
            (
                "Usage",
                &[
                    ("Usage details", Usage),
                    ("Confirm reset", Reset),
                    ("Reset in progress", Resetting),
                    ("Reset failed", ResetError),
                    ("Reset complete", ResetDone),
                    ("Reset already used", ResetUsed),
                ],
            ),
            (
                "Machines",
                &[
                    ("Local menu", Local),
                    ("Build server menu", Machine),
                    ("Add machine", AddMachine),
                    ("Edit machine", EditMachine),
                    ("SSH inspection", Inspect),
                    ("Trust host key", Trust),
                    ("SSH password", Password),
                    ("Persistence warning", Persistence),
                    ("Update server", ServerUpdate),
                    ("Restart server", Restart),
                    ("Take over server", Takeover),
                    ("Remove machine", RemoveMachine),
                ],
            ),
            (
                "Agents",
                &[
                    ("Agent integrations", Integrations),
                    ("Coordinator recovery", Recovery),
                    ("Close coordinator", CloseCoordinator),
                ],
            ),
            (
                "Workspaces",
                &[
                    ("New workspace", Workspace),
                    ("Open folder", Folder),
                    ("New worktree", Worktree),
                    ("Open worktree", OpenTree),
                    ("Move worktree", Move),
                    ("Creation failed", CreationError),
                    ("Choose tint", Tint),
                    ("Close workspace", CloseWorkspace),
                    ("Close project", CloseGroup),
                    ("Delete checkout", Delete),
                    ("Force delete checkout", Force),
                ],
            ),
            (
                "Tools",
                &[
                    ("Command palette", Palette),
                    ("Find in history", Find),
                    ("Progress details", Progress),
                    ("Preview links", Links),
                    ("Rename link", RenameLink),
                    ("File preview", File),
                ],
            ),
        ]
    }
}

pub(super) struct Surface {
    current: Cell<Dialog>,
    pub(super) local: Cell<bool>,
    shade: gtk::Revealer,
    reveal: gtk::Revealer,
    card: gtk::Box,
    page: Rc<Cell<&'static str>>,
    anchor: glib::WeakRef<gtk::Widget>,
    tip: gtk::DrawingArea,
}
impl Surface {
    pub(super) fn modal_width(&self) -> Option<i32> {
        self.blocks_input().then(|| {
            if self.current.get() == Dialog::Settings {
                crate::settings::EDITOR_WIDTH
            } else {
                self.card.measure(Orientation::Horizontal, -1).1
            }
        })
    }

    pub(super) fn blocks_input(&self) -> bool {
        self.shade.can_target()
    }
    pub fn new(overlay: &gtk::Overlay) -> Self {
        let card = gtk::Box::builder()
            .orientation(Orientation::Vertical)
            .focusable(true)
            .css_classes(["jam-debug-sheet"])
            .overflow(gtk::Overflow::Hidden)
            .build();
        // Keep the entire window as the centering reference. Only the scrim
        // stops at the toolbar, so Exit UI Debug remains accessible.
        let layer = |child: &gtk::Box| {
            let reveal = gtk::Revealer::builder()
                .transition_type(gtk::RevealerTransitionType::Crossfade)
                .transition_duration(180)
                .can_target(false)
                .can_focus(false)
                .child(child)
                .build();
            overlay.add_overlay(&reveal);
            reveal
        };
        let shade = layer(&gtk::Box::builder().css_classes(["jam-debug-shade"]).build());
        shade.set_margin_top(46);
        let reveal = layer(&card);
        reveal.set_overflow(gtk::Overflow::Visible);
        reveal.set_halign(gtk::Align::Center);
        reveal.set_valign(gtk::Align::Center);
        let tip = gtk::DrawingArea::builder()
            .can_target(false)
            .visible(false)
            .build();
        tip.set_draw_func(|widget, cr, width, _| {
            if width == 26 {
                cr.translate(13., 10.);
                cr.rotate(std::f64::consts::FRAC_PI_2);
            } else {
                cr.translate(10., 13.);
            }
            crate::usage::paint_tip(widget.upcast_ref(), cr);
        });
        overlay.add_overlay(&tip);
        Self {
            tip,
            current: Cell::new(Dialog::None),
            local: Cell::new(false),
            shade,
            reveal,
            card,
            page: Rc::new(Cell::new("General")),
            anchor: Default::default(),
        }
    }
}

// Use the real editor size whenever it fits. Leave the toolbar and a
// symmetric inset free as the window shrinks. The editor scrolls internally.
fn settings_bounds(width: i32, height: i32) -> gtk::gdk::Rectangle {
    let w = (width - 48).clamp(1, crate::settings::EDITOR_WIDTH);
    let h = (height - 108).clamp(1, crate::settings::EDITOR_HEIGHT);
    gtk::gdk::Rectangle::new((width - w) / 2, (height - h) / 2, w, h)
}

impl Scene {
    pub(super) fn bind_popovers(self: &Rc<Self>, overlay: &gtk::Overlay) {
        // The panel is a sibling of this overlay, so adjusting it leaves the
        // live details open. A native popup surface would grab its input.
        overlay.connect_get_child_position(glib::clone!(
            #[weak(rename_to=scene)]
            self,
            #[upgrade_or]
            None,
            move |overlay, child| {
                let s = &scene.dialogs;
                if child == s.tip.upcast_ref::<gtk::Widget>() {
                    let rect = s.anchor.upgrade()?.compute_bounds(overlay)?;
                    let bounds = s.reveal.compute_bounds(overlay)?;
                    let (x, y) = (bounds.x().round() as i32, bounds.y().round() as i32);
                    return Some(if s.current.get() == Dialog::Progress {
                        let center = (rect.x() + rect.width() / 2.).round() as i32;
                        gtk::gdk::Rectangle::new(center - 13, y - 10, 26, 13)
                    } else {
                        let inset = 24.min(s.reveal.height() / 2);
                        let center = (rect.y() + rect.height() / 2.).round() as i32;
                        gtk::gdk::Rectangle::new(
                            x - 10,
                            center.clamp(y + inset, y + s.reveal.height() - inset) - 13,
                            13,
                            26,
                        )
                    });
                }
                if child != s.reveal.upcast_ref::<gtk::Widget>() {
                    return None;
                }
                if s.current.get() == Dialog::Settings {
                    return Some(settings_bounds(overlay.width(), overlay.height()));
                }
                let rect = s.anchor.upgrade()?.compute_bounds(overlay)?;
                let width = child.measure(Orientation::Horizontal, -1).1;
                let height = child
                    .measure(Orientation::Vertical, width)
                    .1
                    .min(overlay.height() - 16);
                let (x, y) = if s.current.get() == Dialog::Progress {
                    (
                        rect.x() + (rect.width() - width as f32) / 2.,
                        rect.y() + rect.height() + 10.,
                    )
                } else {
                    (
                        rect.x() + rect.width() + 12.,
                        rect.y() + (rect.height() - height as f32) / 2.,
                    )
                };
                Some(gtk::gdk::Rectangle::new(
                    (x.round() as i32).clamp(8, (overlay.width() - width - 8).max(8)),
                    (y.round() as i32).clamp(8, (overlay.height() - height - 8).max(8)),
                    width,
                    height,
                ))
            }
        ));
        let click = gtk::GestureClick::new();
        click.set_button(0);
        click.set_propagation_phase(gtk::PropagationPhase::Capture);
        click.connect_pressed(glib::clone!(
            #[weak(rename_to=scene)]
            self,
            #[weak]
            overlay,
            move |_, _, x, y| {
                let s = &scene.dialogs;
                if !s.current.get().popover() {
                    return;
                }
                let point = gtk::graphene::Point::new(x as f32, y as f32);
                if !s
                    .card
                    .compute_bounds(&overlay)
                    .is_some_and(|r| r.contains_point(&point))
                    && !s
                        .anchor
                        .upgrade()
                        .and_then(|a| a.compute_bounds(&overlay))
                        .is_some_and(|r| r.contains_point(&point))
                {
                    scene.show(Dialog::None);
                }
            }
        ));
        overlay.add_controller(click);
    }

    pub(super) fn toggle(self: &Rc<Self>, dialog: Dialog) {
        self.show(if self.dialogs.current.get() == dialog {
            Dialog::None
        } else {
            dialog
        });
    }

    pub(super) fn machine_menu(self: &Rc<Self>, endpoint: &'static str, point: Option<(f64, f64)>) {
        use crate::machines::MenuAction::*;
        self.show(Dialog::None);
        let Some(machine) = self.sidebar.machine(endpoint) else {
            return;
        };
        let anchor = machine.menu_anchor();
        if !anchor.is_mapped() {
            return;
        }
        self.dialogs.local.set(endpoint.is_empty());
        let (x, y) = point.unwrap_or_else(|| {
            (
                f64::from(anchor.width()) / 2.,
                f64::from(anchor.height()) / 2.,
            )
        });
        machine.popup_menu(
            anchor,
            x,
            y,
            glib::clone!(
                #[weak(rename_to=scene)]
                self,
                move |action| match action {
                    Reconnect | CancelUpdate => scene.change(|o| o.remote = "Connected"),
                    Disconnect => scene.change(|o| o.remote = "Disconnected"),
                    Edit => scene.show(Dialog::EditMachine),
                    Remove => scene.show(Dialog::RemoveMachine),
                    Add => scene.show(Dialog::AddMachine),
                    Inspect => scene.show(Dialog::Inspect),
                    Update => scene.show(Dialog::ServerUpdate),
                    Restart => scene.show(Dialog::Restart),
                    Takeover => scene.show(Dialog::Takeover),
                    UpdateJam => scene.upgrade("Required"),
                }
            ),
        );
    }
    pub(super) fn show(self: &Rc<Self>, dialog: Dialog) {
        self.present(dialog, None);
    }

    pub(super) fn present(self: &Rc<Self>, dialog: Dialog, target: Option<&jam_core::Workspace>) {
        use Dialog::*;
        let s = &self.dialogs;
        if dialog == Links {
            self.show(None);
            self.change(|o| {
                if !o.running() {
                    o.status = "Working";
                }
                o.links = super::sample::LINKS.len() as i32;
            });
            glib::idle_add_local_once(glib::clone!(
                #[weak(rename_to=scene)]
                self,
                move || scene.card.show_links()
            ));
            return;
        }
        if matches!(dialog, Machine | Local) {
            let endpoint = if dialog == Local { "" } else { super::REMOTE };
            self.machine_menu(endpoint, Option::None);
            return;
        }
        s.current.set(dialog);
        s.tip.set_visible(dialog.popover());
        s.tip.queue_draw();
        let modal = dialog != None && !dialog.popover();
        if modal {
            s.card.add_css_class("modal");
            s.card.add_css_class("open");
            s.reveal
                .set_transition_duration(crate::motion::SHEET_MS as u32);
        } else {
            s.card.remove_css_class("open");
            if dialog != None {
                s.card.remove_css_class("modal");
                s.reveal.set_transition_duration(180);
            }
        }
        s.shade.set_can_target(modal);
        s.shade.set_reveal_child(modal);
        if dialog == None {
            s.reveal.set_reveal_child(false);
            s.reveal.set_can_target(false);
            s.reveal.set_can_focus(false);
            return;
        }
        let o = self.options.get();
        // Move focus off an action before its sheet is replaced. A control
        // in the floating panel should keep focus while adjusting a sample.
        if s.card
            .root()
            .and_then(|root| root.focus())
            .is_some_and(|focus| focus.is_ancestor(&s.card))
        {
            s.card.grab_focus();
        }
        while let Some(child) = s.card.first_child() {
            s.card.remove(&child);
        }
        s.anchor.set(Option::<&gtk::Widget>::None);
        if dialog == Progress {
            let (button, rows) = self.card.progress.details();
            if !o.running() || o.progress == "Hidden" {
                self.show(None);
                return;
            }
            s.anchor.set(Some(button.upcast_ref()));
            s.card.append(rows);
        } else if dialog.popover() {
            use crate::usage_resets::Sample;
            use jam_core::usage::Provider;
            let provider = if o.provider == "Codex" || (o.provider == "Both" && dialog == Codex) {
                Provider::Codex
            } else {
                Provider::Claude
            };
            let reset = match dialog {
                Reset => Sample::Confirm,
                Resetting => Sample::Applying,
                ResetError => Sample::Failed,
                ResetDone => Sample::Done,
                ResetUsed => Sample::AlreadyUsed,
                _ => Sample::Offer,
            };
            let Some((anchor, panel)) = self
                .usage
                .preview_details(provider, reset)
                .filter(|_| o.usage != "Hidden")
            else {
                self.show(None);
                return;
            };
            self.columns.set_show_sidebar(true);
            s.anchor.set(Some(&anchor));
            s.card.append(&panel);
        } else if dialog == Settings {
            let editor = crate::settings::preview(
                s.page.clone(),
                o.settings_state,
                o.stage,
                glib::clone!(
                    #[weak(rename_to=scene)]
                    self,
                    move |action| match action {
                        "Upgrade" => scene.upgrade("Downloading"),
                        "Recover" => scene.upgrade("Recovery"),
                        "Integrations" => scene.show(Integrations),
                        _ => scene.show(None),
                    }
                ),
            );
            s.card.append(&editor);
        } else {
            s.card.append(&self.sheet(dialog, o, target));
        }
        let align = if dialog == Settings {
            gtk::Align::Fill
        } else {
            gtk::Align::Center
        };
        s.reveal.set_halign(align);
        s.reveal.set_valign(align);
        s.reveal.queue_resize();
        s.reveal.set_can_focus(true);
        s.reveal.set_can_target(true);
        s.reveal.set_reveal_child(true);
    }

    pub(super) fn update_dialog(self: &Rc<Self>, old: Options, next: Options) {
        use Dialog::*;
        let dialog = self.dialogs.current.get();
        if old.settings_state != next.settings_state {
            self.dialogs.page.set(match next.settings_state {
                "Models loading" | "Models failed" => "Coordination",
                "No agents" => "Agents",
                _ => "General",
            });
            self.show(Settings);
        } else if old.stage != next.stage {
            self.present_stage();
        } else if dialog == Progress && (!next.running() || next.progress == "Hidden") {
            self.show(None);
        } else if matches!(
            dialog,
            Usage
                | Claude
                | Codex
                | Reset
                | Resetting
                | ResetDone
                | ResetUsed
                | ResetError
                | Upgrade
        ) {
            self.show(dialog);
        }
    }

    pub(super) fn upgrade(self: &Rc<Self>, stage: &'static str) {
        if self.options.get().stage == stage {
            self.present_stage();
        } else {
            self.change(|o| o.stage = stage);
        }
    }

    fn present_stage(self: &Rc<Self>) {
        self.notices.dismiss_all();
        let stage = self.options.get().stage;
        match stage {
            "Idle" | "Available" => self.show(Dialog::None),
            "Checking" | "Up to date" => {
                self.dialogs.page.set("General");
                self.show(Dialog::Settings);
            }
            "Interrupted" => {
                self.show(Dialog::None);
                self.notices.recovery(glib::clone!(
                    #[weak(rename_to=scene)]
                    self,
                    move || scene.upgrade("Recovery")
                ));
            }
            "Complete" | "Recovered" => {
                self.show(Dialog::None);
                if stage == "Complete" {
                    self.notices
                        .update(&crate::updates::completed("9.0.0"), None);
                } else {
                    self.notices
                        .update("The interrupted upgrade was recovered.", None);
                }
            }
            _ => self.show(Dialog::Upgrade),
        }
    }
    fn button(self: &Rc<Self>, title: &str, action: impl Fn(&Rc<Scene>) + 'static) -> gtk::Button {
        let b = gtk::Button::with_label(title);
        b.connect_clicked(glib::clone!(
            #[weak(rename_to=scene)]
            self,
            move |_| action(&scene)
        ));
        b
    }
    fn sheet(
        self: &Rc<Self>,
        dialog: Dialog,
        o: Options,
        target: Option<&jam_core::Workspace>,
    ) -> gtk::Box {
        use Dialog::*;
        let confirmation = matches!(
            dialog,
            CloseWorkspace | CloseGroup | CloseCoordinator | Delete | Force
        );
        let (frame, title, body, actions) = if confirmation {
            let layout = crate::removal::confirmation_layout();
            layout.0.set_width_request(392);
            layout
        } else {
            let frame = gtk::Box::builder()
                .orientation(Orientation::Vertical)
                .spacing(14)
                .margin_start(20)
                .margin_end(20)
                .margin_top(20)
                .margin_bottom(18)
                .width_request(444)
                .build();
            let title = gtk::Label::builder()
                .css_classes(["title-4"])
                .wrap(true)
                .build();
            frame.append(&title);
            let body = gtk::Box::new(Orientation::Vertical, 10);
            frame.append(
                &gtk::ScrolledWindow::builder()
                    .hscrollbar_policy(gtk::PolicyType::Never)
                    .propagate_natural_height(true)
                    .vexpand(true)
                    .max_content_height(330)
                    .child(&body)
                    .build(),
            );
            let actions = gtk::Box::builder()
                .spacing(8)
                .halign(gtk::Align::End)
                .build();
            frame.append(&actions);
            (frame, title, body, actions)
        };
        let line = |message: &str| body.append(&text(message));
        let field = |hint: &str, value: &str| {
            let input = gtk::Entry::builder()
                .text(value)
                .placeholder_text(hint)
                .build();
            input.update_property(&[gtk::accessible::Property::Label(hint)]);
            body.append(&input);
        };
        let spinner = || body.append(&crate::updates::upgrade_spinner());
        let option = |name: &str, d| body.append(&self.button(name, move |s| s.show(d)));
        let mut next = None;
        let mut destructive = false;
        let (heading, primary) = match dialog {
            None | Settings => unreachable!(),
            Claude | Codex | Usage | Reset | Resetting | ResetError | ResetDone | ResetUsed
            | Progress => {
                unreachable!()
            }
            Machine | Local => unreachable!(),
            AddMachine | EditMachine => {
                let edit = dialog == EditMachine;
                field("Name", if edit { "Build server" } else { "" });
                field(
                    "SSH destination",
                    if edit {
                        "demo@build.example.invalid"
                    } else {
                        ""
                    },
                );
                line("Jam connects using your SSH configuration and agent.");
                next = Inspect;
                if edit {
                    ("Edit Machine", "Save")
                } else {
                    ("Add Machine", "Continue")
                }
            }
            Inspect => {
                line("demo@build.example.invalid");
                line("Ubuntu 24.04 · x86_64");
                line("Jam server running · 2 running terminals");
                option("Trust host key…", Trust);
                option("SSH password…", Password);
                next = Machine;
                ("Server Details", "Continue")
            }
            Trust => {
                line("The authenticity of build.example.invalid cannot be established.");
                line("ED25519 key fingerprint\nSHA256:sample-host-key-for-preview-only");
                next = Password;
                ("Trust SSH host key?", "Trust")
            }
            Password => {
                line("demo@build.example.invalid");
                body.append(
                    &gtk::PasswordEntry::builder()
                        .placeholder_text("Sample password")
                        .build(),
                );
                next = Inspect;
                ("SSH password", "Continue")
            }
            Persistence => {
                line("Sessions may stop when the last connection to Build server closes.");
                ("Session persistence", "Done")
            }
            Restart | ServerUpdate | Takeover => {
                line(if self.dialogs.local.get() {
                    "Local · 1 running terminal"
                } else {
                    "Build server · 2 running terminals"
                });
                line(
                    "Running shell jobs may stop. Saved workspaces and agent conversations will be preserved.",
                );
                match dialog {
                    Restart => ("Restart server?", "Restart"),
                    ServerUpdate => {
                        body.append(&gtk::CheckButton::with_label("Wait until all sessions end"));
                        ("Update server?", "Update")
                    }
                    _ => {
                        line("Another installation is managing this server.");
                        ("Take over server?", "Take Over")
                    }
                }
            }
            RemoveMachine => {
                destructive = true;
                line(
                    "Disconnect Build server and remove it from Machines. Files on the server will be preserved.",
                );
                ("Remove machine?", "Remove")
            }
            Integrations => {
                for name in [
                    "Claude · Skill installed · Hooks enabled",
                    "Codex · Skill missing · Hooks disabled",
                ] {
                    body.append(
                        &gtk::CheckButton::builder()
                            .label(name)
                            .active(name.starts_with("Claude"))
                            .build(),
                    );
                }
                ("Agent Integrations", "Done")
            }
            Recovery => {
                line("Jam could not resume the saved coordinator conversation.");
                line("Start a new coordinator or retry recovery.");
                ("Coordinator recovery", "Resume")
            }
            CloseCoordinator => {
                destructive = true;
                line("This closes the coordinator session in “jam”.");
                ("Close coordinator?", "Close")
            }
            Links => unreachable!(),
            Workspace | Folder | Worktree => {
                field(
                    "Name",
                    if dialog == Worktree {
                        "feature/login"
                    } else {
                        "jam"
                    },
                );
                field("Directory", "~/Projects/jam");
                if dialog == Workspace {
                    option("Open existing folder…", Folder);
                    option("New worktree…", Worktree);
                }
                if dialog == Worktree {
                    field("Base branch", "main");
                }
                (
                    match dialog {
                        Folder => "Open Workspace",
                        Worktree => "New Worktree",
                        _ => "New Workspace",
                    },
                    if dialog == Folder { "Open" } else { "Create" },
                )
            }
            Move => ("Move to Workspace", "Move"),
            OpenTree => {
                for tree in super::TREES {
                    body.append(&self.button(tree, move |s| {
                        s.change(|o| o.tree = tree);
                        s.show(None);
                    }));
                }
                ("Open Worktree", "Open")
            }
            CreationError => {
                line("The destination already exists. Choose another directory.");
                next = Workspace;
                ("Could not create workspace", "Try again")
            }
            RenameLink => {
                field("Name", "Preview");
                ("Rename Preview Link", "Rename")
            }
            CloseWorkspace | CloseGroup => {
                destructive = true;
                let state = self.sample_state(o.pane());
                let id = target.map_or(
                    if dialog == CloseGroup {
                        "jam"
                    } else {
                        o.selected()
                    },
                    |w| w.id.as_str(),
                );
                for w in state.workspaces.iter().filter(|w| {
                    w.id == id || (dialog == CloseGroup && w.parent.as_deref() == Some(id))
                }) {
                    line(&w.name);
                }
                line("Running terminals will stop. Checkout files and branches will be preserved.");
                (
                    if dialog == CloseGroup {
                        "Close project and its open worktrees?"
                    } else {
                        "Close workspace?"
                    },
                    "Close",
                )
            }
            Delete | Force => {
                destructive = true;
                line(target.map_or("~/Worktrees/jam/search", |w| w.path.as_str()));
                line(
                    "This stops its terminals and deletes checkout files. Branches are preserved.",
                );
                if dialog == Force {
                    line("Uncommitted and untracked files will be permanently lost.");
                    ("Force delete checkout?", "Force Delete")
                } else {
                    ("Delete checkout?", "Delete")
                }
            }
            Palette => {
                field("Search commands", "");
                option("New Workspace", Workspace);
                option("Open Worktree", OpenTree);
                option("Add Machine", AddMachine);
                option("Settings", Settings);
                ("Command Palette", "Done")
            }
            Find => {
                field("Find in Tab History", "cargo");
                line("1 of 2 matches");
                line("❯ cargo build\n❯ cargo test");
                ("Find in Tab History", "Done")
            }
            File => {
                line("README.md  ·  ~/Projects/jam");
                body.append(&gtk::Separator::new(Orientation::Horizontal));
                line(
                    "Jam\n\nDevelopment\n\nBuild the desktop with cargo build.\nRun the test suite with cargo test.",
                );
                ("File preview", "Done")
            }
            Tint => {
                body.append(&gtk::DropDown::from_strings(&[
                    "Default", "Blue", "Orange", "Purple", "Green",
                ]));
                ("Workspace tint", "Done")
            }
            Upgrade => match o.stage {
                "Required" => {
                    line("Build server requires a newer Jam client. Upgrade to reconnect.");
                    ("Upgrade required", "Upgrade…")
                }
                "Downloading" => {
                    body.append(
                        &gtk::ProgressBar::builder()
                            .fraction(f64::from(o.download) / 100.)
                            .show_text(true)
                            .build(),
                    );
                    ("Downloading the update…", "Upgrade and Restart")
                }
                "Verifying" => {
                    spinner();
                    ("Verifying the update…", "Upgrade and Restart")
                }
                "Ready" => {
                    let mut targets = vec![("Local", 1)];
                    let mut offline = vec![];
                    if self.sidebar.connected(super::REMOTE) {
                        targets.push(("Build server", 2));
                    } else if o.remote != "Hidden" {
                        offline.push("Build server".into());
                    }
                    crate::updates::consent(&body, targets, &offline);
                    (crate::updates::READY_TITLE, "Upgrade and Restart")
                }
                "Staging" | "Applying" => {
                    spinner();
                    let title = if o.stage == "Staging" {
                        crate::updates::STAGING_TITLE
                    } else {
                        crate::updates::APPLYING_TITLE
                    };
                    (title, "Upgrade and Restart")
                }
                "Recovery" => {
                    line(
                        "Verify and repair the interrupted upgrade on this machine. Jam may relaunch. Responding servers keep running, and saved workspaces and conversations are preserved.",
                    );
                    ("Recover Interrupted Upgrade", "Recover")
                }
                "Error" => {
                    body.append(&crate::updates::failure_body(
                        "Downloaded asset checksum differs from signed manifest",
                    ));
                    (crate::updates::FAILED_TITLE, "Retry")
                }
                "Recovering" => {
                    spinner();
                    ("Recovering the installation…", "")
                }
                _ => unreachable!("non-modal upgrade state"),
            },
        };
        title.set_label(heading);
        if primary != "Done" {
            let cancel = self.button("Cancel", move |s| {
                if dialog == Upgrade {
                    s.upgrade("Idle")
                } else {
                    s.show(None)
                }
            });
            cancel
                .set_sensitive(dialog != Upgrade || !matches!(o.stage, "Applying" | "Recovering"));
            if confirmation {
                cancel.add_css_class("suggested-action");
            }
            actions.append(&cancel);
        }
        if !primary.is_empty() {
            let confirm = self.button(primary, move |s| match dialog {
                Upgrade => s.upgrade(match o.stage {
                    "Ready" => "Applying",
                    "Recovery" => "Recovering",
                    _ => "Downloading",
                }),
                CloseCoordinator => {
                    s.change(|o| o.coordinator = false);
                    s.show(None);
                }
                Reset => s.show(Resetting),
                Recovery => {
                    s.change(|o| o.status = "Working");
                    s.show(None);
                }
                ServerUpdate | Restart | Takeover if s.dialogs.local.get() => s.show(None),
                ServerUpdate | Restart | Takeover => {
                    s.change(|o| {
                        o.remote = match dialog {
                            Restart => "Restarting…",
                            ServerUpdate => "Updating…",
                            _ => "Connecting…",
                        }
                    });
                    s.show(None);
                }
                _ => s.show(next),
            });
            confirm.set_sensitive(
                dialog != Upgrade
                    || !matches!(
                        o.stage,
                        "Downloading" | "Verifying" | "Staging" | "Applying"
                    ),
            );
            if dialog == Move {
                let state = self.sample_state(o.pane());
                if let Some(source) = target
                    .or_else(|| {
                        state
                            .workspaces
                            .iter()
                            .find(|w| w.id == o.selected() && w.linked_checkout)
                    })
                    .or_else(|| state.workspaces.iter().find(|w| w.linked_checkout))
                {
                    let children: Vec<_> = state
                        .workspaces
                        .iter()
                        .filter(|w| w.parent.as_ref() == Some(&source.id))
                        .map(|w| w.id.clone())
                        .collect();
                    let list = crate::creation::move_choices(
                        &body,
                        &confirm,
                        source,
                        &children,
                        &state.workspaces,
                        Option::None,
                        |_| false,
                    );
                    let id = source.id.clone();
                    confirm.connect_clicked(glib::clone!(
                        #[weak(rename_to=scene)]
                        self,
                        move |_| {
                            if let Some(row) = list.selected_row() {
                                let parent = Some(row.widget_name().to_string());
                                let mut parents = scene.parents.borrow_mut();
                                parents.insert(id.clone(), parent.clone());
                                for child in &children {
                                    parents.insert(child.clone(), parent.clone());
                                }
                                drop(parents);
                                scene.render();
                            }
                        }
                    ));
                }
            }
            if destructive {
                confirm.add_css_class("destructive-action");
            } else if primary != "Done" {
                confirm.add_css_class("suggested-action");
            }
            actions.append(&confirm);
        }
        frame
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn settings_remains_centered_and_clear_of_the_toolbar() {
        for (width, height) in [(800, 520), (960, 620), (1383, 851), (1920, 1080)] {
            let frame = settings_bounds(width, height);
            assert!((width - 2 * frame.x() - frame.width()).abs() <= 1);
            assert!((height - 2 * frame.y() - frame.height()).abs() <= 1);
            assert!(frame.y() >= 54);
            assert_eq!(
                frame.height(),
                (height - 108).min(crate::settings::EDITOR_HEIGHT)
            );
        }
    }
}
