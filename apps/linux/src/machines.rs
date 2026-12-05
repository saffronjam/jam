use crate::{session::Selection, sidebar::transition, window::Desktop};
use adw::prelude::*;
use gtk::{Orientation, gio, glib};
use jam_core::{Message, Request, input};
use std::{cell::Cell, rc::Rc, time::Duration};
mod inspection;
mod management;

pub struct Machine {
    pub view: gtk::Revealer,
    row: gtk::Box,
    pub name: String,
    pub home: std::cell::RefCell<String>,
    endpoint: String,
    status: gtk::Label,
    status_button: gtk::Button,
    indicator: gtk::Box,
    offline: Cell<bool>,
    paused: Cell<bool>,
    generation: Cell<u64>,
    interactive: Cell<bool>,
    warning: gtk::Button,
    warning_slide: gtk::Revealer,
    last_error: std::cell::RefCell<String>,
    details: std::cell::RefCell<Option<(adw::Dialog, gtk::Label)>>,
    control: management::Control,
    capabilities: std::cell::RefCell<Vec<String>>,
    icon: gtk::Image,
}

impl Machine {
    pub fn new(endpoint: &str, name: &str) -> Rc<Self> {
        let row = gtk::Box::builder()
            .orientation(Orientation::Horizontal)
            .spacing(7)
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
        row.append(&indicator);
        let icon = gtk::Image::from_icon_name("computer-symbolic");
        row.append(&icon);
        let label = gtk::Label::builder()
            .label(name)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .xalign(0.)
            .hexpand(true)
            .build();
        label.add_css_class("heading");
        row.append(&label);
        let status = gtk::Label::new(None);
        status.add_css_class("caption");
        let status_button = gtk::Button::builder()
            .has_frame(false)
            .css_classes(["flat", "jam-machine-status"])
            .child(&status)
            .build();
        status
            .bind_property("label", &status_button, "visible")
            .transform_to(|_, label: String| Some(!label.is_empty()))
            .sync_create()
            .build();
        row.append(&status_button);
        let warning = gtk::Button::builder()
            .icon_name("dialog-warning-symbolic")
            .has_frame(false)
            .tooltip_text(format!("Session persistence warning for {name}"))
            .build();
        warning.update_property(&[gtk::accessible::Property::Label(&format!(
            "Session persistence warning for {name}"
        ))]);
        let controls = gtk::Box::new(Orientation::Horizontal, 2);
        controls.append(&row);
        let warning_slide = transition::new(gtk::RevealerTransitionType::SlideLeft, 220);
        warning_slide.set_child(Some(&warning));
        controls.append(&warning_slide);
        let view = transition::new(gtk::RevealerTransitionType::SlideUp, 240);
        view.set_child(Some(&controls));
        let machine = Rc::new(Self {
            view,
            row,
            name: name.into(),
            home: Default::default(),
            endpoint: endpoint.into(),
            status,
            status_button,
            indicator,
            offline: Cell::new(!endpoint.is_empty()),
            paused: Cell::default(),
            generation: Cell::default(),
            interactive: Cell::default(),
            warning,
            warning_slide,
            last_error: Default::default(),
            details: Default::default(),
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
        self.generation.set(self.generation.get().wrapping_add(1));
    }

    pub fn group_heading(self: &Rc<Self>, desktop: &Rc<Desktop>) -> gtk::Box {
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
        self.context(desktop, &line);
        line
    }

    pub fn supports(&self, feature: &str) -> bool {
        self.connected() && self.capabilities.borrow().iter().any(|f| f == feature)
    }

    pub fn set_os(&self, platform: &str, distro: &str) {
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
                self.icon.set_icon_name(Some("computer-symbolic"));
                return;
            }
        };
        self.icon
            .set_icon_name(Some(&format!("jam-machine-{name}-symbolic")));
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

    fn set_status(&self, text: &str, indicator: &str) {
        self.status.set_label(text);
        let actionable = indicator != "connected" && text != "Connecting…";
        self.status_button.set_can_target(actionable);
        self.status_button.set_focusable(actionable);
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
        self.status_button.connect_clicked(glib::clone!(
            #[weak(rename_to=machine)]
            self,
            #[weak]
            desktop,
            move |_| machine.open_status(&desktop)
        ));
        self.warning.connect_clicked(glib::clone!(#[weak(rename_to=machine)] self, #[weak] desktop, move |_| {
            let dialog = adw::AlertDialog::builder().heading("Keep sessions running after disconnect").body("Enable session persistence on this machine to keep terminals running after logout.").build();
            dialog.add_response("cancel","Cancel");
            dialog.add_response("enable","Enable Persistence");
            dialog.set_close_response("cancel");
            dialog.connect_response(Some("enable"),glib::clone!(#[weak] machine, #[weak] desktop, move |_,_| {
                let endpoint=machine.endpoint.clone();
                let weak=Rc::downgrade(&desktop);
                let warning=machine.warning_slide.downgrade();
                glib::spawn_future_local(async move {
                    match gio::spawn_blocking(move || jam_core::remote::enable_persistence(&endpoint)).await {
                        Ok(Ok(()))=>{if let Some(w)=warning.upgrade(){transition::show(&w, false);}}
                        Ok(Err(e))=>{if let Some(d)=weak.upgrade(){d.error(&e.to_string());}}
                        _=>{}
                    }
                });
            }));
            dialog.present(Some(&desktop.view));
        }));
        self.context(desktop, &self.row);
        let weak = Rc::downgrade(desktop);
        let machine = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let mut incarnation = None;
            let mut last_config = None;
            loop {
                glib::timeout_future(Duration::from_secs(3)).await;
                let (Some(machine), Some(desktop)) = (machine.upgrade(), weak.upgrade()) else {
                    break;
                };
                if !desktop.view.is_mapped() || machine.paused.get() || machine.control.busy.get() {
                    continue;
                }
                let endpoint = machine.endpoint.clone();
                let generation = machine.generation.get();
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
                        transition::show(&machine.warning_slide, persistent == Some(false));
                        machine.last_error.take();
                        let replaced = incarnation.as_ref().is_some_and(|old| old != &current);
                        desktop.refresh_state(&machine.endpoint, layout, replaced);
                        let details = recovered.then(|| machine.details.take()).flatten();
                        if let Some((dialog, _)) = details {
                            dialog.close();
                        }
                        if incarnation.as_ref().is_some_and(|old| old != &current) || recovered {
                            desktop.request(Request::State);
                        }
                        incarnation = Some(current);
                    }
                    result => {
                        desktop.usage.update(&machine.endpoint, &machine.name, None);
                        if !machine.offline.replace(true) {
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
                                desktop.error(&error);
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
                            machine
                                .generation
                                .set(machine.generation.get().wrapping_add(1));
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
                                    machine
                                        .generation
                                        .set(machine.generation.get().wrapping_add(1));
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
                            format!("Connected · {}", info["protocol"].as_str().unwrap_or(""))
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
