use crate::{progress::Progress, window::Desktop};
use adw::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{Orientation, gdk, glib};
use jam_core::{Pane, PaneDestination, PanePlacement, Request};
use std::{path::Path, rc::Rc};

#[derive(Clone, glib::Boxed)]
#[boxed_type(name = "JamDraggedPane")]
struct DraggedPane(Item, crate::window::LayoutDrag);

#[derive(Clone, PartialEq, Eq)]
pub(super) enum Item {
    Terminal(String),
    Preview(String), // tab ID, never a daemon pane
}

impl Item {
    fn id(&self) -> &str {
        match self {
            Self::Terminal(id) | Self::Preview(id) => id,
        }
    }

    fn accepts(&self, source: &Self, desktop: &Desktop) -> bool {
        if !desktop.dragging_pane() {
            return false;
        }
        match (self, source) {
            (Self::Terminal(to), Self::Terminal(from)) => {
                from != to && jam_client::endpoint::of(from) == jam_client::endpoint::of(to)
            }
            (Self::Terminal(pane), Self::Preview(tab)) => desktop.can_dock_preview(tab, pane),
            (Self::Preview(tab), Self::Terminal(pane)) => desktop.can_dock_terminal(tab, pane),
            _ => false,
        }
    }
}

fn fits_split(width: i32, height: i32, down: bool) -> bool {
    // Same leaf size and divider as the macOS SplitLayout.
    let (w, h, divider) = (180, 120, 4);
    if down {
        width >= w && height >= 2 * h + divider
    } else {
        width >= 2 * w + divider && height >= h
    }
}

mod imp {
    use super::*;
    use std::cell::{Cell, OnceCell};

    #[derive(Default)]
    pub struct CardFrame {
        pub(super) links: OnceCell<Rc<crate::pane_links::Links>>,
        pub(super) docking: Cell<Option<PanePlacement>>,
        pub(super) controls: OnceCell<(gtk::Button, gtk::Button, gtk::Revealer)>,
    }
    #[glib::object_subclass]
    impl ObjectSubclass for CardFrame {
        const NAME: &'static str = "JamPaneCard";
        type Type = super::CardFrame;
        type ParentType = gtk::Widget;
    }
    impl ObjectImpl for CardFrame {
        fn dispose(&self) {
            if let Some(child) = self.obj().first_child() {
                child.unparent();
            }
        }
    }
    impl WidgetImpl for CardFrame {
        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            self.parent_snapshot(snapshot);
            if let Some(edge) = self.docking.get() {
                let widget = self.obj();
                let (w, h) = (widget.width() as f32, widget.height() as f32);
                let (x, y, width, height) = match edge {
                    PanePlacement::Left => (0., 0., w / 2., h),
                    PanePlacement::Right => (w / 2., 0., w / 2., h),
                    PanePlacement::Above => (0., 0., w, h / 2.),
                    PanePlacement::Below => (0., h / 2., w, h / 2.),
                    PanePlacement::Swap => (0., 0., w, h),
                };
                let rect = gtk::graphene::Rect::new(
                    x + 2.,
                    y + 2.,
                    (width - 4.).max(0.),
                    (height - 4.).max(0.),
                );
                let outline = gtk::gsk::RoundedRect::from_rect(rect, 8.);
                #[allow(deprecated)]
                let mut color = widget
                    .style_context()
                    .lookup_color("jam_accent")
                    .unwrap_or(gdk::RGBA::WHITE);
                color.set_alpha(0.18);
                snapshot.push_rounded_clip(&outline);
                snapshot.append_color(&color, &rect);
                snapshot.pop();
                color.set_alpha(0.8);
                snapshot.append_border(&outline, &[2.; 4], &[color; 4]);
            }
        }
        fn measure(&self, _: Orientation, _: i32) -> (i32, i32, i32, i32) {
            // A saved split tree can be smaller than its controls or terminal.
            (0, 32, -1, -1)
        }
        fn size_allocate(&self, width: i32, height: i32, baseline: i32) {
            // A lifted card keeps its allocation while the sibling fills the split.
            if !self.obj().can_target() {
                return;
            }
            if let Some(links) = self.links.get() {
                links.resize(width);
            }
            if let Some((right, down, progress)) = self.controls.get() {
                right.set_sensitive(fits_split(width, height, false));
                down.set_sensitive(fits_split(width, height, true));
                progress.set_child_visible(width >= crate::progress::MIN_PANE_WIDTH);
            }
            if let Some(child) = self.obj().first_child() {
                // The card clips the last few pixels during a collapse. Keep its
                // children above their minimum so their margins cannot make
                // the terminal allocation negative.
                let width = width.max(child.measure(Orientation::Horizontal, -1).0);
                let height = height.max(child.measure(Orientation::Vertical, width).0);
                child.allocate(width, height, baseline, None);
            }
        }
    }
}
glib::wrapper! {
    pub struct CardFrame(ObjectSubclass<imp::CardFrame>)
        @extends gtk::Widget, @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl CardFrame {
    pub(super) fn clear_target(&self) {
        if self.imp().docking.take().is_some() {
            self.queue_draw();
        }
    }

    pub(super) fn new() -> Self {
        let view: CardFrame = glib::Object::new();
        view.set_overflow(gtk::Overflow::Hidden);
        view.set_margin_top(1);
        view.set_margin_bottom(1);
        view.set_margin_start(1);
        view.set_margin_end(1);
        view.add_css_class("jam-pane");
        view
    }
}

pub struct PaneCard {
    pub view: CardFrame,
    surface: gtk::Overlay,
    finder: std::cell::OnceCell<Rc<crate::find::FindBar>>,
    title: gtk::Label,
    directory: gtk::Label,
    activity: gtk::Revealer,
    brand: gtk::Stack,
    pub(super) progress: Progress,
    recovery: gtk::Box,
    split_right: gtk::Button,
    split_down: gtk::Button,
    close: gtk::Button,
}

impl PaneCard {
    pub(super) fn find(
        &self,
        desktop: &Rc<Desktop>,
        pane: &crate::terminal::TerminalPane,
        action: &str,
    ) {
        let finder = self.finder.get_or_init(|| {
            let finder = crate::find::FindBar::new(pane, desktop);
            self.surface.add_overlay(&finder.bar);
            finder
        });
        finder.command(action);
    }

    pub(super) fn show_links(&self) {
        self.view.imp().links.get().unwrap().show_overflow();
    }
    pub(super) fn can_split(&self, down: bool) -> bool {
        self.view.is_mapped()
            && self.split_right.is_visible()
            && fits_split(self.view.width(), self.view.height(), down)
    }
    pub fn new(desktop: Option<&Rc<Desktop>>, pane: &Pane, content: &gtk::Widget) -> Self {
        let view = CardFrame::new();
        let column = gtk::Box::new(Orientation::Vertical, 0);
        let header = gtk::Box::new(Orientation::Horizontal, 4);
        header.add_css_class("jam-pane-header");
        let handle = gtk::Box::new(Orientation::Horizontal, 0);

        handle.set_margin_start(12);
        let activity = crate::activity::inline_indicator(8);
        handle.append(&activity);
        let brand = crate::activity::symbol(13, "utilities-terminal-symbolic");
        handle.append(&brand);
        let title = gtk::Label::builder()
            .xalign(0.)
            .ellipsize(gtk::pango::EllipsizeMode::Middle)
            .build();
        let directory = gtk::Label::builder()
            .xalign(0.)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .build();
        directory.add_css_class("dim-label");
        title.set_margin_start(8);
        directory.set_margin_start(8);
        handle.append(&title);
        handle.append(&directory);
        header.append(&handle);
        let progress = Progress::new();
        let slot = gtk::Revealer::builder()
            .transition_type(gtk::RevealerTransitionType::SlideRight)
            .transition_duration(200)
            .child(&progress.view)
            .build();
        header.append(&slot);
        let space = gtk::Box::new(Orientation::Horizontal, 0);
        space.set_hexpand(true);
        header.append(&space);
        let links =
            crate::pane_links::Links::new(desktop.map(Rc::downgrade).unwrap_or_default(), &pane.id);
        header.append(&links.row);
        let _ = view.imp().links.set(links);
        let recovery = gtk::Box::new(Orientation::Horizontal, 8);
        header.append(&recovery);
        let split_right = header_button(&header, "Split right", "view-dual-symbolic");
        let split_down = header_button(&header, "Split down", "view-dual-symbolic");
        split_down.add_css_class("jam-split-down");
        let close = header_button(&header, "Close terminal", "jam-close-symbolic");
        close.add_css_class("jam-pane-close");
        close.set_margin_end(12);
        for (button, action) in [
            (&split_right, "split_right"),
            (&split_down, "split_down"),
            (&close, "close_pane"),
        ] {
            let Some(desktop) = desktop else {
                button.set_action_name(Some(&format!("debug.{action}")));
                continue;
            };
            let id = pane.id.clone();
            button.connect_clicked(glib::clone!(
                #[weak]
                desktop,
                move |_| desktop.pane_action(&id, action)
            ));
        }
        view.imp()
            .controls
            .set((split_right.clone(), split_down.clone(), slot.clone()))
            .unwrap();
        column.append(&header);
        let body = gtk::Box::new(Orientation::Vertical, 0);
        body.add_css_class("jam-pane-body");
        body.set_vexpand(true);
        content.set_vexpand(true);
        if !content.has_css_class("jam-stopped-page") {
            content.set_margin_start(2);
            content.set_margin_end(2);
            content.set_margin_top(2);
            content.set_margin_bottom(2);
        }
        body.append(content);
        column.append(&body);
        // Anchor Find over the header, leaving the grid and its first match visible.
        let surface = gtk::Overlay::builder().child(&column).build();
        surface.set_parent(&view);
        if let Some(desktop) = desktop {
            for area in [&handle, &space] {
                let click = gtk::GestureClick::new();
                let id = pane.id.clone();
                click.connect_pressed(glib::clone!(
                    #[weak]
                    desktop,
                    move |_, _, _, _| desktop.focus_card(&id)
                ));
                area.add_controller(click);
                if pane.agent_role.as_deref() != Some("coordinator") {
                    install_drag(area, &view, Item::Terminal(pane.id.clone()), desktop);
                }
            }
            install_target(&view, Item::Terminal(pane.id.clone()), desktop);
        }
        let card = Self {
            surface,
            finder: Default::default(),
            view,
            title,
            directory,
            activity,
            brand,
            progress,
            recovery,
            split_right,
            split_down,
            close,
        };
        card.update(desktop, pane);
        card
    }

    pub fn update(&self, desktop: Option<&Rc<Desktop>>, pane: &Pane) {
        let coordinator = pane.agent_role.as_deref() == Some("coordinator");
        let provider = pane.agent_provider.as_deref();
        let branded = crate::activity::set_symbol(&self.brand, provider, false);
        let name = match (provider, pane.agent_role.as_deref()) {
            (_, Some("coordinator")) => "Coordinator",
            (_, Some("reviewer")) => "Reviewer",
            (Some(_), _) if branded => "",
            (Some(other), _) => other,
            (None, _) => &pane.title,
        };
        self.title.set_visible(!name.is_empty());
        self.title.set_label(name);
        self.directory.set_label(
            Path::new(&pane.cwd)
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or(&pane.cwd),
        );
        self.directory.set_tooltip_text(Some(&pane.cwd));
        crate::activity::update_inline(&self.activity, crate::activity::Status::pane(pane));
        let brand_name = match provider {
            Some("claude") => "Claude",
            Some("codex") => "Codex",
            Some(other) => other,
            None => "Terminal",
        };
        self.brand.set_tooltip_text(Some(brand_name));
        self.brand
            .update_property(&[gtk::accessible::Property::Label(brand_name)]);
        self.split_right.set_visible(!coordinator);
        self.split_down.set_visible(!coordinator);
        let failed = pane.status == "recovery_failed";
        self.recovery.set_visible(failed);
        if failed && self.recovery.first_child().is_none() {
            if !pane.exited {
                let resume = gtk::Button::with_label("Resume");
                resume.add_css_class("flat");
                if let Some(desktop) = desktop {
                    if pane.agent_role.is_some() {
                        let action = crate::coordinator::resume_action(desktop, Some(pane));
                        action
                            .bind_property("enabled", &resume, "visible")
                            .sync_create()
                            .build();
                        resume.connect_clicked(move |_| action.activate(None));
                    } else {
                        let id = pane.id.clone();
                        resume.connect_clicked(glib::clone!(
                            #[weak]
                            desktop,
                            move |_| desktop.resume(&id, None)
                        ));
                    }
                }
                if desktop.is_none() {
                    resume.set_action_name(Some("debug.resume"));
                }
                self.recovery.append(&resume);
            }
            let label = gtk::Label::new(Some("Recovery paused"));
            label.add_css_class("dim-label");
            self.recovery.append(&label);
        } else if !failed {
            while let Some(child) = self.recovery.first_child() {
                self.recovery.remove(&child);
            }
        }
        self.close.set_tooltip_text(Some(if coordinator {
            "Close Coordinator"
        } else {
            "Close terminal"
        }));
        self.view
            .imp()
            .links
            .get()
            .unwrap()
            .update(&pane.links, !pane.progress.is_empty());
        self.progress.set(
            &pane.progress,
            desktop.map(Rc::downgrade).unwrap_or_default(),
        );
    }
}

fn header_button(header: &gtk::Box, label: &str, icon: &str) -> gtk::Button {
    let b = gtk::Button::builder()
        .icon_name(icon)
        .tooltip_text(label)
        .focus_on_click(false)
        .build();
    b.add_css_class("flat");
    b.add_css_class("jam-toolbar-icon");
    header.append(&b);
    b
}

fn placement(target: &CardFrame, x: f64, y: f64) -> PanePlacement {
    let x = x / f64::from(target.width().max(1));
    let y = y / f64::from(target.height().max(1));
    [
        (x, PanePlacement::Left),
        (1. - x, PanePlacement::Right),
        (y, PanePlacement::Above),
        (1. - y, PanePlacement::Below),
    ]
    .into_iter()
    .min_by(|a, b| a.0.total_cmp(&b.0))
    .unwrap()
    .1
}

pub(super) fn install_drag(
    handle: &gtk::Box,
    target: &CardFrame,
    item: Item,
    desktop: &Rc<Desktop>,
) {
    let source = gtk::DragSource::builder()
        .actions(gdk::DragAction::MOVE)
        .build();
    let pending = Rc::new(std::cell::RefCell::new(None));
    handle.set_cursor_from_name(Some("grab"));
    let hot = std::rc::Rc::new(std::cell::Cell::new(16.));
    source.connect_prepare(glib::clone!(
        #[strong]
        item,
        #[strong]
        hot,
        #[strong]
        pending,
        #[weak]
        desktop,
        #[weak]
        target,
        #[weak]
        handle,
        #[upgrade_or]
        None,
        move |_, x, _| {
            if !target.is_mapped() || !handle.is_ancestor(&target) {
                return None;
            }
            hot.set(x);
            let drag = desktop.begin_drag(item.id())?;
            pending.replace(Some(drag.clone()));
            Some(gdk::ContentProvider::for_value(
                &DraggedPane(item.clone(), drag).to_value(),
            ))
        }
    ));
    let paintable = gtk::WidgetPaintable::new(Some(target));
    source.connect_drag_begin(glib::clone!(
        #[weak]
        target,
        #[weak]
        desktop,
        move |source, drag| {
            // Use the last painted frame so the drag icon stays the same size
            // when the live card collapses. Keep the drop target visible.
            let image = paintable.current_image();
            let (w, h) = (
                image.intrinsic_width() as f32,
                image.intrinsic_height() as f32,
            );
            if w > 0. && h > 0. {
                let scale = (360. / w).min(240. / h).min(0.7);
                let size = gtk::graphene::Size::new(w * scale, h * scale);
                let snapshot = gtk::Snapshot::new();
                image.snapshot(&snapshot, size.width().into(), size.height().into());
                if let Some(icon) = snapshot.to_paintable(Some(&size)) {
                    gtk::DragIcon::set_from_paintable(
                        drag,
                        &icon,
                        (hot.get() as f32 * scale) as i32,
                        10,
                    );
                }
            }
            desktop.lift_pane(&target, source, &item);
        }
    ));
    source.connect_drag_end(glib::clone!(
        #[weak]
        desktop,
        move |_, _, moved| {
            desktop.finish_lift();
            if let Some(layout) = pending.take()
                && !moved
            {
                desktop.cancel_drag(&layout);
            }
        }
    ));
    handle.add_controller(source);
}

pub(super) fn install_target(target: &CardFrame, item: Item, desktop: &Rc<Desktop>) {
    let drop = gtk::DropTarget::new(DraggedPane::static_type(), gdk::DragAction::MOVE);
    drop.set_preload(true);
    drop.connect_motion(glib::clone!(
        #[weak]
        target,
        #[strong]
        item,
        #[weak]
        desktop,
        #[upgrade_or]
        gdk::DragAction::empty(),
        move |drop, x, y| {
            if drop
                .value()
                .and_then(|v| v.get::<DraggedPane>().ok())
                .is_some_and(|p| item.accepts(&p.0, &desktop))
            {
                target.imp().docking.set(Some(placement(&target, x, y)));
                target.queue_draw();
                gdk::DragAction::MOVE
            } else {
                gdk::DragAction::empty()
            }
        }
    ));
    drop.connect_leave(glib::clone!(
        #[weak]
        target,
        move |_| {
            target.clear_target();
        }
    ));
    drop.connect_drop(glib::clone!(
        #[weak]
        target,
        #[weak]
        desktop,
        #[upgrade_or]
        false,
        move |_, value, x, y| {
            let Ok(DraggedPane(source, drag)) = value.get() else {
                return false;
            };
            target.clear_target();
            if !item.accepts(&source, &desktop) {
                return false;
            }
            let side = placement(&target, x, y);
            match (&item, source) {
                (Item::Terminal(to), Item::Terminal(from)) => {
                    desktop.move_terminal(drag, from, to, side, &target)
                }
                (Item::Terminal(to), Item::Preview(tab)) => {
                    desktop.dock_preview(&tab, Some(to), side)
                }
                (Item::Preview(tab), Item::Terminal(from)) => {
                    desktop.dock_terminal(tab, &from, side, drag)
                }
                _ => false,
            }
        }
    ));
    target.add_controller(drop);
}

// The outside edges belong to the whole tab, even when a split reaches
// the edge. Inside this band the usual per-card targets remain active.
pub(super) fn preview_edges(dock: &gtk::Overlay, desktop: &Rc<Desktop>) -> Vec<gtk::Box> {
    use PanePlacement::{Above, Below, Left, Right};
    use gtk::Align::{End, Fill, Start};
    let mut widgets = Vec::new();
    for (side, x, y) in [
        (Above, Fill, Start),
        (Below, Fill, End),
        (Left, Start, Fill),
        (Right, End, Fill),
    ] {
        let vertical = x == Fill;
        let size = if vertical {
            dock.height()
        } else {
            dock.width()
        };
        let strip = |width| {
            let view = gtk::Box::new(Orientation::Vertical, 0);
            view.set_halign(x);
            view.set_valign(y);
            if vertical {
                view.set_height_request(width);
            } else {
                view.set_width_request(width);
            }
            dock.add_overlay(&view);
            view
        };
        let hint = strip(crate::window::sidebar_size(size - 10));
        hint.add_css_class("jam-dock-target");
        hint.add_css_class("jam-dock-edge");
        hint.set_can_target(false);
        hint.set_visible(false);
        let edge = strip((size / 12).clamp(24, 56));
        edge.add_css_class("jam-dock-receiver");
        let drop = gtk::DropTarget::new(DraggedPane::static_type(), gdk::DragAction::MOVE);
        drop.connect_enter(glib::clone!(
            #[weak]
            hint,
            #[upgrade_or]
            gdk::DragAction::empty(),
            move |_, _, _| {
                hint.set_visible(true);
                gdk::DragAction::MOVE
            }
        ));
        drop.connect_leave(glib::clone!(
            #[weak]
            hint,
            move |_| hint.set_visible(false)
        ));
        drop.connect_drop(glib::clone!(
            #[weak]
            desktop,
            #[upgrade_or]
            false,
            move |_, value, _, _| {
                let Ok(DraggedPane(Item::Preview(tab), _)) = value.get() else {
                    return false;
                };
                desktop.dragging_pane() && desktop.dock_preview(&tab, None, side)
            }
        ));
        edge.add_controller(drop);
        widgets.extend([hint, edge]);
    }
    widgets
}

pub fn dock_destination(
    widget: &impl IsA<gtk::Widget>,
    desktop: &Rc<Desktop>,
    destination: PaneDestination,
) {
    let (id, selection) = match &destination {
        PaneDestination::Workspace { workspace } => (
            workspace.clone(),
            crate::session::Selection::Workspace(workspace.clone()),
        ),
        PaneDestination::Tab { tab } => (tab.clone(), crate::session::Selection::Tab(tab.clone())),
        _ => return,
    };
    let target = gtk::DropTarget::new(DraggedPane::static_type(), gdk::DragAction::MOVE);
    target.set_preload(true);
    let timer = Rc::new(std::cell::RefCell::new(None::<glib::SourceId>));
    let view = widget.as_ref();
    target.connect_motion(glib::clone!(
        #[weak]
        desktop,
        #[weak]
        view,
        #[strong]
        timer,
        #[strong]
        id,
        #[upgrade_or]
        gdk::DragAction::empty(),
        move |drop, _, _| {
            if !desktop.dragging_pane() || !drop
                .value()
                .and_then(|v| v.get::<DraggedPane>().ok())
                .is_some_and(|p| matches!(p.0, Item::Terminal(ref pane) if jam_client::endpoint::of(pane) == jam_client::endpoint::of(&id)))
            {
                return gdk::DragAction::empty();
            }
            if !view.has_css_class("jam-dock-target") {
                view.add_css_class("jam-dock-target");
                timer.replace(Some(glib::timeout_add_local_once(
                    std::time::Duration::from_millis(450),
                    glib::clone!(
                        #[weak]
                        desktop,
                        #[strong]
                        timer,
                        #[strong]
                        selection,
                        move || {
                            timer.take();
                            if desktop.dragging_pane() {
                                desktop.select(selection);
                            }
                        }
                    ),
                )));
            }
            gdk::DragAction::MOVE
        }
    ));
    target.connect_leave(glib::clone!(
        #[weak]
        view,
        #[strong]
        timer,
        move |_| {
            view.remove_css_class("jam-dock-target");
            if let Some(source) = timer.take() {
                source.remove();
            }
        }
    ));
    target.connect_drop(glib::clone!(
        #[weak]
        desktop,
        #[upgrade_or]
        false,
        move |_, value, _, _| {
            let Ok(DraggedPane(Item::Terminal(pane), drag)) = value.get() else {
                return false;
            };
            if !desktop.dragging_pane()
                || jam_client::endpoint::of(&pane) != jam_client::endpoint::of(&id)
            {
                return false;
            }
            desktop.commit_drag(
                drag,
                Request::MovePane {
                    pane,
                    destination: destination.clone(),
                },
            )
        }
    ));
    view.add_controller(target);
}
