//! Stock Codex reports a saved conversation to its own PTY using OSC 7577.
//! Keep only the thread and its OS owner. Never execute terminal-supplied argv.
use base64::{Engine, engine::general_purpose::STANDARD};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

const MAX_FRAME: usize = 2048;

#[derive(Default)]
pub(crate) struct Decoder {
    state: State,
    bytes: Vec<u8>,
}

#[derive(Default, PartialEq, Clone, Copy)]
enum State {
    #[default]
    Ground,
    Escape,
    Osc,
    OscEscape,
    SkipOsc,
    String,
    StringEscape,
}

impl Decoder {
    pub fn feed(&mut self, data: &[u8], mut report: impl FnMut(&[u8])) {
        use State::*;
        for &b in data {
            self.state = match (self.state, b) {
                (_, 0x18 | 0x1a) => Ground,
                (Ground | Escape, 0x1b) => Escape,
                (Escape, b']') => {
                    self.bytes.clear();
                    Osc
                }
                (Escape, b'P' | b'X' | b'^' | b'_') => String,
                (Osc, 0x07) | (OscEscape, b'\\') => {
                    if let Some(record) = self.bytes.strip_prefix(b"7577;") {
                        report(record);
                    }
                    Ground
                }
                (Osc, 0x1b) => OscEscape,
                (Osc, _) if self.bytes.len() < MAX_FRAME - 4 => {
                    self.bytes.push(b);
                    Osc
                }
                (Osc, _) => SkipOsc,
                (SkipOsc, 0x07) => Ground,
                (SkipOsc | String, 0x1b) => StringEscape,
                (StringEscape, b'\\') => Ground,
                (String | StringEscape, _) => String,
                (SkipOsc, _) => SkipOsc,
                _ => Ground,
            };
        }
    }
}

pub(crate) struct Report {
    pub pid: i32,
    pub time: u64,
    pub resume: Option<(PathBuf, String)>,
}

pub(crate) fn decode(bytes: &[u8], token: &str, now: u64) -> Option<Report> {
    let (body, mac) = std::str::from_utf8(bytes).ok()?.rsplit_once(":mac=")?;
    let digest = Sha256::new_with_prefix(body)
        .chain_update(b":")
        .chain_update(token)
        .finalize();
    if mac != format!("{digest:x}") {
        return None;
    }
    let mut fields = body.split(':');
    let pid: i32 = fields.next()?.strip_prefix("pid=")?.parse().ok()?;
    let time: u64 = fields.next()?.strip_prefix("time=")?.parse().ok()?;
    if pid <= 1 || now.abs_diff(time) > 30 {
        return None;
    }
    let action = fields.next()?;
    let resume = if action == "clear=1" {
        None
    } else {
        let argv = action
            .strip_prefix("argv=")?
            .split(',')
            .map(|s| String::from_utf8(STANDARD.decode(s).ok()?).ok())
            .collect::<Option<Vec<_>>>()?;
        let [exe, verb, thread, flags @ ..] = argv.as_slice() else {
            return None;
        };
        let path = Path::new(exe);
        if !path.is_absolute()
            || exe.contains(char::is_control)
            || verb != "resume"
            || !(flags.is_empty() || flags == ["--no-daemon"])
            || uuid::Uuid::parse_str(thread).ok()?.to_string() != *thread
        {
            return None;
        }
        if let Some(cwd) = fields.next() {
            let cwd = String::from_utf8(STANDARD.decode(cwd.strip_prefix("cwd=")?).ok()?).ok()?;
            if !Path::new(&cwd).is_absolute() || cwd.contains(char::is_control) {
                return None;
            }
        }
        Some((path.to_owned(), thread.clone()))
    };
    (fields.next().is_none()).then_some(Report { pid, time, resume })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn signed(body: &str, token: &str) -> String {
        format!("{body}:mac={:x}", Sha256::digest(format!("{body}:{token}")))
    }
    #[test]
    fn bounded_streaming_frames_ignore_other_control_strings() {
        let frame = b"\x1b]7577;data\x1b\\";
        let mut d = Decoder::default();
        let mut found = Vec::new();
        for b in [
            &b"\x1bP"[..],
            frame,
            &b"\x1b]7577;"[..],
            &[b'x'; MAX_FRAME],
            &b"\x07"[..],
            frame,
        ] {
            for c in b.chunks(1) {
                d.feed(c, |s| found.push(s.to_vec()));
            }
        }
        assert_eq!(found, [b"data"]);
    }
    #[test]
    fn require_exact_stock_arguments_generation_key_and_freshness() {
        let id = uuid::Uuid::new_v4().to_string();
        let argv = ["/usr/bin/codex", "resume", &id]
            .map(|s| STANDARD.encode(s))
            .join(",");
        let body = format!("pid=10:time=50:argv={argv}");
        let record = signed(&body, "secret");
        assert_eq!(
            decode(record.as_bytes(), "secret", 50)
                .unwrap()
                .resume
                .unwrap()
                .1,
            id
        );
        assert!(decode(record.as_bytes(), "wrong", 50).is_none());
        assert!(decode(record.as_bytes(), "secret", 90).is_none());
        let forbidden = signed(&format!("{body},{}", STANDARD.encode("--yolo")), "secret");
        assert!(decode(forbidden.as_bytes(), "secret", 50).is_none());
        assert!(
            decode(
                signed("pid=10:time=50:clear=1", "secret").as_bytes(),
                "secret",
                50
            )
            .unwrap()
            .resume
            .is_none()
        );
    }
}
