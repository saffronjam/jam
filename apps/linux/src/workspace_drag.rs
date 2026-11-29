use crate::window::Desktop;
use gtk::{gdk, glib, prelude::*};
use jam_client::endpoint;
use jam_core::Request;
use std::rc::Rc;

#[derive(Clone, glib::Boxed)]
#[boxed_type(name = "JamDraggedWorkspace")]
struct DraggedWorkspace(String);

pub fn install(list: &gtk::ListBox, desktop: &Rc<Desktop>) {
    let drag = gtk::DragSource::builder()
        .actions(gdk::DragAction::MOVE)
        .build();
    drag.connect_prepare(glib::clone!(
        #[weak]
        list,
        #[weak]
        desktop,
        #[upgrade_or]
        None,
        move |_, _, y| {
            let id = list.row_at_y(y as i32)?.widget_name().to_string();
            if !desktop.creations.rows().is_empty()
                || !desktop.removing.borrow().is_empty()
                || !desktop
                    .layout
                    .borrow()
                    .workspaces
                    .iter()
                    .any(|w| w.id == id)
            {
                return None;
            }
            Some(gdk::ContentProvider::for_value(
                &DraggedWorkspace(id).to_value(),
            ))
        }
    ));
    list.add_controller(drag);
    let drop = gtk::DropTarget::new(DraggedWorkspace::static_type(), gdk::DragAction::MOVE);
    drop.connect_drop(glib::clone!(
        #[weak]
        list,
        #[weak]
        desktop,
        #[upgrade_or]
        false,
        move |_, value, _, y| {
            let Ok(DraggedWorkspace(source)) = value.get() else {
                return false;
            };
            let Some(row) = list.row_at_y(y as i32) else {
                return false;
            };
            let destination = row.widget_name();
            if destination == source
                || !desktop.creations.rows().is_empty()
                || !desktop.removing.borrow().is_empty()
            {
                return false;
            }
            let layout = desktop.layout.borrow();
            let siblings = |id: &str| layout.workspaces.iter().find(|w| w.id == id);
            let (Some(from), Some(to)) = (siblings(&source), siblings(&destination)) else {
                return false;
            };
            let host = endpoint::of(&source);
            if endpoint::of(&destination) != host || from.parent != to.parent {
                return false;
            }
            let mut order = Vec::new();
            let mut moving = Vec::new();
            let mut before = None;
            let mut after = 0;
            for w in layout
                .workspaces
                .iter()
                .filter(|w| endpoint::of(&w.id) == host)
            {
                if w.id == source || w.parent.as_deref() == Some(&source) {
                    moving.push(w.id.clone());
                } else {
                    if w.id == to.id {
                        before = Some(order.len());
                    }
                    order.push(w.id.clone());
                    if w.id == to.id || w.parent.as_deref() == Some(&to.id) {
                        after = order.len();
                    }
                }
            }
            let Some(bounds) = row.compute_bounds(&list) else {
                return false;
            };
            let index = if y >= f64::from(bounds.y() + bounds.height() / 2.) {
                after
            } else {
                before.unwrap()
            };
            order.splice(index..index, moving);
            std::mem::drop(layout);
            desktop.select(crate::session::Selection::Workspace(source));
            desktop.request(Request::ReorderWorkspaces { workspaces: order });
            true
        }
    ));
    list.add_controller(drop);
}
