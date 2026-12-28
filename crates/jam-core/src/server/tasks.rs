use super::*;
use crate::{
    agents::Agent,
    coordination::{
        Board,
        tasks::{Launch, Phase},
    },
};
use anyhow::ensure;
use serde_json::{Value, json};
use std::path::Path;

// Layout, the board and git cannot share an ACID transaction. Reserve their
// identities in SQLite first, then replay each side effect with those identities.
// Keep the server/layout lock out of provider preflight, git and inbox waits.
pub(super) static WRITER: Mutex<()> = Mutex::new(());

pub(super) fn handles(r: &Request) -> bool {
    matches!(
        r,
        Request::StartTask { .. }
            | Request::SwitchTaskWorker { .. }
            | Request::GetTask { .. }
            | Request::CompleteTask { .. }
            | Request::CancelTask { .. }
    )
}

pub(super) fn dispatch(server: &Arc<Mutex<Server>>, req: &Request) -> Result<Message> {
    let mut board = Board::open()?;
    if let Request::GetTask { task } = req {
        return Ok(Message::Task(view(server, &mut board, task)?));
    }
    let _admission = CoordinationAdmission::acquire(server)?;
    let _writer = WRITER.lock().unwrap();
    let request_id = match req {
        Request::StartTask { request_id, .. } | Request::SwitchTaskWorker { request_id, .. } => {
            request_id
        }
        Request::CompleteTask {
            task,
            caller,
            evidence,
        } => {
            return Ok(Message::Task(board.end_task(
                task,
                caller.as_deref(),
                Some(evidence),
            )?));
        }
        Request::CancelTask { task, caller } => {
            board.end_task(task, caller.as_deref(), None)?;
            let agents = board.agents()?;
            let mut s = server.lock().unwrap();
            for agent in &agents {
                if agent["stop_for_cancel"] == task.as_str()
                    && let Some(pane) = agent["pane"].as_str()
                {
                    stop_pane(&s, pane)?;
                }
            }
            s.agents = agents;
            drop(s);
            return Ok(Message::Task(view(server, &mut board, task)?));
        }
        _ => bail!("Invalid task operation"),
    };
    uuid::Uuid::parse_str(request_id).context("Expected a UUID request ID")?;
    let key = format!("task-request:{request_id}");
    let mut op = if let Some(mut op) = board.launch_receipt(&key)? {
        let mut replay = serde_json::to_value(req)?;
        // A CLI retry may have read the already-created run as its expected run.
        if let Request::SwitchTaskWorker { expected_run, .. } = &op.request
            && replay["SwitchTaskWorker"]["expected_run"] == op.run
        {
            replay["SwitchTaskWorker"]["expected_run"] = json!(expected_run);
        }
        ensure!(
            serde_json::to_value(&op.request)? == replay,
            "Request ID was used for a different operation"
        );
        let current = board.task_record(&op.task)?;
        ensure!(
            current["run"] == op.run,
            "This request belongs to a superseded run {}",
            op.run
        );
        if op.phase == Phase::Finished || current["transition"] != op.id {
            return Ok(Message::Task(view(server, &mut board, &op.task)?));
        }
        op.error = None;
        op
    } else {
        let (op, task) = plan(server, &board, req, key)?;
        preflight(
            &op.provider,
            if op.branch.is_some() {
                &op.source_path
            } else {
                &op.path
            },
        )?;
        board.reserve_launch(&op, task)?;
        op
    };
    execute(server, &mut board, &mut op)?;
    Ok(Message::Task(view(server, &mut board, &op.task)?))
}

fn view(server: &Mutex<Server>, board: &mut Board, id: &str) -> Result<Value> {
    let mut task = board.read_task(id)?;
    if let Some(pane) = task["pane"].as_str().map(str::to_owned) {
        let s = server.lock().unwrap();
        if let Some(handle) = s.panes.get(&pane) {
            let p = handle.info.lock().unwrap();
            if let Some(error) = &p.launch_error
                && task["state"] == "assigned"
            {
                task["handoff_error"] = json!(error);
                task["status"] = json!("handoff_failed");
            } else if p.exited && task["state"] == "assigned" {
                task["handoff_error"] =
                    json!("Worker exited. Inspect its pane or switch the task to continue.");
                task["status"] = json!("handoff_failed");
            }
        }
        if task["tab"].is_null() {
            task["tab"] = json!(
                s.state
                    .workspaces
                    .iter()
                    .flat_map(|w| &w.tabs)
                    .find(|tab| tab.root.contains(&pane))
                    .map(|t| &t.id)
            );
        }
    }
    Ok(task)
}

fn preflight(provider: &str, cwd: &str) -> Result<()> {
    ensure!(
        crate::config::agent_enabled(provider),
        "{provider} integration is disabled in Settings"
    );
    crate::shell::Environment::workspace(Path::new(cwd))?.executable(provider)?;
    Ok(())
}

fn plan(
    server: &Mutex<Server>,
    board: &Board,
    req: &Request,
    key: String,
) -> Result<(Launch, Value)> {
    let (mut task, workspace, provider, branch, caller, note) = match req {
        Request::StartTask {
            workspace,
            objective,
            provider,
            new_worktree,
            caller,
            independent_review,
            complex,
            review_of,
            ..
        } => {
            ensure!(
                !objective.trim().is_empty() && objective.len() <= 32768,
                "Supply a brief of 1–32768 bytes"
            );
            ensure!(
                review_of.is_none() || (!independent_review && !complex && new_worktree.is_none()),
                "Review in the original workspace without nested review"
            );
            let task = json!({"id":id(),"review_of":review_of,"objective":objective,"state":"pending","review_policy":if *independent_review {"independent"} else {"coordinator"}});
            (
                task,
                workspace.clone(),
                *provider,
                new_worktree.clone(),
                caller,
                None,
            )
        }
        Request::SwitchTaskWorker {
            task,
            provider,
            note,
            caller,
            expected_run,
            ..
        } => {
            let t = board.show_task(task)?;
            ensure!(
                t["owner"].as_str() == caller.as_deref(),
                "Only the task owner can switch its worker"
            );
            ensure!(
                t["transition"].is_null(),
                "Retry the original request ID to finish the pending handoff"
            );
            ensure!(t["run"] == *expected_run, "The current task run changed");
            ensure!(
                note.as_ref().is_none_or(|s| s.len() <= 8192),
                "Handoff note exceeds 8192 bytes"
            );
            let workspace = t["workspace"]
                .as_str()
                .context("Task has no assigned workspace")?
                .to_owned();
            let record = board.task_record(task)?;
            (
                record,
                workspace,
                Some(*provider),
                None,
                caller,
                note.clone(),
            )
        }
        _ => bail!("Invalid task launch"),
    };
    let w = {
        let s = server.lock().unwrap();
        s.state
            .workspaces
            .iter()
            .find(|w| w.id == workspace)
            .context("Workspace missing")?
            .clone()
    };
    let root = w.coordination_root();
    let starting = matches!(req, Request::StartTask { .. });
    if starting {
        if let Some(caller) = caller {
            let agent = board.get(caller)?;
            ensure!(
                agent["role"] == "coordinator"
                    && agent["root"] == root
                    && agent["closed"] != true
                    && agent["paused"] != true,
                "Caller must be an active coordinator in this team"
            );
        }
        task["owner"] = if let Some(reviewed) = task["review_of"].as_str() {
            let parent = board.task_record(reviewed)?;
            ensure!(
                parent["owner"].as_str() == caller.as_deref(),
                "Only the task owner can request independent review"
            );
            parent["owner"].clone()
        } else {
            let agents = board.agents()?;
            let nearest = [workspace.as_str(), root].into_iter().find_map(|target| {
                agents.iter().find(|a| {
                    a["workspace"] == target && a["role"] == "coordinator" && a["closed"] != true
                })
            });
            json!(nearest.and_then(|a| a["id"].as_str()).or(caller.as_deref()))
        };
        task["root"] = json!(root);
    }
    let parent = task["owner"].as_str().map(|id| board.get(id)).transpose()?;
    if let Some(owner) = &parent {
        ensure!(
            owner["closed"] != true
                && owner["paused"] != true
                && crate::config::agent_enabled(owner["provider"].as_str().unwrap_or("")),
            "Task owner must be an active coordinator with an enabled provider"
        );
    }
    let provider = provider
        .or_else(|| {
            parent
                .as_ref()?
                .get("provider")?
                .as_str()
                .and_then(Agent::from_program)
        })
        .context("Specify --provider when starting a user-owned task")?
        .name();
    let old = task["assignee"]
        .as_str()
        .map(|id| board.get(id))
        .transpose()?;
    if let Some(a) = &old {
        ensure!(
            a["verified_launch"] == true
                && !crate::coordination::shell_launched(a)
                && a["role"]
                    .as_str()
                    .is_some_and(crate::coordination::is_worker_role),
            "Task worker must be an explicitly identified managed worker"
        );
    }
    let sender = caller.as_deref().map(|id| board.get(id)).transpose()?;
    let source = old.as_ref().or(sender.as_ref());
    let permissions = if matches!(req, Request::StartTask { yolo: true, .. }) {
        AgentPermissions::authorize_full_access(sender.as_ref())?;
        AgentPermissions::FullAccess
    } else {
        source
            .map(|a| AgentPermissions::for_task(a, provider))
            .transpose()?
            .unwrap_or_else(|| {
                if provider == "claude" {
                    AgentPermissions::Claude {
                        mode: "default".into(),
                    }
                } else {
                    AgentPermissions::Codex {
                        sandbox: None,
                        approval: None,
                    }
                }
            })
    };
    let previous = old
        .as_ref()
        .and_then(|a| a["id"].as_str())
        .map(str::to_owned);
    let old_pane = old
        .as_ref()
        .and_then(|a| a["pane"].as_str())
        .map(str::to_owned);
    let tab = old_pane
        .as_ref()
        .and_then(|p| w.tabs.iter().find(|t| t.root.contains(p)))
        .map(|t| t.id.clone())
        .or_else(|| task["tab"].as_str().map(str::to_owned))
        .unwrap_or_else(id);
    if let Some(pane) = &old_pane {
        let s = server.lock().unwrap();
        ensure!(
            !s.state.workspaces.iter().any(|other| other.id != workspace
                && other.tabs.iter().any(|tab| tab.root.contains(pane))),
            "The worker pane moved outside its task workspace"
        );
    }
    let path = if let Some(branch) = &branch {
        let repo = crate::worktree::inspect(Path::new(&w.path))?;
        crate::worktree::validate_task_checkout(Path::new(&w.path), &repo, branch)?;
        let target = crate::worktree::checkout_target(&repo, branch, None)?;
        ensure!(
            !target.try_exists()?,
            "Checkout already exists. Select its existing workspace"
        );
        target.to_str().context("Invalid checkout path")?.to_owned()
    } else {
        old.as_ref()
            .and_then(|a| a["path"].as_str())
            .or(task["path"].as_str())
            .unwrap_or(&w.path)
            .to_owned()
    };
    let target_workspace = if branch.is_some() {
        id()
    } else {
        workspace.clone()
    };
    let peer = sender.as_ref().is_some_and(|a| a["provider"] == "claude") && provider == "claude";
    let progress = old_pane
        .as_ref()
        .and_then(|p| {
            let s = server.lock().unwrap();
            let info = s
                .panes
                .get(p)
                .map(|h| h.info.lock().unwrap().clone())
                .or_else(|| s.state.panes.iter().find(|pane| pane.id == *p).cloned())?;
            Some(
                json!({"steps":info.progress,"reports":info.reports})
                    .to_string()
                    .chars()
                    .take(2000)
                    .collect(),
            )
        })
        .unwrap_or_default();
    let op = Launch {
        title: task["objective"]
            .as_str()
            .unwrap_or("Task")
            .trim()
            .lines()
            .next()
            .unwrap_or("Task")
            .chars()
            .take(48)
            .collect(),
        progress,
        id: key,
        task: task["id"].as_str().unwrap().into(),
        run: id(),
        pane: id(),
        tab,
        source_workspace: workspace,
        workspace: target_workspace,
        path,
        source_path: w.path,
        branch,
        previous,
        old_pane,
        provider: provider.into(),
        permissions,
        complex: matches!(req, Request::StartTask { complex: true, .. })
            || old.as_ref().is_some_and(|a| a["complex"] == true),
        config_directory: source
            .filter(|a| a["provider"] == provider)
            .and_then(|a| a["config_directory"].as_str())
            .map(str::to_owned),
        note,
        peer,
        request: req.clone(),
        phase: Phase::Prepared,
        error: None,
    };
    Ok((op, task))
}

fn execute(server: &Arc<Mutex<Server>>, board: &mut Board, op: &mut Launch) -> Result<()> {
    let result = drive(server, board, op);
    board.finish_launch(op, result.as_ref().err().map(|e| format!("{e:#}")))?;
    // The durable failed state includes the task/run IDs even on a partial start.
    Ok(())
}

fn ensure_checkout(server: &Arc<Mutex<Server>>, op: &Launch, branch: &str) -> Result<()> {
    let _git = GIT_LOCK.lock().unwrap();
    let path = Path::new(&op.path);
    if !path.try_exists()? {
        crate::worktree::create(
            Path::new(&op.source_path),
            branch,
            "HEAD",
            Some(&op.path),
            None,
        )?;
    }
    let canonical = path.canonicalize()?;
    let identity =
        crate::worktree::identify(&canonical).context("Task worktree is no longer available")?;
    let source = crate::worktree::inspect(Path::new(&op.source_path))?;
    ensure!(
        identity.linked_root
            && identity.branch == branch
            && identity.repository == source.common_dir,
        "Existing checkout does not match the reserved task worktree"
    );
    let mut s = server.lock().unwrap();
    if s.state.workspaces.iter().all(|w| w.id != op.workspace) {
        ensure!(
            !s.state.workspaces.iter().any(|w| Path::new(&w.path)
                .canonicalize()
                .is_ok_and(|p| p == canonical)),
            "Checkout already belongs to another workspace"
        );
        insert_workspace(
            &mut s,
            op.workspace.clone(),
            Some(&op.source_workspace),
            op.path.clone(),
            op.title.clone(),
            Some(identity),
        )?;
        s.state.revision += 1;
        save(&mut s)?;
    }
    Ok(())
}

fn drive(server: &Arc<Mutex<Server>>, board: &mut Board, op: &mut Launch) -> Result<()> {
    if let Some(branch) = &op.branch {
        ensure_checkout(server, op, branch)?;
    }
    if op.phase == Phase::Prepared {
        if let Some(pane) = op.old_pane.clone() {
            let mut s = server.lock().unwrap();
            reconcile_placement(&s, board, op)?;
            stop_pane(&s, &pane)?;
            s.change_handle(pane.clone(), None);
        }
        // A surviving provider can outlive a disconnected PTY after a daemon
        // crash. The run lease also covers this case before admitting a writer.
        let _retired = op
            .previous
            .as_deref()
            .map(crate::recovery::lease)
            .transpose()?;
        let task = board.task_record(&op.task)?;
        let status = checkout_status(&op.path);
        let review = if let Some(reviewed) = task["review_of"].as_str() {
            let parent = board.task_record(reviewed)?;
            let evidence: String = parent["result"]
                .as_str()
                .unwrap_or("")
                .chars()
                .take(1000)
                .collect();
            format!("Review task {reviewed}. Submitted evidence: {evidence}")
        } else {
            format!(
                "Review policy: {}",
                task["review_policy"].as_str().unwrap_or("independent")
            )
        };
        let handoff = format!(
            "Task {}: {}\nWorkspace: {}\n{}\nRecorded progress: {}\nCheckout status: {}\nHandoff note: {}\nAcknowledge this assignment, inspect the existing checkout and report evidence with jam coordinate result.",
            op.task,
            task["objective"].as_str().unwrap_or(""),
            op.path,
            review,
            op.progress,
            status,
            op.note.as_deref().unwrap_or("")
        );
        board.register_task_run(op, &handoff)?;
    }
    let task = board.task_record(&op.task)?;
    let role = if task["review_of"].is_string() {
        "reviewer"
    } else {
        "worker"
    };
    let mut s = server.lock().unwrap();
    reconcile_placement(&s, board, op)?;
    let w = s
        .state
        .workspaces
        .iter_mut()
        .find(|w| w.id == op.workspace)
        .context("Task workspace was closed")?;
    if let Some(tab) = w.tabs.iter_mut().find(|t| t.id == op.tab) {
        if !tab.root.contains(&op.pane) {
            let old = op
                .old_pane
                .as_deref()
                .context("Reserved task tab already occupied")?;
            if !replace_leaf(&mut tab.root, old, &op.pane) {
                // The old leaf was explicitly closed. Keep its surviving siblings
                // and restore the worker in their original tab.
                let surviving = std::mem::replace(&mut tab.root, Node::Empty);
                tab.root = match surviving {
                    Node::Empty => Node::Leaf(op.pane.clone()),
                    other => Node::Split {
                        vertical: false,
                        ratio: 0.5,
                        a: Box::new(other),
                        b: Box::new(Node::Leaf(op.pane.clone())),
                    },
                };
            }
        }
    } else {
        w.tabs.push(Tab {
            id: op.tab.clone(),
            name: op.title.clone(),
            root: Node::Leaf(op.pane.clone()),
            tint: None,
            agent_role: Some(role.into()),
        });
    }
    if w.active_pane == op.old_pane {
        w.active_pane = Some(op.pane.clone());
    }
    if let Some(old) = &op.old_pane {
        s.state.panes.retain(|p| p.id != *old);
    }
    if !s.state.panes.iter().any(|p| p.id == op.pane) {
        s.state.panes.push(Pane {
            id: op.pane.clone(),
            workspace: op.workspace.clone(),
            cwd: op.path.clone(),
            title: "Worker".into(),
            status: "starting".into(),
            exited: true,
            session_generation: None,
            launch_error: None,
            agent_provider: None,
            agent_source: None,
            agent_role: Some(role.into()),
            agent_resume: None,
            reports: vec![],
            progress: vec![],
            links: vec![],
        });
    }
    s.agents = board.agents()?;
    s.state.revision += 1;
    save(&mut s)?;
    request(
        &mut s,
        Request::Restart {
            pane: op.pane.clone(),
        },
    )?;
    Ok(())
}

fn checkout_status(path: &str) -> String {
    use std::{
        io::Read,
        process::{Command, Stdio},
    };
    let Ok(mut git) = Command::new("git")
        .args([
            "--no-optional-locks",
            "-C",
            path,
            "status",
            "--short",
            "--branch",
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
    else {
        return "Git status unavailable".into();
    };
    let mut output = Vec::new();
    let read = git
        .stdout
        .take()
        .unwrap()
        .take(8193)
        .read_to_end(&mut output);
    if output.len() > 8192 {
        let _ = git.kill();
        let _ = git.wait();
        return format!(
            "{}\n[status truncated]",
            String::from_utf8_lossy(&output[..8192])
        );
    }
    if git.wait().is_ok_and(|s| s.success()) && read.is_ok() {
        String::from_utf8_lossy(&output).into_owned()
    } else {
        "Git status unavailable".into()
    }
}

fn reconcile_placement(s: &Server, board: &Board, op: &mut Launch) -> Result<()> {
    for workspace in &s.state.workspaces {
        if let Some(tab) = workspace.tabs.iter().find(|t| {
            t.root.contains(&op.pane) || op.old_pane.as_ref().is_some_and(|p| t.root.contains(p))
        }) {
            ensure!(
                workspace.id == op.workspace,
                "Worker pane moved outside its task workspace"
            );
            if tab.id != op.tab {
                board.move_launch_tab(op, &tab.id)?;
            }
            break;
        }
    }
    Ok(())
}

fn replace_leaf(node: &mut Node, old: &str, new: &str) -> bool {
    match node {
        Node::Leaf(p) if p == old => {
            *p = new.into();
            true
        }
        Node::Split { a, b, .. } => replace_leaf(a, old, new) || replace_leaf(b, old, new),
        _ => false,
    }
}

pub(super) fn recover(server: &Arc<Mutex<Server>>) -> bool {
    let result = (|| -> Result<()> {
        let _admission = CoordinationAdmission::acquire(server)?;
        let _writer = WRITER.lock().unwrap();
        let mut board = Board::open()?;
        for mut op in board.pending_launches()? {
            execute(server, &mut board, &mut op)?;
        }
        Ok(())
    })();
    if let Err(e) = result {
        jam_log::warn!("Could not reconcile task launches: {e:#}");
        return false;
    }
    true
}
