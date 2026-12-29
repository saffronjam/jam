use super::*;
use std::time::Duration;

pub(super) struct Bar {
    pub panel: gtk::Revealer,
    entry: gtk::Entry,
    status: gtk::Label,
    buttons: gtk::Box,
    cancel: RefCell<Arc<AtomicBool>>,
}

impl Drawer {
    pub fn find_key(&self, key: gtk::gdk::Key, state: gtk::gdk::ModifierType) -> bool {
        let mods = state & gtk::accelerator_get_default_mod_mask();
        let open = key == gtk::gdk::Key::f && mods == gtk::gdk::ModifierType::CONTROL_MASK;
        if !open && !(key == gtk::gdk::Key::Escape && mods.is_empty()) {
            return false;
        }
        if !self.view.is_mapped() {
            return false;
        }
        if !open {
            if !self.find.panel.reveals_child() {
                return false;
            }
            self.find.close(self);
            self.view.grab_focus();
        } else {
            if !self.web.borrow().iter().any(|d| d.view.is_mapped())
                && !self.source.borrow().as_ref().is_some_and(|s| s.visible())
            {
                return false;
            }
            self.find.panel.set_reveal_child(true);
            self.find.entry.grab_focus();
            self.find.entry.select_region(0, -1);
        }
        true
    }
}

impl Bar {
    pub fn new() -> Self {
        let entry = gtk::Entry::builder()
            .placeholder_text("Find in preview…")
            .hexpand(true)
            .width_chars(5)
            .max_length(1024)
            .build();
        entry.update_property(&[gtk::accessible::Property::Label("Find in preview")]);
        let status = gtk::Label::new(None);
        status.add_css_class("dim-label");
        status.add_css_class("caption");
        let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        row.set_margin_top(4);
        row.set_margin_bottom(4);
        row.set_margin_start(6);
        row.set_margin_end(6);
        row.append(&entry);
        row.append(&status);
        row.append(&buttons);
        let panel = gtk::Revealer::builder()
            .child(&row)
            .transition_type(gtk::RevealerTransitionType::SlideDown)
            .transition_duration(160)
            .build();
        Self {
            panel,
            entry,
            status,
            buttons,
            cancel: Default::default(),
        }
    }

    pub fn connect(&self, d: &Rc<Drawer>) {
        for (name, label, step) in [
            ("go-up-symbolic", "Previous match", -1),
            ("go-down-symbolic", "Next match", 1),
            ("window-close-symbolic", "Close preview find", 0),
        ] {
            let button = icon(name, label);
            button.add_css_class("flat");
            self.buttons.append(&button);
            button.connect_clicked(glib::clone!(
                #[weak]
                d,
                move |_| {
                    if step == 0 {
                        d.find.close(&d);
                    } else {
                        d.find.run(&d, step);
                    }
                }
            ));
        }
        self.entry.connect_changed(glib::clone!(
            #[weak]
            d,
            move |_| d.find.run(&d, 0)
        ));
        self.entry.connect_activate(glib::clone!(
            #[weak]
            d,
            move |_| d.find.run(&d, 1)
        ));
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        keys.connect_key_pressed(glib::clone!(
            #[weak]
            d,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_, key, _, mods| {
                if key == gtk::gdk::Key::Return && mods.contains(gtk::gdk::ModifierType::SHIFT_MASK)
                {
                    d.find.run(&d, -1);
                    return glib::Propagation::Stop;
                }
                glib::Propagation::Proceed
            }
        ));
        self.entry.add_controller(keys);
    }

    pub fn close(&self, d: &Drawer) {
        if !self.panel.reveals_child() {
            return;
        }
        self.panel.set_reveal_child(false);
        self.cancel.borrow().store(true, Ordering::Relaxed);
        self.entry.set_text("");
        self.status.set_text("");
        for doc in d.web.borrow().iter() {
            doc.find("", 0, |_| {});
        }
        if let Some(source) = d.source.borrow().as_ref() {
            source.clear_find();
        }
    }

    fn run(&self, drawer: &Rc<Drawer>, step: i32) {
        if !self.panel.reveals_child() {
            return;
        }
        let cancel = Arc::new(AtomicBool::new(false));
        self.cancel
            .replace(cancel.clone())
            .store(true, Ordering::Relaxed);
        let query = self.entry.text().to_string();
        self.status
            .set_text(if query.is_empty() { "" } else { "…" });
        let weak = Rc::downgrade(drawer);
        glib::spawn_future_local(async move {
            if step == 0 && !query.is_empty() {
                glib::timeout_future(Duration::from_millis(100)).await;
            }
            let Some(d) = weak.upgrade().filter(|_| !cancel.load(Ordering::Relaxed)) else {
                return;
            };
            let status = d.find.status.downgrade();
            let active = cancel.clone();
            let reply = move |text: &str| {
                if !active.load(Ordering::Relaxed)
                    && let Some(label) = status.upgrade()
                {
                    label.set_text(text);
                }
            };
            if let Some(doc) = d.web.borrow().iter().find(|doc| doc.view.is_mapped()) {
                doc.find(&query, step, reply);
            } else if let Some(source) = d.source.borrow().as_ref() {
                source.find(query, step, cancel, reply);
            }
        });
    }
}
