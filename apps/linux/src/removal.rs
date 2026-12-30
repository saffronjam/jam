use crate::{session::Selection, sidebar::Sidebar, window::Desktop};
use adw::prelude::*;
use anyhow::{Result, bail};
use futures_util::future::{Either, select};
use gtk::{gio, glib};
use jam_core::{Message, Request, State, Workspace};
use std::{rc::Rc, time::Duration};

pub(super) const CLOSE_DETAIL: &str =
    "Running terminals will stop. Files and branches will be preserved.";
const SHEET_MARGIN: i32 = 20;
pub(super) const SHEET_BODY_WIDTH: i32 = 444;
const SHEET_WIDTH: i32 = SHEET_BODY_WIDTH + 2 * SHEET_MARGIN;

#[derive(Clone, Copy)]
enum Removal {
    Close { group: bool },
    Delete { force: bool },
}

pub(super) fn close_targets<'a>(
    state: &'a State,
    id: &str,
    group: bool,
) -> (&'static str, Vec<&'a Workspace>) {
    let affected = state
        .workspaces
        .iter()
        .filter(|w| w.id == id || (group && w.parent.as_deref() == Some(id)))
        .collect::<Vec<_>>();
    let title = if !group {
        "Close workspace?"
    } else if affected.len() > 1 {
        "Close project and its open worktrees?"
    } else {
        "Close project?"
    };
    (title, affected)
}

pub fn close(desktop: &Rc<Desktop>, id: &str) {
    let state = desktop.layout.borrow();
    let Some(workspace) = state.workspaces.iter().find(|w| w.id == id) else {
        return;
    };
    let group = workspace.parent.is_none();
    let (title, affected) = close_targets(&state, id, group);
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
    let list = live.then(|| target_list(&desktop.sidebar, affected));
    drop(state);
    let action = Removal::Close { group };
    if let Some(list) = list {
        confirm(
            desktop,
            id,
            action,
            title,
            CLOSE_DETAIL,
            "Close",
            Some(&list),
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
    let list = target_list(&desktop.sidebar, [w]);
    let body =
        "Running terminals will stop and checkout files will be deleted. Branches are preserved.";
    let (title, button) = if force {
        ("Force delete checkout?", "Force Delete")
    } else {
        ("Delete checkout?", "Delete")
    };
    confirm(
        desktop,
        id,
        Removal::Delete { force },
        title,
        body,
        button,
        Some(&list),
    );
}

fn confirm(
    desktop: &Rc<Desktop>,
    id: &str,
    action: Removal,
    title: &str,
    body: &str,
    button: &str,
    targets: Option<&gtk::Grid>,
) {
    let id = id.to_owned();
    confirmation(
        title,
        body,
        button,
        targets,
        matches!(action, Removal::Delete { force: true }).then(force_warning),
        glib::clone!(
            #[weak]
            desktop,
            move |confirmed| {
                if confirmed {
                    start(&desktop, &id, action);
                }
            }
        ),
    )
    .present(Some(&desktop.view));
}

pub(super) fn display_path(path: &str, home: Option<&std::path::Path>) -> String {
    let Some(relative) = home
        .filter(|h| h.is_absolute())
        .and_then(|h| std::path::Path::new(path).strip_prefix(h).ok())
    else {
        return path.into();
    };
    std::path::Path::new("~")
        .join(relative)
        .display()
        .to_string()
        .trim_end_matches('/')
        .to_owned()
}

#[test]
fn checkout_paths_use_the_owning_machines_home() {
    let home = Some(std::path::Path::new("/home/demo"));
    assert_eq!(display_path("/home/demo", home), "~");
    assert_eq!(display_path("/home/demo/jam", home), "~/jam");
    assert_eq!(display_path("/home/demo2/jam", home), "/home/demo2/jam");
    assert_eq!(display_path("/home/demo/jam", None), "/home/demo/jam");
}

pub(super) fn target_list<'a>(
    sidebar: &Sidebar,
    targets: impl IntoIterator<Item = &'a Workspace>,
) -> gtk::Grid {
    let grid = gtk::Grid::builder()
        .column_spacing(24)
        .row_spacing(10)
        .margin_top(6)
        .build();
    let label = |value: &str| {
        gtk::Label::builder()
            .label(value)
            .xalign(0.)
            .valign(gtk::Align::Start)
            .wrap(true)
            .wrap_mode(gtk::pango::WrapMode::WordChar)
            .build()
    };
    for (row, w) in targets.into_iter().enumerate() {
        let host = sidebar
            .remote_name(jam_client::endpoint::of(&w.id))
            .unwrap_or_else(|| "Local".into());
        let machine = label(&host);
        machine.set_max_width_chars(18);
        machine.add_css_class("dim-label");
        let workspace = gtk::Box::new(gtk::Orientation::Vertical, 2);
        workspace.set_hexpand(true);
        let name = label(&w.name);
        name.add_css_class("heading");
        workspace.append(&name);
        let home = sidebar.home(jam_client::endpoint::of(&w.id));
        let path = label(&display_path(&w.path, home.as_deref()));
        path.set_tooltip_text(Some(&w.path));
        path.set_css_classes(&["caption", "dim-label"]);
        path.set_selectable(true);
        workspace.append(&path);
        grid.attach(&machine, 0, row as i32, 1, 1);
        grid.attach(&workspace, 1, row as i32, 1, 1);
    }
    grid
}

/// Keep UI Debug and the live sheet on the same confirmation layout.
pub(super) fn sheet_layout() -> (gtk::Box, gtk::Label, gtk::Box, gtk::Box) {
    let content = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(14)
        .css_classes(["jam-confirmation-content"])
        .margin_top(20)
        .margin_bottom(18)
        .margin_start(SHEET_MARGIN)
        .margin_end(SHEET_MARGIN)
        .build();
    let heading = gtk::Label::builder()
        .css_classes(["jam-confirmation-title"])
        .justify(gtk::Justification::Center)
        .wrap(true)
        .build();
    content.append(&heading);
    let details = gtk::Box::new(gtk::Orientation::Vertical, 10);
    content.append(
        &gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .propagate_natural_height(true)
            .vexpand(true)
            .max_content_height(330)
            .child(&details)
            .build(),
    );
    let actions = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    actions.add_css_class("jam-dialog-actions");
    actions.set_halign(gtk::Align::End);
    content.append(&actions);
    (content, heading, details, actions)
}

pub(super) fn force_warning() -> gtk::Label {
    let warning = crate::usage::text("Uncommitted and untracked files will be permanently lost.");
    warning.add_css_class("heading");
    warning
}

pub(super) fn confirmation(
    title: &str,
    body: &str,
    button: &str,
    targets: Option<&gtk::Grid>,
    warning: Option<gtk::Label>,
    respond: impl Fn(bool) + 'static,
) -> adw::Dialog {
    let (content, heading, details, actions) = sheet_layout();
    heading.set_label(title);
    let summary = crate::usage::text(body);
    summary.set_wrap_mode(gtk::pango::WrapMode::WordChar);
    details.append(&summary);
    if let Some(targets) = targets {
        details.append(targets);
    }
    if let Some(warning) = warning {
        details.append(&warning);
    }
    let cancel = gtk::Button::with_label("Cancel");
    let accept = gtk::Button::with_label(button);
    accept.add_css_class("destructive-action");
    actions.append(&cancel);
    actions.append(&accept);
    let dialog = adw::Dialog::builder()
        .title(title)
        .accessible_role(gtk::AccessibleRole::AlertDialog)
        .content_width(SHEET_WIDTH)
        .css_classes(["jam-confirmation"])
        .child(&content)
        .default_widget(&cancel)
        .focus_widget(&cancel)
        .build();
    // Escape, outside clicks and programmatic dismissal all cancel.
    let confirmed = Rc::new(std::cell::Cell::new(false));
    cancel.connect_clicked(glib::clone!(
        #[weak]
        dialog,
        move |_| {
            dialog.close();
        }
    ));
    accept.connect_clicked(glib::clone!(
        #[weak]
        dialog,
        #[strong]
        confirmed,
        move |_| {
            confirmed.set(true);
            dialog.close();
        }
    ));
    dialog.connect_closed(move |_| respond(confirmed.get()));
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
            CLOSE_DETAIL,
            Removal::Close { group: false },
        )
    };
    let list = target_list(&desktop.sidebar, &batch.targets);
    let dialog = confirmation(
        &heading,
        detail,
        label,
        Some(&list),
        None,
        glib::clone!(
            #[weak]
            desktop,
            move |confirmed| {
                if !confirmed {
                    return;
                }
                if !batch.valid(&desktop) || !batch.can_remove(&desktop, deleting) {
                    desktop.error("The selected workspaces changed or became unavailable. Review the selection and try again.");
                    return;
                }
                let ids: Vec<_> = batch.targets.iter().map(|w| w.id.clone()).collect();
                start_targets(&desktop, ids.clone(), ids, action);
            }
        ),
    );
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
