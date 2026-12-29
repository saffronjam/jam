//! A file surface retains up to four contiguous pages and keeps GTK text marks across edits.
mod find;
use crate::{
    preview::{PAGE, chunk},
    theme::Theme,
};
use anyhow::{Context, Result};
use gtk::{gio, glib, prelude::*};
use jam_core::file_preview::PreviewFile;
use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
    path::Path,
    rc::{Rc, Weak},
};

pub fn language(path: &Path) -> &'static str {
    let name = path
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .to_lowercase();
    if name == "dockerfile" || name.starts_with("dockerfile.") {
        return "docker";
    }
    if name.starts_with(".env.") {
        return "bash";
    }
    match name.as_str() {
        "makefile" | "gnumakefile" => return "makefile",
        "cargo.lock" => return "toml",
        ".gitconfig" | ".editorconfig" => return "ini",
        ".bashrc" | ".bash_profile" | ".zshrc" | ".env" => return "bash",
        _ => {}
    }
    match name.rsplit_once('.').map(|(_, e)| e).unwrap_or("") {
        "md" | "markdown" => "markdown",
        "rs" => "rust",
        "ts" | "mts" | "cts" => "typescript",
        "tsx" => "tsx",
        "js" | "mjs" | "cjs" => "javascript",
        "jsx" => "jsx",
        "json" | "jsonc" | "ipynb" => "json",
        "toml" => "toml",
        "yaml" | "yml" => "yaml",
        "ini" | "cfg" => "ini",
        "py" | "pyi" => "python",
        "sh" | "zsh" | "bash" => "bash",
        "go" => "go",
        "swift" => "swift",
        "c" | "h" => "c",
        "cc" | "cpp" | "hpp" => "cpp",
        "java" => "java",
        "rb" => "ruby",
        "sql" => "sql",
        "css" => "css",
        "html" | "htm" | "xml" | "svg" | "plist" => "markup",
        "diff" | "patch" => "diff",
        "mk" => "makefile",
        _ => "",
    }
}

pub fn decode(start: u64, bytes: &[u8], size: u64) -> Result<(u64, String)> {
    let skip = if start > 0 {
        bytes
            .iter()
            .take(3)
            .take_while(|b| **b & 0xc0 == 0x80)
            .count()
    } else {
        0
    };
    let text = &bytes[skip..];
    let text = match std::str::from_utf8(text) {
        Ok(v) => v,
        Err(e) if e.error_len().is_none() && start + (bytes.len() as u64) < size => {
            std::str::from_utf8(&text[..e.valid_up_to()])?
        }
        Err(e) => return Err(e).context("The file is not UTF-8 text."),
    };
    Ok((start + skip as u64, text.into()))
}

/// GTK returns the nearest buffer position even for a margin, whitespace or an empty line.
pub(super) fn nearest(view: &gtk::TextView, x: i32, y: i32) -> gtk::TextIter {
    use glib::translate::{ToGlibPtr, ToGlibPtrMut, Uninitialized};
    unsafe {
        let mut iter = gtk::TextIter::uninitialized();
        gtk::ffi::gtk_text_view_get_iter_at_location(
            view.to_glib_none().0,
            iter.to_glib_none_mut().0,
            x,
            y,
        );
        iter
    }
}

pub(super) struct Snapshot {
    text: String,
    pages: VecDeque<(u64, u64, i32)>,
    anchor: i32,
}
pub(super) struct Window {
    pages: RefCell<VecDeque<(u64, u64, i32)>>,
    owner: Weak<crate::preview::Drawer>,
    info: PreviewFile,
    initial_anchor: Cell<Option<i32>>,
    busy: Cell<bool>,
    epoch: Cell<u64>,
    hit: RefCell<Option<std::ops::Range<u64>>>,
    pub(super) loading: gtk::Spinner,
    view: glib::WeakRef<gtk::TextView>,
    syntax: Option<crate::syntax::Highlight>,
}
impl Window {
    pub fn snapshot(&self) -> Option<Snapshot> {
        let view = self.view.upgrade()?;
        let buf = view.buffer();
        let top = view.visible_rect();
        Some(Snapshot {
            text: buf.text(&buf.start_iter(), &buf.end_iter(), true).into(),
            pages: self.pages.borrow().clone(),
            anchor: nearest(&view, top.x(), top.y()).offset(),
        })
    }

    pub fn apply_theme(&self, theme: Theme) {
        if let Some(paint) = &self.syntax {
            paint.apply_theme(theme);
        }
    }

    fn scroll(self: &Rc<Self>, adjustment: &gtk::Adjustment) {
        let Some(view) = self.view.upgrade().filter(|v| v.is_mapped()) else {
            return;
        };
        // Raw may map before its first allocation. Scrolling to an iter then
        // leaves GTK with a zero-width horizontal page even after layout.
        if adjustment.page_size() < 1. || view.width() <= 0 {
            return;
        }
        if let Some(anchor) = self.initial_anchor.take() {
            // The adjustment can change inside size_allocate. Let that allocation finish.
            glib::idle_add_local_once(glib::clone!(
                #[weak]
                view,
                move || {
                    let buf = view.buffer();
                    let mark = buf.create_mark(None, &buf.iter_at_offset(anchor), true);
                    view.scroll_to_mark(&mark, 0., true, 0., 0.);
                    buf.delete_mark(&mark);
                }
            ));
        }
        if let Some(paint) = &self.syntax {
            paint.update(&view);
        }
        if self.busy.get() {
            return;
        }
        let (start, end) = {
            let pages = self.pages.borrow();
            (pages.front().unwrap().0, pages.back().unwrap().1)
        };
        let before = start > 0 && adjustment.value() < adjustment.page_size().max(64.);
        let after = end < self.info.size
            && adjustment.value() + 2. * adjustment.page_size() >= adjustment.upper();
        if !before && !after {
            return;
        }
        let (lo, hi) = if before {
            (start.saturating_sub(PAGE), start)
        } else {
            (end, (end + PAGE).min(self.info.size))
        };
        self.busy.set(true);
        let Some(owner) = self.owner.upgrade() else {
            return;
        };
        let pane = owner.pane.clone();
        self.loading.set_visible(true);
        let info = self.info.clone();
        let epoch = self.epoch.get();
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let result = gio::spawn_blocking(move || -> Result<_> {
                let bytes = chunk(&pane, &info, lo, hi - lo)?;
                decode(lo, &bytes, info.size)
            })
            .await;
            let Some(this) = weak.upgrade().filter(|s| s.epoch.get() == epoch) else {
                return;
            };
            this.loading.set_visible(false);
            let Some(view) = this.view.upgrade() else {
                return;
            };
            let (lo, text) = match result {
                Ok(Ok(v)) => v,
                error => {
                    let message = match error {
                        Ok(Err(e)) => e.to_string(),
                        _ => "File reader stopped".into(),
                    };
                    if let Some(scroll) = view
                        .ancestor(gtk::ScrolledWindow::static_type())
                        .and_downcast::<gtk::ScrolledWindow>()
                    {
                        crate::preview::show_error(
                            &scroll,
                            &message,
                            this.owner.upgrade().map(|d| d.reload_button()),
                        );
                    }
                    return;
                }
            };
            let Some(adj) = view.vadjustment() else {
                return;
            };
            if !view.is_mapped()
                || (before && adj.value() > adj.page_size())
                || (!before && adj.value() + 2. * adj.page_size() < adj.upper())
            {
                this.busy.set(false);
                this.scroll(&adj);
                return;
            }
            let buf = view.buffer();
            let top = view.visible_rect();
            let it = nearest(&view, top.x(), top.y());
            let mark = buf.create_mark(None, &it, false);
            let offset = top.y() - view.iter_location(&it).y();
            let mut pages = this.pages.borrow_mut();
            let page = (lo, lo + text.len() as u64, text.chars().count() as i32);
            if before {
                buf.insert(&mut buf.start_iter(), &text);
                pages.push_front(page);
            } else {
                buf.insert(&mut buf.end_iter(), &text);
                pages.push_back(page);
            }
            if pages.len() > 4 {
                if before {
                    let removed = pages.pop_back().unwrap().2;
                    buf.delete(
                        &mut buf.iter_at_offset(buf.char_count() - removed),
                        &mut buf.end_iter(),
                    );
                } else {
                    let removed = pages.pop_front().unwrap().2;
                    buf.delete(&mut buf.start_iter(), &mut buf.iter_at_offset(removed));
                }
            }
            drop(pages);
            if let Some(paint) = &this.syntax {
                paint.reset();
            }
            view.add_tick_callback(glib::clone!(
                #[weak]
                this,
                #[upgrade_or]
                glib::ControlFlow::Break,
                move |view, _| {
                    {
                        if this.epoch.get() != epoch {
                            return glib::ControlFlow::Break;
                        }
                        let it = buf.iter_at_mark(&mark);
                        adj.set_value(f64::from(view.iter_location(&it).y() + offset));
                        buf.delete_mark(&mark);
                    }
                    this.busy.set(false);
                    if let Some(paint) = &this.syntax {
                        paint.update(view);
                    }
                    glib::ControlFlow::Break
                }
            ));
        });
    }
}
pub(super) fn attach(
    view: &gtk::TextView,
    owner: Weak<crate::preview::Drawer>,
    info: &PreviewFile,
    offset: u64,
    source: &str,
    theme: Theme,
    snapshot: Option<Snapshot>,
) -> Rc<Window> {
    let anchor = snapshot.as_ref().map(|s| s.anchor);
    let pages = if let Some(snapshot) = snapshot {
        view.buffer().set_text(&snapshot.text);
        snapshot.pages
    } else {
        [(
            offset,
            offset + source.len() as u64,
            source.chars().count() as i32,
        )]
        .into()
    };
    let loading = crate::preview::loading_spinner();
    loading.set_visible(false);
    let state = Rc::new(Window {
        loading,
        pages: RefCell::new(pages),
        info: info.clone(),
        owner,
        initial_anchor: Cell::new(anchor.filter(|&offset| offset > 0)),
        busy: Cell::new(false),
        epoch: Default::default(),
        hit: Default::default(),
        view: view.downgrade(),
        syntax: crate::syntax::Highlight::new(view, language(&info.path), theme),
    });
    let adj = view.vadjustment().expect("source is in a scrolled window");
    adj.connect_value_changed(glib::clone!(
        #[strong]
        state,
        move |a| state.scroll(a)
    ));
    adj.connect_changed(glib::clone!(
        #[weak]
        state,
        move |adj| {
            state.scroll(adj);
        }
    ));
    view.connect_map(glib::clone!(
        #[strong]
        state,
        #[weak]
        adj,
        move |_| state.scroll(&adj)
    ));
    state
}

#[gtk::test]
fn raw_preview_restores_the_top_line_only_after_layout() {
    let line = "a line of source text\n";
    let text = line.repeat(500);
    let info = PreviewFile {
        path: "notes.txt".into(),
        size: text.len() as u64,
        version: String::new(),
        data: None,
        offset: None,
        git: None,
    };
    let view = gtk::TextView::builder()
        .wrap_mode(gtk::WrapMode::WordChar)
        .left_margin(8)
        .build();
    let scroll = gtk::ScrolledWindow::builder().child(&view).build();
    let stack = gtk::Stack::new();
    stack.add_named(&gtk::Label::new(Some("Formatted")), Some("formatted"));
    stack.add_named(&scroll, Some("raw"));
    let anchor = 202 * line.len() as i32;
    let snapshot = Snapshot {
        pages: [(0, info.size, text.len() as i32)].into(),
        text,
        anchor,
    };
    let state = attach(
        &view,
        Weak::new(),
        &info,
        0,
        "",
        Theme::default(),
        Some(snapshot),
    );
    let window = gtk::Window::builder()
        .default_width(640)
        .default_height(200)
        .child(&stack)
        .build();
    window.present();
    stack.set_visible_child_name("raw");
    assert_eq!(state.initial_anchor.get(), Some(anchor));
    // GTK resolves the mark as it validates the wrapped text over successive frames.
    let top_line = || nearest(&view, 8, view.visible_rect().y()).line();
    let context = glib::MainContext::default();
    let clock = window.frame_clock().unwrap();
    let start = clock.frame_counter();
    window.add_tick_callback(|_, _| glib::ControlFlow::Continue);
    while clock.frame_counter() - start < 120 && top_line() != 202 {
        context.iteration(true);
    }
    assert_eq!(state.initial_anchor.get(), None);
    let horizontal = scroll.hadjustment();
    assert_eq!(horizontal.page_size(), view.width() as f64);
    assert_eq!(horizontal.upper(), horizontal.page_size());
    assert_eq!(horizontal.value(), 0.);
    assert_eq!(top_line(), 202);
    window.destroy();
}
