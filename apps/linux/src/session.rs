//! Serialize local workspace actions and input outside the GTK main loop.
use anyhow::{Context, Result, bail};
use jam_core::{Message, Request, State, Workspace, call, input, socket};
use std::{
    cell::{Cell, RefCell},
    path::{Path, PathBuf},
    rc::Rc,
    sync::mpsc::{self, Receiver, SyncSender},
};

#[derive(Clone)]
pub enum Selection {
    Keep,
    Workspace(String),
    Tab(String),
    Pane(String),
}

pub enum Event {
    Layout(String, Box<State>, Selection),
    Error(String),
    CreateFailed(String),
    ReorderFailed(String),
}

#[expect(
    clippy::large_enum_variant,
    reason = "The bounded input queue keeps requests inline to avoid allocating on every keystroke"
)]
enum Action {
    Request(Request),
    Paste {
        pane: String,
        agent_key: Option<(Request, futures_channel::oneshot::Sender<()>)>,
        content: Receiver<Result<Option<crate::clipboard::Content>>>,
    },
}

#[derive(Clone)]
pub struct Session {
    requests: SyncSender<Action>,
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
        let host_settings = config.clone().into();
        std::thread::spawn(move || {
            let run = || -> Result<()> {
                jam_client::start(&daemon)?;
                if let Message::HostInfo { incarnation, .. } = call(Request::HostInfo)? {
                    input::observe_server(&socket(), &incarnation);
                }
                call(Request::Configure {
                    settings: host_settings,
                })?;
                let initial = match directory {
                    Some(ref path) => open_workspace(path)?,
                    None => Event::Layout(
                        String::new(),
                        Box::new(state(call(Request::State)?)?),
                        Selection::Keep,
                    ),
                };
                events.unbounded_send(initial)?;
                let mut consumed_key = None::<(String, u32)>;
                for action in requests {
                    let creating = matches!(
                        &action,
                        Action::Request(Request::NewTab { .. } | Request::Split { .. })
                    );
                    let reordering =
                        matches!(&action, Action::Request(Request::ReorderWorkspaces { .. }));
                    let result = match action {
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
                        Err(e) if reordering => Event::ReorderFailed(format!("{e:#}")),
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
                config: Rc::new(RefCell::new(config)),
                theme: Rc::new(Cell::new(crate::settings::saved_theme())),
            },
            rx,
        )
    }

    pub fn send(&self, request: Request) -> Result<()> {
        self.enqueue(Action::Request(request))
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

fn state(reply: Message) -> Result<State> {
    match reply {
        Message::State(s) => Ok(s),
        Message::Error(e) => bail!("{e}"),
        _ => bail!("Expected workspace state from jamd"),
    }
}

fn open_workspace(directory: &Path) -> Result<Event> {
    let at_directory = |w: &Workspace| {
        Path::new(&w.path) == directory
            || std::fs::canonicalize(&w.path).is_ok_and(|p| p == directory)
    };
    let mut layout = state(call(Request::State)?)?;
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
        | Request::Mouse { .. } => {
            endpoint::call(&host, request)?;
            return Ok(None);
        }
        Request::Acknowledge { .. } => {
            // Selection can outlive the terminal. A background acknowledgement
            // has no user action to retry when the pane closes in transit.
            if let Err(error) = endpoint::call(&host, request) {
                gtk::glib::g_debug!("Jam", "Could not acknowledge pane activity: {error}");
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
            endpoint::call(&host, request)?;
            jam_client::observed_focus(&pane);
            return Ok(None);
        }
        _ => {}
    }
    let layout = state(endpoint::call(&host, request.clone())?)?;
    let selection = match request {
        Request::MovePane { pane, .. } => Selection::Pane(pane),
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
