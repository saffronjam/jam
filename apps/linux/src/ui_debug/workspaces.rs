use super::{Dialog, REMOTE, Scene};
use crate::sidebar::context::{Capabilities, Command, Menu};
use gtk::{gio::SimpleAction, glib, prelude::*};
use std::rc::Rc;

impl Scene {
    pub(super) fn sample_state(&self, pane: jam_core::Pane) -> jam_core::State {
        let mut state = self.options.get().state(pane);
        for workspace in &mut state.workspaces {
            if let Some(name) = self.names.borrow().get(&workspace.id) {
                workspace.name.clone_from(name);
            }
            if let Some(parent) = self.parents.borrow().get(&workspace.id) {
                workspace.parent.clone_from(parent);
            }
        }
        state
    }

    pub(super) fn bind_workspace_menu(self: &Rc<Self>) {
        self.sidebar
            .sample_tints
            .get_or_init(|| crate::tint::Tints::in_memory(&self.sidebar.view.display()));
        self.sidebar.on_context(glib::clone!(
            #[weak(rename_to=scene)]
            self,
            move |menu, id| scene.workspace_menu(menu, id)
        ));
    }

    fn workspace_menu(self: &Rc<Self>, menu: Menu<'_>, id: Option<&str>) {
        use Command::*;
        let options = self.options.get();
        let action = |name, dialog| {
            let item = SimpleAction::new(name, None);
            item.connect_activate(glib::clone!(
                #[weak(rename_to=scene)]
                self,
                move |_, _| scene.show(dialog)
            ));
            item
        };
        let Some(id) = id.filter(|id| !id.starts_with("machine:")) else {
            let endpoint = id.and_then(|id| id.strip_prefix("machine:")).unwrap_or(
                if options.tree == "release" {
                    REMOTE
                } else {
                    ""
                },
            );
            let new = action("new-workspace", Dialog::Workspace);
            let open = action("open-workspace", Dialog::Folder);
            new.set_enabled(self.sidebar.connected(endpoint));
            open.set_enabled(new.is_enabled());
            menu.background(new, open);
            return;
        };
        let id = id.to_owned();
        let Some(tints) = self.sidebar.sample_tints.get() else {
            return;
        };
        let tint = crate::tint::color_menu(
            self.sidebar.view.upcast_ref(),
            tints.value(&id, None),
            false,
            true,
            glib::clone!(
                #[weak(rename_to=scene)]
                self,
                #[strong]
                id,
                move |color| {
                    if let Some(tints) = scene.sidebar.sample_tints.get() {
                        tints.set_sample(&id, color);
                        scene.render();
                    }
                }
            ),
        );
        let state = self.sample_state(options.pane());
        if id == "coordinator" {
            let resume = SimpleAction::new("resume", None);
            resume.set_enabled(
                options.tree == "Coordinator"
                    && matches!(options.status, "Stopped" | "Recovery paused"),
            );
            resume.connect_activate(glib::clone!(
                #[weak(rename_to=scene)]
                self,
                move |_, _| scene.change(|o| o.status = "Working")
            ));
            menu.coordinator(
                resume,
                action("close-coordinator", Dialog::CloseCoordinator),
                tint,
            );
            return;
        }
        let Some(workspace) = state.workspaces.iter().find(|w| w.id == id) else {
            return;
        };
        let capabilities = Capabilities {
            providers: if id == "jam" {
                vec!["claude", "codex"]
            } else {
                vec![]
            },
            starting: false,
            regroup: true,
            delete: true,
        };
        let group = workspace.parent.is_none();
        let target = workspace.clone();
        menu.workspace(
            workspace,
            capabilities,
            tint,
            glib::clone!(
                #[weak(rename_to=scene)]
                self,
                move |cmd| match cmd {
                    Rename => {
                        let _ = scene
                            .sidebar
                            .view
                            .activate_action("debug.rename_workspace", Some(&id.to_variant()));
                    }
                    Add(provider) => {
                        scene.change(|o| o.tree = "Coordinator");
                        scene.change(|o| {
                            o.agent = if provider == "codex" {
                                "Codex"
                            } else {
                                "Claude"
                            }
                        });
                    }
                    NewTree => scene.show(Dialog::Worktree),
                    OpenTree => scene.show(Dialog::OpenTree),
                    Move => scene.present(Dialog::Move, Some(&target)),
                    Promote => {
                        scene.parents.borrow_mut().insert(id.clone(), None);
                        scene.render();
                    }
                    Close => scene.present(
                        if group {
                            Dialog::CloseGroup
                        } else {
                            Dialog::CloseWorkspace
                        },
                        Some(&target)
                    ),
                    Delete => scene.present(Dialog::Delete, Some(&target)),
                }
            ),
        );
    }
}
