use super::Sidebar;
use crate::{session::Selection, window::Desktop};
use gtk::{gdk, gio, glib, prelude::*};
use jam_core::{Request, Workspace};
use std::{collections::HashSet, rc::Rc};

fn extend(ids: &mut HashSet<String>, visible: &[String], current: &str, id: &str, range: bool) {
    let Some(end) = visible.iter().position(|v| v == id) else {
        return;
    };
    let Some(start) = visible.iter().position(|v| v == current) else {
        *ids = HashSet::from([id.into()]);
        return;
    };
    ids.insert(current.into());
    if range {
        *ids = visible[start.min(end)..=start.max(end)]
            .iter()
            .cloned()
            .collect();
    } else if ids.contains(id) {
        if ids.len() > 1 {
            ids.remove(id);
        }
    } else {
        ids.insert(id.into());
    }
}

impl Sidebar {
    fn visible_workspaces(&self) -> Vec<String> {
        self.rows
            .borrow()
            .iter()
            .filter(|row| {
                !row.coordinator
                    && !row.id.starts_with("machine:")
                    && !row.id.starts_with("repository:")
                    && self.connected(jam_client::endpoint::of(&row.id))
            })
            .map(|row| row.id.clone())
            .collect()
    }

    pub(super) fn sync_selection(&self, selected: &str) {
        let visible = self.visible_workspaces();
        let mut ids = self.selection.borrow_mut();
        ids.retain(|id| visible.contains(id));
        if !ids.contains(selected) {
            ids.clear();
            if visible.iter().any(|id| id == selected) {
                ids.insert(selected.into());
            }
        }
        for row in (0..).map_while(|i| self.list.row_at_index(i)) {
            let name = row.widget_name();
            let wanted = name == selected || ids.contains(name.as_str());
            if wanted != row.is_selected() {
                if wanted {
                    self.list.select_row(Some(&row));
                } else {
                    self.list.unselect_row(&row);
                }
            }
        }
    }

    pub(super) fn install_selection(&self, desktop: &Rc<Desktop>) {
        let click = gtk::GestureClick::new();
        click.set_button(1);
        click.set_propagation_phase(gtk::PropagationPhase::Capture);
        click.connect_pressed(glib::clone!(
            #[weak]
            desktop,
            move |gesture, _, x, y| {
                let sidebar = &desktop.sidebar;
                let flags = gesture.current_event_state();
                let range = flags.contains(gdk::ModifierType::SHIFT_MASK);
                if !range && !flags.contains(gdk::ModifierType::CONTROL_MASK) {
                    return;
                }
                if sidebar
                    .list
                    .pick(x, y, gtk::PickFlags::DEFAULT)
                    .is_some_and(|widget| {
                        crate::rename::editor_at(&widget).is_some()
                            || widget.is::<gtk::Button>()
                            || widget.ancestor(gtk::Button::static_type()).is_some()
                    })
                {
                    return;
                }
                let Some(row) = sidebar.list.row_at_y(y as i32) else {
                    return;
                };
                let visible = sidebar.visible_workspaces();
                let id = row.widget_name().to_string();
                if !visible.contains(&id) {
                    return;
                }
                gesture.set_state(gtk::EventSequenceState::Claimed);
                let current = sidebar.last_selected.borrow().clone();
                let mut ids = sidebar.selection.borrow_mut();
                extend(&mut ids, &visible, &current, &id, range);
                let next = (!ids.contains(&current))
                    .then(|| visible.into_iter().find(|id| ids.contains(id)))
                    .flatten();
                drop(ids);
                if let Some(next) = next {
                    desktop.select(Selection::Workspace(next));
                } else {
                    sidebar.sync_selection(&current);
                }
            }
        ));
        self.list.add_controller(click);
    }

    pub(super) fn batch_menu(&self, desktop: &Rc<Desktop>, id: &str, x: f64, y: f64) -> bool {
        let selected = self.selection.borrow();
        if selected.len() < 2 || !selected.contains(id) {
            return false;
        }
        let state = desktop.layout.borrow();
        let targets = state
            .workspaces
            .iter()
            .filter(|w| selected.contains(&w.id))
            .cloned()
            .collect::<Vec<_>>();
        if targets.len() != selected.len() {
            return true;
        }
        drop(state);
        let batch = Batch { targets };
        if !batch.valid(desktop) {
            return true;
        }
        let mut items = vec![];
        let mut providers = vec![];
        if batch.can_coordinate(desktop) {
            for (provider, name) in [("claude", "Claude"), ("codex", "Codex")] {
                if desktop.provider_enabled(provider) {
                    providers.push((
                        name,
                        batch.action(desktop, move |desktop, batch| {
                            if batch.can_coordinate(desktop) && desktop.provider_enabled(provider) {
                                for w in &batch.targets {
                                    crate::coordinator::start(desktop, &w.id, provider);
                                }
                            }
                        }),
                    ));
                }
            }
            if !providers.is_empty() {
                items.push((
                    "Add Coordinator",
                    gio::SimpleAction::new("add_coordinator", None),
                ));
            }
        }
        if batch.can_move(desktop) {
            if desktop
                .layout
                .borrow()
                .workspaces
                .iter()
                .any(|w| batch.destination(desktop, w))
            {
                items.push((
                    "Move to Workspace…",
                    batch.action(desktop, |desktop, batch| {
                        crate::creation::move_batch(desktop, batch.clone());
                    }),
                ));
            }
            if batch.targets.iter().all(|w| w.parent.is_some()) {
                items.push((
                    "Convert to Workspaces",
                    batch.action(desktop, |desktop, batch| {
                        batch.regroup(desktop, None);
                    }),
                ));
            }
        }
        let mut removal = vec![];
        for (deleting, label) in [(false, "Close Workspaces…"), (true, "Delete Checkouts…")] {
            if batch.can_remove(desktop, deleting) {
                removal.push((
                    label,
                    batch.action(desktop, move |desktop, batch| {
                        crate::removal::confirm_batch(desktop, batch.clone(), deleting);
                    }),
                ));
            }
        }
        crate::menu::popup_with_providers(
            &self.list,
            x,
            y,
            &[&items, &removal],
            &providers,
            Some(crate::tint::batch_menu(desktop, batch)),
        );
        true
    }
}

#[derive(Clone)]
pub(crate) struct Batch {
    pub targets: Vec<Workspace>,
}

impl Batch {
    pub fn valid(&self, desktop: &Desktop) -> bool {
        let state = desktop.layout.borrow();
        self.targets.iter().all(|w| {
            desktop.sidebar.connected(jam_client::endpoint::of(&w.id))
                && !desktop.removing.borrow().contains_key(&w.id)
                && state
                    .workspaces
                    .iter()
                    .any(|now| now.id == w.id && now.path == w.path && now.parent == w.parent)
        })
    }

    fn action(
        &self,
        desktop: &Rc<Desktop>,
        run: impl Fn(&Rc<Desktop>, &Self) + 'static,
    ) -> gio::SimpleAction {
        let action = gio::SimpleAction::new("batch", None);
        let batch = self.clone();
        action.connect_activate(glib::clone!(
            #[weak] desktop,
            move |_, _| {
                if batch.valid(&desktop) { run(&desktop, &batch); }
                else { desktop.error("The selected workspaces changed or became unavailable. Review the selection and try again."); }
            }
        ));
        action
    }

    fn can_coordinate(&self, desktop: &Desktop) -> bool {
        let state = desktop.layout.borrow();
        self.targets.iter().all(|w| {
            w.parent.is_none()
                && !desktop.pending_coordinators.borrow().contains(&w.id)
                && state
                    .workspaces
                    .iter()
                    .any(|now| now.id == w.id && now.coordinator.is_none())
                && desktop
                    .sidebar
                    .supports(jam_client::endpoint::of(&w.id), "coordination_v1")
        })
    }

    pub fn can_remove(&self, desktop: &Desktop, deleting: bool) -> bool {
        let state = desktop.layout.borrow();
        let host = jam_client::endpoint::of;
        self.targets.iter().all(|w| {
            if deleting {
                desktop.deletion_enabled()
                    && w.parent.is_some()
                    && w.main_path.as_ref() != Some(&w.path)
                    && !state.workspaces.iter().any(|other| {
                        other.parent.as_ref() == Some(&w.id)
                            || (other.id != w.id
                                && other.path == w.path
                                && host(&other.id) == host(&w.id))
                    })
            } else {
                state
                    .workspaces
                    .iter()
                    .filter(|other| other.parent.as_ref() == Some(&w.id))
                    .all(|child| self.targets.iter().any(|selected| selected.id == child.id))
            }
        })
    }

    fn can_move(&self, desktop: &Desktop) -> bool {
        let state = desktop.layout.borrow();
        self.targets.iter().all(|w| {
            w.linked_checkout
                && desktop
                    .sidebar
                    .supports(jam_client::endpoint::of(&w.id), "worktree_regroup")
                && !state
                    .workspaces
                    .iter()
                    .any(|other| other.parent.as_ref() == Some(&w.id))
        })
    }

    pub fn destination(&self, desktop: &Desktop, parent: &Workspace) -> bool {
        parent.parent.is_none()
            && !desktop.removing.borrow().contains_key(&parent.id)
            && self.targets.iter().all(|w| {
                w.id != parent.id
                    && w.parent.as_ref() != Some(&parent.id)
                    && jam_client::endpoint::of(&w.id) == jam_client::endpoint::of(&parent.id)
            })
    }

    pub fn regroup(&self, desktop: &Rc<Desktop>, parent: Option<String>) {
        if !self.valid(desktop)
            || !self.can_move(desktop)
            || parent.as_ref().is_some_and(|id| {
                !desktop
                    .layout
                    .borrow()
                    .workspaces
                    .iter()
                    .any(|w| &w.id == id && self.destination(desktop, w))
            })
        {
            desktop.error("The selected workspaces or destination changed.");
            return;
        }
        for w in &self.targets {
            desktop.request(Request::RegroupWorktree {
                workspace: w.id.clone(),
                from: w.parent.clone(),
                children: vec![],
                parent: parent.clone(),
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ranges_follow_visible_order_and_the_last_member_cannot_be_removed() {
        let visible = ["c", "b", "a", "z"].map(str::to_string);
        let mut selected = HashSet::new();
        extend(&mut selected, &visible, "a", "c", true);
        assert_eq!(selected, HashSet::from(["a", "b", "c"].map(str::to_owned)));
        for id in ["a", "c", "b"] {
            extend(&mut selected, &visible, "b", id, false);
        }
        assert_eq!(selected, HashSet::from(["b".into()]));
        extend(&mut selected, &visible, "b", "z", false);
        assert_eq!(selected, HashSet::from(["b".into(), "z".into()]));
    }
}
