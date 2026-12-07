use adw::prelude::*;
use gtk::{gio, glib};
use jam_client::endpoint;
use jam_core::{Message, Request};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

pub fn install(group: &adw::PreferencesGroup) {
    let machines = jam_core::remote::list().unwrap_or_default();
    let mut targets = vec![("Local".to_owned(), String::new())];
    targets.extend(machines.into_iter().map(|r| (r.name, r.id)));
    let pick = gtk::MenuButton::builder()
        .label("Local")
        .accessible_role(gtk::AccessibleRole::ComboBox)
        .build();
    pick.update_property(&[gtk::accessible::Property::Label("Local")]);
    let header = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    header.set_margin_top(10);
    header.append(&pick);
    let again = gtk::Button::with_label("Check again");
    header.append(&again);
    group.add(&header);
    let mut labels = Vec::new();
    for name in [
        "Text",
        "Images",
        "Formatted Markdown",
        "Mermaid diagrams",
        "MP4 playback",
        "MOV playback",
    ] {
        let row = adw::ActionRow::builder().title(name).build();
        let state = gtk::Label::new(None);
        state.add_css_class("caption");
        row.add_suffix(&state);
        group.add(&row);
        labels.push(state);
    }
    let selected = Rc::new(RefCell::new(String::new()));
    let generation = Rc::new(Cell::new(0u64));
    let refresh = Rc::new(glib::clone!(
        #[strong]
        selected,
        move || {
            let id = selected.borrow().clone();
            let current = generation.get().wrapping_add(1);
            generation.set(current);
            let generation = generation.clone();
            let labels = labels.clone();
            glib::spawn_future_local(async move {
                let result =
                    gio::spawn_blocking(move || endpoint::call(&id, Request::Capabilities)).await;
                if generation.get() != current {
                    return;
                }
                let capabilities = match result {
                    Ok(Ok(Message::Capabilities(v))) => v,
                    _ => Vec::new(),
                };
                let supported = capabilities.iter().any(|s| s == "file_preview");
                let (md, mermaid) = crate::markdown::availability();
                let image = gtk::gdk_pixbuf::Pixbuf::formats()
                    .iter()
                    .any(|f| f.name().as_deref() == Some("png"));
                let media = gtk::MediaFile::new()
                    .type_()
                    .name()
                    .contains("GstMediaFile");
                for (label, available) in
                    labels.iter().zip([true, image, md, mermaid, media, media])
                {
                    label.set_label(if !supported {
                        "Update the Jam server"
                    } else if available {
                        "Available"
                    } else {
                        "Unavailable"
                    });
                }
            });
        }
    ));
    let pop = gtk::Popover::builder()
        .accessible_role(gtk::AccessibleRole::Menu)
        .build();
    let items = gtk::Box::new(gtk::Orientation::Vertical, 0);
    for (name, id) in targets {
        let b = gtk::Button::builder()
            .child(
                &gtk::Label::builder()
                    .label(&name)
                    .xalign(0.)
                    .hexpand(true)
                    .build(),
            )
            .accessible_role(gtk::AccessibleRole::MenuItem)
            .build();
        b.add_css_class("flat");
        b.update_property(&[gtk::accessible::Property::Label(&name)]);
        b.connect_clicked(glib::clone!(
            #[weak]
            pop,
            #[weak]
            pick,
            #[strong]
            selected,
            #[strong]
            refresh,
            move |_| {
                pop.popdown();
                pick.set_label(&name);
                pick.update_property(&[gtk::accessible::Property::Label(&name)]);
                selected.replace(id.clone());
                refresh();
            }
        ));
        items.append(&b);
    }
    pop.set_child(Some(&items));
    pick.set_popover(Some(&pop));
    again.connect_clicked(glib::clone!(
        #[strong]
        refresh,
        move |_| refresh()
    ));
    group.connect_map(move |_| refresh());
}
