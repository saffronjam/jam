//! Inspect an SSH destination before it enters the registry. A snapshot belongs
//! to one destination; execution obtains fresh facts and host-side admission.
use super::*;
use anyhow::ensure;
use base64::Engine;
use serde_json::{Value, json};
use std::io::Write;
use std::path::Path;
use std::sync::Arc;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct MachineOS {
    pub platform: String,
    pub distro: String,
    pub system: String,
    pub arch: String,
}

pub(crate) fn host_command(
    destination: &str,
    command: &str,
    input: Option<&[u8]>,
) -> Result<String> {
    let mut child = ssh(destination)?
        .arg(destination)
        .arg(command)
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let written = if let Some(input) = input {
        child
            .stdin
            .take()
            .context("Missing SSH input")?
            .write_all(input)
    } else {
        Ok(())
    };
    let output = child.wait_with_output()?;
    ensure!(
        output.status.success(),
        "SSH inspection or server action failed: {}",
        String::from_utf8_lossy(&output.stderr).trim()
    );
    written?;
    Ok(String::from_utf8(output.stdout)?.trim().to_owned())
}

pub(super) fn inspect_host(destination: &str) -> Result<Value> {
    // Keep platform information when inspection fails (for example, Python is
    // missing or a stale installation cannot be verified).
    let script = concat!(
        "set -eu\nos=$(uname -s); printf '%s\\n' \"$os\"; uname -m\ncase $os in\nLinux)\npython3 - 2>&1 <<'JAM_PYTHON' || :\n",
        include_str!("../../../../scripts/server-inspect.py"),
        "\nJAM_PYTHON\n;;\nDarwin)\n/usr/bin/perl 2>&1 <<'JAM_PERL' || :\n",
        include_str!("../../../../scripts/server-inspect-mac.pl"),
        "\nJAM_PERL\n;;\n*) echo 'This operating system is unsupported.';;\nesac"
    );
    let output = host_command(destination, "sh -s", Some(script.as_bytes()))?;
    let mut fields = output.splitn(3, '\n');
    let system = fields.next().context("Missing operating system")?;
    let arch = fields.next().context("Missing CPU architecture")?;
    let body = fields.next().context("Missing remote inspection")?;
    if body.starts_with('{') {
        return serde_json::from_str(body).context("Invalid host inspection");
    }
    let (platform, distro) = match system {
        "Darwin" => ("macos", "apple"),
        "Linux" => ("linux", "linux"),
        _ => ("unknown", ""),
    };
    Ok(
        json!({"platform":platform,"distro":distro,"system":system,"arch":arch,"problem":body.lines().last().unwrap_or("Inspection failed")}),
    )
}

pub(super) fn platform_key(host: &Value) -> Result<String> {
    match (host["platform"].as_str(), host["arch"].as_str()) {
        (Some("linux"), Some(arch @ ("x86_64" | "aarch64"))) => Ok(arch.into()),
        (Some("macos"), Some("arm64")) => Ok("macos-aarch64".into()),
        _ => bail!("Unsupported server platform"),
    }
}

fn minimum_version(host: &Value) -> Result<Option<String>> {
    let current = semver::Version::parse(crate::RELEASE_VERSION)?;
    let versions = [
        &host["installed_version"],
        &host["runtime_version"],
        &host["info"]["release_version"],
    ]
    .into_iter()
    .filter_map(|v| v.as_str())
    .map(semver::Version::parse)
    .collect::<Result<Vec<_>, _>>()?;
    Ok(versions
        .into_iter()
        .max()
        .filter(|v| v > &current)
        .map(|v| v.to_string()))
}

fn actions(host: &Value, available: bool, build: &str) -> Result<Vec<&'static str>> {
    if host["problem"].is_string() || platform_key(host).is_err() {
        return Ok(vec![]);
    }
    if minimum_version(host)?.is_some() {
        return Ok(vec!["update_client"]);
    }
    if !host["recovery"].is_null() {
        return Ok(if available { vec!["recover"] } else { vec![] });
    }
    if host["running"] == true {
        if host["info"]["protocol"] != VERSION || !host["info"]["release_version"].is_string() {
            return Ok(if available && host["identity"].is_object() {
                vec!["takeover"]
            } else {
                vec![]
            });
        }
        let mut actions = vec!["connect"];
        if available && host["info"]["build"] != build {
            actions.push("upgrade");
        }
        return Ok(actions);
    }
    if host["installed"] == true {
        let installed = &host["installed_info"];
        if installed["protocol"] == VERSION && host["installed_version"].is_string() {
            let installed_build = installed["server_build"]
                .as_str()
                .or(installed["build"].as_str());
            return Ok(
                if available && installed_build.is_some_and(|id| id != build) {
                    vec!["start", "upgrade_stopped"]
                } else {
                    vec!["start"]
                },
            );
        }
        return Ok(if available && host["installed_version"].is_string() {
            vec!["upgrade_stopped"]
        } else {
            vec![]
        });
    }
    Ok(if available { vec!["install"] } else { vec![] })
}

fn inspect(remote: &Remote, artifacts: &Path) -> Result<Value> {
    let mut host = inspect_host(&remote.destination)?;
    let available = platform_key(&host)
        .ok()
        .and_then(|key| crate::server_control::artifact(artifacts, &key).ok());
    let mut choices = actions(&host, available.is_some(), crate::SERVER_BUILD)?;
    if choices.contains(&"connect") {
        let path = connect_machine(remote, host["socket"].as_str())?;
        let Message::HostInfo {
            incarnation,
            build,
            release_version,
            ..
        } = call_at(&path, Request::HostInfo)?
        else {
            bail!("Missing host information");
        };
        ensure!(
            host["info"]["build"] == build
                && host["info"]["release_version"].as_str() == release_version.as_deref(),
            "Server changed during inspection. Retry"
        );
        let Message::State(state) = call_at(&path, Request::State)? else {
            bail!("Could not inspect running sessions");
        };
        let live: Vec<_> = state.panes.iter().filter(|p| !p.exited).collect();
        host["terminals"] = json!(live.len());
        host["workspaces"] = json!(state.workspaces.len());
        if live.iter().all(|p| p.session_generation.is_some()) {
            let sessions: std::collections::BTreeMap<_, _> = live
                .iter()
                .map(|p| (&p.id, &p.session_generation))
                .collect();
            host["sessions"] = json!({"incarnation":incarnation,"build":build,"sessions":sessions,"panes":sessions.keys().collect::<Vec<_>>()});
        } else {
            choices.retain(|a| *a != "upgrade");
        }
    }
    host["destination"] = json!(remote.destination);
    host["minimum_version"] = json!(minimum_version(&host)?);
    host["actions"] = json!(choices);
    if choices.is_empty() && host["problem"].is_null() {
        host["problem"] = json!(if platform_key(&host).is_err() {
            "This CPU architecture is unsupported."
        } else if available.is_none() {
            "This app has no matching server payload."
        } else {
            "Could not verify this installation for management."
        });
    }
    host["available_build"] = json!(available.as_ref().map(|(_, build)| build));
    host["client_version"] = json!(crate::RELEASE_VERSION);
    host["available_version"] = if available.is_some() {
        json!(crate::RELEASE_VERSION)
    } else {
        Value::Null
    };
    Ok(host)
}

fn approved_sessions(snapshot: &Value) -> Result<Value> {
    let mut admission = snapshot["sessions"]
        .as_object()
        .context("Cannot identify the running sessions")?
        .clone();
    admission.insert("token".into(), json!(crate::id()));
    Ok(json!({"PrepareUpgradeApproved":admission}))
}

fn start(remote: &Remote, snapshot: &Value) -> Result<()> {
    let encoded = base64::engine::general_purpose::STANDARD.encode(serde_json::to_vec(snapshot)?);
    let (interpreter, script) = if snapshot["platform"] == "macos" {
        (
            "/usr/bin/perl",
            include_bytes!("../../../../scripts/server-inspect-mac.pl").as_slice(),
        )
    } else {
        (
            "python3",
            include_bytes!("../../../../scripts/server-inspect.py").as_slice(),
        )
    };
    host_command(
        &remote.destination,
        &format!("{interpreter} - {encoded}"),
        Some(script),
    )?;
    Ok(())
}

pub(super) fn wait_host(remote: &Remote, snapshot: &Value) -> Result<Message> {
    let path = connect_machine(remote, snapshot["socket"].as_str())?;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(12);
    loop {
        if let Ok(host @ Message::HostInfo { .. }) = call_at(&path, Request::HostInfo) {
            return Ok(host);
        }
        ensure!(
            std::time::Instant::now() < deadline,
            "Server did not confirm its connection"
        );
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
}

pub(super) fn mac_apply(destination: &str, archive: &Path, operation: &Value) -> Result<()> {
    let encoded = base64::engine::general_purpose::STANDARD.encode(serde_json::to_vec(operation)?);
    let command = format!(
        "set -eu; umask 077; d=$(mktemp -d); trap 'rm -rf \"$d\"' EXIT; tar -xz -C \"$d\"; \"$d/jam\" __machine-apply {encoded}"
    );
    let out = ssh(destination)?
        .arg(destination)
        .arg(command)
        .stdin(fs::File::open(archive)?)
        .output()?;
    ensure!(
        out.status.success(),
        "Mac server action failed: {}",
        String::from_utf8_lossy(&out.stderr).trim()
    );
    Ok(())
}

pub(super) fn mac_install(
    remote: &Remote,
    archive: &Path,
    force: bool,
    approval: Option<&Value>,
) -> Result<bool> {
    let host = inspect_host(&remote.destination)?;
    let action = if approval.is_some_and(|v| v["takeover"].is_object()) {
        if host["recovery"].is_object() {
            "recover"
        } else {
            "takeover"
        }
    } else if host["running"] == true || approval.is_some() {
        ensure!(
            host["running"] == true,
            "The approved server stopped. Inspect again"
        );
        "upgrade"
    } else if host["installed"] == true {
        "upgrade_stopped"
    } else {
        "install"
    };
    let mut request = json!({"kind":action,"host":host,"approval":approval});
    if action == "upgrade" && approval.is_none() {
        let path = connect_machine(remote, host["socket"].as_str())?;
        let target = crate::upgrade::session_approval(&path)?;
        if !force
            && target["PrepareUpgradeApproved"]["panes"]
                .as_array()
                .is_some_and(|p| !p.is_empty())
        {
            return Ok(false);
        }
        request["approval"] = target;
    }
    mac_apply(&remote.destination, archive, &request)?;
    Ok(true)
}

fn apply(remote: &Remote, host: &Value, action: &str, artifacts: &Path) -> Result<()> {
    if action == "connect" {
        return Ok(());
    }
    if action == "start" {
        return start(remote, host);
    }
    let (archive, _) = crate::server_control::artifact(artifacts, &platform_key(host)?)?;
    let approval = match action {
        "upgrade" => Some(approved_sessions(host)?),
        "takeover" => Some(json!({"takeover":host["identity"]})),
        "recover" => Some(
            json!({"takeover":{"recovery_remote":host["recovery"]["id"],"phase":host["recovery"]["phase"],"live":host["identity"]}}),
        ),
        _ => None,
    };
    if host["platform"] == "macos" {
        mac_apply(
            &remote.destination,
            &archive,
            &json!({"kind":action,"host":host,"approval":approval}),
        )?;
    } else {
        let finished = linux_install(
            &remote.destination,
            &archive,
            action != "install",
            Some(crate::SERVER_BUILD),
            approval.as_ref(),
            match action {
                "install" => LinuxGuard::Empty,
                "upgrade_stopped" => LinuxGuard::Stopped(&host["installed_info"]),
                _ => LinuxGuard::Existing,
            },
        )?;
        ensure!(finished, "Server is busy. Inspect again");
    }
    Ok(())
}

// Each forward owns a cache slot. Invalidation detaches pending SSH reads
// so a reply from before enable-linger or disconnect cannot refill the cache.
type RecentHosts = HashMap<String, Arc<Mutex<Option<Value>>>>;
static HOSTS: std::sync::LazyLock<Mutex<RecentHosts>> = std::sync::LazyLock::new(Default::default);
pub(super) fn forget_host(id: &str) {
    HOSTS.lock().unwrap().remove(id);
}
fn observe_host(id: &str, refresh: bool, inspect: impl FnOnce() -> Result<Value>) -> Result<Value> {
    let slot = HOSTS.lock().unwrap().entry(id.into()).or_default().clone();
    if !refresh && let Some(host) = slot.lock().unwrap().clone() {
        return Ok(host);
    }
    let host = inspect()?;
    *slot.lock().unwrap() = Some(host.clone());
    Ok(host)
}
pub(super) fn check_host_release(id: &str) -> Result<Option<bool>> {
    let host = observe_host(id, false, || inspect_server(id))?;
    ensure!(host["problem"].is_null(), "{}", host["problem"]);
    ensure!(
        host["recovery"].is_null(),
        "Server recovery requires confirmation"
    );
    if host["installed"] == true {
        crate::release_version::require_client_at_least(
            host["installed_version"].as_str(),
            crate::RELEASE_VERSION,
        )?;
    }
    Ok(host["persistent"].as_bool())
}
pub(crate) fn saved_status(id: &str, artifacts: &Path) -> Result<Value> {
    let remote = list()?
        .into_iter()
        .find(|r| r.id == id)
        .context("Unknown remote")?;
    let host = observe_host(id, true, || inspect(&remote, artifacts))?;
    let os = serde_json::from_value::<MachineOS>(host.clone())?;
    if remote.os.as_ref() != Some(&os) {
        let _lock = registry_lock()?;
        let mut entries = list()?;
        if let Some(entry) = entries.iter_mut().find(|r| r.id == id) {
            entry.os = Some(os.clone());
            save(&entries)?;
        }
    }
    let has = |action: &str| {
        host["actions"]
            .as_array()
            .is_some_and(|choices| choices.iter().any(|a| a == action))
    };
    let state = if has("update_client") {
        "client_update_required"
    } else if has("recover") {
        "recovery_required"
    } else if has("takeover") {
        "takeover_required"
    } else if has("upgrade") {
        "update_available"
    } else if has("connect") {
        "connected"
    } else if host["problem"].is_string() {
        "inspection_failed"
    } else {
        "offline"
    };
    let identity = if has("recover") {
        json!({"recovery_remote":host["recovery"]["id"],"phase":host["recovery"]["phase"],"live":host["identity"]})
    } else {
        host["identity"].clone()
    };
    Ok(
        json!({"state":state,"identity":identity,"running":host["running"]==true,"compatible":has("connect"),"can_takeover":has("takeover")||has("recover"),
        "management_available":host["problem"].is_null(),"available_build":host["available_version"].as_str().map(|_|crate::SERVER_BUILD),"build":host["info"]["build"],
        "update_available":has("upgrade"),"terminals":host["terminals"],"release_version":host["info"]["release_version"],
        "minimum_version":host["minimum_version"],"error":host["problem"],"os":os,"persistent":host["persistent"]}),
    )
}
fn remember(remote: &Remote, os: MachineOS) -> Result<Remote> {
    let _lock = registry_lock()?;
    let mut entries = list()?;
    if let Some(entry) = entries
        .iter_mut()
        .find(|r| r.destination == remote.destination)
    {
        ensure!(
            entry.name == remote.name || entry.id == remote.id,
            "Destination is already saved with a different name"
        );
        let changed = entry.os.as_ref() != Some(&os);
        entry.os = Some(os);
        let result = entry.clone();
        if changed {
            save(&entries)?;
        }
        return Ok(result);
    }
    ensure!(
        !entries
            .iter()
            .any(|r| r.name == remote.name || r.id == remote.id),
        "A machine with this name already exists"
    );
    let mut entry = remote.clone();
    entry.os = Some(os);
    entries.push(entry.clone());
    save(&entries)?;
    Ok(entry)
}

pub fn machine_command(request: &Value) -> Result<Value> {
    let remote: Remote = serde_json::from_value(request.clone())?;
    validate_destination(&remote.destination)?;
    ensure!(!remote.name.trim().is_empty(), "Enter a machine name");
    uuid::Uuid::parse_str(&remote.id)?;
    let saved = list()?;
    ensure!(
        !saved.iter().any(|r| (r.id == remote.id
            || r.name == remote.name
            || r.destination == remote.destination)
            && (r.id != remote.id || r.destination != remote.destination || r.name != remote.name)),
        "This machine is already saved, or its name is in use"
    );
    let artifacts = Path::new(request["artifacts"].as_str().unwrap_or(""));
    let _lock = lifecycle_lock(&remote.id);
    let _guard = _lock.lock().unwrap();
    // An unsaved preview never leaves an SSH tunnel behind.
    struct Draft<'a>(&'a str, bool);
    impl Drop for Draft<'_> {
        fn drop(&mut self) {
            if self.1 {
                disconnect(self.0);
            }
        }
    }
    let mut draft = Draft(&remote.id, !saved.iter().any(|r| r.id == remote.id));
    let host = inspect(&remote, artifacts)?;
    if request["action"] == "inspect_machine" {
        return Ok(host);
    }
    let approved: Value = serde_json::from_str(
        request["inspection"]
            .as_str()
            .context("Missing inspection")?,
    )?;
    if host != approved {
        return Ok(json!({"changed":host}));
    }
    let action = request["choice"]
        .as_str()
        .context("Missing machine action")?;
    ensure!(
        action != "update_client"
            && host["actions"]
                .as_array()
                .is_some_and(|a| a.iter().any(|v| v == action)),
        "This action is unavailable"
    );
    apply(&remote, &host, action, artifacts)?;
    forget_host(&remote.id);
    if action == "recover" {
        let repaired = inspect(&remote, artifacts)?;
        if !repaired["actions"]
            .as_array()
            .is_some_and(|choices| choices.iter().any(|a| a == "connect"))
        {
            return Ok(
                json!({"changed":repaired, "notice":"Recovery finished. Review the server before connecting."}),
            );
        }
    }
    let Message::HostInfo {
        release_version, ..
    } = wait_host(&remote, &host)?
    else {
        unreachable!()
    };
    crate::release_version::require_client_at_least(
        release_version.as_deref(),
        crate::RELEASE_VERSION,
    )?;
    // Capture the installed build while interactive credentials are available.
    // Later polling reuses this inspection for the lifetime of the verified forward.
    let verified = if action == "connect" {
        host
    } else {
        inspect_host(&remote.destination)?
    };
    let entry = remember(&remote, serde_json::from_value(verified.clone())?)?;
    let persistent = verified["persistent"].clone();
    HOSTS
        .lock()
        .unwrap()
        .insert(entry.id.clone(), Arc::new(Mutex::new(Some(verified))));
    draft.1 = entry.id != remote.id;
    Ok(json!({"id":entry.id,"persistent":persistent}))
}

#[cfg(test)]
mod tests;
