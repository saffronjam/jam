// Feed the real update sheet the results of a staged download in the disposable host.
fn design_download(release: &Release) -> Result<Prepared> {
    let data = crate::window::design_data();
    match data["id"].as_str() {
        Some("upgrades.staging") => std::thread::park(),
        Some("upgrades.error") => anyhow::bail!("The downloaded archive could not be verified."),
        _ => {}
    }
    let stage = serde_json::from_value(serde_json::json!({
        "directory": "/tmp/stage", "archive": "/tmp/stage/archive", "release": release
    }))?;
    let plan = serde_json::from_value(serde_json::json!({
        "installation": "/opt/jam", "local_running": true, "app_pids": [], "offline": ["Build server"],
        "targets": [{"endpoint":"","name":"Local","panes":["Shell","Build"],"incarnation":"fixture",
                     "build":"reference","version":env!("CARGO_PKG_VERSION")}]
    }))?;
    Ok(Prepared::Installation(stage, plan))
}

impl Updates {
    pub(crate) fn design_show(self: &Rc<Self>, desktop: &Rc<Desktop>, mode: &str) {
        let version = "0.0.18";
        if matches!(mode, "recover" | "interrupted") {
            self.recovery.replace(Some(crash_recovery::Pending {
                version: version.into(),
                journal: "/tmp/fixture-journal".into(),
                phase: "interrupted".into(),
                error: Some("Build server is offline.".into()),
            }));
            if mode == "recover" {
                self.recovery_dialog(desktop.view.upcast_ref());
            } else {
                desktop.notifications.recovery(|| {});
            }
            return;
        }
        if mode == "notice" {
            desktop
                .notifications
                .update("Jam is up to date.", Some(version));
            return;
        }
        self.release.replace(Some(Release {
            schema: 1,
            version: version.into(),
            protocol: jam_core::VERSION.into(),
            min_macos: String::new(),
            assets: vec![],
        }));
        self.refresh();
        if mode != "available" {
            self.prepare(desktop.view.upcast_ref());
        }
    }
}
