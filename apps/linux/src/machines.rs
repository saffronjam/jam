use crate::{session::Selection, sidebar::transition, window::Desktop};
use adw::prelude::*;
use gtk::{Orientation, gio, glib};
use jam_core::{Message, Request, input};
pub(crate) use management::{Action as ServerAction, ServerPrompt};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::Duration,
};
mod inspection;
mod management;

#[derive(Clone, Copy)]
pub(super) enum MenuAction {
    Reconnect,
    Disconnect,
    Edit,
    Remove,
    Inspect,
    Update,
    Restart,
    Takeover,
    UpdateJam,
    CancelUpdate,
}

#[gtk::test]
fn narrow_sidebar_truncates_the_machine_name_before_its_status() {
    adw::init().unwrap();
    let machine = Machine::new(
        "remote",
        "Fixture diagnostics with a name that exceeds the narrow sidebar",
    );
    machine.last_error.replace("Connection lost".into());
    machine.preview_status("Server unavailable");
    let heading = machine.group_heading();
    let retry = heading.last_child().and_downcast::<gtk::Label>().unwrap();
    assert_eq!(retry.text().as_str(), "Retrying soon");
    for (row, label) in [(&machine.row, &machine.status), (&heading, &retry)] {
        row.allocate(196, 32, -1, None);
        assert!(label.width() > 0);
        assert!(!label.layout().is_ellipsized(), "{}", label.text());
    }
}

#[gtk::test]
fn reconnect_tracks_machine_state_in_an_open_menu() {
    adw::init().unwrap();
    let machine = Machine::new("remote", "Long remote machine name");
    let reconnect = gio::SimpleAction::new("reconnect", None);
    let disconnect = gio::SimpleAction::new("disconnect", None);
    machine.bind_connection_action(&reconnect, true);
    machine.bind_connection_action(&disconnect, false);
    let page = machine.unavailable();
    let spinner = page.first_child().and_downcast::<gtk::Spinner>().unwrap();
    assert!(spinner.is_spinning());
    for (state, can_connect, can_disconnect) in [
        ("Connected", false, true),
        ("Updating…", false, false),
        ("Offline", true, false),
    ] {
        machine.preview_status(state);
        assert_eq!(reconnect.is_enabled(), can_connect);
        assert_eq!(disconnect.is_enabled(), can_disconnect);
    }
    machine.reconnect();
    assert!(spinner.is_spinning());
    assert!(!reconnect.is_enabled());
}

fn os_icon(platform: &str, distro: &str) -> String {
    let name = match (platform, distro) {
        ("macos", _) => "apple",
        (
            "linux",
            "ubuntu" | "debian" | "fedora" | "almalinux" | "centos" | "linuxmint" | "nixos",
        ) => distro,
        ("linux", "rhel") => "redhat",
        ("linux", "rocky") => "rockylinux",
        ("linux", "arch") => "archlinux",
        ("linux", "opensuse" | "opensuse-leap" | "opensuse-tumbleweed") => "opensuse",
        ("linux", _) => "linux",
        _ => {
            return "computer-symbolic".into();
        }
    };
    format!("jam-machine-{name}-symbolic")
}

/// Shared empty state for an active workspace whose server became unavailable.
pub(super) struct Unavailable {
    pub view: gtk::Box,
    icon: gtk::Image,
    title: gtk::Label,
    machine: gtk::Label,
    spinner: gtk::Spinner,
    reconnect: gtk::Button,
    action: gtk::Revealer,
}

impl Unavailable {
    pub fn new(name: &str) -> Self {
        let view = gtk::Box::builder()
            .orientation(Orientation::Vertical)
            .halign(gtk::Align::Center)
            .valign(gtk::Align::Center)
            .spacing(6)
            .build();
        let icon = gtk::Image::builder()
            .pixel_size(40)
            .margin_bottom(8)
            .css_classes(["dim-label"])
            .accessible_role(gtk::AccessibleRole::Presentation)
            .build();
        let title = gtk::Label::builder().css_classes(["title-2"]).build();
        let machine = gtk::Label::builder()
            .label(name)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .css_classes(["dim-label"])
            .build();
        let reconnect = gtk::Button::builder()
            .label("Reconnect")
            .halign(gtk::Align::Center)
            .margin_top(12)
            .build();
        let action = gtk::Revealer::builder()
            .transition_type(gtk::RevealerTransitionType::SlideDown)
            .transition_duration(180)
            .child(&reconnect)
            .build();
        let spinner = gtk::Spinner::new();
        view.append(&spinner);
        view.append(&icon);
        view.append(&title);
        view.append(&machine);
        view.append(&action);
        Self {
            view,
            icon,
            title,
            machine,
            spinner,
            reconnect,
            action,
        }
    }
    pub fn on_reconnect(&self, callback: impl Fn() + 'static) {
        self.reconnect.connect_clicked(move |_| callback());
    }
    pub fn update(&self, status: &str) {
        let connecting = connecting(status);
        self.spinner.set_spinning(connecting);
        self.spinner.set_visible(connecting);
        self.machine.set_visible(!connecting);
        self.icon.set_visible(!connecting);
        self.title.set_ellipsize(gtk::pango::EllipsizeMode::End);
        if connecting {
            self.title
                .set_label(&format!("Connecting to {}…", self.machine.text()));
            self.title.set_css_classes(&["dim-label"]);
            self.action.set_reveal_child(false);
            return;
        }
        self.title.set_css_classes(&["title-2"]);
        let (title, icon) = match status {
            "Server unavailable" | "Connection timed out" | "Offline" | "Connected" | "" => {
                ("Offline", "network-offline-symbolic")
            }
            "Disconnected" => (status, "network-offline-symbolic"),
            s if s.ends_with('…') => (s, "software-update-available-symbolic"),
            _ => (status, "dialog-warning-symbolic"),
        };
        self.icon.set_icon_name(Some(icon));
        self.title.set_label(title);
        self.action.set_reveal_child(matches!(
            title,
            "Offline" | "Disconnected" | "Inspection failed"
        ));
    }
}

fn connecting(status: &str) -> bool {
    matches!(status, "Connecting…" | "Reconnecting…" | "Retrying…")
}

fn status_spinner(status: &gtk::Label) -> gtk::Spinner {
    let spinner = gtk::Spinner::new();
    status
        .bind_property("label", &spinner, "spinning")
        .transform_to(|_, s: String| Some(connecting(&s)))
        .sync_create()
        .build();
    spinner
        .bind_property("spinning", &spinner, "visible")
        .sync_create()
        .build();
    spinner
}

pub struct Machine {
    pub view: gtk::Revealer,
    row: gtk::Box,
    pub name: String,
    pub home: std::cell::RefCell<String>,
    endpoint: String,
    status: gtk::Label,
    unavailable: std::cell::OnceCell<Unavailable>,
    open_details: Option<gtk::Button>,
    indicator: gtk::Box,
    offline: Cell<bool>,
    paused: Cell<bool>,
    generation: Cell<u64>,
    interactive: Cell<bool>,
    warning: gtk::MenuButton,
    warning_slide: gtk::Revealer,
    last_error: std::cell::RefCell<String>,
    details: std::cell::RefCell<Option<(adw::Dialog, gtk::Label)>>,
    inspection: RefCell<Option<inspection::Cached>>,
    control: management::Control,
    capabilities: std::cell::RefCell<Vec<String>>,
    icon: gtk::Image,
}

impl Machine {
    pub(super) fn icon_name(&self) -> Option<glib::GString> {
        self.icon.icon_name()
    }

    pub fn new(endpoint: &str, name: &str) -> Rc<Self> {
        let row = gtk::Box::builder()
            .orientation(Orientation::Horizontal)
            .spacing(0)
            .hexpand(true)
            .css_classes(["jam-machine-row"])
            .accessible_role(gtk::AccessibleRole::Group)
            .build();
        row.update_property(&[
            gtk::accessible::Property::Label(name),
            gtk::accessible::Property::Description(&format!("machine.{name}")),
        ]);
        let indicator = gtk::Box::builder()
            .valign(gtk::Align::Center)
            .accessible_role(gtk::AccessibleRole::Img)
            .build();
        let content = gtk::Box::new(Orientation::Horizontal, 7);
        content.append(&indicator);
        let icon = gtk::Image::from_icon_name("computer-symbolic");
        content.append(&icon);
        let label = gtk::Label::builder()
            .label(name)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .xalign(0.)
            .hexpand(true)
            .build();
        label.add_css_class("heading");
        content.append(&label);
        let status = gtk::Label::new(None);
        status.add_css_class("caption");
        let spinner = status_spinner(&status);
        spinner
            .bind_property("visible", &indicator, "visible")
            .invert_boolean()
            .sync_create()
            .build();
        content.prepend(&spinner);
        status
            .bind_property("label", &status, "visible")
            .transform_to(|_, label: String| Some(!label.is_empty()))
            .sync_create()
            .build();
        content.append(&status);
        let open_details = if endpoint.is_empty() {
            content.set_hexpand(true);
            content.set_margin_start(10);
            content.set_margin_end(10);
            row.append(&content);
            None
        } else {
            let button = gtk::Button::builder()
                .hexpand(true)
                .css_classes(["flat", "jam-machine-open"])
                .child(&content)
                .build();
            button.update_property(&[gtk::accessible::Property::Label(name)]);
            button.update_relation(&[gtk::accessible::Relation::DescribedBy(&[
                status.upcast_ref()
            ])]);
            row.append(&button);
            Some(button)
        };
        let warning = gtk::MenuButton::builder()
            .icon_name("dialog-warning-symbolic")
            .has_frame(false)
            .tooltip_text(format!("Session persistence warning for {name}"))
            .build();
        warning.update_property(&[gtk::accessible::Property::Label(&format!(
            "Session persistence warning for {name}"
        ))]);
        warning.add_css_class("jam-machine-status");
        warning.set_margin_end(6);
        let warning_slide = transition::new(gtk::RevealerTransitionType::SlideLeft, 220);
        warning_slide.set_child(Some(&warning));
        row.append(&warning_slide);
        let view = transition::new(gtk::RevealerTransitionType::SlideUp, 240);
        view.set_child(Some(&row));
        let machine = Rc::new(Self {
            view,
            row,
            name: name.into(),
            home: Default::default(),
            endpoint: endpoint.into(),
            status,
            unavailable: Default::default(),
            open_details,
            indicator,
            offline: Cell::new(!endpoint.is_empty()),
            paused: Cell::default(),
            generation: Cell::default(),
            interactive: Cell::default(),
            warning,
            warning_slide,
            last_error: Default::default(),
            details: Default::default(),
            inspection: Default::default(),
            control: Default::default(),
            capabilities: Default::default(),
            icon,
        });
        if machine.connected() {
            machine.set_status("", "connected");
        } else {
            machine.set_status("Connecting…", "offline");
        }
        machine
    }

    pub fn invalidate(&self) {
        self.inspection.take();
        self.control.invalidate();
        self.generation.set(self.generation.get().wrapping_add(1));
    }

    pub(super) fn observe_local_layout(
        self: &Rc<Self>,
        desktop: &Rc<Desktop>,
        mut changes: futures_channel::mpsc::Receiver<()>,
    ) {
        use futures_util::StreamExt;
        let machine = Rc::downgrade(self);
        let desktop = Rc::downgrade(desktop);
        glib::spawn_future_local(async move {
            while changes.next().await.is_some() {
                let Some(machine) = machine.upgrade() else {
                    break;
                };
                if machine.control.busy.get() {
                    continue;
                }
                let generation = machine.generation.get();
                let result = gio::spawn_blocking(crate::session::local_layout).await;
                let Some(desktop) = desktop.upgrade() else {
                    break;
                };
                if generation != machine.generation.get() {
                    continue;
                }
                match result {
                    Ok(Ok(layout)) => desktop.refresh_state("", layout, false),
                    Ok(Err(error)) => desktop.error(&format!("{error:#}")),
                    Err(_) => desktop.error("Could not read the local workspace layout"),
                }
            }
        });
    }

    pub fn group_heading(self: &Rc<Self>) -> gtk::Box {
        let line = gtk::Box::new(Orientation::Horizontal, 8);
        line.add_css_class("jam-machine-heading");
        if !self.endpoint.is_empty() {
            line.add_css_class("remote");
        }
        let icon = gtk::Image::from_icon_name("computer-symbolic");
        self.icon
            .bind_property("icon-name", &icon, "icon-name")
            .sync_create()
            .build();
        icon.set_pixel_size(14);
        icon.set_accessible_role(gtk::AccessibleRole::Presentation);
        line.append(&icon);
        let name = gtk::Label::builder()
            .label(&self.name)
            .xalign(0.)
            .hexpand(true)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .build();
        let status = gtk::Label::new(None);
        status.add_css_class("jam-machine-detail");
        line.append(&status_spinner(&self.status));
        status.set_single_line_mode(true);
        status.set_label(&self.group_status());
        self.status.connect_closure(
            "notify::label",
            false,
            glib::closure_local!(
                #[watch]
                status,
                #[weak(rename_to=machine)]
                self,
                move |_: gtk::Label, _: glib::ParamSpec| status.set_label(&machine.group_status())
            ),
        );
        line.append(&name);
        line.append(&status);
        line
    }

    pub fn supports(&self, feature: &str) -> bool {
        self.connected() && self.capabilities.borrow().iter().any(|f| f == feature)
    }

    pub fn set_os(&self, platform: &str, distro: &str) {
        if !self.endpoint.is_empty() {
            self.icon.set_icon_name(Some(&os_icon(platform, distro)));
        }
    }

    pub(super) fn unavailable(self: &Rc<Self>) -> &gtk::Box {
        &self
            .unavailable
            .get_or_init(|| {
                let page = Unavailable::new(&self.name);
                page.update(&self.status.text());
                page.on_reconnect(glib::clone!(
                    #[weak(rename_to=machine)]
                    self,
                    move || machine.reconnect()
                ));
                self.status.connect_label_notify(glib::clone!(
                    #[weak(rename_to=machine)]
                    self,
                    move |status| {
                        if let Some(page) = machine.unavailable.get() {
                            page.update(&status.text());
                        }
                    }
                ));
                page
            })
            .view
    }

    pub(super) fn workspace_available(&self) -> bool {
        self.connected() && !self.control.busy.get()
    }

    pub fn connected(&self) -> bool {
        !self.offline.get()
    }

    pub fn bind_available(self: &Rc<Self>, action: &gio::SimpleAction) {
        action.set_enabled(self.connected());
        self.status.connect_closure(
            "notify::label",
            false,
            glib::closure_local!(
                #[watch]
                action,
                #[weak(rename_to=machine)]
                self,
                move |_: gtk::Label, _: glib::ParamSpec| {
                    action.set_enabled(machine.connected());
                }
            ),
        );
    }

    fn group_status(&self) -> glib::GString {
        let text = self.status.text();
        if self.retrying(&text) {
            "Retrying soon".into()
        } else {
            text
        }
    }

    fn retrying(&self, text: &str) -> bool {
        !self.endpoint.is_empty()
            && self.offline.get()
            && !self.paused.get()
            && !self.control.busy.get()
            && matches!(text, "Server unavailable" | "Connection timed out")
            && !self.last_error.borrow().is_empty()
    }

    fn set_status(&self, text: &str, indicator: &str) {
        self.status.set_label(text);
        self.refresh_server_actions();
        if self.retrying(text) {
            self.row.set_tooltip_text(Some(&format!(
                "{}\nRetrying soon",
                self.last_error.borrow()
            )));
        } else {
            self.row.set_tooltip_text(None);
        }
        self.indicator
            .set_css_classes(&["jam-machine-dot", indicator]);
        let description = if text.is_empty() { "Connected" } else { text };
        self.indicator.set_tooltip_text(Some(description));
        self.indicator
            .update_property(&[gtk::accessible::Property::Label(description)]);
    }

    pub(super) fn preview_actions(&self) {
        let local = self.endpoint.is_empty();
        crate::menu::on_context(&self.row, move |row, x, y| {
            let _ = row.activate_action("debug.machine_menu", Some(&(local, x, y).to_variant()));
        });
        if let Some(button) = &self.open_details {
            button.set_action_name(Some("debug.inspect"));
        }
    }

    pub(super) fn menu_anchor(&self) -> &gtk::Widget {
        self.row.upcast_ref()
    }

    pub(super) fn preview_status(&self, label: &str) {
        self.preview_server_status(label);
        if let Some(button) = &self.open_details {
            button.set_sensitive(!self.control.busy.get());
        }
        self.offline.set(!matches!(
            label,
            "Connected" | "Update available" | "Update scheduled" | "Persistence warning"
        ));
        self.set_status(
            label,
            if matches!(
                label,
                "Update available"
                    | "Client too old"
                    | "Recovery required"
                    | "Takeover required"
                    | "Persistence warning"
                    | "Inspection failed"
            ) {
                "attention"
            } else if self.connected() {
                "connected"
            } else {
                "offline"
            },
        );
    }

    pub fn reconnect(&self) {
        if self.control.busy.get() || self.interactive.get() {
            return;
        }
        self.invalidate();
        self.paused.set(false);
        self.interactive.set(true);
        self.set_status("Connecting…", "offline");
        if let Some((_, status)) = self.details.borrow().as_ref() {
            status.set_label("Connecting…");
        }
    }

    pub fn connect(self: &Rc<Self>, desktop: &Rc<Desktop>) {
        self.watch_server(desktop);
        if let Some(button) = &self.open_details {
            button.connect_clicked(glib::clone!(
                #[weak(rename_to=machine)]
                self,
                #[weak]
                desktop,
                move |_| machine.open_server_details(&desktop)
            ));
        }
        let popover = gtk::Popover::builder()
            .position(gtk::PositionType::Right)
            .autohide(true)
            .build();
        let body = gtk::Box::builder()
            .orientation(Orientation::Vertical)
            .spacing(10)
            .margin_start(12)
            .margin_end(12)
            .margin_top(12)
            .margin_bottom(12)
            .build();
        let title = gtk::Label::builder()
            .label("Session persistence is not enabled")
            .xalign(0.)
            .css_classes(["heading"])
            .build();
        body.append(&title);
        body.append(&gtk::Label::builder().label(format!("{} is connected, but its terminals may stop when you log out of the remote machine.", self.name))
            .xalign(0.).wrap(true).max_width_chars(38).build());
        let enable = gtk::Button::with_label("Enable Persistence");
        enable.set_halign(gtk::Align::End);
        body.append(&enable);
        popover.set_child(Some(&body));
        self.warning.set_popover(Some(&popover));
        enable.connect_clicked(glib::clone!(
            #[weak(rename_to=machine)]
            self,
            #[weak]
            desktop,
            #[weak]
            popover,
            move |button| {
                button.set_sensitive(false);
                let endpoint = machine.endpoint.clone();
                glib::spawn_future_local(glib::clone!(
                    #[weak]
                    machine,
                    #[weak]
                    desktop,
                    #[weak]
                    popover,
                    #[weak]
                    button,
                    async move {
                        let result = gio::spawn_blocking(move || {
                            jam_core::remote::enable_persistence(&endpoint)
                        })
                        .await;
                        button.set_sensitive(true);
                        match result {
                            Ok(Ok(())) => {
                                popover.popdown();
                                transition::show(&machine.warning_slide, false);
                            }
                            Ok(Err(err)) => desktop.error(&err.to_string()),
                            Err(_) => desktop.error("Could not enable session persistence"),
                        }
                    }
                ));
            }
        ));
        self.context(desktop, &self.row);
        let weak = Rc::downgrade(desktop);
        let machine = Rc::downgrade(self);
        let mut usage_wakeup = desktop.usage.poll_wakeup(&self.endpoint);
        glib::spawn_future_local(async move {
            use futures_util::{FutureExt, StreamExt};
            let mut incarnation = None;
            let mut last_config = None;
            loop {
                futures_util::select! {
                    _ = glib::timeout_future(Duration::from_secs(3)).fuse() => {},
                    wake = usage_wakeup.next().fuse() => if wake.is_none() { break; }
                }
                let (Some(machine), Some(desktop)) = (machine.upgrade(), weak.upgrade()) else {
                    break;
                };
                if !desktop.view.is_mapped() || machine.paused.get() || machine.control.busy.get() {
                    continue;
                }
                let endpoint = machine.endpoint.clone();
                let generation = machine.generation.get();
                let warned = machine.warning_slide.reveals_child();
                let interactive = machine.interactive.get();
                let config = desktop.host_settings();
                let settings_changed = last_config.as_ref() != Some(&config);
                let next_config = config.clone();
                let previous_incarnation = incarnation.clone();
                let missing_caps = machine.capabilities.borrow().is_empty();
                let probe = gio::spawn_blocking(move || {
                    let socket = jam_client::endpoint::path(&endpoint)?;
                    let (reply, persistent) = if endpoint.is_empty() {
                        (jam_core::call_at(&socket, Request::HostInfo)?, None)
                    } else {
                        let connect = || jam_core::remote::attached(&endpoint);
                        if interactive {
                            let helper = std::env::current_exe()?
                                .into_os_string()
                                .into_string()
                                .map_err(|_| {
                                    anyhow::anyhow!("SSH prompt executable path is not UTF-8")
                                })?;
                            jam_core::remote::interactive(Some(helper), connect)?
                        } else {
                            connect()?
                        }
                    };
                    if let Message::HostInfo {
                        incarnation, home, ..
                    } = reply
                    {
                        input::observe_server(&socket, &incarnation);
                        if !endpoint.is_empty()
                            && (previous_incarnation.as_ref() != Some(&incarnation)
                                || settings_changed)
                        {
                            jam_client::endpoint::call(
                                &endpoint,
                                Request::Configure { settings: config },
                            )?;
                        }
                        let layout = match jam_client::endpoint::call(&endpoint, Request::State)? {
                            Message::State(state) => state,
                            _ => anyhow::bail!("Could not read workspaces"),
                        };
                        let usage = match jam_client::endpoint::call(&endpoint, Request::AgentUsage)
                        {
                            Ok(Message::AgentUsage(reports)) => Some(reports),
                            _ => None,
                        };
                        let caps = if missing_caps
                            || previous_incarnation.as_ref() != Some(&incarnation)
                        {
                            match jam_client::endpoint::call(&endpoint, Request::Capabilities) {
                                Ok(Message::Capabilities(caps)) => Some(caps),
                                _ => Some(Vec::new()),
                            }
                        } else {
                            None
                        };
                        anyhow::Ok((incarnation, home, layout, persistent, usage, caps))
                    } else {
                        anyhow::bail!("Could not read server identity")
                    }
                })
                .await;
                if generation != machine.generation.get() {
                    continue;
                }
                machine.interactive.set(false);
                match probe {
                    Ok(Ok((current, home, layout, persistent, usage, caps))) => {
                        machine.home.replace(home);
                        if let Some(caps) = caps {
                            machine.capabilities.replace(caps);
                        }
                        last_config = Some(next_config);
                        desktop
                            .usage
                            .update(&machine.endpoint, &machine.name, usage);
                        let recovered = machine.offline.replace(false);
                        machine.show_server_status();
                        // Enable Persistence may have completed while this probe ran.
                        if machine.warning_slide.reveals_child() == warned {
                            transition::show(&machine.warning_slide, persistent == Some(false));
                        }
                        machine.last_error.take();
                        let replaced = incarnation.as_ref().is_some_and(|old| old != &current);
                        desktop.refresh_state(&machine.endpoint, layout, replaced);
                        if recovered {
                            desktop.set_machine_connected(&machine.endpoint, true);
                        }
                        let details = recovered.then(|| machine.details.take()).flatten();
                        if let Some((dialog, _)) = details {
                            dialog.close();
                        }
                        if replaced || recovered {
                            machine.inspection.take();
                        }
                        if replaced && machine.endpoint.is_empty() {
                            // Discard observations still reading the previous server.
                            machine
                                .generation
                                .set(machine.generation.get().wrapping_add(1));
                        }
                        incarnation = Some(current);
                    }
                    result => {
                        desktop.usage.update(&machine.endpoint, &machine.name, None);
                        if !machine.offline.replace(true) {
                            machine.inspection.take();
                            desktop.set_machine_connected(&machine.endpoint, false);
                        }
                        transition::show(&machine.warning_slide, false);
                        let error = match result {
                            Ok(Err(e)) => format!("{e:#}"),
                            _ => "Server unavailable".into(),
                        };
                        if !machine.endpoint.is_empty() {
                            if let Some((_, status)) = machine.details.borrow().as_ref() {
                                status.set_label(&error);
                            } else if interactive {
                                desktop.error_with_retry(
                                    &error,
                                    glib::clone!(
                                        #[weak]
                                        machine,
                                        move || machine.reconnect()
                                    ),
                                );
                            }
                        }
                        machine.last_error.replace(error);
                        machine.show_server_status();
                    }
                }
            }
        });
    }

    fn context(self: &Rc<Self>, desktop: &Rc<Desktop>, row: &gtk::Box) {
        crate::menu::on_context(
            row,
            glib::clone!(
                #[weak(rename_to=machine)]
                self,
                #[weak]
                desktop,
                move |parent, x, y| {
                    machine.popup_menu(
                        parent,
                        x,
                        y,
                        glib::clone!(
                            #[weak]
                            machine,
                            #[weak]
                            desktop,
                            move |action| {
                                use MenuAction::*;
                                match action {
                                    Reconnect => machine.reconnect(),
                                    Disconnect => {
                                        machine.paused.set(true);
                                        machine.offline.set(true);
                                        desktop.set_machine_connected(&machine.endpoint, false);
                                        machine.interactive.set(false);
                                        machine.invalidate();
                                        transition::show(&machine.warning_slide, false);
                                        machine.set_status("Disconnected", "offline");
                                        desktop.usage.update(
                                            &machine.endpoint,
                                            &machine.name,
                                            None,
                                        );
                                        let id = machine.endpoint.clone();
                                        gio::spawn_blocking(move || {
                                            jam_core::remote::disconnect(&id)
                                        });
                                    }
                                    Edit => editor(&desktop, Some(&machine)),
                                    Remove => match jam_core::remote::remove(&machine.endpoint) {
                                        Ok(()) => {
                                            machine.paused.set(true);
                                            machine.invalidate();
                                            let id = machine.endpoint.clone();
                                            gio::spawn_blocking(move || {
                                                jam_core::remote::disconnect(&id)
                                            });
                                            desktop.sidebar.load_machines(&desktop);
                                            desktop.select(Selection::Keep);
                                        }
                                        Err(e) => desktop.error(&e.to_string()),
                                    },
                                    other => machine.server_action(&desktop, other),
                                }
                            }
                        ),
                    );
                }
            ),
        );
    }
    pub(super) fn popup_menu(
        &self,
        parent: &impl IsA<gtk::Widget>,
        x: f64,
        y: f64,
        dispatch: impl Fn(MenuAction) + 'static,
    ) {
        use MenuAction::*;
        let dispatch = Rc::new(dispatch);
        let action = |name, command| {
            let item = gio::SimpleAction::new(name, None);
            let dispatch = dispatch.clone();
            item.connect_activate(move |_, _| dispatch(command));
            item
        };
        let mut connection = Vec::new();
        let mut removal = Vec::new();
        if self.offline.get() {
            let offline = gio::SimpleAction::new("offline", None);
            offline.set_enabled(false);
            connection.push(("Offline", offline));
        }
        let reconnect = action("reconnect", Reconnect);
        self.bind_connection_action(&reconnect, true);
        connection.push(("Reconnect", reconnect));
        if !self.endpoint.is_empty() {
            let disconnect = action("disconnect", Disconnect);
            self.bind_connection_action(&disconnect, false);
            connection.push(("Disconnect", disconnect));
            connection.push(("Edit Remote…", action("edit", Edit)));
            removal.push(("Remove Remote", action("remove", Remove)));
        }
        let mut server = Vec::new();
        self.server_menu(action, &mut server);
        crate::menu::popup(parent, x, y, &[&connection, &server, &removal]);
    }

    fn inspect(self: &Rc<Self>, desktop: &Rc<Desktop>) {
        if let Some((dialog, _)) = self.details.borrow().as_ref() {
            dialog.present(Some(&desktop.view));
            return;
        }
        let sheet = crate::sheet::Sheet::new(&format!("Server — {}", self.name));
        sheet.divider();
        let (dialog, content, retry, _) =
            crate::creation::form_with_footer(sheet, "Close", "Retry");
        dialog.set_content_width(540);
        let facts = gtk::Grid::builder()
            .row_spacing(8)
            .column_spacing(22)
            .build();
        facts.set_visible(false);
        let status = gtk::Label::builder()
            .wrap(true)
            .wrap_mode(gtk::pango::WrapMode::WordChar)
            .selectable(true)
            .xalign(0.)
            .build();
        content.append(&facts);
        content.append(&status);
        dialog.set_focus(Some(&retry));
        let load = glib::clone!(
            #[weak(rename_to=machine)]
            self,
            #[weak]
            desktop,
            #[weak]
            status,
            #[weak]
            facts,
            #[weak]
            retry,
            move || {
                facts.set_visible(false);
                status.set_visible(true);
                status.set_label("Inspecting this server without stopping running sessions…");
                if !machine.endpoint.is_empty() && machine.offline.get() {
                    if machine.interactive.get() || machine.last_error.borrow().is_empty() {
                        status.set_label("Connecting…");
                    } else {
                        status.set_label(&format!(
                            "Inspect this server without stopping running sessions.\n{}",
                            machine.last_error.borrow()
                        ));
                    }
                    return;
                }
                let request = machine.control_request(&desktop, "status");
                let name = machine.name.clone();
                let offline = machine.offline.get();
                let status = status.clone();
                let facts = facts.clone();
                retry.set_sensitive(false);
                glib::spawn_future_local(async move {
                    let info =
                        gio::spawn_blocking(move || jam_core::server_control::manage(&request))
                            .await;
                    retry.set_sensitive(true);
                    let message = match info {
                        Ok(Ok(info)) if info["compatible"] == true => {
                            while let Some(child) = facts.first_child() {
                                facts.remove(&child);
                            }
                            for (i, (key, value)) in [
                                ("Status", "Server running".to_string()),
                                (
                                    "Version",
                                    info["release_version"]
                                        .as_str()
                                        .unwrap_or("Unknown")
                                        .to_owned(),
                                ),
                                (
                                    "Running terminals",
                                    info["terminals"]
                                        .as_u64()
                                        .map_or_else(|| "Unknown".into(), |n| n.to_string()),
                                ),
                            ]
                            .into_iter()
                            .enumerate()
                            {
                                facts.attach(
                                    &gtk::Label::builder()
                                        .label(key)
                                        .xalign(0.)
                                        .css_classes(["dim-label"])
                                        .build(),
                                    0,
                                    i as i32,
                                    1,
                                    1,
                                );
                                facts.attach(
                                    &gtk::Label::builder()
                                        .label(value)
                                        .selectable(true)
                                        .xalign(0.)
                                        .build(),
                                    1,
                                    i as i32,
                                    1,
                                    1,
                                );
                            }
                            facts.set_visible(true);
                            status.set_visible(false);
                            return;
                        }
                        _ if offline => format!("{name} server is not responding"),
                        Ok(Ok(info)) => info["error"]
                            .as_str()
                            .unwrap_or("Server unavailable")
                            .to_owned(),
                        Ok(Err(e)) => e.to_string(),
                        Err(_) => String::from("Could not inspect server"),
                    };
                    status.set_label(&format!(
                        "Inspect this server without stopping running sessions.\n{message}"
                    ));
                });
            }
        );
        load();
        retry.connect_clicked(glib::clone!(
            #[weak(rename_to=machine)]
            self,
            move |_| {
                if !machine.endpoint.is_empty() && machine.offline.get() {
                    if !machine.interactive.get() {
                        machine.reconnect();
                    }
                } else {
                    load();
                }
            }
        ));
        dialog.connect_closed(glib::clone!(
            #[weak(rename_to=machine)]
            self,
            move |_| {
                machine.details.take();
            }
        ));
        self.details.replace(Some((dialog.clone(), status)));
        dialog.present(Some(&desktop.view));
    }

    fn control_request(&self, desktop: &Desktop, action: &str) -> serde_json::Value {
        let artifacts = desktop
            .daemon
            .parent()
            .and_then(|p| p.parent())
            .map(|p| p.join("share/jam/servers"));
        serde_json::json!({"action":action, "endpoint": self.endpoint, "daemon":desktop.daemon, "artifacts":artifacts})
    }
}

pub fn editor(desktop: &Rc<Desktop>, machine: Option<&Machine>) {
    let Some(machine) = machine else {
        inspection::open(desktop, None);
        return;
    };
    let (dialog, body, save) = crate::creation::form("Edit Machine", "Cancel", "Save");
    let name = crate::creation::field("Name");
    let address = gtk::Label::builder()
        .css_classes(["monospace"])
        .xalign(0.)
        .wrap(true)
        .wrap_mode(gtk::pango::WrapMode::WordChar)
        .selectable(true)
        .build();
    let error = crate::sheet::status();
    error.set_css_classes(&["error"]);
    name.set_text(&machine.name);
    let id = machine.endpoint.clone();
    match jam_core::remote::list() {
        Ok(entries) => {
            let Some(entry) = entries.iter().find(|entry| entry.id == id) else {
                return;
            };
            address.set_text(&entry.destination);
        }
        Err(e) => {
            desktop.error(&e.to_string());
            return;
        }
    }
    body.append(&name);
    body.append(
        &gtk::Label::builder()
            .label("SSH destination")
            .xalign(0.)
            .css_classes(["caption", "dim-label"])
            .build(),
    );
    body.append(&address);
    body.append(&error);
    dialog.set_focus(Some(&name));
    name.connect_changed(glib::clone!(
        #[weak]
        save,
        move |entry| save.set_sensitive(!entry.text().trim().is_empty())
    ));
    save.connect_clicked(glib::clone!(
        #[weak]
        dialog,
        #[weak]
        desktop,
        move |_| {
            match jam_core::remote::rename(&id, name.text().trim().to_owned()) {
                Ok(()) => {
                    dialog.close();
                    desktop.sidebar.load_machines(&desktop);
                    desktop.select(Selection::Keep);
                }
                Err(e) => error.set_label(&e.to_string()),
            }
        }
    ));
    dialog.present(Some(&desktop.view));
}
