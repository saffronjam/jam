use super::{
    Options, Scene,
    dialogs::{Dialog, STAGES},
    sample::{LINKS, TARGETS},
};
use adw::prelude::*;
use gtk::{Orientation, gdk, glib};
use std::{cell::Cell, rc::Rc};

pub(super) fn install(overlay: &gtk::Overlay, scene: &Rc<Scene>) {
    let panel = gtk::Box::builder()
        .orientation(Orientation::Vertical)
        .css_classes(["jam-debug-panel"])
        .build();
    let header = gtk::Box::new(Orientation::Horizontal, 4);
    let grip = gtk::Box::builder().spacing(8).hexpand(true).build();
    grip.set_cursor_from_name(Some("grab"));
    grip.append(&gtk::Image::from_icon_name("list-drag-handle-symbolic"));
    grip.append(
        &gtk::Label::builder()
            .label("UI debug mode")
            .css_classes(["heading"])
            .build(),
    );
    header.append(&grip);
    let reset = gtk::Button::builder()
        .label("Reset")
        .has_frame(false)
        .build();
    let collapse = gtk::Button::builder()
        .icon_name("pan-up-symbolic")
        .css_classes(["jam-toolbar-icon"])
        .has_frame(false)
        .build();
    header.append(&reset);
    header.append(&collapse);

    panel.append(&header);
    let pages = gtk::Stack::builder()
        .transition_type(gtk::StackTransitionType::Crossfade)
        .transition_duration(140)
        .build();
    let content = gtk::Box::new(Orientation::Vertical, 10);
    content.set_margin_top(12);
    let tabs = gtk::StackSwitcher::builder().stack(&pages).build();
    tabs.remove_css_class("linked");
    tabs.add_css_class("jam-segments");
    tabs.update_property(&[gtk::accessible::Property::Label("Controls")]);
    content.append(&tabs);
    content.append(&pages);
    let reveal = gtk::Revealer::builder()
        .transition_type(gtk::RevealerTransitionType::SlideDown)
        .transition_duration(200)
        .child(&content)
        .reveal_child(true)
        .build();
    panel.append(&reveal);
    collapse.update_property(&[gtk::accessible::Property::Label("Collapse controls")]);
    let manual = Rc::new(Cell::new(false));
    collapse.connect_clicked(glib::clone!(
        #[strong]
        manual,
        #[weak]
        reveal,
        move |_| {
            let open = !reveal.reveals_child();
            manual.set(!open);
            reveal.set_reveal_child(open);
        }
    ));
    reveal.connect_reveal_child_notify(glib::clone!(
        #[weak]
        collapse,
        move |reveal| {
            let open = reveal.reveals_child();
            collapse.set_icon_name(if open {
                "pan-up-symbolic"
            } else {
                "pan-down-symbolic"
            });
            collapse.update_property(&[gtk::accessible::Property::Label(if open {
                "Collapse controls"
            } else {
                "Expand controls"
            })]);
        }
    ));

    let mut form = Form::new(scene);
    form.page(&pages, "Worktrees");
    form.choice("Selection", &TARGETS, |o| &mut o.tree);
    form.toggle("Branch name", |o| &mut o.branch);
    form.toggle("Long name", |o| &mut o.long_name);
    form.toggle("Coordinator", |o| &mut o.coordinator);
    form.toggle("Busy spinner", |o| &mut o.operation);
    form.choice("Review", &["None", "GitHub", "GitLab"], |o| &mut o.review);
    form.toggle("Git changes", |o| &mut o.changes);
    form.number("Lines added", 0, 9_999_999, |o| &mut o.added);
    form.enabled_when(|o| o.changes);
    form.number("Lines removed", 0, 9_999_999, |o| &mut o.removed);
    form.enabled_when(|o| o.changes);

    form.page(&pages, "Panes");
    form.choice("Agent", &["Shell", "Codex", "Claude", "Reviewer"], |o| {
        &mut o.agent
    });
    form.choice(
        "Activity",
        &[
            "Starting",
            "Idle",
            "Working",
            "Blocked",
            "Done",
            "Error",
            "Stopped",
            "Recovery paused",
        ],
        |o| &mut o.status,
    );
    form.choice("Progress", &["Hidden", "Single", "Steps"], |o| {
        &mut o.progress
    });
    form.enabled_when(Options::running);
    form.slider("Tests", 0, 100, |o| &mut o.percent);
    form.enabled_when(|o| o.running() && o.progress != "Hidden");
    form.number("Preview links", 0, LINKS.len() as i32, |o| &mut o.links);
    form.enabled_when(Options::running);
    form.toggle("Split pane", |o| &mut o.split);
    form.enabled_when(|o| o.tree != "Coordinator");
    form.toggle("Stack vertically", |o| &mut o.vertical);
    form.enabled_when(|o| o.split);
    form.open("Progress details", Dialog::Progress);
    form.open("Preview links", Dialog::Links);

    form.page(&pages, "Window");
    form.slider("Sidebar width", 196, 420, |o| &mut o.width);
    form.choice(
        "Build server",
        &[
            "Hidden",
            "Connected",
            "Connecting…",
            "Offline",
            "Retrying…",
            "Disconnected",
            "Update available",
            "Update scheduled",
            "Updating…",
            "Restarting…",
            "Persistence warning",
            "Client too old",
            "Takeover required",
            "Recovery required",
            "Inspection failed",
            "Reconnecting…",
            "Downloading…",
            "Verifying…",
            "Installing…",
        ],
        |o| &mut o.remote,
    );
    form.open("Server details", Dialog::Inspect);
    form.choice("Provider", &["Claude", "Codex", "Both"], |o| {
        &mut o.provider
    });
    form.choice(
        "Usage",
        &[
            "Hidden",
            "Meters",
            "Checking",
            "Login required",
            "Expired login",
            "Unknown account",
            "No limits",
            "Stale",
            "Rate limited",
            "Error",
        ],
        |o| &mut o.usage,
    );
    form.slider("5h usage", 0, 100, |o| &mut o.limit);
    form.enabled_when(Options::has_meters);
    form.slider("7d usage", 0, 100, |o| &mut o.weekly);
    form.enabled_when(Options::has_meters);
    form.toggle("Extra usage", |o| &mut o.extra);
    form.enabled_when(Options::has_meters);
    form.open("Usage details", Dialog::Usage);
    let warning = gtk::Button::with_label("Show connection warning");
    warning.connect_clicked(glib::clone!(
        #[strong]
        scene,
        move |_| {
            scene.notices.warning(
                "Could not connect to Build server.\nSSH connection timed out.",
                None,
            );
        }
    ));
    form.body.append(&warning);
    let toast = gtk::Button::with_label("Show copy confirmation");
    toast.connect_clicked(glib::clone!(
        #[strong]
        scene,
        move |_| scene.notices.copied("Copied")
    ));
    form.body.append(&toast);

    form.page(&pages, "Dialogs");
    form.choice(
        "Settings state",
        &[
            "Normal",
            "Loading",
            "Saving",
            "Conflict",
            "Save error",
            "Invalid template",
            "Models loading",
            "Models failed",
            "No agents",
        ],
        |o| &mut o.settings_state,
    );
    form.open("Settings", Dialog::Settings);
    form.open("Dismiss dialog", Dialog::None);
    let search = gtk::SearchEntry::builder()
        .placeholder_text("Filter dialogs")
        .build();
    form.body.append(&search);
    for &(heading, items) in Dialog::groups() {
        let label = gtk::Label::builder()
            .label(heading)
            .xalign(0.)
            .css_classes(["heading"])
            .build();
        form.body.append(&label);
        let buttons = items
            .iter()
            .map(|&(name, dialog)| {
                form.open(name, dialog);
                (
                    format!("{heading} {name}").to_lowercase(),
                    form.body.last_child().unwrap().downgrade(),
                )
            })
            .collect::<Vec<_>>();
        search.connect_search_changed(glib::clone!(
            #[weak]
            label,
            move |entry| {
                let query = entry.text().trim().to_lowercase();
                let mut found = false;
                for (name, button) in &buttons {
                    let show = name.contains(&query);
                    if let Some(button) = button.upgrade() {
                        button.set_visible(show);
                    }
                    found |= show;
                }
                label.set_visible(found);
            }
        ));
    }
    form.page(&pages, "Upgrades");
    form.slider("Download %", 0, 100, |o| &mut o.download);
    for stage in STAGES {
        let row = gtk::Overlay::new();
        row.set_child(Some(&gtk::Label::new(Some(stage))));
        let check = gtk::Image::from_icon_name("object-select-symbolic");
        check.set_halign(gtk::Align::End);
        check.add_css_class("jam-stage-check");
        row.add_overlay(&check);
        let button = gtk::Button::builder().child(&row).build();
        button.update_property(&[gtk::accessible::Property::Label(stage)]);
        let scene = scene.clone();
        button.connect_clicked(move |_| scene.upgrade(stage));
        scene_rule(form.scene, move |opts| {
            check.set_visible(opts.stage == *stage)
        });
        form.body.append(&button);
    }
    reset.connect_clicked(glib::clone!(
        #[strong]
        scene,
        #[weak]
        search,
        move |_| {
            search.set_text("");
            scene.tabs.reset();
            scene.names.borrow_mut().clear();
            scene.parents.borrow_mut().clear();
            if let Some(tints) = scene.sidebar.sample_tints.get() {
                tints.clear_sample();
            }
            scene.options.set(Options::default());
            scene.render();
            scene.show_split(false);
            scene.show(Dialog::None);
            scene.columns.set_show_sidebar(true);
            scene.notices.dismiss_all();
        }
    ));
    overlay.add_overlay(&panel);
    movable(overlay, &grip, scene, &reveal, manual);
}

// Retain the requested distance from the nearest side. A temporary clamp
// during resizing or expansion must never overwrite the dragged position.
#[derive(Clone, Copy)]
struct Position {
    right: bool,
    inset: i32,
    top: i32,
}

impl Position {
    fn dragged(x: i32, y: i32, width: i32, w: i32) -> Self {
        let right = w - width - x < x;
        let inset = if right { w - width - x } else { x };
        Self {
            right,
            inset: inset.max(8),
            top: y.max(52),
        }
    }

    fn bounds(self, width: i32, height: i32, w: i32, h: i32) -> gdk::Rectangle {
        let x = if self.right {
            w - width - self.inset
        } else {
            self.inset
        };
        constrained(x, self.top, width, height, w, h)
    }
}

fn movable(
    overlay: &gtk::Overlay,
    grip: &gtk::Box,
    scene: &Rc<Scene>,
    reveal: &gtk::Revealer,
    manual: Rc<Cell<bool>>,
) {
    let position = Rc::new(Cell::new(None::<Position>));
    let allocated = Rc::new(Cell::new(gdk::Rectangle::new(0, 0, 0, 0)));
    let compact = Cell::new(false);
    overlay.connect_get_child_position(glib::clone!(
        #[strong]
        position,
        #[strong]
        allocated,
        #[weak]
        scene,
        #[weak]
        reveal,
        #[upgrade_or]
        None,
        move |overlay, panel| {
            let width = panel.measure(Orientation::Horizontal, -1).0.max(400);
            let height = panel
                .measure(Orientation::Vertical, width)
                .1
                .min(overlay.height() - 64);
            // Collapse only when entering a tight layout. The chevron can
            // still reopen the controls while the same dialog stays visible.
            let tight = scene
                .dialogs
                .modal_width()
                .is_some_and(|sheet| overlay.width() < sheet + 2 * (width + 26));
            if compact.replace(tight) != tight && !manual.get() {
                // Start the reveal after GTK finishes allocating this frame.
                glib::idle_add_local_once(move || reveal.set_reveal_child(!tight));
            }
            let preferred = position.get().unwrap_or(Position {
                right: true,
                inset: 18,
                top: if tight { 52 } else { 88 },
            });
            let bounds = preferred.bounds(width, height, overlay.width(), overlay.height());
            allocated.set(bounds);
            Some(bounds)
        }
    ));
    let gesture = gtk::GestureDrag::new();
    gesture.set_propagation_phase(gtk::PropagationPhase::Capture);
    let start = Rc::new(Cell::new(None));
    gesture.connect_drag_begin(glib::clone!(
        #[weak]
        overlay,
        #[weak]
        grip,
        #[strong]
        allocated,
        #[strong]
        start,
        move |gesture, x, y| {
            let hit = grip.compute_bounds(&overlay).is_some_and(|bounds| {
                bounds.contains_point(&gtk::graphene::Point::new(x as f32, y as f32))
            });
            start.set(hit.then(|| allocated.get()));
            gesture.set_state(if hit {
                gtk::EventSequenceState::Claimed
            } else {
                gtk::EventSequenceState::Denied
            });
        }
    ));
    gesture.connect_drag_update(glib::clone!(
        #[weak]
        overlay,
        move |_, dx, dy| {
            if let Some(rect) = start.get() {
                let x = rect.x() + dx.round() as i32;
                let y = rect.y() + dy.round() as i32;
                position.set(Some(Position::dragged(x, y, rect.width(), overlay.width())));
                overlay.queue_allocate();
            }
        }
    ));
    overlay.add_controller(gesture);
}

fn constrained(x: i32, y: i32, width: i32, height: i32, w: i32, h: i32) -> gdk::Rectangle {
    gdk::Rectangle::new(
        x.clamp(8, (w - width - 8).max(8)),
        y.clamp(52, (h - height - 8).max(52)),
        width,
        height,
    )
}

fn scene_rule(scene: &Scene, update: impl Fn(Options) + 'static) {
    update(scene.options.get());
    scene.rules.borrow_mut().push(Box::new(update));
}

struct Form<'a> {
    scene: &'a Rc<Scene>,
    body: gtk::Box,
}

impl<'a> Form<'a> {
    fn new(scene: &'a Rc<Scene>) -> Self {
        Self {
            scene,
            body: gtk::Box::default(),
        }
    }
    fn page(&mut self, stack: &gtk::Stack, name: &str) {
        self.body = gtk::Box::builder()
            .orientation(Orientation::Vertical)
            .spacing(if name == "Dialogs" { 5 } else { 7 })
            .css_classes(["jam-debug-controls"])
            .margin_top(4)
            .margin_start(4)
            .margin_end(8)
            .margin_bottom(4)
            .build();
        let scroll = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .propagate_natural_height(true)
            .overlay_scrolling(false)
            .max_content_height(448)
            .child(&self.body)
            .build();
        stack.add_titled(&scroll, Some(name), name);
    }
    fn row(&self, title: &str, widget: &impl IsA<gtk::Widget>) {
        let row = gtk::Box::builder().spacing(8).height_request(26).build();
        let label = gtk::Label::builder()
            .label(title)
            .xalign(0.)
            .hexpand(true)
            .build();
        label.set_mnemonic_widget(Some(widget));
        widget
            .as_ref()
            .update_property(&[gtk::accessible::Property::Label(title)]);
        widget.set_valign(gtk::Align::Center);
        row.append(&label);
        row.append(widget);
        self.body.append(&row);
    }
    fn open(&self, name: &str, dialog: Dialog) {
        let button = gtk::Button::with_label(name);
        let scene = self.scene.clone();
        button.connect_clicked(move |_| {
            scene.dialogs.local.set(false);
            if dialog == Dialog::Progress {
                scene.change(|o| {
                    if !o.running() {
                        o.status = "Working";
                    }
                    if o.progress == "Hidden" {
                        o.progress = "Steps";
                    }
                });
            } else if dialog.popover() {
                scene.change(|o| {
                    if o.usage == "Hidden" || dialog != Dialog::Usage {
                        o.usage = "Meters";
                    }
                });
            }
            scene.show(dialog);
        });
        self.body.append(&button);
    }
    fn enabled_when(&self, enabled: fn(&Options) -> bool) {
        let row = self.body.last_child().unwrap().downgrade();
        scene_rule(self.scene, move |o| {
            if let Some(row) = row.upgrade() {
                row.set_sensitive(enabled(&o))
            }
        });
    }
    fn toggle(&mut self, title: &str, field: fn(&mut Options) -> &mut bool) {
        let initial = *field(&mut Options::default());
        let button = gtk::Switch::builder().active(initial).build();
        let scene = self.scene.clone();
        button.connect_active_notify(move |s| scene.change(|o| *field(o) = s.is_active()));
        self.row(title, &button);
        let weak = button.downgrade();
        scene_rule(self.scene, move |mut o| {
            if let Some(w) = weak.upgrade() {
                w.set_active(*field(&mut o))
            }
        });
    }
    fn choice(
        &mut self,
        title: &str,
        choices: &'static [&'static str],
        field: fn(&mut Options) -> &mut &'static str,
    ) -> gtk::DropDown {
        let selected = *field(&mut Options::default());
        let initial = choices.iter().position(|&s| s == selected).unwrap() as u32;
        let menu = gtk::DropDown::from_strings(choices);
        menu.set_selected(initial);
        let scene = self.scene.clone();
        menu.connect_selected_notify(move |m| {
            if let Some(value) = choices.get(m.selected() as usize) {
                scene.change(|o| *field(o) = value);
            }
        });
        self.row(title, &menu);
        let weak = menu.downgrade();
        scene_rule(self.scene, move |mut o| {
            if let Some(w) = weak.upgrade() {
                let value = *field(&mut o);
                if let Some(index) = choices.iter().position(|&s| s == value) {
                    w.set_selected(index as u32);
                }
            }
        });
        menu
    }
    fn number(&mut self, title: &str, min: i32, max: i32, field: fn(&mut Options) -> &mut i32) {
        let initial = f64::from(*field(&mut Options::default()));
        let input = crate::settings::stepper(min, max);
        input.set_width_chars(8);
        input.set_value(initial);
        input.set_numeric(true);
        let scene = self.scene.clone();
        input.connect_value_changed(move |n| scene.change(|o| *field(o) = n.value_as_int()));
        self.row(title, &input);
        let weak = input.downgrade();
        scene_rule(self.scene, move |mut o| {
            if let Some(w) = weak.upgrade() {
                w.set_value(f64::from(*field(&mut o)))
            }
        });
    }
    fn slider(&mut self, title: &str, min: i32, max: i32, field: fn(&mut Options) -> &mut i32) {
        let initial = f64::from(*field(&mut Options::default()));
        let slider = gtk::Scale::with_range(Orientation::Horizontal, min.into(), max.into(), 1.);
        slider.set_draw_value(true);
        slider.set_value_pos(gtk::PositionType::Right);
        slider.set_width_request(162);
        slider.set_value(initial);
        let scene = self.scene.clone();
        slider.connect_value_changed(move |s| scene.change(|o| *field(o) = s.value() as i32));
        self.row(title, &slider);
        let weak = slider.downgrade();
        scene_rule(self.scene, move |mut o| {
            if let Some(w) = weak.upgrade() {
                w.set_value(f64::from(*field(&mut o)))
            }
        });
    }
}

#[test]
fn drag_stays_inside_preview_after_resizing_or_expanding() {
    let area = constrained(900, 600, 330, 420, 800, 520);
    assert_eq!((area.x(), area.y()), (462, 92));
    let area = constrained(-42, -42, 330, 52, 800, 520);
    assert_eq!((area.x(), area.y()), (8, 52));
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn temporary_resize_keeps_the_dragged_inset() {
        let position = Position::dragged(1250, 310, 424, 1800);
        let small = position.bounds(424, 556, 760, 620);
        assert!(small.x() >= 8 && small.x() + small.width() <= 752);
        assert!(small.y() >= 52 && small.y() + small.height() <= 612);
        let restored = position.bounds(424, 580, 1800, 1024);
        assert_eq!((restored.x(), restored.y()), (1250, 310));
        let larger = position.bounds(424, 580, 1920, 1080);
        assert_eq!(larger.x(), 1370);
    }
}
