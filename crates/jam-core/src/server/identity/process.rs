//! Inspect the OS process behind a local socket peer or a terminal report.
use super::Handle;
use crate::{process_args, protocol};
use anyhow::Result;
#[cfg(target_os = "linux")]
use std::io::Read;
use std::path::Path;

pub(super) fn codex_executable(pid: i32, path: &Path) -> bool {
    if path.file_name().and_then(|n| n.to_str()) != Some("codex")
        || std::fs::canonicalize(path).ok().as_deref() != Some(path)
    {
        return false;
    }
    match protocol::peer_executable(pid) {
        Ok(running) => running == path && same_executable(pid, path),
        #[cfg(target_os = "linux")]
        Err(e)
            if e.downcast_ref::<std::io::Error>()
                .is_some_and(|e| e.kind() == std::io::ErrorKind::PermissionDenied) =>
        {
            hardened_codex_installation(pid, path)
        }
        Err(_) => false,
    }
}

#[cfg(target_os = "linux")]
fn hardened_codex_installation(pid: i32, path: &Path) -> bool {
    use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
    // Stock Codex marks itself non-dumpable. Its kernel process name and
    // public argv are still readable. Corroborate the reported native binary
    // against the launch path, never treating this association as permissions.
    if !linux_codex(pid) {
        return false;
    }
    let Some(argv0) = process_args::arguments(pid as u32)
        .ok()
        .and_then(|v| v.into_iter().next())
    else {
        return false;
    };
    let exact = Path::new(&argv0).is_absolute()
        && std::fs::canonicalize(&argv0).ok().as_deref() == Some(path);
    let known = std::env::var_os("PATH").is_some_and(|paths| {
        std::env::split_paths(&paths)
            .filter(|dir| dir.is_absolute())
            .any(|dir| std::fs::canonicalize(dir.join("codex")).ok().as_deref() == Some(path))
    });
    if !exact && !known {
        return false;
    }
    let Ok(mut file) = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
    else {
        return false;
    };
    let Ok(m) = file.metadata() else {
        return false;
    };
    let mut magic = [0; 4];
    m.is_file()
        && m.mode() & 0o111 != 0
        && m.mode() & 0o022 == 0
        && (m.uid() == 0 || m.uid() == unsafe { libc::geteuid() })
        && file.read_exact(&mut magic).is_ok()
        && &magic == b"\x7fELF"
}
#[cfg(target_os = "linux")]
fn linux_codex(pid: i32) -> bool {
    std::fs::read_to_string(format!("/proc/{pid}/comm")).is_ok_and(|s| s.trim_end() == "codex")
}
fn origin_executable(pid: i32) -> Option<std::path::PathBuf> {
    match protocol::peer_executable(pid) {
        Ok(path) => Some(path),
        #[cfg(target_os = "linux")]
        Err(e)
            if e.downcast_ref::<std::io::Error>()
                .is_some_and(|e| e.kind() == std::io::ErrorKind::PermissionDenied)
                && linux_codex(pid) =>
        {
            Some("codex".into())
        }
        _ => None,
    }
}
#[cfg(target_os = "linux")]
fn same_executable(pid: i32, path: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata(format!("/proc/{pid}/exe"))
        .ok()
        .zip(std::fs::metadata(path).ok())
        .is_some_and(|(a, b)| a.dev() == b.dev() && a.ino() == b.ino())
}
#[cfg(target_os = "macos")]
fn same_executable(pid: i32, path: &Path) -> bool {
    // PROC_PIDREGIONPATHINFO returns the vnode of the mapped executable,
    // including the file identity when the path on disk has since been replaced.
    use std::os::unix::fs::MetadataExt;
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    // Darwin sys/proc_info.h. libc exposes the vnode member but not the encompassing type.
    #[repr(C)]
    struct Region {
        protection: u32,
        flags: [u32; 3],
        offset: u64,
        stats: [u32; 14],
        address: u64,
        size: u64,
    }
    #[repr(C)]
    struct RegionPath {
        info: Region,
        vnode: libc::vnode_info_path,
    }
    let mut address = 0u64;
    for _ in 0..64 {
        let mut region: RegionPath = unsafe { std::mem::zeroed() };
        let size = std::mem::size_of_val(&region) as i32;
        let got = unsafe { libc::proc_pidinfo(pid, 8, address, (&raw mut region).cast(), size) };
        if got != size {
            return false;
        }
        if region.info.protection & libc::VM_PROT_EXECUTE as u32 != 0
            && region.vnode.vip_vi.vi_stat.vst_ino == meta.ino()
            && region.vnode.vip_vi.vi_stat.vst_dev as u64 == meta.dev()
        {
            return true;
        }
        let Some(next) = region.info.address.checked_add(region.info.size) else {
            return false;
        };
        if next <= address {
            return false;
        }
        address = next;
    }
    false
}

#[derive(Default)]
pub(super) struct Hints {
    pub(super) agent: Option<String>,
    pub(super) run: Option<String>,
    pub(super) pane: Option<String>,
    pub(super) generation: Option<String>,
    pub(super) thread: Option<String>,
}
impl Hints {
    pub(super) fn read(pid: i32) -> Result<Self> {
        #[cfg(target_os = "linux")]
        let bytes = {
            let mut buf = Vec::new();
            std::fs::File::open(format!("/proc/{pid}/environ"))?
                .take(2 * 1024 * 1024)
                .read_to_end(&mut buf)?;
            buf
        };
        #[cfg(target_os = "macos")]
        let (bytes, range) = process_args::arguments_and_environment(pid as u32)?;
        #[cfg(target_os = "macos")]
        let bytes = &bytes[range.end..];
        let mut h = Self::default();
        for entry in bytes.split(|&b| b == 0) {
            let Some((key, value)) = std::str::from_utf8(entry)
                .ok()
                .and_then(|s| s.split_once('='))
            else {
                continue;
            };
            let dest = match key {
                "JAM_AGENT_ID" => &mut h.agent,
                "JAM_AGENT_RUN_ID" => &mut h.run,
                "JAM_PANE_ID" => &mut h.pane,
                "JAM_PANE_GENERATION" => &mut h.generation,
                "CODEX_THREAD_ID" => &mut h.thread,
                _ => continue,
            };
            *dest = Some(value.to_owned());
        }
        Ok(h)
    }
}

fn parent(pid: i32) -> Option<i32> {
    #[cfg(target_os = "linux")]
    {
        std::fs::read_to_string(format!("/proc/{pid}/stat"))
            .ok()?
            .rsplit_once(')')?
            .1
            .split_whitespace()
            .nth(1)?
            .parse()
            .ok()
    }
    #[cfg(target_os = "macos")]
    {
        let mut info: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
        let size = std::mem::size_of_val(&info) as i32;
        (unsafe {
            libc::proc_pidinfo(pid, libc::PROC_PIDTBSDINFO, 0, (&raw mut info).cast(), size)
        } == size)
            .then_some(info.pbi_ppid as i32)
    }
}

// Command workers sometimes start a new process group or session. Walk their
// ancestry up to the pane root, keeping the foreground provider as the anchor.
pub(super) struct Origin {
    pub(super) lineage: Vec<i32>,
    pub(super) providers: Vec<(i32, &'static str)>,
    pub(super) shared: bool,
    pub(super) detached_claude: bool,
}
impl Origin {
    pub(super) fn inspect(mut pid: i32, panes: &[Handle]) -> Self {
        let mut o = Self {
            lineage: Vec::new(),
            providers: Vec::new(),
            shared: false,
            detached_claude: false,
        };
        while pid > 1 && o.lineage.len() < 128 {
            o.lineage.push(pid);
            if let Some(exe) = origin_executable(pid) {
                let name = exe.file_name().and_then(|s| s.to_str()).unwrap_or("");
                let provider = if name == "codex" {
                    Some("codex")
                } else if name == "claude"
                    || exe.parent().is_some_and(|p| p.ends_with("claude/versions"))
                {
                    Some("claude")
                } else {
                    None
                };
                if let Some(provider) = provider {
                    let argv = process_args::arguments(pid as u32).unwrap_or_default();
                    if provider == "codex" && argv.iter().any(|a| a == "app-server") {
                        // An embedded stdio server can be owned by one --no-daemon TUI.
                        o.shared |= argv
                            .iter()
                            .any(|a| a.starts_with("unix:") || a.contains("=unix:"))
                            || unsafe { libc::getsid(pid) } == pid;
                    }
                    if provider == "claude"
                        && argv
                            .iter()
                            .any(|a| matches!(a.as_str(), "--bg" | "--background" | "--bg-daemon"))
                    {
                        o.detached_claude = true;
                    }
                    o.providers.push((pid, provider));
                }
            }
            if panes
                .iter()
                .any(|h| h.root_pid.load(std::sync::atomic::Ordering::Relaxed) == pid as u32)
                || pid == std::process::id() as i32
            {
                break;
            }
            let Some(next) = parent(pid) else {
                break;
            };
            if next == pid {
                break;
            }
            pid = next;
        }
        o
    }
}
