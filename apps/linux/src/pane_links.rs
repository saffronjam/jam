use crate::{chip, window::Desktop};
use adw::prelude::*;
use gtk::{gdk, gio, glib};
use jam_core::{
    Request,
    pane_links::{CloseMethod, LinkAction, PaneLink},
};
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    rc::{Rc, Weak},
};

pub struct Links {
    pub row: gtk::Box,
    overflow: gtk::MenuButton,
    list: gtk::Box,
    pane: String,
    desktop: Weak<Desktop>,
    links: RefCell<Vec<PaneLink>>,
    visible: RefCell<HashMap<String, gtk::Revealer>>,
    count: Cell<usize>,
    width: Cell<i32>,
    progress: Cell<bool>,
}

impl Links {
    pub fn new(desktop: Weak<Desktop>, pane: &str) -> Rc<Self> {
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        row.set_valign(gtk::Align::Center);
        let list = gtk::Box::new(gtk::Orientation::Vertical, 6);
        let scroller = gtk::ScrolledWindow::builder()
            .child(&list)
            .min_content_width(180)
            .max_content_width(320)
            .propagate_natural_width(true)
            .max_content_height(240)
            .propagate_natural_height(true)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .build();
        let pop = gtk::Popover::builder().child(&scroller).build();
        let overflow = gtk::MenuButton::builder()
            .popover(&pop)
            .has_frame(false)
            .build();
        overflow.update_property(&[gtk::accessible::Property::Label("More preview links")]);
        overflow.set_visible(false);
        row.append(&overflow);
        Rc::new(Self {
            row,
            overflow,
            list,
            pane: pane.into(),
            desktop,
            links: Default::default(),
            visible: Default::default(),
            count: Cell::new(0),
            width: Cell::new(0),
            progress: Cell::new(false),
        })
    }
    pub(super) fn show_overflow(&self) {
        if self.overflow.is_mapped() {
            self.overflow.popup();
        }
    }
    pub fn resize(self: &Rc<Self>, width: i32) {
        if self.width.replace(width) != width && !self.links.borrow().is_empty() {
            glib::idle_add_local_once(glib::clone!(
                #[weak(rename_to=this)]
                self,
                move || this.layout(false)
            ));
        }
    }
    pub fn update(self: &Rc<Self>, links: &[PaneLink], progress: bool) {
        let changed = self.progress.replace(progress) != progress;
        if self.links.borrow().as_slice() != links {
            self.links.replace(links.to_vec());
            self.layout(true);
        } else if changed {
            self.layout(false);
        }
    }
    fn layout(self: &Rc<Self>, changed: bool) {
        let links = self.links.borrow();
        let reserve = if self.progress.get() && self.width.get() >= crate::progress::MIN_PANE_WIDTH
        {
            404
        } else {
            200
        };
        let mut available = self.width.get() - reserve;
        let mut count = 0;
        for link in links.iter() {
            let width = (self
                .row
                .create_pango_layout(Some(&link.name))
                .pixel_size()
                .0
                + 12)
                .min(130);
            if available < width + if count + 1 < links.len() { 36 } else { 0 } {
                break;
            }
            available -= width + 4;
            count += 1;
        }
        if self.count.replace(count) == count && !changed {
            return;
        }
        let mut mounted = self.visible.borrow_mut();
        mounted.retain(|id, slot| {
            if links[..count].iter().any(|l| &l.id == id) {
                true
            } else {
                chip::retire(&self.row, slot.clone());
                false
            }
        });
        let mut previous = None;
        for link in &links[..count] {
            let slot = mounted.entry(link.id.clone()).or_insert_with(|| {
                let slot = chip::mount(&self.row, &self.button(&link.id), true);
                self.row.reorder_child_after(&slot, previous.as_ref());
                slot
            });
            let button = slot.child().and_downcast::<gtk::Button>().unwrap();
            style(&button, link);
            previous = Some(slot.clone().upcast::<gtk::Widget>());
        }
        while let Some(c) = self.list.first_child() {
            self.list.remove(&c);
        }
        for link in &links[count..] {
            let button = self.button(&link.id);
            style(&button, link);
            if let Some(label) = button.child().and_downcast::<gtk::Label>() {
                label.set_max_width_chars(32);
                label.set_xalign(0.);
            }
            self.list.append(&button);
        }
        let hidden = links.len() - count;
        if hidden == 0 {
            self.overflow.popdown();
        } else {
            self.overflow.set_label(&format!("+{hidden}"));
        }
        self.overflow.set_visible(hidden != 0);
    }
    fn button(self: &Rc<Self>, id: &str) -> gtk::Button {
        let button = gtk::Button::builder().focus_on_click(false).build();
        button.add_css_class("jam-preview-chip");
        if self.desktop.upgrade().is_none() {
            button.set_tooltip_text(Some("Links stay inside UI debug mode"));
            return button;
        }
        let id = id.to_string();
        button.connect_clicked(glib::clone!(
            #[weak(rename_to=this)]
            self,
            #[strong]
            id,
            move |_| this.open(&id, false)
        ));
        let click = gtk::GestureClick::new();
        click.set_button(gdk::BUTTON_SECONDARY);
        click.connect_pressed(glib::clone!(
            #[weak(rename_to=this)]
            self,
            #[weak]
            button,
            move |gesture, _, x, y| {
                let Some(link) = this.links.borrow().iter().find(|l| l.id == id).cloned() else {
                    return;
                };
                let action = |verb: &'static str| {
                    let act = gio::SimpleAction::new(verb, None);
                    act.connect_activate(glib::clone!(
                        #[weak]
                        this,
                        #[strong]
                        link,
                        move |_, _| {
                            let Some(desktop) = this.desktop.upgrade() else {
                                return;
                            };
                            let id = link.id.clone();
                            match verb {
                                "copy" => this.open(&id, true),
                                "rename" => {
                                    this.overflow.popdown();
                                    rename(&desktop, &this.pane, &link);
                                }
                                "remove" => {
                                    change(&desktop, &this.pane, LinkAction::Dismiss { link: id })
                                }
                                _ => change(&desktop, &this.pane, LinkAction::Close { link: id }),
                            }
                        }
                    ));
                    act
                };
                let first = [
                    ("Copy URL", action("copy")),
                    ("Rename…", action("rename")),
                    ("Remove Chip", action("remove")),
                ];
                let mut last = vec![];
                if let Some(method) = link.close {
                    let close = action("close");
                    close.set_enabled(!link.closing || method == CloseMethod::Agent);
                    last.push(("Close Preview", close));
                }
                crate::menu::popup(&button, x, y, &[&first, &last]);
                gesture.set_state(gtk::EventSequenceState::Claimed);
            }
        ));
        button.add_controller(click);
        button
    }
    fn open(&self, id: &str, copy: bool) {
        let pane = self.pane.clone();
        let id = id.to_owned();
        let desktop = self.desktop.clone();
        glib::spawn_future_local(async move {
            let ids = (pane.clone(), id.clone());
            let result = gio::spawn_blocking(move || {
                jam_core::remote::previews::resolve(
                    jam_client::endpoint::of(&ids.0),
                    &ids.0,
                    &ids.1,
                )
            })
            .await;
            let Some(d) = desktop.upgrade() else { return };
            if !d
                .layout
                .borrow()
                .panes
                .iter()
                .any(|p| p.id == pane && p.links.iter().any(|l| l.id == id))
            {
                return;
            }
            match result {
                Ok(Ok(url)) if copy => {
                    d.view.clipboard().set_text(&url);
                    d.notifications.copied("URL copied");
                }
                Ok(Ok(url)) => gtk::UriLauncher::new(&url).launch(
                    d.view.root().and_downcast::<gtk::Window>().as_ref(),
                    gio::Cancellable::NONE,
                    move |r| {
                        if let Err(e) = r {
                            d.error(e.message())
                        }
                    },
                ),
                Ok(Err(e)) => d.error(&e.to_string()),
                Err(_) => d.error("Could not resolve preview link"),
            }
        });
    }
}
fn style(button: &gtk::Button, link: &PaneLink) {
    button.set_label(&link.name);
    if let Some(label) = button.child().and_downcast::<gtk::Label>() {
        label.set_ellipsize(gtk::pango::EllipsizeMode::End);
        label.set_max_width_chars(17);
    }
    let status = link.error.as_deref().unwrap_or(if link.closing {
        "Close requested"
    } else {
        &link.url
    });
    button.update_property(&[
        gtk::accessible::Property::Label(&link.name),
        gtk::accessible::Property::Description(status),
    ]);
}
fn change(desktop: &Desktop, pane: &str, action: LinkAction) {
    desktop.request(Request::PaneLinks {
        pane: pane.into(),
        generation: None,
        action,
    });
}
fn rename(desktop: &Rc<Desktop>, pane: &str, link: &PaneLink) {
    let (dialog, fields, accept) = crate::creation::form("Rename preview link", "Cancel", "Rename");
    dialog.set_content_width(300);
    let entry = crate::creation::field("Name");
    entry.set_text(&link.name);
    fields.append(&entry);
    entry.connect_changed(glib::clone!(
        #[weak]
        accept,
        move |entry| {
            let text = entry.text();
            accept.set_sensitive(!text.trim().is_empty() && text.chars().count() <= 24);
        }
    ));
    let (pane, id) = (pane.to_string(), link.id.clone());
    accept.connect_clicked(glib::clone!(
        #[weak]
        desktop,
        #[weak]
        dialog,
        move |_| {
            change(
                &desktop,
                &pane,
                LinkAction::Rename {
                    link: id.clone(),
                    name: entry.text().trim().into(),
                },
            );
            dialog.close();
        }
    ));
    dialog.present(Some(&desktop.view));
}
