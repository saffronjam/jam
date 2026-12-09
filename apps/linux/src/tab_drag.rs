use crate::{motion, window::Desktop};
use gtk::{gdk, glib, prelude::*};
use std::{
    cell::{Cell, RefCell},
    rc::{Rc, Weak},
};

#[derive(Clone, glib::Boxed)]
#[boxed_type(name = "JamDraggedTab")]
struct DraggedTab(Rc<Drag>);

struct Drag {
    desktop: Weak<Desktop>,
    tab: String,
    workspace: String,
    row: gtk::Box,
    slots: Vec<gtk::Widget>,
    centers: Vec<f64>,
    grab_offset: f64,
    hotspot: (i32, i32),
    origin: usize,
    index: Cell<usize>,
    css: gtk::CssProvider,
}

impl Drag {
    fn new(desktop: &Rc<Desktop>, button: &gtk::Button, tab: &str, x: f64, y: f64) -> Option<Self> {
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
        Some(Self {
            desktop: Rc::downgrade(desktop),
            tab: tab.into(),
            workspace: workspace.id.clone(),
            row,
            slots,
            centers,
            grab_offset,
            hotspot: (x.round() as i32, y.round() as i32),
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

    fn motion(&self, x: f64) {
        self.preview(motion::reorder_index(
            &self.centers,
            self.index.get(),
            x + self.grab_offset,
        ));
    }

    fn current(&self) -> bool {
        self.slots
            .iter()
            .cloned()
            .eq(std::iter::successors(self.row.first_child(), |c| {
                c.next_sibling()
            }))
    }

    fn send(&self, workspace: &str, index: usize) -> bool {
        let Some(desktop) = self.desktop.upgrade() else {
            return false;
        };
        if !self.current()
            || jam_client::endpoint::of(&self.tab) != jam_client::endpoint::of(workspace)
        {
            return false;
        }
        desktop.move_tab(&self.tab, workspace, index)
    }

    fn clear(&self) {
        if !self.slots[self.origin].has_css_class("jam-tab-reorder") {
            return;
        }
        gtk::style_context_remove_provider_for_display(&self.row.display(), &self.css);
        for slot in &self.slots {
            for class in ["jam-tab-reorder", "earlier", "later"] {
                slot.remove_css_class(class);
            }
        }
        self.slots[self.origin].set_opacity(1.);
    }
}

pub fn source(button: &gtk::Button, desktop: &Rc<Desktop>, tab: &str) {
    button
        .ancestor(gtk::Revealer::static_type())
        .unwrap()
        .set_widget_name(tab);
    let source = gtk::DragSource::builder()
        .actions(gdk::DragAction::MOVE)
        .propagation_phase(gtk::PropagationPhase::Capture)
        .build();
    let active = Rc::new(RefCell::new(None::<DraggedTab>));
    let tab = tab.to_owned();
    source.connect_prepare(glib::clone!(
        #[weak]
        desktop,
        #[weak]
        button,
        #[strong]
        active,
        #[upgrade_or]
        None,
        move |_, x, y| {
            let drag = DraggedTab(Rc::new(Drag::new(&desktop, &button, &tab, x, y)?));
            let value = drag.to_value();
            active.replace(Some(drag));
            Some(gdk::ContentProvider::for_value(&value))
        }
    ));
    source.connect_drag_begin(glib::clone!(
        #[strong]
        active,
        #[weak]
        button,
        move |_, drag| {
            if let Some(DraggedTab(d)) = &*active.borrow() {
                // Snapshot the label and icons. A snapshot of the whole button
                // also carries its keyboard focus ring into the drag surface.
                let content = gtk::WidgetPaintable::new(button.child().as_ref()).current_image();
                let copy = gtk::Button::builder()
                    .css_classes(button.css_classes())
                    .focusable(false)
                    .child(&gtk::Picture::for_paintable(&content))
                    .build();
                let icon = gtk::DragIcon::for_drag(drag);
                icon.add_css_class("jam-desktop");
                icon.set_child(Some(&copy));
                drag.set_hotspot(d.hotspot.0, d.hotspot.1);
                d.slots[d.origin].set_opacity(0.);
            }
        }
    ));
    source.connect_drag_end(move |_, _, _| {
        if let Some(DraggedTab(d)) = active.take() {
            d.clear();
        }
    });
    // GTK delays starting native DnD. Reserve a moving tab's sequence
    // immediately so the surrounding window handle cannot drag the window.
    let reserve = gtk::GestureDrag::new();
    reserve.set_propagation_phase(gtk::PropagationPhase::Capture);
    reserve.connect_drag_update(|gesture, dx, dy| {
        if dx.hypot(dy) >= 4. {
            gesture.set_state(gtk::EventSequenceState::Claimed);
        }
    });
    button.add_controller(reserve.clone());
    button.add_controller(source.clone());
    reserve.group_with(&source);
}

pub fn strip(row: &gtk::Box) {
    let target = gtk::DropTarget::new(DraggedTab::static_type(), gdk::DragAction::MOVE);
    target.set_preload(true);
    let motion = glib::clone!(
        #[weak]
        row,
        #[upgrade_or]
        gdk::DragAction::empty(),
        move |target: &gtk::DropTarget, x: f64, _: f64| {
            if let Some(DraggedTab(d)) = target.value().and_then(|v| v.get().ok())
                && d.current()
            {
                if d.row == row {
                    d.motion(x);
                    return gdk::DragAction::MOVE;
                }
                if row.first_child().is_some_and(|s| {
                    jam_client::endpoint::of(&s.widget_name()) == jam_client::endpoint::of(&d.tab)
                }) {
                    return gdk::DragAction::MOVE;
                }
            }
            gdk::DragAction::empty()
        }
    );
    target.connect_enter(motion.clone());
    target.connect_motion(motion);
    target.connect_leave(|target| {
        if let Some(DraggedTab(d)) = target.value().and_then(|v| v.get().ok())
            && d.current()
        {
            d.preview(d.origin);
        }
    });
    target.connect_drop(glib::clone!(
        #[weak]
        row,
        #[upgrade_or]
        false,
        move |_, value, x, _| {
            let Ok(DraggedTab(d)) = value.get() else {
                return false;
            };
            if d.row == row {
                d.motion(x);
                let accepted = d.index.get() == d.origin || d.send(&d.workspace, d.index.get());
                d.clear();
                return accepted;
            }
            let slots = std::iter::successors(row.first_child(), |c| c.next_sibling());
            let Some(first) = row.first_child() else {
                return false;
            };
            let Some(desktop) = d.desktop.upgrade() else {
                return false;
            };
            let layout = desktop.layout.borrow();
            let Some(w) = layout
                .workspaces
                .iter()
                .find(|w| w.tabs.iter().any(|t| t.id == first.widget_name().as_str()))
            else {
                return false;
            };
            let index = slots
                .filter_map(|slot| slot.compute_bounds(&row))
                .take_while(|r| f64::from(r.x() + r.width() / 2.) < x)
                .count();
            d.send(&w.id, index)
        }
    ));
    row.add_controller(target);
}

pub fn sidebar(list: &gtk::ListBox, desktop: &Rc<Desktop>) {
    let target = gtk::DropTarget::new(DraggedTab::static_type(), gdk::DragAction::MOVE);
    target.connect_drop(glib::clone!(
        #[weak]
        list,
        #[weak]
        desktop,
        #[upgrade_or]
        false,
        move |_, value, _, y| {
            let Ok(DraggedTab(d)) = value.get() else {
                return false;
            };
            let Some(row) = list.row_at_y(y as i32) else {
                return false;
            };
            let layout = desktop.layout.borrow();
            let Some(w) = layout
                .workspaces
                .iter()
                .find(|w| w.id == row.widget_name().as_str())
            else {
                return false;
            };
            d.send(
                &w.id,
                w.tabs
                    .len()
                    .saturating_sub(usize::from(w.id == d.workspace)),
            )
        }
    ));
    list.add_controller(target);
}
