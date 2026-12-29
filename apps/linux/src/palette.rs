use crate::{session::Selection, window::Desktop};
use adw::prelude::*;
use gtk::{Orientation, glib};
use std::{cell::RefCell, rc::Rc};

pub const COMMANDS: &[(&str, &str)] = &[
    ("find", "Find in Pane History"),
    ("new_tab", "New Tab"),
    ("split_right", "Split Right"),
    ("split_down", "Split Down"),
    ("close_pane", "Close Pane"),
    ("new_workspace", "New Workspace"),
    ("open_workspace", "Open Workspace"),
    ("add_remote", "Add Remote…"),
    ("new_worktree", "New Worktree"),
    ("open_worktree", "Open Worktree"),
    ("close_workspace", "Close Workspace"),
    ("agent_integrations", "Agent Integrations"),
    ("settings", "Settings"),
    ("find_next", "Find Next"),
    ("find_previous", "Find Previous"),
];

#[derive(Default)]
pub(super) struct Palette {
    list: gtk::ListBox,
    choices: RefCell<Vec<Choice>>,
}

impl Palette {
    pub(super) fn refresh_commands(&self, desktop: &Desktop) {
        if !self.list.is_mapped() {
            return;
        }
        for (index, choice) in self.choices.borrow().iter().enumerate() {
            if let Choice::Command(action) = choice
                && let Some(row) = self.list.row_at_index(index as i32)
            {
                row.set_sensitive(desktop.command_enabled(action));
            }
        }
    }
}

pub fn install(desktop: &Rc<Desktop>, window: &adw::ApplicationWindow) -> gtk::gio::SimpleAction {
    let pop = adw::Dialog::builder()
        .title("Command Palette")
        .content_width(540)
        .content_height(410)
        .build();
    let content = gtk::Box::new(Orientation::Vertical, 8);
    content.add_css_class("jam-palette-body");
    let hint = "Search commands, workspaces, tabs, and panes";
    let field = gtk::Entry::builder()
        .placeholder_text(hint)
        .width_chars(36)
        .build();
    field.update_property(&[gtk::accessible::Property::Label(hint)]);
    let list = desktop.palette.list.clone();
    list.add_css_class("boxed-list");
    list.set_selection_mode(gtk::SelectionMode::Single);
    let empty = gtk::Label::builder()
        .label("No matching commands")
        .css_classes(["dim-label"])
        .margin_top(8)
        .margin_bottom(8)
        .build();
    list.set_placeholder(Some(&empty));
    let scroll = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .max_content_height(356)
        .propagate_natural_height(true)
        .child(&list)
        .build();
    content.append(&field);
    content.append(&scroll);
    pop.set_child(Some(&content));
    pop.set_focus(Some(&field));
    let backdrop_click = gtk::GestureClick::new();
    backdrop_click.set_button(gtk::gdk::BUTTON_PRIMARY);
    backdrop_click.set_propagation_phase(gtk::PropagationPhase::Capture);
    backdrop_click.connect_pressed(glib::clone!(
        #[weak]
        pop,
        #[weak]
        content,
        move |gesture, _, x, y| {
            let point = gtk::graphene::Point::new(x as f32, y as f32);
            if content
                .compute_bounds(&pop)
                .is_some_and(|bounds| !bounds.contains_point(&point))
            {
                gesture.set_state(gtk::EventSequenceState::Claimed);
                pop.close();
            }
        }
    ));
    pop.add_controller(backdrop_click);
    let weak = Rc::downgrade(desktop);
    let fill = {
        let list = list.clone();

        move |query: &str| {
            while let Some(row) = list.row_at_index(0) {
                list.remove(&row);
            }
            let Some(desktop) = weak.upgrade() else {
                return;
            };
            let mut choices = desktop.palette.choices.borrow_mut();
            choices.clear();
            let query = query.trim().to_lowercase();
            for (title, detail, status, enabled, choice) in
                COMMANDS
                    .iter()
                    .map(|(id, title)| {
                        (
                            title.to_string(),
                            desktop.binding_label(id),
                            None,
                            desktop.command_enabled(id),
                            Choice::Command(id),
                        )
                    })
                    .chain(desktop.navigation().into_iter().map(
                        |(name, detail, status, target)| {
                            (name, detail, status, true, Choice::Destination(target))
                        },
                    ))
            {
                let haystack = match &choice {
                    Choice::Command(_) => title.to_lowercase(),
                    Choice::Destination(_) => format!("{title} {detail}").to_lowercase(),
                };
                if !query.split_whitespace().all(|word| {
                    let mut letters = haystack.chars();
                    word.chars().all(|letter| letters.any(|c| c == letter))
                }) {
                    continue;
                }
                let row = gtk::ListBoxRow::new();
                let label = gtk::Label::builder()
                    .label(&title)
                    .xalign(0.0)
                    .margin_start(12)
                    .margin_end(12)
                    .margin_top(7)
                    .margin_bottom(7)
                    .build();
                let line = gtk::Box::new(Orientation::Horizontal, 5);
                if let Some(status) = status {
                    let indicator = crate::activity::indicator();
                    crate::activity::update(&indicator, Some(status));
                    line.append(&indicator);
                }
                line.append(&label);
                let detail = gtk::Label::builder()
                    .label(&detail)
                    .xalign(1.)
                    .hexpand(true)
                    .margin_end(10)
                    .ellipsize(gtk::pango::EllipsizeMode::Middle)
                    .css_classes(["caption", "dim-label"])
                    .build();
                line.append(&detail);
                row.set_child(Some(&line));
                row.set_sensitive(enabled);
                row.update_property(&[gtk::accessible::Property::Label(&title)]);
                choices.push(choice);
                list.append(&row);
            }
            list.select_row(list.row_at_index(0).as_ref());
        }
    };
    let fill = Rc::new(fill);
    field.connect_changed(glib::clone!(
        #[strong]
        fill,
        move |e| fill(&e.text())
    ));
    let weak = Rc::downgrade(desktop);
    list.connect_row_activated(glib::clone!(
        #[weak]
        pop,
        move |_, row| {
            let Some(desktop) = weak.upgrade() else {
                return;
            };
            let choice = desktop
                .palette
                .choices
                .borrow()
                .get(row.index() as usize)
                .cloned();
            if let Some(choice) = choice {
                pop.close();
                match choice {
                    Choice::Command(action) => desktop.command(action),
                    Choice::Destination(target) => desktop.select(target),
                }
            }
        }
    ));
    field.connect_activate(glib::clone!(
        #[weak]
        list,
        move |_| {
            if let Some(row) = list.selected_row().filter(|r| r.is_sensitive()) {
                row.emit_activate();
            }
        }
    ));
    let keys = gtk::EventControllerKey::new();
    keys.connect_key_pressed(glib::clone!(
        #[weak]
        list,
        #[weak]
        pop,
        #[upgrade_or]
        glib::Propagation::Proceed,
        move |_, key, _, _| {
            match key {
                gtk::gdk::Key::Escape => {
                    pop.close();
                }
                gtk::gdk::Key::Down | gtk::gdk::Key::Up => {
                    let delta = if key == gtk::gdk::Key::Down { 1 } else { -1 };
                    let index = list.selected_row().map_or(0, |r| r.index());
                    if let Some(row) = list.row_at_index(index + delta) {
                        list.select_row(Some(&row));
                    }
                }
                _ => return glib::Propagation::Proceed,
            }
            glib::Propagation::Stop
        }
    ));
    field.add_controller(keys);
    let weak = Rc::downgrade(desktop);
    pop.connect_closed(move |_| {
        if let Some(desktop) = weak.upgrade() {
            desktop.restore_focus();
        }
    });
    let action = gtk::gio::SimpleAction::new("palette", None);
    action.connect_activate(glib::clone!(
        #[weak]
        window,
        move |_, _| {
            field.set_text("");
            fill("");
            pop.present(Some(&window));
            field.grab_focus();
        }
    ));
    action
}

#[derive(Clone)]
enum Choice {
    Command(&'static str),
    Destination(Selection),
}
