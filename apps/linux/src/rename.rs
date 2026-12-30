use crate::window::Desktop;
use gtk::{glib, prelude::*};
use jam_core::Request;
use std::{cell::Cell, rc::Rc};

pub enum Target {
    Workspace,
    Tab,
}

pub fn editor_at(widget: &gtk::Widget) -> Option<gtk::Widget> {
    widget
        .ancestor(gtk::Entry::static_type())
        .filter(|entry| entry.has_css_class("jam-inline-rename"))
}

pub fn on_double_click(widget: &impl IsA<gtk::Widget>, rename: impl Fn() + 'static) {
    // Activating a row can replace a terminal and reset GTK's gesture count
    // between presses. Track the pair on the row using the user's GTK settings.
    let last = Rc::new(Cell::new(None::<(u32, f64, f64)>));
    let editing_click = Rc::new(Cell::new(false));
    let click = gtk::GestureClick::new();
    click.set_button(gtk::gdk::BUTTON_PRIMARY);
    click.set_propagation_phase(gtk::PropagationPhase::Capture);
    let leave = gtk::EventControllerMotion::new();
    leave.connect_leave(glib::clone!(
        #[strong]
        last,
        move |_| {
            last.take();
        }
    ));
    widget.add_controller(leave);
    click.connect_pressed(glib::clone!(
        #[strong]
        editing_click,
        move |gesture, _, x, y| {
            editing_click.set(false);
            let Some(widget) = gesture.widget() else {
                return;
            };
            if widget
                .pick(x, y, gtk::PickFlags::DEFAULT)
                .as_ref()
                .and_then(editor_at)
                .is_some()
            {
                last.take();
                return;
            }
            // A neighbouring tab can change width when its edit commits on
            // the first press. Measure pointer movement on the window surface.
            let (x, y) = gesture
                .current_event()
                .and_then(|e| e.position())
                .unwrap_or((x, y));
            let now = gesture.current_event_time();
            let settings = widget.settings();
            let distance = f64::from(settings.gtk_double_click_distance());
            if last.take().is_some_and(|(then, px, py)| {
                now.wrapping_sub(then) <= settings.gtk_double_click_time() as u32
                    && (x - px).abs() <= distance
                    && (y - py).abs() <= distance
            }) {
                gesture.set_state(gtk::EventSequenceState::Claimed);
                editing_click.set(true);
            } else {
                last.set(Some((now, x, y)));
            }
        }
    ));
    click.connect_released(move |_, _, _, _| {
        if editing_click.replace(false) {
            rename();
        }
    });
    widget.add_controller(click);
}

pub fn install(window: &adw::ApplicationWindow) {
    // Empty space does not take keyboard focus in GTK. End the edit there too,
    // while letting the same press reach its intended destination.
    let press = gtk::GestureClick::new();
    press.set_button(0);
    press.set_propagation_phase(gtk::PropagationPhase::Capture);
    press.connect_pressed(glib::clone!(
        #[weak]
        window,
        move |_, _, x, y| {
            if let Some(editor) = RootExt::focus(&window).as_ref().and_then(editor_at)
                && window
                    .pick(x, y, gtk::PickFlags::DEFAULT)
                    .as_ref()
                    .and_then(editor_at)
                    != Some(editor)
            {
                RootExt::set_focus(&window, None::<&gtk::Widget>);
            }
        }
    ));
    window.add_controller(press);
}

pub fn begin(
    desktop: &Rc<Desktop>,
    host: &gtk::Overlay,
    label: &impl IsA<gtk::Widget>,
    target: Target,
    id: &str,
    name: &str,
) {
    let id = id.to_owned();
    edit(
        host,
        label,
        target,
        name,
        glib::clone!(
            #[weak]
            desktop,
            move |name: Option<&str>, restore_focus| {
                if let Some(name) = name {
                    desktop.request(Request::Rename {
                        id: id.clone(),
                        name: name.into(),
                    });
                }
                if restore_focus {
                    desktop.restore_focus();
                }
            }
        ),
    );
}

pub(super) fn edit(
    host: &gtk::Overlay,
    label: &impl IsA<gtk::Widget>,
    target: Target,
    name: &str,
    finish_edit: impl Fn(Option<&str>, bool) + 'static,
) {
    if host.last_child() != host.child() {
        return;
    }
    let entry = gtk::Entry::builder()
        .text(name)
        .width_chars(1)
        .valign(gtk::Align::Center)
        .build();
    entry.add_css_class("jam-inline-rename");
    if matches!(target, Target::Tab) {
        entry.add_css_class("jam-tab-rename");
        entry.set_valign(gtk::Align::Fill);
        entry.set_margin_start(8);
        entry.set_margin_end(8);
    }
    entry.update_property(&[gtk::accessible::Property::Label(match target {
        Target::Workspace => "Workspace name",
        Target::Tab => "Tab name",
    })]);
    let label = label.as_ref();
    if matches!(target, Target::Workspace) {
        entry.set_height_request(20);
        if label
            .next_sibling()
            .and_downcast::<gtk::Revealer>()
            .is_some_and(|branch| branch.reveals_child())
        {
            entry.set_valign(gtk::Align::Start);
        }
    }
    label.set_opacity(0.);
    label.update_state(&[gtk::accessible::State::Hidden(true)]);
    host.add_overlay(&entry);
    let original = name.to_owned();
    let finished = Cell::new(false);
    let finish = Rc::new(glib::clone!(
        #[weak]
        host,
        #[weak]
        label,
        #[weak]
        entry,
        move |save: bool, restore_focus: bool| {
            if finished.replace(true) {
                return;
            }
            let text = entry.text();
            let name = text.trim();
            let changed = save
                && name != original
                && (!name.is_empty() || matches!(target, Target::Workspace));
            label.set_opacity(1.);
            label.reset_state(gtk::AccessibleState::Hidden);
            finish_edit(changed.then_some(name), restore_focus);
            // GTK still walks the old focus chain while emitting focus-leave.
            glib::idle_add_local_once(move || host.remove_overlay(&entry));
        }
    ));
    entry.connect_activate(glib::clone!(
        #[strong]
        finish,
        move |_| finish(true, true)
    ));
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    keys.connect_key_pressed(glib::clone!(
        #[strong]
        finish,
        move |_, key, _, _| {
            if key == gtk::gdk::Key::Escape {
                finish(false, true);
                glib::Propagation::Stop
            } else {
                glib::Propagation::Proceed
            }
        }
    ));
    entry.add_controller(keys);
    let focus = gtk::EventControllerFocus::new();
    focus.connect_leave(move |_| finish(true, false));
    entry.add_controller(focus);
    entry.grab_focus();
    entry.select_region(0, -1);
}
