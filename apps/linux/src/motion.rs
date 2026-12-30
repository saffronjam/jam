//! Jam's layout easing, shared by GTK's frame-clock animations.
use adw::prelude::*;
use gtk::{glib, graphene, gsk};
use std::{cell::Cell, rc::Rc};

pub(super) const SHEET_MS: i64 = 340;
const FADE_MS: i64 = 200;
pub(super) const SHEET_TRAVEL: f64 = 48.;

/// Keep the last painted frame available even when a click invalidates layout.
/// A non-interactive snapshot covers the live UI during a crossfade.
pub(super) struct SnapshotFade {
    frame: gtk::WidgetPaintable,
    active: glib::WeakRef<gtk::Picture>,
}

impl SnapshotFade {
    pub(super) fn new(host: &gtk::Overlay) -> Self {
        Self {
            frame: gtk::WidgetPaintable::new(Some(host)),
            active: Default::default(),
        }
    }

    pub(super) fn fade(&self) {
        self.fade_when(0, || true);
    }

    pub(super) fn fade_when(&self, max_hold_ms: i64, ready: impl Fn() -> bool + 'static) {
        let Some(host) = self.frame.widget().and_downcast::<gtk::Overlay>() else {
            return;
        };
        // Include any in-flight fade before replacing it on a second selection.
        let frame = self.frame.current_image();
        if let Some(old) = self.active.upgrade().filter(|old| old.parent().is_some()) {
            host.remove_overlay(&old);
        }
        if !host.is_mapped()
            || (max_hold_ms == 0 && !host.settings().is_gtk_enable_animations())
            || frame.intrinsic_width() <= 0
        {
            return;
        }
        let layer = gtk::Picture::for_paintable(&frame);
        layer.set_can_target(false);
        layer.set_accessible_role(gtk::AccessibleRole::Presentation);
        self.active.set(Some(&layer));
        host.add_overlay(&layer);

        // Let fast replacements paint their content before revealing it. A
        // slower read still gets its normal loading and cancellation controls.
        let deadline = glib::monotonic_time() + max_hold_ms * 1000;
        let start = std::cell::OnceCell::new();
        let size = (host.width(), host.height());
        layer.add_tick_callback(move |layer, clock| {
            let Some(host) = layer.parent().and_downcast::<gtk::Overlay>() else {
                return glib::ControlFlow::Break;
            };
            let time = clock.frame_time();
            if (host.width(), host.height()) != size {
                host.remove_overlay(layer);
                return glib::ControlFlow::Break;
            }
            if start.get().is_none() && time < deadline && !ready() {
                return glib::ControlFlow::Continue;
            }
            let progress = (time - start.get_or_init(|| time)) as f64 / (FADE_MS * 1000) as f64;
            if progress >= 1. || !host.settings().is_gtk_enable_animations() {
                host.remove_overlay(layer);
                return glib::ControlFlow::Break;
            }
            layer.set_opacity(1. - ease(progress));
            glib::ControlFlow::Continue
        });
    }
}

fn freeze_preview(
    frame: gtk::Snapshot,
    renderer: &gsk::Renderer,
    scale: f32,
) -> Option<gtk::Snapshot> {
    let node = frame.to_node()?;
    let scaled = gtk::Snapshot::new();
    scaled.scale(scale, scale);
    scaled.append_node(&node);
    let scaled = scaled.to_node()?;
    let rect = scaled.bounds().round_extents();
    let result = gtk::Snapshot::new();
    if rect.width().max(rect.height()) <= 8192.
        && (1.0..=16_777_216.).contains(&(rect.width() * rect.height()))
    {
        let texture = renderer.render_texture(&scaled, Some(&rect));
        result.append_texture(
            &texture,
            &graphene::Rect::new(
                rect.x() / scale,
                rect.y() / scale,
                rect.width() / scale,
                rect.height() / scale,
            ),
        );
    } else {
        result.append_node(&node);
    }
    Some(result)
}

pub(super) fn sheet_progress(t: f64) -> f64 {
    adw::Easing::EaseInOutSine.ease(t)
}

pub(super) fn install_dialog_motion(window: &adw::ApplicationWindow, overlay: &gtk::Overlay) {
    window.connect_visible_dialog_notify(glib::clone!(
        #[weak]
        overlay,
        move |window| {
            let Some(dialog) = window.visible_dialog() else {
                return;
            };
            let Some(sheet) = floating_sheet(dialog.upcast_ref()) else {
                return;
            };
            let Some(parent) = sheet.parent() else { return };
            // Returning from a nested dialog can make the same sheet visible again.
            if parent.has_css_class("jam-sheet-motion") || parent.find_property("open").is_none() {
                return;
            }
            parent.add_css_class("jam-sheet-motion");
            // Install before Adwaita's first allocation, which precedes notify::open.
            let active = Rc::new(Cell::new(SheetMotion::start(&parent, &sheet)));
            parent.connect_unmap(glib::clone!(
                #[strong]
                active,
                move |_| {
                    active.take();
                }
            ));
            parent.connect_notify_local(
                Some("open"),
                glib::clone!(
                    #[weak]
                    overlay,
                    #[weak]
                    sheet,
                    move |parent, _| {
                        let previous = active.take();
                        if parent.property::<bool>("open") {
                            active.set(previous.or_else(|| SheetMotion::start(parent, &sheet)));
                        } else if let Some(motion) = previous
                            && parent.settings().is_gtk_enable_animations()
                        {
                            motion.dismiss(&overlay, parent, &sheet);
                        }
                    }
                ),
            );
        }
    ));
}

struct SheetMotion {
    clock: gtk::gdk::FrameClock,
    handler: Option<glib::SignalHandlerId>,
    tick: Option<gtk::TickCallbackId>,
    progress: Rc<Cell<f64>>,
    image: gtk::WidgetPaintable,
    dim: Option<gtk::WidgetPaintable>,
}

impl SheetMotion {
    fn start(parent: &gtk::Widget, sheet: &gtk::Widget) -> Option<Self> {
        parent.set_opacity(1.);
        if !parent.settings().is_gtk_enable_animations() {
            return None;
        }
        let clock = parent.frame_clock()?;
        let progress = Rc::new(Cell::new(0.));
        let handler = clock.connect_layout(glib::clone!(
            #[weak]
            sheet,
            #[weak]
            parent,
            #[strong]
            progress,
            move |_| {
                // Adwaita applies its spring scale in the parent allocation, after CSS.
                // Keep the live sheet at its measured size throughout the transition.
                let (w, h) = (sheet.width(), sheet.height());
                if w <= 0 || h <= 0 {
                    return;
                }
                let p = sheet_progress(progress.get());
                sheet.set_opacity(p);
                if let Some(dim) = sheet.prev_sibling() {
                    dim.set_opacity(p);
                }
                let origin = graphene::Point::new(
                    ((parent.width() - w) as f32 / 2.).round(),
                    ((parent.height() - h) as f32 / 2.).round() - (SHEET_TRAVEL * (1. - p)) as f32,
                );
                sheet.allocate(w, h, -1, Some(gsk::Transform::new().translate(&origin)));
            }
        ));
        let tick = interpolate(
            parent,
            SHEET_MS,
            glib::clone!(
                #[weak]
                parent,
                #[strong]
                progress,
                move |p| {
                    progress.set(p);
                    parent.queue_allocate();
                }
            ),
        );
        Some(Self {
            clock,
            handler: Some(handler),
            tick,
            progress,
            image: gtk::WidgetPaintable::new(Some(sheet)),
            dim: sheet
                .prev_sibling()
                .map(|d| gtk::WidgetPaintable::new(Some(&d))),
        })
    }
}

impl Drop for SheetMotion {
    fn drop(&mut self) {
        if let Some(handler) = self.handler.take() {
            self.clock.disconnect(handler);
        }
        if let Some(tick) = self.tick.take() {
            tick.remove();
        }
    }
}

// Adwaita unmaps a closing sheet before our transition finishes. Animate its
// last rendered frame without delaying close, holding focus or blocking input.
impl SheetMotion {
    fn dismiss(&self, overlay: &gtk::Overlay, parent: &gtk::Widget, sheet: &gtk::Widget) {
        let start = self.progress.get();
        if !sheet.is_mapped() || start <= 0. {
            return;
        }
        let layer = gtk::Fixed::new();
        layer.set_can_target(false);
        // Breakpoint bins can invalidate allocation as focus leaves the dialog.
        // Use the last painted nodes instead of snapshotting dirty children.
        let preview = parent
            .ancestor(adw::Dialog::static_type())
            .is_some_and(|dialog| dialog.has_css_class("jam-expanded-preview"));
        let freeze = |paintable: &gtk::WidgetPaintable| {
            let frame = paintable.current_image();
            let bounds = paintable.widget()?.compute_bounds(parent)?;
            let snapshot = gtk::Snapshot::new();
            snapshot.translate(&graphene::Point::new(bounds.x(), bounds.y()));
            frame.snapshot(
                &snapshot,
                f64::from(bounds.width()),
                f64::from(bounds.height()),
            );
            // WebKit can leave many clipped layers in the closing frame. Reuse
            // one display-resolution texture, with a bounded allocation on HiDPI.
            let snapshot = if preview
                && *paintable == self.image
                && let Some(renderer) = parent.native().and_then(|n| n.renderer())
            {
                freeze_preview(snapshot, &renderer, parent.scale_factor() as f32)?
            } else {
                snapshot
            };
            let size = graphene::Size::new(parent.width() as f32, parent.height() as f32);
            let picture = gtk::Picture::for_paintable(&snapshot.to_paintable(Some(&size))?);
            picture.set_size_request(parent.width(), parent.height());
            picture.set_can_shrink(false);
            layer.put(&picture, 0., 0.);
            Some(picture)
        };
        let dim = self.dim.as_ref().and_then(freeze);
        let Some(image) = freeze(&self.image) else {
            return;
        };
        parent.set_opacity(0.);
        overlay.add_overlay(&layer);
        let from = sheet_progress(start);
        interpolate(
            &layer,
            (SHEET_MS as f64 * start).round() as i64,
            glib::clone!(
                #[weak]
                layer,
                #[weak]
                overlay,
                move |t| {
                    let p = sheet_progress(start * (1. - t));
                    if let Some(dim) = &dim {
                        dim.set_opacity(p / from);
                    }
                    image.set_opacity(p / from);
                    layer.move_(&image, 0., SHEET_TRAVEL * (p - from));
                    if t == 1. {
                        overlay.remove_overlay(&layer);
                    }
                }
            ),
        );
    }
}

fn floating_sheet(widget: &gtk::Widget) -> Option<gtk::Widget> {
    let mut children = std::iter::successors(widget.first_child(), |w| w.next_sibling());
    if widget.css_name() == "floating-sheet" {
        children.find(|child| child.css_name() == "sheet")
    } else {
        children.find_map(|child| floating_sheet(&child))
    }
}

pub(super) fn ease(progress: f64) -> f64 {
    let curve = |t: f64, a: f64, b: f64| {
        let u = 1. - t;
        3. * u * u * t * a + 3. * u * t * t * b + t * t * t
    };
    let (mut lo, mut hi) = (0., 1.);
    for _ in 0..13 {
        let t = (lo + hi) / 2.;
        if curve(t, 0.22, 0.36) < progress {
            lo = t
        } else {
            hi = t
        }
    }
    curve((lo + hi) / 2., 1., 1.)
}

pub fn animate(widget: &impl IsA<gtk::Widget>, millis: i64, apply: impl Fn(f64) + 'static) {
    animate_cancellable(widget, millis, apply);
}

pub fn animate_cancellable(
    widget: &impl IsA<gtk::Widget>,
    millis: i64,
    apply: impl Fn(f64) + 'static,
) -> Option<gtk::TickCallbackId> {
    interpolate(widget, millis, move |p| {
        apply(if p >= 1. { 1. } else { ease(p) })
    })
}

pub(super) fn interpolate(
    widget: &impl IsA<gtk::Widget>,
    millis: i64,
    apply: impl Fn(f64) + 'static,
) -> Option<gtk::TickCallbackId> {
    if !widget.settings().is_gtk_enable_animations() || millis == 0 {
        apply(1.);
        return None;
    }
    let start = glib::monotonic_time();
    apply(0.);
    Some(widget.add_tick_callback(move |_, clock| {
        let progress = ((clock.frame_time() - start) as f64 / (millis * 1000) as f64).clamp(0., 1.);
        if progress == 1. {
            apply(1.);
            glib::ControlFlow::Break
        } else {
            apply(progress);
            glib::ControlFlow::Continue
        }
    }))
}

/// Match the sidebar and tab strip in Swift: compare the moving item's center
/// to the original sibling centers, with three logical pixels of hysteresis.
pub(super) fn reorder_index(others: &[f64], mut index: usize, center: f64) -> usize {
    while index < others.len() && center > others[index] + 3. {
        index += 1;
    }
    while index > 0 && center < others[index - 1] - 3. {
        index -= 1;
    }
    index
}

#[gtk::test]
fn preview_fade_waits_for_content_and_releases_slow_loads() {
    let host = gtk::Overlay::new();
    host.set_child(Some(&gtk::Label::new(Some("old.png"))));
    let fade = SnapshotFade::new(&host);
    let window = gtk::Window::builder()
        .child(&host)
        .default_width(360)
        .build();
    window.present();
    let clock = window.frame_clock().unwrap();
    window.add_tick_callback(|_, _| glib::ControlFlow::Continue);
    let context = glib::MainContext::default();
    let until = |ready: &dyn Fn() -> bool| {
        let start = clock.frame_counter();
        while !ready() {
            assert!(clock.frame_counter() - start < 120);
            context.iteration(true);
        }
    };
    until(&|| fade.frame.current_image().intrinsic_width() > 0);
    let loaded = Rc::new(Cell::new(false));
    let ready = loaded.clone();
    fade.fade_when(5000, move || ready.get());
    let old = fade.active.upgrade().unwrap();
    host.set_child(Some(&gtk::Spinner::new()));
    let first = clock.frame_counter();
    until(&|| clock.frame_counter() >= first + 3);
    assert_eq!(old.opacity(), 1.);
    assert!(!old.can_target());
    host.set_child(Some(&gtk::Label::new(Some("new.png"))));
    loaded.set(true);
    until(&|| old.parent().is_none());
    fade.fade_when(1, || false);
    let slow = fade.active.upgrade().unwrap();
    until(&|| slow.parent().is_none());
    window.destroy();
}

#[gtk::test]
fn theme_fade_replaces_the_previous_frame_without_blocking_input() {
    let host = gtk::Overlay::new();
    let button = gtk::Button::with_label("Theme");
    host.set_child(Some(&button));
    let fade = SnapshotFade::new(&host);
    let window = gtk::Window::builder().child(&host).build();
    window.present();
    let context = glib::MainContext::default();
    let clock = window.frame_clock().unwrap();
    window.add_tick_callback(|_, _| glib::ControlFlow::Continue);
    let until = |ready: &dyn Fn() -> bool| {
        let start = clock.frame_counter();
        while !ready() {
            assert!(clock.frame_counter() - start < 120);
            context.iteration(true);
        }
    };
    until(&|| fade.frame.current_image().intrinsic_width() > 0);
    fade.fade();
    if host.settings().is_gtk_enable_animations() {
        let first = fade.active.upgrade().unwrap();
        assert!(!first.can_target());
        until(&|| first.opacity() < 1.);
        assert!(first.opacity() > 0.);
        fade.fade();
        assert!(first.parent().is_none());
        let second = fade.active.upgrade().unwrap();
        assert_eq!(second.opacity(), 1.);
        until(&|| second.parent().is_none());
    }
    assert_eq!(host.last_child(), Some(button.upcast()));
    window.destroy();
}

#[gtk::test]
fn sheet_holds_its_size_and_reverses_on_close() {
    adw::init().unwrap();
    crate::install_style(&adw::Application::default());
    let overlay = gtk::Overlay::new();
    overlay.set_child(Some(&gtk::Label::new(None)));
    let window = adw::ApplicationWindow::builder()
        .default_width(900)
        .default_height(640)
        .css_classes(["jam-desktop"])
        .content(&overlay)
        .build();
    install_dialog_motion(&window, &overlay);
    window.present();
    let context = glib::MainContext::default();
    let wait = |ms| context.block_on(glib::timeout_future(std::time::Duration::from_millis(ms)));
    wait(60);
    let dialog = adw::Dialog::builder()
        .css_classes(["jam-expanded-preview"])
        .content_width(400)
        .content_height(220)
        .child(&gtk::Entry::new())
        .build();
    dialog.present(Some(&window));
    assert_eq!(window.visible_dialog().as_ref(), Some(&dialog));
    let sheet = floating_sheet(dialog.upcast_ref()).unwrap();
    let parent = sheet.parent().unwrap();
    let samples = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let clock = window.frame_clock().unwrap();
    let handler = clock.connect_after_paint(glib::clone!(
        #[strong]
        samples,
        move |_| {
            if let Some(bounds) = sheet.compute_bounds(&parent)
                && sheet.width() > 0
            {
                samples.borrow_mut().push((
                    bounds.width() - sheet.width() as f32,
                    bounds.height() - sheet.height() as f32,
                ));
            }
        }
    ));
    wait(400);
    clock.disconnect(handler);
    dialog.close();
    if window.settings().is_gtk_enable_animations() {
        let layer = overlay.last_child().and_downcast::<gtk::Fixed>().unwrap();
        assert!(!layer.can_target());
        let image = layer.last_child().unwrap();
        wait(110);
        let bounds = image.compute_bounds(&overlay).unwrap();
        assert!(bounds.y() < 0.);
        assert!((bounds.width() - overlay.width() as f32).abs() < 0.1);
        assert!(image.opacity() < 1.);
        wait(300);
        assert!(layer.parent().is_none());
    }
    assert!(window.visible_dialog().is_none());
    window.destroy();
    let sizes = samples.borrow();
    assert!(!sizes.is_empty());
    assert!(
        sizes.iter().all(|(w, h)| w.abs() < 0.1 && h.abs() < 0.1),
        "{sizes:?}"
    );
}
