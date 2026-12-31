use super::*;
use std::ops::Range;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

struct Hit {
    at: Range<u64>,
    start: u64,
    text: String,
}

// Search by start byte. Overlap reads so UTF-8 and matches may straddle
// any transfer boundary, in either direction. Stop at the first hit.
fn search(
    size: u64,
    query: &str,
    step: i32,
    previous: Option<Range<u64>>,
    mut read: impl FnMut(u64, u64) -> Result<Vec<u8>>,
) -> Result<Option<Hit>> {
    let regex = glib::Regex::new(
        &glib::Regex::escape_string(query),
        glib::RegexCompileFlags::CASELESS,
        glib::RegexMatchFlags::empty(),
    )?
    .context("Invalid query")?;
    let reverse = step < 0;
    let pivot = match previous {
        Some(hit) if reverse => hit.start,
        Some(hit) if step > 0 => hit.end,
        _ if reverse => size,
        _ => 0,
    };
    let ranges = if reverse {
        [0..pivot, pivot..size]
    } else {
        [pivot..size, 0..pivot]
    };
    for mut range in ranges {
        while !range.is_empty() {
            let lo = if reverse {
                range.end.saturating_sub(PAGE).max(range.start)
            } else {
                range.start
            };
            let hi = if reverse {
                range.end
            } else {
                (lo + PAGE).min(range.end)
            };
            let end = (hi + 4 * query.len() as u64).min(size);
            let (start, text) = decode(lo, &read(lo, end - lo)?, size)?;
            let text = glib::GString::from(text);
            let matches = regex.match_(text.as_gstr(), glib::RegexMatchFlags::empty())?;
            let mut last = None;
            while let Some((a, b)) = matches.fetch_pos(0) {
                if start + a as u64 >= hi {
                    break;
                }
                last = Some(start + a as u64..start + b as u64);
                if !reverse || !matches.next()? {
                    break;
                }
            }
            if let Some(at) = last {
                return Ok(Some(Hit {
                    at,
                    start,
                    text: text.to_string(),
                }));
            }
            if reverse {
                range.end = lo;
            } else {
                range.start = hi;
            }
        }
    }
    Ok(None)
}

impl Window {
    pub fn visible(&self) -> bool {
        self.view.upgrade().is_some_and(|v| v.is_mapped())
    }

    pub fn clear_find(&self) {
        if self.hit.take().is_some()
            && let Some(view) = self.view.upgrade()
        {
            let buf = view.buffer();
            buf.place_cursor(&buf.iter_at_offset(buf.cursor_position()));
        }
    }

    pub fn find(
        self: &Rc<Self>,
        query: String,
        step: i32,
        cancel: Arc<AtomicBool>,
        reply: impl Fn(&str) + 'static,
    ) {
        let previous = self.hit.borrow().clone();
        if query.is_empty() || step == 0 {
            self.clear_find();
        }
        if query.is_empty() {
            return reply("");
        }
        let Some(owner) = self.owner.upgrade() else {
            return;
        };
        let pane = owner.pane.clone();
        let info = self.info.clone();
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let stop = cancel.clone();
            let result = gio::spawn_blocking(move || {
                search(info.size, &query, step, previous, |lo, len| {
                    anyhow::ensure!(!stop.load(Ordering::Relaxed), "Cancelled");
                    chunk(&pane, &info, lo, len)
                })
            })
            .await;
            let Some(state) = weak.upgrade().filter(|_| !cancel.load(Ordering::Relaxed)) else {
                return;
            };
            let Ok(Ok(hit)) = result else {
                return reply("Find failed");
            };
            let Some(hit) = hit else {
                return reply("No match");
            };
            let Some(view) = state.view.upgrade() else {
                return;
            };
            let buffer = view.buffer();
            state.epoch.set(state.epoch.get().wrapping_add(1));
            state.busy.set(true);
            state.loading.set_visible(false);
            let first = state.pages.borrow().front().unwrap().0;
            let last = state.pages.borrow().back().unwrap().1;
            let (start, text) = if hit.at.start >= first && hit.at.end <= last {
                (
                    first,
                    buffer
                        .text(&buffer.start_iter(), &buffer.end_iter(), true)
                        .to_string(),
                )
            } else {
                if let Some(paint) = &state.syntax {
                    paint.reset();
                }
                buffer.set_text(&hit.text);
                state.first_line.set((hit.start == 0).then_some(1));
                state.marks.queue_draw();
                state.pages.replace(VecDeque::from([(
                    hit.start,
                    hit.start + hit.text.len() as u64,
                    buffer.char_count(),
                )]));
                (hit.start, hit.text)
            };
            let iter =
                |pos| buffer.iter_at_offset(text[..(pos - start) as usize].chars().count() as i32);
            let mut a = iter(hit.at.start);
            buffer.select_range(&a, &iter(hit.at.end));
            state.hit.replace(Some(hit.at));
            state.busy.set(false);
            view.scroll_to_iter(&mut a, 0.1, true, 0., 0.4);
            if let Some(paint) = &state.syntax {
                paint.update(&view, &state.marks);
            }
            reply("");
        });
    }
}

#[test]
fn raw_find_crosses_pages_and_wraps() {
    let mut text = "a".repeat(PAGE as usize - 2);
    text.push_str("Malmö ... MALMÖ");
    let find = |step, previous| {
        search(text.len() as u64, "Malmö", step, previous, |lo, len| {
            Ok(text.as_bytes()[lo as usize..(lo + len) as usize].to_vec())
        })
        .unwrap()
        .unwrap()
        .at
    };
    let first = find(0, None);
    assert_eq!(first.start, PAGE - 2);
    let next = find(1, Some(first.clone()));
    assert!(next.start > first.start);
    assert_eq!(find(-1, Some(first.clone())), next);
    assert_eq!(find(1, Some(next)), first);
}
