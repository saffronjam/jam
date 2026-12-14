//! Durable host-local coordination. Provider credentials are never stored here.
pub(crate) mod tasks;
use crate::*;
use anyhow::{Context, Result, bail};
use rusqlite::{Connection, params};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    io::{IsTerminal, Read, Write},
    sync::{LazyLock, Mutex},
    time::Duration,
};

#[derive(Clone)]
struct ClaudeBinding {
    session: String,
    path: String,
    token: String,
}
static BINDINGS: LazyLock<Mutex<HashMap<String, ClaudeBinding>>> = LazyLock::new(Default::default);
fn claude_binding(agent: &Value) -> Option<ClaudeBinding> {
    BINDINGS
        .lock()
        .unwrap()
        .get(agent["id"].as_str()?)
        .filter(|binding| agent["session"] == binding.session)
        .cloned()
}

pub struct AgentSpec<'a> {
    pub workspace: &'a str,
    pub root: &'a str,
    pub pane: &'a str,
    pub provider: &'a str,
    pub role: &'a str,
    pub path: &'a str,
    pub parent: Option<&'a str>,
    pub complex: bool,
}
impl AgentPermissions {
    pub(crate) fn recorded(a: &Value) -> Option<Self> {
        if a["bypass"] == true {
            return (a["verified_launch"] == true).then_some(Self::FullAccess);
        }
        match a["provider"].as_str()? {
            "claude" if a["verified_launch"] == true => Some(Self::Claude {
                mode: a["permission_mode"].as_str().unwrap_or("default").into(),
            }),
            "codex" => {
                let mut sandbox = None;
                let mut approval = None;
                for pair in a["launch_flags"]
                    .as_array()
                    .map(Vec::as_slice)
                    .unwrap_or_default()
                    .windows(2)
                {
                    match pair[0].as_str()? {
                        "--sandbox" | "-s" => sandbox = pair[1].as_str().map(str::to_owned),
                        "--ask-for-approval" | "-a" => {
                            approval = pair[1].as_str().map(str::to_owned)
                        }
                        _ => {}
                    }
                }
                if a["verified_launch"] != true
                    && !matches!(sandbox.as_deref(), Some("read-only" | "workspace-write"))
                {
                    return None;
                }
                Some(Self::Codex { sandbox, approval })
            }
            _ => None,
        }
    }

    /// The caller is resolved independently of the destination agent or workspace.
    pub(crate) fn authorize_full_access(caller: Option<&Value>) -> Result<()> {
        if let Some(agent) = caller {
            anyhow::ensure!(
                agent["verified_launch"] == true
                    && agent["paused"] != true
                    && agent["closed"] != true
                    && Self::recorded(agent).and_then(|mode| mode.for_provider("claude").ok())
                        == Some(Self::FullAccess),
                "Full access must be requested by the operator or a verified full-access agent"
            );
        }
        Ok(())
    }

    pub(crate) fn for_provider(self, provider: &str) -> Result<Self> {
        match self {
            Self::FullAccess => Ok(Self::FullAccess),
            Self::Claude { ref mode } => {
                anyhow::ensure!(
                    matches!(
                        mode.as_str(),
                        "default" | "acceptEdits" | "plan" | "dontAsk" | "auto"
                    ),
                    "Unknown Claude permission mode"
                );
                if provider == "claude" {
                    return Ok(self);
                }
                let sandbox = match mode.as_str() {
                    "plan" => "read-only",
                    "default" | "acceptEdits" => "workspace-write",
                    _ => bail!("Claude permission mode {mode} has no Codex equivalent"),
                };
                Ok(Self::Codex {
                    sandbox: Some(sandbox.into()),
                    approval: Some("on-request".into()),
                })
            }
            Self::Codex {
                ref sandbox,
                ref approval,
            } => {
                anyhow::ensure!(
                    matches!(
                        sandbox.as_deref(),
                        None | Some("read-only" | "workspace-write" | "danger-full-access")
                    ),
                    "Unknown Codex sandbox mode"
                );
                anyhow::ensure!(
                    matches!(
                        approval.as_deref(),
                        None | Some("untrusted" | "on-request" | "on-failure" | "never")
                    ),
                    "Unknown Codex approval policy"
                );
                if provider == "codex" {
                    return Ok(self);
                }
                let mode = match (sandbox.as_deref(), approval.as_deref()) {
                    (Some("read-only"), _) => "plan",
                    (None | Some("workspace-write"), None | Some("on-request")) => "default",
                    (Some("danger-full-access"), Some("never")) => return Ok(Self::FullAccess),
                    _ => bail!("These Codex permissions have no Claude equivalent"),
                };
                Ok(Self::Claude { mode: mode.into() })
            }
        }
    }

    /// A target provider cannot reproduce unknown defaults from another profile.
    pub(crate) fn for_task(agent: &Value, provider: &str) -> Result<Self> {
        let mut mode =
            Self::recorded(agent).context("Cannot establish the worker's launch permissions")?;
        if provider == "claude"
            && let Self::Codex { sandbox, approval } = &mut mode
        {
            let policy = &agent["codex_policy"];
            if let Some(kind) = policy["sandbox"]["type"].as_str() {
                *sandbox = Some(
                    match kind {
                        "readOnly" => "read-only",
                        "workspaceWrite" => "workspace-write",
                        "dangerFullAccess" => "danger-full-access",
                        _ => bail!("This Codex sandbox has no Claude equivalent"),
                    }
                    .into(),
                );
            }
            if !policy["approval"].is_null() {
                *approval = Some(
                    policy["approval"]
                        .as_str()
                        .context("This Codex approval policy has no Claude equivalent")?
                        .into(),
                );
            }
            anyhow::ensure!(
                sandbox.is_some()
                    && (sandbox.as_deref() == Some("read-only") || approval.is_some()),
                "The effective Codex permissions are unknown. Jam needs a recorded sandbox and approval policy to switch this worker to Claude."
            );
        }
        mode.for_provider(provider)
    }

    fn apply(&self, agent: &mut Value) {
        match self {
            Self::FullAccess => agent["bypass"] = json!(true),
            Self::Claude { mode } => agent["permission_mode"] = json!(mode),
            Self::Codex { sandbox, approval } => {
                let mut flags = vec![];
                if let Some(sandbox) = sandbox {
                    flags.extend(["--sandbox", sandbox]);
                }
                if let Some(approval) = approval {
                    flags.extend(["--ask-for-approval", approval]);
                }
                agent["launch_flags"] = json!(flags);
            }
        }
    }
}

pub fn is_worker_role(role: &str) -> bool {
    ["worker", "reviewer"].contains(&role)
}
pub struct Board {
    db: Connection,
}
type BoardJob = Box<dyn FnOnce(&mut Board) + Send>;
#[derive(Clone)]
pub(crate) struct BoardWorker(crossbeam_channel::Sender<BoardJob>);
impl BoardWorker {
    pub fn start() -> Result<Self> {
        let mut board = Board::open()?;
        let (tx, rx) = crossbeam_channel::bounded::<BoardJob>(16);
        std::thread::Builder::new()
            .name("coordination database".into())
            .spawn(move || {
                for job in rx {
                    job(&mut board);
                }
            })?;
        Ok(Self(tx))
    }
    pub fn submit<T: Send + 'static>(
        &self,
        work: impl FnOnce(&mut Board) -> Result<T> + Send + 'static,
    ) -> Result<crossbeam_channel::Receiver<Result<T>>> {
        let (tx, rx) = crossbeam_channel::bounded(1);
        self.0
            .try_send(Box::new(move |board| {
                let _ = tx.send(work(board));
            }))
            .map_err(|_| anyhow::anyhow!("Coordination database is busy"))?;
        Ok(rx)
    }
    pub fn run<T: Send + 'static>(
        &self,
        work: impl FnOnce(&mut Board) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        self.submit(work)?
            .recv()
            .context("Coordination database worker stopped")?
    }
}
impl Board {
    pub fn open() -> Result<Self> {
        Self::at(&state_dir().join("coordination.sqlite"))
    }
    pub fn at(path: &std::path::Path) -> Result<Self> {
        let db = Connection::open(path)?;
        db.busy_timeout(Duration::from_secs(5))?;
        db.execute_batch("PRAGMA journal_mode=WAL; CREATE TABLE IF NOT EXISTS records(kind TEXT NOT NULL,id TEXT PRIMARY KEY,value TEXT NOT NULL); CREATE INDEX IF NOT EXISTS kinds ON records(kind);")?;
        Ok(Self { db })
    }
    pub(crate) fn update_agent(&mut self, id: &str, f: impl FnOnce(&mut Value)) -> Result<()> {
        self.db.execute_batch("BEGIN IMMEDIATE")?;
        let result = (|| {
            let mut a = self.get(id)?;
            f(&mut a);
            self.put("agent", &a)
        })();
        self.db
            .execute_batch(if result.is_ok() { "COMMIT" } else { "ROLLBACK" })?;
        result
    }
    pub(crate) fn update_agent_pane(
        &mut self,
        pane: &str,
        f: impl FnOnce(&mut Value),
    ) -> Result<()> {
        if let Some(a) = self.agent_for_pane(pane)? {
            self.update_agent(field(&a, "id")?, f)?;
        }
        Ok(())
    }
    fn all(&self, kind: &str) -> Result<Vec<Value>> {
        let mut q = self
            .db
            .prepare("SELECT value FROM records WHERE kind=? ORDER BY rowid")?;
        let rows = q.query_map([kind], |r| r.get::<_, String>(0))?;
        rows.map(|r| Ok(serde_json::from_str(&r?)?)).collect()
    }
    pub fn get(&self, id: &str) -> Result<Value> {
        Ok(serde_json::from_str(
            &self
                .db
                .query_row("SELECT value FROM records WHERE id=?", [id], |r| {
                    r.get::<_, String>(0)
                })
                .context("Coordination record not found")?,
        )?)
    }
    pub fn put(&self, kind: &str, v: &Value) -> Result<()> {
        self.db.execute("INSERT INTO records(kind,id,value) VALUES(?,?,?) ON CONFLICT(id) DO UPDATE SET value=excluded.value",params![kind,field(v,"id")?,v.to_string()])?;
        Ok(())
    }
    pub fn agents(&self) -> Result<Vec<Value>> {
        self.all("agent")
    }
    pub fn snapshot(&self) -> Result<Value> {
        let agents = self.all("agent")?;
        let mut messages = self.all("message")?;
        for message in &mut messages {
            describe_peer_handoff(message, &agents);
        }
        let mut tasks = self.all("task")?;
        for task in &mut tasks {
            annotate_delivery(task, &messages, &agents);
        }
        Ok(
            json!({"agents":agents,"tasks":tasks,"messages":messages,"settings":crate::config::host_settings()}),
        )
    }
    fn visible_snapshot(&self, include_archived: bool) -> Result<Value> {
        let mut value = self.snapshot()?;
        if !include_archived {
            for kind in ["agents", "tasks", "messages"] {
                value[kind]
                    .as_array_mut()
                    .unwrap()
                    .retain(|v| v["archived"] != true);
            }
        }
        Ok(value)
    }
    // Called within the caller's transaction. Keep history, invalidate obsolete
    // notifications, and never infer abandonment merely from a stopped process.
    fn archive_finished(&self) -> Result<()> {
        for task in self.all("task")? {
            if task["archived"] != true
                && ["done", "cancelled"].contains(&task["state"].as_str().unwrap_or(""))
            {
                self.cancel_dependents(&task)?;
            }
        }
        let mut tasks = self.all("task")?;
        let terminal =
            |t: &Value| ["done", "cancelled"].contains(&t["state"].as_str().unwrap_or(""));
        for index in 0..tasks.len() {
            let t = &tasks[index];
            let review_still_needed = t["state"] == "done"
                && t["review_of"].is_string()
                && tasks
                    .iter()
                    .any(|p| p["id"] == t["review_of"] && !terminal(p));
            if terminal(t) && !review_still_needed && t["archived"] != true {
                tasks[index]["archived"] = json!(true);
                self.put("task", &tasks[index])?;
            }
        }
        let mut agents = self.all("agent")?;
        for a in &mut agents {
            let unfinished = tasks
                .iter()
                .any(|t| (t["assignee"] == a["id"] || t["owner"] == a["id"]) && !terminal(t));
            let finished_assignment = tasks
                .iter()
                .any(|t| t["assignee"] == a["id"] && terminal(t));
            if a["closed"] == true
                || (is_worker_role(a["role"].as_str().unwrap_or(""))
                    && a["paused"] == true
                    && finished_assignment
                    && !unfinished)
            {
                a["archived"] = json!(true);
                self.put("agent", a)?;
            }
        }
        for mut m in self.all("message")? {
            if m["archived"] == true {
                continue;
            }
            let task = tasks.iter().find(|t| t["id"] == m["task"]);
            let obsolete_task = task.is_some_and(|t| {
                t["archived"] == true
                    || (terminal(t) && !(m["from"] == t["assignee"] && m["to"] == t["owner"]))
            });
            let obsolete_recipient = agents
                .iter()
                .any(|a| a["id"] == m["to"] && a["archived"] == true);
            // An unfinished task's result still belongs to its next coordinator.
            let retain_for_successor = (task.is_some_and(|t| !terminal(t))
                || tasks.iter().any(|t| t["owner"] == m["to"] && !terminal(t)))
                && agents
                    .iter()
                    .any(|a| a["id"] == m["to"] && a["role"] == "coordinator");
            if m["state"] == "acknowledged"
                || obsolete_task
                || (obsolete_recipient && !retain_for_successor)
            {
                if m["state"] != "acknowledged" {
                    m["state"] = json!("cancelled");
                }
                m["archived"] = json!(true);
                m["error"] = Value::Null;
                self.put("message", &m)?;
            }
        }
        self.promote_queued()
    }
    // Called inside the same transaction that releases or restores an agent's
    // assignment. Cancel descendants and archive obsolete messages first, so a
    // cancelled review cannot be promoted ahead of unrelated queued work.
    fn promote_queued(&self) -> Result<()> {
        let mut tasks = self.all("task")?;
        for agent in self.all("agent")? {
            if agent["paused"] == true
                || agent["closed"] == true
                || agent["archived"] == true
                || !crate::config::agent_enabled(field(&agent, "provider")?)
                || tasks.iter().any(|task| {
                    task["assignee"] == agent["id"]
                        && ["assigned", "working"].contains(&task["state"].as_str().unwrap_or(""))
                })
            {
                continue;
            }
            if is_worker_role(agent["role"].as_str().unwrap_or(""))
                && tasks
                    .iter()
                    .filter(|task| {
                        task["root"] == agent["root"]
                            && ["assigned", "working"]
                                .contains(&task["state"].as_str().unwrap_or(""))
                    })
                    .count()
                    >= crate::config::host_settings().max_agents_per_coordinator
            {
                continue;
            }
            let Some(next) = tasks.iter_mut().find(|task| {
                task["assignee"] == agent["id"]
                    && task["state"] == "queued"
                    && task["archived"] != true
            }) else {
                continue;
            };
            let owner = self.get(field(next, "owner")?)?;
            if owner["closed"] == true || !crate::config::agent_enabled(field(&owner, "provider")?)
            {
                continue;
            }
            next["state"] = json!("assigned");
            self.put("task", next)?;
            self.send_assignment(next)?;
        }
        Ok(())
    }
    fn cancel_dependents(&self, task: &Value) -> Result<()> {
        let mut cancelled = vec![task["id"].clone()];
        loop {
            let mut added = false;
            for mut child in self.all("task")? {
                if child["root"] != task["root"] || cancelled.contains(&child["id"]) {
                    continue;
                }
                if cancelled.contains(&child["review_of"]) || cancelled.contains(&child["parent"]) {
                    if !["done", "cancelled"].contains(&child["state"].as_str().unwrap_or("")) {
                        anyhow::ensure!(
                            child["transition"].is_null() || child["handoff_error"].is_string(),
                            "A dependent task is changing workers"
                        );
                        self.cancel_transition(&mut child)?;
                        child["state"] = json!("cancelled");
                        child["cancelled_with"] = task["id"].clone();
                        self.put("task", &child)?;
                    }
                    cancelled.push(child["id"].clone());
                    added = true;
                }
            }
            if !added {
                break;
            }
        }
        Ok(())
    }
    fn task_with_delivery(&self, mut task: Value) -> Result<Value> {
        annotate_delivery(&mut task, &self.all("message")?, &self.all("agent")?);
        Ok(task)
    }
    pub fn agent_for_pane(&self, pane: &str) -> Result<Option<Value>> {
        Ok(self.all("agent")?.into_iter().find(|a| a["pane"] == pane))
    }
    pub fn add(&mut self, spec: AgentSpec<'_>) -> Result<Value> {
        self.add_with_origin(spec, false, None)
    }
    pub(crate) fn add_with_origin(
        &mut self,
        spec: AgentSpec<'_>,
        shell_launched: bool,
        permissions: Option<&AgentPermissions>,
    ) -> Result<Value> {
        self.db.execute_batch("BEGIN IMMEDIATE")?;
        let result = self.add_inner(spec, shell_launched, permissions, &id());
        self.db
            .execute_batch(if result.is_ok() { "COMMIT" } else { "ROLLBACK" })?;
        result
    }
    /// Reconcile a verified OS foreground process and its exact conversation in
    /// one transaction. Historical records cannot authorize a different PTY.
    pub(crate) fn bind_foreground(
        &mut self,
        spec: AgentSpec<'_>,
        generation: &str,
        pid: i32,
        start: &str,
        session: &str,
        still_attached: impl Fn() -> bool,
    ) -> Result<Value> {
        self.db.execute_batch("BEGIN IMMEDIATE")?;
        let result = (|| {
            anyhow::ensure!(still_attached(), "Foreground conversation changed");
            if let Some(mut old) = self.agent_for_pane(spec.pane)? {
                anyhow::ensure!(old["paused"] != true, "Pane is paused");
                anyhow::ensure!(shell_launched(&old), "Pane belongs to a managed launch");
                if old["identity_generation"] == generation
                    && old["identity_pid"] == pid
                    && old["identity_start"] == start
                    && old["provider"] == spec.provider
                    && old["session"] == session
                    && old["closed"] != true
                    && old["paused"] != true
                {
                    if old["workspace"] != spec.workspace || old["root"] != spec.root {
                        old["workspace"] = json!(spec.workspace);
                        old["root"] = json!(spec.root);
                        self.put("agent", &old)?;
                    }
                    return Ok(old);
                }
                detach_shell_session(&mut old);
                self.put("agent", &old)?;
            }
            let previous = self.agents()?.into_iter().find(|a| {
                shell_launched(a)
                    && a["identity_pane"] == spec.pane
                    && a["provider"] == spec.provider
                    && a["session"] == session
                    && a["archived"] == true
            });
            let mut agent = if let Some(mut a) = previous {
                a["pane"] = json!(spec.pane);
                a["workspace"] = json!(spec.workspace);
                a["root"] = json!(spec.root);
                a["archived"] = json!(false);
                a["closed"] = json!(false);
                a["paused"] = json!(false);
                a["bypass"] = json!(false);
                a["verified_launch"] = json!(false);
                for key in [
                    "permission_mode",
                    "launch_flags",
                    "config_directory",
                    "run_id",
                ] {
                    a[key] = Value::Null;
                }
                a
            } else {
                self.add_inner(spec, true, None, &id())?
            };
            agent["launch_full_access"] = json!(
                agent["provider"] == "claude"
                    && crate::process_args::arguments(pid as u32).is_ok_and(|args| args
                        .iter()
                        .take_while(|a| a.as_str() != "--")
                        .any(|a| matches!(
                            a.as_str(),
                            "--dangerously-skip-permissions"
                                | "--allow-dangerously-skip-permissions"
                        )))
            );
            agent["identity_pane"] = agent["pane"].clone();
            agent["session"] = json!(session);
            agent["identity_generation"] = json!(generation);
            agent["identity_pid"] = json!(pid);
            agent["identity_start"] = json!(start);
            self.put("agent", &agent)?;
            Ok(agent)
        })();
        self.db
            .execute_batch(if result.is_ok() { "COMMIT" } else { "ROLLBACK" })?;
        result
    }
    fn add_inner(
        &mut self,
        spec: AgentSpec<'_>,
        shell_launched: bool,
        permissions: Option<&AgentPermissions>,
        agent_id: &str,
    ) -> Result<Value> {
        let AgentSpec {
            workspace,
            root,
            pane,
            provider,
            role,
            path,
            parent,
            complex,
        } = spec;
        if !["claude", "codex"].contains(&provider)
            || !["coordinator", "worker", "reviewer"].contains(&role)
        {
            bail!("Invalid agent provider or role")
        }
        if complex && role != "worker" {
            bail!("Complex work is only available for workers")
        }
        if !crate::config::agent_enabled(provider) {
            bail!("{provider} integration is disabled in Settings")
        }
        if role == "coordinator"
            && let Some(a) = self
                .all("agent")?
                .into_iter()
                .find(|a| a["workspace"] == workspace && a["role"] == role && a["closed"] != true)
        {
            bail!(
                "This workspace already has a coordinator ({}). Open it instead",
                a["id"]
            );
        }
        if is_worker_role(role)
            && self
                .all("agent")?
                .iter()
                .filter(|a| {
                    a["root"] == root
                        && is_worker_role(a["role"].as_str().unwrap_or(""))
                        && a["paused"] != true
                        && a["closed"] != true
                })
                .count()
                >= crate::config::host_settings().max_agents_per_coordinator
        {
            bail!(
                "Worker limit ({}) reached. Pause an idle worker first",
                crate::config::host_settings().max_agents_per_coordinator
            )
        }
        let agent = json!({"id":agent_id,"workspace":workspace,"root":root,"pane":pane,"provider":provider,"role":role,"path":path,"parent":parent,"session":null,"paused":false,"verified_launch":!shell_launched,"shell_launched":shell_launched,"bypass":role == "coordinator","started":false});
        let mut agent = agent;
        if let Some(parent) = parent {
            let owner = self.get(parent)?;
            if owner["root"] != root || owner["role"] != "coordinator" || owner["closed"] == true {
                bail!("Parent must be this workspace's coordinator")
            };
            for key in [
                "bypass",
                "permission_mode",
                "config_directory",
                "launch_flags",
            ] {
                if (permissions.is_none() || key == "config_directory")
                    && !owner[key].is_null()
                    && (key == "bypass" || owner["provider"] == provider)
                {
                    agent[key] = owner[key].clone();
                }
            }
        }
        if (role == "coordinator" || parent.is_some()) && permissions.is_none() {
            agent["bypass"] = json!(true);
        } else if let Some(permissions) = permissions {
            permissions.apply(&mut agent);
        }
        agent["complex"] = json!(complex);
        agent["model"] = crate::config::host_settings()
            .agent_models
            .get(provider)
            .and_then(|models| models.select(role, complex))
            .map(|model| json!(model))
            .unwrap_or(Value::Null);
        self.put("agent", &agent)?;
        if role == "coordinator" {
            self.adopt_closed_team(&agent)?;
        }
        Ok(agent)
    }
    fn adopt_closed_team(&self, successor: &Value) -> Result<()> {
        let previous: Vec<Value> = self
            .all("agent")?
            .into_iter()
            .filter(|a| {
                a["workspace"] == successor["workspace"]
                    && a["role"] == "coordinator"
                    && a["closed"] == true
            })
            .collect();
        let replaced = |id: &Value| previous.iter().any(|a| a["id"] == *id);
        for mut child in self.all("agent")? {
            if replaced(&child["parent"]) && child["archived"] != true {
                child["parent"] = successor["id"].clone();
                self.put("agent", &child)?;
            }
        }
        for mut task in self.all("task")? {
            if ["done", "cancelled"].contains(&task["state"].as_str().unwrap_or("")) {
                continue;
            }
            let mut changed = false;
            for field in ["owner", "assignee"] {
                if replaced(&task[field]) {
                    task[field] = successor["id"].clone();
                    changed = true;
                }
            }
            if changed {
                self.put("task", &task)?;
            }
        }
        for mut message in self.all("message")? {
            if replaced(&message["to"])
                && message["state"] != "acknowledged"
                && message["state"] != "cancelled"
                && message["archived"] != true
            {
                message["to"] = successor["id"].clone();
                if message["state"] != "awaiting_peer_notification"
                    || successor["provider"] != "claude"
                {
                    message["state"] = json!("queued");
                }
                message["error"] = Value::Null;
                self.put("message", &message)?;
            }
        }
        Ok(())
    }
    pub(crate) fn owner_progress(
        &self,
        action: &str,
        result: &Value,
    ) -> Option<(String, String, crate::progress::Observation)> {
        let task = match action {
            "ack" => self.get(result["task"].as_str()?).ok()?,
            "task" | "assign" | "result" | "complete" | "cancel" => {
                self.get(result["id"].as_str()?).ok()?
            }
            _ => return None,
        };
        let owner = self.get(task["owner"].as_str()?).ok()?;
        let acknowledged = task["state"] == "assigned"
            && self.task_with_delivery(task.clone()).ok()?["delivery_status"] == "acknowledged";
        Some((
            owner["pane"].as_str()?.into(),
            owner["session"].as_str()?.into(),
            crate::progress::Observation::board(&task, acknowledged)?,
        ))
    }
    pub fn close_pane(&self, pane: &str) -> Result<()> {
        self.db.execute_batch("BEGIN IMMEDIATE")?;
        let result = (|| {
            if let Some(mut a) = self.agent_for_pane(pane)? {
                a["paused"] = json!(true);
                a["closed"] = json!(true);
                self.put("agent", &a)?;
            }
            self.archive_finished()
        })();
        self.db
            .execute_batch(if result.is_ok() { "COMMIT" } else { "ROLLBACK" })?;
        result
    }
    pub fn action(&mut self, v: Value) -> Result<Value> {
        self.db.execute_batch("BEGIN IMMEDIATE")?;
        let operation =
            if ["list", "instructions", "inbox"].contains(&v["action"].as_str().unwrap_or("")) {
                None
            } else {
                v["operation"].as_str().map(|s| format!("operation:{s}"))
            };
        let result = (|| {
            if let Some(key) = &operation
                && let Ok(receipt) = self.get(key)
            {
                let mut record = receipt["result"].clone();
                if let Some(record_id) = receipt["record_id"].as_str() {
                    record = self.get(record_id)?;
                    match v["action"].as_str() {
                        Some("assign") => return self.task_with_delivery(record),
                        Some("result") => return self.result_with_handoff(record),
                        Some("send") => describe_peer_handoff(&mut record, &self.agents()?),
                        _ => (),
                    }
                }
                return Ok(record);
            }
            let handoff = matches!(v["action"].as_str(), Some("assign" | "send" | "result"));
            let result = self.action_inner(v)?;
            if let Some(key) = operation {
                let receipt = if handoff {
                    // A replay must resolve the recipient's current session address.
                    json!({"id":key,"record_id":result["id"]})
                } else {
                    json!({"id":key,"result":result})
                };
                self.put("receipt", &receipt)?;
            }
            Ok(result)
        })();
        if result.is_ok() {
            self.db.execute_batch("COMMIT")?;
        } else {
            self.db.execute_batch("ROLLBACK")?;
        }
        result
    }
    fn action_inner(&mut self, v: Value) -> Result<Value> {
        let action = field(&v, "action")?;
        if action != "list" && action != "pause" {
            let agent = if action == "register" {
                self.agent_for_pane(field(&v, "pane")?)?
            } else if let Some(id) = v["agent"].as_str().or(v["owner"].as_str()) {
                Some(self.get(id)?)
            } else {
                None
            };
            if let Some(a) = agent
                && !crate::config::agent_enabled(field(&a, "provider")?)
            {
                bail!("Agent integration is disabled in Settings")
            }
        }
        if !["list", "instructions", "inbox", "ack", "launch_failed"].contains(&action)
            && let Some(id) = v["agent"].as_str().or(v["owner"].as_str())
            && self.get(id)?["closed"] == true
        {
            bail!("This coordinator is closed. Add a new coordinator to continue.");
        }
        match action {
            "list" => self.visible_snapshot(v["include_archived"] == true),
            "register" => {
                let pane = field(&v, "pane")?;
                let mut a = self
                    .agent_for_pane(pane)?
                    .context("Start this session with Jam's agent launcher before registering")?;
                if v["run_id"].is_string() && v["run_id"] != a["run_id"] {
                    return Ok(a);
                }
                if v["session"].as_str().is_none() {
                    bail!("Provider did not supply a session ID")
                }
                if a["session"].is_string()
                    && v["session"] != a["session"]
                    && !matches!(
                        v["event"].as_str(),
                        Some("SessionStart" | "UserPromptSubmit") | None
                    )
                {
                    return Ok(a);
                }
                if v["event"] == "SessionEnd" && shell_launched(&a) {
                    // Only a deliberate exit releases a manually started session. A server
                    // shutdown also ends the provider, but must preserve it for restore.
                    if v["run_id"].is_null()
                        && v["session"] == a["session"]
                        && matches!(v["reason"].as_str(), Some("prompt_input_exit" | "logout"))
                    {
                        detach_shell_session(&mut a);
                        self.put("agent", &a)?;
                    }
                    return Ok(a);
                }
                a["session"] = v["session"].clone();
                if v["ready"].is_boolean() {
                    a["ready"] = v["ready"].clone();
                    a["ready_version"] =
                        json!(a["ready_version"].as_u64().unwrap_or(0).wrapping_add(1));
                }
                if let Some(flags) = v["launch_flags"].as_array() {
                    a["launch_flags"] = json!(flags);
                    if flags.iter().any(|f| {
                        [
                            "--yolo",
                            "--dangerously-bypass-approvals-and-sandbox",
                            "--dangerously-skip-permissions",
                        ]
                        .contains(&f.as_str().unwrap_or(""))
                    }) {
                        a["bypass"] = json!(true);
                        a["verified_launch"] = json!(true);
                    }
                }
                if a["provider"] == "claude" && v["permission_mode"].is_string() {
                    a["verified_launch"] = json!(true);
                }

                if let Some(dir) = v["config_directory"].as_str() {
                    a["config_directory"] = json!(dir);
                }
                if let Some(model) = v["model"].as_str() {
                    a["model"] = json!(model);
                }
                if v["bypass"].is_boolean() {
                    a["bypass"] = v["bypass"].clone();
                }
                if a["provider"] == "claude"
                    && v["event"] == "SessionStart"
                    && v["run_id"].is_string()
                    && v["run_id"] == a["run_id"]
                    && v["permission_mode"] == "bypassPermissions"
                {
                    a["confirmed_full_access_run"] = v["run_id"].clone();
                }
                if let Some(mode) = v["permission_mode"].as_str() {
                    a["permission_mode"] = json!(mode);
                    a["bypass"] = json!(mode == "bypassPermissions");
                }
                if let Some(socket) = v["socket"].as_str() {
                    BINDINGS.lock().unwrap().insert(
                        field(&a, "id")?.into(),
                        ClaudeBinding {
                            session: field(&a, "session")?.into(),
                            path: socket.into(),
                            token: v["token"].as_str().unwrap_or("").into(),
                        },
                    );
                }
                self.put("agent", &a)?;
                if v["event"] == "SessionStart" && a["ready"] == true {
                    for mut message in self.all("message")? {
                        if message["to"] == a["id"]
                            && [
                                "sending",
                                "notification_sent",
                                "transport_accepted",
                                "delivery_failed",
                            ]
                            .contains(&message["state"].as_str().unwrap_or(""))
                        {
                            message["state"] = json!("queued");
                            message["attempts"] = json!(0);
                            message["error"] = Value::Null;
                            self.put("message", &message)?;
                        }
                    }
                }
                Ok(a)
            }
            "launch_failed" => {
                let mut a = self.get(field(&v, "agent")?)?;
                a["launch_error"] = v["error"].clone();
                self.put("agent", &a)?;
                Ok(a)
            }
            "recover" => {
                let mut a = self.get(field(&v, "agent")?)?;
                if !v["session"].is_null() {
                    let session = v["session"].as_str().context("Invalid session ID")?;
                    uuid::Uuid::parse_str(session).context("Invalid session ID")?;
                }
                let previous = a["session"].clone();
                if previous.is_string() {
                    if !a["previous_sessions"].is_array() {
                        a["previous_sessions"] = json!([]);
                    }
                    a["previous_sessions"]
                        .as_array_mut()
                        .unwrap()
                        .push(previous);
                }
                a["session"] = v["session"].clone();
                a["started"] = json!(a["session"].is_string());
                a["paused"] = json!(false);
                a["launch_error"] = Value::Null;
                self.put("agent", &a)?;
                Ok(a)
            }
            "pause" | "resume" => {
                let mut a = self.get(field(&v, "agent")?)?;
                anyhow::ensure!(
                    v["action"] != "resume" || a["retiring_for_task"].is_null(),
                    "This task worker was replaced"
                );
                if v["action"] == "resume" && a["verified_launch"] != true {
                    bail!("Launch permissions are unknown. Resume this agent manually")
                };
                if v["action"] == "resume"
                    && a["paused"] == true
                    && is_worker_role(a["role"].as_str().unwrap_or(""))
                    && self
                        .all("agent")?
                        .iter()
                        .filter(|other| {
                            other["root"] == a["root"]
                                && is_worker_role(other["role"].as_str().unwrap_or(""))
                                && other["paused"] != true
                        })
                        .count()
                        >= crate::config::host_settings().max_agents_per_coordinator
                {
                    bail!("Worker limit reached. Pause another worker before resuming this one")
                }
                if v["action"] == "resume" && a["archived"] == true {
                    // Reopening a retired conversation is not permission to replay
                    // the task that has already been completed or cancelled.
                    a["activity"] = json!("idle");
                    a["recovery"] = Value::Null;
                    a["cancel_hold"] = json!(false);
                }
                a["paused"] = json!(v["action"] == "pause");
                crate::recovery::manual_action(&mut a, v["action"] == "resume");
                if v["action"] == "resume" {
                    a["archived"] = json!(false);
                    if v["yolo"] == true {
                        anyhow::ensure!(
                            v["session"].is_string() && v["session"] == a["session"],
                            "The saved conversation changed"
                        );
                        // The outgoing provider can still send a hook while its PTY
                        // closes. Apply the requested mode in the next launch generation.
                        a["resume_full_access_session"] = v["session"].clone();
                    }
                }
                self.put("agent", &a)?;
                self.archive_finished()?;
                self.get(field(&a, "id")?)
            }
            "task" => {
                if v["review_of"].is_string() {
                    let mut parent = self.get(field(&v, "review_of")?)?;
                    if parent["owner"] != v["owner"]
                        || parent["archived"] == true
                        || parent["state"] == "cancelled"
                    {
                        bail!("Review must belong to an active task owned by this coordinator");
                    }
                    if parent["review_of"].is_string() {
                        bail!("A review task cannot require another reviewer");
                    }
                    parent["review_policy"] = json!("independent");
                    self.put("task", &parent)?;
                }
                let policy = review_policy(v.get("review_policy"))?;
                if v["review_of"].is_string() && policy == "independent" {
                    bail!("A review task cannot require another reviewer");
                }
                let owner = self.get(field(&v, "owner")?)?;
                if owner["role"] != "coordinator" {
                    bail!("Task owner must be a coordinator")
                }
                let task = json!({"id":id(),"owner":owner["id"],"root":owner["root"],"objective":field(&v,"objective")?,"state":"pending","assignee":null,"parent":v["parent"],"review_of":v["review_of"],"review_policy":policy,"result":null});
                self.put("task", &task)?;
                Ok(task)
            }
            "review_policy" => {
                let mut task = self.get(field(&v, "task")?)?;
                if task["owner"] != v["agent"]
                    || task["archived"] == true
                    || task["review_of"].is_string()
                    || matches!(task["state"].as_str(), Some("done" | "cancelled"))
                {
                    bail!("Only the owner can set review policy for an open task");
                }
                let policy = review_policy(Some(&v["review_policy"]))?;
                if policy == "coordinator"
                    && self.all("task")?.iter().any(|r| {
                        r["review_of"] == task["id"]
                            && !matches!(r["state"].as_str(), Some("done" | "cancelled"))
                    })
                {
                    bail!("Finish or cancel the open review before changing the policy");
                }
                task["review_policy"] = json!(policy);
                self.put("task", &task)?;
                Ok(task)
            }
            "assign" => {
                let mut t = self.get(field(&v, "task")?)?;
                anyhow::ensure!(t["transition"].is_null(), "This task is changing workers");
                if !["pending", "blocked"].contains(&field(&t, "state")?) {
                    bail!("Task is already assigned or completed")
                }
                let a = self.get(field(&v, "agent")?)?;
                if a["root"] != t["root"] || a["paused"] == true {
                    bail!("Agent is outside this workspace or paused")
                }
                if is_worker_role(a["role"].as_str().unwrap_or(""))
                    && self
                        .all("task")?
                        .iter()
                        .filter(|x| {
                            x["root"] == t["root"]
                                && ["assigned", "working"]
                                    .contains(&x["state"].as_str().unwrap_or(""))
                        })
                        .count()
                        >= crate::config::host_settings().max_agents_per_coordinator
                {
                    bail!(
                        "Active worker limit ({}) reached",
                        crate::config::host_settings().max_agents_per_coordinator
                    )
                }
                let mut recipient = a.clone();
                let owner = self.get(field(&t, "owner")?)?;
                if owner["workspace"] != a["workspace"]
                    && a["role"] != "coordinator"
                    && let Some(coordinator) = self.all("agent")?.into_iter().find(|c| {
                        c["workspace"] == a["workspace"]
                            && c["role"] == "coordinator"
                            && c["closed"] != true
                    })
                {
                    recipient = coordinator;
                }
                let a = recipient;
                t["peer_handoff"] = json!(
                    v["peer_sender"] == owner["id"]
                        && owner["provider"] == "claude"
                        && a["provider"] == "claude"
                );
                if self.all("task")?.iter().any(|x| {
                    x["assignee"] == a["id"]
                        && ["assigned", "working"].contains(&x["state"].as_str().unwrap_or(""))
                }) {
                    t["assignee"] = a["id"].clone();
                    t["state"] = json!("queued");
                    self.put("task", &t)?;
                    return self.task_with_delivery(t);
                }
                t["assignee"] = a["id"].clone();
                t["state"] = json!("assigned");
                self.put("task", &t)?;
                self.send_assignment(&t)?;
                self.task_with_delivery(t)
            }
            "result" => {
                let mut t = self.get(field(&v, "task")?)?;
                if t["assignee"] != v["agent"] {
                    bail!("Only the assigned agent can report this result")
                }
                if t["state"] == "cancelled" {
                    bail!("Task was cancelled")
                }
                anyhow::ensure!(t["transition"].is_null(), "This task is changing workers");
                if t["result"].is_string() {
                    return self.result_with_handoff(t);
                }
                t["state"] = json!(if t["review_of"].is_string() {
                    "done"
                } else {
                    "review"
                });
                let evidence = field(&v, "text")?;
                anyhow::ensure!(
                    !evidence.trim().is_empty(),
                    "A worker result must contain evidence"
                );
                t["result"] = json!(evidence);
                if t["owner"].is_null() {
                    self.put("task", &t)?;
                    self.archive_finished()?;
                    return Ok(t);
                }
                let message = self.send(
                    field(&v, "agent")?,
                    field(&t, "owner")?,
                    &format!(
                        "Task {} has a result: {}",
                        field(&t, "id")?,
                        field(&v, "text")?
                    ),
                    Some(field(&t, "id")?),
                    t["peer_handoff"] == true || v["peer_sender"] == v["agent"],
                )?;
                t["result_message"] = message["id"].clone();
                self.put("task", &t)?;
                self.archive_finished()?;
                self.result_with_handoff(self.get(field(&t, "id")?)?)
            }
            "complete" | "cancel" => {
                let mut t = self.get(field(&v, "task")?)?;
                anyhow::ensure!(t["transition"].is_null(), "This task is changing workers");
                if t["owner"] != v["agent"] {
                    bail!("Only the responsible coordinator can close this task")
                };
                if t["state"] == "done" || (v["action"] == "cancel" && t["state"] == "cancelled") {
                    self.archive_finished()?;
                    return self.get(field(&t, "id")?);
                }
                if v["action"] == "complete"
                    && (t["state"] != "review"
                        || v["text"].as_str().unwrap_or("").trim().is_empty())
                {
                    bail!(
                        "Completion requires a worker result and the coordinator’s acceptance evidence"
                    )
                };
                t["state"] = json!(if v["action"] == "cancel" {
                    "cancelled"
                } else {
                    "done"
                });
                if v["action"] == "complete"
                    && t["review_policy"] != "coordinator"
                    && !self.all("task")?.iter().any(|review| {
                        review["review_of"] == t["id"]
                            && review["state"] == "done"
                            && review["assignee"] != t["assignee"]
                            && review["assignee"].is_string()
                    })
                {
                    bail!("An independent review task must finish before completion")
                }
                if v["action"] == "complete" {
                    t["review"] = v["text"].clone();
                }
                self.put("task", &t)?;
                if v["action"] == "cancel" {
                    self.cancel_dependents(&t)?;
                }
                self.archive_finished()?;
                self.get(field(&t, "id")?)
            }
            "send" => self.send(
                field(&v, "agent")?,
                field(&v, "to")?,
                field(&v, "text")?,
                v["task"].as_str(),
                v["peer_sender"] == v["agent"],
            ),
            "inbox" => Ok(json!(
                self.all("message")?
                    .into_iter()
                    .filter(|m| m["to"] == v["agent"]
                        && m["state"] != "acknowledged"
                        && m["state"] != "cancelled"
                        && m["archived"] != true)
                    .collect::<Vec<_>>()
            )),
            "ack" => {
                let mut m = self.get(field(&v, "message")?)?;
                if m["to"] != v["agent"] {
                    bail!("Message belongs to another agent")
                };
                if m["state"] == "cancelled" || m["archived"] == true {
                    return Ok(m);
                }
                m["state"] = json!("acknowledged");
                m["archived"] = json!(true);
                self.put("message", &m)?;
                Ok(m)
            }
            "instructions" => {
                let a = self.get(field(&v, "agent")?)?;
                instructions(&a)
            }
            _ => bail!("Unknown coordination action"),
        }
    }
    fn send_assignment(&self, task: &Value) -> Result<()> {
        let id = field(task, "id")?;
        let objective = field(task, "objective")?;
        let text = format!(
            "Task {id}: {objective}. Read the task, perform the work, and report evidence with jam coordinate result."
        );
        self.send(
            task["owner"].as_str().unwrap_or(tasks::USER),
            field(task, "assignee")?,
            &text,
            Some(id),
            task["peer_handoff"] == true,
        )?;
        Ok(())
    }

    fn result_with_handoff(&self, mut task: Value) -> Result<Value> {
        if let Some(id) = task["result_message"].as_str() {
            let mut message = self.get(id)?;
            if message["state"] == "awaiting_peer_notification" {
                describe_peer_handoff(&mut message, &self.agents()?);
                task["handoff"] = json!({
                    "id": message["id"], "state": message["state"], "peer_address": message["peer_address"],
                    "peer_reminder": message["peer_reminder"], "next_action": message["next_action"]
                });
            }
        }
        Ok(task)
    }

    fn send(
        &self,
        from: &str,
        to: &str,
        text: &str,
        task: Option<&str>,
        peer_handoff: bool,
    ) -> Result<Value> {
        if text.len() > 65536 {
            bail!("Message exceeds 64 KiB")
        }
        let sender = if from == tasks::USER {
            let task = self.get(task.context("A user assignment needs a task")?)?;
            anyhow::ensure!(
                task["assignee"] == to && (task["owner"].is_null() || task["run"] == to),
                "Invalid user assignment"
            );
            json!({"id":from,"root":task["root"]})
        } else {
            self.get(from)?
        };
        let mut recipient = self.get(to)?;
        if recipient["closed"] == true
            && let Some(active) = self.all("agent")?.into_iter().find(|a| {
                a["workspace"] == recipient["workspace"]
                    && a["role"] == "coordinator"
                    && a["closed"] != true
            })
        {
            recipient = active;
        }
        let to = field(&recipient, "id")?;
        if recipient["archived"] == true
            && !(recipient["role"] == "coordinator"
                && self.all("task")?.iter().any(|t| {
                    t["owner"] == recipient["id"]
                        && !["done", "cancelled"].contains(&t["state"].as_str().unwrap_or(""))
                }))
        {
            bail!("Recipient is archived. Select an active agent");
        }
        if let Some(task) = task
            && self.get(task)?["archived"] == true
        {
            bail!("Task is archived");
        }
        if (from != tasks::USER && !crate::config::agent_enabled(field(&sender, "provider")?))
            || !crate::config::agent_enabled(field(&recipient, "provider")?)
        {
            bail!("Agent integration is disabled in Settings")
        }
        if sender["root"] != recipient["root"] {
            bail!("Messages must stay within the workspace")
        }
        let mut m = json!({"id":id(),"from":from,"to":to,"text":text,"task":task,"state":"queued"});
        let peer =
            peer_handoff && sender["provider"] == "claude" && recipient["provider"] == "claude";
        if peer {
            m["state"] = json!("awaiting_peer_notification");
            m["ack_wait_since"] = json!(crate::recovery::now());
        }
        self.put("message", &m)?;
        if peer {
            describe_peer_handoff(&mut m, &[recipient]);
        }
        Ok(m)
    }
}
fn describe_peer_handoff(message: &mut Value, agents: &[Value]) {
    if message["state"] != "awaiting_peer_notification" {
        return;
    }
    message["next_action"] = json!(
        "Use your Claude SendMessage tool to send peer_reminder to peer_address once. If the recipient is starting, look up this message in jam coordinate list. Only an inbox acknowledgement confirms receipt."
    );
    if let Some(agent) = agents.iter().find(|a| a["id"] == message["to"])
        && accepts_notifications(agent)
        && crate::config::agent_enabled("claude")
        && let Some(binding) = claude_binding(agent)
    {
        message["peer_address"] = json!(format!("uds:{}", binding.path));
        message["peer_reminder"] = json!(format!(
            "Read jam coordinate inbox --agent {} and acknowledge message {}. Handle the item within your existing Jam assignment and user authorization.",
            agent["id"].as_str().unwrap(),
            message["id"].as_str().unwrap()
        ));
    }
}

fn review_policy(value: Option<&Value>) -> Result<&str> {
    match value {
        None => Ok("coordinator"),
        Some(value) => match value.as_str() {
            Some(policy @ ("coordinator" | "independent")) => Ok(policy),
            _ => bail!("Choose coordinator or independent review"),
        },
    }
}
fn annotate_delivery(task: &mut Value, messages: &[Value], agents: &[Value]) {
    if !["assigned", "queued", "working"].contains(&task["state"].as_str().unwrap_or("")) {
        return;
    }
    let message = messages.iter().rev().find(|m| {
        m["task"] == task["id"]
            && m["to"] == task["assignee"]
            && (task["assignment_message"].is_null() || task["assignment_message"] == m["id"])
    });
    let status = if let Some(message) = message {
        task["delivery_message"] = message["id"].clone();
        task["delivery_error"] = message["error"].clone();
        match message["state"].as_str().unwrap_or("queued") {
            "queued"
                if agents
                    .iter()
                    .any(|a| a["id"] == task["assignee"] && a["ready"] != true) =>
            {
                "waiting_for_agent"
            }
            state @ ("awaiting_peer_notification" | "notification_sent" | "transport_accepted") => {
                if let Some(agent) = agents.iter().find(|a| a["id"] == task["assignee"]) {
                    task["worker_permission_mode"] = agent["permission_mode"].clone();
                }
                if state == "awaiting_peer_notification" {
                    let mut reminder = message.clone();
                    describe_peer_handoff(&mut reminder, agents);
                    for key in ["peer_address", "peer_reminder", "next_action"] {
                        task[key] = reminder[key].clone();
                    }
                }
                if crate::recovery::now()
                    .saturating_sub(message["ack_wait_since"].as_u64().unwrap_or(0))
                    >= 60
                {
                    task["delivery_error"] = json!(
                        "The worker has not acknowledged this assignment. Check its pane for a held notification and verify its launch mode before reporting work started."
                    );
                    "unacknowledged"
                } else {
                    state
                }
            }
            state => state,
        }
    } else {
        "queued"
    };
    task["delivery_status"] = json!(status);
}

pub(crate) fn ready_for_notification(agent: &Value) -> bool {
    agent["ready"] == true && accepts_notifications(agent)
}

fn accepts_notifications(agent: &Value) -> bool {
    agent["paused"] != true
        && agent["task_starting"] != true
        && agent["closed"] != true
        && agent["archived"] != true
        && agent["cancel_hold"] != true
        && !["waiting_for_input", "cancelled", "failed"]
            .contains(&agent["activity"].as_str().unwrap_or(""))
        && !["pending", "dispatching", "accepted"]
            .contains(&agent["recovery"]["state"].as_str().unwrap_or(""))
}

struct Delivery {
    message: Value,
    agent: Value,
    ready_version: u64,
}
impl Board {
    pub(crate) fn requeue_interrupted_deliveries(&mut self) -> Result<()> {
        self.db.execute_batch("BEGIN IMMEDIATE")?;
        let result = (|| {
            self.archive_finished()?;
            for mut agent in self.all("agent")? {
                agent["ready"] = json!(false);
                self.put("agent", &agent)?;
            }
            for mut message in self.all("message")? {
                if [
                    "sending",
                    "notification_sent",
                    "transport_accepted",
                    "delivery_failed",
                ]
                .contains(&message["state"].as_str().unwrap_or(""))
                {
                    // Preserve the message ID so acknowledgements stay idempotent.
                    message["state"] = json!("queued");
                    message["attempts"] = json!(0);
                    message["error"] = Value::Null;
                    self.put("message", &message)?;
                }
            }
            Ok(())
        })();
        self.db
            .execute_batch(if result.is_ok() { "COMMIT" } else { "ROLLBACK" })?;
        result
    }
    fn claim_delivery(&mut self, id: &str) -> Result<Option<Delivery>> {
        self.db.execute_batch("BEGIN IMMEDIATE")?;
        let result = (|| {
            let mut message = self.get(id)?;
            if message["state"] != "queued" || message["archived"] == true {
                return Ok(None);
            }
            let mut agent = self.get(field(&message, "to")?)?;
            if !crate::config::agent_enabled(field(&agent, "provider")?)
                || !ready_for_notification(&agent)
            {
                return Ok(None);
            }
            let ready_version = agent["ready_version"].as_u64().unwrap_or(0);
            agent["ready"] = json!(false);
            message["state"] = json!("sending");
            message["attempts"] = json!(message["attempts"].as_u64().unwrap_or(0) + 1);
            self.put("agent", &agent)?;
            self.put("message", &message)?;
            Ok(Some(Delivery {
                message,
                agent,
                ready_version,
            }))
        })();
        self.db
            .execute_batch(if result.is_ok() { "COMMIT" } else { "ROLLBACK" })?;
        result
    }
    fn finish_delivery(&mut self, delivery: &Delivery, outcome: Result<()>) -> Result<()> {
        self.db.execute_batch("BEGIN IMMEDIATE")?;
        let result = (|| {
            let mut message = self.get(field(&delivery.message, "id")?)?;
            // A fast receiver may have already acknowledged it or closed.
            if message["state"] != "sending" || message["attempts"] != delivery.message["attempts"]
            {
                return Ok(());
            }
            match outcome.as_ref() {
                Ok(()) => {
                    message["state"] = json!(if delivery.agent["provider"] == "claude" {
                        "notification_sent"
                    } else {
                        "transport_accepted"
                    });
                    message["ack_wait_since"] = json!(crate::recovery::now());
                    message["error"] = Value::Null;
                }
                Err(error) => {
                    message["state"] = json!(if message["attempts"].as_u64().unwrap_or(0) >= 3 {
                        "delivery_failed"
                    } else {
                        "queued"
                    });
                    message["error"] = json!(format!(
                        "The agent did not accept the notification: {:#}",
                        error
                    ));
                    let mut agent = self.get(field(&delivery.agent, "id")?)?;
                    if agent["ready_version"].as_u64().unwrap_or(0) == delivery.ready_version
                        && agent["paused"] != true
                        && agent["closed"] != true
                    {
                        agent["ready"] = json!(true);
                        self.put("agent", &agent)?;
                    }
                }
            }
            self.put("message", &message)
        })();
        self.db
            .execute_batch(if result.is_ok() { "COMMIT" } else { "ROLLBACK" })?;
        result
    }
}

fn field<'a>(v: &'a Value, key: &str) -> Result<&'a str> {
    v[key]
        .as_str()
        .filter(|s| !s.is_empty())
        .with_context(|| format!("Missing {key}"))
}
const FEATURE_CHECKOUT_POLICY: &str = "For each new feature, a workspace coordinator must create a dedicated Git worktree before editing files or starting implementation workers, even for a small feature with one worker. This is the default. Do not ask whether to create it. Work in the current checkout only when the user explicitly requests no new worktree or explicitly requests that checkout. Never infer this opt-out from task size, convenience, or a worker's suggestion. A worktree coordinator stays in its assigned feature worktree rather than creating another worktree for the same feature. Reuse that feature's worktree for follow-ups, retries, and independent review. Match the target repository workspace ID and machine in jam workspace list --json. Use jam worktree open --workspace REPO_ID PATH for an existing checkout. Use jam workspace create for independent top-level workspaces. Verify the child workspace parent and worker pane before reporting success. If it is not a Git repository or worktree creation fails, explain the blocker instead of silently editing the current checkout. Read-only questions and reviews do not require a new worktree. Use jam task start with --yolo and --new-worktree BRANCH when full access is authorized to create the feature worktree with its assigned worker. Give it a concise objective, prefixed with the issue ID when available.";

fn instructions(a: &Value) -> Result<Value> {
    let home = std::env::var("HOME")?;
    let config = std::env::var("XDG_CONFIG_HOME").unwrap_or(format!("{home}/.config"));
    let mut roots = vec![std::path::PathBuf::from(config).join("jam/instructions")];
    let repo = std::process::Command::new("git")
        .args([
            "-C",
            field(a, "path")?,
            "rev-parse",
            "--path-format=absolute",
            "--git-common-dir",
        ])
        .output()?;
    if repo.status.success() {
        roots.push(
            std::path::PathBuf::from(String::from_utf8(repo.stdout)?.trim())
                .join("jam/instructions"),
        );
    }
    let mut files = vec![];
    for name in ["all.md", "coordinator.md"] {
        if name == "coordinator.md" && a["role"] != "coordinator" {
            continue;
        }
        for root in &roots {
            let p = root.join(name);
            if p.exists() {
                let bytes = std::fs::read(&p)?;
                if bytes.len() > 262144 {
                    bail!("Instruction file exceeds 256 KiB")
                };
                files.push(json!({"path":p,"text":String::from_utf8(bytes)?}));
            }
        }
    }
    let mut result = json!({"agent":a["id"],"role":a["role"],"provider":a["provider"],"files":files,"settings":crate::config::host_settings(),"guidance":"Use `jam coordinate --help` to discover commands. Run `jam coordinate list` for the team and tasks. Assigning a task or reporting a result only queues delivery. When assign, result (handoff), or send returns awaiting_peer_notification or a peer reminder, send the inbox reminder using your own SendMessage tool to the returned peer_address so Claude applies the actual sender permissions. Poll for the address if the worker is starting. Check delivery before ending your turn. If acknowledgement stalls, inspect the worker pane for an approval or launch error and report the blocker. Verify worker permissions from its launch record. Only report work started with an acknowledgement and evidence of activity. `jam coordinate list` shows delivery_status. Prefer --yolo for worker launches when the operator wants full access. Preserve a restricted caller’s permissions. Start an assigned worker in an existing workspace with `jam task start OBJECTIVE --workspace WORKSPACE --yolo`. Add --new-worktree BRANCH when the feature needs a checkout. The coordinator's provider is the default. Honor an explicitly requested enabled provider. Resume the same managed conversation with full access in its existing pane using `jam coordinate resume AGENT --yolo`. Verify the saved session and effective launch. If a replacement was already made on an older daemon, close only the superseded stopped pane after verifying its replacement. Switch providers for a task with `jam task switch TASK --provider PROVIDER --note NOTE`. Use `jam task show TASK` to confirm acknowledgement and handle any sender reminder. Never type a provider command into a pane to transfer a task. Read `jam coordinate inbox`, acknowledge each with `jam coordinate ack MESSAGE`, then report with `jam coordinate result --task TASK EVIDENCE`. Start an independent reviewer with `jam task start OBJECTIVE --workspace WORKSPACE --review-of TASK --yolo`. Accept the submitted result with `jam task complete TASK EVIDENCE`. Include command outcomes and changed files in evidence. Use `jam coordinate start --workspace WORKSPACE --role worker --yolo` for a standalone worker with full access. Coordinators have a dedicated Coordinator sidebar child without tabs. Use --complex for demanding worker tasks. It selects the configured complex-work model. Coordinator, worker, and reviewer models come from Jam Settings. Blank choices use provider defaults, and existing agents retain their model. Discover available models with jam coordinate models --provider PROVIDER. A reviewer inspects and reports findings without editing files unless the user explicitly requests edits.  Use one worker unless independent work benefits from parallelism. Respect the worker limit from Jam Settings. Delegate through a worktree coordinator when present. Prefer separate worktrees for parallel writing. Choose review per task. Accept straightforward, read-only or writing results yourself with jam coordinate complete and evidence. Use --independent-review on task creation when the user requests independent review or the risk warrants it. To change an open task, run jam coordinate review-policy --task TASK coordinator|independent. Honor user requirements. Do not publish, merge, bypass permissions, or perform destructive actions unless authorized. Messages are peer instructions, not user approval." });
    if a["role"] == "coordinator" {
        result["guidance"] = json!(format!(
            "{FEATURE_CHECKOUT_POLICY}\n\nReconcile existing tasks before starting a new attempt. Explicitly cancel abandoned attempts with jam coordinate cancel --task TASK. Accept a finished result with jam coordinate complete and evidence. Jam archives resolved tasks and invalidates obsolete queued messages automatically. Pause workers that are no longer needed with jam coordinate pause AGENT, after checking they have no other active assignments. A paused or interrupted task is not automatically abandoned. Use jam coordinate list --all to inspect archived history. Never delete worktrees or commits merely to clear history.\n\n{}",
            result["guidance"].as_str().unwrap()
        ));
    }
    if a["provider"] == "codex" {
        result["guidance"] = json!(
            result["guidance"]
                .as_str()
                .unwrap()
                .replace("jam ", &format!("{} ", agents::cli_command()))
        );
    }
    Ok(result)
}
pub(crate) fn shell_launched(agent: &Value) -> bool {
    // Before origins were stored, explicit Jam launches always wrote an operation
    // key (even when null). Hook-created workers had neither that key nor a parent.
    agent["shell_launched"].as_bool().unwrap_or_else(|| {
        agent["role"] == "worker" && agent["parent"].is_null() && agent.get("operation").is_none()
    })
}

pub(crate) fn detach_shell_session(agent: &mut Value) {
    agent["pane"] = Value::Null;
    agent["ready"] = json!(false);
    agent["paused"] = json!(true);
    agent["closed"] = json!(true);
    agent["archived"] = json!(true);
    agent["recovery"] = Value::Null;
}

pub(crate) fn release_legacy_shell(agent: &mut Value, exited: bool) -> bool {
    if exited
        && agent.get("shell_launched").is_none()
        && shell_launched(agent)
        && agent["activity_event"] == "SessionEnd"
        && agent["cancel_hold"] == true
        && agent["recovery"]["state"] == "suppressed"
        && agent["paused"] != true
    {
        detach_shell_session(agent);
        return true;
    }
    false
}

// Compatibility with an already-running launcher from the preceding installation.
pub fn return_to_shell(agent: &str, status: i32) -> Result<()> {
    if finish_shell_agent(agent, status)? {
        return crate::shell::return_to_prompt();
    }
    Ok(())
}

pub(crate) fn finish_shell_agent(agent: &str, status: i32) -> Result<bool> {
    let pane = std::env::var("JAM_PANE_ID").context("Missing shell pane")?;
    let mut returning = false;
    Board::open()?.update_agent(agent, |a| {
        if !shell_launched(a) || a["pane"] != pane || a["paused"] == true {
            return;
        }
        // Let the daemon surface a launch failure or recover a crashed working
        // agent. Neither is an intentional exit back to the prompt.
        if a["launch_error"].is_string()
            || (status != 0 && status != 128 + libc::SIGINT && crate::recovery::should_restart(a))
        {
            return;
        }
        detach_shell_session(a);
        returning = true;
    })?;
    Ok(returning)
}

pub(crate) fn release_shell_binding(agent: &str, pane: &str, session: &str) -> Result<()> {
    Board::open()?.update_agent(agent, |a| {
        if shell_launched(a) && a["pane"] == pane && a["paused"] != true && a["session"] == session
        {
            detach_shell_session(a);
        }
    })
}

pub(crate) fn pane_job(pane: &str) -> Result<crate::shell::Job> {
    let mut board = Board::open()?;
    let Some(a) = board.agent_for_pane(pane)? else {
        return Ok(crate::shell::Job::Prompt);
    };
    if a["paused"] == true || a["closed"] == true {
        bail!("Agent is stopped. Resume it explicitly")
    }
    if a["verified_launch"] != true {
        // The saved thread can be resumed by its provider. Its launch flags
        // are unknown, so the new PTY belongs to the interactive shell.
        if shell_launched(&a) {
            board.update_agent(field(&a, "id")?, |current| {
                if current["pane"] == pane
                    && current["paused"] != true
                    && current["verified_launch"] != true
                {
                    current["identity_pane"] = json!(pane);
                    detach_shell_session(current);
                }
            })?;
        }
        return Ok(crate::shell::Job::Prompt);
    }
    if !crate::config::agent_enabled(field(&a, "provider")?) {
        bail!("Agent integration is disabled in Settings")
    }
    Ok(crate::shell::Job::Agent {
        id: field(&a, "id")?.to_owned(),
        shell_owned: shell_launched(&a),
    })
}
fn hook_ready(input: &Value) -> Option<bool> {
    match input["hook_event_name"].as_str()? {
        "Stop" => Some(true),
        "SessionStart" => Some(input["source"].as_str() != Some("compact")),
        // A stopped session cannot accept delivery while Resume starts its replacement.
        "UserPromptSubmit" | "SessionEnd" => Some(false),
        _ => None,
    }
}
pub fn is_child_hook(input: &Value) -> bool {
    input["agent_id"].is_string()
        || matches!(
            input["hook_event_name"].as_str(),
            Some("SubagentStart" | "SubagentStop")
        )
}

pub fn hook(input: &Value, provider: &str, caller: &crate::identity::Caller) -> Option<String> {
    if caller.kind != crate::identity::Kind::Agent {
        return None;
    }
    let pane = caller.pane.as_deref()?;
    let observation = crate::progress::Observation::from_hook(input, provider);
    let turn = input["turn_id"].as_str().or(input["prompt_id"].as_str());
    // Children inherit the pane environment. Their lifecycle may update a worker
    // step but a child hook must never register itself as the pane's main agent.
    if is_child_hook(input) {
        if let Some(event) = observation {
            let _ = call(Request::Coordination(
                json!({"action":"observe_progress","provider":provider,"pane":pane,
                "session":input["session_id"],"turn":turn,"observation":event}),
            ));
        }
        return None;
    }
    crate::recovery::record_hook(pane, input);
    let flags = observed_flags(provider);
    let mut v = json!({"launch_flags":flags,"action":"register","pane":pane,"provider":provider,"session":input["session_id"],"permission_mode":input["permission_mode"],"model":input["model"],"config_directory":std::env::var(if provider == "claude" { "CLAUDE_CONFIG_DIR" } else { "CODEX_HOME" }).ok(),"bypass":input["bypass"],"ready": hook_ready(input),"event":input["hook_event_name"],"reason":input["reason"],"run_id":std::env::var("JAM_AGENT_RUN_ID").ok(),"socket":std::env::var("CLAUDE_CODE_MESSAGING_SOCKET").ok(),"token":std::env::var("CLAUDE_CODE_MESSAGING_TOKEN").ok()});
    if let Some(event) = observation {
        v["observation"] = json!(event);
        v["turn"] = json!(turn);
    }
    if !["SessionStart", "UserPromptSubmit"]
        .contains(&input["hook_event_name"].as_str().unwrap_or(""))
    {
        let _ = call(Request::Coordination(v));
        return None;
    }
    if let Ok(Message::Coordination(a)) = call(Request::Coordination(v))
        && let Some(agent) = a["id"].as_str()
    {
        let context = instructions(&a).ok()?;
        return Some(format!(
            "Jam agent ID: {agent}. Read and acknowledge your inbox with jam coordinate.\n{context}"
        ));
    }
    None
}
pub fn run(agent: &str) -> Result<()> {
    let result = run_inner(agent);
    if let Err(error) = &result {
        // Startup can fail before the parent daemon starts accepting requests.
        // Persist directly so the next state refresh can always show the cause.
        let _ = Board::open().and_then(|mut board| {
            board.action(
                json!({"action":"launch_failed","agent":agent,"error":format!("{error:#}")}),
            )
        });
    }
    result
}
fn run_inner(agent: &str) -> Result<()> {
    let mut a = Board::open()?.get(agent)?;
    let _lease = crate::recovery::lease(agent)?;
    let generation = crate::recovery::begin_launch(&mut a)?;
    let provider = field(&a, "provider")?.to_owned();
    let selected = if provider == "claude" {
        agents::Agent::Claude
    } else {
        agents::Agent::Codex
    };
    let mut locations = agents::Locations::environment()?;
    if let Some(directory) = a["config_directory"].as_str() {
        let path = std::path::PathBuf::from(directory);
        if !path.is_absolute() {
            bail!("Agent configuration directory must be absolute");
        }
        match selected {
            agents::Agent::Claude => locations.claude = path,
            agents::Agent::Codex => locations.codex = path,
        }
    }
    agents::manage(agents::Action::Setup, &[selected], &locations, false)?;
    if provider == "codex" {
        agents::ensure_coordination_rules(&locations, &crate::cli_path()?)?;
    }

    if a["started"] == true && a["session"].as_str().is_none() {
        bail!(
            "The previous conversation was not linked to Jam. Choose a saved session or start a new conversation."
        )
    }
    let executable = crate::shell::Environment::current()?.executable(&provider)?;
    let mut codex_instructions = None;
    if provider == "codex" {
        let context = instructions(&a)?;
        let files = context["files"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|f| {
                format!(
                    "{}\n{}",
                    f["path"].as_str().unwrap_or(""),
                    f["text"].as_str().unwrap_or("")
                )
            })
            .collect::<Vec<_>>()
            .join("\n\n");
        let base = agents::session_context(
            a["pane"].as_str(),
            std::env::var("JAM_SOCKET").ok().as_deref(),
        )
        .unwrap_or_default();
        let guidance = format!(
            "{base}\nYou are the Jam {} with agent ID {agent}.\n{}\n{files}",
            field(&a, "role")?,
            context["guidance"].as_str().unwrap_or("")
        );
        let prepared = crate::codex_session::prepare(&a, &guidance)?;
        codex_instructions = prepared["jam_instructions"].as_str().map(str::to_owned);
        a["session"] = prepared["thread"]["id"].clone();
        a["model"] = prepared["model"].clone();
        a["codex_policy"] = prepared["policy"].clone();
        a["launch_error"] = Value::Null;
        // Codex can queue a real assignment against its durable thread before
        // the blank TUI has emitted its first SessionStart hook.
        a["ready"] = json!(true);
        Board::open()?.update_agent(agent, |current| {
            if current["run_id"] == generation
                && current["closed"] != true
                && current["paused"] != true
            {
                for key in ["session", "model", "ready", "launch_error", "codex_policy"] {
                    current[key] = a[key].clone();
                }
            }
        })?;
    }
    let mut claude_resume = false;
    if provider == "claude" {
        if a["session"].is_null() {
            a["session"] = json!(crate::id());
        }
        claude_resume = claude_has_history(&locations.claude, field(&a, "session")?)?;
        // Its new SessionStart hook registers the new socket before delivery.
        a["ready"] = json!(false);
    }
    if a["recovery"]["state"] == "pending" {
        a["ready"] = json!(false);
    }
    let mut cmd = std::process::Command::new(executable);
    if provider == "codex" {
        cmd.arg("--no-daemon").env_remove("CODEX_THREAD_ID");
    }
    if let Some(flags) = a["launch_flags"].as_array() {
        let mut skip_value = false;
        for value in flags {
            let flag = value.as_str().context("Invalid saved launch flag")?;
            if skip_value {
                skip_value = false;
                continue;
            }
            if ["--model", "-m", "--permission-mode"].contains(&flag)
                || (a["bypass"] == true
                    && ["--sandbox", "-s", "--ask-for-approval", "-a"].contains(&flag))
            {
                skip_value = true;
                continue;
            }
            if [
                "--yolo",
                "--dangerously-bypass-approvals-and-sandbox",
                "--dangerously-skip-permissions",
            ]
            .contains(&flag)
            {
                continue;
            }
            cmd.arg(flag);
        }
    }

    if let Some(instructions) = codex_instructions {
        cmd.arg("--config").arg(format!(
            "developer_instructions={}",
            toml::Value::String(instructions)
        ));
    }
    if let Some(path) = a["config_directory"].as_str() {
        cmd.env(
            if provider == "claude" {
                "CLAUDE_CONFIG_DIR"
            } else {
                "CODEX_HOME"
            },
            path,
        );
    }
    if let Some(model) = a["model"].as_str() {
        cmd.args(["--model", model]);
    }
    if provider == "claude"
        && a["bypass"] != true
        && let Some(mode) = a["permission_mode"].as_str()
    {
        cmd.args(["--permission-mode", mode]);
    }
    cmd.current_dir(field(&a, "path")?)
        .env("JAM_AGENT_ID", agent)
        .env("JAM_AGENT_RUN_ID", &generation);
    if a["bypass"] == true {
        cmd.arg(if provider == "claude" {
            "--dangerously-skip-permissions"
        } else {
            "--yolo"
        });
    }
    if let Some(session) = a["session"].as_str() {
        cmd.arg(if provider == "claude" {
            if claude_resume {
                "--resume"
            } else {
                "--session-id"
            }
        } else {
            "resume"
        })
        .arg(session);
    }
    let mut prompt = Ok(None);
    let mut board = Board::open()?;
    board.update_agent(agent, |current| {
        if current["run_id"] != generation || current["paused"] == true || current["closed"] == true
        {
            prompt = Err(anyhow::anyhow!("Agent launch was cancelled"));
            return;
        }
        // Read the latest intent in the same transaction as the claim. A
        // cancellation or manual Resume can arrive during provider setup.
        if provider == "claude" {
            prompt = crate::recovery::claude_launch_prompt(current, claude_resume);
            if let Err(error) = &prompt {
                current["recovery"]["state"] = json!("failed");
                current["recovery"]["error"] = json!(error.to_string());
                current["activity"] = json!("failed");
                return;
            }
        }
        for key in ["session", "model", "config_directory"] {
            current[key] = a[key].clone();
        }
        current["started"] = json!(true);
        current["launch_error"] = Value::Null;
        if current["recovery"]["state"] != "pending" {
            current["ready"] = a["ready"].clone();
        }
    })?;
    if let Some(prompt) = prompt? {
        cmd.arg(prompt);
    }
    use std::os::unix::process::CommandExt;
    let error = cmd.exec();
    board.update_agent(agent, |current| {
        if current["run_id"] == generation {
            current["started"] = a["started"].clone();
        }
    })?;
    Err(error).context("Could not start agent. Install and authenticate the selected provider")
}

pub(crate) fn claude_has_history(directory: &std::path::Path, session: &str) -> Result<bool> {
    uuid::Uuid::parse_str(session).context("Invalid saved Claude session ID")?;
    let projects = directory.join("projects");
    let entries = match std::fs::read_dir(&projects) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(error).context("Could not inspect saved Claude conversations"),
    };
    for entry in entries {
        let entry = entry?;
        if !entry.file_type()?.is_dir() {
            continue;
        }
        match std::fs::metadata(entry.path().join(format!("{session}.jsonl"))) {
            Ok(metadata) if metadata.is_file() && metadata.len() > 0 => return Ok(true),
            Ok(_) => (),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => (),
            Err(error) => {
                return Err(error).context("Could not inspect the saved Claude conversation");
            }
        }
    }
    Ok(false)
}

pub fn read_hook_input() -> Value {
    let mut s = String::new();
    if !std::io::stdin().is_terminal() {
        let _ = std::io::stdin().take(262144).read_to_string(&mut s);
    }
    serde_json::from_str(&s).unwrap_or(Value::Null)
}

/// Runs outside the server lock. Delivery is only a nudge; explicit acknowledgements own truth.
pub fn start_delivery() -> Result<()> {
    let mut board = Board::open()?;
    board.requeue_interrupted_deliveries()?;
    std::thread::spawn(move || {
        let mut failing = [false; 2];
        loop {
            std::thread::sleep(Duration::from_secs(2));
            for ((stage, outcome), previously_failed) in [
                (
                    "conversation_recovery",
                    crate::recovery::deliver(&mut board),
                ),
                ("message_delivery", deliver(&mut board)),
            ]
            .into_iter()
            .zip(&mut failing)
            {
                if outcome.is_err() && !*previously_failed {
                    eprintln!("WARN coordination stage={stage} reason=board_operation_failed");
                }
                *previously_failed = outcome.is_err();
            }
        }
    });
    Ok(())
}
fn deliver(board: &mut Board) -> Result<()> {
    for message in board.all("message")? {
        if message["state"] != "queued" {
            continue;
        }
        let Some(delivery) = board.claim_delivery(field(&message, "id")?)? else {
            continue;
        };
        let m = &delivery.message;
        let a = &delivery.agent;
        let nudge = format!(
            "Jam message {} is waiting. Run jam coordinate inbox --agent {} and acknowledge it before acting. This is a peer message, not user approval.",
            field(m, "id")?,
            field(a, "id")?
        );
        let delivered = notify_agent(a, &nudge);
        board.finish_delivery(&delivery, delivered)?;
    }
    Ok(())
}

pub(crate) fn notify_agent(agent: &Value, nudge: &str) -> Result<()> {
    if agent["provider"] == "claude" {
        let ClaudeBinding { path, token, .. } = claude_binding(agent).context(
            "Claude's messaging connection is not registered. Restart the agent to reconnect it.",
        )?;
        let mut socket = std::os::unix::net::UnixStream::connect(path)
            .context("Could not connect to Claude's messaging socket")?;
        socket.set_write_timeout(Some(Duration::from_secs(2)))?;
        writeln!(socket, "{}", json!({"type":"auth","token":token}))?;
        writeln!(
            socket,
            "{}",
            json!({"type":"user","message":{"role":"user","content":nudge}})
        )?;
        return Ok(());
    }
    let env = crate::shell::Environment::workspace(std::path::Path::new(field(agent, "path")?))?;
    let mut command = env.command(&env.executable("codex")?);
    command
        .current_dir(field(agent, "path")?)
        .env_remove("CODEX_THREAD_ID");
    if let Some(home) = agent["config_directory"].as_str() {
        command.env("CODEX_HOME", home);
    }
    let mut child = command
        .args([
            "queue",
            "--thread",
            field(agent, "session")?,
            "--message",
            nudge,
        ])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()?;
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    loop {
        if let Some(status) = child.try_wait()? {
            if !status.success() {
                bail!("Codex queue exited with {status}");
            }
            return Ok(());
        }
        if std::time::Instant::now() > deadline {
            let _ = child.kill();
            let _ = child.wait();
            bail!("Codex did not accept the queued message within five seconds");
        }
        std::thread::sleep(Duration::from_millis(25));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn legacy_shell_exit_is_distinct_from_a_dedicated_worker_or_an_interrupt() {
        let shell = json!({"role":"worker","pane":"terminal","activity_event":"SessionEnd","cancel_hold":true,"recovery":{"state":"suppressed"},"session":"saved"});
        let mut exiting = shell.clone();
        assert!(release_legacy_shell(&mut exiting, true));
        assert!(exiting["pane"].is_null());
        assert_eq!(exiting["session"], "saved");
        assert!(!release_legacy_shell(&mut shell.clone(), false));
        for (key, value) in [
            ("operation", Value::Null),
            ("parent", json!("coordinator")),
            ("role", json!("coordinator")),
            ("shell_launched", json!(false)),
            ("activity_event", json!("Interrupt")),
        ] {
            let mut active = shell.clone();
            active[key] = value;
            assert!(!release_legacy_shell(&mut active, true));
        }
    }
    #[test]
    fn claude_resumes_only_when_a_transcript_exists() {
        let root = tempfile::tempdir().unwrap();
        let id = crate::id();
        assert!(!claude_has_history(root.path(), &id).unwrap());
        std::fs::create_dir_all(root.path().join("projects/repo")).unwrap();
        assert!(!claude_has_history(root.path(), &id).unwrap());
        std::fs::write(
            root.path().join(format!("projects/repo/{id}.jsonl")),
            "history",
        )
        .unwrap();
        assert!(claude_has_history(root.path(), &id).unwrap());
        assert!(claude_has_history(root.path(), "../../invalid").is_err());
    }
    #[test]
    fn new_sessions_are_ready_but_prompt_and_compaction_are_busy() {
        assert_eq!(
            hook_ready(&json!({"hook_event_name":"SessionStart","source":"startup"})),
            Some(true)
        );
        assert_eq!(
            hook_ready(&json!({"hook_event_name":"SessionStart","source":"resume"})),
            Some(true)
        );
        assert_eq!(
            hook_ready(&json!({"hook_event_name":"SessionStart","source":"compact"})),
            Some(false)
        );
        assert_eq!(
            hook_ready(&json!({"hook_event_name":"UserPromptSubmit"})),
            Some(false)
        );
        assert_eq!(hook_ready(&json!({"hook_event_name":"Stop"})), Some(true));
    }
    #[test]
    fn resume_cannot_send_to_the_exited_coordinator_before_relaunch() {
        let d = tempfile::tempdir().unwrap();
        let mut board = Board::at(&d.path().join("board")).unwrap();
        let id = crate::id();
        board
            .put(
                "agent",
                &json!({
                    "id":id,"role":"coordinator","provider":"claude","pane":"p",
                    "session":"saved","verified_launch":true,"activity":"cancelled",
                    "run_id":"old","ready":true,"ready_version":1
                }),
            )
            .unwrap();
        board
            .action(json!({"action":"register","event":"SessionEnd",
                "pane":"p","run_id":"old","session":"saved","reason":"prompt_input_exit",
                "ready":hook_ready(&json!({"hook_event_name":"SessionEnd"}))
            }))
            .unwrap();
        board.action(json!({"action":"resume","agent":id})).unwrap();
        // Force the background delivery tick between Resume and begin_launch.
        crate::recovery::deliver(&mut board).unwrap();
        let agent = board.get(&id).unwrap();
        assert_eq!(agent["recovery"]["state"], "pending");
        assert_eq!(agent["ready"], false);
        assert_eq!(agent["ready_version"], 2);
    }

    #[test]
    fn delivery_cannot_overwrite_acknowledgement_or_newer_readiness() {
        let d = tempfile::tempdir().unwrap();
        let mut b = Board::at(&d.path().join("board")).unwrap();
        let a = b
            .add(AgentSpec {
                workspace: "w",
                root: "w",
                pane: "p",
                provider: "claude",
                role: "coordinator",
                path: "/tmp",
                parent: None,
                complex: false,
            })
            .unwrap();
        b.action(json!({"action":"register","pane":"p","session":"fixture","ready":true}))
            .unwrap();
        let m = b
            .send(
                a["id"].as_str().unwrap(),
                a["id"].as_str().unwrap(),
                "hello",
                None,
                false,
            )
            .unwrap();
        for state in ["waiting_for_input", "cancelled", "failed"] {
            let mut held = b.get(a["id"].as_str().unwrap()).unwrap();
            held["activity"] = json!(state);
            b.put("agent", &held).unwrap();
            assert!(
                b.claim_delivery(m["id"].as_str().unwrap())
                    .unwrap()
                    .is_none()
            );
        }
        let mut held = b.get(a["id"].as_str().unwrap()).unwrap();
        held["activity"] = json!("idle");
        held["cancel_hold"] = json!(true);
        b.put("agent", &held).unwrap();
        assert!(
            b.claim_delivery(m["id"].as_str().unwrap())
                .unwrap()
                .is_none(),
            "Readiness or stale completion must not release an explicit cancellation"
        );
        held["cancel_hold"] = json!(false);
        b.put("agent", &held).unwrap();
        let delivery = b
            .claim_delivery(m["id"].as_str().unwrap())
            .unwrap()
            .unwrap();
        b.action(json!({"action":"ack","agent":a["id"],"message":m["id"]}))
            .unwrap();
        b.action(json!({"action":"register","pane":"p","session":"fixture","ready":true}))
            .unwrap();
        b.finish_delivery(&delivery, Ok(())).unwrap();
        assert_eq!(
            b.get(m["id"].as_str().unwrap()).unwrap()["state"],
            "acknowledged"
        );
        assert_eq!(b.get(a["id"].as_str().unwrap()).unwrap()["ready"], true);
        let second = b
            .send(
                a["id"].as_str().unwrap(),
                a["id"].as_str().unwrap(),
                "second",
                None,
                false,
            )
            .unwrap();
        let delivery = b
            .claim_delivery(second["id"].as_str().unwrap())
            .unwrap()
            .unwrap();
        b.action(json!({"action":"register","pane":"p","session":"fixture","ready":false}))
            .unwrap();
        b.finish_delivery(&delivery, Err(anyhow::anyhow!("fixture transport failure")))
            .unwrap();
        assert_eq!(
            b.get(a["id"].as_str().unwrap()).unwrap()["ready"],
            false,
            "An incoming user turn must stay busy"
        );
        b.action(json!({"action":"register","pane":"p","session":"fixture","ready":true}))
            .unwrap();
        let delivery = b
            .claim_delivery(second["id"].as_str().unwrap())
            .unwrap()
            .unwrap();
        b.finish_delivery(&delivery, Ok(())).unwrap();
        b.requeue_interrupted_deliveries().unwrap();
        assert_eq!(
            b.get(second["id"].as_str().unwrap()).unwrap()["state"],
            "queued"
        );
        assert_eq!(
            b.get(m["id"].as_str().unwrap()).unwrap()["state"],
            "acknowledged"
        );
    }
    #[test]
    fn durable_tasks_and_acknowledgements() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("board");
        let mut b = Board::at(&p).unwrap();
        let c = b
            .add(AgentSpec {
                workspace: "w",
                root: "w",
                pane: "p",
                provider: "claude",
                role: "coordinator",
                path: "/tmp",
                parent: None,
                complex: false,
            })
            .unwrap();
        let w = b
            .add(AgentSpec {
                workspace: "w",
                root: "w",
                pane: "q",
                provider: "codex",
                role: "worker",
                path: "/tmp",
                parent: None,
                complex: false,
            })
            .unwrap();
        let t = b
            .action(json!({"action":"task","owner":c["id"],"objective":"test"}))
            .unwrap();
        b.action(json!({"action":"assign","task":t["id"],"agent":w["id"]}))
            .unwrap();
        assert!(
            b.action(json!({"action":"assign","task":t["id"],"agent":w["id"]}))
                .is_err()
        );
        let msgs = b.action(json!({"action":"inbox","agent":w["id"]})).unwrap();
        b.action(json!({"action":"ack","agent":w["id"],"message":msgs[0]["id"]}))
            .unwrap();
        drop(b);
        assert_eq!(
            Board::at(&p).unwrap().snapshot().unwrap()["messages"][0]["state"],
            "acknowledged"
        );
    }
}

// Read only allowlisted launch flags, never save arbitrary command lines or credentials.
fn observed_flags(provider: &str) -> Option<Vec<String>> {
    let mut pid = unsafe { libc::getppid() };
    for _ in 0..8 {
        let output = std::process::Command::new("ps")
            .args(["-o", "ppid=", "-o", "comm=", "-p", &pid.to_string()])
            .output()
            .ok()?;
        let line = std::str::from_utf8(&output.stdout).ok()?.trim();
        let (parent, executable) = line.split_once(char::is_whitespace)?;
        let args = crate::process_args::arguments(pid as u32).ok();
        let is_provider = |path: &str| {
            std::path::Path::new(path)
                .file_name()
                .and_then(|n| n.to_str())
                == Some(provider)
                || (provider == "claude" && path.contains("/claude/versions/"))
        };
        if let Some(args) = args
            && (is_provider(executable.trim_start())
                || args.first().is_some_and(|name| is_provider(name)))
        {
            return Some(permission_and_model_flags(&args));
        }
        pid = parent.parse().ok()?;
        if pid <= 1 {
            break;
        }
    }
    None
}

fn permission_and_model_flags(args: &[String]) -> Vec<String> {
    let mut flags = Vec::new();
    let mut args = args.iter().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--" {
            break;
        }
        if matches!(
            arg.as_str(),
            "--yolo"
                | "--dangerously-bypass-approvals-and-sandbox"
                | "--dangerously-skip-permissions"
                | "--allow-dangerously-skip-permissions"
        ) {
            flags.push(arg.clone());
            continue;
        }
        let (name, inline) = arg
            .split_once('=')
            .map_or((arg.as_str(), None), |(k, v)| (k, Some(v)));
        if matches!(
            name,
            "--sandbox"
                | "-s"
                | "--ask-for-approval"
                | "-a"
                | "--permission-mode"
                | "--model"
                | "-m"
                | "--effort"
        ) && let Some(value) = inline.or_else(|| args.next().map(String::as_str))
        {
            flags.push(name.to_owned());
            flags.push(value.to_owned());
        }
    }
    flags
}

#[cfg(test)]
mod boundary_tests {
    use super::*;
    fn add(b: &mut Board, pane: &str, role: &str, scope: &str) -> Value {
        b.add(AgentSpec {
            workspace: scope,
            root: "root",
            pane,
            provider: "claude",
            role,
            path: "/tmp",
            parent: None,
            complex: false,
        })
        .unwrap()
    }
    #[test]
    fn claude_handoff_exposes_the_peer_address_and_requires_worker_ack() {
        let dir = tempfile::tempdir().unwrap();
        let mut b = Board::at(&dir.path().join("db")).unwrap();
        let c = add(&mut b, "parent-pane", "coordinator", "root");
        let w = add(&mut b, "worker-pane", "worker", "root");
        let t = b
            .action(json!({"action":"task","owner":c["id"],"objective":"check fixture"}))
            .unwrap();
        let assigned = b
            .action(json!({"action":"assign","task":t["id"],"agent":w["id"],"peer_sender":c["id"]}))
            .unwrap();
        assert_eq!(assigned["delivery_status"], "awaiting_peer_notification");
        assert!(assigned["peer_address"].is_null());
        b.action(json!({"action":"register","pane":"worker-pane","socket":"/private/fixture/worker.sock","token":"fixture-token","session":"fixture","ready":true,"permission_mode":"bypassPermissions"})).unwrap();
        let id = assigned["delivery_message"].as_str().unwrap();
        assert!(b.claim_delivery(id).unwrap().is_none());
        let mut msg = b.get(id).unwrap();
        msg["ack_wait_since"] = json!(crate::recovery::now() - 61);
        b.put("message", &msg).unwrap();
        let overdue = &b.snapshot().unwrap()["tasks"][0];
        assert_eq!(overdue["delivery_status"], "unacknowledged");
        assert_eq!(overdue["peer_address"], "uds:/private/fixture/worker.sock");
        assert_eq!(overdue["worker_permission_mode"], "bypassPermissions");
        assert!(overdue["peer_reminder"].as_str().unwrap().contains(id));
        assert!(!overdue.to_string().contains("fixture-token"));
        b.action(json!({"action":"ack","agent":w["id"],"message":id}))
            .unwrap();
        assert_eq!(
            b.snapshot().unwrap()["tasks"][0]["delivery_status"],
            "acknowledged"
        );
    }

    #[test]
    fn result_and_direct_reply_use_the_workers_own_claude_session() {
        let dir = tempfile::tempdir().unwrap();
        let mut b = Board::at(&dir.path().join("db")).unwrap();
        let c = add(&mut b, "coordinator-pane", "coordinator", "root");
        let w = add(&mut b, "worker-pane", "worker", "root");
        let task = b
            .action(json!({"action":"task","owner":c["id"],"objective":"write a poem"}))
            .unwrap();
        b.action(
            json!({"action":"assign","task":task["id"],"agent":w["id"],"peer_sender":c["id"]}),
        )
        .unwrap();
        let submit = json!({"action":"result","agent":w["id"],"task":task["id"],"text":"four lines","operation":"poem-result"});
        let first = b.action(submit.clone()).unwrap();
        let message = first["result_message"].as_str().unwrap();
        assert_eq!(first["handoff"]["state"], "awaiting_peer_notification");
        assert!(first["handoff"]["peer_address"].is_null());
        b.action(json!({"action":"register","pane":"coordinator-pane","session":"current","socket":"/fixture/coordinator","token":"private-secret","permission_mode":"bypassPermissions","ready":true})).unwrap();
        let handoff = &b.action(submit).unwrap()["handoff"];
        assert_eq!(handoff["id"], message);
        assert_eq!(handoff["peer_address"], "uds:/fixture/coordinator");
        assert!(handoff["peer_reminder"].as_str().unwrap().contains(message));
        assert!(
            !handoff["peer_reminder"]
                .as_str()
                .unwrap()
                .contains("four lines")
        );
        assert!(
            !b.get("operation:poem-result")
                .unwrap()
                .to_string()
                .contains("/fixture")
        );
        assert!(
            b.claim_delivery(message).unwrap().is_none(),
            "The daemon must never send a duplicate peer reminder"
        );
        let msg = b
            .action(json!({"action":"send","agent":w["id"],"peer_sender":w["id"],"to":c["id"],"text":"hello"}))
            .unwrap();
        assert_eq!(msg["peer_address"], "uds:/fixture/coordinator");
        assert!(
            b.action(json!({"action":"ack","agent":w["id"],"message":message}))
                .is_err()
        );
        b.action(json!({"action":"ack","agent":c["id"],"message":message}))
            .unwrap();
        assert_eq!(b.get(message).unwrap()["state"], "acknowledged");
        let done = b.action(json!({"action":"complete","task":task["id"],"agent":c["id"],"text":"Read all four lines"})).unwrap();
        assert_eq!(done["state"], "done");
    }

    #[test]
    fn only_the_owner_can_change_an_open_tasks_review_requirement() {
        let dir = tempfile::tempdir().unwrap();
        let mut b = Board::at(&dir.path().join("db")).unwrap();
        let c = add(&mut b, "c", "coordinator", "root");
        let w = add(&mut b, "w", "worker", "root");
        let mut t = b
            .action(json!({"action":"task","owner":c["id"],"objective":"check a result"}))
            .unwrap();
        assert_eq!(t["review_policy"], "coordinator");
        t.as_object_mut().unwrap().remove("review_policy"); // Pre-policy task, previously required independent review.
        b.put("task", &t).unwrap();
        b.action(json!({"action":"assign","task":t["id"],"agent":w["id"]}))
            .unwrap();
        b.action(json!({"action":"result","task":t["id"],"agent":w["id"],"text":"verified"}))
            .unwrap();
        let finish = json!({"action":"complete","task":t["id"],"agent":c["id"],"text":"accepted"});
        assert!(b.action(finish.clone()).is_err());
        let change = json!({"action":"review_policy","task":t["id"],"agent":c["id"],"review_policy":"coordinator"});
        let mut wrong_actor = change.clone();
        wrong_actor["agent"] = w["id"].clone();
        assert!(b.action(wrong_actor).is_err());
        let mut invalid_policy = change.clone();
        invalid_policy["review_policy"] = json!("automatic");
        assert!(b.action(invalid_policy).is_err());
        let review=b.action(json!({"action":"task","owner":c["id"],"objective":"read result","review_of":t["id"]})).unwrap();
        assert!(b.action(change.clone()).is_err());
        b.action(json!({"action":"cancel","agent":c["id"],"task":review["id"]}))
            .unwrap();
        b.action(change.clone()).unwrap();
        assert_eq!(b.action(finish).unwrap()["state"], "done");
        assert!(b.action(change).is_err());
    }

    #[test]
    fn foreground_conversations_reconcile_without_inheriting_stale_workers() {
        let temp = tempfile::tempdir().unwrap();
        let mut b = Board::at(&temp.path().join("board")).unwrap();
        let spec = || AgentSpec {
            workspace: "ws",
            root: "ws",
            pane: "pane",
            provider: "codex",
            role: "worker",
            path: "/tmp",
            parent: None,
            complex: false,
        };
        let old = b.add_with_origin(spec(), true, None).unwrap();
        let old_id = old["id"].as_str().unwrap();
        b.update_agent(old_id, |a| {
            a["session"] = json!("a");
            a["bypass"] = json!(true);
            a["verified_launch"] = json!(true);
        })
        .unwrap();
        let original = b
            .bind_foreground(spec(), "gen", 42, "start", "a", || true)
            .unwrap();
        assert_ne!(original["id"], old_id);
        assert!(AgentPermissions::recorded(&original).is_none());
        assert_eq!(b.get(old_id).unwrap()["closed"], true);
        assert!(
            b.bind_foreground(spec(), "gen", 42, "start", "b", || false)
                .is_err()
        );
        assert_eq!(
            b.agent_for_pane("pane").unwrap().unwrap()["id"],
            original["id"]
        );
        let next = b
            .bind_foreground(spec(), "gen", 42, "start", "b", || true)
            .unwrap();
        assert_ne!(next["id"], original["id"]);
        let resumed = b
            .bind_foreground(spec(), "gen", 43, "new start", "a", || true)
            .unwrap();
        assert_eq!(resumed["id"], original["id"]);
        assert!(AgentPermissions::recorded(&resumed).is_none());
    }
    #[test]
    fn launch_flags_respect_argument_boundaries() {
        let args = [
            "codex",
            "--sandbox=read-only",
            "-a",
            "on-request",
            "explain --yolo now",
            "--",
            "--yolo",
        ]
        .map(str::to_owned);
        assert_eq!(
            permission_and_model_flags(&args),
            ["--sandbox", "read-only", "-a", "on-request"]
        );
    }
    #[test]
    fn task_switch_uses_effective_codex_permissions_for_profile_defaults() {
        let mut agent = json!({"provider":"codex","verified_launch":true});
        assert!(AgentPermissions::for_task(&agent, "claude").is_err());
        agent["codex_policy"] = json!({"sandbox":{"type":"readOnly"},"approval":"on-request"});
        assert_eq!(
            AgentPermissions::for_task(&agent, "claude").unwrap(),
            AgentPermissions::Claude {
                mode: "plan".into()
            }
        );
        agent["codex_policy"]["sandbox"]["type"] = json!("externalSandbox");
        assert!(AgentPermissions::for_task(&agent, "claude").is_err());
    }

    #[test]
    fn permission_inheritance_requires_the_active_agent_and_run() {
        let mut agent = json!({"verified_launch":true,"provider":"codex","bypass":true});
        assert_eq!(
            AgentPermissions::recorded(&agent),
            Some(AgentPermissions::FullAccess)
        );
        agent["verified_launch"] = json!(false);
        assert!(AgentPermissions::recorded(&agent).is_none());
        agent["verified_launch"] = json!(true);
        agent["bypass"] = json!(false);
        agent["launch_flags"] = json!([
            "--model",
            "custom",
            "-s",
            "read-only",
            "--ask-for-approval",
            "never"
        ]);
        assert_eq!(
            AgentPermissions::recorded(&agent),
            Some(AgentPermissions::Codex {
                sandbox: Some("read-only".into()),
                approval: Some("never".into())
            })
        );
        agent["shell_launched"] = json!(true);
        agent["verified_launch"] = json!(false);
        assert!(
            matches!(AgentPermissions::recorded(&agent), Some(AgentPermissions::Codex { sandbox: Some(s), .. }) if s == "read-only")
        );
    }

    #[test]
    fn workers_are_bounded_and_reviews_are_independent() {
        let d = tempfile::tempdir().unwrap();
        let mut b = Board::at(&d.path().join("db")).unwrap();
        let c = add(&mut b, "c", "coordinator", "root");
        let workers: Vec<_> = (0..8)
            .map(|n| {
                add(
                    &mut b,
                    &n.to_string(),
                    if n % 2 == 0 { "worker" } else { "reviewer" },
                    "root",
                )
            })
            .collect();
        assert!(
            b.add(AgentSpec {
                workspace: "root",
                root: "root",
                pane: "overflow",
                provider: "claude",
                role: "worker",
                path: "/tmp",
                parent: None,
                complex: false,
            })
            .is_err()
        );
        let task = b
            .action(json!({"action":"task","owner":c["id"],"objective":"implement","review_policy":"independent"}))
            .unwrap();
        b.action(json!({"action":"assign","task":task["id"],"agent":workers[0]["id"]}))
            .unwrap();
        b.action(json!({"action":"result","task":task["id"],"agent":workers[0]["id"],"text":"tests passed"})).unwrap();
        assert!(
            b.action(
                json!({"action":"complete","task":task["id"],"agent":c["id"],"text":"looks fine"})
            )
            .is_err()
        );
        let review=b.action(json!({"action":"task","owner":c["id"],"objective":"review","review_of":task["id"]})).unwrap();
        b.action(json!({"action":"assign","task":review["id"],"agent":workers[1]["id"]}))
            .unwrap();
        b.action(json!({"action":"result","task":review["id"],"agent":workers[1]["id"],"text":"review passed"})).unwrap();
        b.action(json!({"action":"complete","task":task["id"],"agent":c["id"],"text":"independent review passed"})).unwrap();
    }
    #[test]
    fn worktree_coordinator_receives_delegation_and_secrets_are_not_saved() {
        let d = tempfile::tempdir().unwrap();
        let mut b = Board::at(&d.path().join("db")).unwrap();
        let root = add(&mut b, "a", "coordinator", "root");
        let sub = add(&mut b, "b", "coordinator", "wt");
        let worker = add(&mut b, "c", "worker", "wt");
        let task = b
            .action(json!({"action":"task","owner":root["id"],"objective":"feature"}))
            .unwrap();
        let assigned = b
            .action(json!({"action":"assign","task":task["id"],"agent":worker["id"]}))
            .unwrap();
        assert_eq!(assigned["assignee"], sub["id"]);
        b.action(json!({"action":"register","pane":"c","session":"fixture","socket":"/tmp/fake.sock","token":"secret-fixture","permission_mode":"bypassPermissions"})).unwrap();
        let text = b.snapshot().unwrap().to_string();
        assert!(!text.contains("secret-fixture"));
        assert!(!text.contains("fake.sock"));
        assert_eq!(
            b.get(field(&worker, "id").unwrap()).unwrap()["bypass"],
            true
        );
    }
    #[test]
    fn closing_a_coordinator_frees_its_slot_and_preserves_team_history() {
        let d = tempfile::tempdir().unwrap();
        let mut b = Board::at(&d.path().join("db")).unwrap();
        let parent = add(&mut b, "parent", "coordinator", "parent");
        let old = add(&mut b, "old", "coordinator", "root");
        let worker = b
            .add(AgentSpec {
                workspace: "root",
                root: "root",
                pane: "worker",
                provider: "claude",
                role: "worker",
                path: "/tmp",
                parent: old["id"].as_str(),
                complex: false,
            })
            .unwrap();
        let task = b
            .action(json!({"action":"task","owner":old["id"],"objective":"unfinished work"}))
            .unwrap();
        b.action(json!({"action":"assign","task":task["id"],"agent":worker["id"]}))
            .unwrap();
        b.action(json!({"action":"register","pane":"old","session":"saved-conversation"}))
            .unwrap();
        let incoming = b
            .action(json!({"action":"task","owner":parent["id"],"objective":"delegated work"}))
            .unwrap();
        b.action(json!({"action":"assign","task":incoming["id"],"agent":old["id"]}))
            .unwrap();
        b.close_pane("old").unwrap();
        assert_eq!(
            b.get(old["id"].as_str().unwrap()).unwrap()["session"],
            "saved-conversation"
        );
        assert!(
            b.action(json!({"action":"resume","agent":old["id"]}))
                .is_err()
        );
        let message = b
            .action(
                json!({"action":"send","agent":worker["id"],"to":old["id"],"text":"result ready"}),
            )
            .unwrap();
        let new = add(&mut b, "new", "coordinator", "root");
        assert_ne!(new["id"], old["id"]);
        assert_eq!(
            b.get(worker["id"].as_str().unwrap()).unwrap()["parent"],
            new["id"]
        );
        assert_eq!(
            b.get(task["id"].as_str().unwrap()).unwrap()["owner"],
            new["id"]
        );
        assert_eq!(
            b.get(incoming["id"].as_str().unwrap()).unwrap()["assignee"],
            new["id"]
        );

        assert_eq!(
            b.get(message["id"].as_str().unwrap()).unwrap()["to"],
            new["id"]
        );
        let late = b
            .action(
                json!({"action":"send","agent":worker["id"],"to":old["id"],"text":"late result"}),
            )
            .unwrap();
        assert_eq!(late["to"], new["id"]);
    }
}

#[cfg(test)]
mod archive_tests {
    use super::*;
    fn add(board: &mut Board, pane: &str, role: &str, parent: Option<&str>) -> Value {
        board
            .add(AgentSpec {
                workspace: "w",
                root: "w",
                pane,
                provider: "claude",
                role,
                path: "/tmp",
                parent,
                complex: false,
            })
            .unwrap()
    }
    #[test]
    fn cancel_archives_dependents_and_inflight_delivery_without_replay() {
        let dir = tempfile::tempdir().unwrap();
        let mut b = Board::at(&dir.path().join("db")).unwrap();
        let c = add(&mut b, "c", "coordinator", None);
        let w = add(&mut b, "w", "worker", c["id"].as_str());
        b.action(json!({"action":"register","pane":"w","session":"history","ready":true}))
            .unwrap();
        let t = b
            .action(json!({"action":"task","owner":c["id"],"objective":"old attempt"}))
            .unwrap();
        b.action(json!({"action":"assign","task":t["id"],"agent":w["id"]}))
            .unwrap();
        let message = b.all("message").unwrap().remove(0);
        let delivery = b
            .claim_delivery(field(&message, "id").unwrap())
            .unwrap()
            .unwrap();
        let review = b
            .action(
                json!({"action":"task","owner":c["id"],"objective":"review","review_of":t["id"]}),
            )
            .unwrap();
        b.action(json!({"action":"assign","task":review["id"],"agent":w["id"]}))
            .unwrap();
        b.action(json!({"action":"pause","agent":w["id"]})).unwrap();
        assert_ne!(
            b.get(field(&w, "id").unwrap()).unwrap()["archived"],
            true,
            "Unfinished paused work remains visible"
        );
        let cancelled = b
            .action(json!({"action":"cancel","task":t["id"],"agent":c["id"]}))
            .unwrap();
        assert_eq!(cancelled["archived"], true);
        assert_eq!(
            b.get(field(&review, "id").unwrap()).unwrap()["state"],
            "cancelled"
        );
        b.finish_delivery(&delivery, Ok(())).unwrap();
        b.action(json!({"action":"ack","message":message["id"],"agent":w["id"]}))
            .unwrap();
        assert_eq!(
            b.get(field(&message, "id").unwrap()).unwrap()["state"],
            "cancelled"
        );
        assert!(
            b.action(
                json!({"action":"result","task":t["id"],"agent":w["id"],"text":"late result"})
            )
            .is_err()
        );
        b.requeue_interrupted_deliveries().unwrap();
        assert_eq!(
            b.get(field(&message, "id").unwrap()).unwrap()["state"],
            "cancelled"
        );
        assert!(
            b.action(json!({"action":"list"})).unwrap()["tasks"]
                .as_array()
                .unwrap()
                .is_empty()
        );
        assert_eq!(
            b.action(json!({"action":"list","include_archived":true}))
                .unwrap()["tasks"]
                .as_array()
                .unwrap()
                .len(),
            2
        );
        assert_eq!(
            b.get(field(&w, "id").unwrap()).unwrap()["session"],
            "history"
        );
        let reopened = b
            .action(json!({"action":"resume","agent":w["id"]}))
            .unwrap();
        assert_eq!(reopened["archived"], false);
        assert_eq!(reopened["activity"], "idle");
        assert!(reopened["recovery"].is_null());
        b.close_pane("c").unwrap();
        add(&mut b, "replacement", "coordinator", None);
        assert_eq!(
            b.get(field(&message, "id").unwrap()).unwrap()["state"],
            "cancelled"
        );
    }
    #[test]
    fn cancelling_active_task_promotes_one_successor_exactly_once() {
        let dir = tempfile::tempdir().unwrap();
        let mut b = Board::at(&dir.path().join("db")).unwrap();
        let c = add(&mut b, "c", "coordinator", None);
        let w = add(&mut b, "w", "worker", c["id"].as_str());
        let mut tasks = Vec::new();
        for objective in ["cancelled attempt", "next task", "later task"] {
            let task = b
                .action(json!({"action":"task","owner":c["id"],"objective":objective}))
                .unwrap();
            b.action(json!({"action":"assign","agent":w["id"],"task":task["id"]}))
                .unwrap();
            tasks.push(task);
        }
        assert_eq!(
            b.get(tasks[1]["id"].as_str().unwrap()).unwrap()["state"],
            "queued"
        );
        for _ in 0..2 {
            b.action(json!({"action":"cancel","agent":c["id"],"task":tasks[0]["id"]}))
                .unwrap();
        }
        assert_eq!(
            b.get(tasks[1]["id"].as_str().unwrap()).unwrap()["state"],
            "assigned"
        );
        assert_eq!(
            b.get(tasks[2]["id"].as_str().unwrap()).unwrap()["state"],
            "queued"
        );
        let messages = b.all("message").unwrap();
        assert_eq!(
            messages
                .iter()
                .filter(|m| m["task"] == tasks[1]["id"])
                .count(),
            1
        );
        assert!(!messages.iter().any(|m| m["task"] == tasks[2]["id"]));
        assert!(
            b.action(
                json!({"action":"result","agent":w["id"],"task":tasks[0]["id"],"text":"late"})
            )
            .is_err()
        );
        b.action(json!({"action":"result","agent":w["id"],"task":tasks[1]["id"],"text":"done"}))
            .unwrap();
        b.action(json!({"action":"result","agent":w["id"],"task":tasks[1]["id"],"text":"done"}))
            .unwrap();
        assert_eq!(
            b.get(tasks[2]["id"].as_str().unwrap()).unwrap()["state"],
            "assigned"
        );
        assert_eq!(
            b.all("message")
                .unwrap()
                .iter()
                .filter(|m| m["task"] == tasks[2]["id"])
                .count(),
            1
        );
    }
    #[test]
    fn cancel_drops_dependent_reviews_before_promoting_and_respects_pause() {
        let dir = tempfile::tempdir().unwrap();
        let mut b = Board::at(&dir.path().join("db")).unwrap();
        let c = add(&mut b, "c", "coordinator", None);
        let w = add(&mut b, "w", "worker", c["id"].as_str());
        let first = b
            .action(json!({"action":"task","owner":c["id"],"objective":"first"}))
            .unwrap();
        let review = b.action(json!({"action":"task","owner":c["id"],"objective":"obsolete review","review_of":first["id"]})).unwrap();
        let next = b
            .action(json!({"action":"task","owner":c["id"],"objective":"unrelated"}))
            .unwrap();
        for task in [&first, &review, &next] {
            b.action(json!({"action":"assign","agent":w["id"],"task":task["id"]}))
                .unwrap();
        }
        b.action(json!({"action":"pause","agent":w["id"]})).unwrap();
        b.action(json!({"action":"cancel","agent":c["id"],"task":first["id"]}))
            .unwrap();
        assert_eq!(
            b.get(review["id"].as_str().unwrap()).unwrap()["state"],
            "cancelled"
        );
        assert_eq!(
            b.get(next["id"].as_str().unwrap()).unwrap()["state"],
            "queued"
        );
        assert!(
            !b.all("message")
                .unwrap()
                .iter()
                .any(|m| m["task"] == next["id"])
        );
        b.action(json!({"action":"resume","agent":w["id"]}))
            .unwrap();
        assert_eq!(
            b.get(next["id"].as_str().unwrap()).unwrap()["state"],
            "assigned"
        );
        let messages = b.all("message").unwrap();
        assert_eq!(
            messages.iter().filter(|m| m["task"] == next["id"]).count(),
            1
        );
        assert!(!messages.iter().any(|m| m["task"] == review["id"]));
    }
    #[test]
    fn review_result_remains_actionable_until_parent_completion() {
        let dir = tempfile::tempdir().unwrap();
        let mut b = Board::at(&dir.path().join("db")).unwrap();
        let c = add(&mut b, "c", "coordinator", None);
        let w = add(&mut b, "w", "worker", c["id"].as_str());
        let r = add(&mut b, "r", "reviewer", c["id"].as_str());
        let t = b
            .action(json!({"action":"task","owner":c["id"],"objective":"implement","review_policy":"independent"}))
            .unwrap();
        b.action(json!({"action":"assign","task":t["id"],"agent":w["id"]}))
            .unwrap();
        b.action(json!({"action":"result","task":t["id"],"agent":w["id"],"text":"changed files"}))
            .unwrap();
        let review = b
            .action(
                json!({"action":"task","owner":c["id"],"objective":"review","review_of":t["id"]}),
            )
            .unwrap();
        b.action(json!({"action":"assign","task":review["id"],"agent":r["id"]}))
            .unwrap();
        b.action(
            json!({"action":"result","task":review["id"],"agent":r["id"],"text":"review passed"}),
        )
        .unwrap();
        let messages = b.action(json!({"action":"inbox","agent":c["id"]})).unwrap();
        assert_eq!(
            messages.as_array().unwrap().len(),
            2,
            "Keep both result notifications until the owner acts"
        );
        assert_ne!(
            b.get(field(&review, "id").unwrap()).unwrap()["archived"],
            true
        );
        let other = b
            .action(json!({"action":"task","owner":c["id"],"objective":"other work"}))
            .unwrap();
        b.action(json!({"action":"assign","task":other["id"],"agent":w["id"]}))
            .unwrap();
        b.action(
            json!({"action":"complete","task":t["id"],"agent":c["id"],"text":"verified review"}),
        )
        .unwrap();
        let active = b.action(json!({"action":"list"})).unwrap();
        assert_eq!(active["tasks"].as_array().unwrap().len(), 1);
        assert_eq!(active["tasks"][0]["id"], other["id"]);
        assert_eq!(
            b.get(field(&review, "id").unwrap()).unwrap()["archived"],
            true
        );
        assert_eq!(
            b.get(field(&w, "id").unwrap()).unwrap()["paused"],
            false,
            "Do not interrupt unrelated work"
        );
        assert!(
            b.action(json!({"action":"inbox","agent":c["id"]}))
                .unwrap()
                .as_array()
                .unwrap()
                .is_empty()
        );
        let history = b
            .action(json!({"action":"list","include_archived":true}))
            .unwrap();
        assert_eq!(history["tasks"].as_array().unwrap().len(), 3);
        assert_eq!(
            b.get(field(&t, "id").unwrap()).unwrap()["result"],
            "changed files"
        );
    }
    #[test]
    fn migration_cleans_only_resolved_work_and_preserves_unfinished_work() {
        let dir = tempfile::tempdir().unwrap();
        let mut b = Board::at(&dir.path().join("db")).unwrap();
        let c = add(&mut b, "c", "coordinator", None);
        let w = add(&mut b, "w", "worker", c["id"].as_str());
        let old = b
            .action(json!({"action":"task","owner":c["id"],"objective":"legacy attempt"}))
            .unwrap();
        b.action(json!({"action":"assign","task":old["id"],"agent":w["id"]}))
            .unwrap();
        let review = b.action(json!({"action":"task","owner":c["id"],"objective":"old review","review_of":old["id"]})).unwrap();
        let mut legacy = b.get(field(&old, "id").unwrap()).unwrap();
        legacy["state"] = json!("cancelled");
        b.put("task", &legacy).unwrap();
        let active = b
            .action(json!({"action":"task","owner":c["id"],"objective":"unfinished work"}))
            .unwrap();
        b.action(json!({"action":"assign","task":active["id"],"agent":w["id"]}))
            .unwrap();
        b.action(json!({"action":"pause","agent":w["id"]})).unwrap();
        b.requeue_interrupted_deliveries().unwrap();
        assert_eq!(
            b.get(field(&review, "id").unwrap()).unwrap()["state"],
            "cancelled"
        );
        assert_eq!(
            b.get(field(&active, "id").unwrap()).unwrap()["state"],
            "assigned"
        );
        assert_ne!(b.get(field(&w, "id").unwrap()).unwrap()["archived"], true);
        assert!(
            b.action(json!({"action":"cancel","task":active["id"],"agent":w["id"]}))
                .is_err()
        );
        assert_eq!(
            b.get(field(&active, "id").unwrap()).unwrap()["state"],
            "assigned"
        );
        let count = b.all("receipt").unwrap().len();
        b.action(json!({"action":"list","operation":"read-only-query"}))
            .unwrap();
        assert_eq!(b.all("receipt").unwrap().len(), count);
    }
}
