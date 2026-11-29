use crate::{session::Selection, window::Desktop};
use adw::prelude::*;
use gtk::{Orientation, gio, glib};
use jam_core::{Message, Request, input};
use std::{cell::Cell, rc::Rc, time::Duration};
mod management;

pub struct Machine {
    pub view: gtk::Box,
    button: gtk::Button,
    pub name: String,
    endpoint: String,
    status: gtk::Label,
    offline: Cell<bool>,
    paused: Cell<bool>,
    generation: Cell<u64>,
    interactive: Cell<bool>,
    warning: gtk::Button,
    last_error: std::cell::RefCell<String>,
    details: std::cell::RefCell<Option<adw::AlertDialog>>,
    control: management::Control,
}

impl Machine {
    pub fn new(endpoint: &str, name: &str) -> Rc<Self> {
        let button = gtk::Button::builder()
            .has_frame(false)
            .hexpand(true)
            .build();
        button.update_property(&[
            gtk::accessible::Property::Label(name),
            gtk::accessible::Property::Description(&format!("machine.{name}")),
        ]);
        let row = gtk::Box::new(Orientation::Horizontal, 7);
        row.append(&gtk::Image::from_icon_name(if endpoint.is_empty() {
            "computer-symbolic"
        } else {
            "network-server-symbolic"
        }));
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
        row.append(&status);
        let warning = gtk::Button::builder()
            .icon_name("dialog-warning-symbolic")
            .has_frame(false)
            .visible(false)
            .tooltip_text(format!("Session persistence warning for {name}"))
            .build();
        warning.update_property(&[gtk::accessible::Property::Label(&format!(
            "Session persistence warning for {name}"
        ))]);
        button.set_child(Some(&row));
        let view = gtk::Box::new(Orientation::Horizontal, 2);
        view.append(&button);
        view.append(&warning);
        Rc::new(Self {
            view,
            button,
            name: name.into(),
            endpoint: endpoint.into(),
            status,
            offline: Cell::new(!endpoint.is_empty()),
            paused: Cell::default(),
            generation: Cell::default(),
            interactive: Cell::default(),
            warning,
            last_error: Default::default(),
            details: Default::default(),
            control: Default::default(),
        })
    }

    pub fn invalidate(&self) {
        self.generation.set(self.generation.get().wrapping_add(1));
    }

    pub fn group_heading(&self) -> gtk::Box {
        let line = gtk::Box::new(Orientation::Horizontal, 6);
        line.add_css_class("jam-machine-heading");
        let name = gtk::Label::builder()
            .label(&self.name)
            .xalign(0.)
            .hexpand(true)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .build();
        let status = gtk::Label::new(None);
        status.add_css_class("caption");
        self.status
            .bind_property("label", &status, "label")
            .sync_create()
            .build();
        line.append(&name);
        line.append(&status);
        line
    }

    pub fn connected(&self) -> bool {
        !self.offline.get()
    }

    pub fn connect(self: &Rc<Self>, desktop: &Rc<Desktop>) {
        self.watch_server(desktop);
        self.warning.connect_clicked(glib::clone!(#[weak(rename_to=machine)] self, #[weak] desktop, move |_| {
            let dialog = adw::AlertDialog::builder().heading("Keep sessions running after disconnect").body("Enable session persistence on this machine to keep terminals running after logout.").build();
            dialog.add_response("cancel","Cancel");
            dialog.add_response("enable","Enable Persistence");
            dialog.set_close_response("cancel");
            dialog.connect_response(Some("enable"),glib::clone!(#[weak] machine, #[weak] desktop, move |_,_| {
                let endpoint=machine.endpoint.clone();
                let weak=Rc::downgrade(&desktop);
                let warning=machine.warning.downgrade();
                glib::spawn_future_local(async move {
                    match gio::spawn_blocking(move || jam_core::remote::enable_persistence(&endpoint)).await {
                        Ok(Ok(()))=>{if let Some(w)=warning.upgrade(){w.set_visible(false);}}
                        Ok(Err(e))=>{if let Some(d)=weak.upgrade(){d.error(&e.to_string());}}
                        _=>{}
                    }
                });
            }));
            dialog.present(Some(&desktop.view));
        }));
        self.button.connect_clicked(glib::clone!(
            #[weak(rename_to=machine)]
            self,
            #[weak]
            desktop,
            move |_| {
                let chosen = desktop
                    .layout
                    .borrow()
                    .workspaces
                    .iter()
                    .find(|w| jam_client::endpoint::of(&w.id) == machine.endpoint)
                    .map(|w| w.id.clone());
                if let Some(id) = chosen {
                    desktop.select(Selection::Workspace(id));
                } else {
                    machine.inspect(&desktop);
                }
            }
        ));
        let menu = gtk::GestureClick::new();
        menu.set_button(3);
        menu.set_propagation_phase(gtk::PropagationPhase::Capture);
        menu.connect_pressed(glib::clone!(
            #[weak(rename_to=machine)]
            self,
            #[weak]
            desktop,
            move |gesture, _, x, y| {
                let mut items = Vec::new();
                if machine.offline.get() {
                    let offline = gio::SimpleAction::new("offline", None);
                    offline.set_enabled(false);
                    items.push(("Offline", offline));
                }
                if !machine.endpoint.is_empty() {
                    let reconnect = gio::SimpleAction::new("reconnect", None);
                    reconnect.set_enabled(machine.offline.get());
                    reconnect.connect_activate(glib::clone!(
                        #[weak]
                        machine,
                        move |_, _| {
                            machine
                                .generation
                                .set(machine.generation.get().wrapping_add(1));
                            machine.paused.set(false);
                            machine.interactive.set(true);
                            machine.status.set_label("Connecting…");
                        }
                    ));
                    items.push(("Reconnect", reconnect));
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
                            machine.warning.set_visible(false);
                            machine.status.set_label("Disconnected");
                            desktop.usage.update(&machine.endpoint, &machine.name, None);
                            let id = machine.endpoint.clone();
                            gio::spawn_blocking(move || jam_core::remote::disconnect(&id));
                        }
                    ));
                    items.push(("Disconnect", disconnect));
                    let edit = gio::SimpleAction::new("edit", None);
                    edit.connect_activate(glib::clone!(
                        #[weak]
                        machine,
                        #[weak]
                        desktop,
                        move |_, _| editor(&desktop, Some(&machine))
                    ));
                    items.push(("Edit Remote…", edit));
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
                    items.push(("Remove Remote", remove));
                } else {
                    let add = gio::SimpleAction::new("add_remote", None);
                    add.connect_activate(glib::clone!(
                        #[weak]
                        desktop,
                        move |_, _| editor(&desktop, None)
                    ));
                    items.push(("Add Remote…", add));
                }
                let inspect = gio::SimpleAction::new("inspect", None);
                inspect.connect_activate(glib::clone!(
                    #[weak]
                    machine,
                    #[weak]
                    desktop,
                    move |_, _| machine.inspect(&desktop)
                ));
                items.push(("Server Details…", inspect));
                machine.server_menu(&desktop, &mut items);
                crate::menu::popup(&machine.button, x, y, &items);
                gesture.set_state(gtk::EventSequenceState::Claimed);
            }
        ));
        self.button.add_controller(menu);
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
                let artifacts = desktop
                    .daemon
                    .parent()
                    .and_then(|bin| bin.parent())
                    .map(|p| p.join("share/jam/servers"))
                    .unwrap_or_default();
                let generation = machine.generation.get();
                let interactive = machine.interactive.replace(false);
                let config = desktop.host_settings();
                let settings_changed = last_config.as_ref() != Some(&config);
                let next_config = config.clone();
                let previous_incarnation = incarnation.clone();
                let probe = gio::spawn_blocking(move || {
                    let (socket, persistent) = if endpoint.is_empty() {
                        (jam_core::socket(), true)
                    } else {
                        let connect = || jam_core::remote::ensure(&endpoint, &artifacts);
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
                    let reply = jam_core::call_at(&socket, Request::HostInfo)?;
                    if let Message::HostInfo { incarnation, .. } = reply {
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
                        anyhow::Ok((incarnation, layout, persistent, usage))
                    } else {
                        anyhow::bail!("Could not read server identity")
                    }
                })
                .await;
                if generation != machine.generation.get() {
                    continue;
                }
                match probe {
                    Ok(Ok((current, layout, persistent, usage))) => {
                        last_config = Some(next_config);
                        desktop
                            .usage
                            .update(&machine.endpoint, &machine.name, usage);
                        let recovered = machine.offline.replace(false);
                        if recovered {
                            desktop.set_machine_connected(&machine.endpoint, true);
                        }
                        machine.show_server_status();
                        machine.warning.set_visible(!persistent);
                        machine.last_error.take();
                        let replaced = incarnation.as_ref().is_some_and(|old| old != &current);
                        desktop.refresh_state(&machine.endpoint, layout, replaced);
                        if recovered && let Some(dialog) = machine.details.take() {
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
                        machine.warning.set_visible(false);
                        let error = match result {
                            Ok(Err(e)) => e.to_string(),
                            _ => "Server unavailable".into(),
                        };
                        machine.last_error.replace(error);
                        machine.show_server_status();
                    }
                }
            }
        });
    }

    fn inspect(self: &Rc<Self>, desktop: &Rc<Desktop>) {
        if let Some(dialog) = self.details.borrow().as_ref() {
            dialog.present(Some(&desktop.view));
            return;
        }
        let dialog = adw::AlertDialog::builder()
            .heading(format!("Server — {}", self.name))
            .build();
        dialog.add_response("close", "Close");
        dialog.set_close_response("close");
        let content = gtk::Box::new(Orientation::Vertical, 8);
        let description = gtk::Label::new(Some(
            "Inspect this server without stopping running sessions.",
        ));
        description.set_wrap(true);
        let status = gtk::Label::new(None);
        status.set_wrap(true);
        let retry = gtk::Button::with_label("Retry");
        content.append(&description);
        content.append(&status);
        content.append(&retry);
        dialog.set_extra_child(Some(&content));
        let load = glib::clone!(
            #[weak(rename_to=machine)]
            self,
            #[weak]
            desktop,
            #[weak]
            status,
            move || {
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
        retry.connect_clicked(move |_| load());
        dialog.connect_closed(glib::clone!(
            #[weak(rename_to=machine)]
            self,
            move |_| {
                machine.details.take();
            }
        ));
        self.details.replace(Some(dialog.clone()));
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
    let dialog = adw::AlertDialog::builder()
        .heading(if machine.is_some() {
            "Edit Remote"
        } else {
            "Add Remote"
        })
        .build();
    let body = gtk::Box::new(Orientation::Vertical, 8);
    let name = adw::EntryRow::builder().title("Name").build();
    let address = adw::EntryRow::builder().title("SSH destination").build();
    let error = gtk::Label::builder().wrap(true).xalign(0.).build();
    error.add_css_class("error");
    let group = adw::PreferencesGroup::new();
    group.add(&name);
    group.add(&address);
    if let Some(m) = machine {
        name.set_text(&m.name);
        match jam_core::remote::list() {
            Ok(entries) => {
                if let Some(remote) = entries.iter().find(|r| r.id == m.endpoint) {
                    address.set_text(&remote.destination);
                }
            }
            Err(e) => {
                desktop.error(&e.to_string());
                return;
            }
        }
        address.set_editable(false);
    }
    body.append(&group);
    body.append(&error);
    // Keep field values and validation feedback visible when saving fails.
    let save = gtk::Button::with_label(if machine.is_some() { "Save" } else { "Add" });
    save.add_css_class("suggested-action");
    body.append(&save);
    let id = machine.map(|m| m.endpoint.clone());
    save.connect_clicked(glib::clone!(
        #[weak]
        dialog,
        #[weak]
        desktop,
        move |_| {
            let label = name.text().trim().to_owned();
            let result = if let Some(id) = &id {
                jam_core::remote::rename(id, label)
            } else {
                jam_core::remote::add(label, address.text().trim().into()).map(|_| ())
            };
            match result {
                Ok(()) => {
                    dialog.close();
                    desktop.sidebar.load_machines(&desktop);
                    desktop.select(Selection::Keep);
                }
                Err(e) => error.set_label(&e.to_string()),
            }
        }
    ));
    dialog.set_extra_child(Some(&body));
    dialog.add_response("cancel", "Cancel");
    dialog.set_close_response("cancel");
    dialog.present(Some(&desktop.view));
}
