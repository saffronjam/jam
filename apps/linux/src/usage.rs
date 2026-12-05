use crate::sidebar::{section_label, transition};
use adw::prelude::*;
use gtk::{Orientation, glib};
use jam_client::usage::{self, Host, Page, Source, provider_name};
use jam_core::usage::{Provider, Report};
use std::{cell::RefCell, collections::BTreeMap, rc::Rc};

pub struct Usage {
    pub view: gtk::Revealer,
    content: gtk::Box,
    header: gtk::Box,
    providers: [(Provider, gtk::Revealer); 2],
    hosts: RefCell<BTreeMap<String, Host>>,
    pages: RefCell<Vec<Page>>,
    selected: RefCell<Option<String>>,
    endpoint: RefCell<String>,
    enabled: RefCell<Vec<String>>,
}

impl Usage {
    pub fn new(enabled: Vec<String>) -> Rc<Self> {
        let view = transition::new(gtk::RevealerTransitionType::SlideUp, 240);
        let content = gtk::Box::new(Orientation::Vertical, 0);
        content.set_margin_start(12);
        content.set_margin_end(12);
        content.set_margin_bottom(10);
        content.set_margin_top(8);
        content.append(&gtk::Separator::new(Orientation::Horizontal));
        let header = gtk::Box::new(Orientation::Horizontal, 2);
        header.set_margin_top(6);
        content.append(&header);
        let providers = [Provider::Codex, Provider::Claude].map(|provider| {
            let slide = transition::new(gtk::RevealerTransitionType::SlideUp, 240);
            content.append(&slide);
            (provider, slide)
        });
        view.set_child(Some(&content));
        Rc::new(Self {
            view,
            content,
            header,
            providers,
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
        let pages = self.pages.borrow();
        if pages.is_empty() {
            transition::show(&self.view, false);
            return;
        }
        while let Some(widget) = self.header.first_child() {
            self.header.remove(&widget);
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
        let details = named("Show usage details");
        let heading = gtk::Box::new(Orientation::Horizontal, 4);
        heading.append(&section_label("USAGE"));
        if pages.len() > 1 {
            let page_label = section_label(&format!("({})", page.label));
            page_label.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
            heading.append(&page_label);
        }
        details.add_css_class("jam-usage-heading");
        details.set_child(Some(&heading));
        details.set_hexpand(true);
        self.header.append(&details);
        show_on_click(&details, &self.content, &page.providers[0]);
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
                self.header.append(&button);
            }
        }
        for (kind, slide) in &self.providers {
            let Some(src) = page
                .providers
                .iter()
                .find(|src| src.report.provider == *kind)
            else {
                transition::show(slide, false);
                continue;
            };
            let provider = provider_name(src.report.provider);
            let button = named(&format!("Show {provider} usage details"));
            let content = gtk::Box::new(Orientation::Vertical, 3);
            content.append(&provider_heading(
                provider,
                src.report.account_label.as_deref(),
                false,
            ));
            let windows = &src.report.windows;
            for w in windows
                .iter()
                .filter(|w| matches!(w.key.as_str(), "five_hour" | "weekly"))
                .take(2)
            {
                content.append(&bar(w, false));
            }
            if let Some(error) = &src.report.error {
                let label = text(error);
                label.add_css_class("caption");
                content.append(&label);
            }
            button.set_child(Some(&content));
            show_on_click(&button, &self.content, src);
            button.set_margin_top(6);
            slide.set_child(Some(&button));
            transition::show(slide, true);
        }
        transition::show(&self.view, true);
    }
}

fn show_on_click(button: &gtk::Button, anchor: &gtk::Box, source: &Source) {
    let source = source.clone();
    button.connect_clicked(glib::clone!(
        #[weak]
        anchor,
        move |b| details(b, &anchor, &source)
    ));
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

fn provider_heading(title: &str, account: Option<&str>, selectable: bool) -> gtk::Box {
    let row = gtk::Box::new(Orientation::Horizontal, 8);
    let title = gtk::Label::new(Some(title));
    title.add_css_class("heading");
    row.append(&title);
    if let Some(account) = account {
        let label = gtk::Label::builder()
            .label(account)
            .hexpand(true)
            .xalign(1.)
            .ellipsize(gtk::pango::EllipsizeMode::Middle)
            .tooltip_text(account)
            .selectable(selectable)
            .css_classes(["caption", "dim-label"])
            .build();
        row.append(&label);
    }
    row
}

fn bar(w: &jam_core::usage::Window, detailed: bool) -> gtk::Box {
    let row = gtk::Box::new(Orientation::Horizontal, if detailed { 10 } else { 6 });
    row.add_css_class("jam-usage-meter");
    if detailed {
        row.add_css_class("detailed");
    }
    let name = text(&w.label);
    name.set_width_chars(3);
    name.add_css_class("caption");
    let bar = gtk::ProgressBar::builder()
        .fraction((w.percent.unwrap_or_default() / 100.).clamp(0., 1.))
        .hexpand(true)
        .valign(gtk::Align::Center)
        .build();
    bar.update_property(&[gtk::accessible::Property::Label(&w.label)]);
    if let Some(percent) = w.percent {
        if percent >= 100. {
            bar.add_css_class("limit");
        } else if percent > 90. {
            bar.add_css_class("warning");
        }
    }
    let pct = text(&w.percent.map_or_else(|| "—".into(), |p| format!("{p:.0}%")));
    pct.add_css_class("caption");
    pct.set_xalign(1.);
    pct.set_width_chars(4);
    row.append(&name);
    row.append(&bar);
    row.append(&pct);
    row
}

fn details(button: &gtk::Button, anchor: &gtk::Box, source: &Source) {
    let r = &source.report;
    let dialog = gtk::Popover::builder()
        .position(gtk::PositionType::Right)
        .autohide(true)
        .build();
    let Some(rect) = button.compute_bounds(anchor) else {
        return;
    };
    dialog.set_parent(anchor);
    dialog.set_pointing_to(Some(&gtk::gdk::Rectangle::new(
        rect.x() as i32,
        rect.y() as i32,
        rect.width() as i32,
        rect.height() as i32,
    )));
    let body = gtk::Box::new(Orientation::Vertical, 10);
    body.set_margin_top(12);
    body.set_margin_bottom(16);
    body.set_margin_start(18);
    body.set_margin_end(18);
    body.append(&provider_heading(
        &format!("{} usage", provider_name(r.provider)),
        r.account_label.as_deref(),
        true,
    ));
    if r.account_label.is_none() {
        body.append(&text(&format!(
            "{} · Account email unavailable",
            source.machine
        )));
    }
    for w in &r.windows {
        body.append(&bar(w, true));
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
            dialog.popdown();
        }
    ));
    let footer = gtk::Box::new(Orientation::Horizontal, 0);
    footer.set_halign(gtk::Align::End);
    footer.set_margin_end(18);
    footer.set_margin_bottom(12);
    footer.append(&done);
    body.append(&footer);
    let scroll = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .propagate_natural_height(true)
        .width_request(370)
        .max_content_height(500)
        .child(&body)
        .build();
    dialog.set_child(Some(&scroll));
    dialog.connect_map(move |_| {
        done.grab_focus();
    });
    dialog.connect_closed(|p| p.unparent());
    dialog.popup();
}
