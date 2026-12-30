//! A preview occupies a real split in the tab's GTK tree. Only terminal
//! splits and terminal moves belong to the daemon.
use super::{Desktop, LayoutDrag, divider_path, replace_pane_widget};
use crate::{
    motion,
    pane_card::{self, CardFrame, Item},
    preview::{Drawer, Navigation},
    terminal::TerminalPane,
};
use adw::prelude::*;
use gtk::{Orientation, glib};
use jam_client::links::Location;
use jam_core::{PaneDestination, PanePlacement, Request};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

pub(crate) fn sidebar_size(size: i32) -> i32 {
    ((f64::from(size) * 0.36).round() as i32)
        .clamp(150, 560)
        .min((size - 150).max(0))
}

fn extent(split: &gtk::Paned) -> i32 {
    if split.orientation() == Orientation::Vertical {
        split.height()
    } else {
        split.width()
    }
}

// GTK publishes the divider range during allocation, before it sizes either
// child. A tick callback would paint the default split first and also resize
// every nested terminal using that temporary geometry.
pub(super) fn terminal_position(split: &gtk::Paned, ratio: f32) -> Rc<Cell<f32>> {
    // Recompute from the saved ratio when a parent divider moves. Letting GTK
    // rescale its last rounded pixel position accumulates error across a drag.
    let share = Rc::new(Cell::new(ratio));
    let current = share.clone();
    split.connect_max_position_notify(move |split| {
        let size = extent(split);
        if size > 1 && !split.has_css_class("jam-resizing") {
            split.set_position((size as f32 * current.get()).round() as i32);
        }
    });
    share
}

fn restore_preview(split: &gtk::Paned, position: impl Fn(i32) -> i32 + 'static) {
    split.connect_max_position_notify(move |split| {
        let size = extent(split);
        if !split.is_position_set() && size > 1 {
            split.set_position(position(size));
        }
    });
}

// Mark the container so even a new terminal mounted partway through a
// split waits for the destination allocation before asking the PTY to resize.
pub(super) fn animate_split(
    split: &gtk::Paned,
    apply: impl Fn(&gtk::Paned, f64) + 'static,
) -> Option<gtk::TickCallbackId> {
    split.add_css_class("jam-resizing");
    motion::animate_cancellable(
        split,
        200,
        glib::clone!(
            #[weak]
            split,
            move |progress| {
                apply(&split, progress);
                if progress == 1. {
                    split.remove_css_class("jam-resizing");
                }
            }
        ),
    )
}

// A newly split or re-docked terminal grows from the chosen edge.
pub(super) fn open_split(split: &gtk::Paned, initial_size: i32, before: bool) {
    animate_split(split, move |split, progress| {
        let current = extent(split);
        let full = if current > 1 { current } else { initial_size };
        let share = if before {
            0.5 * progress
        } else {
            1. - 0.5 * progress
        };
        split.set_position((f64::from(full) * share).round() as i32);
    });
}

fn first(split: &gtk::Paned, frame: &CardFrame) -> bool {
    split.start_child().as_ref() == Some(frame.upcast_ref())
}

fn collapse_position(split: &gtk::Paned, frame: &CardFrame) -> i32 {
    if first(split, frame) {
        0
    } else {
        extent(split)
    }
}

fn slide(
    split: &gtk::Paned,
    from: i32,
    to: i32,
    done: impl Fn(&gtk::Paned) + 'static,
) -> Option<gtk::TickCallbackId> {
    animate_split(split, move |split, progress| {
        split.set_position(from + (f64::from(to - from) * progress).round() as i32);
        if progress == 1. {
            done(split);
        }
    })
}

// Keep the drag source mounted until GTK finishes the gesture. Its sibling
// gets the full allocation, including hit testing for the new drop edges.
pub(super) struct Lift {
    pub(super) source: gtk::DragSource,
    frame: CardFrame,
    split: Option<gtk::Paned>,
    position: i32,
    animation: Option<gtk::TickCallbackId>,
    panes: Vec<TerminalPane>,
    edges: Vec<gtk::Box>,
}

impl Lift {
    fn begin(frame: &CardFrame, source: &gtk::DragSource, panes: Vec<TerminalPane>) -> Self {
        for pane in &panes {
            pane.hold_grid(true);
        }
        frame.set_can_target(false);
        frame.set_opacity(0.);
        let split = frame.parent().and_downcast::<gtk::Paned>();
        let position = split.as_ref().map_or(0, |s| s.position());
        let animation = split
            .as_ref()
            .and_then(|s| slide(s, position, collapse_position(s, frame), |_| {}));
        Self {
            source: source.clone(),
            frame: frame.clone(),
            split,
            position,
            animation,
            panes,
            edges: Vec::new(),
        }
    }
}

impl Drop for Lift {
    fn drop(&mut self) {
        for edge in &self.edges {
            if let Some(overlay) = edge.parent().and_downcast::<gtk::Overlay>() {
                overlay.remove_overlay(edge);
            }
        }
        if let Some(tick) = self.animation.take() {
            tick.remove();
            if let Some(split) = &self.split {
                split.remove_css_class("jam-resizing");
            }
        }
        for pane in &self.panes {
            pane.hold_grid(false);
        }
        self.frame.set_can_target(true);
        self.frame.set_opacity(1.);
        self.frame.queue_allocate();
        if let Some(split) = &self.split
            && self.frame.parent().as_ref() == Some(split.upcast_ref())
            && split.is_mapped()
        {
            slide(split, split.position(), self.position, |_| {});
        }
    }
}

pub(super) struct PreviewPane {
    pub(super) navigation: Rc<Navigation>,
    frame: CardFrame,
    host: gtk::Overlay,
    fade: motion::SnapshotFade,
    // The path to the neighbouring subtree. An empty path spans the tab.
    path: Rc<RefCell<Vec<bool>>>,
    side: PanePlacement,
    ratio: Rc<Cell<Option<f64>>>,
}

impl PreviewPane {
    pub(super) fn restore(&self, root: &gtk::Widget) {
        let mut target = root.clone();
        for &right in self.path.borrow().iter() {
            let Some(split) = target.downcast_ref::<gtk::Paned>() else {
                break;
            };
            let next = if right {
                split.end_child()
            } else {
                split.start_child()
            };
            let Some(child) = next else { break };
            target = child;
        }
        self.attach(&target, None);
    }

    fn attach(&self, target: &gtk::Widget, initial_size: Option<i32>) {
        let vertical = matches!(self.side, PanePlacement::Above | PanePlacement::Below);
        let before = matches!(self.side, PanePlacement::Left | PanePlacement::Above);
        let split = gtk::Paned::new(if vertical {
            Orientation::Vertical
        } else {
            Orientation::Horizontal
        });
        split.add_css_class("jam-split");
        split.add_css_class("jam-preview-split");
        if !replace_pane_widget(target, split.upcast_ref()) {
            return;
        }
        let inset = i32::from(target.is::<CardFrame>());
        target.set_margin_top(inset);
        target.set_margin_bottom(inset);
        target.set_margin_start(inset);
        target.set_margin_end(inset);
        // The previous tab's tree may still be alive while GTK releases focus.
        if let Some(old) = self.frame.parent().and_downcast::<gtk::Paned>() {
            if first(&old, &self.frame) {
                old.set_start_child(None::<&gtk::Widget>);
            } else {
                old.set_end_child(None::<&gtk::Widget>);
            }
        }
        if before {
            split.set_start_child(Some(&self.frame));
            split.set_end_child(Some(target));
        } else {
            split.set_start_child(Some(target));
            split.set_end_child(Some(&self.frame));
        }
        self.path.replace(divider_path(&split));
        let path = self.path.clone();
        let ratio = self.ratio.clone();
        split.connect_unmap(glib::clone!(
            #[weak(rename_to=frame)]
            self.frame,
            move |split| {
                let full = extent(split);
                if frame.can_target() && full > 1 {
                    path.replace(divider_path(split));
                    ratio.set(Some(
                        (f64::from(split.position()) / f64::from(full)).clamp(0.05, 0.95),
                    ));
                }
            }
        ));
        let ratio = self.ratio.get();
        let position = move |size: i32| match ratio {
            Some(ratio) => (f64::from(size) * ratio).round() as i32,
            None if before => sidebar_size(size),
            None => size - sidebar_size(size),
        };
        if let Some(size) = initial_size.filter(|&s| s > 1) {
            let from = if before { 0 } else { size };
            slide(&split, from, position(size), |_| {});
        } else {
            restore_preview(&split, position);
        }
    }

    fn detach(split: &gtk::Paned, frame: &CardFrame) {
        let sibling = if first(split, frame) {
            split.end_child()
        } else {
            split.start_child()
        };
        if let Some(sibling) = sibling {
            split.set_start_child(None::<&gtk::Widget>);
            split.set_end_child(None::<&gtk::Widget>);
            replace_pane_widget(split.upcast_ref(), &sibling);
        }
    }
}

impl Desktop {
    pub(crate) fn lift_pane(
        self: &Rc<Self>,
        frame: &CardFrame,
        source: &gtk::DragSource,
        item: &Item,
    ) {
        let panes = self.panes.borrow().values().cloned().collect();
        let mut lift = Lift::begin(frame, source, panes);
        if matches!(item, Item::Preview(_))
            && let Some(dock) = self.view.content().and_downcast::<gtk::Overlay>()
        {
            lift.edges = pane_card::preview_edges(&dock, self);
        }
        self.lifted.replace(Some(lift));
    }

    pub(crate) fn dragging_pane(&self) -> bool {
        self.lifted.borrow().is_some()
    }

    pub(crate) fn finish_lift(&self) {
        // X11 may deliver a late drop on button release after Escape.
        self.lifted.take();
        for card in self.cards.borrow().values() {
            card.view.clear_target();
        }
        if let Some(preview) = self.drawers.borrow().get(&*self.tab.borrow()) {
            preview.frame.clear_target();
        }
    }

    fn dock_root(&self) -> Option<gtk::Widget> {
        self.view
            .content()
            .and_downcast::<gtk::Overlay>()?
            .child()?
            .first_child()
    }

    pub(super) fn open_preview(self: &Rc<Self>, pane: String, location: Location) {
        let Some(root) = self.dock_root() else {
            return;
        };
        self.clear_content_focus();
        let tab = self.tab.borrow().clone();
        let drawer = Drawer::new(self, tab.clone(), pane, location);
        let navigation = Navigation::new(drawer.clone());
        let item = Item::Preview(tab.clone());
        let mut drawers = self.drawers.borrow_mut();
        let preview = drawers
            .entry(tab)
            .and_modify(|p| {
                let previous = p.navigation.current();
                if previous.is_expanded() {
                    previous.dismiss_expanded();
                    drawer.follow_expanded();
                }
                // Keep the last complete header and image until the new file
                // is ready, but show normal loading feedback on slower reads.
                let incoming = Rc::downgrade(&drawer);
                p.fade.fade_when(150, move || {
                    incoming.upgrade().is_none_or(|d| !d.is_loading())
                });
                p.navigation = navigation.clone();
            })
            .or_insert_with(|| {
                let frame = CardFrame::new();
                pane_card::install_target(&frame, item.clone(), self);
                let host = gtk::Overlay::new();
                host.set_parent(&frame);
                let preview = PreviewPane {
                    navigation: navigation.clone(),
                    frame,
                    fade: motion::SnapshotFade::new(&host),
                    host,
                    path: Default::default(),
                    side: PanePlacement::Right,
                    ratio: Default::default(),
                };
                preview.attach(&root, Some(root.width()));
                preview
            });
        pane_card::install_drag(&drawer.handle, &preview.frame, item, self);
        preview.host.set_child(Some(&navigation.view));
        drop(drawers);
        self.restore_focus();
    }

    pub(crate) fn close_preview(self: &Rc<Self>, tab: &str) {
        let Some(preview) = self.drawers.borrow_mut().remove(tab) else {
            return;
        };
        if let Some(split) = preview.frame.parent().and_downcast::<gtk::Paned>() {
            preview.frame.set_sensitive(false);
            slide(
                &split,
                split.position(),
                collapse_position(&split, &preview.frame),
                glib::clone!(
                    #[weak(rename_to=desktop)]
                    self,
                    move |split| {
                        desktop.clear_content_focus();
                        PreviewPane::detach(split, &preview.frame);
                        desktop.restore_focus();
                    }
                ),
            );
        }
    }

    pub(crate) fn move_terminal(
        self: &Rc<Self>,
        drag: LayoutDrag,
        source: String,
        to: &str,
        side: PanePlacement,
        target: &CardFrame,
    ) -> bool {
        let size = match side {
            PanePlacement::Above | PanePlacement::Below => target.height(),
            _ => target.width(),
        };
        let request = Request::MovePane {
            pane: source.clone(),
            destination: PaneDestination::Pane {
                pane: to.into(),
                placement: side,
            },
        };
        self.commit_drop(drag, request, move |desktop| {
            let cards = desktop.cards.borrow();
            // The server can return an unchanged layout. In that case the
            // original lift restores its own divider.
            if let Some(card) = cards.get(&source)
                && card.view.can_target()
                && let Some(split) = card.view.parent().and_downcast::<gtk::Paned>()
                && !split.has_css_class("jam-preview-split")
            {
                open_split(&split, size, first(&split, &card.view));
            }
        })
    }

    pub(crate) fn can_dock_preview(&self, tab: &str, pane: &str) -> bool {
        *self.tab.borrow() == tab
            && self.drawers.borrow().contains_key(tab)
            && self.cards.borrow().contains_key(pane)
    }

    pub(crate) fn dock_preview(&self, tab: &str, pane: Option<&str>, side: PanePlacement) -> bool {
        if *self.tab.borrow() != tab {
            return false;
        }
        let mut drawers = self.drawers.borrow_mut();
        let Some(preview) = drawers.get_mut(tab) else {
            return false;
        };
        let Some(split) = preview.frame.parent().and_downcast::<gtk::Paned>() else {
            return false;
        };
        let target = pane.and_then(|id| {
            self.cards
                .borrow()
                .get(id)
                .map(|c| c.view.clone().upcast::<gtk::Widget>())
        });
        let Some(root) = self.dock_root() else {
            return false;
        };
        // Returning to the original edge can restore the lifted divider
        // directly, including a custom width, without remounting either side.
        let vertical = matches!(side, PanePlacement::Above | PanePlacement::Below);
        let before = matches!(side, PanePlacement::Left | PanePlacement::Above);
        if pane.is_none()
            && split == root
            && (split.orientation() == Orientation::Vertical) == vertical
            && first(&split, &preview.frame) == before
        {
            return true;
        }
        // GTK clears the allocation when the old split is detached. Capture
        // the available span now so the first frame starts at the chosen edge.
        let destination = target.as_ref().unwrap_or(&root);
        let size = if vertical {
            destination.height()
        } else {
            destination.width()
        };
        self.clear_content_focus();
        PreviewPane::detach(&split, &preview.frame);
        let Some(root) = self.dock_root() else {
            return false;
        };
        preview.side = side;
        preview.ratio.set(target.as_ref().map(|_| 0.5));
        preview.attach(target.as_ref().unwrap_or(&root), Some(size));
        drop(drawers);
        self.restore_focus();
        true
    }

    // A terminal dropped on the preview can take the preview's former
    // place alongside its neighbour, leaving the preview beside that pane.
    fn preview_neighbour(
        &self,
        tab: &str,
        source: &str,
    ) -> Option<(Option<String>, PanePlacement)> {
        if !self.can_dock_preview(tab, source) {
            return None;
        }
        let drawers = self.drawers.borrow();
        let preview = drawers.get(tab)?;
        let split = preview.frame.parent()?;
        let cards = self.cards.borrow();
        // MovePane addresses a terminal, so only offer a reverse drop when
        // the remaining neighbour can be represented by one terminal.
        let mut others = cards
            .iter()
            .filter_map(|(id, card)| (id != source && card.view.is_ancestor(&split)).then_some(id));
        let neighbour = others.next().cloned();
        others.next().is_none().then_some((neighbour, preview.side))
    }

    pub(crate) fn can_dock_terminal(&self, tab: &str, source: &str) -> bool {
        self.preview_neighbour(tab, source).is_some()
    }

    pub(crate) fn dock_terminal(
        self: &Rc<Self>,
        tab: &str,
        source: &str,
        side: PanePlacement,
        drag: LayoutDrag,
    ) -> bool {
        let Some((neighbour, placement)) = self.preview_neighbour(tab, source) else {
            return false;
        };
        let opposite = match side {
            PanePlacement::Left => PanePlacement::Right,
            PanePlacement::Right => PanePlacement::Left,
            PanePlacement::Above => PanePlacement::Below,
            PanePlacement::Below => PanePlacement::Above,
            PanePlacement::Swap => return false,
        };
        let Some(pane) = neighbour else {
            return self.dock_preview(tab, Some(source), opposite);
        };
        let request = Request::MovePane {
            pane: source.into(),
            destination: PaneDestination::Pane { pane, placement },
        };
        let tab = tab.to_owned();
        let source = source.to_owned();
        self.commit_drop(drag, request, move |desktop| {
            if desktop.can_dock_preview(&tab, &source) {
                desktop.dock_preview(&tab, Some(&source), opposite);
            }
        })
    }
}

#[gtk::test]
fn lifting_a_preview_expands_the_terminal_tree_and_cancel_restores_the_divider() {
    adw::init().unwrap();
    let canvas = gtk::Box::new(Orientation::Vertical, 0);
    let root = gtk::Paned::new(Orientation::Horizontal);
    let split = gtk::Paned::new(Orientation::Vertical);
    let preview = CardFrame::new();
    let terminals = gtk::Paned::new(Orientation::Horizontal);
    split.add_css_class("jam-preview-split");
    split.set_start_child(Some(&preview));
    split.set_end_child(Some(&terminals));
    root.set_start_child(Some(&CardFrame::new()));
    root.set_end_child(Some(&split));
    root.set_vexpand(true);
    canvas.append(&root);
    let window = gtk::Window::builder()
        .default_width(820)
        .default_height(530)
        .child(&canvas)
        .build();
    split.set_position(165);
    window.present();
    let settle = || {
        glib::MainContext::default()
            .block_on(glib::timeout_future(std::time::Duration::from_millis(300)))
    };
    settle();
    let initial = (split.position(), terminals.height());
    assert_eq!(divider_path(&terminals), [true]);
    let lifted = Lift::begin(&preview, &gtk::DragSource::new(), Vec::new());
    settle();
    assert!(!preview.can_target());
    assert!(terminals.height() > initial.1 + 100);
    drop(lifted);
    settle();
    assert!(preview.can_target());
    assert_eq!((split.position(), terminals.height()), initial);
    PreviewPane::detach(&split, &preview);
    assert_eq!(root.end_child().as_ref(), Some(terminals.upcast_ref()));
    assert_eq!(divider_path(&terminals), [true]);
    window.close();
}

#[gtk::test]
fn restored_dividers_are_in_place_on_the_first_frame() {
    adw::init().unwrap();
    let window = gtk::Window::builder()
        .default_width(960)
        .default_height(600)
        .build();
    let preview = gtk::Paned::new(Orientation::Horizontal);
    let rows = gtk::Paned::new(Orientation::Vertical);
    let columns = gtk::Paned::new(Orientation::Horizontal);
    let first = gtk::Label::new(Some("First"));
    columns.set_start_child(Some(&first));
    columns.set_end_child(Some(&gtk::Label::new(Some("Second"))));
    rows.set_start_child(Some(&gtk::Label::new(Some("Top"))));
    rows.set_end_child(Some(&columns));
    preview.set_start_child(Some(&rows));
    preview.set_end_child(Some(&gtk::Label::new(Some("Preview"))));
    restore_preview(&preview, |size| size * 3 / 4);
    terminal_position(&rows, 0.4);
    let share = terminal_position(&columns, 1. / 6.);
    window.set_child(Some(&preview));
    window.present();
    let clock = window.frame_clock().unwrap();
    let frames = Rc::new(RefCell::new(Vec::new()));
    let handler = clock.connect_after_paint(glib::clone!(
        #[strong]
        frames,
        #[strong]
        preview,
        #[strong]
        rows,
        #[strong]
        columns,
        #[strong]
        first,
        move |_| {
            frames.borrow_mut().push((
                rows.width(),
                rows.position(),
                first.width(),
                columns.position(),
                preview.width(),
                rows.height(),
            ));
        }
    ));
    window.add_tick_callback(move |_, _| glib::ControlFlow::Continue);
    let context = glib::MainContext::default();
    while frames.borrow().len() < 3 {
        context.iteration(true);
    }
    clock.disconnect(handler);
    for &(width, top, child, position, full, height) in frames.borrow().iter() {
        assert_eq!(
            (width, top, child, position),
            (full * 3 / 4, height * 2 / 5, width / 6, width / 6)
        );
    }
    columns.set_position(191);
    share.set(191. / columns.width() as f32);
    for width in [611, 647, 730, 736, 720] {
        columns.allocate(width, columns.height(), -1, None);
        assert_eq!(
            columns.position(),
            (width as f32 * share.get()).round() as i32
        );
    }
    window.destroy();
}
