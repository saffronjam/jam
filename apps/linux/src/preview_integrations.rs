use adw::prelude::*;
use gtk::{gio, glib};
use jam_client::endpoint;
use jam_core::{Message, Request};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

#[derive(Clone)]
struct Status {
    view: gtk::Stack,
    reason: gtk::Label,
    check: gtk::Image,
}

impl Status {
    fn new() -> Self {
        let view = gtk::Stack::builder()
            .transition_type(gtk::StackTransitionType::Crossfade)
            .transition_duration(140)
            .halign(gtk::Align::End)
            .valign(gtk::Align::Center)
            .build();
        let reason = gtk::Label::builder()
            .css_classes(["dim-label"])
            .xalign(1.)
            .build();
        let check = gtk::Image::builder()
            .icon_name("object-select-symbolic")
            .css_classes(["success"])
            .halign(gtk::Align::End)
            .accessible_role(gtk::AccessibleRole::Img)
            .build();
        check.update_property(&[gtk::accessible::Property::Label("Available")]);
        view.add_child(&reason);
        view.add_child(&check);
        Self {
            view,
            reason,
            check,
        }
    }

    fn show(&self, error: Option<&str>) {
        if let Some(message) = error {
            self.reason.set_label(message);
            self.view.set_visible_child(&self.reason);
        } else {
            self.view.set_visible_child(&self.check);
        }
    }
}

fn rows(
    group: &adw::PreferencesGroup,
    pick: Option<&gtk::MenuButton>,
    again: &gtk::Button,
    javascript: &gtk::Switch,
) -> Vec<Status> {
    group.add_css_class("jam-integrations");
    let header = adw::ActionRow::new();
    if let Some(pick) = pick {
        header.add_prefix(pick);
        header.add_prefix(&gtk::Label::new(Some("Machine")));
    }
    header.add_suffix(again);
    group.add(&header);
    let mut statuses = Vec::new();
    for name in [
        "Text",
        "Images",
        "HTML",
        "Formatted Markdown",
        "Mermaid diagrams",
        "PDF documents",
        "MP4 playback",
        "MOV playback",
        "WebM playback",
    ] {
        let row = adw::ActionRow::builder().title(name).build();
        let status = Status::new();
        if name == "HTML" {
            // Reserve the checkmark slot during the probe and grow it for errors.
            status.view.set_width_request(16);
            status.view.set_hhomogeneous(false);
            status.view.set_interpolate_size(true);
            row.add_suffix(&gtk::Label::new(Some(JAVASCRIPT_LABEL)));
            row.add_suffix(javascript);
        }
        row.add_suffix(&status.view);
        group.add(&row);
        statuses.push(status);
    }
    statuses
}

fn refresh_button() -> gtk::Button {
    let again = gtk::Button::builder()
        .icon_name("view-refresh-symbolic")
        .tooltip_text("Check again")
        .valign(gtk::Align::Center)
        .build();
    again.update_property(&[gtk::accessible::Property::Label("Check again")]);
    again
}

const JAVASCRIPT_LABEL: &str = "Allow JavaScript";

fn javascript_switch() -> gtk::Switch {
    let switch = gtk::Switch::builder()
        .margin_end(6)
        .valign(gtk::Align::Center)
        .tooltip_text("Run inline scripts in a sandbox for all HTML previews, including remote files. Enable only for trusted files.")
        .build();
    switch.update_property(&[gtk::accessible::Property::Label(JAVASCRIPT_LABEL)]);
    switch
}

pub fn sample(group: &adw::PreferencesGroup) {
    let refresh = refresh_button();
    refresh.set_sensitive(false);
    for status in rows(group, None, &refresh, &javascript_switch()) {
        status.show(None);
    }
}

pub fn install(group: &adw::PreferencesGroup) -> gtk::Switch {
    let machines = jam_core::remote::list().unwrap_or_default();
    let mut targets = vec![("Local".to_owned(), String::new())];
    targets.extend(machines.into_iter().map(|r| (r.name, r.id)));
    let pick = gtk::MenuButton::builder()
        .label("Local")
        .valign(gtk::Align::Center)
        .width_request(102)
        .accessible_role(gtk::AccessibleRole::ComboBox)
        .build();
    pick.update_property(&[gtk::accessible::Property::Label("Local")]);
    let again = refresh_button();
    let javascript = javascript_switch();
    let statuses = rows(
        group,
        (targets.len() > 1).then_some(&pick),
        &again,
        &javascript,
    );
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
            let statuses = statuses.clone();
            glib::spawn_future_local(async move {
                let Ok((result, (md, mermaid, pdf, html))) = gio::spawn_blocking(move || {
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
                let (media, webm) = crate::movie_stream::playback_support();
                let webm = webm.then_some(()).ok_or("Unavailable");
                let image = image.then_some(()).ok_or("Unavailable");
                let media = media.then_some(()).ok_or("Unavailable");
                for (view, status) in
                    statuses
                        .iter()
                        .zip([Ok(()), image, html, md, mermaid, pdf, media, media, webm])
                {
                    view.show(machine_error.or(status.err()));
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
    javascript
}
