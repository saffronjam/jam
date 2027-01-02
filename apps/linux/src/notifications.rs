//! Window overlays for short copy feedback and actionable status messages.
use crate::motion;
use adw::prelude::*;
use gtk::{Align, Orientation, gio, glib};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::Duration,
};

const SETTINGS_ERROR: &str = "Could not load settings";

pub(super) struct Notifications {
    warning: Rc<Slot>,
    warning_message: RefCell<String>,
    update: Rc<Slot>,
    recovery: Rc<Slot>,
    quick: Rc<CopyToast>,
}

impl Notifications {
    pub fn install(
        window: Option<&adw::ApplicationWindow>,
        overlay: &gtk::Overlay,
        size: &gtk::DrawingArea,
    ) -> Self {
        let reader = gio::SettingsSchemaSource::default()
            .and_then(|source| source.lookup("org.gnome.desktop.a11y.applications", true))
            .filter(|schema| schema.has_key("screen-reader-enabled"))
            .map(|schema| gio::Settings::new_full(&schema, gio::SettingsBackend::NONE, None));
        let status = gtk::Box::new(Orientation::Vertical, 0);
        status.set_halign(Align::End);
        status.set_valign(Align::End);
        status.set_margin_end(20);
        status.set_margin_bottom(32);
        size.connect_resize(glib::clone!(
            #[weak]
            status,
            move |_, width, _| {
                status.set_width_request((width - 40).clamp(0, 312));
            }
        ));
        let warning = Slot::status(&status, reader.as_ref());
        let update = Slot::status(&status, reader.as_ref());
        let recovery = Slot::status(&status, reader.as_ref());
        for slot in [&warning, &update] {
            recovery
                .view
                .bind_property("reveal-child", &slot.view, "visible")
                .invert_boolean()
                .sync_create()
                .build();
        }
        if let Some(window) = window {
            window.connect_visible_dialog_notify(glib::clone!(
                #[weak]
                status,
                move |window| {
                    status.set_visible(window.visible_dialog().is_none());
                }
            ));
        }
        overlay.add_overlay(&status);

        Self {
            warning,
            warning_message: RefCell::default(),
            update,
            recovery,
            quick: CopyToast::install(overlay),
        }
    }

    pub fn dismiss_all(&self) {
        self.quick.dismiss();
        for slot in [&self.warning, &self.update, &self.recovery] {
            slot.dismiss();
        }
    }

    pub fn copied(&self, message: &str) {
        self.quick.show(message);
    }
}

struct CopyToast {
    pill: gtk::Box,
    label: gtk::Label,
    progress: Cell<f64>,
    tick: Cell<Option<gtk::TickCallbackId>>,
    timeout: Cell<Option<glib::SourceId>>,
}

impl CopyToast {
    fn install(overlay: &gtk::Overlay) -> Rc<Self> {
        let pill = gtk::Box::builder()
            .can_target(false)
            .visible(false)
            .orientation(Orientation::Horizontal)
            .spacing(6)
            .accessible_role(gtk::AccessibleRole::Status)
            .css_classes(["jam-copy-toast"])
            .build();
        pill.append(&gtk::Image::from_icon_name("object-select-symbolic"));
        let label = gtk::Label::new(None);
        pill.append(&label);
        overlay.add_overlay(&pill);
        // Only move the overlay. Keep the pill at its natural size throughout.
        overlay.connect_get_child_position(glib::clone!(
            #[weak]
            pill,
            #[upgrade_or]
            None,
            move |overlay, child| {
                if child != pill.upcast_ref::<gtk::Widget>() {
                    return None;
                }
                let size = pill.preferred_size().1;
                let offset = (motion::SHEET_TRAVEL * (1. - pill.opacity())).round() as i32;
                Some(gtk::gdk::Rectangle::new(
                    (overlay.width() - size.width()) / 2,
                    overlay.height() - size.height() - 14 + offset,
                    size.width(),
                    size.height(),
                ))
            }
        ));
        Rc::new(Self {
            pill,
            label,
            progress: Cell::new(0.),
            tick: Cell::new(None),
            timeout: Cell::new(None),
        })
    }

    fn show(self: &Rc<Self>, message: &str) {
        self.label.set_label(message);
        if let Some(id) = self.timeout.take() {
            id.remove();
        } else {
            self.pill.set_visible(true);
            self.slide(true);
        }
        self.timeout.set(Some(glib::timeout_add_local_once(
            Duration::from_millis(1250),
            glib::clone!(
                #[weak(rename_to=toast)]
                self,
                move || {
                    toast.timeout.take();
                    toast.slide(false);
                }
            ),
        )));
    }

    fn dismiss(self: &Rc<Self>) {
        if let Some(id) = self.timeout.take() {
            id.remove();
            self.slide(false);
        }
    }

    fn slide(self: &Rc<Self>, show: bool) {
        if let Some(tick) = self.tick.take() {
            tick.remove();
        }
        let from = self.progress.get();
        let to = if show { 1. } else { 0. };
        let duration = (motion::SHEET_MS as f64 * (to - from).abs()).round() as i64;
        self.tick.set(motion::interpolate(
            &self.pill,
            duration,
            glib::clone!(
                #[weak(rename_to=toast)]
                self,
                move |t| {
                    let p = from + (to - from) * t;
                    toast.progress.set(p);
                    toast.pill.set_opacity(motion::sheet_progress(p));
                    if let Some(parent) = toast.pill.parent() {
                        parent.queue_allocate();
                    }
                    if t == 1. {
                        toast.tick.take();
                        toast.pill.set_visible(show);
                    }
                }
            ),
        ));
    }
}

struct Slot {
    view: gtk::Revealer,
    timeout: RefCell<Option<glib::SourceId>>,
    hover: gtk::EventControllerMotion,
    focus: gtk::EventControllerFocus,
    expanded: Cell<bool>,
    reader: Option<gio::Settings>,
}

impl Slot {
    fn status(parent: &gtk::Box, reader: Option<&gio::Settings>) -> Rc<Self> {
        let slot = Rc::new(Self {
            view: gtk::Revealer::builder()
                .transition_type(gtk::RevealerTransitionType::SlideUp)
                .transition_duration(200)
                .css_classes(["jam-status-transition"])
                .build(),
            timeout: Default::default(),
            expanded: Cell::new(false),
            hover: gtk::EventControllerMotion::new(),
            focus: gtk::EventControllerFocus::new(),
            reader: reader.cloned(),
        });
        parent.append(&slot.view);
        slot.view.add_controller(slot.hover.clone());
        slot.view.add_controller(slot.focus.clone());
        slot.hover.connect_contains_pointer_notify(glib::clone!(
            #[weak]
            slot,
            move |_| slot.arm()
        ));
        slot.focus.connect_contains_focus_notify(glib::clone!(
            #[weak]
            slot,
            move |_| slot.arm()
        ));
        slot.view.connect_map(glib::clone!(
            #[weak]
            slot,
            move |_| slot.arm()
        ));
        slot.view.connect_unmap(glib::clone!(
            #[weak]
            slot,
            move |_| slot.cancel_timeout()
        ));
        if let Some(reader) = reader {
            reader.connect_changed(
                Some("screen-reader-enabled"),
                glib::clone!(
                    #[weak]
                    slot,
                    move |_, _| slot.arm()
                ),
            );
        }
        slot
    }

    fn cancel_timeout(&self) {
        if let Some(id) = self.timeout.take() {
            id.remove();
        }
    }

    fn arm(self: &Rc<Self>) {
        self.cancel_timeout();
        if self.view.reveals_child()
            && self.view.is_mapped()
            && !self.expanded.get()
            && !self.hover.contains_pointer()
            && !self.focus.contains_focus()
            && !self
                .reader
                .as_ref()
                .is_some_and(|s| s.boolean("screen-reader-enabled"))
        {
            self.timeout.replace(Some(glib::timeout_add_local_once(
                Duration::from_secs(8),
                glib::clone!(
                    #[weak(rename_to=slot)]
                    self,
                    move || {
                        slot.timeout.take();
                        slot.dismiss();
                    }
                ),
            )));
        }
    }

    fn show(self: &Rc<Self>, content: &gtk::Box) {
        self.expanded.set(false);
        self.view.set_child(Some(content));
        self.view.add_css_class("open");
        self.view.set_reveal_child(true);
        self.arm();
    }

    fn dismiss(&self) {
        self.cancel_timeout();
        self.view.remove_css_class("open");
        self.view.set_reveal_child(false);
    }

    fn dismiss_button(self: &Rc<Self>, name: &str) -> gtk::Button {
        let close = gtk::Button::builder()
            .icon_name("window-close-symbolic")
            .valign(Align::Start)
            .css_classes(["flat", "jam-toolbar-icon", "jam-status-close"])
            .build();
        close.update_property(&[gtk::accessible::Property::Label(name)]);
        close.connect_clicked(glib::clone!(
            #[weak(rename_to=slot)]
            self,
            move |_| slot.dismiss()
        ));
        close
    }
}

impl Notifications {
    pub fn showing_warning(&self, message: &str) -> bool {
        self.warning.view.reveals_child() && *self.warning_message.borrow() == message
    }

    pub fn settings_loaded(&self) {
        if self.warning_message.borrow().starts_with(SETTINGS_ERROR) {
            self.warning.dismiss();
        }
    }

    pub fn warning(&self, message: &str, retry: Option<Box<dyn Fn()>>) {
        message.clone_into(&mut self.warning_message.borrow_mut());
        let slot = &self.warning;
        let plain = plain_diagnostic(message);
        let summary = warning_summary(plain.trim());
        let card = warning_card(&label(&summary), &slot.dismiss_button("Dismiss warning"));
        let footer = gtk::Box::new(Orientation::Vertical, 0);
        let actions = buttons();
        if let Some(retry) = retry {
            let button = gtk::Button::with_label("Retry");
            button.connect_clicked(glib::clone!(
                #[weak]
                slot,
                move |_| {
                    slot.dismiss();
                    retry();
                }
            ));
            actions.append(&button);
        }
        if !plain.trim().is_empty() && plain.trim() != summary {
            let detail = label(&plain);
            detail.set_selectable(true);
            detail.add_css_class("caption");
            detail.set_max_width_chars(36);
            let scroll = gtk::ScrolledWindow::builder()
                .hscrollbar_policy(gtk::PolicyType::Never)
                .max_content_height(138)
                .propagate_natural_height(true)
                .child(&detail)
                .build();
            scroll.set_margin_bottom(12);
            let disclosure = gtk::Revealer::builder()
                .transition_type(gtk::RevealerTransitionType::SlideDown)
                .transition_duration(160)
                .child(&scroll)
                .build();
            footer.append(&disclosure);
            let details = gtk::Button::with_label("Details");
            details.connect_clicked(glib::clone!(
                #[weak]
                slot,
                #[weak]
                disclosure,
                move |button| {
                    let expanded = !disclosure.reveals_child();
                    slot.expanded.set(expanded);
                    disclosure.set_reveal_child(expanded);
                    button.set_label(if expanded { "Less" } else { "Details" });
                    slot.arm();
                }
            ));
            actions.append(&details);
            let copy = gtk::Button::with_label("Copy");
            let original = message.to_owned();
            copy.connect_clicked(move |b| b.clipboard().set_text(&original));
            actions.append(&copy);
        }
        if actions.first_child().is_some() {
            footer.append(&actions);
            card.append(&footer);
        }
        slot.show(&card);
    }

    pub fn update(&self, message: &str, version: Option<&str>) {
        let slot = &self.update;
        let card = card(gtk::AccessibleRole::Status);
        let row = gtk::Box::new(Orientation::Horizontal, 8);
        row.append(&label(message));
        row.append(&slot.dismiss_button("Dismiss update notification"));
        card.append(&row);
        if let Some(version) = version {
            let url = format!(
                "{}/releases/tag/v{}",
                env!("CARGO_PKG_REPOSITORY"),
                version.trim_start_matches('v')
            );
            let notes = gtk::Button::with_label("Open Release Notes");
            notes.connect_clicked(move |b| {
                gtk::UriLauncher::new(&url).launch(
                    b.root().and_downcast::<gtk::Window>().as_ref(),
                    gio::Cancellable::NONE,
                    |_| {},
                )
            });
            let actions = buttons();
            actions.append(&notes);
            card.append(&actions);
        }
        slot.show(&card);
    }

    pub fn dismiss_recovery(&self) {
        self.recovery.dismiss();
    }

    pub fn recovery(&self, recover: impl Fn() + 'static) {
        let slot = &self.recovery;
        let card = card(gtk::AccessibleRole::Alert);
        let title = label("A Jam upgrade was interrupted");
        title.add_css_class("heading");
        card.append(&title);
        card.append(&label(
            "Recover the installation before starting another upgrade.",
        ));
        let actions = buttons();
        let later = gtk::Button::with_label("Later");
        later.connect_clicked(glib::clone!(
            #[weak]
            slot,
            move |_| slot.dismiss()
        ));
        let open = gtk::Button::with_label("Recover…");
        open.connect_clicked(move |_| recover());
        actions.append(&later);
        actions.append(&open);
        card.append(&actions);
        slot.show(&card);
    }
}

pub(super) fn warning_card(summary: &gtk::Label, close: &gtk::Button) -> gtk::Box {
    let card = card(gtk::AccessibleRole::Alert);
    let heading = gtk::Box::new(Orientation::Horizontal, 10);
    let icon = gtk::Image::from_icon_name("dialog-warning-symbolic");
    icon.set_valign(Align::Center);
    icon.add_css_class("warning");
    heading.append(&icon);
    heading.append(summary);
    heading.append(close);
    card.append(&heading);
    card
}

fn label(message: &str) -> gtk::Label {
    gtk::Label::builder()
        .label(message)
        .hexpand(true)
        .xalign(0.)
        .wrap(true)
        .wrap_mode(gtk::pango::WrapMode::WordChar)
        .max_width_chars(30)
        .build()
}

fn card(role: gtk::AccessibleRole) -> gtk::Box {
    gtk::Box::builder()
        .orientation(Orientation::Vertical)
        .spacing(10)
        .margin_top(8)
        .css_classes(["jam-status-card"])
        .accessible_role(role)
        .build()
}

fn buttons() -> gtk::Box {
    let actions = gtk::Box::new(Orientation::Horizontal, 8);
    actions.set_halign(Align::End);
    actions
}

fn plain_diagnostic(message: &str) -> String {
    if message.contains('\x1b')
        && let Ok(Some(sgr)) = glib::Regex::new(
            r"\x1B\[[0-9:;]*m",
            glib::RegexCompileFlags::empty(),
            glib::RegexMatchFlags::empty(),
        )
        && let Ok(clean) = sgr.replace_literal(message, 0, "", glib::RegexMatchFlags::empty())
    {
        return clean.to_string();
    }
    message.to_owned()
}

fn warning_summary(clean: &str) -> String {
    if clean.starts_with(SETTINGS_ERROR) {
        return SETTINGS_ERROR.to_owned();
    }
    let lower = clean.to_lowercase();
    let friendly: &[(&[&str], &str)] = &[
        (
            &["local server is not responding"],
            "Local server is not responding.",
        ),
        (
            &["incompatible jam daemon", "protocol mismatch"],
            "The Jam server needs an update. Update it from Machines.",
        ),
        (
            &["permission denied (publickey", "authentication failed"],
            "SSH authentication failed. Check this machine’s SSH user and key.",
        ),
        (
            &["timed out", "operation timeout"],
            "The remote machine did not respond. Check your network or VPN, then retry.",
        ),
        (
            &["connection refused"],
            "The remote machine refused the connection. Check that SSH is running.",
        ),
        (
            &["no route to host", "could not resolve hostname"],
            "The remote machine could not be reached. Check its address and your network.",
        ),
        (
            &[
                "previous conversation was not linked",
                "previous session identity is unknown",
            ],
            "Jam could not identify the previous conversation. Choose a saved session or start a new conversation.",
        ),
        (
            &["codex response is too large"],
            "Jam could not read the full Codex reply for this conversation.",
        ),
        (
            &[
                "could not read the saved codex conversation",
                "could not resume",
                "no saved session found",
            ],
            "The saved agent conversation could not be resumed. Choose another saved session or start a new conversation.",
        ),
        (
            &["codex did not finish", "codex session service"],
            "Codex could not start. See Details for the reported error.",
        ),
        (
            &["not installed or executable"],
            "The selected agent is not installed on this machine. Install it before starting the coordinator.",
        ),
        (
            &["already has a coordinator"],
            "This workspace already has a coordinator. Open its Coordinator in the sidebar.",
        ),
        (
            &["pane is stopped or missing"],
            "This terminal session is no longer running.",
        ),
    ];
    for (matches, summary) in friendly {
        if matches.iter().any(|needle| lower.contains(needle)) {
            return summary.to_string();
        }
    }
    let first = clean.lines().next().unwrap_or_default();
    let headline = first.strip_prefix("Error: ").unwrap_or(first);
    let mut chars = headline.chars();
    let mut summary: String = chars.by_ref().take(180).collect();
    if chars.next().is_some() {
        summary.push('…');
    }
    summary
}

#[gtk::test]
fn settings_recovery_only_dismisses_the_settings_warning() {
    adw::init().unwrap();
    let overlay = gtk::Overlay::new();
    let size = gtk::DrawingArea::new();
    overlay.set_child(Some(&size));
    let notices = Notifications::install(None, &overlay, &size);
    let error = "Could not load settings: TOML parse error at line 3\ninvalid value";
    assert_eq!(warning_summary(error), SETTINGS_ERROR);
    notices.warning(error, None);
    assert!(notices.showing_warning(error));
    notices.settings_loaded();
    assert!(!notices.showing_warning(error));
    notices.warning("Connection refused", None);
    notices.settings_loaded();
    assert!(notices.showing_warning("Connection refused"));
}

#[gtk::test]
fn warning_icon_is_centered_and_dismissible() {
    adw::init().unwrap();
    let window = adw::ApplicationWindow::builder().build();
    let overlay = gtk::Overlay::new();
    let size = gtk::DrawingArea::new();
    overlay.set_child(Some(&size));
    window.set_content(Some(&overlay));
    let notices = Notifications::install(Some(&window), &overlay, &size);
    notices.warning("Could not load preview", None);
    assert!(notices.showing_warning("Could not load preview"));
    assert!(!notices.showing_warning("A different error"));
    let view = &notices.warning.view;
    assert!(view.reveals_child());
    let row = view.child().unwrap().first_child().unwrap();
    let icon = row.first_child().unwrap().downcast::<gtk::Image>().unwrap();
    assert_eq!(icon.valign(), Align::Center);
    let close = row.last_child().unwrap().downcast::<gtk::Button>().unwrap();
    close.emit_clicked();
    assert!(!view.reveals_child());
    assert!(!notices.showing_warning("Could not load preview"));
    window.close();
}

#[gtk::test]
fn copy_confirmation_rises_and_reverses_without_restarting() {
    let overlay = gtk::Overlay::new();
    let size = gtk::DrawingArea::new();
    overlay.set_child(Some(&size));
    let notices = Notifications::install(None, &overlay, &size);
    let pill = &notices.quick.pill;
    let window = gtk::Window::builder()
        .child(&overlay)
        .default_width(640)
        .default_height(360)
        .build();
    window.present();
    let clock = window.frame_clock().unwrap();
    let context = glib::MainContext::default();
    window.add_tick_callback(|_, _| glib::ControlFlow::Continue);
    let until = |ready: &dyn Fn() -> bool| {
        let start = clock.frame_counter();
        while !ready() {
            assert!(clock.frame_counter() - start < 120);
            context.iteration(true);
        }
    };
    until(&|| overlay.height() > 0);
    let bounds = || pill.compute_bounds(&overlay).unwrap();
    let settings = window.settings();
    let animations = settings.is_gtk_enable_animations();
    settings.set_gtk_enable_animations(true);
    notices.copied("Copied to clipboard");
    assert!(!pill.can_target());
    assert_eq!(pill.opacity(), 0.);
    until(&|| pill.opacity() >= 0.4);
    let entering = bounds();
    let opacity = pill.opacity();
    assert!(opacity < 1.);
    notices.copied("Copied to clipboard");
    assert_eq!(pill.opacity(), opacity);
    until(&|| notices.quick.progress.get() == 1.);
    let resting = bounds();
    assert_eq!(entering.width(), resting.width());
    assert_eq!(entering.height(), resting.height());
    assert_eq!(entering.x(), resting.x());
    assert!(entering.y() > resting.y());
    assert_eq!(
        resting.y() + resting.height(),
        overlay.height() as f32 - 14.
    );
    notices.dismiss_all();
    until(&|| pill.opacity() < 0.75);
    let leaving = pill.opacity();
    assert!(leaving > 0.);
    assert!(bounds().y() > resting.y());
    notices.copied("URL copied");
    assert_eq!(pill.opacity(), leaving);
    assert_eq!(notices.quick.label.label(), "URL copied");
    until(&|| notices.quick.progress.get() == 1.);
    notices.dismiss_all();
    until(&|| !pill.is_visible());

    settings.set_gtk_enable_animations(false);
    notices.copied("Copied");
    assert_eq!(pill.opacity(), 1.);
    notices.dismiss_all();
    assert!(!pill.is_visible());
    settings.set_gtk_enable_animations(animations);
    window.destroy();
}
