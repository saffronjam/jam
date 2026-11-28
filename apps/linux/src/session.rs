//! Serialize local workspace actions and input outside the GTK main loop.
use anyhow::{Context, Result, bail};
use jam_core::{Message, Request, State, Workspace, call, input, socket};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    rc::Rc,
    sync::mpsc::{self, Receiver, SyncSender},
};

pub enum Event {
    Layout(Box<Workspace>, Option<String>),
    Error(String),
}

#[derive(Clone)]
pub struct Session {
    requests: SyncSender<Request>,
    pub bindings: Rc<BTreeMap<String, Vec<String>>>,
}

impl Session {
    pub fn open(directory: PathBuf, daemon: PathBuf) -> (Self, Receiver<Event>) {
        let (tx, requests) = mpsc::sync_channel(1024);
        let (events, rx) = mpsc::channel();
        let config = jam_core::config::load().unwrap_or_else(|error| {
            let _ = events.send(Event::Error(format!("Could not load shortcuts: {error}")));
            jam_core::config::Config::default()
        });
        std::thread::spawn(move || {
            let run = || -> Result<()> {
                jam_client::start(&daemon)?;
                if let Message::HostInfo { incarnation, .. } = call(Request::HostInfo)? {
                    input::observe_server(&socket(), &incarnation);
                }
                let workspace = open_workspace(&directory)?;
                let id = workspace.id.clone();
                events.send(Event::Layout(Box::new(workspace), None))?;
                for request in requests {
                    let result = dispatch(request, &id);
                    let event = match result {
                        Ok(Some(event)) => event,
                        Ok(None) => continue,
                        Err(e) => Event::Error(format!("{e:#}")),
                    };
                    if events.send(event).is_err() {
                        break;
                    }
                }
                Ok(())
            };
            if let Err(error) = run() {
                let _ = events.send(Event::Error(format!("{error:#}")));
            }
        });
        (
            Self {
                requests: tx,
                bindings: Rc::new(config.bindings),
            },
            rx,
        )
    }

    pub fn send(&self, request: Request) -> Result<()> {
        self.requests
            .try_send(request)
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

fn open_workspace(directory: &Path) -> Result<Workspace> {
    let at_directory = |w: &Workspace| {
        Path::new(&w.path) == directory
            || std::fs::canonicalize(&w.path).is_ok_and(|p| p == directory)
    };
    if let Some(w) = state(call(Request::State)?)?
        .workspaces
        .into_iter()
        .find(at_directory)
    {
        return Ok(w);
    }
    let path = directory
        .to_str()
        .context("Workspace path must be UTF-8")?
        .into();
    state(call(Request::CreateWorkspace {
        path,
        name: String::new(),
    })?)?
    .workspaces
    .into_iter()
    .find(at_directory)
    .context("Could not open the launch directory")
}

fn dispatch(request: Request, workspace: &str) -> Result<Option<Event>> {
    match request {
        Request::Key { .. } | Request::Send { .. } => {
            input::send(&socket(), request)?;
        }
        Request::FocusPane { ref pane } => {
            let pane = pane.clone();
            if let Message::Error(e) = call(request)? {
                bail!("{e}");
            }
            jam_client::observed_focus(&pane);
        }
        Request::Split { ref pane, .. } => {
            let pane = pane.clone();
            let next = state(call(request)?)?
                .workspaces
                .into_iter()
                .find(|w| w.id == workspace)
                .context("Workspace closed while splitting")?;
            return Ok(Some(Event::Layout(Box::new(next), Some(pane))));
        }
        _ => bail!("Unexpected terminal action"),
    }
    Ok(None)
}
