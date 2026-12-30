use crate::{creation, session::Selection, window::Desktop};
use adw::prelude::*;
use gtk::{gio, glib};
use serde_json::{Value, json};
use std::{
    cell::{Cell, RefCell},
    rc::{Rc, Weak},
};

#[derive(Clone)]
pub(super) struct Cached {
    destination: String,
    facts: Value,
    at: std::time::Instant,
}

struct Form {
    machine: Option<Weak<super::Machine>>,
    desktop: Weak<Desktop>,
    dialog: adw::Dialog,
    name: gtk::Entry,
    address: gtk::Entry,
    facts: gtk::Box,
    status: gtk::Label,
    choices: gtk::Box,
    next: gtk::Button,
    cancel: gtk::Widget,
    generation: Cell<u64>,
    snapshot: RefCell<Value>,
    id: String,
    saved: bool,
}

fn label(value: &str) -> gtk::Label {
    gtk::Label::builder()
        .label(value)
        .xalign(0.)
        .wrap(true)
        .selectable(false)
        .build()
}

pub(super) fn open(desktop: &Rc<Desktop>, machine: Option<&Rc<super::Machine>>) {
    let endpoint = machine.map(|m| m.endpoint.as_str());
    let saved = endpoint.is_some();
    let (dialog, body, next, footer) = creation::form_with_footer(
        crate::sheet::Sheet::new(if saved {
            "Server Details"
        } else {
            "Add Machine"
        }),
        "Cancel",
        "Continue",
    );
    let name = creation::field("Name");
    let address = creation::field("SSH destination, e.g. dev@dev-server");
    let id = endpoint.map(String::from).unwrap_or_else(jam_core::id);
    if saved {
        let entry = jam_core::remote::list().and_then(|entries| {
            entries
                .into_iter()
                .find(|r| r.id == id)
                .ok_or_else(|| anyhow::anyhow!("Unknown machine"))
        });
        match entry {
            Ok(entry) => {
                name.set_text(&entry.name);
                address.set_text(&entry.destination);
            }
            Err(e) => {
                desktop.error(&e.to_string());
                return;
            }
        }
    }
    let cancel = footer
        .first_child()
        .expect("machine form has a cancel button");
    dialog
        .bind_property("can-close", &cancel, "sensitive")
        .sync_create()
        .build();
    body.append(&name);
    body.append(&address);
    let facts = gtk::Box::new(gtk::Orientation::Vertical, 6);
    let status = crate::sheet::status();
    let choices = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    choices.set_halign(gtk::Align::End);
    name.bind_property("visible", &facts, "visible")
        .invert_boolean()
        .sync_create()
        .build();
    body.append(&facts);
    body.append(&status);
    footer.append(&choices);
    let form = Rc::new(Form {
        desktop: Rc::downgrade(desktop),
        machine: machine.map(Rc::downgrade),
        dialog: dialog.clone(),
        name,
        address,
        facts,
        status,
        choices,
        next: next.clone(),
        cancel,
        generation: Cell::new(0),
        snapshot: Default::default(),
        id,
        saved,
    });
    // The form lives until the dialog closes. Signals on its children use weak references.
    let owner = RefCell::new(Some(form.clone()));
    dialog.connect_closed(move |_| {
        if let Some(form) = owner.take() {
            form.generation.set(form.generation.get().wrapping_add(1));
        }
    });
    next.connect_clicked(glib::clone!(
        #[weak]
        form,
        move |_| form.run(None)
    ));
    for field in [&form.name, &form.address] {
        field.connect_changed(glib::clone!(
            #[weak]
            form,
            move |_| form.validate()
        ));
    }
    form.validate();
    if !saved {
        dialog.set_focus(Some(&form.name));
    }
    dialog.present(Some(&desktop.view));
    if saved {
        let cached = machine
            .and_then(|m| m.inspection.borrow().clone())
            .filter(|c| c.destination == form.address.text().trim());
        if let Some(cached) = cached {
            form.name.set_visible(false);
            form.address.set_visible(false);
            form.next.set_visible(false);
            form.dialog.set_content_width(530);
            form.dialog.set_default_widget(None::<&gtk::Widget>);
            form.review(&cached.facts);
            if cached.at.elapsed() < std::time::Duration::from_secs(60) {
                return;
            }
        }
        form.run(None);
    }
}

impl Form {
    fn validate(&self) {
        self.next.set_sensitive(
            !self.name.text().trim().is_empty() && !self.address.text().trim().is_empty(),
        );
    }
    fn clear(&self) {
        self.cancel.remove_css_class("suggested-action");
        self.dialog.set_default_widget(None::<&gtk::Widget>);
        for container in [&self.facts, &self.choices] {
            while let Some(child) = container.first_child() {
                container.remove(&child);
            }
        }
    }
    fn back(self: &Rc<Self>) {
        self.generation.set(self.generation.get().wrapping_add(1));
        self.clear();
        self.dialog.set_title("Add Machine");
        self.dialog.set_content_width(440);
        self.snapshot.take();
        self.status.set_text("");
        self.name.set_visible(true);
        self.address.set_visible(true);
        self.next.set_visible(true);
        self.dialog.set_default_widget(Some(&self.next));
        self.validate();
        self.name.grab_focus();
    }
    fn button(self: &Rc<Self>, title: &str, action: impl Fn(&Rc<Form>) + 'static) -> gtk::Button {
        let button = gtk::Button::with_label(title);
        button.connect_clicked(glib::clone!(
            #[weak(rename_to=form)]
            self,
            move |_| action(&form)
        ));
        self.choices.append(&button);
        button
    }
    fn run(self: &Rc<Self>, choice: Option<&str>) {
        let Some(desktop) = self.desktop.upgrade() else {
            return;
        };
        let applying = choice.is_some();
        let token = self.generation.get().wrapping_add(1);
        self.generation.set(token);
        let refreshing = !applying && self.saved && !self.snapshot.borrow().is_null();
        if !refreshing {
            self.clear();
        }
        self.dialog.set_title(if self.saved {
            "Server Details"
        } else {
            "Add machine?"
        });
        self.dialog.set_content_width(530);
        self.dialog.set_can_close(!applying);
        self.name.set_visible(false);
        self.address.set_visible(false);
        self.next.set_visible(false);
        self.dialog.set_default_widget(None::<&gtk::Widget>);
        if !refreshing {
            let spinner = gtk::Spinner::builder()
                .spinning(true)
                .width_request(24)
                .height_request(24)
                .vexpand(true)
                .halign(gtk::Align::Center)
                .valign(gtk::Align::Center)
                .build();
            spinner.update_property(&[gtk::accessible::Property::Label(if applying {
                "Applying server action"
            } else {
                "Inspecting machine"
            })]);
            self.facts.set_vexpand(true);
            self.facts.append(&spinner);
        }
        self.status.set_text("");
        if !self.saved && !applying {
            self.button("Back", Form::back);
        }
        let artifacts = desktop
            .daemon
            .parent()
            .and_then(|p| p.parent())
            .map(|p| p.join("share/jam/servers"));
        let request = json!({"action": if applying { "apply_machine" } else { "inspect_machine" }, "id":self.id,
            "name":self.name.text().trim(), "destination":self.address.text().trim(), "artifacts":artifacts,
            "inspection":self.snapshot.borrow().to_string(), "choice":choice});
        let machine_generation = self
            .machine
            .as_ref()
            .and_then(Weak::upgrade)
            .map(|machine| machine.generation.get());
        glib::spawn_future_local(glib::clone!(
            #[weak(rename_to=form)]
            self,
            async move {
                let reply = gio::spawn_blocking(move || {
                    let helper = std::env::current_exe()?.to_string_lossy().into_owned();
                    jam_core::remote::interactive(Some(helper), || {
                        jam_core::remote::machine_command(&request)
                    })
                })
                .await;
                if form.generation.get() != token {
                    return;
                }
                form.dialog.set_can_close(true);
                form.clear();
                form.facts.set_vexpand(false);
                match reply {
                    Ok(Ok(reply)) if applying && reply["id"].is_string() => {
                        let Some(desktop) = form.desktop.upgrade() else {
                            return;
                        };
                        desktop.sidebar.load_machines(&desktop);
                        desktop
                            .sidebar
                            .connect_remote(reply["id"].as_str().unwrap());
                        desktop.select(Selection::Keep);
                        form.dialog.close();
                        return;
                    }
                    Ok(Ok(reply)) => {
                        let changed = reply.get("changed");
                        form.status.set_text(if changed.is_some() {
                        reply["notice"].as_str().unwrap_or("The machine or its sessions changed. Review these details before continuing.")
                    } else { "" });
                        let facts = changed.unwrap_or(&reply);
                        if let Some(machine) = form.machine.as_ref().and_then(Weak::upgrade)
                            && Some(machine.generation.get()) == machine_generation
                        {
                            machine.inspection.replace(Some(Cached {
                                destination: form.address.text().trim().into(),
                                facts: facts.clone(),
                                at: std::time::Instant::now(),
                            }));
                        }
                        form.review(facts);
                    }
                    result => {
                        form.snapshot.take();
                        if let Some(machine) = form.machine.as_ref().and_then(Weak::upgrade) {
                            machine.inspection.take();
                        }
                        let error = match result {
                            Ok(Err(e)) => format!("{e:#}"),
                            _ => "Could not inspect machine".into(),
                        };
                        form.status.set_text(&error);
                        form.button("Retry", |form| form.run(None));
                    }
                }
                if !form.saved {
                    let back = form.button("Back", Form::back);
                    form.choices
                        .reorder_child_after(&back, None::<&gtk::Widget>);
                }
            }
        ));
    }
    fn review(self: &Rc<Self>, host: &Value) {
        self.snapshot.replace(host.clone());
        while let Some(child) = self.facts.first_child() {
            self.facts.remove(&child);
        }
        let heading = gtk::Box::new(gtk::Orientation::Horizontal, 14);
        let icon = gtk::Image::from_icon_name(&super::os_icon(
            host["platform"].as_str().unwrap_or_default(),
            host["distro"].as_str().unwrap_or_default(),
        ));
        icon.set_pixel_size(42);
        icon.set_opacity(0.85);
        heading.append(&icon);
        let identity = gtk::Box::new(gtk::Orientation::Vertical, 2);
        let name = label(self.name.text().trim());
        name.add_css_class("jam-server-name");
        identity.append(&name);
        let destination = label(self.address.text().trim());
        destination.add_css_class("dim-label");
        identity.append(&destination);
        heading.append(&identity);
        self.facts.append(&heading);
        let choices = host["actions"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>();
        let mut facts = vec![(
            "System",
            format!(
                "{} ({})",
                host["system"].as_str().unwrap_or("Unknown"),
                host["arch"].as_str().unwrap_or("Unknown")
            ),
        )];
        let installed = host["info"]["release_version"]
            .as_str()
            .or(host["installed_version"].as_str());
        let available = host["available_version"].as_str();
        let same_version_upgrade = installed.is_some()
            && installed == available
            && choices
                .iter()
                .any(|c| matches!(*c, "upgrade" | "upgrade_stopped"));
        let version = |release: Option<&str>, build: Option<&str>| {
            let release = release.unwrap_or("Unknown version");
            if same_version_upgrade && let Some(build) = build {
                return format!("{release} ({})", build.chars().take(8).collect::<String>());
            }
            release.to_owned()
        };
        let running = host["running"] == true;
        let server = if running {
            "Running"
        } else if host["installed"] == true {
            "Stopped"
        } else if host["installed"] == false && host["running"] == false {
            "Not installed"
        } else {
            "Unknown"
        };
        facts.push(("Jam server", server.into()));
        if running || host["installed"] == true {
            let build = &host["installed_info"];
            let id = if running {
                host["info"]["build"].as_str()
            } else {
                build["server_build"].as_str().or(build["build"].as_str())
            };
            facts.push(("Version", version(installed, id)));
        }
        if let Some(client) = host["client_version"].as_str() {
            facts.push(("Your client", client.to_owned()));
        }
        if available.is_some()
            && choices
                .iter()
                .any(|c| matches!(*c, "install" | "upgrade" | "upgrade_stopped" | "takeover"))
        {
            facts.push((
                "Available",
                version(available, host["available_build"].as_str()),
            ));
        }
        if choices.contains(&"takeover")
            && let Some(path) = host["identity"]["executable"].as_str()
        {
            facts.push(("Replacing", path.into()));
        }
        for (label, key) in [
            ("Workspaces", "workspaces"),
            ("Running terminals", "terminals"),
        ] {
            if let Some(count) = host[key].as_u64() {
                facts.push((label, count.to_string()));
            }
        }
        let grid = gtk::Grid::builder()
            .column_spacing(18)
            .row_spacing(6)
            .build();
        for (row, (title, value)) in facts.into_iter().enumerate() {
            let key = label(title);
            key.add_css_class("dim-label");
            grid.attach(&key, 0, row as i32, 1, 1);
            grid.attach(&label(&value), 1, row as i32, 1, 1);
        }
        self.facts.append(&grid);
        let interrupts = |c: &str| matches!(c, "upgrade" | "takeover" | "recover");
        // As on Mac, make Cancel the default when the first option interrupts sessions.
        if choices.first().is_some_and(|c| interrupts(c)) {
            self.cancel.add_css_class("suggested-action");
            self.dialog.set_default_widget(Some(&self.cancel));
        }
        if choices.iter().any(|c| interrupts(c))
            && let Some(n) = host["terminals"].as_u64().filter(|n| *n > 0)
        {
            self.facts.append(&label(&format!(
                "Restarting ends {n} running terminal{}.",
                if n == 1 { "" } else { "s" }
            )));
        }
        if let Some(problem) = host["problem"].as_str() {
            self.status.set_text(problem);
        }
        if choices.is_empty() {
            self.button("Retry", |form| form.run(None));
        }
        for &choice in choices.iter().rev() {
            let title = match choice {
                "connect" => "Connect",
                "install" => "Install & Connect",
                "start" => "Start & Connect",
                "upgrade" | "upgrade_stopped" => "Upgrade & Connect",
                "takeover" => "Take Over",
                "recover" => "Recover & Connect",
                "update_client" => "Update Jam…",
                _ => continue,
            };
            let action = choice.to_owned();
            let button = self.button(title, move |form| {
                if action == "update_client" {
                    if let Some(desktop) = form.desktop.upgrade() {
                        desktop
                            .updates
                            .require(&form.id, form.snapshot.borrow()["minimum_version"].as_str());
                        desktop.updates.check();
                        form.dialog.close();
                        desktop.command("settings");
                    }
                } else {
                    form.run(Some(&action));
                }
            });
            if interrupts(choice) {
                button.add_css_class("destructive-action");
            } else if Some(&choice) == choices.first() {
                button.add_css_class("suggested-action");
                self.dialog.set_default_widget(Some(&button));
            }
        }
    }
}
