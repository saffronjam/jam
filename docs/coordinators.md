# Coordinator design

Status: initial implementation present. Dedicated coordinator sidebar entries, durable tasks/inboxes, role instructions, provider-hook registration, and conversation resume are implemented. Real-provider end-to-end delivery and provider-version compatibility remain validation requirements; do not treat transport acceptance as acknowledgement.

A coordinator is a role on an agent session, presented as a **Coordinator** child under its workspace or worktree. Selecting that child shows one dedicated pane without a tab bar. Ordinary workspace tabs and their saved selection remain independent. Workspace coordinators delegate to worktree coordinators where present, or directly to assigned agents otherwise. They can create worktrees and subordinate coordinators for larger tasks. Each task and MR has one responsible coordinator; reviews, implementation, and video work can be delegated without transferring that responsibility.

Instruction files are personal, additive context:

| File | Applies to |
| --- | --- |
| `~/.config/jam/instructions/all.md` | All of the user's Jam agents |
| `~/.config/jam/instructions/coordinator.md` | The user's coordinators |
| `<git-common-dir>/jam/instructions/all.md` | Jam agents in this repository |
| `<git-common-dir>/jam/instructions/coordinator.md` | Coordinators in this repository |

Resolve `git-common-dir` with `git rev-parse --path-format=absolute --git-common-dir` so linked worktrees share repository instructions. Files in this directory stay local to the clone; they are not transferred by Git or automatically shared with a remote clone. There is no tracked `.jam/` directory in this design.

Keep reusable repository procedures in existing skills. Coordinator instructions describe when and to whom to delegate those procedures; they do not duplicate the procedures or add Jam requirements to the repository's general agent guidance. Existing repository authorization rules still apply. Task authorization must state whether delivery includes publishing an MR, starting environments, or merging.

Provide **Show effective instructions** for each agent. Show every contributing file, its scope, and the task-specific context, so users can inspect why a coordinator knows a workflow and an ordinary worker does not. Role changes must update context explicitly; changing directory must not silently turn a worker into a coordinator.

Use a durable task inbox with sender/recipient identity and reply relationships. Do not deliver delegation by injecting keystrokes into a terminal. Unavailable coordinators retain queued work. Closing an agent session does not silently replay its previous commands.

Managed agents and restored conversations start in the configured interactive shell on the workspace host. Jam waits for shell startup and the first prompt’s environment hooks before resolving provider executables from the exported PATH. Editor tabs and background provider queries use the same startup adapters. Bash, zsh, fish and system sh are supported. An ordinary terminal can use a custom shell. A restored conversation uses fresh configuration, including changes made since the original session started.

## Starting and switching task workers

`jam task start "Fix counts" --workspace ID` creates a task, a tab, a managed worker, and its inbox assignment. Add `--new-worktree fix-counts` for a new linked checkout. Inside Jam the workspace defaults to the calling pane’s current location. A coordinator can omit the provider. In a workspace without a coordinator, the user supplies a provider and owns acceptance of the result.

`jam task switch TASK --provider codex --note "The parser tests pass"` keeps the checkout and tab. The replacement gets its own pane, provider conversation, and assignment. Its inbox includes the objective, review requirement, previous progress, Git status, and handoff note. Jam checks the target provider and permissions, stops the outgoing process, and checks its run lease before admitting the replacement.

`jam task show TASK --json` reports the owner, current run, previous runs, assignment acknowledgement, and delivery errors. Use the same `--request-id UUID` to retry an interrupted start or switch. Automation can pass `--expected-run RUN` to switch only the run it observed. With `--wait`, success requires acknowledgement of that run’s assignment. If Claude needs the sender to issue a peer reminder, the command returns the required action immediately.

Workers submit evidence with `jam coordinate result --task TASK EVIDENCE`. The owner accepts it with `jam task complete TASK EVIDENCE`. For independent review, start a separate worker with `jam task start "Review counts" --workspace ID --review-of TASK`. Use `jam task cancel TASK` to cancel open work and its dependent reviews.

Use the global `--remote MACHINE` option to target a saved machine. The CLI negotiates the `task_runs_v1` capability with the selected daemon. The existing coordination commands continue to support older daemons.
