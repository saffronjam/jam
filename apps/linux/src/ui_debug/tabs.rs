//! The regular tab strip, with a disposable layout in place of session requests.
use super::{Options, Scene};
use crate::tabs::{self, Action};
use gtk::{gio, glib, prelude::*};
use jam_core::{Node, State, Tab};
use std::{cell::RefCell, collections::HashMap, rc::Rc};

struct Page {
    id: String,
    name: String,
    pane: Options,
}
struct Group {
    pages: Vec<Page>,
    selected: usize,
}

impl Group {
    fn new(options: Options) -> Self {
        Self {
            pages: vec![Page {
                id: options.selected().into(),
                name: if options.tree == "release" {
                    "release"
                } else {
                    "Development"
                }
                .into(),
                pane: options,
            }],
            selected: 0,
        }
    }

    fn close(&mut self, i: usize) {
        if self.pages.len() <= 1 {
            return;
        }
        self.pages.remove(i);
        if self.selected > i || self.selected == self.pages.len() {
            self.selected -= 1;
        }
    }

    fn active(&self) -> Options {
        self.pages[self.selected].pane
    }
}

impl Options {
    fn restore_pane(&mut self, saved: Self) {
        self.agent = saved.agent;
        self.status = saved.status;
        self.progress = saved.progress;
        self.percent = saved.percent;
        self.links = saved.links;
        self.split = saved.split;
        self.second_focused = saved.second_focused;
        self.vertical = saved.vertical;
    }
}

pub(super) struct Tabs {
    pub strip: tabs::Strip,
    groups: RefCell<HashMap<&'static str, Group>>,
    buttons: RefCell<Vec<(String, String, gtk::Button)>>,
}
impl Tabs {
    pub fn new() -> Self {
        let strip = tabs::Strip::new();
        strip.scroll.set_min_content_width(58);
        Self {
            strip,
            groups: Default::default(),
            buttons: Default::default(),
        }
    }
    pub fn reset(&self) {
        self.groups.borrow_mut().clear();
    }
    pub fn switch_tree(&self, old: Options, next: &mut Options) {
        if old.tree == next.tree {
            return;
        }
        let saved = self.groups.borrow().get(next.tree).map(Group::active);
        next.restore_pane(saved.unwrap_or_else(|| Options::for_tree(next.tree)));
    }
    #[cfg(test)]
    pub fn first_button(&self) -> gtk::Button {
        self.buttons.borrow()[0].2.clone()
    }
    #[cfg(test)]
    pub fn indicator(&self) -> gtk::Stack {
        self.first_button()
            .child()
            .unwrap()
            .first_child()
            .and_downcast::<gtk::Revealer>()
            .unwrap()
            .child()
            .and_downcast()
            .unwrap()
    }
    #[cfg(test)]
    pub fn active_name(&self) -> String {
        self.buttons
            .borrow()
            .iter()
            .find(|(_, _, b)| b.has_css_class("raised"))
            .unwrap()
            .1
            .clone()
    }
}

impl Scene {
    pub(super) fn bind_tabs(self: &Rc<Self>, actions: &gio::SimpleActionGroup) {
        let add = gio::SimpleAction::new("new_tab", None);
        add.connect_activate(glib::clone!(
            #[weak(rename_to=scene)]
            self,
            move |_, _| {
                scene.edit_tabs(|group| {
                    let name = tabs::next_name(group.pages.iter().map(|p| p.name.as_str()));
                    group.selected = group.pages.len();
                    group.pages.push(Page {
                        name,
                        id: jam_core::id(),
                        pane: Options {
                            agent: "Shell",
                            status: "Idle",
                            progress: "Hidden",
                            links: 0,
                            split: false,
                            second_focused: false,
                            ..scene.options.get()
                        },
                    });
                });
            }
        ));
        actions.add_action(&add);
        self.tabs
            .strip
            .scroll
            .hadjustment()
            .connect_changed(glib::clone!(
                #[weak(rename_to=scene)]
                self,
                move |_| {
                    glib::idle_add_local_once(move || {
                        if let Some((_, _, button)) = scene
                            .tabs
                            .buttons
                            .borrow()
                            .iter()
                            .find(|(_, _, b)| b.has_css_class("raised"))
                        {
                            tabs::reveal(button, &scene.tabs.strip.row);
                        }
                    });
                }
            ));
    }
    pub(super) fn close_sample_pane(self: &Rc<Self>) {
        if self.options.get().split {
            self.change(|o| o.split = false);
        } else {
            self.edit_tabs(|group| group.close(group.selected));
        }
    }

    fn edit_tabs(self: &Rc<Self>, edit: impl FnOnce(&mut Group)) {
        let mut options = self.options.get();
        let mut groups = self.tabs.groups.borrow_mut();
        let Some(group) = groups.get_mut(options.tree) else {
            return;
        };
        edit(group);
        options.restore_pane(group.active());
        drop(groups);
        self.show(super::Dialog::None);
        if options == self.options.get() {
            self.render();
        } else {
            self.change(|o| *o = options);
        }
    }
    pub(super) fn sync_tabs(self: &Rc<Self>, state: &mut State) {
        let o = self.options.get();
        let strip = &self.tabs.strip;
        strip.page.set_visible(o.tree != "Coordinator");
        let mut groups = self.tabs.groups.borrow_mut();
        if o.tree != "Coordinator" {
            let group = groups.entry(o.tree).or_insert_with(|| Group::new(o));
            group.pages[group.selected].pane = o;
        }
        let mut focus = HashMap::new();
        for workspace in &mut state.workspaces {
            let Some(group) = groups
                .values()
                .find(|g| g.pages[0].pane.selected() == workspace.id)
            else {
                continue;
            };
            state.panes.retain(|p| {
                p.workspace != workspace.id || p.agent_role.as_deref() == Some("coordinator")
            });
            workspace.tabs.clear();
            for (index, page) in group.pages.iter().enumerate() {
                let mut pane = page.pane.pane();
                pane.id.clone_from(&page.id);
                state.panes.push(pane);
                let mut focused = page.id.clone();
                let mut root = Node::Leaf(page.id.clone());
                if page.pane.split {
                    let shell = page.pane.split_shell(&page.id);
                    if page.pane.second_focused {
                        focused.clone_from(&shell.id);
                    }
                    root = Node::Split {
                        vertical: page.pane.vertical,
                        ratio: 0.5,
                        a: Box::new(root),
                        b: Box::new(Node::Leaf(shell.id.clone())),
                    };
                    state.panes.push(shell);
                }
                if index == group.selected {
                    workspace.active_pane = Some(focused.clone());
                }
                focus.insert(page.id.as_str(), focused);
                workspace.tabs.push(Tab {
                    id: page.id.clone(),
                    name: page.name.clone(),
                    root,
                    agent_role: None,
                    tint: None,
                });
            }
        }
        let Some(workspace) = state.workspaces.iter().find(|w| w.id == o.selected()) else {
            return;
        };
        let mut buttons = self.tabs.buttons.borrow_mut();
        let switching = !buttons
            .iter()
            .any(|(id, _, _)| workspace.tabs.iter().any(|t| t.id == *id));
        buttons.retain(|(id, _, button)| {
            if workspace.tabs.iter().any(|t| t.id == *id) {
                return true;
            }
            if let Some(slot) = button
                .ancestor(gtk::Revealer::static_type())
                .and_downcast::<gtk::Revealer>()
            {
                if switching {
                    strip.row.remove(&slot);
                } else {
                    crate::chip::retire(&strip.row, slot);
                }
            }
            false
        });
        for (i, tab) in workspace.tabs.iter().enumerate() {
            if buttons.len() == i {
                let button = tabs::mount(&strip.row, &tab.name, !switching);
                let id = tab.id.clone();
                tabs::bind_actions(
                    &button,
                    glib::clone!(
                        #[weak(rename_to=scene)]
                        self,
                        move |action| scene.edit_tabs(|group| {
                            let Some(i) = group.pages.iter().position(|p| p.id == id) else {
                                return;
                            };
                            match action {
                                Action::Select => group.selected = i,
                                Action::Rename(Some(name), _) => group.pages[i].name = name.into(),
                                Action::Close => group.close(i),
                                _ => {}
                            }
                        })
                    ),
                    || None,
                );
                buttons.push((tab.id.clone(), tab.name.clone(), button));
            }
            let (_, name, button) = &mut buttons[i];
            tabs::update(
                &strip.row,
                button,
                name,
                tab,
                workspace
                    .active_pane
                    .as_deref()
                    .is_some_and(|id| tab.root.contains(id)),
                state,
                focus.get(tab.id.as_str()).map(String::as_str),
            );
        }
    }
}
