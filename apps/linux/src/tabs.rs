use crate::{session::Selection, window::Desktop};
use gtk::{gdk, gio, glib, prelude::*};
use jam_core::{Request, Tab};
use std::rc::Rc;

#[derive(Clone, glib::Boxed)]
#[boxed_type(name = "JamDraggedTab")]
struct DraggedTab(String);

fn install_drag(button: &gtk::Button, desktop: &Rc<Desktop>, id: &str) {
    let drag = gtk::DragSource::builder()
        .actions(gdk::DragAction::MOVE)
        .build();
    drag.set_content(Some(&gdk::ContentProvider::for_value(
        &DraggedTab(id.into()).to_value(),
    )));
    button.add_controller(drag);
    let drop = gtk::DropTarget::new(DraggedTab::static_type(), gdk::DragAction::MOVE);
    let destination = id.to_owned();
    drop.connect_drop(glib::clone!(
        #[weak]
        desktop,
        #[weak]
        button,
        #[upgrade_or]
        false,
        move |_, value, x, _| {
            let Ok(DraggedTab(source)) = value.get() else {
                return false;
            };
            if source == destination {
                return false;
            }
            let layout = desktop.layout.borrow();
            let Some(workspace) = layout
                .workspaces
                .iter()
                .find(|w| w.tabs.iter().any(|t| t.id == destination))
            else {
                return false;
            };
            let Some(index) = workspace
                .tabs
                .iter()
                .filter(|t| t.id != source)
                .position(|t| t.id == destination)
            else {
                return false;
            };
            let index = index + usize::from(x >= f64::from(button.width()) / 2.);
            desktop.request(Request::MoveTab {
                tab: source,
                workspace: workspace.id.clone(),
                index,
            });
            true
        }
    ));
    button.add_controller(drop);
}

pub fn append(strip: &gtk::Box, desktop: &Rc<Desktop>, tab: &Tab, selected: bool) {
    let stack = gtk::Stack::new();
    let button = gtk::Button::with_label(&tab.name);
    button.set_tooltip_text(Some(&tab.name));
    button.add_css_class(if selected { "raised" } else { "flat" });
    let entry = gtk::Entry::new();
    entry.update_property(&[gtk::accessible::Property::Label("Tab name")]);
    stack.add_named(&button, Some("tab"));
    stack.add_named(&entry, Some("rename"));
    stack.set_hhomogeneous(false);
    stack.set_visible_child_name("tab");
    strip.append(&stack);
    let id = tab.id.clone();
    let weak = Rc::downgrade(desktop);
    button.connect_clicked(glib::clone!(
        #[strong]
        id,
        #[strong]
        weak,
        move |_| {
            if let Some(d) = weak.upgrade() {
                d.select(Selection::Tab(id.clone()));
            }
        }
    ));

    let rename = gio::SimpleAction::new("rename", None);
    rename.connect_activate(glib::clone!(
        #[weak]
        entry,
        #[weak]
        stack,
        #[weak]
        button,
        move |_, _| {
            entry.set_text(&button.label().unwrap_or_default());
            stack.set_visible_child_name("rename");
            entry.grab_focus();
            entry.select_region(0, -1);
        }
    ));
    let close = gio::SimpleAction::new("close", None);
    close.connect_activate(glib::clone!(
        #[strong]
        id,
        #[strong]
        weak,
        move |_, _| {
            if let Some(d) = weak.upgrade() {
                d.request(Request::CloseTab { tab: id.clone() });
            }
        }
    ));
    install_drag(&button, desktop, &id);
    let click = gtk::GestureClick::new();
    click.set_button(0);
    click.set_propagation_phase(gtk::PropagationPhase::Capture);
    click.connect_pressed(glib::clone!(
        #[weak]
        button,
        move |gesture, _, x, y| {
            match gesture.current_button() {
                2 => {
                    close.activate(None);
                }
                3 => {
                    crate::menu::popup(
                        &button,
                        x,
                        y,
                        &[("Rename", rename.clone()), ("Close Tab", close.clone())],
                    );
                }
                _ => return,
            }
            gesture.set_state(gtk::EventSequenceState::Claimed);
        }
    ));
    button.add_controller(click);

    entry.connect_activate(glib::clone!(
        #[strong]
        weak,
        #[weak]
        stack,
        move |e| {
            if let Some(d) = weak.upgrade() {
                let name = e.text().trim().to_string();
                if !name.is_empty() {
                    d.request(Request::Rename {
                        id: id.clone(),
                        name,
                    });
                }
                stack.set_visible_child_name("tab");
                d.restore_focus();
            }
        }
    ));
    let keys = gtk::EventControllerKey::new();
    keys.connect_key_pressed(glib::clone!(
        #[weak]
        stack,
        #[upgrade_or]
        glib::Propagation::Proceed,
        move |_, key, _, _| {
            if key != gdk::Key::Escape {
                return glib::Propagation::Proceed;
            }
            stack.set_visible_child_name("tab");
            if let Some(d) = weak.upgrade() {
                d.restore_focus();
            }
            glib::Propagation::Stop
        }
    ));
    entry.add_controller(keys);
}
