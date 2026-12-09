//! Each mirror is confined to its worker. Only owned frames cross into the UI.
mod selection;
use crate::{
    vt::{self, TerminalFrame},
    *,
};
use anyhow::{Result, bail};
use crossbeam_channel::{Sender, bounded};
use libghostty_vt::{Terminal, snapshot::Decoder, terminal::ScrollViewport};
use selection::{Cell, Drag};
use std::{
    net::Shutdown,
    os::unix::net::UnixStream,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};
enum Event {
    Network(Message),
    Scroll(isize),
    Bottom,
    Press(Cell, bool),
    Drag(Cell, bool),
    Release,
    ClearSelection,
    CopySelection(Sender<String>),
    Find { id: u64, query: String },
    FindSelect { id: u64, index: usize },
    Request(Request),
    WakeDisplay,
    Stop,
}
// Capture the last completed frame at DEC 2026 boundaries, which can occur
// several times inside a single PTY read. The callback stays on the VT thread.
#[derive(Default)]
struct RenderHold {
    started: Option<Instant>,
    boundary: Option<TerminalFrame>,
}
type HeldFrame = std::rc::Rc<std::cell::RefCell<RenderHold>>;

fn observe_render_hold(
    term: &mut Terminal<'static, 'static>,
    visible: Arc<AtomicBool>,
) -> Result<HeldFrame> {
    let hold = HeldFrame::default();
    if term.mode(libghostty_vt::mode::Mode::SYNC_OUTPUT)? {
        // An attachment snapshot may have been taken mid-redraw.
        hold.borrow_mut().started = Some(Instant::now());
    }
    let capture = hold.clone();
    term.on_render_hold(move |term, held| {
        if let Ok(mut state) = capture.try_borrow_mut() {
            state.started = held.then(Instant::now);
            state.boundary = if held && visible.load(Ordering::Relaxed) {
                vt::frame(term).ok()
            } else {
                None
            };
        }
    })?;
    Ok(hold)
}

fn complete_frame(
    term: &mut Terminal<'static, 'static>,
    hold: &HeldFrame,
    visible: bool,
) -> Result<Option<TerminalFrame>> {
    let mut state = hold.borrow_mut();
    if let Some(start) = state.started {
        if start.elapsed() < Duration::from_secs(1) {
            return Ok(state.boundary.take().filter(|_| visible));
        }
        term.set_mode(libghostty_vt::mode::Mode::SYNC_OUTPUT, false)?;
        *state = RenderHold::default();
    }
    visible.then(|| vt::frame(term)).transpose()
}

#[derive(Default)]
pub struct Display {
    pub frame: Arc<TerminalFrame>,
    pub revision: u64,
    pub generation: u64,
    pub error: Option<String>,
    pub resize_error: Option<String>,
    clipboard_gesture: Option<Instant>,
    pub clipboard_text: Option<String>,
}

impl Display {
    pub fn clipboard_gesture(&mut self, active: bool) {
        self.clipboard_gesture = active.then(Instant::now);
        if !active {
            self.clipboard_text = None;
        }
    }
}

fn observe_clipboard_writes(
    term: &mut Terminal<'static, 'static>,
    display: Arc<Mutex<Display>>,
) -> Result<()> {
    use libghostty_vt::effect::ClipboardWriteError;
    term.set_clipboard_write_max_bytes(Some(1024 * 1024))?;
    term.on_clipboard_write(move |_, write| {
        let mut display = display.lock().unwrap();
        if !display
            .clipboard_gesture
            .is_some_and(|time| time.elapsed() < Duration::from_secs(5))
        {
            write.reply(Err(ClipboardWriteError::Denied), false);
            return;
        }
        let text = write
            .contents()
            .find(|item| item.mime == b"text/plain")
            .and_then(|item| std::str::from_utf8(item.data).ok())
            .filter(|text| !text.is_empty());
        if let Some(text) = text {
            display.clipboard_gesture = None;
            display.clipboard_text = Some(text.to_owned());
            write.reply(Ok(()), false);
        } else {
            write.reply(Err(ClipboardWriteError::Unsupported), false);
        }
    })?;
    Ok(())
}
pub type FrameNotifier = Arc<dyn Fn() + Send + Sync>;

pub struct Mirror {
    tx: Sender<Event>,
    pub display: Arc<Mutex<Display>>,
    pub search: crate::search::Search,
    cancel: Arc<AtomicBool>,
    visible: Arc<AtomicBool>,
    socket: Arc<Mutex<Option<UnixStream>>>,
    resize: Sender<Request>,
    resize_old: crossbeam_channel::Receiver<Request>,
}
impl Mirror {
    pub fn new(pane: String) -> Self {
        Self::at(pane, socket())
    }
    pub fn at(pane: String, path: std::path::PathBuf) -> Self {
        Self::at_with_notifier(pane, path, Arc::new(|| {}))
    }

    pub fn at_with_notifier(pane: String, path: std::path::PathBuf, notify: FrameNotifier) -> Self {
        let (tx, rx) = bounded(256);
        let (resize, resize_rx) = bounded::<Request>(1);
        let drop_old = resize_rx.clone();
        let shared_resize = resize.clone();
        let resize_path = path.clone();
        let display = Arc::new(Mutex::new(Display::default()));
        let resize_display = display.clone();
        thread::spawn(move || {
            while let Ok(mut r) = resize_rx.recv() {
                while let Ok(new) = resize_rx.try_recv() {
                    r = new;
                }
                let generation = resize_display.lock().unwrap().generation;
                let result = (|| -> Result<()> {
                    let mut socket = connect_to(&resize_path)?;
                    write_request(&mut socket, &r)?;
                    if let Message::Error(e) = read_frame(&mut socket)? {
                        bail!(e)
                    }
                    Ok(())
                })();
                let mut display = resize_display.lock().unwrap();
                if display.generation == generation {
                    display.resize_error = result.err().map(|e| e.to_string());
                }
            }
        });

        let cancel = Arc::new(AtomicBool::new(false));
        let socket = Arc::new(Mutex::new(None));
        let request_path = path.clone();
        let output = tx.clone();
        let cancelled = cancel.clone();
        let connection = socket.clone();
        thread::spawn(move || {
            while !cancelled.load(Ordering::Relaxed) {
                let result = (|| -> Result<()> {
                    let mut s = connect_to(&path)?;
                    s.set_read_timeout(None)?;
                    *connection.lock().unwrap() = Some(s.try_clone()?);
                    write_request(&mut s, &Request::Attach { pane: pane.clone() })?;
                    while !cancelled.load(Ordering::Relaxed) {
                        let m = read_frame(&mut s)?;
                        if output.send(Event::Network(m)).is_err() {
                            return Ok(());
                        }
                    }
                    Ok(())
                })();
                if let Err(e) = result
                    && output
                        .send(Event::Network(Message::Error(
                            if e.downcast_ref::<std::io::Error>().is_some() {
                                "Reconnecting to terminal…".into()
                            } else {
                                e.to_string()
                            },
                        )))
                        .is_err()
                {
                    break;
                }
                for _ in 0..5 {
                    if cancelled.load(Ordering::Relaxed) {
                        return;
                    }
                    thread::sleep(Duration::from_millis(50));
                }
            }
        });
        let search = crate::search::Search::new();
        let finder = search.clone();
        let shared = display.clone();
        let resync = socket.clone();
        let visible = Arc::new(AtomicBool::new(true));
        let frame_visible = visible.clone();
        let stopped = cancel.clone();
        thread::spawn(move || {
            let (mut term, mut seq): (Option<Terminal<'static, 'static>>, u64) = (None, 0);
            let mut hold = HeldFrame::default();
            let mut anchor: Option<(
                u64,
                libghostty_vt::grid_ref::TrackedGridRef,
                u16,
                libghostty_vt::screen::Screen,
                String,
            )> = None;
            let (mut dirty, mut last) = (false, Instant::now());
            let mut was_visible = true;
            let mut drag: Option<Drag> = None;
            while !stopped.load(Ordering::Relaxed) {
                let mut timeout = if dirty {
                    Duration::from_millis(8)
                } else if let Some(start) = hold.borrow().started {
                    Duration::from_secs(1).saturating_sub(start.elapsed())
                } else {
                    Duration::from_secs(60)
                };
                if let Some(tick) = drag.as_ref().and_then(Drag::next_tick) {
                    timeout = timeout.min(tick.saturating_duration_since(Instant::now()));
                }
                match rx.recv_timeout(timeout) {
                    Ok(Event::Stop) | Err(crossbeam_channel::RecvTimeoutError::Disconnected) => {
                        break;
                    }
                    Ok(event) => {
                        let result = (|| -> Result<()> {
                            match event {
                                Event::Find { id, query } => {
                                    if finder.active(id) {
                                        let result = (|| -> Result<()> {
                                            let t = term.as_ref().ok_or_else(|| {
                                                anyhow::anyhow!("Terminal is connecting")
                                            })?;
                                            let origin = t.track_grid_ref(
                                                libghostty_vt::point::Point::Screen(
                                                    libghostty_vt::point::Coordinate { x: 0, y: 0 },
                                                ),
                                            )?;
                                            let bytes = t
                                                .encode_snapshot_alloc(None)?
                                                .ok_or_else(|| {
                                                    anyhow::anyhow!("Snapshot unavailable")
                                                })?
                                                .to_vec();
                                            anchor = Some((
                                                id,
                                                origin,
                                                t.cols()?,
                                                t.active_screen()?,
                                                query.clone(),
                                            ));
                                            finder.submit(id, bytes, query, seq);
                                            Ok(())
                                        })();
                                        if let Err(e) = result {
                                            finder.fail(id, e.to_string());
                                        }
                                    }
                                }
                                Event::FindSelect { id, index } => {
                                    if let (
                                        Some(t),
                                        Some((anchor_id, origin, cols, screen, query)),
                                        Some(hit),
                                    ) = (&mut term, &anchor, finder.hit(id, index))
                                    {
                                        if *anchor_id == id
                                            && *cols == t.cols()?
                                            && *screen == t.active_screen()?
                                        {
                                            if let Some(point) =
                                                origin.point(libghostty_vt::point::Space::Screen)?
                                            {
                                                let start =
                                                    hit.start + point.y as usize * *cols as usize;
                                                let end =
                                                    hit.end + point.y as usize * *cols as usize;
                                                let mut text = String::new();
                                                for cell in start..=end {
                                                    if cell / *cols as usize >= t.total_rows()? {
                                                        break;
                                                    }
                                                    text.push_str(
                                                        &crate::search::cell_text(
                                                            t,
                                                            (cell % *cols as usize) as u16,
                                                            (cell / *cols as usize) as u32,
                                                        )?
                                                        .0,
                                                    );
                                                }
                                                if text
                                                    .to_lowercase()
                                                    .contains(&query.to_lowercase())
                                                {
                                                    let row = start / *cols as usize;
                                                    t.scroll_viewport(ScrollViewport::Row(
                                                        row.saturating_sub(t.rows()? as usize / 3),
                                                    ));
                                                    use libghostty_vt::{
                                                        point::{Coordinate, Point},
                                                        selection::Selection,
                                                    };
                                                    let at = |i: usize| {
                                                        t.grid_ref(Point::Screen(Coordinate {
                                                            x: (i % usize::from(*cols)) as u16,
                                                            y: (i / usize::from(*cols)) as u32,
                                                        }))
                                                    };
                                                    drag = None;
                                                    t.set_selection(Some(&Selection::new(
                                                        at(start)?,
                                                        at(end)?,
                                                        false,
                                                    )))?;
                                                    dirty = true;
                                                } else {
                                                    finder.stale();
                                                }
                                            } else {
                                                finder.stale();
                                            }
                                        } else {
                                            finder.stale();
                                        }
                                    }
                                }
                                Event::Request(r) => {
                                    call_at(&request_path, r)?;
                                }
                                Event::Network(Message::Snapshot { seq: n, bytes, .. }) => {
                                    let mut snapshot = Decoder::new_buf(&bytes)?.decode()?;
                                    hold =
                                        observe_render_hold(&mut snapshot, frame_visible.clone())?;
                                    observe_clipboard_writes(&mut snapshot, shared.clone())?;
                                    term = Some(snapshot);
                                    seq = n;
                                    finder.revision(seq);
                                    drag = None;
                                    {
                                        let mut d = shared.lock().unwrap();
                                        d.error = None;
                                        d.resize_error = None;
                                        d.generation += 1;
                                    }
                                    dirty = true;
                                }
                                Event::Network(Message::Output { seq: n, bytes }) => {
                                    if n != seq + 1 {
                                        bail!("terminal output sequence gap")
                                    }
                                    if let Some(t) = &mut term {
                                        t.vt_write(&bytes);
                                        if let Some(active) = &drag
                                            && !active.on_screen(t)?
                                        {
                                            drag = None;
                                        }
                                    }
                                    seq = n;
                                    finder.revision(seq);
                                    dirty = true;
                                }
                                Event::Network(Message::Geometry { seq: n, cols, rows }) => {
                                    drag = None;
                                    if n != seq + 1 {
                                        bail!("terminal geometry sequence gap")
                                    }
                                    if let Some(t) = &mut term {
                                        t.set_selection(None)?;
                                        t.resize(cols, rows, 0, 0)?;
                                        shared.lock().unwrap().resize_error = None;
                                    }
                                    seq = n;
                                    finder.revision(seq);
                                    dirty = true;
                                }
                                Event::Network(Message::Error(e)) => {
                                    shared.lock().unwrap().error = Some(e);
                                }
                                Event::Bottom => {
                                    if let Some(t) = &mut term {
                                        t.scroll_viewport(ScrollViewport::Bottom);
                                        drag = None;
                                        t.set_selection(None)?;
                                        dirty = true;
                                    }
                                }
                                Event::Scroll(delta) => {
                                    if let Some(t) = &mut term {
                                        t.scroll_viewport(ScrollViewport::Delta(delta));
                                        if let Some(drag) = &drag {
                                            drag.extend(t)?;
                                        }
                                        dirty = true;
                                    }
                                }
                                Event::Press(cell, word) => {
                                    if let Some(t) = &term {
                                        drag = Some(Drag::begin(t, cell, word)?);
                                        dirty = true;
                                    }
                                }
                                Event::Drag(cell, autoscroll) => {
                                    if let (Some(t), Some(drag)) = (&term, &mut drag) {
                                        drag.motion(t, cell, autoscroll)?;
                                        dirty = true;
                                    }
                                }
                                Event::Release => drag = None,
                                Event::ClearSelection => {
                                    drag = None;
                                    if let Some(t) = &term {
                                        t.set_selection(None)?;
                                    }
                                    dirty = true;
                                }
                                Event::CopySelection(reply) => {
                                    let text =
                                        term.as_ref().map(selection::selected_text).transpose()?;
                                    let _ = reply.send(text.unwrap_or_default());
                                }
                                _ => {}
                            }
                            Ok(())
                        })();
                        if let Err(e) = result {
                            shared.lock().unwrap().error = Some(e.to_string());
                            drag = None;
                            term = None;
                            hold = HeldFrame::default();
                            if let Some(s) = resync.lock().unwrap().as_ref() {
                                let _ = s.shutdown(Shutdown::Both);
                            }
                        }
                    }
                    Err(_) => {}
                }
                let visible = frame_visible.load(Ordering::Relaxed);
                if !visible {
                    drag = None;
                } else if let (Some(t), Some(drag)) = (&mut term, &mut drag) {
                    match drag.tick(t) {
                        Ok(scrolled) => dirty |= scrolled,
                        Err(e) => shared.lock().unwrap().error = Some(e.to_string()),
                    }
                }
                dirty = visible && (dirty || !was_visible);
                was_visible = visible;
                let hold_expired = hold
                    .borrow()
                    .started
                    .is_some_and(|at| at.elapsed() >= Duration::from_secs(1));
                if hold_expired || (dirty && last.elapsed() >= Duration::from_millis(8)) {
                    if let Some(t) = &mut term {
                        match complete_frame(t, &hold, visible) {
                            Ok(None) => {}
                            Ok(Some(f)) => {
                                let mut d = shared.lock().unwrap();
                                d.frame = Arc::new(f);
                                d.revision += 1;
                                drop(d);
                                notify();
                            }
                            Err(e) => shared.lock().unwrap().error = Some(e.to_string()),
                        }
                    }
                    dirty = false;
                    last = Instant::now();
                }
            }
        });
        Self {
            tx,
            display,
            search,
            cancel,
            visible,
            socket,
            resize: shared_resize,
            resize_old: drop_old,
        }
    }
    /// Keep parsing PTY output while hidden. Rebuild the screen on reveal even
    /// when the last output arrived while the pane was in the cache.
    pub fn set_visible(&self, visible: bool) {
        if self.visible.swap(visible, Ordering::Relaxed) != visible {
            // A full queue already guarantees the worker will observe the flag.
            let _ = self.tx.try_send(Event::WakeDisplay);
        }
    }
    pub fn request(&self, r: Request) -> bool {
        if matches!(r, Request::Resize { .. }) {
            match self.resize.try_send(r) {
                Ok(()) => true,
                Err(crossbeam_channel::TrySendError::Full(r)) => {
                    let _ = self.resize_old.try_recv();
                    self.resize.try_send(r).is_ok()
                }
                Err(_) => false,
            }
        } else {
            self.tx.try_send(Event::Request(r)).is_ok()
        }
    }
    pub fn find(&self, id: u64, query: String) {
        self.search.begin(id);
        if self.tx.try_send(Event::Find { id, query }).is_err() {
            self.search.fail(id, "Terminal is busy. Retrying…".into());
        }
    }
    pub fn find_select(&self, id: u64, index: usize) {
        if self.tx.try_send(Event::FindSelect { id, index }).is_err() {
            self.search.stale();
        }
    }
    pub fn bottom(&self) {
        let _ = self.tx.try_send(Event::Bottom);
    }
    pub fn scroll(&self, delta: isize) {
        let _ = self.tx.send(Event::Scroll(delta));
    }
    pub fn begin_selection(&self, x: i32, y: i32, word: bool) {
        let _ = self.tx.send(Event::Press(Cell { x, y }, word));
    }
    pub fn extend_selection(&self, x: i32, y: i32, autoscroll: bool) {
        let _ = self.tx.send(Event::Drag(Cell { x, y }, autoscroll));
    }
    pub fn end_selection(&self) {
        let _ = self.tx.send(Event::Release);
    }
    pub fn clear_selection(&self) {
        let _ = self.tx.send(Event::ClearSelection);
    }
    pub fn selected_text(&self) -> String {
        // Queue the copy behind the final pointer and wheel events, even when
        // the display has not presented their highlight yet.
        let (reply, result) = bounded(1);
        if self.tx.send(Event::CopySelection(reply)).is_err() {
            return String::new();
        }
        result.recv().unwrap_or_default()
    }
}
impl Drop for Mirror {
    fn drop(&mut self) {
        self.search.cancel();
        self.cancel.store(true, Ordering::Relaxed);
        if let Some(s) = self.socket.lock().unwrap().take() {
            let _ = s.shutdown(Shutdown::Both);
        }
        let _ = self.tx.try_send(Event::Stop);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn client_accepts_text_clipboard_writes_from_a_recent_selection() {
        let display = Arc::new(Mutex::new(Display::default()));
        let mut term = vt::terminal(30, 4).unwrap();
        observe_clipboard_writes(&mut term, display.clone()).unwrap();
        let write = b"\x1b]52;c;aHR0cHM6Ly9leGFtcGxlLmNvbQ==\x07";
        term.vt_write(write);
        assert!(display.lock().unwrap().clipboard_text.is_none());
        display.lock().unwrap().clipboard_gesture(true);
        for chunk in write.chunks(3) {
            term.vt_write(chunk);
        }
        assert_eq!(
            display.lock().unwrap().clipboard_text.take().as_deref(),
            Some("https://example.com")
        );
        term.vt_write(write);
        assert!(display.lock().unwrap().clipboard_text.is_none());
        display.lock().unwrap().clipboard_gesture(true);
        term.vt_write(b"\x1b]52;c;?\x07");
        assert!(display.lock().unwrap().clipboard_text.is_none());
        display.lock().unwrap().clipboard_gesture(false);
        term.vt_write(write);
        assert!(display.lock().unwrap().clipboard_text.is_none());
    }
    #[test]
    fn fragmented_synchronized_redraws_only_publish_complete_frames() {
        let mut term = vt::terminal(12, 2).unwrap();
        let hold = observe_render_hold(&mut term, Arc::new(AtomicBool::new(true))).unwrap();
        term.vt_write(b"first\x1b[?20");
        term.vt_write(b"26h\x1b[?25l\rsecond");
        let first = complete_frame(&mut term, &hold, true).unwrap().unwrap();
        assert!(first.cursor_visible && first.cells[0].text == "f");
        assert!(complete_frame(&mut term, &hold, true).unwrap().is_none());
        term.vt_write(b"\x1b[?25h\x1b[?2026l\x1b[?2026h\x1b[?25l\rthird");
        let second = complete_frame(&mut term, &hold, true).unwrap().unwrap();
        assert!(second.cursor_visible && second.cells[0].text == "s");
        term.vt_write(b"\x1b[?25h");
        hold.borrow_mut().started = Some(Instant::now() - Duration::from_secs(2));
        let third = complete_frame(&mut term, &hold, true).unwrap().unwrap();
        assert!(third.cursor_visible && third.cells[0].text == "t");
        assert!(!term.mode(libghostty_vt::mode::Mode::SYNC_OUTPUT).unwrap());
    }
    #[test]
    fn hidden_mirror_parses_output_and_refreshes_when_revealed() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("hidden.sock");
        let listener = std::os::unix::net::UnixListener::bind(&path).unwrap();
        let mirror = Mirror::at("hidden".into(), path);
        mirror.set_visible(false);
        let (mut socket, _) = listener.accept().unwrap();
        write_frame(&mut socket, &Message::Hello(VERSION.into())).unwrap();
        let _: Request = read_frame(&mut socket).unwrap();
        let t = vt::terminal(16, 2).unwrap();
        write_frame(
            &mut socket,
            &Message::Snapshot {
                seq: 0,
                cols: 16,
                rows: 2,
                bytes: t.encode_snapshot_alloc(None).unwrap().unwrap().to_vec(),
            },
        )
        .unwrap();
        for (index, bytes) in [b"before\x1b[?2026h".as_slice(), b"\rafter\x1b[?2026l"]
            .into_iter()
            .enumerate()
        {
            write_frame(
                &mut socket,
                &Message::Output {
                    seq: index as u64 + 1,
                    bytes: bytes.to_vec(),
                },
            )
            .unwrap();
        }
        write_frame(&mut socket, &Message::Error("fixture barrier".into())).unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        while mirror.display.lock().unwrap().error.as_deref() != Some("fixture barrier") {
            assert!(Instant::now() < deadline);
            thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(mirror.display.lock().unwrap().revision, 0);
        mirror.set_visible(true);
        loop {
            let d = mirror.display.lock().unwrap();
            if d.revision > 0 {
                let text: String = d
                    .frame
                    .cells
                    .iter()
                    .map(|cell| cell.text.as_str())
                    .collect();
                assert!(text.starts_with("after"));
                break;
            }
            assert!(Instant::now() < deadline, "hidden output missing on reveal");
            drop(d);
            thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn hidden_synchronized_redraw_expires_without_building_a_screen() {
        let mut term = vt::terminal(12, 2).unwrap();
        let hold = observe_render_hold(&mut term, Arc::new(AtomicBool::new(false))).unwrap();
        term.vt_write(b"first\x1b[?2026h\rsecond");
        assert!(hold.borrow().boundary.is_none());
        hold.borrow_mut().started = Some(Instant::now() - Duration::from_secs(2));
        assert!(complete_frame(&mut term, &hold, false).unwrap().is_none());
        assert!(!term.mode(libghostty_vt::mode::Mode::SYNC_OUTPUT).unwrap());
    }

    #[test]
    fn selection_is_immediately_available_and_clearable() {
        let mut term = vt::terminal(20, 2).unwrap();
        term.vt_write("hello 界".as_bytes());
        let mut drag = Drag::begin(&term, Cell { x: 6, y: 0 }, false).unwrap();
        drag.motion(&term, Cell { x: 0, y: 0 }, false).unwrap();
        assert_eq!(selection::selected_text(&term).unwrap(), "hello 界");
        term.set_selection(None).unwrap();
        assert_eq!(selection::selected_text(&term).unwrap(), "");
        assert!(vt::frame(&term).unwrap().selection.is_none());
    }
    #[test]
    fn find_jumps_through_history_without_sending_terminal_input() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("find.sock");
        let listener = std::os::unix::net::UnixListener::bind(&path).unwrap();
        let server = thread::spawn(move || {
            let (mut s, _) = listener.accept().unwrap();
            write_frame(&mut s, &Message::Hello(VERSION.into())).unwrap();
            assert!(matches!(
                *match read_frame::<Request>(&mut s).unwrap() {
                    Request::Client { request, .. } => request,
                    r => Box::new(r),
                },
                Request::Attach { .. }
            ));
            let mut t = vt::terminal(28, 4).unwrap();
            t.vt_write(b"needle first\r\n");
            for _ in 0..40 {
                t.vt_write(b"filler line\r\n");
            }
            t.vt_write(b"needle second\r\nneedle third");
            write_frame(
                &mut s,
                &Message::Snapshot {
                    seq: 1,
                    cols: 28,
                    rows: 4,
                    bytes: t.encode_snapshot_alloc(None).unwrap().unwrap().to_vec(),
                },
            )
            .unwrap();
            let mut byte = [0];
            assert_eq!(
                std::io::Read::read(&mut s, &mut byte).unwrap(),
                0,
                "find must never send PTY input"
            );
        });
        let mirror = Mirror::at("find".into(), path);
        let deadline = Instant::now() + Duration::from_secs(5);
        while mirror.display.lock().unwrap().generation == 0 {
            assert!(Instant::now() < deadline);
            thread::sleep(Duration::from_millis(5));
        }
        mirror.find(1, "needle".into());
        while mirror.search.status().busy {
            assert!(Instant::now() < deadline);
            thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(mirror.search.status().count, 3);
        for index in 0..3 {
            mirror.clear_selection();
            mirror.find_select(1, index);
            loop {
                assert!(!mirror.search.status().stale, "hit {index} became stale");
                if mirror.selected_text() == "needle" {
                    break;
                }
                assert!(
                    Instant::now() < deadline,
                    "hit {index} not highlighted: {:?}",
                    mirror.selected_text()
                );
                thread::sleep(Duration::from_millis(5));
            }
        }
        mirror.search.cancel();
        assert!(!mirror.search.status().busy);
        drop(mirror);
        server.join().unwrap();
    }
    #[test]
    fn delayed_resize_reply_cannot_mark_a_resumed_terminal_disconnected() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("mirror.sock");
        let listener = std::os::unix::net::UnixListener::bind(&path).unwrap();
        listener.set_nonblocking(true).unwrap();
        let accept = || {
            let deadline = Instant::now() + Duration::from_secs(5);
            let mut socket = loop {
                match listener.accept() {
                    Ok((socket, _)) => break socket,
                    Err(error)
                        if error.kind() == std::io::ErrorKind::WouldBlock
                            && Instant::now() < deadline =>
                    {
                        thread::sleep(Duration::from_millis(5));
                    }
                    Err(error) => panic!("missing mirror connection: {error}"),
                }
            };
            socket.set_nonblocking(false).unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            write_frame(&mut socket, &Message::Hello(VERSION.into())).unwrap();
            let Request::Client { request, .. } = read_frame(&mut socket).unwrap() else {
                panic!("missing client");
            };
            (socket, *request)
        };
        let frame = Message::Snapshot {
            seq: 0,
            cols: 20,
            rows: 4,
            bytes: vt::terminal(20, 4)
                .unwrap()
                .encode_snapshot_alloc(None)
                .unwrap()
                .unwrap()
                .to_vec(),
        };
        let mirror = Mirror::at("test".into(), path);
        let attach = |generation| {
            let (mut socket, request) = accept();
            assert!(matches!(request, Request::Attach { .. }));
            write_frame(&mut socket, &frame).unwrap();
            let deadline = Instant::now() + Duration::from_secs(5);
            while mirror.display.lock().unwrap().generation != generation {
                assert!(
                    Instant::now() < deadline,
                    "no snapshot for generation {generation}"
                );
                thread::sleep(Duration::from_millis(5));
            }
            socket
        };
        let resize = || {
            assert!(mirror.request(Request::Resize {
                pane: "test".into(),
                cols: 20,
                rows: 4
            }));
            let (socket, request) = accept();
            assert!(matches!(request, Request::Resize { .. }));
            socket
        };
        let first = attach(1);
        let mut delayed = resize();
        drop(first);
        let _resumed = attach(2);
        write_frame(
            &mut delayed,
            &Message::Error("sending on a disconnected channel".into()),
        )
        .unwrap();
        // Receiving the next resize proves the previous reply was processed.
        let mut next = resize();
        assert!(mirror.display.lock().unwrap().resize_error.is_none());
        assert!(mirror.display.lock().unwrap().error.is_none());
        write_frame(&mut next, &Message::Ok).unwrap();
    }
    #[test]
    fn sequence_gap_forces_fresh_snapshot_and_continues() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("mirror.sock");
        let listener = std::os::unix::net::UnixListener::bind(&path).unwrap();
        let server = thread::spawn(move || {
            let mut term = vt::terminal(30, 4).unwrap();
            term.vt_write(b"start");
            let attach = || {
                let (mut s, _) = listener.accept().unwrap();
                s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
                write_frame(&mut s, &Message::Hello(VERSION.into())).unwrap();
                assert!(matches!(
                    *match read_frame::<Request>(&mut s).unwrap() {
                        Request::Client { request, .. } => request,
                        r => Box::new(r),
                    },
                    Request::Attach { .. }
                ));
                s
            };
            let mut s = attach();
            write_frame(
                &mut s,
                &Message::Snapshot {
                    seq: 3,
                    cols: 30,
                    rows: 4,
                    bytes: term.encode_snapshot_alloc(None).unwrap().unwrap().to_vec(),
                },
            )
            .unwrap();
            write_frame(
                &mut s,
                &Message::Output {
                    seq: 8,
                    bytes: b"bad gap".to_vec(),
                },
            )
            .unwrap();
            let mut b = [0];
            assert_eq!(
                std::io::Read::read(&mut s, &mut b).unwrap(),
                0,
                "gap must close the stream"
            );
            term.vt_write(b" recovered");
            let mut s = attach();
            write_frame(
                &mut s,
                &Message::Snapshot {
                    seq: 8,
                    cols: 30,
                    rows: 4,
                    bytes: term.encode_snapshot_alloc(None).unwrap().unwrap().to_vec(),
                },
            )
            .unwrap();
            write_frame(
                &mut s,
                &Message::Output {
                    seq: 9,
                    bytes: " 界".as_bytes().to_vec(),
                },
            )
            .unwrap();
            let _ = std::io::Read::read(&mut s, &mut b);
        });
        let mirror = Mirror::at("test".into(), path);
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let d = mirror.display.lock().unwrap();
            let text = d
                .frame
                .cells
                .iter()
                .map(|c| c.text.as_str())
                .collect::<String>();
            if text.contains("start recovered 界") {
                assert!(d.error.is_none());
                assert_eq!(d.generation, 2);
                break;
            }
            assert!(
                Instant::now() < deadline,
                "mirror did not recover: {text:?} {:?}",
                d.error
            );
            drop(d);
            thread::sleep(Duration::from_millis(20));
        }
        drop(mirror);
        server.join().unwrap();
    }
}
