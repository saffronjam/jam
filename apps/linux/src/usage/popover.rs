use gtk::{gdk, glib, graphene, prelude::*, subclass::prelude::*};

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct UsagePopover;

    #[glib::object_subclass]
    impl ObjectSubclass for UsagePopover {
        const NAME: &'static str = "JamUsagePopover";
        type Type = super::UsagePopover;
        type ParentType = gtk::Popover;
    }
    impl ObjectImpl for UsagePopover {}
    impl PopoverImpl for UsagePopover {}
    impl WidgetImpl for UsagePopover {
        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            self.parent_snapshot(snapshot);
            self.obj().draw_tip(snapshot);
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

    fn draw_tip(&self, snapshot: &gtk::Snapshot) -> Option<()> {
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
        #[allow(deprecated)]
        let (fill, border) = {
            let style = self.style_context();
            (
                style.lookup_color("jam_bg")?,
                style.lookup_color("jam_border")?,
            )
        };
        let cr = snapshot.append_cairo(&graphene::Rect::new(
            0.,
            0.,
            self.width() as f32,
            self.height() as f32,
        ));
        cr.translate(if faces_left { left } else { right }, center);
        if !faces_left {
            cr.scale(-1., 1.);
        }
        // Cover the native panel's edge at the join and stroke only the
        // outside curve. The compositor still places and flips the popover.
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
}
