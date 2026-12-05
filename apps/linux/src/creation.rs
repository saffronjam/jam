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
    operation_label: &'static str,
    row: PendingRow,
    receipt: RefCell<Option<Creation>>,
    page: gtk::Box,
    status: adw::StatusPage,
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
    pub fn present(&self, desktop: &Desktop) {
        if let Some(pending) = self
            .pending
            .borrow()
            .iter()
            .find(|p| p.row.id == *self.selected.borrow())
            && desktop.view.content().as_ref() != Some(pending.page.upcast_ref())
        {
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
    let endpoint = jam_client::endpoint::of(&desktop.workspace.borrow()).to_owned();
    begin_on(desktop, endpoint, name, request);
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
    let status = adw::StatusPage::builder()
        .title("Opening workspace")
        .description(name)
        .build();
    let spinner = gtk::Spinner::builder()
        .spinning(true)
        .width_request(40)
        .height_request(40)
        .build();
    status.set_paintable(None::<&gtk::gdk::Paintable>);
    page.append(&spinner);
    page.append(&status);
    let buttons = gtk::Box::new(Orientation::Horizontal, 8);
    buttons.set_halign(gtk::Align::Center);
    buttons.set_visible(false);
    let dismiss = gtk::Button::with_label("Dismiss");
    let retry = gtk::Button::with_label("Retry");
    retry.set_sensitive(desktop.sidebar.connected(&endpoint));
    retry.add_css_class("suggested-action");
    buttons.append(&dismiss);
    buttons.append(&retry);
    page.append(&buttons);
    let operation_label = match &request {
        Request::NewWorkspace { .. } | Request::WorktreeCreate { .. } => "Creating workspace",
        _ => "Opening workspace",
    };
    let receipt = Creation::new(request);
    let id = if endpoint.is_empty() {
        receipt.proposed_id().to_owned()
    } else {
        format!("{endpoint}|{}", receipt.proposed_id())
    };
    let pending = Rc::new(Pending {
        endpoint,
        operation_label,
        row: PendingRow {
            id,
            name: name.into(),
            parent,
        },
        receipt: RefCell::new(Some(receipt)),
        page,
        status,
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
    dismiss.connect_clicked(glib::clone!(
        #[weak]
        desktop,
        #[weak]
        pending,
        move |_| {
            desktop.creations.remove(&pending.row.id);
            desktop.select(Selection::Keep);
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
    desktop
        .sidebar
        .show_operation(&pending.row.id, Some(pending.operation_label));
    pending.buttons.set_visible(false);
    pending.spinner.set_visible(true);
    pending.status.set_title("Opening workspace");
    pending.status.set_description(Some(&pending.row.name));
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
                pending.status.set_title("Could not open workspace");
                pending.status.set_description(Some(&e.to_string()));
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
    let dialog = adw::Dialog::builder()
        .title(title)
        .content_width(440)
        .build();
    let view = adw::ToolbarView::new();
    view.add_top_bar(&adw::HeaderBar::new());
    let content = gtk::Box::new(Orientation::Vertical, 10);
    content.set_margin_top(12);
    content.set_margin_bottom(20);
    content.set_margin_start(20);
    content.set_margin_end(20);
    let fields = gtk::Box::new(Orientation::Vertical, 8);
    content.append(&fields);
    let actions = gtk::Box::new(Orientation::Horizontal, 8);
    actions.set_halign(gtk::Align::End);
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
    content.append(&actions);
    view.set_content(Some(&content));
    dialog.set_child(Some(&view));
    dialog.set_default_widget(Some(&accept));
    (dialog, fields, accept)
}

pub(super) fn field(label: &str) -> gtk::Entry {
    let entry = gtk::Entry::builder()
        .placeholder_text(label)
        .activates_default(true)
        .build();
    entry.update_property(&[gtk::accessible::Property::Label(label)]);
    entry
}

pub fn open_remote_directory(desktop: &Rc<Desktop>, endpoint: String) {
    let (dialog, fields, open) = form("Open Remote Workspace", "Cancel", "Open");
    let navigation = gtk::Box::new(Orientation::Horizontal, 6);
    let path = field("Path");
    path.set_text("~");
    path.set_hexpand(true);
    path.set_activates_default(false);
    let go = gtk::Button::with_label("Go");
    navigation.append(&path);
    navigation.append(&go);
    fields.append(&navigation);
    let status = gtk::Label::builder().wrap(true).xalign(0.).build();
    fields.append(&status);
    let folders = gtk::Box::new(Orientation::Vertical, 2);
    fields.append(
        &gtk::ScrolledWindow::builder()
            .child(&folders)
            .height_request(240)
            .build(),
    );
    let generation = Rc::new(std::cell::Cell::new(0_u64));
    open.set_sensitive(false);
    path.connect_changed(glib::clone!(
        #[weak]
        open,
        #[strong]
        generation,
        move |_| {
            generation.set(generation.get().wrapping_add(1));
            open.set_sensitive(false);
        }
    ));
    path.connect_activate(glib::clone!(
        #[weak]
        go,
        move |_| go.emit_clicked()
    ));
    go.connect_clicked(glib::clone!(
        #[weak]
        open,
        #[weak]
        path,
        #[strong]
        generation,
        #[strong]
        endpoint,
        #[weak]
        folders,
        #[weak]
        status,
        move |go| {
            let requested = path.text().to_string();
            let token = generation.get().wrapping_add(1);
            generation.set(token);
            open.set_sensitive(false);
            while let Some(row) = folders.first_child() {
                folders.remove(&row);
            }
            status.set_label("Reading directories…");
            glib::spawn_future_local(glib::clone!(
                #[weak]
                go,
                #[weak]
                open,
                #[weak]
                path,
                #[strong]
                generation,
                #[strong]
                endpoint,
                #[weak]
                folders,
                #[weak]
                status,
                async move {
                    let result = gio::spawn_blocking(move || {
                        jam_client::endpoint::call(
                            &endpoint,
                            Request::Directory { path: requested },
                        )
                    })
                    .await;
                    if generation.get() != token {
                        return;
                    }
                    let (current, directories) = match result {
                        Ok(Ok(Message::Directory { path, directories })) => (path, directories),
                        Ok(Err(e)) => {
                            status.set_label(&e.to_string());
                            return;
                        }
                        _ => {
                            status.set_label("Could not read directories on this machine.");
                            return;
                        }
                    };
                    path.set_text(&current);
                    open.set_sensitive(true);
                    status.set_label("");
                    let parent = std::path::Path::new(&current).parent();
                    let children = directories.into_iter().map(|name| {
                        let target = std::path::Path::new(&current).join(&name);
                        (name, target)
                    });
                    for (name, location) in parent
                        .map(|p| ("..".to_owned(), p.to_owned()))
                        .into_iter()
                        .chain(children)
                    {
                        let row = gtk::Button::builder().label(name).has_frame(false).build();
                        row.connect_clicked(glib::clone!(
                            #[weak]
                            path,
                            #[weak]
                            go,
                            move |_| {
                                path.set_text(&location.to_string_lossy());
                                go.emit_clicked();
                            }
                        ));
                        folders.append(&row);
                    }
                }
            ));
        }
    ));
    open.connect_clicked(glib::clone!(
        #[weak]
        desktop,
        #[weak]
        dialog,
        #[weak]
        path,
        move |_| {
            let path = path.text().to_string();
            let name = std::path::Path::new(&path)
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or(&path)
                .to_owned();
            dialog.close();
            begin_on(
                &desktop,
                endpoint.clone(),
                &name,
                Request::CreateWorkspace {
                    path,
                    name: String::new(),
                },
            );
        }
    ));
    dialog.connect_closed(move |_| generation.set(generation.get().wrapping_add(1)));
    dialog.set_focus(Some(&path));
    dialog.present(Some(&desktop.view));
    go.emit_clicked();
}

pub fn new_worktree(desktop: &Rc<Desktop>) {
    let workspace = desktop.workspace.borrow().clone();
    if workspace.is_empty() {
        return;
    }
    let (dialog, fields, submit) = form("New Worktree", "Cancel", "Create");
    let branch = field("Branch name");
    let base = field("Base revision");
    base.set_text("HEAD");
    fields.append(&branch);
    fields.append(&base);
    let destination = field("Checkout path (optional)");
    fields.append(&destination);
    submit.set_sensitive(false);
    branch.connect_changed(glib::clone!(
        #[weak]
        submit,
        move |entry| submit.set_sensitive(!entry.text().trim().is_empty())
    ));
    dialog.set_focus(Some(&branch));
    submit.connect_clicked(glib::clone!(
        #[weak]
        dialog,
        #[weak]
        desktop,
        move |_| {
            let name = branch.text().trim().to_owned();
            let path = destination.text();
            dialog.close();
            begin(
                &desktop,
                &name,
                Request::WorktreeCreate {
                    workspace: workspace.clone(),
                    branch: name.clone(),
                    base: base.text().trim().into(),
                    name: String::new(),
                    path: (!path.trim().is_empty()).then(|| path.trim().to_owned()),
                },
            );
        }
    ));
    dialog.present(Some(&desktop.view));
}

pub fn open_worktree(desktop: &Rc<Desktop>) {
    let workspace = desktop.workspace.borrow().clone();
    if workspace.is_empty() {
        return;
    }
    let (dialog, fields, open) = form("Open Worktree", "Cancel", "Open");
    let filter = field("Filter by branch or path");
    let list = gtk::ListBox::new();
    list.add_css_class("boxed-list");
    let scroll = gtk::ScrolledWindow::builder()
        .height_request(220)
        .child(&list)
        .build();
    fields.append(&filter);
    fields.append(&scroll);
    let status = gtk::Label::new(Some("Loading worktrees…"));
    status.set_wrap(true);
    fields.append(&status);
    open.set_sensitive(false);
    let choices = Rc::new(RefCell::new(Vec::<jam_core::worktree::Checkout>::new()));
    let rebuild = glib::clone!(
        #[weak]
        list,
        #[weak]
        status,
        #[strong]
        choices,
        move |query: &str| {
            let query = query.to_lowercase();
            while let Some(row) = list.first_child() {
                list.remove(&row);
            }
            for c in choices.borrow().iter().filter(|c| {
                c.branch.to_lowercase().contains(&query) || c.path.to_lowercase().contains(&query)
            }) {
                let row = adw::ActionRow::builder()
                    .title(&c.branch)
                    .subtitle(&c.path)
                    .build();
                row.set_widget_name(&c.path);
                list.append(&row);
            }
            let first = list.row_at_index(0);
            list.select_row(first.as_ref());
            status.set_label("No matching worktrees");
            status.set_visible(first.is_none());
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
        move |_| {
            if let Some(row) = list.selected_row().and_downcast::<adw::ActionRow>() {
                dialog.close();
                begin(
                    &desktop,
                    &row.title(),
                    Request::WorktreeOpen {
                        workspace: Some(source.clone()),
                        path: row.widget_name().into(),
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
                choices.replace(repo.checkouts);
                rebuild(&filter.text());
            }
            Ok(Err(e)) => status.set_label(&e.to_string()),
            _ => status.set_label("Could not read worktrees"),
        }
    });
}
