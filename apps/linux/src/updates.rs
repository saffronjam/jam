use crate::{usage::text, window::Desktop};
use adw::prelude::*;
use anyhow::{Context, Result};
use gtk::{Orientation, gio, glib};
use jam_core::upgrade::{self, Plan, Release, Staged, crash_recovery};
use std::{
    cell::{Cell, RefCell},
    path::{Path, PathBuf},
    rc::{Rc, Weak},
    time::Duration,
};

enum Prepared {
    Installation(Staged, Plan),
    Image(upgrade::appimage::Update),
}

impl Prepared {
    fn download(release: &Release) -> Result<Self> {
        if upgrade::appimage::current().is_some() {
            return Ok(Self::Image(upgrade::appimage::Update::download(release)?));
        }
        let staged = upgrade::stage_for_app(release)?;
        let plan = upgrade::plan(&staged)?;
        Ok(Self::Installation(staged, plan))
    }

    fn apply(self) -> Result<Option<PathBuf>> {
        match self {
            Self::Image(update) => {
                update.apply(true)?;
                Ok(None)
            }
            Self::Installation(stage, approved) => {
                let current = upgrade::plan(&stage)?;
                anyhow::ensure!(
                    serde_json::to_value(&approved)? == serde_json::to_value(current)?,
                    "Sessions changed after confirmation. Review the upgrade again."
                );
                Ok(Some(upgrade::launch(&stage, &approved)?))
            }
        }
    }
}

struct Settings {
    feedback: glib::WeakRef<gtk::Stack>,
    release_row: glib::WeakRef<gtk::Box>,
    status: glib::WeakRef<gtk::Label>,
    check: glib::WeakRef<gtk::Button>,
    upgrade: glib::WeakRef<gtk::Button>,
    recover: glib::WeakRef<gtk::Button>,
    error: glib::WeakRef<gtk::Expander>,
}

pub struct Updates {
    pub view: gtk::Box,
    chip: gtk::Button,
    options: gtk::MenuButton,
    managed: bool,
    automatic: Cell<bool>,
    checking: Cell<bool>,
    check_generation: Cell<u64>,
    release: RefCell<Option<Release>>,
    required: RefCell<std::collections::BTreeMap<String, String>>,
    skipped: RefCell<String>,
    message: RefCell<String>,
    error: RefCell<String>,
    recovery: RefCell<Option<crash_recovery::Pending>>,
    dialog: RefCell<Option<adw::Dialog>>,
    settings: RefCell<Option<Settings>>,
    desktop: RefCell<Weak<Desktop>>,
}

pub(super) fn read_preference(name: &str) -> String {
    std::fs::read_to_string(jam_core::state_dir().join(name)).unwrap_or_default()
}
pub(super) fn save_preference(name: &str, value: &str) -> Result<()> {
    use std::io::Write;
    let state = jam_core::state_dir();
    jam_core::server::private_dir(&state)?;
    let mut f = tempfile::NamedTempFile::new_in(&state)?;
    f.write_all(value.as_bytes())?;
    f.as_file().sync_all()?;
    f.persist(state.join(name))?;
    Ok(())
}
fn details() -> gtk::Expander {
    let details = gtk::Expander::new(Some("Details"));
    details.set_halign(gtk::Align::Start);
    details.set_visible(false);
    details
}
fn show_error(details: &gtk::Expander, error: &str) {
    if !error.is_empty() {
        details.set_child(Some(&text(error)));
    }
    details.set_visible(!error.is_empty());
}

impl Updates {
    pub fn new() -> Rc<Self> {
        let view = gtk::Box::new(Orientation::Horizontal, 0);
        view.add_css_class("jam-upgrade-chip");
        let chip = gtk::Button::with_label("Upgrade available");
        let options = gtk::MenuButton::builder()
            .icon_name("pan-down-symbolic")
            .tooltip_text("Upgrade options")
            .build();
        options.update_property(&[gtk::accessible::Property::Label("Upgrade options")]);
        let popover = gtk::Popover::builder()
            .accessible_role(gtk::AccessibleRole::Menu)
            .build();
        let skip = crate::menu::option_button("Skip This Version");
        popover.set_child(Some(&skip));
        options.set_popover(Some(&popover));
        view.append(&chip);
        view.append(&options);
        view.set_visible(false);
        let this = Rc::new(Self {
            view,
            chip,
            options,
            managed: upgrade::appimage::current().is_some()
                || upgrade::managed_installation().is_ok(),
            automatic: Cell::new(true),
            checking: Default::default(),
            check_generation: Default::default(),
            release: Default::default(),
            required: Default::default(),
            skipped: RefCell::new(read_preference("skipped-upgrade-version")),
            message: Default::default(),
            error: Default::default(),
            recovery: Default::default(),
            dialog: Default::default(),
            settings: Default::default(),
            desktop: Default::default(),
        });
        this.chip.connect_clicked(glib::clone!(
            #[weak]
            this,
            move |b| this.prepare(b.upcast_ref())
        ));
        skip.connect_clicked(glib::clone!(
            #[weak]
            this,
            #[weak]
            popover,
            move |_| {
                popover.popdown();
                if let Some(release) = this.release.borrow().as_ref() {
                    match save_preference("skipped-upgrade-version", &release.version) {
                        Ok(()) => {
                            this.skipped.replace(release.version.clone());
                        }
                        Err(e) => {
                            this.error.replace(e.to_string());
                            if let Some(desktop) = this.desktop.borrow().upgrade() {
                                desktop.error(&e.to_string());
                            }
                        }
                    }
                }
                this.refresh();
            }
        ));
        this
    }
    pub fn connect(self: &Rc<Self>, desktop: &Rc<Desktop>, automatic: bool) {
        self.desktop.replace(Rc::downgrade(desktop));
        self.automatic.set(automatic);
        self.refresh();
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let Some(u) = weak.upgrade() else { return };
            let pending = gio::spawn_blocking(crash_recovery::pending).await;
            if let Ok(Ok(list)) = pending
                && let Some(p) = list.into_iter().next()
            {
                u.recovery.replace(Some(p));
                if let Some(desktop) = u.desktop.borrow().upgrade() {
                    desktop.notifications.recovery(glib::clone!(
                        #[weak]
                        u,
                        #[weak]
                        desktop,
                        move || u.recovery_dialog(desktop.view.upcast_ref())
                    ));
                }
                u.refresh();
            }
            let journal = read_preference("last-desktop-upgrade");
            if !journal.is_empty() {
                u.watch(PathBuf::from(journal));
            }
            if u.automatic.get() && u.managed {
                u.check_for(None, false);
            }
            drop(u);
            loop {
                glib::timeout_future(Duration::from_secs(6 * 3600)).await;
                let Some(u) = weak.upgrade() else { break };
                if u.automatic.get() && u.managed {
                    u.check_for(None, false);
                }
            }
        });
    }
    pub fn configure(self: &Rc<Self>, automatic: bool) {
        if !self.automatic.replace(automatic) && automatic && self.managed {
            self.check_for(None, false);
        }
    }
    pub fn require(self: &Rc<Self>, endpoint: &str, version: Option<&str>) {
        let mut all = self.required.borrow_mut();
        match version {
            Some(v) if all.get(endpoint).is_none_or(|old| old != v) => {
                all.insert(endpoint.to_owned(), v.to_owned());
            }
            None => {
                all.remove(endpoint);
                return;
            }
            _ => return,
        }
        drop(all);
        self.check();
    }
    fn compatible(&self, version: &str) -> bool {
        self.required
            .borrow()
            .values()
            .all(|v| jam_core::release_version::require_client_at_least(Some(v), version).is_ok())
    }
    pub fn check(self: &Rc<Self>) {
        self.check_for(None, true);
    }
    fn check_for(self: &Rc<Self>, inline: Option<gtk::Stack>, manual: bool) {
        if self.checking.replace(true) {
            return;
        }
        let generation = self.check_generation.get().wrapping_add(1);
        self.check_generation.set(generation);
        self.error.take();
        self.refresh();
        glib::spawn_future_local(glib::clone!(
            #[weak(rename_to=u)]
            self,
            async move {
                let result = gio::spawn_blocking(upgrade::check).await;
                u.checking.set(false);
                let notify = manual && inline.is_none();
                match result {
                    Ok(Ok(found)) => {
                        let release = found.release.filter(|r| u.compatible(&r.version));
                        let message = if let Some(r) = &release {
                            format!("Jam {} is available", r.version)
                        } else if let Some(v) = u.required.borrow().values().find(|v| {
                            jam_core::release_version::require_client_at_least(
                                Some(v),
                                jam_core::RELEASE_VERSION,
                            )
                            .is_err()
                        }) {
                            let message = format!(
                                "This machine requires Jam {v}. Currently no matching published update is available."
                            );
                            if notify && let Some(desktop) = u.desktop.borrow().upgrade() {
                                desktop.error(&message);
                            }
                            message
                        } else {
                            if notify
                                && u.managed
                                && let Some(desktop) = u.desktop.borrow().upgrade()
                            {
                                desktop.notifications.update(
                                    &format!("{} is up to date.", jam_core::RELEASE_VERSION),
                                    None,
                                );
                            }
                            if let Some(inline) = inline {
                                inline.set_visible_child_name("current");
                                glib::timeout_add_local_once(
                                    Duration::from_secs(3),
                                    glib::clone!(
                                        #[weak]
                                        u,
                                        #[weak]
                                        inline,
                                        move || {
                                            if u.check_generation.get() == generation {
                                                inline.set_visible_child_name("idle");
                                            }
                                        }
                                    ),
                                );
                            }
                            String::new()
                        };
                        u.release.replace(release);
                        u.message.replace(message);
                    }
                    Ok(Err(e)) => {
                        u.release.take();
                        u.error.replace(format!("{e:#}"));
                        if notify && let Some(desktop) = u.desktop.borrow().upgrade() {
                            desktop.error(&format!("Could not check for updates.\n{e:#}"));
                        }
                        u.message.replace("Could not check for updates.".into());
                    }
                    Err(_) => {
                        u.message.replace("Update check stopped.".into());
                    }
                }
                u.refresh();
            }
        ));
    }
    fn refresh(&self) {
        let release = self.release.borrow();
        let show = self.managed
            && self.dialog.borrow().is_none()
            && release.as_ref().is_some_and(|r| {
                self.skipped.borrow().as_str() != r.version || !self.required.borrow().is_empty()
            });
        self.chip.set_visible(show);
        self.options.set_visible(show);
        self.view.set_visible(show);
        if let Some(rows) = self.settings.borrow().as_ref() {
            if let Some(feedback) = rows.feedback.upgrade() {
                if self.checking.get() {
                    feedback.set_visible_child_name("checking");
                } else if feedback.visible_child_name().as_deref() == Some("checking") {
                    feedback.set_visible_child_name("idle");
                }
            }
            if let Some(label) = rows.status.upgrade() {
                label.set_label(&self.message.borrow());
            }
            if let Some(row) = rows.release_row.upgrade() {
                row.set_visible(release.is_some() || !self.message.borrow().is_empty());
            }
            if let Some(b) = rows.check.upgrade() {
                b.set_sensitive(!self.checking.get());
            }
            if let Some(b) = rows.upgrade.upgrade() {
                b.set_visible(release.is_some());
                b.set_sensitive(
                    self.managed && !self.checking.get() && self.dialog.borrow().is_none(),
                );
            }
            if let Some(b) = rows.recover.upgrade() {
                b.set_visible(self.recovery.borrow().is_some());
            }
            if let Some(e) = rows.error.upgrade() {
                show_error(&e, &self.error.borrow());
            }
        }
    }
    pub fn settings(self: &Rc<Self>, group: &adw::PreferencesGroup) {
        let version = adw::ActionRow::builder()
            .title(format!("Jam {}", jam_core::RELEASE_VERSION))
            .build();
        let check = gtk::Button::with_label("Check for Updates…");
        check.set_valign(gtk::Align::Center);
        let inline = gtk::Stack::builder()
            .transition_type(gtk::StackTransitionType::Crossfade)
            .transition_duration(140)
            .valign(gtk::Align::Center)
            .build();
        let spinner = gtk::Spinner::builder()
            .spinning(true)
            .halign(gtk::Align::End)
            .build();
        let current = gtk::Label::new(Some("Up to date"));
        current.add_css_class("dim-label");
        inline.add_named(&gtk::Box::new(Orientation::Horizontal, 0), Some("idle"));
        inline.add_named(&spinner, Some("checking"));
        inline.add_named(&current, Some("current"));
        let controls = gtk::Box::new(Orientation::Horizontal, 6);
        controls.append(&inline);
        controls.append(&check);
        version.add_suffix(&controls);
        group.add(&version);
        let status = text("");
        let upgrade = gtk::Button::with_label("Upgrade…");
        let recover = gtk::Button::with_label("Recover Interrupted Upgrade…");
        let error = details();
        let row = gtk::Box::new(Orientation::Horizontal, 6);
        status.set_hexpand(true);
        row.append(&status);
        row.append(&upgrade);
        group.add(&row);
        group.add(&error);
        group.add(&recover);
        self.settings.replace(Some(Settings {
            feedback: inline.downgrade(),
            release_row: row.downgrade(),
            status: status.downgrade(),
            upgrade: upgrade.downgrade(),
            recover: recover.downgrade(),
            error: error.downgrade(),
            check: check.downgrade(),
        }));
        check.connect_clicked(glib::clone!(
            #[weak(rename_to=u)]
            self,
            #[weak]
            inline,
            move |_| u.check_for(Some(inline.clone()), true)
        ));
        upgrade.connect_clicked(glib::clone!(
            #[weak(rename_to=u)]
            self,
            move |b| u.prepare(b.upcast_ref())
        ));
        recover.connect_clicked(glib::clone!(
            #[weak(rename_to=u)]
            self,
            move |b| u.recovery_dialog(b.upcast_ref())
        ));
        self.refresh();
    }
    fn sheet(
        self: &Rc<Self>,
        title: &str,
        action: &str,
        parent: &gtk::Widget,
    ) -> Option<(adw::Dialog, gtk::Box, gtk::Button)> {
        if let Some(d) = self.dialog.borrow().as_ref() {
            d.present(Some(parent));
            return None;
        }
        let d = adw::Dialog::builder()
            .title(title)
            .content_width(500)
            .build();
        let view = adw::ToolbarView::new();
        let header = adw::HeaderBar::new();
        header.set_show_end_title_buttons(false);
        header.set_show_start_title_buttons(false);
        view.add_top_bar(&header);
        let box_ = gtk::Box::new(Orientation::Vertical, 12);
        for setter in [
            gtk::Box::set_margin_start,
            gtk::Box::set_margin_end,
            gtk::Box::set_margin_top,
            gtk::Box::set_margin_bottom,
        ] {
            setter(&box_, 18);
        }
        let body = gtk::Box::new(Orientation::Vertical, 6);
        box_.append(&body);
        let buttons = gtk::Box::new(Orientation::Horizontal, 8);
        buttons.set_halign(gtk::Align::End);
        let cancel = gtk::Button::with_label("Cancel");
        d.bind_property("can-close", &cancel, "sensitive")
            .sync_create()
            .build();
        let confirm = gtk::Button::with_label(action);
        confirm.add_css_class("suggested-action");
        buttons.append(&cancel);
        buttons.append(&confirm);
        box_.append(&buttons);
        view.set_content(Some(&box_));
        d.set_child(Some(&view));
        cancel.connect_clicked(glib::clone!(
            #[weak]
            d,
            move |_| {
                if d.can_close() {
                    d.close();
                }
            }
        ));
        d.connect_closed(glib::clone!(
            #[weak(rename_to=u)]
            self,
            move |_| {
                u.dialog.take();
                u.refresh();
            }
        ));
        self.dialog.replace(Some(d.clone()));
        self.refresh();
        d.present(Some(parent));
        Some((d, body, confirm))
    }
    fn prepare(self: &Rc<Self>, parent: &gtk::Widget) {
        let Some(release) = self.release.borrow().clone().filter(|_| self.managed) else {
            return;
        };
        let Some((dialog, body, confirm)) = self.sheet(
            "Downloading and verifying the update…",
            "Upgrade and Restart",
            parent,
        ) else {
            return;
        };
        confirm.set_sensitive(false);
        let spinner = gtk::Spinner::builder()
            .spinning(true)
            .halign(gtk::Align::Center)
            .build();
        body.append(&spinner);
        let error = details();
        body.append(&error);
        let prepared = Rc::new(RefCell::new(None::<Prepared>));
        glib::spawn_future_local(glib::clone!(
            #[weak(rename_to=u)]
            self,
            #[weak]
            dialog,
            #[weak]
            body,
            #[weak]
            spinner,
            #[weak]
            error,
            #[weak]
            confirm,
            #[strong]
            prepared,
            async move {
                let version = release.version.clone();
                let result = gio::spawn_blocking(move || Prepared::download(&release)).await;
                if u.dialog.borrow().as_ref() != Some(&dialog) || !dialog.is_mapped() {
                    return;
                }
                spinner.set_visible(false);
                match result {
                    Ok(Ok(update)) => {
                        dialog.set_title(&format!("Jam {version}"));
                        if let Prepared::Installation(_, plan) = &update {
                            body.append(&text("Jam will restart. Running shell jobs may stop. Workspace layouts and saved agent conversations will be preserved."));
                            for t in &plan.targets {
                                let n = t.panes.len();
                                body.append(&text(&format!(
                                    "{} · {n} running terminal{}",
                                    t.name,
                                    if n == 1 { "" } else { "s" }
                                )));
                            }
                            if !plan.offline.is_empty() {
                                body.append(&text(&format!(
                                    "Offline machines require separate confirmation: {}",
                                    plan.offline.join(", ")
                                )));
                            }
                        } else {
                            body.append(&text(
                                "Restart Jam to use the update. Running terminals stay open.",
                            ));
                        }
                        prepared.replace(Some(update));
                        confirm.set_sensitive(true);
                    }
                    Ok(Err(e)) if e.is::<jam_core::server_control::OwnershipConflict>() => {
                        dialog.close();
                        if let Some(d) = u.desktop.borrow().upgrade() {
                            d.sidebar.local_takeover(&d);
                        }
                    }
                    Ok(Err(e)) => {
                        if let Some(desktop) = u.desktop.borrow().upgrade() {
                            dialog.close();
                            desktop.error(&format!("Could not prepare the upgrade: {e:#}"));
                        } else {
                            dialog.set_title("Could not prepare the upgrade");
                            show_error(&error, &format!("{e:#}"));
                        }
                    }
                    Err(_) => dialog.set_title("Update preparation stopped"),
                }
            }
        ));
        confirm.connect_clicked(glib::clone!(
            #[weak(rename_to=u)]
            self,
            #[weak]
            dialog,
            #[weak]
            error,
            #[weak]
            body,
            #[weak]
            spinner,
            move |b| {
                let Some(update) = prepared.take() else {
                    return;
                };
                b.set_sensitive(false);
                dialog.set_can_close(false);
                dialog.set_title("Installing the update and restarting Jam…");
                for child in std::iter::successors(body.first_child(), |c| c.next_sibling()) {
                    child.set_visible(child == *spinner.upcast_ref::<gtk::Widget>());
                }
                glib::spawn_future_local(glib::clone!(
                    #[weak]
                    u,
                    #[weak]
                    dialog,
                    #[weak]
                    error,
                    #[weak]
                    spinner,
                    async move {
                        let launched = gio::spawn_blocking(move || update.apply()).await;
                        dialog.set_can_close(true);
                        spinner.set_visible(false);
                        match launched {
                            Ok(Ok(journal)) => {
                                dialog.close();
                                if let Some(path) = journal {
                                    u.launched(&path);
                                } else if let Some(app) = gio::Application::default() {
                                    app.quit();
                                }
                            }
                            Ok(Err(e)) => {
                                dialog.set_title(&e.to_string());
                                show_error(&error, &format!("{e:#}"));
                            }
                            Err(_) => dialog.set_title("Could not start upgrade"),
                        }
                    }
                ));
            }
        ));
    }
    fn recovery_dialog(self: &Rc<Self>, parent: &gtk::Widget) {
        let Some(pending) = self.recovery.borrow().clone() else {
            return;
        };
        let Some((dialog, body, confirm)) =
            self.sheet("Recover Interrupted Upgrade", "Recover", parent)
        else {
            return;
        };
        body.append(&text(&format!(
            "Verify and repair the interrupted upgrade to Jam {} on this machine. Jam may relaunch. Responding servers keep running, and saved workspaces and conversations are preserved.",
            pending.version
        )));
        if let Some(reason) = pending.error.as_deref().filter(|s| !s.is_empty()) {
            body.append(&text(reason));
        }
        confirm.connect_clicked(glib::clone!(
            #[weak(rename_to=u)]
            self,
            #[weak]
            dialog,
            move |b| {
                b.set_sensitive(false);
                let path = pending.journal.clone();
                glib::spawn_future_local(glib::clone!(
                    #[weak]
                    u,
                    #[weak]
                    dialog,
                    async move {
                        match gio::spawn_blocking(move || crash_recovery::launch_recovery(&path))
                            .await
                        {
                            Ok(Ok(path)) => {
                                u.recovery.take();
                                if let Some(desktop) = u.desktop.borrow().upgrade() {
                                    desktop.notifications.dismiss_recovery();
                                }
                                dialog.close();
                                u.refresh();
                                u.launched(&path);
                            }
                            Ok(Err(e)) => dialog.set_title(&e.to_string()),
                            Err(_) => dialog.set_title("Could not start recovery"),
                        }
                    }
                ));
            }
        ));
    }
    fn launched(self: &Rc<Self>, path: &Path) {
        if let Err(e) = path
            .to_str()
            .context("Invalid journal path")
            .and_then(|p| save_preference("last-desktop-upgrade", p))
        {
            self.error.replace(e.to_string());
        }
        self.watch(path.to_owned());
    }
    fn watch(self: &Rc<Self>, path: PathBuf) {
        if path.parent().and_then(Path::parent)
            != Some(jam_core::state_dir().join("upgrades").as_path())
        {
            return;
        }
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            loop {
                glib::timeout_future(Duration::from_millis(500)).await;
                let Some(u) = weak.upgrade() else { break };
                if u.recovery
                    .borrow()
                    .as_ref()
                    .is_some_and(|p| p.journal == path)
                {
                    break;
                }
                let copy = path.clone();
                let Some(desktop) = u.desktop.borrow().upgrade() else {
                    break;
                };
                let status = match gio::spawn_blocking(move || upgrade::status(&copy)).await {
                    Ok(Ok(status)) => status,
                    result => {
                        let error = match result {
                            Ok(Err(e)) => format!("Could not read upgrade progress.\n{e:#}"),
                            _ => "Could not read upgrade progress.".into(),
                        };
                        desktop.error_with_retry(
                            &error,
                            glib::clone!(
                                #[weak]
                                u,
                                move || u.watch(path.clone())
                            ),
                        );
                        break;
                    }
                };
                match status["phase"].as_str() {
                    Some("complete") => {
                        u.release.take();
                        u.message.take();
                        let version = status["version"]
                            .as_str()
                            .unwrap_or(jam_core::RELEASE_VERSION);
                        desktop
                            .notifications
                            .update(&format!("Jam was upgraded to {version}."), Some(version));
                    }
                    Some("complete_with_pending") => {
                        u.release.take();
                        u.message.take();
                    }
                    Some("abandoned" | "recovered") => {
                        let mut message = if status["phase"] == "recovered" {
                            "The interrupted upgrade was recovered."
                        } else {
                            "The upgrade was cancelled."
                        }
                        .to_owned();
                        if let Some(detail) = status["error"].as_str().filter(|s| !s.is_empty()) {
                            message.push(' ');
                            message.push_str(detail);
                        }
                        desktop.notifications.update(&message, None);
                    }
                    Some("failed" | "rolled_back") => {
                        let mut message = String::from("The Jam upgrade did not complete.");
                        if let Some(detail) = status["error"].as_str() {
                            message.push('\n');
                            message.push_str(detail);
                        }
                        desktop.error(&message);
                    }
                    _ => continue,
                }
                let _ = save_preference("last-desktop-upgrade", "");
                u.refresh();
                break;
            }
        });
    }
}
