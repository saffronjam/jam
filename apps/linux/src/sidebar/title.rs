use gtk::{glib, prelude::*, subclass::prelude::*};
use jam_core::{reviews::Provider, worktree::GitSummary};

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct WorkspaceTitle {
        pub name: gtk::Label,
        pub review: gtk::Box,
        pub counts: gtk::Box,
    }
    #[glib::object_subclass]
    impl ObjectSubclass for WorkspaceTitle {
        const NAME: &'static str = "JamWorkspaceTitle";
        type Type = super::WorkspaceTitle;
        type ParentType = gtk::Widget;
    }
    impl ObjectImpl for WorkspaceTitle {
        fn constructed(&self) {
            self.parent_constructed();
            let row = self.obj();
            self.name.set_xalign(0.);
            self.name.set_ellipsize(gtk::pango::EllipsizeMode::End);
            self.counts.set_spacing(5);
            for w in [
                self.name.upcast_ref::<gtk::Widget>(),
                self.review.upcast_ref(),
                self.counts.upcast_ref(),
            ] {
                w.set_parent(&*row);
            }
        }
        fn dispose(&self) {
            while let Some(w) = self.obj().first_child() {
                w.unparent();
            }
        }
    }
    impl WidgetImpl for WorkspaceTitle {
        fn measure(&self, orientation: gtk::Orientation, _: i32) -> (i32, i32, i32, i32) {
            if orientation == gtk::Orientation::Horizontal {
                return (36, self.name.measure(orientation, -1).1.max(36), -1, -1);
            }
            let h = [
                self.name.upcast_ref::<gtk::Widget>(),
                self.review.upcast_ref(),
                self.counts.upcast_ref(),
            ]
            .iter()
            .map(|w| w.measure(orientation, -1).1)
            .max()
            .unwrap_or(16);
            (h, h, -1, -1)
        }
        fn size_allocate(&self, width: i32, height: i32, baseline: i32) {
            let mut right = width;
            for (group, space) in [(&self.counts, 5), (&self.review, 6)] {
                let w = group.measure(gtk::Orientation::Horizontal, -1).1;
                let fits = group.first_child().is_some() && right >= 36 + space + w;
                group.set_child_visible(fits);
                if fits {
                    right -= w;
                    let offset = gtk::gsk::Transform::new()
                        .translate(&gtk::graphene::Point::new(right as f32, 0.));
                    group.allocate(w, height, baseline, Some(offset));
                    right -= space;
                }
            }
            self.name.allocate(right.max(0), height, baseline, None);
        }
    }
}
glib::wrapper! {
    pub struct WorkspaceTitle(ObjectSubclass<imp::WorkspaceTitle>)
        @extends gtk::Widget, @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}
impl WorkspaceTitle {
    pub fn new(name: &str) -> Self {
        let row: Self = glib::Object::new();
        row.imp().name.set_label(name);
        row
    }
    pub fn set_summary(&self, summary: Option<&GitSummary>) {
        let imp = self.imp();
        for group in [&imp.counts, &imp.review] {
            while let Some(w) = group.first_child() {
                group.remove(&w);
            }
        }
        if let Some(s) = summary {
            if s.added > 0 || s.removed > 0 {
                for (value, sign, class) in [(s.added, "+", "success"), (s.removed, "−", "error")]
                {
                    let label = gtk::Label::new(Some(&format!("{sign}{}", compact(value))));
                    label.add_css_class("jam-git-count");
                    label.add_css_class(class);
                    imp.counts.append(&label);
                }
            }
            if let Some(r) = &s.review
                && r.number > 0
                && glib::Uri::parse(&r.url, glib::UriFlags::NONE).is_ok_and(|u| {
                    matches!(u.scheme().as_str(), "https" | "http") && u.host().is_some()
                })
            {
                let (kind, sigil) = if r.provider == Provider::Github {
                    ("Pull request", "#")
                } else {
                    ("Merge request", "!")
                };
                let name = format!("{sigil}{}", r.number);
                let tip = format!(
                    "{kind} {name}{} — {}",
                    if r.draft { " (draft)" } else { "" },
                    r.title
                );
                let link = gtk::LinkButton::with_label(&r.url, &name);
                link.add_css_class("jam-review-link");
                link.set_tooltip_text(Some(&tip));
                imp.review.append(&link);
            }
        }
        self.queue_resize();
    }
}
fn compact(n: u64) -> String {
    let (unit, suffix) = match n {
        0..1000 => return n.to_string(),
        1000..1_000_000 => (1000, "K"),
        _ => (1_000_000, "M"),
    };
    let value = n as f64 / unit as f64;
    let digits = if value < 10. {
        format!("{value:.1}")
    } else {
        format!("{value:.0}")
    };
    format!("{}{suffix}", digits.trim_end_matches(".0"))
}

#[gtk::test]
fn git_summary_labels() {
    adw::init().unwrap();
    let row = WorkspaceTitle::new("Fixture");
    let cases: Vec<serde_json::Value> =
        serde_json::from_str(include_str!("../../../../e2e/git-summaries.json")).unwrap();
    for case in cases {
        let summary = serde_json::from_value(case["summary"].clone()).unwrap();
        row.set_summary(Some(&summary));
        row.allocate(280, 32, -1, None);
        let mut labels = Vec::new();
        let imp = row.imp();
        if imp.counts.is_child_visible() {
            for widget in imp.counts.observe_children().iter::<glib::Object>() {
                let text = widget.unwrap().downcast::<gtk::Label>().unwrap();
                labels.push(text.text().to_string());
            }
        }
        if imp.review.is_child_visible() {
            let link = imp
                .review
                .first_child()
                .unwrap()
                .downcast::<gtk::LinkButton>()
                .unwrap();
            assert_eq!(link.uri(), summary.review.unwrap().url);
            labels.push(link.label().unwrap().to_string());
        }
        assert_eq!(serde_json::json!(labels), case["labels"]);
        println!("Passed {}", case["id"].as_str().unwrap());
    }
}
