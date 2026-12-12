//! Server inspection and explicit, identity-bound takeover transactions.
use super::*;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};

#[derive(Clone, Serialize, Deserialize)]
struct Approval {
    endpoint: String,
    profile: String,
    identity: Value,
    expires: u64,
}
static APPROVALS: LazyLock<Mutex<HashMap<String, Approval>>> = LazyLock::new(Default::default);
static OPERATIONS: LazyLock<Mutex<HashMap<String, Value>>> = LazyLock::new(Default::default);
static ACTIVE: LazyLock<Mutex<HashMap<String, String>>> = LazyLock::new(Default::default);
fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
fn failure(error: &anyhow::Error, phase: &str) -> Value {
    json!({"code": if phase == "inspection" { "inspection_failed" } else { "server_action_failed" },
        "summary":if phase == "inspection" { "Could not inspect the server." } else { "Could not complete the server action." }, "phase":phase,
        "details":format!("{error:#}"), "retryable":true})
}
fn belongs_to_installation(executable: &Path, daemon: &Path) -> Result<bool> {
    let daemon = fs::canonicalize(daemon)?;
    if executable == daemon
        || crate::upgrade::appimage::previous_daemon(executable, &daemon)?
        || (cfg!(target_os = "macos")
            && daemon != super::preferred_daemon(&daemon)
            && fs::canonicalize(super::preferred_daemon(&daemon))
                .ok()
                .as_deref()
                == Some(executable))
    {
        return Ok(true);
    }
    // The macOS packager retains live, atomically replaced bundles beside the
    // installation. They remain ours even though their path has moved.
    let Some(bundle) = daemon.ancestors().nth(3) else {
        return Ok(false);
    };
    let Some(name) = bundle.file_name().and_then(|v| v.to_str()) else {
        return Ok(false);
    };
    if !name.ends_with(".app") {
        return Ok(false);
    }
    let Some(parent) = bundle.parent() else {
        return Ok(false);
    };
    let retired = parent.join(format!(".{name}.retired"));
    let Ok(relative) = executable.strip_prefix(retired) else {
        return Ok(false);
    };
    let mut components = relative.components();
    let Some(std::path::Component::Normal(generation)) = components.next() else {
        return Ok(false);
    };
    Ok(generation.to_string_lossy().starts_with("bundle-")
        && components.as_path() == Path::new(name).join("Contents/MacOS/jamd"))
}
fn running_server_state(info: &Value, status: &Value, foreign: bool) -> &'static str {
    if info["protocol"] != crate::VERSION
        || info["release_version"]
            .as_str()
            .and_then(|v| semver::Version::parse(v).ok())
            .is_none()
    {
        "unsupported"
    } else if foreign {
        "takeover_required"
    } else if status["compatible"] != true
        || (status["update_available"] == true && status["management_available"] == false)
    {
        "inspection_failed"
    } else if status["update_available"] == true {
        "update_available"
    } else {
        "connected"
    }
}
fn inspect(
    endpoint: &str,
    daemon: &Path,
    artifacts: &Path,
    path: &Path,
    state_dir: &Path,
) -> Result<Value> {
    if !endpoint.is_empty() {
        return remote::saved_status(endpoint, artifacts);
    }
    let mut value = super::local_status(daemon, path)?;
    let mut info = Value::Null;
    let mut identity = Value::Null;
    let mut foreign = false;
    let mut versions = vec![];
    if value["running"] == true {
        let stream = UnixStream::connect(path)?;
        let (pid, uid) = crate::protocol::peer_identity(&stream)?;
        anyhow::ensure!(
            uid == unsafe { libc::geteuid() },
            "Server belongs to another user"
        );
        // A bundle swap can unlink the old executable while its daemon is
        // still serving sessions. Live protocol metadata remains valid.
        let executable = crate::protocol::local_daemon_executable_on(&stream).ok();
        #[cfg(target_os = "linux")]
        let replaced = value["compatible"] == true
            && executable.as_ref().is_some_and(|path| {
                use std::os::unix::fs::MetadataExt;
                // Linux retains the mapped inode and its original name after an atomic rebuild.
                let Ok(installed) = fs::canonicalize(daemon) else {
                    return false;
                };
                let mut deleted_name = installed.into_os_string();
                deleted_name.push(" (deleted)");
                path.as_os_str() == deleted_name
                    && fs::metadata(format!("/proc/{pid}/exe")).is_ok_and(|m| m.nlink() == 0)
            });
        #[cfg(not(target_os = "linux"))]
        let replaced = false;
        let executable = executable.filter(|path| replaced || path.is_file());
        if let Some(executable) = &executable
            && !replaced
        {
            anyhow::ensure!(
                matches!(
                    executable.file_name().and_then(|v| v.to_str()),
                    Some("jamd" | "jam")
                ),
                "Socket is not owned by a Jam server"
            );
        }
        info = if value["compatible"] == true {
            json!({"build":value["build"], "protocol":value["protocol"],
                    "release_version":value["release_version"]})
        } else {
            binary_info(
                executable
                    .as_deref()
                    .context("Could not locate the running server executable")?,
            )?
        };
        if let Some(parent) = path.parent()
            && let Ok(bytes) = fs::read(parent.join("release.json"))
            && let Ok(metadata) = serde_json::from_slice::<Value>(&bytes)
            && metadata["pid"] == pid
        {
            versions.push(metadata["release_version"].clone());
        }
        value["management_available"] = json!(executable.is_some());
        if let Some(executable) = executable {
            foreign = !replaced && !belongs_to_installation(&executable, daemon)?;
            identity = json!({"pid":pid,"start":crate::protocol::process_start(pid)?,"executable":executable,"build":info["build"]});
        }
    }
    versions.push(info["release_version"].clone());
    let current = semver::Version::parse(crate::RELEASE_VERSION)?;
    let newer = versions
        .iter()
        .filter_map(|v| v.as_str())
        .filter_map(|v| semver::Version::parse(v).ok())
        .filter(|v| v > &current)
        .max();
    let state = if let Some(version) = newer {
        value["minimum_version"] = json!(version.to_string());
        "client_update_required"
    } else if value["running"] != true {
        "offline"
    } else {
        running_server_state(&info, &value, foreign)
    };
    if state == "inspection_failed" {
        value["management_available"] = json!(false);
        value["update_available"] = json!(false);
    }
    value["state"] = json!(state);
    value["identity"] = identity;
    value["build"] = info
        .get("build")
        .cloned()
        .unwrap_or_else(|| value["build"].clone());
    if state != "client_update_required"
        && let Ok(entries) = fs::read_dir(state_dir.join("server-actions"))
    {
        for entry in entries {
            let entry = entry?;
            let journal = entry.path().join("transaction.json");
            if !journal.is_file() {
                continue;
            }
            let saved: Value = serde_json::from_slice(&fs::read(&journal)?)?;
            if !matches!(saved["phase"].as_str(), Some("committed" | "rolled_back")) {
                value["state"] = json!("recovery_required");
                value["identity"] = json!({"recovery":entry.file_name().to_string_lossy(),"phase":saved["phase"],"live":value["identity"]});
                value["can_takeover"] = json!(true);
                return Ok(value);
            }
        }
    }
    value["can_takeover"] = json!(
        matches!(state, "unsupported" | "takeover_required")
            && value["available_build"].is_string()
            && !value["identity"].is_null()
    );
    // Incompatibility is a persistent status, not an operation error.
    if matches!(
        state,
        "unsupported" | "takeover_required" | "client_update_required"
    ) {
        value["error"] = Value::Null;
    }
    Ok(value)
}
pub(super) fn journal_phase(path: &Path, phase: &str) -> Result<()> {
    let mut value: Value = serde_json::from_slice(&fs::read(path)?)?;
    value["phase"] = json!(phase);
    write_journal(path, &value)
}
pub(super) fn write_journal(path: &Path, value: &Value) -> Result<()> {
    use std::io::Write;
    let temporary = path.with_extension(format!("{}.tmp", crate::id()));
    let mut file = fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(&temporary)?;
    file.write_all(&serde_json::to_vec(&value)?)?;
    file.sync_all()?;
    fs::rename(temporary, path)?;
    fs::File::open(path.parent().context("Missing journal directory")?)?.sync_all()?;
    Ok(())
}
pub(super) fn recover(id: &str, identity: &Value, socket: &Path, state: &Path) -> Result<()> {
    let _lock = super::action_lock(state)?;
    recover_locked(id, identity, socket, state)
}

pub(super) fn recover_locked(
    id: &str,
    identity: &Value,
    socket: &Path,
    state: &Path,
) -> Result<()> {
    let recovery = identity["recovery"]
        .as_str()
        .context("Missing recovery identity")?;
    uuid::Uuid::parse_str(recovery)?;
    let journal = state
        .join("server-actions")
        .join(recovery)
        .join("transaction.json");
    let value: Value = serde_json::from_slice(&fs::read(&journal)?)?;
    let old = value["previous"].as_str().map(Path::new);
    let new = Path::new(
        value["replacement"]
            .as_str()
            .context("Missing replacement server")?,
    );
    if value["phase"] == "health_verified" {
        if identity["live"].is_null() && UnixStream::connect(socket).is_err() {
            let metadata = binary_info(new)?;
            let build = metadata["build"]
                .as_str()
                .context("Missing recovery build")?;
            start_local(new, build, socket, state)?;
        }
        anyhow::ensure!(
            crate::protocol::local_daemon_executable(socket)? == fs::canonicalize(new)?,
            "The running server changed. Recovery was left pending"
        );
        super::activate_managed(new, state)?;
        if state.join(".upgrade-boot.json").exists() {
            call_at(
                socket,
                Request::CommitUpgrade {
                    token: recovery.into(),
                },
            )?;
        }
        journal_phase(&journal, "committed")?;
        return Ok(());
    }
    progress(id, "restoring");
    if let Ok(stream) = UnixStream::connect(socket) {
        let executable = crate::protocol::local_daemon_executable_on(&stream)?;
        if old.is_some_and(|old| fs::canonicalize(old).ok().as_ref() == Some(&executable))
            && value["phase"] == "stopping"
        {
            journal_phase(&journal, "rolled_back")?;
            return Ok(());
        }
        anyhow::ensure!(
            executable == fs::canonicalize(new)? && state.join(".upgrade-boot.json").is_file(),
            "Another server is running. Recovery was left pending"
        );
        let (pid, _) = crate::protocol::peer_identity(&stream)?;
        anyhow::ensure!(
            identity["live"]["pid"] == pid,
            "Server changed before recovery"
        );
        crate::protocol::stop_local_expected(
            socket,
            pid,
            &executable,
            identity["live"]["start"]
                .as_str()
                .context("Missing process identity")?,
        )?;
        wait_for_shutdown(socket, pid)?;
    }
    anyhow::ensure!(
        UnixStream::connect(socket).is_err(),
        "Server did not stop for recovery"
    );
    crate::upgrade::restore_checkpoint_at(&journal, state)?;
    if value["was_running"] == false {
        return journal_phase(&journal, "rolled_back");
    }
    let old = old.context("Missing previous server")?;
    let build = binary_info(old)?["build"]
        .as_str()
        .context("Missing original build")?
        .to_owned();
    start_local(old, &build, socket, state)?;
    journal_phase(&journal, "rolled_back")
}
fn progress(id: &str, phase: &str) {
    if let Some(value) = OPERATIONS.lock().unwrap().get_mut(id) {
        value["phase"] = json!(phase);
    }
}
fn wait_for_shutdown(socket: &Path, pid: i32) -> Result<()> {
    let deadline = Instant::now() + Duration::from_secs(10);
    while let Ok(stream) = UnixStream::connect(socket) {
        anyhow::ensure!(
            crate::protocol::peer_identity(&stream)?.0 == pid,
            "Another server started during shutdown"
        );
        anyhow::ensure!(Instant::now() < deadline, "Server did not stop");
        std::thread::sleep(Duration::from_millis(25));
    }
    Ok(())
}

pub(super) fn replace_live(
    id: &str,
    daemon: &Path,
    socket: &Path,
    state: &Path,
    identity: &Value,
    admission: Option<Request>,
) -> Result<()> {
    uuid::Uuid::parse_str(id).context("Invalid server action token")?;
    let previous = PathBuf::from(
        identity["executable"]
            .as_str()
            .context("Missing previous executable")?,
    );
    let previous_build = identity["build"]
        .as_str()
        .context("Missing previous build")?;
    let resume_panes = match fs::read(state.join("layout.json")) {
        Ok(bytes) => serde_json::from_slice::<crate::State>(&bytes)?
            .panes
            .into_iter()
            .filter(|pane| !pane.exited)
            .map(|pane| pane.id)
            .collect::<Vec<_>>(),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        Err(error) => return Err(error.into()),
    };
    let directory = state.join("server-actions").join(id);
    server::private_dir(&directory)?;
    let journal = directory.join("transaction.json");
    write_journal(
        &journal,
        &json!({"phase":"stopping","previous":previous,"replacement":daemon,"socket":socket,"state":state}),
    )?;
    if let Some(admission) = admission {
        if let Err(error) = call_at(socket, admission) {
            journal_phase(&journal, "rolled_back")?;
            return Err(error);
        }
        call_at(
            socket,
            Request::StopUpgrade {
                token: id.to_owned(),
            },
        )?;
    } else {
        crate::protocol::stop_local_expected(
            socket,
            identity["pid"].as_i64().context("Missing server PID")? as i32,
            &previous,
            identity["start"]
                .as_str()
                .context("Missing process identity")?,
        )?;
    }
    wait_for_shutdown(
        socket,
        identity["pid"].as_i64().context("Missing server PID")? as i32,
    )?;
    if let Err(error) = crate::upgrade::checkpoint_at(&journal, state) {
        start_local(&previous, previous_build, socket, state)
            .context("Checkpoint failed and the previous server could not restart")?;
        return Err(error);
    }
    write_journal(
        &state.join(".upgrade-boot.json"),
        &json!({"token":id,"resume_panes":resume_panes}),
    )?;
    write_journal(
        &journal,
        &json!({"phase":"installing","previous":previous,"replacement":daemon,"socket":socket,"state":state}),
    )?;
    let expected = binary_info(daemon)?["build"]
        .as_str()
        .context("Missing replacement build")?
        .to_owned();
    if let Err(error) = start_local(daemon, &expected, socket, state) {
        progress(id, "restoring");
        anyhow::ensure!(
            UnixStream::connect(socket).is_err(),
            "Another server started during takeover. Saved state and checkpoint were left untouched"
        );
        crate::upgrade::restore_checkpoint_at(&journal, state)?;
        start_local(&previous, previous_build, socket, state).context(format!(
            "Replacement failed: {error:#}. Could not restore the previous server"
        ))?;
        journal_phase(&journal, "rolled_back")?;
        bail!("Replacement failed. The previous server and saved state were restored. {error:#}");
    }
    // Once commit can have resumed agents, never roll back uncertain delivery.
    write_journal(
        &journal,
        &json!({"phase":"health_verified","previous":previous,"replacement":daemon,"socket":socket,"state":state,"token":id}),
    )?;
    super::activate_managed(daemon, state)?;
    call_at(socket, Request::CommitUpgrade { token: id.into() })?;
    journal_phase(&journal, "committed")?;
    Ok(())
}
fn run(id: &str, request: &Value, approval: Approval, socket: &Path, state: &Path) -> Result<()> {
    let daemon = Path::new(
        request["daemon"]
            .as_str()
            .context("Missing server executable")?,
    );
    let artifacts = Path::new(request["artifacts"].as_str().unwrap_or(""));
    let current = inspect(&approval.endpoint, daemon, artifacts, socket, state)?;
    anyhow::ensure!(
        current["can_takeover"] == true && current["identity"] == approval.identity,
        "The server changed. Inspect it again before taking over"
    );
    anyhow::ensure!(
        now() <= approval.expires,
        "Confirmation expired. Inspect the server again"
    );
    if approval.identity.get("recovery").is_some() {
        return recover(id, &approval.identity, socket, state);
    }
    progress(id, "installing");
    if approval.endpoint.is_empty() {
        #[cfg(target_os = "macos")]
        if super::preferred_daemon(daemon) != daemon {
            let host = super::mac_host::inspect()?;
            anyhow::ensure!(
                host["identity"]["pid"] == approval.identity["pid"]
                    && host["identity"]["executable"] == approval.identity["executable"],
                "Server changed since confirmation"
            );
            return super::mac_host::apply_local(
                artifacts,
                &host,
                "takeover",
                json!({"takeover":host["identity"]}),
            );
        }
        let _lock = super::action_lock(state)?;
        let check = inspect("", daemon, artifacts, socket, state)?;
        anyhow::ensure!(
            check["identity"] == approval.identity && check["can_takeover"] == true,
            "The server changed before shutdown"
        );
        replace_live(id, daemon, socket, state, &approval.identity, None)?;
    } else {
        let arch = remote::server_arch(&approval.endpoint)?;
        let (archive, _) = artifact(artifacts, &arch)?;
        remote::take_over(&approval.endpoint, &archive, &approval.identity)?;
    }
    progress(id, "connecting");
    let path = if approval.endpoint.is_empty() {
        socket.to_path_buf()
    } else {
        remote::disconnect(&approval.endpoint);
        remote::connect(&approval.endpoint)?
    };
    anyhow::ensure!(
        matches!(call_at(&path, Request::HostInfo)?, Message::HostInfo { .. }),
        "Server did not confirm its connection"
    );
    Ok(())
}
pub(super) fn manage(request: &Value, socket: &Path, state: &Path) -> Result<Value> {
    let endpoint = request["endpoint"].as_str().unwrap_or("");
    let profile = format!("{}|{}|{}", endpoint, socket.display(), state.display());
    match request["action"].as_str().unwrap_or("status") {
        "status" => match inspect(
            endpoint,
            Path::new(request["daemon"].as_str().unwrap_or("")),
            Path::new(request["artifacts"].as_str().unwrap_or("")),
            socket,
            state,
        ) {
            Ok(value) => Ok(value),
            Err(error) => {
                let running = endpoint.is_empty() && UnixStream::connect(socket).is_ok();
                Ok(
                    json!({"running":running,"compatible":false,"update_available":running,
                    "state":"inspection_failed", "management_available":false,
                    "failure":failure(&error,"inspection"),"error":format!("{error:#}")}),
                )
            }
        },
        "prepare_takeover" => {
            let value = inspect(
                endpoint,
                Path::new(request["daemon"].as_str().unwrap_or("")),
                Path::new(request["artifacts"].as_str().unwrap_or("")),
                socket,
                state,
            )?;
            anyhow::ensure!(
                value["can_takeover"] == true,
                "This server cannot be taken over"
            );
            let token = crate::id();
            APPROVALS
                .lock()
                .unwrap()
                .retain(|_, value| value.expires >= now());
            APPROVALS.lock().unwrap().insert(
                token.clone(),
                Approval {
                    endpoint: endpoint.into(),
                    profile: profile.clone(),
                    identity: value["identity"].clone(),
                    expires: now() + 300,
                },
            );
            Ok(json!({"token":token,"status":value}))
        }
        "operation" => OPERATIONS
            .lock()
            .unwrap()
            .get(request["id"].as_str().unwrap_or(""))
            .cloned()
            .context("Unknown server operation"),
        "takeover" | "begin_operation" => {
            let approval = if request["action"] == "begin_operation" {
                anyhow::ensure!(
                    matches!(request["kind"].as_str(), Some("update" | "restart")),
                    "Unknown server action"
                );
                Approval {
                    endpoint: endpoint.into(),
                    profile: profile.clone(),
                    identity: Value::Null,
                    expires: now() + 300,
                }
            } else {
                let token = request["token"].as_str().context("Missing confirmation")?;
                let approval = APPROVALS
                    .lock()
                    .unwrap()
                    .remove(token)
                    .context("Confirmation expired or already used")?;
                anyhow::ensure!(
                    approval.endpoint == endpoint && approval.profile == profile,
                    "Confirmation belongs to another machine"
                );
                approval
            };
            let id = crate::id();
            let mut active = ACTIVE.lock().unwrap();
            anyhow::ensure!(
                !active.contains_key(&profile),
                "Another server action is running"
            );
            active.insert(profile.clone(), id.clone());
            drop(active);
            OPERATIONS.lock().unwrap().insert(
                id.clone(),
                json!({"id":id,"phase":"preparing","done":false}),
            );
            let (request, socket, state, operation) = (
                request.clone(),
                socket.to_path_buf(),
                state.to_path_buf(),
                id.clone(),
            );
            std::thread::spawn(move || {
                let askpass = request["askpass"].as_str().map(str::to_owned);
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    remote::interactive(askpass, || {
                        if request["action"] == "begin_operation" {
                            let mut action = request.clone();
                            action["action"] = request["kind"].clone();
                            progress(&operation, "installing");
                            super::manage_at(&action, &socket, &state)
                        } else {
                            run(&operation, &request, approval.clone(), &socket, &state)
                                .map(|_| json!({"ok":true}))
                        }
                    })
                }))
                .unwrap_or_else(|_| Err(anyhow::anyhow!("Server action stopped unexpectedly")));
                let mut operations = OPERATIONS.lock().unwrap();
                let value = operations.get_mut(&operation).unwrap();
                value["done"] = json!(true);
                if let Err(error) = result {
                    value["failure"] =
                        failure(&error, value["phase"].as_str().unwrap_or("unknown"));
                } else if let Ok(reply) = result {
                    value["deferred"] = reply["deferred"].clone();
                    value["phase"] = json!("complete");
                }
                ACTIVE.lock().unwrap().remove(&approval.profile);
            });
            Ok(json!({"id":id}))
        }
        _ => bail!("Unknown server action"),
    }
}

#[cfg(test)]
mod status_tests {
    use super::*;

    #[test]
    fn timeout_from_a_known_compatible_server_never_offers_takeover() {
        let mut info = json!({"protocol":crate::VERSION, "release_version":"0.0.6"});
        let mut status = json!({"running":true,"compatible":false,"update_available":true,
            "error":"HostInfo reply timed out"});
        assert_eq!(
            running_server_state(&info, &status, false),
            "inspection_failed"
        );
        assert_eq!(
            running_server_state(&info, &status, true),
            "takeover_required"
        );
        status["compatible"] = json!(true);
        status["update_available"] = json!(false);
        assert_eq!(running_server_state(&info, &status, false), "connected");
        info["protocol"] = json!("unsupported protocol");
        assert_eq!(running_server_state(&info, &status, false), "unsupported");
    }
}
