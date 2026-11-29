use crate::{session::Selection, window::Desktop};
use adw::prelude::*;
use gtk::{Orientation, gio, glib};
use jam_core::{Message, Request, input};
use std::{cell::Cell, rc::Rc, time::Duration};

pub struct Machine {
    pub button: gtk::Button,
    pub name: String,
    endpoint: String,
    status: gtk::Label,
    offline: Cell<bool>,
    warning: gtk::Button,
    last_error: std::cell::RefCell<String>,
    details: std::cell::RefCell<Option<adw::AlertDialog>>,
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
        row.append(&warning);
        button.set_child(Some(&row));
        Rc::new(Self {
            button,
            name: name.into(),
            endpoint: endpoint.into(),
            status,
            offline: Cell::new(false),
            warning,
            last_error: Default::default(),
            details: Default::default(),
        })
    }

    pub fn connect(self: &Rc<Self>, desktop: &Rc<Desktop>) {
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
                let inspect = gio::SimpleAction::new("inspect", None);
                inspect.connect_activate(glib::clone!(
                    #[weak]
                    machine,
                    #[weak]
                    desktop,
                    move |_, _| machine.inspect(&desktop)
                ));
                items.push(("Server Details…", inspect));
                let restart = gio::SimpleAction::new("restart", None);
                restart.set_enabled(!machine.offline.get());
                restart.connect_activate(glib::clone!(
                    #[weak]
                    machine,
                    #[weak]
                    desktop,
                    move |_, _| machine.confirm_restart(&desktop)
                ));
                items.push(("Restart Server…", restart));
                crate::menu::popup(&machine.button, x, y, &items);
                gesture.set_state(gtk::EventSequenceState::Claimed);
            }
        ));
        self.button.add_controller(menu);
        let weak = Rc::downgrade(desktop);
        let machine = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let mut incarnation = None;
            loop {
                glib::timeout_future(Duration::from_secs(3)).await;
                let (Some(machine), Some(desktop)) = (machine.upgrade(), weak.upgrade()) else {
                    break;
                };
                if !desktop.view.is_mapped() {
                    continue;
                }
                let endpoint = machine.endpoint.clone();
                let artifacts = desktop
                    .daemon
                    .parent()
                    .and_then(|bin| bin.parent())
                    .map(|p| p.join("share/jam/servers"))
                    .unwrap_or_default();
                let probe = gio::spawn_blocking(move || {
                    let (socket, persistent) = if endpoint.is_empty() {
                        (jam_core::socket(), true)
                    } else {
                        jam_core::remote::ensure(&endpoint, &artifacts)?
                    };
                    let reply = jam_core::call_at(&socket, Request::HostInfo)?;
                    if let Message::HostInfo { incarnation, .. } = reply {
                        input::observe_server(&socket, &incarnation);
                        let layout = match jam_client::endpoint::call(&endpoint, Request::State)? {
                            Message::State(state) => state,
                            _ => anyhow::bail!("Could not read workspaces"),
                        };
                        anyhow::Ok((incarnation, layout, persistent))
                    } else {
                        anyhow::bail!("Could not read server identity")
                    }
                })
                .await;
                match probe {
                    Ok(Ok((current, layout, persistent))) => {
                        let recovered = machine.offline.replace(false);
                        machine.status.set_label(if machine.endpoint.is_empty() {
                            ""
                        } else {
                            "Connected"
                        });
                        machine.warning.set_visible(!persistent);
                        machine.last_error.take();
                        desktop.refresh_state(&machine.endpoint, layout);
                        if recovered && let Some(dialog) = machine.details.take() {
                            dialog.close();
                        }
                        if incarnation.as_ref().is_some_and(|old| old != &current) || recovered {
                            desktop.request(Request::State);
                        }
                        incarnation = Some(current);
                    }
                    result => {
                        machine.offline.set(true);
                        machine.warning.set_visible(false);
                        let error = match result {
                            Ok(Err(e)) => e.to_string(),
                            _ => "Server unavailable".into(),
                        };
                        let status = if machine.endpoint.is_empty() {
                            "Not responding"
                        } else if error.to_lowercase().contains("incompatible") {
                            "Takeover required"
                        } else {
                            "Server unavailable"
                        };
                        machine.status.set_label(status);
                        machine.last_error.replace(error);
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
        serde_json::json!({"action":action, "endpoint": self.endpoint, "daemon":desktop.daemon, "artifacts":artifacts, "force":true})
    }
    fn confirm_restart(self: &Rc<Self>, desktop: &Rc<Desktop>) {
        let total = desktop
            .layout
            .borrow()
            .panes
            .iter()
            .filter(|p| {
                !p.exited
                    && p.id.split_once('|').map_or("", |(endpoint, _)| endpoint) == self.endpoint
            })
            .count();
        let body = format!(
            "{total} running terminal{}. Restarting this server stops its sessions.",
            if total == 1 { "" } else { "s" }
        );
        let dialog = adw::AlertDialog::builder()
            .heading(format!("Restart Server — {}", self.name))
            .body(body)
            .build();
        dialog.add_response("cancel", "Cancel");
        dialog.add_response("restart", "Restart Server");
        dialog.set_default_response(Some("cancel"));
        dialog.set_close_response("cancel");
        dialog.set_response_appearance("restart", adw::ResponseAppearance::Destructive);
        let request = self.control_request(desktop, "restart");
        let endpoint = self.endpoint.clone();
        let visible: Vec<_> = desktop
            .visible_panes()
            .iter()
            .map(|p| p.id())
            .filter(|id| jam_client::endpoint::of(id) == endpoint)
            .collect();
        dialog.connect_response(
            Some("restart"),
            glib::clone!(
                #[weak]
                desktop,
                move |_, _| {
                    let request = request.clone();
                    let visible = visible.clone();
                    let endpoint = endpoint.clone();
                    let weak = Rc::downgrade(&desktop);
                    glib::spawn_future_local(async move {
                        let result = gio::spawn_blocking(move || -> anyhow::Result<()> {
                            jam_core::server_control::manage(&request)?;
                            if let Message::HostInfo { incarnation, .. } =
                                jam_client::endpoint::call(&endpoint, Request::HostInfo)?
                            {
                                input::observe_server(
                                    &jam_client::endpoint::path(&endpoint)?,
                                    &incarnation,
                                );
                            }
                            if let Message::State(state) =
                                jam_client::endpoint::call(&endpoint, Request::State)?
                            {
                                for p in state.panes.iter().filter(|p| {
                                    visible.contains(&p.id) && p.exited && p.agent_role.is_none()
                                }) {
                                    jam_client::endpoint::call(
                                        &endpoint,
                                        Request::Restart { pane: p.id.clone() },
                                    )?;
                                }
                            }
                            Ok(())
                        })
                        .await;
                        let Some(desktop) = weak.upgrade() else {
                            return;
                        };
                        match result {
                            Ok(Ok(_)) => {
                                desktop.request(Request::State);
                                desktop.select(Selection::Keep);
                            }
                            Ok(Err(e)) => desktop.error(&e.to_string()),
                            Err(_) => desktop.error("Could not restart server"),
                        }
                    });
                }
            ),
        );
        dialog.present(Some(&desktop.view));
    }
}
