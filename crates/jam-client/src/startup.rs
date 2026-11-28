use jam_core::{connect, server_control, socket, state_dir};
use jam_render::Renderer;
use std::{os::unix::process::CommandExt, path::Path, thread};

/// Attach to the existing local server or start a detached daemon owned by the user.
pub fn start(path: &Path) -> anyhow::Result<()> {
    if std::os::unix::net::UnixStream::connect(socket()).is_ok() {
        let status =
            server_control::manage(&serde_json::json!({"action":"status", "daemon":path}))?;
        anyhow::ensure!(
            status["state"] != "client_update_required",
            "Update Jam before connecting to this newer server"
        );
    }
    if let Err(e) = connect() {
        if std::os::unix::net::UnixStream::connect(socket()).is_ok() {
            return Err(e);
        }
        let dir = state_dir();
        jam_core::server::private_dir(&dir)?;
        let log = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(dir.join("jamd.log"))?;
        let mut cmd = std::process::Command::new(path);
        cmd.stdin(std::process::Stdio::null())
            .stdout(log.try_clone()?)
            .stderr(log);
        unsafe {
            cmd.pre_exec(|| {
                if libc::setsid() < 0 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
        let mut child = cmd.spawn()?;
        thread::spawn(move || {
            let _ = child.wait();
        });
        for _ in 0..100 {
            if connect().is_ok() {
                Renderer::prepare()?;
                return Ok(());
            }
            thread::sleep(std::time::Duration::from_millis(50));
        }
        anyhow::bail!("daemon did not start. Inspect jamd.log")
    };
    Renderer::prepare()?;
    Ok(())
}
