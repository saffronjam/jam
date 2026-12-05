mod title;
pub(crate) mod transition;
mod tree;
use crate::{session::Selection, window::Desktop};
use adw::prelude::*;
use gtk::{Orientation, glib};
use jam_core::{Message, Request, State, Workspace, worktree::GitSummary};
use std::{cell::RefCell, collections::HashMap, rc::Rc, time::Duration};
use title::WorkspaceTitle;

pub(crate) fn section_label(title: &str) -> gtk::Label {
    gtk::Label::builder()
        .label(title)
        .xalign(0.)
        .css_classes(["caption", "dim-label"])
        .build()
}

#[derive(PartialEq)]
struct Row {
    id: String,
    name: String,
    branch: Option<String>,
    coordinator: bool,
    branches: Vec<bool>,
    has_children: bool,
}

pub(super) fn display_name(w: &Workspace) -> &str {
    let cwd = w
        .context
        .as_ref()
        .map(|c| c.path.as_str())
        .or(w.last_cwd.as_deref())
        .unwrap_or(&w.path);
    if jam_client::endpoint::of(&w.id).is_empty()
        && w.auto_name.unwrap_or_else(|| {
            std::path::Path::new(cwd)
                .file_name()
                .is_some_and(|n| n == w.name.as_str())
        })
        && std::path::Path::new(cwd) == glib::home_dir()
    {
        "~"
    } else {
        &w.name
    }
}

fn summary_path(w: &Workspace) -> Option<&str> {
    if w.parent.is_none()
        && let Some(ctx) = &w.context
    {
        return ctx.repository.as_ref().map(|_| ctx.path.as_str());
    }
    w.repository.as_ref().map(|_| w.path.as_str())
}

pub struct Sidebar {
    desktop: std::cell::OnceCell<std::rc::Weak<Desktop>>,
    local: Rc<crate::machines::Machine>,
    remotes: RefCell<std::collections::BTreeMap<String, Rc<crate::machines::Machine>>>,
    pub view: adw::ToolbarView,
    pub footer: gtk::Box,
    machines: gtk::Box,
    list: gtk::ListBox,
    rows: RefCell<Vec<Row>>,
    summaries: RefCell<HashMap<String, (String, GitSummary)>>,
    indicators: RefCell<HashMap<String, gtk::Stack>>,
    workspace_icons: RefCell<HashMap<String, gtk::Stack>>,
    titles: RefCell<HashMap<String, WorkspaceTitle>>,
}

impl Sidebar {
    pub fn new() -> Self {
        let view = adw::ToolbarView::new();
        let header = adw::HeaderBar::new();
        header.set_show_end_title_buttons(false);
        // Suppress the header bar's centered window title.
        header.set_title_widget(Some(&gtk::Box::new(Orientation::Horizontal, 0)));
        let workspaces = section_label("WORKSPACES");
        workspaces.set_margin_start(6);
        header.pack_start(&workspaces);
        let add = gtk::Button::builder()
            .icon_name("list-add-symbolic")
            .tooltip_text("New Workspace")
            .action_name("win.new_workspace")
            .build();
        add.update_property(&[gtk::accessible::Property::Label("New Workspace")]);
        header.pack_end(&add);
        view.add_top_bar(&header);
        let body = gtk::Box::new(Orientation::Vertical, 4);
        let local = crate::machines::Machine::new("", "Local");
        let footer = gtk::Box::new(Orientation::Vertical, 4);
        let heading = gtk::Box::new(Orientation::Horizontal, 4);
        let label = section_label("MACHINES");
        label.set_hexpand(true);
        heading.append(&label);
        let add = gtk::Button::builder()
            .icon_name("list-add-symbolic")
            .has_frame(false)
            .tooltip_text("Add Remote")
            .action_name("win.add_remote")
            .build();
        heading.append(&add);
        heading.set_margin_start(12);
        heading.set_margin_end(6);
        footer.append(&heading);
        let machines = gtk::Box::new(Orientation::Vertical, 2);
        machines.set_margin_start(8);
        machines.set_margin_end(8);
        machines.set_margin_bottom(5);
        transition::show(&local.view, true);
        machines.append(&local.view);
        let machine_scroll = gtk::ScrolledWindow::builder()
            .child(&machines)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .propagate_natural_height(true)
            .max_content_height(146)
            .build();
        footer.append(&machine_scroll);
        view.add_bottom_bar(&footer);
        let list = gtk::ListBox::new();
        list.set_selection_mode(gtk::SelectionMode::Single);
        list.add_css_class("navigation-sidebar");
        body.append(&list);
        let scroll = gtk::ScrolledWindow::builder()
            .vexpand(true)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .child(&body)
            .build();
        view.set_content(Some(&scroll));
        Self {
            desktop: Default::default(),
            local,
            footer,
            machines,
            remotes: Default::default(),
            view,
            list,
            rows: Default::default(),
            summaries: Default::default(),
            indicators: Default::default(),
            workspace_icons: Default::default(),
            titles: Default::default(),
        }
    }
    pub fn connect(&self, desktop: &Rc<Desktop>) {
        let _ = self.desktop.set(Rc::downgrade(desktop));
        crate::workspace_drag::install(&self.list, desktop);
        self.local.connect(desktop);
        self.load_machines(desktop);
        let weak = Rc::downgrade(desktop);
        glib::spawn_future_local(async move {
            loop {
                glib::timeout_future(Duration::from_secs(3)).await;
                let Some(desktop) = weak.upgrade() else { break };
                if !desktop.sidebar.view.is_mapped() {
                    continue;
                }
                let mut groups = HashMap::<(String, String), Vec<String>>::new();
                for w in &desktop.layout.borrow().workspaces {
                    if let Some(path) = summary_path(w) {
                        let host = jam_client::endpoint::of(&w.id);
                        groups
                            .entry((host.to_owned(), path.to_owned()))
                            .or_default()
                            .push(w.id.clone());
                    }
                }
                let Ok(result) = gtk::gio::spawn_blocking(move || {
                    let mut results = Vec::new();
                    for ((host, path), ids) in groups {
                        if let Ok(Message::GitSummary(info)) = jam_client::endpoint::call(
                            &host,
                            Request::GitSummary {
                                workspace: ids[0].clone(),
                            },
                        ) {
                            results.push((path, ids, info));
                        }
                    }
                    results
                })
                .await
                else {
                    continue;
                };
                let layout = desktop.layout.borrow();
                let mut summaries = desktop.sidebar.summaries.borrow_mut();
                summaries.retain(|id, _| layout.workspaces.iter().any(|w| &w.id == id));
                for (path, ids, info) in result {
                    for id in ids {
                        if !layout
                            .workspaces
                            .iter()
                            .any(|w| w.id == id && summary_path(w) == Some(path.as_str()))
                            || summaries.get(&id).is_some_and(|(observed, previous)| {
                                observed == &path && previous == &info
                            })
                        {
                            continue;
                        }
                        if let Some(title) = desktop.sidebar.titles.borrow().get(&id) {
                            title.set_summary(Some(&info));
                        }
                        summaries.insert(id, (path.clone(), info.clone()));
                    }
                }
            }
        });
        let context = gtk::GestureClick::new();
        context.set_button(3);
        context.set_propagation_phase(gtk::PropagationPhase::Capture);
        let list = self.list.clone();
        context.connect_pressed(glib::clone!(
            #[weak]
            desktop,
            #[weak]
            list,
            move |gesture, _, x, y| {
                if list
                    .pick(x, y, gtk::PickFlags::DEFAULT)
                    .as_ref()
                    .and_then(crate::rename::editor_at)
                    .is_some()
                {
                    return;
                }
                let Some(row) = list.row_at_y(y as i32) else {
                    return;
                };
                let id = row.widget_name().to_string();
                let state = desktop.layout.borrow();
                let Some(workspace) = state.workspaces.iter().find(|w| w.id == id) else {
                    return;
                };
                if desktop.removing.borrow().contains(&id) {
                    return;
                }
                let mut items = Vec::new();
                let mut providers = Vec::new();
                let rename = gtk::gio::SimpleAction::new("rename", None);
                rename.connect_activate(glib::clone!(
                    #[weak]
                    desktop,
                    #[strong]
                    id,
                    move |_, _| {
                        desktop.sidebar.rename(&desktop, &id);
                    }
                ));
                items.push(("Rename", rename));
                if workspace.repository.is_some()
                    || workspace
                        .context
                        .as_ref()
                        .and_then(|c| c.repository.as_ref())
                        .is_some()
                {
                    for (label, name) in [
                        ("New Worktree…", "new_worktree"),
                        ("Open Worktree…", "open_worktree"),
                    ] {
                        let action = gtk::gio::SimpleAction::new(name, None);
                        action.connect_activate(glib::clone!(
                            #[weak]
                            desktop,
                            #[strong]
                            id,
                            move |_, _| {
                                desktop.select(Selection::Workspace(id.clone()));
                                desktop.command(name);
                            }
                        ));
                        items.push((label, action));
                    }
                }
                if workspace.coordinator.is_none()
                    && workspace.parent.is_none()
                    && ["claude", "codex"]
                        .iter()
                        .any(|p| desktop.provider_enabled(p))
                {
                    let add = gtk::gio::SimpleAction::new("add_coordinator", None);
                    add.set_enabled(!desktop.pending_coordinators.borrow().contains(&id));
                    for (provider, label) in [("claude", "Claude"), ("codex", "Codex")] {
                        if !desktop.provider_enabled(provider) {
                            continue;
                        }
                        let choice = gtk::gio::SimpleAction::new(provider, None);
                        choice.set_enabled(add.is_enabled());
                        choice.connect_activate(glib::clone!(
                            #[weak]
                            desktop,
                            #[strong]
                            id,
                            move |_, _| {
                                crate::coordinator::start(&desktop, &id, provider);
                            }
                        ));
                        providers.push((label, choice));
                    }
                    items.push(("Add Coordinator", add));
                }
                let close = gtk::gio::SimpleAction::new("close", None);
                close.connect_activate(glib::clone!(
                    #[weak]
                    desktop,
                    #[strong]
                    id,
                    move |_, _| crate::removal::close(&desktop, &id)
                ));
                let mut removal = vec![("Close Workspace", close)];
                if workspace.parent.is_some() && desktop.deletion_enabled() {
                    let delete = gtk::gio::SimpleAction::new("delete", None);
                    delete.connect_activate(glib::clone!(
                        #[weak]
                        desktop,
                        move |_, _| crate::removal::delete(&desktop, &id, false)
                    ));
                    removal.push(("Delete Checkout…", delete));
                }
                crate::menu::popup_with_providers(&list, x, y, &[&items, &removal], &providers);
                gesture.set_state(gtk::EventSequenceState::Claimed);
            }
        ));
        self.list.add_controller(context);
        self.list.connect_row_activated(glib::clone!(
            #[weak]
            desktop,
            move |_, row| {
                let id = row.widget_name().to_string();
                let coordinator = desktop
                    .sidebar
                    .rows
                    .borrow()
                    .iter()
                    .any(|r| r.id == id && r.coordinator);
                desktop.select(if coordinator {
                    Selection::Pane(id)
                } else {
                    Selection::Workspace(id)
                });
            }
        ));
    }
    fn rename(&self, desktop: &Rc<Desktop>, id: &str) {
        let Some(name) = desktop
            .layout
            .borrow()
            .workspaces
            .iter()
            .find(|w| w.id == id)
            .map(|w| w.name.clone())
        else {
            return;
        };
        if desktop.creations.rows().iter().any(|p| p.id == id) {
            return;
        }
        let Some(title) = self.titles.borrow().get(id).cloned() else {
            return;
        };
        if let Some(host) = title.parent().and_downcast::<gtk::Overlay>() {
            crate::rename::begin(
                desktop,
                &host,
                &title,
                crate::rename::Target::Workspace,
                id,
                &name,
            );
        }
    }
    pub fn local_takeover(&self, desktop: &Rc<Desktop>) {
        self.local.confirm_takeover(desktop);
    }

    pub fn show_operation(&self, id: &str, label: Option<&str>) {
        if let Some(icon) = self.workspace_icons.borrow().get(id) {
            icon.set_visible_child_name(if label.is_some() {
                "operation"
            } else {
                "symbol"
            });
            icon.set_tooltip_text(label);
            if let Some(label) = label {
                icon.update_property(&[gtk::accessible::Property::Label(label)]);
            } else {
                icon.reset_property(gtk::AccessibleProperty::Label);
            }
        }
    }
    pub fn connected(&self, endpoint: &str) -> bool {
        endpoint.is_empty()
            || self
                .remotes
                .borrow()
                .get(endpoint)
                .is_some_and(|m| m.connected())
    }
    pub fn connect_remote(&self, endpoint: &str) {
        if let Some(machine) = self.remotes.borrow().get(endpoint) {
            machine.reconnect();
        }
    }

    pub fn bind_available(&self, endpoint: &str, action: &gtk::gio::SimpleAction) {
        if endpoint.is_empty() {
            self.local.bind_available(action);
        } else if let Some(machine) = self.remotes.borrow().get(endpoint) {
            machine.bind_available(action);
        } else {
            action.set_enabled(false);
        }
    }

    pub fn load_machines(&self, desktop: &Rc<Desktop>) {
        let endpoints = match jam_core::remote::list() {
            Ok(entries) => entries,
            Err(e) => {
                desktop.error(&e.to_string());
                return;
            }
        };
        let mut machines = self.remotes.borrow_mut();
        let deleted: Vec<_> = machines
            .keys()
            .filter(|id| !endpoints.iter().any(|e| &e.id == *id))
            .cloned()
            .collect();
        for id in deleted {
            if let Some(machine) = machines.remove(&id) {
                machine.view.set_can_target(false);
                machine.view.set_can_focus(false);
                machine
                    .view
                    .update_state(&[gtk::accessible::State::Hidden(true)]);
                transition::show(&machine.view, false);
                machine.invalidate();
            }
            desktop.usage.remove(&id);
            desktop.updates.require(&id, None);
            desktop.forget_state(&id);
        }
        for endpoint in endpoints {
            if machines
                .get(&endpoint.id)
                .is_some_and(|m| m.name == endpoint.name)
            {
                continue;
            }
            let machine = crate::machines::Machine::new(&endpoint.id, &endpoint.name);
            machine.connect(desktop);
            transition::when_hidden(&machine.view, |slide| {
                if let Some(list) = slide.parent().and_downcast::<gtk::Box>() {
                    list.remove(slide);
                }
            });
            if let Some(old) = machines.insert(endpoint.id, machine.clone()) {
                // A rename keeps its place and does not replay the entrance.
                transition::show(&machine.view, true);
                self.machines
                    .insert_child_after(&machine.view, Some(&old.view));
                self.machines.remove(&old.view);
                old.invalidate();
            } else {
                self.machines.append(&machine.view);
                transition::show(&machine.view, true);
            }
        }
        drop(machines);
        self.sync(
            &desktop.layout.borrow(),
            &desktop.workspace.borrow(),
            &desktop.creations.rows(),
        );
    }

    pub(super) fn record_visible_order(&self) {
        // After a rejected drop the model still has its old order. Reconcile
        // from the order actually on screen when the desktop renders it again.
        let indices: HashMap<_, _> = (0..)
            .map_while(|i| self.list.row_at_index(i))
            .map(|row| (row.widget_name().to_string(), row.index()))
            .collect();
        self.rows
            .borrow_mut()
            .sort_by_key(|row| indices.get(&row.id).copied());
    }

    /// Contiguous visible subtrees that share the source row's parent and machine.
    pub(super) fn reorder_blocks(
        &self,
        visible: &[gtk::ListBoxRow],
        source: usize,
    ) -> Option<Vec<std::ops::Range<usize>>> {
        let model = self.rows.borrow();
        let by_id: HashMap<_, _> = model.iter().map(|row| (row.id.as_str(), row)).collect();
        // A row still sliding out is no longer in the model.
        let rows: Vec<_> = visible
            .iter()
            .map(|view| by_id.get(view.widget_name().as_str()).copied())
            .collect::<Option<_>>()?;
        let item = rows.get(source)?;
        if item.coordinator || item.id.starts_with("machine:") {
            return None;
        }
        let depth = item.branches.len();
        let boundary = |r: &&Row| r.id.starts_with("machine:") || r.branches.len() < depth;
        let start = rows[..source]
            .iter()
            .rposition(boundary)
            .map_or(0, |i| i + 1);
        let end = rows[source..]
            .iter()
            .position(boundary)
            .map_or(rows.len(), |i| source + i);
        let mut starts: Vec<_> = (start..end)
            .filter(|&i| rows[i].branches.len() == depth && !rows[i].coordinator)
            .collect();
        starts.push(end);
        Some(starts.windows(2).map(|pair| pair[0]..pair[1]).collect())
    }

    pub fn sync(&self, state: &State, selected: &str, pending: &[crate::creation::PendingRow]) {
        self.summaries.borrow_mut().retain(|id, (path, _)| {
            let valid = state
                .workspaces
                .iter()
                .any(|w| &w.id == id && summary_path(w) == Some(path.as_str()));
            if !valid && let Some(title) = self.titles.borrow().get(id) {
                title.set_summary(None);
            }
            valid
        });
        let mut rows = Vec::new();
        let remotes = self.remotes.borrow();
        for endpoint in std::iter::once("").chain(remotes.keys().map(String::as_str)) {
            if !remotes.is_empty() {
                let machine = remotes.get(endpoint).unwrap_or(&self.local);
                rows.push(Row {
                    id: format!("machine:{endpoint}"),
                    name: machine.name.clone(),
                    branch: None,
                    coordinator: false,
                    branches: Vec::new(),
                    has_children: false,
                });
            }
            tree::append_rows(&mut rows, state, endpoint, pending);
        }
        if *self.rows.borrow() != rows {
            let old = self.rows.borrow();
            let order_changed = old.iter().map(|r| &r.id).ne(rows.iter().map(|r| &r.id));
            let mut existing = HashMap::new();
            let mut active = Vec::new();
            let mut child = self.list.first_child();
            while let Some(widget) = child {
                child = widget.next_sibling();
                let row = widget.downcast::<gtk::ListBoxRow>().expect("sidebar row");
                let id = row.widget_name().to_string();
                if rows.iter().any(|r| r.id == id) {
                    active.push(row.clone());
                    existing.insert(id, row);
                    continue;
                }
                self.titles.borrow_mut().remove(&id);
                self.indicators.borrow_mut().remove(&id);
                self.workspace_icons.borrow_mut().remove(&id);
                row.set_can_target(false);
                row.set_can_focus(false);
                row.set_selectable(false);
                row.set_activatable(false);
                row.update_state(&[gtk::accessible::State::Hidden(true)]);
                let slide = row.child().and_downcast::<gtk::Revealer>().unwrap();
                transition::show(&slide, false);
            }
            for (index, item) in rows.iter().enumerate() {
                let row = existing.remove(&item.id).unwrap_or_else(|| {
                    let row = gtk::ListBoxRow::new();
                    let slide = transition::new(gtk::RevealerTransitionType::SlideDown, 220);
                    transition::when_hidden(&slide, |slide| {
                        if let Some(row) = slide.parent().and_downcast::<gtk::ListBoxRow>()
                            && let Some(list) = row.parent().and_downcast::<gtk::ListBox>()
                        {
                            list.remove(&row);
                        }
                    });
                    row.set_child(Some(&slide));
                    if !item.id.starts_with("machine:")
                        && !item.coordinator
                        && let Some(desktop) = self.desktop.get().and_then(std::rc::Weak::upgrade)
                    {
                        let id = item.id.clone();
                        crate::rename::on_double_click(
                            &row,
                            glib::clone!(
                                #[weak]
                                desktop,
                                move || desktop.sidebar.rename(&desktop, &id)
                            ),
                        );
                        crate::pane_card::dock_destination(
                            &row,
                            &desktop,
                            jam_core::PaneDestination::Workspace {
                                workspace: item.id.clone(),
                            },
                        );
                    }
                    row
                });
                if order_changed && active.get(index) != Some(&row) {
                    if let Some(from) = active.iter().position(|other| other == &row) {
                        active.remove(from);
                        self.list.remove(&row);
                    }
                    let at = active.get(index).map_or(-1, |next| next.index());
                    self.list.insert(&row, at);
                    active.insert(index, row.clone());
                }
                if old.iter().any(|before| before == item) {
                    continue;
                }
                row.set_widget_name(&item.id);
                row.set_can_target(true);
                row.set_can_focus(true);
                row.reset_state(gtk::AccessibleState::Hidden);
                let slide = row.child().and_downcast::<gtk::Revealer>().unwrap();
                if let Some(machine) = item.id.strip_prefix("machine:").and_then(|id| {
                    if id.is_empty() {
                        Some(&self.local)
                    } else {
                        remotes.get(id)
                    }
                }) {
                    row.set_activatable(false);
                    row.set_selectable(false);
                    row.update_property(&[gtk::accessible::Property::Label(&machine.name)]);
                    slide.set_child(Some(&machine.group_heading()));
                    transition::show(&slide, true);
                    continue;
                }
                row.set_selectable(true);
                row.set_activatable(true);
                row.add_css_class("jam-workspace-row");
                row.update_property(&[gtk::accessible::Property::Label(&item.name)]);
                let depth = item.branches.len();
                let line = gtk::Box::builder()
                    .orientation(Orientation::Horizontal)
                    .spacing(8)
                    .css_classes(["jam-workspace-content"])
                    .build();
                let indicator = self
                    .indicators
                    .borrow_mut()
                    .entry(item.id.clone())
                    .or_insert_with(crate::activity::indicator)
                    .clone();
                if let Some(previous) = indicator.parent().and_downcast::<gtk::Overlay>() {
                    previous.remove_overlay(&indicator);
                }
                let icon = self
                    .workspace_icons
                    .borrow_mut()
                    .entry(item.id.clone())
                    .or_insert_with(|| {
                        let stack = crate::activity::icon_stack(16);
                        stack.add_named(&gtk::Image::new(), Some("symbol"));
                        let spinner = gtk::Spinner::builder()
                            .spinning(true)
                            .css_classes(["dim-label"])
                            .build();
                        stack.add_named(&spinner, Some("operation"));
                        stack
                    })
                    .clone();
                let symbol = icon
                    .child_by_name("symbol")
                    .and_downcast::<gtk::Image>()
                    .unwrap();
                symbol.set_icon_name(Some(if item.coordinator {
                    "system-users-symbolic"
                } else if depth > 0 {
                    "jam-branch-symbolic"
                } else {
                    "folder-symbolic"
                }));
                if depth > 0 && !item.coordinator {
                    let color = if adw::StyleManager::default().is_dark() {
                        "#eeeeef"
                    } else {
                        "#323234"
                    };
                    let svg = format!(
                        r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16"><g fill="none" stroke="{color}" stroke-width="1.5"><circle cx="4" cy="3" r="1.7"/><circle cx="12" cy="4" r="1.7"/><circle cx="4" cy="13" r="1.7"/><path d="M4 5v6m0-2c5 0 8-1 8-3"/></g></svg>"#
                    );
                    let icon = gtk::gio::BytesIcon::new(&glib::Bytes::from_owned(svg.into_bytes()));
                    symbol.set_from_gicon(&icon);
                }
                if let Some(previous) = icon.parent().and_downcast::<gtk::Box>() {
                    previous.remove(&icon);
                }
                line.append(&icon);
                let labels = gtk::Box::new(Orientation::Vertical, 2);
                labels.set_hexpand(true);
                let title = WorkspaceTitle::new(&item.name);
                title.set_summary(
                    self.summaries
                        .borrow()
                        .get(&item.id)
                        .map(|(_, summary)| summary),
                );
                let host = gtk::Overlay::new();
                host.set_child(Some(&title));
                labels.append(&host);
                self.titles.borrow_mut().insert(item.id.clone(), title);
                if let Some(branch) = &item.branch {
                    let sub = gtk::Label::builder()
                        .label(branch)
                        .xalign(0.)
                        .ellipsize(gtk::pango::EllipsizeMode::End)
                        .build();
                    sub.add_css_class("caption");
                    sub.add_css_class("dim-label");
                    labels.append(&sub);
                }
                line.append(&labels);
                slide.set_child(Some(&tree::content(&line, &indicator, item)));
                transition::show(&slide, true);
            }
            drop(old);
            self.rows.replace(rows);
        }
        let indicators = self.indicators.borrow();
        for workspace in &state.workspaces {
            if let Some(indicator) = indicators.get(&workspace.id) {
                let status = workspace
                    .tabs
                    .iter()
                    .filter_map(|t| crate::activity::Status::tab(t, state))
                    .max();
                crate::activity::update(
                    indicator,
                    Some(status.unwrap_or(crate::activity::Status::Unknown)),
                );
            }
            if let Some(id) = crate::coordinator::pane(workspace)
                && let Some(indicator) = indicators.get(id)
            {
                crate::activity::update(
                    indicator,
                    state
                        .panes
                        .iter()
                        .find(|p| p.id == id)
                        .and_then(crate::activity::Status::pane),
                );
            }
        }
        let selection = (0..)
            .map_while(|i| self.list.row_at_index(i))
            .find(|row| row.widget_name() == selected);
        self.list.select_row(selection.as_ref());
    }
}
