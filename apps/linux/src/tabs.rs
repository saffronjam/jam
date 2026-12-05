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

pub fn reveal(button: &gtk::Button, tabs: &gtk::Box) {
    if let Some(scroll) = tabs
        .ancestor(gtk::ScrolledWindow::static_type())
        .and_downcast::<gtk::ScrolledWindow>()
        && let Some(bounds) = button.compute_bounds(tabs)
        && button.width() > 0
        && bounds.x() >= 0.
    {
        let start = f64::from(tabs.margin_start()) + f64::from(bounds.x());
        scroll
            .hadjustment()
            .clamp_page(start, start + f64::from(bounds.width()));
    }
}

pub fn append(strip: &gtk::Box, desktop: &Rc<Desktop>, tab: &Tab, animate: bool) -> gtk::Button {
    let host = gtk::Overlay::new();
    let button = gtk::Button::new();
    let content = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    content.append(&crate::activity::indicator());
    let icon = gtk::Image::from_icon_name("utilities-terminal-symbolic");
    icon.set_pixel_size(12);
    content.append(&icon);
    let label = gtk::Label::builder()
        .label(&tab.name)
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .max_width_chars(25)
        .build();
    content.append(&label);
    button.set_child(Some(&content));
    button.update_property(&[gtk::accessible::Property::Label(&tab.name)]);
    button.add_css_class("jam-tab");
    button.set_tooltip_text(Some(&tab.name));
    host.set_child(Some(&button));
    crate::chip::mount(strip, &host, animate);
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
        desktop,
        #[weak]
        host,
        #[weak]
        button,
        #[weak]
        content,
        #[strong]
        id,
        move |_, _| {
            crate::rename::begin(
                &desktop,
                &host,
                &content,
                crate::rename::Target::Tab,
                &id,
                &button.tooltip_text().unwrap_or_default(),
            );
        }
    ));
    crate::rename::on_double_click(
        &host,
        glib::clone!(
            #[strong]
            rename,
            move || rename.activate(None)
        ),
    );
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
    crate::pane_card::dock_destination(
        &button,
        desktop,
        jam_core::PaneDestination::Tab { tab: id.clone() },
    );
    let click = gtk::GestureClick::new();
    click.set_button(0);
    click.set_propagation_phase(gtk::PropagationPhase::Capture);
    click.connect_pressed(glib::clone!(
        #[weak]
        button,
        #[weak]
        desktop,
        move |gesture, _, x, y| {
            match gesture.current_button() {
                2 => {
                    close.activate(None);
                }
                3 => {
                    let state = desktop.layout.borrow();
                    let value = state
                        .workspaces
                        .iter()
                        .flat_map(|w| &w.tabs)
                        .find(|tab| tab.id == id)
                        .and_then(|tab| tab.tint.as_deref());
                    crate::menu::popup_with_providers(
                        &button,
                        x,
                        y,
                        &[
                            &[("Rename", rename.clone())],
                            &[("Close Tab", close.clone())],
                        ],
                        &[],
                        Some(crate::tint::menu(&desktop, &id, value, true)),
                    );
                }
                _ => return,
            }
            gesture.set_state(gtk::EventSequenceState::Claimed);
        }
    ));
    button.add_controller(click);

    button
}
