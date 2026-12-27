//! All identifiers and data stay inside the preview. No filesystem or server calls.
use jam_core::{
    Node, Pane, ProgressStep, State, Tab, Workspace,
    pane_links::PaneLink,
    reviews::{Provider, Review},
    usage,
    worktree::GitSummary,
};

pub(super) const TREES: [&str; 3] = ["search", "sidebar", "docs"];
pub(super) const TARGETS: [&str; 6] =
    ["jam", "Coordinator", "search", "sidebar", "docs", "release"];
pub(super) const REMOTE_TREE: &str = "sample-build|build";
pub(super) const REMOTE: &str = "sample-build";
pub(super) const LINKS: [&str; 8] = [
    "Preview",
    "Test report",
    "Coverage",
    "Storybook",
    "API",
    "Desktop",
    "Logs",
    "Benchmarks",
];

#[derive(Clone, Copy, PartialEq)]
pub(super) struct Options {
    pub tree: &'static str,
    pub branch: bool,
    pub long_name: bool,
    pub coordinator: bool,
    pub operation: bool,
    pub review: &'static str,
    pub changes: bool,
    pub added: i32,
    pub removed: i32,
    pub agent: &'static str,
    pub status: &'static str,
    pub progress: &'static str,
    pub percent: i32,
    pub links: i32,
    pub split: bool,
    pub second_focused: bool,
    pub width: i32,
    pub remote: &'static str,
    pub usage: &'static str,
    pub limit: i32,
    pub weekly: i32,
    pub provider: &'static str,
    pub extra: bool,
    pub stage: &'static str,
    pub download: i32,
    pub settings_state: &'static str,
    pub vertical: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            tree: TREES[0],
            branch: true,
            long_name: false,
            coordinator: true,
            operation: false,
            review: "GitHub",
            changes: true,
            added: 128,
            removed: 24,
            agent: "Codex",
            status: "Working",
            progress: "Single",
            percent: 45,
            links: 1,
            split: false,
            second_focused: false,
            width: 300,
            remote: "Connected",
            usage: "Meters",
            limit: 64,
            weekly: 18,
            provider: "Claude",
            extra: true,
            stage: "Idle",
            download: 36,
            settings_state: "Normal",
            vertical: false,
        }
    }
}

impl Options {
    pub fn for_tree(tree: &'static str) -> Self {
        let mut options = Self {
            tree,
            ..Self::default()
        };
        if matches!(tree, "sidebar" | "docs") {
            options.agent = "Claude";
            options.status = if tree == "sidebar" { "Blocked" } else { "Done" };
        }
        options
    }

    pub fn summary(&self) -> GitSummary {
        GitSummary {
            added: if self.changes { self.added as u64 } else { 0 },
            removed: if self.changes { self.removed as u64 } else { 0 },
            review: (self.review != "None").then(|| Review {
                provider: if self.review == "GitHub" {
                    Provider::Github
                } else {
                    Provider::Gitlab
                },
                number: 42,
                url: "https://example.invalid/review/42".into(),
                title: "Improve terminal search".into(),
                draft: false,
            }),
        }
    }

    pub fn reports(&self) -> Vec<usage::Report> {
        if self.usage == "Hidden" {
            return vec![];
        }
        let provider = if self.provider == "Claude" {
            usage::Provider::Claude
        } else {
            usage::Provider::Codex
        };
        let error = match self.usage {
            "Login required" | "Expired login" => Some(usage::LOGIN_REQUIRED),
            "Rate limited" => Some(usage::RATE_LIMITED),
            "Error" => Some("Could not read agent usage. Check your connection."),
            _ => None,
        };
        let meters = self.has_meters();
        let now = gtk::glib::real_time() / 1_000_000;
        let stale = self.usage == "Stale";
        let report = usage::Report {
            provider,
            profile_key: "sample".into(),
            account_key: (self.usage != "Unknown account").then(|| "demo".into()),
            account_label: (self.usage != "Unknown account").then(|| "demo@example.invalid".into()),
            active_sessions: 1,
            checking: self.usage == "Checking",
            extra: (self.extra && meters).then(|| usage::Extra {
                label: "Extra usage".into(),
                unit: "EUR".into(),
                used: Some(12.),
                limit: Some(50.),
                balance: None,
            }),
            last_success_at: meters.then_some(now - if stale { 86400 } else { 60 }),
            checked_at: Some(now),
            error: error.map(String::from),
            windows: if !meters {
                vec![]
            } else {
                [
                    ("five_hour", "5h", self.limit),
                    ("weekly", "7d", self.weekly),
                ]
                .map(|(key, label, percent)| usage::Window {
                    key: key.into(),
                    label: label.into(),
                    percent: Some(percent.into()),
                    resets_at: Some(
                        now + if stale {
                            -3600
                        } else if label == "5h" {
                            7200
                        } else {
                            172800
                        },
                    ),
                })
                .to_vec()
            },
        };
        if self.provider == "Both" {
            return vec![
                report.clone(),
                usage::Report {
                    provider: usage::Provider::Claude,
                    profile_key: "sample-claude".into(),
                    ..report
                },
            ];
        }
        vec![report]
    }

    pub fn has_meters(&self) -> bool {
        !matches!(
            self.usage,
            "Hidden" | "Checking" | "Login required" | "Error" | "No limits"
        )
    }

    pub fn selected(&self) -> &'static str {
        match self.tree {
            "Coordinator" => "coordinator",
            "release" => REMOTE_TREE,
            other => other,
        }
    }

    pub fn normalize(&mut self) {
        if self.tree == "Coordinator" && !self.coordinator
            || self.tree == "release" && self.remote == "Hidden"
        {
            self.tree = TREES[0];
        }
    }

    pub fn running(&self) -> bool {
        !matches!(self.status, "Starting" | "Stopped" | "Recovery paused")
    }

    pub fn pane(&self) -> Pane {
        let status = match self.status {
            "Recovery paused" => "recovery_failed".into(),
            other => other.to_ascii_lowercase(),
        };
        let mut pane = Pane {
            id: self.tree.into(),
            workspace: self.tree.into(),
            cwd: format!("~/Worktrees/jam/{}", self.tree),
            title: "zsh".into(),
            agent_provider: match self.agent {
                "Shell" => None,
                "Claude" => Some("claude".into()),
                _ => Some("codex".into()),
            },
            agent_role: (self.agent == "Reviewer").then(|| "reviewer".into()),
            status,
            exited: self.status == "Stopped",
            session_generation: None,
            launch_error: None,
            agent_source: None,
            agent_resume: None,
            reports: vec![],
            links: vec![],
            progress: vec![],
        };
        match self.tree {
            "Coordinator" => {
                pane.id = "coordinator".into();
                pane.workspace = "jam".into();
                pane.agent_provider = Some("claude".into());
                pane.agent_role = Some("coordinator".into());
                pane.cwd = "~/Projects/jam".into();
            }
            "jam" => pane.cwd = "~/Projects/jam".into(),
            "release" => {
                pane.id = REMOTE_TREE.into();
                pane.workspace = REMOTE_TREE.into();
                pane.cwd = "~/Projects/release".into();
            }
            _ => {}
        }
        if self.running() {
            if self.progress == "Steps" {
                pane.progress.push(ProgressStep {
                    label: "Build".into(),
                    percent: 100,
                });
            }
            if self.progress != "Hidden" {
                pane.progress.push(ProgressStep {
                    label: "Tests".into(),
                    percent: self.percent as u8,
                });
            }
            pane.links = LINKS
                .iter()
                .take(self.links as usize)
                .map(|name| PaneLink {
                    id: name.to_string(),
                    name: name.to_string(),
                    url: "https://example.invalid".into(),
                    close: None,
                    closing: false,
                    error: None,
                })
                .collect();
        }
        pane
    }

    pub fn split_shell(&self, id: &str) -> Pane {
        let mut shell = Self {
            agent: "Shell",
            status: "Idle",
            progress: "Hidden",
            links: 0,
            ..*self
        }
        .pane();
        shell.id = format!("{id}-build");
        shell.title = "Build".into();
        shell
    }

    pub fn state(&self, active: Pane) -> State {
        let mut state = State::default();
        let root = Workspace {
            id: "jam".into(),
            name: "jam".into(),
            path: "~/Projects/jam".into(),
            repository: Some("~/Projects/jam".into()),
            main_path: Some("~/Projects/jam".into()),
            branch: Some("main".into()),
            linked_checkout: false,
            parent: None,
            coordinator: self
                .coordinator
                .then(|| serde_json::json!({"pane":"coordinator"})),
            team_root: None,
            tabs: vec![],
            auto_name: None,
            active_pane: None,
            last_cwd: None,
            context: None,
            tint: None,
        };
        state.workspaces.push(root.clone());
        if self.tree == "jam" || self.tree == "release" {
            state.panes.push(active.clone());
        }
        if self.coordinator {
            state.panes.push(if self.tree == "Coordinator" {
                active.clone()
            } else {
                Pane {
                    status: "idle".into(),
                    links: vec![],
                    progress: vec![],
                    ..Self::for_tree("Coordinator").pane()
                }
            });
        }
        for tree in TREES {
            let selected = tree == self.tree;
            let name = if selected && self.long_name {
                format!("{tree}-improve-terminal-keyboard-navigation")
            } else {
                tree.into()
            };
            let path = format!("~/Worktrees/jam/{tree}");
            state.workspaces.push(Workspace {
                id: tree.into(),
                branch: (!selected || self.branch).then(|| format!("feature/{name}")),
                name,
                path,
                linked_checkout: true,
                parent: Some(root.id.clone()),
                coordinator: None,
                tabs: vec![Tab {
                    id: format!("tab-{tree}"),
                    name: "Development".into(),
                    root: Node::Leaf(tree.into()),
                    agent_role: None,
                    tint: None,
                }],
                ..root.clone()
            });
            state.panes.push(if selected {
                active.clone()
            } else {
                Self::for_tree(tree).pane()
            });
        }
        if self.remote != "Hidden" {
            state.workspaces.push(Workspace {
                id: REMOTE_TREE.into(),
                name: "release".into(),
                path: "~/Projects/release".into(),
                coordinator: None,
                ..root
            });
        }
        for workspace in &mut state.workspaces {
            if workspace.id == active.workspace
                && workspace.tabs.is_empty()
                && self.tree != "Coordinator"
            {
                workspace.tabs.push(Tab {
                    id: format!("tab-{}", self.tree),
                    name: "Development".into(),
                    root: Node::Leaf(active.id.clone()),
                    agent_role: None,
                    tint: None,
                });
            }
        }
        state
    }
}
