use gtk::{Orientation, prelude::*};
use jam_core::ProgressStep;
use std::cell::RefCell;

pub struct Progress {
    pub view: gtk::Box,
    steps: RefCell<Vec<ProgressStep>>,
}
impl Progress {
    pub fn new() -> Self {
        Self {
            view: gtk::Box::new(Orientation::Horizontal, 0),
            steps: Default::default(),
        }
    }
    pub fn set(&self, steps: &[ProgressStep], desktop: std::rc::Weak<crate::window::Desktop>) {
        if self.steps.borrow().as_slice() == steps {
            return;
        }
        self.steps.replace(steps.to_vec());
        while let Some(child) = self.view.first_child() {
            self.view.remove(&child);
        }
        if steps.len() == 1 {
            self.view.append(&indicator(&steps[0]));
        } else if !steps.is_empty() {
            let percent = (steps.iter().map(|s| u32::from(s.percent)).sum::<u32>() as f64
                / steps.len() as f64)
                .round() as u32;
            let button = gtk::Button::new();
            let label = gtk::Label::builder()
                .label(format!("{percent}%"))
                .accessible_role(gtk::AccessibleRole::Presentation)
                .build();
            button.set_child(Some(&label));
            button.add_css_class("flat");
            button.set_focus_on_click(false);
            button.set_tooltip_text(Some("Task progress"));
            button.update_property(&[
                gtk::accessible::Property::Label("Task progress"),
                gtk::accessible::Property::Description(&format!(
                    "{percent} percent across {} steps",
                    steps.len()
                )),
            ]);
            let steps = steps.to_owned();
            button.connect_clicked(move |button| {
                let pop = gtk::Popover::new();
                let rows = gtk::Box::new(Orientation::Vertical, 8);
                rows.set_margin_top(6);
                rows.set_margin_bottom(6);
                for step in &steps {
                    rows.append(&indicator(step));
                }
                pop.set_child(Some(&rows));
                pop.set_parent(button);
                let desktop = desktop.clone();
                pop.connect_closed(move |p| {
                    p.unparent();
                    if let Some(d) = desktop.upgrade() {
                        d.restore_focus();
                    }
                });
                pop.popup();
            });
            self.view.append(&button);
        }
    }
}
fn indicator(step: &ProgressStep) -> gtk::ProgressBar {
    let label = format!("{}  {}%", step.label, step.percent);
    let bar = gtk::ProgressBar::builder()
        .fraction(f64::from(step.percent) / 100.)
        .show_text(true)
        .text(&label)
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .valign(gtk::Align::Center)
        .width_request(90)
        .build();
    let spoken = format!("{} percent", step.percent);
    bar.update_property(&[
        gtk::accessible::Property::Label(&step.label),
        gtk::accessible::Property::Description(&spoken),
        gtk::accessible::Property::ValueText(&spoken),
    ]);
    bar
}
