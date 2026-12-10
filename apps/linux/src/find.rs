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
    panes: RefCell<Vec<TerminalPane>>,
    generation: Cell<u64>,
    ordinal: Cell<usize>,
    counts: RefCell<Vec<usize>>,
    pending: Cell<Option<Instant>>,
    started: Cell<Instant>,
    settled: Cell<bool>,
    timer: RefCell<Option<glib::SourceId>>,
}

impl FindBar {
    pub fn new() -> Rc<Self> {
        let bar = gtk::Box::builder()
            .orientation(Orientation::Horizontal)
            .spacing(6)
            .halign(gtk::Align::End)
            .valign(gtk::Align::Start)
            .css_classes(["jam-find-bar"])
            .margin_start(8)
            .margin_end(8)
            .margin_top(4)
            .margin_bottom(4)
            .visible(false)
            .build();
        bar.append(&gtk::Image::from_icon_name("system-search-symbolic"));
        let entry = gtk::Entry::builder()
            .placeholder_text("Find in all panes…")
            .width_chars(17)
            .hexpand(true)
            .build();
        entry.update_property(&[gtk::accessible::Property::Label("Find in tab history")]);
        let count = gtk::Label::new(None);
        bar.append(&entry);
        bar.append(&count);
        let navigation = gtk::Box::new(Orientation::Horizontal, 2);
        navigation.set_sensitive(false);
        bar.append(&navigation);
        for (icon, label, action) in [
            ("go-up-symbolic", "Find Previous", "win.find_previous"),
            ("go-down-symbolic", "Find Next", "win.find_next"),
            ("window-close-symbolic", "Close Find", "win.close-find"),
        ] {
            let btn = gtk::Button::builder()
                .icon_name(icon)
                .tooltip_text(label)
                .action_name(action)
                .build();
            btn.add_css_class("flat");
            if action == "win.close-find" {
                bar.append(&btn);
            } else {
                navigation.append(&btn);
            }
        }
        let find = Rc::new(Self {
            bar,
            entry,
            count,
            navigation,
            panes: Default::default(),
            generation: Cell::new(0),
            ordinal: Cell::new(0),
            counts: Default::default(),
            pending: Cell::new(None),
            started: Cell::new(Instant::now()),
            settled: Cell::new(false),
            timer: Default::default(),
        });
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
        keys.connect_key_pressed(glib::clone!(
            #[weak]
            find,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_, key, _, mods| {
                match key {
                    gtk::gdk::Key::Escape => {
                        let _ = find.entry.activate_action("win.close-find", None);
                    }
                    gtk::gdk::Key::Return if mods.contains(gtk::gdk::ModifierType::SHIFT_MASK) => {
                        find.step(-1)
                    }
                    _ => return glib::Propagation::Proceed,
                }
                glib::Propagation::Stop
            }
        ));
        find.entry.add_controller(keys);
        find
    }

    pub fn open(self: &Rc<Self>, desktop: &Desktop) {
        self.bar.set_visible(true);
        self.set_scope(desktop.visible_panes());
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
    pub fn set_scope(&self, panes: Vec<TerminalPane>) {
        if self.bar.is_visible() {
            self.cancel_search();
            self.panes.replace(panes);
            self.restart();
            self.entry.grab_focus();
        }
    }
    fn cancel_search(&self) {
        for pane in self.panes.borrow().iter() {
            pane.with_mirror(|m| {
                m.search.cancel();
                m.clear_selection();
            });
        }
    }
    pub fn close(&self) {
        self.cancel_search();
        self.panes.borrow_mut().clear();
        self.bar.set_visible(false);
        if let Some(timer) = self.timer.take() {
            timer.remove();
        }
    }
    fn restart(&self) {
        self.cancel_search();
        self.ordinal.set(0);
        self.counts.borrow_mut().clear();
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
            for pane in self.panes.borrow().iter() {
                pane.with_mirror(|m| m.find(id, query.to_string()));
            }
        }
        if self.entry.text().is_empty() {
            return;
        }
        let states: Vec<_> = self
            .panes
            .borrow()
            .iter()
            .map(|p| p.with_mirror(|m| m.search.status()))
            .collect();
        if states.iter().flatten().any(|s| s.id != id || s.busy) {
            return;
        }
        if !self.settled.replace(true) {
            self.counts.replace(
                states
                    .iter()
                    .map(|s| s.as_ref().map_or(0, |s| s.count))
                    .collect(),
            );
            if let Some(error) = states.iter().flatten().find_map(|s| s.error.as_ref()) {
                self.count.set_label(error);
            } else {
                let total: usize = self.counts.borrow().iter().sum();
                self.choose(self.ordinal.get().min(total.saturating_sub(1)));
            }
        }
        if self.started.get().elapsed() >= Duration::from_millis(750)
            && states
                .iter()
                .flatten()
                .any(|s| s.stale || s.revision != s.snapshot_revision || s.error.is_some())
        {
            self.schedule();
        }
    }
    pub fn step(&self, delta: isize) {
        let total: usize = self.counts.borrow().iter().sum();
        if total != 0 {
            self.choose((self.ordinal.get() as isize + delta).rem_euclid(total as isize) as usize);
        }
    }
    fn choose(&self, index: usize) {
        let counts = self.counts.borrow();
        let total: usize = counts.iter().sum();
        self.navigation.set_sensitive(total > 0);
        if total == 0 {
            self.count.set_label("0/0");
            return;
        }
        self.ordinal.set(index);
        self.count.set_label(&format!("{}/{total}", index + 1));
        let mut remaining = Some(index);
        for (pane, &n) in self.panes.borrow().iter().zip(counts.iter()) {
            if let Some(local) = remaining
                && local < n
            {
                pane.with_mirror(|m| m.find_select(self.generation.get(), local));
                remaining = None;
            } else {
                pane.with_mirror(|m| m.clear_selection());
                remaining = remaining.map(|i| i - n);
            }
        }
    }
}
