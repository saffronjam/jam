//! Host-local account usage for agents descending from Jam-owned shells.
mod cache;
mod credentials;
mod process;
mod providers;
mod resets;
pub use resets::{ResetCredits, ResetOutcome, configured_reset, redeem_reset, reset_credits};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::{
        Arc, LazyLock, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Provider {
    Codex,
    Claude,
}
impl Provider {
    fn name(self) -> &'static str {
        match self {
            Self::Codex => "codex",
            Self::Claude => "claude",
        }
    }
}

// Deliberately neither serializable nor printable: environment tokens remain local.
#[derive(Clone)]
struct Profile {
    key: String,
    provider: Provider,
    directory: PathBuf,
    #[cfg(target_os = "macos")]
    home: PathBuf,
    token: Option<String>,
    api_key: bool,
}
impl Profile {
    fn new(
        provider: Provider,
        directory: PathBuf,
        _home: PathBuf,
        token: Option<String>,
        api_key: bool,
    ) -> Self {
        let key = digest(&format!(
            "{}:{}:{}",
            provider.name(),
            directory.display(),
            token.as_deref().unwrap_or("")
        ));
        Self {
            key,
            provider,
            directory,
            #[cfg(target_os = "macos")]
            home: _home,
            token,
            api_key,
        }
    }
}
fn digest(value: &str) -> String {
    format!("{:x}", Sha256::digest(value.as_bytes()))
}
fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Window {
    pub key: String,
    pub label: String,
    pub percent: Option<f64>,
    pub resets_at: Option<i64>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Extra {
    pub label: String,
    pub unit: String,
    pub used: Option<f64>,
    pub limit: Option<f64>,
    pub balance: Option<f64>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Report {
    pub provider: Provider,
    pub profile_key: String,
    pub account_key: Option<String>,
    pub account_label: Option<String>,
    pub active_sessions: u32,
    pub windows: Vec<Window>,
    pub extra: Option<Extra>,
    pub checking: bool,
    pub checked_at: Option<i64>,
    pub last_success_at: Option<i64>,
    pub error: Option<String>,
}
pub const LOGIN_REQUIRED: &str = "Login required";
pub const RATE_LIMITED: &str = "Usage service rate limited. Retrying later";

impl Report {
    /// Older remote servers and persisted readings use the longer sign-in messages.
    pub fn display_error(&self) -> Option<&str> {
        match self.error.as_deref()? {
            "Sign in again to read usage"
            | "Sign in to Claude on this machine to read usage"
            | "Sign in to Codex with ChatGPT to read usage"
            | "Sign in to this agent profile to read usage" => Some(LOGIN_REQUIRED),
            message => Some(message),
        }
    }

    fn new(profile: &Profile, count: u32) -> Self {
        Self {
            provider: profile.provider,
            profile_key: profile.key.clone(),
            account_key: None,
            account_label: None,
            active_sessions: count,
            windows: Vec::new(),
            extra: None,
            checking: true,
            checked_at: None,
            last_success_at: None,
            error: None,
        }
    }
}

struct Entry {
    profile: Profile,
    report: Report,
    attempted: Option<Instant>,
    pending: bool,
    refresh_after_reset: bool,
    cancelled: Arc<AtomicBool>,
}
#[derive(Default)]
struct State {
    entries: BTreeMap<String, Entry>,
}
struct Job {
    profile: Profile,
    allow_prompt: bool,
    refresh_after_reset: bool,
    cancelled: Arc<AtomicBool>,
}
impl State {
    fn reconcile(&mut self, profiles: Vec<(Profile, u32)>, jobs: &crossbeam_channel::Sender<Job>) {
        self.entries.retain(|key, entry| {
            let active = profiles.iter().any(|(p, _)| &p.key == key);
            if !active {
                entry.cancelled.store(true, Ordering::Relaxed);
            }
            active
        });
        for (profile, count) in profiles.into_iter().take(64) {
            let entry = self
                .entries
                .entry(profile.key.clone())
                .or_insert_with(|| Entry {
                    profile: profile.clone(),
                    report: Report::new(&profile, count),
                    attempted: None,
                    pending: false,
                    refresh_after_reset: false,
                    cancelled: Arc::new(AtomicBool::new(false)),
                });
            entry.report.active_sessions = count;
            if !entry.pending
                && entry
                    .attempted
                    .is_none_or(|at| at.elapsed() >= Duration::from_secs(60))
                && jobs
                    .try_send(Job {
                        profile,
                        allow_prompt: false,
                        refresh_after_reset: entry.refresh_after_reset,
                        cancelled: entry.cancelled.clone(),
                    })
                    .is_ok()
            {
                entry.pending = true;
                entry.refresh_after_reset = false;
                entry.report.checking = true;
                entry.attempted = Some(Instant::now());
            }
        }
    }
    fn apply(&mut self, job: &Job, mut report: Report) {
        if job.cancelled.load(Ordering::Relaxed) {
            return;
        }
        let Some(entry) = self.entries.get_mut(&job.profile.key) else {
            return;
        };
        report.checking = false;
        report.active_sessions = entry.report.active_sessions;
        entry.report = report;
        entry.pending = false;
    }
}

struct Monitor {
    roots: Arc<Mutex<Vec<u32>>>,
    state: Arc<Mutex<State>>,
    wake: crossbeam_channel::Sender<()>,
    last_requested: Arc<Mutex<Instant>>,
    jobs: crossbeam_channel::Sender<Job>,
}
impl Monitor {
    fn new() -> Self {
        let roots = Arc::new(Mutex::new(Vec::new()));
        let state = Arc::new(Mutex::new(State::default()));
        let (jobs, queue) = crossbeam_channel::bounded::<Job>(64);
        let cache = Arc::new(LazyLock::new(|| {
            Mutex::new(cache::Cache::open(
                crate::state_dir().join("usage-cache.json"),
            ))
        }));
        for _ in 0..2 {
            let (queue, state, cache) = (queue.clone(), state.clone(), cache.clone());
            std::thread::spawn(move || {
                for job in queue {
                    if job.cancelled.load(Ordering::Relaxed)
                        || !crate::config::agent_enabled(job.profile.provider.name())
                    {
                        continue;
                    }
                    let report = providers::fetch(
                        &job.profile,
                        job.allow_prompt,
                        job.refresh_after_reset,
                        &cache,
                    );
                    state.lock().unwrap().apply(&job, report);
                }
            });
        }
        let last_requested = Arc::new(Mutex::new(Instant::now()));
        let watched = last_requested.clone();
        let (wake, signal) = crossbeam_channel::bounded(1);
        let (observed, results) = (roots.clone(), state.clone());
        let background_jobs = jobs.clone();
        std::thread::spawn(move || {
            loop {
                let _ = signal.recv_timeout(Duration::from_secs(3));
                if watched.lock().unwrap().elapsed() > Duration::from_secs(15) {
                    continue;
                }
                let roots = observed.lock().unwrap().clone();
                let mut profiles = process::discover(&roots);
                for configured in process::configured_profiles() {
                    if !profiles
                        .iter()
                        .any(|(profile, _)| profile.key == configured.key)
                    {
                        profiles.push((configured, 0));
                    }
                }
                profiles.retain(|(p, _)| crate::config::agent_enabled(p.provider.name()));
                results
                    .lock()
                    .unwrap()
                    .reconcile(profiles, &background_jobs);
            }
        });
        Self {
            roots,
            state,
            wake,
            last_requested,
            jobs,
        }
    }
    fn authorize(&self, key: &str) -> anyhow::Result<()> {
        let mut state = self.state.lock().unwrap();
        let entry = state
            .entries
            .get_mut(key)
            .ok_or_else(|| anyhow::anyhow!("This agent is no longer running"))?;
        if !crate::config::agent_enabled(entry.profile.provider.name()) {
            anyhow::bail!("Agent integration is disabled in Settings")
        }
        if entry.pending {
            anyhow::bail!("Usage is already refreshing");
        }
        if entry.profile.provider != Provider::Claude {
            anyhow::bail!("This provider does not use the Keychain");
        }
        self.jobs.try_send(Job {
            profile: entry.profile.clone(),
            allow_prompt: true,
            refresh_after_reset: false,
            cancelled: entry.cancelled.clone(),
        })?;
        entry.pending = true;
        entry.report.checking = true;
        entry.attempted = Some(Instant::now());
        Ok(())
    }
    fn snapshot(&self, mut roots: Vec<u32>) -> Vec<Report> {
        *self.last_requested.lock().unwrap() = Instant::now();
        roots.sort_unstable();
        let mut previous = self.roots.lock().unwrap();
        if *previous != roots {
            *previous = roots;
            let _ = self.wake.try_send(());
        }
        self.state
            .lock()
            .unwrap()
            .entries
            .values()
            .filter(|e| crate::config::agent_enabled(e.profile.provider.name()))
            .map(|e| e.report.clone())
            .collect()
    }
}
static MONITOR: LazyLock<Monitor> = LazyLock::new(Monitor::new);
pub fn snapshot(roots: Vec<u32>) -> Vec<Report> {
    MONITOR.snapshot(roots)
}

pub fn authorize(profile: &str) -> anyhow::Result<()> {
    MONITOR.authorize(profile)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn polling_is_per_profile_and_late_results_cannot_resurrect_closed_agents() {
        let profile = Profile::new(
            Provider::Codex,
            "/unused".into(),
            "/unused".into(),
            None,
            false,
        );
        let (tx, rx) = crossbeam_channel::bounded(2);
        let mut state = State::default();
        state.reconcile(vec![(profile.clone(), 4)], &tx);
        let job = rx.try_recv().unwrap();
        assert!(!job.allow_prompt, "Background checks must never prompt");
        state.reconcile(vec![(profile.clone(), 5)], &tx);
        assert!(rx.try_recv().is_err());
        let mut report = Report::new(&profile, 0);
        report.checked_at = Some(100);
        report.account_key = Some("first-account".into());
        report.windows.push(Window {
            key: "five_hour".into(),
            label: "5h".into(),
            percent: Some(25.0),
            resets_at: None,
        });
        state.apply(&job, report);
        assert_eq!(state.entries[&profile.key].report.active_sessions, 5);
        state.reconcile(Vec::new(), &tx);
        state.apply(&job, Report::new(&profile, 0));
        assert!(state.entries.is_empty());
    }

    #[test]
    fn only_explicit_authorization_can_queue_a_keychain_prompt() {
        let (jobs, queue) = crossbeam_channel::bounded(4);
        let (wake, _) = crossbeam_channel::bounded(1);
        let monitor = Monitor {
            roots: Arc::default(),
            state: Arc::default(),
            wake,
            last_requested: Arc::new(Mutex::new(Instant::now())),
            jobs: jobs.clone(),
        };
        let profile = Profile::new(
            Provider::Claude,
            "/unused".into(),
            "/unused".into(),
            None,
            false,
        );
        monitor
            .state
            .lock()
            .unwrap()
            .reconcile(vec![(profile.clone(), 1)], &jobs);
        let background = queue.try_recv().unwrap();
        assert!(!background.allow_prompt);
        assert!(
            monitor.authorize(&profile.key).is_err(),
            "Coalesce pending requests"
        );
        monitor
            .state
            .lock()
            .unwrap()
            .apply(&background, Report::new(&profile, 1));
        monitor.authorize(&profile.key).unwrap();
        assert!(queue.try_recv().unwrap().allow_prompt);
        assert!(monitor.authorize("not-an-active-profile").is_err());
    }
}
