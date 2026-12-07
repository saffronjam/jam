//! Resumable client-side workspace creation on a local or forwarded daemon socket.
use anyhow::{Context, Result, bail, ensure};
use jam_core::{Message, Request, State, call_at, id};
use std::{path::Path, time::Duration};

pub struct Creation {
    request: Request,
    proposed: String,
    incarnation: Option<String>,
    operation: Option<String>,
    result: Option<String>,
    rejected: bool,
}

impl Creation {
    pub fn new(request: Request) -> Self {
        Self {
            request,
            proposed: id(),
            incarnation: None,
            operation: None,
            result: None,
            rejected: false,
        }
    }

    pub fn proposed_id(&self) -> &str {
        &self.proposed
    }

    /// Keep this object after an error. Only a confirmed rejection permits a
    /// fresh submission. A lost reply resumes the same operation or receipt.
    pub fn run(&mut self, socket: &Path) -> Result<(State, String)> {
        let Message::HostInfo {
            incarnation, home, ..
        } = call_at(socket, Request::HostInfo)?
        else {
            bail!("Could not read server identity")
        };
        if let Request::NewWorkspace { path } = &mut self.request
            && path.is_empty()
        {
            *path = home;
        }
        if self
            .incarnation
            .as_ref()
            .is_some_and(|previous| previous != &incarnation)
        {
            let state = layout(socket)?;
            let target = self.result.as_ref().unwrap_or(&self.proposed);
            ensure!(
                state.workspaces.iter().any(|w| &w.id == target),
                "The server restarted. Check the workspace list before starting again."
            );
            return Ok((state, target.clone()));
        }
        if self.rejected {
            let state = layout(socket)?;
            if state.workspaces.iter().any(|w| w.id == self.proposed) {
                return Ok((state, self.proposed.clone()));
            }
            self.proposed = id();
            self.operation = None;
            self.incarnation = None;
            self.rejected = false;
        }
        if self.result.is_none() {
            let mut reply = if let Some(id) = &self.operation {
                call_at(socket, Request::Operation { id: id.clone() })?
            } else {
                let Message::Capabilities(caps) = call_at(socket, Request::Capabilities)? else {
                    bail!("Could not read server capabilities")
                };
                ensure!(
                    !matches!(
                        self.request,
                        Request::WorktreeCreate {
                            branch_mode: Some(_),
                            ..
                        }
                    ) || caps.iter().any(|cap| cap == "worktree_branch_modes"),
                    "Update this machine’s server to select a worktree branch mode."
                );
                let request = if caps.iter().any(|cap| cap == "workspace_creation_v1") {
                    Request::WorkspaceCreation {
                        id: self.proposed.clone(),
                        incarnation: incarnation.clone(),
                        request: Box::new(self.request.clone()),
                    }
                } else {
                    ensure!(
                        self.incarnation.is_none(),
                        "Could not confirm creation. Check the workspace list."
                    );
                    match &self.request {
                        Request::NewWorkspace { path }
                            if caps.iter().any(|c| c == "workspace_initial_tab") =>
                        {
                            Request::CreateWorkspaceWithTab {
                                location: jam_core::WorkspaceLocation::Directory {
                                    path: path.clone(),
                                    name: String::new(),
                                },
                                tab: jam_core::InitialTab::Terminal {
                                    name: Some("Tab 1".into()),
                                },
                            }
                        }
                        request => request.clone(),
                    }
                };
                self.incarnation = Some(incarnation);
                call_at(socket, request)?
            };
            loop {
                match reply {
                    Message::Operation {
                        id,
                        done,
                        workspace,
                        error,
                    } => {
                        self.operation = Some(id.clone());
                        if done {
                            if let Some(error) = error {
                                self.rejected = true;
                                bail!("{error}")
                            }
                            self.result = workspace;
                            break;
                        }
                        std::thread::sleep(Duration::from_millis(100));
                        reply = call_at(socket, Request::Operation { id })?;
                    }
                    Message::CreatedWorkspace { workspace, .. } => {
                        self.result = Some(workspace);
                        break;
                    }
                    Message::State(state) => {
                        let workspace = match &self.request {
                            Request::NewWorkspace { .. } => state.workspaces.last(),
                            Request::CreateWorkspace { path, .. }
                            | Request::WorktreeOpen { path, .. } => {
                                state.workspaces.iter().find(|w| w.path == *path)
                            }
                            _ => None,
                        }
                        .context("Could not confirm workspace creation")?;
                        let id = workspace.id.clone();
                        return Ok((state, id));
                    }
                    _ => bail!("Could not confirm workspace creation"),
                }
            }
        }
        let id = self
            .result
            .clone()
            .context("Could not confirm workspace creation")?;
        let state = layout(socket)?;
        ensure!(
            state.workspaces.iter().any(|w| w.id == id),
            "The workspace is no longer open"
        );
        Ok((state, id))
    }
}

fn layout(socket: &Path) -> Result<State> {
    match call_at(socket, Request::State)? {
        Message::State(state) => Ok(state),
        _ => bail!("Could not read workspace state"),
    }
}
