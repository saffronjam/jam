use crate::{session::Selection, sidebar::transition, window::Desktop};
use adw::prelude::*;
use gtk::{Orientation, gio, glib};
use jam_core::{Message, Request, input};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::Duration,
};
mod inspection;
mod management;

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

pub struct Machine {
    pub view: gtk::Revealer,
    row: gtk::Box,
    pub name: String,
    pub home: std::cell::RefCell<String>,
    endpoint: String,
    status: gtk::Label,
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

    pub fn group_heading(&self) -> gtk::Box {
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
        status.set_single_line_mode(true);
        self.status
            .bind_property("label", &status, "label")
            .sync_create()
            .build();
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

    pub fn connected(&self) -> bool {
        !self.offline.get()
    }

    pub fn connection_message(&self) -> String {
        if self.connected() {
            "Connected".into()
        } else if !self.paused.get()
            && !self.control.busy.get()
            && !self.last_error.borrow().is_empty()
        {
            format!("{}\nRetrying soon", self.last_error.borrow())
        } else {
            self.status.text().into()
        }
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

    fn set_status(&self, text: &str, indicator: &str) {
        self.refresh_server_actions();
        self.status.set_label(text);
        self.indicator
            .set_css_classes(&["jam-machine-dot", indicator]);
        let description = if text.is_empty() { "Connected" } else { text };
        self.indicator.set_tooltip_text(Some(description));
        self.indicator
            .update_property(&[gtk::accessible::Property::Label(description)]);
    }

    pub fn reconnect(&self) {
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
                        if recovered {
                            desktop.set_machine_connected(&machine.endpoint, true);
                        }
                        machine.show_server_status();
                        // Enable Persistence may have completed while this probe ran.
                        if machine.warning_slide.reveals_child() == warned {
                            transition::show(&machine.warning_slide, persistent == Some(false));
                        }
                        machine.last_error.take();
                        let replaced = incarnation.as_ref().is_some_and(|old| old != &current);
                        desktop.refresh_state(&machine.endpoint, layout, replaced);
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
        let menu = gtk::GestureClick::new();
        menu.set_button(3);
        menu.set_propagation_phase(gtk::PropagationPhase::Capture);
        menu.connect_pressed(glib::clone!(
            #[weak(rename_to=machine)]
            self,
            #[weak]
            desktop,
            move |gesture, _, x, y| {
                let mut connection = Vec::new();
                let mut removal = Vec::new();
                if machine.offline.get() {
                    let offline = gio::SimpleAction::new("offline", None);
                    offline.set_enabled(false);
                    connection.push(("Offline", offline));
                }
                if !machine.endpoint.is_empty() {
                    let reconnect = gio::SimpleAction::new("reconnect", None);
                    reconnect.set_enabled(machine.offline.get());
                    reconnect.connect_activate(glib::clone!(
                        #[weak]
                        machine,
                        move |_, _| machine.reconnect()
                    ));
                    connection.push(("Reconnect", reconnect));
                    let disconnect = gio::SimpleAction::new("disconnect", None);
                    disconnect.set_enabled(!machine.offline.get());
                    disconnect.connect_activate(glib::clone!(
                        #[weak]
                        machine,
                        #[weak]
                        desktop,
                        move |_, _| {
                            machine.paused.set(true);
                            machine.offline.set(true);
                            desktop.set_machine_connected(&machine.endpoint, false);
                            machine.interactive.set(false);
                            machine.invalidate();
                            transition::show(&machine.warning_slide, false);
                            machine.set_status("Disconnected", "offline");
                            desktop.usage.update(&machine.endpoint, &machine.name, None);
                            let id = machine.endpoint.clone();
                            gio::spawn_blocking(move || jam_core::remote::disconnect(&id));
                        }
                    ));
                    connection.push(("Disconnect", disconnect));
                    let edit = gio::SimpleAction::new("edit", None);
                    edit.connect_activate(glib::clone!(
                        #[weak]
                        machine,
                        #[weak]
                        desktop,
                        move |_, _| editor(&desktop, Some(&machine))
                    ));
                    connection.push(("Edit Remote…", edit));
                    let remove = gio::SimpleAction::new("remove", None);
                    remove.connect_activate(glib::clone!(
                        #[weak]
                        machine,
                        #[weak]
                        desktop,
                        move |_, _| {
                            match jam_core::remote::remove(&machine.endpoint) {
                                Ok(()) => {
                                    machine.paused.set(true);
                                    machine.invalidate();
                                    let id = machine.endpoint.clone();
                                    gio::spawn_blocking(move || jam_core::remote::disconnect(&id));
                                    desktop.sidebar.load_machines(&desktop);
                                    desktop.select(Selection::Keep);
                                }
                                Err(e) => desktop.error(&e.to_string()),
                            }
                        }
                    ));
                    removal.push(("Remove Remote", remove));
                } else {
                    let add = gio::SimpleAction::new("add_remote", None);
                    add.connect_activate(glib::clone!(
                        #[weak]
                        desktop,
                        move |_, _| editor(&desktop, None)
                    ));
                    connection.push(("Add Remote…", add));
                }
                let mut server = Vec::new();
                machine.server_menu(&desktop, &mut server);
                let Some(parent) = gesture.widget() else {
                    return;
                };
                crate::menu::popup(&parent, x, y, &[&connection, &server, &removal]);
                gesture.set_state(gtk::EventSequenceState::Claimed);
            }
        ));
        row.add_controller(menu);
    }
    fn inspect(self: &Rc<Self>, desktop: &Rc<Desktop>) {
        if let Some((dialog, _)) = self.details.borrow().as_ref() {
            dialog.present(Some(&desktop.view));
            return;
        }
        let (dialog, content, retry) =
            crate::creation::form(&format!("Server — {}", self.name), "Close", "Retry");
        let description = gtk::Label::builder()
            .label("Inspect this server without stopping running sessions.")
            .wrap(true)
            .xalign(0.)
            .build();
        let status = gtk::Label::builder()
            .wrap(true)
            .wrap_mode(gtk::pango::WrapMode::WordChar)
            .selectable(true)
            .xalign(0.)
            .build();
        content.append(&description);
        content.append(&status);
        let load = glib::clone!(
            #[weak(rename_to=machine)]
            self,
            #[weak]
            desktop,
            #[weak]
            status,
            move || {
                if !machine.endpoint.is_empty() && machine.offline.get() {
                    if machine.interactive.get() || machine.last_error.borrow().is_empty() {
                        status.set_label("Connecting…");
                    } else {
                        status.set_label(&machine.last_error.borrow());
                    }
                    return;
                }
                let request = machine.control_request(&desktop, "status");
                let name = machine.name.clone();
                let offline = machine.offline.get();
                let status = status.clone();
                glib::spawn_future_local(async move {
                    let info =
                        gio::spawn_blocking(move || jam_core::server_control::manage(&request))
                            .await;
                    let message = match info {
                        Ok(Ok(info)) if info["compatible"] == true => {
                            let mut facts = vec![info["release_version"].as_str().map_or_else(
                                || "Jam server".into(),
                                |v| format!("Jam server {v}"),
                            )];
                            if let Some(count) = info["terminals"].as_u64() {
                                facts.push(format!(
                                    "{count} running terminal{}",
                                    if count == 1 { "" } else { "s" }
                                ));
                            }
                            if let Some(protocol) = info["protocol"].as_str() {
                                facts.push(format!("Protocol {protocol}"));
                            }
                            facts.join("\n")
                        }
                        _ if offline => format!("{name} server is not responding"),
                        Ok(Ok(info)) => info["error"]
                            .as_str()
                            .unwrap_or("Server unavailable")
                            .to_owned(),
                        Ok(Err(e)) => e.to_string(),
                        Err(_) => String::from("Could not inspect server"),
                    };
                    status.set_label(&message);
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
    let address = crate::creation::field("SSH destination");
    let error = gtk::Label::builder().wrap(true).xalign(0.).build();
    error.add_css_class("error");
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
    address.set_sensitive(false);
    body.append(&name);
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
