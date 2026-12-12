//! Change a managed worker's launch mode without replacing its tab or its conversation.
use super::*;
use crate::coordination::Board;
use anyhow::ensure;
use serde_json::{Value, json};
use std::time::{Duration, Instant};

pub(super) fn full_access(server: &Mutex<Server>, board: &mut Board, req: &Value) -> Result<Value> {
    let id = req["agent"].as_str().context("Missing agent ID")?;
    let original = board.get(id)?;
    let caller = req["caller"].as_str().map(|id| board.get(id)).transpose()?;
    AgentPermissions::authorize_full_access(caller.as_ref())?;
    if let Some(caller) = caller {
        ensure!(
            caller["id"] == id
                || (caller["role"] == "coordinator"
                    && original["parent"] == caller["id"]
                    && original["root"] == caller["root"]),
            "Only the worker, its coordinator or the operator can change its permissions"
        );
    }
    ensure!(
        original["verified_launch"] == true
            && original["closed"] != true
            && original["retiring_for_task"].is_null()
            && !crate::coordination::shell_launched(&original),
        "Choose a managed worker with a verified launch"
    );
    let pane = original["pane"].as_str().context("Worker has no pane")?;
    let session = original["session"]
        .as_str()
        .context("Worker has no saved conversation. Its pane is still available")?;
    uuid::Uuid::parse_str(session).context("Invalid saved conversation ID")?;
    ensure!(
        crate::config::agent_enabled(original["provider"].as_str().unwrap_or("")),
        "This provider is disabled in Settings"
    );

    preflight(&original, session)?;
    let (new_handle, was_live) = {
        let mut state = server.lock().unwrap();
        let latest = board.get(id)?;
        ensure!(
            latest["pane"] == pane
                && latest["run_id"] == original["run_id"]
                && latest["session"] == session
                && latest["paused"] == original["paused"]
                && latest["closed"] != true
                && latest["retiring_for_task"].is_null()
                && board.agent_for_pane(pane)?.is_some_and(|a| a["id"] == id)
                && state.state.panes.iter().any(|p| p.id == pane),
            "The worker or its conversation changed while preparing to resume"
        );
        if let Some(handle) = state.panes.get(pane)
            && !handle.info.lock().unwrap().exited
            && matches_launch(handle, &latest, session)
        {
            return Ok(latest);
        }
        // Persist the desired launch before stopping its old process. A retry
        // compares the actual process arguments even if the daemon lost its reply.
        let was_live = state
            .panes
            .get(pane)
            .is_some_and(|h| !h.info.lock().unwrap().exited);
        board.action(json!({"action":"resume","agent":id,"yolo":true,"session":session}))?;
        let replace = (|| {
            stop_pane(&state, pane)?;
            state.change_handle(pane.into(), None);
            request(&mut state, Request::Restart { pane: pane.into() })?;
            state
                .panes
                .get(pane)
                .cloned()
                .context("Could not relaunch the worker")
        })();
        if replace.is_err() {
            restore(&mut state, board, &original, was_live)?;
        }
        (replace?, was_live)
    };

    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let current = board.get(id)?;
        ensure!(
            current["pane"] == pane
                && current["session"] == session
                && current["paused"] != true
                && current["closed"] != true
                && current["retiring_for_task"].is_null(),
            "The worker changed while confirming its resumed conversation"
        );
        let exited = new_handle.info.lock().unwrap().exited;
        if !exited
            && current["run_id"] != original["run_id"]
            && matches_launch(&new_handle, &current, session)
        {
            return Ok(current);
        }
        if exited || Instant::now() >= deadline {
            let mut state = server.lock().unwrap();
            let same_handle = state
                .panes
                .get(pane)
                .is_some_and(|h| Arc::ptr_eq(&h.info, &new_handle.info));
            if same_handle {
                stop_pane(&state, pane)?;
                state.change_handle(pane.into(), None);
                restore(&mut state, board, &original, was_live)?;
            }
            bail!(
                "Could not verify the resumed conversation and permissions: {}",
                current["launch_error"]
                    .as_str()
                    .unwrap_or("the provider did not confirm the launch")
            );
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn preflight(agent: &Value, session: &str) -> Result<()> {
    match agent["provider"].as_str() {
        Some("codex") => {
            let mut rpc = crate::codex_session::Rpc::start(agent)?;
            crate::codex_session::check_saved(&mut rpc, session)
        }
        Some("claude") => {
            let env = crate::shell::Environment::workspace(std::path::Path::new(
                agent["path"].as_str().context("Missing workspace path")?,
            ))?;
            env.executable("claude")?;
            let dir = match agent["config_directory"]
                .as_str()
                .map(std::ffi::OsStr::new)
                .or_else(|| env.get("CLAUDE_CONFIG_DIR"))
            {
                Some(dir) => std::path::PathBuf::from(dir),
                None => std::path::Path::new(env.get("HOME").context("Missing workspace HOME")?)
                    .join(".claude"),
            };
            ensure!(
                dir.is_absolute() && crate::coordination::claude_has_history(&dir, session)?,
                "The saved Claude conversation is missing"
            );
            Ok(())
        }
        _ => bail!("Unknown agent provider"),
    }
}

fn matches_launch(handle: &Handle, agent: &Value, session: &str) -> bool {
    if agent["bypass"] != true || agent["started"] != true || agent["paused"] == true {
        return false;
    }
    if agent["provider"] == "claude"
        && agent["confirmed_full_access_run"] == agent["run_id"]
        && agent["run_id"].is_string()
        && agent["session"] == session
    {
        return true;
    }
    let pid = handle.root_pid.load(std::sync::atomic::Ordering::Relaxed);
    let Ok(args) = crate::process_args::arguments(pid) else {
        return false;
    };
    let (resume, flag) = if agent["provider"] == "claude" {
        ("--resume", "--dangerously-skip-permissions")
    } else {
        ("resume", "--yolo")
    };
    args.iter().any(|arg| arg == flag)
        && args
            .windows(2)
            .any(|pair| pair[0] == resume && pair[1] == session)
}

fn restore(state: &mut Server, board: &mut Board, original: &Value, was_live: bool) -> Result<()> {
    let id = original["id"].as_str().unwrap();
    let pane = original["pane"].as_str().unwrap();
    board.update_agent(id, |a| {
        for key in [
            "resume_full_access_session",
            "bypass",
            "permission_mode",
            "launch_flags",
            "codex_policy",
            "paused",
            "cancel_hold",
            "activity",
            "recovery",
        ] {
            a[key] = original[key].clone();
        }
    })?;
    if was_live && original["paused"] != true {
        request(state, Request::Restart { pane: pane.into() })?;
    }
    Ok(())
}
