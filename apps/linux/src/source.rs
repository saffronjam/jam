//! A file surface retains up to four contiguous pages and keeps GTK text marks across edits.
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
    rc::Rc,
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

struct Window {
    pages: RefCell<VecDeque<(u64, u64, i32)>>,
    pane: String,
    info: PreviewFile,
    busy: Cell<bool>,
    view: glib::WeakRef<gtk::TextView>,
    syntax: Option<crate::syntax::Highlight>,
}
impl Window {
    fn scroll(self: &Rc<Self>, adjustment: &gtk::Adjustment) {
        let Some(view) = self.view.upgrade().filter(|v| v.is_mapped()) else {
            return;
        };
        if let Some(paint) = &self.syntax {
            paint.update(&view);
        }
        if self.busy.get() || adjustment.page_size() < 1. {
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
        let pane = self.pane.clone();
        let info = self.info.clone();
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let result = gio::spawn_blocking(move || -> Result<_> {
                let bytes = chunk(&pane, &info, lo, hi - lo)?;
                decode(lo, &bytes, info.size)
            })
            .await;
            let Some(this) = weak.upgrade() else { return };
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
                        scroll.set_child(Some(&crate::usage::text(&message)));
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
            let mark = view.iter_at_location(top.x(), top.y()).map(|it| {
                (
                    buf.create_mark(None, &it, false),
                    top.y() - view.iter_location(&it).y(),
                )
            });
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
                    if let Some((mark, offset)) = &mark {
                        let it = buf.iter_at_mark(mark);
                        adj.set_value(f64::from(view.iter_location(&it).y() + offset));
                        buf.delete_mark(mark);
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
pub fn attach(
    view: &gtk::TextView,
    scroll: &gtk::ScrolledWindow,
    pane: &str,
    info: &PreviewFile,
    offset: u64,
    source: &str,
    theme: Theme,
) {
    let state = Rc::new(Window {
        pages: RefCell::new(
            [(
                offset,
                offset + source.len() as u64,
                source.chars().count() as i32,
            )]
            .into(),
        ),
        info: info.clone(),
        pane: pane.into(),
        busy: Cell::new(false),
        view: view.downgrade(),
        syntax: crate::syntax::Highlight::new(view, language(&info.path), theme),
    });
    let adj = scroll.vadjustment();
    adj.connect_value_changed(glib::clone!(
        #[strong]
        state,
        move |a| state.scroll(a)
    ));
    view.connect_map(glib::clone!(
        #[weak]
        adj,
        move |_| {
            glib::idle_add_local_once(glib::clone!(
                #[weak]
                adj,
                #[strong]
                state,
                move || state.scroll(&adj)
            ));
        }
    ));
}
