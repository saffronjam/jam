use crate::{session::Selection, window::Desktop};
use adw::prelude::*;
use gtk::{gio, glib};
use jam_client::endpoint;
use jam_core::{AgentResume, Message, Pane, Request, State, Workspace};
use serde_json::{Value, json};
use std::rc::Rc;

pub fn pane(workspace: &Workspace) -> Option<&str> {
    workspace.coordinator.as_ref()?.get("pane")?.as_str()
}

async fn query(machine: String, args: Value) -> anyhow::Result<Value> {
    match gio::spawn_blocking(move || endpoint::call(&machine, Request::Coordination(args)))
        .await
        .map_err(|_| anyhow::anyhow!("Coordination worker stopped"))??
    {
        Message::Coordination(data) => Ok(data),
        _ => anyhow::bail!("Unexpected response from the coordinator"),
    }
}

pub fn start(desktop: &Rc<Desktop>, workspace: &str, provider: &str) {
    if !desktop
        .pending_coordinators
        .borrow_mut()
        .insert(workspace.to_owned())
    {
        return;
    }
    let workspace = workspace.to_owned();
    let provider = provider.to_owned();
    let desktop = desktop.clone();
    glib::spawn_future_local(async move {
        let machine = endpoint::of(&workspace);
        let result = query(
            machine.into(),
            json!({"action":"start","workspace":workspace,"provider":provider}),
        )
        .await;
        desktop.pending_coordinators.borrow_mut().remove(&workspace);
        match result.and_then(|data| Ok(serde_json::from_value::<State>(data["State"].clone())?)) {
            Ok(state) => {
                let selected = state
                    .workspaces
                    .iter()
                    .find(|w| w.id == workspace)
                    .and_then(pane)
                    .map(str::to_owned);
                desktop.merge(machine, state);
                if *desktop.workspace.borrow() == workspace
                    && let Some(id) = selected
                {
                    desktop.select(Selection::Pane(id));
                } else {
                    desktop.select(Selection::Keep);
                }
            }
            Err(e) => desktop.error(&e.to_string()),
        }
    });
}

// Older daemons expose launch ownership in the coordination list.
async fn legacy_resume_record(pane: &str) -> anyhow::Result<AgentResume> {
    let records = query(
        endpoint::of(pane).into(),
        json!({"action":"list","include_archived":true}),
    )
    .await?;
    let record = records["agents"]
        .as_array()
        .and_then(|agents| agents.iter().find(|r| r["pane"] == pane))
        .ok_or_else(|| anyhow::anyhow!("Saved launch details are unavailable"))?;
    Ok(AgentResume {
        id: record["id"]
            .as_str()
            .ok_or_else(|| anyhow::anyhow!("Missing agent ID"))?
            .into(),
        verified_launch: record["verified_launch"] == true,
        session: record["session"].as_str().map(str::to_owned),
    })
}

fn enable_managed_resume(
    action: &gio::SimpleAction,
    desktop: &Rc<Desktop>,
    pane: &str,
    record: &AgentResume,
) {
    if !record.verified_launch {
        return;
    }
    let pane = pane.to_owned();
    let agent = record.id.clone();
    action.set_enabled(true);
    action.connect_activate(glib::clone!(
        #[weak]
        desktop,
        move |_, _| {
            desktop.resume(&pane, Some(agent.clone()));
        }
    ));
}

pub(super) fn resume_action(desktop: &Rc<Desktop>, pane: Option<&Pane>) -> gio::SimpleAction {
    let action = gio::SimpleAction::new("resume", None);
    action.set_enabled(false);
    if let Some(pane) = pane.filter(|pane| pane.exited || pane.status == "recovery_failed") {
        if let Some(record) = &pane.agent_resume {
            enable_managed_resume(&action, desktop, &pane.id, record);
        } else {
            let id = pane.id.clone();
            let action = action.downgrade();
            let desktop = Rc::downgrade(desktop);
            glib::spawn_future_local(async move {
                if let Ok(record) = legacy_resume_record(&id).await
                    && let (Some(action), Some(desktop)) = (action.upgrade(), desktop.upgrade())
                {
                    enable_managed_resume(&action, &desktop, &id, &record);
                }
            });
        }
    }
    action
}

pub(super) fn stopped_page(title: &str) -> (gtk::ScrolledWindow, gtk::Label, gtk::Box) {
    let body = gtk::Box::new(gtk::Orientation::Vertical, 16);
    body.set_valign(gtk::Align::Center);
    body.set_margin_top(24);
    body.set_margin_bottom(24);
    body.set_margin_start(24);
    body.set_margin_end(24);
    let icon = gtk::Image::builder()
        .icon_name("media-playback-pause-symbolic")
        .pixel_size(16)
        .halign(gtk::Align::Center)
        .css_classes(["jam-stopped-icon", "dim-label"])
        .build();
    body.append(&icon);
    let heading = gtk::Label::new(Some(title));
    heading.add_css_class("jam-stopped-title");
    body.append(&heading);
    let description = gtk::Label::builder()
        .wrap(true)
        .justify(gtk::Justification::Center)
        .build();
    description.add_css_class("dim-label");
    body.append(&description);
    let controls = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    controls.set_halign(gtk::Align::Center);
    controls.add_css_class("jam-stopped-controls");
    controls.set_margin_top(12);
    body.append(&controls);
    let clamp = adw::Clamp::builder().maximum_size(520).child(&body).build();
    let page = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .child(&clamp)
        .build();
    page.add_css_class("jam-stopped-page");
    (page, description, controls)
}

pub fn stopped(desktop: &Rc<Desktop>, pane: &Pane) -> gtk::Widget {
    let title = match pane.agent_role.as_deref() {
        Some("coordinator") => "Coordinator stopped",
        Some(_) => "Agent stopped",
        None => "Session stopped",
    };

    let (page, description, controls) = stopped_page(title);
    if pane.agent_role.is_none() {
        description.set_label(
            pane.launch_error
                .as_deref()
                .unwrap_or("Start a new shell to continue in this folder."),
        );
        let restart = gtk::Button::with_label("Start Shell");
        let id = pane.id.clone();
        restart.connect_clicked(glib::clone!(
            #[weak]
            desktop,
            move |_| desktop.resume(&id, None)
        ));
        controls.append(&restart);
    } else if let Some(record) = &pane.agent_resume {
        resume_actions(desktop, &description, &controls, pane, record);
    } else {
        description.set_label("Checking saved conversation…");
        let weak = Rc::downgrade(desktop);
        let pane = pane.clone();
        let anchor = description.downgrade();
        glib::spawn_future_local(async move {
            let result = legacy_resume_record(&pane.id).await;
            let (Some(description), Some(desktop)) = (anchor.upgrade(), weak.upgrade()) else {
                return;
            };
            match result {
                Ok(record) => resume_actions(&desktop, &description, &controls, &pane, &record),
                Err(e) => description.set_label(&e.to_string()),
            }
        });
    }
    page.upcast()
}

fn resume_actions(
    desktop: &Rc<Desktop>,
    description: &gtk::Label,
    controls: &gtk::Box,
    pane: &Pane,
    record: &AgentResume,
) {
    if !record.verified_launch {
        let command = match pane.agent_provider.as_deref() {
            Some("codex") => Some("codex resume"),
            Some("claude") => Some("claude --resume"),
            _ => None,
        };
        description.set_label("Jam didn’t record this agent’s launch permissions. Resume it in a new terminal in this folder.");
        if let Some(command) = command {
            let session = record
                .session
                .as_deref()
                .filter(|s| glib::uuid_string_is_valid(s));
            let cmd = session.map_or_else(|| command.to_owned(), |s| format!("{command} {s}"));
            let label = gtk::Label::new(Some(&cmd));
            label.set_selectable(true);
            label.add_css_class("monospace");
            label.set_wrap(true);
            controls.append(&label);
        }
        return;
    }
    description.set_label(
        pane.launch_error
            .as_deref()
            .unwrap_or("Resume the saved conversation to continue."),
    );
    if pane.agent_role.as_deref() == Some("coordinator") {
        let button = gtk::Button::with_label("Recover Conversation…");
        let id = record.id.clone();
        let provider = pane.agent_provider.clone();
        button.connect_clicked(glib::clone!(
            #[weak]
            desktop,
            move |_| recovery(&desktop, &id, provider.as_deref())
        ));
        controls.append(&button);
    }
    let resume = gtk::Button::with_label("Resume");
    let action = gio::SimpleAction::new("resume", None);
    enable_managed_resume(&action, desktop, &pane.id, record);
    action
        .bind_property("enabled", &resume, "sensitive")
        .sync_create()
        .build();
    resume.connect_clicked(move |_| action.activate(None));
    controls.append(&resume);
}

fn recovery(desktop: &Rc<Desktop>, agent: &str, provider: Option<&str>) {
    let dialog = adw::Dialog::builder()
        .title("Recover Coordinator")
        .content_width(550)
        .build();
    let view = adw::ToolbarView::new();
    view.add_top_bar(&adw::HeaderBar::new());
    let body = gtk::Box::new(gtk::Orientation::Vertical, 12);
    body.set_margin_top(18);
    body.set_margin_bottom(18);
    body.set_margin_start(20);
    body.set_margin_end(20);
    let label = gtk::Label::new(Some(
        "Choose a saved conversation from this folder, or start a new one. Existing conversation history is kept.",
    ));
    label.set_wrap(true);
    label.set_xalign(0.);
    body.append(&label);
    let info = gtk::Label::builder().wrap(true).xalign(0.).build();
    let list = gtk::ListBox::new();
    list.add_css_class("boxed-list");
    let selected = gtk::Button::with_label("Resume Selected");
    selected.add_css_class("suggested-action");
    selected.set_sensitive(false);
    if provider == Some("codex") {
        let scroll = gtk::ScrolledWindow::builder()
            .min_content_height(180)
            .child(&list)
            .build();
        body.append(&scroll);
        info.set_label("Loading conversations…");
        let agent = agent.to_owned();
        let rows = list.clone();
        let info = info.clone();
        glib::spawn_future_local(async move {
            match query(
                endpoint::of(&agent).into(),
                json!({"action":"sessions","agent":agent}),
            )
            .await
            {
                Ok(data) => {
                    info.set_label("");
                    for s in data.as_array().into_iter().flatten() {
                        let Some(id) = s["session"].as_str() else {
                            continue;
                        };
                        let title = s["name"]
                            .as_str()
                            .or_else(|| s["preview"].as_str())
                            .unwrap_or("Conversation");
                        let row = adw::ActionRow::builder()
                            .title(glib::markup_escape_text(title))
                            .subtitle(glib::markup_escape_text(id))
                            .build();
                        row.set_widget_name(id);
                        rows.append(&row);
                    }
                }
                Err(e) => info.set_label(&e.to_string()),
            }
        });
        list.connect_row_selected(glib::clone!(
            #[weak]
            selected,
            move |_, row| selected.set_sensitive(row.is_some())
        ));
    }
    body.append(&info);
    let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    buttons.set_halign(gtk::Align::End);
    let new = gtk::Button::with_label("Start New Conversation");
    let cancel = gtk::Button::with_label("Cancel");
    buttons.append(&cancel);
    buttons.append(&new);
    cancel.connect_clicked(glib::clone!(
        #[weak]
        dialog,
        move |_| {
            dialog.close();
        }
    ));
    if provider == Some("codex") {
        buttons.append(&selected);
    }
    for (button, use_selected) in [(new, false), (selected, true)] {
        let id = agent.to_owned();
        button.connect_clicked(glib::clone!(
            #[weak]
            dialog,
            #[weak]
            list,
            #[weak]
            info,
            #[weak]
            buttons,
            move |_| {
                let session = if use_selected {
                    let Some(row) = list.selected_row() else {
                        return;
                    };
                    Some(row.widget_name().to_string())
                } else {
                    None
                };
                let id = id.clone();
                buttons.set_sensitive(false);
                dialog.set_can_close(false);
                glib::spawn_future_local(async move {
                    let result = query(
                        endpoint::of(&id).into(),
                        json!({"action":"recover","agent":id,"session":session}),
                    )
                    .await;
                    dialog.set_can_close(true);
                    buttons.set_sensitive(true);
                    match result {
                        Ok(_) => {
                            dialog.close();
                        }
                        Err(e) => info.set_label(&e.to_string()),
                    }
                });
            }
        ));
    }
    body.append(&buttons);
    view.set_content(Some(&body));
    dialog.set_child(Some(&view));
    dialog.present(Some(&desktop.view));
}
