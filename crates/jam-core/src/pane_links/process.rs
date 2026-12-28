//! An OS-bound process identity. Recycled numeric PIDs must never receive signals.
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub(super) struct Process {
    pid: i32,
    start: String,
    #[cfg(target_os = "linux")]
    boot: String,
    #[cfg(target_os = "macos")]
    token: [u32; 8],
}

#[cfg(target_os = "macos")]
unsafe extern "C" {
    fn mach_port_deallocate(task: u32, name: u32) -> i32;
    fn task_name_for_pid(task: u32, pid: i32, name: *mut u32) -> i32;
    fn proc_signal_with_audittoken(token: *const [u32; 8], signal: i32) -> i32;
}

impl Process {
    pub fn capture(pid: i32) -> Result<Self> {
        ensure!(pid > 1, "Invalid preview PID");
        let start = crate::protocol::process_start(pid)?;
        #[cfg(target_os = "macos")]
        let token = {
            let mut task = 0;
            let mut token = [0u32; 8];
            let mut count = 8;
            #[allow(deprecated)]
            let own = unsafe { libc::mach_task_self() };
            ensure!(
                unsafe { task_name_for_pid(own, pid, &mut task) } == 0,
                "Cannot identify preview process"
            );
            // TASK_AUDIT_TOKEN, from mach/task_info.h.
            let result =
                unsafe { libc::task_info(task, 15, token.as_mut_ptr().cast(), &mut count) };
            unsafe { mach_port_deallocate(own, task) };
            ensure!(
                result == 0 && count == 8,
                "Cannot read preview process identity"
            );
            token
        };
        Ok(Self {
            pid,
            start,
            #[cfg(target_os = "macos")]
            token,
            #[cfg(target_os = "linux")]
            boot: std::fs::read_to_string("/proc/sys/kernel/random/boot_id")?,
        })
    }

    pub fn in_pane(&self, root: i32) -> bool {
        root > 1 && self.pid != root && unsafe { libc::getsid(self.pid) } == root
    }

    pub fn alive(&self) -> bool {
        crate::protocol::process_start(self.pid).is_ok_and(|value| value == self.start)
            && !self.zombie()
    }

    #[cfg(target_os = "macos")]
    fn zombie(&self) -> bool {
        let mut info: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
        let size = std::mem::size_of_val(&info) as i32;
        unsafe {
            libc::proc_pidinfo(
                self.pid,
                libc::PROC_PIDTBSDINFO,
                0,
                (&raw mut info).cast(),
                size,
            ) == size
                && info.pbi_status == libc::SZOMB
        }
    }

    #[cfg(target_os = "linux")]
    fn zombie(&self) -> bool {
        std::fs::read_to_string(format!("/proc/{}/stat", self.pid)).is_ok_and(|stat| {
            stat.rsplit_once(')')
                .is_some_and(|(_, fields)| fields.starts_with(" Z"))
        })
    }

    pub fn signal(&self, signal: i32) -> Result<()> {
        #[cfg(target_os = "macos")]
        {
            let rc = unsafe { proc_signal_with_audittoken(&self.token, signal) };
            if rc != 0 && rc != libc::ESRCH {
                return Err(std::io::Error::from_raw_os_error(rc).into());
            }
        }
        #[cfg(target_os = "linux")]
        {
            use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
            let fd = unsafe { libc::syscall(libc::SYS_pidfd_open, self.pid, 0) };
            if fd < 0 {
                return Err(std::io::Error::last_os_error().into());
            }
            let fd = unsafe { OwnedFd::from_raw_fd(fd as i32) };
            ensure!(
                &Self::capture(self.pid)? == self,
                "Preview process identity changed"
            );
            if unsafe {
                libc::syscall(
                    libc::SYS_pidfd_send_signal,
                    fd.as_raw_fd(),
                    signal,
                    std::ptr::null::<libc::siginfo_t>(),
                    0,
                )
            } < 0
            {
                return Err(std::io::Error::last_os_error().into());
            }
        }
        Ok(())
    }
}

fn directory() -> PathBuf {
    crate::state_dir().join("preview-processes")
}
pub fn record(id: &str, process: &Process) -> Result<()> {
    use std::{io::Write, os::unix::fs::OpenOptionsExt};
    let dir = directory();
    crate::server::private_dir(&dir)?;
    let temp = dir.join(format!("{id}.tmp"));
    let mut file = std::fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(&temp)?;
    file.write_all(&serde_json::to_vec(process)?)?;
    file.sync_all()?;
    std::fs::rename(temp, dir.join(id))?;
    Ok(())
}
pub fn forget(id: &str) {
    let _ = std::fs::remove_file(directory().join(id));
}

// A daemon crash can outlive a detached preview. Only opted-in owners have receipts.
pub fn recover() -> Result<()> {
    let dir = directory();
    if !dir.exists() {
        return Ok(());
    }
    for file in std::fs::read_dir(dir)? {
        let file = file?;
        if uuid::Uuid::parse_str(&file.file_name().to_string_lossy()).is_err() {
            continue;
        }
        let process: Process = serde_json::from_slice(&std::fs::read(file.path())?)
            .context("Invalid preview cleanup receipt")?;
        if process.alive()
            && let Err(e) = process.signal(libc::SIGKILL)
        {
            jam_log::warn!("Could not stop retired preview: {e}");
            continue;
        }
        std::fs::remove_file(file.path())?;
    }
    Ok(())
}
