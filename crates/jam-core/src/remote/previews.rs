//! A desktop owns its loopback listeners through its authenticated OpenSSH master.
use super::*;
use crate::pane_links::LinkAction;
use std::{
    collections::HashSet,
    net::{IpAddr, Ipv4Addr, Ipv6Addr, TcpListener},
    sync::Arc,
};

struct Forward {
    spec: String,
    port: u16,
    links: HashSet<String>,
}

pub(super) struct Forwards {
    control: PathBuf,
    destination: String,
    active: HashMap<(String, u16), Forward>,
}
impl Forwards {
    pub(super) fn new(control: PathBuf, destination: String) -> Self {
        Self {
            control,
            destination,
            active: HashMap::new(),
        }
    }
    fn command(&self, action: &str, spec: &str) -> Result<()> {
        // -O talks only to this desktop's master. It cannot open a new SSH session.
        let out = Command::new("/usr/bin/ssh")
            .args(["-F", "/dev/null", "-S"])
            .arg(&self.control)
            .args(["-O", action, "-L", spec, "--", &self.destination])
            .stdin(Stdio::null())
            .output()?;
        anyhow::ensure!(
            out.status.success(),
            "SSH preview forward failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        );
        Ok(())
    }
    fn resolve(&mut self, id: &str, mut url: url::Url) -> Result<String> {
        let host = url.host_str().context("Missing URL host")?.to_owned();
        let bind = match url.host() {
            Some(url::Host::Ipv4(ip)) if ip.is_loopback() => IpAddr::V4(ip),
            Some(url::Host::Ipv6(ip)) if ip.is_loopback() => IpAddr::V6(Ipv6Addr::LOCALHOST),
            Some(url::Host::Domain(name))
                if name.trim_end_matches('.').eq_ignore_ascii_case("localhost") =>
            {
                IpAddr::V4(Ipv4Addr::LOCALHOST)
            }
            _ => return Ok(url.into()),
        };
        let port = url.port_or_known_default().context("Missing port")?;
        let key = (host.clone(), port);
        if !self.active.contains_key(&key) {
            let mut last = None;
            // Another program can claim the candidate between bind and OpenSSH's bind.
            for _ in 0..3 {
                let local_port = TcpListener::bind((bind, 0))?.local_addr()?.port();
                let local = match bind {
                    IpAddr::V4(ip) => ip.to_string(),
                    IpAddr::V6(ip) => format!("[{ip}]"),
                };
                let spec = format!("{local}:{local_port}:{host}:{port}");
                match self.command("forward", &spec) {
                    Ok(()) => {
                        self.active.insert(
                            key.clone(),
                            Forward {
                                spec,
                                port: local_port,
                                links: HashSet::new(),
                            },
                        );
                        break;
                    }
                    Err(e) => last = Some(e),
                }
            }
            if !self.active.contains_key(&key) {
                return Err(last.context("Cannot allocate preview port")?);
            }
        }
        let forward = self.active.get_mut(&key).unwrap();
        forward.links.insert(id.into());
        url.set_port(Some(forward.port))
            .map_err(|_| anyhow::anyhow!("Cannot set preview port"))?;
        Ok(url.into())
    }
    fn retain(&mut self, state: &State) {
        if self.active.is_empty() {
            return;
        }
        let live: HashSet<&str> = state
            .panes
            .iter()
            .flat_map(|p| &p.links)
            .map(|l| l.id.as_str())
            .collect();
        let unused: Vec<_> = self
            .active
            .iter_mut()
            .filter_map(|(key, f)| {
                f.links.retain(|id| live.contains(id.as_str()));
                f.links.is_empty().then(|| (key.clone(), f.spec.clone()))
            })
            .collect();
        for (key, spec) in unused {
            if self.command("cancel", &spec).is_ok() {
                self.active.remove(&key);
            }
        }
    }
}
fn registry(endpoint: &str) -> Option<Arc<Mutex<Forwards>>> {
    tunnels()
        .lock()
        .unwrap()
        .get(endpoint)
        .map(|t| t.previews.clone())
}
pub fn retain(endpoint: &str, state: &State) {
    if let Some(active) = registry(endpoint) {
        active.lock().unwrap().retain(state);
    }
}
pub fn resolve(endpoint: &str, pane: &str, link: &str) -> Result<String> {
    let path = if endpoint.is_empty() {
        socket()
    } else {
        local_socket(endpoint)?
    };
    let raw = |id: &str| -> Result<String> {
        if endpoint.is_empty() {
            uuid::Uuid::parse_str(id)?;
            return Ok(id.into());
        }
        let (prefix, raw) = id.split_once('|').context("Missing preview endpoint")?;
        anyhow::ensure!(prefix == endpoint, "Preview belongs to another machine");
        uuid::Uuid::parse_str(raw)?;
        Ok(raw.into())
    };
    let link = raw(link)?;
    // Serialize lookup and creation with retirement from state polling.
    let registry = if endpoint.is_empty() {
        None
    } else {
        Some(registry(endpoint).context("Reconnect to the preview's machine")?)
    };
    let mut forwards = registry.as_ref().map(|r| r.lock().unwrap());
    let Message::PaneLinks(links) = call_at(
        &path,
        Request::PaneLinks {
            pane: raw(pane)?,
            generation: None,
            action: LinkAction::List,
        },
    )?
    else {
        bail!("Cannot read preview links")
    };
    let preview = links
        .iter()
        .find(|l| l.id == link)
        .context("Preview is no longer available")?;
    let url = crate::pane_links::web_url(&preview.url)?;
    if let Some(f) = forwards.as_mut() {
        f.resolve(&link, url)
    } else {
        Ok(url.into())
    }
}
