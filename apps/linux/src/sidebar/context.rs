use super::{Desktop, Sidebar};
use crate::{menu, tint};
use gtk::{gio::SimpleAction, glib, prelude::*};
use jam_core::Workspace;
use std::rc::Rc;

#[derive(Clone, Copy)]
pub(crate) enum Command {
    Rename,
    Add(&'static str),
    NewTree,
    OpenTree,
    Move,
    Promote,
    Close,
    Delete,
}

pub(crate) struct Menu<'a> {
    list: &'a gtk::ListBox,
    x: f64,
    y: f64,
}

pub(crate) struct Capabilities {
    pub providers: Vec<&'static str>,
    pub starting: bool,
    pub regroup: bool,
    pub delete: bool,
}

impl Sidebar {
    pub(crate) fn on_context(&self, open: impl Fn(Menu<'_>, Option<&str>) + 'static) {
        menu::on_context(&self.list, move |parent, x, y| {
            let Some(list) = parent.downcast_ref::<gtk::ListBox>() else {
                return;
            };
            let row = list.row_at_y(y as i32);
            if row
                .as_ref()
                .is_some_and(|r| r.has_css_class("jam-offline") || !r.can_target())
            {
                return;
            }
            let id = row.map(|r| r.widget_name());
            open(Menu { list, x, y }, id.as_deref());
        });
    }
}

impl Menu<'_> {
    pub fn background(&self, new: SimpleAction, open: SimpleAction) {
        menu::popup(
            self.list,
            self.x,
            self.y,
            &[&[("New Workspace", new), ("Open Workspace…", open)]],
        );
    }

    pub fn coordinator(&self, resume: SimpleAction, close: SimpleAction, tint: tint::Menu) {
        menu::popup_with_providers(
            self.list,
            self.x,
            self.y,
            &[&[("Resume", resume)], &[("Close Coordinator", close)]],
            &[],
            Some(tint),
        );
    }

    pub fn workspace(
        &self,
        workspace: &Workspace,
        capabilities: Capabilities,
        tint: tint::Menu,
        dispatch: impl Fn(Command) + 'static,
    ) {
        use Command::*;
        let dispatch = Rc::new(dispatch);
        let action = |name, command, enabled| {
            let item = SimpleAction::new(name, None);
            item.set_enabled(enabled);
            let dispatch = dispatch.clone();
            item.connect_activate(move |_, _| dispatch(command));
            item
        };
        let mut items = vec![("Rename", action("rename", Rename, true))];
        let mut providers = Vec::new();
        if workspace.coordinator.is_none() && workspace.parent.is_none() {
            for (provider, label) in [("claude", "Claude"), ("codex", "Codex")] {
                if capabilities.providers.contains(&provider) {
                    providers.push((
                        label,
                        action(provider, Add(provider), !capabilities.starting),
                    ));
                }
            }
        }
        let add = SimpleAction::new("add_coordinator", None);
        add.set_enabled(!providers.is_empty() && !capabilities.starting);
        items.push(("Add Coordinator", add));
        let ctx = workspace.context.as_ref();
        let pending = ctx.is_some_and(|c| !c.ready);
        let reason = ctx.and_then(|c| c.create_disabled_reason.as_deref());
        if pending || workspace.repository.is_some() || ctx.is_some_and(|c| c.repository.is_some())
        {
            items.push((
                "New Worktree…",
                action("new_worktree", NewTree, !pending && reason.is_none()),
            ));
            items.push((
                "Open Worktree…",
                action("open_worktree", OpenTree, !pending),
            ));
        }
        if let Some(reason) = if pending {
            Some("Checking repository…")
        } else {
            reason
        } {
            let status = SimpleAction::new("repository-status", None);
            status.set_enabled(false);
            items.push((reason, status));
        }
        let mut regroup = Vec::new();
        if workspace.linked_checkout && capabilities.regroup {
            regroup.push(("Move to Workspace…", action("regroup", Move, true)));
            if workspace.parent.is_some() {
                regroup.push(("Convert to Workspace", action("promote", Promote, true)));
            }
        }
        let mut removal = vec![("Close Workspace", action("close", Close, true))];
        if workspace.parent.is_some() && capabilities.delete {
            removal.push(("Delete Checkout…", action("delete", Delete, true)));
        }
        menu::popup_with_providers(
            self.list,
            self.x,
            self.y,
            &[&items, &regroup, &removal],
            &providers,
            Some(tint),
        );
    }

    pub(super) fn live(self, desktop: &Rc<Desktop>, id: Option<&str>) {
        use Command::*;
        let Some(id) = id.filter(|id| !id.starts_with("machine:")) else {
            let endpoint = id
                .and_then(|id| id.strip_prefix("machine:"))
                .map(str::to_owned)
                .unwrap_or_else(|| desktop.current_endpoint());
            let action = |name, show: fn(&Rc<Desktop>, String)| {
                let item = SimpleAction::new(name, None);
                desktop.sidebar.bind_available(&endpoint, &item);
                item.connect_activate(glib::clone!(
                    #[weak]
                    desktop,
                    #[strong]
                    endpoint,
                    move |_, _| show(&desktop, endpoint.clone())
                ));
                item
            };
            self.background(
                action("new-workspace", crate::creation::new_workspace),
                action("open-workspace", crate::creation::open_directory),
            );
            return;
        };
        if desktop.sidebar.batch_menu(desktop, id, self.x, self.y) {
            return;
        }
        let state = desktop.layout.borrow();
        let id = id.to_owned();
        let Some(workspace) = state.workspaces.iter().find(|w| w.id == id) else {
            if let Some(owner) = state
                .workspaces
                .iter()
                .find(|w| crate::coordinator::pane(w) == Some(&id))
                && !desktop.removing.borrow().contains_key(&owner.id)
            {
                let resume = crate::coordinator::resume_action(
                    desktop,
                    state.panes.iter().find(|p| p.id == id),
                );
                let close = SimpleAction::new("close-coordinator", None);
                close.connect_activate(glib::clone!(
                    #[weak]
                    desktop,
                    #[strong]
                    id,
                    move |_, _| desktop.pane_action(&id, "close_pane")
                ));
                self.coordinator(resume, close, tint::menu(desktop, &id, None, false));
            }
            return;
        };
        if desktop.removing.borrow().contains_key(&id) {
            return;
        }
        let capabilities = Capabilities {
            providers: ["claude", "codex"]
                .into_iter()
                .filter(|p| desktop.provider_enabled(p))
                .collect(),
            starting: desktop.pending_coordinators.borrow().contains(&id),
            regroup: desktop
                .sidebar
                .supports(jam_client::endpoint::of(&id), "worktree_regroup"),
            delete: desktop.deletion_enabled(),
        };
        let children: Vec<_> = state
            .workspaces
            .iter()
            .filter(|w| w.parent.as_ref() == Some(&id))
            .map(|w| w.id.clone())
            .collect();
        let source = workspace.clone();
        self.workspace(
            workspace,
            capabilities,
            tint::menu(desktop, &id, workspace.tint.as_deref(), false),
            glib::clone!(
                #[weak]
                desktop,
                move |command| match command {
                    Rename => desktop.sidebar.rename(&desktop, &id),
                    Add(provider) => crate::coordinator::start(&desktop, &id, provider),
                    NewTree => crate::creation::new_worktree(&desktop, id.clone()),
                    OpenTree => crate::creation::open_worktree(&desktop, id.clone()),
                    Move => crate::creation::move_worktree(&desktop, &source, children.clone()),
                    Promote => desktop.request(jam_core::Request::RegroupWorktree {
                        workspace: source.id.clone(),
                        from: source.parent.clone(),
                        children: children.clone(),
                        parent: None,
                    }),
                    Close => crate::removal::close(&desktop, &id),
                    Delete => crate::removal::delete(&desktop, &id, false),
                }
            ),
        );
    }
}
