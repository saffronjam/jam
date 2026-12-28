use crate::usage::text;
use adw::prelude::*;
use anyhow::{Context, Result, bail};
use gtk::{gio, glib};
use jam_client::{
    endpoint,
    usage::{Source, provider_name},
};
use jam_core::{
    Message, Request,
    usage::{ResetCredits, ResetOutcome},
};
use serde_json::{Value, json};
use std::{
    cell::RefCell,
    fs::{self, File, OpenOptions},
    io::{ErrorKind, Write},
    os::unix::fs::OpenOptionsExt,
    path::PathBuf,
    rc::Rc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

struct Account {
    endpoint: String,
    profile: String,
    key: String,
    provider: &'static str,
}

struct Stored {
    _lock: File,
    path: PathBuf,
    data: Value,
}

impl Stored {
    fn open(account: &Account) -> Result<Self> {
        let directory = jam_core::state_dir().join("usage-resets");
        jam_core::server::private_dir(&directory)?;
        let identity = serde_json::to_string(&(account.provider, &account.key))?;
        let digest = glib::compute_checksum_for_string(glib::ChecksumType::Sha256, &identity)
            .context("Could not identify reset account")?;
        let path = directory.join(digest.as_str()).with_extension("json");
        let lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .mode(0o600)
            .open(path.with_extension("lock"))?;
        lock.lock()?;
        let data = match fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes)?,
            Err(e) if e.kind() == ErrorKind::NotFound => json!({}),
            Err(e) => return Err(e.into()),
        };
        Ok(Self {
            _lock: lock,
            path,
            data,
        })
    }
    fn save(&self) -> Result<()> {
        let temp = self.path.with_extension(format!("{}.tmp", jam_core::id()));
        let result = (|| -> Result<()> {
            let mut file = OpenOptions::new()
                .create_new(true)
                .write(true)
                .mode(0o600)
                .open(&temp)?;
            file.write_all(&serde_json::to_vec(&self.data)?)?;
            file.sync_all()?;
            fs::rename(&temp, &self.path)?;
            Ok(())
        })();
        if result.is_err() {
            let _ = fs::remove_file(temp);
        }
        result
    }
}

impl Account {
    fn credits(&self, force: bool) -> Result<ResetCredits> {
        let mut stored = Stored::open(self)?;
        let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
        if !force
            && stored.data["checked"]
                .as_u64()
                .and_then(|t| now.checked_sub(t))
                .is_some_and(|age| age < 300)
            && let Ok(v) = serde_json::from_value(stored.data["credits"].clone())
        {
            return Ok(v);
        }
        let req = Request::UsageResetCredits {
            profile: self.profile.clone(),
            account: self.key.clone(),
        };
        let Message::UsageResetCredits(credits) = endpoint::call(&self.endpoint, req)? else {
            bail!("Could not check reset availability")
        };
        stored.data["credits"] = serde_json::to_value(&credits)?;
        stored.data["checked"] = now.into();
        stored.save()?;
        Ok(credits)
    }
    fn redeem(&self, credit: Option<String>) -> Result<ResetOutcome> {
        let mut stored = Stored::open(self)?;
        let slot = credit
            .as_ref()
            .map(|id| format!("id.{id}"))
            .unwrap_or_else(|| "next".into());
        let attempt = stored.data["attempts"][&slot]
            .as_str()
            .map(str::to_owned)
            .unwrap_or_else(jam_core::id);
        stored.data["attempts"][&slot] = attempt.clone().into();
        stored.data["checked"] = Value::Null;
        stored.save()?;
        let req = Request::RedeemUsageReset {
            profile: self.profile.clone(),
            account: self.key.clone(),
            credit,
            attempt,
        };
        let Message::UsageResetOutcome(outcome) = endpoint::call(&self.endpoint, req)? else {
            bail!("The provider did not confirm this reset.")
        };
        stored.data["attempts"]
            .as_object_mut()
            .unwrap()
            .remove(&slot);
        stored.save()?;
        Ok(outcome)
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Sample {
    Offer,
    Confirm,
    Applying,
    Failed,
    Done,
    AlreadyUsed,
}

#[derive(Clone, Copy, PartialEq)]
enum Feedback {
    Done,
    AlreadyUsed,
    Failed,
}

impl Feedback {
    fn from_outcome(outcome: ResetOutcome) -> Self {
        match outcome {
            ResetOutcome::Reset => Self::Done,
            ResetOutcome::AlreadyRedeemed => Self::AlreadyUsed,
            _ => Self::Failed,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Done => "Use free reset",
            Self::AlreadyUsed => "Success",
            Self::Failed => "Failed",
        }
    }
}

struct Controls {
    sample: Option<Sample>,
    account: std::sync::Arc<Account>,
    account_label: String,
    section: glib::WeakRef<gtk::Revealer>,
    refresh_usage: Rc<dyn Fn()>,
    stack: gtk::Stack,
    view: gtk::Box,
    confirmation: gtk::Box,
    credits: RefCell<Option<ResetCredits>>,
}

pub fn install(
    body: &gtk::Box,
    section: &gtk::Revealer,
    src: &Source,
    sample: Option<Sample>,
    refresh_usage: impl Fn() + 'static,
) {
    let Some(key) = src.report.account_key.clone() else {
        return;
    };
    let view = gtk::Box::new(gtk::Orientation::Vertical, 8);
    let confirmation = gtk::Box::new(gtk::Orientation::Vertical, 8);
    let stack = gtk::Stack::builder()
        .vhomogeneous(false)
        .hhomogeneous(false)
        .interpolate_size(true)
        .transition_type(gtk::StackTransitionType::Crossfade)
        .transition_duration(180)
        .build();
    stack.add_child(&view);
    stack.add_child(&confirmation);
    body.append(&stack);
    let state = Rc::new(Controls {
        sample,
        account: std::sync::Arc::new(Account {
            key,
            profile: src.report.profile_key.clone(),
            provider: provider_name(src.report.provider),
            endpoint: src.endpoint.clone(),
        }),
        account_label: src
            .report
            .account_label
            .clone()
            .unwrap_or_else(|| "this account".into()),
        section: section.downgrade(),
        refresh_usage: Rc::new(refresh_usage),
        stack,
        view,
        confirmation,
        credits: Default::default(),
    });
    // The revealer maps even while its child is collapsed. Start the lookup
    // there, and leave the popover at its natural size until there is content.
    section.connect_map(move |_| state.load(false));
}

impl Controls {
    fn clear(&self) {
        while let Some(c) = self.view.first_child() {
            self.view.remove(&c);
        }
    }
    fn load(self: &Rc<Self>, force: bool) {
        // Keep the offer, confirmation and spinner identical while bypassing
        // both the persistent credit cache and the redeem request.
        if let Some(sample) = self.sample {
            self.credits.replace(Some(ResetCredits {
                available: 1,
                credits: None,
            }));
            self.offers();
            if sample != Sample::Offer {
                self.confirm(None);
            }
            return;
        }
        let account = self.account.clone();
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let result = gio::spawn_blocking(move || account.credits(force)).await;
            let Some(state) = weak.upgrade() else { return };
            match result {
                Ok(Ok(credits)) => {
                    state.credits.replace(Some(credits));
                    state.offers();
                }
                other => {
                    state.clear();
                    state.credits.take();
                    let message = match other {
                        Ok(Err(e)) => e.to_string(),
                        _ => "Could not check availability".into(),
                    };
                    state.view.append(&text(&message));
                    let retry = gtk::Button::with_label("Retry");
                    retry.connect_clicked(glib::clone!(
                        #[weak]
                        state,
                        move |retry| {
                            retry.set_sensitive(false);
                            state.load(true);
                        }
                    ));
                    state.view.append(&retry);
                    if let Some(section) = state.section.upgrade() {
                        section.set_reveal_child(true);
                    }
                }
            }
            state.stack.set_visible_child(&state.view);
        });
    }
    fn offers(self: &Rc<Self>) {
        let borrowed = self.credits.borrow();
        let Some(credits) = borrowed.as_ref() else {
            return;
        };
        let Some(section) = self.section.upgrade() else {
            return;
        };
        if credits.available == 0 {
            section.set_reveal_child(false);
            return;
        }
        self.clear();
        if let Some(rows) = &credits.credits {
            if rows.is_empty() {
                self.view.append(&text("No reset is currently claimable."));
            }
            for r in rows {
                if r.expires_at.is_some_and(|v| {
                    v <= glib::DateTime::now_utc().map(|d| d.to_unix()).unwrap_or(0)
                }) {
                    continue;
                }
                self.offer(Some(r.credit_id.clone()), r.title.as_deref());
            }
        } else {
            self.offer(None, None);
        }
        section.set_reveal_child(true);
    }
    fn offer(self: &Rc<Self>, credit: Option<String>, title: Option<&str>) {
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        let label = text(title.unwrap_or(&format!("{} limit reset", self.account.provider)));
        label.set_hexpand(true);
        row.append(&label);
        let button = gtk::Button::with_label("Use reset…");
        button.connect_clicked(glib::clone!(
            #[weak(rename_to=state)]
            self,
            move |_| state.confirm(credit.clone())
        ));
        row.append(&button);
        self.view.append(&row);
    }
    fn confirm(self: &Rc<Self>, credit: Option<String>) {
        while let Some(child) = self.confirmation.first_child() {
            self.confirmation.remove(&child);
        }
        let prompt = text(&format!("Use one free reset for {}?", self.account_label));
        self.confirmation.append(&prompt);
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        row.set_halign(gtk::Align::End);
        let cancel = gtk::Button::with_label("Cancel");
        cancel.connect_clicked(glib::clone!(
            #[weak(rename_to=state)]
            self,
            move |_| state.stack.set_visible_child(&state.view)
        ));
        let spinner = gtk::Spinner::new();
        spinner.update_property(&[gtk::accessible::Property::Label("Applying reset")]);
        let outcome = gtk::Stack::builder()
            .transition_type(gtk::StackTransitionType::Crossfade)
            .transition_duration(180)
            .hhomogeneous(false)
            .interpolate_size(true)
            .build();
        spinner.set_margin_end(6);
        let busy = gtk::Revealer::builder()
            .transition_type(gtk::RevealerTransitionType::SlideRight)
            .transition_duration(180)
            .child(&spinner)
            .build();
        let label = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        label.set_halign(gtk::Align::Center);
        label.append(&busy);
        label.append(&gtk::Label::new(Some("Use free reset")));
        outcome.add_named(&label, Some("pending"));
        for result in [Feedback::Done, Feedback::AlreadyUsed, Feedback::Failed] {
            let status = gtk::Box::new(gtk::Orientation::Horizontal, 6);
            status.set_halign(gtk::Align::Center);
            let image = gtk::Image::from_icon_name(if result == Feedback::Failed {
                "window-close-symbolic"
            } else {
                "object-select-symbolic"
            });
            image.add_css_class(if result == Feedback::Failed {
                "error"
            } else {
                "success"
            });
            status.append(&image);
            status.append(&gtk::Label::new(Some(result.label())));
            outcome.add_named(&status, Some(result.label()));
        }
        let redeem = gtk::Button::builder().child(&outcome).build();
        redeem.update_property(&[gtk::accessible::Property::Label("Use free reset")]);
        redeem.connect_clicked(glib::clone!(
            #[weak(rename_to=state)]
            self,
            #[weak]
            busy,
            #[weak]
            spinner,
            #[weak]
            cancel,
            #[weak]
            outcome,
            move |redeem| {
                if !redeem.is_sensitive() {
                    return;
                }
                cancel.set_sensitive(false);
                redeem.set_sensitive(false);
                spinner.start();
                busy.set_reveal_child(true);
                let account = state.account.clone();
                let credit = credit.clone();
                let refresh_usage = state.refresh_usage.clone();
                let sample = state.sample;
                glib::spawn_future_local(glib::clone!(
                    #[weak]
                    state,
                    #[strong]
                    redeem,
                    async move {
                        let feedback = match sample {
                            Some(Sample::Applying) => return,
                            Some(sample) => {
                                glib::timeout_future(Duration::from_millis(650)).await;
                                match sample {
                                    Sample::Failed => Feedback::Failed,
                                    Sample::AlreadyUsed => Feedback::AlreadyUsed,
                                    _ => Feedback::Done,
                                }
                            }
                            None => {
                                let result =
                                    gio::spawn_blocking(move || account.redeem(credit)).await;
                                match result {
                                    Ok(Ok(outcome)) => {
                                        let feedback = Feedback::from_outcome(outcome);
                                        if feedback == Feedback::Failed {
                                            jam_log::warn!("Usage reset failed: {outcome:?}");
                                        } else {
                                            refresh_usage();
                                        }
                                        feedback
                                    }
                                    Ok(Err(err)) => {
                                        jam_log::warn!("Usage reset failed: {err:#}");
                                        Feedback::Failed
                                    }
                                    Err(_) => {
                                        jam_log::warn!("Usage reset worker stopped");
                                        Feedback::Failed
                                    }
                                }
                            }
                        };
                        // Hold the expanded button width through the result crossfade.
                        outcome.set_hhomogeneous(true);
                        outcome.set_visible_child_name(feedback.label());
                        redeem.add_css_class("jam-reset-result");
                        redeem.update_property(&[gtk::accessible::Property::Label(
                            if feedback == Feedback::Failed {
                                "Failed"
                            } else {
                                "Success"
                            },
                        )]);
                        glib::timeout_future(Duration::from_millis(
                            if feedback == Feedback::Failed {
                                2200
                            } else {
                                1450
                            },
                        ))
                        .await;
                        spinner.stop();
                        if sample.is_none() {
                            state.load(true);
                        } else if feedback == Feedback::Failed {
                            state.stack.set_visible_child(&state.view);
                        } else if let Some(section) = state.section.upgrade() {
                            section.set_reveal_child(false);
                        }
                    }
                ));
            }
        ));
        row.append(&cancel);
        row.append(&redeem);
        if matches!(
            self.sample,
            Some(Sample::Applying | Sample::Done | Sample::Failed | Sample::AlreadyUsed)
        ) {
            redeem.emit_clicked();
        }
        self.confirmation.append(&row);
        self.stack.set_visible_child(&self.confirmation);
    }
}

#[test]
fn reset_feedback_distinguishes_reused_credits_from_failures() {
    assert_eq!(
        Feedback::from_outcome(ResetOutcome::Reset).label(),
        "Use free reset"
    );
    assert_eq!(
        Feedback::from_outcome(ResetOutcome::AlreadyRedeemed).label(),
        "Success"
    );
    assert_eq!(
        Feedback::from_outcome(ResetOutcome::NoCredit).label(),
        "Failed"
    );
    assert_eq!(
        Feedback::from_outcome(ResetOutcome::Cooldown).label(),
        "Failed"
    );
}
