use super::*;

#[test]
fn managed_codex_hooks_track_nested_workers_plans_and_interrupts() {
    let f = Fixture::new();
    install_fake_codex(&f);
    let Message::State(state) = f.rpc(Request::CreateWorkspace {
        path: f.dir.path().to_string_lossy().into(),
        name: "Hook progress".into(),
    }) else {
        panic!("workspace creation failed");
    };
    let worker=f.coord(json!({"action":"start","workspace":state.workspaces[0].id,"provider":"codex","role":"worker"}));
    let pane = worker["agent"]["pane"].as_str().unwrap();
    f.wait(|| matches!(f.rpc(Request::Capture {pane:pane.into()}), Message::Capture(s) if s.contains("CODEX READY")));
    let board = f.coord(json!({"action":"list"}));
    let session = board["agents"][0]["session"].as_str().unwrap();
    let hook = |mut event: serde_json::Value| {
        if event["session_id"].is_null() {
            event["session_id"] = json!(session);
        }
        let done = f.dir.path().join("hook-done");
        std::fs::write(f.dir.path().join("hook.json"), event.to_string()).unwrap();
        f.rpc(Request::Send {
            pane: pane.into(),
            data: b"fire test hook\r".to_vec(),
        });
        f.wait(|| done.is_file());
        std::fs::remove_file(done).unwrap();
    };
    let expect = |wanted: &[(&str, u8)]| {
        f.wait(|| {
            let Message::State(state) = f.rpc(Request::State) else {
                return false;
            };
            state
                .panes
                .iter()
                .find(|p| p.id == pane)
                .unwrap()
                .progress
                .iter()
                .map(|s| (s.label.as_str(), s.percent))
                .eq(wanted.iter().copied())
        });
    };
    hook(json!({"hook_event_name":"UserPromptSubmit","turn_id":"second"}));
    let child = jam_core::id();
    hook(
        json!({"hook_event_name":"SubagentStop","agent_id":child,"agent_type":"explorer","session_id":child,"turn_id":"child-turn"}),
    );
    expect(&[]);
    hook(
        json!({"hook_event_name":"PostToolUse","tool_name":"spawn_agent","tool_input":{"agent_type":"explorer"},"tool_response":json!({"agent_id":child,"nickname":"Research"}).to_string(),"turn_id":"second"}),
    );
    expect(&[("Research", 100)]);
    let plan = json!({"hook_event_name":"PostToolUse","tool_name":"update_plan","tool_input":{"plan":[{"step":"Build","status":"in_progress"},{"step":"Test","status":"pending"}]},"turn_id":"second"});
    hook(plan.clone());
    expect(&[("Build", 50), ("Test", 0)]);
    hook(json!({"hook_event_name":"Interrupt","turn_id":"first"}));
    expect(&[("Build", 50), ("Test", 0)]);
    hook(json!({"hook_event_name":"Interrupt","turn_id":"second"}));
    hook(plan);
    expect(&[]);
}
