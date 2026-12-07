use gtk::{glib, prelude::*};

pub fn mount(row: &gtk::Box, child: &impl IsA<gtk::Widget>, animate: bool) -> gtk::Revealer {
    let slot = gtk::Revealer::builder()
        .transition_type(gtk::RevealerTransitionType::SlideRight)
        .transition_duration(if animate { 200 } else { 0 })
        .child(child)
        .build();
    row.append(&slot);
    if animate && row.is_mapped() && row.settings().is_gtk_enable_animations() {
        let widget = child.as_ref();
        crate::motion::animate(
            widget,
            120,
            glib::clone!(
                #[weak]
                widget,
                #[weak]
                slot,
                move |p| {
                    if !slot.has_css_class("retiring") {
                        widget.set_opacity(p);
                    }
                }
            ),
        );
    }
    slot.set_reveal_child(true);
    slot
}

/// Fade while the slot still occupies its full width, then slide its neighbours into place.
pub fn retire(row: &gtk::Box, slot: gtk::Revealer) {
    if !row.is_mapped() || !row.settings().is_gtk_enable_animations() {
        row.remove(&slot);
        return;
    }
    slot.set_can_target(false);
    slot.set_can_focus(false);
    slot.add_css_class("retiring");
    slot.update_state(&[gtk::accessible::State::Hidden(true)]);
    slot.set_transition_duration(200);
    let Some(child) = slot.child() else {
        row.remove(&slot);
        return;
    };
    slot.connect_child_revealed_notify(glib::clone!(
        #[weak]
        row,
        move |slot| {
            if !slot.reveals_child() && !slot.is_child_revealed() && slot.parent().is_some() {
                row.remove(slot);
            }
        }
    ));
    let opacity = child.opacity();
    crate::motion::interpolate(
        &slot,
        120,
        glib::clone!(
            #[weak]
            slot,
            move |p| {
                child.set_opacity(opacity * (1. - p * p * (3. - 2. * p)));
                if p >= 1. {
                    slot.set_reveal_child(false);
                    if !slot.is_child_revealed()
                        && let Some(parent) = slot.parent().and_downcast::<gtk::Box>()
                    {
                        parent.remove(&slot);
                    }
                }
            }
        ),
    );
}
