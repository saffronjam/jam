//! Native desktop installation layout and the platform operations used by the
//! shared app update transaction.
use super::*;

pub(super) const MARKER: &str = if cfg!(target_os = "macos") {
    "Contents/Resources/release.json"
} else {
    "share/jam/release.json"
};
pub(super) const APP: &str = if cfg!(target_os = "macos") {
    "Contents/MacOS/Jam"
} else {
    "bin/Jam"
};
pub(super) const DAEMON: &str = if cfg!(target_os = "macos") {
    "Contents/MacOS/jamd"
} else {
    "bin/jamd"
};
pub(super) const CLI: &str = if cfg!(target_os = "macos") {
    "Contents/Resources/bin/jam"
} else {
    "bin/jam"
};
pub(super) const BUNDLE: &str = if cfg!(target_os = "macos") {
    "Jam.app"
} else {
    "Jam"
};

pub(super) fn app_process() -> bool {
    if cfg!(target_os = "macos") {
        return true;
    }
    std::env::current_exe().ok().is_some_and(|p| {
        p.file_name().is_some_and(|name| name == "Jam")
            || p.parent()
                .is_some_and(|dir| dir.ends_with("bin") && dir.join("Jam").is_file())
    })
}

pub(super) fn desktop_release(release: &Release) -> bool {
    cfg!(target_os = "macos")
        || appimage::portable(release)
        || release.assets.iter().any(|a| a.platform == "linux-desktop")
}

#[cfg(target_os = "linux")]
pub(super) fn managed_root() -> Result<PathBuf> {
    let data = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|p| PathBuf::from(p).join(".local/share")))
        .context("Missing per-user data directory")?;
    Ok(data.join("jam/desktop"))
}

pub(super) fn daemon_for_plan(journal: &Journal, activated: bool) -> Result<PathBuf> {
    if let Some(image) = &journal.plan.image {
        return Ok(if activated {
            &image.next_daemon
        } else {
            &image.previous_daemon
        }
        .clone());
    }
    if desktop_release(&journal.staged.release) {
        return Ok(journal.plan.installation.join(DAEMON));
    }
    if activated {
        let base = journal
            .plan
            .installation
            .parent()
            .context("Missing server directory")?;
        return Ok(fs::canonicalize(base.join("current/jamd"))?);
    }
    Ok(journal.plan.installation.join("jamd"))
}

#[cfg(target_os = "linux")]
pub(super) fn process_path(pid: i32) -> Option<PathBuf> {
    fs::read_link(format!("/proc/{pid}/exe")).ok()
}

pub(super) fn stop_app(pid: i32, installed: &Path) -> Result<()> {
    #[cfg(target_os = "linux")]
    {
        use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
        let fd = unsafe { libc::syscall(libc::SYS_pidfd_open, pid, 0u32) };
        if fd < 0 {
            let e = std::io::Error::last_os_error();
            if e.raw_os_error() == Some(libc::ESRCH) {
                return Ok(());
            }
            return Err(e.into());
        }
        let fd = unsafe { OwnedFd::from_raw_fd(fd as i32) };
        if process_path(pid).as_deref() == Some(installed)
            && unsafe {
                libc::syscall(
                    libc::SYS_pidfd_send_signal,
                    fd.as_raw_fd(),
                    libc::SIGTERM,
                    std::ptr::null::<libc::siginfo_t>(),
                    0u32,
                )
            } < 0
        {
            let e = std::io::Error::last_os_error();
            if e.raw_os_error() != Some(libc::ESRCH) {
                return Err(e.into());
            }
        }
    }
    #[cfg(target_os = "macos")]
    if super::process_path(pid).as_deref() == Some(installed) {
        unsafe {
            libc::kill(pid, libc::SIGTERM);
        }
    }
    Ok(())
}

#[cfg(target_os = "linux")]
pub(super) fn exchange(a: &Path, b: &Path) -> Result<()> {
    use std::os::unix::ffi::OsStrExt;

    let parent = a.parent().context("Missing installation parent")?;
    let a = std::ffi::CString::new(a.as_os_str().as_bytes())?;
    let b = std::ffi::CString::new(b.as_os_str().as_bytes())?;
    if unsafe {
        libc::renameat2(
            libc::AT_FDCWD,
            a.as_ptr(),
            libc::AT_FDCWD,
            b.as_ptr(),
            libc::RENAME_EXCHANGE,
        )
    } < 0
    {
        return Err(std::io::Error::last_os_error().into());
    }
    fs::File::open(parent)?.sync_all()?;
    Ok(())
}

#[cfg(target_os = "linux")]
pub(super) fn relaunch(journal: &Journal) -> Result<()> {
    if app_pids(&journal.plan.installation)?.is_empty() {
        Command::new(if journal.plan.image.is_some() {
            journal.plan.installation.clone()
        } else {
            journal.plan.installation.join(APP)
        })
        .arg("--restore-session")
        .envs(&journal.environment)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    }
    Ok(())
}

pub(super) fn version(journal: &Journal, path: &Path) -> Result<semver::Version> {
    if let Some(image) = &journal.plan.image {
        return image.version(path, &journal.staged.release.version);
    }
    crash_recovery::installed_version(path)
}

pub(super) fn cli_for(journal: &Journal, activated: bool) -> PathBuf {
    if let Some(image) = &journal.plan.image {
        let daemon = if activated {
            &image.next_daemon
        } else {
            &image.bundled_daemon
        };
        return daemon.with_file_name("jam");
    }
    journal.plan.installation.join(CLI)
}

pub(super) fn stop_installed_app(pid: i32, path: &Path) -> Result<()> {
    #[cfg(target_os = "linux")]
    if path.is_file() {
        if let Some(exe) = appimage::gui_path(pid, path) {
            stop_app(pid, &exe)?;
        }
        return Ok(());
    }
    stop_app(pid, &path.join(APP))
}
