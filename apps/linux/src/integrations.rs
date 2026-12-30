use adw::prelude::*;
use gtk::{Orientation, gio, glib};
use jam_core::agents::{self, Action, Agent, AgentReport, Locations};

pub fn open(parent: &impl IsA<gtk::Widget>) {
    let dialog = adw::Dialog::builder()
        .title("Agent Integrations")
        .content_width(500)
        .content_height(392)
        .build();
    let sheet = crate::sheet::Sheet::new("Agent Integrations");
    sheet.divider();
    let list = gtk::Box::new(Orientation::Vertical, 14);
    let scroll = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .child(&list)
        .build();
    scroll.set_vexpand(true);
    sheet.body.append(&scroll);
    let done = gtk::Button::builder()
        .label("Done")
        .halign(gtk::Align::End)
        .build();
    done.connect_clicked(glib::clone!(
        #[weak]
        dialog,
        move |_| {
            dialog.close();
        }
    ));
    sheet.actions.append(&done);
    sheet.install(&dialog);
    dialog.set_focus(Some(&done));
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
                explanation.add_css_class("dim-label");
                list.append(&explanation);
                for (i, report) in reports.into_iter().enumerate() {
                    if i != 0 {
                        list.append(&gtk::Separator::new(Orientation::Horizontal));
                    }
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
    let group = gtk::Box::new(Orientation::Vertical, 4);
    let installed = report.skill == "current" && report.hook == "current";
    let status = if installed {
        "Installed".into()
    } else {
        format!("Skill: {}, hook: {}", report.skill, report.hook)
    };
    let heading = gtk::Box::new(Orientation::Horizontal, 12);
    heading.append(
        &gtk::Label::builder()
            .label(name)
            .css_classes(["heading", "caption"])
            .build(),
    );
    let state = gtk::Label::builder()
        .label(status)
        .css_classes(["caption", "dim-label"])
        .wrap(true)
        .hexpand(true)
        .xalign(1.)
        .build();
    heading.append(&state);
    group.append(&heading);
    for path in [report.skill_path, report.hook_path] {
        let path = message(&path.display().to_string());
        path.set_css_classes(&["caption", "monospace"]);
        path.set_wrap_mode(gtk::pango::WrapMode::WordChar);
        group.append(&path);
    }
    let actions = gtk::Box::new(Orientation::Horizontal, 8);
    let detection = gtk::Label::builder()
        .label(if report.detected {
            "Detected"
        } else {
            "Not detected"
        })
        .css_classes(["dim-label", "caption"])
        .hexpand(true)
        .xalign(0.)
        .build();
    actions.append(&detection);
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
        actions.append(&button);
    }
    group.append(&actions);
    if report.skill == "foreign" {
        group.append(&message("Your existing skill will be preserved."));
    }
    list.append(&group);
}
