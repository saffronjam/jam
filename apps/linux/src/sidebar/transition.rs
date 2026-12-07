//! Keep departing rows in the layout until their neighbours have closed the gap.
use gtk::{glib, prelude::*};

pub(crate) fn new(edge: gtk::RevealerTransitionType, millis: u32) -> gtk::Revealer {
    let slide = gtk::Revealer::builder()
        .transition_type(edge)
        .transition_duration(millis)
        .build();
    slide.add_css_class("jam-sidebar-transition");
    slide
}

pub(crate) fn show(slide: &gtk::Revealer, visible: bool) {
    if visible {
        slide.add_css_class("open");
    } else {
        slide.remove_css_class("open");
    }
    slide.set_reveal_child(visible);
}

/// The owner can reverse the transition before this callback runs.
pub(super) fn when_hidden(slide: &gtk::Revealer, remove: fn(&gtk::Revealer)) {
    slide.connect_child_revealed_notify(move |slide| {
        if !slide.reveals_child() && !slide.is_child_revealed() {
            let slide = slide.clone();
            glib::idle_add_local_once(move || {
                if !slide.reveals_child() && !slide.is_child_revealed() && slide.parent().is_some()
                {
                    remove(&slide);
                }
            });
        }
    });
}
