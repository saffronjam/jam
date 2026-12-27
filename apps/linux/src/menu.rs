use adw::prelude::*;
use gtk::{gdk, gio, glib};
use std::{cell::Cell, rc::Rc, time::Duration};

// Only map the menu after the secondary button has been released. Otherwise
// the release can land on an item when GTK flips the menu near a window edge.
pub fn on_context(widget: &impl IsA<gtk::Widget>, open: impl Fn(&gtk::Widget, f64, f64) + 'static) {
    let click = gtk::GestureClick::new();
    click.set_button(3);
    click.set_propagation_phase(gtk::PropagationPhase::Capture);
    click.connect_pressed(|gesture, _, x, y| {
        if gesture
            .widget()
            .and_then(|parent| parent.pick(x, y, gtk::PickFlags::DEFAULT))
            .as_ref()
            .and_then(crate::rename::editor_at)
            .is_some()
        {
            gesture.set_state(gtk::EventSequenceState::Denied);
        } else {
            gesture.set_state(gtk::EventSequenceState::Claimed);
        }
    });
    let open = Rc::new(open);
    click.connect_released(move |gesture, _, x, y| {
        if let Some(parent) = gesture.widget() {
            let open = open.clone();
            glib::idle_add_local_once(move || {
                if parent.is_mapped() {
                    open(&parent, x, y);
                }
            });
        }
    });
    widget.add_controller(click);
}

pub fn option_button(name: &str) -> gtk::Button {
    let label = gtk::Label::builder()
        .label(name)
        .xalign(0.)
        .hexpand(true)
        .build();
    let button = gtk::Button::builder()
        .child(&label)
        .css_classes(["flat", "jam-menu-option"])
        .accessible_role(gtk::AccessibleRole::MenuItem)
        .build();
    button.update_property(&[gtk::accessible::Property::Label(name)]);
    button
}

fn configure_submenu_hover(
    menu: &gtk::PopoverMenu,
    opener: &gtk::Widget,
    keyboard: &Rc<Cell<bool>>,
) {
    // GTK's motion controller opens the first submenu as soon as the pointer
    // enters its row. Replace just that controller on submenu openers.
    if let Some(native_hover) = opener
        .observe_controllers()
        .snapshot()
        .into_iter()
        .find_map(|controller| controller.downcast::<gtk::EventControllerMotion>().ok())
    {
        opener.remove_controller(&native_hover);
    }
    let item_hover = gtk::EventControllerMotion::new();
    let pending = Rc::new(Cell::new(None::<glib::SourceId>));
    item_hover.connect_contains_pointer_notify(glib::clone!(
        #[weak]
        opener,
        #[weak]
        menu,
        #[strong]
        keyboard,
        move |hover| {
            if let Some(timer) = pending.take() {
                timer.remove();
            }
            if hover.contains_pointer() && !menu.is_mapped() {
                opener.grab_focus();
                let timer = glib::timeout_add_local_once(
                    Duration::from_millis(200),
                    glib::clone!(
                        #[strong]
                        pending,
                        #[strong]
                        keyboard,
                        move || {
                            pending.take();
                            if opener.is_mapped() && !menu.is_mapped() && !keyboard.get() {
                                opener.activate();
                            }
                        }
                    ),
                );
                pending.set(Some(timer));
            }
        }
    ));
    let menu_hover = gtk::EventControllerMotion::new();
    for hover in [&item_hover, &menu_hover] {
        hover.connect_leave(glib::clone!(
            #[weak]
            item_hover,
            #[weak]
            menu_hover,
            #[weak]
            menu,
            #[strong]
            keyboard,
            move |_| {
                let keyboard = keyboard.clone();
                // Crossing between the opener and the submenu can briefly leave
                // both surfaces. Check their hover state once the crossing settles.
                glib::timeout_add_local_once(Duration::from_millis(100), move || {
                    if menu.is_mapped()
                        && !keyboard.get()
                        && !item_hover.contains_pointer()
                        && !menu_hover.contains_pointer()
                    {
                        let root = menu.root();
                        let had_focus = root.as_ref().and_then(|r| r.focus()).is_some_and(|w| {
                            w == *menu.upcast_ref::<gtk::Widget>() || w.is_ancestor(&menu)
                        });
                        menu.set_visible(false);
                        if had_focus
                            && let Some(root) = root
                            && let Some(parent) = menu.ancestor(gtk::PopoverMenu::static_type())
                        {
                            root.set_focus(Some(&parent));
                        }
                    }
                });
            }
        ));
    }
    opener.add_controller(item_hover);
    menu.add_controller(menu_hover);
}

fn configure_input(widget: &gtk::Widget, keyboard: &Rc<Cell<bool>>) {
    if let Some(menu) = widget.downcast_ref::<gtk::PopoverMenu>() {
        // A non-grabbing X11 popup can send the first click through to the
        // underlying row. Only the root needs the grab. On Wayland retain the
        // opener's hover state until the pointer actually enters the menu.
        let grab = menu.display().type_().name() == "GdkX11Display"
            && menu.parent().is_some_and(|p| p.is::<gtk::Overlay>());
        menu.set_autohide(grab);
        if let Some(opener) = menu.parent()
            && opener.accessible_role() == gtk::AccessibleRole::MenuItem
        {
            configure_submenu_hover(menu, &opener, keyboard);
        }
        menu.set_focusable(true);
        menu.connect_map(glib::clone!(
            #[strong]
            keyboard,
            move |menu| {
                if let Some(contents) = menu.first_child() {
                    // GtkPopover walks its children for initial focus immediately
                    // after mapping. A pointer-opened menu has no initial item.
                    contents.set_can_focus(keyboard.get());
                }
            }
        ));
        menu.connect_show(glib::clone!(
            #[strong]
            keyboard,
            move |menu| {
                if let Some(contents) = menu.first_child() {
                    if keyboard.get() {
                        contents.child_focus(gtk::DirectionType::TabForward);
                    } else {
                        menu.grab_focus();
                    }
                    contents.set_can_focus(true);
                }
            }
        ));
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        keys.connect_key_pressed(glib::clone!(
            #[weak]
            menu,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_, key, _, _| {
                // Back from a nested choice returns to the item that opened
                // it. GTK's cascading popdown would also dismiss the root.
                let back = if menu.direction() == gtk::TextDirection::Rtl {
                    gdk::Key::Right
                } else {
                    gdk::Key::Left
                };
                if (key == back || key == gdk::Key::Escape)
                    && let Some(parent) = menu.parent()
                    && parent.accessible_role() == gtk::AccessibleRole::MenuItem
                {
                    menu.set_visible(false);
                    parent.grab_focus();
                    return glib::Propagation::Stop;
                }
                if key == gdk::Key::Escape {
                    menu.popdown();
                    return glib::Propagation::Stop;
                }
                let direction = match key {
                    gdk::Key::Down => gtk::DirectionType::TabForward,
                    gdk::Key::Up => gtk::DirectionType::TabBackward,
                    _ => return glib::Propagation::Proceed,
                };
                if menu.has_focus() && menu.child().is_some_and(|c| c.child_focus(direction)) {
                    return glib::Propagation::Stop;
                }
                glib::Propagation::Proceed
            }
        ));
        menu.add_controller(keys);
    }
    for child in std::iter::successors(widget.first_child(), |child| child.next_sibling()) {
        configure_input(&child, keyboard);
    }
}

pub(super) fn configure_menu_items(widget: &gtk::Widget) {
    let is_item = matches!(
        widget.accessible_role(),
        gtk::AccessibleRole::MenuItem
            | gtk::AccessibleRole::MenuItemRadio
            | gtk::AccessibleRole::MenuItemCheckbox
    );
    for child in std::iter::successors(widget.first_child(), |child| child.next_sibling()) {
        // GTK can mark the model button's label as presentation-only. Expose
        // the visible text on the item itself for AT-SPI clients.
        if is_item && let Some(label) = child.downcast_ref::<gtk::Label>() {
            widget.reset_relation(gtk::AccessibleRelation::LabelledBy);
            widget.update_property(&[gtk::accessible::Property::Label(&label.text())]);
        }
        // GTK normally hides the model icon when an item also has a label.
        if is_item
            && let Some(image) = child.downcast_ref::<gtk::Image>()
            && image.gicon().is_some()
        {
            image.set_pixel_size(14);
            image.set_margin_end(6);
            image.set_visible(true);
        }
        configure_menu_items(&child);
    }
}

pub fn popup(
    parent: &impl IsA<gtk::Widget>,
    x: f64,
    y: f64,
    sections: &[&[(&str, gio::SimpleAction)]],
) {
    popup_with_providers(parent, x, y, sections, &[], None);
}

pub fn popup_with_providers(
    parent: &impl IsA<gtk::Widget>,
    x: f64,
    y: f64,
    sections: &[&[(&str, gio::SimpleAction)]],
    providers: &[(&str, gio::SimpleAction)],
    tint: Option<crate::tint::Menu>,
) {
    let model = gio::Menu::new();
    let group = gio::SimpleActionGroup::new();
    let menu = gtk::PopoverMenu::from_model_full(&model, gtk::PopoverMenuFlags::NESTED);
    let menu_weak = menu.downgrade();
    let add = |menu: &gio::Menu,
               name: &str,
               action: &gio::SimpleAction,
               id: String,
               icon: Option<gio::BytesIcon>| {
        let item = gio::MenuItem::new(Some(name), Some(&format!("context.{id}")));
        if let Some(icon) = icon {
            item.set_icon(&icon);
        }
        let mapped = gio::SimpleAction::new(&id, None);
        action
            .bind_property("enabled", &mapped, "enabled")
            .sync_create()
            .build();
        let action = action.clone();
        let root = menu_weak.clone();
        mapped.connect_activate(move |_, _| {
            if let Some(root) = root.upgrade() {
                root.popdown();
            }
            // Let the popover return keyboard focus before opening an inline editor or dialog.
            let action = action.clone();
            glib::idle_add_local_once(move || action.activate(None));
        });
        group.add_action(&mapped);
        menu.append_item(&item);
    };
    for (section_index, actions) in sections.iter().enumerate() {
        if actions.is_empty() && !(section_index == 0 && tint.is_some()) {
            continue;
        }
        let section = gio::Menu::new();
        for (i, (name, action)) in actions.iter().enumerate() {
            if *name == "Add Coordinator" && !providers.is_empty() {
                let choices = gio::Menu::new();
                for (label, action) in providers {
                    let provider = label.to_ascii_lowercase();
                    add(
                        &choices,
                        label,
                        action,
                        provider.clone(),
                        crate::activity::brand(&provider),
                    );
                }
                section.append_submenu(Some(name), &choices);
            } else {
                add(
                    &section,
                    name,
                    action,
                    format!("item-{section_index}-{i}"),
                    None,
                );
            }
        }
        if section_index == 0
            && let Some(tint) = &tint
        {
            let item = gio::MenuItem::new_submenu(Some("Tint"), &tint.model);
            if let Some(icon) = &tint.swatch {
                item.set_icon(icon);
            }
            section.insert_item(section.n_items().min(2), &item);
        }
        model.append_section(None, &section);
    }
    if let Some(tint) = tint {
        for name in tint.group.list_actions() {
            if let Some(action) = tint
                .group
                .lookup_action(&name)
                .and_downcast::<gio::SimpleAction>()
            {
                action.connect_activate(glib::clone!(
                    #[weak]
                    menu,
                    move |_, _| menu.popdown()
                ));
            }
        }
        menu.insert_action_group("tint", Some(&tint.group));
    }
    menu.insert_action_group("context", Some(&group));
    menu.set_has_arrow(false);
    // The chosen action can destroy the row or tab that opened this menu.
    let Some(window) = parent.root().and_downcast::<adw::ApplicationWindow>() else {
        return;
    };
    let Some(overlay) = window.content().and_downcast::<gtk::Overlay>() else {
        return;
    };
    let Some(point) =
        parent.compute_point(&overlay, &gtk::graphene::Point::new(x as f32, y as f32))
    else {
        return;
    };
    // The overlay is already allocated when the first menu frame is painted.
    menu.set_parent(&overlay);
    configure_menu_items(menu.upcast_ref());
    // The popover itself measures zero until shown. Its contents already
    // have a natural size, so choose the corner before the first frame.
    let contents = menu.first_child().expect("popover contents");
    let (_, width, _, _) = contents.measure(gtk::Orientation::Horizontal, -1);
    let (_, height, _, _) = contents.measure(gtk::Orientation::Vertical, width);
    let room_right = overlay.width() - point.x().round() as i32;
    let leftward = width > room_right && point.x() as i32 > room_right;
    let rtl = menu.direction() == gtk::TextDirection::Rtl;
    menu.set_halign(if leftward != rtl {
        gtk::Align::End
    } else {
        gtk::Align::Start
    });
    let room_below = overlay.height() - point.y().round() as i32;
    menu.set_position(if height > room_below && point.y() as i32 > room_below {
        gtk::PositionType::Top
    } else {
        gtk::PositionType::Bottom
    });
    menu.set_pointing_to(Some(&gdk::Rectangle::new(
        point.x().round() as i32,
        point.y().round() as i32,
        1,
        1,
    )));
    // Keep pointer motion on the actual widget beneath it, and consume the
    // press that dismisses the menu before a control behind it can act.
    let outside = gtk::EventControllerLegacy::new();
    outside.set_propagation_phase(gtk::PropagationPhase::Capture);
    outside.set_propagation_limit(gtk::PropagationLimit::None);
    outside.connect_event(glib::clone!(
        #[weak]
        menu,
        #[weak]
        window,
        #[upgrade_or]
        glib::Propagation::Proceed,
        move |_, event| {
            if matches!(
                event.event_type(),
                gdk::EventType::ButtonPress | gdk::EventType::TouchBegin
            ) && event.surface() == window.surface()
                && !menu.is_autohide()
            {
                menu.popdown();
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        }
    ));
    window.add_controller(outside.clone());
    let active = Cell::new(Some(window.connect_is_active_notify(glib::clone!(
        #[weak]
        menu,
        move |window| if !window.is_active() && !menu.is_autohide() {
            menu.popdown();
        }
    ))));
    let previous_focus = gtk::prelude::RootExt::focus(&window).map(|w| w.downgrade());
    menu.connect_closed(move |menu| {
        if let Some(window) = outside.widget().and_downcast::<adw::ApplicationWindow>() {
            if let Some(signal) = active.take() {
                window.disconnect(signal);
            }
            window.remove_controller(&outside);
            // The non-autohide popover owns keyboard focus, including when a
            // menu item is about to open a dialog. Give it back to its opener.
            if window.is_active()
                && gtk::prelude::RootExt::focus(&window)
                    .is_none_or(|w| w == *menu.upcast_ref::<gtk::Widget>() || w.is_ancestor(menu))
                && let Some(previous) = previous_focus.as_ref().and_then(glib::WeakRef::upgrade)
                && previous.is_mapped()
            {
                previous.grab_focus();
            }
        }
        let menu = menu.clone();
        glib::idle_add_local_once(move || menu.unparent());
    });
    let keyboard = Rc::new(Cell::new(false));
    configure_input(menu.upcast_ref(), &keyboard);
    let input = gtk::EventControllerLegacy::new();
    input.set_propagation_phase(gtk::PropagationPhase::Capture);
    input.set_propagation_limit(gtk::PropagationLimit::None);
    input.connect_event(move |_, event| {
        match event.event_type() {
            gdk::EventType::KeyPress => keyboard.set(true),
            gdk::EventType::MotionNotify
            | gdk::EventType::ButtonPress
            | gdk::EventType::TouchBegin => keyboard.set(false),
            _ => {}
        }
        glib::Propagation::Proceed
    });
    menu.add_controller(input);
    menu.popup();
}
