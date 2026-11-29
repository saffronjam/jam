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

pub fn chooser(desktop: &Rc<Desktop>, workspace: &str) {
    let dialog = adw::AlertDialog::builder()
        .heading("Add Coordinator")
        .build();
    dialog.add_response("cancel", "Cancel");
    for (id, name) in [("claude", "Claude"), ("codex", "Codex")] {
        if desktop.provider_enabled(id) {
            dialog.add_response(id, name);
        }
    }
    dialog.set_close_response("cancel");
    let id = workspace.to_owned();
    dialog.connect_response(
        None,
        glib::clone!(
            #[weak]
            desktop,
            move |_, response| {
                if matches!(response, "claude" | "codex")
                    && desktop.pending_coordinators.borrow_mut().insert(id.clone())
                {
                    let workspace = id.clone();
                    let provider = response.to_owned();
                    let desktop = desktop.clone();
                    glib::spawn_future_local(async move {
                        let machine = endpoint::of(&workspace);
                        let result = query(
                            machine.into(),
                            json!({"action":"start","workspace":workspace,"provider":provider}),
                        )
                        .await;
                        desktop.pending_coordinators.borrow_mut().remove(&workspace);
                        match result.and_then(|data| {
                            Ok(serde_json::from_value::<State>(data["State"].clone())?)
                        }) {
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
            }
        ),
    );
    dialog.present(Some(&desktop.view));
}

pub fn stopped(desktop: &Rc<Desktop>, pane: &Pane) -> gtk::Widget {
    let coordinator = pane.agent_role.as_deref() == Some("coordinator");
    let page = adw::StatusPage::builder()
        .title(if coordinator {
            "Coordinator stopped"
        } else {
            "Agent stopped"
        })
        .icon_name("media-playback-pause-symbolic")
        .build();
    let controls = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    controls.set_halign(gtk::Align::Center);
    page.set_child(Some(&controls));
    if let Some(record) = &pane.agent_resume {
        resume_actions(desktop, &page, &controls, pane, record);
    } else {
        // Older daemons keep launch ownership in the coordination list.
        page.set_description(Some("Checking saved conversation…"));
        let weak = Rc::downgrade(desktop);
        let pane = pane.clone();
        let anchor = page.downgrade();
        glib::spawn_future_local(async move {
            let records = query(endpoint::of(&pane.id).into(), json!({"action":"list"})).await;
            let (Some(page), Some(desktop)) = (anchor.upgrade(), weak.upgrade()) else {
                return;
            };
            let result = records.and_then(|v| {
                let record = v["agents"]
                    .as_array()
                    .and_then(|a| a.iter().find(|r| r["pane"] == pane.id))
                    .ok_or_else(|| anyhow::anyhow!("Saved launch details are unavailable"))?;
                Ok(AgentResume {
                    id: record["id"]
                        .as_str()
                        .ok_or_else(|| anyhow::anyhow!("Missing agent ID"))?
                        .into(),
                    verified_launch: record["verified_launch"] == true,
                    session: record["session"].as_str().map(str::to_owned),
                })
            });
            match result {
                Ok(record) => resume_actions(&desktop, &page, &controls, &pane, &record),
                Err(e) => page.set_description(Some(&e.to_string())),
            }
        });
    }
    page.upcast()
}

fn resume_actions(
    desktop: &Rc<Desktop>,
    page: &adw::StatusPage,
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
        page.set_description(Some("Jam didn’t record this agent’s launch permissions. Resume it in a new terminal in this folder."));
        if let Some(command) = command {
            let session = record
                .session
                .as_deref()
                .filter(|s| glib::uuid_string_is_valid(s));
            let cmd = session.map_or_else(|| command.to_owned(), |s| format!("{command} {s}"));
            let label = gtk::Label::new(Some(&cmd));
            label.set_selectable(true);
            controls.append(&label);
        }
        return;
    }
    page.set_description(Some(
        pane.launch_error
            .as_deref()
            .unwrap_or("Resume the saved conversation to continue."),
    ));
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
    resume.add_css_class("suggested-action");
    let agent = record.id.clone();
    resume.connect_clicked(glib::clone!(
        #[weak]
        desktop,
        move |button| {
            button.set_sensitive(false);
            let id = agent.clone();
            let desktop = desktop.clone();
            let button = button.clone();
            glib::spawn_future_local(async move {
                let machine = endpoint::of(&id);
                if let Err(e) = query(machine.into(), json!({"action":"resume","agent":id})).await {
                    desktop.error(&e.to_string());
                }
                button.set_sensitive(true);
            });
        }
    ));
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
    let new = gtk::Button::with_label("Start New Conversation");
    buttons.append(&new);
    let spacer = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    spacer.set_hexpand(true);
    buttons.append(&spacer);
    let cancel = gtk::Button::with_label("Cancel");
    buttons.append(&cancel);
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
