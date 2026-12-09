//! Pointer coordinates are viewport-relative. The selection and its anchor
//! belong to the mirror's VT, which also owns the scrollback pages.
use anyhow::Result;
use libghostty_vt::{
    Terminal,
    fmt::Formatter,
    grid_ref::TrackedGridRef,
    point::{Coordinate, Point},
    screen::Screen,
    selection::{SelectWordOptions, Selection},
    terminal::ScrollViewport,
};
use std::time::{Duration, Instant};

#[derive(Clone, Copy)]
pub(super) struct Cell {
    pub x: i32,
    pub y: i32,
}

impl Cell {
    fn viewport(self, term: &Terminal<'_, '_>) -> Result<Point> {
        Ok(Point::Viewport(Coordinate {
            x: self.x.clamp(0, i32::from(term.cols()?) - 1) as u16,
            y: self.y.clamp(0, i32::from(term.rows()?) - 1) as u32,
        }))
    }
}

pub(super) struct Drag {
    anchor: TrackedGridRef,
    screen: Screen,
    pointer: Cell,
    edge: isize,
    tick: Option<Instant>,
}

impl Drag {
    const INTERVAL: Duration = Duration::from_millis(50);

    pub fn begin(term: &Terminal<'_, '_>, pointer: Cell, word: bool) -> Result<Self> {
        let point = pointer.viewport(term)?;
        let word = if word {
            term.select_word(SelectWordOptions::new(term.grid_ref(point)?))?
        } else {
            None
        };
        term.set_selection(word.as_ref())?;
        Ok(Self {
            anchor: term.track_grid_ref(point)?,
            screen: term.active_screen()?,
            pointer,
            edge: 0,
            tick: None,
        })
    }

    pub fn on_screen(&self, term: &Terminal<'_, '_>) -> Result<bool> {
        Ok(term.active_screen()? == self.screen)
    }

    pub fn extend(&self, term: &Terminal<'_, '_>) -> Result<()> {
        if self.on_screen(term)?
            && let Some(anchor) = self.anchor.snapshot(term)?
        {
            let end = term.grid_ref(self.pointer.viewport(term)?)?;
            term.set_selection(Some(&Selection::new(anchor, end, false)))?;
        }
        Ok(())
    }

    pub fn motion(
        &mut self,
        term: &Terminal<'_, '_>,
        pointer: Cell,
        autoscroll: bool,
    ) -> Result<()> {
        self.pointer = pointer;
        self.extend(term)?;
        let last = i32::from(term.rows()?) - 1;
        self.edge = if !autoscroll || last == 0 {
            0
        } else if pointer.y <= 0 {
            -1
        } else if pointer.y >= last {
            1
        } else {
            0
        };
        if self.edge == 0 {
            self.tick = None;
        } else {
            self.tick
                .get_or_insert_with(|| Instant::now() + Self::INTERVAL);
        }
        Ok(())
    }

    pub fn next_tick(&self) -> Option<Instant> {
        self.tick
    }

    pub fn tick(&mut self, term: &mut Terminal<'_, '_>) -> Result<bool> {
        if self.tick.is_none_or(|at| Instant::now() < at) {
            return Ok(false);
        }
        self.tick = None;
        if !self.on_screen(term)? {
            return Ok(false);
        }
        let before = term.scrollbar()?.offset;
        term.scroll_viewport(ScrollViewport::Delta(self.edge));
        if term.scrollbar()?.offset == before {
            return Ok(false);
        }
        self.extend(term)?;
        self.tick = Some(Instant::now() + Self::INTERVAL);
        Ok(true)
    }
}

pub(super) fn selected_text(term: &Terminal<'_, '_>) -> Result<String> {
    let Some(mut formatter) = Formatter::new_selection(term)? else {
        return Ok(String::new());
    };
    formatter.set_unwrap(true)?.set_trim(true)?;
    let bytes = formatter.format_alloc(None)?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vt;

    #[test]
    fn word_selection_highlights_and_copies_wide_cells() {
        let mut term = vt::terminal(16, 3).unwrap();
        term.vt_write("🦀 café".as_bytes());
        for (x, expected, range) in [(0, "🦀", (0, 1)), (1, "🦀", (0, 1)), (4, "café", (3, 6))]
        {
            Drag::begin(&term, Cell { x, y: 0 }, true).unwrap();
            assert_eq!(selected_text(&term).unwrap(), expected);
            assert_eq!(vt::frame(&term).unwrap().selection, Some(range));
        }
    }

    #[test]
    fn drag_across_scrollback_projects_only_visible_cells_and_copies_wrapped_text() {
        let mut term = vt::terminal(6, 3).unwrap();
        term.vt_write("first\r\nwrapped界end\r\nlast\r\nbottom".as_bytes());
        term.scroll_viewport(ScrollViewport::Top);
        let drag = Drag::begin(&term, Cell { x: 0, y: 0 }, false).unwrap();
        term.scroll_viewport(ScrollViewport::Bottom);
        drag.extend(&term).unwrap();
        assert_eq!(selected_text(&term).unwrap(), "first\nwrapped");
        assert_eq!(vt::frame(&term).unwrap().selection, Some((0, 0)));

        let mut reverse = Drag::begin(&term, Cell { x: 3, y: 1 }, false).unwrap();
        term.scroll_viewport(ScrollViewport::Top);
        reverse.motion(&term, Cell { x: 0, y: 0 }, false).unwrap();
        assert_eq!(selected_text(&term).unwrap(), "first\nwrapped界end\nlast");
        assert_eq!(vt::frame(&term).unwrap().selection, Some((0, 17)));
    }
}
