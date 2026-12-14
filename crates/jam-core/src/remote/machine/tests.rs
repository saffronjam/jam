use super::*;

#[test]
fn management_choices_require_a_known_host_and_preserve_compatible_sessions() {
    let mut host = json!({"platform":"linux","arch":"aarch64","running":false,"installed":false});
    assert_eq!(actions(&host, true, "new").unwrap(), ["install"]);
    assert!(actions(&host, false, "new").unwrap().is_empty());
    host["installed"] = json!(true);
    host["installed_version"] = json!("0.0.1");
    host["installed_info"] = json!({"protocol":VERSION});
    assert_eq!(actions(&host, true, "new").unwrap(), ["start"]);
    host["installed_info"]["server_build"] = json!("old");
    assert_eq!(
        actions(&host, true, "new").unwrap(),
        ["start", "upgrade_stopped"]
    );
    assert_eq!(actions(&host, false, "new").unwrap(), ["start"]);
    host["running"] = json!(true);
    host["info"] = json!({"protocol":VERSION,"release_version":"0.0.1","build":"previous"});
    assert_eq!(actions(&host, true, "new").unwrap(), ["connect", "upgrade"]);
    assert_eq!(actions(&host, false, "new").unwrap(), ["connect"]);
    host["info"]["protocol"] = json!("older protocol");
    assert!(actions(&host, true, "new").unwrap().is_empty());
    host["identity"] = json!({"pid":42});
    assert_eq!(actions(&host, true, "new").unwrap(), ["takeover"]);
    host["recovery"] = json!({"id":"interrupted"});
    assert_eq!(actions(&host, true, "new").unwrap(), ["recover"]);
    host["installed_version"] = json!("999.0.0");
    assert_eq!(actions(&host, true, "new").unwrap(), ["update_client"]);
    host["problem"] = json!("Unverified host");
    assert!(actions(&host, true, "new").unwrap().is_empty());
    assert_eq!(platform_key(&host).unwrap(), "aarch64");
    host["platform"] = json!("macos");
    host["arch"] = json!("arm64");
    assert_eq!(platform_key(&host).unwrap(), "macos-aarch64");
}

/// Launched with a private SSH daemon and isolated user state by machine_ssh.py.
#[test]
#[ignore = "requires isolated OpenSSH fixture"]
#[cfg(target_os = "macos")]
fn mac_ssh_lifecycle() {
    let root = PathBuf::from(std::env::var_os("JAM_MACHINE_FIXTURE").unwrap());
    if std::env::var_os("JAM_TEST_DESKTOP_START").is_some() {
        crate::server_control::start_desktop(&root.join("bundle/Contents/MacOS/jamd")).unwrap();
        return;
    }
    with_test_ssh(root.join("ssh"), || exercise_host(&root)).unwrap();
}

#[cfg(target_os = "macos")]
fn exercise_host(root: &Path) -> Result<()> {
    let artifacts = root.join("bundle/Contents/Resources/remote");
    let socket = root.join("host.sock");
    let endpoint = crate::id();
    let base =
        json!({"id":endpoint,"destination":"fixture","name":"Fixture","artifacts":artifacts});
    let inspect = || {
        let mut req = base.clone();
        req["action"] = json!("inspect_machine");
        machine_command(&req)
    };
    let execute = |host: &Value, choice: &str| {
        let mut req = base.clone();
        req["action"] = json!("apply_machine");
        req["inspection"] = json!(host.to_string());
        req["choice"] = json!(choice);
        machine_command(&req)
    };
    let fresh = inspect()?;
    assert_eq!(fresh["actions"], json!(["install"]), "{fresh}");
    assert!(list()?.is_empty());
    assert!(!root.join("host-state").exists());
    assert!(execute(&fresh, "takeover").is_err());
    let open_desktop = || -> Result<()> {
        let output = Command::new(std::env::current_exe()?)
            .args([
                "remote::machine::tests::mac_ssh_lifecycle",
                "--exact",
                "--ignored",
            ])
            .env("JAM_TEST_DESKTOP_START", "1")
            .env("JAM_STATE_DIR", root.join("host-state"))
            .env("HOME", root.join("home"))
            .env("JAM_SOCKET", &socket)
            .env("XDG_CONFIG_HOME", root.join("config"))
            .output()?;
        ensure!(
            output.status.success(),
            "Desktop startup failed: {}",
            String::from_utf8_lossy(&output.stdout)
        );
        Ok(())
    };
    open_desktop()?;
    let existing = inspect()?;
    assert_eq!(existing["actions"], json!(["connect"]));
    assert!(!root.join("host-state/servers/current").exists());
    let desktop_incarnation = existing["sessions"]["incarnation"].clone();
    assert!(execute(&fresh, "install")?["changed"].is_object());
    assert_eq!(inspect()?["sessions"]["incarnation"], desktop_incarnation);
    crate::stop_local_at(&socket)?;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while std::os::unix::net::UnixStream::connect(&socket).is_ok() {
        ensure!(
            std::time::Instant::now() < deadline,
            "Fixture daemon did not stop"
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert_eq!(execute(&fresh, "install")?["id"], endpoint);
    let host = inspect()?;
    open_desktop()?;
    assert_eq!(
        inspect()?["sessions"]["incarnation"],
        host["sessions"]["incarnation"]
    );
    assert_eq!(host["actions"], json!(["connect"]));
    assert_eq!(list()?[0].os.as_ref().unwrap().platform, "macos");
    let ws = root.join("project");
    fs::create_dir(&ws)?;
    let cli = root.join("host-state/servers/current/jam");
    let local = |args: &[&str]| -> Result<Value> {
        let output = Command::new(&cli)
            .arg("--json")
            .args(args)
            .env("JAM_SOCKET", &socket)
            .env("JAM_STATE_DIR", root.join("host-state"))
            .output()?;
        ensure!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        Ok(serde_json::from_slice(&output.stdout)?)
    };
    let created = local(&[
        "workspace",
        "create",
        ws.to_str().unwrap(),
        "--name",
        "Shared",
    ])?;
    let pane = created["State"]["panes"][0]["id"]
        .as_str()
        .context("missing pane")?;
    assert!(execute(&host, "connect")?["changed"].is_object());
    let live = inspect()?;
    assert_eq!(live["terminals"], 1);
    let incarnation = live["sessions"]["incarnation"].clone();
    assert_eq!(execute(&live, "connect")?["id"], endpoint);
    let path = connect(&endpoint)?;
    check_preview_forwarding(&endpoint, &path, pane)?;
    call_at(
        &path,
        Request::Send {
            pane: pane.into(),
            data: b"echo REMOTE_$((20+22))\r".to_vec(),
        },
    )?;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while !local(&["pane", "capture", "--pane", pane])?["Capture"]
        .as_str()
        .unwrap()
        .contains("REMOTE_42")
    {
        ensure!(
            std::time::Instant::now() < deadline,
            "Local mirror did not see remote input"
        );
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    disconnect(&endpoint);
    assert_eq!(inspect()?["sessions"]["incarnation"], incarnation);
    let archive = artifacts.join("macos-aarch64.tar.gz");
    let remote = list()?.remove(0);
    // Rollout and machine-menu updates share this admission path. A stale
    // list of session generations must never stop the live server.
    let stale = approved_sessions(&host)?;
    assert!(mac_install(&remote, &archive, true, Some(&stale)).is_err());
    assert_eq!(inspect()?["sessions"]["incarnation"], incarnation);
    let approval = approved_sessions(&inspect()?)?;
    mac_install(&remote, &archive, true, Some(&approval))?;
    let upgraded = inspect()?;
    assert_ne!(upgraded["sessions"]["incarnation"], incarnation);
    restart_mac(&endpoint, &artifacts.join("macos-aarch64.tar.gz"))?;
    assert_ne!(inspect()?["sessions"]["incarnation"], incarnation);
    local(&["daemon", "stop"])?;
    disconnect(&endpoint);
    let stopped = inspect()?;
    assert_eq!(stopped["actions"], json!(["start"]));
    execute(&stopped, "start")?;
    assert_eq!(inspect()?["workspaces"], 1);
    // Simulate an interrupted acknowledgement after a real transaction
    // verified its replacement. Recovery must keep the same running daemon.
    let before_recovery = inspect()?["sessions"]["incarnation"].clone();
    let receipt = fs::read_dir(root.join("host-state/server-actions"))?
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.path().join("transaction.json"))
        .find(|path| fs::read_to_string(path).is_ok_and(|text| text.contains("committed")))
        .context("Missing verified transaction")?;
    let mut transaction: Value = serde_json::from_slice(&fs::read(&receipt)?)?;
    transaction["phase"] = json!("health_verified");
    fs::write(receipt, serde_json::to_vec(&transaction)?)?;
    let interrupted = inspect()?;
    assert_eq!(interrupted["actions"], json!(["recover"]));
    execute(&interrupted, "recover")?;
    assert_eq!(inspect()?["sessions"]["incarnation"], before_recovery);

    // Older daemons advertise their wire generation in release.json. The
    // live socket still supplies the kernel identity to the takeover.
    let metadata = root.join("release.json");
    let mut legacy: Value = serde_json::from_slice(&fs::read(&metadata)?)?;
    legacy["protocol"] = json!("jam/7:ghostty/483ea3d:text");
    fs::write(&metadata, serde_json::to_vec(&legacy)?)?;
    let previous = inspect()?;
    assert_eq!(previous["actions"], json!(["takeover"]));
    execute(&previous, "takeover")?;
    assert_eq!(inspect()?["actions"], json!(["connect"]));
    // Simulate process loss before the health-verified receipt was written.
    // Rollback must identify the replacement through the kernel before stopping it.
    let before_rollback = inspect()?["sessions"]["incarnation"].clone();
    let transactions = root.join("host-state/server-actions");
    let (journal, mut saved) = fs::read_dir(transactions)?
        .filter_map(|entry| {
            let journal = entry.ok()?.path().join("transaction.json");
            let saved: Value = serde_json::from_slice(&fs::read(&journal).ok()?).ok()?;
            (saved["phase"] == "committed" && saved["token"].is_string())
                .then_some((journal, saved))
        })
        .max_by_key(|(journal, _)| journal.metadata().and_then(|m| m.modified()).ok())
        .context("Missing committed live-server replacement")?;
    saved["phase"] = json!("installing");
    fs::write(&journal, serde_json::to_vec(&saved)?)?;
    fs::write(
        root.join("host-state/.upgrade-boot.json"),
        serde_json::to_vec(&json!({"token":saved["token"]}))?,
    )?;
    let interrupted = inspect()?;
    assert_eq!(interrupted["actions"], json!(["recover"]));
    execute(&interrupted, "recover")?;
    assert_ne!(inspect()?["sessions"]["incarnation"], before_rollback);
    assert_eq!(
        serde_json::from_slice::<Value>(&fs::read(journal)?)?["phase"],
        "rolled_back"
    );
    local(&["daemon", "stop"])?;
    disconnect(&endpoint);
    Ok(())
}

#[cfg(target_os = "macos")]
fn check_preview_forwarding(endpoint: &str, path: &Path, pane: &str) -> Result<()> {
    use crate::pane_links::LinkAction;
    use crate::remote::previews;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::{TcpListener, TcpStream};
    let listener = TcpListener::bind(("127.0.0.1", 0))?;
    let port = listener.local_addr()?.port();
    let action = |action| {
        call_at(
            path,
            Request::PaneLinks {
                pane: pane.into(),
                generation: None,
                action,
            },
        )
    };
    let publish = |url: String| -> Result<_> {
        let Message::PaneLink(chip) = action(LinkAction::Add {
            name: "Docs".into(),
            url,
            pid: None,
            close: None,
        })?
        else {
            bail!("Missing preview chip");
        };
        Ok(chip.id)
    };
    let resolve = |id: &str| {
        previews::resolve(
            endpoint,
            &format!("{endpoint}|{pane}"),
            &format!("{endpoint}|{id}"),
        )
    };
    let first = publish(format!("http://127.0.0.1:{port}/docs?q=hello#top"))?;
    let second = publish(format!("http://127.0.0.1:{port}/api"))?;
    let external = publish("https://example.org/report".into())?;
    assert_eq!(resolve(&external)?, "https://example.org/report");
    let resolved = url::Url::parse(&resolve(&first)?)?;
    assert_eq!(resolved.path(), "/docs");
    assert_eq!(resolved.query(), Some("q=hello"));
    assert_eq!(resolved.fragment(), Some("top"));
    let forwarded = resolved.port_or_known_default().unwrap();
    assert_ne!(forwarded, port);
    assert_eq!(url::Url::parse(&resolve(&second)?)?.port(), Some(forwarded));
    let mut client = TcpStream::connect(("127.0.0.1", forwarded))?;
    let timeout = std::time::Duration::from_secs(5);
    client.set_read_timeout(Some(timeout))?;
    client.write_all(b"GET /docs?q=hello HTTP/1.0\r\n\r\n")?;
    listener.set_nonblocking(true)?;
    let start = std::time::Instant::now();
    let mut host = loop {
        match listener.accept() {
            Ok((connection, _)) => break connection,
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock && start.elapsed() < timeout => {
                std::thread::sleep(std::time::Duration::from_millis(10))
            }
            Err(e) => return Err(e.into()),
        }
    };
    host.set_read_timeout(Some(timeout))?;
    let mut request = String::new();
    BufReader::new(&host).read_line(&mut request)?;
    assert_eq!(request, "GET /docs?q=hello HTTP/1.0\r\n");
    host.write_all(b"HTTP/1.0 200 OK\r\nContent-Length: 6\r\n\r\nhosted")?;
    drop(host);
    let mut body = String::new();
    client.read_to_string(&mut body)?;
    assert!(body.ends_with("hosted"));
    for (id, reachable) in [(&first, true), (&second, false)] {
        action(LinkAction::Dismiss { link: id.clone() })?;
        let Message::State(state) = call_at(path, Request::State)? else {
            bail!("Missing state")
        };
        previews::retain(endpoint, &state);
        assert!(resolve(id).is_err());
        assert_eq!(
            TcpStream::connect(("127.0.0.1", forwarded)).is_ok(),
            reachable
        );
    }
    Ok(())
}

#[test]
fn old_inspection_cannot_restore_disabled_lingering_after_enable() {
    let id = crate::id();
    observe_host(&id, true, || {
        forget_host(&id);
        Ok(json!({"persistent":false}))
    })
    .unwrap();
    let next = observe_host(&id, false, || Ok(json!({"persistent":true}))).unwrap();
    forget_host(&id);
    assert_eq!(next["persistent"], true);
}
