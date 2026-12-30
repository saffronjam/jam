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
    current.set_xalign(1.);
    let failed = gtk::Label::new(Some("Check failed"));
    failed.add_css_class("error");
    failed.set_xalign(1.);
    inline.add_named(&gtk::Box::new(Orientation::Horizontal, 0), Some("idle"));
    inline.add_named(&spinner, Some("checking"));
    inline.add_named(&current, Some("current"));
    inline.add_named(&failed, Some("failed"));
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

pub(super) struct DownloadProgress {
    pub(super) view: gtk::Box,
    bar: gtk::ProgressBar,
    caption: gtk::Label,
    percent: Option<u8>,
    tick: Option<gtk::TickCallbackId>,
}

impl DownloadProgress {
    pub(super) fn new(percent: u8) -> Self {
        let view = gtk::Box::new(Orientation::Vertical, 8);
        let bar = gtk::ProgressBar::builder()
            .css_classes(["jam-upgrade-download"])
            .valign(gtk::Align::Center)
            .vexpand(true)
            .build();
        bar.update_property(&[gtk::accessible::Property::Label("Update download")]);
        let caption = gtk::Label::builder()
            .css_classes(["caption", "dim-label"])
            .build();
        view.append(&bar);
        view.append(&caption);
        let mut download = Self {
            view,
            bar,
            caption,
            percent: None,
            tick: None,
        };
        download.update(percent);
        download
    }

    fn update(&mut self, percent: u8) {
        let previous = self.percent.replace(percent);
        if previous == Some(percent) {
            return;
        }
        let text = if percent == 100 {
            "Verifying the update…".to_owned()
        } else {
            format!("{percent}%")
        };
        self.caption.set_label(&text);
        self.bar
            .update_property(&[gtk::accessible::Property::ValueText(&text)]);

        if let Some(tick) = self.tick.take() {
            tick.remove();
        }
        let target = f64::from(percent) / 100.;
        if !self.bar.is_mapped() || previous.is_none_or(|last| percent <= last) {
            self.bar.set_fraction(target);
            return;
        }
        // Span the 100 ms polling interval. Start from the last painted frame
        // so faster samples redirect the fill without queuing animations.
        let from = self.bar.fraction();
        self.tick = crate::motion::interpolate(
            &self.bar,
            120,
            glib::clone!(
                #[weak(rename_to=bar)]
                self.bar,
                move |p| bar.set_fraction(if p == 1. {
                    target
                } else {
                    from + (target - from) * p
                })
            ),
        );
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
}

pub struct Updates {
    pub view: gtk::Revealer,
    chip: gtk::Button,
    managed: bool,
    automatic: Cell<bool>,
    checking: Cell<bool>,
    release: RefCell<Option<Release>>,
    required: RefCell<std::collections::BTreeMap<String, String>>,
    message: RefCell<String>,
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

fn failed(
    dialog: &adw::Dialog,
    body: &gtk::Box,
    button: &gtk::Button,
    eligible: bool,
    error: &str,
) {
    dialog.set_title(FAILED_TITLE);
    body.append(&failure_body(error));
    button.set_label("Retry");
    button.set_sensitive(eligible);
}

pub(super) const READY_TITLE: &str = "Upgrade finished";
pub(super) const STAGING_TITLE: &str = "Downloading update…";
pub(super) const APPLYING_TITLE: &str = "Installing the update and restarting Jam…";

pub(super) fn applying_caption() -> gtk::Label {
    gtk::Label::builder()
        .label(APPLYING_TITLE)
        .css_classes(["dim-label"])
        .wrap(true)
        .build()
}

pub(super) const UPGRADE_BODY_WIDTH: i32 = 492;

/// Keep transfer progress centered. Plans and errors read from the leading edge.
pub(super) fn upgrade_layout() -> (gtk::Box, gtk::Label, gtk::Box, gtk::Box) {
    let (content, heading, body, buttons) = crate::removal::sheet_layout();
    content.add_css_class("jam-upgrade-sheet");
    content.set_spacing(16);
    content.set_margin_top(24);
    content.set_margin_bottom(24);
    content.set_margin_start(24);
    content.set_margin_end(24);
    content.set_width_request(UPGRADE_BODY_WIDTH);
    content.insert_child_after(
        &gtk::Separator::new(gtk::Orientation::Horizontal),
        buttons.prev_sibling().as_ref(),
    );
    heading.connect_label_notify(|label| {
        let transfer = label.label() == STAGING_TITLE;
        label.set_xalign(if transfer { 0.5 } else { 0. });
        label.set_visible(label.label() != APPLYING_TITLE);
    });
    (content, heading, body, buttons)
}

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
    let rows = targets
        .into_iter()
        .map(|(name, n)| (name, Some(n)))
        .chain(offline.iter().map(|name| (name.as_str(), None)));
    for (row, (name, count)) in rows.enumerate() {
        let machine = text(name);
        machine.set_max_width_chars(28);
        machine.set_wrap_mode(gtk::pango::WrapMode::WordChar);
        machine.add_css_class("dim-label");
        let sessions = if let Some(count) = count {
            let item = text(&format!(
                "{count} session{}",
                if count == 1 { "" } else { "s" }
            ));
            item.set_tooltip_text(Some("Running shell jobs may stop when Jam restarts."));
            item
        } else {
            text("Offline")
        };
        grid.attach(&machine, 0, row as i32, 1, 1);
        grid.attach(&sessions, 1, row as i32, 1, 1);
    }
    if grid.first_child().is_some() {
        body.append(&grid);
    }
}

pub(super) fn upgrade_chip() -> gtk::Button {
    gtk::Button::builder()
        .label("Upgrade available")
        .css_classes(["jam-upgrade-chip"])
        .valign(gtk::Align::Center)
        .focus_on_click(false)
        .build()
}

impl Updates {
    pub fn new() -> Rc<Self> {
        let chip = upgrade_chip();
        let view = gtk::Revealer::builder()
            .transition_type(gtk::RevealerTransitionType::SlideLeft)
            .transition_duration(200)
            .child(&chip)
            .build();
        let this = Rc::new(Self {
            view,
            chip,
            managed: upgrade::appimage::current().is_some()
                || upgrade::managed_installation().is_ok(),
            automatic: Cell::new(true),
            checking: Default::default(),
            release: Default::default(),
            required: Default::default(),
            message: Default::default(),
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
        self.message.take();
        self.refresh();
        glib::spawn_future_local(glib::clone!(
            #[weak(rename_to=u)]
            self,
            async move {
                let result = gio::spawn_blocking(upgrade::check)
                    .await
                    .unwrap_or_else(|_| Err(anyhow::anyhow!("Update check stopped.")));
                u.checking.set(false);
                let notify = manual && inline.is_none();
                match result {
                    Ok(found) => {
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
                    Err(e) => {
                        u.release.take();
                        if let Some(inline) = inline {
                            inline.set_visible_child_name("failed");
                            jam_log::warn!("Could not check for updates: {e:#}");
                        } else if notify && let Some(desktop) = u.desktop.borrow().upgrade() {
                            desktop.error(&format!("Could not check for updates.\n{e:#}"));
                        }
                    }
                }
                u.refresh();
            }
        ));
    }
    fn refresh(&self) {
        let release = self.release.borrow();
        let show = self.managed && self.dialog.borrow().is_none() && release.is_some();
        self.view.set_reveal_child(show);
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
        }
    }
    pub fn settings(self: &Rc<Self>, group: &adw::PreferencesGroup, dialog: &adw::Dialog) {
        let row = version_row(group);
        let status = text("");
        let recover = gtk::Button::with_label("Recover Interrupted Upgrade…");
        group.add(&status);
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
        let (content, heading, body, buttons) = upgrade_layout();
        let d = adw::Dialog::builder()
            .title(title)
            .follows_content_size(true)
            .css_classes(["jam-confirmation"])
            .child(&content)
            .build();
        d.bind_property("title", &heading, "label")
            .sync_create()
            .build();
        let cancel = gtk::Button::with_label("Cancel");
        d.bind_property("can-close", &cancel, "sensitive")
            .sync_create()
            .build();
        let confirm = gtk::Button::with_label(action);
        confirm.add_css_class("suggested-action");
        buttons.append(&cancel);
        buttons.append(&confirm);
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
        d.set_focus(Some(&cancel));
        self.dialog.replace(Some(d.clone()));
        self.refresh();
        d.present(Some(parent));
        Some((d, body, confirm))
    }
    fn can_prepare(&self) -> bool {
        self.managed && self.release.borrow().is_some() && !self.checking.get()
    }

    fn prepare(self: &Rc<Self>) {
        if !self.can_prepare() {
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
                if !u.can_prepare() {
                    return;
                }
                let Some(release) = u.release.borrow().clone() else {
                    return;
                };
                confirm.set_sensitive(false);
                confirm.set_label("Upgrade and Restart");
                dialog.set_title(STAGING_TITLE);
                while let Some(child) = body.first_child() {
                    body.remove(&child);
                }
                let mut progress = DownloadProgress::new(0);
                let download = progress.view.clone();
                body.append(&download);
                glib::spawn_future_local(glib::clone!(
                    #[strong]
                    prepared,
                    async move {
                        let poll = glib::timeout_add_local(Duration::from_millis(100), move || {
                            progress.update(upgrade::download_percent());
                            glib::ControlFlow::Continue
                        });
                        let result =
                            gio::spawn_blocking(move || Prepared::download(&release)).await;
                        poll.remove();
                        if u.dialog.borrow().as_ref() != Some(&dialog) || !dialog.is_mapped() {
                            return;
                        }
                        body.remove(&download);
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
                            Ok(Err(e)) => {
                                failed(&dialog, &body, &confirm, u.can_prepare(), &format!("{e:#}"))
                            }
                            Err(_) => failed(
                                &dialog,
                                &body,
                                &confirm,
                                u.can_prepare(),
                                "Update preparation stopped.",
                            ),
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
                if !button.is_sensitive() {
                    return;
                }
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
                let caption = applying_caption();
                body.append(&caption);
                glib::spawn_future_local(glib::clone!(
                    #[strong]
                    button,
                    async move {
                        let restarting = update.plan.local_running;
                        let launched = gio::spawn_blocking(move || update.apply()).await;
                        dialog.set_can_close(true);
                        body.remove(&spinner);
                        body.remove(&caption);
                        match launched {
                            Ok(Ok(journal)) => {
                                dialog.close();
                                u.launched(&journal, restarting);
                            }
                            Ok(Err(e)) => {
                                failed(&dialog, &body, &button, u.can_prepare(), &format!("{e:#}"))
                            }
                            Err(_) => failed(
                                &dialog,
                                &body,
                                &button,
                                u.can_prepare(),
                                "Could not start the upgrade.",
                            ),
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
            let notice = gtk::Box::new(Orientation::Horizontal, 6);
            notice.set_css_classes(&["caption", "dim-label"]);
            let icon = gtk::Image::from_icon_name("dialog-warning-symbolic");
            icon.set_pixel_size(13);
            notice.append(&icon);
            let detail = text(reason);
            detail.set_wrap_mode(gtk::pango::WrapMode::WordChar);
            notice.append(&detail);
            body.append(&notice);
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
            && let Some(desktop) = self.desktop.borrow().upgrade()
        {
            desktop.error(&format!("Could not save upgrade progress.\n{e:#}"));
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
    fn upgrade_offer_has_one_action_and_reports_transfer_then_verification() {
        adw::init().unwrap();
        let chip = upgrade_chip();
        assert_eq!(chip.label().as_deref(), Some("Upgrade available"));
        assert!(!chip.gets_focus_on_click());
        assert!(chip.is_focusable());

        let mut progress = DownloadProgress::new(42);
        assert_eq!(progress.bar.fraction(), 0.42);
        assert_eq!(progress.caption.label(), "42%");
        progress.update(100);
        assert_eq!(progress.caption.label(), "Verifying the update…");
        progress.update(0);
        assert_eq!(progress.bar.fraction(), 0.);
        assert_eq!(progress.caption.label(), "0%");
    }

    #[gtk::test]
    fn download_fill_retargets_from_the_visible_fraction() {
        adw::init().unwrap();
        let mut progress = DownloadProgress::new(34);
        let window = gtk::Window::builder()
            .child(&progress.view)
            .default_width(490)
            .build();
        window.present();
        let settings = window.settings();
        let animations = settings.is_gtk_enable_animations();
        settings.set_gtk_enable_animations(true);
        let clock = window.frame_clock().unwrap();
        let context = glib::MainContext::default();
        window.add_tick_callback(|_, _| glib::ControlFlow::Continue);
        let until = |ready: &dyn Fn() -> bool| {
            let start = clock.frame_counter();
            while !ready() {
                assert!(clock.frame_counter() - start < 120);
                context.iteration(true);
            }
        };
        until(&|| progress.bar.width() > 0);
        progress.update(50);
        assert_eq!(progress.bar.fraction(), 0.34);
        assert_eq!(progress.caption.label(), "50%");
        until(&|| progress.bar.fraction() > 0.34);
        let mid = progress.bar.fraction();
        assert!(mid < 0.50);
        progress.update(82);
        assert_eq!(progress.bar.fraction(), mid);
        let mut last = mid;
        let start = clock.frame_counter();
        while last < 0.82 {
            assert!(clock.frame_counter() - start < 120);
            context.iteration(true);
            progress.update(82);
            let current = progress.bar.fraction();
            assert!((last..=0.82).contains(&current));
            last = current;
        }
        progress.update(100);
        assert_eq!(progress.caption.label(), "Verifying the update…");
        progress.update(0);
        assert_eq!(progress.bar.fraction(), 0.);
        settings.set_gtk_enable_animations(false);
        progress.update(66);
        assert_eq!(progress.bar.fraction(), 0.66);
        settings.set_gtk_enable_animations(animations);
        window.destroy();
    }

    #[gtk::test]
    fn download_sheet_grows_to_include_offline_machines() {
        adw::init().unwrap();
        let host = gtk::Box::new(Orientation::Vertical, 0);
        let window = adw::ApplicationWindow::builder()
            .default_width(900)
            .default_height(640)
            .content(&host)
            .build();
        window.present();
        let updates = Updates::new();
        let (dialog, body, _) = updates
            .sheet(STAGING_TITLE, "Upgrade and Restart", host.upcast_ref())
            .unwrap();
        let progress = DownloadProgress::new(42).view;
        body.append(&progress);
        let context = glib::MainContext::default();
        let until = |ready: &dyn Fn() -> bool| {
            let expired = Rc::new(Cell::new(false));
            let timeout = glib::timeout_add_local_once(Duration::from_secs(3), {
                let expired = expired.clone();
                move || expired.set(true)
            });
            while !ready() {
                assert!(!expired.get(), "upgrade details clipped");
                context.iteration(true);
            }
            timeout.remove();
        };
        until(&|| progress.height() > 0);
        let width = body.width();
        assert_eq!(width, UPGRADE_BODY_WIDTH);
        body.remove(&progress);
        dialog.set_title(READY_TITLE);
        consent(&body, [("Local", 2)], &["Build server".into()]);
        let grid = body.last_child().unwrap();
        let scroll = body
            .ancestor(gtk::ScrolledWindow::static_type())
            .and_downcast::<gtk::ScrolledWindow>()
            .unwrap();
        until(&|| {
            grid.height() > 0 && scroll.vadjustment().upper() <= scroll.vadjustment().page_size()
        });
        assert_eq!(body.width(), width);
        dialog.force_close();
        window.destroy();
    }

    #[gtk::test]
    fn mismatch_requires_a_remaining_update_for_retry() {
        adw::init().unwrap();
        let dialog = adw::Dialog::new();
        let body = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let retry = gtk::Button::new();
        for eligible in [false, true] {
            failed(
                &dialog,
                &body,
                &retry,
                eligible,
                "Downloaded asset checksum differs from signed manifest",
            );
            assert_eq!(retry.is_sensitive(), eligible);
        }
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
        for name in [
            "checking", "failed", "checking", "current", "checking", "idle",
        ] {
            status.set_visible_child_name(name);
            assert_eq!(status.visible_child_name().as_deref(), Some(name));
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
