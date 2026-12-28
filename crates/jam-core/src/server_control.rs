#[derive(Debug)]
pub struct OwnershipConflict;
impl std::fmt::Display for OwnershipConflict {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Take over the local server before upgrading Jam")
    }
}
impl std::error::Error for OwnershipConflict {}

// Explicit server lifecycle actions. Status probes never install or stop a server.
#[cfg(target_os = "macos")]
mod mac_host;
mod takeover;
#[cfg(target_os = "macos")]
pub use mac_host::apply_payload;
fn activate_managed(daemon: &Path, state: &Path) -> Result<()> {
    #[cfg(target_os = "macos")]
    mac_host::activate(daemon, state)?;
    #[cfg(not(target_os = "macos"))]
    let _ = (daemon, state);
    Ok(())
}
pub fn preferred_daemon(bundled: &Path) -> PathBuf {
    #[cfg(target_os = "macos")]
    {
        let managed = state_dir().join("servers/current/jamd");
        if managed.is_file() {
            return managed;
        }
    }
    bundled.to_owned()
}
use crate::{Message, Request, call_at, remote, server, socket, state_dir};
use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use std::{
    fs, io,
    os::unix::{fs::OpenOptionsExt, net::UnixStream, process::CommandExt},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

pub(super) fn binary_info(daemon: &Path) -> Result<Value> {
    let output = Command::new(daemon)
        .arg("--build-info")
        .output()
        .context("Read bundled server version")?;
    if !output.status.success() {
        bail!("Bundled server version check failed");
    }
    let info: Value = serde_json::from_slice(&output.stdout)?;
    if info["build"].as_str().is_none() {
        bail!("Bundled server has no build identifier");
    }
    Ok(info)
}
pub(crate) fn artifact(artifacts: &Path, arch: &str) -> Result<(PathBuf, String)> {
    let archive = artifacts.join(format!("{arch}.tar.gz"));
    let manifest: Value =
        serde_json::from_slice(&fs::read(artifacts.join(format!("{arch}.json")))?)?;
    let (platform, cpu) = match arch {
        "macos-aarch64" => ("macos", "aarch64"),
        "x86_64" | "aarch64" => ("linux", arch),
        _ => bail!("Unsupported server payload"),
    };
    anyhow::ensure!(
        manifest["platform"].as_str().unwrap_or("linux") == platform && manifest["arch"] == cpu,
        "Server payload does not match the detected platform"
    );
    let build = manifest["server_build"]
        .as_str()
        .context("Bundled server metadata is missing. Rebuild the server bundle")?
        .to_owned();
    if build != crate::SERVER_BUILD || manifest["protocol"].as_str() != Some(crate::VERSION) {
        bail!("Bundled remote server is outdated. Rebuild the server bundle");
    }
    if !archive.is_file() {
        bail!("Bundled server archive is missing");
    }
    Ok((archive, build))
}
fn local_status(daemon: &Path, path: &Path) -> Result<Value> {
    let available = binary_info(daemon)
        .ok()
        .and_then(|v| v["build"].as_str().map(str::to_owned));
    let running = UnixStream::connect(path).is_ok();
    let mut result = json!({"running":running,"compatible":false,"build":null,"available_build":available,"update_available":false,"terminals":null,"error":null});
    match call_at(path, Request::HostInfo) {
        Ok(Message::HostInfo {
            build,
            release_version,
            protocol,
            ..
        }) => {
            result["compatible"] = true.into();
            result["release_version"] = json!(release_version);
            result["protocol"] = json!(protocol);
            result["update_available"] = available
                .as_ref()
                .is_some_and(|expected| expected != &build)
                .into();
            result["build"] = build.into();
            if let Message::State(state) = call_at(path, Request::State)? {
                result["terminals"] = state.panes.iter().filter(|p| !p.exited).count().into();
            }
        }
        Ok(_) => result["error"] = "Unexpected server response".into(),
        Err(error) if error.downcast_ref::<crate::RequestTimeout>().is_some() => {
            return Err(error);
        }
        Err(error) => {
            result["error"] = error.to_string().into();
            result["update_available"] = (running && available.is_some()).into();
        }
    }
    Ok(result)
}

pub(super) fn start_local(
    daemon: &Path,
    expected: &str,
    local_socket: &Path,
    local_state: &Path,
) -> Result<()> {
    server::private_dir(local_state)?;
    let log = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(local_state.join("jamd.log"))?;
    let mut command = Command::new(daemon);
    #[cfg(target_os = "linux")]
    crate::upgrade::appimage::clean_environment(&mut command);
    command
        .env("JAM_SOCKET", local_socket)
        .env("JAM_STATE_DIR", local_state)
        .stdin(Stdio::null())
        .stdout(log.try_clone()?)
        .stderr(log);
    unsafe {
        command.pre_exec(|| {
            if libc::setsid() < 0 {
                Err(io::Error::last_os_error())
            } else {
                Ok(())
            }
        });
    }
    let mut child = command.spawn()?;
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        if let Some(code) = child.try_wait()? {
            bail!("Server exited ({code}). Inspect jamd.log");
        }
        let ready = if binary_info(daemon)?["protocol"] == crate::VERSION {
            matches!(call_at(local_socket, Request::HostInfo), Ok(Message::HostInfo { build, .. }) if build == expected)
        } else {
            crate::protocol::local_daemon_executable(local_socket)
                .ok()
                .as_ref()
                == fs::canonicalize(daemon).ok().as_ref()
        };
        let ours = UnixStream::connect(local_socket)
            .ok()
            .and_then(|stream| crate::protocol::peer_identity(&stream).ok())
            .is_some_and(|(pid, _)| pid as u32 == child.id());
        if ready && ours {
            std::thread::spawn(move || {
                let _ = child.wait();
            });
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let _ = child.kill();
    let _ = child.wait();
    bail!("Server did not become ready. Inspect jamd.log")
}

fn action_lock(state: &Path) -> Result<fs::File> {
    use fs2::FileExt;
    server::private_dir(state)?;
    let file = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(state.join("server-action.lock"))?;
    file.try_lock_exclusive()
        .context("Another server action is running")?;
    Ok(file)
}

pub fn start_desktop(bundled: &Path) -> Result<()> {
    let path = socket();
    let state = state_dir();
    let _lock = action_lock(&state)?;
    let status = takeover::manage(&json!({"action":"status","daemon":bundled}), &path, &state)?;
    if status["state"] == "client_update_required" {
        crate::release_version::require_client_at_least(
            status["minimum_version"].as_str(),
            crate::RELEASE_VERSION,
        )?;
    }
    anyhow::ensure!(
        status["state"] != "recovery_required",
        "Recover the interrupted server operation before connecting"
    );
    if status["running"] == true {
        crate::connect_to(&path)?;
        return Ok(());
    }
    let daemon = preferred_daemon(bundled);
    let info = binary_info(&daemon)?;
    crate::release_version::require_client_at_least(
        info["release_version"].as_str(),
        crate::RELEASE_VERSION,
    )?;
    start_local(
        &daemon,
        info["build"].as_str().context("Missing server build")?,
        &path,
        &state,
    )
}

pub fn manage(request: &Value) -> Result<Value> {
    manage_at(request, &socket(), &state_dir())
}

pub fn manage_at(request: &Value, local_socket: &Path, local_state: &Path) -> Result<Value> {
    let endpoint = request["endpoint"].as_str().unwrap_or("");
    let daemon = Path::new(request["daemon"].as_str().unwrap_or(""));
    let artifacts = Path::new(request["artifacts"].as_str().unwrap_or(""));
    let action = request["action"].as_str().unwrap_or("status");
    if [
        "status",
        "prepare_takeover",
        "takeover",
        "operation",
        "begin_operation",
    ]
    .contains(&action)
    {
        return takeover::manage(request, local_socket, local_state);
    }
    if !["update", "restart"].contains(&action) {
        bail!("Unknown server action");
    }
    let inspected = takeover::manage(
        &json!({"action":"status","endpoint":endpoint,"daemon":daemon,"artifacts":artifacts}),
        local_socket,
        local_state,
    )?;
    anyhow::ensure!(
        inspected["management_available"] != false && inspected["state"] != "inspection_failed",
        "Could not verify the running server for this action. Retry the server check"
    );
    anyhow::ensure!(
        inspected["state"] != "client_update_required",
        "Update Jam before managing this newer server"
    );
    anyhow::ensure!(
        !matches!(
            inspected["state"].as_str(),
            Some("unsupported" | "takeover_required")
        ),
        "Use Take Over Server for this server"
    );
    let force = request["force"].as_bool().unwrap_or(false);
    if endpoint.is_empty() {
        #[cfg(target_os = "macos")]
        if local_state == state_dir() && preferred_daemon(daemon) != daemon {
            let host = mac_host::inspect()?;
            let admission = crate::upgrade::session_approval(local_socket)?;
            if !force
                && admission["PrepareUpgradeApproved"]["panes"]
                    .as_array()
                    .is_some_and(|p| !p.is_empty())
            {
                return Ok(json!({"deferred":true}));
            }
            mac_host::apply_local(
                artifacts,
                &host,
                if action == "update" {
                    "upgrade"
                } else {
                    "restart"
                },
                admission,
            )?;
            return Ok(json!({"ok":true,"deferred":false}));
        }
        let _lock = action_lock(local_state)?;
        let expected = binary_info(daemon)?["build"].as_str().unwrap().to_owned();
        if UnixStream::connect(local_socket).is_ok() {
            if !force {
                match call_at(local_socket, Request::PrepareUpgrade) {
                    Ok(Message::Ok) => (),
                    Err(error) if error.to_string().contains("prevent upgrade") => {
                        return Ok(json!({"deferred":true}));
                    }
                    _ => bail!(
                        "Cannot safely update this server automatically. Use Update and Restart"
                    ),
                }
            }
            let identity = &inspected["identity"];
            crate::protocol::stop_local_expected(
                local_socket,
                identity["pid"].as_i64().context("Missing server PID")? as i32,
                Path::new(
                    identity["executable"]
                        .as_str()
                        .context("Missing server executable")?,
                ),
                identity["start"]
                    .as_str()
                    .context("Missing server start time")?,
            )?;
            let deadline = Instant::now() + Duration::from_secs(10);
            while UnixStream::connect(local_socket).is_ok() {
                if Instant::now() >= deadline {
                    bail!("Server did not stop");
                }
                std::thread::sleep(Duration::from_millis(50));
            }
        }
        start_local(daemon, &expected, local_socket, local_state)?;
    } else {
        let expected = if action == "update" {
            let arch = remote::server_arch(endpoint)?;
            let (archive, build) = artifact(artifacts, &arch)?;
            if !remote::install_mode(endpoint, &archive, force)? {
                return Ok(json!({"deferred":true}));
            }
            Some(build)
        } else {
            if !force {
                bail!("A remote restart requires explicit confirmation");
            }
            if remote::server_arch(endpoint)? == "macos-aarch64" {
                let (archive, _) = artifact(artifacts, "macos-aarch64")?;
                remote::restart_mac(endpoint, &archive)?;
            } else {
                remote::restart_server(endpoint)?;
            }
            None
        };
        remote::disconnect(endpoint);
        let path = remote::connect(endpoint)?;
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            if let Ok(Message::HostInfo { build, .. }) = call_at(&path, Request::HostInfo)
                && expected.as_ref().is_none_or(|expected| expected == &build)
            {
                break;
            }
            if Instant::now() >= deadline {
                bail!("Server changed but reconnect verification failed. Reconnect to inspect it");
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
    Ok(json!({"ok":true,"deferred":false}))
}
