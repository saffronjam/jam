use anyhow::{Result, ensure};
use crossbeam_channel::{TrySendError, bounded};
use libghostty_vt::{
    Terminal,
    key::{Action, Encoder, Event, Key, Mods},
};
use std::{
    io::Write,
    sync::{Arc, Mutex},
    thread,
};

const MAX_INPUT: usize = 1024 * 1024;
const MAX_PENDING: usize = 16 * MAX_INPUT;

pub(super) fn encode_key(
    vt: &Terminal,
    key: Key,
    mods: Mods,
    text: String,
    action: Action,
) -> Result<Vec<u8>> {
    let mut event = Event::new()?;
    event.set_action(action).set_key(key).set_mods(mods);
    if let Some(c) = text.chars().next() {
        event.set_unshifted_codepoint(c);
    }
    event.set_utf8(Some(text));
    let mut encoder = Encoder::new()?;
    encoder.set_options_from_terminal(vt);
    let mut bytes = Vec::new();
    encoder.encode_to_vec(&event, &mut bytes)?;
    Ok(bytes)
}

pub(super) fn paste(vt: &Terminal, text: &str, submit: bool) -> Result<Vec<u8>> {
    let bracketed = vt.mode(libghostty_vt::mode::Mode::new(
        2004,
        libghostty_vt::mode::Kind::Dec,
    ))?;
    let wrap = bracketed && !(submit && text.is_empty());
    let mut bytes = Vec::new();
    if wrap {
        ensure!(
            !submit || !text.contains("\x1b[201~"),
            "text contains a bracketed paste terminator"
        );
        bytes.extend_from_slice(b"\x1b[200~");
    }
    bytes.extend_from_slice(text.as_bytes());
    if wrap {
        bytes.extend_from_slice(b"\x1b[201~");
    }
    if submit {
        for action in [Action::Press, Action::Release] {
            bytes.extend(encode_key(
                vt,
                Key::Enter,
                Mods::empty(),
                String::new(),
                action,
            )?);
        }
    }
    Ok(bytes)
}

/// Never block the pane actor on a PTY that has stopped reading. A burst of
/// individual keys shares the same byte budget as a paste of the same text.
pub(super) fn writer(mut pty: impl Write + Send + 'static) -> impl Fn(&[u8]) -> Result<()> {
    let pending = Arc::new(Mutex::new(Vec::<u8>::new()));
    let buffer = Arc::clone(&pending);
    let (wake, ready) = bounded(1);
    thread::spawn(move || {
        while ready.recv().is_ok() {
            let bytes = std::mem::take(&mut *buffer.lock().unwrap());
            if pty.write_all(&bytes).is_err() {
                break;
            }
        }
    });
    move |bytes| {
        ensure!(bytes.len() <= MAX_INPUT, "input exceeds 1 MiB limit");
        if bytes.is_empty() {
            return Ok(());
        }
        let mut pending = pending.lock().unwrap();
        ensure!(
            pending.len() + bytes.len() <= MAX_PENDING,
            "terminal input queue is full"
        );
        // Hold the buffer lock while notifying. An outstanding wake will
        // consume these bytes too, in the order they were encoded.
        match wake.try_send(()) {
            Ok(()) | Err(TrySendError::Full(())) => pending.extend_from_slice(bytes),
            Err(TrySendError::Disconnected(())) => anyhow::bail!("terminal input queue is closed"),
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;
    use std::os::unix::net::UnixStream;
    use std::time::Duration;

    #[test]
    fn a_blocked_pty_preserves_key_bursts_and_bounds_large_writes() {
        let (stream, mut reader) = UnixStream::pair().unwrap();
        reader
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let send = writer(stream);
        // One MiB exceeds the socket's send buffer. Keep the reader stopped
        // while more than sixteen separate press/release pairs arrive.
        let block = vec![b'.'; MAX_INPUT];
        send(&block).unwrap();
        let keys: Vec<_> = (0..=255).collect();
        for key in &keys {
            send(&[*key]).unwrap();
            send(&[]).unwrap();
        }
        assert!(send(&vec![0; MAX_INPUT + 1]).is_err());
        let mut accepted = 1;
        while send(&block).is_ok() {
            accepted += 1;
            // At most one batch is being written while the next accumulates.
            assert!(accepted <= 2 * MAX_PENDING / MAX_INPUT + 1);
        }
        drop(send);
        let mut received = Vec::new();
        reader.read_to_end(&mut received).unwrap();
        assert_eq!(received.len(), accepted * MAX_INPUT + keys.len());
        assert_eq!(&received[..MAX_INPUT], block.as_slice());
        assert_eq!(
            &received[MAX_INPUT..MAX_INPUT + keys.len()],
            keys.as_slice()
        );
        assert!(
            received[MAX_INPUT + keys.len()..]
                .iter()
                .all(|&b| b == b'.')
        );
    }
}
