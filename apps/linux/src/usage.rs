mod meters;
mod popover;
pub(crate) use popover::paint_tip;

use crate::sidebar::{section_label, transition};
use adw::prelude::*;
use futures_channel::mpsc;
use gtk::{Orientation, glib};
use jam_client::usage::{self, Host, Page, Source, provider_name};
use jam_core::usage::{LOGIN_REQUIRED, Provider, RATE_LIMITED, Report};
use meters::Meters;
use std::{cell::RefCell, collections::BTreeMap, rc::Rc};

pub struct Usage {
    pub view: gtk::Revealer,
    preview: std::cell::OnceCell<Box<dyn Fn(Provider)>>,
    content: gtk::Box,
    header: gtk::Box,
    providers: [(Provider, gtk::Revealer, RefCell<Option<Card>>); 2],
    pollers: RefCell<BTreeMap<String, mpsc::Sender<()>>>,
    hosts: RefCell<BTreeMap<String, Host>>,
    pages: RefCell<Vec<Page>>,
    selected: RefCell<Option<String>>,
    last_shown: RefCell<Option<String>>,
    endpoint: RefCell<String>,
    enabled: RefCell<Vec<String>>,
    open_details: RefCell<Option<OpenDetails>>,
}

struct OpenDetails {
    provider: Provider,
    endpoint: String,
    profile_key: String,
    account: Option<String>,
    account_label: Option<String>,
    offline: bool,
    popover: glib::WeakRef<gtk::Popover>,
    meters: Meters,
    notes: gtk::Box,
    updated: gtk::Label,
}

struct Card {
    source: Rc<RefCell<Source>>,
    meters: Meters,
    error: gtk::Label,
    login: gtk::Box,
    clock: gtk::Image,
    interactive: bool,
}

impl Card {
    fn matches(&self, src: &Source, interactive: bool) -> bool {
        let previous = self.source.borrow();
        previous.endpoint == src.endpoint
            && previous.report.profile_key == src.report.profile_key
            && previous.report.account_key == src.report.account_key
            && previous.report.account_label == src.report.account_label
            && self.interactive == interactive
    }

    fn update(&self, src: &Source, endpoint: &str) {
        self.meters.update(&src.report);
        self.meters
            .view
            .set_opacity(if src.offline { 0.55 } else { 1. });
        self.clock.set_visible(src.offline);
        self.login
            .set_visible(src.login_required_on.contains(endpoint));
        let message = src
            .report
            .display_error()
            .filter(|s| !matches!(*s, LOGIN_REQUIRED | RATE_LIMITED));
        self.error.set_label(message.unwrap_or_default());
        self.error.set_visible(message.is_some());
        self.source.replace(src.clone());
    }
}

fn has_details(source: &Source, endpoint: &str) -> bool {
    // A shared account can get its meters from a different, signed-in machine.
    if source.login_required_on.contains(endpoint) {
        return false;
    }
    let report = &source.report;
    match report.display_error() {
        Some(LOGIN_REQUIRED) => false,
        Some(RATE_LIMITED) => {
            report.account_key.is_some() || !report.windows.is_empty() || report.extra.is_some()
        }
        _ => true,
    }
}

impl Usage {
    pub fn new(enabled: Vec<String>) -> Rc<Self> {
        let view = transition::new(gtk::RevealerTransitionType::SlideUp, 240);
        let content = gtk::Box::new(Orientation::Vertical, 0);
        content.set_margin_start(12);
        content.set_margin_end(12);
        content.set_margin_bottom(10);
        content.set_margin_top(8);
        let header = gtk::Box::new(Orientation::Horizontal, 2);
        header.set_margin_top(6);
        content.append(&header);
        let providers = [Provider::Codex, Provider::Claude].map(|provider| {
            let slide = transition::new(gtk::RevealerTransitionType::SlideUp, 240);
            content.append(&slide);
            (provider, slide, RefCell::new(None))
        });
        view.set_child(Some(&content));
        Rc::new(Self {
            view,
            preview: Default::default(),
            content,
            header,
            providers,
            pollers: Default::default(),
            enabled: RefCell::new(enabled),
            hosts: Default::default(),
            pages: Default::default(),
            selected: Default::default(),
            last_shown: Default::default(),
            endpoint: Default::default(),
            open_details: Default::default(),
        })
    }
    pub fn on_preview_details(&self, open: impl Fn(Provider) + 'static) {
        let _ = self.preview.set(Box::new(open));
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
        self.pollers.borrow_mut().remove(endpoint);
        self.hosts.borrow_mut().remove(endpoint);
        self.rebuild();
    }
    pub fn poll_wakeup(&self, endpoint: &str) -> mpsc::Receiver<()> {
        let (sender, receiver) = mpsc::channel(1);
        self.pollers.borrow_mut().insert(endpoint.into(), sender);
        receiver
    }

    fn refresh_after_reset(self: &Rc<Self>, source: &Source) {
        let wake = |usage: &Usage, endpoint: &str| {
            if let Some(sender) = usage.pollers.borrow_mut().get_mut(endpoint) {
                let _ = sender.try_send(());
            }
        };
        wake(self, &source.endpoint);
        let source = source.clone();
        let usage = Rc::downgrade(self);
        glib::timeout_add_local_once(std::time::Duration::from_millis(350), move || {
            let Some(usage) = usage.upgrade() else { return };
            let still_waiting = usage
                .hosts
                .borrow()
                .get(&source.endpoint)
                .is_some_and(|host| {
                    !host.offline
                        && host.reports.iter().any(|r| {
                            r.profile_key == source.report.profile_key
                                && r.account_key == source.report.account_key
                                && r.windows == source.report.windows
                                && r.last_success_at == source.report.last_success_at
                        })
                });
            if still_waiting {
                wake(&usage, &source.endpoint);
            }
        });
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
    fn sync_details(&self, providers: &[Source]) {
        let open = self.open_details.borrow();
        let Some(open) = open.as_ref() else { return };
        let Some(popover) = open.popover.upgrade() else {
            return;
        };
        if let Some(src) = providers.iter().find(|src| {
            src.report.provider == open.provider
                && src.endpoint == open.endpoint
                && src.report.profile_key == open.profile_key
                && src.report.account_key == open.account
                && src.report.account_label == open.account_label
                && src.offline == open.offline
                && has_details(src, &self.endpoint.borrow())
        }) {
            open.update(&src.report, &src.machine);
        } else {
            popover.popdown();
        }
    }

    fn render(self: &Rc<Self>) {
        let pages = self.pages.borrow();
        if pages.is_empty() {
            self.sync_details(&[]);
            transition::show(&self.view, false);
            return;
        }
        while let Some(widget) = self.header.first_child() {
            self.header.remove(&widget);
        }
        // A temporary fallback while a new machine loads is not an explicit
        // account selection. Follow that machine when its first report arrives.
        let previous = pages
            .iter()
            .position(|p| Some(&p.id) == self.last_shown.borrow().as_ref());
        let matches = |p: &Page| p.endpoints.contains(self.endpoint.borrow().as_str());
        let index = pages
            .iter()
            .position(|p| Some(&p.id) == self.selected.borrow().as_ref())
            .or_else(|| previous.filter(|&i| matches(&pages[i])))
            .or_else(|| pages.iter().position(matches))
            .or(previous)
            .unwrap_or(0);
        let page = &pages[index];
        self.last_shown.replace(Some(page.id.clone()));
        self.sync_details(&page.providers);
        let heading = gtk::Box::new(Orientation::Horizontal, 4);
        heading.append(&section_label("USAGE"));
        if pages.len() > 1 {
            let page_label = section_label(&format!("({})", page.label));
            page_label.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
            heading.append(&page_label);
        }
        heading.set_hexpand(true);
        self.header.append(&heading);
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
                button.add_css_class("jam-sidebar-action");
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
        for (kind, slide, card) in &self.providers {
            let Some(src) = page
                .providers
                .iter()
                .find(|src| src.report.provider == *kind)
            else {
                transition::show(slide, false);
                continue;
            };
            let interactive = has_details(src, &self.endpoint.borrow());
            if let Some(card) = card
                .borrow()
                .as_ref()
                .filter(|card| card.matches(src, interactive))
            {
                card.update(src, &self.endpoint.borrow());
                transition::show(slide, true);
                continue;
            }
            let provider = provider_name(src.report.provider);
            let content = gtk::Box::new(Orientation::Vertical, 3);
            let heading = provider_heading(provider, src.report.account_label.as_deref(), false);
            let login = gtk::Box::new(Orientation::Horizontal, 4);
            login.set_hexpand(src.report.account_label.is_none());
            login.set_halign(gtk::Align::End);
            login.add_css_class("warning");
            login.add_css_class("jam-sidebar-caption");
            let icon = gtk::Image::from_icon_name("dialog-warning-symbolic");
            icon.set_pixel_size(12);
            login.append(&icon);
            login.append(&gtk::Label::new(Some(LOGIN_REQUIRED)));
            let clock = stale_icon();
            heading.append(&clock);
            heading.append(&login);
            content.append(&heading);
            let meters = Meters::new(false);
            content.append(&meters.view);
            let error = text("");
            error.add_css_class("caption");
            content.append(&error);
            let source = Rc::new(RefCell::new(src.clone()));
            let widget: gtk::Widget = if interactive {
                let button = named(&format!("Show {provider} usage details"));
                button.add_css_class("jam-usage-card");
                button.set_child(Some(&content));
                button.connect_clicked(glib::clone!(
                    #[weak(rename_to = usage)]
                    self,
                    #[strong]
                    source,
                    move |b| {
                        if let Some(show) = usage.preview.get() {
                            let provider = source.borrow().report.provider;
                            show(provider);
                            return;
                        }
                        if let Some(open) = details(b, &usage, &source.borrow()) {
                            usage.open_details.replace(Some(open));
                        }
                    }
                ));
                button.upcast()
            } else {
                content.add_css_class("jam-usage-card");
                content.upcast()
            };
            let next_card = Card {
                source,
                meters,
                error,
                login,
                clock,
                interactive,
            };
            next_card.update(src, &self.endpoint.borrow());
            widget.set_margin_top(6);
            slide.set_child(Some(&widget));
            card.replace(Some(next_card));
            transition::show(slide, true);
        }
        transition::show(&self.view, true);
    }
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

fn provider_heading(title: &str, account: Option<&str>, detailed: bool) -> gtk::Box {
    let row = gtk::Box::new(Orientation::Horizontal, if detailed { 8 } else { 5 });
    let title = gtk::Label::new(Some(title));
    title.add_css_class(if detailed {
        "heading"
    } else {
        "jam-usage-provider"
    });
    row.append(&title);
    if let Some(account) = account {
        let label = gtk::Label::builder()
            .label(account)
            .hexpand(true)
            .xalign(if detailed { 1. } else { 0. })
            .ellipsize(gtk::pango::EllipsizeMode::Middle)
            .tooltip_text(account)
            .selectable(detailed)
            .css_classes(["caption", "dim-label"])
            .build();
        if !detailed {
            label.add_css_class("jam-usage-account");
        }
        row.append(&label);
    }
    row
}

fn timestamp(seconds: i64) -> Option<String> {
    glib::DateTime::from_unix_local(seconds)
        .ok()?
        .format("%b %e, %Y · %H:%M")
        .ok()
        .map(Into::into)
}

fn details(button: &gtk::Button, usage: &Rc<Usage>, source: &Source) -> Option<OpenDetails> {
    let anchor = &usage.content;
    let dialog = popover::UsagePopover::new().upcast::<gtk::Popover>();
    dialog.add_css_class("jam-usage-popover");
    let rect = button.compute_bounds(anchor)?;
    dialog.set_parent(anchor);
    dialog.set_pointing_to(Some(&gtk::gdk::Rectangle::new(
        rect.x() as i32,
        rect.y() as i32,
        rect.width() as i32,
        rect.height() as i32,
    )));
    let (panel, mut open, done) = details_panel(usage, source, None);
    open.popover = dialog.downgrade();
    done.connect_clicked(glib::clone!(
        #[weak]
        dialog,
        move |_| dialog.popdown()
    ));
    dialog.set_child(Some(&panel));
    dialog.connect_map(move |_| {
        done.grab_focus();
    });
    dialog.connect_closed(|p| p.unparent());
    dialog.popup();
    Some(open)
}

fn stale_icon() -> gtk::Image {
    let icon = gtk::Image::from_icon_name("preferences-system-time-symbolic");
    icon.set_pixel_size(13);
    icon.add_css_class("dim-label");
    icon.set_tooltip_text(Some("Last updated while online"));
    icon.update_property(&[gtk::accessible::Property::Label("Offline usage")]);
    icon
}

fn details_panel(
    usage: &Rc<Usage>,
    source: &Source,
    sample: Option<crate::usage_resets::Sample>,
) -> (gtk::Box, OpenDetails, gtk::Button) {
    let r = &source.report;
    let panel = gtk::Box::new(Orientation::Vertical, 14);
    panel.set_width_request(368);
    panel.set_margin_top(16);
    panel.set_margin_bottom(16);
    panel.set_margin_start(16);
    panel.set_margin_end(16);
    let heading = provider_heading(
        &format!("{} usage", provider_name(r.provider)),
        r.account_label.as_deref(),
        true,
    );
    let provider = match r.provider {
        Provider::Claude => "claude",
        Provider::Codex => "codex",
    };
    if let Some(icon) = crate::activity::brand(provider) {
        let image = gtk::Image::from_gicon(&icon);
        image.set_pixel_size(18);
        image.set_accessible_role(gtk::AccessibleRole::Presentation);
        heading.prepend(&image);
    }
    if source.offline {
        heading.append(&stale_icon());
    }
    panel.append(&heading);
    panel.append(&gtk::Separator::new(Orientation::Horizontal));
    let body = gtk::Box::new(Orientation::Vertical, 0);
    let details = gtk::Box::new(Orientation::Vertical, 14);
    body.append(&details);
    let meters = Meters::new(true);
    if source.offline {
        meters.view.set_opacity(0.55);
    }
    details.append(&meters.view);
    let notes = gtk::Box::new(Orientation::Vertical, 14);
    details.append(&notes);
    let resets = gtk::Box::new(Orientation::Vertical, 7);
    // Reveal the separator and its spacing together with the reset controls.
    resets.set_margin_top(14);
    let reset_section = gtk::Revealer::builder()
        .transition_type(gtk::RevealerTransitionType::SlideDown)
        .transition_duration(180)
        .child(&resets)
        .build();
    reset_section.add_css_class("jam-reset-section");
    reset_section.add_css_class("closing");
    reset_section.connect_reveal_child_notify(|section| {
        if section.reveals_child() {
            section.remove_css_class("closing");
        } else {
            section.add_css_class("closing");
        }
    });
    body.append(&reset_section);
    resets.append(&gtk::Separator::new(Orientation::Horizontal));
    if !source.offline && (r.account_key.is_none() || sample.is_some()) {
        reset_section.set_reveal_child(true);
    }
    if r.account_key.is_none() {
        resets.append(&text(
            "Account identity unavailable. Refresh usage after signing in.",
        ));
    } else if !source.offline {
        let source = source.clone();
        crate::usage_resets::install(
            &resets,
            &reset_section,
            &source,
            sample,
            glib::clone!(
                #[weak]
                usage,
                #[strong]
                source,
                move || usage.refresh_after_reset(&source)
            ),
        );
    }
    let done = gtk::Button::with_label("Done");
    done.set_halign(gtk::Align::End);
    let footer = gtk::Box::new(Orientation::Horizontal, 0);
    let updated = text("");
    updated.set_css_classes(&["caption", "dim-label"]);
    updated.set_hexpand(true);
    footer.append(&updated);
    footer.append(&done);
    let scroll = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .propagate_natural_height(true)
        .max_content_height(if sample.is_some() { 340 } else { 395 })
        .child(&body)
        .build();
    panel.append(&scroll);
    panel.append(&gtk::Separator::new(Orientation::Horizontal));
    panel.append(&footer);
    let open = OpenDetails {
        provider: r.provider,
        endpoint: source.endpoint.clone(),
        profile_key: r.profile_key.clone(),
        account: r.account_key.clone(),
        account_label: r.account_label.clone(),
        offline: source.offline,
        popover: Default::default(),
        meters,
        notes,
        updated,
    };
    open.update(r, &source.machine);
    (panel, open, done)
}

impl Usage {
    pub(super) fn preview_details(
        self: &Rc<Self>,
        provider: Provider,
        sample: crate::usage_resets::Sample,
    ) -> Option<(gtk::Widget, gtk::Box)> {
        let (_, slide, card) = self
            .providers
            .iter()
            .find(|(kind, slide, _)| *kind == provider && slide.reveals_child())?;
        let card = card.borrow();
        let source = card
            .as_ref()
            .filter(|c| c.interactive)?
            .source
            .borrow()
            .clone();
        let (panel, _, done) = details_panel(self, &source, Some(sample));
        done.set_action_name(Some("debug.dismiss"));
        Some((slide.child()?, panel))
    }
}

impl OpenDetails {
    fn update(&self, report: &Report, machine: &str) {
        self.meters.update(report);
        let mut lines = Vec::new();
        if report.account_label.is_none() {
            lines.push(format!("{machine} · Account email unavailable"));
        }
        if let Some(extra) = &report.extra {
            if let Some(n) = extra.balance {
                lines.push(format!("{n:.0} {}", extra.unit));
            }
            if let Some(used) = extra.used
                && !extra
                    .limit
                    .is_some_and(|v| v.is_finite() && v > 0. && used.is_finite())
            {
                let limit = extra.limit.map(|v| format!(" / {v}")).unwrap_or_default();
                lines.push(format!("{} · {used}{limit} {}", extra.label, extra.unit));
            }
        }
        match report.display_error() {
            Some(RATE_LIMITED) => {}
            Some(error) => lines.push(error.to_owned()),
            None if self.meters.is_empty() => lines.push(
                if report.checking {
                    "Reading usage…"
                } else {
                    "No usage limits reported"
                }
                .into(),
            ),
            _ => {}
        }
        let mut next = self.notes.first_child();
        for line in &lines {
            if let Some(child) = next {
                next = child.next_sibling();
                child.downcast::<gtk::Label>().unwrap().set_label(line);
            } else {
                self.notes.append(&text(line));
            }
        }
        while let Some(child) = next {
            next = child.next_sibling();
            self.notes.remove(&child);
        }
        self.notes.set_visible(!lines.is_empty());
        let updated = report
            .last_success_at
            .and_then(timestamp)
            .map(|t| format!("Updated {t}"));
        self.updated
            .set_label(updated.as_deref().unwrap_or_default());
    }
}

#[gtk::test]
fn login_warning_switches_with_machine_even_when_meters_do_not_change() {
    adw::init().unwrap();
    let usage = Usage::new(vec!["claude".into()]);
    let mut report: Report = serde_json::from_value(serde_json::json!({
        "provider":"claude", "profile_key":"profile", "account_key":"one",
        "account_label":"sam@example.invalid", "active_sessions":1, "checking":false,
        "windows":[{"key":"weekly","label":"7d","percent":64.0}]
    }))
    .unwrap();
    usage.update("studio", "Studio", Some(vec![report.clone()]));
    usage.select("studio");
    for offline in [true, false] {
        usage.update("studio", "Studio", (!offline).then(|| vec![report.clone()]));
        let card = usage
            .providers
            .iter()
            .find(|p| p.0 == Provider::Claude)
            .unwrap()
            .2
            .borrow();
        let card = card.as_ref().unwrap();
        assert_eq!(card.clock.get_visible(), offline);
        assert_eq!(card.meters.view.opacity() < 1., offline);
    }
    usage.select("");
    report.error = Some(LOGIN_REQUIRED.into());
    report.windows.clear();
    usage.update("", "Local", Some(vec![report.clone()]));
    let (_, slide, card) = usage
        .providers
        .iter()
        .find(|p| p.0 == Provider::Claude)
        .unwrap();
    let check = |warning: bool| {
        let binding = card.borrow();
        let card = binding.as_ref().unwrap();
        assert_eq!(card.login.is_visible(), warning);
        assert_eq!(slide.child().unwrap().is::<gtk::Button>(), !warning);
        assert!(!card.error.is_visible());
        assert_eq!(card.source.borrow().endpoint, "studio");
        assert!(!card.meters.is_empty());
    };
    check(true);
    usage.select("studio");
    check(false);
    usage.select("");
    check(true);
    report.account_key = None;
    report.account_label = None;
    usage.update("", "Local", Some(vec![report]));
    check(false);
    assert_eq!(usage.pages.borrow().len(), 1);
}

#[gtk::test]
fn losing_login_dismisses_open_details_even_with_cached_meters() {
    adw::init().unwrap();
    let usage = Usage::new(vec!["codex".into()]);
    let mut report: Report = serde_json::from_value(serde_json::json!({
        "provider":"codex", "profile_key":"profile", "active_sessions":1, "checking":false,
        "account_label":"local@example.invalid",
        "windows":[{"key":"weekly","label":"7d","percent":25.0}]
    }))
    .unwrap();
    usage.update("", "Local", Some(vec![report.clone()]));
    let window = gtk::Window::builder().child(&usage.view).build();
    window.present();
    glib::MainContext::default()
        .block_on(glib::timeout_future(std::time::Duration::from_millis(60)));
    let (_, slide, card) = &usage.providers[0];
    slide
        .child()
        .and_downcast::<gtk::Button>()
        .unwrap()
        .emit_clicked();
    let popover = usage
        .open_details
        .borrow()
        .as_ref()
        .unwrap()
        .popover
        .upgrade()
        .unwrap();
    assert!(popover.is_visible());
    report.error = Some(LOGIN_REQUIRED.into());
    usage.update("", "Local", Some(vec![report.clone()]));
    assert!(!popover.is_visible());
    assert!(!slide.child().unwrap().is::<gtk::Button>());
    assert!(!card.borrow().as_ref().unwrap().meters.is_empty());
    report.error = None;
    usage.update("", "Local", Some(vec![report]));
    assert!(slide.child().unwrap().is::<gtk::Button>());
    window.destroy();
}

#[gtk::test]
fn late_remote_login_error_shows_only_a_static_warning() {
    adw::init().unwrap();
    let usage = Usage::new(vec!["codex".into()]);
    let mut report: Report = serde_json::from_value(serde_json::json!({
        "provider":"codex", "profile_key":"profile", "account_key":"one",
        "account_label":"local@example.invalid", "active_sessions":1, "checking":false,
        "windows":[{"key":"weekly","label":"7d","percent":25.0}]
    }))
    .unwrap();
    usage.update("", "Local", Some(vec![report.clone()]));
    usage.select("studio");
    report.error = Some(LOGIN_REQUIRED.into());
    report.account_key = Some("two".into());
    report.account_label = Some("remote@example.invalid".into());
    report.windows.clear();
    usage.update("studio", "Studio", Some(vec![report]));
    let (_, slide, card) = usage
        .providers
        .iter()
        .find(|p| p.0 == Provider::Codex)
        .unwrap();
    {
        let binding = card.borrow();
        let card = binding.as_ref().unwrap();
        assert_eq!(card.source.borrow().endpoint, "studio");
        assert!(card.login.is_visible());
        assert!(!card.error.is_visible());
        assert!(!card.meters.view.is_visible());
        assert!(!slide.child().unwrap().is::<gtk::Button>());
        assert!(
            usage
                .preview_details(Provider::Codex, crate::usage_resets::Sample::Offer)
                .is_none()
        );
    }
    usage.select("");
    let binding = card.borrow();
    let card = binding.as_ref().unwrap();
    assert_eq!(card.source.borrow().endpoint, "");
    assert!(!card.login.is_visible() && !card.error.is_visible());
    assert!(slide.child().unwrap().is::<gtk::Button>());
    assert!(!card.meters.is_empty());
}
