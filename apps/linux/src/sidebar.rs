use crate::{session::Selection, window::Desktop};
use adw::prelude::*;
use gtk::{Orientation, glib};
use jam_core::{Message, Request, State, worktree::GitSummary};
use std::{cell::RefCell, collections::HashMap, rc::Rc, time::Duration};

#[derive(PartialEq)]
struct Row {
    id: String,
    name: String,
    branch: Option<String>,
    child: bool,
    coordinator: bool,
}

pub struct Sidebar {
    local: Rc<crate::machines::Machine>,
    remotes: RefCell<std::collections::BTreeMap<String, Rc<crate::machines::Machine>>>,
    pub view: adw::ToolbarView,
    list: gtk::ListBox,
    rows: RefCell<Vec<Row>>,
    summaries: RefCell<HashMap<String, GitSummary>>,
    badges: RefCell<HashMap<String, gtk::Box>>,
}

impl Sidebar {
    pub fn new() -> Self {
        let view = adw::ToolbarView::new();
        let header = adw::HeaderBar::new();
        header.set_show_end_title_buttons(false);
        header.set_title_widget(Some(&adw::WindowTitle::new("Workspaces", "")));
        let add = gtk::Button::builder()
            .icon_name("list-add-symbolic")
            .tooltip_text("Open Workspace")
            .action_name("win.open_workspace")
            .build();
        header.pack_end(&add);
        view.add_top_bar(&header);
        let body = gtk::Box::new(Orientation::Vertical, 4);
        let machine = gtk::Box::builder()
            .orientation(Orientation::Horizontal)
            .spacing(8)
            .margin_start(14)
            .margin_end(10)
            .margin_top(14)
            .margin_bottom(4)
            .build();
        let local = crate::machines::Machine::new("", "Local");
        machine.append(&local.view);
        body.append(&machine);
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
            local,
            remotes: Default::default(),
            view,
            list,
            rows: Default::default(),
            summaries: Default::default(),
            badges: Default::default(),
        }
    }
    pub fn connect(&self, desktop: &Rc<Desktop>) {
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
                    if w.repository.is_some()
                        || w.context.as_ref().is_some_and(|c| c.repository.is_some())
                    {
                        let path = w.context.as_ref().map_or(&w.path, |c| &c.path);
                        let host = jam_client::endpoint::of(&w.id);
                        groups
                            .entry((host.to_owned(), path.clone()))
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
                        if !layout.workspaces.iter().any(|w| {
                            w.id == id && w.context.as_ref().map_or(&w.path, |c| &c.path) == &path
                        }) || summaries.get(&id) == Some(&info)
                        {
                            continue;
                        }
                        if let Some(badges) = desktop.sidebar.badges.borrow().get(&id) {
                            render_summary(badges, &info);
                        }
                        summaries.insert(id, info.clone());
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
                    add.connect_activate(glib::clone!(
                        #[weak]
                        desktop,
                        #[strong]
                        id,
                        move |_, _| crate::coordinator::chooser(&desktop, &id)
                    ));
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
                items.push(("Close Workspace", close));
                if workspace.parent.is_some() && desktop.deletion_enabled() {
                    let delete = gtk::gio::SimpleAction::new("delete", None);
                    delete.connect_activate(glib::clone!(
                        #[weak]
                        desktop,
                        move |_, _| crate::removal::delete(&desktop, &id, false)
                    ));
                    items.push(("Delete Checkout…", delete));
                }
                crate::menu::popup(&list, x, y, &items);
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
    pub fn local_takeover(&self, desktop: &Rc<Desktop>) {
        self.local.confirm_takeover(desktop);
    }
    pub fn connected(&self, endpoint: &str) -> bool {
        endpoint.is_empty()
            || self
                .remotes
                .borrow()
                .get(endpoint)
                .is_some_and(|m| m.connected())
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
            if let Some(old) = machines.insert(endpoint.id, machine) {
                old.invalidate();
            }
        }
        drop(machines);
        self.sync(
            &desktop.layout.borrow(),
            &desktop.workspace.borrow(),
            &desktop.creations.rows(),
        );
    }

    pub fn sync(&self, state: &State, selected: &str, pending: &[(String, String)]) {
        let mut rows = Vec::new();
        let remotes = self.remotes.borrow();
        for endpoint in std::iter::once("").chain(remotes.keys().map(String::as_str)) {
            if let Some(machine) = remotes.get(endpoint) {
                rows.push(Row {
                    id: format!("machine:{endpoint}"),
                    name: machine.name.clone(),
                    branch: None,
                    child: false,
                    coordinator: false,
                });
            }
            for w in state
                .workspaces
                .iter()
                .filter(|w| jam_client::endpoint::of(&w.id) == endpoint)
            {
                rows.push(Row {
                    id: w.id.clone(),
                    name: w.name.clone(),
                    branch: w.branch.clone(),
                    child: w.parent.is_some(),
                    coordinator: false,
                });
                if let Some(id) = crate::coordinator::pane(w) {
                    rows.push(Row {
                        id: id.into(),
                        name: "Coordinator".into(),
                        branch: None,
                        child: true,
                        coordinator: true,
                    });
                }
            }
        }
        rows.extend(pending.iter().map(|(id, name)| Row {
            id: id.clone(),
            name: name.clone(),
            branch: None,
            child: false,
            coordinator: false,
        }));
        if *self.rows.borrow() != rows {
            self.badges.borrow_mut().clear();
            while let Some(child) = self.list.first_child() {
                // The accessibility backend can retain a removed row. Release
                // the persistent machine view before attaching it to its new row.
                if let Some(row) = child.downcast_ref::<gtk::ListBoxRow>() {
                    row.set_child(None::<&gtk::Widget>);
                }
                self.list.remove(&child);
            }
            for item in &rows {
                let row = gtk::ListBoxRow::new();
                row.set_widget_name(&item.id);
                if let Some(machine) = item
                    .id
                    .strip_prefix("machine:")
                    .and_then(|id| remotes.get(id))
                {
                    row.set_activatable(false);
                    row.set_selectable(false);
                    row.update_property(&[gtk::accessible::Property::Label(&machine.name)]);
                    row.set_child(Some(&machine.view));
                    self.list.append(&row);
                    continue;
                }
                row.update_property(&[gtk::accessible::Property::Label(&item.name)]);
                let line = gtk::Box::builder()
                    .orientation(Orientation::Horizontal)
                    .spacing(8)
                    .margin_top(7)
                    .margin_bottom(7)
                    .margin_start(if item.child { 20 } else { 5 })
                    .margin_end(6)
                    .build();
                line.append(&gtk::Image::from_icon_name(if item.coordinator {
                    "system-users-symbolic"
                } else if item.child {
                    "folder-open-symbolic"
                } else {
                    "folder-symbolic"
                }));
                let labels = gtk::Box::new(Orientation::Vertical, 2);
                let label = gtk::Label::builder()
                    .label(&item.name)
                    .xalign(0.)
                    .ellipsize(gtk::pango::EllipsizeMode::End)
                    .build();
                labels.append(&label);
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
                let badges = gtk::Box::new(Orientation::Horizontal, 5);
                badges.add_css_class("caption");
                if let Some(summary) = self.summaries.borrow().get(&item.id) {
                    render_summary(&badges, summary);
                }
                self.badges
                    .borrow_mut()
                    .insert(item.id.clone(), badges.clone());
                labels.append(&badges);
                line.append(&labels);
                row.set_child(Some(&line));
                self.list.append(&row);
            }
            self.rows.replace(rows);
        }
        let selection = self
            .rows
            .borrow()
            .iter()
            .position(|r| r.id == selected)
            .and_then(|i| self.list.row_at_index(i as i32));
        self.list.select_row(selection.as_ref());
    }
}

fn render_summary(badges: &gtk::Box, summary: &GitSummary) {
    while let Some(child) = badges.first_child() {
        badges.remove(&child);
    }
    for (value, sign, class) in [
        (summary.added, "+", "success"),
        (summary.removed, "−", "error"),
    ] {
        if value > 0 {
            let label = gtk::Label::new(Some(&format!("{sign}{value}")));
            label.add_css_class(class);
            badges.append(&label);
        }
    }
    if let Some(review) = &summary.review {
        let sign = if review.provider == jam_core::reviews::Provider::Github {
            "#"
        } else {
            "!"
        };
        let name = format!("{sign}{}", review.number);
        if glib::Uri::parse(&review.url, glib::UriFlags::NONE)
            .is_ok_and(|u| matches!(u.scheme().as_str(), "https" | "http") && u.host().is_some())
        {
            let link = gtk::LinkButton::with_label(&review.url, &name);
            link.set_tooltip_text(Some(&review.title));
            badges.append(&link);
        }
    }
    badges.set_visible(badges.first_child().is_some());
}
