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

struct Prepared {
    stage: Staged,
    plan: Plan,
}

impl Prepared {
    fn download(release: &Release) -> Result<Self> {
        let staged = upgrade::stage_for_app(release)?;
        let plan = upgrade::plan(&staged)?;
        Ok(Self {
            stage: staged,
            plan,
        })
    }

    fn apply(self) -> Result<PathBuf> {
        let current = upgrade::plan(&self.stage)?;
        anyhow::ensure!(
            serde_json::to_value(&self.plan)? == serde_json::to_value(current)?,
            "Sessions changed after confirmation. Review the upgrade again."
        );
        upgrade::launch(&self.stage, &self.plan)
    }
}

pub(super) struct VersionRow {
    pub check: gtk::Button,
    pub feedback: gtk::Stack,
    pub upgrade: gtk::Button,
    available: gtk::Label,
    actions: gtk::Stack,
}

impl VersionRow {
    pub fn set_release(&self, version: Option<&str>) {
        if let Some(version) = version {
            self.available.set_label(&format!("{version} is available"));
            self.actions.set_visible_child_name("upgrade");
        } else {
            self.actions.set_visible_child_name("check");
        }
    }
}

/// Keep both actions in one fixed-height row and crossfade the whole suffix.
/// A new check cancels the previous success timeout, including in the preview.
pub(super) fn version_row(group: &adw::PreferencesGroup) -> VersionRow {
    let version = adw::ActionRow::builder()
        .title(jam_core::RELEASE_VERSION)
        .css_classes(["jam-settings-update"])
        .build();
    let check = gtk::Button::with_label("Check for Updates…");
    check.set_valign(gtk::Align::Center);
    let inline = gtk::Stack::builder()
        .transition_type(gtk::StackTransitionType::Crossfade)
        .transition_duration(180)
        .hhomogeneous(true)
        .vhomogeneous(true)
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
    controls.set_halign(gtk::Align::End);
    let upgrade = gtk::Button::with_label("Upgrade…");
    upgrade.set_valign(gtk::Align::Center);
    let available = gtk::Label::new(None);
    available.add_css_class("dim-label");
    let offer = gtk::Box::new(Orientation::Horizontal, 6);
    offer.set_halign(gtk::Align::End);
    offer.append(&available);
    offer.append(&upgrade);
    let actions = gtk::Stack::builder()
        .transition_type(gtk::StackTransitionType::Crossfade)
        .transition_duration(180)
        .build();
    actions.add_named(&controls, Some("check"));
    actions.add_named(&offer, Some("upgrade"));
    version.add_suffix(&actions);
    group.add(&version);
    let timer: Rc<Cell<Option<glib::SourceId>>> = Rc::default();
    inline.connect_visible_child_name_notify(move |stack| {
        if let Some(timer) = timer.take() {
            timer.remove();
        }
        if stack.visible_child_name().as_deref() == Some("current") {
            timer.set(Some(glib::timeout_add_local_once(
                Duration::from_secs(3),
                glib::clone!(
                    #[weak]
                    stack,
                    #[strong]
                    timer,
                    move || {
                        timer.take();
                        stack.set_visible_child_name("idle");
                    }
                ),
            )));
        }
    });
    VersionRow {
        check,
        feedback: inline,
        upgrade,
        available,
        actions,
    }
}

pub(super) fn upgrade_spinner() -> gtk::Spinner {
    gtk::Spinner::builder()
        .spinning(true)
        .halign(gtk::Align::Center)
        .valign(gtk::Align::Center)
        .vexpand(true)
        .width_request(24)
        .height_request(24)
        .build()
}

struct Settings {
    row: VersionRow,
    status: gtk::Label,
    recover: gtk::Button,
    error: gtk::Expander,
}

pub struct Updates {
    pub view: gtk::Box,
    chip: gtk::Button,
    options: gtk::MenuButton,
    managed: bool,
    automatic: Cell<bool>,
    checking: Cell<bool>,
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

pub(super) const FAILED_TITLE: &str = "Failed to upgrade";

fn failure_message(error: &str) -> &str {
    let message = error.trim();
    if message.contains("Downloaded asset checksum differs from signed manifest")
        || message.contains("Downloaded asset size differs from signed manifest")
    {
        "The downloaded update doesn’t match the signed release."
    } else if message.contains("Release signature verification failed") {
        "Jam couldn’t verify the update’s signature."
    } else if message.contains("http status: 503") {
        "The update server is temporarily unavailable. Try again later."
    } else if message.contains("No space left on device") {
        "There isn’t enough disk space for the update. Free up some space and try again."
    } else if message.is_empty() {
        "The updater stopped without reporting an error."
    } else {
        message
    }
}

pub(super) fn failure_body(error: &str) -> gtk::Label {
    let message = failure_message(error);
    let label = text(message);
    label.set_wrap_mode(gtk::pango::WrapMode::WordChar);
    label.set_max_width_chars(55);
    label.set_selectable(true);
    if message != error.trim() {
        label.set_tooltip_text(Some(error));
    }
    label
}

fn failed(dialog: &adw::Dialog, body: &gtk::Box, button: &gtk::Button, error: &str) {
    dialog.set_title(FAILED_TITLE);
    let scroll = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .propagate_natural_height(true)
        .max_content_height(260)
        .child(&failure_body(error))
        .build();
    body.append(&scroll);
    button.set_label("Retry");
    button.set_sensitive(true);
}

pub(super) const READY_TITLE: &str = "Upgrade finished";
pub(super) const STAGING_TITLE: &str = "Downloading and verifying the update…";
pub(super) const APPLYING_TITLE: &str = "Installing the update and restarting Jam…";

pub(super) fn completed(version: &str) -> String {
    format!("Upgraded to {version}")
}

pub(super) fn consent<'a>(
    body: &gtk::Box,
    targets: impl IntoIterator<Item = (&'a str, usize)>,
    offline: &[String],
) {
    body.append(&text(
        "Jam needs to restart to finish the upgrade. All work is preserved.",
    ));
    let grid = gtk::Grid::builder()
        .row_spacing(6)
        .column_spacing(24)
        .margin_top(6)
        .build();
    for (row, (name, count)) in targets.into_iter().enumerate() {
        let machine = text(name);
        machine.set_max_width_chars(28);
        machine.set_wrap_mode(gtk::pango::WrapMode::WordChar);
        machine.add_css_class("dim-label");
        let sessions = text(&format!(
            "{count} session{}",
            if count == 1 { "" } else { "s" }
        ));
        sessions.set_tooltip_text(Some("Running shell jobs may stop when Jam restarts."));
        grid.attach(&machine, 0, row as i32, 1, 1);
        grid.attach(&sessions, 1, row as i32, 1, 1);
    }
    if grid.first_child().is_some() {
        body.append(&grid);
    }
    if !offline.is_empty() {
        body.append(&text(&format!(
            "Offline machines require separate confirmation: {}",
            offline.join(", ")
        )));
    }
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
            move |_| this.prepare()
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
                u.watch(PathBuf::from(journal), false);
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
                        let message = if release.is_some() {
                            String::new()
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
            let row = &rows.row;
            if self.checking.get() {
                row.feedback.set_visible_child_name("checking");
            } else if row.feedback.visible_child_name().as_deref() == Some("checking") {
                row.feedback.set_visible_child_name("idle");
            }
            row.set_release(release.as_ref().map(|r| r.version.as_str()));
            row.check.set_sensitive(!self.checking.get());
            row.upgrade.set_sensitive(
                self.managed && !self.checking.get() && self.dialog.borrow().is_none(),
            );
            let message = self.message.borrow();
            rows.status.set_label(&message);
            rows.status.set_visible(!message.is_empty());
            rows.recover.set_visible(self.recovery.borrow().is_some());
            show_error(&rows.error, &self.error.borrow());
        }
    }
    pub fn settings(self: &Rc<Self>, group: &adw::PreferencesGroup, dialog: &adw::Dialog) {
        let row = version_row(group);
        let status = text("");
        let recover = gtk::Button::with_label("Recover Interrupted Upgrade…");
        let error = details();
        group.add(&status);
        group.add(&error);
        group.add(&recover);
        row.check.connect_clicked(glib::clone!(
            #[weak(rename_to=u)]
            self,
            #[weak(rename_to=inline)]
            row.feedback,
            move |_| u.check_for(Some(inline.clone()), true)
        ));
        row.upgrade.connect_clicked(glib::clone!(
            #[weak(rename_to=u)]
            self,
            #[weak]
            dialog,
            move |_| {
                // Let Settings finish dismissing before presenting from the main window.
                dialog.connect_closed(glib::clone!(
                    #[weak]
                    u,
                    move |_| u.prepare()
                ));
                dialog.close();
            }
        ));
        recover.connect_clicked(glib::clone!(
            #[weak(rename_to=u)]
            self,
            move |b| u.recovery_dialog(b.upcast_ref())
        ));
        dialog.connect_closed(glib::clone!(
            #[weak(rename_to=u)]
            self,
            move |_| {
                u.settings.take();
            }
        ));
        self.settings.replace(Some(Settings {
            row,
            status,
            recover,
            error,
        }));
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
    fn prepare(self: &Rc<Self>) {
        if !self.managed || self.release.borrow().is_none() {
            return;
        }
        let Some((dialog, body, confirm)) =
            self.sheet(STAGING_TITLE, "Upgrade and Restart", self.chip.upcast_ref())
        else {
            return;
        };
        let prepared = Rc::new(RefCell::new(None::<Prepared>));
        let stage = glib::clone!(
            #[weak(rename_to=u)]
            self,
            #[weak]
            dialog,
            #[weak]
            body,
            #[weak]
            confirm,
            #[strong]
            prepared,
            move || {
                let Some(release) = u.release.borrow().clone() else {
                    return;
                };
                confirm.set_sensitive(false);
                confirm.set_label("Upgrade and Restart");
                dialog.set_title(STAGING_TITLE);
                while let Some(child) = body.first_child() {
                    body.remove(&child);
                }
                let spinner = upgrade_spinner();
                body.append(&spinner);
                glib::spawn_future_local(glib::clone!(
                    #[strong]
                    prepared,
                    async move {
                        let result =
                            gio::spawn_blocking(move || Prepared::download(&release)).await;
                        if u.dialog.borrow().as_ref() != Some(&dialog) || !dialog.is_mapped() {
                            return;
                        }
                        body.remove(&spinner);
                        match result {
                            Ok(Ok(update)) => {
                                dialog.set_title(READY_TITLE);
                                let plan = &update.plan;
                                consent(
                                    &body,
                                    plan.targets
                                        .iter()
                                        .map(|t| (t.name.as_str(), t.panes.len())),
                                    &plan.offline,
                                );
                                prepared.replace(Some(update));
                                confirm.set_sensitive(true);
                            }
                            Ok(Err(e)) if e.is::<jam_core::server_control::OwnershipConflict>() => {
                                dialog.close();
                                if let Some(d) = u.desktop.borrow().upgrade() {
                                    d.sidebar.local_takeover(&d);
                                }
                            }
                            Ok(Err(e)) => failed(&dialog, &body, &confirm, &format!("{e:#}")),
                            Err(_) => {
                                failed(&dialog, &body, &confirm, "Update preparation stopped.")
                            }
                        }
                    }
                ));
            }
        );
        stage();
        confirm.connect_clicked(glib::clone!(
            #[weak(rename_to=u)]
            self,
            #[weak]
            dialog,
            #[weak]
            body,
            move |button| {
                let Some(update) = prepared.take() else {
                    stage();
                    return;
                };
                button.set_sensitive(false);
                dialog.set_can_close(false);
                dialog.set_title(APPLYING_TITLE);
                while let Some(child) = body.first_child() {
                    body.remove(&child);
                }
                let spinner = upgrade_spinner();
                body.append(&spinner);
                glib::spawn_future_local(glib::clone!(
                    #[strong]
                    button,
                    async move {
                        let restarting = update.plan.local_running;
                        let launched = gio::spawn_blocking(move || update.apply()).await;
                        dialog.set_can_close(true);
                        body.remove(&spinner);
                        match launched {
                            Ok(Ok(journal)) => {
                                dialog.close();
                                u.launched(&journal, restarting);
                            }
                            Ok(Err(e)) => failed(&dialog, &body, &button, &format!("{e:#}")),
                            Err(_) => {
                                failed(&dialog, &body, &button, "Could not start the upgrade.")
                            }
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
                                u.launched(&path, false);
                            }
                            Ok(Err(e)) => dialog.set_title(&e.to_string()),
                            Err(_) => dialog.set_title("Could not start recovery"),
                        }
                    }
                ));
            }
        ));
    }
    fn launched(self: &Rc<Self>, path: &Path, restarting: bool) {
        if restarting && let Some(desktop) = self.desktop.borrow().upgrade() {
            desktop.session.set_local_server_restarting(true);
        }
        if let Err(e) = path
            .to_str()
            .context("Invalid journal path")
            .and_then(|p| save_preference("last-desktop-upgrade", p))
        {
            self.error.replace(e.to_string());
        }
        self.watch(path.to_owned(), restarting);
    }
    fn watch(self: &Rc<Self>, path: PathBuf, restarting: bool) {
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
                let Some(desktop) = u.desktop.borrow().upgrade() else {
                    break;
                };
                if u.recovery
                    .borrow()
                    .as_ref()
                    .is_some_and(|p| p.journal == path)
                {
                    break;
                }
                let copy = path.clone();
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
                                move || u.watch(path.clone(), false)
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
                            .update(&completed(version), Some(version));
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
                        let mut message = FAILED_TITLE.to_owned();
                        if let Some(detail) = status["error"].as_str() {
                            message.push('\n');
                            message.push_str(failure_message(detail));
                        }
                        desktop.error(&message);
                    }
                    _ => continue,
                }
                let _ = save_preference("last-desktop-upgrade", "");
                u.refresh();
                break;
            }
            if restarting
                && let Some(desktop) = weak.upgrade().and_then(|u| u.desktop.borrow().upgrade())
            {
                desktop.session.set_local_server_restarting(false);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn upgrade_diagnostics_preserve_unknown_failures() {
        let diagnostic = "archive: could not read local metadata";
        assert_eq!(failure_message(diagnostic), diagnostic);
        assert!(failure_message("download: http status: 503").contains("temporarily unavailable"));
        assert!(
            failure_message("Downloaded asset checksum differs from signed manifest")
                .contains("signed release")
        );
        assert_eq!(completed("0.0.19"), "Upgraded to 0.0.19");
    }

    #[gtk::test]
    fn version_and_button_stay_in_one_row() {
        adw::init().unwrap();
        let group = adw::PreferencesGroup::new();
        let version = version_row(&group);
        let button = &version.check;
        let status = &version.feedback;
        let row = button
            .ancestor(adw::ActionRow::static_type())
            .and_downcast::<adw::ActionRow>()
            .unwrap();
        assert_eq!(row.title(), jam_core::RELEASE_VERSION);
        assert_eq!(status.next_sibling().as_ref(), Some(button.upcast_ref()));
        let size = || {
            (
                row.measure(Orientation::Vertical, 550).1,
                status.measure(Orientation::Horizontal, -1).1,
            )
        };
        let initial = size();
        for name in ["checking", "current", "checking", "idle"] {
            status.set_visible_child_name(name);
            assert_eq!(size(), initial);
        }
        version.set_release(Some("0.0.5"));
        assert_eq!(
            version.actions.visible_child_name().as_deref(),
            Some("upgrade")
        );
        assert_eq!(version.available.label(), "0.0.5 is available");
        assert!(version.upgrade.is_ancestor(&row));
        assert_eq!(size(), initial);
        version.set_release(None);
        assert_eq!(
            version.actions.visible_child_name().as_deref(),
            Some("check")
        );
        assert_eq!(size(), initial);
    }
}
