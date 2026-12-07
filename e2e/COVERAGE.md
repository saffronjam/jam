# New-main behavior coverage

Scope: `ac5d161..207ba8f`. Runtime proof is recorded separately.

Unreviewed mappings are incomplete, even when some scenarios exist.

| Behavior | Review | Shared cases |
|---|---|---|
| Native image paste and errors | Reviewed | IMAGE-002, IMAGE-003, IMAGE-004, IMAGE-005, IMAGE-006, IMAGE-007, IMAGE-008 |
| Pending workspace and worktree operations | Reviewed | WT-008, WT-009, CREATE-001, CREATE-002, CREATE-003, CREATE-004, CREATE-005, CREATE-006, CREATE-007, CREATE-008, CREATE-009, CREATE-010, CREATE-011, CREATE-012, CREATE-013, CREATE-014, CREATE-015, CREATE-016, KEY-008 |
| Creation interruption and compatibility | Reviewed | CREATE-003, CREATE-005, CREATE-009, CREATE-012, CREATE-013 |
| Explicit server takeover and rollback | Reviewed | TAKEOVER-002, TAKEOVER-003, TAKEOVER-004, TAKEOVER-005, TAKEOVER-006, TAKEOVER-007, UPDATE-SETTINGS-003 |
| Timeout diagnostics and server operations | Reviewed | DIAG-001, DIAG-002, REMOTE-002, REMOTE-003, REMOTE-015, SIDEBAR-001 |
| Nested settings update flows | Reviewed | UPDATE-004, UPDATE-007, UPDATE-008, UPDATE-009, UPDATE-010, UPDATE-011, UPDATE-012, UPDATE-015, UPDATE-SETTINGS-001, TAKEOVER-003, UPDATE-SETTINGS-002, UPDATE-SETTINGS-003, UPDATE-SETTINGS-004, UPDATE-SETTINGS-005, UPDATE-SETTINGS-006, UPDATE-SETTINGS-007, UPDATE-SETTINGS-008 |
| Account grouping and source availability | Reviewed | USAGE-001, USAGE-002, USAGE-003, USAGE-004, USAGE-005, USAGE-008, ACCOUNT-001, ACCOUNT-002, ACCOUNT-003, ACCOUNT-004, ACCOUNT-005, ACCOUNT-006, ACCOUNT-007, USAGE-009 |
| Reported agent identity and lifetime | Reviewed | IDENTITY-001, IDENTITY-002, IDENTITY-003, IDENTITY-004, IDENTITY-005, IMAGE-004, FOCUS-001, FOCUS-002 |
| Focus acknowledgement and close confirmations | Reviewed | CLOSE-001, CLOSE-002, CLOSE-003, CLOSE-004, FOCUS-001, FOCUS-002, RENAME-001, CREATE-015, TAB-006 |
| Synchronized frames, cursor and sidebar presentation | Reviewed | LONG-001, VISUAL-001, VISUAL-002, VISUAL-003, RENDER-001, RENDER-002, RENDER-003, SIDEBAR-001, RENAME-001 |
| Themes and default terminal selection | Reviewed | THEME-001, SELECT-003 |
| Optimistic layout and pane focus | Reviewed | LAYOUT-003, LAYOUT-004, LAYOUT-005, LAYOUT-006, RECOVERY-009 |
| Terminal geometry during layout transitions | Reviewed | LAYOUT-003, RECOVERY-009 |
| Continuity for manually started agents | Reviewed | RECOVERY-006, RECOVERY-007, RECOVERY-008 |
| Usage readings and rate-limit backoff across restarts | Reviewed | USAGE-007, USAGE-008 |
| Upgrade toolbar and expiring notifications | Reviewed | UPDATE-004, UPDATE-SETTINGS-006, UPDATE-014, UPDATE-015 |
| Terminal file previews and per-machine availability | Reviewed | PREVIEW-001, PREVIEW-002, PREVIEW-003, PREVIEW-004, PREVIEW-005, PREVIEW-006, PREVIEW-007, PREVIEW-008, PREVIEW-009, PREVIEW-010, PREVIEW-011, PREVIEW-012, PREVIEW-013 |
| Per-pane task progress and step details | Reviewed | PROGRESS-001, PROGRESS-002 |
| Account-bound free usage resets | Reviewed | RESET-001, RESET-002, RESET-003, RESET-004, RESET-005, RESET-006 |
| Native toolbar tabs, focus and remote layouts | Reviewed | PREVIEW-001, TAB-005, LAYOUT-006, TAB-006, TAB-007 |
| Pending workspace and checkout removal | Reviewed | CLOSE-005 |
| Verified download reuse and fresh upgrade consent | Reviewed | UPDATE-016 |
| Standalone worker launch permissions | Reviewed | WORKER-001, WORKER-002 |
