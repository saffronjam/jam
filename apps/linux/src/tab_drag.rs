use crate::{motion, window::Desktop};
use gtk::{gdk, glib, prelude::*};
use std::{
    cell::{Cell, RefCell},
    rc::{Rc, Weak},
};

struct Drag {
    layout: crate::window::LayoutDrag,
    desktop: Weak<Desktop>,
    tab: String,
    workspace: String,
    row: gtk::Box,
    slots: Vec<gtk::Widget>,
    centers: Vec<f64>,
    grab_offset: f64,
    preview_layer: gtk::Fixed,
    chip: gtk::Box,
    grab_x: f64,
    chip_y: f64,
    chip_width: f64,
    viewport_x: Cell<f64>,
    scroll: gtk::ScrolledWindow,
    cancel_key: gtk::EventControllerKey,
    origin: usize,
    index: Cell<usize>,
    css: gtk::CssProvider,
}

impl Drag {
    fn new(desktop: &Rc<Desktop>, button: &gtk::Button, tab: &str, x: f64) -> Option<Self> {
        let drag = desktop.begin_drag(tab)?;
        let slot = button.ancestor(gtk::Revealer::static_type())?;
        let row = slot.parent()?.downcast::<gtk::Box>().ok()?;
        let slots: Vec<_> =
            std::iter::successors(row.first_child(), |c| c.next_sibling()).collect();
        let layout = desktop.layout.borrow();
        let workspace = layout
            .workspaces
            .iter()
            .find(|w| w.tabs.iter().any(|t| t.id == tab))?;
        if !slots
            .iter()
            .map(|s| s.widget_name())
            .zip(&workspace.tabs)
            .all(|(id, t)| id.as_str() == t.id)
            || slots.len() != workspace.tabs.len()
            || !desktop
                .sidebar
                .supports(jam_client::endpoint::of(tab), "move_tab")
        {
            return None;
        }
        let origin = slots.iter().position(|s| *s == slot)?;
        let mut centers = slots
            .iter()
            .map(|s| {
                let b = s.compute_bounds(&row)?;
                Some(f64::from(b.x() + b.width() / 2.))
            })
            .collect::<Option<Vec<_>>>()?;
        let grab = button.compute_point(&row, &gtk::graphene::Point::new(x as f32, 0.))?;
        let grab_offset = centers.remove(origin) - f64::from(grab.x());
        let overlay = row.parent()?.downcast::<gtk::Overlay>().ok()?;
        let scroll = row
            .ancestor(gtk::ScrolledWindow::static_type())?
            .downcast::<gtk::ScrolledWindow>()
            .ok()?;
        let bounds = button.compute_bounds(&overlay)?;
        // Gesture coordinates start inside the padding, the preview includes it.
        let grab_x = row.compute_point(&overlay, &grab)?.x() - bounds.x();
        let width = slot.width() + row.spacing();
        let css = gtk::CssProvider::new();
        let transition = if row.settings().is_gtk_enable_animations() {
            "220ms"
        } else {
            "0ms"
        };
        css.load_from_string(&format!(
            ".jam-tab-reorder {{transition: transform {transition} cubic-bezier(.22,1,.36,1);}}
             .jam-tab-reorder.earlier {{transform: translateX(-{width}px);}}
             .jam-tab-reorder.later {{transform: translateX({width}px);}}"
        ));
        gtk::style_context_add_provider_for_display(
            &row.display(),
            &css,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION + 1,
        );
        for slot in &slots {
            slot.add_css_class("jam-tab-reorder");
        }
        let preview_layer = gtk::Fixed::new();
        preview_layer.set_can_target(false);
        let chip = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        chip.add_css_class("jam-tab-backdrop");
        let preview =
            gtk::Picture::for_paintable(&gtk::WidgetPaintable::new(Some(button)).current_image());
        preview.set_size_request(
            bounds.width().round() as i32,
            bounds.height().round() as i32,
        );
        preview.add_css_class("jam-grabbed-tab");
        chip.append(&preview);
        row.set_cursor_from_name(Some("grabbing"));
        preview_layer.put(&chip, f64::from(bounds.x()), f64::from(bounds.y()));
        overlay.add_overlay(&preview_layer);
        motion::animate(
            &preview,
            120,
            glib::clone!(
                #[weak]
                preview,
                move |t| preview.set_opacity(1. - 0.25 * t)
            ),
        );
        Some(Self {
            layout: drag,
            desktop: Rc::downgrade(desktop),
            tab: tab.into(),
            workspace: workspace.id.clone(),
            row,
            slots,
            centers,
            grab_offset,
            preview_layer,
            chip,
            grab_x: f64::from(grab_x),
            chip_y: f64::from(bounds.y()),
            chip_width: f64::from(bounds.width()),
            viewport_x: Cell::new(0.),
            scroll,
            cancel_key: gtk::EventControllerKey::new(),
            origin,
            index: Cell::new(origin),
            css,
        })
    }

    fn preview(&self, index: usize) {
        if self.index.replace(index) == index {
            return;
        }
        for (i, slot) in self.slots.iter().enumerate() {
            if self.origin < i && i <= index {
                slot.add_css_class("earlier");
            } else {
                slot.remove_css_class("earlier");
            }
            if index <= i && i < self.origin {
                slot.add_css_class("later");
            } else {
                slot.remove_css_class("later");
            }
        }
    }

    fn position(&self) {
        let adjustment = self.scroll.hadjustment();
        let pointer = self.viewport_x.get();
        let left =
            (pointer - self.grab_x).clamp(0., (adjustment.page_size() - self.chip_width).max(0.));
        self.preview_layer
            .move_(&self.chip, adjustment.value() + left, self.chip_y);
        let row_x = adjustment.value() + pointer - f64::from(self.row.margin_start());
        self.preview(motion::reorder_index(
            &self.centers,
            self.index.get(),
            row_x + self.grab_offset,
        ));
    }

    fn track(&self, button: &gtk::Button, x: f64) {
        if let Some(point) =
            button.compute_point(&self.scroll, &gtk::graphene::Point::new(x as f32, 0.))
        {
            self.viewport_x.set(f64::from(point.x()));
            self.position();
        }
    }

    fn scroll_at_edge(&self, seconds: f64) {
        let adjustment = self.scroll.hadjustment();
        let pointer = self.viewport_x.get();
        let edge = 24.;
        let direction =
            ((pointer - (adjustment.page_size() - edge)).max(0.) - (edge - pointer).max(0.)) / edge;
        let old = adjustment.value();
        adjustment.set_value(old + direction.clamp(-1., 1.) * 480. * seconds);
        if old != adjustment.value() {
            self.position();
        }
    }

    fn current(&self) -> bool {
        self.slots
            .iter()
            .cloned()
            .eq(std::iter::successors(self.row.first_child(), |c| {
                c.next_sibling()
            }))
    }

    fn commit(&self) {
        if self.index.get() != self.origin
            && self.current()
            && let Some(desktop) = self.desktop.upgrade()
        {
            desktop.move_tab(
                self.layout.clone(),
                &self.tab,
                &self.workspace,
                self.index.get(),
            );
        }
    }

    fn clear(&self) {
        if !self.slots[self.origin].has_css_class("jam-tab-reorder") {
            return;
        }
        if let Some(widget) = self.cancel_key.widget() {
            widget.remove_controller(&self.cancel_key);
        }
        gtk::style_context_remove_provider_for_display(&self.row.display(), &self.css);
        for slot in &self.slots {
            for class in ["jam-tab-reorder", "earlier", "later"] {
                slot.remove_css_class(class);
            }
        }
        if let Some(overlay) = self.preview_layer.parent().and_downcast::<gtk::Overlay>() {
            overlay.remove_overlay(&self.preview_layer);
        }
        self.row.set_cursor_from_name(None);
        let source = &self.slots[self.origin];
        source.remove_css_class("jam-tab-source");
        motion::animate(
            source,
            180,
            glib::clone!(
                #[weak]
                source,
                move |t| {
                    if !source.has_css_class("jam-tab-source") {
                        source.set_opacity(0.75 + 0.25 * t);
                    }
                }
            ),
        );
    }
}

pub fn source(button: &gtk::Button, desktop: &Rc<Desktop>, tab: &str) {
    button
        .ancestor(gtk::Revealer::static_type())
        .unwrap()
        .set_widget_name(tab);
    let gesture = gtk::GestureDrag::new();
    gesture.set_propagation_phase(gtk::PropagationPhase::Capture);
    let active = Rc::new(RefCell::new(None::<Rc<Drag>>));
    let tab = tab.to_owned();
    gesture.connect_drag_update(glib::clone!(
        #[weak]
        desktop,
        #[weak]
        button,
        #[strong]
        active,
        move |gesture, dx, dy| {
            let Some((start, _)) = gesture.start_point() else {
                return;
            };
            if active.borrow().is_none() {
                if dx.hypot(dy) < 4. {
                    return;
                }
                let Some(root) = button.root().and_downcast::<gtk::Window>() else {
                    return;
                };
                let Some(drag) = Drag::new(&desktop, &button, &tab, start) else {
                    return;
                };
                gesture.set_state(gtk::EventSequenceState::Claimed);
                let drag = Rc::new(drag);
                drag.slots[drag.origin].add_css_class("jam-tab-source");
                drag.slots[drag.origin].set_opacity(0.);
                drag.cancel_key
                    .set_propagation_phase(gtk::PropagationPhase::Capture);
                drag.cancel_key.connect_key_pressed(glib::clone!(
                    #[weak]
                    gesture,
                    #[strong]
                    active,
                    #[upgrade_or]
                    glib::Propagation::Proceed,
                    move |_, key, _, _| {
                        if key != gdk::Key::Escape {
                            return glib::Propagation::Proceed;
                        }
                        if let Some(drag) = active.take() {
                            drag.clear();
                        }
                        gesture.reset();
                        glib::Propagation::Stop
                    }
                ));
                root.add_controller(drag.cancel_key.clone());
                let weak = Rc::downgrade(&drag);
                let previous = Cell::new(glib::monotonic_time());
                button.add_tick_callback(move |_, clock| {
                    let Some(drag) = weak.upgrade() else {
                        return glib::ControlFlow::Break;
                    };
                    let now = clock.frame_time();
                    drag.scroll_at_edge(
                        ((now - previous.replace(now)) as f64 / 1_000_000.).clamp(0., 0.05),
                    );
                    glib::ControlFlow::Continue
                });
                active.replace(Some(drag));
            }
            if let Some(drag) = &*active.borrow() {
                drag.track(&button, start + dx);
            }
        }
    ));
    gesture.connect_cancel(glib::clone!(
        #[strong]
        active,
        move |_, _| {
            if let Some(drag) = active.take() {
                drag.clear();
            }
        }
    ));
    gesture.connect_drag_end(move |_, _, _| {
        if let Some(drag) = active.take() {
            drag.clear();
            drag.commit();
        }
    });
    button.add_controller(gesture);
}
