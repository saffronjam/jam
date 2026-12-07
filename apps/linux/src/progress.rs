use gtk::{Orientation, glib, prelude::*};
use jam_core::ProgressStep;
use std::{
    cell::{Cell, RefCell},
    rc::{Rc, Weak},
};

struct Track {
    bar: gtk::ProgressBar,
    generation: Rc<Cell<u64>>,
}
impl Track {
    fn new(width: i32) -> Self {
        let bar = gtk::ProgressBar::builder()
            .width_request(width)
            .valign(gtk::Align::Center)
            .build();
        bar.add_css_class("jam-progress-track");
        Self {
            bar,
            generation: Default::default(),
        }
    }
    fn set(&self, name: &str, percent: u8) {
        let start = self.bar.fraction();
        let target = f64::from(percent) / 100.;
        let spoken = format!("{percent} percent");
        self.bar.update_property(&[
            gtk::accessible::Property::Label(name),
            gtk::accessible::Property::Description(&spoken),
            gtk::accessible::Property::ValueText(&spoken),
        ]);
        let id = self.generation.get().wrapping_add(1);
        self.generation.set(id);
        if start == target || !self.bar.is_mapped() {
            self.bar.set_fraction(target);
            return;
        }
        let generation = self.generation.clone();
        let bar = self.bar.downgrade();
        crate::motion::animate(&self.bar, 180, move |p| {
            if generation.get() == id
                && let Some(bar) = bar.upgrade()
            {
                bar.set_fraction(start + (target - start) * p);
            }
        });
    }
}
pub struct Progress {
    pub view: gtk::Box,
    label: gtk::Label,
    single: Track,
    summary: Track,
    button: gtk::Button,
    popover: Rc<glib::WeakRef<gtk::Popover>>,
    rows: gtk::Box,
    steps: RefCell<Vec<ProgressStep>>,
    tracks: RefCell<Vec<(String, Track)>>,
    desktop: Rc<RefCell<Weak<crate::window::Desktop>>>,
}
impl Progress {
    pub fn new() -> Self {
        let view = gtk::Box::new(Orientation::Horizontal, 6);
        let label = gtk::Label::builder()
            .css_classes(["caption", "dim-label"])
            .max_width_chars(13)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .build();
        let single = Track::new(64);
        let summary = Track::new(64);
        let button = gtk::Button::builder()
            .css_classes(["flat", "jam-progress-summary"])
            .has_frame(false)
            .focus_on_click(false)
            .child(&summary.bar)
            .build();
        button.update_property(&[gtk::accessible::Property::Label("Task progress")]);
        let rows = gtk::Box::new(Orientation::Vertical, 8);
        rows.set_margin_top(12);
        rows.set_margin_bottom(12);
        rows.set_margin_start(12);
        rows.set_margin_end(12);
        let desktop = Rc::new(RefCell::new(Weak::<crate::window::Desktop>::new()));
        let popover = Rc::new(glib::WeakRef::<gtk::Popover>::new());
        button.connect_clicked(glib::clone!(
            #[strong]
            rows,
            #[strong]
            desktop,
            #[strong]
            popover,
            move |button| {
                if let Some(pop) = popover.upgrade() {
                    pop.popdown();
                    return;
                }
                let pop = gtk::Popover::builder().child(&rows).build();
                pop.set_parent(button);
                popover.set(Some(&pop));
                pop.connect_map(|pop| {
                    crate::motion::animate(
                        pop,
                        180,
                        glib::clone!(
                            #[weak]
                            pop,
                            move |p| pop.set_opacity(p)
                        ),
                    );
                });
                pop.connect_closed(glib::clone!(
                    #[strong]
                    desktop,
                    #[strong]
                    popover,
                    move |pop| {
                        popover.set(None);
                        pop.set_child(None::<&gtk::Widget>);
                        pop.unparent();
                        if let Some(d) = desktop.borrow().upgrade() {
                            d.restore_focus();
                        }
                    }
                ));
                pop.popup();
            }
        ));
        view.append(&label);
        view.append(&single.bar);
        view.append(&button);
        view.set_visible(false);
        Self {
            view,
            label,
            single,
            summary,
            button,
            rows,
            popover,
            steps: Default::default(),
            tracks: Default::default(),
            desktop,
        }
    }
    pub fn set(&self, steps: &[ProgressStep], desktop: Weak<crate::window::Desktop>) {
        if self.steps.borrow().as_slice() == steps {
            return;
        }
        self.steps.replace(steps.to_vec());
        self.desktop.replace(desktop);
        self.view.set_visible(!steps.is_empty());
        self.label.set_visible(steps.len() == 1);
        self.single.bar.set_visible(steps.len() == 1);
        self.button.set_visible(steps.len() > 1);
        if steps.len() < 2
            && let Some(popover) = self.popover.upgrade()
        {
            popover.popdown();
        }
        if let [step] = steps {
            self.label.set_label(&step.label);
            self.single.set(&step.label, step.percent);
        }
        if steps.len() < 2 {
            return;
        }
        let average = (steps.iter().map(|s| f64::from(s.percent)).sum::<f64>() / steps.len() as f64)
            .round() as u8;
        self.summary.set("Task progress", average);
        self.button
            .update_property(&[gtk::accessible::Property::Description(&format!(
                "{average} percent across {} steps",
                steps.len()
            ))]);
        let mut tracks = self.tracks.borrow_mut();
        if !tracks
            .iter()
            .map(|(name, _)| name)
            .eq(steps.iter().map(|s| &s.label))
        {
            while let Some(row) = self.rows.first_child() {
                self.rows.remove(&row);
            }
            tracks.clear();
            for step in steps {
                let row = gtk::Box::new(Orientation::Horizontal, 8);
                let label = gtk::Label::builder()
                    .label(&step.label)
                    .xalign(0.)
                    .hexpand(true)
                    .build();
                let track = Track::new(82);
                row.append(&label);
                row.append(&track.bar);
                self.rows.append(&row);
                tracks.push((step.label.clone(), track));
            }
        }
        for ((_, track), step) in tracks.iter().zip(steps) {
            track.set(&step.label, step.percent);
        }
    }
}
