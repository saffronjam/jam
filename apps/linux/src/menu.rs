use adw::prelude::*;
use gtk::{gdk, gio, glib};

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
    let group = gio::SimpleActionGroup::new();
    let model = gio::Menu::new();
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
        mapped.connect_activate(move |_, _| {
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
            section.append_submenu(Some("Tint"), &tint.model);
        }
        model.append_section(None, &section);
    }
    let menu = gtk::PopoverMenu::from_model_full(&model, gtk::PopoverMenuFlags::NESTED);
    if let Some(tint) = tint {
        menu.insert_action_group("tint", Some(&tint.group));
    }
    menu.insert_action_group("context", Some(&group));
    menu.set_has_arrow(false);
    // The chosen action can destroy the row or tab that opened this menu.
    let Some(overlay) = parent
        .root()
        .and_downcast::<adw::ApplicationWindow>()
        .and_then(|window| window.content())
        .and_downcast::<gtk::Overlay>()
    else {
        return;
    };
    let Some(point) =
        parent.compute_point(&overlay, &gtk::graphene::Point::new(x as f32, y as f32))
    else {
        return;
    };
    overlay.add_overlay(&menu);
    menu.set_pointing_to(Some(&gdk::Rectangle::new(
        point.x().round() as i32,
        point.y().round() as i32,
        1,
        1,
    )));
    menu.connect_closed(glib::clone!(
        #[weak]
        overlay,
        move |menu| {
            // GTK closes the popover before it dispatches the chosen action.
            let menu = menu.clone();
            let overlay = overlay.clone();
            glib::idle_add_local_once(move || overlay.remove_overlay(&menu));
        }
    ));
    menu.popup();
    configure_menu_items(menu.upcast_ref());
}
