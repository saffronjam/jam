//! Evidence lives with each PTY generation. A shared application's socket or
//! inherited environment cannot identify the terminal displaying a thread.
mod process;
use super::{Handle, Server};
use crate::{
    coordination::{AgentSpec, Board},
    identity::{Caller, Kind},
    program_resume, protocol,
};
use anyhow::{Context, Result, ensure};
use process::{Hints, Origin, codex_executable};
use serde_json::{Value, json};
use std::{
    os::fd::{AsRawFd, BorrowedFd, OwnedFd},
    sync::{Arc, Mutex},
};

#[derive(Default)]
pub(super) struct Terminal {
    fd: Option<OwnedFd>,
    managed: Option<String>,
    record: Option<Attachment>,
    latest: u64,
    revision: u64,
    persisted: u64,
}

#[derive(Clone, PartialEq, Eq)]
struct Attachment {
    pid: i32,
    start: String,
    thread: String,
}

impl Terminal {
    pub fn open(&mut self, fd: i32, managed: Option<String>) -> Result<()> {
        self.fd = Some(unsafe { BorrowedFd::borrow_raw(fd) }.try_clone_to_owned()?);
        self.managed = managed;
        Ok(())
    }

    fn foreground(&self) -> Option<i32> {
        let group = unsafe { libc::tcgetpgrp(self.fd.as_ref()?.as_raw_fd()) };
        (group > 1).then_some(group)
    }
    fn owns(&self, pid: i32) -> bool {
        self.foreground()
            .is_some_and(|group| unsafe { libc::getpgid(pid) } == group)
    }
    fn live(&self) -> Option<&Attachment> {
        self.record.as_ref().filter(|r| {
            self.owns(r.pid) && protocol::process_start(r.pid).ok().as_ref() == Some(&r.start)
        })
    }

    pub fn expire(&mut self, exited: bool) {
        if self.record.is_some() && (exited || self.live().is_none()) {
            self.record = None;
            self.revision = self.revision.wrapping_add(1);
        }
    }

    pub fn report(&mut self, bytes: &[u8], token: &str) -> bool {
        if self.managed.is_some() {
            return false;
        }
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        let Some(report) = program_resume::decode(bytes, token, now) else {
            return false;
        };
        if report.time < self.latest || !self.owns(report.pid) {
            return false;
        }
        let Ok(start) = protocol::process_start(report.pid) else {
            return false;
        };
        let record = if let Some((exe, thread)) = report.resume {
            if !codex_executable(report.pid, &exe) {
                return false;
            }
            Some(Attachment {
                pid: report.pid,
                start,
                thread,
            })
        } else {
            if !self
                .record
                .as_ref()
                .is_some_and(|r| r.pid == report.pid && r.start == start)
            {
                return false;
            }
            None
        };
        self.latest = report.time;
        if self.record == record {
            return false;
        }
        self.record = record;
        self.revision = self.revision.wrapping_add(1);
        true
    }
}
fn base(handle: Option<&Handle>, kind: Kind) -> Caller {
    let mut caller = Caller {
        kind,
        machine: "local".into(),
        ..Default::default()
    };
    if let Some(h) = handle {
        let p = h.info.lock().unwrap();
        caller.pane = Some(p.id.clone());
        caller.workspace = Some(p.workspace.clone());
        caller.generation = p.session_generation.clone();
    }
    caller
}
fn agent(h: &Handle, a: &Value) -> Caller {
    let mut caller = base(Some(h), Kind::Agent);
    caller.agent = a["id"].as_str().map(str::to_owned);
    caller.session = a["session"].as_str().map(str::to_owned);
    caller.provider = a["provider"].as_str().map(str::to_owned);
    caller.run_id = a["run_id"].as_str().map(str::to_owned);
    caller.permissions = crate::AgentPermissions::recorded(a);
    caller
}
fn active(a: &Value) -> bool {
    a["paused"] != true && a["archived"] != true && a["closed"] != true
}

pub(super) fn resolve(
    server: &Arc<Mutex<Server>>,
    pid: i32,
    hook: Option<(&str, &str)>,
    session_start: bool,
) -> Result<Caller> {
    let panes: Vec<_> = server
        .lock()
        .unwrap()
        .panes
        .values()
        .filter(|h| !h.info.lock().unwrap().exited)
        .cloned()
        .collect();
    let hints = Hints::read(pid)?;
    let origin = Origin::inspect(pid, &panes);
    let home = panes.iter().find(|h| {
        origin
            .lineage
            .contains(&(h.root_pid.load(std::sync::atomic::Ordering::Relaxed) as i32))
    });
    if let Some(h) = home.filter(|_| !origin.shared) {
        let terminal = h.identity.lock().unwrap();
        let p = h.info.lock().unwrap();
        if let Some(managed) = terminal.managed.clone()
            && hints.agent.as_ref() == Some(&managed)
            && hints.run.is_some()
            && hints.pane.as_ref() == Some(&p.id)
            && hints.generation == p.session_generation
        {
            drop(p);
            drop(terminal);
            let a = Board::open()?.get(&managed)?;
            if active(&a)
                && a["run_id"].as_str() == hints.run.as_deref()
                && a["pane"].as_str() == hints.pane.as_deref()
                && hook.is_none_or(|(provider, session)| {
                    a["provider"] == provider && (session_start || a["session"] == session)
                })
            {
                return Ok(agent(h, &a));
            }
            return Ok(base(None, Kind::Unknown));
        }
        if terminal.managed.is_some() {
            return Ok(base(None, Kind::Unknown));
        }
        if !origin.detached_claude
            && let Some(&(claude, _)) = origin
                .providers
                .iter()
                .find(|(pid, p)| *p == "claude" && terminal.owns(*pid))
        {
            let start = protocol::process_start(claude)?;
            drop(p);
            drop(terminal);
            if session_start && let Some(("claude", session)) = hook {
                return bind(server, h, "claude", session, claude, &start);
            }
            let a = Board::open()?.agent_for_pane(&h.info.lock().unwrap().id)?;
            if let Some(a) = a
                && active(&a)
                && a["provider"] == "claude"
                && hook.is_none_or(|(provider, session)| {
                    provider == "claude" && a["session"] == session
                })
                && a["identity_pid"] == claude
                && a["identity_start"] == start
                && a["identity_generation"].as_str()
                    == h.info.lock().unwrap().session_generation.as_deref()
            {
                return Ok(agent(h, &a));
            }
            return Ok(base(None, Kind::Unknown));
        }
    }
    // A provider-created shell carries its thread across exec. When both it
    // and a nested caller are observable their claims must agree. An explicit
    // hook payload cannot override independent provider thread evidence.
    let mut thread = hints.thread.clone();
    if let Some((provider, id)) = hook {
        if provider != "codex" || thread.as_deref().is_some_and(|v| v != id) {
            return Ok(base(None, Kind::Unknown));
        }
        thread = Some(id.into());
    }
    for &ancestor in origin
        .lineage
        .iter()
        .skip(1)
        .take_while(|pid| !origin.providers.iter().any(|(p, _)| p == *pid))
    {
        if let Some(evidence) = Hints::read(ancestor).ok().and_then(|h| h.thread) {
            if thread.as_deref().is_some_and(|t| t != evidence) {
                return Ok(base(None, Kind::Unknown));
            }
            thread = Some(evidence);
        }
    }
    if let Some(thread) = thread
        && origin.providers.iter().any(|(_, p)| *p == "codex")
    {
        let mut matches = panes.iter().filter_map(|h| {
            let terminal = h.identity.lock().unwrap();
            let r = terminal.live()?.clone();
            (r.thread == thread).then_some((h, r))
        });
        if let Some((h, r)) = matches.next()
            && matches.next().is_none()
        {
            return bind(server, h, "codex", &thread, r.pid, &r.start);
        }
    }
    if hook.is_some()
        || !origin.providers.is_empty()
        || hints.run.is_some()
        || hints.agent.is_some()
        || hints.thread.is_some()
        || (home.is_none() && hints.pane.is_some())
    {
        return Ok(base(None, Kind::Unknown));
    }
    Ok(base(home, Kind::Operator))
}

fn bind(
    server: &Arc<Mutex<Server>>,
    h: &Handle,
    provider: &str,
    session: &str,
    pid: i32,
    start: &str,
) -> Result<Caller> {
    ensure!(
        uuid::Uuid::parse_str(session).is_ok(),
        "Provider did not supply a valid conversation ID"
    );
    let p = h.info.lock().unwrap().clone();
    let root = {
        let s = server.lock().unwrap();
        s.state
            .workspaces
            .iter()
            .find(|w| w.id == p.workspace)
            .context("Workspace missing")?
            .coordination_root()
            .to_owned()
    };
    let mut board = Board::open()?;
    let still_attached = || {
        let terminal = h.identity.lock().unwrap();
        terminal.owns(pid)
            && protocol::process_start(pid).ok().as_deref() == Some(start)
            && (provider != "codex" || terminal.live().is_some_and(|r| r.thread == session))
    };
    let a = board.bind_foreground(
        AgentSpec {
            workspace: &p.workspace,
            root: &root,
            pane: &p.id,
            provider,
            role: "worker",
            path: &p.cwd,
            parent: None,
            complex: false,
        },
        p.session_generation
            .as_deref()
            .context("Missing PTY generation")?,
        pid,
        start,
        session,
        still_attached,
    )?;
    Ok(agent(h, &a))
}

fn grants_full_access(mode: &crate::AgentPermissions) -> bool {
    mode.clone().for_provider("claude").ok() == Some(crate::AgentPermissions::FullAccess)
}

pub(super) fn authorize(
    server: &Arc<Mutex<Server>>,
    pid: i32,
    request: &mut crate::Request,
) -> Result<Option<crate::Message>> {
    use crate::{AgentPermissions, InitialTab, Message, Request};
    match request {
        Request::Coordination(v) => {
            let action = v["action"].as_str().unwrap_or("").to_owned();
            if action == "whoami" {
                let hook = v["hook_provider"].as_str().zip(v["hook_session"].as_str());
                let caller = resolve(server, pid, hook, v["session_start"] == true)?;
                return Ok(Some(Message::Coordination(serde_json::to_value(caller)?)));
            }
            if matches!(action.as_str(), "register" | "observe_progress") {
                let hook = v["provider"].as_str().zip(v["session"].as_str());
                let caller = resolve(
                    server,
                    pid,
                    hook.filter(|_| action == "register"),
                    action == "register" && v["event"] == "SessionStart",
                )?;
                if caller.kind != Kind::Agent
                    || hook.is_none()
                    || caller.provider.as_deref() != v["provider"].as_str()
                {
                    return Ok(Some(Message::Coordination(Value::Null)));
                }
                v["pane"] = json!(caller.pane);
                v["run_id"] = json!(caller.run_id);
                // The shared server's launch flags describe its daemon. An OSC
                // attachment only identifies a thread and conveys no permissions.
                if caller.provider.as_deref() == Some("codex") && caller.run_id.is_none() {
                    for key in [
                        "launch_flags",
                        "bypass",
                        "permission_mode",
                        "config_directory",
                    ] {
                        v[key] = Value::Null;
                    }
                }
                if let Some(id) = &caller.agent {
                    let a = Board::open()?.get(id)?;
                    let full = a["launch_full_access"] == true;
                    if !full {
                        // Only the actual provider launch can grant unattended access.
                        v["bypass"] = Value::Null;
                        if v["permission_mode"] == "bypassPermissions" {
                            v["permission_mode"] = Value::Null;
                        }
                        if v["launch_flags"].as_array().is_some_and(|flags| {
                            flags.iter().any(|f| {
                                matches!(
                                    f.as_str(),
                                    Some(
                                        "--yolo"
                                            | "--dangerously-bypass-approvals-and-sandbox"
                                            | "--dangerously-skip-permissions"
                                            | "danger-full-access"
                                    )
                                )
                            })
                        }) {
                            v["launch_flags"] = Value::Null;
                        }
                    }
                }
                return Ok(None);
            }
            if action == "launch_permissions" {
                let caller = resolve(server, pid, None, false)?;
                caller.actor()?;
                return Ok(Some(Message::Coordination(serde_json::to_value(
                    caller.permissions,
                )?)));
            }
            if matches!(action.as_str(), "list" | "sessions") {
                return Ok(None);
            }
            let caller = resolve(server, pid, None, false)?;
            let actor = caller.actor()?;
            if action == "resume" {
                if v["yolo"] == true {
                    caller.require_full_access()?;
                }
                if let Some(claim) = v["caller"].as_str() {
                    ensure!(Some(claim) == actor.as_deref(), "Resume caller changed");
                }
                v["caller"] = json!(actor);
            }
            if matches!(action.as_str(), "start" | "open")
                && (v["role"].as_str().unwrap_or("coordinator") == "coordinator"
                    || v["parent"].is_string()
                    || serde_json::from_value::<Option<AgentPermissions>>(
                        v["permissions"].clone(),
                    )?
                    .as_ref()
                    .is_some_and(grants_full_access)
                    || v["action"] == "open")
            {
                caller.require_full_access()?;
            }
            if let Some(actor) = actor {
                let claimed = match action.as_str() {
                    "ack" | "inbox" | "instructions" | "send" | "result" | "complete"
                    | "cancel" | "review_policy" => v["agent"].as_str(),
                    "task" => v["owner"].as_str(),
                    _ => None,
                };
                if let Some(claimed) = claimed {
                    ensure!(
                        actor == claimed,
                        "The requested actor differs from the verified caller"
                    );
                }
            }
        }
        Request::StartTask { caller, .. }
        | Request::SwitchTaskWorker { caller, .. }
        | Request::CompleteTask { caller, .. }
        | Request::CancelTask { caller, .. } => {
            let verified = resolve(server, pid, None, false)?.actor()?;
            ensure!(
                *caller == verified,
                "Task caller differs from its verified launch"
            );
        }
        Request::CreateWorkspaceWithTab {
            tab:
                InitialTab::Agent {
                    permissions,
                    role,
                    parent,
                    ..
                },
            ..
        } => {
            let caller = resolve(server, pid, None, false)?;
            caller.actor()?;
            if permissions.as_ref().is_some_and(grants_full_access)
                || role == "coordinator"
                || parent.is_some()
            {
                caller.require_full_access()?;
            }
        }
        _ => (),
    }
    Ok(None)
}

/// Coalesce PTY reports outside the input loop. The live snapshot remains
/// authoritative during SQLite writes and whenever two terminals attach at once.
pub(super) fn synchronize(server: &Arc<Mutex<Server>>) -> Result<()> {
    let panes = {
        let state = server.lock().unwrap();
        if state.draining {
            return Ok(());
        }
        state.panes.clone()
    };
    let snapshots: Vec<_> = panes
        .values()
        .map(|h| {
            let t = h.identity.lock().unwrap();
            (h, t.revision, t.revision != t.persisted, t.live().cloned())
        })
        .collect();
    if !snapshots.iter().any(|(_, _, dirty, _)| *dirty) {
        return Ok(());
    }
    let mut board = Board::open()?;
    // A duplicate thread can become unique when either attachment clears.
    // Retry an interrupted write and never acknowledge a newer revision.
    let mut result = Ok(());
    for (h, revision, dirty, current) in &snapshots {
        if !dirty && current.is_none() {
            continue;
        }
        let unique = current.as_ref().filter(|r| {
            snapshots
                .iter()
                .filter(|(_, _, _, v)| v.as_ref().is_some_and(|other| other.thread == r.thread))
                .count()
                == 1
        });
        let write = if let Some(r) = unique {
            bind(server, h, "codex", &r.thread, r.pid, &r.start).map(|_| ())
        } else {
            let p = h.info.lock().unwrap().clone();
            board.update_agent_pane(&p.id, |a| {
                if h.identity.lock().unwrap().revision == *revision
                    && a["paused"] != true
                    && a["provider"] == "codex"
                    && crate::coordination::shell_launched(a)
                    && a["identity_generation"].as_str() == p.session_generation.as_deref()
                {
                    crate::coordination::detach_shell_session(a);
                }
            })
        };
        if let Err(e) = write {
            result = Err(e);
        }
    }
    if result.is_ok() {
        for (h, revision, _, _) in snapshots {
            h.identity.lock().unwrap().persisted = revision;
        }
    }
    result
}
