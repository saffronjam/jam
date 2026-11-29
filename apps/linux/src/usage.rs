use adw::prelude::*;
use gtk::{Orientation, glib};
use jam_client::usage::{self, Host, Page, Source, provider_name};
use jam_core::usage::Report;
use std::{cell::RefCell, collections::BTreeMap, rc::Rc};

pub struct Usage {
    pub view: gtk::Box,
    hosts: RefCell<BTreeMap<String, Host>>,
    pages: RefCell<Vec<Page>>,
    selected: RefCell<Option<String>>,
    endpoint: RefCell<String>,
    enabled: RefCell<Vec<String>>,
}

impl Usage {
    pub fn new(enabled: Vec<String>) -> Rc<Self> {
        let view = gtk::Box::new(Orientation::Vertical, 6);
        view.set_margin_start(12);
        view.set_margin_end(12);
        view.set_margin_bottom(10);
        view.set_margin_top(8);
        view.set_visible(false);
        Rc::new(Self {
            view,
            enabled: RefCell::new(enabled),
            hosts: Default::default(),
            pages: Default::default(),
            selected: Default::default(),
            endpoint: Default::default(),
        })
    }
    pub fn update(self: &Rc<Self>, endpoint: &str, name: &str, data: Option<Vec<Report>>) {
        let mut hosts = self.hosts.borrow_mut();
        let host = hosts.entry(endpoint.to_owned()).or_default();
        host.name = name.to_owned();
        let offline = data.is_none();
        if let Some(reports) = data {
            if !host.offline && host.reports == reports {
                return;
            }
            host.reports = reports;
        } else if host.offline {
            return;
        }
        host.offline = offline;
        drop(hosts);
        self.rebuild();
    }
    pub fn remove(self: &Rc<Self>, endpoint: &str) {
        self.hosts.borrow_mut().remove(endpoint);
        self.rebuild();
    }
    pub fn configure(self: &Rc<Self>, enabled: Vec<String>) {
        self.enabled.replace(enabled);
        self.rebuild();
    }
    fn rebuild(self: &Rc<Self>) {
        let pages = usage::pages(&self.hosts.borrow(), &self.enabled.borrow());
        if *self.pages.borrow() != pages {
            self.pages.replace(pages);
            self.render();
        }
    }
    pub fn select(self: &Rc<Self>, endpoint: &str) {
        if *self.endpoint.borrow() != endpoint {
            self.endpoint.replace(endpoint.into());
            self.selected.take();
            self.render();
        }
    }
    fn render(self: &Rc<Self>) {
        while let Some(child) = self.view.first_child() {
            self.view.remove(&child);
        }
        let pages = self.pages.borrow();
        self.view.set_visible(!pages.is_empty());
        if pages.is_empty() {
            return;
        }
        let index = pages
            .iter()
            .position(|p| Some(&p.id) == self.selected.borrow().as_ref())
            .or_else(|| {
                pages
                    .iter()
                    .position(|p| p.endpoints.contains(self.endpoint.borrow().as_str()))
            })
            .unwrap_or(0);
        let page = &pages[index];
        self.view
            .append(&gtk::Separator::new(Orientation::Horizontal));
        let head = gtk::Box::new(Orientation::Horizontal, 2);
        let details = named("Show usage details");
        let heading = gtk::Label::builder()
            .label(if page.label.contains('@') || pages.len() > 1 {
                page.label.as_str()
            } else {
                "Usage"
            })
            .xalign(0.)
            .ellipsize(gtk::pango::EllipsizeMode::Middle)
            .build();
        heading.add_css_class("caption");
        details.set_child(Some(&heading));
        details.set_hexpand(true);
        head.append(&details);
        show_on_click(&details, &page.providers[0]);
        if pages.len() > 1 {
            for (name, icon, next) in [
                (
                    "Previous usage account",
                    "go-previous-symbolic",
                    (index + pages.len() - 1) % pages.len(),
                ),
                (
                    "Next usage account",
                    "go-next-symbolic",
                    (index + 1) % pages.len(),
                ),
            ] {
                let button = named(name);
                button.set_icon_name(icon);
                button.set_tooltip_text(Some(name));
                let id = pages[next].id.clone();
                button.connect_clicked(glib::clone!(
                    #[weak(rename_to=usage)]
                    self,
                    move |_| {
                        usage.selected.replace(Some(id.clone()));
                        usage.render();
                    }
                ));
                head.append(&button);
            }
        }
        self.view.append(&head);
        for src in &page.providers {
            let provider = provider_name(src.report.provider);
            let button = named(&format!("Show {provider} usage details"));
            let content = gtk::Box::new(Orientation::Vertical, 3);
            let title = text(provider);
            title.add_css_class("heading");
            content.append(&title);
            let windows = &src.report.windows;
            for w in windows
                .iter()
                .filter(|w| matches!(w.key.as_str(), "five_hour" | "weekly"))
                .take(2)
            {
                content.append(&bar(w));
            }
            if let Some(error) = &src.report.error {
                let label = text(error);
                label.add_css_class("caption");
                content.append(&label);
            }
            button.set_child(Some(&content));
            show_on_click(&button, src);
            self.view.append(&button);
        }
    }
}

fn show_on_click(button: &gtk::Button, source: &Source) {
    let source = source.clone();
    button.connect_clicked(move |b| details(b, &source));
}

fn named(label: &str) -> gtk::Button {
    let button = gtk::Button::new();
    button.add_css_class("flat");
    button.update_property(&[gtk::accessible::Property::Label(label)]);
    button
}

pub fn text(value: &str) -> gtk::Label {
    gtk::Label::builder()
        .label(value)
        .xalign(0.)
        .wrap(true)
        .build()
}

fn bar(w: &jam_core::usage::Window) -> gtk::Box {
    let row = gtk::Box::new(Orientation::Horizontal, 6);
    let name = text(&w.label);
    name.add_css_class("caption");
    row.append(&name);
    if let Some(p) = w.percent {
        let bar = gtk::ProgressBar::builder()
            .fraction((p / 100.).clamp(0., 1.))
            .hexpand(true)
            .valign(gtk::Align::Center)
            .build();
        bar.update_property(&[gtk::accessible::Property::Label(&w.label)]);
        let pct = text(&format!("{p:.0}%"));
        pct.add_css_class("caption");
        row.append(&bar);
        row.append(&pct);
    }
    row
}

fn details(parent: &gtk::Button, source: &Source) {
    let r = &source.report;
    let dialog = adw::Dialog::builder()
        .title(format!("{} usage", provider_name(r.provider)))
        .content_width(400)
        .build();
    let view = adw::ToolbarView::new();
    view.add_top_bar(&adw::HeaderBar::new());
    let body = gtk::Box::new(Orientation::Vertical, 10);
    body.set_margin_top(12);
    body.set_margin_bottom(16);
    body.set_margin_start(18);
    body.set_margin_end(18);
    if let Some(account) = &r.account_label {
        let label = text(account);
        label.set_selectable(true);
        body.append(&label);
    }
    for w in &r.windows {
        body.append(&bar(w));
    }
    if let Some(extra) = &r.extra {
        if let Some(n) = extra.balance {
            body.append(&text(&format!("{n} {}", extra.unit)));
        }
        if let Some(n) = extra.used {
            let limit = extra.limit.map(|v| format!(" / {v}")).unwrap_or_default();
            body.append(&text(&format!(
                "{} · {n}{limit} {}",
                extra.label, extra.unit
            )));
        }
    }
    if let Some(e) = &r.error {
        body.append(&text(e));
    } else if r.windows.is_empty() {
        body.append(&text(if r.checking {
            "Reading usage…"
        } else {
            "No usage limits reported"
        }));
    }
    if source.offline {
        body.append(&text(&format!(
            "Showing last known usage from {}.",
            source.machine
        )));
    }
    body.append(&gtk::Separator::new(Orientation::Horizontal));
    let heading = text("Free resets");
    heading.add_css_class("heading");
    body.append(&heading);
    if r.account_key.is_none() {
        body.append(&text(
            "Account identity unavailable. Refresh usage after signing in.",
        ));
    } else if source.offline {
        body.append(&text("Reconnect to check availability."));
    } else {
        crate::usage_resets::install(&body, source);
    }
    let done = gtk::Button::with_label("Done");
    done.set_halign(gtk::Align::End);
    done.connect_clicked(glib::clone!(
        #[weak]
        dialog,
        move |_| {
            dialog.close();
        }
    ));
    let footer = gtk::Box::new(Orientation::Horizontal, 0);
    footer.set_halign(gtk::Align::End);
    footer.set_margin_end(18);
    footer.set_margin_bottom(12);
    footer.append(&done);
    view.add_bottom_bar(&footer);
    let scroll = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .propagate_natural_height(true)
        .max_content_height(500)
        .child(&body)
        .build();
    view.set_content(Some(&scroll));
    dialog.set_child(Some(&view));
    dialog.present(Some(parent));
}
