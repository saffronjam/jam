//! Task transitions are journaled before touching the checkout or a live PTY.
//! A run identifies one managed agent, across any number of daemon restarts.
use super::*;
use anyhow::ensure;
use rusqlite::OptionalExtension;
use serde::{Deserialize, Serialize};

pub(crate) const USER: &str = "workspace-user";

#[derive(Copy, Clone, Debug, Serialize, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Phase {
    Prepared,
    Registered,
    Finished,
    Cancelled,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct Launch {
    pub id: String,
    pub task: String,
    pub run: String,
    pub pane: String,
    pub tab: String,
    pub source_workspace: String,
    pub workspace: String,
    pub path: String,
    pub source_path: String,
    pub branch: Option<String>,
    pub previous: Option<String>,
    pub old_pane: Option<String>,
    pub provider: String,
    pub permissions: AgentPermissions,
    pub config_directory: Option<String>,
    pub complex: bool,
    pub note: Option<String>,
    pub title: String,
    pub progress: String,
    pub peer: bool,
    pub request: Request,
    pub phase: Phase,
    pub error: Option<String>,
}

impl Board {
    fn atomic<T>(&self, work: impl FnOnce() -> Result<T>) -> Result<T> {
        self.db.execute_batch("BEGIN IMMEDIATE")?;
        let result = work();
        self.db
            .execute_batch(if result.is_ok() { "COMMIT" } else { "ROLLBACK" })?;
        result
    }

    pub(crate) fn task_record(&self, id: &str) -> Result<Value> {
        let data: String = self
            .db
            .query_row(
                "SELECT value FROM records WHERE kind='task' AND id=?",
                [id],
                |r| r.get(0),
            )
            .context("Task not found")?;
        Ok(serde_json::from_str(&data)?)
    }

    pub(crate) fn launch_receipt(&self, id: &str) -> Result<Option<Launch>> {
        let data: Option<String> = self
            .db
            .query_row(
                "SELECT value FROM records WHERE kind='task_launch' AND id=?",
                [id],
                |r| r.get(0),
            )
            .optional()?;
        data.map(|s| serde_json::from_str(&s).map_err(Into::into))
            .transpose()
    }

    pub(crate) fn pending_launches(&self) -> Result<Vec<Launch>> {
        self.all("task_launch")?
            .into_iter()
            .filter(|v| {
                matches!(v["phase"].as_str(), Some("prepared" | "registered"))
                    && v["error"].is_null()
            })
            .map(|v| serde_json::from_value(v).map_err(Into::into))
            .collect()
    }

    pub(crate) fn save_launch(&self, op: &Launch) -> Result<()> {
        self.put("task_launch", &serde_json::to_value(op)?)
    }

    pub(crate) fn reserve_launch(&self, op: &Launch, mut task: Value) -> Result<()> {
        self.atomic(|| {
            if let Request::StartTask {
                review_of: Some(reviewed),
                ..
            } = &op.request
            {
                let parent = self.show_task(reviewed)?;
                let reviewable = parent["owner"] == task["owner"]
                    && parent["workspace"] == op.workspace
                    && parent["state"] == "review"
                    && parent["review_of"].is_null();
                ensure!(
                    reviewable,
                    "Review must target a submitted task with the same workspace and owner"
                );
                let mut record = self.task_record(reviewed)?;
                record["review_policy"] = json!("independent");
                self.put("task", &record)?;
            }
            if let Request::SwitchTaskWorker {
                expected_run,
                caller,
                ..
            } = &op.request
            {
                task = self.task_record(&op.task)?;
                let current = task["run"].as_str().or(task["assignee"].as_str());
                ensure!(
                    current == Some(expected_run),
                    "The current task run changed"
                );
                ensure!(
                    task["owner"].as_str() == caller.as_deref(),
                    "Task ownership changed during handoff"
                );
                let open = matches!(
                    task["state"].as_str(),
                    Some("assigned" | "working" | "blocked")
                );
                ensure!(
                    open && task["archived"] != true,
                    "This task no longer accepts a worker"
                );
                ensure!(
                    task["transition"].is_null(),
                    "A worker switch is already in progress"
                );
            }

            let workers = self
                .agents()?
                .into_iter()
                .filter(|agent| {
                    agent["root"] == task["root"]
                        && agent["id"].as_str() != op.previous.as_deref()
                        && agent["paused"] != true
                        && agent["closed"] != true
                        && is_worker_role(agent["role"].as_str().unwrap_or(""))
                })
                .count();
            let limit = crate::config::host_settings().max_agents_per_coordinator;
            ensure!(
                workers < limit,
                "Worker limit ({limit}) reached. Pause an idle worker first"
            );

            if task["runs"].is_null() {
                task["runs"] = json!([]);
            }
            let history = task["runs"]
                .as_array_mut()
                .context("Invalid task history")?;
            if let Some(prev) = &op.previous {
                let mut outgoing = self.get(prev)?;
                let other_assignment = self.all("task")?.iter().any(|other| {
                    other["id"] != op.task
                        && other["assignee"] == *prev
                        && matches!(
                            other["state"].as_str(),
                            Some("queued" | "assigned" | "working")
                        )
                });
                ensure!(!other_assignment, "Worker has another active assignment");
                if history.is_empty() {
                    history.push(json!({
                        "id":prev, "provider":outgoing["provider"], "pane":outgoing["pane"],
                        "session":outgoing["session"]
                    }));
                }
                // Block recovery and invalidate the outgoing inbox before stopping its PTY.
                outgoing["paused"] = json!(true);
                outgoing["retiring_for_task"] = json!(op.task);
                self.put("agent", &outgoing)?;
                for mut message in self.all("message")? {
                    if message["task"] == op.task
                        && message["to"] == *prev
                        && message["archived"] != true
                    {
                        message["state"] = json!("cancelled");
                        message["archived"] = json!(true);
                        self.put("message", &message)?;
                    }
                }
            }
            history.push(json!({
                "id":op.run, "pane":op.pane, "provider":op.provider, "note":op.note,
                "request_id":op.id.strip_prefix("task-request:")
            }));
            task["run"] = json!(op.run);
            task["transition"] = json!(op.id);
            task["handoff_error"] = Value::Null;
            task["state"] = json!("switching");
            task["workspace"] = json!(op.workspace);
            task["tab"] = json!(op.tab);
            task["path"] = json!(op.path);
            self.put("task", &task)?;
            self.save_launch(op)
        })
    }

    pub(crate) fn move_launch_tab(&self, op: &mut Launch, tab: &str) -> Result<()> {
        self.atomic(|| {
            let mut task = self.task_record(&op.task)?;
            ensure!(
                task["transition"] == op.id,
                "Task transition has been superseded"
            );
            op.tab = tab.into();
            task["tab"] = json!(tab);
            self.put("task", &task)?;
            self.save_launch(op)
        })
    }

    pub(crate) fn register_task_run(&mut self, op: &mut Launch, handoff: &str) -> Result<()> {
        self.db.execute_batch("BEGIN IMMEDIATE")?;
        let result = (|| {
            let mut task = self.task_record(&op.task)?;
            ensure!(
                task["transition"] == op.id,
                "Task transition has been superseded"
            );
            let parent = task["owner"].as_str().map(str::to_owned);
            let root = field(&task, "root")?;
            self.add_inner(
                AgentSpec {
                    workspace: &op.workspace,
                    root,
                    pane: &op.pane,
                    provider: &op.provider,
                    role: if task["review_of"].is_string() {
                        "reviewer"
                    } else {
                        "worker"
                    },
                    path: &op.path,
                    parent: parent.as_deref(),
                    complex: op.complex,
                },
                false,
                Some(&op.permissions),
                &op.run,
            )?;
            let mut agent = self.get(&op.run)?;
            agent["config_directory"] = json!(op.config_directory);
            agent["task_starting"] = json!(true);
            agent["managed_task"] = json!(op.task);
            self.put("agent", &agent)?;
            if let Some(prev) = &op.previous {
                let mut retired = self.get(prev)?;
                retired["closed"] = json!(true);
                retired["paused"] = json!(true);
                retired["archived"] = json!(true);
                self.put("agent", &retired)?;
            }
            task["assignee"] = json!(op.run);
            task["peer_handoff"] = json!(op.peer);
            self.put("task", &task)?;
            let sender = match &op.request {
                Request::StartTask { caller, .. } | Request::SwitchTaskWorker { caller, .. } => {
                    caller.as_deref().unwrap_or(USER)
                }
                _ => anyhow::bail!("Invalid task launch request"),
            };
            let message = self.send(sender, &op.run, handoff, Some(&op.task), op.peer)?;
            task["assignment_message"] = message["id"].clone();
            self.put("task", &task)?;
            let mut registered = op.clone();
            registered.phase = Phase::Registered;
            self.save_launch(&registered)
        })();
        self.db
            .execute_batch(if result.is_ok() { "COMMIT" } else { "ROLLBACK" })?;
        if result.is_ok() {
            op.phase = Phase::Registered;
        }
        result
    }

    pub(crate) fn finish_launch(&self, op: &mut Launch, error: Option<String>) -> Result<()> {
        self.atomic(|| {
            let mut t = self.task_record(&op.task)?;
            ensure!(
                t["transition"] == op.id,
                "Task transition has been superseded"
            );
            op.error = error;
            t["handoff_error"] = json!(op.error);
            if op.error.is_none() {
                let mut agent = self.get(&op.run)?;
                agent["task_starting"] = json!(false);
                self.put("agent", &agent)?;
                op.phase = Phase::Finished;
                t["transition"] = Value::Null;
                t["state"] = json!("assigned");
            }
            self.put("task", &t)?;
            self.save_launch(op)
        })
    }

    pub(crate) fn read_task(&mut self, id: &str) -> Result<Value> {
        self.db.execute_batch("BEGIN")?;
        let result = self.show_task(id);
        self.db
            .execute_batch(if result.is_ok() { "COMMIT" } else { "ROLLBACK" })?;
        result
    }

    pub(crate) fn show_task(&self, id: &str) -> Result<Value> {
        let mut task = self.task_record(id)?;
        let assignment = task["assignment_message"]
            .as_str()
            .map(|id| self.get(id))
            .transpose()?;
        if let Some(message) = &assignment {
            let agent = task["assignee"]
                .as_str()
                .map(|id| self.get(id))
                .transpose()?;
            annotate_delivery(&mut task, std::slice::from_ref(message), agent.as_slice());
        } else {
            task = self.task_with_delivery(task)?;
        }
        let run = task["run"]
            .as_str()
            .or(task["assignee"].as_str())
            .map(str::to_owned);
        task["run"] = json!(run);
        if let Some(a) = task["assignee"]
            .as_str()
            .map(|id| self.get(id))
            .transpose()?
        {
            if a["id"] == task["run"] {
                task["activity"] = a["activity"].clone();
            }
            if task["workspace"].is_null() {
                task["workspace"] = a["workspace"].clone();
            }
            if task["path"].is_null() {
                task["path"] = a["path"].clone();
            }
            if task["runs"].is_null() {
                task["runs"] = json!([{"id":a["id"],"provider":a["provider"],"pane":a["pane"],"session":a["session"]}]);
            }
            if let Some(runs) = task["runs"].as_array_mut() {
                for run in runs {
                    if let Some(record) = run["id"].as_str().and_then(|id| self.get(id).ok()) {
                        run["session"] = record["session"].clone();
                        run["stopped"] =
                            json!(record["closed"] == true || record["paused"] == true);
                    }
                }
            }
            if task["handoff_error"].is_null()
                && a["id"] == task["run"]
                && a["launch_error"].is_string()
            {
                task["handoff_error"] = a["launch_error"].clone();
            } else if a["id"] == task["run"]
                && (a["closed"] == true || a["paused"] == true)
                && task["transition"].is_null()
                && matches!(task["state"].as_str(), Some("assigned" | "working"))
            {
                task["handoff_error"] =
                    json!("The assigned worker has stopped. Switch the task to continue.");
            }
        }
        if let Some(current) = task["runs"]
            .as_array()
            .and_then(|runs| runs.last())
            .cloned()
        {
            task["pane"] = current["pane"].clone();
            task["provider"] = current["provider"].clone();
        }
        let acknowledged = if let Some(assignment) = assignment {
            assignment["to"] == task["run"] && assignment["state"] == "acknowledged"
        } else {
            task["delivery_status"] == "acknowledged"
        };
        task["assignment_acknowledged"] = json!(acknowledged);
        let status = match task["state"].as_str() {
            Some("review") => "ready_for_review",
            Some("done") => "done",
            Some("cancelled") => "cancelled",
            _ if task["delivery_status"] == "delivery_failed" => "handoff_failed",
            _ if task["handoff_error"].is_string() => "handoff_failed",
            _ if task["transition"].is_string() => "starting",
            _ if acknowledged && task["activity"] == "working" => "working",
            _ if acknowledged => "acknowledged",
            _ if task["delivery_status"] == "awaiting_peer_notification"
                || task["next_action"].is_string() =>
            {
                "sender_action_required"
            }
            _ if run.is_none() => "pending",
            _ => "waiting_for_acknowledgement",
        };
        task["status"] = json!(status);
        task["owner_kind"] = json!(if task["owner"].is_null() {
            "user"
        } else {
            "coordinator"
        });
        Ok(task)
    }

    pub(super) fn cancel_transition(&self, task: &mut Value) -> Result<()> {
        if let Some(key) = task["transition"].as_str() {
            let mut op = self
                .launch_receipt(key)?
                .context("Missing task transition")?;
            op.phase = Phase::Cancelled;
            self.save_launch(&op)?;
            task["transition"] = Value::Null;
        }
        Ok(())
    }

    pub(crate) fn end_task(
        &mut self,
        task: &str,
        caller: Option<&str>,
        evidence: Option<&str>,
    ) -> Result<Value> {
        self.db.execute_batch("BEGIN IMMEDIATE")?;
        let result = (|| {
            let t = self.task_record(task)?;
            ensure!(
                t["owner"].as_str() == caller,
                "Only the task owner can accept or cancel it"
            );
            if evidence.is_none() {
                let mut record = t;
                self.cancel_transition(&mut record)?;
                self.put("task", &record)?;
            }
            let action = if evidence.is_some() {
                "complete"
            } else {
                "cancel"
            };
            // Share the legacy review and cancellation rules, including independent reviews.
            self.action_inner(json!({"action":action,"agent":caller,"task":task,"text":evidence}))?;
            if evidence.is_none() {
                let tasks = self.all("task")?;
                for mut agent in self.all("agent")? {
                    let Some(owned) = agent["managed_task"]
                        .as_str()
                        .or(agent["retiring_for_task"].as_str())
                    else {
                        continue;
                    };
                    let cancelled = tasks.iter().any(|t| {
                        t["id"] == owned
                            && t["state"] == "cancelled"
                            && (owned == task || t["cancelled_with"] == task)
                    });
                    let busy = tasks.iter().any(|t| {
                        t["assignee"] == agent["id"]
                            && !matches!(t["state"].as_str(), Some("done" | "cancelled"))
                    });
                    if cancelled && !busy {
                        agent["paused"] = json!(true);
                        agent["closed"] = json!(true);
                        agent["stop_for_cancel"] = json!(task);
                        self.put("agent", &agent)?;
                    }
                }
            }
            self.show_task(task)
        })();
        self.db
            .execute_batch(if result.is_ok() { "COMMIT" } else { "ROLLBACK" })?;
        result
    }
}
