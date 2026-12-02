//! Translate provider milestones into the same short steps the pane already displays.
use crate::ProgressStep;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) enum Observation {
    Begin,
    End,
    Plan(Vec<ProgressStep>),
    Item {
        key: String,
        label: Option<String>,
        percent: Option<u8>,
    },
    Remove(String),
    Workers(Vec<(String, u8)>),
}

fn label(value: &str) -> Option<String> {
    let words = value
        .split(|c: char| c.is_whitespace() || c.is_control())
        .filter(|s| !s.is_empty());
    let mut result = String::new();
    for word in words {
        if !result.is_empty() {
            result.push(' ');
        }
        result.extend(word.chars().take(40 - result.chars().count()));
        if result.chars().count() == 40 {
            break;
        }
    }
    let text = result.trim_end();
    (!text.is_empty()).then(|| text.into())
}

fn key(group: &str, id: Option<&str>) -> Option<String> {
    let id =
        id.filter(|id| !id.is_empty() && id.len() <= 160 && !id.chars().any(char::is_control))?;
    Some(format!("{group}/{id}"))
}

fn percent(status: &Value) -> Option<u8> {
    match status.as_str()? {
        "pending" => Some(0),
        "in_progress" => Some(50),
        "completed" => Some(100),
        _ => None,
    }
}

// Codex function tools return either structured JSON or their serialized text output.
fn tool_result(result: &Value) -> Option<Value> {
    let text = result
        .as_str()
        .or_else(|| result.as_array()?.first()?["text"].as_str());
    match text {
        Some(text) => serde_json::from_str(text).ok(),
        None if result.is_object() => Some(result.clone()),
        _ => None,
    }
}

impl Observation {
    pub fn from_hook(input: &Value, provider: &str) -> Option<Self> {
        let event = input["hook_event_name"].as_str()?;
        if matches!(event, "SubagentStart" | "SubagentStop") {
            let name = input["agent_type"].as_str().and_then(label)?;
            return Some(Self::Item {
                key: key("worker", input["agent_id"].as_str())?,
                label: Some(name),
                percent: Some(if event == "SubagentStop" { 100 } else { 50 }),
            });
        }
        // A nested agent's plan and turn boundaries belong to its own conversation.
        if input["agent_id"].is_string() {
            return None;
        }
        match event {
            "UserPromptSubmit" => return Some(Self::Begin),
            "Stop" | "Interrupt" | "StopFailure" | "SessionEnd" => return Some(Self::End),
            "PostToolUse" => (),
            _ => return None,
        }
        let args = &input["tool_input"];
        let result = &input["tool_response"];
        if result["is_error"] == true || result["success"] == false {
            return None;
        }
        match (provider, input["tool_name"].as_str()?) {
            ("codex", "update_plan") | ("claude", "TodoWrite") => {
                let (list, title) = if provider == "codex" {
                    ("plan", "step")
                } else {
                    ("todos", "content")
                };
                let rows = args[list].as_array()?;
                let steps = rows
                    .iter()
                    .filter_map(|row| {
                        Some(ProgressStep {
                            label: label(row[title].as_str()?)?,
                            percent: percent(&row["status"])?,
                        })
                    })
                    .collect::<Vec<_>>();
                (rows.is_empty() || !steps.is_empty()).then(|| Self::Plan(display_steps(&steps)))
            }
            (
                "codex",
                "spawn_agent" | "Agent" | "collaboration_spawn_agent" | "collaboration.spawn_agent",
            ) => {
                let output = tool_result(result)?;
                let id = output["agent_id"]
                    .as_str()
                    .or(output["task_name"].as_str())?;
                let name = args["task_name"]
                    .as_str()
                    .or(output["nickname"].as_str())
                    .or(args["agent_type"].as_str())
                    .unwrap_or("Worker");
                Some(Self::Item {
                    key: key("worker", Some(id))?,
                    label: label(name),
                    percent: None,
                })
            }
            (
                "codex",
                "list_agents" | "collaboration_list_agents" | "collaboration.list_agents",
            ) => {
                let output = tool_result(result)?;
                let updates = output["agents"]
                    .as_array()?
                    .iter()
                    .filter_map(|row| {
                        let state = &row["agent_status"];
                        state.get("completed")?;
                        Some((key("worker", row["agent_name"].as_str())?, 100))
                    })
                    .collect();
                Some(Self::Workers(updates))
            }
            ("claude", "TaskCreate") => Some(Self::Item {
                key: key("task", result["task"]["id"].as_str())?,
                label: Some(label(args["subject"].as_str()?)?),
                percent: Some(0),
            }),
            ("claude", "TaskUpdate") => {
                let key = key("task", args["taskId"].as_str())?;
                if args["status"] == "deleted" {
                    return Some(Self::Remove(key));
                }
                let label = args["subject"].as_str().and_then(label);
                let percent = percent(&args["status"]);
                (label.is_some() || percent.is_some()).then_some(Self::Item {
                    key,
                    label,
                    percent,
                })
            }
            ("claude", "Agent" | "Task") => Some(Self::Item {
                key: key("worker", result["agentId"].as_str())?,
                label: Some(label(args["description"].as_str()?)?),
                // Returning a background worker's ID only confirms its launch.
                percent: None,
            }),
            _ => None,
        }
    }

    pub fn board(task: &Value, acknowledged: bool) -> Option<Self> {
        let key = key("jam", task["id"].as_str())?;
        let percent = match task["state"].as_str()? {
            "pending" | "queued" | "blocked" => 0,
            "assigned" if !acknowledged => 0,
            "assigned" | "working" => 50,
            "review" => 75,
            "done" => 100,
            "cancelled" => return Some(Self::Remove(key)),
            _ => return None,
        };
        Some(Self::Item {
            key,
            label: Some(label(task["objective"].as_str()?)?),
            percent: Some(percent),
        })
    }
}

/// Keep every milestone in the aggregate even when the display has only ten rows.
fn display_steps(steps: &[ProgressStep]) -> Vec<ProgressStep> {
    let mut shown = if steps.len() <= 10 {
        steps.to_vec()
    } else {
        let completed = steps.iter().filter(|s| s.percent == 100).count();
        vec![ProgressStep {
            label: format!("{completed} of {} steps complete", steps.len()),
            percent: (steps.iter().map(|s| usize::from(s.percent)).sum::<usize>() / steps.len())
                as u8,
        }]
    };
    for i in 0..shown.len() {
        let base = shown[i].label.clone();
        let mut n = 2;
        while shown[..i].iter().any(|s| s.label == shown[i].label) {
            let suffix = format!(" ({n})");
            let prefix: String = base.chars().take(40 - suffix.len()).collect();
            shown[i].label = format!("{}{suffix}", prefix.trim_end());
            n += 1;
        }
    }
    shown
}

#[derive(Default)]
pub(crate) struct Automatic {
    turn: Option<String>,
    ended: bool,
    manual: bool,
    plan: Vec<ProgressStep>,
    items: Vec<(String, ProgressStep)>,
    early_worker_stops: Vec<String>,
}
impl Automatic {
    pub fn finish(&mut self) {
        self.ended = true;
        self.items.clear();
        self.early_worker_stops.clear();
        self.plan.clear();
    }

    pub fn manual(&mut self) {
        self.manual = true;
    }

    // Codex sends child hooks with the child's session and turn. Only a parent's
    // own spawn result can introduce the corresponding row into this pane.
    pub fn child_stop(&mut self, session: &str, event: Observation) -> Option<Vec<ProgressStep>> {
        let Observation::Item {
            key,
            percent: Some(100),
            ..
        } = event
        else {
            return None;
        };
        if self.manual || self.ended || key.strip_prefix("worker/") != Some(session) {
            return None;
        }
        if self.items.iter().any(|(id, _)| id == &key) {
            return self.observe(None, Observation::Workers(vec![(key, 100)]));
        }
        if self.early_worker_stops.len() < 256 && !self.early_worker_stops.contains(&key) {
            self.early_worker_stops.push(key);
        }
        None
    }

    /// None means leave the published bar alone. An empty vector clears it.
    pub fn observe(&mut self, turn: Option<&str>, event: Observation) -> Option<Vec<ProgressStep>> {
        match event {
            Observation::Begin => {
                if turn.is_some() && self.turn.as_deref() == turn {
                    return None;
                }
                *self = Self {
                    turn: turn.map(str::to_owned),
                    ..Self::default()
                };
                return Some(vec![]);
            }
            _ if self.turn.is_some() && turn.is_some() && self.turn.as_deref() != turn => {
                return None;
            }
            Observation::End => {
                self.finish();
                return Some(vec![]);
            }
            _ if self.manual || self.ended => return None,
            Observation::Plan(steps) => self.plan = steps,
            Observation::Workers(updates) => {
                for (id, value) in updates {
                    if let Some((_, step)) = self.items.iter_mut().find(|(k, _)| k == &id) {
                        step.percent = step.percent.max(value);
                    }
                }
            }
            Observation::Remove(id) => self.items.retain(|(k, _)| k != &id),
            Observation::Item {
                key,
                label,
                percent,
            } => {
                if let Some((_, step)) = self.items.iter_mut().find(|(k, _)| k == &key) {
                    if let Some(name) = label {
                        // Start/stop hooks know the type. The tool result knows the actual assignment.
                        if !key.starts_with("worker/") || percent.is_none() {
                            step.label = name;
                        }
                    }
                    if let Some(value) = percent {
                        step.percent = if key.starts_with("worker/") {
                            step.percent.max(value)
                        } else {
                            value
                        };
                    }
                } else {
                    if self.items.len() >= 256 {
                        return None;
                    }
                    let name = label?;
                    let stopped = self.early_worker_stops.iter().position(|k| k == &key);
                    let value = if let Some(index) = stopped {
                        self.early_worker_stops.swap_remove(index);
                        100
                    } else {
                        percent.unwrap_or(50)
                    };
                    self.items.push((
                        key,
                        ProgressStep {
                            label: name,
                            percent: value,
                        },
                    ));
                }
            }
        }
        if !self.plan.is_empty() {
            return Some(self.plan.clone());
        }
        let steps = self
            .items
            .iter()
            .map(|(_, step)| step.clone())
            .collect::<Vec<_>>();
        Some(display_steps(&steps))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn task_revisions_and_large_plans_match_pane_limits() {
        let mut state = Automatic::default();
        for n in 0..11 {
            let input = json!({"hook_event_name":"PostToolUse","tool_name":"TaskCreate",
                "tool_input":{"subject":"Inspect"},"tool_response":{"task":{"id":n.to_string()}}});
            let steps = state
                .observe(None, Observation::from_hook(&input, "claude").unwrap())
                .unwrap();
            crate::ProgressStep::validate(&steps).unwrap();
            if n == 10 {
                assert_eq!(steps[0].label, "0 of 11 steps complete");
            }
        }
        let update = |status| {
            Observation::from_hook(
                &json!({"hook_event_name":"PostToolUse",
            "tool_name":"TaskUpdate","tool_input":{"taskId":"5","status":status}}),
                "claude",
            )
            .unwrap()
        };
        let finished = state.observe(None, update("completed")).unwrap();
        assert_eq!(
            (finished[0].label.as_str(), finished[0].percent),
            ("1 of 11 steps complete", 9)
        );
        let remaining = state.observe(None, update("deleted")).unwrap();
        assert_eq!(remaining.len(), 10);
        crate::ProgressStep::validate(&remaining).unwrap();
    }
}
