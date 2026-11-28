use crate::session::Session;
use gtk::{gdk, glib, graphene, prelude::*, subclass::prelude::*};
use jam_client::Terminal;
use jam_core::Request;
use std::cell::{Cell, OnceCell, RefCell};

mod imp {
    use super::*;
    #[derive(Default)]
    pub struct TerminalPane {
        pub(super) terminal: RefCell<Option<Terminal>>,
        pub(super) texture: RefCell<Option<gdk::Texture>>,
        pub(super) preedit: RefCell<String>,
        pub(super) cursor: Cell<(i32, i32)>,
        pub(super) im: gtk::IMMulticontext,
        pub(super) session: OnceCell<Session>,
        pub(super) id: OnceCell<String>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for TerminalPane {
        const NAME: &'static str = "JamTerminalPane";
        type Type = super::TerminalPane;
        type ParentType = gtk::TextView;
    }
    impl ObjectImpl for TerminalPane {
        fn dispose(&self) {
            self.im.set_client_widget(None::<&gtk::Widget>);
            self.terminal.take();
            self.texture.take();
        }
    }
    impl WidgetImpl for TerminalPane {
        fn measure(&self, _orientation: gtk::Orientation, _for_size: i32) -> (i32, i32, i32, i32) {
            // The PTY follows the allocation; its output never dictates the window size.
            (32, 32, -1, -1)
        }
        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let pane = self.obj();
            let bounds = graphene::Rect::new(0., 0., pane.width() as f32, pane.height() as f32);
            snapshot.append_color(&gdk::RGBA::BLACK, &bounds);
            if let Some(texture) = self.texture.borrow().as_ref() {
                snapshot.append_texture(texture, &bounds);
            }
            let preedit = self.preedit.borrow();
            if !preedit.is_empty() {
                let (x, y) = self.cursor.get();
                snapshot.save();
                snapshot.translate(&graphene::Point::new(x as f32, y as f32));
                let layout = pane.create_pango_layout(Some(&preedit));
                let (width, height) = layout.pixel_size();
                snapshot.append_color(
                    &gdk::RGBA::BLACK,
                    &graphene::Rect::new(0., 0., width as f32, height as f32),
                );
                snapshot.append_layout(&layout, &gdk::RGBA::WHITE);
                snapshot.restore();
            }
        }
    }
    impl TextViewImpl for TerminalPane {}
}
glib::wrapper! {
    pub struct TerminalPane(ObjectSubclass<imp::TerminalPane>)
        @extends gtk::TextView, gtk::Widget,
        @implements gtk::Accessible, gtk::AccessibleText, gtk::Buildable, gtk::ConstraintTarget, gtk::Scrollable;
}

impl TerminalPane {
    pub fn new(id: &str, session: Session) -> anyhow::Result<Self> {
        let terminal = Terminal::offscreen(id)?;
        let obj: Self = glib::Object::builder()
            .property("editable", false)
            .property("cursor-visible", false)
            .property("hexpand", true)
            .property("vexpand", true)
            .property("focusable", true)
            .build();
        let imp = obj.imp();
        imp.terminal.replace(Some(terminal));
        imp.id.set(id.to_owned()).unwrap();
        imp.session.set(session).ok().unwrap();
        obj.update_property(&[gtk::accessible::Property::Label("Terminal")]);
        obj.connect_input();
        obj.add_tick_callback(|pane, _| {
            pane.refresh();
            glib::ControlFlow::Continue
        });
        Ok(obj)
    }

    fn refresh(&self) {
        let Some(native) = self.native() else { return };
        let Some(surface) = native.surface() else {
            return;
        };
        let scale = surface.scale() as f32;
        let (w, h) = (
            (self.width() as f32 * scale).round() as u32,
            (self.height() as f32 * scale).round() as u32,
        );
        if w == 0 || h == 0 {
            return;
        }
        let owns = self
            .root()
            .and_downcast::<gtk::Window>()
            .is_some_and(|window| window.is_active());
        let imp = self.imp();
        let update = imp
            .terminal
            .borrow_mut()
            .as_mut()
            .and_then(|t| t.update(w, h, w, h, scale, owns));
        let Some(update) = update else { return };
        if let Some(pixels) = update.pixels {
            let texture = gdk::MemoryTexture::new(
                pixels.width as i32,
                pixels.height as i32,
                gdk::MemoryFormat::R8g8b8a8,
                &glib::Bytes::from_owned(pixels.rgba),
                pixels.width as usize * 4,
            );
            imp.texture.replace(Some(texture.upcast()));
            self.queue_draw();
        }
        if let Some(text) = update.text {
            self.buffer().set_text(&text);
        }
        if let Some(error) = update.error {
            self.set_tooltip_text(Some(&error));
        }
        let x = (update.frame.cursor.0 as f32 * (8.4 * scale).round() / scale) as i32;
        let y = (update.frame.cursor.1 as f32 * (19.0 * scale).round() / scale) as i32;
        if imp.cursor.replace((x, y)) != (x, y) {
            imp.im
                .set_cursor_location(&gdk::Rectangle::new(x, y, 9, 19));
        }
    }

    fn id(&self) -> String {
        self.imp().id.get().unwrap().clone()
    }

    fn send(&self, request: Request) {
        if let Err(e) = self.imp().session.get().unwrap().send(request) {
            eprintln!("Jam: {e}");
            self.set_tooltip_text(Some(&e.to_string()));
        }
    }

    fn connect_input(&self) {
        let im = &self.imp().im;
        im.set_client_widget(Some(self));
        im.connect_commit(glib::clone!(
            #[weak(rename_to=pane)]
            self,
            move |_, text| {
                if !text.is_empty() {
                    pane.send(Request::Send {
                        pane: pane.id(),
                        data: text.as_bytes().to_vec(),
                    });
                }
            }
        ));
        im.connect_preedit_changed(glib::clone!(
            #[weak(rename_to=pane)]
            self,
            move |im| {
                pane.imp()
                    .preedit
                    .replace(im.preedit_string().0.to_string());
                pane.queue_draw();
            }
        ));
        let focus = gtk::EventControllerFocus::new();
        focus.connect_enter(glib::clone!(
            #[weak(rename_to=pane)]
            self,
            move |_| {
                pane.imp().im.focus_in();
                if let Some(terminal) = pane.imp().terminal.borrow_mut().as_mut() {
                    terminal.reclaim_size();
                }
                pane.send(Request::FocusPane { pane: pane.id() });
            }
        ));
        focus.connect_leave(glib::clone!(
            #[weak(rename_to=pane)]
            self,
            move |_| {
                pane.imp().im.reset();
                pane.imp().im.focus_out();
            }
        ));
        self.add_controller(focus);
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        keys.connect_key_pressed(glib::clone!(
            #[weak(rename_to=pane)]
            self,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |controller, key, code, state| {
                if pane.shortcut(key, state) {
                    return glib::Propagation::Stop;
                }
                if controller
                    .current_event()
                    .is_some_and(|event| pane.imp().im.filter_keypress(event))
                {
                    return glib::Propagation::Stop;
                }
                pane.key(key, code, state, false);
                glib::Propagation::Stop
            }
        ));
        keys.connect_key_released(glib::clone!(
            #[weak(rename_to=pane)]
            self,
            move |controller, key, code, state| {
                if !controller
                    .current_event()
                    .is_some_and(|event| pane.imp().im.filter_keypress(event))
                {
                    pane.key(key, code, state, true);
                }
            }
        ));
        self.add_controller(keys);
    }

    fn shortcut(&self, key: gdk::Key, state: gdk::ModifierType) -> bool {
        if state.intersects(gdk::ModifierType::SUPER_MASK | gdk::ModifierType::META_MASK)
            || !self.imp().preedit.borrow().is_empty()
        {
            return false;
        }
        let Some(c) = key.to_unicode() else {
            return false;
        };
        let mut parts = Vec::new();
        for (flag, name) in [
            (gdk::ModifierType::CONTROL_MASK, "ctrl"),
            (gdk::ModifierType::SHIFT_MASK, "shift"),
            (gdk::ModifierType::ALT_MASK, "alt"),
        ] {
            if state.contains(flag) {
                parts.push(name);
            }
        }
        if parts.is_empty() {
            return false;
        }
        let chord = format!("{}+{}", parts.join("+"), c.to_ascii_lowercase());
        let bindings = &self.imp().session.get().unwrap().bindings;
        for (action, vertical) in [("split_right", false), ("split_down", true)] {
            if bindings
                .get(action)
                .is_some_and(|keys| keys.contains(&chord))
            {
                self.send(Request::Split {
                    pane: self.id(),
                    vertical,
                });
                return true;
            }
        }
        false
    }

    fn key(&self, key: gdk::Key, code: u32, state: gdk::ModifierType, release: bool) {
        let mut mods = 0;
        for (flag, bit) in [
            (gdk::ModifierType::SHIFT_MASK, 1),
            (gdk::ModifierType::CONTROL_MASK, 2),
            (gdk::ModifierType::ALT_MASK, 4),
            (gdk::ModifierType::SUPER_MASK, 8),
        ] {
            if state.contains(flag) {
                mods |= bit;
            }
        }
        let text = key
            .to_unicode()
            .filter(|c| !c.is_control())
            .map(String::from)
            .unwrap_or_default();
        self.send(Request::Key {
            pane: self.id(),
            key: physical_key(code) as u32,
            text,
            mods,
            release,
        });
    }
}

// Wayland GDK reports XKB keycodes (Linux evdev code plus eight). Ghostty's
// physical key is independent of layout; GTK supplies localized text separately.
fn physical_key(code: u32) -> libghostty_vt::key::Key {
    use libghostty_vt::key::Key::*;
    match code.checked_sub(8) {
        Some(1) => Escape,
        Some(n @ 2..=11) => [
            Digit1, Digit2, Digit3, Digit4, Digit5, Digit6, Digit7, Digit8, Digit9, Digit0,
        ][n as usize - 2],
        Some(12) => Minus,
        Some(13) => Equal,
        Some(14) => Backspace,
        Some(15) => Tab,
        Some(n @ 16..=25) => [Q, W, E, R, T, Y, U, I, O, P][n as usize - 16],
        Some(26) => BracketLeft,
        Some(27) => BracketRight,
        Some(28) => Enter,
        Some(29) => ControlLeft,
        Some(n @ 30..=38) => [A, S, D, F, G, H, J, K, L][n as usize - 30],
        Some(39) => Semicolon,
        Some(40) => Quote,
        Some(41) => Backquote,
        Some(42) => ShiftLeft,
        Some(43) => Backslash,
        Some(n @ 44..=50) => [Z, X, C, V, B, N, M][n as usize - 44],
        Some(51) => Comma,
        Some(52) => Period,
        Some(53) => Slash,
        Some(54) => ShiftRight,
        Some(56) => AltLeft,
        Some(57) => Space,
        Some(58) => CapsLock,
        Some(n @ 59..=68) => [F1, F2, F3, F4, F5, F6, F7, F8, F9, F10][n as usize - 59],
        Some(87) => F11,
        Some(88) => F12,
        Some(96) => NumpadEnter,
        Some(97) => ControlRight,
        Some(100) => AltRight,
        Some(102) => Home,
        Some(103) => ArrowUp,
        Some(104) => PageUp,
        Some(105) => ArrowLeft,
        Some(106) => ArrowRight,
        Some(107) => End,
        Some(108) => ArrowDown,
        Some(109) => PageDown,
        Some(110) => Insert,
        Some(111) => Delete,
        Some(125) => MetaLeft,
        Some(126) => MetaRight,
        _ => Unidentified,
    }
}
