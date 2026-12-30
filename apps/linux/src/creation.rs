use crate::{session::Selection, window::Desktop};
use adw::prelude::*;
use gtk::{Orientation, gio, glib};
use jam_client::workspaces::Creation;
use jam_core::{Message, Request};
use std::{cell::RefCell, rc::Rc};

#[derive(Default)]
pub struct Creations {
    pending: RefCell<Vec<Rc<Pending>>>,
    selected: RefCell<String>,
}

#[derive(Clone)]
pub struct PendingRow {
    pub id: String,
    pub name: String,
    pub parent: Option<String>,
}

struct Pending {
    endpoint: String,
    creating: bool,
    row: PendingRow,
    receipt: RefCell<Option<Creation>>,
    page: gtk::Box,
    status: gtk::Label,
    detail: gtk::Label,
    warning: gtk::Box,
    spinner: gtk::Spinner,
    buttons: gtk::Box,
    retry: gtk::Button,
}

impl Creations {
    pub fn set_machine_connected(&self, endpoint: &str, connected: bool) {
        for pending in self
            .pending
            .borrow()
            .iter()
            .filter(|p| p.endpoint == endpoint)
        {
            pending.retry.set_sensitive(connected);
        }
    }
    pub fn selected(&self) -> String {
        self.selected.borrow().clone()
    }
    pub fn rows(&self) -> Vec<PendingRow> {
        self.pending
            .borrow()
            .iter()
            .map(|p| p.row.clone())
            .collect()
    }
    pub fn select(&self, target: &Selection) -> bool {
        if !matches!(target, Selection::Keep) {
            let id = match target {
                Selection::Workspace(id)
                    if self.pending.borrow().iter().any(|p| &p.row.id == id) =>
                {
                    id.clone()
                }
                _ => String::new(),
            };
            self.selected.replace(id);
        }
        !self.selected.borrow().is_empty()
    }
    pub fn present(&self, desktop: &Rc<Desktop>) {
        if let Some(pending) = self
            .pending
            .borrow()
            .iter()
            .find(|p| p.row.id == *self.selected.borrow())
            && desktop.view.content().as_ref() != Some(pending.page.upcast_ref())
        {
            desktop.update_strip(None);
            desktop.view.set_content(Some(&pending.page));
            pending.page.grab_focus();
        }
    }
    fn remove(&self, id: &str) -> bool {
        self.pending.borrow_mut().retain(|p| p.row.id != id);
        if self.selected.borrow().as_str() == id {
            self.selected.take();
            true
        } else {
            false
        }
    }
}

pub fn begin(desktop: &Rc<Desktop>, name: &str, request: Request) {
    let endpoint = desktop.current_endpoint();
    begin_on(desktop, endpoint, name, request);
}

pub fn new_workspace(desktop: &Rc<Desktop>, endpoint: String) {
    begin_on(
        desktop,
        endpoint,
        "~",
        Request::NewWorkspace {
            path: String::new(),
        },
    );
}

fn begin_on(desktop: &Rc<Desktop>, endpoint: String, name: &str, request: Request) {
    let parent = match &request {
        Request::WorktreeCreate { workspace, .. }
        | Request::WorktreeOpen {
            workspace: Some(workspace),
            ..
        } => jam_core::workspaces::owner(&desktop.layout.borrow(), workspace).ok(),
        _ => None,
    };
    let request = match jam_client::endpoint::unscoped(&endpoint, request) {
        Ok(request) => request,
        Err(e) => {
            desktop.error(&e.to_string());
            return;
        }
    };
    let page = gtk::Box::new(Orientation::Vertical, 8);
    page.set_focusable(true);
    page.set_valign(gtk::Align::Center);
    let status = gtk::Label::builder().wrap(true).build();
    let warning = gtk::Box::new(Orientation::Horizontal, 6);
    warning.set_halign(gtk::Align::Center);
    let icon = gtk::Image::from_icon_name("dialog-warning-symbolic");
    icon.add_css_class("warning");
    warning.append(&icon);
    let detail = gtk::Label::builder()
        .wrap(true)
        .max_width_chars(55)
        .selectable(true)
        .build();
    warning.append(&detail);
    let spinner = gtk::Spinner::builder()
        .spinning(true)
        .width_request(26)
        .height_request(26)
        .halign(gtk::Align::Center)
        .build();
    page.append(&spinner);
    page.append(&status);
    page.append(&warning);
    let buttons = gtk::Box::new(Orientation::Horizontal, 8);
    buttons.set_halign(gtk::Align::Center);
    buttons.set_visible(false);
    let dismiss = gtk::Button::with_label("Dismiss");
    let retry = gtk::Button::with_label("Retry");
    retry.set_sensitive(desktop.sidebar.connected(&endpoint));
    buttons.append(&dismiss);
    buttons.append(&retry);
    page.append(&buttons);
    let creating = matches!(
        request,
        Request::NewWorkspace { .. } | Request::WorktreeCreate { .. }
    );
    let receipt = Creation::new(request);
    let id = if endpoint.is_empty() {
        receipt.proposed_id().to_owned()
    } else {
        format!("{endpoint}|{}", receipt.proposed_id())
    };
    let pending = Rc::new(Pending {
        endpoint,
        creating,
        row: PendingRow {
            id,
            name: name.into(),
            parent,
        },
        receipt: RefCell::new(Some(receipt)),
        page,
        status,
        detail,
        warning,
        spinner,
        buttons,
        retry: retry.clone(),
    });
    retry.connect_clicked(glib::clone!(
        #[weak]
        desktop,
        #[weak]
        pending,
        move |_| run(&desktop, &pending)
    ));
    let previous = desktop.workspace.borrow().clone();
    dismiss.connect_clicked(glib::clone!(
        #[weak]
        desktop,
        #[weak]
        pending,
        move |_| {
            desktop.creations.remove(&pending.row.id);
            if desktop
                .layout
                .borrow()
                .workspaces
                .iter()
                .any(|w| w.id == previous)
            {
                desktop.select(Selection::Workspace(previous.clone()));
            } else {
                desktop.select_machine(&pending.endpoint);
            }
        }
    ));
    desktop.creations.pending.borrow_mut().push(pending.clone());
    desktop.select(Selection::Workspace(pending.row.id.clone()));
    run(desktop, &pending);
}

fn run(desktop: &Rc<Desktop>, pending: &Rc<Pending>) {
    let Some(mut receipt) = pending.receipt.take() else {
        return;
    };
    let (operation, caption) = if pending.creating {
        (
            "Creating workspace",
            format!("Creating {}…", pending.row.name),
        )
    } else {
        (
            "Opening workspace",
            format!("Opening {}…", pending.row.name),
        )
    };
    desktop
        .sidebar
        .show_operation(&pending.row.id, Some(operation));
    pending.buttons.set_visible(false);
    pending.spinner.set_visible(true);
    pending.warning.set_visible(false);
    pending.status.set_css_classes(&["dim-label"]);
    pending.status.set_label(&caption);
    let weak = Rc::downgrade(desktop);
    let pending = pending.clone();
    let endpoint = pending.endpoint.clone();
    glib::spawn_future_local(async move {
        let (receipt, result) = gio::spawn_blocking(move || {
            let result = (|| -> anyhow::Result<_> {
                let (state, id) = receipt.run(&jam_client::endpoint::path(&endpoint)?)?;
                let Message::State(scoped) =
                    jam_client::endpoint::scoped(&endpoint, Message::State(state))?
                else {
                    unreachable!()
                };
                Ok((
                    scoped,
                    if endpoint.is_empty() {
                        id
                    } else {
                        format!("{endpoint}|{id}")
                    },
                ))
            })();
            (receipt, result)
        })
        .await
        .expect("workspace worker panicked");
        let Some(desktop) = weak.upgrade() else {
            return;
        };
        match result {
            Ok((layout, id)) => {
                let selected = desktop.creations.remove(&pending.row.id);
                desktop.merge(&pending.endpoint, layout);
                desktop.select(if selected {
                    Selection::Workspace(id)
                } else {
                    Selection::Keep
                });
            }
            Err(e) => {
                pending.receipt.replace(Some(receipt));
                pending.status.set_css_classes(&["heading"]);
                pending
                    .status
                    .set_label(&format!("Could not open {}", pending.row.name));
                pending.detail.set_label(&e.to_string());
                pending.warning.set_visible(true);
                pending.spinner.set_visible(false);
                pending.buttons.set_visible(true);
            }
        }
        desktop.sidebar.show_operation(&pending.row.id, None);
    });
}

pub(super) fn form(
    title: &str,
    dismiss: &str,
    primary: &str,
) -> (adw::Dialog, gtk::Box, gtk::Button) {
    let (dialog, fields, accept, _) =
        form_with_footer(crate::sheet::Sheet::new(title), dismiss, primary);
    (dialog, fields, accept)
}

pub(super) fn form_with_footer(
    sheet: crate::sheet::Sheet,
    dismiss: &str,
    primary: &str,
) -> (adw::Dialog, gtk::Box, gtk::Button, gtk::Box) {
    let dialog = adw::Dialog::builder().content_width(440).build();
    sheet.install(&dialog);
    let fields = sheet.body;
    let actions = sheet.actions;
    let cancel = gtk::Button::with_label(dismiss);
    cancel.connect_clicked(glib::clone!(
        #[weak]
        dialog,
        move |_| {
            dialog.close();
        }
    ));
    let accept = gtk::Button::with_label(primary);
    accept.add_css_class("suggested-action");
    actions.append(&cancel);
    actions.append(&accept);
    dialog.set_default_widget(Some(&accept));
    (dialog, fields, accept, actions)
}

pub(super) fn field(label: &str) -> gtk::Entry {
    let entry = gtk::Entry::builder()
        .placeholder_text(label)
        .activates_default(true)
        .build();
    entry.update_property(&[gtk::accessible::Property::Label(label)]);
    entry
}

pub fn open_directory(desktop: &Rc<Desktop>, endpoint: String) {
    let local = endpoint.is_empty();
    let title = if local {
        "Open Workspace"
    } else {
        "Open Remote Workspace"
    };
    let sheet = crate::sheet::Sheet::new(title);
    if !local {
        let host = desktop
            .sidebar
            .remote_name(&endpoint)
            .unwrap_or_else(|| endpoint.clone());
        let icon = desktop
            .sidebar
            .machine(&endpoint)
            .and_then(|m| m.icon_name());
        let badge = gtk::Box::new(Orientation::Horizontal, 5);
        badge.set_css_classes(&["caption", "dim-label"]);
        badge.append(&gtk::Image::from_icon_name(
            icon.as_deref().unwrap_or("computer-symbolic"),
        ));
        badge.append(
            &gtk::Label::builder()
                .label(&host)
                .tooltip_text(&host)
                .max_width_chars(28)
                .ellipsize(gtk::pango::EllipsizeMode::End)
                .build(),
        );
        sheet.header.append(&badge);
    }
    let (dialog, fields, open, footer) = form_with_footer(sheet, "Cancel", "Open Workspace");
    dialog.set_content_width(540);
    let navigation = gtk::Box::new(Orientation::Horizontal, 6);
    navigation.add_css_class("jam-folder-navigation");
    let parent = gtk::Button::from_icon_name("go-up-symbolic");
    parent.update_property(&[gtk::accessible::Property::Label("Parent folder")]);
    let path = field("Folder path");
    path.set_text("~");
    path.set_hexpand(true);
    path.set_activates_default(false);
    let go = gtk::Button::with_label("Go");
    navigation.append(&parent);
    navigation.append(&path);
    navigation.append(&go);
    fields.append(&navigation);
    let folders = gtk::ListBox::builder()
        .activate_on_single_click(true)
        .build();
    folders.add_css_class("boxed-list");
    folders.add_css_class("jam-folders");
    fields.append(
        &gtk::ScrolledWindow::builder()
            .child(&folders)
            .height_request(288)
            .vexpand(true)
            .build(),
    );
    let status = crate::sheet::status();
    fields.append(&status);
    let hidden = gtk::CheckButton::with_label("Show hidden folders");
    footer.set_halign(gtk::Align::Fill);
    hidden.set_hexpand(true);
    hidden.set_halign(gtk::Align::Start);
    hidden.set_css_classes(&["caption", "dim-label"]);
    footer.prepend(&hidden);
    let resolved = Rc::new(RefCell::new(std::path::PathBuf::new()));
    let generation = Rc::new(std::cell::Cell::new(0_u64));
    let names = Rc::new(RefCell::new(Vec::<String>::new()));
    let render = Rc::new(glib::clone!(
        #[weak]
        folders,
        #[weak]
        hidden,
        #[weak]
        status,
        #[strong]
        names,
        move || {
            while let Some(row) = folders.first_child() {
                folders.remove(&row);
            }
            for name in names
                .borrow()
                .iter()
                .filter(|name| hidden.is_active() || !name.starts_with('.'))
            {
                let row = adw::ActionRow::builder()
                    .title(glib::markup_escape_text(name))
                    .activatable(true)
                    .build();
                row.set_widget_name(name);
                row.add_prefix(&gtk::Image::from_icon_name("jam-folder-symbolic"));
                let arrow = gtk::Image::from_icon_name("go-next-symbolic");
                arrow.add_css_class("dim-label");
                arrow.set_pixel_size(11);
                row.add_suffix(&arrow);
                folders.append(&row);
            }
            status.set_label(if folders.first_child().is_some() {
                ""
            } else if names.borrow().is_empty() {
                "No folders here"
            } else {
                "No visible folders"
            });
        }
    ));
    let browse = Rc::new(glib::clone!(
        #[weak]
        open,
        #[weak]
        path,
        #[weak]
        desktop,
        #[weak]
        dialog,
        #[weak]
        parent,
        #[weak]
        status,
        #[strong]
        names,
        #[strong]
        resolved,
        #[strong]
        render,
        #[strong]
        generation,
        move |requested: String, confirm: bool| {
            path.set_text(&requested);
            path.select_region(-1, -1);
            let token = generation.get().wrapping_add(1);
            generation.set(token);
            open.set_sensitive(false);
            status.set_label("Reading directories…");
            let endpoint = endpoint.clone();
            let worker_endpoint = endpoint.clone();
            glib::spawn_future_local(glib::clone!(
                #[weak]
                path,
                #[weak]
                open,
                #[weak]
                desktop,
                #[weak]
                dialog,
                #[weak]
                parent,
                #[weak]
                status,
                #[strong]
                names,
                #[strong]
                render,
                #[strong]
                resolved,
                #[strong]
                generation,
                async move {
                    let result = gio::spawn_blocking(move || {
                        jam_client::endpoint::call(
                            &worker_endpoint,
                            Request::Directory { path: requested },
                        )
                    })
                    .await;
                    if generation.get() != token {
                        return;
                    }
                    open.set_sensitive(!path.text().is_empty());
                    match result {
                        Ok(Ok(Message::Directory {
                            path: actual,
                            directories,
                        })) => {
                            let directory = std::path::PathBuf::from(&actual);
                            if confirm {
                                let name = directory
                                    .file_name()
                                    .and_then(|s| s.to_str())
                                    .unwrap_or(&actual)
                                    .to_owned();
                                dialog.close();
                                begin_on(
                                    &desktop,
                                    endpoint,
                                    &name,
                                    Request::CreateWorkspace {
                                        path: actual,
                                        name: String::new(),
                                    },
                                );
                            } else {
                                parent.set_sensitive(directory.parent().is_some());
                                resolved.replace(directory);
                                names.replace(directories);
                                path.set_text(&actual);
                                path.select_region(-1, -1);
                                render();
                            }
                        }
                        Ok(Err(e)) => status.set_label(&e.to_string()),
                        _ => status.set_label("Could not read the folder."),
                    }
                }
            ));
        }
    ));
    path.connect_changed(glib::clone!(
        #[weak]
        open,
        #[weak]
        go,
        #[strong]
        generation,
        move |e| {
            generation.set(generation.get().wrapping_add(1));
            open.set_sensitive(!e.text().is_empty());
            go.set_sensitive(!e.text().is_empty());
        }
    ));
    path.connect_activate(glib::clone!(
        #[strong]
        browse,
        move |e| browse(e.text().into(), false)
    ));
    go.connect_clicked(glib::clone!(
        #[weak]
        path,
        #[strong]
        browse,
        move |_| browse(path.text().into(), false)
    ));
    open.connect_clicked(glib::clone!(
        #[weak]
        path,
        #[strong]
        browse,
        move |_| browse(path.text().into(), true)
    ));
    parent.set_sensitive(false);
    parent.connect_clicked(glib::clone!(
        #[strong]
        resolved,
        #[strong]
        browse,
        move |_| {
            if let Some(parent) = resolved.borrow().parent() {
                browse(parent.to_string_lossy().into(), false);
            }
        }
    ));
    folders.connect_row_activated(glib::clone!(
        #[strong]
        resolved,
        #[strong]
        browse,
        move |_, row| {
            browse(
                resolved
                    .borrow()
                    .join(row.widget_name().as_str())
                    .to_string_lossy()
                    .into(),
                false,
            );
        }
    ));
    hidden.connect_toggled(move |_| render());
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    keys.connect_key_pressed(glib::clone!(
        #[weak]
        hidden,
        #[weak]
        path,
        #[weak]
        parent,
        #[weak]
        folders,
        #[upgrade_or]
        glib::Propagation::Proceed,
        move |_, key, _, mods| {
            use gtk::gdk::{Key, ModifierType};
            if mods.contains(ModifierType::CONTROL_MASK | ModifierType::SHIFT_MASK)
                && matches!(key, Key::period | Key::greater)
            {
                hidden.set_active(!hidden.is_active());
            } else if mods.contains(ModifierType::CONTROL_MASK | ModifierType::SHIFT_MASK)
                && matches!(key, Key::g | Key::G)
            {
                path.grab_focus_without_selecting();
                path.select_region(-1, -1);
            } else if key == Key::Up
                && mods.contains(ModifierType::CONTROL_MASK)
                && parent.is_sensitive()
            {
                parent.emit_clicked();
            } else if key == Key::Right
                && folders.focus_child().is_some()
                && let Some(row) = folders.selected_row()
            {
                row.activate();
            } else {
                return glib::Propagation::Proceed;
            }
            glib::Propagation::Stop
        }
    ));
    dialog.add_controller(keys);
    if local {
        let drop = gtk::DropTarget::new(gio::File::static_type(), gtk::gdk::DragAction::COPY);
        drop.connect_drop(glib::clone!(
            #[strong]
            browse,
            move |_, value, _, _| {
                let Some(file) = value.get::<gio::File>().ok().and_then(|file| file.path()) else {
                    return false;
                };
                browse(file.to_string_lossy().into(), false);
                true
            }
        ));
        dialog.add_controller(drop);
    }
    dialog.connect_closed(move |_| generation.set(generation.get().wrapping_add(1)));
    // GTK selects the entire entry on first focus, sometimes after the
    // directory response has already placed the caret.
    let focus = gtk::EventControllerFocus::new();
    let first = std::cell::Cell::new(true);
    focus.connect_enter(glib::clone!(
        #[weak]
        path,
        move |_| {
            if first.replace(false) {
                glib::idle_add_local_once(move || path.select_region(-1, -1));
            }
        }
    ));
    path.add_controller(focus);
    dialog.set_focus(Some(&path));
    dialog.present(Some(&desktop.view));
    go.emit_clicked();
}

pub fn new_worktree(desktop: &Rc<Desktop>, workspace: String) {
    if workspace.is_empty() {
        return;
    }
    let (dialog, fields, submit) = form("New Worktree", "Cancel", "Create");
    submit.add_css_class("jam-selection-action");
    dialog.set_content_width(480);
    use jam_core::worktree::{Branch, BranchMode};
    let modes = gtk::Box::builder()
        .orientation(Orientation::Horizontal)
        .homogeneous(true)
        .overflow(gtk::Overflow::Hidden)
        .css_classes(["jam-worktree-modes"])
        .build();
    let new = gtk::ToggleButton::with_label("New branch");
    let existing = gtk::ToggleButton::with_label("Existing branch");
    new.set_hexpand(true);
    existing.set_hexpand(true);
    existing.set_group(Some(&new));
    new.set_active(true);
    modes.append(&new);
    modes.append(&existing);
    modes.set_visible(false);
    fields.append(&modes);
    let branch = field("Branch name");
    let base = field("Base revision");
    let local = field("Local branch");
    base.set_text("HEAD");
    let picker = |entry: &gtk::Entry, title: &str| {
        let row = gtk::Box::new(Orientation::Horizontal, 0);
        row.add_css_class("jam-branch-field");
        entry.set_hexpand(true);
        row.append(entry);
        let options = gtk::MenuButton::builder()
            .icon_name("pan-down-symbolic")
            .sensitive(false)
            .build();
        options.update_property(&[gtk::accessible::Property::Label(title)]);
        row.append(&options);
        (row, options)
    };
    let (base_row, bases) = picker(&base, "Choose base branch");
    let (local_row, locals) = picker(&local, "Choose existing branch");
    let new_fields = gtk::Box::new(Orientation::Vertical, fields.spacing());
    new_fields.append(&branch);
    let start = gtk::Box::new(Orientation::Horizontal, 8);
    start.append(&gtk::Label::new(Some("Start from")));
    start.append(&base_row);
    new_fields.append(&start);
    local_row.set_valign(gtk::Align::Start);
    let mode_fields = gtk::Stack::builder()
        .vhomogeneous(false)
        .interpolate_size(true)
        .transition_type(gtk::StackTransitionType::Crossfade)
        .transition_duration(200)
        .build();
    mode_fields.add_named(&new_fields, Some("new"));
    mode_fields.add_named(&local_row, Some("existing"));
    fields.append(&mode_fields);
    let destination = field("Checkout path (optional)");
    fields.append(&destination);
    let status = crate::sheet::status();
    fields.append(&status);
    submit.set_sensitive(false);
    let branches = Rc::new(RefCell::new(Vec::<Branch>::new()));
    let endpoint = jam_client::endpoint::of(&workspace).to_owned();
    let message = Rc::new(RefCell::new(String::new()));
    let validate = Rc::new(glib::clone!(
        #[weak]
        submit,
        #[weak]
        branch,
        #[weak]
        local,
        #[weak]
        existing,
        #[weak]
        status,
        #[strong]
        branches,
        #[strong]
        message,
        move || {
            let entries = branches.borrow();
            let name = if existing.is_active() {
                local.text()
            } else {
                branch.text()
            };
            let matching = entries.iter().find(|b| !b.remote && b.name == name.trim());
            let reason = if existing.is_active() {
                if let Some(path) = matching.and_then(|b| b.checkout.as_deref()) {
                    format!("Checked out at {path}")
                } else if entries
                    .iter()
                    .filter(|b| !b.remote)
                    .all(|b| b.checkout.is_some())
                {
                    "Every local branch already has a worktree.".into()
                } else {
                    String::new()
                }
            } else if matching.is_some() {
                "This branch already exists.".into()
            } else {
                String::new()
            };
            submit.set_sensitive(
                !name.trim().is_empty()
                    && reason.is_empty()
                    && (!existing.is_active() || matching.is_some()),
            );
            if reason.is_empty() {
                status.set_label(&message.borrow());
            } else {
                status.set_label(&reason);
            }
        }
    ));
    for e in [&branch, &local] {
        e.connect_changed(glib::clone!(
            #[strong]
            validate,
            move |_| validate()
        ));
    }
    existing.connect_toggled(glib::clone!(
        #[weak]
        mode_fields,
        #[strong]
        validate,
        move |button| {
            let mode = if button.is_active() {
                "existing"
            } else {
                "new"
            };
            mode_fields.set_visible_child_name(mode);
            validate();
        }
    ));
    dialog.set_focus(Some(&branch));
    submit.connect_clicked(glib::clone!(
        #[weak]
        dialog,
        #[weak]
        desktop,
        #[weak]
        modes,
        #[weak]
        existing,
        #[weak]
        local,
        #[strong]
        workspace,
        #[strong]
        endpoint,
        #[weak]
        base,
        move |_| {
            let existing = existing.is_active();
            let name = if existing {
                local.text()
            } else {
                branch.text()
            }
            .trim()
            .to_owned();
            let path = destination.text();
            dialog.close();
            begin_on(
                &desktop,
                endpoint.clone(),
                &name,
                Request::WorktreeCreate {
                    branch_mode: modes.is_visible().then_some(if existing {
                        BranchMode::Existing
                    } else {
                        BranchMode::New
                    }),
                    workspace: workspace.clone(),
                    branch: name.clone(),
                    base: if existing {
                        String::new()
                    } else {
                        base.text().trim().into()
                    },
                    name: String::new(),
                    path: (!path.trim().is_empty()).then(|| path.trim().into()),
                },
            );
        }
    ));
    dialog.present(Some(&desktop.view));
    glib::spawn_future_local(async move {
        let result = gio::spawn_blocking(move || {
            let supported = matches!(jam_client::endpoint::call(&endpoint, Request::Capabilities)?, Message::Capabilities(c) if c.iter().any(|f| f=="worktree_branch_modes"));
            if !supported { return anyhow::Ok(None); }
            match jam_client::endpoint::call(&endpoint, Request::WorktreeBranches{workspace})? {
                Message::WorktreeBranches(branches) => Ok(Some(branches)),
                _ => anyhow::bail!("Could not load branches."),
            }
        }).await;
        let entries = match result {
            Ok(Ok(Some(entries))) => entries,
            Ok(Ok(None)) => return,
            failure => {
                *message.borrow_mut() = match failure {
                    Ok(Err(e)) => e.to_string(),
                    _ => "Could not load branches.".into(),
                };
                validate();
                return;
            }
        };
        modes.set_visible(true);
        let fill =
            |menu: &gtk::MenuButton, entry: &gtk::Entry, options: Vec<(String, String, bool)>| {
                let pop = gtk::Popover::builder()
                    .accessible_role(gtk::AccessibleRole::Menu)
                    .build();
                let list = gtk::Box::new(Orientation::Vertical, 0);
                menu.set_sensitive(!options.is_empty());
                for (name, value, available) in options {
                    let button = crate::menu::option_button(&name);
                    button.set_sensitive(available);
                    button.connect_clicked(glib::clone!(
                        #[weak]
                        pop,
                        #[weak]
                        entry,
                        move |_| {
                            entry.set_text(&value);
                            pop.popdown();
                        }
                    ));
                    list.append(&button);
                }
                pop.set_child(Some(
                    &gtk::ScrolledWindow::builder()
                        .propagate_natural_height(true)
                        .propagate_natural_width(true)
                        .max_content_height(260)
                        .child(&list)
                        .build(),
                ));
                menu.set_popover(Some(&pop));
            };
        fill(
            &bases,
            &base,
            std::iter::once(("HEAD".into(), "HEAD".into(), true))
                .chain(
                    entries
                        .iter()
                        .map(|b| (b.name.clone(), b.reference.clone(), true)),
                )
                .collect(),
        );
        fill(
            &locals,
            &local,
            entries
                .iter()
                .filter(|b| !b.remote)
                .map(|b| (b.name.clone(), b.name.clone(), b.checkout.is_none()))
                .collect(),
        );
        branches.replace(entries);
        validate();
    });
}

pub fn move_worktree(desktop: &Rc<Desktop>, source: &jam_core::Workspace, children: Vec<String>) {
    move_dialog(desktop, source, children, None);
}

pub fn move_batch(desktop: &Rc<Desktop>, batch: crate::sidebar::Batch) {
    let Some((source, rest)) = batch.targets.split_first() else {
        return;
    };
    move_dialog(
        desktop,
        source,
        rest.iter().map(|w| w.id.clone()).collect(),
        Some(batch.clone()),
    );
}

fn move_dialog(
    desktop: &Rc<Desktop>,
    source: &jam_core::Workspace,
    children: Vec<String>,
    batch: Option<crate::sidebar::Batch>,
) {
    let (dialog, fields, submit) = form("Move to Workspace", "Cancel", "Move");
    dialog.set_content_width(420);
    let state = desktop.layout.borrow();
    let list = move_choices(
        &fields,
        &submit,
        source,
        &children,
        &state.workspaces,
        &desktop.sidebar,
        |w| match &batch {
            Some(batch) => batch.destination(desktop, w),
            None => !desktop.removing.borrow().contains_key(&w.id),
        },
    );
    let workspace = source.id.clone();
    let from = source.parent.clone();
    submit.connect_clicked(glib::clone!(
        #[weak]
        desktop,
        #[weak]
        dialog,
        move |_| {
            let Some(row) = list.selected_row() else {
                return;
            };
            if let Some(batch) = &batch {
                batch.regroup(&desktop, Some(row.widget_name().into()));
                dialog.close();
                return;
            }
            desktop.request(Request::RegroupWorktree {
                workspace: workspace.clone(),
                from: from.clone(),
                parent: Some(row.widget_name().into()),
                children: children.clone(),
            });
            dialog.close();
        }
    ));
    dialog.present(Some(&desktop.view));
}

pub(super) fn move_choices(
    fields: &gtk::Box,
    submit: &gtk::Button,
    source: &jam_core::Workspace,
    children: &[String],
    workspaces: &[jam_core::Workspace],
    sidebar: &crate::sidebar::Sidebar,
    available: impl Fn(&jam_core::Workspace) -> bool,
) -> gtk::ListBox {
    for workspace in
        std::iter::once(source).chain(workspaces.iter().filter(|w| children.contains(&w.id)))
    {
        fields.append(
            &gtk::Label::builder()
                .label(&workspace.name)
                .xalign(0.)
                .build(),
        );
    }
    let list = gtk::ListBox::new();
    list.add_css_class("jam-destinations");
    for w in workspaces.iter().filter(|w| {
        w.parent.is_none()
            && w.id != source.id
            && source.parent.as_ref() != Some(&w.id)
            && jam_client::endpoint::of(&w.id) == jam_client::endpoint::of(&source.id)
            && available(w)
    }) {
        let home = sidebar.home(jam_client::endpoint::of(&w.id));
        let row = adw::ActionRow::builder()
            .use_markup(false)
            .title(&w.name)
            .subtitle(crate::removal::display_path(&w.path, home.as_deref()))
            .build();
        row.add_prefix(&gtk::Image::from_icon_name("folder-symbolic"));
        let check = gtk::Image::from_icon_name("object-select-symbolic");
        check.add_css_class("jam-destination-check");
        row.add_suffix(&check);
        row.set_widget_name(&w.id);
        list.append(&row);
    }
    if list.first_child().is_some() {
        if list.row_at_index(1).is_some() {
            list.add_css_class("boxed-list");
        }
        fields.append(
            &gtk::ScrolledWindow::builder()
                .propagate_natural_height(true)
                .max_content_height(260)
                .child(&list)
                .build(),
        );
    } else {
        fields.append(&gtk::Label::new(Some(
            "No other workspaces on this machine.",
        )));
    }
    list.unselect_all();
    submit.set_sensitive(false);
    list.connect_row_selected(glib::clone!(
        #[weak]
        submit,
        move |_, row| submit.set_sensitive(row.is_some())
    ));
    list
}

pub fn open_worktree(desktop: &Rc<Desktop>, workspace: String) {
    if workspace.is_empty() {
        return;
    }
    let sheet = crate::sheet::Sheet::new("Open Worktree");
    sheet.divider();
    let count = gtk::Label::builder()
        .css_classes(["caption", "dim-label"])
        .build();
    sheet.header.append(&count);
    let repo_label = gtk::Label::builder()
        .xalign(0.)
        .ellipsize(gtk::pango::EllipsizeMode::Middle)
        .css_classes(["caption", "dim-label"])
        .build();
    sheet.titles.append(&repo_label);
    let (dialog, fields, open, _) = form_with_footer(sheet, "Cancel", "Open");
    dialog.set_content_width(600);
    let filter = field("Filter by branch or path");
    let list = gtk::ListBox::new();
    list.add_css_class("jam-checkouts");
    let scroll = gtk::ScrolledWindow::builder()
        .height_request(260)
        .vexpand(true)
        .child(&list)
        .build();
    fields.append(&filter);
    fields.append(&scroll);
    let status = gtk::Label::new(Some("Loading worktrees…"));
    status.set_wrap(true);
    list.set_placeholder(Some(&status));
    open.set_sensitive(false);
    let choices = Rc::new(RefCell::new(Vec::<jam_core::worktree::Checkout>::new()));
    let machine = jam_client::endpoint::of(&workspace).to_owned();
    let home = desktop.sidebar.home(&machine);
    let rebuild = glib::clone!(
        #[weak]
        desktop,
        #[weak]
        list,
        #[strong]
        choices,
        #[strong]
        home,
        move |query: &str| {
            let query = query.to_lowercase();
            while let Some(row) = list.row_at_index(0) {
                list.remove(&row);
            }
            let state = desktop.layout.borrow();
            let opened: std::collections::HashSet<_> = state
                .workspaces
                .iter()
                .filter(|w| jam_client::endpoint::of(&w.id) == machine)
                .map(|w| std::path::Path::new(&w.path))
                .collect();
            let mut first = None;
            for c in choices.borrow().iter().filter(|c| {
                c.branch.to_lowercase().contains(&query) || c.path.to_lowercase().contains(&query)
            }) {
                let row = adw::ActionRow::builder()
                    .use_markup(false)
                    .title(if c.main {
                        format!("{}   Main", c.branch)
                    } else {
                        c.branch.clone()
                    })
                    .subtitle(crate::removal::display_path(&c.path, home.as_deref()))
                    .build();
                row.add_prefix(&gtk::Image::from_icon_name(if c.main {
                    "folder-symbolic"
                } else {
                    "jam-branch-symbolic"
                }));
                row.set_tooltip_text(Some(&c.path));
                row.set_widget_name(&c.path);
                let is_open = opened.contains(std::path::Path::new(&c.path));
                if is_open {
                    row.add_suffix(
                        &gtk::Label::builder()
                            .label("Open")
                            .css_classes(["caption"])
                            .build(),
                    );
                }
                row.set_sensitive(!is_open);
                row.set_selectable(!is_open);
                if !is_open && first.is_none() {
                    first = Some(row.clone());
                }
                list.append(&row);
            }
            list.select_row(
                first
                    .as_ref()
                    .map(|row| row.upcast_ref::<gtk::ListBoxRow>()),
            );
        }
    );
    let rebuild = Rc::new(rebuild);
    filter.connect_changed(glib::clone!(
        #[strong]
        rebuild,
        move |entry| rebuild(&entry.text())
    ));
    list.connect_row_selected(glib::clone!(
        #[weak]
        open,
        move |_, row| open.set_sensitive(row.is_some())
    ));
    let source = workspace.clone();
    open.connect_clicked(glib::clone!(
        #[weak]
        dialog,
        #[weak]
        desktop,
        #[weak]
        list,
        #[strong]
        choices,
        move |_| {
            if let Some(row) = list.selected_row()
                && let Some(checkout) = choices
                    .borrow()
                    .iter()
                    .find(|c| c.path == row.widget_name().as_str())
            {
                dialog.close();
                begin_on(
                    &desktop,
                    jam_client::endpoint::of(&source).to_owned(),
                    &checkout.branch,
                    Request::WorktreeOpen {
                        workspace: Some(source.clone()),
                        path: checkout.path.clone(),
                    },
                );
            }
        }
    ));
    list.connect_row_activated(glib::clone!(
        #[weak]
        open,
        move |_, _| open.emit_clicked()
    ));
    dialog.set_focus(Some(&filter));
    dialog.present(Some(&desktop.view));
    glib::spawn_future_local(async move {
        let result = gio::spawn_blocking(move || {
            let endpoint = jam_client::endpoint::of(&workspace).to_owned();
            jam_client::endpoint::call(&endpoint, Request::Worktrees { workspace })
        })
        .await;
        match result {
            Ok(Ok(Message::Worktrees(repo))) => {
                repo_label.set_label(&crate::removal::display_path(
                    &repo.main_path,
                    home.as_deref(),
                ));
                repo_label.set_tooltip_text(Some(&repo.main_path));
                count.set_label(&format!("{} checkouts", repo.checkouts.len()));
                choices.replace(repo.checkouts);
                status.set_label("No matching worktrees");
                rebuild(&filter.text());
            }
            Ok(Err(e)) => status.set_label(&e.to_string()),
            _ => status.set_label("Could not read worktrees"),
        }
    });
}
