use crate::session::Session;
use gtk::{gdk, glib, graphene, prelude::*, subclass::prelude::*};
use jam_client::Terminal;
use jam_core::Request;
use std::cell::{Cell, OnceCell, RefCell};
use std::collections::HashMap;

fn file_target(token: &str, local_pane: bool) -> Option<jam_client::links::Location> {
    let Some((scheme, rest)) = token.split_once("://") else {
        return jam_client::links::file(token);
    };
    if !scheme.eq_ignore_ascii_case("file") {
        return None;
    }
    // OSC 8 links from Codex include the originating hostname. Never route
    // a foreign authority to a local path or use it to pick a different pane.
    let (host, encoded) = rest.split_once('/')?;
    if !host.is_empty()
        && !host.eq_ignore_ascii_case("localhost")
        && !(local_pane && host.eq_ignore_ascii_case(&glib::host_name()))
    {
        return None;
    }
    let (path, _) = glib::filename_from_uri(&format!("file:///{encoded}")).ok()?;
    jam_client::links::file(path.to_str()?)
}

#[test]
fn terminal_file_links_accept_the_local_host_and_decode_the_path_once() {
    let host = glib::host_name();
    for authority in ["", "localhost", host.as_str()] {
        let uri = format!("file://{authority}/tmp/first%20image%2520.png");
        assert_eq!(
            file_target(&uri, true).unwrap().path,
            "/tmp/first image%20.png"
        );
    }
    assert!(file_target("file://unrelated.invalid/tmp/test.png", true).is_none());
    assert!(file_target("file://unrelated.invalid/tmp/test.png", false).is_none());
    assert_eq!(file_target("src/main.rs:22", true).unwrap().line, Some(22));
}

mod imp {
    use super::*;
    #[derive(Default)]
    pub struct TerminalPane {
        pub(super) terminal: RefCell<Option<Terminal>>,
        pub(super) background: Cell<Option<gdk::RGBA>>,
        pub(super) held_grid: Cell<Option<(i32, i32)>>,
        pub(super) texture: RefCell<Option<gdk::Texture>>,
        pub(super) preedit: RefCell<String>,
        pub(super) filtering: Cell<Option<(gdk::Key, u32, gdk::ModifierType)>>,
        pub(super) pressed: RefCell<HashMap<u32, (gdk::Key, gdk::ModifierType)>>,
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
            snapshot.append_color(
                &self
                    .background
                    .get()
                    .expect("terminal palette initialized before mapping"),
                &bounds,
            );
            if let Some(texture) = self.texture.borrow().as_ref() {
                // Clip the last complete frame at its original pixel size
                // until the renderer supplies one for the settled viewport.
                let scale = pane
                    .native()
                    .and_then(|n| n.surface())
                    .map_or(1., |s| s.scale() as f32);
                let image = graphene::Rect::new(
                    0.,
                    0.,
                    texture.width() as f32 / scale,
                    texture.height() as f32 / scale,
                );
                snapshot.push_clip(&bounds);
                snapshot.append_texture(texture, &image);
                snapshot.pop();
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
        // Coalesce PTY and render-worker notifications. A finished frame can reach
        // this compositor refresh even when it missed the widget’s previous tick.
        use futures_util::StreamExt;
        let (wake, mut frames) = futures_channel::mpsc::channel(0);
        let wake = std::sync::Mutex::new(wake);
        let modifiers = gdk::Display::default().map_or_else(Vec::new, |display| {
            let formats = display.dmabuf_formats();
            (0..formats.n_formats())
                .map(|i| formats.format(i))
                .filter_map(|(format, modifier)| {
                    (format == jam_client::TERMINAL_FOURCC).then_some(modifier)
                })
                .collect()
        });
        let terminal = Terminal::with_dmabuf(
            id,
            modifiers,
            std::sync::Arc::new(move || {
                let _ = wake.lock().unwrap().try_send(());
            }),
        )?;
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
        obj.apply_colors();
        obj.connect_input();
        obj.with_mirror(|mirror| mirror.set_visible(false));
        obj.connect_map(|pane| {
            pane.with_mirror(|mirror| mirror.set_visible(true));
        });
        obj.connect_unmap(|pane| {
            pane.with_mirror(|mirror| mirror.set_visible(false));
        });
        crate::pointer::install(&obj);
        let weak = obj.downgrade();
        glib::spawn_future_local(async move {
            while frames.next().await.is_some() {
                let Some(pane) = weak.upgrade() else { break };
                if pane.is_mapped() {
                    pane.refresh();
                }
            }
        });
        obj.add_tick_callback(|pane, _| {
            pane.refresh();
            glib::ControlFlow::Continue
        });
        Ok(obj)
    }

    pub fn apply_colors(&self) {
        self.theme_colors(self.imp().session.get().unwrap().theme.get());
    }

    pub fn theme_colors(&self, theme: crate::theme::Theme) {
        let p = theme.palette(adw::StyleManager::default().is_dark());
        let channel = |shift: u32| ((p.surface >> shift) & 255) as f32 / 255.;
        self.imp().background.set(Some(gdk::RGBA::new(
            channel(16),
            channel(8),
            channel(0),
            1.,
        )));
        self.queue_draw();
        if let Some(terminal) = self.imp().terminal.borrow_mut().as_mut() {
            terminal.set_colors(p.foreground, p.surface);
        }
    }

    /// The daemon has closed the PTY. Keep its last texture for the collapsing card.
    pub(super) fn stop_rendering(&self) {
        self.imp().terminal.take();
    }

    // A drag previews a new layout. Avoid reflowing the PTY until the drop.
    pub(super) fn hold_grid(&self, hold: bool) {
        self.imp()
            .held_grid
            .set(hold.then(|| (self.width(), self.height())));
        self.queue_draw();
    }

    fn refresh(&self) {
        // The mirror continues receiving output. Leave both the displayed
        // texture and PTY geometry untouched during divider animations.
        let parent_split = |w: &gtk::Widget| w.parent()?.ancestor(gtk::Paned::static_type());
        if std::iter::successors(parent_split(self.upcast_ref()), parent_split)
            .any(|split| split.has_css_class("jam-resizing"))
        {
            return;
        }
        let Some(native) = self.native() else { return };
        let Some(surface) = native.surface() else {
            return;
        };
        let scale = surface.scale() as f32;
        let (width, height) = self
            .imp()
            .held_grid
            .get()
            .unwrap_or_else(|| (self.width(), self.height()));
        let (w, h) = (
            (width as f32 * scale).round() as u32,
            (height as f32 * scale).round() as u32,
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
        if let Some(frame) = update.dmabuf {
            match shared_texture(&self.display(), frame) {
                Ok(texture) => {
                    static FIRST: std::sync::Once = std::sync::Once::new();
                    FIRST.call_once(|| {
                        crate::debug(format_args!(
                            "Presenting terminal frames using Vulkan DMA-BUF"
                        ))
                    });
                    imp.texture.replace(Some(texture));
                    self.queue_draw();
                }
                Err(error) => {
                    crate::debug(format_args!(
                        "GDK declined the shared terminal texture: {error}"
                    ));
                    if let Some(terminal) = imp.terminal.borrow_mut().as_mut() {
                        terminal.use_memory_texture();
                    }
                }
            }
        }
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
        if self.tooltip_text().as_deref() != update.error.as_deref() {
            self.set_tooltip_text(update.error.as_deref());
        }
        if let Some(text) = update.clipboard_text {
            self.clipboard().set_text(&text);
        }
        let x = (update.frame.cursor.0 as f32 * (8.4 * scale).round() / scale) as i32;
        let y = (update.frame.cursor.1 as f32 * (19.0 * scale).round() / scale) as i32;
        if imp.cursor.replace((x, y)) != (x, y) {
            imp.im
                .set_cursor_location(&gdk::Rectangle::new(x, y, 9, 19));
        }
    }

    pub(super) fn with_mirror<T>(
        &self,
        f: impl FnOnce(&jam_core::client::Mirror) -> T,
    ) -> Option<T> {
        self.imp().terminal.borrow().as_ref().map(|t| f(t.mirror()))
    }
    pub(super) fn copy_on_select(&self) -> bool {
        self.imp()
            .session
            .get()
            .unwrap()
            .config
            .borrow()
            .copy_on_select
    }
    pub(super) fn cell_geometry(&self) -> (f32, u32, u32) {
        let scale = self
            .native()
            .and_then(|n| n.surface())
            .map_or(1., |s| s.scale() as f32);
        (
            scale,
            (8.4 * scale).round() as u32,
            (19. * scale).round() as u32,
        )
    }
    pub(super) fn open_target(&self, x: f64, y: f64) -> bool {
        use jam_client::links;
        let (scale, w, h) = self.cell_geometry();
        let hit = self
            .with_mirror(|m| {
                m.display.lock().unwrap().frame.link_at(
                    (x * scale as f64 / w as f64) as usize,
                    (y * scale as f64 / h as f64) as usize,
                )
            })
            .flatten();
        let Some(hit) = hit else {
            return false;
        };
        let candidate = hit["url"]
            .as_str()
            .or_else(|| links::token_at(hit["line"].as_str()?, hit["offset"].as_u64()? as usize));
        let Some(token) = candidate else {
            return false;
        };
        if let Ok(uri) = glib::Uri::parse(token, glib::UriFlags::NONE) {
            if matches!(uri.scheme().as_str(), "http" | "https") && uri.host().is_some() {
                gtk::UriLauncher::new(token).launch(
                    self.root().and_downcast::<gtk::Window>().as_ref(),
                    None::<&gtk::gio::Cancellable>,
                    |_| {},
                );
                return true;
            }
            if uri.scheme().as_str() != "file" && (token.contains("://") || hit["url"].is_string())
            {
                return false;
            }
        }
        let pane = self.id();
        let Some(location) = file_target(token, jam_client::endpoint::of(&pane).is_empty()) else {
            return false;
        };
        self.activate_action(
            "win.preview-file",
            Some(
                &(
                    pane,
                    location.path,
                    location.line.unwrap_or(0),
                    location.column.unwrap_or(0),
                )
                    .to_variant(),
            ),
        )
        .is_ok()
    }
    pub(super) fn mouse_tracking(&self) -> bool {
        self.with_mirror(|m| m.display.lock().unwrap().frame.mouse_tracking)
            .unwrap_or(false)
    }
    pub(super) fn selection_cell(&self, x: f64, y: f64) -> (i32, i32) {
        let (scale, w, h) = self.cell_geometry();
        (
            (x * f64::from(scale) / f64::from(w)).floor() as i32,
            (y * f64::from(scale) / f64::from(h)).floor() as i32,
        )
    }
    pub(super) fn copy_selection(&self, automatic: bool) {
        if let Some(text) = self
            .with_mirror(|m| m.selected_text())
            .filter(|t| !t.is_empty())
        {
            self.clipboard().set_text(&text);
            if automatic {
                let _ = self.activate_action("win.copied", None);
            }
        }
    }

    pub(super) fn id(&self) -> String {
        self.imp().id.get().unwrap().clone()
    }

    pub(super) fn send(&self, request: Request) {
        if let Err(e) = self.imp().session.get().unwrap().send(request) {
            jam_log::warn!("{e}");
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
                if let Some((key, code, mods)) = pane.imp().filtering.take()
                    && key.to_unicode().is_some_and(|c| text.chars().eq([c]))
                {
                    pane.key_down(key, code, mods);
                    return;
                }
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
                let id = pane.id();
                let _ = pane.activate_action("win.focus-pane", Some(&id.to_variant()));
                pane.send(Request::FocusPane { pane: id });
            }
        ));
        focus.connect_leave(glib::clone!(
            #[weak(rename_to=pane)]
            self,
            move |_| {
                // A pane can lose focus after its surface has already been detached.
                pane.imp().im.focus_out();
                pane.imp().im.reset();
                pane.imp().pressed.borrow_mut().clear();
                pane.with_mirror(|m| {
                    m.end_selection();
                    m.display.lock().unwrap().clipboard_gesture(false);
                });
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
                let event = controller.current_event();
                let text_level = event
                    .as_ref()
                    .and_then(|event| event.downcast_ref::<gdk::KeyEvent>())
                    .is_some_and(|event| {
                        event.level() >= 2
                            && key.to_unicode().is_some_and(|c| !c.is_control())
                            && !(state - event.consumed_modifiers()).intersects(
                                gdk::ModifierType::CONTROL_MASK | gdk::ModifierType::SUPER_MASK,
                            )
                    });
                if !text_level && pane.shortcut(key, code, state) {
                    return glib::Propagation::Stop;
                }
                if !text_level && pane.imp().preedit.borrow().is_empty() {
                    pane.imp().filtering.set(Some((key, code, state)));
                }
                let handled = controller
                    .current_event()
                    .is_some_and(|event| pane.imp().im.filter_keypress(event));
                pane.imp().filtering.set(None);
                if !handled && text_level {
                    if let Some(c) = key.to_unicode() {
                        pane.send(Request::Send {
                            pane: pane.id(),
                            data: c.to_string().into_bytes(),
                        });
                    }
                } else if !handled {
                    pane.key_down(key, code, state);
                }
                glib::Propagation::Stop
            }
        ));
        keys.connect_key_released(glib::clone!(
            #[weak(rename_to=pane)]
            self,
            move |controller, _, code, _| {
                if let Some(event) = controller.current_event() {
                    pane.imp().im.filter_keypress(event);
                }
                if let Some((key, state)) = pane.imp().pressed.borrow_mut().remove(&code) {
                    pane.key(key, code, state, true);
                }
            }
        ));
        self.add_controller(keys);
    }

    fn shortcut(&self, key: gdk::Key, code: u32, state: gdk::ModifierType) -> bool {
        if state.intersects(gdk::ModifierType::SUPER_MASK | gdk::ModifierType::META_MASK)
            || !self.imp().preedit.borrow().is_empty()
        {
            return false;
        }
        let Some(chord) = shortcut_chord(key, state) else {
            return false;
        };
        let config = self.imp().session.get().unwrap().config.borrow();
        if let Some(action) = bound_action(&config, &chord) {
            drop(config);
            return self.activate_action(&format!("win.{action}"), None).is_ok();
        }
        if chord == "ctrl+shift+c" {
            self.copy_selection(false);
            return true;
        }
        let session = self.imp().session.get().unwrap();
        let agent_shortcut = chord == "ctrl+v" && crate::clipboard::has_image(&self.clipboard());
        if chord == "ctrl+shift+v" || agent_shortcut {
            let fallback = agent_shortcut.then(|| self.key_request(key, code, state, false));
            match session.paste(self.id(), self.clipboard(), fallback) {
                Ok(()) if agent_shortcut => {
                    self.imp().pressed.borrow_mut().insert(code, (key, state));
                }
                Ok(()) => {}
                Err(error) => self.set_tooltip_text(Some(&error.to_string())),
            }
            return true;
        }
        false
    }

    fn key_down(&self, key: gdk::Key, code: u32, state: gdk::ModifierType) {
        self.imp().pressed.borrow_mut().insert(code, (key, state));
        self.key(key, code, state, false);
    }

    fn key(&self, key: gdk::Key, code: u32, state: gdk::ModifierType, release: bool) {
        self.send(self.key_request(key, code, state, release));
    }

    fn key_request(
        &self,
        key: gdk::Key,
        code: u32,
        state: gdk::ModifierType,
        release: bool,
    ) -> Request {
        let mods = modifiers(state);
        let text = key
            .to_unicode()
            .filter(|c| !c.is_control())
            .map(String::from)
            .unwrap_or_default();
        Request::Key {
            pane: self.id(),
            key: physical_key(code) as u32,
            text,
            mods,
            release,
        }
    }
}

fn shared_texture(
    display: &gdk::Display,
    frame: jam_client::Dmabuf,
) -> Result<gdk::Texture, glib::Error> {
    use std::os::fd::AsRawFd;
    let builder = gdk::DmabufTextureBuilder::new()
        .set_display(display)
        .set_width(frame.width)
        .set_height(frame.height)
        .set_fourcc(jam_client::TERMINAL_FOURCC)
        .set_modifier(frame.modifier)
        .set_n_planes(1)
        .set_stride(0, frame.stride)
        .set_offset(0, frame.offset);
    // GDK borrows the fd. Attach its owner to this immutable texture so it
    // remains valid even if GSK retains the frame after the widget is gone.
    unsafe {
        let texture = builder.set_fd(0, frame.fd.as_raw_fd()).build()?;
        texture.set_data("jam-dmabuf-fd", frame.fd);
        Ok(texture)
    }
}

pub(super) fn shortcut_chord(key: gdk::Key, state: gdk::ModifierType) -> Option<String> {
    if state.intersects(gdk::ModifierType::SUPER_MASK | gdk::ModifierType::META_MASK) {
        return None;
    }
    let c = key.to_unicode()?;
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
        return None;
    }
    Some(format!("{}+{}", parts.join("+"), c.to_ascii_lowercase()))
}

const LINUX_ALIASES: [(&str, &str, &str); 4] = [
    ("ctrl+o", "open_workspace", "cmd+o"),
    ("ctrl+g", "find_next", "cmd+g"),
    // Open Worktree owns Ctrl+Shift+G by default. Keep the old alias
    // when it is free and provide a non-conflicting shortcut as well.
    ("ctrl+shift+g", "find_previous", "shift+cmd+g"),
    ("ctrl+alt+g", "find_previous", "shift+cmd+g"),
];

pub(super) fn effective_bindings(config: &jam_core::config::Config, command: &str) -> String {
    let Some(bindings) = config.bindings.get(command) else {
        return String::new();
    };
    bindings
        .iter()
        .map(String::as_str)
        .filter(|s| !s.split('+').any(|m| m == "cmd"))
        .chain(LINUX_ALIASES.iter().filter_map(|&(chord, action, _)| {
            (action == command
                && !bindings.iter().any(|key| key == chord)
                && bound_action(config, chord).as_deref() == Some(action))
            .then_some(chord)
        }))
        .collect::<Vec<_>>()
        .join(", ")
}

pub(super) fn bound_action(config: &jam_core::config::Config, chord: &str) -> Option<String> {
    let bindings = &config.bindings;
    if let Some((action, _)) = bindings
        .iter()
        .find(|(_, keys)| keys.iter().any(|key| key == chord))
    {
        return Some(action.to_string());
    }
    // These actions have only a Command default in the shared file.
    // The Linux equivalent applies while the original default is intact.
    if let Some(&(_, action, original)) = LINUX_ALIASES.iter().find(|&&(key, _, _)| key == chord)
        && bindings
            .get(action)
            .is_some_and(|chords| matches!(chords.as_slice(), [key] if jam_core::config::normalize_chord(key).as_deref().ok() == Some(original)))
    {
        return Some(action.to_string());
    }
    None
}

pub(super) fn modifiers(state: gdk::ModifierType) -> u16 {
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
    mods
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
