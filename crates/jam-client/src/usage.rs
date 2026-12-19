//! Combine usage from the selected machines without conflating organizations.
use jam_core::usage::{LOGIN_REQUIRED, Provider, Report};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default)]
pub struct Host {
    pub name: String,
    pub offline: bool,
    pub reports: Vec<Report>,
}

#[derive(Clone, PartialEq)]
pub struct Source {
    pub machine: String,
    pub endpoint: String,
    pub report: Report,
    pub offline: bool,
    pub login_required_on: BTreeSet<String>,
}

impl Source {
    fn rank(&self) -> (bool, bool, Option<i64>, Option<i64>) {
        (
            !self.offline && self.report.error.is_none(),
            self.report.display_error() != Some(LOGIN_REQUIRED),
            self.report.last_success_at,
            self.report.checked_at,
        )
    }
}

#[derive(Clone, PartialEq)]
pub struct Page {
    pub id: String,
    pub label: String,
    pub endpoints: BTreeSet<String>,
    pub providers: Vec<Source>,
}

pub fn provider_name(provider: Provider) -> &'static str {
    match provider {
        Provider::Codex => "Codex",
        Provider::Claude => "Claude",
    }
}

fn email(r: &Report) -> Option<String> {
    r.account_label
        .as_ref()
        .map(|s| s.trim().to_lowercase())
        .filter(|s| s.contains('@'))
}

pub fn pages(hosts: &BTreeMap<String, Host>, enabled: &[String]) -> Vec<Page> {
    let mut identities = BTreeMap::<_, BTreeSet<_>>::new();
    let mut reports = Vec::new();
    for (id, host) in hosts {
        for r in &host.reports {
            let name = provider_name(r.provider);
            if !enabled.iter().any(|e| e.eq_ignore_ascii_case(name)) {
                continue;
            }
            let email = email(r);
            if let (Some(email), Some(key)) = (&email, &r.account_key) {
                identities
                    .entry((name, email.clone()))
                    .or_default()
                    .insert(format!("{name}:{key}"));
            }
            if r.active_sessions > 0
                || r.account_key.is_some()
                || r.account_label.is_some()
                || r.last_success_at.is_some()
                || r.display_error() == Some(LOGIN_REQUIRED)
            {
                reports.push((id, host, r, name, email));
            }
        }
    }
    // An unidentified login failure is only useful when there is no account to show.
    if reports
        .iter()
        .any(|(_, _, r, _, email)| r.account_key.is_some() || email.is_some())
    {
        reports.retain(|(_, _, r, _, email)| {
            r.display_error() != Some(LOGIN_REQUIRED) || r.account_key.is_some() || email.is_some()
        });
    }
    let mut accounts = BTreeMap::<String, (Source, Option<String>, BTreeSet<String>)>::new();
    for (endpoint, host, r, name, email) in reports {
        let key = if let Some(key) = &r.account_key {
            format!("{name}:{key}")
        } else if let Some(email) = &email {
            identities
                .get(&(name, email.clone()))
                .filter(|ids| ids.len() == 1)
                .and_then(|ids| ids.first().cloned())
                .unwrap_or_else(|| format!("login:{name}:{email}"))
        } else {
            format!("profile:{endpoint}:{name}:{}", r.profile_key)
        };
        let candidate = Source {
            machine: host.name.clone(),
            endpoint: endpoint.clone(),
            report: r.clone(),
            offline: host.offline,
            login_required_on: if !host.offline && r.display_error() == Some(LOGIN_REQUIRED) {
                BTreeSet::from([endpoint.clone()])
            } else {
                BTreeSet::new()
            },
        };
        match accounts.entry(key) {
            std::collections::btree_map::Entry::Vacant(e) => {
                e.insert((candidate, email, BTreeSet::from([endpoint.clone()])));
            }
            std::collections::btree_map::Entry::Occupied(mut e) => {
                let (source, label, endpoints) = e.get_mut();
                let sessions = source
                    .report
                    .active_sessions
                    .saturating_add(r.active_sessions);
                let mut other = candidate;
                if other.rank() > source.rank() {
                    std::mem::swap(source, &mut other);
                }
                source
                    .login_required_on
                    .append(&mut other.login_required_on);
                source.report.active_sessions = sessions;
                if label.is_none() {
                    *label = email;
                }
                endpoints.insert(endpoint.clone());
            }
        }
    }
    let mut counts = BTreeMap::<_, usize>::new();
    for (source, email, _) in accounts.values() {
        if let Some(email) = email {
            *counts
                .entry((email.clone(), provider_name(source.report.provider)))
                .or_default() += 1;
        }
    }
    let ambiguous: BTreeSet<_> = counts
        .into_iter()
        .filter(|(_, n)| *n > 1)
        .map(|((email, _), _)| email)
        .collect();
    let mut pages = BTreeMap::<_, Page>::new();
    for (key, (source, email, endpoints)) in accounts {
        let id = email
            .as_ref()
            .filter(|e| !ambiguous.contains(*e))
            .map_or(key, |e| format!("email:{e}"));
        let page = pages.entry(id.clone()).or_insert_with(|| Page {
            id,
            label: email.unwrap_or_else(|| source.machine.clone()),
            endpoints: Default::default(),
            providers: Vec::new(),
        });
        page.endpoints.extend(endpoints);
        page.providers.push(source);
    }
    let mut pages: Vec<_> = pages.into_values().collect();
    for p in &mut pages {
        p.providers
            .sort_by_key(|s| s.report.provider != Provider::Codex);
    }
    pages.sort_by(|a, b| (&a.label, &a.id).cmp(&(&b.label, &b.id)));
    pages
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report(provider: Provider, account: &str, email: &str, active_sessions: u32) -> Report {
        Report {
            provider,
            profile_key: "default".into(),
            account_key: Some(account.into()),
            account_label: Some(email.into()),
            active_sessions,
            windows: vec![],
            extra: None,
            checking: false,
            checked_at: Some(12),
            last_success_at: Some(12),
            error: None,
        }
    }

    fn hosts(local: Vec<Report>, remote: Vec<Report>) -> BTreeMap<String, Host> {
        [("", local), ("remote", remote)]
            .into_iter()
            .map(|(key, reports)| {
                (
                    key.to_owned(),
                    Host {
                        name: if key.is_empty() { "Local" } else { "Fixture" }.into(),
                        reports,
                        offline: false,
                    },
                )
            })
            .collect()
    }

    #[test]
    fn login_warning_follows_the_profile_not_the_source_of_the_meters() {
        let codex = report(Provider::Codex, "codex", "demo@example.invalid", 1);
        let claude = report(Provider::Claude, "claude", "demo@example.invalid", 1);
        let mut signed_out = claude.clone();
        signed_out.error = Some(LOGIN_REQUIRED.into());
        signed_out.last_success_at = None;
        let enabled = ["codex".into(), "claude".into()];
        let mut machines = hosts(
            vec![codex.clone(), signed_out.clone()],
            vec![codex, claude.clone()],
        );
        let grouped = pages(&machines, &enabled);
        assert_eq!(grouped.len(), 1);
        assert!(grouped[0].providers[0].login_required_on.is_empty());
        let provider = &grouped[0].providers[1];
        assert_eq!(provider.endpoint, "remote");
        assert_eq!(provider.login_required_on, BTreeSet::from(["".into()]));
        machines.get_mut("").unwrap().reports[1] = claude;
        assert!(
            pages(&machines, &enabled)[0].providers[1]
                .login_required_on
                .is_empty()
        );
        signed_out.account_key = None;
        signed_out.account_label = None;
        machines.get_mut("").unwrap().reports = vec![signed_out.clone()];
        let grouped = pages(&machines, &enabled);
        assert_eq!(grouped.len(), 1);
        assert!(grouped[0].providers[1].login_required_on.is_empty());
        assert_eq!(pages(&hosts(vec![signed_out], vec![]), &enabled).len(), 1);
    }

    #[test]
    fn one_account_across_hosts_combines_sessions_and_prefers_live_usage() {
        let local = report(Provider::Codex, "personal", "fixture@example.invalid", 1);
        let mut remote = local.clone();
        remote.active_sessions = 2;
        remote.last_success_at = Some(13);
        let claude = report(Provider::Claude, "other", " FIXTURE@example.invalid ", 0);
        let mut hosts = hosts(vec![local, claude], vec![remote]);
        for (disconnected, endpoint) in [(false, "remote"), (true, "")] {
            hosts.get_mut("remote").unwrap().offline = disconnected;
            let grouped = pages(&hosts, &["codex".into(), "claude".into()]);
            assert_eq!(grouped.len(), 1);
            let page = &grouped[0];
            assert_eq!(page.label, "fixture@example.invalid");
            assert_eq!(page.endpoints, BTreeSet::from(["".into(), "remote".into()]));
            assert_eq!(page.providers.len(), 2);
            assert_eq!(page.providers[0].report.active_sessions, 3);
            assert_eq!(page.providers[0].endpoint, endpoint);
            assert_eq!(page.providers[1].report.provider, Provider::Claude);
            assert_eq!(pages(&hosts, &["codex".into()])[0].providers.len(), 1);
        }
    }

    #[test]
    fn organization_and_email_are_distinct_usage_identities() {
        let local = report(Provider::Codex, "first", "fixture@example.invalid", 0);
        for email in ["second@example.invalid", "fixture@example.invalid"] {
            let other = report(Provider::Codex, "second", email, 0);
            let hosts = hosts(vec![local.clone()], vec![other]);
            let grouped = pages(&hosts, &["codex".into()]);
            assert_eq!(grouped.len(), 2);
            assert_ne!(grouped[0].id, grouped[1].id);
            assert!(grouped.iter().all(|p| p.endpoints.len() == 1));
        }
    }
}
