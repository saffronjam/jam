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
    time::{SystemTime, UNIX_EPOCH},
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

struct Controls {
    account: std::sync::Arc<Account>,
    account_label: String,
    view: gtk::Box,
    credits: RefCell<Option<ResetCredits>>,
    feedback: gtk::Label,
}

pub fn install(body: &gtk::Box, src: &Source) {
    let Some(key) = src.report.account_key.clone() else {
        return;
    };
    let view = gtk::Box::new(gtk::Orientation::Vertical, 8);
    let feedback = text("");
    body.append(&view);
    body.append(&feedback);
    let state = Rc::new(Controls {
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
        view,
        credits: Default::default(),
        feedback,
    });
    // The containing widget owns the controller. Widget callbacks hold weak references.
    let controller = state.clone();
    body.connect_map(move |_| controller.load(false));
}

impl Controls {
    fn clear(&self) {
        while let Some(c) = self.view.first_child() {
            self.view.remove(&c);
        }
    }
    fn load(self: &Rc<Self>, force: bool) {
        self.clear();
        self.view.append(&text("Checking availability…"));
        let account = self.account.clone();
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let result = gio::spawn_blocking(move || account.credits(force)).await;
            let Some(state) = weak.upgrade() else { return };
            state.clear();
            match result {
                Ok(Ok(credits)) => {
                    state.credits.replace(Some(credits));
                    state.offers();
                }
                other => {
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
                        move |_| state.load(true)
                    ));
                    state.view.append(&retry);
                }
            }
        });
    }
    fn offers(self: &Rc<Self>) {
        self.clear();
        let borrowed = self.credits.borrow();
        let Some(credits) = borrowed.as_ref() else {
            return;
        };
        let n = credits.available;
        self.view.append(&text(&format!(
            "{n} {} available",
            if n == 1 { "reset" } else { "resets" }
        )));
        if n == 0 {
            return;
        }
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
        self.clear();
        self.view.append(&text(&format!(
            "Use one free reset for {}?",
            self.account_label
        )));
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        let cancel = gtk::Button::with_label("Cancel");
        cancel.connect_clicked(glib::clone!(
            #[weak(rename_to=state)]
            self,
            move |_| state.offers()
        ));
        let redeem = gtk::Button::with_label("Use free reset");
        redeem.add_css_class("suggested-action");
        redeem.connect_clicked(glib::clone!(
            #[weak(rename_to=state)]
            self,
            move |_| {
                state.clear();
                state.view.append(&text("Redeeming reset…"));
                let account = state.account.clone();
                let credit = credit.clone();
                let weak = Rc::downgrade(&state);
                glib::spawn_future_local(async move {
                    let result = gio::spawn_blocking(move || account.redeem(credit)).await;
                    let Some(state) = weak.upgrade() else {
                        return;
                    };
                    let message = match result {
                        Ok(Ok(ResetOutcome::Reset)) => "Free reset applied.",
                        Ok(Ok(ResetOutcome::AlreadyRedeemed)) => "This reset was already used.",
                        Ok(Ok(ResetOutcome::NothingToReset)) => {
                            "No usage window needs a reset yet. Your reset is still available."
                        }
                        Ok(Ok(ResetOutcome::NoCredit)) => "No free resets remain.",
                        Ok(Ok(ResetOutcome::Cooldown)) => {
                            "A reset was used recently. Try again later."
                        }
                        Ok(Ok(ResetOutcome::Ineligible)) => {
                            "This account is not eligible for a reset."
                        }
                        Ok(Ok(ResetOutcome::Unavailable)) => "Free resets are unavailable.",
                        Ok(Err(ref e)) => {
                            state.feedback.set_label(&e.to_string());
                            state.load(true);
                            return;
                        }
                        _ => "The provider did not confirm this reset.",
                    };
                    state.feedback.set_label(message);
                    state.load(true);
                });
            }
        ));
        row.append(&cancel);
        row.append(&redeem);
        self.view.append(&row);
    }
}
