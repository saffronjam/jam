//! Host side of an explicit SSH server operation. The desktop and SSH use
//! the same socket, state, process lock and recovery journal.
use super::*;
use anyhow::ensure;
use base64::Engine;
use fs2::FileExt;
use sha2::{Digest, Sha256};
use std::os::unix::fs::symlink;

fn payload_digest(path: &Path) -> Result<String> {
    let mut hasher = Sha256::new();
    io::copy(&mut fs::File::open(path)?, &mut hasher)?;
    Ok(format!("{:x}", hasher.finalize()))
}

fn stage(source: &Path, base: &Path) -> Result<PathBuf> {
    let manifest: Value = serde_json::from_slice(&fs::read(source.join("manifest.json"))?)?;
    ensure!(
        manifest["platform"] == "macos"
            && manifest["arch"] == "aarch64"
            && manifest["release_version"] == crate::RELEASE_VERSION
            && manifest["server_build"] == crate::SERVER_BUILD,
        "Incorrect Mac server payload"
    );
    let id = manifest["build"]
        .as_str()
        .context("Missing payload identifier")?;
    ensure!(
        id.len() == 24 && id.bytes().all(|b| b.is_ascii_hexdigit()),
        "Invalid payload identifier"
    );
    let target = base.join(id);
    let files = ["jam", "jamd", "SKILL.md"];
    if !target.exists() {
        let temp = base.join(format!("stage-{}", crate::id()));
        server::private_dir(&temp)?;
        let result = (|| -> Result<()> {
            for file in files {
                fs::copy(source.join(file), temp.join(file))?;
                ensure!(
                    manifest["files"][file] == payload_digest(&temp.join(file))?,
                    "Payload checksum mismatch"
                );
                fs::File::open(temp.join(file))?.sync_all()?;
            }
            fs::copy(source.join("manifest.json"), temp.join("manifest.json"))?;
            fs::rename(&temp, &target)?;
            Ok(())
        })();
        if result.is_err() {
            let _ = fs::remove_dir_all(&temp);
        }
        result?;
    }
    for file in files {
        ensure!(
            manifest["files"][file] == payload_digest(&target.join(file))?,
            "Cached payload checksum mismatch"
        );
    }
    Ok(target.join("jamd"))
}
pub(super) fn activate(daemon: &Path, state: &Path) -> Result<()> {
    let root = state.join("servers");
    let Some(build) = daemon.parent() else {
        return Ok(());
    };
    if build.parent() != Some(root.as_path()) {
        return Ok(());
    }
    let link = root.join(format!("current-{}", crate::id()));
    symlink(
        build.file_name().context("Missing server directory")?,
        &link,
    )?;
    fs::rename(link, root.join("current"))?;
    fs::File::open(&root)?.sync_all()?;
    Ok(())
}

pub(super) fn inspect() -> Result<Value> {
    let inspection = Command::new("/usr/bin/perl")
        .arg("-e")
        .arg(include_str!("../../../../scripts/server-inspect-mac.pl"))
        .output()?;
    ensure!(
        inspection.status.success(),
        "Could not inspect Mac: {}",
        String::from_utf8_lossy(&inspection.stderr)
    );
    Ok(serde_json::from_slice(&inspection.stdout)?)
}

pub(super) fn apply_local(
    artifacts: &Path,
    host: &Value,
    kind: &str,
    approval: Value,
) -> Result<()> {
    let (archive, _) = super::artifact(artifacts, "macos-aarch64")?;
    let encoded = base64::engine::general_purpose::STANDARD.encode(serde_json::to_vec(
        &json!({"host":host,"kind":kind,"approval":approval}),
    )?);
    let command = r#"set -eu; umask 077; d=$(mktemp -d); trap 'rm -rf "$d"' EXIT; tar -xzf "$1" -C "$d"; "$d/jam" __machine-apply "$2""#;
    let out = Command::new("/bin/sh")
        .args(["-c", command, "jam"])
        .arg(archive)
        .arg(encoded)
        .output()?;
    ensure!(
        out.status.success(),
        "Mac server action failed: {}",
        String::from_utf8_lossy(&out.stderr).trim()
    );
    Ok(())
}
fn socket_identity(socket: &Path, live: &Value) -> Result<Value> {
    let peer = UnixStream::connect(socket)?;
    let (pid, uid) = crate::protocol::peer_identity(&peer)?;
    let executable = crate::protocol::local_daemon_executable_on(&peer)?;
    ensure!(
        uid == unsafe { libc::geteuid() }
            && live["identity"]["pid"] == pid
            && live["identity"]["executable"] == json!(executable),
        "Daemon ownership changed"
    );
    Ok(
        json!({"pid":pid,"start":crate::protocol::process_start(pid)?,"executable":executable,"build":live["info"]["build"]}),
    )
}

pub fn apply_payload(encoded: &str) -> Result<()> {
    let request: Value =
        serde_json::from_slice(&base64::engine::general_purpose::STANDARD.decode(encoded)?)?;
    let old = &request["host"];
    let socket = Path::new(old["socket"].as_str().context("Missing daemon socket")?);
    ensure!(
        socket == crate::socket(),
        "SSH and local daemon socket differ"
    );
    let state = state_dir();
    server::private_dir(&state)?;
    let base = state.join("servers");
    server::private_dir(&base)?;
    let lock = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(base.join(".install.lock"))?;
    lock.lock_exclusive()?;
    let _local_lock = super::action_lock(&state)?;
    let live = inspect()?;
    for key in [
        "identity",
        "socket",
        "running",
        "info",
        "installed",
        "installed_info",
        "installed_executable",
        "recovery",
    ] {
        ensure!(
            live[key] == old[key],
            "Server changed after inspection ({key}). Inspect again"
        );
    }
    ensure!(live["problem"].is_null(), "Unsupported Mac");
    for version in [
        live["installed_version"].as_str(),
        live["runtime_version"].as_str(),
    ]
    .into_iter()
    .flatten()
    {
        crate::release_version::require_client_at_least(Some(version), crate::RELEASE_VERSION)?;
    }
    let action = request["kind"].as_str().context("Missing server action")?;
    if action == "recover" {
        let recovery = &request["approval"]["takeover"];
        ensure!(
            live["recovery"]["id"].is_string()
                && live["recovery"]["id"] == recovery["recovery_remote"]
                && live["recovery"]["phase"] == recovery["phase"]
                && live["identity"] == recovery["live"],
            "Recovery changed"
        );
        let identity = if live["running"] == true {
            socket_identity(socket, &live)?
        } else {
            Value::Null
        };
        return takeover::recover_locked(
            &crate::id(),
            &json!({"recovery":recovery["recovery_remote"],"live":identity}),
            socket,
            &state,
        );
    }
    ensure!(
        live["recovery"].is_null(),
        "Recover the previous operation first"
    );
    let source = std::env::current_exe()?;
    let daemon = stage(source.parent().context("Missing payload directory")?, &base)?;
    if live["running"] != true {
        ensure!(
            (action == "install" && live["installed"] == false)
                || (action == "upgrade_stopped" && live["installed"] == true),
            "Installation changed"
        );
        ensure!(
            UnixStream::connect(socket).is_err(),
            "Another server started"
        );
        let id = crate::id();
        let directory = state.join("server-actions").join(&id);
        server::private_dir(&directory)?;
        let journal = directory.join("transaction.json");
        // Preserve saved workspaces even when there was no running process.
        crate::upgrade::checkpoint_at(&journal, &state)?;
        takeover::write_journal(
            &journal,
            &json!({"phase":"installing","was_running":false,"previous":live["installed_executable"],"replacement":daemon,"state":state,"socket":socket}),
        )?;
        takeover::write_journal(&state.join(".upgrade-boot.json"), &json!({"token":id}))?;
        if let Err(error) = start_local(&daemon, crate::SERVER_BUILD, socket, &state) {
            ensure!(
                UnixStream::connect(socket).is_err(),
                "Another server started during installation"
            );
            crate::upgrade::restore_checkpoint_at(&journal, &state)?;
            takeover::journal_phase(&journal, "rolled_back")?;
            return Err(error);
        }
        takeover::journal_phase(&journal, "health_verified")?;
        activate(&daemon, &state)?;
        call_at(socket, Request::CommitUpgrade { token: id })?;
        return takeover::journal_phase(&journal, "committed");
    }
    let identity = socket_identity(socket, &live)?;
    let executable = PathBuf::from(
        identity["executable"]
            .as_str()
            .context("Missing server executable")?,
    );
    let running_info = binary_info(&executable)?;
    if let Some(version) = running_info["release_version"].as_str() {
        crate::release_version::require_client_at_least(Some(version), crate::RELEASE_VERSION)?;
    }
    let approval = &request["approval"];
    let (id, admission) = match action {
        "takeover" => {
            ensure!(
                approval["takeover"] == live["identity"],
                "Takeover identity changed"
            );
            (crate::id(), None)
        }
        "upgrade" | "restart" => {
            let req: Request = serde_json::from_value(approval.clone())?;
            let Request::PrepareUpgradeApproved { ref token, .. } = req else {
                bail!("Missing session approval")
            };
            (token.clone(), Some(req))
        }
        _ => bail!("A running server requires explicit replacement"),
    };
    let replacement = if action == "restart" {
        &executable
    } else {
        &daemon
    };
    takeover::replace_live(&id, replacement, socket, &state, &identity, admission)
}
