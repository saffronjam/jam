//! Serialize local workspace actions and input outside the GTK main loop.
use anyhow::{Context, Result, bail};
use jam_core::{Message, Request, State, Workspace, call, input, socket};
use std::{
    cell::{Cell, RefCell},
    path::{Path, PathBuf},
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, SyncSender},
    },
};

#[derive(Clone, PartialEq)]
pub enum Selection {
    Keep,
    Workspace(String),
    Tab(String),
    Pane(String),
}

pub enum Event {
    Layout(String, Box<State>, Selection),
    Error(String),
    StartFailed(String),
    CreateFailed(String),
}

pub struct DragReply {
    pub layout: Option<State>,
    pub error: Option<String>,
}

enum Action {
    Drag {
        endpoint: String,
        request: Request,
        reply: futures_channel::oneshot::Sender<DragReply>,
    },
    RetryStart,
    Request(Request),
    Restart {
        pane: String,
        agent: Option<String>,
        reply: futures_channel::oneshot::Sender<Result<State>>,
    },
    Paste {
        pane: String,
        agent_key: Option<(Request, futures_channel::oneshot::Sender<()>)>,
        content: Receiver<Result<Option<crate::clipboard::Content>>>,
    },
}

#[derive(Clone)]
pub struct Session {
    requests: SyncSender<Action>,
    local_server_restarting: Arc<AtomicBool>,
    pub config: Rc<RefCell<jam_core::config::Config>>,
    pub theme: Rc<Cell<crate::theme::Theme>>,
}

impl Session {
    pub fn open(
        directory: Option<PathBuf>,
        daemon: PathBuf,
    ) -> (Self, futures_channel::mpsc::UnboundedReceiver<Event>) {
        let (tx, requests) = mpsc::sync_channel(1024);
        let (events, rx) = futures_channel::mpsc::unbounded();
        let config = jam_core::config::load().unwrap_or_else(|error| {
            let _ =
                events.unbounded_send(Event::Error(format!("Could not load settings: {error}")));
            jam_core::config::Config::default()
        });
        let host_settings: jam_core::config::HostSettings = config.clone().into();
        let local_server_restarting = Arc::new(AtomicBool::new(false));
        let restarting = Arc::clone(&local_server_restarting);
        std::thread::spawn(move || {
            let run = || -> Result<()> {
                loop {
                    match start_session(&daemon, directory.as_deref(), &host_settings) {
                        Ok(initial) => {
                            events.unbounded_send(initial)?;
                            break;
                        }
                        Err(error) => {
                            let warning = format!("Could not open the local session.\n{error:#}");
                            // Log the failed attempt once. Redisplaying Retry isn't a new attempt.
                            jam_log::warn!("{warning}");
                            if !wait_for_retry(&requests, || {
                                events.unbounded_send(Event::StartFailed(warning.clone()))?;
                                Ok(())
                            })? {
                                return Ok(());
                            }
                        }
                    }
                }
                let mut consumed_key = None::<(String, u32)>;
                for action in requests {
                    let local_observation = match &action {
                        Action::Request(Request::State) => true,
                        Action::Request(
                            Request::FocusPane { pane } | Request::Acknowledge { pane },
                        ) => jam_client::endpoint::of(pane).is_empty(),
                        _ => false,
                    };
                    if local_observation && restarting.load(Ordering::Acquire) {
                        continue;
                    }
                    let creating = matches!(
                        &action,
                        Action::Request(
                            Request::NewTab { .. }
                                | Request::NewPane { .. }
                                | Request::Split { .. }
                        )
                    );
                    let result = match action {
                        Action::RetryStart => continue,
                        Action::Drag {
                            endpoint,
                            request,
                            reply,
                        } => {
                            let call = |request| {
                                jam_client::endpoint::call(&endpoint, request).and_then(state)
                            };
                            let result = match call(request) {
                                Ok(layout) => DragReply {
                                    layout: Some(layout),
                                    error: None,
                                },
                                Err(error) => DragReply {
                                    layout: call(Request::State).ok(),
                                    error: Some(format!("{error:#}")),
                                },
                            };
                            let _ = reply.send(result);
                            continue;
                        }
                        Action::Restart { pane, agent, reply } => {
                            let _ = reply.send(restart(&pane, agent));
                            continue;
                        }
                        Action::Request(request) => {
                            if let Request::Key {
                                pane, key, release, ..
                            } = &request
                                && consumed_key
                                    .as_ref()
                                    .is_some_and(|(id, code)| id == pane && code == key)
                            {
                                consumed_key = None;
                                if *release {
                                    continue;
                                }
                            }
                            dispatch(request)
                        }
                        Action::Paste {
                            pane,
                            agent_key,
                            content,
                        } => (|| {
                            if let Some((key_down, read)) = agent_key {
                                // A shell may have reported or cleared its agent identity since
                                // the sidebar's last poll. Resolve Ctrl-V on the ordered input worker.
                                let endpoint = jam_client::endpoint::of(&pane);
                                let layout =
                                    state(jam_client::endpoint::call(endpoint, Request::State)?)?;
                                if !layout.panes.iter().any(|p| {
                                    p.id == pane
                                        && (p.agent_provider.is_some() || p.agent_role.is_some())
                                }) {
                                    consumed_key = None;
                                    return dispatch(key_down);
                                }
                                if let Request::Key { key, .. } = key_down {
                                    consumed_key = Some((pane.clone(), key));
                                }
                                let _ = read.send(());
                            }
                            if let Some(content) = content
                                .recv_timeout(std::time::Duration::from_secs(5))
                                .context("Clipboard read timed out or was cancelled")??
                            {
                                crate::clipboard::paste(pane, content)?;
                            }
                            Ok(None)
                        })(),
                    };
                    let event = match result {
                        Ok(Some(event)) => event,
                        Ok(None) => continue,
                        // A file or focus notification can start just before the old socket closes.
                        Err(_) if local_observation && restarting.load(Ordering::Acquire) => {
                            continue;
                        }
                        Err(e) if creating => Event::CreateFailed(format!("{e:#}")),
                        Err(e) => Event::Error(format!("{e:#}")),
                    };
                    if events.unbounded_send(event).is_err() {
                        break;
                    }
                }
                Ok(())
            };
            if let Err(error) = run() {
                let _ = events.unbounded_send(Event::Error(format!("{error:#}")));
            }
        });
        (
            Self {
                requests: tx,
                local_server_restarting,
                config: Rc::new(RefCell::new(config)),
                theme: Rc::new(Cell::new(crate::settings::saved_theme())),
            },
            rx,
        )
    }

    pub fn retry_start(&self) -> Result<()> {
        self.enqueue(Action::RetryStart)
    }

    pub fn local_server_restarting(&self) -> bool {
        self.local_server_restarting.load(Ordering::Acquire)
    }

    pub fn set_local_server_restarting(&self, restarting: bool) {
        self.local_server_restarting
            .store(restarting, Ordering::Release);
    }

    pub fn send(&self, request: Request) -> Result<()> {
        self.enqueue(Action::Request(request))
    }

    pub fn drag(
        &self,
        endpoint: String,
        request: Request,
    ) -> Result<futures_channel::oneshot::Receiver<DragReply>> {
        let (reply, result) = futures_channel::oneshot::channel();
        self.enqueue(Action::Drag {
            endpoint,
            request,
            reply,
        })?;
        Ok(result)
    }

    pub fn restart(
        &self,
        pane: &str,
        agent: Option<String>,
    ) -> Result<futures_channel::oneshot::Receiver<Result<State>>> {
        let (reply, result) = futures_channel::oneshot::channel();
        self.enqueue(Action::Restart {
            pane: pane.into(),
            agent,
            reply,
        })?;
        Ok(result)
    }

    pub fn paste(
        &self,
        pane: String,
        clipboard: gtk::gdk::Clipboard,
        fallback: Option<Request>,
    ) -> Result<()> {
        // Reserve the input position before asking the Wayland owner for text.
        // A Return typed during the transfer must reach the PTY after the paste.
        let (tx, rx) = mpsc::channel();
        let (read, ready) = futures_channel::oneshot::channel();
        // An explicit paste starts reading the current selection immediately.
        // For Ctrl-V, let the worker request the image only after identifying the pane.
        let agent_key = match fallback {
            Some(key) => Some((key, read)),
            None => {
                let _ = read.send(());
                None
            }
        };
        self.enqueue(Action::Paste {
            pane,
            agent_key,
            content: rx,
        })?;
        gtk::glib::spawn_future_local(async move {
            if ready.await.is_ok() {
                let _ = tx.send(crate::clipboard::read(clipboard).await);
            }
        });
        Ok(())
    }

    fn enqueue(&self, action: Action) -> Result<()> {
        self.requests
            .try_send(action)
            .map_err(|e| anyhow::anyhow!("Could not deliver terminal action: {e}"))
    }
}

// Discard input addressed to the failed session. Only deliberate actions should
// bring the Retry card back after dismissal, and only Retry can reconnect.
fn wait_for_retry(
    requests: &Receiver<Action>,
    mut show: impl FnMut() -> Result<()>,
) -> Result<bool> {
    show()?;
    for action in requests {
        match action {
            Action::RetryStart => return Ok(true),
            Action::Request(
                Request::State
                | Request::FocusPane { .. }
                | Request::Acknowledge { .. }
                | Request::Mouse { .. }
                | Request::Key { release: true, .. },
            ) => continue,
            _ => show()?,
        }
    }
    Ok(false)
}

#[test]
fn tint_after_startup_failure_redisplays_retry_without_reconnecting() {
    let (tx, requests) = mpsc::channel();
    for request in [
        Request::State,
        Request::FocusPane { pane: "p".into() },
        Request::Acknowledge { pane: "p".into() },
        Request::TintWorkspace {
            workspace: "w".into(),
            color: "#EAA45D".into(),
        },
    ] {
        tx.send(Action::Request(request)).unwrap();
    }
    drop(tx);
    let mut cards = 0;
    let retry = wait_for_retry(&requests, || {
        cards += 1;
        Ok(())
    })
    .unwrap();
    assert!(!retry);
    assert_eq!(cards, 2, "only startup and tint should request the card");
}

fn state(reply: Message) -> Result<State> {
    match reply {
        Message::State(s) => Ok(s),
        Message::Error(e) => bail!("{e}"),
        _ => bail!("Expected workspace state from jamd"),
    }
}

pub(super) fn local_layout() -> Result<State> {
    state(call(Request::State)?)
}

fn restart(pane: &str, agent: Option<String>) -> Result<State> {
    use jam_client::endpoint;
    let host = endpoint::of(pane);
    if let Some(agent) = agent {
        let request = Request::Coordination(serde_json::json!({"action":"resume", "agent":agent}));
        match endpoint::call(host, request)? {
            Message::Coordination(_) => state(endpoint::call(host, Request::State)?),
            Message::Error(e) => bail!("{e}"),
            _ => bail!("Unexpected response from the coordinator"),
        }
    } else {
        state(endpoint::call(
            host,
            Request::Restart { pane: pane.into() },
        )?)
    }
}

fn start_session(
    daemon: &Path,
    directory: Option<&Path>,
    settings: &jam_core::config::HostSettings,
) -> Result<Event> {
    jam_core::server_control::start_desktop(daemon)?;
    if let Message::HostInfo { incarnation, .. } = call(Request::HostInfo)? {
        input::observe_server(&socket(), &incarnation);
    }
    call(Request::Configure {
        settings: settings.clone(),
    })?;
    match directory {
        Some(path) => open_workspace(path),
        None => Ok(Event::Layout(
            String::new(),
            Box::new(local_layout()?),
            Selection::Keep,
        )),
    }
}

fn open_workspace(directory: &Path) -> Result<Event> {
    let at_directory = |w: &Workspace| {
        Path::new(&w.path) == directory
            || std::fs::canonicalize(&w.path).is_ok_and(|p| p == directory)
    };
    let mut layout = local_layout()?;
    if !layout.workspaces.iter().any(at_directory) {
        let path = directory
            .to_str()
            .context("Workspace path must be UTF-8")?
            .into();
        layout = state(call(Request::CreateWorkspace {
            path,
            name: String::new(),
        })?)?;
    }
    let id = layout
        .workspaces
        .iter()
        .find(|w| at_directory(w))
        .context("Could not open the launch directory")?
        .id
        .clone();
    Ok(Event::Layout(
        String::new(),
        Box::new(layout),
        Selection::Workspace(id),
    ))
}

fn dispatch(request: Request) -> Result<Option<Event>> {
    use jam_client::endpoint;
    let host = match &request {
        Request::ReorderWorkspaces { workspaces } => workspaces
            .first()
            .map(|id| endpoint::of(id))
            .unwrap_or_default()
            .into(),
        Request::Key { pane, .. }
        | Request::Send { pane, .. }
        | Request::Paste { pane, .. }
        | Request::Submit { pane, .. }
        | Request::Mouse { pane, .. }
        | Request::FocusPane { pane }
        | Request::Acknowledge { pane } => endpoint::of(pane).to_owned(),
        _ => {
            jam_core::remote::request_endpoint(&serde_json::to_value(&request)?).unwrap_or_default()
        }
    };
    match &request {
        Request::Key { .. }
        | Request::Send { .. }
        | Request::Paste { .. }
        | Request::Submit { .. }
        | Request::Mouse { .. } => {
            endpoint::call(&host, request)?;
            return Ok(None);
        }
        Request::Acknowledge { .. } => {
            // Selection can outlive the terminal. A background acknowledgement
            // has no user action to retry when the pane closes in transit.
            if let Err(error) = endpoint::call(&host, request) {
                crate::debug(format_args!("Could not acknowledge pane activity: {error}"));
            }
            return Ok(None);
        }
        Request::PaneLinks { .. } => {
            endpoint::call(&host, request)?;
            let layout = state(endpoint::call(&host, Request::State)?)?;
            return Ok(Some(Event::Layout(host, Box::new(layout), Selection::Keep)));
        }
        Request::Configure { .. } => {
            endpoint::call(&host, request)?;
            return Ok(None);
        }
        Request::FocusPane { pane } => {
            let pane = pane.clone();
            match endpoint::call(&host, request) {
                Ok(_) => jam_client::observed_focus(&pane),
                // A close on this or another client can retire the pane before GTK's focus report arrives.
                Err(error) if error.to_string() == "pane missing" => (),
                Err(error) => return Err(error),
            }
            return Ok(None);
        }
        _ => {}
    }
    let layout = state(endpoint::call(&host, request.clone())?)?;
    let selection = match request {
        Request::MovePane { pane, .. } => Selection::Pane(pane),
        Request::NewPane { tab } | Request::MoveTab { tab, .. } => Selection::Tab(tab),
        Request::NewTab { workspace } => {
            let tab = layout
                .workspaces
                .iter()
                .find(|w| w.id == workspace)
                .and_then(|w| w.tabs.last())
                .context("New tab missing from workspace")?;
            Selection::Tab(tab.id.clone())
        }
        Request::EditPreviewFile { pane, .. } => {
            let tab = layout
                .panes
                .iter()
                .find(|p| p.id == pane)
                .and_then(|p| layout.workspaces.iter().find(|w| w.id == p.workspace))
                .and_then(|w| w.tabs.last())
                .context("Editor tab missing")?;
            Selection::Tab(tab.id.clone())
        }
        Request::Split { pane, .. } => {
            let tab = layout
                .workspaces
                .iter()
                .flat_map(|w| &w.tabs)
                .find(|t| t.root.contains(&pane))
                .context("Split terminal missing")?;
            let mut ids = Vec::new();
            tab.root.ids(&mut ids);
            let new = ids
                .windows(2)
                .find(|pair| pair[0] == pane)
                .context("New split terminal missing")?;
            Selection::Pane(new[1].clone())
        }
        Request::CreateWorkspace { path, .. } => Selection::Workspace(
            layout
                .workspaces
                .iter()
                .find(|w| w.path == path)
                .context("Opened workspace missing")?
                .id
                .clone(),
        ),
        Request::NewWorkspace { .. } => Selection::Workspace(
            layout
                .workspaces
                .last()
                .context("New workspace missing")?
                .id
                .clone(),
        ),
        _ => Selection::Keep,
    };
    Ok(Some(Event::Layout(host, Box::new(layout), selection)))
}
