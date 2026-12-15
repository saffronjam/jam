use crate::{session::Selection, window::Desktop};
use adw::prelude::*;
use anyhow::{Result, bail};
use futures_util::future::{Either, select};
use gtk::{gio, glib};
use jam_core::{Message, Request, State};
use std::{rc::Rc, time::Duration};

#[derive(Clone, Copy)]
enum Removal {
    Close { group: bool },
    Delete { force: bool },
}

pub fn close(desktop: &Rc<Desktop>, id: &str) {
    let state = desktop.layout.borrow();
    let Some(workspace) = state.workspaces.iter().find(|w| w.id == id) else {
        return;
    };
    let group = workspace.parent.is_none();
    let affected = state
        .workspaces
        .iter()
        .filter(|w| w.id == id || (group && w.parent.as_deref() == Some(id)))
        .collect::<Vec<_>>();
    let names = affected
        .iter()
        .map(|w| w.name.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    let live = affected.iter().any(|w| {
        let mut ids = Vec::new();
        for tab in &w.tabs {
            tab.root.ids(&mut ids);
        }
        if let Some(pane) = w.coordinator.as_ref().and_then(|c| c["pane"].as_str()) {
            ids.push(pane.into());
        }
        ids.iter()
            .any(|id| !state.panes.iter().any(|p| &p.id == id && p.exited))
    });
    drop(state);
    let action = Removal::Close { group };
    if live {
        let title = if group {
            "Close project and its open worktrees?"
        } else {
            "Close workspace?"
        };
        confirm(
            desktop,
            id,
            action,
            title,
            &format!(
                "{names}\n\nRunning terminals will stop. Checkout files and branches will be preserved."
            ),
            "Close",
        );
    } else {
        start(desktop, id, action);
    }
}

pub fn delete(desktop: &Rc<Desktop>, id: &str, force: bool) {
    if !desktop.deletion_enabled() {
        return;
    }
    let state = desktop.layout.borrow();
    let Some(w) = state
        .workspaces
        .iter()
        .find(|w| w.id == id && w.parent.is_some())
    else {
        return;
    };
    let mut body = format!(
        "{}\n\nThis stops its terminals and deletes checkout files. Branches are preserved.",
        w.path
    );
    let (title, button) = if force {
        body.push_str("\n\nUncommitted and untracked files will be permanently lost.");
        ("Force delete checkout?", "Force Delete")
    } else {
        ("Delete checkout?", "Delete")
    };
    confirm(desktop, id, Removal::Delete { force }, title, &body, button);
}

fn confirm(
    desktop: &Rc<Desktop>,
    id: &str,
    action: Removal,
    title: &str,
    body: &str,
    button: &str,
) {
    let dialog = confirmation(title, body, button);
    let id = id.to_owned();
    dialog.connect_response(
        Some("confirm"),
        glib::clone!(
            #[weak]
            desktop,
            move |_, _| start(&desktop, &id, action)
        ),
    );
    dialog.present(Some(&desktop.view));
}

pub(super) fn confirmation(title: &str, body: &str, button: &str) -> adw::AlertDialog {
    let dialog = adw::AlertDialog::builder()
        .heading(title)
        .body(body)
        .build();
    dialog.add_response("cancel", "Cancel");
    dialog.add_response("confirm", button);
    dialog.set_default_response(Some("cancel"));
    dialog.set_response_appearance("cancel", adw::ResponseAppearance::Suggested);
    dialog.set_close_response("cancel");
    dialog.set_response_appearance("confirm", adw::ResponseAppearance::Destructive);
    dialog
}

pub fn confirm_batch(desktop: &Rc<Desktop>, mut batch: crate::sidebar::Batch, deleting: bool) {
    // Close children first. A group close could capture a newly opened, unselected worktree.
    batch.targets.sort_by_key(|w| w.parent.is_none());
    let count = batch.targets.len();
    let (heading, label, detail, action) = if deleting {
        (
            format!("Delete {count} checkouts?"),
            "Delete",
            "Running terminals will stop and checkout files will be deleted. Branches are preserved.",
            Removal::Delete { force: false },
        )
    } else {
        (
            format!("Close {count} workspaces?"),
            "Close",
            "Running terminals will stop. Checkout files and branches will be preserved.",
            Removal::Close { group: false },
        )
    };
    let dialog = confirmation(&heading, detail, label);
    let list = gtk::Box::new(gtk::Orientation::Vertical, 6);
    for w in &batch.targets {
        let host = desktop
            .sidebar
            .remote_name(jam_client::endpoint::of(&w.id))
            .unwrap_or_else(|| "Local".into());
        list.append(
            &gtk::Label::builder()
                .label(format!("{host} · {}\n{}", w.name, w.path))
                .xalign(0.)
                .wrap(true)
                .selectable(true)
                .build(),
        );
    }
    dialog.set_extra_child(Some(
        &gtk::ScrolledWindow::builder()
            .child(&list)
            .propagate_natural_height(true)
            .max_content_height(230)
            .build(),
    ));
    dialog.connect_response(Some("confirm"), glib::clone!(
        #[weak] desktop,
        move |_, _| {
            if !batch.valid(&desktop) || !batch.can_remove(&desktop, deleting) {
                desktop.error("The selected workspaces changed or became unavailable. Review the selection and try again.");
                return;
            }
            let ids: Vec<_> = batch.targets.iter().map(|w| w.id.clone()).collect();
            start_targets(&desktop, ids.clone(), ids, action);
        }
    ));
    dialog.present(Some(&desktop.view));
}

fn start(desktop: &Rc<Desktop>, id: &str, action: Removal) {
    let ids: Vec<_> = desktop
        .layout
        .borrow()
        .workspaces
        .iter()
        .filter(|w| {
            w.id == id
                || (matches!(action, Removal::Close { group: true })
                    && w.parent.as_deref() == Some(id))
        })
        .map(|w| w.id.clone())
        .collect();
    start_targets(desktop, vec![id.into()], ids, action);
}

fn start_targets(desktop: &Rc<Desktop>, targets: Vec<String>, ids: Vec<String>, action: Removal) {
    if ids.is_empty()
        || ids
            .iter()
            .any(|id| desktop.removing.borrow().contains_key(id))
    {
        return;
    }
    let label = match action {
        Removal::Close { .. } => "Closing workspace",
        Removal::Delete { .. } => "Deleting checkout",
    };
    for id in &ids {
        let spinner = gtk::Spinner::builder()
            .accessible_role(gtk::AccessibleRole::ProgressBar)
            .halign(gtk::Align::Center)
            .valign(gtk::Align::Center)
            .width_request(24)
            .height_request(24)
            .visible(false)
            .build();
        spinner.update_property(&[gtk::accessible::Property::Label(label)]);
        desktop.removing.borrow_mut().insert(id.clone(), spinner);
    }
    desktop.select(Selection::Keep);
    let batch = targets.len() > 1;
    let weak = Rc::downgrade(desktop);
    glib::spawn_future_local(async move {
        let operation = gio::spawn_blocking(move || {
            targets
                .into_iter()
                .map(|id| {
                    let request = match action {
                        Removal::Close { group } => Request::WorkspaceClose {
                            workspace: id.clone(),
                            group,
                        },
                        Removal::Delete { force } => Request::WorktreeRemove {
                            workspace: id.clone(),
                            force,
                        },
                    };
                    let result = finish(jam_client::endpoint::of(&id), request);
                    (id, result)
                })
                .collect::<Vec<_>>()
        });
        let delay = glib::timeout_future(Duration::from_millis(300));
        let result = match select(operation, delay).await {
            Either::Left((result, _)) => result,
            Either::Right(((), operation)) => {
                if let Some(desktop) = weak.upgrade() {
                    for id in &ids {
                        if let Some(spinner) = desktop.removing.borrow().get(id) {
                            spinner.set_visible(true);
                            spinner.start();
                        }
                        desktop.sidebar.show_operation(id, Some(label));
                    }
                }
                operation.await
            }
        };
        let Some(desktop) = weak.upgrade() else {
            return;
        };
        desktop
            .removing
            .borrow_mut()
            .retain(|w, _| !ids.contains(w));
        let mut errors = Vec::new();
        if let Ok(results) = result {
            for (id, result) in results {
                match result {
                    Ok(state) => desktop.merge(jam_client::endpoint::of(&id), state),
                    Err(e)
                        if !batch
                            && matches!(action, Removal::Delete { force: false })
                            && e.to_string().contains("local changes") =>
                    {
                        delete(&desktop, &id, true)
                    }
                    Err(e) if batch => {
                        let state = desktop.layout.borrow();
                        let name = state
                            .workspaces
                            .iter()
                            .find(|w| w.id == id)
                            .map_or(id.as_str(), |w| w.name.as_str());
                        errors.push(format!("{name} — {e}"));
                    }
                    Err(e) => errors.push(e.to_string()),
                }
            }
        } else {
            errors.push("Could not confirm workspace removal".into());
        }
        if !errors.is_empty() {
            desktop.error(&errors.join("\n"));
        }
        desktop.select(Selection::Keep);
        for id in &ids {
            desktop.sidebar.show_operation(id, None);
        }
    });
}

fn finish(endpoint: &str, request: Request) -> Result<State> {
    let call = |r| jam_client::endpoint::call(endpoint, r);
    let mut reply = call(request)?;
    loop {
        reply = match reply {
            Message::State(state) => return Ok(state),
            Message::Operation {
                error: Some(error), ..
            } => bail!("{error}"),
            Message::Operation { done: true, .. } => call(Request::State)?,
            Message::Operation { id, .. } => {
                std::thread::sleep(Duration::from_millis(100));
                call(Request::Operation { id })?
            }
            _ => bail!("Could not confirm workspace removal"),
        };
    }
}
