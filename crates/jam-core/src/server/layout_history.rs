use crate::{Node, Request, State};

/// Revisions in [since, current] describe the same drag targets. The floor is
/// local to this daemon incarnation, so no extra client or disk fields are needed.
#[derive(Clone)]
pub(super) struct LayoutHistory {
    since: u64,
    observed: u64,
    workspaces: Vec<WorkspaceLayout>,
}

#[derive(Clone, PartialEq)]
struct WorkspaceLayout {
    id: String,
    parent: Option<String>,
    repository: Option<String>,
    coordinator: Option<String>,
    tabs: Vec<(String, Node)>,
}

fn structure(state: &State) -> Vec<WorkspaceLayout> {
    state
        .workspaces
        .iter()
        .map(|w| WorkspaceLayout {
            id: w.id.clone(),
            parent: w.parent.clone(),
            repository: w.repository.clone(),
            coordinator: w
                .coordinator
                .as_ref()
                .and_then(|a| a["pane"].as_str())
                .map(str::to_owned),
            tabs: w
                .tabs
                .iter()
                .map(|t| (t.id.clone(), t.root.clone()))
                .collect(),
        })
        .collect()
}

impl LayoutHistory {
    pub(super) fn new(state: &State) -> Self {
        Self {
            since: state.revision,
            observed: state.revision,
            workspaces: structure(state),
        }
    }

    pub(super) fn observe(&mut self, state: &mut State) {
        let next = structure(state);
        if self.workspaces != next {
            // Some coordination checkpoints publish a new tree without a
            // separate revision bump. Never publish two trees at one revision.
            if state.revision == self.observed {
                state.revision += 1;
            }
            self.since = state.revision;
            self.workspaces = next;
        }
        self.observed = state.revision;
    }

    pub(super) fn accepts(&self, base: u64, current: u64, request: &Request) -> bool {
        base == current
            || (matches!(
                request,
                Request::MovePane { .. }
                    | Request::MoveTab { .. }
                    | Request::Ratio { .. }
                    | Request::ReorderWorkspaces { .. }
            ) && (self.since..current).contains(&base))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_gestures_can_span_metadata_changes() {
        let mut state: State = serde_json::from_value(json!({
            "revision": 7, "panes": [],
            "workspaces": [{"id":"w", "name":"project", "path":"/tmp",
                "tabs":[{"id":"t","name":"tab","root":{"Split":{
                    "vertical":true, "ratio":0.5, "a":{"Leaf":"a"}, "b":{"Leaf":"b"}
                }}}]}]
        }))
        .unwrap();
        let mut history = LayoutHistory::new(&state);
        state.workspaces[0].name = "renamed".into();
        state.workspaces[0].active_pane = Some("b".into());
        state.workspaces[0].tabs[0].name = "running".into();
        state.revision += 1;
        history.observe(&mut state);
        let moves = [
            Request::ReorderWorkspaces {
                workspaces: vec!["w".into()],
            },
            Request::MoveTab {
                tab: "t".into(),
                workspace: "w".into(),
                index: 0,
            },
            Request::MovePane {
                pane: "a".into(),
                destination: crate::PaneDestination::Tab { tab: "t".into() },
            },
            Request::Ratio {
                tab: "t".into(),
                path: vec![],
                ratio: 0.6,
            },
        ];
        for request in &moves {
            assert!(history.accepts(7, state.revision, request));
            assert!(!history.accepts(6, state.revision, request));
        }
        assert!(!history.accepts(
            7,
            state.revision,
            &Request::NewTab {
                workspace: "w".into()
            }
        ));
        let Node::Split { ratio, .. } = &mut state.workspaces[0].tabs[0].root else {
            unreachable!()
        };
        *ratio = 0.6;
        history.observe(&mut state);
        assert_eq!(state.revision, 9);
        for request in &moves {
            assert!(!history.accepts(8, state.revision, request));
        }
        state.workspaces[0].coordinator = Some(json!({"pane":"c"}));
        history.observe(&mut state);
        assert_eq!(state.revision, 10);
        state.workspaces[0].parent = Some("other".into());
        history.observe(&mut state);
        assert_eq!(state.revision, 11);
    }
}
