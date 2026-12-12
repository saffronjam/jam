use anyhow::{Context, Result, bail, ensure};
use clap::Subcommand;
use jam_core::{agents::Agent, *};
use serde_json::Value;
use std::{
    path::Path,
    time::{Duration, Instant},
};

fn provider(s: &str) -> Result<Agent, String> {
    match s {
        "claude" => Ok(Agent::Claude),
        "codex" => Ok(Agent::Codex),
        _ => Err("Choose claude or codex".into()),
    }
}

#[derive(Subcommand)]
pub(super) enum TaskCmd {
    /// Start a managed worker in this workspace or a new linked checkout.
    Start {
        objective: String,
        #[arg(long)]
        workspace: Option<String>,
        #[arg(long,value_parser=provider)]
        provider: Option<Agent>,
        #[arg(long, value_name = "BRANCH")]
        new_worktree: Option<String>,
        #[arg(long)]
        independent_review: bool,
        /// Launch this worker with full access and no approval prompts.
        #[arg(long)]
        yolo: bool,
        /// Use the configured complex-work model.
        #[arg(long, conflicts_with = "review_of")]
        complex: bool,
        /// Independently review a submitted task in this workspace.
        #[arg(long, conflicts_with_all = ["independent_review", "new_worktree"])]
        review_of: Option<String>,
        /// Reuse this UUID when retrying the same request.
        #[arg(long)]
        request_id: Option<String>,
        #[arg(long)]
        wait: bool,
    },
    /// Hand off an open task to a fresh worker in the same tab.
    Switch {
        task: String,
        #[arg(long,value_parser=provider)]
        provider: Agent,
        #[arg(long)]
        note: Option<String>,
        #[arg(long)]
        expected_run: Option<String>,
        #[arg(long)]
        request_id: Option<String>,
        #[arg(long)]
        wait: bool,
    },
    /// Display task ownership, handoff state and run history.
    Show { task: String },
    /// Accept the submitted result with evidence.
    Complete { task: String, evidence: String },
    /// Cancel the task and its dependent reviews.
    Cancel { task: String },
}
fn call_task(endpoint: &Path, remote: Option<&str>, r: Request) -> Result<Value> {
    let r = if let Some(host) = remote {
        let mut value = serde_json::to_value(r)?;
        jam_core::remote::scope(&mut value, host, false)?;
        serde_json::from_value(value)?
    } else {
        r
    };
    let Message::Task(task) = call_at(endpoint, r)? else {
        bail!("Expected a task response")
    };
    Ok(task)
}
fn show(endpoint: &Path, remote: Option<&str>, id: &str) -> Result<Value> {
    call_task(endpoint, remote, Request::GetTask { task: id.into() })
}

pub(super) fn run(cmd: TaskCmd, endpoint: &Path, remote: Option<&str>, json: bool) -> Result<()> {
    let local = remote.is_none();
    let Message::Capabilities(capabilities) = call_at(endpoint, Request::Capabilities)? else {
        bail!("Could not read the destination daemon's capabilities");
    };
    ensure!(
        capabilities.iter().any(|s| s == "task_runs_v1"),
        "Update this machine's Jam daemon to manage task runs"
    );
    if matches!(cmd, TaskCmd::Start { yolo: true, .. }) {
        ensure!(
            capabilities.iter().any(|s| s == "agent_permission_restart"),
            "Update the destination Jam daemon before starting a task with --yolo"
        );
    }
    let caller = if local {
        std::env::var("JAM_AGENT_ID").ok()
    } else {
        None
    };
    let (req, wait) = match cmd {
        TaskCmd::Start {
            objective,
            workspace,
            provider,
            new_worktree,
            independent_review,
            yolo,
            complex,
            review_of,
            request_id,
            wait,
        } => {
            let workspace = match workspace {
                Some(id) => id,
                None => {
                    ensure!(local, "Supply --workspace for a remote task");
                    let pane = std::env::var("JAM_PANE_ID")
                        .context("Supply --workspace outside a Jam pane")?;
                    let Message::State(s) = call_at(endpoint, Request::State)? else {
                        bail!("Workspace state unavailable")
                    };
                    s.panes
                        .into_iter()
                        .find(|p| p.id == pane)
                        .context("Calling pane is no longer in this workspace")?
                        .workspace
                }
            };
            (
                Request::StartTask {
                    request_id: request_id.unwrap_or_else(id),
                    workspace,
                    objective,
                    provider,
                    new_worktree,
                    caller,
                    independent_review,
                    yolo,
                    complex,
                    review_of,
                },
                wait,
            )
        }
        TaskCmd::Switch {
            task,
            provider,
            note,
            expected_run,
            request_id,
            wait,
        } => {
            let expected_run = match expected_run {
                Some(run) => run,
                None => show(endpoint, remote, &task)?["run"]
                    .as_str()
                    .context("Task has no assigned run")?
                    .to_owned(),
            };
            (
                Request::SwitchTaskWorker {
                    request_id: request_id.unwrap_or_else(id),
                    task,
                    expected_run,
                    provider,
                    note,
                    caller,
                },
                wait,
            )
        }
        TaskCmd::Show { task } => (Request::GetTask { task }, false),
        TaskCmd::Complete { task, evidence } => (
            Request::CompleteTask {
                task,
                caller,
                evidence,
            },
            false,
        ),
        TaskCmd::Cancel { task } => (Request::CancelTask { task, caller }, false),
    };
    let mutation = !matches!(req, Request::GetTask { .. });
    let request_id = match &req {
        Request::StartTask { request_id, .. } | Request::SwitchTaskWorker { request_id, .. } => {
            Some(request_id.clone())
        }
        _ => None,
    };
    let mut task = call_task(endpoint, remote, req).map_err(|error| match &request_id {
        Some(id) => error.context(format!("Task request {id}")),
        None => error,
    })?;
    let run = task["run"].clone();
    let deadline = Instant::now() + Duration::from_secs(60);
    while wait
        && matches!(
            task["status"].as_str(),
            Some("starting" | "waiting_for_acknowledgement")
        )
        && Instant::now() < deadline
    {
        std::thread::sleep(Duration::from_millis(200));
        task = show(
            endpoint,
            remote,
            task["id"].as_str().context("Missing task ID")?,
        )?;
        ensure!(
            task["run"] == run,
            "Task switched again while waiting for acknowledgement"
        );
    }
    if json {
        println!("{}", serde_json::to_string_pretty(&task)?);
    } else {
        let text = |k: &str| task[k].as_str().unwrap_or("—");
        println!("{}  {}  {}", text("id"), text("status"), text("objective"));
        println!(
            "Owner {}    Workspace {}    Tab {}",
            task["owner"].as_str().unwrap_or("user"),
            text("workspace"),
            text("tab")
        );
        for r in task["runs"].as_array().into_iter().flatten() {
            println!(
                "  {}  {}  {}",
                r["id"].as_str().unwrap_or("—"),
                r["provider"].as_str().unwrap_or("—"),
                if r["stopped"] == true {
                    "stopped"
                } else if r["id"] == run {
                    "current"
                } else {
                    "previous"
                }
            );
        }
        for key in [
            "handoff_error",
            "delivery_error",
            "peer_address",
            "peer_reminder",
            "next_action",
            "result",
            "review",
        ] {
            if let Some(value) = task[key].as_str() {
                println!("{key}: {value}");
            }
        }
    }
    if mutation && task["status"] == "handoff_failed" {
        bail!(
            "Task handoff failed (request {})",
            request_id.as_deref().unwrap_or("unknown")
        );
    }
    if wait {
        ensure!(
            task["assignment_acknowledged"] == true,
            "Assignment has not been acknowledged ({})",
            task["status"]
        );
    }
    Ok(())
}
