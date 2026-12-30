use gtk::{glib, prelude::*, subclass::prelude::*};
use jam_core::{reviews::Provider, worktree::GitSummary};

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct WorkspaceTitle {
        pub name: gtk::Label,
        pub branch: gtk::Label,
        pub changes: gtk::Button,
        pub counts_slide: gtk::Revealer,
        pub review_slide: gtk::Revealer,
        pub review: gtk::LinkButton,
        pub added: gtk::Label,
        pub removed: gtk::Label,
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
            for label in [&self.name, &self.branch] {
                label.set_xalign(0.);
                label.set_ellipsize(gtk::pango::EllipsizeMode::End);
                label.set_parent(&*row);
            }
            self.branch.add_css_class("caption");
            self.branch.add_css_class("dim-label");
            let counts = gtk::Box::new(gtk::Orientation::Horizontal, 5);
            for (label, class) in [(&self.added, "success"), (&self.removed, "error")] {
                label.add_css_class("jam-git-count");
                label.add_css_class(class);
                counts.append(label);
            }
            self.review.add_css_class("jam-review-link");
            self.changes.set_sensitive(false);
            self.counts_slide
                .connect_child_revealed_notify(glib::clone!(
                    #[weak(rename_to = button)]
                    self.changes,
                    move |slide| button.set_sensitive(slide.is_child_revealed())
                ));
            self.changes.add_css_class("flat");
            self.changes.add_css_class("jam-changes");
            self.changes
                .set_tooltip_text(Some("Show workspace changes"));
            self.changes
                .update_property(&[gtk::accessible::Property::Label("Show workspace changes")]);
            self.changes.set_child(Some(&counts));
            self.counts_slide.set_child(Some(&self.changes));
            self.review_slide.set_child(Some(&self.review));
            for slide in self.groups() {
                slide.set_transition_type(gtk::RevealerTransitionType::SlideDown);
                slide.set_transition_duration(180);
                slide.set_parent(&*row);
            }
        }
        fn dispose(&self) {
            while let Some(w) = self.obj().first_child() {
                w.unparent();
            }
        }
    }
    impl WorkspaceTitle {
        fn groups(&self) -> [&gtk::Revealer; 2] {
            [&self.counts_slide, &self.review_slide]
        }

        fn text_height(&self) -> i32 {
            self.name.measure(gtk::Orientation::Vertical, -1).1
                + if self.branch.is_visible() {
                    2 + self.branch.measure(gtk::Orientation::Vertical, -1).1
                } else {
                    0
                }
        }
    }

    impl WidgetImpl for WorkspaceTitle {
        fn measure(&self, orientation: gtk::Orientation, _: i32) -> (i32, i32, i32, i32) {
            if orientation == gtk::Orientation::Horizontal {
                return (36, self.name.measure(orientation, -1).1.max(36), -1, -1);
            }
            let badges = self
                .groups()
                .iter()
                .map(|slide| slide.measure(orientation, -1).1)
                .sum();
            let h = self.text_height().max(badges);
            (h, h, -1, -1)
        }

        fn size_allocate(&self, width: i32, height: i32, _: i32) {
            let at = |x: i32, y: i32| {
                Some(
                    gtk::gsk::Transform::new()
                        .translate(&gtk::graphene::Point::new(x as f32, y as f32)),
                )
            };
            // Both labels share the space left by the wider of the two badges.
            let mut groups = self.groups().map(|slide| {
                let w = slide.measure(gtk::Orientation::Horizontal, -1).1;
                let fits = w > 0 && width >= 36 + 5 + w;
                let h = if fits {
                    slide.measure(gtk::Orientation::Vertical, -1).1
                } else {
                    0
                };
                slide.set_child_visible(fits);
                (slide, w, h)
            });
            // A standalone count gets the full height of the title as a hit target.
            // Keep the two buttons separate when a code review is also visible.
            if groups[0].2 > 0 && groups[1].2 == 0 && self.counts_slide.is_child_revealed() {
                groups[0].2 = height;
            }
            let badges_height = groups[0].2 + groups[1].2;
            let mut y = (height - badges_height) / 2;
            let mut text_width = width;
            for (slide, w, h) in groups {
                if slide.is_child_visible() {
                    slide.allocate(w, h, -1, at(width - w, y));
                }
                if h > 0 {
                    y += h;
                    text_width = text_width.min(width - w - 5);
                }
            }
            // Preserve the label baseline unless stacked badges need a taller row.
            let top = (badges_height - self.text_height()).max(0) / 2;
            let name_h = self.name.measure(gtk::Orientation::Vertical, -1).1;
            self.name.allocate(text_width, name_h, -1, at(0, top));
            if self.branch.is_visible() {
                self.branch.allocate(
                    text_width,
                    self.branch.measure(gtk::Orientation::Vertical, -1).1,
                    -1,
                    at(0, top + name_h + 2),
                );
            }
        }
    }
}
glib::wrapper! {
    pub struct WorkspaceTitle(ObjectSubclass<imp::WorkspaceTitle>)
        @extends gtk::Widget, @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}
impl WorkspaceTitle {
    pub fn new(name: &str, branch: Option<&str>) -> Self {
        let row: Self = glib::Object::new();
        row.imp().name.set_label(name);
        row.imp().branch.set_visible(branch.is_some());
        if let Some(branch) = branch {
            row.imp().branch.set_label(branch);
        }
        row
    }
    pub fn name_label(&self) -> &gtk::Label {
        &self.imp().name
    }
    pub fn on_changes(&self, open: impl Fn() + 'static) {
        self.imp().changes.connect_clicked(move |_| open());
    }
    pub fn set_summary(&self, summary: Option<&GitSummary>) {
        let imp = self.imp();
        let changes = summary.filter(|s| s.added > 0 || s.removed > 0);
        if let Some(s) = changes {
            imp.added.set_label(&format!("+{}", compact(s.added)));
            imp.removed.set_label(&format!("−{}", compact(s.removed)));
        }
        let review = summary.and_then(|s| s.review.as_ref()).filter(|r| {
            r.number > 0
                && glib::Uri::parse(&r.url, glib::UriFlags::NONE).is_ok_and(|u| {
                    matches!(u.scheme().as_str(), "https" | "http") && u.host().is_some()
                })
        });
        if let Some(r) = review {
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
            imp.review.set_uri(&r.url);
            imp.review.set_label(&name);
            imp.review.set_tooltip_text(Some(&tip));
        }
        imp.counts_slide.set_reveal_child(changes.is_some());
        imp.review_slide.set_reveal_child(review.is_some());
        imp.review_slide.set_can_target(review.is_some());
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
    let row = WorkspaceTitle::new("Fixture", Some("main"));
    let cases: Vec<serde_json::Value> =
        serde_json::from_str(include_str!("../../../../e2e/git-summaries.json")).unwrap();
    for case in cases {
        let summary = serde_json::from_value(case["summary"].clone()).unwrap();
        row.set_summary(Some(&summary));
        row.allocate(280, 32, -1, None);
        let mut labels = Vec::new();
        let imp = row.imp();
        if imp.counts_slide.is_child_visible() && imp.counts_slide.reveals_child() {
            labels.push(imp.added.text().to_string());
            labels.push(imp.removed.text().to_string());
        }
        if imp.review_slide.is_child_visible() && imp.review_slide.reveals_child() {
            assert_eq!(imp.review.uri(), summary.review.unwrap().url);
            labels.push(imp.review.label().unwrap().to_string());
        }
        let counts = imp.counts_slide.compute_bounds(&row).unwrap();
        let review = imp.review_slide.compute_bounds(&row).unwrap();
        if imp.counts_slide.reveals_child() {
            if imp.review_slide.reveals_child() {
                assert!(counts.y() + counts.height() <= review.y());
                assert_eq!(counts.x() + counts.width(), review.x() + review.width());
            } else {
                assert!((counts.y() * 2. + counts.height() - row.height() as f32).abs() <= 1.);
            }
            assert!(imp.branch.width() as f32 <= counts.x() - 5.);
        }
        assert_eq!(serde_json::json!(labels), case["labels"]);
        println!("Passed {}", case["id"].as_str().unwrap());
    }
}
