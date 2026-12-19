mod selection;
pub(crate) use selection::Batch;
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
        let header = adw::HeaderBar::new();
        header.set_show_end_title_buttons(false);
        // Suppress the header bar's centered window title.
        header.set_title_widget(Some(&gtk::Box::new(Orientation::Horizontal, 0)));
        let toggle = gtk::ToggleButton::builder()
            .icon_name("sidebar-show-symbolic")
            .tooltip_text("Hide Sidebar")
            .build();
        header.pack_start(&toggle);
        let heading = gtk::Box::new(Orientation::Horizontal, 4);
        heading.set_margin_start(12);
        heading.set_margin_end(6);
        let workspaces = section_label("WORKSPACES");
        workspaces.set_hexpand(true);
        heading.append(&workspaces);
        let add = gtk::Button::builder()
            .icon_name("list-add-symbolic")
            .css_classes(["flat", "jam-sidebar-action", "jam-sidebar-add"])
            .action_name("win.new_workspace")
            .build();
        add.update_property(&[gtk::accessible::Property::Label("New Workspace")]);
        heading.append(&add);
        view.add_top_bar(&header);
        let body = gtk::Box::new(Orientation::Vertical, 4);
        body.append(&heading);
        let local = crate::machines::Machine::new("", "Local");
        let footer = gtk::Box::new(Orientation::Vertical, 4);
        let heading = gtk::Box::new(Orientation::Horizontal, 4);
        let label = section_label("MACHINES");
        label.set_hexpand(true);
        heading.append(&label);
        let add = gtk::Button::builder()
            .icon_name("list-add-symbolic")
            .css_classes(["flat", "jam-sidebar-action", "jam-sidebar-add"])
            .action_name("win.add_remote")
            .build();
        add.update_property(&[gtk::accessible::Property::Label("Add Machine")]);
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
                let id = list
                    .row_at_y(y as i32)
                    .map(|row| row.widget_name().to_string());
                if id.is_none() || id.as_deref().is_some_and(|id| id.starts_with("machine:")) {
                    let endpoint = id
                        .as_deref()
                        .and_then(|id| id.strip_prefix("machine:"))
                        .map(str::to_owned)
                        .unwrap_or_else(|| desktop.current_endpoint());
                    let new = gtk::gio::SimpleAction::new("new-workspace", None);
                    let open = gtk::gio::SimpleAction::new("open-workspace", None);
                    desktop.sidebar.bind_available(&endpoint, &new);
                    desktop.sidebar.bind_available(&endpoint, &open);
                    new.connect_activate(glib::clone!(
                        #[weak]
                        desktop,
                        #[strong]
                        endpoint,
                        move |_, _| crate::creation::new_workspace(&desktop, endpoint.clone())
                    ));
                    open.connect_activate(glib::clone!(
                        #[weak]
                        desktop,
                        move |_, _| crate::creation::open_directory(&desktop, endpoint.clone())
                    ));
                    crate::menu::popup(
                        &list,
                        x,
                        y,
                        &[&[("New Workspace", new), ("Open Workspace…", open)]],
                    );
                    gesture.set_state(gtk::EventSequenceState::Claimed);
                    return;
                }
                let id = id.unwrap();
                if desktop.sidebar.batch_menu(&desktop, &id, x, y) {
                    gesture.set_state(gtk::EventSequenceState::Claimed);
                    return;
                }
                let state = desktop.layout.borrow();
                let Some(workspace) = state.workspaces.iter().find(|w| w.id == id) else {
                    if let Some(owner) = state
                        .workspaces
                        .iter()
                        .find(|w| crate::coordinator::pane(w) == Some(&id))
                        && !desktop.removing.borrow().contains_key(&owner.id)
                    {
                        let pane = state.panes.iter().find(|pane| pane.id == id);
                        let resume = crate::coordinator::resume_action(&desktop, pane);
                        let close = gtk::gio::SimpleAction::new("close-coordinator", None);
                        close.connect_activate(glib::clone!(
                            #[weak]
                            desktop,
                            #[strong]
                            id,
                            move |_, _| desktop.pane_action(&id, "close_pane")
                        ));
                        crate::menu::popup_with_providers(
                            &list,
                            x,
                            y,
                            &[&[("Resume", resume)], &[("Close Coordinator", close)]],
                            &[],
                            Some(crate::tint::menu(&desktop, &id, None, false)),
                        );
                        gesture.set_state(gtk::EventSequenceState::Claimed);
                    }
                    return;
                };
                if desktop.removing.borrow().contains_key(&id) {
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
                } else {
                    let add = gtk::gio::SimpleAction::new("add_coordinator", None);
                    add.set_enabled(false);
                    items.push(("Add Coordinator", add));
                }
                let pending = workspace.context.as_ref().is_some_and(|c| !c.ready);
                if pending
                    || workspace.repository.is_some()
                    || workspace
                        .context
                        .as_ref()
                        .and_then(|c| c.repository.as_ref())
                        .is_some()
                {
                    let worktree_action = |name, show: fn(&Rc<Desktop>, String)| {
                        let action = gtk::gio::SimpleAction::new(name, None);
                        let reason = workspace
                            .context
                            .as_ref()
                            .and_then(|ctx| ctx.create_disabled_reason.as_ref());
                        action
                            .set_enabled(!pending && (name != "new_worktree" || reason.is_none()));
                        action.connect_activate(glib::clone!(
                            #[weak]
                            desktop,
                            #[strong]
                            id,
                            move |_, _| show(&desktop, id.clone())
                        ));
                        action
                    };
                    items.push((
                        "New Worktree…",
                        worktree_action("new_worktree", crate::creation::new_worktree),
                    ));
                    items.push((
                        "Open Worktree…",
                        worktree_action("open_worktree", crate::creation::open_worktree),
                    ));
                }
                if pending
                    || workspace
                        .context
                        .as_ref()
                        .is_some_and(|c| c.create_disabled_reason.is_some())
                {
                    let disabled = gtk::gio::SimpleAction::new("repository-status", None);
                    disabled.set_enabled(false);
                    let reason = if pending {
                        "Checking repository…"
                    } else {
                        workspace
                            .context
                            .as_ref()
                            .and_then(|ctx| ctx.create_disabled_reason.as_deref())
                            .unwrap_or_default()
                    };
                    items.push((reason, disabled));
                }
                let mut regroup = Vec::new();
                if workspace.linked_checkout
                    && desktop
                        .sidebar
                        .supports(jam_client::endpoint::of(&id), "worktree_regroup")
                {
                    let source = workspace.clone();
                    let children: Vec<_> = state
                        .workspaces
                        .iter()
                        .filter(|w| w.parent.as_ref() == Some(&id))
                        .map(|w| w.id.clone())
                        .collect();
                    let pick = gtk::gio::SimpleAction::new("regroup", None);
                    pick.connect_activate(glib::clone!(
                        #[weak]
                        desktop,
                        #[strong]
                        children,
                        #[strong]
                        source,
                        move |_, _| {
                            crate::creation::move_worktree(&desktop, &source, children.clone());
                        }
                    ));
                    regroup.push(("Move to Workspace…", pick));
                    if source.parent.is_some() {
                        let convert = gtk::gio::SimpleAction::new("promote", None);
                        convert.connect_activate(glib::clone!(
                            #[weak]
                            desktop,
                            move |_, _| {
                                desktop.request(jam_core::Request::RegroupWorktree {
                                    workspace: source.id.clone(),
                                    from: source.parent.clone(),
                                    children: children.clone(),
                                    parent: None,
                                });
                            }
                        ));
                        regroup.push(("Convert to Workspace", convert));
                    }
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
                crate::menu::popup_with_providers(
                    &list,
                    x,
                    y,
                    &[&items, &regroup, &removal],
                    &providers,
                    Some(crate::tint::menu(
                        &desktop,
                        &workspace.id,
                        workspace.tint.as_deref(),
                        false,
                    )),
                );
                gesture.set_state(gtk::EventSequenceState::Claimed);
            }
        ));
        self.list.add_controller(context);
        self.list.connect_row_activated(glib::clone!(
            #[weak]
            desktop,
            move |_, row| {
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
    pub fn connection_message(&self, endpoint: &str) -> Option<String> {
        self.remotes
            .borrow()
            .get(endpoint)
            .map(|m| m.connection_message())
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
        button.update_property(&[gtk::accessible::Property::Label(&format!(
            "{verb} {}",
            item.name
        ))]);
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
                .any(|w| &w.id == id && summary_path(w) == Some(path.as_str()));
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
                let icon = self
                    .workspace_icons
                    .borrow_mut()
                    .entry(item.id.clone())
                    .or_insert_with(|| {
                        let stack = crate::activity::icon_stack(16);
                        stack.add_named(
                            &gtk::Image::builder().pixel_size(14).build(),
                            Some("symbol"),
                        );
                        let spinner = gtk::Spinner::builder().css_classes(["dim-label"]).build();
                        stack.add_named(&spinner, Some("operation"));
                        stack
                    })
                    .clone();
                let symbol = icon
                    .child_by_name("symbol")
                    .and_downcast::<gtk::Image>()
                    .unwrap();
                symbol.add_css_class("jam-workspace-symbol");
                symbol.set_icon_name(Some(if item.coordinator {
                    "jam-coordinator-symbolic"
                } else if depth > 0 && !repository {
                    "jam-branch-symbolic"
                } else {
                    "jam-folder-symbolic"
                }));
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
                if repository {
                    labels.add_css_class("dim-label");
                }
                line.append(&labels);
                self.add_disclosure(&line, item);
                slide.set_child(Some(&tree::content(&line, &indicator, item)));
                transition::show(&slide, true);
            }
            drop(old);
            self.rows.replace(rows);
        }
        self.update_activity(state);
        if let Some(desktop) = self.desktop.get().and_then(std::rc::Weak::upgrade) {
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
                let own = desktop.tints.value(&item.id, shared);
                if item.branches.is_empty() {
                    group_tint = own.clone();
                }
                if let Some(row) = widgets.get(item.id.as_str()) {
                    desktop.tints.apply_group(row, group_tint.as_deref());
                    desktop
                        .tints
                        .apply(row, own.as_deref().or(group_tint.as_deref()));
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

    pub fn update_activity(&self, state: &State) {
        for row in (0..).map_while(|i| self.list.row_at_index(i)) {
            let name = row.widget_name();
            if name.starts_with("machine:") {
                continue;
            }
            let owner = name.strip_prefix("repository:").unwrap_or(&name);
            let live = self.connected(jam_client::endpoint::of(owner));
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
