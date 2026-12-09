use adw::prelude::*;
use gtk::{Orientation, gio, glib};
use jam_core::agents::{self, Action, Agent, AgentReport, Locations};

pub fn open(parent: &impl IsA<gtk::Widget>) {
    let dialog = adw::Dialog::builder()
        .title("Agent Integrations")
        .content_width(520)
        .content_height(440)
        .build();
    let view = adw::ToolbarView::new();
    view.add_top_bar(&adw::HeaderBar::new());
    let list = gtk::Box::new(Orientation::Vertical, 14);
    list.set_margin_start(18);
    list.set_margin_end(18);
    list.set_margin_top(12);
    list.set_margin_bottom(18);
    let scroll = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .child(&list)
        .build();
    view.set_content(Some(&scroll));
    dialog.set_child(Some(&view));
    dialog.present(Some(parent));
    refresh(&list, Action::Status, None);
}

fn refresh(list: &gtk::Box, action: Action, agent: Option<Agent>) {
    list.set_sensitive(false);
    let weak = list.downgrade();
    glib::spawn_future_local(async move {
        let result = gio::spawn_blocking(move || -> anyhow::Result<_> {
            let locations = Locations::environment()?;
            if let Some(agent) = agent {
                agents::manage(action, &[agent], &locations, false)?;
            }
            agents::manage(Action::Status, &[], &locations, false)
        })
        .await;
        let Some(list) = weak.upgrade() else { return };
        list.set_sensitive(true);
        match result {
            Ok(Ok(reports)) => {
                while let Some(child) = list.first_child() {
                    list.remove(&child);
                }
                let explanation =
                    message("The skill provides Jam commands. The hook reports agent activity.");
                explanation.set_selectable(false);
                list.append(&explanation);
                for report in reports {
                    row(&list, report);
                }
                if action != Action::Status {
                    list.append(&message(
                        "Start a new agent session to use the updated integration.",
                    ));
                }
            }
            Ok(Err(e)) => list.append(&message(&e.to_string())),
            Err(_) => list.append(&message("Could not read agent integrations")),
        }
    });
}

fn message(text: &str) -> gtk::Label {
    gtk::Label::builder()
        .label(text)
        .xalign(0.)
        .wrap(true)
        .selectable(true)
        .build()
}

fn row(list: &gtk::Box, report: AgentReport) {
    let name = match report.agent {
        Agent::Claude => "Claude Code",
        Agent::Codex => "Codex",
    };
    let group = adw::PreferencesGroup::builder().title(name).build();
    let installed = report.skill == "current" && report.hook == "current";
    let status = if installed {
        "Installed".into()
    } else {
        format!("Skill: {}, hook: {}", report.skill, report.hook)
    };
    let entry = adw::ActionRow::builder()
        .title(status)
        .subtitle(if report.detected {
            "Detected"
        } else {
            "Not detected"
        })
        .build();
    group.set_description(Some(&format!(
        "Skill: {}\nHook: {}",
        report.skill_path.display(),
        report.hook_path.display()
    )));
    let agent = report.agent;
    for (action, label, id, visible) in [
        (
            Action::Remove,
            "Remove",
            "remove",
            report.hook != "missing" || ["current", "outdated"].contains(&report.skill.as_str()),
        ),
        (
            Action::Setup,
            if report.skill == "outdated" || report.hook == "outdated" {
                "Update"
            } else {
                "Install"
            },
            "install",
            !installed,
        ),
    ] {
        if !visible {
            continue;
        }
        let button = gtk::Button::with_label(label);
        button.set_valign(gtk::Align::Center);
        button.set_sensitive(action != Action::Setup || report.skill != "foreign");
        button.update_property(&[gtk::accessible::Property::Description(&format!(
            "integration.{}.{id}",
            agent.name()
        ))]);
        button.connect_clicked(glib::clone!(
            #[weak]
            list,
            move |_| refresh(&list, action, Some(agent))
        ));
        entry.add_suffix(&button);
    }
    group.add(&entry);
    if report.skill == "foreign" {
        group.add(&message("Your existing skill will be preserved."));
    }
    list.append(&group);
}
