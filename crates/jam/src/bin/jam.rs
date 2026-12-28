use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use jam_core::*;
#[path = "jam/task.rs"]
mod task;
#[derive(Parser)]
#[command(version, about = "Persistent terminal workspaces")]
struct Args {
    #[arg(long, global = true)]
    json: bool,
    #[arg(long, global = true)]
    remote: Option<String>,
    #[command(subcommand)]
    command: Command,
}
#[derive(Subcommand)]
enum Command {
    /// Show the verified caller and its current location.
    Whoami,
    #[command(name = "__foreground", hide = true)]
    Foreground { ticket: std::path::PathBuf },
    /// Install the newest stable Jam release and restart managed sessions.
    #[command(alias = "update")]
    Upgrade {
        #[arg(long)]
        check: bool,
        #[arg(long)]
        yes: bool,
        #[arg(long, conflicts_with = "check")]
        recover: bool,
        /// Retire superseded download stages while preserving recovery data.
        #[arg(long, conflicts_with_all=["check","recover","yes"])]
        cleanup: bool,
        #[arg(long, requires = "cleanup")]
        dry_run: bool,
    },
    #[cfg(target_os = "macos")]
    #[command(name = "__machine-apply", hide = true)]
    MachineApply { request: String },
    #[cfg(target_os = "linux")]
    #[command(name = "__upgrade-appimage-payload", hide = true)]
    UpgradeAppImagePayload,
    /// Install the release CLI symlink in ~/.local/bin.
    InstallCli,
    #[command(name = "__upgrade-apply", hide = true)]
    UpgradeApply { journal: std::path::PathBuf },
    #[command(name = "__upgrade-recover", hide = true)]
    UpgradeRecover { journal: std::path::PathBuf },
    #[command(name = "__upgrade-restore", hide = true)]
    UpgradeRestore {
        journal: std::path::PathBuf,
        #[arg(long)]
        local_only: bool,
        #[arg(long)]
        preserve_intent: bool,
    },
    #[command(subcommand)]
    Coordinate(CoordinateCmd),
    /// Manage a task and its worker runs.
    #[command(subcommand)]
    Task(task::TaskCmd),
    #[command(subcommand)]
    Remote(RemoteCmd),
    #[command(subcommand)]
    Workspace(WorkspaceCmd),
    #[command(subcommand)]
    Worktree(WorktreeCmd),
    #[command(subcommand)]
    Tab(TabCmd),
    #[command(subcommand)]
    Pane(PaneCmd),
    #[command(subcommand)]
    Status(StatusCmd),
    #[command(subcommand)]
    Skill(SkillCmd),
    #[command(subcommand)]
    Daemon(DaemonCmd),
}
#[derive(Subcommand)]
enum CoordinateCmd {
    Run {
        agent: String,
    },
    #[command(hide = true)]
    ShellReturn {
        agent: String,
        status: i32,
    },
    List {
        /// Include archived tasks, agents, and messages.
        #[arg(long)]
        all: bool,
    },
    Models {
        #[arg(long)]
        provider: String,
        #[arg(long)]
        refresh: bool,
    },
    Start {
        #[arg(long)]
        workspace: String,
        #[arg(long)]
        provider: Option<String>,
        /// Launch with full access and no command approval prompts.
        #[arg(long)]
        yolo: bool,
        #[arg(long, default_value = "coordinator", value_parser = ["coordinator", "worker", "reviewer"])]
        role: String,
        #[arg(long)]
        complex: bool,
        #[arg(long)]
        tab_name: Option<String>,
        #[arg(long)]
        parent: Option<String>,
    },
    Task {
        #[arg(long)]
        owner: String,
        objective: String,
        #[arg(long)]
        review_of: Option<String>,
        /// Who must accept the result. Defaults to coordinator.
        #[arg(long, value_parser = ["coordinator", "independent"])]
        review: Option<String>,
    },
    /// Set the review requirement of an open task.
    ReviewPolicy {
        #[arg(long)]
        task: String,
        #[arg(long)]
        agent: Option<String>,
        #[arg(value_parser = ["coordinator", "independent"])]
        policy: String,
    },
    Assign {
        #[arg(long)]
        task: String,
        #[arg(long)]
        agent: String,
    },
    Result {
        #[arg(long)]
        task: String,
        #[arg(long)]
        agent: Option<String>,
        text: String,
    },
    Complete {
        #[arg(long)]
        task: String,
        #[arg(long)]
        agent: Option<String>,
        text: String,
    },
    Cancel {
        #[arg(long)]
        task: String,
        #[arg(long)]
        agent: Option<String>,
    },
    Send {
        #[arg(long)]
        to: String,
        #[arg(long)]
        agent: Option<String>,
        text: String,
    },
    Inbox {
        #[arg(long)]
        agent: Option<String>,
    },
    Ack {
        message: String,
        #[arg(long)]
        agent: Option<String>,
    },
    Instructions {
        #[arg(long)]
        agent: Option<String>,
    },
    Pause {
        agent: String,
    },
    Resume {
        agent: String,
        /// Resume the same saved conversation in its pane with full access.
        #[arg(long)]
        yolo: bool,
    },
}
fn current_agent(a: Option<String>) -> Result<String> {
    let caller = identity::caller()?;
    match (caller.actor()?, a) {
        (Some(caller), Some(requested)) if caller != requested => {
            anyhow::bail!("The requested agent differs from the verified caller")
        }
        (actor, target) => actor
            .or(target)
            .context("Supply --agent to select a registered worker"),
    }
}
#[derive(Subcommand)]
enum RemoteCmd {
    List,
    Add {
        name: String,
        destination: String,
    },
    Remove {
        id: String,
    },
    Install {
        id: String,
        archive: std::path::PathBuf,
    },
}
#[derive(clap::Args)]
struct InitialTabArgs {
    /// Start this agent as the first tab, without an extra shell.
    #[arg(long, value_parser = ["claude", "codex"])]
    agent: Option<String>,
    #[arg(long, requires = "agent", value_parser = ["worker", "coordinator", "reviewer"])]
    role: Option<String>,
    #[arg(long, requires = "agent")]
    complex: bool,
    #[arg(long, requires = "agent")]
    parent: Option<String>,
    /// Launch with full access and no command approval prompts.
    #[arg(long, requires = "agent")]
    yolo: bool,
    /// Name the first terminal or agent tab.
    #[arg(long)]
    tab_name: Option<String>,
}
fn launch_permissions(
    yolo: bool,
    role: &str,
    parent: Option<&str>,
) -> Result<Option<AgentPermissions>> {
    let caller = identity::caller()?;
    caller.actor()?;
    if yolo || role == "coordinator" || parent.is_some() {
        caller.require_full_access()?;
    }
    if role == "coordinator" || parent.is_some() {
        return Ok(None);
    }
    Ok(if yolo {
        Some(AgentPermissions::FullAccess)
    } else {
        caller.permissions
    })
}

impl InitialTabArgs {
    fn into_tab(self) -> Result<Option<InitialTab>> {
        if let Some(provider) = self.agent {
            let role = self.role.unwrap_or_else(|| "worker".into());
            let permissions = launch_permissions(self.yolo, &role, self.parent.as_deref())?;
            Ok(Some(InitialTab::Agent {
                provider,
                role,
                permissions,
                complex: self.complex,
                parent: self.parent,
                name: self.tab_name,
            }))
        } else {
            Ok(self
                .tab_name
                .map(|name| InitialTab::Terminal { name: Some(name) }))
        }
    }
}
#[derive(Subcommand)]
enum WorkspaceCmd {
    /// Rename an existing sidebar workspace or worktree by workspace ID.
    Rename {
        #[arg(long)]
        workspace: String,
        #[arg(long)]
        name: String,
    },
    /// Set a sidebar workspace or worktree tint to a preset, #RRGGBB, or default.
    Tint {
        #[arg(long)]
        workspace: String,
        #[arg(long)]
        color: String,
    },
    List,
    Close {
        #[arg(long)]
        workspace: String,
        #[arg(long)]
        group: bool,
    },
    Create {
        path: String,
        #[arg(long, default_value = "")]
        name: String,
        #[command(flatten)]
        initial: InitialTabArgs,
    },
}
#[derive(Subcommand)]
enum WorktreeCmd {
    List {
        #[arg(long)]
        workspace: String,
    },
    Create {
        #[arg(long)]
        workspace: String,
        #[arg(long)]
        branch: String,
        #[arg(long, default_value = "HEAD")]
        base: String,
        /// Display name in the workspace sidebar.
        #[arg(long, default_value = "")]
        name: String,
        #[arg(long)]
        path: Option<String>,
        #[command(flatten)]
        initial: InitialTabArgs,
    },
    Open {
        path: String,
        #[arg(long)]
        workspace: Option<String>,
    },
    Remove {
        #[arg(long)]
        workspace: String,
        #[arg(long)]
        force: bool,
    },
}
#[derive(Subcommand)]
enum TabCmd {
    /// Rename an existing tab by ID.
    Rename {
        #[arg(long)]
        tab: String,
        #[arg(long)]
        name: String,
    },
    /// Set a tint preset, #RRGGBB, or default to clear.
    Tint {
        #[arg(long)]
        tab: String,
        #[arg(long)]
        color: String,
    },
    New {
        #[arg(long)]
        workspace: String,
    },
}
#[derive(Subcommand)]
enum PaneCmd {
    /// Publish or maintain a hosted preview in the pane header.
    Link {
        #[arg(long, global = true)]
        pane: Option<String>,
        #[command(subcommand)]
        command: LinkCmd,
    },
    List,
    Split {
        #[arg(long)]
        pane: Option<String>,
        #[arg(long,default_value="right",value_parser=["right","down"])]
        direction: String,
    },
    /// Write text to a pane. With --enter, paste the text and press Enter.
    Send {
        #[arg(long)]
        pane: Option<String>,
        #[arg(long)]
        text: String,
        #[arg(long)]
        enter: bool,
    },
    Capture {
        #[arg(long)]
        pane: Option<String>,
    },
    Close {
        #[arg(long)]
        pane: Option<String>,
    },
}
#[derive(Subcommand)]
enum LinkCmd {
    /// Publish a live preview. Without a PID, renew within one hour.
    Add {
        #[arg(long)]
        name: String,
        #[arg(long)]
        url: String,
        #[arg(long)]
        pid: Option<i32>,
        #[arg(long,value_parser=["process","agent"])]
        close: Option<String>,
    },
    List,
    Renew {
        link: String,
    },
    Remove {
        link: String,
    },
    /// Confirm that the requested preview has stopped.
    Closed {
        link: String,
    },
    /// Report that the requested shutdown failed.
    Failed {
        link: String,
    },
}
#[derive(Subcommand)]
enum StatusCmd {
    List,
    /// Replace this pane's task progress, or clear it when the task ends.
    Progress {
        #[arg(long)]
        pane: Option<String>,
        /// A short label and a percentage. Repeat for each step in display order.
        #[arg(long = "step", value_name = "LABEL=PERCENT", value_parser = parse_progress_step, required_unless_present = "clear")]
        steps: Vec<ProgressStep>,
        #[arg(long, conflicts_with = "steps")]
        clear: bool,
    },
    Set {
        #[arg(long)]
        pane: Option<String>,
        #[arg(long)]
        state: String,
    },
}
fn parse_progress_step(value: &str) -> Result<ProgressStep> {
    let (label, percent) = value.rsplit_once('=').context("Use --step 'Label=50'")?;
    let step = ProgressStep {
        label: label.trim().to_owned(),
        percent: percent
            .parse()
            .context("Progress must be a whole percentage between 0 and 100")?,
    };
    ProgressStep::validate(std::slice::from_ref(&step))?;
    Ok(step)
}
#[derive(Subcommand)]
enum SkillCmd {
    Show,
    #[command(hide = true)]
    PreviewWake,
    Context {
        #[arg(long)]
        agent: Option<String>,
        #[arg(long, hide = true)]
        watch_previews: bool,
    },
    Setup {
        #[arg(long, value_parser = ["claude", "codex"])]
        agent: Vec<String>,
        #[arg(long)]
        dry_run: bool,
    },
    Status {
        #[arg(long, value_parser = ["claude", "codex"])]
        agent: Vec<String>,
    },
    Remove {
        #[arg(long, value_parser = ["claude", "codex"])]
        agent: Vec<String>,
        #[arg(long)]
        dry_run: bool,
    },
}
#[derive(Subcommand)]
enum DaemonCmd {
    Info,
    PrepareUpgrade {
        #[arg(long)]
        approved_json: Option<String>,
    },
    AbortUpgrade {
        token: String,
    },
    StopUpgrade {
        token: String,
    },
    CommitUpgrade {
        token: String,
    },
    Status,
    Stop,
    Run,
}
fn target(p: Option<String>) -> Result<String> {
    if let Some(pane) = p {
        return Ok(pane);
    }
    identity::caller()?.pane.context(identity::UNKNOWN)
}
fn preview_hook(input: &serde_json::Value, start: bool) -> Option<Message> {
    use pane_links::LinkAction;
    if input["agent_id"].is_string() {
        return None;
    }
    let session = input["session_id"].as_str()?.to_owned();
    let action = match (start, input["hook_event_name"].as_str()?) {
        (true, "SessionStart") => LinkAction::Watch { session },
        (false, "FileChanged") if input["event"] != "unlink" => LinkAction::Pending {
            session,
            path: input["file_path"].as_str()?.into(),
        },
        _ => return None,
    };
    let caller = identity::query(Some(("claude", input["session_id"].as_str()?)), false).ok()?;
    if caller.session.as_deref() != input["session_id"].as_str() {
        return None;
    }
    call(Request::PaneLinks {
        pane: caller.pane?,
        generation: caller.generation,
        action,
    })
    .ok()
}

fn main() -> std::process::ExitCode {
    jam_log::finish(module_path!(), run())
}

fn run() -> Result<()> {
    let a = Args::parse();
    if a.remote.is_some()
        && matches!(
            a.command,
            Command::Upgrade { .. }
                | Command::InstallCli
                | Command::UpgradeApply { .. }
                | Command::UpgradeRestore { .. }
                | Command::UpgradeRecover { .. }
        )
    {
        anyhow::bail!(
            "Run upgrade on the installation's host. This command does not support --remote"
        );
    }
    #[cfg(target_os = "macos")]
    if let Command::MachineApply { request } = &a.command {
        anyhow::ensure!(a.remote.is_none(), "Server payload must run on its host");
        return server_control::apply_payload(request);
    }
    match &a.command {
        Command::Whoami => {
            anyhow::ensure!(
                a.remote.is_none(),
                "whoami identifies the caller on its own machine"
            );
            let caller = identity::caller()?;
            if a.json {
                println!("{}", serde_json::to_string_pretty(&caller)?);
            } else if caller.kind == identity::Kind::Unknown {
                println!("{}", identity::UNKNOWN);
            } else {
                println!("Machine {}", caller.machine);
                for (label, value) in [
                    ("Workspace", caller.workspace),
                    ("Pane", caller.pane),
                    ("Agent", caller.agent),
                    ("Provider", caller.provider),
                    ("Conversation", caller.session),
                ] {
                    if let Some(value) = value {
                        println!("{label} {value}");
                    }
                }
                if caller.kind == identity::Kind::Operator {
                    println!("Operator");
                }
            }
            return Ok(());
        }
        Command::Foreground { ticket } => return shell::foreground(ticket),
        Command::Upgrade {
            check,
            yes,
            recover,
            cleanup,
            dry_run,
        } => {
            if *cleanup {
                let report = upgrade::retention::cleanup(*dry_run)?;
                if a.json {
                    println!("{}", serde_json::to_string(&report)?);
                } else {
                    println!(
                        "{} obsolete upgrade stage(s) {}",
                        report.stages.len(),
                        if *dry_run {
                            "eligible for cleanup"
                        } else {
                            "retired"
                        }
                    );
                }
                return Ok(());
            }
            return if *recover {
                upgrade::recover_cli(*yes, a.json)
            } else {
                upgrade::cli(*check, *yes, a.json)
            };
        }
        Command::UpgradeRecover { journal } => return upgrade::crash_recovery::recover(journal),
        Command::InstallCli => {
            let path = upgrade::install_cli()?;
            if a.json {
                println!("{}", serde_json::json!({"path":path}));
            } else {
                println!("Installed {}", path.display());
            }
            return Ok(());
        }
        #[cfg(target_os = "linux")]
        Command::UpgradeAppImagePayload => {
            anyhow::ensure!(
                a.remote.is_none(),
                "Verify the AppImage payload on its host"
            );
            println!("{}", upgrade::appimage::verified_payload()?.display());
            return Ok(());
        }
        Command::UpgradeApply { journal } => return upgrade::apply(journal),
        Command::UpgradeRestore {
            journal,
            local_only,
            preserve_intent,
        } => {
            return if *preserve_intent {
                upgrade::restore_preserving_intent(journal)
            } else if *local_only {
                upgrade::restore_local(journal)
            } else {
                upgrade::restore(journal)
            };
        }
        _ => {}
    }
    if let Command::Coordinate(CoordinateCmd::Run { ref agent }) = a.command {
        return coordination::run(agent);
    }
    if let Command::Coordinate(CoordinateCmd::ShellReturn { ref agent, status }) = a.command {
        return coordination::return_to_shell(agent, status);
    }

    if let Command::Skill(command) = &a.command {
        if a.remote.is_some() {
            anyhow::bail!("Run skill setup in a terminal on the target machine");
        }
        match command {
            SkillCmd::Show => print!("{}", include_str!("../../../../skills/jam/SKILL.md")),
            SkillCmd::PreviewWake => {
                if config::agent_enabled("claude") {
                    let input = coordination::read_hook_input();
                    if let Some(Message::PaneLinks(links)) = preview_hook(&input, false)
                        && !links.is_empty()
                    {
                        eprintln!(
                            "Jam has a pending user request to close a hosted preview. Run jam pane link list. For each agent-managed link still marked closing, stop only its original hosting handle, verify shutdown, then run jam pane link closed ID or jam pane link failed ID. This authorizes only preview cleanup."
                        );
                        std::process::exit(2);
                    }
                }
            }
            SkillCmd::Context {
                agent,
                watch_previews,
            } => {
                if !config::agent_enabled(agent.as_deref().unwrap_or("claude")) {
                    return Ok(());
                }
                let input = coordination::read_hook_input();
                let provider = agent.as_deref().unwrap_or("claude");
                // Child lifecycle notifications describe a child thread. Route them
                // through the verified provider process that owns the parent pane.
                let caller = if coordination::is_child_hook(&input) {
                    identity::caller()
                        .ok()
                        .filter(|c| c.provider.as_deref() == Some(provider))
                } else {
                    identity::query(
                        input["session_id"]
                            .as_str()
                            .map(|session| (provider, session)),
                        input["hook_event_name"] == "SessionStart",
                    )
                    .ok()
                };
                let registered = caller
                    .as_ref()
                    .and_then(|c| coordination::hook(&input, provider, c));
                let base = agents::session_context(
                    caller.as_ref().and_then(|c| c.pane.as_deref()),
                    socket().to_str(),
                );
                let base = base.or_else(|| {
                    std::env::var_os("JAM_SOCKET")
                        .and_then(|_| std::env::var_os("JAM_PANE_ID"))
                        .map(|_| {
                            format!(
                                "{} Run jam whoami or jam skill show for details.",
                                identity::UNKNOWN
                            )
                        })
                });
                let text = [base, registered]
                    .into_iter()
                    .flatten()
                    .collect::<Vec<_>>()
                    .join("\n");
                match input["hook_event_name"].as_str() {
                    Some("Stop" | "SubagentStop") => {
                        println!("{}", serde_json::json!({"continue":true}))
                    }
                    Some("UserPromptSubmit") => println!(
                        "{}",
                        serde_json::json!({"hookSpecificOutput":{"hookEventName":"UserPromptSubmit","additionalContext":text}})
                    ),
                    Some("SessionStart")
                        if *watch_previews && agent.as_deref() == Some("claude") =>
                    {
                        let watch = match preview_hook(&input, true) {
                            Some(Message::PreviewWatch(path)) => vec![path],
                            _ => Vec::new(),
                        };
                        println!(
                            "{}",
                            serde_json::json!({"hookSpecificOutput":{"hookEventName":"SessionStart","additionalContext":text,"watchPaths":watch}})
                        );
                    }
                    Some("SessionStart") | None => print!("{text}"),
                    _ => {}
                }
            }
            _ => {
                let (action, agent, dry_run) = match command {
                    SkillCmd::Setup { agent, dry_run } => (agents::Action::Setup, agent, *dry_run),
                    SkillCmd::Remove { agent, dry_run } => {
                        (agents::Action::Remove, agent, *dry_run)
                    }
                    SkillCmd::Status { agent } => (agents::Action::Status, agent, false),
                    _ => unreachable!(),
                };
                let selected: Vec<_> = agent
                    .iter()
                    .map(|name| {
                        if name == "claude" {
                            agents::Agent::Claude
                        } else {
                            agents::Agent::Codex
                        }
                    })
                    .collect();
                let reports = agents::manage(
                    action,
                    &selected,
                    &agents::Locations::environment()?,
                    dry_run,
                )?;
                if a.json {
                    println!("{}", serde_json::to_string_pretty(&reports)?);
                } else {
                    for report in reports {
                        println!(
                            "{}: skill {}, hook {}{}\n  {}\n  {}",
                            report.agent.name(),
                            report.skill,
                            report.hook,
                            if report.changed {
                                if dry_run {
                                    " (would change)"
                                } else {
                                    " (updated)"
                                }
                            } else {
                                ""
                            },
                            report.skill_path.display(),
                            report.hook_path.display()
                        );
                    }
                    if action == agents::Action::Setup {
                        println!(
                            "Start a new agent session. Approve Jam's hook in Codex with /hooks. Claude Code requires a trusted folder."
                        );
                    }
                }
            }
        }
        return Ok(());
    }
    if let Command::Remote(command) = a.command {
        let result = match command {
            RemoteCmd::List => serde_json::to_value(remote::list()?)?,
            RemoteCmd::Add { name, destination } => {
                serde_json::to_value(remote::add(name, destination)?)?
            }
            RemoteCmd::Remove { id } => {
                remote::remove(&id)?;
                serde_json::json!({"ok":true})
            }
            RemoteCmd::Install { id, archive } => {
                remote::install(&id, &archive)?;
                serde_json::json!({"ok":true})
            }
        };
        println!("{}", serde_json::to_string_pretty(&result)?);
        return Ok(());
    }
    struct Disconnect(Option<String>);
    impl Drop for Disconnect {
        fn drop(&mut self) {
            if let Some(id) = &self.0 {
                remote::disconnect(id);
            }
        }
    }
    let mut guard = Disconnect(None);
    let is_local = a.remote.is_none();
    let endpoint = if let Some(name) = a.remote {
        let entry = remote::list()?
            .into_iter()
            .find(|r| r.id == name || r.name == name)
            .context("Remote not found")?;
        guard.0 = Some(entry.id.clone());
        remote::connect(&entry.id)?
    } else {
        socket()
    };
    let target = |pane: Option<String>| {
        anyhow::ensure!(
            is_local || pane.is_some(),
            "Supply --pane for a remote command"
        );
        target(pane)
    };
    if !is_local
        && matches!(&a.command, Command::Coordinate(cmd) if !matches!(cmd, CoordinateCmd::Models{..}|CoordinateCmd::List{..}))
        || !is_local
            && matches!(&a.command,Command::Workspace(WorkspaceCmd::Create{initial,..})|Command::Worktree(WorktreeCmd::Create{initial,..}) if initial.agent.is_some())
    {
        anyhow::ensure!(
            identity::caller()?.kind == identity::Kind::Operator,
            "Run this agent action on the destination machine so Jam can verify its caller"
        );
    }
    let r = match a.command {
        Command::Whoami => unreachable!(),
        Command::Task(cmd) => return task::run(cmd, &endpoint, guard.0.as_deref(), a.json),
        Command::Coordinate(CoordinateCmd::Models { provider, refresh }) => {
            Request::AgentModels { provider, refresh }
        }
        Command::Coordinate(cmd) => {
            use CoordinateCmd::*;
            let supports_peer_handoff = matches!(cmd, Assign { .. } | Result { .. } | Send { .. });
            let mut value = match cmd {
                Run { .. } | ShellReturn { .. } | Models { .. } => unreachable!(),
                List { all } => serde_json::json!({"action":"list","include_archived":all}),
                Start {
                    workspace,
                    provider,
                    role,
                    parent,
                    yolo,
                    complex,
                    tab_name,
                } => {
                    let permissions = launch_permissions(yolo, &role, parent.as_deref())?;
                    serde_json::json!({"action":"start","workspace":workspace,"provider":provider,"role":role,"parent":parent,"complex":complex,"tab_name":tab_name,"permissions":permissions})
                }
                Task {
                    owner,
                    objective,
                    review_of,
                    review,
                } => {
                    let mut value = serde_json::json!({"action":"task","owner":owner,"objective":objective,"review_of":review_of});
                    if let Some(policy) = review {
                        value["review_policy"] = serde_json::json!(policy);
                    }
                    value
                }
                ReviewPolicy {
                    task,
                    agent,
                    policy,
                } => {
                    serde_json::json!({"action":"review_policy","agent":current_agent(agent)?,"task":task,"review_policy":policy})
                }
                Assign { task, agent } => {
                    serde_json::json!({"action":"assign","task":task,"agent":agent})
                }
                Result { task, agent, text } => {
                    serde_json::json!({"action":"result","task":task,"agent":current_agent(agent)?,"text":text})
                }
                Complete { task, agent, text } => {
                    serde_json::json!({"action":"complete","task":task,"agent":current_agent(agent)?,"text":text})
                }
                Cancel { task, agent } => {
                    serde_json::json!({"action":"cancel","task":task,"agent":current_agent(agent)?})
                }
                Send { to, agent, text } => {
                    serde_json::json!({"action":"send","to":to,"agent":current_agent(agent)?,"text":text})
                }
                Inbox { agent } => {
                    serde_json::json!({"action":"inbox","agent":current_agent(agent)?})
                }
                Ack { message, agent } => {
                    serde_json::json!({"action":"ack","message":message,"agent":current_agent(agent)?})
                }
                Instructions { agent } => {
                    serde_json::json!({"action":"instructions","agent":current_agent(agent)?})
                }
                Pause { agent } => serde_json::json!({"action":"pause","agent":agent}),
                Resume { agent, yolo } => {
                    let mut request = serde_json::json!({"action":"resume","agent":agent});
                    if yolo {
                        if !matches!(call_at(&endpoint, Request::Capabilities)?, Message::Capabilities(c) if c.iter().any(|s| s == "agent_permission_restart"))
                        {
                            anyhow::bail!(
                                "Update the destination Jam daemon before resuming with --yolo"
                            );
                        }
                        request["yolo"] = true.into();
                        request["caller"] = identity::caller()?.actor()?.into();
                    }
                    request
                }
            };
            if supports_peer_handoff
                && guard.0.is_none()
                && std::env::var_os("CLAUDE_CODE_MESSAGING_SOCKET").is_some()
                && let Ok(sender) = current_agent(None)
            {
                value["peer_sender"] = serde_json::json!(sender);
            }
            value["operation"] = serde_json::json!(id());
            Request::Coordination(value)
        }
        #[cfg(target_os = "macos")]
        Command::MachineApply { .. } => unreachable!(),
        Command::Remote(_) => unreachable!(),
        Command::Workspace(WorkspaceCmd::Rename { workspace, name }) => {
            Request::RenameWorkspace { workspace, name }
        }
        Command::Workspace(WorkspaceCmd::Tint { workspace, color }) => {
            Request::TintWorkspace { workspace, color }
        }
        Command::Workspace(WorkspaceCmd::Close { workspace, group }) => {
            Request::WorkspaceClose { workspace, group }
        }
        Command::Worktree(command) => match command {
            WorktreeCmd::List { workspace } => Request::Worktrees { workspace },
            WorktreeCmd::Create {
                workspace,
                branch,
                base,
                name,
                path,
                initial,
            } => match initial.into_tab()? {
                Some(tab) => Request::CreateWorkspaceWithTab {
                    location: WorkspaceLocation::Worktree {
                        workspace,
                        branch,
                        base,
                        name,
                        path,
                    },
                    tab,
                },
                None => Request::WorktreeCreate {
                    branch_mode: None,
                    workspace,
                    branch,
                    base,
                    name,
                    path,
                },
            },
            WorktreeCmd::Open { path, workspace } => Request::WorktreeOpen {
                path,
                workspace: match workspace {
                    None if is_local => identity::caller()?.workspace,
                    value => value,
                },
            },
            WorktreeCmd::Remove { workspace, force } => {
                Request::WorktreeRemove { workspace, force }
            }
        },
        Command::Workspace(WorkspaceCmd::List)
        | Command::Pane(PaneCmd::List)
        | Command::Status(StatusCmd::List)
        | Command::Daemon(DaemonCmd::Status) => Request::State,
        Command::Workspace(WorkspaceCmd::Create {
            path,
            name,
            initial,
        }) => match initial.into_tab()? {
            Some(tab) => Request::CreateWorkspaceWithTab {
                location: WorkspaceLocation::Directory { path, name },
                tab,
            },
            None => Request::CreateWorkspace { path, name },
        },
        Command::Tab(TabCmd::Rename { tab, name }) => Request::RenameTab { tab, name },
        Command::Tab(TabCmd::Tint { tab, color }) => Request::TintTab { tab, color },
        Command::Tab(TabCmd::New { workspace }) => Request::NewTab { workspace },
        Command::Pane(PaneCmd::Link { pane, command }) => {
            use jam_core::pane_links::{CloseMethod, LinkAction};
            let pane = target(pane)?;
            let generation = if is_local {
                let caller = identity::caller()?;
                caller
                    .generation
                    .filter(|_| caller.pane.as_ref() == Some(&pane))
            } else {
                None
            };
            let action = match command {
                LinkCmd::Add {
                    name,
                    url,
                    pid,
                    close,
                } => LinkAction::Add {
                    name,
                    url,
                    pid,
                    close: close.map(|c| {
                        if c == "process" {
                            CloseMethod::Process
                        } else {
                            CloseMethod::Agent
                        }
                    }),
                },
                LinkCmd::List => LinkAction::List,
                LinkCmd::Renew { link } => LinkAction::Renew { link },
                LinkCmd::Remove { link } => LinkAction::Remove { link },
                LinkCmd::Closed { link } => LinkAction::Closed { link },
                LinkCmd::Failed { link } => LinkAction::Failed { link },
            };
            Request::PaneLinks {
                pane,
                generation,
                action,
            }
        }
        Command::Pane(PaneCmd::Split { pane, direction }) => Request::Split {
            pane: target(pane)?,
            vertical: direction == "down",
        },
        Command::Pane(PaneCmd::Send { pane, text, enter }) => {
            let pane = target(pane)?;
            if enter {
                let reply = input::submit_at(&endpoint, pane, text)?;
                println!("{}", serde_json::to_string_pretty(&reply)?);
                return Ok(());
            }
            Request::Send {
                pane,
                data: text.into_bytes(),
            }
        }
        Command::Pane(PaneCmd::Capture { pane }) => Request::Capture {
            pane: target(pane)?,
        },
        Command::Pane(PaneCmd::Close { pane }) => Request::Close {
            pane: target(pane)?,
        },
        Command::Status(StatusCmd::Progress { pane, steps, .. }) => {
            ProgressStep::validate(&steps)?;
            Request::TaskProgress {
                pane: target(pane)?,
                steps,
            }
        }
        Command::Status(StatusCmd::Set { pane, state }) => Request::Status {
            pane: target(pane)?,
            state,
        },
        Command::Daemon(DaemonCmd::Stop) => {
            let reply = if guard.0.is_none() {
                stop_local_at(&endpoint)?
            } else {
                stop_at(&endpoint)?
            };
            println!("{}", serde_json::to_string(&reply)?);
            return Ok(());
        }
        Command::Daemon(DaemonCmd::Info) => Request::HostInfo,
        Command::Daemon(DaemonCmd::PrepareUpgrade { approved_json }) => {
            if let Some(json) = approved_json {
                let request: Request = serde_json::from_str(&json)?;
                anyhow::ensure!(
                    matches!(request, Request::PrepareUpgradeApproved { .. }),
                    "Invalid approved upgrade request"
                );
                request
            } else {
                Request::PrepareUpgrade
            }
        }
        Command::Daemon(DaemonCmd::AbortUpgrade { token }) => Request::AbortUpgrade { token },
        Command::Daemon(DaemonCmd::StopUpgrade { token }) => Request::StopUpgrade { token },
        Command::Daemon(DaemonCmd::CommitUpgrade { token }) => Request::CommitUpgrade { token },
        Command::Daemon(DaemonCmd::Run) => {
            if guard.0.is_some() {
                anyhow::bail!("Use remote setup to start a remote daemon");
            }
            return jam_core::server::serve();
        }
        Command::Skill(_)
        | Command::Foreground { .. }
        | Command::Upgrade { .. }
        | Command::InstallCli
        | Command::UpgradeApply { .. }
        | Command::UpgradeRestore { .. }
        | Command::UpgradeRecover { .. } => unreachable!(),
        #[cfg(target_os = "linux")]
        Command::UpgradeAppImagePayload => unreachable!(),
    };
    let needs_models = match &r {
        Request::AgentModels { .. } => true,
        Request::Coordination(v) => v["role"] == "reviewer" || v["complex"] == true,
        Request::CreateWorkspaceWithTab {
            tab: InitialTab::Agent { role, complex, .. },
            ..
        } => role == "reviewer" || *complex,
        _ => false,
    };
    if needs_models {
        let supported = matches!(call_at(&endpoint, Request::Capabilities)?, Message::Capabilities(c) if c.iter().any(|v| v == "coordination_models"));
        if !supported {
            anyhow::bail!(
                "Update this machine's server to use coordination models and reviewer roles"
            );
        }
    }
    let permissions_requested = matches!(
        &r,
        Request::CreateWorkspaceWithTab {
            tab: InitialTab::Agent {
                permissions: Some(_),
                ..
            },
            ..
        }
    ) || matches!(&r, Request::Coordination(v) if !v["permissions"].is_null());
    if matches!(
        &r,
        Request::RenameWorkspace { .. } | Request::TintWorkspace { .. }
    ) && !matches!(call_at(&endpoint, Request::Capabilities)?, Message::Capabilities(c) if c.iter().any(|v| v == "workspace_appearance"))
    {
        anyhow::bail!("Update this machine's Jam server to rename or tint a workspace by ID");
    }
    if matches!(&r, Request::RenameTab { .. } | Request::TintTab { .. })
        && !matches!(call_at(&endpoint, Request::Capabilities)?, Message::Capabilities(c) if c.iter().any(|v| v == "tab_appearance"))
    {
        anyhow::bail!("Update this machine's Jam server to rename or tint a tab by ID");
    }
    if matches!(&r, Request::PaneLinks { .. })
        && !matches!(call_at(&endpoint,Request::Capabilities)?,Message::Capabilities(c) if c.iter().any(|v|v=="pane_links"))
    {
        anyhow::bail!("Update this machine's Jam server to publish preview links");
    }
    if matches!(&r, Request::TaskProgress { .. })
        && !matches!(call_at(&endpoint, Request::Capabilities)?, Message::Capabilities(c) if c.iter().any(|v| v == "task_progress"))
    {
        anyhow::bail!("Update this machine's Jam server to report task progress");
    }
    if matches!(&r, Request::Coordination(v) if v.get("review_policy").is_some())
        && !matches!(call_at(&endpoint, Request::Capabilities)?, Message::Capabilities(c) if c.iter().any(|v| v == "task_review_policy"))
    {
        anyhow::bail!("Update this machine's Jam server to choose a task review policy");
    }
    if permissions_requested
        && !matches!(call_at(&endpoint, Request::Capabilities)?, Message::Capabilities(c) if c.iter().any(|v| v == "agent_launch_permissions"))
    {
        anyhow::bail!("Update the destination Jam server to apply the requested agent permissions");
    }
    if matches!(&r, Request::CreateWorkspaceWithTab { .. }) {
        let Message::Capabilities(capabilities) = call_at(&endpoint, Request::Capabilities)? else {
            anyhow::bail!("Update this machine's daemon to create a workspace with its first tab");
        };
        if !capabilities.iter().any(|c| c == "workspace_initial_tab") {
            anyhow::bail!("Update this machine's daemon to create a workspace with its first tab");
        }
    }
    if matches!(
        &r,
        Request::WorktreeCreate { .. }
            | Request::WorktreeOpen {
                workspace: Some(_),
                ..
            }
    ) {
        let Message::Capabilities(capabilities) = call_at(&endpoint, Request::Capabilities)? else {
            anyhow::bail!("Daemon does not support workspace worktrees. Update it first");
        };
        if !capabilities
            .iter()
            .any(|capability| capability == "workspace_containers")
        {
            anyhow::bail!("Update this machine's daemon to use workspace worktrees");
        }
    }
    let mut reply = call_at(&endpoint, r)?;
    while let Message::Operation {
        id, done: false, ..
    } = &reply
    {
        std::thread::sleep(std::time::Duration::from_millis(100));
        reply = call_at(&endpoint, Request::Operation { id: id.clone() })?;
    }
    if let Message::Operation {
        error: Some(error), ..
    } = &reply
    {
        anyhow::bail!("{error}")
    }

    if !a.json
        && let Message::Capture(text) = reply
    {
        print!("{text}");
        return Ok(());
    }
    println!("{}", serde_json::to_string_pretty(&reply)?);
    Ok(())
}
