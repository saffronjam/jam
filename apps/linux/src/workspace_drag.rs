use crate::{session::Selection, window::Desktop};
use gtk::{glib, prelude::*};
use jam_client::endpoint;
use std::{cell::RefCell, collections::HashMap, rc::Rc};

struct Drag {
    layout: crate::window::LayoutDrag,
    source: String,
    blocks: Vec<std::ops::Range<usize>>,
    before: Vec<gtk::ListBoxRow>,
    source_center: f64,
    origin: usize,
    grab: Option<Grab>,
    slot_tops: Vec<f64>,
    other_centers: Vec<f64>,
    index: usize,
}

/// Only offset the presentation inside the row. The row itself can be sliding
/// independently, and neither transform should change the frozen drop targets.
struct Grab {
    row: gtk::ListBoxRow,
    content: gtk::Widget,
    css: gtk::CssProvider,
    cancel_key: gtk::EventControllerKey,
}

fn resisted_offset(distance: f64) -> f64 {
    8. * (distance / 8.).tanh()
}

// GTK 4.14 only supports widget-scoped style providers through StyleContext.
#[allow(deprecated)]
impl Grab {
    fn new(row: &gtk::ListBoxRow, gesture: &gtk::GestureDrag) -> Option<Self> {
        let content = row.child()?;
        let root = row.root()?.downcast::<gtk::Window>().ok()?;
        let cancel_key = gtk::EventControllerKey::new();
        cancel_key.set_propagation_phase(gtk::PropagationPhase::Capture);
        cancel_key.connect_key_pressed(glib::clone!(
            #[weak]
            gesture,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_, key, _, _| {
                if key != gtk::gdk::Key::Escape {
                    return glib::Propagation::Proceed;
                }
                gesture.reset();
                glib::Propagation::Stop
            }
        ));
        root.add_controller(cancel_key.clone());
        let css = gtk::CssProvider::new();
        content
            .style_context()
            .add_provider(&css, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION + 1);
        row.add_css_class("jam-grabbed");
        Some(Self {
            row: row.clone(),
            content,
            css,
            cancel_key,
        })
    }

    fn track(&self, distance: f64) {
        if self.content.settings().is_gtk_enable_animations() {
            let offset = resisted_offset(distance);
            self.css.load_from_string(&format!(
                "revealer {{ transform: translateY({offset:.2}px); }}"
            ));
        }
    }
}

#[allow(deprecated)]
impl Drop for Grab {
    fn drop(&mut self) {
        self.row.remove_css_class("jam-grabbed");
        self.content.style_context().remove_provider(&self.css);
        if let Some(window) = self.cancel_key.widget() {
            window.remove_controller(&self.cancel_key);
        }
    }
}

struct Slide {
    css: gtk::CssProvider,
    start: f64,
    offset: f64,
    started: i64,
}

#[derive(Default)]
struct Slides {
    moving: HashMap<gtk::ListBoxRow, Slide>,
    running: bool,
}

// GTK 4.14 has no replacement for a provider scoped to a single widget.
#[allow(deprecated)]
fn place(list: &gtk::ListBox, rows: &[gtk::ListBoxRow], slides: &Rc<RefCell<Slides>>) {
    let current: Vec<_> = (0..).map_while(|i| list.row_at_index(i)).collect();
    if current == rows {
        return;
    }
    let mut top = 0;
    let old_tops: HashMap<_, _> = current
        .iter()
        .map(|row| {
            let y = top;
            top += row.height();
            (row, y)
        })
        .collect();
    let now = glib::monotonic_time();
    let animate = list.settings().is_gtk_enable_animations();
    let mut movement = slides.borrow_mut();
    top = 0;
    for row in rows {
        let delta = old_tops[row] - top;
        top += row.height();
        if animate && delta != 0 {
            let slide = movement.moving.entry(row.clone()).or_insert_with(|| {
                let css = gtk::CssProvider::new();
                row.style_context()
                    .add_provider(&css, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION + 1);
                Slide {
                    css,
                    start: 0.,
                    offset: 0.,
                    started: now,
                }
            });
            // Retarget this row from its last painted position. Siblings
            // already moving to their final slot keep their own clock.
            slide.start = slide.offset + f64::from(delta);
            slide.started = now;
            slide.paint(slide.start);
        }
    }

    // Sorting changes the layout in place. The selection, accessible objects,
    // revealers and gesture stay attached throughout the move.
    let rank: HashMap<_, _> = rows
        .iter()
        .cloned()
        .enumerate()
        .map(|(i, r)| (r, i))
        .collect();
    list.set_sort_func(move |a, b| rank[a].cmp(&rank[b]).into());
    list.unset_sort_func();
    if movement.running || movement.moving.is_empty() {
        return;
    }
    movement.running = true;
    let slides = slides.clone();
    list.add_tick_callback(move |list, clock| {
        let mut movement = slides.borrow_mut();
        let animate = list.settings().is_gtk_enable_animations();
        movement.moving.retain(|row, slide| {
            let t = ((clock.frame_time() - slide.started) as f64 / 220_000.).clamp(0., 1.);
            if !animate || t == 1. {
                row.style_context().remove_provider(&slide.css);
                return false;
            }
            slide.paint(slide.start * (1. - crate::motion::ease(t)));
            true
        });
        movement.running = !movement.moving.is_empty();
        movement.running.into()
    });
}

impl Slide {
    fn paint(&mut self, offset: f64) {
        self.offset = offset;
        self.css
            .load_from_string(&format!("row {{ transform: translateY({offset:.2}px); }}"));
    }
}

impl Drag {
    fn destination(&self, dy: f64) -> usize {
        crate::motion::reorder_index(&self.other_centers, self.index, self.source_center + dy)
    }

    fn rows(&self) -> Vec<gtk::ListBoxRow> {
        let mut rows = self.before.clone();
        let source = &self.blocks[self.origin];
        let target = &self.blocks[self.index];
        if self.index > self.origin {
            rows[source.start..target.end].rotate_left(source.len());
        } else if self.index < self.origin {
            rows[target.start..source.end].rotate_right(source.len());
        }
        rows
    }

    fn matches_list(&self, list: &gtk::ListBox) -> bool {
        (0..).map_while(|i| list.row_at_index(i)).eq(self.rows())
    }
}

pub fn install(list: &gtk::ListBox, desktop: &Rc<Desktop>) {
    let drag = gtk::GestureDrag::new();
    drag.set_propagation_phase(gtk::PropagationPhase::Capture);
    let state: Rc<RefCell<Option<Drag>>> = Default::default();
    let slides: Rc<RefCell<Slides>> = Default::default();
    drag.connect_drag_begin(glib::clone!(
        #[weak]
        list,
        #[weak]
        desktop,
        #[strong]
        state,
        move |_, x, y| {
            if !desktop.creations.rows().is_empty() || !desktop.removing.borrow().is_empty() {
                return;
            }
            let Some(row) = list
                .pick(x, y, gtk::PickFlags::DEFAULT)
                .filter(|w| {
                    !w.is::<gtk::Button>()
                        && w.ancestor(gtk::Button::static_type()).is_none()
                        && crate::rename::editor_at(w).is_none()
                })
                .and_then(|w| w.ancestor(gtk::ListBoxRow::static_type()))
                .and_downcast::<gtk::ListBoxRow>()
            else {
                return;
            };
            let before: Vec<_> = (0..).map_while(|i| list.row_at_index(i)).collect();
            let source = row.index() as usize;
            let Some(blocks) = desktop.sidebar.reorder_blocks(&before, source) else {
                return;
            };
            let Some(index) = blocks.iter().position(|block| block.start == source) else {
                return;
            };
            let mut top = 0.;
            let mut slot_tops = vec![top];
            let mut other_centers: Vec<_> = blocks
                .iter()
                .map(|block| {
                    let height: i32 = before[block.clone()].iter().map(|row| row.height()).sum();
                    let center = top + f64::from(height) / 2.;
                    top += f64::from(height);
                    slot_tops.push(top);
                    center
                })
                .collect();
            let Some(layout) = desktop.begin_drag(&row.widget_name()) else {
                return;
            };
            state.replace(Some(Drag {
                layout,
                source: row.widget_name().into(),
                source_center: other_centers.remove(index),
                other_centers,
                origin: index,
                grab: None,
                slot_tops,
                blocks,
                before,
                index,
            }));
        }
    ));
    drag.connect_drag_update(glib::clone!(
        #[weak]
        list,
        #[weak]
        desktop,
        #[strong]
        state,
        #[strong]
        slides,
        move |gesture, dx, dy| {
            let mut state = state.borrow_mut();
            let Some(drag) = state.as_mut() else { return };
            if drag.grab.is_none() {
                if dx.hypot(dy) < 4. {
                    return;
                }
                let row = &drag.before[drag.blocks[drag.origin].start];
                let Some(grab) = Grab::new(row, gesture) else {
                    return;
                };
                drag.grab = Some(grab);
                gesture.set_state(gtk::EventSequenceState::Claimed);
                list.set_cursor_from_name(Some("grabbing"));
                desktop.select(Selection::Workspace(drag.source.clone()));
            }
            let index = drag.destination(dy);
            if index != drag.index {
                if !drag.matches_list(&list) {
                    desktop.cancel_drag(&drag.layout);
                    state.take();
                    list.set_cursor_from_name(None);
                    return;
                }
                drag.index = index;
                place(&list, &drag.rows(), &slides);
            }
            // Moving down crosses the trailing edges of the intervening blocks.
            let edge = usize::from(index > drag.origin);
            let shift = drag.slot_tops[index + edge] - drag.slot_tops[drag.origin + edge];
            if let Some(grab) = &drag.grab {
                grab.track(dy - shift);
            }
        }
    ));
    drag.connect_drag_end(glib::clone!(
        #[weak]
        list,
        #[weak]
        desktop,
        #[strong]
        state,
        #[strong]
        slides,
        move |gesture, dx, dy| {
            list.set_cursor_from_name(None);
            let Some(drag) = state.take() else { return };
            if drag.grab.is_none() {
                return;
            }
            if !drag.matches_list(&list) {
                desktop.cancel_drag(&drag.layout);
                return;
            }
            let Some((x, y)) = gesture.start_point() else {
                place(&list, &drag.before, &slides);
                desktop.cancel_drag(&drag.layout);
                return;
            };
            if !list.contains(x + dx, y + dy)
                || !desktop.creations.rows().is_empty()
                || !desktop.removing.borrow().is_empty()
            {
                place(&list, &drag.before, &slides);
                desktop.cancel_drag(&drag.layout);
                return;
            }
            if drag.index == drag.origin {
                return;
            }
            let layout = desktop.layout.borrow();
            let host = endpoint::of(&drag.source);
            let visible: Vec<_> = drag
                .rows()
                .iter()
                .map(|r| r.widget_name().to_string())
                .filter(|id| {
                    endpoint::of(id) == host && layout.workspaces.iter().any(|w| w.id == *id)
                })
                .collect();
            let visible_ids: std::collections::HashSet<_> =
                visible.iter().map(String::as_str).collect();
            let mut ordered = visible.iter();
            let workspaces = layout
                .workspaces
                .iter()
                .filter(|w| endpoint::of(&w.id) == host)
                .map(|w| {
                    if visible_ids.contains(w.id.as_str()) {
                        ordered.next().unwrap().clone()
                    } else {
                        w.id.clone()
                    }
                })
                .collect();
            drop(layout);
            desktop.commit_drag(
                drag.layout,
                jam_core::Request::ReorderWorkspaces { workspaces },
            );
        }
    ));
    drag.connect_cancel(glib::clone!(
        #[weak]
        desktop,
        #[weak]
        list,
        move |_, _| {
            list.set_cursor_from_name(None);
            if let Some(drag) = state.take()
                && drag.grab.is_some()
                && drag.matches_list(&list)
            {
                place(&list, &drag.before, &slides);
                desktop.cancel_drag(&drag.layout);
            }
        }
    ));
    list.add_controller(drag);
}

#[test]
fn grab_follows_small_moves_and_resists_in_both_directions() {
    assert_eq!(resisted_offset(0.), 0.);
    assert!((3.0..4.0).contains(&resisted_offset(4.)));
    assert_eq!(resisted_offset(-8.), -resisted_offset(8.));
    assert_eq!(resisted_offset(1000.), 8.);
}
