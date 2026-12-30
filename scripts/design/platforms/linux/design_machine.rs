impl Machine {
    pub(crate) fn design_inspection(self: &Rc<Self>, desktop: &Rc<Desktop>) {
        inspection::open(desktop, Some(self));
    }
    fn design_status(&self) {
        let data = crate::window::design_data();
        let remote = !self.endpoint.is_empty();
        let status = match (remote, data["id"].as_str().unwrap()) {
            (true, "machines.connecting") => "Connecting…",
            (true, "machines.offline" | "upgrades.consent" | "upgrades.recover" | "upgrades.interrupted") => "Connection timed out",
            (true, _) => "Connected",
            _ => "",
        };
        let offline = remote && status != "Connected";
        self.offline.set(offline);
        if status == "Connection timed out" { self.last_error.replace(status.into()); }
        self.home.replace("/home/demo".into());
        self.capabilities.replace(
            ["move_tab", "worktree_regroup", "worktree_branches", "coordination_v1"]
                .map(String::from)
                .to_vec(),
        );
        self.control.info.replace(serde_json::json!({
            "state": if data["id"] == "machines.server-takeover" { "takeover_required" } else { "connected" },
            "compatible": true, "terminals": 2, "update_available": true, "can_takeover": data["id"] == "machines.server-takeover"
        }));
        if remote {
            self.set_status(status, if offline { "offline" } else { "connected" });
        } else if data["id"] == "machines.server-takeover" {
            self.show_server_status();
        } else {
            self.set_status("", "connected");
        }
    }
}
