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
    let header = adw::ActionRow::builder().title("Machine").build();
    pick.set_valign(gtk::Align::Center);
    header.add_suffix(&pick);
    let again = gtk::Button::with_label("Check again");
    again.set_valign(gtk::Align::Center);
    header.add_suffix(&again);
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
        move |recheck: bool| {
            let id = selected.borrow().clone();
            let current = generation.get().wrapping_add(1);
            generation.set(current);
            let generation = generation.clone();
            let labels = labels.clone();
            glib::spawn_future_local(async move {
                let Ok((result, (md, mermaid))) = gio::spawn_blocking(move || {
                    (
                        endpoint::call(&id, Request::Capabilities),
                        crate::markdown::availability(crate::preview_renderer::check(recheck)),
                    )
                })
                .await
                else {
                    return;
                };
                if generation.get() != current {
                    return;
                }
                let machine_error = match result {
                    Ok(Message::Capabilities(caps)) if caps.iter().any(|s| s == "file_preview") => {
                        None
                    }
                    Ok(Message::Capabilities(_)) => Some("Update the Jam server"),
                    _ => Some("Machine unavailable"),
                };
                let image = gtk::gdk_pixbuf::Pixbuf::formats()
                    .iter()
                    .any(|f| f.name().as_deref() == Some("png"));
                let media = crate::movie_stream::available();
                let image = image.then_some(()).ok_or("Unavailable");
                let media = media.then_some(()).ok_or("Unavailable");
                for (label, status) in labels
                    .iter()
                    .zip([Ok(()), image, md, mermaid, media, media])
                {
                    label.set_label(machine_error.or(status.err()).unwrap_or("Available"));
                }
            });
        }
    ));
    let pop = gtk::Popover::builder()
        .accessible_role(gtk::AccessibleRole::Menu)
        .build();
    let items = gtk::Box::new(gtk::Orientation::Vertical, 0);
    for (name, id) in targets {
        let b = crate::menu::option_button(&name);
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
                refresh(false);
            }
        ));
        items.append(&b);
    }
    pop.set_child(Some(&items));
    pick.set_popover(Some(&pop));
    again.connect_clicked(glib::clone!(
        #[strong]
        refresh,
        move |_| refresh(true)
    ));
    group.connect_map(move |_| refresh(false));
}
