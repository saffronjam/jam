use adw::prelude::*;
use gtk::{Orientation, gio, glib};
use jam_client::endpoint;
use jam_core::{Message, Request};
use serde_json::{Value, json};
use std::{cell::Cell, rc::Rc};

pub fn install(group: &adw::PreferencesGroup, workspace: &str) {
    let archived = gtk::CheckButton::with_label("Include archived");
    let refresh = gtk::Button::with_label("Refresh");
    let header = gtk::Box::new(Orientation::Horizontal, 8);
    header.set_halign(gtk::Align::End);
    header.append(&archived);
    header.append(&refresh);
    let list = gtk::Box::new(Orientation::Vertical, 8);
    let info = gtk::Label::builder()
        .xalign(0.)
        .wrap(true)
        .selectable(true)
        .build();
    group.set_header_suffix(Some(&header));
    group.add(&list);
    group.add(&info);
    let tasks = Rc::new(Tasks {
        list,
        info,
        workspace: workspace.into(),
        archived,
        generation: Cell::new(0),
    });
    tasks.archived.connect_toggled(glib::clone!(
        #[weak]
        tasks,
        move |_| tasks.refresh()
    ));
    refresh.connect_clicked(glib::clone!(
        #[weak]
        tasks,
        move |_| tasks.refresh()
    ));
    group.connect_map(move |_| tasks.refresh());
}

struct Tasks {
    workspace: String,
    archived: gtk::CheckButton,
    list: gtk::Box,
    info: gtk::Label,
    generation: Cell<u64>,
}

fn field<'a>(v: &'a Value, name: &str) -> &'a str {
    v[name].as_str().unwrap_or("")
}

impl Tasks {
    fn refresh(self: &Rc<Self>) {
        let generation = self.generation.get().wrapping_add(1);
        self.generation.set(generation);
        let args = json!({"action":"list", "include_archived":self.archived.is_active()});
        let machine = endpoint::of(&self.workspace).to_owned();
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let result = query(machine, args).await;
            let Some(tasks) = weak.upgrade() else { return };
            if tasks.generation.get() != generation {
                return;
            }
            match result {
                Ok(value) => tasks.show(value),
                Err(e) => tasks.info.set_label(&e.to_string()),
            }
        });
    }
    fn show(self: &Rc<Self>, data: Value) {
        while let Some(child) = self.list.first_child() {
            self.list.remove(&child);
        }
        let in_scope = |v: &&Value| self.workspace.is_empty() || v["root"] == self.workspace;
        let heading = |label: &str| {
            let section = text(label);
            section.set_css_classes(&["caption", "heading", "dim-label"]);
            self.list.append(&section);
            self.list
                .append(&gtk::Separator::new(Orientation::Horizontal));
        };
        let mut ids = Vec::new();
        for a in data["agents"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(in_scope)
        {
            if ids.is_empty() {
                heading("Agents");
            }
            let id = field(a, "id");
            ids.push(id);
            let title = format!("{} · {}", field(a, "provider"), field(a, "role"));
            let status = if a["archived"] == true {
                "Archived"
            } else if a["closed"] == true {
                "Closed"
            } else {
                a["recovery"]["state"]
                    .as_str()
                    .or_else(|| a["activity"].as_str())
                    .unwrap_or("Unknown")
            };
            let subtitle = [field(a, "model"), field(a, "path"), status]
                .into_iter()
                .filter(|v| !v.is_empty())
                .collect::<Vec<_>>()
                .join("\n");
            let row = adw::ActionRow::builder()
                .title(glib::markup_escape_text(&title))
                .subtitle(glib::markup_escape_text(&subtitle))
                .build();
            let mut commands = vec![("Instructions", "instructions")];
            if a["archived"] != true && a["closed"] != true {
                commands.push(if a["paused"] == true {
                    ("Resume", "resume")
                } else {
                    ("Pause", "pause")
                });
            }
            for (label, action) in commands {
                let button = gtk::Button::with_label(label);
                button.set_valign(gtk::Align::Center);
                let id = id.to_owned();
                button.connect_clicked(glib::clone!(
                    #[weak(rename_to=tasks)]
                    self,
                    move |_| tasks.act(action, id.clone())
                ));
                row.add_suffix(&button);
            }
            self.list.append(&row);
        }
        let mut first_message = true;
        for msg in data["messages"].as_array().into_iter().flatten() {
            if ids.contains(&field(msg, "to"))
                && (self.archived.is_active()
                    || !matches!(field(msg, "state"), "acknowledged" | "cancelled"))
            {
                if first_message {
                    heading("Pending messages");
                    first_message = false;
                }
                let content = msg["text"].as_str().unwrap_or_else(|| field(msg, "body"));
                let row = adw::ActionRow::builder()
                    .title(glib::markup_escape_text(content))
                    .subtitle(glib::markup_escape_text(
                        msg["error"]
                            .as_str()
                            .or_else(|| msg["state"].as_str())
                            .unwrap_or("Queued"),
                    ))
                    .build();
                self.list.append(&row);
            }
        }
        for (i, task) in data["tasks"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(in_scope)
            .enumerate()
        {
            if i == 0 {
                heading("Tasks");
            }
            let state = if task["archived"] == true {
                format!("Archived · {}", field(task, "state"))
            } else if field(task, "state") == "review" {
                if field(task, "review_policy") == "coordinator" {
                    "Awaiting coordinator acceptance"
                } else {
                    "Independent review required"
                }
                .into()
            } else {
                match field(task, "delivery_status") {
                    "waiting_for_agent" => "Waiting for agent readiness",
                    "queued" => "Queued for delivery",
                    "sending" => "Sending assignment…",
                    "awaiting_peer_notification" => "Waiting for coordinator to notify worker",
                    "unacknowledged" => "Worker acknowledgement overdue",
                    "notification_sent" | "transport_accepted" => "Sent · awaiting acknowledgement",
                    "acknowledged" => "Acknowledged by agent",
                    "delivery_failed" => "Delivery failed",
                    _ => field(task, "state"),
                }
                .to_owned()
            };
            let row = adw::ActionRow::builder()
                .title(glib::markup_escape_text(field(task, "objective")))
                .subtitle(glib::markup_escape_text(&state))
                .build();
            self.list.append(&row);
            for key in ["delivery_error", "result"] {
                if let Some(value) = task[key].as_str() {
                    self.list.append(&text(value));
                }
            }
        }
        if self.list.first_child().is_none() {
            self.list
                .append(&text("No agents, messages, or tasks in this workspace."));
        }
    }
    fn act(self: &Rc<Self>, action: &'static str, id: String) {
        let weak = Rc::downgrade(self);
        let machine = endpoint::of(&self.workspace).to_owned();
        glib::spawn_future_local(async move {
            let result = query(machine, json!({"action":action,"agent":id})).await;
            let Some(tasks) = weak.upgrade() else { return };
            match result {
                Ok(data) => {
                    if action == "instructions" {
                        let mut contents = field(&data, "guidance").to_owned();
                        for file in data["files"].as_array().into_iter().flatten() {
                            contents.push_str(&format!(
                                "\n{}\n{}",
                                field(file, "path"),
                                field(file, "text")
                            ));
                        }
                        tasks.info.set_label(&contents);
                    }
                    tasks.refresh();
                }
                Err(e) => tasks.info.set_label(&e.to_string()),
            }
        });
    }
}

fn text(value: &str) -> gtk::Label {
    gtk::Label::builder()
        .label(value)
        .wrap(true)
        .xalign(0.)
        .selectable(true)
        .build()
}

async fn query(machine: String, args: Value) -> anyhow::Result<Value> {
    match gio::spawn_blocking(move || endpoint::call(&machine, Request::Coordination(args)))
        .await
        .map_err(|_| anyhow::anyhow!("Coordination worker stopped"))??
    {
        Message::Coordination(data) => Ok(data),
        _ => anyhow::bail!("Coordination unavailable"),
    }
}

#[gtk::test]
fn task_delivery_rows() {
    adw::init().unwrap();
    let tasks = Rc::new(Tasks {
        workspace: "workspace".into(),
        archived: gtk::CheckButton::new(),
        list: gtk::Box::new(Orientation::Vertical, 0),
        info: gtk::Label::new(None),
        generation: Cell::new(0),
    });
    let cases: Vec<Value> =
        serde_json::from_str(include_str!("../../../e2e/task-states.json")).unwrap();
    for case in cases {
        let mut task = case["task"].clone();
        task["root"] = json!("workspace");
        task["objective"] = json!("Example");
        tasks.show(json!({"tasks": [task, {"root": "another", "objective":"Hidden"}]}));
        let children = tasks.list.observe_children();
        let widgets = children
            .iter::<glib::Object>()
            .map(Result::unwrap)
            .collect::<Vec<_>>();
        let rows: Vec<_> = widgets
            .iter()
            .filter_map(|w| w.downcast_ref::<adw::ActionRow>())
            .collect();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].title(), "Example");
        let label = field(&case, "label");
        assert!(
            rows[0].subtitle().as_deref() == Some(label)
                || widgets
                    .iter()
                    .filter_map(|w| w.downcast_ref::<gtk::Label>())
                    .any(|l| l.text() == label),
            "missing {label} in {}",
            case["id"]
        );
        println!("Passed {}", field(&case, "id"));
    }
}
