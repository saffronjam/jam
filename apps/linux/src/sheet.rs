//! Shared chrome for forms with explicit footer actions.
use adw::prelude::*;
use gtk::Orientation;

pub(crate) struct Sheet {
    pub root: gtk::Box,
    pub header: gtk::Box,
    pub titles: gtk::Box,
    pub title: gtk::Label,
    pub body: gtk::Box,
    pub actions: gtk::Box,
}

impl Sheet {
    pub fn new(title: &str) -> Self {
        let root = gtk::Box::builder()
            .orientation(Orientation::Vertical)
            .css_classes(["jam-form"])
            .spacing(16)
            .margin_top(24)
            .margin_bottom(24)
            .margin_start(24)
            .margin_end(24)
            .build();
        let header = gtk::Box::new(Orientation::Horizontal, 10);
        let title = gtk::Label::builder()
            .label(title)
            .css_classes(["heading"])
            .xalign(0.)
            .hexpand(true)
            .wrap(true)
            .wrap_mode(gtk::pango::WrapMode::WordChar)
            .build();
        let titles = gtk::Box::new(Orientation::Vertical, 3);
        titles.append(&title);
        header.append(&titles);
        let body = gtk::Box::new(Orientation::Vertical, 12);
        let actions = gtk::Box::new(Orientation::Horizontal, 8);
        actions.add_css_class("jam-dialog-actions");
        actions.set_halign(gtk::Align::End);
        root.append(&header);
        root.append(&body);
        root.append(&actions);
        Self {
            root,
            header,
            titles,
            title,
            body,
            actions,
        }
    }

    pub fn divider(&self) {
        self.root.insert_child_after(
            &gtk::Separator::new(Orientation::Horizontal),
            Some(&self.body),
        );
    }

    pub fn install(&self, dialog: &adw::Dialog) {
        dialog.set_title(&self.title.label());
        dialog
            .bind_property("title", &self.title, "label")
            .sync_create()
            .build();
        dialog.set_child(Some(&self.root));
    }
}

/// Reserve space for feedback only while there is something to show.
pub(crate) fn status() -> gtk::Label {
    let label = gtk::Label::builder()
        .xalign(0.)
        .wrap(true)
        .wrap_mode(gtk::pango::WrapMode::WordChar)
        .css_classes(["caption", "dim-label"])
        .visible(false)
        .build();
    label.connect_label_notify(|label| label.set_visible(!label.label().is_empty()));
    label
}

#[gtk::test]
fn forms_follow_title_changes_without_a_second_close_control() {
    adw::init().unwrap();
    let sheet = Sheet::new("Add Machine");
    let dialog = adw::Dialog::new();
    sheet.install(&dialog);
    assert_eq!(dialog.title(), "Add Machine");
    dialog.set_title("Server Details");
    assert_eq!(sheet.title.label(), "Server Details");
    assert_eq!(
        sheet.header.last_child().as_ref(),
        Some(sheet.titles.upcast_ref())
    );
    let feedback = status();
    assert!(!feedback.is_visible());
    feedback.set_text("Could not connect");
    assert!(feedback.is_visible());
    feedback.set_text("");
    assert!(!feedback.is_visible());
}
