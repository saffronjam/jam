//! Resolve implicit CLI targets on the calling machine, even for remote commands.
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use serde_json::json;

pub const UNKNOWN: &str = "Jam could not identify this agent's foreground conversation. Use an explicit --pane or --workspace for targeting. To use the inbox or act as a worker, start a Jam-managed agent.";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Operator,
    Agent,
    #[default]
    Unknown,
}

#[derive(Default, Debug, Serialize, Deserialize)]
pub struct Caller {
    pub kind: Kind,
    pub machine: String,
    pub workspace: Option<String>,
    pub pane: Option<String>,
    pub generation: Option<String>,
    pub agent: Option<String>,
    pub run_id: Option<String>,
    pub provider: Option<String>,
    pub session: Option<String>,
    pub permissions: Option<crate::AgentPermissions>,
}

impl Caller {
    pub fn actor(&self) -> Result<Option<String>> {
        match self.kind {
            Kind::Operator => Ok(None),
            Kind::Agent => self.agent.clone().map(Some).context(UNKNOWN),
            Kind::Unknown => bail!("{UNKNOWN}"),
        }
    }

    pub fn require_full_access(&self) -> Result<()> {
        let equivalent = matches!(&self.permissions,Some(crate::AgentPermissions::Codex{sandbox:Some(s),approval:Some(a)}) if s=="danger-full-access" && a=="never");
        if self.actor()?.is_some()
            && self.permissions != Some(crate::AgentPermissions::FullAccess)
            && !equivalent
        {
            bail!("This agent's verified launch permissions do not grant full access");
        }
        Ok(())
    }
}

pub fn caller() -> Result<Caller> {
    query(None, false)
}

pub fn query(hook: Option<(&str, &str)>, session_start: bool) -> Result<Caller> {
    let (provider, session) = hook.unzip();
    let reply = crate::call(crate::Request::Coordination(json!({
        "action":"whoami", "hook_provider":provider, "hook_session":session,"session_start":session_start
    })))
    .context("Could not resolve the caller. Check that the local Jam server supports whoami")?;
    let crate::Message::Coordination(value) = reply else {
        bail!("Unexpected caller identity response");
    };
    Ok(serde_json::from_value(value)?)
}
