pub(super) mod context;
mod selection;
pub(crate) use selection::Batch;
mod title;
pub(crate) mod transition;
mod tree;
use crate::{session::Selection, window::Desktop};
use adw::prelude::*;
use gtk::{Orientation, glib};
use jam_core::{Message, Request, State, worktree::GitSummary};
use std::{cell::RefCell, collections::HashMap, rc::Rc, time::Duration};
use title::WorkspaceTitle;

pub(crate) fn section_label(title: &str) -> gtk::Label {
    gtk::Label::builder()
        .label(title)
        .xalign(0.)
        .css_classes(["jam-sidebar-caption", "dim-label"])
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
    expanded: bool,
}

impl Row {
    // Both text lines can change when the active terminal changes directory.
    fn same_structure(&self, other: &Self) -> bool {
        self.coordinator == other.coordinator
            && self.branches == other.branches
            && self.has_children == other.has_children
            && self.expanded == other.expanded
    }
}

pub struct Sidebar {
    pub(super) sample_tints: std::cell::OnceCell<crate::tint::Tints>,
    desktop: std::cell::OnceCell<std::rc::Weak<Desktop>>,
    pub(super) local: Rc<crate::machines::Machine>,
    remotes: RefCell<std::collections::BTreeMap<String, Rc<crate::machines::Machine>>>,
    pub view: adw::ToolbarView,
    pub footer: gtk::Box,
    machines: gtk::Box,
    pub toggle: gtk::ToggleButton,
    list: gtk::ListBox,
    rows: RefCell<Vec<Row>>,
    collapsed: RefCell<std::collections::HashSet<String>>,
    last_selected: RefCell<String>,
    selection: RefCell<std::collections::HashSet<String>>,
    summaries: RefCell<HashMap<String, (String, GitSummary)>>,
    indicators: RefCell<HashMap<String, gtk::Stack>>,
    operations: RefCell<HashMap<String, String>>,
    workspace_icons: RefCell<HashMap<String, gtk::Stack>>,
    titles: RefCell<HashMap<String, WorkspaceTitle>>,
}

impl Sidebar {
    pub fn new() -> Self {
        let view = adw::ToolbarView::new();
        let toggle = gtk::ToggleButton::builder()
            .icon_name("sidebar-show-symbolic")
            .css_classes(["jam-toolbar-icon"])
            .focus_on_click(false)
            .tooltip_text("Hide Sidebar")
            .build();

        let add_button = |name, action| {
            let button = crate::window::toolbar_button("list-add-symbolic", name, action);
            button.add_css_class("jam-sidebar-action");
            button.add_css_class("jam-sidebar-add");
            button
        };
        let heading = gtk::Box::new(Orientation::Horizontal, 4);
        heading.set_margin_start(12);
        heading.set_margin_end(6);
        let workspaces = section_label("WORKSPACES");
        workspaces.set_hexpand(true);
        heading.append(&workspaces);
        heading.append(&add_button("New Workspace", "win.new_workspace"));
        heading.set_margin_top(6);
        let body = gtk::Box::new(Orientation::Vertical, 4);
        body.append(&heading);
        let local = crate::machines::Machine::new("", "Local");
        let footer = gtk::Box::new(Orientation::Vertical, 4);
        let heading = gtk::Box::new(Orientation::Horizontal, 4);
        let label = section_label("MACHINES");
        label.set_hexpand(true);
        heading.append(&label);
        heading.append(&add_button("Add Machine", "win.add_remote"));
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
        let list = gtk::ListBox::new();
        list.set_selection_mode(gtk::SelectionMode::Multiple);
        list.add_css_class("navigation-sidebar");
        body.append(&list);
        let scroll = gtk::ScrolledWindow::builder()
            .vexpand(true)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .child(&body)
            .build();
        // The footer is sidebar content. A toolbar makes empty heading space
        // a native window handle, including the compositor's secondary-click menu.
        let column = gtk::Box::new(Orientation::Vertical, 0);
        column.append(&scroll);
        column.append(&footer);
        view.set_content(Some(&column));
        Self {
            sample_tints: Default::default(),
            toggle,
            desktop: Default::default(),
            local,
            footer,
            machines,
            remotes: Default::default(),
            view,
            list,
            rows: Default::default(),
            collapsed: Default::default(),
            last_selected: Default::default(),
            selection: Default::default(),
            summaries: Default::default(),
            indicators: Default::default(),
            operations: Default::default(),
            workspace_icons: Default::default(),
            titles: Default::default(),
        }
    }
    pub fn bind_toggle(&self, columns: &adw::OverlaySplitView) {
        self.toggle.connect_active_notify(|toggle| {
            toggle.set_tooltip_text(Some(if toggle.is_active() {
                "Hide Sidebar"
            } else {
                "Show Sidebar"
            }));
        });
        columns
            .bind_property("show-sidebar", &self.toggle, "active")
            .bidirectional()
            .sync_create()
            .build();
    }

    // Preview rows use the normal renderer without installing any desktop actions,
    // Git polling, remote connections or drag destinations.
    pub(super) fn preview_remote(&self, id: &str, status: Option<&str>) {
        let mut remotes = self.remotes.borrow_mut();
        if let Some(label) = status {
            let machine = remotes.entry(id.into()).or_insert_with(|| {
                let machine = crate::machines::Machine::new(id, "Build server");
                machine.set_os("linux", "ubuntu");
                machine.preview_actions();
                self.machines.append(&machine.view);
                transition::show(&machine.view, true);
                machine
            });
            machine.preview_status(label);
        } else if let Some(machine) = remotes.remove(id) {
            transition::when_hidden(&machine.view, |slide| {
                if let Some(list) = slide.parent().and_downcast::<gtk::Box>() {
                    list.remove(slide);
                }
            });
            transition::show(&machine.view, false);
        }
    }

    pub(super) fn machine(&self, endpoint: &str) -> Option<Rc<crate::machines::Machine>> {
        if endpoint.is_empty() {
            Some(self.local.clone())
        } else {
            self.remotes.borrow().get(endpoint).cloned()
        }
    }

    pub(super) fn preview_rename(&self, id: &str, save: impl Fn(&str) + 'static) {
        if !self.connected(jam_client::endpoint::of(id)) {
            return;
        }
        let Some(title) = self.titles.borrow().get(id).cloned() else {
            return;
        };
        let Some(host) = title.parent().and_downcast::<gtk::Overlay>() else {
            return;
        };
        let label = title.name_label();
        crate::rename::edit(
            &host,
            label,
            crate::rename::Target::Workspace,
            &label.text(),
            move |name, _| {
                if let Some(name) = name {
                    save(name);
                }
            },
        );
    }

    pub(super) fn preview_summary(&self, id: &str, summary: &GitSummary) {
        if let Some(title) = self.titles.borrow().get(id) {
            title.set_summary(Some(summary));
            title.set_can_target(false);
            title.set_can_focus(false);
        }
    }

    pub(super) fn on_preview_select(&self, select: impl Fn(&str) + 'static) {
        self.list.connect_row_activated(move |_, row| {
            if row.is_activatable() {
                select(&row.widget_name());
            }
        });
    }

    pub fn connect(&self, desktop: &Rc<Desktop>) {
        let _ = self.desktop.set(Rc::downgrade(desktop));
        self.install_selection(desktop);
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
                    if let Some(path) = w.summary_path() {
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
                            .any(|w| w.id == id && w.summary_path() == Some(path.as_str()))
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
        self.on_context(glib::clone!(
            #[weak]
            desktop,
            move |menu, id| menu.live(&desktop, id)
        ));
        self.list.connect_row_activated(glib::clone!(
            #[weak]
            desktop,
            move |_, row| {
                if !row.is_activatable() {
                    return;
                }
                let id = row.widget_name().to_string();
                desktop.sidebar.selection.borrow_mut().clear();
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
        if !self.connected(jam_client::endpoint::of(id)) {
            return;
        }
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
                title.name_label(),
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
        if let Some(label) = label {
            self.operations.borrow_mut().insert(id.into(), label.into());
        } else {
            self.operations.borrow_mut().remove(id);
        }
        self.update_icon(id, self.connected(jam_client::endpoint::of(id)));
    }

    fn update_icon(&self, id: &str, live: bool) {
        if let Some(icon) = self.workspace_icons.borrow().get(id) {
            let operations = self.operations.borrow();
            let label = operations.get(id).map(String::as_str).filter(|_| live);
            let spinner = icon
                .child_by_name("operation")
                .and_downcast::<gtk::Spinner>()
                .unwrap();
            spinner.set_spinning(label.is_some());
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
    pub fn home(&self, endpoint: &str) -> Option<std::path::PathBuf> {
        if endpoint.is_empty() {
            Some(glib::home_dir())
        } else {
            self.remotes.borrow().get(endpoint).and_then(|m| {
                let home = m.home.borrow();
                (!home.is_empty()).then(|| std::path::PathBuf::from(home.as_str()))
            })
        }
    }

    pub fn supports(&self, endpoint: &str, feature: &str) -> bool {
        if endpoint.is_empty() {
            self.local.supports(feature)
        } else {
            self.remotes
                .borrow()
                .get(endpoint)
                .is_some_and(|machine| machine.supports(feature))
        }
    }
    pub fn known_endpoint(&self, endpoint: &str) -> bool {
        endpoint.is_empty() || self.remotes.borrow().contains_key(endpoint)
    }
    pub fn remote_name(&self, endpoint: &str) -> Option<String> {
        self.remotes.borrow().get(endpoint).map(|m| m.name.clone())
    }
    pub fn connected(&self, endpoint: &str) -> bool {
        endpoint.is_empty()
            || self
                .remotes
                .borrow()
                .get(endpoint)
                .is_some_and(|m| m.workspace_available())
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
        for id in &deleted {
            if let Some(machine) = machines.remove(id) {
                machine.view.set_can_target(false);
                machine.view.set_can_focus(false);
                machine
                    .view
                    .update_state(&[gtk::accessible::State::Hidden(true)]);
                transition::show(&machine.view, false);
                machine.invalidate();
            }
            desktop.usage.remove(id);
            desktop.updates.require(id, None);
        }
        for endpoint in endpoints {
            if machines
                .get(&endpoint.id)
                .is_some_and(|m| m.name == endpoint.name)
            {
                continue;
            }
            let machine = crate::machines::Machine::new(&endpoint.id, &endpoint.name);
            if let Some(os) = &endpoint.os {
                machine.set_os(&os.platform, &os.distro);
            }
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
        for id in deleted {
            desktop.forget_state(&id);
        }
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
        if item.coordinator || item.id.starts_with("machine:") || item.id.starts_with("repository:")
        {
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

    fn add_disclosure(&self, line: &gtk::Box, item: &Row) {
        if !item.has_children {
            return;
        }
        let Some(desktop) = self.desktop.get().and_then(std::rc::Weak::upgrade) else {
            return;
        };
        let button = gtk::Button::builder()
            .icon_name(if item.expanded {
                "pan-down-symbolic"
            } else {
                "pan-end-symbolic"
            })
            .css_classes(["flat", "jam-disclosure"])
            .focus_on_click(false)
            .valign(gtk::Align::Center)
            .build();
        let verb = if item.expanded { "Collapse" } else { "Expand" };
        let label = glib::clone!(
            #[weak]
            button,
            move |name: &str| {
                button.update_property(&[gtk::accessible::Property::Label(&format!(
                    "{verb} {name}"
                ))]);
            }
        );
        label(&item.name);
        if let Some(title) = self.titles.borrow().get(&item.id) {
            title
                .name_label()
                .connect_label_notify(move |name| label(&name.text()));
        }
        button.update_state(&[gtk::accessible::State::Expanded(Some(item.expanded))]);
        let id = item.id.clone();
        button.connect_clicked(glib::clone!(
            #[weak]
            desktop,
            move |_| {
                let mut collapsed = desktop.sidebar.collapsed.borrow_mut();
                if !collapsed.remove(&id) {
                    collapsed.insert(id.clone());
                }
                drop(collapsed);
                desktop.select(Selection::Keep);
            }
        ));
        line.append(&button);
    }

    pub fn sync(&self, state: &State, selected: &str, pending: &[crate::creation::PendingRow]) {
        self.summaries.borrow_mut().retain(|id, (path, _)| {
            let valid = state
                .workspaces
                .iter()
                .any(|w| &w.id == id && w.summary_path() == Some(path.as_str()));
            if !valid && let Some(title) = self.titles.borrow().get(id) {
                title.set_summary(None);
            }
            valid
        });
        let mut rows = Vec::new();
        let remotes = self.remotes.borrow();
        for endpoint in std::iter::once("").chain(remotes.keys().map(String::as_str)) {
            let mut children = Vec::new();
            tree::append_rows(&mut children, state, endpoint, pending);
            if !remotes.is_empty() {
                let machine = remotes.get(endpoint).unwrap_or(&self.local);
                rows.push(Row {
                    id: format!("machine:{endpoint}"),
                    name: machine.name.clone(),
                    branch: None,
                    coordinator: false,
                    branches: Vec::new(),
                    has_children: !children.is_empty(),
                    expanded: true,
                });
            }
            rows.extend(children);
        }
        let grouped = !remotes.is_empty();
        let depth = |r: &Row| {
            if r.id.starts_with("machine:") {
                0
            } else {
                r.branches.len() + usize::from(grouped)
            }
        };
        let mut collapsed = self.collapsed.borrow_mut();
        collapsed.retain(|id| rows.iter().any(|r| r.id == *id && r.has_children));
        if self.last_selected.borrow().as_str() != selected {
            self.last_selected.replace(selected.to_owned());
            let mut ancestry = Vec::new();
            for r in &rows {
                ancestry.truncate(depth(r));
                if r.id == selected {
                    for id in ancestry {
                        collapsed.remove(id);
                    }
                    break;
                }
                ancestry.push(&r.id);
            }
        }
        let mut hidden_below = None;
        rows.retain_mut(|r| {
            let level = depth(r);
            if hidden_below.is_some_and(|parent| level > parent) {
                return false;
            }
            r.expanded = !collapsed.contains(&r.id);
            hidden_below = (!r.expanded).then_some(level);
            true
        });
        drop(collapsed);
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
                        && !item.id.starts_with("repository:")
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
                    } else if self.desktop.get().is_none()
                        && !item.id.starts_with("machine:")
                        && !item.id.starts_with("repository:")
                        && !item.coordinator
                    {
                        crate::rename::on_double_click(
                            &row,
                            glib::clone!(
                                #[weak]
                                row,
                                move || {
                                    let _ = row.activate_action(
                                        "debug.rename_workspace",
                                        Some(&row.widget_name().to_variant()),
                                    );
                                }
                            ),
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
                if let Some(before) = old.iter().find(|r| r.id == item.id) {
                    if before == item {
                        continue;
                    }
                    if before.same_structure(item)
                        && let Some(title) = self.titles.borrow().get(&item.id)
                    {
                        if before.name != item.name {
                            row.update_property(&[gtk::accessible::Property::Label(&item.name)]);
                            title.name_label().set_label(&item.name);
                        }
                        title.set_branch(item.branch.as_deref());
                        continue;
                    }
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
                    row.set_focusable(false);
                    row.set_selectable(false);
                    row.update_property(&[gtk::accessible::Property::Label(&machine.name)]);
                    let heading = machine.group_heading();
                    self.add_disclosure(&heading, item);
                    slide.set_child(Some(&heading));
                    transition::show(&slide, true);
                    continue;
                }
                let repository = item.id.starts_with("repository:");
                row.set_selectable(!repository);
                row.set_activatable(!repository);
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
                let fallback = if item.coordinator {
                    "jam-coordinator-symbolic"
                } else if depth > 0 && !repository {
                    "jam-branch-symbolic"
                } else {
                    "jam-folder-symbolic"
                };
                let icon = self
                    .workspace_icons
                    .borrow_mut()
                    .entry(item.id.clone())
                    .or_insert_with(|| {
                        let stack = crate::activity::icon_stack(16);
                        let symbol = crate::activity::symbol(14, fallback);
                        symbol.add_css_class("jam-workspace-symbol");
                        stack.add_named(&symbol, Some("symbol"));
                        let spinner = gtk::Spinner::builder().css_classes(["dim-label"]).build();
                        stack.add_named(&spinner, Some("operation"));
                        stack
                    })
                    .clone();
                if let Some(previous) = icon.parent().and_downcast::<gtk::Box>() {
                    previous.remove(&icon);
                }
                line.append(&icon);
                let title = WorkspaceTitle::new(&item.name, item.branch.as_deref());
                title.set_summary(
                    self.summaries
                        .borrow()
                        .get(&item.id)
                        .map(|(_, summary)| summary),
                );
                if let Some(desktop) = self.desktop.get().cloned() {
                    let id = item.id.clone();
                    let name = title.name_label().clone();
                    title.on_changes(move || {
                        if let Some(desktop) = desktop.upgrade() {
                            crate::preview::changes::open(&desktop, &id, &name.text());
                        }
                    });
                }
                let host = gtk::Overlay::new();
                host.set_child(Some(&title));
                host.set_hexpand(true);
                self.titles.borrow_mut().insert(item.id.clone(), title);
                if repository {
                    host.add_css_class("dim-label");
                }
                line.append(&host);
                self.add_disclosure(&line, item);
                slide.set_child(Some(&tree::content(&line, &indicator, item)));
                transition::show(&slide, true);
            }
            drop(old);
            self.rows.replace(rows);
        }
        self.update_activity(state);
        let desktop = self.desktop.get().and_then(std::rc::Weak::upgrade);
        if let Some(tints) = desktop
            .as_ref()
            .map(|d| &d.tints)
            .or_else(|| self.sample_tints.get())
        {
            let widgets: HashMap<_, _> = (0..)
                .map_while(|i| self.list.row_at_index(i))
                .map(|r| (r.widget_name(), r))
                .collect();
            let mut group_tint = None;
            let rows = self.rows.borrow();
            for (index, item) in rows.iter().enumerate() {
                let shared = state
                    .workspaces
                    .iter()
                    .find(|w| w.id == item.id)
                    .and_then(|w| w.tint.as_deref());
                let own = tints.value(&item.id, shared);
                if item.branches.is_empty() {
                    group_tint = own.clone();
                }
                if let Some(row) = widgets.get(item.id.as_str()) {
                    tints.apply_group(row, group_tint.as_deref());
                    tints.apply(row, own.as_deref().or(group_tint.as_deref()));
                    for (class, enabled) in [
                        ("jam-group-start", item.branches.is_empty()),
                        (
                            "jam-group-end",
                            rows.get(index + 1)
                                .is_none_or(|next| next.branches.is_empty()),
                        ),
                        ("jam-own-tint", !item.branches.is_empty() && own.is_some()),
                    ] {
                        if enabled {
                            row.add_css_class(class);
                        } else {
                            row.remove_css_class(class);
                        }
                    }
                }
            }
        }
        self.sync_selection(selected);
    }

    pub(super) fn workspace_symbol(&self, id: &str, provider: Option<&str>) {
        if let Some(symbol) = self
            .workspace_icons
            .borrow()
            .get(id)
            .and_then(|stack| stack.child_by_name("symbol"))
            .and_downcast::<gtk::Stack>()
        {
            crate::activity::set_symbol(&symbol, provider, false);
        }
    }

    pub fn update_activity(&self, state: &State) {
        for row in (0..).map_while(|i| self.list.row_at_index(i)) {
            let name = row.widget_name();
            if name.starts_with("machine:") {
                continue;
            }
            let owner = name.strip_prefix("repository:").unwrap_or(&name);
            let live = self.connected(jam_client::endpoint::of(owner));
            if !name.starts_with("repository:") && row.can_target() {
                row.set_activatable(live);
                row.set_selectable(live || name == *self.last_selected.borrow());
                row.set_can_focus(live);
                if let Some(content) = row.child() {
                    content.set_can_target(live);
                }
            }
            if live {
                row.remove_css_class("jam-offline");
            } else {
                row.add_css_class("jam-offline");
            }
            self.update_icon(&name, live);
        }
        let indicators = self.indicators.borrow();
        for workspace in &state.workspaces {
            let live = self.connected(jam_client::endpoint::of(&workspace.id));
            let active = workspace.active_pane.as_deref();
            let tab = workspace
                .tabs
                .iter()
                .find(|t| active.is_some_and(|id| t.root.contains(id)))
                .or_else(|| workspace.tabs.first().filter(|_| workspace.tabs.len() == 1));
            let provider = tab.and_then(|t| crate::activity::tab_provider(t, state, active));
            self.workspace_symbol(&workspace.id, provider);
            if let Some(indicator) = indicators.get(&workspace.id) {
                let status = workspace
                    .tabs
                    .iter()
                    .filter_map(|t| crate::activity::Status::tab(t, state))
                    .max();
                crate::activity::update_live(
                    indicator,
                    Some(status.unwrap_or(crate::activity::Status::Unknown)),
                    live,
                );
            }
            if let Some(id) = crate::coordinator::pane(workspace)
                && let Some(indicator) = indicators.get(id)
            {
                crate::activity::update_live(
                    indicator,
                    state
                        .panes
                        .iter()
                        .find(|p| p.id == id)
                        .and_then(crate::activity::Status::pane),
                    live,
                );
            }
        }
    }
}
