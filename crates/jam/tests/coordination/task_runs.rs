use super::*;
use jam_core::agents::Agent;

fn workspace(f: &Fixture) -> String {
    let path = f.dir.path().join("repo");
    std::fs::create_dir(&path).unwrap();
    for args in [
        vec!["init", "-q"],
        vec![
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.invalid",
            "commit",
            "-qm",
            "Initial",
            "--allow-empty",
        ],
    ] {
        assert!(
            Command::new("git")
                .current_dir(&path)
                .args(args)
                .status()
                .unwrap()
                .success()
        );
    }
    let Message::State(s) = f.rpc(Request::CreateWorkspace {
        path: path.display().to_string(),
        name: "test".into(),
    }) else {
        panic!()
    };
    s.workspaces[0].id.clone()
}

fn run_cli(f: &Fixture, caller: Option<&str>, args: &[&str]) -> std::process::Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_jam"));
    cmd.env("JAM_SOCKET", &f.socket)
        .env("HOME", f.dir.path())
        .env_remove("JAM_AGENT_ID")
        .env_remove("JAM_PANE_ID");
    if let Some(caller) = caller {
        let board =
            coordination::Board::at(&f.dir.path().join("state/coordination.sqlite")).unwrap();
        let a = board.get(caller).unwrap();
        let args = args
            .iter()
            .map(|s| format!("'{}'", s.replace(char::from(39), r#"'"'"'"#)))
            .collect::<Vec<_>>()
            .join(" ");
        return f.in_provider(
            a["pane"].as_str().unwrap(),
            &format!("jam --json task {args}"),
        );
    }
    cmd.args(["--json", "task"]).args(args).output().unwrap()
}

#[track_caller]
fn cli(f: &Fixture, args: &[&str]) -> Value {
    let out = run_cli(f, None, args);
    assert!(
        out.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).unwrap()
}

fn poll_ready(f: &Fixture, pane: &str, marker: &str) {
    f.wait(|| matches!(f.rpc(Request::Capture {pane:pane.into()}), Message::Capture(s) if s.contains(marker)));
}

#[test]
fn task_switch_preserves_checkout_split_and_assignment_identity() {
    let mut f = Fixture::new();
    f.rpc(Request::Stop);
    f.child.wait().unwrap();
    std::fs::write(f.dir.path().join("foreign-daemon"), "").unwrap();
    f.child = Fixture::launch(f.dir.path());
    f.wait(|| connect_to(&f.socket).is_ok());
    let ws = workspace(&f);
    let first = cli(
        &f,
        &[
            "start",
            "Fix counts",
            "--workspace",
            &ws,
            "--provider",
            "claude",
        ],
    );
    let task = first["id"].as_str().unwrap();
    let old = first["run"].as_str().unwrap();
    let pane = first["runs"][0]["pane"].as_str().unwrap();
    let tab = first["tab"].as_str().unwrap();
    assert_eq!(first["owner_kind"], "user");
    poll_ready(&f, pane, "READY");
    let switch_key = id();
    // Missing target executable must leave the outgoing worker available.
    let args = [
        "switch",
        task,
        "--provider",
        "codex",
        "--note",
        "Watch the counts",
        "--request-id",
        &switch_key,
    ];
    let failed = run_cli(&f, None, &args);
    assert!(!failed.status.success());
    assert_eq!(cli(&f, &["show", task])["run"], old);
    install_fake_codex(&f);
    f.rpc(Request::RenameTab {
        tab: tab.into(),
        name: "Named tab".into(),
    });
    f.rpc(Request::TaskProgress {
        pane: pane.into(),
        steps: vec![ProgressStep {
            label: "Checked counts".into(),
            percent: 70,
        }],
    });
    let Message::State(split) = f.rpc(Request::Split {
        pane: pane.into(),
        vertical: true,
    }) else {
        panic!()
    };
    let before = split.workspaces[0]
        .tabs
        .iter()
        .find(|t| t.id == tab)
        .unwrap();
    let tree = serde_json::to_string(&before.root).unwrap();
    std::fs::write(f.dir.path().join("repo/counts.txt"), "unfinished").unwrap();
    let switched = cli(&f, &args);
    let new = switched["run"].as_str().unwrap();
    let target = switched["runs"][1]["pane"].as_str().unwrap();
    poll_ready(&f, target, "CODEX READY");
    assert_ne!(new, old);
    assert_eq!(switched["runs"][0]["stopped"], true);
    assert_eq!(switched["tab"], tab);
    assert_eq!(switched["runs"][1]["request_id"], switch_key);
    assert_eq!(cli(&f, &args)["run"], new);
    let info = std::fs::read_to_string(f.dir.path().join("codex-log")).unwrap();
    let tui = info
        .lines()
        .map(|l| serde_json::from_str::<Value>(l).unwrap())
        .find(|v| v["argv"].is_array())
        .unwrap();
    assert_eq!(tui["pane"], target);
    assert_eq!(tui["agent"], new);
    assert_eq!(tui["term"], "Jam");
    assert!(tui["foreign_pane"].is_null() && tui["inherited_thread"].is_null());
    assert!(
        tui["argv"]
            .as_array()
            .unwrap()
            .contains(&json!("--no-daemon"))
    );
    let Message::State(after) = f.rpc(Request::State) else {
        panic!()
    };
    let after_tab = after.workspaces[0]
        .tabs
        .iter()
        .find(|t| t.id == tab)
        .unwrap();
    assert_eq!(after_tab.name, "Named tab");
    assert_eq!(
        serde_json::to_string(&after_tab.root).unwrap(),
        tree.replace(pane, target)
    );
    assert_eq!(
        split.workspaces[0].active_pane,
        after.workspaces[0].active_pane
    );
    assert!(!after.panes.iter().any(|p| p.id == pane));
    let inbox = f.coord(json!({"action":"inbox","agent":new}));
    let message = inbox
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["id"] == switched["assignment_message"])
        .unwrap();
    for expected in [
        "Fix counts",
        "Checked counts",
        "counts.txt",
        "Watch the counts",
    ] {
        assert!(
            message["text"].as_str().unwrap().contains(expected),
            "{message}"
        );
    }
    let unrelated =
        f.coord(json!({"action":"send","agent":new,"to":new,"task":task,"text":"Another message"}));
    f.coord(json!({"action":"ack","agent":new,"message":unrelated["id"]}));
    assert_ne!(cli(&f, &["show", task])["status"], "working");
    f.coord(json!({"action":"ack","agent":new,"message":message["id"]}));
    assert_eq!(cli(&f, &["show", task])["assignment_acknowledged"], true);
    assert!(
        !run_cli(
            &f,
            None,
            &[
                "switch",
                task,
                "--provider",
                "claude",
                "--expected-run",
                old
            ]
        )
        .status
        .success()
    );
    assert!(
        call_at(
            &f.socket,
            Request::Coordination(
                json!({"action":"result","task":task,"agent":old,"text":"Late result"})
            )
        )
        .is_err()
    );
    f.coord(json!({"action":"result","task":task,"agent":new,"text":"Counts verified"}));
    assert_eq!(cli(&f, &["show", task])["status"], "ready_for_review");
    assert_eq!(
        cli(&f, &["complete", task, "Accepted counts"])["status"],
        "done"
    );
}

#[test]
fn task_new_worktree_replays_after_restart_and_supports_human_review() {
    let mut f = Fixture::new();
    let ws = workspace(&f);
    let key = id();
    let args = [
        "start",
        "Worker objective",
        "--provider",
        "claude",
        "--workspace",
        &ws,
        "--new-worktree",
        "feature-counts",
        "--independent-review",
        "--request-id",
        &key,
    ];
    let created = cli(&f, &args);
    let task = created["id"].as_str().unwrap();
    let worker = created["run"].as_str().unwrap();
    let child = created["workspace"].as_str().unwrap();
    assert_ne!(ws, child);
    poll_ready(&f, created["runs"][0]["pane"].as_str().unwrap(), "READY");
    f.rpc(Request::Stop);
    f.child.wait().unwrap();
    // Simulate process loss after layout persistence and before clearing the receipt.
    let db = rusqlite::Connection::open(f.dir.path().join("state/coordination.sqlite")).unwrap();
    let receipt = format!("task-request:{key}");
    db.execute(
        "UPDATE records SET value=json_set(value,'$.phase','registered') WHERE id=?",
        [&receipt],
    )
    .unwrap();
    db.execute("UPDATE records SET value=json_set(value,'$.transition',?,'$.state','switching') WHERE id=?",[&receipt,task]).unwrap();
    db.execute(
        "UPDATE records SET value=json_set(value,'$.task_starting',json('true')) WHERE id=?",
        [worker],
    )
    .unwrap();
    drop(db);
    f.child = Fixture::launch(f.dir.path());
    f.wait(|| connect_to(&f.socket).is_ok());
    f.wait(|| cli(&f, &["show", task])["transition"].is_null());
    let replay = cli(&f, &args);
    assert_eq!(replay["run"], worker);
    assert_eq!(replay["assignment_message"], created["assignment_message"]);
    let Message::State(s) = f.rpc(Request::State) else {
        panic!()
    };
    assert_eq!(s.workspaces.len(), 2);
    assert_eq!(
        s.workspaces
            .iter()
            .find(|w| w.id == child)
            .unwrap()
            .tabs
            .len(),
        1
    );
    f.coord(
        json!({"action":"result","agent":worker,"task":task,"text":"Verified in the checkout"}),
    );
    assert!(
        !run_cli(&f, None, &["complete", task, "Accept"])
            .status
            .success()
    );
    // Adding a coordinator later cannot transfer the user's review or acceptance.
    f.coord(json!({"action":"start","workspace":child,"provider":"claude","role":"coordinator"}));
    let review = cli(
        &f,
        &[
            "start",
            "Review counts",
            "--provider",
            "claude",
            "--workspace",
            child,
            "--review-of",
            task,
        ],
    );
    assert_ne!(review["run"], worker);
    assert!(review["owner"].is_null());
    f.coord(json!({"action":"result","agent":review["run"],"task":review["id"],"text":"Independently checked"}));
    assert_eq!(
        cli(&f, &["complete", task, "Accepted review"])["review"],
        "Accepted review"
    );
}

#[test]
fn task_coordinator_peer_handoff_returns_action_without_blocking() {
    let f = Fixture::new();
    let ws = workspace(&f);
    let parent =
        f.coord(json!({"action":"start","workspace":ws,"provider":"claude","role":"coordinator"}));
    let caller = parent["agent"]["id"].as_str().unwrap();
    let key = id();
    let start = [
        "start",
        "Inspect handoff",
        "--workspace",
        &ws,
        "--request-id",
        &key,
        "--wait",
    ];
    let result = run_cli(&f, Some(caller), &start);
    assert!(!result.status.success());
    let task: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(task["owner"], caller);
    assert_eq!(task["runs"][0]["provider"], "claude");
    assert_eq!(task["status"], "sender_action_required");
    assert!(task["next_action"].is_string());
    let id = task["id"].as_str().unwrap();
    f.coord(json!({"action":"ack","agent":task["run"],"message":task["assignment_message"]}));
    assert!(run_cli(&f, Some(caller), &start).status.success());
    assert!(!run_cli(&f, None, &["cancel", id]).status.success());
    assert!(run_cli(&f, Some(caller), &["cancel", id]).status.success());
    let view = cli(&f, &["show", id]);
    assert_eq!(view["status"], "cancelled");
    assert_eq!(view["runs"][0]["stopped"], true);
    assert!(
        call_at(
            &f.socket,
            Request::SwitchTaskWorker {
                request_id: jam_core::id(),
                task: id.into(),
                expected_run: task["run"].as_str().unwrap().into(),
                provider: Agent::Claude,
                note: None,
                caller: Some(caller.into())
            }
        )
        .is_err()
    );
}

#[test]
fn task_switch_adopts_a_closed_legacy_worker_and_retries_a_held_lease() {
    let f = Fixture::new();
    let ws = workspace(&f);
    install_fake_codex(&f);
    let owner =
        f.coord(json!({"action":"start","workspace":ws,"provider":"claude","role":"coordinator"}));
    let caller = owner["agent"]["id"].as_str().unwrap();
    let outgoing =
        f.coord(json!({"action":"start","workspace":ws,"provider":"claude","role":"worker"}));
    let old = outgoing["agent"]["id"].as_str().unwrap();
    let pane = outgoing["agent"]["pane"].as_str().unwrap();
    poll_ready(&f, pane, "READY");
    let task = f.coord(json!({"action":"task","owner":caller,"objective":"Legacy task"}));
    let id = task["id"].as_str().unwrap();
    f.coord(json!({"action":"assign","task":id,"agent":old}));
    let event = json!({"hook_event_name":"Stop","session_id":old,"permission_mode":"plan"});
    assert!(
        f.in_provider(
            pane,
            &format!("printf '%s' '{event}' | jam skill context --agent claude")
        )
        .status
        .success()
    );
    f.rpc(Request::Close { pane: pane.into() });
    let old_view = cli(&f, &["show", id]);
    assert_eq!(old_view["status"], "handoff_failed");
    let lock = std::fs::File::open(f.dir.path().join(format!("state/agent-{old}.lock"))).unwrap();
    lock.try_lock().unwrap();
    let key = jam_core::id();
    let args = ["switch", id, "--provider", "codex", "--request-id", &key];
    let failed = run_cli(&f, Some(caller), &args);
    assert!(!failed.status.success());
    let partial: Value = serde_json::from_slice(&failed.stdout).unwrap();
    assert_eq!(partial["status"], "handoff_failed");
    assert!(
        partial["handoff_error"]
            .as_str()
            .unwrap()
            .contains("still running")
    );
    assert!(!f.dir.path().join("codex-log").exists());
    drop(lock);
    let finished = run_cli(&f, Some(caller), &args);
    assert!(
        finished.status.success(),
        "{}",
        String::from_utf8_lossy(&finished.stderr)
    );
    let switched: Value = serde_json::from_slice(&finished.stdout).unwrap();
    assert_eq!(switched["run"], partial["run"]);
    assert_eq!(switched["runs"].as_array().unwrap().len(), 2);
    poll_ready(
        &f,
        switched["runs"][1]["pane"].as_str().unwrap(),
        "CODEX READY",
    );
    let log = std::fs::read_to_string(f.dir.path().join("codex-log")).unwrap();
    let tui = log
        .lines()
        .map(|l| serde_json::from_str::<Value>(l).unwrap())
        .find(|v| v["argv"].is_array())
        .unwrap();
    let flags = tui["argv"].as_array().unwrap();
    assert!(
        flags
            .windows(2)
            .any(|p| p == [json!("--sandbox"), json!("read-only")])
    );
    assert!(!flags.contains(&json!("--yolo")));
}

#[test]
fn task_cli_requires_daemon_support_before_sending_a_mutation() {
    use std::os::unix::net::UnixListener;
    let start = [
        "task",
        "start",
        "test",
        "--provider",
        "codex",
        "--workspace",
        "fixture",
    ];
    for (args, caps, expected) in [
        (start.to_vec(), vec!["coordination"], "Update this machine"),
        (
            [start.as_slice(), &["--yolo"]].concat(),
            vec!["task_runs_v1"],
            "before starting a task",
        ),
        (
            vec!["coordinate", "resume", "fixture", "--yolo"],
            vec!["task_runs_v1"],
            "before resuming",
        ),
    ] {
        let tmp = tempfile::tempdir().unwrap();
        let socket = tmp.path().join("old.sock");
        let listener = UnixListener::bind(&socket).unwrap();
        let daemon = std::thread::spawn(move || {
            let (mut client, _) = listener.accept().unwrap();
            write_frame(&mut client, &Message::Hello(VERSION.into())).unwrap();
            let r: Request = read_frame(&mut client).unwrap();
            assert!(
                matches!(r, Request::Capabilities)
                    || matches!(r, Request::Client{request,..} if matches!(*request, Request::Capabilities))
            );
            write_frame(
                &mut client,
                &Message::Capabilities(caps.into_iter().map(str::to_owned).collect()),
            )
            .unwrap();
        });
        let result = Command::new(env!("CARGO_BIN_EXE_jam"))
            .env("JAM_SOCKET", socket)
            .args(args)
            .output()
            .unwrap();
        assert!(!result.status.success());
        assert!(String::from_utf8_lossy(&result.stderr).contains(expected));
        daemon.join().unwrap();
    }
}

#[test]
fn task_start_full_access_is_explicit_and_idempotent() {
    let f = Fixture::new();
    install_fake_codex(&f);
    let ws = workspace(&f);
    let key = id();
    let args = [
        "start",
        "Examine counts",
        "--workspace",
        &ws,
        "--provider",
        "codex",
        "--request-id",
        &key,
        "--yolo",
    ];
    let task = cli(&f, &args);
    let run = task["run"].as_str().unwrap();
    poll_ready(&f, task["runs"][0]["pane"].as_str().unwrap(), "CODEX READY");
    let board = f.coord(json!({"action":"list"}));
    let agent = board["agents"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["id"] == run)
        .unwrap();
    assert_eq!(agent["bypass"], true);
    assert_eq!(cli(&f, &args)["run"], run);
    assert!(!run_cli(&f, None, &args[..args.len() - 1]).status.success());
}

#[test]
fn resume_full_access_preserves_thread_and_pane_on_retries() {
    let f = Fixture::new();
    install_fake_codex(&f);
    let ws = workspace(&f);
    let task = cli(
        &f,
        &[
            "start",
            "Read counts",
            "--workspace",
            &ws,
            "--provider",
            "codex",
        ],
    );
    let run = task["run"].as_str().unwrap();
    let pane = task["runs"][0]["pane"].as_str().unwrap();
    poll_ready(&f, pane, "CODEX READY");
    let original = f.coord(json!({"action":"list"}))["agents"][0].clone();
    assert_ne!(original["bypass"], true);
    let resume = || {
        Command::new(env!("CARGO_BIN_EXE_jam"))
            .env("JAM_SOCKET", &f.socket)
            .env("HOME", f.dir.path())
            .env_remove("JAM_AGENT_ID")
            .env_remove("JAM_PANE_ID")
            .args(["--json", "coordinate", "resume", run, "--yolo"])
            .output()
            .unwrap()
    };
    let denied = call_at(
        &f.socket,
        Request::Coordination(json!({
            "action":"resume", "agent":run, "caller":run, "yolo":true
        })),
    );
    assert!(
        denied.is_err(),
        "A restricted worker must not elevate its own run"
    );
    let sessions = f.dir.path().join("codex-sessions.json");
    let saved = std::fs::read(&sessions).unwrap();
    std::fs::write(&sessions, "{}").unwrap();
    assert!(!resume().status.success());
    assert_eq!(
        f.coord(json!({"action":"list"}))["agents"][0]["run_id"],
        original["run_id"]
    );
    std::fs::write(&sessions, saved).unwrap();
    std::thread::scope(|scope| {
        let requests = [scope.spawn(resume), scope.spawn(resume)];
        for request in requests {
            let reply = request.join().unwrap();
            assert!(
                reply.status.success(),
                "{}",
                String::from_utf8_lossy(&reply.stderr)
            );
        }
    });
    let relaunched = f.coord(json!({"action":"list"}))["agents"][0].clone();
    assert_eq!(relaunched["pane"], pane);
    assert_eq!(relaunched["session"], original["session"]);
    assert_ne!(relaunched["run_id"], original["run_id"]);
    assert_eq!(
        cli(&f, &["show", task["id"].as_str().unwrap()])["tab"],
        task["tab"]
    );
    let log = std::fs::read_to_string(f.dir.path().join("codex-log")).unwrap();
    let launches: Vec<Value> = log
        .lines()
        .map(|l| serde_json::from_str::<Value>(l).unwrap())
        .filter(|v| v["argv"].is_array())
        .collect();
    assert_eq!(launches.len(), 2);
    assert!(
        launches[1]["argv"]
            .as_array()
            .unwrap()
            .contains(&json!("--yolo"))
    );
    assert_eq!(
        launches[1]["argv"].as_array().unwrap().last().unwrap(),
        &original["session"]
    );
}
