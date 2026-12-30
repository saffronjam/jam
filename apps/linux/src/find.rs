use crate::{terminal::TerminalPane, window::Desktop};
use gtk::{Orientation, glib, prelude::*};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::{Duration, Instant},
};

pub struct FindBar {
    pub bar: gtk::Box,
    entry: gtk::Entry,
    count: gtk::Label,
    navigation: gtk::Box,
    pane: TerminalPane,
    generation: Cell<u64>,
    ordinal: Cell<usize>,
    total: Cell<usize>,
    pending: Cell<Option<Instant>>,
    started: Cell<Instant>,
    settled: Cell<bool>,
    timer: RefCell<Option<glib::SourceId>>,
}

impl FindBar {
    pub fn new(pane: &TerminalPane, desktop: &Rc<Desktop>) -> Rc<Self> {
        let bar = gtk::Box::builder()
            .orientation(Orientation::Horizontal)
            .spacing(6)
            .halign(gtk::Align::End)
            .valign(gtk::Align::Start)
            .css_classes(["jam-find-bar", "jam-terminal-find"])
            .margin_start(8)
            .margin_end(2)
            .visible(false)
            .build();
        bar.append(&gtk::Image::from_icon_name("system-search-symbolic"));
        let entry = gtk::Entry::builder()
            .placeholder_text("Find in pane…")
            .width_chars(3)
            .max_width_chars(17)
            .hexpand(true)
            .build();
        entry.update_property(&[gtk::accessible::Property::Label("Find in pane history")]);
        let count = gtk::Label::builder()
            .width_chars(7)
            .css_classes(["caption", "dim-label"])
            .build();
        bar.append(&entry);
        bar.append(&count);
        let navigation = gtk::Box::new(Orientation::Horizontal, 2);
        navigation.set_sensitive(false);
        bar.append(&navigation);
        let find = Rc::new(Self {
            bar,
            entry,
            count,
            navigation,
            pane: pane.clone(),
            generation: Cell::new(0),
            ordinal: Cell::new(0),
            total: Cell::new(0),
            pending: Cell::new(None),
            started: Cell::new(Instant::now()),
            settled: Cell::new(false),
            timer: Default::default(),
        });
        for (icon, label, action) in [
            ("go-up-symbolic", "Find Previous", "find_previous"),
            ("go-down-symbolic", "Find Next", "find_next"),
            ("window-close-symbolic", "Close Find", "close"),
        ] {
            let btn = gtk::Button::builder()
                .icon_name(icon)
                .tooltip_text(label)
                .build();
            btn.add_css_class("flat");
            btn.add_css_class("jam-toolbar-icon");
            btn.connect_clicked(glib::clone!(
                #[weak]
                find,
                move |_| find.command(action)
            ));
            if action == "close" {
                find.bar.append(&btn);
            } else {
                find.navigation.append(&btn);
            }
        }
        find.entry.connect_changed(glib::clone!(
            #[weak]
            find,
            move |_| find.restart()
        ));
        find.entry.connect_activate(glib::clone!(
            #[weak]
            find,
            move |_| find.step(1)
        ));
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        keys.connect_key_pressed(glib::clone!(
            #[weak]
            desktop,
            #[weak]
            find,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_, key, _, mods| {
                if let Some(chord) = crate::terminal::shortcut_chord(key, mods)
                    && let Some(action) =
                        crate::terminal::bound_action(&desktop.session.config.borrow(), &chord)
                    && matches!(action.as_str(), "find" | "find_next" | "find_previous")
                {
                    find.command(&action);
                    return glib::Propagation::Stop;
                }
                match key {
                    gtk::gdk::Key::Escape => {
                        find.close();
                    }
                    gtk::gdk::Key::Return if mods.contains(gtk::gdk::ModifierType::SHIFT_MASK) => {
                        find.step(-1)
                    }
                    _ => return glib::Propagation::Proceed,
                }
                glib::Propagation::Stop
            }
        ));
        find.bar.add_controller(keys);
        find.bar.connect_unmap(glib::clone!(
            #[weak]
            find,
            move |bar| {
                bar.set_visible(false);
                find.stop();
            }
        ));
        find
    }

    pub fn command(self: &Rc<Self>, action: &str) {
        match action {
            "find_next" => return self.step(1),
            "find_previous" => return self.step(-1),
            "close" => return self.close(),
            _ if self.bar.is_visible() => return self.close(),
            _ => {}
        }
        self.bar.set_visible(true);
        self.restart();
        self.entry.grab_focus();
        self.entry.select_region(0, -1);
        if self.timer.borrow().is_none() {
            self.timer.replace(Some(glib::timeout_add_local(
                Duration::from_millis(40),
                glib::clone!(
                    #[weak(rename_to = find)]
                    self,
                    #[upgrade_or]
                    glib::ControlFlow::Break,
                    move || {
                        find.poll();
                        glib::ControlFlow::Continue
                    }
                ),
            )));
        }
    }
    fn cancel_search(&self) {
        self.pane.with_mirror(|m| {
            m.search.cancel();
            m.clear_selection();
        });
    }
    fn close(&self) {
        self.bar.set_visible(false);
        self.pane.grab_focus();
    }
    fn stop(&self) {
        self.cancel_search();
        if let Some(timer) = self.timer.take() {
            timer.remove();
        }
    }
    fn restart(&self) {
        self.cancel_search();
        self.ordinal.set(0);
        self.total.set(0);
        self.schedule();
        self.navigation.set_sensitive(false);
        self.count.set_label(if self.entry.text().is_empty() {
            ""
        } else {
            "…"
        });
    }
    fn schedule(&self) {
        self.settled.set(false);
        self.generation.set(self.generation.get().wrapping_add(1));
        self.pending
            .set(Some(Instant::now() + Duration::from_millis(70)));
    }
    fn poll(&self) {
        let id = self.generation.get();
        if let Some(when) = self.pending.get() {
            if Instant::now() < when {
                return;
            }
            self.pending.set(None);
            let query = self.entry.text();
            if query.is_empty() {
                self.cancel_search();
                return;
            }
            self.started.set(Instant::now());
            self.pane.with_mirror(|m| m.find(id, query.to_string()));
        }
        if self.entry.text().is_empty() {
            return;
        }
        let Some(state) = self.pane.with_mirror(|m| m.search.status()) else {
            return;
        };
        if state.id != id || state.busy {
            return;
        }
        if !self.settled.replace(true) {
            self.total.set(state.count);
            if let Some(error) = &state.error {
                self.count.set_label(error);
            } else {
                self.choose(self.ordinal.get().min(state.count.saturating_sub(1)));
            }
        }
        if self.started.get().elapsed() >= Duration::from_millis(750)
            && (state.stale || state.revision != state.snapshot_revision || state.error.is_some())
        {
            self.schedule();
        }
    }
    pub fn step(&self, delta: isize) {
        let total = self.total.get();
        if total != 0 {
            self.choose((self.ordinal.get() as isize + delta).rem_euclid(total as isize) as usize);
        }
    }
    fn choose(&self, index: usize) {
        let total = self.total.get();
        self.navigation.set_sensitive(total > 0);
        if total == 0 {
            self.count.set_label("0/0");
            return;
        }
        self.ordinal.set(index);
        self.count.set_label(&format!("{}/{total}", index + 1));
        self.pane
            .with_mirror(|m| m.find_select(self.generation.get(), index));
    }
}
