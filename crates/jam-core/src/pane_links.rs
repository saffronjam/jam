//! Hosted previews belong to a live pane session. Display names and immutable
//! service identities are independent so publishing never undoes a user's edits.
mod process;
use anyhow::{Context, Result, bail, ensure};
use process::Process;
pub(crate) use process::recover;
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
    mpsc,
};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CloseMethod {
    Process,
    Agent,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct PaneLink {
    pub id: String,
    pub name: String,
    pub url: String,
    pub close: Option<CloseMethod>,
    pub closing: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum LinkAction {
    Add {
        name: String,
        url: String,
        pid: Option<i32>,
        close: Option<CloseMethod>,
    },
    List,
    Watch {
        session: String,
    },
    Pending {
        session: String,
        path: PathBuf,
    },
    Renew {
        link: String,
    },
    Rename {
        link: String,
        name: String,
    },
    Remove {
        link: String,
    },
    Dismiss {
        link: String,
    },
    Close {
        link: String,
    },
    Closed {
        link: String,
    },
    Failed {
        link: String,
    },
}

pub fn web_url(input: &str) -> Result<url::Url> {
    ensure!(
        input.len() <= 8192
            && !input.contains(|c: char| c.is_control() || c.is_whitespace() || c == '\\'),
        "Enter an absolute HTTP or HTTPS URL"
    );
    let (_, authority) = input
        .split_once("://")
        .context("Enter an absolute HTTP or HTTPS URL")?;
    ensure!(
        !authority.is_empty() && !authority.starts_with('/'),
        "Missing URL host"
    );
    let url = url::Url::parse(input)?;
    ensure!(
        matches!(url.scheme(), "http" | "https")
            && url.host().is_some()
            && url.username().is_empty()
            && url.password().is_none(),
        "Enter an HTTP or HTTPS URL without embedded credentials"
    );
    Ok(url)
}

fn label(name: &str) -> Result<String> {
    let name = name.trim();
    ensure!(
        (1..=24).contains(&name.chars().count()) && !name.chars().any(char::is_control),
        "Use a single-line name of 1 to 24 characters"
    );
    Ok(name.into())
}

const LEASE: Duration = Duration::from_secs(3600);
struct Entry {
    view: PaneLink,
    process: Option<Process>,
    expires: Instant,
    hidden: bool,
    deadline: Option<Instant>,
    delivery: Option<Delivery>,
    last_request: Option<Instant>,
}

struct Delivery {
    cancelled: Arc<AtomicBool>,
    result: mpsc::Receiver<Result<()>>,
}
impl Drop for Delivery {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Release);
    }
}
impl Delivery {
    fn queue(agent: String, session: String, link: String, watch: Option<PathBuf>) -> Self {
        let cancelled = Arc::new(AtomicBool::new(false));
        let stop = cancelled.clone();
        let (tx, result) = mpsc::channel();
        std::thread::spawn(move || {
            let run = || -> Result<()> {
                let board = crate::coordination::Board::open()?;
                loop {
                    if stop.load(Ordering::Acquire) {
                        return Ok(());
                    }
                    let owner = board.get(&agent)?;
                    ensure!(
                        owner["session"] == session
                            && owner["closed"] != true
                            && owner["paused"] != true
                            && owner["archived"] != true,
                        "Publishing agent is unavailable"
                    );
                    if crate::coordination::ready_for_notification(&owner) {
                        if owner["provider"] == "claude" {
                            let watch = watch.as_ref().context("Update the Jam Claude integration and restart the publishing Claude session to receive preview close requests")?;
                            if !stop.load(Ordering::Acquire) {
                                // macOS file watchers deliver the write when this handle closes.
                                // Keep the session-owned marker alive, open a fresh writer for each wake.
                                std::fs::OpenOptions::new()
                                    .write(true)
                                    .custom_flags(libc::O_NOFOLLOW)
                                    .open(watch)?
                                    .write_all(b"1")?;
                            }
                            return Ok(());
                        }
                        let message = format!(
                            "Jam preview close request for link {link}. Run jam pane link list and verify that this ID is still marked closing. Stop only that preview using its original hosting handle, verify shutdown, then run jam pane link closed {link}. If shutdown fails run jam pane link failed {link}. This request authorizes no other work."
                        );
                        if !stop.load(Ordering::Acquire) {
                            crate::coordination::notify_agent(&owner, &message)?;
                        }
                        return Ok(());
                    }
                    std::thread::sleep(Duration::from_secs(1));
                }
            };
            let _ = tx.send(run());
        });
        Self { cancelled, result }
    }
}

#[derive(Default)]
pub(crate) struct Links {
    entries: Vec<Entry>,
    agent: Option<(String, String)>,
    watch: Option<tempfile::NamedTempFile>,
    last_check: Option<Instant>,
}
impl Links {
    pub fn session(&mut self, agent: String, session: String) {
        if self
            .agent
            .as_ref()
            .is_some_and(|(owner, old)| owner != &agent || old != &session)
        {
            self.end();
        }
        self.agent = Some((agent, session));
    }
    pub fn ended(&mut self, session: &str) {
        if self.agent.as_ref().is_some_and(|(_, s)| s == session) {
            self.end();
        }
    }
    pub fn end(&mut self) {
        self.watch = None;
        for entry in self.entries.drain(..) {
            if entry.view.close == Some(CloseMethod::Process)
                && let Some(proc) = &entry.process
            {
                // A failed cleanup stays recorded for daemon recovery.
                if proc.alive() && proc.signal(libc::SIGKILL).is_err() {
                    continue;
                }
                process::forget(&entry.view.id);
            }
        }
        self.agent = None;
    }
    pub fn visible(&self) -> Vec<PaneLink> {
        self.entries
            .iter()
            .filter(|e| !e.hidden)
            .map(|e| e.view.clone())
            .collect()
    }
    pub fn tick(&mut self, now: Instant) -> bool {
        if self.entries.is_empty()
            || self
                .last_check
                .is_some_and(|prev| now.duration_since(prev) < Duration::from_secs(1))
        {
            return false;
        }
        self.last_check = Some(now);
        let mut changed = false;
        self.entries.retain_mut(|entry| {
            let expired = entry
                .process
                .as_ref()
                .map_or_else(|| now >= entry.expires, |p| !p.alive());
            if expired {
                if entry.view.close == Some(CloseMethod::Process) {
                    process::forget(&entry.view.id);
                }
                changed |= !entry.hidden;
                return false;
            }
            if let Some(result) = entry
                .delivery
                .as_ref()
                .and_then(|d| match d.result.try_recv() {
                    Ok(result) => Some(result),
                    Err(mpsc::TryRecvError::Disconnected) => {
                        Some(Err(anyhow::anyhow!("Notification stopped")))
                    }
                    Err(mpsc::TryRecvError::Empty) => None,
                })
            {
                entry.delivery = None;
                if let Err(err) = result {
                    entry.deadline = None;
                    entry.view.closing = false;
                    entry.view.error = Some(err.to_string());
                    changed = true;
                }
            }
            if entry.deadline.is_some_and(|deadline| now >= deadline) {
                entry.delivery = None;
                entry.view.closing = false;
                entry.view.error = Some("Preview shutdown was not confirmed".into());
                entry.deadline = None;
                changed = true;
            }
            true
        });
        changed
    }
    pub fn act(&mut self, action: LinkAction, root: i32, now: Instant) -> Result<crate::Message> {
        use crate::Message;
        if let LinkAction::Add {
            name,
            url,
            pid,
            close,
        } = action
        {
            let name = label(&name)?;
            let url = web_url(&url)?.to_string();
            let process = pid.map(Process::capture).transpose()?;
            ensure!(
                close != Some(CloseMethod::Process)
                    || process.as_ref().is_some_and(|p| p.in_pane(root)),
                "Process shutdown requires a preview PID in this pane's terminal session"
            );
            ensure!(
                close != Some(CloseMethod::Agent) || self.agent.is_some(),
                "Agent shutdown requires a registered publishing agent"
            );
            if let Some(e) = self.entries.iter_mut().find(|e| e.view.url == url) {
                ensure!(!e.hidden, "The user removed this preview chip");
                ensure!(
                    e.process == process && e.view.close == close,
                    "This URL is already published by a different preview"
                );
                e.expires = now + LEASE;
                return Ok(Message::PaneLink(e.view.clone()));
            }
            ensure!(
                self.entries.len() < 64,
                "Too many preview links in this pane"
            );
            let view = PaneLink {
                id: crate::id(),
                name,
                url,
                close,
                closing: false,
                error: None,
            };
            if close == Some(CloseMethod::Process) {
                let proc = process.as_ref().unwrap();
                ensure!(
                    !self
                        .entries
                        .iter()
                        .any(|e| e.view.close == close && e.process.as_ref() == Some(proc)),
                    "This process already has a closeable preview"
                );
                process::record(&view.id, proc)?;
            }
            self.entries.push(Entry {
                view: view.clone(),
                process,
                expires: now + LEASE,
                hidden: false,
                deadline: None,
                delivery: None,
                last_request: None,
            });
            return Ok(Message::PaneLink(view));
        }
        let id = match &action {
            LinkAction::Watch { session } => {
                ensure!(
                    self.agent
                        .as_ref()
                        .is_some_and(|(_, current)| current == session),
                    "Publishing session has ended"
                );
                if self.watch.is_none() {
                    let dir = crate::state_dir().join("preview-wakes");
                    crate::server::private_dir(&dir)?;
                    self.watch = Some(
                        tempfile::Builder::new()
                            .prefix("preview-")
                            .tempfile_in(dir.canonicalize()?)?,
                    );
                }
                return Ok(Message::PreviewWatch(
                    self.watch.as_ref().unwrap().path().into(),
                ));
            }
            LinkAction::Pending { session, path } => {
                let current = self
                    .agent
                    .as_ref()
                    .is_some_and(|(_, current)| current == session)
                    && self
                        .watch
                        .as_ref()
                        .is_some_and(|watch| watch.path() == path);
                let pending = self
                    .entries
                    .iter()
                    .filter(|e| {
                        current
                            && !e.hidden
                            && e.view.closing
                            && e.view.close == Some(CloseMethod::Agent)
                    })
                    .map(|e| e.view.clone())
                    .collect();
                return Ok(Message::PaneLinks(pending));
            }
            LinkAction::List => return Ok(Message::PaneLinks(self.visible())),
            LinkAction::Add { .. } => unreachable!(),
            LinkAction::Renew { link }
            | LinkAction::Rename { link, .. }
            | LinkAction::Remove { link }
            | LinkAction::Dismiss { link }
            | LinkAction::Close { link }
            | LinkAction::Closed { link }
            | LinkAction::Failed { link } => link,
        };
        let Some(index) = self.entries.iter().position(|e| &e.view.id == id) else {
            if matches!(
                action,
                LinkAction::Remove { .. } | LinkAction::Closed { .. } | LinkAction::Dismiss { .. }
            ) {
                return Ok(Message::Ok);
            }
            bail!("This preview has expired or stopped");
        };
        let e = &mut self.entries[index];
        match action {
            LinkAction::Remove { .. }
                if !e.hidden && e.view.close != Some(CloseMethod::Process) =>
            {
                self.entries.remove(index);
                return Ok(Message::Ok);
            }
            LinkAction::Remove { .. } | LinkAction::Dismiss { .. } => {
                e.hidden = true;
                e.delivery = None;
                // Keep the ownership record for process cleanup even when the chip is hidden.
                return Ok(Message::Ok);
            }
            LinkAction::Closed { .. } => {
                ensure!(
                    e.view.close == Some(CloseMethod::Agent) && e.view.closing,
                    "No agent shutdown was requested"
                );
                ensure!(
                    !e.process.as_ref().is_some_and(Process::alive),
                    "The preview process is still running"
                );
                self.entries.remove(index);
                return Ok(Message::Ok);
            }
            _ if e.hidden => bail!("The user removed this preview chip"),
            LinkAction::Rename { name, .. } => e.view.name = label(&name)?,
            LinkAction::Renew { .. } => e.expires = now + LEASE,
            LinkAction::Failed { .. } => {
                ensure!(
                    e.view.close == Some(CloseMethod::Agent) && e.view.closing,
                    "No agent shutdown was requested"
                );
                e.view.closing = false;
                e.view.error = Some("The agent could not stop this preview".into());
                e.deadline = None;
                e.delivery = None;
            }
            LinkAction::Close { .. } => {
                if e.view.closing
                    && (e.view.close == Some(CloseMethod::Process)
                        || e.last_request.is_some_and(|last| {
                            now.duration_since(last) < Duration::from_millis(350)
                        }))
                {
                    return Ok(Message::PaneLink(e.view.clone()));
                }
                match e
                    .view
                    .close
                    .context("This preview has no shutdown method")?
                {
                    CloseMethod::Process => {
                        if let Err(error) = e.process.as_ref().unwrap().signal(libc::SIGTERM) {
                            e.view.error = Some(format!("Could not stop preview: {error}"));
                            return Ok(Message::PaneLink(e.view.clone()));
                        }
                        e.deadline = Some(now + Duration::from_secs(5));
                    }
                    CloseMethod::Agent => {
                        let (agent, session) = self
                            .agent
                            .clone()
                            .context("Publishing agent is unavailable")?;
                        let watch = self.watch.as_ref().map(|w| w.path().to_owned());
                        e.delivery = None;
                        e.delivery =
                            Some(Delivery::queue(agent, session, e.view.id.clone(), watch));
                        e.deadline = Some(now + Duration::from_secs(120));
                        e.last_request = Some(now);
                    }
                }
                e.view.closing = true;
                e.view.error = None;
            }
            _ => unreachable!(),
        }
        Ok(Message::PaneLink(e.view.clone()))
    }
}
impl Drop for Links {
    fn drop(&mut self) {
        self.end();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Message;
    #[test]
    fn leases_respect_rename_removal_session_end_and_time() {
        let mut links = Links::default();
        let start = Instant::now();
        let add = || LinkAction::Add {
            name: "Preview".into(),
            url: "https://example.test/".into(),
            pid: None,
            close: None,
        };
        let Message::PaneLink(chip) = links.act(add(), 0, start).unwrap() else {
            panic!()
        };
        let later = start + Duration::from_secs(60);
        links
            .act(
                LinkAction::Renew {
                    link: chip.id.clone(),
                },
                0,
                later,
            )
            .unwrap();
        assert!(!links.tick(start + LEASE));
        assert_eq!(links.visible().len(), 1);
        links
            .act(
                LinkAction::Dismiss {
                    link: chip.id.clone(),
                },
                0,
                start + LEASE,
            )
            .unwrap();
        assert!(links.visible().is_empty());
        assert!(links.act(add(), 0, start + LEASE).is_err());
        links.tick(later + LEASE);
        let Message::PaneLink(next) = links.act(add(), 0, later + LEASE).unwrap() else {
            panic!()
        };
        assert_ne!(next.id, chip.id);
        links.session("agent".into(), "first".into());
        links.ended("unrelated");
        assert_eq!(links.visible().len(), 1);
        links.session("agent".into(), "second".into());
        assert!(links.visible().is_empty());
    }
    #[test]
    fn accepts_only_short_labels_and_absolute_web_urls() {
        for url in [
            "file:///tmp/preview",
            "javascript:alert(1)",
            "https://u:pw@example.test",
            "http:example.test",
            "https:///host",
            "https://one\\\\two",
            "https://localhost/my doc",
        ] {
            assert!(web_url(url).is_err(), "{url}");
        }
        assert!(web_url("https://[::1]:8443/docs?q=2#link").is_ok());
        assert!(label("  ").is_err());
        assert!(label("two\nlines").is_err());
        assert!(label(&"a".repeat(25)).is_err());
    }
}
