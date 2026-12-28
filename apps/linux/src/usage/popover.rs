use adw::prelude::*;
use gtk::{gdk, glib, graphene, gsk, subclass::prelude::*};
use std::cell::{Cell, RefCell};

const DURATION: i64 = 280;

struct Frame {
    node: gsk::RenderNode,
    tip: graphene::Point,
    origin: graphene::Point,
    size: graphene::Size,
}

impl Frame {
    // Scale the complete panel, including its arrow, about the actual tip.
    // The compositor can flip the popup or shift it along the screen edge.
    fn draw(&self, snapshot: &gtk::Snapshot, t: f64) {
        if t >= 1. {
            snapshot.append_node(&self.node);
            return;
        }
        let opacity = adw::Easing::EaseInOutSine.ease(t);
        let scale = 0.82 + 0.18 * opacity as f32;
        snapshot.save();
        snapshot.push_opacity(opacity);
        snapshot.translate(&self.tip);
        snapshot.scale(scale, scale);
        snapshot.translate(&graphene::Point::new(-self.tip.x(), -self.tip.y()));
        snapshot.append_node(&self.node);
        snapshot.pop();
        snapshot.restore();
    }

    fn place(&self, layer: &gtk::Fixed, t: f64) {
        let image = layer.first_child().and_downcast::<gtk::Picture>().unwrap();
        let snapshot = gtk::Snapshot::new();
        self.draw(&snapshot, t);
        image.set_paintable(snapshot.to_paintable(Some(&self.size)).as_ref());
        layer.move_(&image, self.origin.x().into(), self.origin.y().into());
    }
}

fn layer(overlay: &gtk::Overlay) -> gtk::Fixed {
    let layer = gtk::Fixed::new();
    layer.set_can_target(false);
    layer.set_accessible_role(gtk::AccessibleRole::Presentation);
    let image = gtk::Picture::new();
    image.set_can_shrink(false);
    layer.put(&image, 0., 0.);
    overlay.add_overlay(&layer);
    layer
}

#[gtk::test]
fn popover_scales_uniformly_around_either_tip_and_fades() {
    let panel = gtk::Snapshot::new();
    panel.append_color(&gdk::RGBA::WHITE, &graphene::Rect::new(0., 0., 400., 240.));
    let node = panel.to_node().unwrap();
    for x in [0., 400.] {
        let frame = Frame {
            node: node.clone(),
            tip: graphene::Point::new(x, 162.),
            origin: graphene::Point::new(0., 0.),
            size: graphene::Size::new(400., 240.),
        };
        let snapshot = gtk::Snapshot::new();
        frame.draw(&snapshot, 0.5);
        let rendered = snapshot.to_node().unwrap();
        let bounds = rendered.bounds();
        let scale = bounds.width() / 400.;
        assert!(scale > 0. && scale < 1.);
        assert!((bounds.height() / 240. - scale).abs() < 0.001);
        assert!((bounds.x() + x * scale - x).abs() < 0.01);
        assert!((bounds.y() + 162. * scale - 162.).abs() < 0.01);
        let opacity = rendered
            .downcast_ref::<gsk::OpacityNode>()
            .unwrap()
            .opacity();
        assert!((opacity - 0.5).abs() < 0.001);
    }
}

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct UsagePopover {
        progress: Cell<f64>,
        backing: RefCell<Option<gtk::Fixed>>,
        frame: RefCell<Option<Frame>>,
        tick: RefCell<Option<gtk::TickCallbackId>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for UsagePopover {
        const NAME: &'static str = "JamUsagePopover";
        type Type = super::UsagePopover;
        type ParentType = gtk::Popover;
    }
    impl ObjectImpl for UsagePopover {}
    impl PopoverImpl for UsagePopover {}
    impl UsagePopover {
        fn overlay(&self) -> Option<gtk::Overlay> {
            self.obj()
                .root()
                .and_downcast::<adw::ApplicationWindow>()?
                .content()
                .and_downcast::<gtk::Overlay>()
        }
    }
    impl WidgetImpl for UsagePopover {
        fn size_allocate(&self, width: i32, height: i32, baseline: i32) {
            self.parent_size_allocate(width, height, baseline);
            // GTK 4.14 marks the full CSS panel opaque on every allocation.
            // Wayland must composite the window behind our scaled, fading node.
            if let Some(surface) = self.obj().surface() {
                surface.set_opaque_region(None);
            }
        }
        fn map(&self) {
            self.parent_map();
            let pop = self.obj();
            self.tick.replace(crate::motion::interpolate(
                &*pop,
                DURATION,
                glib::clone!(
                    #[weak]
                    pop,
                    move |p| {
                        pop.imp().progress.set(p);
                        pop.queue_draw();
                    }
                ),
            ));
        }
        fn unmap(&self) {
            if let Some(tick) = self.tick.take() {
                tick.remove();
            }
            let start = self.progress.get();
            let backing = self.backing.take();
            if let Some(overlay) = self.overlay()
                && let Some(frame) = self.frame.take()
                && overlay.is_mapped()
                && start > 0.
                && self.obj().settings().is_gtk_enable_animations()
            {
                let layer = backing.unwrap_or_else(|| layer(&overlay));
                crate::motion::interpolate(
                    &layer,
                    (DURATION as f64 * start).round() as i64,
                    glib::clone!(
                        #[weak]
                        layer,
                        #[weak]
                        overlay,
                        move |t| {
                            if t == 1. {
                                overlay.remove_overlay(&layer);
                            } else {
                                frame.place(&layer, start * (1. - t));
                            }
                        }
                    ),
                );
            } else if let Some(layer) = backing
                && let Some(overlay) = layer.parent().and_downcast::<gtk::Overlay>()
            {
                overlay.remove_overlay(&layer);
            }
            self.parent_unmap();
        }
        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let pop = self.obj();
            let panel = gtk::Snapshot::new();
            self.parent_snapshot(&panel);
            let position = pop.draw_tip(&panel);
            let Some(node) = panel.to_node() else { return };
            let Some((tip, origin)) = position else {
                snapshot.append_node(&node);
                return;
            };
            let frame = Frame {
                node,
                tip,
                origin,
                size: graphene::Size::new(pop.width() as f32, pop.height() as f32),
            };
            frame.draw(snapshot, self.progress.get());
            self.frame.replace(Some(frame));
            // GDK removes an autohiding surface before the window can paint
            // another frame. Keep the final render node directly underneath
            // the popup so every dismissal can start without a blank frame.
            if self.progress.get() == 1. && pop.settings().is_gtk_enable_animations() {
                glib::idle_add_local_once(glib::clone!(
                    #[weak]
                    pop,
                    move || {
                        let imp = pop.imp();
                        if pop.is_mapped()
                            && let Some(overlay) = imp.overlay()
                            && let Some(frame) = imp.frame.borrow().as_ref()
                        {
                            let mut backing = imp.backing.borrow_mut();
                            frame.place(backing.get_or_insert_with(|| layer(&overlay)), 1.);
                        }
                    }
                ));
            }
        }
    }
}

glib::wrapper! {
    pub struct UsagePopover(ObjectSubclass<imp::UsagePopover>)
        @extends gtk::Popover, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, gtk::Native, gtk::ShortcutManager;
}

impl UsagePopover {
    pub(super) fn new() -> Self {
        glib::Object::builder()
            .property("position", gtk::PositionType::Right)
            .build()
    }

    fn draw_tip(&self, snapshot: &gtk::Snapshot) -> Option<(graphene::Point, graphene::Point)> {
        let parent = self.parent()?;
        let native = parent.native()?;
        let popup = self.surface()?.dynamic_cast::<gdk::Popup>().ok()?;
        let (_, anchor) = self.pointing_to();
        let center = graphene::Point::new(
            (anchor.x() + anchor.width() / 2) as f32,
            (anchor.y() + anchor.height() / 2) as f32,
        );
        let point = parent.compute_point(native.upcast_ref::<gtk::Widget>(), &center)?;
        let (px, py) = native.surface_transform();
        let (sx, sy) = self.surface_transform();
        let x = f64::from(point.x()) + px - f64::from(popup.position_x()) - sx;
        let y = f64::from(point.y()) + py - f64::from(popup.position_y()) - sy;
        let bounds = self.first_child()?.compute_bounds(self)?;
        let left = f64::from(bounds.x());
        let right = left + f64::from(bounds.width());
        let faces_left = x < (left + right) / 2.;
        let inset = 31_f64.min(f64::from(bounds.height()) / 2.);
        let top = f64::from(bounds.y());
        let center = y.clamp(top + inset, top + f64::from(bounds.height()) - inset);
        let cr = snapshot.append_cairo(&graphene::Rect::new(
            0.,
            0.,
            self.width() as f32,
            self.height() as f32,
        ));
        let edge = if faces_left { left } else { right };
        cr.translate(edge, center);
        if !faces_left {
            cr.scale(-1., 1.);
        }
        paint_tip(self.upcast_ref(), &cr)?;
        let tip = edge + if faces_left { -9.5 } else { 9.5 };
        let origin = graphene::Point::new(point.x() - x as f32, point.y() - y as f32);
        Some((graphene::Point::new(tip as f32, center as f32), origin))
    }
}

pub(crate) fn paint_tip(widget: &gtk::Widget, cr: &gtk::cairo::Context) -> Option<()> {
    #[allow(deprecated)]
    let (fill, border) = {
        let style = widget.style_context();
        (
            style.lookup_color("jam_bg")?,
            style.lookup_color("jam_border")?,
        )
    };
    // Stroke only the outside curve and cover the border at the join.
    cr.move_to(0.5, -12.);
    cr.curve_to(0.5, -7.5, -9.5, -2.5, -9.5, 0.);
    cr.curve_to(-9.5, 2.5, 0.5, 7.5, 0.5, 12.);
    let edge = cr.copy_path().ok()?;
    cr.line_to(2., 12.);
    cr.line_to(2., -12.);
    cr.close_path();
    cr.set_source_color(&fill);
    cr.fill().ok()?;
    cr.append_path(&edge);
    cr.set_line_width(1.);
    cr.set_source_color(&border);
    cr.stroke().ok()
}
