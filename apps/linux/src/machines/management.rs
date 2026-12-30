use super::{Desktop, Machine, MenuAction};
use adw::prelude::*;
use anyhow::{Context, Result};
use gtk::{gio, glib};
use jam_core::{Message, Request, input, server_control};
use serde_json::{Value, json};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::{Duration, Instant},
};

#[derive(Default)]
pub(super) struct Control {
    info: RefCell<Value>,
    pub(super) busy: Cell<bool>,
    scheduled: Cell<bool>,
    checked: Cell<Option<Instant>>,
    connections: RefCell<Vec<(bool, glib::WeakRef<gio::SimpleAction>)>>,
    menu_actions: RefCell<Vec<(Action, glib::WeakRef<gio::SimpleAction>)>>,
}

impl Control {
    pub(super) fn invalidate(&self) {
        self.info.take();
        self.checked.set(None);
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Action {
    Update,
    Restart,
    Takeover,
}

impl Machine {
    pub(super) fn open_server_details(self: &Rc<Self>, desktop: &Rc<Desktop>) {
        if self.control.busy.get() {
            return;
        }
        // The connection monitor observes a dropped SSH path before the next
        // server inspection. Keep Retry tied to the existing connection.
        if self.endpoint.is_empty()
            || self.control.info.borrow()["state"] == "inspection_failed"
            || (self.offline.get() && !self.home.borrow().is_empty() && !self.paused.get())
        {
            self.inspect(desktop);
        } else {
            super::inspection::open(desktop, Some(self));
        }
    }

    pub(super) fn show_server_status(&self) {
        if self.control.busy.get() || self.paused.get() || self.interactive.get() {
            return;
        }
        let status = self.control.info.borrow();
        let (label, indicator) = match status["state"].as_str() {
            Some("client_update_required") => ("Update Jam required", "attention"),
            Some("unsupported" | "takeover_required" | "recovery_required") => {
                ("Takeover required", "attention")
            }
            _ if self.offline.get() && self.endpoint.is_empty() => ("Not responding", "attention"),
            Some("inspection_failed") => ("Server unavailable", "attention"),
            _ if self.offline.get() => ("Server unavailable", "offline"),
            Some("update_available") => ("Update available", "attention"),
            _ if self.endpoint.is_empty() => ("", "connected"),
            _ => ("Connected", "connected"),
        };
        self.set_status(label, indicator);
    }

    pub(super) fn watch_server(self: &Rc<Self>, desktop: &Rc<Desktop>) {
        let weak = Rc::downgrade(self);
        let window = Rc::downgrade(desktop);
        glib::spawn_future_local(async move {
            loop {
                glib::timeout_future(Duration::from_secs(1)).await;
                let (Some(machine), Some(desktop)) = (weak.upgrade(), window.upgrade()) else {
                    break;
                };
                let control = &machine.control;
                let interval = Duration::from_secs(if control.scheduled.get() { 4 } else { 15 });
                if !desktop.view.is_mapped()
                    || machine.paused.get()
                    || control.busy.get()
                    || control
                        .checked
                        .get()
                        .is_some_and(|date| date.elapsed() < interval)
                {
                    continue;
                }
                let generation = machine.generation.get();
                let request = machine.control_request(&desktop, "status");
                let result = gio::spawn_blocking(move || server_control::manage(&request)).await;
                if machine.generation.get() != generation || machine.paused.get() {
                    continue;
                }
                let info = match result {
                    Ok(Ok(info)) => info,
                    _ => json!({"state":"inspection_failed"}),
                };
                // The first lookup can race local daemon startup. Recheck on
                // the next tick while the connection and inspection disagree.
                let starting = machine.endpoint.is_empty()
                    && machine.connected()
                    && info["state"] == "offline";
                control.checked.set((!starting).then(Instant::now));
                let schedule = control.scheduled.get()
                    && info["state"] == "update_available"
                    && info["compatible"] == true
                    && info["available_build"].is_string()
                    && info["terminals"] == 0;
                if info["state"] == "connected" && info["available_build"].is_string() {
                    control.scheduled.set(false);
                }
                desktop
                    .updates
                    .require(&machine.endpoint, info["minimum_version"].as_str());
                if let Some(os) = info["os"].as_object() {
                    machine.set_os(
                        os["platform"].as_str().unwrap_or(""),
                        os["distro"].as_str().unwrap_or(""),
                    );
                }
                if !control.info.borrow().is_null() && *control.info.borrow() != info {
                    machine.inspection.take();
                }
                control.info.replace(info);
                machine.show_server_status();
                if schedule {
                    machine.perform(&desktop, Action::Update, None, false);
                }
            }
        });
    }

    fn bind_server_action(&self, kind: Action, button: &gio::SimpleAction) {
        self.control
            .menu_actions
            .borrow_mut()
            .push((kind, button.downgrade()));
        self.refresh_server_actions();
    }

    pub(super) fn bind_connection_action(&self, action: &gio::SimpleAction, reconnect: bool) {
        self.control
            .connections
            .borrow_mut()
            .push((reconnect, action.downgrade()));
        self.refresh_server_actions();
    }

    pub(super) fn refresh_server_actions(&self) {
        self.control
            .connections
            .borrow_mut()
            .retain(|(reconnect, weak)| {
                let Some(action) = weak.upgrade() else {
                    return false;
                };
                action.set_enabled(
                    !self.control.busy.get()
                        && !self.interactive.get()
                        && !super::connecting(&self.status.text())
                        && *reconnect == self.offline.get(),
                );
                true
            });
        let status = self.control.info.borrow();
        let manageable = !self.offline.get()
            && !self.control.busy.get()
            && !self.interactive.get()
            && !self.paused.get()
            && status["management_available"] != false
            && matches!(
                status["state"].as_str(),
                None | Some("connected" | "update_available")
            );
        // A popover can outlive a status check even if its label stays
        // "Connected". Keep only actions owned by a live menu.
        self.control
            .menu_actions
            .borrow_mut()
            .retain(|(kind, weak)| {
                let Some(button) = weak.upgrade() else {
                    return false;
                };
                button.set_enabled(match kind {
                    Action::Restart => manageable,
                    Action::Update => manageable && status["update_available"] == true,
                    Action::Takeover => {
                        !self.control.busy.get()
                            && !self.paused.get()
                            && status["can_takeover"] == true
                    }
                });
                true
            });
    }

    pub(super) fn preview_server_status(&self, label: &str) {
        self.control.busy.set(label.ends_with('…'));
        self.control.scheduled.set(label == "Update scheduled");
        self.control.info.replace(json!({
            "state": match label {
                "Update available" | "Update scheduled" => "update_available",
                "Client too old" => "client_update_required",
                "Inspection failed" => "inspection_failed",
                "Takeover required" => "takeover_required",
                _ => "connected",
            },
            "can_takeover": label == "Takeover required",
            "update_available": label == "Update available",
        }));
    }

    pub(super) fn server_menu(
        &self,
        action: impl Fn(&'static str, MenuAction) -> gio::SimpleAction,
        items: &mut Vec<(&'static str, gio::SimpleAction)>,
    ) {
        let status = self.control.info.borrow();
        if !self.endpoint.is_empty() || status["state"] == "inspection_failed" || self.offline.get()
        {
            let inspect = action("inspect", MenuAction::Inspect);
            inspect.set_enabled(!self.control.busy.get());
            items.push(("Server Details…", inspect));
        }
        let mut add = |name, label, kind, command| {
            let button = action(name, command);
            self.bind_server_action(kind, &button);
            items.push((label, button));
        };
        add(
            "update_server",
            "Update Server…",
            Action::Update,
            MenuAction::Update,
        );
        add(
            "restart",
            "Restart Server…",
            Action::Restart,
            MenuAction::Restart,
        );
        if status["can_takeover"] == true && !self.paused.get() {
            add(
                "takeover",
                "Take Over Server…",
                Action::Takeover,
                MenuAction::Takeover,
            );
        }
        if status["state"] == "client_update_required" {
            items.push(("Update Jam…", action("update_jam", MenuAction::UpdateJam)));
        }
        if self.control.scheduled.get() {
            items.push((
                "Cancel Scheduled Update",
                action("cancel_update", MenuAction::CancelUpdate),
            ));
        }
    }

    pub(super) fn server_action(self: &Rc<Self>, desktop: &Rc<Desktop>, action: MenuAction) {
        match action {
            MenuAction::Inspect => self.open_server_details(desktop),
            MenuAction::Update => self.confirm(desktop, Action::Update),
            MenuAction::Restart => self.confirm(desktop, Action::Restart),
            MenuAction::Takeover => self.confirm(desktop, Action::Takeover),
            MenuAction::UpdateJam => {
                desktop.updates.check();
                desktop.command("settings");
            }
            MenuAction::CancelUpdate => self.control.scheduled.set(false),
            _ => unreachable!(),
        }
    }

    pub(crate) fn confirm_takeover(self: &Rc<Self>, desktop: &Rc<Desktop>) {
        self.confirm(desktop, Action::Takeover);
    }
    fn confirm(self: &Rc<Self>, desktop: &Rc<Desktop>, kind: Action) {
        if self.control.busy.get() {
            return;
        }
        if kind == Action::Takeover
            && (self.paused.get() || self.control.info.borrow()["can_takeover"] != true)
        {
            return;
        }
        let title = match kind {
            Action::Update => format!("Update Server — {}", self.name),
            Action::Restart => format!("Restart Server — {}", self.name),
            Action::Takeover => format!("Take over the server on {}?", self.name),
        };
        let info = self.control.info.borrow().clone();
        let count = info["terminals"].as_u64().unwrap_or_else(|| {
            desktop
                .layout
                .borrow()
                .panes
                .iter()
                .filter(|p| !p.exited && jam_client::endpoint::of(&p.id) == self.endpoint)
                .count() as u64
        });
        let button = match kind {
            Action::Update if count > 0 => "Update and Restart",
            Action::Update => "Update",
            Action::Restart => "Restart Server",
            Action::Takeover if info["state"] == "recovery_required" => "Recover and Reconnect",
            Action::Takeover => "Take Over and Reconnect",
        };
        let message = if kind == Action::Takeover {
            let reason = match info["state"].as_str() {
                Some("recovery_required") => {
                    "Finish the interrupted server operation and reconnect."
                }
                Some("takeover_required") => "The server belongs to another Jam installation.",
                _ => "The server uses an unsupported version.",
            };
            format!(
                "{reason} Running terminals will stop. This installation will replace the server. Saved workspaces and layouts will be preserved."
            )
        } else {
            format!(
                "Restarting closes {count} running terminal{}. The workspace layout is preserved. Previous commands will not be replayed.",
                if count == 1 { "" } else { "s" }
            )
        };
        if kind == Action::Update && count > 0 {
            let (sheet, body, apply, footer) =
                crate::creation::form_with_footer(&title, "Cancel", button, None);
            sheet.set_content_width(548);
            sheet.set_default_widget(None::<&gtk::Widget>);
            body.append(
                &gtk::Label::builder()
                    .wrap(true)
                    .xalign(0.)
                    .label(&message)
                    .build(),
            );
            apply.set_css_classes(&["destructive-action", "text-button"]);
            let schedule = gtk::Button::with_label("Update When Sessions End");
            footer.set_halign(gtk::Align::Fill);
            schedule.set_hexpand(true);
            schedule.set_halign(gtk::Align::Start);
            footer.prepend(&schedule);
            schedule.connect_clicked(glib::clone!(
                #[weak(rename_to=m)]
                self,
                #[weak]
                sheet,
                move |_| {
                    m.control.scheduled.set(true);
                    m.inspection.take();
                    m.control.checked.set(None);
                    sheet.close();
                }
            ));
            apply.connect_clicked(glib::clone!(
                #[weak(rename_to=m)]
                self,
                #[weak]
                desktop,
                #[weak]
                sheet,
                move |_| {
                    sheet.close();
                    m.perform(&desktop, Action::Update, None, true);
                }
            ));
            sheet.present(Some(&desktop.view));
            return;
        }
        let dialog = adw::AlertDialog::builder()
            .heading(title)
            .body(message)
            .build();
        dialog.add_response("cancel", "Cancel");
        dialog.set_close_response("cancel");
        dialog.set_default_response(Some("cancel"));
        dialog.add_response("apply", button);
        dialog.set_response_appearance("apply", adw::ResponseAppearance::Destructive);
        let token = Rc::new(RefCell::new(None));
        if kind == Action::Takeover {
            dialog.set_response_enabled("apply", false);
            let mut req = self.control_request(desktop, "prepare_takeover");
            req["askpass"] = json!(std::env::current_exe().ok());
            glib::spawn_future_local(glib::clone!(
                #[weak]
                dialog,
                #[strong]
                token,
                async move {
                    match gio::spawn_blocking(move || server_control::manage(&req)).await {
                        Ok(Ok(value)) if value["token"].is_string() => {
                            token.replace(value["token"].as_str().map(str::to_owned));
                            dialog.set_response_enabled("apply", true);
                        }
                        Ok(Err(e)) => dialog.set_body(&e.to_string()),
                        _ => dialog.set_body("Could not inspect the server."),
                    }
                }
            ));
        }
        dialog.connect_response(
            Some("apply"),
            glib::clone!(
                #[weak(rename_to=m)]
                self,
                #[weak]
                desktop,
                move |_, _| {
                    m.perform(&desktop, kind, token.take(), true);
                }
            ),
        );
        dialog.present(Some(&desktop.view));
    }

    fn perform(
        self: &Rc<Self>,
        desktop: &Rc<Desktop>,
        kind: Action,
        token: Option<String>,
        interactive: bool,
    ) {
        if self.control.busy.replace(true) {
            return;
        }
        if let Some(button) = &self.open_details {
            button.set_sensitive(false);
        }
        self.generation.set(self.generation.get().wrapping_add(1));
        self.control.scheduled.set(false);
        self.refresh_server_actions();
        self.status.set_label("Preparing…");
        if self.endpoint.is_empty() {
            desktop.session.set_local_server_restarting(true);
        }
        let mut request = self.control_request(
            desktop,
            if kind == Action::Takeover {
                "takeover"
            } else {
                "begin_operation"
            },
        );
        request["kind"] = json!(if kind == Action::Update {
            "update"
        } else {
            "restart"
        });
        request["force"] = json!(interactive);
        request["token"] = json!(token);
        if interactive {
            request["askpass"] = json!(std::env::current_exe().ok());
        }
        let endpoint = self.endpoint.clone();
        let visible = desktop
            .visible_panes()
            .iter()
            .map(|p| p.id())
            .filter(|id| jam_client::endpoint::of(id) == endpoint)
            .collect::<Vec<_>>();
        if !endpoint.is_empty() {
            desktop.update_machine_availability(&endpoint);
        }
        glib::spawn_future_local(glib::clone!(
            #[weak(rename_to=m)]
            self,
            #[weak]
            desktop,
            async move {
                let result = run_operation(request, &m.status).await;
                if m.endpoint.is_empty() {
                    desktop.session.set_local_server_restarting(false);
                }
                m.control.busy.set(false);
                if let Some(button) = &m.open_details {
                    button.set_sensitive(true);
                }
                m.inspection.take();
                m.control.checked.set(None);
                m.generation.set(m.generation.get().wrapping_add(1));
                match result {
                    Ok(deferred) if deferred => m.control.scheduled.set(true),
                    Ok(_) => {
                        m.reconnect();
                        let generation = m.generation.get();
                        let result =
                            gio::spawn_blocking(move || restore_visible(&endpoint, &visible)).await;
                        if m.generation.get() != generation
                            || !desktop.sidebar.known_endpoint(&m.endpoint)
                        {
                            return;
                        }
                        match result {
                            Ok(Ok(state)) => desktop.refresh_state(&m.endpoint, state, true),
                            Ok(Err(e)) => desktop.error(&e.to_string()),
                            Err(_) => desktop.error("Could not refresh server state."),
                        }
                    }
                    Err(e) => {
                        let dialog = adw::AlertDialog::builder()
                            .heading("Could not complete the server action.")
                            .build();
                        let detail = gtk::Expander::new(Some("Details"));
                        detail.set_halign(gtk::Align::Start);
                        detail.set_child(Some(
                            &gtk::Label::builder()
                                .label(format!("{e:#}"))
                                .selectable(true)
                                .wrap(true)
                                .build(),
                        ));
                        dialog.set_extra_child(Some(&detail));
                        dialog.add_response("cancel", "Cancel");
                        dialog.add_response("retry", "Try Again");
                        dialog.set_close_response("cancel");
                        dialog.connect_response(
                            Some("retry"),
                            glib::clone!(
                                #[weak]
                                m,
                                #[weak]
                                desktop,
                                move |_, _| m.confirm(&desktop, kind)
                            ),
                        );
                        dialog.present(Some(&desktop.view));
                    }
                }
                m.show_server_status();
                if !m.endpoint.is_empty() {
                    desktop.select(crate::session::Selection::Keep);
                }
            }
        ));
    }
}

async fn run_operation(mut request: Value, status: &gtk::Label) -> Result<bool> {
    let start = request.clone();
    let operation = gio::spawn_blocking(move || server_control::manage(&start))
        .await
        .map_err(|_| anyhow::anyhow!("Server worker stopped"))??;
    request["id"] = json!(
        operation["id"]
            .as_str()
            .context("Missing server operation")?
    );
    request["action"] = json!("operation");
    loop {
        // Reading an operation only observes an in-process result.
        let reply = server_control::manage(&request)?;
        if reply["done"] == true {
            if let Some(failure) = reply["failure"]["details"].as_str() {
                anyhow::bail!("{failure}");
            }
            return Ok(reply["deferred"] == true);
        }
        status.set_label(match reply["phase"].as_str() {
            Some("connecting") => "Connecting…",
            Some("restoring") => "Restoring…",
            Some("installing") => "Installing…",
            _ => "Preparing…",
        });
        glib::timeout_future(Duration::from_millis(250)).await;
    }
}

fn restore_visible(endpoint: &str, visible: &[String]) -> Result<jam_core::State> {
    use jam_client::endpoint;
    if let Message::HostInfo { incarnation, .. } = endpoint::call(endpoint, Request::HostInfo)? {
        input::observe_server(&endpoint::path(endpoint)?, &incarnation);
    }
    let Message::State(mut state) = endpoint::call(endpoint, Request::State)? else {
        anyhow::bail!("Could not read the restored workspace layout");
    };
    let shells: Vec<_> = state
        .panes
        .iter()
        .filter(|p| {
            visible.contains(&p.id)
                && p.exited
                && p.session_generation.is_none()
                && p.agent_role.is_none()
                && p.agent_provider.is_none()
        })
        .map(|p| p.id.clone())
        .collect();
    for pane in shells {
        let reply = endpoint::call(endpoint, Request::Restart { pane })
            .context("Could not resume a visible terminal after the server restarted")?;
        if let Message::State(updated) = reply {
            state = updated;
        }
    }
    Ok(state)
}

#[gtk::test]
fn open_menu_follows_the_local_daemon_through_startup() {
    adw::init().unwrap();
    let machine = Machine::new("", "Local");
    let restart = gio::SimpleAction::new("restart", None);
    let update = gio::SimpleAction::new("update_server", None);
    machine.control.info.replace(json!({"state":"offline"}));
    machine.bind_server_action(Action::Restart, &restart);
    machine.bind_server_action(Action::Update, &update);
    assert!(!restart.is_enabled());
    machine.control.info.replace(json!({"state":"connected"}));
    machine.show_server_status();
    assert!(restart.is_enabled());
    assert!(!update.is_enabled());
    machine
        .control
        .info
        .replace(json!({"state":"update_available","update_available":true}));
    machine.show_server_status();
    assert!(update.is_enabled());
    machine
        .control
        .info
        .replace(json!({"state":"connected","management_available":false}));
    machine.show_server_status();
    assert!(!restart.is_enabled() && !update.is_enabled());
    drop(restart);
    drop(update);
    machine.show_server_status();
    assert!(machine.control.menu_actions.borrow().is_empty());
}
