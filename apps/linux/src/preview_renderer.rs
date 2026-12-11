//! Check WebKit in a disposable process before creating web views in the desktop.
use anyhow::Result;
use std::{process::Command, sync::Mutex};

pub(super) type Status = Result<(), &'static str>;

static LAST: Mutex<Option<Status>> = Mutex::new(None);

// A drawer can be expanded after Settings has rechecked the renderer. Read
// the latest result at the point of use without blocking GTK on a running probe.
pub(super) fn current() -> Status {
    LAST.try_lock()
        .ok()
        .and_then(|last| *last)
        .unwrap_or(Err("Checking preview availability"))
}

// Call on a worker thread. Drawers and Settings share a result per desktop,
// including failures. Only the user's "Check again" starts a fresh probe.
pub(super) fn check(recheck: bool) -> Status {
    let mut last = LAST.lock().unwrap();
    if recheck {
        *last = None;
    }
    *last.get_or_insert_with(|| {
        let status = std::env::current_exe()
            .and_then(|exe| Command::new(exe).arg("--check-preview-renderer").status());
        match status {
            Ok(code) if code.success() => Ok(()),
            _ => Err("Preview renderer unavailable on this desktop"),
        }
    })
}

pub(super) fn run_probe() -> Result<()> {
    // WebKit can abort synchronously. Suppress crash dumps for this disposable
    // process and bound its lifetime even if GTK or a helper stops responding.
    unsafe {
        libc::prctl(libc::PR_SET_DUMPABLE, 0, 0, 0, 0);
        libc::alarm(8);
    }
    if let Some(prefix) = crate::bundled_prefix() {
        std::env::set_current_dir(prefix)?;
    }
    gtk::init()?;
    crate::markdown::probe()
}
