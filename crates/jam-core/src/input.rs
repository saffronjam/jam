//! Persistent input channel: sending a key never waits for a network round trip.
use crate::*;
use anyhow::{Context, Result, bail};
use std::{
    collections::HashMap,
    os::unix::net::UnixStream,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock},
    thread,
};
struct Link {
    stream: UnixStream,
    error: Arc<Mutex<Option<String>>>,
}
#[derive(Default)]
struct Connection {
    incarnation: Option<String>,
    link: Option<Link>,
}
type Slot = Arc<Mutex<Connection>>;
static LINKS: OnceLock<Mutex<HashMap<PathBuf, Slot>>> = OnceLock::new();
fn connection(path: &Path) -> Slot {
    LINKS
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
        .unwrap()
        .entry(path.to_owned())
        .or_default()
        .clone()
}

/// Retire the stream carried by a closed transport, even if the same daemon
/// will return on the same socket path. Pending input is never replayed.
pub(crate) fn disconnect(path: &Path) {
    let slot = LINKS
        .get()
        .and_then(|links| links.lock().unwrap().get(path).cloned());
    if let Some(slot) = slot {
        slot.lock().unwrap().link = None;
    }
}

/// Discard an input stream to a replaced server before accepting fresh input.
/// No queued or already transmitted request is copied to the new connection.
pub fn observe_server(path: &Path, incarnation: &str) {
    let slot = connection(path);
    let mut slot = slot.lock().unwrap();
    if slot.incarnation.as_deref() != Some(incarnation) {
        slot.link = None;
        slot.incarnation = Some(incarnation.to_owned());
    }
}
/// Submit in one pane operation when supported. Negotiate before sending any text:
/// an ambiguous reply must never cause a prompt to be replayed.
pub fn submit_at(path: &Path, pane: String, text: String) -> Result<Message> {
    anyhow::ensure!(
        !text.contains("\x1b[201~"),
        "text contains a bracketed paste terminator"
    );
    let Message::Capabilities(caps) = call_at(path, Request::Capabilities)? else {
        bail!("Unexpected response to Jam capability query");
    };
    if caps.iter().any(|c| c == "pane_submit") {
        return call_at(path, Request::Submit { pane, text });
    }
    if !text.is_empty() {
        call_at(
            path,
            Request::Paste {
                pane: pane.clone(),
                text,
            },
        )?;
    }
    for release in [false, true] {
        call_at(
            path,
            Request::Key {
                pane: pane.clone(),
                key: libghostty_vt::key::Key::Enter as u32,
                mods: 0,
                text: String::new(),
                release,
            },
        )
        .context("Enter delivery is uncertain; inspect the pane before retrying")?;
    }
    Ok(Message::Ok)
}

pub fn send(path: &Path, request: Request) -> Result<Message> {
    let started = std::time::Instant::now();
    let diagnostic = |phase, error| request_error(path, &request, started, phase, error);
    let slot = connection(path);
    let mut slot = slot.lock().unwrap();
    if let Some(link) = slot.link.as_ref() {
        let error = link.error.lock().unwrap().take();
        if let Some(error) = error {
            slot.link = None;
            bail!(error);
        }
    }
    if slot.link.is_none() {
        let mut stream = connect_to(path).map_err(|e| diagnostic("handshake", e))?;
        write_frame(&mut stream, &Request::InputStream).map_err(|e| diagnostic("write", e))?;
        match read_frame::<Message>(&mut stream).map_err(|e| diagnostic("reply", e))? {
            Message::Ok => (),
            Message::Error(e) => bail!(e),
            _ => bail!("Invalid input channel handshake"),
        }
        stream.set_write_timeout(Some(std::time::Duration::from_secs(2)))?;
        stream.set_read_timeout(None)?;
        let mut reader = stream.try_clone()?;
        let error = Arc::new(Mutex::new(None));
        let errors = error.clone();
        thread::spawn(move || {
            loop {
                match read_frame::<Message>(&mut reader) {
                    Ok(Message::Ok) => (),
                    // A queued key release or pointer event can reach a pane after it
                    // closes. The stream is still valid for the surviving panes.
                    Ok(Message::Error(e)) if e == "pane is stopped or missing" => (),
                    Ok(Message::Error(e)) => {
                        *errors.lock().unwrap() = Some(e);
                    }
                    Ok(_) => {
                        *errors.lock().unwrap() = Some("Invalid input acknowledgement".into());
                        break;
                    }
                    Err(e) => {
                        *errors.lock().unwrap() = Some(format!(
                            "Terminal input connection closed: {e}. Input was not replayed."
                        ));
                        break;
                    }
                }
            }
        });
        slot.link = Some(Link { stream, error });
    }
    if let Err(error) = write_request(&mut slot.link.as_mut().unwrap().stream, &request) {
        slot.link = None;
        return Err(diagnostic("write", error));
    }
    Ok(Message::Ok)
}

impl Drop for Link {
    fn drop(&mut self) {
        let _ = self.stream.shutdown(std::net::Shutdown::Both);
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn legacy_submit_pastes_before_pressing_enter_and_never_replays_a_failed_press() {
        for fail_press in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("socket");
            let listener = std::os::unix::net::UnixListener::bind(&path).unwrap();
            let server = thread::spawn(move || {
                let read = || {
                    let (mut client, _) = listener.accept().unwrap();
                    write_frame(&mut client, &Message::Hello(VERSION.into())).unwrap();
                    let Request::Client { request, .. } = read_frame(&mut client).unwrap() else {
                        panic!("missing envelope")
                    };
                    (client, *request)
                };
                let (mut client, request) = read();
                assert!(matches!(request, Request::Capabilities));
                write_frame(&mut client, &Message::Capabilities(vec![])).unwrap();
                let (mut client, request) = read();
                assert!(
                    matches!(request, Request::Paste { pane, text } if pane == "p" && text == "prompt")
                );
                write_frame(&mut client, &Message::Ok).unwrap();
                for expected_release in [false, true] {
                    let (mut client, request) = read();
                    assert!(
                        matches!(request, Request::Key { pane, key, mods: 0, release, .. }
                        if pane == "p" && key == libghostty_vt::key::Key::Enter as u32 && release == expected_release)
                    );
                    if fail_press {
                        // Lose the reply after accepting Enter.
                        break;
                    }
                    write_frame(&mut client, &Message::Ok).unwrap();
                }
            });
            let result = submit_at(&path, "p".into(), "prompt".into());
            if fail_press {
                assert!(result.unwrap_err().to_string().contains("inspect the pane"));
            } else {
                assert!(matches!(result.unwrap(), Message::Ok));
            }
            server.join().unwrap();
        }
    }

    #[test]
    fn replacing_the_server_or_transport_resets_input_without_replay() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("input.sock");
        let listener = std::os::unix::net::UnixListener::bind(&path).unwrap();
        let server = thread::spawn(move || {
            let accept = || {
                let (mut stream, _) = listener.accept().unwrap();
                stream
                    .set_read_timeout(Some(std::time::Duration::from_secs(3)))
                    .unwrap();
                write_frame(&mut stream, &Message::Hello(VERSION.into())).unwrap();
                assert!(matches!(
                    read_frame::<Request>(&mut stream).unwrap(),
                    Request::InputStream
                ));
                write_frame(&mut stream, &Message::Ok).unwrap();
                stream
            };
            let read = |stream: &mut UnixStream, expected: &str| {
                let Request::Client { request, .. } = read_frame::<Request>(stream).unwrap() else {
                    panic!("missing client envelope");
                };
                let Request::Send { data, .. } = *request else {
                    panic!("unexpected request")
                };
                assert_eq!(data, expected.as_bytes());
            };
            let mut old = accept();
            read(&mut old, "first");
            read(&mut old, "second");
            // A new transport to the same server also needs a fresh stream.
            assert!(read_frame::<Request>(&mut old).is_err());
            let mut reconnected = accept();
            read(&mut reconnected, "reconnected");
            assert!(read_frame::<Request>(&mut reconnected).is_err());
            let mut new = accept();
            read(&mut new, "fresh");
            write_frame(&mut new, &Message::Ok).unwrap();
        });
        observe_server(&path, "old");
        for text in ["first", "second"] {
            observe_server(&path, "old");
            send(
                &path,
                Request::Send {
                    pane: "pane".into(),
                    data: text.as_bytes().to_vec(),
                },
            )
            .unwrap();
        }
        disconnect(&path);
        observe_server(&path, "old");
        send(
            &path,
            Request::Send {
                pane: "pane".into(),
                data: b"reconnected".to_vec(),
            },
        )
        .unwrap();
        observe_server(&path, "new");
        send(
            &path,
            Request::Send {
                pane: "pane".into(),
                data: b"fresh".to_vec(),
            },
        )
        .unwrap();
        server.join().unwrap();
    }
    #[test]
    fn closing_a_pane_does_not_consume_the_survivors_next_key() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("input.sock");
        let listener = std::os::unix::net::UnixListener::bind(&path).unwrap();
        let (ack, received) = std::sync::mpsc::channel();
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(std::time::Duration::from_secs(3)))
                .unwrap();
            write_frame(&mut stream, &Message::Hello(VERSION.into())).unwrap();
            assert!(matches!(
                read_frame::<Request>(&mut stream).unwrap(),
                Request::InputStream
            ));
            write_frame(&mut stream, &Message::Ok).unwrap();
            for expected in ["closed", "survivor"].into_iter().cycle().take(32) {
                let Request::Client { request, .. } = read_frame::<Request>(&mut stream).unwrap()
                else {
                    panic!("missing client envelope");
                };
                assert!(matches!(*request, Request::Send { ref pane, .. } if pane == expected));
                let reply = if expected == "closed" {
                    Message::Error("pane is stopped or missing".into())
                } else {
                    Message::Ok
                };
                write_frame(&mut stream, &reply).unwrap();
                ack.send(()).unwrap();
            }
        });
        for pane in ["closed", "survivor"].into_iter().cycle().take(32) {
            send(
                &path,
                Request::Send {
                    pane: pane.into(),
                    data: vec![b't'],
                },
            )
            .unwrap();
            received
                .recv_timeout(std::time::Duration::from_secs(3))
                .unwrap();
        }
        server.join().unwrap();
    }
    #[test]
    fn inputs_pipeline_without_waiting_for_acknowledgements() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("input.sock");
        let listener = std::os::unix::net::UnixListener::bind(&path).unwrap();
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(std::time::Duration::from_secs(3)))
                .unwrap();
            write_frame(&mut stream, &Message::Hello(VERSION.into())).unwrap();
            assert!(matches!(
                read_frame::<Request>(&mut stream).unwrap(),
                Request::InputStream
            ));
            write_frame(&mut stream, &Message::Ok).unwrap();
            // The second input must arrive before we acknowledge the first.
            for _ in 0..2 {
                assert!(matches!(
                    read_frame::<Request>(&mut stream).unwrap(),
                    Request::Client { .. }
                ));
            }
            write_frame(&mut stream, &Message::Ok).unwrap();
            write_frame(&mut stream, &Message::Ok).unwrap();
        });
        for text in ["first", "second"] {
            send(
                &path,
                Request::Send {
                    pane: "pane".into(),
                    data: text.as_bytes().to_vec(),
                },
            )
            .unwrap();
        }
        server.join().unwrap();
    }
}
