use super::{text, timestamp};
use gtk::{Orientation, glib, prelude::*};
use jam_core::usage::Report;
use std::{cell::RefCell, collections::BTreeMap};

/// Keep each window's meter mounted as readings arrive, including during redemption.
pub(super) struct Meters {
    pub view: gtk::Box,
    detailed: bool,
    labels: gtk::SizeGroup,
    rows: RefCell<BTreeMap<String, Row>>,
}

struct Row {
    view: gtk::Box,
    title: gtk::Label,
    meter: gtk::ProgressBar,
    detail: gtk::Label,
    pct: gtk::Label,
    percent: Option<f64>,
    tick: Option<gtk::TickCallbackId>,
}

impl Meters {
    pub fn new(detailed: bool) -> Self {
        Self {
            view: gtk::Box::new(Orientation::Vertical, if detailed { 14 } else { 3 }),
            labels: gtk::SizeGroup::new(gtk::SizeGroupMode::Horizontal),
            detailed,
            rows: Default::default(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.rows.borrow().is_empty()
    }

    pub fn update(&self, report: &Report) {
        let mut rows = self.rows.borrow_mut();
        let mut keys = Vec::new();
        let mut previous = None;
        let mut add = |key: &str, title: &str, percent: Option<f64>, detail: Option<String>| {
            let row = rows.entry(key.to_owned()).or_insert_with(|| {
                let row = Row::new(self.detailed, &self.labels);
                self.view.append(&row.view);
                row
            });
            self.view.reorder_child_after(&row.view, previous.as_ref());
            previous = Some(row.view.clone());
            keys.push(key.to_owned());
            row.update(title, percent, detail.as_deref());
        };
        let has_primary = report
            .windows
            .iter()
            .any(|w| matches!(w.key.as_str(), "five_hour" | "weekly"));
        for window in report
            .windows
            .iter()
            .filter(|w| {
                self.detailed || !has_primary || matches!(w.key.as_str(), "five_hour" | "weekly")
            })
            .take(if self.detailed { usize::MAX } else { 2 })
        {
            let detail = self.detailed.then(|| {
                window
                    .resets_at
                    .and_then(|t| {
                        let when = timestamp(t)?;
                        Some(if t > glib::real_time() / 1_000_000 {
                            format!("Resets {when}")
                        } else {
                            format!("Last reported reset · {when}")
                        })
                    })
                    .unwrap_or_else(|| "Reset time unavailable".into())
            });
            add(&window.key, &window.label, window.percent, detail);
        }
        if self.detailed
            && let Some(extra) = &report.extra
            && let (Some(used), Some(limit)) = (
                extra.used.filter(|v| v.is_finite()),
                extra.limit.filter(|v| v.is_finite() && *v > 0.),
            )
        {
            add(
                "extra_usage",
                &extra.label,
                Some(used / limit * 100.),
                Some(format!("{used} / {limit} {}", extra.unit)),
            );
        }
        rows.retain(|key, row| {
            if keys.contains(key) {
                true
            } else {
                self.view.remove(&row.view);
                false
            }
        });
        self.view.set_visible(!rows.is_empty());
    }
}

impl Row {
    fn new(detailed: bool, labels: &gtk::SizeGroup) -> Self {
        let view = gtk::Box::new(Orientation::Horizontal, if detailed { 10 } else { 6 });
        view.add_css_class("jam-usage-meter");
        if detailed {
            view.add_css_class("detailed");
        }
        let title = gtk::Label::builder()
            .xalign(0.)
            .valign(gtk::Align::Start)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .max_width_chars(if detailed { 14 } else { 9 })
            .width_chars(3)
            .css_classes(["caption", "monospace", "dim-label"])
            .build();
        labels.add_widget(&title);
        let meter = gtk::ProgressBar::builder()
            .hexpand(true)
            .margin_top(if detailed { 4 } else { 5 })
            .build();
        let column = gtk::Box::new(Orientation::Vertical, 2);
        column.append(&meter);
        let detail = text("");
        detail.set_css_classes(&["caption", "dim-label"]);
        column.append(&detail);
        let pct = text("—");
        pct.add_css_class("caption");
        pct.add_css_class("jam-percentage");
        pct.set_valign(gtk::Align::Start);
        pct.set_xalign(1.);
        pct.set_width_chars(4);
        view.append(&title);
        view.append(&column);
        view.append(&pct);
        Self {
            view,
            title,
            meter,
            detail,
            pct,
            percent: None,
            tick: None,
        }
    }

    fn update(&mut self, title: &str, percent: Option<f64>, detail: Option<&str>) {
        self.title.set_label(title);
        self.meter
            .update_property(&[gtk::accessible::Property::Label(title)]);
        self.detail.set_label(detail.unwrap_or_default());
        self.detail.set_visible(detail.is_some());
        if self.percent == percent {
            return;
        }
        let animate = self.percent.is_some() && self.meter.is_mapped();
        self.percent = percent;
        self.pct
            .set_label(&percent.map_or_else(|| "—".into(), |p| format!("{p:.0}%")));
        self.meter.set_css_classes(match percent {
            Some(p) if p >= 100. => &["limit"],
            Some(p) if p > 90. => &["warning"],
            _ => &[],
        });
        if let Some(tick) = self.tick.take() {
            tick.remove();
        }
        let target = (percent.unwrap_or_default() / 100.).clamp(0., 1.);
        let from = self.meter.fraction();
        self.tick = crate::motion::animate_cancellable(
            &self.meter,
            if animate { 220 } else { 0 },
            glib::clone!(
                #[weak(rename_to=meter)]
                self.meter,
                move |p| meter.set_fraction(from + (target - from) * p)
            ),
        );
    }
}
