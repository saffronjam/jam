//! Run the same bundled Prism tokenizer as the Mac client on a background thread.
use crate::theme::Theme;
use anyhow::Result;
use glib::translate::{ToGlibPtr, from_glib_full};
use gtk::{glib, prelude::*};
use jam_core::file_preview::source::{Layout, layout};
use libloading::Library;
use std::{
    cell::{Cell, RefCell},
    ffi::c_char,
    rc::Rc,
    sync::{OnceLock, mpsc},
};

struct Engine {
    context: glib::Object,
    eval: unsafe extern "C" fn(
        *mut glib::gobject_ffi::GObject,
        *const c_char,
        isize,
    ) -> *mut glib::gobject_ffi::GObject,
    json: unsafe extern "C" fn(*mut glib::gobject_ffi::GObject, u32) -> *mut c_char,
    _lib: Library,
}
impl Engine {
    fn new() -> Result<Self> {
        let dir = crate::markdown::assets()?;
        let scripts = std::fs::read_to_string(dir.join("prism.min.js"))?
            + "\n"
            + &std::fs::read_to_string(dir.join("syntax.js"))?;
        // These are the JSC 6.0 GObject ABI functions. The engine is owned only by the tokenizer thread.
        let engine = unsafe {
            let lib = Library::new("libjavascriptcoregtk-6.0.so.1")?;
            let new = lib.get::<unsafe extern "C" fn() -> *mut glib::gobject_ffi::GObject>(
                b"jsc_context_new\0",
            )?;
            Self {
                context: from_glib_full(new()),
                eval: *lib.get(b"jsc_context_evaluate\0")?,
                json: *lib.get(b"jsc_value_to_json\0")?,
                _lib: lib,
            }
        };
        engine.evaluate(&scripts);
        Ok(engine)
    }
    fn evaluate(&self, js: &str) -> glib::Object {
        unsafe {
            from_glib_full((self.eval)(
                self.context.to_glib_none().0,
                js.as_ptr().cast(),
                js.len() as isize,
            ))
        }
    }
    fn ranges(&self, language: &str, source: &str) -> Vec<i32> {
        let Ok(text) = serde_json::to_string(source) else {
            return vec![];
        };
        let code = format!("previewSyntaxRanges({text},'{language}')");
        let value = self.evaluate(&code);
        let json = unsafe {
            from_glib_full::<_, Option<glib::GString>>((self.json)(value.to_glib_none().0, 0))
        };
        json.and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }
}
type Job = (
    &'static str,
    String,
    futures_channel::oneshot::Sender<(Vec<i32>, Layout)>,
);
fn worker() -> &'static mpsc::Sender<Job> {
    static WORKER: OnceLock<mpsc::Sender<Job>> = OnceLock::new();
    WORKER.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<Job>();
        crate::markdown::initialize_on_main_thread();
        std::thread::spawn(move || {
            let engine = Engine::new()
                .inspect_err(|error| jam_log::warn!("Preview tokenizer: {error}"))
                .ok();
            for (lang, source, reply) in rx {
                if !reply.is_canceled() {
                    let spans = engine
                        .as_ref()
                        .map(|e| e.ranges(lang, &source))
                        .unwrap_or_default();
                    let _ = reply.send((spans, layout(lang, &source)));
                }
            }
        });
        tx
    })
}
pub struct Highlight {
    tags: Vec<gtk::TextTag>,
    guides: Rc<RefCell<Vec<(i32, u64)>>>,
    language: &'static str,
    covered: Cell<(i32, i32)>,
    pending: RefCell<Option<futures_util::future::AbortHandle>>,
}
impl Highlight {
    pub fn new(view: &gtk::TextView, language: &'static str, theme: Theme) -> Option<Self> {
        if language.is_empty() {
            return None;
        }
        let colors = theme.syntax(adw::StyleManager::default().is_dark());
        let tags = colors
            .iter()
            .map(|color| {
                let tag = gtk::TextTag::builder().foreground(color).build();
                view.buffer().tag_table().add(&tag);
                tag
            })
            .collect();
        Some(Self {
            tags,
            guides: Default::default(),
            language,
            covered: Default::default(),
            pending: Default::default(),
        })
    }
    pub fn apply_theme(&self, theme: Theme) {
        for (tag, color) in self
            .tags
            .iter()
            .zip(theme.syntax(adw::StyleManager::default().is_dark()))
        {
            tag.set_foreground(Some(&color));
        }
    }

    pub fn guides(&self, offset: i32) -> u64 {
        let lines = self.guides.borrow();
        lines
            .binary_search_by_key(&offset, |line| line.0)
            .map(|i| lines[i].1)
            .unwrap_or(0)
    }
    pub fn reset(&self) {
        self.guides.borrow_mut().clear();
        self.cancel();
    }
    fn cancel(&self) {
        self.covered.set((0, 0));
        if let Some(h) = self.pending.take() {
            h.abort();
        }
    }
    pub fn update(&self, view: &gtk::TextView, marks: &gtk::DrawingArea) {
        let rect = view.visible_rect();
        if rect.width() <= 0 || rect.height() <= 0 {
            return;
        }
        let buf = view.buffer();
        let total = buf.char_count();
        let bottom =
            crate::source::nearest(view, rect.x() + rect.width(), rect.y() + rect.height())
                .offset();
        let start = crate::source::nearest(view, rect.x(), rect.y()).offset();
        let (lo, hi) = self.covered.get();
        if start >= lo && bottom <= hi {
            return;
        }
        // Keep the previous guides visible until the overlapping excerpt arrives.
        self.cancel();
        let lo = (start - 4096).max(0);
        let hi = (bottom + 4096).min(total);
        self.covered.set((lo, hi));
        let base = (lo - 16384).max(0);
        let end = (hi + 16384).min(total);
        let source = buf
            .text(&buf.iter_at_offset(base), &buf.iter_at_offset(end), false)
            .to_string();
        let mut offsets = vec![];
        for (i, c) in source.chars().enumerate() {
            offsets.extend(std::iter::repeat_n(base + i as i32, c.len_utf16()));
        }
        offsets.push(end);
        let (tx, rx) = futures_channel::oneshot::channel();
        if worker().send((self.language, source, tx)).is_err() {
            return;
        }
        let (handle, reg) = futures_util::future::AbortHandle::new_pair();
        self.pending.replace(Some(handle));
        let tags = self.tags.clone();
        let weak = buf.downgrade();
        let marks = marks.downgrade();
        let guides = self.guides.clone();
        glib::spawn_future_local(async move {
            let Ok(Ok((mut spans, layout))) = futures_util::future::Abortable::new(rx, reg).await
            else {
                return;
            };
            let Some(buf) = weak.upgrade() else { return };
            guides.replace(
                layout
                    .guides
                    .into_iter()
                    .map(|(i, mask)| (offsets[i], mask))
                    .collect(),
            );
            if let Some(marks) = marks.upgrade() {
                marks.queue_draw();
            }
            // The type color has priority over Prism's default key color.
            for (start, length) in layout.headings {
                spans.extend([start as i32, length as i32, 6]);
            }
            for tag in &tags {
                buf.remove_tag(tag, &buf.iter_at_offset(lo), &buf.iter_at_offset(hi));
            }
            for span in spans.chunks_exact(3) {
                if let (Some(a), Some(b), Some(tag)) = (
                    offsets.get(span[0] as usize),
                    offsets.get((span[0] + span[1]) as usize),
                    tags.get(span[2] as usize),
                ) {
                    let (a, b) = ((*a).max(lo), (*b).min(hi));
                    if a < b {
                        buf.apply_tag(tag, &buf.iter_at_offset(a), &buf.iter_at_offset(b));
                    }
                }
            }
        });
    }
}
impl Drop for Highlight {
    fn drop(&mut self) {
        self.reset();
    }
}
