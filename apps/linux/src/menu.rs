use gtk::{gdk, gio, glib, prelude::*};

pub fn popup(
    parent: &impl IsA<gtk::Widget>,
    x: f64,
    y: f64,
    actions: &[(&str, gio::SimpleAction)],
) {
    let menu = gtk::Popover::builder()
        .accessible_role(gtk::AccessibleRole::Menu)
        .build();
    let items = gtk::Box::new(gtk::Orientation::Vertical, 0);
    for (name, action) in actions {
        let item = gtk::Button::builder()
            .label(*name)
            .accessible_role(gtk::AccessibleRole::MenuItem)
            .build();
        item.update_property(&[gtk::accessible::Property::Label(name)]);
        item.add_css_class("flat");
        item.set_sensitive(action.is_enabled());
        let action = action.clone();
        item.connect_clicked(glib::clone!(
            #[weak]
            menu,
            move |_| {
                menu.popdown();
                action.activate(None);
            }
        ));
        items.append(&item);
    }
    menu.set_child(Some(&items));
    menu.set_parent(parent);
    menu.set_pointing_to(Some(&gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
    menu.connect_closed(|menu| menu.unparent());
    menu.popup();
}
