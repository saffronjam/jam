# Desktop acceptance cases

241 cases; identical collection on macOS and Linux. No skips or expected failures.

Each numbered step is performed externally. Fixture names identify required setup recipes, not alternate assertions.

## TERM-001: A shell command runs in the opened workspace

Fixture: `isolated local installation`.

1. `('shell_cwd', 'launch-directory.txt')`

## TERM-003: Colored Unicode output survives terminal capture

Fixture: `isolated local installation`.

1. `('run', "printf '\\033[31m\\346\\227\\245\\346\\234\\254\\350\\252\\236\\040\\143\\141\\146\\303\\251\\040\\145\\314\\201\\040\\360\\237\\232\\200\\033[0m\\n'")`
2. `('output', '日本語 café é 🚀')`

## TERM-005: Large output reaches its final line

Fixture: `isolated local installation`.

1. `('run', 'seq 1 10000')`
2. `('output', '10000')`

## TERM-009: Accessible terminal text updates after a shell command

Fixture: `isolated local installation`.

1. `('run', "printf '\\naccessible-output\\n'")`
2. `('visible', 'accessible-output')`

## TERM-006: Terminal geometry reaches the PTY

Fixture: `isolated local installation`.

1. `('run', 'stty size')`
2. `('output_regex', '\\b[1-9]\\d* [1-9]\\d*\\b')`

## TERM-007: Control-C interrupts a running program

Fixture: `isolated local installation`.

1. `('interrupt_probe',)`
2. `('chord', 'ctrl+c')`
3. `('interrupted',)`
4. `('run', "printf 'after-interrupt'")`
5. `('output', 'after-interrupt')`

## TERM-008: Alternate screen exits without losing history

Fixture: `isolated local installation`.

1. `('run', "printf 'before-alt\\n\\033[?1049halternate\\033[?1049lafter-alt'")`
2. `('output', 'after-alt')`
3. `('output', 'before-alt')`

## LAYOUT-001: Native French input preserves text, punctuation and shortcuts

Fixture: `isolated local installation`.

1. `('probe', 'sequence', '90')`
2. `('input_source', 'French')`
3. `('click', 'Terminal', 'terminal', 0)`
4. `('type', '[azerty] {123}: y-z @|')`
5. `('finish_probe',)`
6. `('probe_hex', '5b617a657274795d207b3132337d3a20792d7a20407c')`
7. `('chord', 'ctrl+shift+t')`
8. `('count', 'tabs', 2)`
9. `('run', 'printf layout-after-shortcut')`
10. `('output', 'layout-after-shortcut')`
11. `('restore_input_source',)`

## LAYOUT-002: Native German input preserves text, punctuation and shortcuts

Fixture: `isolated local installation`.

1. `('probe', 'sequence', '90')`
2. `('input_source', 'German')`
3. `('click', 'Terminal', 'terminal', 0)`
4. `('type', '[azerty] {123}: y-z @|')`
5. `('finish_probe',)`
6. `('probe_hex', '5b617a657274795d207b3132337d3a20792d7a20407c')`
7. `('chord', 'ctrl+shift+t')`
8. `('count', 'tabs', 2)`
9. `('run', 'printf layout-after-shortcut')`
10. `('output', 'layout-after-shortcut')`
11. `('restore_input_source',)`

## SCALE-001: Native high-density output preserves pixels, hit testing and PTY geometry

Fixture: `isolated local installation`.

1. `('resize', 1000, 660)`
2. `('remember_layout',)`
3. `('remember_pids',)`
4. `('run', "printf '\\116\\101\\124\\111\\126\\105 SCALE 7429'")`
5. `('visual_text', 'NATIVE SCALE 7429')`
6. `('display_scale', 'high')`
7. `('native_scale', 'high')`
8. `('visual_text', 'NATIVE SCALE 7429')`
9. `('geometry_probe',)`
10. `('resize', 900, 580)`
11. `('geometry_changed',)`
12. `('run', "printf '\\123\\103\\101\\114\\105\\104 INPUT 1954'")`
13. `('visual_text', 'SCALED INPUT 1954')`
14. `('same_pids',)`
15. `('same_layout',)`
16. `('display_scale', 'normal')`
17. `('native_scale', 'normal')`
18. `('run', "printf '\\122\\105\\123\\124\\117\\122\\105\\104 SCALE 8263'")`
19. `('visual_text', 'RESTORED SCALE 8263')`

## MOTION-001: Native reduced motion preserves navigation, modal focus and terminal input

Fixture: `native-reduced-motion`.

1. `('native_reduced_motion',)`
2. `('count', 'workspaces', 1)`
3. `('remember_layout',)`
4. `('remember_pids',)`
5. `('chord', 'ctrl+shift+p')`
6. `('target_visible', 'Search commands, workspaces, tabs, and panes', 'field')`
7. `('key', 'ESCAPE')`
8. `('settings', 'Appearance')`
9. `('click', 'Cancel', 'button')`
10. `('run', "printf '\\115\\117\\124\\111\\117\\116 READY 4638'")`
11. `('visual_text', 'MOTION READY 4638')`
12. `('same_layout',)`
13. `('same_pids',)`

## CLIP-001: Clipboard paste preserves 'ordinary single-line paste'

Fixture: `isolated local installation`.

1. `('clipboard', 'ordinary single-line paste')`
2. `('begin_input', 'cat > pasted.txt')`
3. `('paste',)`
4. `('key', 'ENTER')`
5. `('chord', 'ctrl+d')`
6. `('chord', 'ctrl+d')`
7. `('file_text', 'pasted.txt', 'ordinary single-line paste\n')`

## CLIP-004: Clipboard paste preserves '日本語 café  and\ttabs\nsecond line é 🚀 👨\u200d👩\u200d👧\u200d👦'

Fixture: `isolated local installation`.

1. `('clipboard', '日本語 café  and\ttabs\nsecond line é 🚀 👨\u200d👩\u200d👧\u200d👦')`
2. `('begin_input', 'cat > pasted.txt')`
3. `('paste',)`
4. `('key', 'ENTER')`
5. `('chord', 'ctrl+d')`
6. `('chord', 'ctrl+d')`
7. `('file_text', 'pasted.txt', '日本語 café  and\ttabs\nsecond line é 🚀 👨\u200d👩\u200d👧\u200d👦\n')`

## NAV-001: New Tab creates exactly one object

Fixture: `isolated local installation`.

1. `('command', 'New Tab')`
2. `('key', 'ESCAPE')`
3. `('count', 'tabs', 2)`

## NAV-002: Split Right creates exactly one object

Fixture: `isolated local installation`.

1. `('command', 'Split Right')`
2. `('key', 'ESCAPE')`
3. `('count', 'panes', 2)`

## NAV-003: Split Down creates exactly one object

Fixture: `isolated local installation`.

1. `('command', 'Split Down')`
2. `('key', 'ESCAPE')`
3. `('count', 'panes', 2)`

## NAV-004: New Workspace creates exactly one object

Fixture: `isolated local installation`.

1. `('command', 'New Workspace')`
2. `('key', 'ESCAPE')`
3. `('count', 'workspaces', 2)`

## TAB-001: Closing a tab terminates its pane

Fixture: `isolated local installation`.

1. `('command', 'New Tab')`
2. `('key', 'ESCAPE')`
3. `('context', 'Tab 2', 'button')`
4. `('click', 'Close Tab', 'menu')`
5. `('count', 'tabs', 1)`
6. `('count', 'panes', 1)`

## TAB-002: Middle click closes a background tab

Fixture: `isolated local installation`.

1. `('command', 'New Tab')`
2. `('key', 'ESCAPE')`
3. `('middle', 'Tab 1')`
4. `('count', 'tabs', 1)`

## TAB-003: Renamed tab persists after reopening

Fixture: `isolated local installation`.

1. `('clipboard', 'Review 日本語')`
2. `('context', 'Tab 1')`
3. `('click', 'Rename')`
4. `('fill', 'Tab name', 'Review 日本語')`
5. `('field_value', 'Tab name', 'Review 日本語')`
6. `('key', 'ENTER')`
7. `('tab_name', 'Review 日本語')`
8. `('relaunch',)`
9. `('visible', 'Review 日本語')`

## TAB-004: Escape cancels inline rename

Fixture: `isolated local installation`.

1. `('context', 'Tab 1')`
2. `('click', 'Rename')`
3. `('type', 'must-not-save')`
4. `('key', 'ESCAPE')`
5. `('visible', 'Tab 1')`
6. `('absent', 'must-not-save')`

## LIFE-001: Closing and reopening the app retains the shell process

Fixture: `isolated local installation`.

1. `('remember_pids',)`
2. `('relaunch',)`
3. `('same_pids',)`

## LIFE-002: Settings keeps typed keys out of the terminal and returns focus on Cancel

Fixture: `isolated local installation`.

1. `('probe', 'raw', '60')`
2. `('settings', 'Appearance')`
3. `('type', 'do-not-send-to-shell')`
4. `('probe_no_input',)`
5. `('click', 'Cancel')`
6. `('probe_key', 'x')`
7. `('probe_hex', '78')`

## LIFE-003: Daemon restart does not replay a command

Fixture: `isolated local installation`.

1. `('run', 'printf x >> executions')`
2. `('restart_server',)`
3. `('file_text', 'executions', 'x', 2)`

## LIFE-004: Cancelled server restart leaves the shell alive

Fixture: `isolated local installation`.

1. `('remember_pids',)`
2. `('context', 'Local', 'machine')`
3. `('click', 'Restart Server…')`
4. `('click', 'Cancel')`
5. `('same_pids',)`

## CFG-001: General switches save independently and cancelled reversions are discarded

Fixture: `isolated local installation`.

1. `('settings', 'General')`
2. `('click', 'Close workspace after its last tab closes', 'toggle')`
3. `('save',)`
4. `('config', 'close_empty_workspaces', True)`
5. `('config', 'close_empty_tabs', True)`
6. `('config', 'allow_workspace_deletion', True)`
7. `('config', 'copy_on_select', True)`
8. `('config', 'automatic_check_updates', True)`
9. `('config', 'resume_interrupted_work', True)`
10. `('settings', 'General')`
11. `('click', 'Close tab after its last pane closes', 'toggle')`
12. `('save',)`
13. `('config', 'close_empty_workspaces', True)`
14. `('config', 'close_empty_tabs', False)`
15. `('config', 'allow_workspace_deletion', True)`
16. `('config', 'copy_on_select', True)`
17. `('config', 'automatic_check_updates', True)`
18. `('config', 'resume_interrupted_work', True)`
19. `('settings', 'General')`
20. `('click', 'Allow deleting checkout files', 'toggle')`
21. `('save',)`
22. `('config', 'close_empty_workspaces', True)`
23. `('config', 'close_empty_tabs', False)`
24. `('config', 'allow_workspace_deletion', False)`
25. `('config', 'copy_on_select', True)`
26. `('config', 'automatic_check_updates', True)`
27. `('config', 'resume_interrupted_work', True)`
28. `('settings', 'General')`
29. `('click', 'Copy text on selection', 'toggle')`
30. `('save',)`
31. `('config', 'close_empty_workspaces', True)`
32. `('config', 'close_empty_tabs', False)`
33. `('config', 'allow_workspace_deletion', False)`
34. `('config', 'copy_on_select', False)`
35. `('config', 'automatic_check_updates', True)`
36. `('config', 'resume_interrupted_work', True)`
37. `('settings', 'General')`
38. `('click', 'Automatically check for updates', 'toggle')`
39. `('save',)`
40. `('config', 'close_empty_workspaces', True)`
41. `('config', 'close_empty_tabs', False)`
42. `('config', 'allow_workspace_deletion', False)`
43. `('config', 'copy_on_select', False)`
44. `('config', 'automatic_check_updates', False)`
45. `('config', 'resume_interrupted_work', True)`
46. `('relaunch',)`
47. `('settings', 'General')`
48. `('click', 'Close workspace after its last tab closes', 'toggle')`
49. `('click', 'Close tab after its last pane closes', 'toggle')`
50. `('click', 'Allow deleting checkout files', 'toggle')`
51. `('click', 'Copy text on selection', 'toggle')`
52. `('click', 'Automatically check for updates', 'toggle')`
53. `('click', 'Cancel', 'button')`
54. `('config', 'close_empty_workspaces', True)`
55. `('config', 'close_empty_tabs', False)`
56. `('config', 'allow_workspace_deletion', False)`
57. `('config', 'copy_on_select', False)`
58. `('config', 'automatic_check_updates', False)`
59. `('config', 'resume_interrupted_work', True)`
60. `('settings', 'General')`
61. `('click', 'Close workspace after its last tab closes', 'toggle')`
62. `('click', 'Close tab after its last pane closes', 'toggle')`
63. `('click', 'Allow deleting checkout files', 'toggle')`
64. `('click', 'Copy text on selection', 'toggle')`
65. `('click', 'Automatically check for updates', 'toggle')`
66. `('save',)`
67. `('config', 'close_empty_workspaces', False)`
68. `('config', 'close_empty_tabs', True)`
69. `('config', 'allow_workspace_deletion', True)`
70. `('config', 'copy_on_select', True)`
71. `('config', 'automatic_check_updates', True)`
72. `('config', 'resume_interrupted_work', True)`

## CFG-016: Coordination switches save independently and cancelled reversions are discarded

Fixture: `isolated local installation`.

1. `('settings', 'Coordination')`
2. `('click', 'Automatically resume interrupted work', 'toggle')`
3. `('save',)`
4. `('config', 'close_empty_workspaces', False)`
5. `('config', 'close_empty_tabs', True)`
6. `('config', 'allow_workspace_deletion', True)`
7. `('config', 'copy_on_select', True)`
8. `('config', 'automatic_check_updates', True)`
9. `('config', 'resume_interrupted_work', False)`
10. `('relaunch',)`
11. `('settings', 'Coordination')`
12. `('click', 'Automatically resume interrupted work', 'toggle')`
13. `('click', 'Cancel', 'button')`
14. `('config', 'close_empty_workspaces', False)`
15. `('config', 'close_empty_tabs', True)`
16. `('config', 'allow_workspace_deletion', True)`
17. `('config', 'copy_on_select', True)`
18. `('config', 'automatic_check_updates', True)`
19. `('config', 'resume_interrupted_work', False)`
20. `('settings', 'Coordination')`
21. `('click', 'Automatically resume interrupted work', 'toggle')`
22. `('save',)`
23. `('config', 'close_empty_workspaces', False)`
24. `('config', 'close_empty_tabs', True)`
25. `('config', 'allow_workspace_deletion', True)`
26. `('config', 'copy_on_select', True)`
27. `('config', 'automatic_check_updates', True)`
28. `('config', 'resume_interrupted_work', True)`

## CFG-019: Switching between all three appearances persists the selected mode

Fixture: `isolated local installation`.

1. `('settings', 'Appearance')`
2. `('click', 'Light')`
3. `('save',)`
4. `('config', 'appearance', 'light')`
5. `('settings', 'Appearance')`
6. `('click', 'System')`
7. `('save',)`
8. `('config', 'appearance', 'system')`
9. `('settings', 'Appearance')`
10. `('click', 'Dark')`
11. `('save',)`
12. `('config', 'appearance', 'dark')`
13. `('relaunch',)`
14. `('settings', 'Appearance')`
15. `('save',)`
16. `('config', 'appearance', 'dark')`

## CFG-022: External edits invalidate an open draft and survive reopening settings

Fixture: `isolated local installation`.

1. `('settings', 'General')`
2. `('write_config', 'max_agents_per_coordinator = 3\nappearance = "dark"\n')`
3. `('visible', 'Settings changed outside this window')`
4. `('disabled', 'Save')`
5. `('click', 'Cancel')`
6. `('config', 'max_agents_per_coordinator', 3)`
7. `('settings', 'Appearance')`
8. `('save',)`
9. `('config', 'appearance', 'dark')`
10. `('config', 'max_agents_per_coordinator', 3)`

## CFG-024: An invalid settings file reports the error and the terminal remains usable

Fixture: `isolated local installation`.

1. `('write_config', 'appearance = "invalid"\n')`
2. `('visible', 'Could not load settings')`
3. `('run', 'printf still-running')`
4. `('output', 'still-running')`

## CFG-032: Saving through a symlink preserves it

Fixture: `isolated local installation`.

1. `('config_symlink',)`
2. `('settings', 'Appearance')`
3. `('click', 'Dark')`
4. `('save',)`
5. `('config', 'appearance', 'dark')`
6. `('symlink_preserved',)`

## KEY-001: Default keyboard shortcuts create a tab, both splits and a workspace

Fixture: `isolated local installation`.

1. `('chord', 'ctrl+shift+t')`
2. `('key', 'ESCAPE')`
3. `('count', 'tabs', 2)`
4. `('chord', 'ctrl+shift+e')`
5. `('key', 'ESCAPE')`
6. `('tab_split_directions', 'Tab 2', ['right'])`
7. `('enabled', 'Split down', 'button', {'index': 1})`
8. `('chord', 'ctrl+shift+o')`
9. `('key', 'ESCAPE')`
10. `('tab_split_directions', 'Tab 2', ['right', 'down'])`
11. `('count', 'panes', 4)`
12. `('chord', 'ctrl+shift+n')`
13. `('key', 'ESCAPE')`
14. `('count', 'workspaces', 2)`

## KEY-007: Both custom chords open tabs and explicit unbinding survives restart

Fixture: `isolated local installation`.

1. `('write_config', '[bindings]\nnew_tab = ["ctrl+alt+j", "ctrl+alt+k"]\n')`
2. `('relaunch',)`
3. `('chord', 'ctrl+alt+j')`
4. `('target_visible', 'Tab 2', 'button')`
5. `('count', 'tabs', 2)`
6. `('chord', 'ctrl+alt+k')`
7. `('target_visible', 'Tab 3', 'button')`
8. `('count', 'tabs', 3)`
9. `('write_config', '[bindings]\nnew_tab = []\n')`
10. `('relaunch',)`
11. `('chord', 'ctrl+alt+j')`
12. `('chord', 'ctrl+alt+k')`
13. `('chord', 'ctrl+shift+t')`
14. `('settle_count', 'tabs', 3)`

## FIND-001: History search updates its count for a new query and returns focus on Escape

Fixture: `isolated local installation`.

1. `('run', "printf 'first needle\\nsecond needle 日本語\\n'")`
2. `('command', 'Find in Tab History')`
3. `('fill', 'Find in tab history', 'needle')`
4. `('visible', '1/2')`
5. `('fill', 'Find in tab history', '日本語')`
6. `('visible', '1/1')`
7. `('fill', 'Find in tab history', 'never-produced-59104')`
8. `('stable_visible', '0/0', 1)`
9. `('key', 'ESCAPE')`
10. `('absent', 'Find in tab history')`
11. `('run_focused', 'printf after-find')`
12. `('output', 'after-find')`

## FIND-007: Find follows a query across a soft-wrapped terminal line

Fixture: `isolated local installation`.

1. `('run', 'cols=$(stty size); cols=${cols##* }; printf \'%*s%s\\n\' "$((cols-4))" \'\' \'boundary-search\'')`
2. `('command', 'Find in Tab History')`
3. `('fill', 'Find in tab history', 'boundary-search')`
4. `('visible', '1/1')`

## RACE-001: Rapid history queries settle on the final query without later stale counts

Fixture: `isolated local installation`.

1. `('run', "seq 1 6000 | sed 's/^/racealpha-/'; printf '\\nfinal-racebeta\\n'")`
2. `('remember_layout',)`
3. `('remember_pids',)`
4. `('command', 'Find in Tab History')`
5. `('query_burst', 'Find in tab history', ('racealpha', 'no-match-1973', 'racealpha', 'final-racebeta'))`
6. `('field_value', 'Find in tab history', 'final-racebeta')`
7. `('stable_visible', '1/1', 2)`
8. `('key', 'ESCAPE')`
9. `('absent', 'Find in tab history')`
10. `('run_focused', 'printf search-final-query-focus')`
11. `('output', 'search-final-query-focus')`
12. `('same_layout',)`
13. `('same_pids',)`

## RACE-002: Dismissing rapidly replaced history queries keeps search closed and restores terminal focus

Fixture: `isolated local installation`.

1. `('run', "seq 1 6000 | sed 's/^/cancel-races-/'")`
2. `('remember_layout',)`
3. `('remember_pids',)`
4. `('command', 'Find in Tab History')`
5. `('query_burst', 'Find in tab history', ('cancel-races', 'never-matches-8249', 'cancel-races'))`
6. `('key', 'ESCAPE')`
7. `('absent', 'Find in tab history')`
8. `('run_focused', 'printf cancelled-search-focus')`
9. `('output', 'cancelled-search-focus')`
10. `('absent', 'Find in tab history')`
11. `('same_layout',)`
12. `('same_pids',)`

## RACE-003: History results follow the selected tab after rapid query replacement

Fixture: `isolated local installation`.

1. `('run', 'printf scope-first-tab')`
2. `('command', 'New Tab')`
3. `('absent', 'Search commands, workspaces, tabs, and panes')`
4. `('count', 'tabs', 2)`
5. `('run', 'printf scope-second-tab')`
6. `('remember_layout',)`
7. `('remember_pids',)`
8. `('command', 'Find in Tab History')`
9. `('query_burst', 'Find in tab history', ('scope-first-tab', 'no-match-5917', 'scope-second-tab'))`
10. `('click', 'Tab 1', 'button')`
11. `('field_value', 'Find in tab history', 'scope-second-tab')`
12. `('stable_visible', '0/0', 2)`
13. `('click', 'Tab 2', 'button')`
14. `('stable_visible', '1/1', 2)`
15. `('key', 'ESCAPE')`
16. `('absent', 'Find in tab history')`
17. `('run_focused', 'printf search-scope-focus')`
18. `('output', 'search-scope-focus')`
19. `('same_layout',)`
20. `('same_pids',)`

## WT-001: A worktree with a Unicode branch name starts at the selected revision

Fixture: `isolated local installation`.

1. `('git_tag_before_head', 'fixture-base')`
2. `('command', 'New Worktree')`
3. `('fill', 'Branch name', 'feature/日本語-with-dashes')`
4. `('fill', 'Base revision', 'fixture-base')`
5. `('click', 'Create')`
6. `('count', 'workspaces', 2)`
7. `('git_branch', 'feature/日本語-with-dashes', 'fixture-base')`

## WT-004: Cancelling worktree creation preserves the repository

Fixture: `isolated local installation`.

1. `('command', 'New Worktree')`
2. `('fill', 'Branch name', 'cancelled')`
3. `('click', 'Cancel')`
4. `('settle_count', 'workspaces', 1)`
5. `('git_no_branch', 'cancelled')`

## WT-005: Invalid base revision produces a recoverable error

Fixture: `isolated local installation`.

1. `('remember_layout',)`
2. `('remember_pids',)`
3. `('command', 'New Worktree')`
4. `('fill', 'Branch name', 'bad-base')`
5. `('fill', 'Base revision', 'no-such-ref')`
6. `('click', 'Create')`
7. `('visible', 'invalid reference: no-such-ref')`
8. `('enabled', 'Retry', 'button')`
9. `('count', 'workspaces', 1)`
10. `('same_layout',)`
11. `('same_pids',)`
12. `('git_no_branch', 'bad-base')`

## AGENT-001: Integrations identifies missing providers

Fixture: `provider-missing`.

1. `('command', 'Agent Integrations')`
2. `('visible', 'Not detected')`

## AGENT-005: Integrations offers to update an outdated skill

Fixture: `provider-outdated`.

1. `('command', 'Agent Integrations')`
2. `('visible', 'Update')`

## COORD-001: queued task

Fixture: `queued-task`.

1. `('command', 'Settings')`
2. `('click', 'Tasks and Agents')`
3. `('visible', 'Queued for delivery')`

## COORD-002: waiting agent

Fixture: `waiting-agent`.

1. `('command', 'Settings')`
2. `('click', 'Tasks and Agents')`
3. `('visible', 'Waiting for agent readiness')`

## COORD-003: accepted task

Fixture: `accepted-task`.

1. `('command', 'Settings')`
2. `('click', 'Tasks and Agents')`
3. `('visible', 'awaiting acknowledgement')`

## COORD-004: acknowledged task

Fixture: `acknowledged-task`.

1. `('command', 'Settings')`
2. `('click', 'Tasks and Agents')`
3. `('visible', 'Acknowledged by agent')`

## COORD-005: failed task

Fixture: `failed-task`.

1. `('command', 'Settings')`
2. `('click', 'Tasks and Agents')`
3. `('visible', 'Delivery failed')`

## COORD-006: completed task

Fixture: `completed-task`.

1. `('command', 'Settings')`
2. `('click', 'Tasks and Agents')`
3. `('visible', 'fixture-result')`

## REMOTE-015: Inspecting a new SSH machine leaves it untouched until Install & Connect

Fixture: `remote-blank`.

Behaviors: `diagnostics`.

1. `('click', 'Add Machine', 'button')`
2. `('fill', 'Name', 'New machine')`
3. `('fill', 'SSH destination, e.g. dev@dev-server', 'jam-fixture')`
4. `('click', 'Continue', 'button')`
5. `('visible', 'Not installed', 60)`
6. `('enabled', 'Install & Connect', 'button')`
7. `('remote_installation', 'absent')`
8. `('click', 'Cancel', 'button')`
9. `('remote_installation', 'absent')`
10. `('click', 'Add Machine', 'button')`
11. `('fill', 'Name', 'New machine')`
12. `('fill', 'SSH destination, e.g. dev@dev-server', 'jam-fixture')`
13. `('click', 'Continue', 'button')`
14. `('visible', 'Not installed', 60)`
15. `('click', 'Install & Connect', 'button')`
16. `('remote_installation', 'running')`
17. `('visible', 'Connected', 60)`
18. `('click', 'New machine', 'machine')`
19. `('visible', 'Server Details')`
20. `('visible', 'Running', 60)`
21. `('click', 'Cancel', 'button')`
22. `('remember_layout',)`
23. `('context', 'New machine', 'row')`
24. `('no_control', 'Disconnect', 'menu')`
25. `('enabled', 'New Workspace', 'menu')`
26. `('click', 'New Workspace', 'menu')`
27. `('created_workspace', '/home/fixture', True)`
28. `('visible', 'fixture@jam-fixture:~$', 90)`
29. `('type_shell_command', 'mkdir -p project && printf \'%s\' "$PWD" > project/from-heading')`
30. `('key', 'ENTER')`
31. `('remote_file_text', 'from-heading', '/home/fixture')`
32. `('same_layout',)`
33. `('context', 'Local', 'row')`
34. `('no_control', 'Add Remote…', 'menu')`
35. `('click', 'New Workspace', 'menu')`
36. `('created_workspace', '.', False)`

## REMOTE-002: A machine offline at launch offers a reconnect and disables restart

Fixture: `remote-offline`.

Behaviors: `diagnostics`.

1. `('visible', 'Server unavailable', 60)`
2. `('context', 'Fixture', 'machine')`
3. `('enabled', 'Reconnect', 'menu')`
4. `('disabled', 'Restart Server…', 'menu')`
5. `('enabled', 'Remove Remote', 'menu')`
6. `('click', 'Remove Remote', 'menu')`
7. `('machine_absent', 'Fixture')`

## REMOTE-003: A rejected public key leaves the remote offline without prompting

Fixture: `remote-auth-rejected`.

Behaviors: `diagnostics`.

1. `('visible', 'Server unavailable')`
2. `('absent', 'SSH Authentication')`
3. `('remote_rejected', 'Permission denied')`
4. `('context', 'Fixture', 'machine')`
5. `('enabled', 'Reconnect', 'menu')`
6. `('key', 'ESCAPE')`
7. `('remote_workspace_preserved',)`

## REMOTE-005: An incompatible server requires explicit takeover

Fixture: `remote-incompatible`.

1. `('visible', 'Takeover required', 60)`
2. `('context', 'Fixture', 'machine')`
3. `('enabled', 'Take Over Server…', 'menu')`
4. `('disabled', 'Restart Server…', 'menu')`
5. `('key', 'ESCAPE')`
6. `('remote_workspace_preserved',)`

## REMOTE-006: Disconnecting the client leaves the original remote shell running

Fixture: `remote-connected`.

1. `('remote_shell',)`
2. `('remote_workspace_preserved',)`
3. `('context', 'Fixture', 'machine')`
4. `('click', 'Disconnect', 'menu')`
5. `('context', 'Fixture', 'machine')`
6. `('disabled', 'Disconnect')`
7. `('enabled', 'Reconnect', 'menu')`
8. `('key', 'ESCAPE')`
9. `('remote_workspace_preserved',)`

## REMOTE-008: Cancelling a rename keeps the remote removable without stopping its shell

Fixture: `remote-connected`.

1. `('remote_shell',)`
2. `('context', 'Fixture', 'machine')`
3. `('click', 'Edit Remote…', 'menu')`
4. `('fill', 'Name', 'Discarded remote name')`
5. `('enabled', 'Save', 'button')`
6. `('click', 'Cancel', 'button')`
7. `('context', 'Fixture', 'machine')`
8. `('click', 'Remove Remote', 'menu')`
9. `('machine_absent', 'Fixture')`
10. `('remote_workspace_preserved',)`

## REMOTE-011: Cancelled SSH password entry can be retried against the original running shell

Fixture: `remote-password-required`.

1. `('visible', 'Server unavailable', 90)`
2. `('context', 'Fixture', 'machine')`
3. `('click', 'Reconnect', 'menu')`
4. `('dialog', 'SSH Authentication')`
5. `('dialog_button', 'Cancel')`
6. `('finish_dialogs',)`
7. `('absent', 'SSH Authentication')`
8. `('visible', 'Server unavailable', 60)`
9. `('remote_rejected', 'Permission denied')`
10. `('remote_workspace_preserved',)`
11. `('context', 'Fixture', 'machine')`
12. `('click', 'Reconnect', 'menu')`
13. `('dialog', 'SSH Authentication')`
14. `('type', 'fixture-local-only')`
15. `('dialog_button', 'Continue')`
16. `('dialog', 'SSH Authentication')`
17. `('type', 'fixture-local-only')`
18. `('dialog_button', 'Continue')`
19. `('dialog', 'SSH Authentication')`
20. `('type', 'fixture-local-only')`
21. `('dialog_button', 'Continue')`
22. `('finish_dialogs',)`
23. `('remote_shell',)`
24. `('remote_workspace_preserved',)`

## REMOTE-013: Cancelled SSH host trust can be retried against the original running shell

Fixture: `remote-host-untrusted`.

1. `('visible', 'Server unavailable', 90)`
2. `('context', 'Fixture', 'machine')`
3. `('click', 'Reconnect', 'menu')`
4. `('dialog', 'SSH Authentication')`
5. `('dialog_button', 'Cancel')`
6. `('finish_dialogs',)`
7. `('absent', 'SSH Authentication')`
8. `('visible', 'Server unavailable', 60)`
9. `('remote_rejected', 'Host key verification failed')`
10. `('remote_workspace_preserved',)`
11. `('context', 'Fixture', 'machine')`
12. `('click', 'Reconnect', 'menu')`
13. `('dialog', 'SSH Authentication')`
14. `('dialog_button', 'Trust Host')`
15. `('finish_dialogs',)`
16. `('remote_shell',)`
17. `('remote_workspace_preserved',)`

## DEFAULT-001: Saving an untouched profile persists all documented defaults

Fixture: `isolated local installation`.

1. `('settings', 'General')`
2. `('save',)`
3. `('config', 'worktrees_directory', '~/wt/{{repo}}/{{worktree}}')`
4. `('config', 'copy_on_select', True)`
5. `('config', 'automatic_check_updates', True)`
6. `('config', 'enabled_agents', ['claude', 'codex'])`
7. `('config', 'agent_models', {})`
8. `('config', 'max_agents_per_coordinator', 8)`
9. `('config', 'resume_interrupted_work', True)`
10. `('config', 'appearance', 'system')`
11. `('config', 'close_empty_workspaces', False)`
12. `('config', 'close_empty_tabs', True)`
13. `('config', 'allow_workspace_deletion', True)`

## BIND-001: Keyboard settings persist assignments and explicit unbinding for search and commands

Fixture: `isolated local installation`.

1. `('settings', 'Keyboard')`
2. `('fill', 'Find in Tab History', 'ctrl+alt+a')`
3. `('fill', 'Find Next', 'ctrl+alt+b')`
4. `('fill', 'Find Previous', 'ctrl+alt+c')`
5. `('fill', 'Command Palette', 'ctrl+alt+d')`
6. `('fill', 'Settings', 'ctrl+alt+e')`
7. `('fill', 'Agent Integrations', 'ctrl+alt+f')`
8. `('save',)`
9. `('config', 'bindings.find', ['ctrl+alt+a'])`
10. `('config', 'bindings.find_next', ['ctrl+alt+b'])`
11. `('config', 'bindings.find_previous', ['ctrl+alt+c'])`
12. `('config', 'bindings.palette', ['ctrl+alt+d'])`
13. `('config', 'bindings.settings', ['ctrl+alt+e'])`
14. `('config', 'bindings.agent_integrations', ['ctrl+alt+f'])`
15. `('relaunch',)`
16. `('settings', 'Keyboard')`
17. `('field_value', 'Find in Tab History', 'ctrl+alt+a')`
18. `('fill', 'Find in Tab History', '')`
19. `('field_value', 'Find Next', 'ctrl+alt+b')`
20. `('fill', 'Find Next', '')`
21. `('field_value', 'Find Previous', 'ctrl+alt+c')`
22. `('fill', 'Find Previous', '')`
23. `('field_value', 'Command Palette', 'ctrl+alt+d')`
24. `('fill', 'Command Palette', '')`
25. `('field_value', 'Settings', 'ctrl+alt+e')`
26. `('fill', 'Settings', '')`
27. `('field_value', 'Agent Integrations', 'ctrl+alt+f')`
28. `('fill', 'Agent Integrations', '')`
29. `('save',)`
30. `('config', 'bindings.find', [])`
31. `('config', 'bindings.find_next', [])`
32. `('config', 'bindings.find_previous', [])`
33. `('config', 'bindings.palette', [])`
34. `('config', 'bindings.settings', [])`
35. `('config', 'bindings.agent_integrations', [])`
36. `('relaunch',)`
37. `('settings', 'Keyboard')`
38. `('field_value', 'Find in Tab History', '')`
39. `('field_value', 'Find Next', '')`
40. `('field_value', 'Find Previous', '')`
41. `('field_value', 'Command Palette', '')`
42. `('field_value', 'Settings', '')`
43. `('field_value', 'Agent Integrations', '')`

## BIND-009: Keyboard settings persist assignments and explicit unbinding for workspaces and worktrees

Fixture: `isolated local installation`.

1. `('settings', 'Keyboard')`
2. `('fill', 'New Workspace', 'ctrl+alt+g')`
3. `('fill', 'Open Workspace', 'ctrl+alt+h')`
4. `('fill', 'New Worktree', 'ctrl+alt+i')`
5. `('fill', 'Open Worktree', 'ctrl+alt+j')`
6. `('fill', 'Close Workspace', 'ctrl+alt+k')`
7. `('save',)`
8. `('config', 'bindings.new_workspace', ['ctrl+alt+g'])`
9. `('config', 'bindings.open_workspace', ['ctrl+alt+h'])`
10. `('config', 'bindings.new_worktree', ['ctrl+alt+i'])`
11. `('config', 'bindings.open_worktree', ['ctrl+alt+j'])`
12. `('config', 'bindings.close_workspace', ['ctrl+alt+k'])`
13. `('relaunch',)`
14. `('settings', 'Keyboard')`
15. `('field_value', 'New Workspace', 'ctrl+alt+g')`
16. `('fill', 'New Workspace', '')`
17. `('field_value', 'Open Workspace', 'ctrl+alt+h')`
18. `('fill', 'Open Workspace', '')`
19. `('field_value', 'New Worktree', 'ctrl+alt+i')`
20. `('fill', 'New Worktree', '')`
21. `('field_value', 'Open Worktree', 'ctrl+alt+j')`
22. `('fill', 'Open Worktree', '')`
23. `('field_value', 'Close Workspace', 'ctrl+alt+k')`
24. `('fill', 'Close Workspace', '')`
25. `('save',)`
26. `('config', 'bindings.new_workspace', [])`
27. `('config', 'bindings.open_workspace', [])`
28. `('config', 'bindings.new_worktree', [])`
29. `('config', 'bindings.open_worktree', [])`
30. `('config', 'bindings.close_workspace', [])`
31. `('relaunch',)`
32. `('settings', 'Keyboard')`
33. `('field_value', 'New Workspace', '')`
34. `('field_value', 'Open Workspace', '')`
35. `('field_value', 'New Worktree', '')`
36. `('field_value', 'Open Worktree', '')`
37. `('field_value', 'Close Workspace', '')`

## BIND-013: Keyboard settings persist assignments and explicit unbinding for tabs and panes

Fixture: `isolated local installation`.

1. `('settings', 'Keyboard')`
2. `('fill', 'New Tab', 'ctrl+alt+l')`
3. `('fill', 'Split Right', 'ctrl+alt+m')`
4. `('fill', 'Split Down', 'ctrl+alt+n')`
5. `('fill', 'Close Pane', 'ctrl+alt+o')`
6. `('save',)`
7. `('config', 'bindings.new_tab', ['ctrl+alt+l'])`
8. `('config', 'bindings.split_right', ['ctrl+alt+m'])`
9. `('config', 'bindings.split_down', ['ctrl+alt+n'])`
10. `('config', 'bindings.close_pane', ['ctrl+alt+o'])`
11. `('relaunch',)`
12. `('settings', 'Keyboard')`
13. `('field_value', 'New Tab', 'ctrl+alt+l')`
14. `('fill', 'New Tab', '')`
15. `('field_value', 'Split Right', 'ctrl+alt+m')`
16. `('fill', 'Split Right', '')`
17. `('field_value', 'Split Down', 'ctrl+alt+n')`
18. `('fill', 'Split Down', '')`
19. `('field_value', 'Close Pane', 'ctrl+alt+o')`
20. `('fill', 'Close Pane', '')`
21. `('save',)`
22. `('config', 'bindings.new_tab', [])`
23. `('config', 'bindings.split_right', [])`
24. `('config', 'bindings.split_down', [])`
25. `('config', 'bindings.close_pane', [])`
26. `('relaunch',)`
27. `('settings', 'Keyboard')`
28. `('field_value', 'New Tab', '')`
29. `('field_value', 'Split Right', '')`
30. `('field_value', 'Split Down', '')`
31. `('field_value', 'Close Pane', '')`

## MODEL-001: Both providers retain independent role-specific model choices across restart

Fixture: `isolated local installation`.

1. `('settings', 'Coordination')`
2. `('click', 'Claude')`
3. `('fill', 'Coordinator model', 'claude-coordinator-fixture')`
4. `('fill', 'Worker model', 'claude-worker-fixture')`
5. `('fill', 'Reviewer model', 'claude-reviewer-fixture')`
6. `('fill', 'Complex work model', 'claude-complex-work-fixture')`
7. `('click', 'Codex')`
8. `('fill', 'Coordinator model', 'codex-coordinator-fixture')`
9. `('fill', 'Worker model', 'codex-worker-fixture')`
10. `('fill', 'Reviewer model', 'codex-reviewer-fixture')`
11. `('fill', 'Complex work model', 'codex-complex-work-fixture')`
12. `('save',)`
13. `('config', 'agent_models.claude.coordinator', 'claude-coordinator-fixture')`
14. `('config', 'agent_models.claude.worker', 'claude-worker-fixture')`
15. `('config', 'agent_models.claude.reviewer', 'claude-reviewer-fixture')`
16. `('config', 'agent_models.claude.complex_work', 'claude-complex-work-fixture')`
17. `('config', 'agent_models.codex.coordinator', 'codex-coordinator-fixture')`
18. `('config', 'agent_models.codex.worker', 'codex-worker-fixture')`
19. `('config', 'agent_models.codex.reviewer', 'codex-reviewer-fixture')`
20. `('config', 'agent_models.codex.complex_work', 'codex-complex-work-fixture')`
21. `('relaunch',)`
22. `('settings', 'Coordination')`
23. `('click', 'Claude')`
24. `('field_value', 'Coordinator model', 'claude-coordinator-fixture')`
25. `('field_value', 'Worker model', 'claude-worker-fixture')`
26. `('field_value', 'Reviewer model', 'claude-reviewer-fixture')`
27. `('field_value', 'Complex work model', 'claude-complex-work-fixture')`
28. `('click', 'Codex')`
29. `('field_value', 'Coordinator model', 'codex-coordinator-fixture')`
30. `('field_value', 'Worker model', 'codex-worker-fixture')`
31. `('field_value', 'Reviewer model', 'codex-reviewer-fixture')`
32. `('field_value', 'Complex work model', 'codex-complex-work-fixture')`

## INPUT-001: Ordinary, control and Unicode keystrokes reach the raw PTY in order

Fixture: `isolated local installation`.

1. `('probe', 'sequence', '90')`
2. `('probe_key', 'x')`
3. `('probe_key', 'TAB')`
4. `('probe_key', 'ENTER')`
5. `('probe_key', 'ESCAPE')`
6. `('probe_key', 'ctrl+a')`
7. `('probe_key', 'ctrl+e')`
8. `('probe_key', 'ctrl+z')`
9. `('probe_key', '日本語')`
10. `('finish_probe',)`
11. `('probe_hex', '78090d1b01051ae697a5e69cace8aa9e')`

## IME-001: Native preedit stays out of the PTY until its exact Unicode commit

Fixture: `isolated local installation`.

1. `('probe',)`
2. `('begin_composition',)`
3. `('probe_no_input',)`
4. `('finish_composition', True)`
5. `('probe_hex', 'c3a9')`

## IME-002: Cancelling native preedit leaks no input and ordinary typing resumes

Fixture: `isolated local installation`.

1. `('probe',)`
2. `('begin_composition',)`
3. `('probe_no_input',)`
4. `('finish_composition', False)`
5. `('probe_no_input',)`
6. `('probe_key', 'x')`
7. `('probe_hex', '78')`

## IME-003: Real Japanese input keeps preedit out of the PTY and commits exact Hiragana

Fixture: `native-japanese-input`.

1. `('probe', 'raw', '60')`
2. `('input_source', 'Japanese')`
3. `('click', 'Terminal', 'terminal', 0)`
4. `('type', 'kana')`
5. `('key', 'F6')`
6. `('probe_no_input',)`
7. `('preedit_pixels',)`
8. `('key', 'ENTER')`
9. `('probe_hex', 'e3818be381aa')`
10. `('restore_input_source',)`

## IME-004: Cancelling real Japanese preedit leaks no PTY bytes and ordinary input resumes

Fixture: `native-japanese-input`.

1. `('probe', 'raw', '60')`
2. `('input_source', 'Japanese')`
3. `('click', 'Terminal', 'terminal', 0)`
4. `('type', 'kana')`
5. `('probe_no_input',)`
6. `('preedit_pixels',)`
7. `('key', 'ESCAPE')`
8. `('probe_no_input',)`
9. `('restore_input_source',)`
10. `('click', 'Terminal', 'terminal', 0)`
11. `('probe_key', 'x')`
12. `('probe_hex', '78')`

## GEOM-001: Native resize updates PTY geometry and preserves the shell

Fixture: `isolated local installation`.

1. `('resize', 1000, 660)`
2. `('remember_pids',)`
3. `('remember_layout',)`
4. `('geometry_probe',)`
5. `('resize', 900, 580)`
6. `('geometry_changed',)`
7. `('same_layout',)`
8. `('same_pids',)`

## GEOM-002: Native resize updates PTY geometry and preserves split panes

Fixture: `isolated local installation`.

1. `('resize', 1000, 660)`
2. `('command', 'Split Right')`
3. `('count', 'panes', 2)`
4. `('remember_pids',)`
5. `('remember_layout',)`
6. `('geometry_probe',)`
7. `('resize', 900, 580)`
8. `('geometry_changed',)`
9. `('same_layout',)`
10. `('same_pids',)`

## LONG-001: A long Unicode tab title stays accessible and survives client relaunch

Fixture: `isolated local installation`.

Behaviors: `rendering`.

1. `('resize', 900, 580)`
2. `('remember_layout',)`
3. `('remember_pids',)`
4. `('clipboard', 'Review 日本語 long workspace notes long workspace notes long workspace notes long workspace notes long workspace notes long workspace notes long workspace notes long workspace notes')`
5. `('context', 'Tab 1')`
6. `('click', 'Rename')`
7. `('fill', 'Tab name', 'Review 日本語 long workspace notes long workspace notes long workspace notes long workspace notes long workspace notes long workspace notes long workspace notes long workspace notes')`
8. `('field_value', 'Tab name', 'Review 日本語 long workspace notes long workspace notes long workspace notes long workspace notes long workspace notes long workspace notes long workspace notes long workspace notes')`
9. `('key', 'ENTER')`
10. `('tab_name', 'Review 日本語 long workspace notes long workspace notes long workspace notes long workspace notes long workspace notes long workspace notes long workspace notes long workspace notes')`
11. `('target_visible', 'Review 日本語 long workspace notes long workspace notes long workspace notes long workspace notes long workspace notes long workspace notes long workspace notes long workspace notes', 'button')`
12. `('run_focused', 'printf long-title-focus')`
13. `('output', 'long-title-focus')`
14. `('relaunch',)`
15. `('target_visible', 'Review 日本語 long workspace notes long workspace notes long workspace notes long workspace notes long workspace notes long workspace notes long workspace notes long workspace notes', 'button')`
16. `('same_layout',)`
17. `('same_pids',)`

## DRAG-001: Drag Tab 1 over Tab 2 preserves processes

Fixture: `isolated local installation`.

1. `('command', 'New Tab')`
2. `('key', 'ESCAPE')`
3. `('count', 'tabs', 2)`
4. `('count', 'panes', 2)`
5. `('remember_tab_order',)`
6. `('remember_pids',)`
7. `('drag', 'Tab 1', 'Tab 2', 0.75)`
8. `('count', 'tabs', 2)`
9. `('tab_order_reversed',)`
10. `('same_pids',)`

## DRAG-002: Drag Tab 2 over Tab 1 preserves processes

Fixture: `isolated local installation`.

1. `('command', 'New Tab')`
2. `('key', 'ESCAPE')`
3. `('count', 'tabs', 2)`
4. `('count', 'panes', 2)`
5. `('remember_tab_order',)`
6. `('remember_pids',)`
7. `('drag', 'Tab 2', 'Tab 1', 0.25)`
8. `('count', 'tabs', 2)`
9. `('tab_order_reversed',)`
10. `('same_pids',)`

## INPUT-009: A physical key press and release reach the PTY keyboard protocol

Fixture: `isolated local installation`.

1. `('probe', 'keyboard')`
2. `('probe_key', 'x')`
3. `('probe_key_events',)`

## MOUSE-001: A physical click sends mouse press and release to the PTY

Fixture: `isolated local installation`.

1. `('probe', 'mouse')`
2. `('click', 'Terminal', 'terminal')`
3. `('probe_mouse_events',)`

## LIFECFG-001: close_empty_tabs=False controls the last pane lifecycle

Fixture: `isolated local installation`.

1. `('write_config', 'close_empty_tabs = false\n')`
2. `('relaunch',)`
3. `('chord', 'ctrl+shift+w')`
4. `('count', 'panes', 0)`
5. `('count', 'tabs', 1)`
6. `('count', 'workspaces', 1)`
7. `('visible', 'No terminals')`
8. `('click', 'New Terminal', 'button')`
9. `('count', 'panes', 1)`
10. `('run_focused', 'printf empty-state-restored')`
11. `('output', 'empty-state-restored')`

## LIFECFG-002: close_empty_tabs=True controls the last pane lifecycle

Fixture: `isolated local installation`.

1. `('write_config', 'close_empty_tabs = true\n')`
2. `('relaunch',)`
3. `('chord', 'ctrl+shift+w')`
4. `('count', 'panes', 0)`
5. `('count', 'tabs', 0)`
6. `('count', 'workspaces', 1)`
7. `('visible', 'No terminals')`
8. `('click', 'New Tab', 'button')`
9. `('count', 'panes', 1)`
10. `('run_focused', 'printf empty-state-restored')`
11. `('output', 'empty-state-restored')`

## LIFECFG-003: close_empty_workspaces=True controls the last pane lifecycle

Fixture: `isolated local installation`.

1. `('write_config', 'close_empty_workspaces = true\n')`
2. `('relaunch',)`
3. `('chord', 'ctrl+shift+w')`
4. `('count', 'panes', 0)`
5. `('count', 'tabs', 0)`
6. `('count', 'workspaces', 0)`
7. `('click', 'Open Terminal', 'button')`
8. `('count', 'panes', 1)`
9. `('run_focused', 'printf empty-state-restored')`
10. `('output', 'empty-state-restored')`

## PALETTE-001: Cancelling a filtered command leaves the layout and keyboard focus intact

Fixture: `isolated local installation`.

1. `('remember_layout',)`
2. `('chord', 'ctrl+shift+p')`
3. `('fill', 'Search commands, workspaces, tabs, and panes', 'no-such-command-7031')`
4. `('visible', 'No matching commands')`
5. `('fill', 'Search commands, workspaces, tabs, and panes', 'Split R')`
6. `('visible', 'Split Right')`
7. `('absent', 'No matching commands')`
8. `('key', 'ESCAPE')`
9. `('absent', 'Search commands, workspaces, tabs, and panes')`
10. `('run_focused', 'printf palette-returned-focus')`
11. `('output', 'palette-returned-focus')`
12. `('same_layout',)`

## RECOVERY-001: stopped coordinator external user workflow

Fixture: `stopped-coordinator`.

1. `('click', 'Coordinator', 'row')`
2. `('click', 'Recover Conversation…')`
3. `('visible', 'Recover Coordinator')`

## RECOVERY-003: codex conversations external user workflow

Fixture: `codex-conversations`.

1. `('click', 'Coordinator', 'row')`
2. `('click', 'Recover Conversation…')`
3. `('visible', 'Jam coordinator')`
4. `('click', 'Cancel')`
5. `('visible', 'Coordinator stopped')`

## RECOVERY-004: stopped coordinator external user workflow

Fixture: `stopped-coordinator`.

1. `('click', 'Coordinator', 'row')`
2. `('target_visible', 'Resume', 'button')`
3. `('suspend_daemon',)`
4. `('click', 'Resume', 'button')`
5. `('visible', 'Resuming agent…', 5)`
6. `('no_control', 'Recover Conversation…', 'button')`
7. `('resume_daemon',)`
8. `('visible', 'fixture-agent-resumed')`

## RECOVERY-005: provider launch failed external user workflow

Fixture: `provider-launch-failed`.

1. `('click', 'Coordinator', 'row')`
2. `('visible', 'Resume')`
3. `('visible', 'fixture-launch-error')`

## USAGE-001: usage two providers external user workflow

Fixture: `usage-two-providers`.

Behaviors: `accounts`.

1. `('target_visible', 'Show Codex usage details', 'button')`
2. `('target_visible', 'Show Claude usage details', 'button')`
3. `('no_control', 'Show usage details', 'button')`
4. `('visible', '5h')`
5. `('click', 'Show Claude usage details', 'button')`
6. `('visible', 'Extra usage')`
7. `('visible', '60%')`
8. `('visible', '300 / 500 EUR')`
9. `('click', 'Done', 'button')`
10. `('click', 'Show Codex usage details', 'button')`
11. `('visible', '43 credits')`
12. `('click', 'Done', 'button')`

## USAGE-002: usage weekly external user workflow

Fixture: `usage-weekly`.

Behaviors: `accounts`.

1. `('visible', '7d')`

## USAGE-003: usage unknown account external user workflow

Fixture: `usage-unknown-account`.

Behaviors: `accounts`.

1. `('click', 'Show Codex usage details', 'button')`
2. `('visible', 'Codex usage')`
3. `('visible', 'Account identity unavailable. Refresh usage after signing in.')`
4. `('absent', 'Use free reset')`
5. `('no_control', 'Use reset…', 'button')`

## USAGE-004: usage no sessions external user workflow

Fixture: `usage-no-sessions`.

Behaviors: `accounts`.

1. `('absent', 'Show usage details')`

## USAGE-005: usage auth error external user workflow

Fixture: `usage-auth-error`.

Behaviors: `accounts`.

1. `('visible', 'Login required')`
2. `('no_control', 'Show Codex usage details', 'button')`
3. `('click', 'Login required')`
4. `('absent', 'Codex usage')`
5. `('run', 'printf usage-auth-shell-alive')`
6. `('output', 'usage-auth-shell-alive')`

## UPDATE-004: update available external user workflow

Fixture: `update-available`.

Behaviors: `update-settings`, `update-notices`.

1. `('click', 'Upgrade options')`
2. `('click', 'Skip This Version', 'menu')`
3. `('absent', 'Upgrade available')`
4. `('relaunch',)`
5. `('absent', 'Upgrade available')`

## UPDATE-007: update bad signature external user workflow

Fixture: `update-bad-signature`.

Behaviors: `update-settings`.

1. `('settings', 'General')`
2. `('click', 'Check for Updates…', 'button')`
3. `('click', 'Details', 'disclosure')`
4. `('visible', 'signature')`

## UPDATE-008: update bad checksum external user workflow

Fixture: `update-bad-checksum`.

Behaviors: `update-settings`.

1. `('click', 'Upgrade available')`
2. `('click', 'Details', 'disclosure')`
3. `('visible', 'checksum')`

## UPDATE-009: update download failed external user workflow

Fixture: `update-download-failed`.

Behaviors: `update-settings`.

1. `('remember_pids',)`
2. `('remember_layout',)`
3. `('click', 'Upgrade available')`
4. `('click', 'Details', 'disclosure')`
5. `('visible', 'http status: 503')`
6. `('click', 'Cancel')`
7. `('installed_version', '0.0.4')`
8. `('same_layout',)`
9. `('same_pids',)`

## UPDATE-010: update available external user workflow

Fixture: `update-available`.

Behaviors: `update-settings`.

1. `('run', 'printf x >> update-executions')`
2. `('remember_layout',)`
3. `('remember_client',)`
4. `('click', 'Upgrade available')`
5. `('enabled', 'Upgrade and Restart', 'button')`
6. `('click', 'Upgrade and Restart', 'button')`
7. `('installed_version', '0.0.5')`
8. `('client_restarted',)`
9. `('visible', 'Open Release Notes')`
10. `('same_layout',)`
11. `('file_text', 'update-executions', 'x')`

## UPDATE-011: update interrupted external user workflow

Fixture: `update-interrupted`.

Behaviors: `update-settings`.

1. `('remember_layout',)`
2. `('remember_pids',)`
3. `('click', 'Recover…')`
4. `('click', 'Recover', 'button')`
5. `('absent', 'Recover Interrupted Upgrade')`
6. `('installed_version', '0.0.4')`
7. `('same_layout',)`
8. `('same_pids',)`

## UPDATE-012: update rollback external user workflow

Fixture: `update-rollback`.

Behaviors: `update-settings`.

1. `('run', 'printf x >> rollback-executions')`
2. `('remember_layout',)`
3. `('click', 'Upgrade available')`
4. `('enabled', 'Upgrade and Restart', 'button')`
5. `('click', 'Upgrade and Restart', 'button')`
6. `('upgrade_rolled_back',)`
7. `('installed_version', '0.0.4')`
8. `('relaunch',)`
9. `('same_layout',)`
10. `('file_text', 'rollback-executions', 'x')`
11. `('run', 'printf y >> rollback-executions')`
12. `('file_text', 'rollback-executions', 'xy')`

## WT-006: dirty checkout external user workflow

Fixture: `dirty-checkout`.

1. `('context', 'Fixture checkout')`
2. `('click', 'Delete Checkout…')`
3. `('visible', 'Delete')`
4. `('click', 'Cancel')`
5. `('file_exists', '../Fixture checkout/dirty.txt')`

## WT-007: checkout deletion disabled external user workflow

Fixture: `checkout-deletion-disabled`.

1. `('context', 'Fixture checkout')`
2. `('absent', 'Delete Checkout…')`

## WT-008: existing checkouts external user workflow

Fixture: `existing-checkouts`.

Behaviors: `creation`.

1. `('command', 'Open Worktree')`
2. `('fill', 'Filter by branch or path', 'feature/existing')`
3. `('visible', 'feature/existing')`

## WT-009: existing checkouts external user workflow

Fixture: `existing-checkouts`.

Behaviors: `creation`.

1. `('command', 'Open Worktree')`
2. `('fill', 'Filter by branch or path', 'feature/existing')`
3. `('enabled', 'Open', 'button')`
4. `('key', 'ENTER')`
5. `('count', 'workspaces', 2)`

## GIT-001: git diff external user workflow

Fixture: `git-diff`.

1. `('visible', '+3')`
2. `('visible', '−2')`

## GIT-002: github review external user workflow

Fixture: `github-review`.

1. `('visible', '#42')`

## GIT-003: gitlab review external user workflow

Fixture: `gitlab-review`.

1. `('visible', '!42')`

## AGENT-006: provider detected external user workflow

Fixture: `provider-detected`.

1. `('command', 'Agent Integrations')`
2. `('visible', 'Install')`
3. `('click', 'integration.claude.install')`
4. `('visible', 'Installed')`
5. `('target_visible', 'integration.claude.remove')`

## AGENT-007: provider installed external user workflow

Fixture: `provider-installed`.

1. `('command', 'Agent Integrations')`
2. `('visible', 'Installed')`
3. `('click', 'integration.claude.remove')`
4. `('target_visible', 'integration.claude.install')`

## AGENT-008: provider foreign external user workflow

Fixture: `provider-foreign`.

1. `('command', 'Agent Integrations')`
2. `('visible', 'will be preserved')`
3. `('disabled', 'integration.claude.install')`
4. `('home_file_text', '.claude/skills/jam/SKILL.md', 'User-owned foreign skill. Preserve these bytes.\n')`

## REMOTE-014: Enabling persistence changes the remote OS setting without restarting its sessions

Fixture: `remote-persistence-disabled`.

1. `('remote_shell',)`
2. `('remote_linger', 'no')`
3. `('remember_remote_workspace',)`
4. `('visible', 'Session persistence warning for Fixture', 60)`
5. `('click', 'Session persistence warning for Fixture', 'button')`
6. `('enabled', 'Enable Persistence', 'button')`
7. `('click', 'Enable Persistence', 'button')`
8. `('remote_linger', 'yes')`
9. `('absent', 'Session persistence warning for Fixture')`
10. `('remote_workspace_preserved',)`
11. `('remote_shell',)`

## MULTI-001: Two independent clients share live terminals; closing one preserves the other

Fixture: `isolated local installation`.

1. `('remember_layout',)`
2. `('remember_pids',)`
3. `('open_client', 'second')`
4. `('count', 'workspaces', 1)`
5. `('count', 'tabs', 1)`
6. `('count', 'panes', 1)`
7. `('same_layout',)`
8. `('same_pids',)`
9. `('run', 'printf second-client-alive; printf x >> shared-client-executions')`
10. `('use_client', 'primary')`
11. `('visible', 'second-client-alive')`
12. `('close_client', 'second')`
13. `('run', 'printf primary-client-alive; printf y >> shared-client-executions')`
14. `('output', 'primary-client-alive')`
15. `('file_text', 'shared-client-executions', 'xy')`
16. `('same_layout',)`
17. `('same_pids',)`

## MULTI-002: Saving settings in another client invalidates the first client's open draft

Fixture: `isolated local installation`.

1. `('remember_pids',)`
2. `('config_default', 'copy_on_select', True)`
3. `('settings', 'General')`
4. `('open_client', 'second')`
5. `('settings', 'General')`
6. `('click', 'Copy text on selection', 'toggle')`
7. `('save',)`
8. `('config', 'copy_on_select', False)`
9. `('use_client', 'primary')`
10. `('visible', 'Settings changed outside this window')`
11. `('disabled', 'Save')`
12. `('click', 'Cancel', 'button')`
13. `('settings', 'General')`
14. `('save',)`
15. `('config', 'copy_on_select', False)`
16. `('close_client', 'second')`
17. `('same_pids',)`

## MULTI-003: Tabs created and renamed in separate clients converge without replacing their shells

Fixture: `isolated local installation`.

1. `('open_client', 'second')`
2. `('command', 'New Tab')`
3. `('count', 'tabs', 2)`
4. `('remember_layout',)`
5. `('remember_pids',)`
6. `('use_client', 'primary')`
7. `('target_visible', 'Tab 2', 'button')`
8. `('context', 'Tab 2', 'button')`
9. `('click', 'Rename', 'menu')`
10. `('fill', 'Tab name', 'Shared client tab')`
11. `('key', 'ENTER')`
12. `('tab_name', 'Shared client tab')`
13. `('use_client', 'second')`
14. `('target_visible', 'Shared client tab', 'button')`
15. `('same_layout',)`
16. `('same_pids',)`
17. `('close_client', 'second')`
18. `('same_layout',)`
19. `('same_pids',)`

## MULTI-004: The focused client owns shared PTY geometry without inactive window resize churn

Fixture: `isolated local installation`.

1. `('resize', 1000, 660)`
2. `('remember_layout',)`
3. `('remember_pids',)`
4. `('geometry_probe', 120)`
5. `('geometry_record', 'primary')`
6. `('open_client', 'second')`
7. `('resize', 900, 580)`
8. `('geometry_differs', 'primary')`
9. `('geometry_record', 'second')`
10. `('use_client', 'primary')`
11. `('geometry_matches', 'primary')`
12. `('use_client', 'second')`
13. `('geometry_matches', 'second')`
14. `('close_client', 'second')`
15. `('geometry_matches', 'primary')`
16. `('geometry_stop',)`
17. `('same_layout',)`
18. `('same_pids',)`
19. `('run', 'printf geometry-owner-restored')`
20. `('output', 'geometry-owner-restored')`

## SERVER-005: A forced server update restores layout without replaying shell commands

Fixture: `remote-update-available`.

1. `('remote_run', 'printf x >> /home/fixture/project/server-executions')`
2. `('context', 'Fixture', 'machine')`
3. `('enabled', 'Update Server…', 'menu')`
4. `('click', 'Update Server…', 'menu')`
5. `('enabled', 'Update and Restart', 'button', 90)`
6. `('click', 'Update and Restart', 'button')`
7. `('remote_server_changed', 'update')`
8. `('remote_file_text', 'server-executions', 'x')`
9. `('remote_run', 'printf y >> /home/fixture/project/server-executions')`
10. `('remote_file_text', 'server-executions', 'xy')`

## SERVER-006: A scheduled update runs after the last remote shell exits

Fixture: `remote-update-available`.

1. `('remote_run', 'printf x >> /home/fixture/project/server-executions')`
2. `('context', 'Fixture', 'machine')`
3. `('enabled', 'Update Server…', 'menu')`
4. `('click', 'Update Server…', 'menu')`
5. `('enabled', 'Update When Sessions End', 'button', 90)`
6. `('click', 'Update When Sessions End', 'button')`
7. `('remote_exit',)`
8. `('remote_server_changed', 'update')`
9. `('remote_file_text', 'server-executions', 'x')`
10. `('remote_run', 'printf y >> /home/fixture/project/server-executions')`
11. `('remote_file_text', 'server-executions', 'xy')`

## SERVER-007: Restarting a remote server preserves layout and starts fresh working shells

Fixture: `remote-connected`.

1. `('remote_run', 'printf x >> /home/fixture/project/restart-executions')`
2. `('context', 'Fixture', 'machine')`
3. `('enabled', 'Restart Server…', 'menu')`
4. `('click', 'Restart Server…', 'menu')`
5. `('visible', 'Restart Server — Fixture')`
6. `('visible', '1 running terminal')`
7. `('click', 'Cancel', 'button')`
8. `('remote_workspace_preserved',)`
9. `('context', 'Fixture', 'machine')`
10. `('click', 'Restart Server…', 'menu')`
11. `('enabled', 'Restart Server', 'button')`
12. `('click', 'Restart Server', 'button')`
13. `('remote_server_changed', 'restart')`
14. `('remote_file_text', 'restart-executions', 'x')`
15. `('remote_run', 'printf y >> /home/fixture/project/restart-executions')`
16. `('remote_file_text', 'restart-executions', 'xy')`

## SERVER-008: Cancelling a scheduled server update prevents replacement after sessions end

Fixture: `remote-update-available`.

1. `('remote_run', 'printf x >> /home/fixture/project/cancelled-update-executions')`
2. `('context', 'Fixture', 'machine')`
3. `('enabled', 'Update Server…', 'menu')`
4. `('click', 'Update Server…', 'menu')`
5. `('enabled', 'Update When Sessions End', 'button', 90)`
6. `('click', 'Update When Sessions End', 'button')`
7. `('context', 'Fixture', 'machine')`
8. `('enabled', 'Cancel Scheduled Update', 'menu')`
9. `('click', 'Cancel Scheduled Update', 'menu')`
10. `('context', 'Fixture', 'machine')`
11. `('absent', 'Cancel Scheduled Update')`
12. `('key', 'ESCAPE')`
13. `('remote_exit',)`
14. `('remote_sessions_exited',)`
15. `('remote_server_stable', 10)`
16. `('remote_workspace_preserved', 'exited')`
17. `('remote_file_text', 'cancelled-update-executions', 'x')`

## VISUAL-001: Actual light terminal pixels remain legible after reopening the client

Fixture: `isolated local installation`.

Behaviors: `rendering`.

1. `('resize', 900, 580)`
2. `('remember_pids',)`
3. `('remember_layout',)`
4. `('settings', 'Appearance')`
5. `('click', 'Light')`
6. `('save',)`
7. `('config', 'appearance', 'light')`
8. `('run', "printf '\\033[2J\\033[H\\116\\101\\124\\111\\126\\105\\040\\124\\105\\122\\115\\111\\116\\101\\114\\040\\067\\064\\062\\071\\n'")`
9. `('visible', 'NATIVE TERMINAL 7429')`
10. `('visual_text', 'NATIVE TERMINAL 7429', 'light')`
11. `('relaunch',)`
12. `('visual_text', 'NATIVE TERMINAL 7429', 'light')`
13. `('same_layout',)`
14. `('same_pids',)`

## VISUAL-002: Actual dark terminal pixels remain legible after reopening the client

Fixture: `isolated local installation`.

Behaviors: `rendering`.

1. `('resize', 900, 580)`
2. `('remember_pids',)`
3. `('remember_layout',)`
4. `('settings', 'Appearance')`
5. `('click', 'Dark')`
6. `('save',)`
7. `('config', 'appearance', 'dark')`
8. `('run', "printf '\\033[2J\\033[H\\116\\101\\124\\111\\126\\105\\040\\124\\105\\122\\115\\111\\116\\101\\114\\040\\067\\064\\062\\071\\n'")`
9. `('visible', 'NATIVE TERMINAL 7429')`
10. `('visual_text', 'NATIVE TERMINAL 7429', 'dark')`
11. `('relaunch',)`
12. `('visual_text', 'NATIVE TERMINAL 7429', 'dark')`
13. `('same_layout',)`
14. `('same_pids',)`

## VISUAL-003: Resizing preserves actual rendered terminal text and its live shell

Fixture: `isolated local installation`.

Behaviors: `rendering`.

1. `('resize', 1000, 660)`
2. `('remember_layout',)`
3. `('remember_pids',)`
4. `('run', "printf '\\033[2J\\033[H\\122\\105\\116\\104\\105\\122\\040\\101\\106\\124\\105\\122\\040\\122\\105\\123\\111\\132\\105\\040\\065\\070\\063\\067\\n'")`
5. `('visual_text', 'RENDER AFTER RESIZE 5837')`
6. `('resize', 900, 580)`
7. `('visual_text', 'RENDER AFTER RESIZE 5837')`
8. `('same_layout',)`
9. `('same_pids',)`

## UPDATE-013: A new terminal in another client invalidates the prepared upgrade confirmation

Fixture: `update-available`.

1. `('click', 'Upgrade available')`
2. `('enabled', 'Upgrade and Restart', 'button')`
3. `('open_client', 'second')`
4. `('command', 'New Tab')`
5. `('count', 'tabs', 2)`
6. `('remember_layout',)`
7. `('remember_pids',)`
8. `('use_client', 'primary')`
9. `('click', 'Upgrade and Restart', 'button')`
10. `('visible', 'Sessions changed after confirmation')`
11. `('installed_version', '0.0.4')`
12. `('same_layout',)`
13. `('same_pids',)`
14. `('close_client', 'second')`
15. `('same_layout',)`
16. `('same_pids',)`

## TERM-010: Opening the requested directory does not show a spurious launch error

Fixture: `isolated local installation`.

1. `('count', 'workspaces', 1)`
2. `('run', 'pwd; printf launch-directory-ready')`
3. `('output', 'launch-directory-ready')`
4. `('output_repo',)`
5. `('absent', 'Could not open the launch directory')`

## SELECT-001: copy_on_select=False controls physical drag selection and explicit Copy

Fixture: `isolated local installation`.

1. `('resize', 900, 580)`
2. `('remember_layout',)`
3. `('remember_pids',)`
4. `('settings', 'General')`
5. `('click', 'Copy text on selection', 'toggle')`
6. `('save',)`
7. `('config', 'copy_on_select', False)`
8. `('run', "printf '\\033[2J\\033[H\\123\\105\\114\\105\\103\\124\\111\\117\\116\\n'")`
9. `('clipboard', 'selection clipboard sentinel')`
10. `('select_word', 'SELECTION')`
11. `('clipboard_stable', 'selection clipboard sentinel')`
12. `('copy',)`
13. `('clipboard_equals', 'SELECTION')`
14. `('same_layout',)`
15. `('same_pids',)`

## SELECT-002: copy_on_select=True controls physical drag selection and explicit Copy

Fixture: `isolated local installation`.

1. `('resize', 900, 580)`
2. `('remember_layout',)`
3. `('remember_pids',)`
4. `('settings', 'General')`
5. `('save',)`
6. `('config', 'copy_on_select', True)`
7. `('run', "printf '\\033[2J\\033[H\\123\\105\\114\\105\\103\\124\\111\\117\\116\\n'")`
8. `('clipboard', 'selection clipboard sentinel')`
9. `('select_word', 'SELECTION')`
10. `('clipboard_equals', 'SELECTION')`
11. `('copy',)`
12. `('clipboard_equals', 'SELECTION')`
13. `('same_layout',)`
14. `('same_pids',)`

## WT-010: Cancelling checkout closure preserves files, layout and running terminals

Fixture: `dirty-checkout`.

1. `('remember_layout',)`
2. `('remember_pids',)`
3. `('context', 'Fixture checkout')`
4. `('click', 'Close Workspace', 'menu')`
5. `('visible', 'Close workspace?')`
6. `('click', 'Cancel', 'button')`
7. `('same_layout',)`
8. `('same_pids',)`
9. `('file_text', '../Fixture checkout/dirty.txt', 'Keep this uncommitted work\n')`
10. `('git_branch', 'feature/existing')`

## WT-011: Closing a checkout preserves its dirty files and branch

Fixture: `dirty-checkout`.

1. `('remember_pids',)`
2. `('context', 'Fixture checkout')`
3. `('click', 'Close Workspace', 'menu')`
4. `('visible', 'Close workspace?')`
5. `('click', 'Close', 'button')`
6. `('count', 'workspaces', 1)`
7. `('count', 'panes', 1)`
8. `('remaining_pids',)`
9. `('file_text', '../Fixture checkout/dirty.txt', 'Keep this uncommitted work\n')`
10. `('git_branch', 'feature/existing')`
11. `('run', 'pwd')`
12. `('output_repo',)`

## WT-014: Disabling checkout deletion removes its action across client relaunch

Fixture: `dirty-checkout`.

1. `('remember_layout',)`
2. `('remember_pids',)`
3. `('settings', 'General')`
4. `('click', 'Allow deleting checkout files', 'toggle')`
5. `('save',)`
6. `('config', 'allow_workspace_deletion', False)`
7. `('context', 'Fixture checkout')`
8. `('target_visible', 'Close Workspace', 'menu')`
9. `('absent', 'Delete Checkout…')`
10. `('key', 'ESCAPE')`
11. `('relaunch',)`
12. `('config', 'allow_workspace_deletion', False)`
13. `('context', 'Fixture checkout')`
14. `('target_visible', 'Close Workspace', 'menu')`
15. `('absent', 'Delete Checkout…')`
16. `('key', 'ESCAPE')`
17. `('same_layout',)`
18. `('same_pids',)`
19. `('file_text', '../Fixture checkout/dirty.txt', 'Keep this uncommitted work\n')`
20. `('git_branch', 'feature/existing')`

## WT-015: Re-enabling checkout deletion restores its action without deleting on cancellation

Fixture: `dirty-checkout`.

1. `('remember_layout',)`
2. `('remember_pids',)`
3. `('settings', 'General')`
4. `('click', 'Allow deleting checkout files', 'toggle')`
5. `('save',)`
6. `('config', 'allow_workspace_deletion', False)`
7. `('context', 'Fixture checkout')`
8. `('target_visible', 'Close Workspace', 'menu')`
9. `('absent', 'Delete Checkout…')`
10. `('key', 'ESCAPE')`
11. `('relaunch',)`
12. `('config', 'allow_workspace_deletion', False)`
13. `('context', 'Fixture checkout')`
14. `('target_visible', 'Close Workspace', 'menu')`
15. `('absent', 'Delete Checkout…')`
16. `('key', 'ESCAPE')`
17. `('settings', 'General')`
18. `('click', 'Allow deleting checkout files', 'toggle')`
19. `('save',)`
20. `('config', 'allow_workspace_deletion', True)`
21. `('context', 'Fixture checkout')`
22. `('click', 'Delete Checkout…', 'menu')`
23. `('visible', 'Delete checkout?')`
24. `('click', 'Cancel', 'button')`
25. `('same_layout',)`
26. `('same_pids',)`
27. `('file_text', '../Fixture checkout/dirty.txt', 'Keep this uncommitted work\n')`
28. `('git_branch', 'feature/existing')`

## WT-012: Cancelling force deletion preserves dirty files, layout and running terminals

Fixture: `dirty-checkout`.

1. `('remember_layout',)`
2. `('remember_pids',)`
3. `('context', 'Fixture checkout')`
4. `('click', 'Delete Checkout…', 'menu')`
5. `('visible', 'Delete checkout?')`
6. `('click', 'Delete', 'button')`
7. `('visible', 'Force delete checkout?')`
8. `('visible', 'Uncommitted and untracked files will be permanently lost.')`
9. `('click', 'Cancel', 'button')`
10. `('same_layout',)`
11. `('same_pids',)`
12. `('file_text', '../Fixture checkout/dirty.txt', 'Keep this uncommitted work\n')`
13. `('git_branch', 'feature/existing')`

## WT-013: Force deletion removes only the checkout and preserves its branch

Fixture: `dirty-checkout`.

1. `('remember_layout',)`
2. `('remember_pids',)`
3. `('context', 'Fixture checkout')`
4. `('click', 'Delete Checkout…', 'menu')`
5. `('visible', 'Delete checkout?')`
6. `('click', 'Delete', 'button')`
7. `('visible', 'Force delete checkout?')`
8. `('visible', 'Uncommitted and untracked files will be permanently lost.')`
9. `('click', 'Force Delete', 'button')`
10. `('count', 'workspaces', 1)`
11. `('count', 'panes', 1)`
12. `('remaining_pids',)`
13. `('path_absent', '../Fixture checkout')`
14. `('file_text', 'tracked.txt', 'first\nsecond\n')`
15. `('run', 'pwd')`
16. `('output_repo',)`
17. `('git_branch', 'feature/existing')`

## COORD-007: Start a Claude coordinator through its workspace menu

Fixture: `provider-detected`.

1. `('context', 'Fixture')`
2. `('click', 'Add Coordinator', 'menu')`
3. `('click', 'Claude', 'menu')`
4. `('visible', 'fixture-agent-resumed')`
5. `('agent_field', 'provider', 'claude')`

## COORD-008: Start a Codex coordinator through its workspace menu

Fixture: `provider-detected`.

1. `('context', 'Fixture')`
2. `('click', 'Add Coordinator', 'menu')`
3. `('click', 'Codex', 'menu')`
4. `('visible', 'fixture-agent-resumed')`
5. `('agent_field', 'provider', 'codex')`

## COORD-009: Closing the selected coordinator returns to its parent's active shell

Fixture: `single-coordinator`.

1. `('click', 'Fixture', 'row')`
2. `('command', 'New Tab')`
3. `('target_visible', 'Tab 2', 'button')`
4. `('run', 'slot=second')`
5. `('click', 'Coordinator', 'row')`
6. `('command', 'Close Pane')`
7. `('visible', 'Close coordinator?')`
8. `('click', 'Cancel', 'button')`
9. `('target_visible', 'Coordinator', 'row')`
10. `('count', 'panes', 3)`
11. `('context', 'Coordinator', 'row')`
12. `('disabled', 'Resume', 'menu')`
13. `('target_visible', 'Tint', 'menu')`
14. `('click', 'Close Coordinator', 'menu')`
15. `('visible', 'Close coordinator?')`
16. `('click', 'Close', 'button')`
17. `('no_control', 'Coordinator', 'row')`
18. `('absent', 'pane missing')`
19. `('count', 'workspaces', 1)`
20. `('count', 'tabs', 2)`
21. `('count', 'panes', 2)`
22. `('target_visible', 'New Tab', 'button')`
23. `('run_focused', 'printf \'%s\' "$slot" > after-coordinator-close')`
24. `('file_text', 'after-coordinator-close', 'second')`

## COORD-013: A stopped coordinator resumes from its row menu and can be closed from the parent

Fixture: `stopped-coordinator`.

1. `('click', 'Coordinator', 'row')`
2. `('visible', 'Coordinator stopped')`
3. `('context', 'Coordinator', 'row')`
4. `('enabled', 'Resume', 'menu')`
5. `('click', 'Resume', 'menu')`
6. `('visible', 'fixture-agent-resumed')`
7. `('click', 'Fixture', 'row')`
8. `('run', 'slot=parent')`
9. `('context', 'Coordinator', 'row')`
10. `('disabled', 'Resume', 'menu')`
11. `('click', 'Close Coordinator', 'menu')`
12. `('visible', 'Close coordinator?')`
13. `('click', 'Close', 'button')`
14. `('no_control', 'Coordinator', 'row')`
15. `('absent', 'pane missing')`
16. `('count', 'panes', 1)`
17. `('run_focused', 'printf \'%s\' "$slot" > after-background-close')`
18. `('file_text', 'after-background-close', 'parent')`

## COORD-010: Resume retains the conversation without submitting input

Fixture: `single-coordinator`.

1. `('remember_agent_session',)`
2. `('remember_provider_inputs',)`
3. `('settings', 'Tasks and Agents')`
4. `('click', 'Pause')`
5. `('visible', 'Resume')`
6. `('agent_field', 'paused', True)`
7. `('click', 'Resume')`
8. `('agent_field', 'paused', False)`
9. `('agent_field', 'ready', True)`
10. `('same_agent_session',)`
11. `('provider_inputs_unchanged',)`

## COORD-011: Instructions include the workspace's actual instruction file

Fixture: `single-coordinator`.

1. `('settings', 'Tasks and Agents')`
2. `('click', 'Instructions')`
3. `('visible', 'Fixture instruction: preserve user work.')`

## COORD-012: Finished reviewed work is hidden until archived history is requested

Fixture: `archived-task`.

1. `('settings', 'Tasks and Agents')`
2. `('absent', 'Fixture task objective')`
3. `('click', 'Include archived')`
4. `('visible', 'Fixture task objective')`
5. `('visible', 'Archived · done')`

## AGENT-009: Installing and removing claude integration preserves the user's hooks and settings

Fixture: `provider-custom-hooks`.

1. `('command', 'Agent Integrations')`
2. `('click', 'integration.claude.install')`
3. `('target_visible', 'integration.claude.remove')`
4. `('home_json_contains', '.claude/settings.json', {'fixture_user_setting': {'keep': True}, 'hooks': {'SessionStart': [{'matcher': '', 'hooks': [{'type': 'command', 'command': 'printf fixture-user-hook'}]}]}})`
5. `('click', 'integration.claude.remove')`
6. `('target_visible', 'integration.claude.install')`
7. `('home_json_equals', '.claude/settings.json', {'fixture_user_setting': {'keep': True}, 'hooks': {'SessionStart': [{'matcher': '', 'hooks': [{'type': 'command', 'command': 'printf fixture-user-hook'}]}]}})`

## AGENT-010: Installing and removing codex integration preserves the user's hooks and settings

Fixture: `provider-custom-hooks`.

1. `('command', 'Agent Integrations')`
2. `('click', 'integration.codex.install')`
3. `('target_visible', 'integration.codex.remove')`
4. `('home_json_contains', '.codex/hooks.json', {'fixture_user_setting': {'keep': True}, 'hooks': {'SessionStart': [{'matcher': '', 'hooks': [{'type': 'command', 'command': 'printf fixture-user-hook'}]}]}})`
5. `('click', 'integration.codex.remove')`
6. `('target_visible', 'integration.codex.install')`
7. `('home_json_equals', '.codex/hooks.json', {'fixture_user_setting': {'keep': True}, 'hooks': {'SessionStart': [{'matcher': '', 'hooks': [{'type': 'command', 'command': 'printf fixture-user-hook'}]}]}})`

## IDENTITY-001: Reported Codex identity survives activity acknowledgement and clear

Fixture: `isolated local installation`.

Behaviors: `identity`.

1. `('program_identity', 'codex')`
2. `('pane_field', 'agent_provider', 'codex')`
3. `('pane_field', 'agent_source', 'reported')`
4. `('pane_field', 'agent_role', None)`
5. `('visible', 'Codex')`
6. `('program_phase', 'done')`
7. `('pane_field', 'status', 'done')`
8. `('click', 'Terminal', 'terminal')`
9. `('pane_field', 'status', 'unknown')`
10. `('pane_field', 'agent_provider', 'codex')`
11. `('visible', 'Codex')`
12. `('program_phase', 'clear')`
13. `('pane_field', 'agent_provider', 'codex')`
14. `('program_phase', 'exit')`
15. `('pane_field', 'agent_provider', None)`
16. `('pane_field', 'agent_source', None)`
17. `('run', 'printf identity-returned-to-shell')`
18. `('output', 'identity-returned-to-shell')`

## IDENTITY-002: Reported Claude identity survives activity acknowledgement and clear

Fixture: `isolated local installation`.

Behaviors: `identity`.

1. `('program_identity', 'claude-code')`
2. `('pane_field', 'agent_provider', 'claude')`
3. `('pane_field', 'agent_source', 'reported')`
4. `('pane_field', 'agent_role', None)`
5. `('visible', 'Claude')`
6. `('program_phase', 'done')`
7. `('pane_field', 'status', 'done')`
8. `('click', 'Terminal', 'terminal')`
9. `('pane_field', 'status', 'unknown')`
10. `('pane_field', 'agent_provider', 'claude')`
11. `('visible', 'Claude')`
12. `('program_phase', 'clear')`
13. `('pane_field', 'agent_provider', 'claude')`
14. `('program_phase', 'exit')`
15. `('pane_field', 'agent_provider', None)`
16. `('pane_field', 'agent_source', None)`
17. `('run', 'printf identity-returned-to-shell')`
18. `('output', 'identity-returned-to-shell')`

## IDENTITY-003: A terminal title mentioning a provider does not register an agent

Fixture: `isolated local installation`.

Behaviors: `identity`.

1. `('run', "printf '\\033]0;codex build report\\007'")`
2. `('pane_field', 'agent_provider', None)`
3. `('pane_field', 'agent_source', None)`
4. `('pane_field', 'agent_role', None)`
5. `('run', 'printf title-is-not-an-agent')`
6. `('output', 'title-is-not-an-agent')`

## IDENTITY-004: A client relaunch retains reported identity while a server restart clears it

Fixture: `isolated local installation`.

Behaviors: `identity`.

1. `('remember_layout',)`
2. `('remember_pids',)`
3. `('program_identity', 'codex')`
4. `('pane_field', 'agent_provider', 'codex')`
5. `('pane_field', 'agent_source', 'reported')`
6. `('relaunch',)`
7. `('same_pids',)`
8. `('pane_field', 'agent_provider', 'codex')`
9. `('pane_field', 'agent_source', 'reported')`
10. `('restart_server',)`
11. `('same_layout',)`
12. `('pane_field', 'agent_provider', None)`
13. `('pane_field', 'agent_source', None)`
14. `('run', 'printf restarted-plain-shell')`
15. `('output', 'restarted-plain-shell')`

## IDENTITY-005: A registered coordinator shows its provider and role in the terminal header

Fixture: `single-coordinator`.

Behaviors: `identity`.

1. `('click', 'Coordinator', 'row')`
2. `('visible', 'fixture-agent-resumed')`
3. `('visible', 'Codex · Coordinator')`
4. `('agent_field', 'provider', 'codex')`
5. `('registered_pane_fields', {'agent_provider': 'codex', 'agent_source': 'registered', 'agent_role': 'coordinator'})`

## IMAGE-002: TIFF paste writes a private image on the local host

Fixture: `isolated local installation`.

Behaviors: `images`.

1. `('run', 'true')`
2. `('clipboard_image', 'tiff', True, False)`
3. `('type_shell_command', "printf '%s\\n' ")`
4. `('paste',)`
5. `('type_shell_command', 'queued-after-image > image-path.txt')`
6. `('key', 'ENTER')`
7. `('image_paste_result', 'tiff', False)`

## IMAGE-003: PNG paste writes a private image on the remote host

Fixture: `remote-connected`.

Behaviors: `images`.

1. `('remote_shell',)`
2. `('clipboard_image', 'png', True, False)`
3. `('type_terminal', "printf '%s\\n' ")`
4. `('paste',)`
5. `('type_terminal', 'queued-after-image > image-path.txt')`
6. `('key', 'ENTER')`
7. `('image_paste_result', 'png', True)`

## IMAGE-004: Control-V in a reported agent pane pastes the image before queued input

Fixture: `isolated local installation`.

Behaviors: `images`, `identity`.

1. `('program_identity', 'codex', 'image-arguments')`
2. `('pane_field', 'agent_source', 'reported')`
3. `('clipboard_image', 'png', True, False)`
4. `('chord', 'ctrl+v')`
5. `('type_terminal', 'queued-after-image')`
6. `('key', 'ENTER')`
7. `('image_paste_result', 'png', False)`

## IMAGE-005: Oversized clipboard image is rejected without typing into the terminal

Fixture: `isolated local installation`.

Behaviors: `images`.

1. `('probe',)`
2. `('clipboard_image', 'png', True, True)`
3. `('paste',)`
4. `('visible', 'Clipboard image is too large')`
5. `('probe_no_input',)`
6. `('probe_key', 'x')`
7. `('probe_hex', '78')`

## IMAGE-006: A server without image capability leaves its terminal usable

Fixture: `remote-limited`.

Behaviors: `images`.

1. `('remote_shell',)`
2. `('clipboard_image', 'png', True, False)`
3. `('paste',)`
4. `('visible', 'Image pasting needs an updated Jam server on this machine')`
5. `('remote_shell', 'printf image-error-shell-usable')`
6. `('remote_workspace_preserved',)`

## CREATE-001: Failed worktree creation can be retried once after its base ref is repaired

Fixture: `isolated local installation`.

Behaviors: `creation`.

1. `('command', 'New Worktree')`
2. `('fill', 'Branch name', 'creation-retry')`
3. `('fill', 'Base revision', 'repairable-base')`
4. `('click', 'Create', 'button')`
5. `('enabled', 'Retry', 'button')`
6. `('enabled', 'Dismiss', 'button')`
7. `('settle_count', 'workspaces', 1)`
8. `('git_no_branch', 'creation-retry')`
9. `('git_update_ref', 'repairable-base')`
10. `('click', 'Retry', 'button')`
11. `('created_workspace', 'wt/Project ü with spaces/creation-retry', False)`
12. `('run', 'printf new-worktree-ready > creation-result.txt')`
13. `('home_file_text', 'wt/Project ü with spaces/creation-retry/creation-result.txt', 'new-worktree-ready')`
14. `('settle_count', 'workspaces', 2)`
15. `('git_branch', 'creation-retry')`

## CREATE-002: Dismissing a failed worktree restores the previous usable terminal

Fixture: `isolated local installation`.

Behaviors: `creation`.

1. `('remember_layout',)`
2. `('remember_pids',)`
3. `('command', 'New Worktree')`
4. `('fill', 'Branch name', 'creation-dismiss')`
5. `('fill', 'Base revision', 'invalid-creation-base')`
6. `('click', 'Create', 'button')`
7. `('enabled', 'Retry', 'button')`
8. `('click', 'Dismiss', 'button')`
9. `('absent', 'Retry')`
10. `('same_layout',)`
11. `('same_pids',)`
12. `('git_no_branch', 'creation-dismiss')`
13. `('run', 'printf creation-dismissed')`
14. `('output', 'creation-dismissed')`

## CREATE-003: A capability-limited remote creates one workspace in the remote home

Fixture: `remote-limited`.

Behaviors: `creation`, `creation-recovery`.

1. `('remote_shell',)`
2. `('command', 'New Workspace')`
3. `('created_workspace', '/home/fixture', True)`
4. `('visible', 'fixture@jam-fixture:~$', 90)`
5. `('type_shell_command', 'printf \'%s:%s\' "$PWD" remote-creation-ready > /home/fixture/project/creation-result.txt')`
6. `('key', 'ENTER')`
7. `('remote_file_text', 'creation-result.txt', '/home/fixture:remote-creation-ready')`

## TAKEOVER-002: A legacy server keeps its shells after cancellation and replaces them on explicit takeover

Fixture: `remote-legacy`.

Behaviors: `takeover`.

1. `('visible', 'Takeover required', 60)`
2. `('context', 'Fixture', 'machine')`
3. `('click', 'Take Over Server…', 'menu')`
4. `('visible', 'Take over the server on Fixture?')`
5. `('visible', 'Running terminals will stop')`
6. `('enabled', 'Take Over and Reconnect', 'button')`
7. `('click', 'Cancel', 'button')`
8. `('remote_workspace_preserved',)`
9. `('remote_server_stable', 2)`
10. `('visible', 'Takeover required', 60)`
11. `('context', 'Fixture', 'machine')`
12. `('click', 'Take Over Server…', 'menu')`
13. `('enabled', 'Take Over and Reconnect', 'button')`
14. `('click', 'Take Over and Reconnect', 'button')`
15. `('visible', 'Remote project', 120)`
16. `('click', 'Remote project', 'row')`
17. `('remote_server_changed', 'takeover')`
18. `('remote_file_text', 'takeover-executions', 'x')`
19. `('remote_shell', 'printf y >> takeover-executions')`
20. `('remote_file_text', 'takeover-executions', 'xy')`

## DIAG-001: Inspecting an unresponsive local server preserves its daemon and live shell

Fixture: `isolated local installation`.

Behaviors: `diagnostics`.

1. `('remember_layout',)`
2. `('remember_pids',)`
3. `('suspend_daemon',)`
4. `('server_unresponsive',)`
5. `('click', 'Local', 'machine')`
6. `('absent', 'Server — Local')`
7. `('context', 'Local', 'machine')`
8. `('visible', 'Offline', 60)`
9. `('absent', 'Take Over Server…')`
10. `('absent', 'Server update required')`
11. `('disabled', 'Restart Server…', 'menu')`
12. `('click', 'Server Details…', 'menu')`
13. `('visible', 'Server — Local')`
14. `('visible', 'without stopping running sessions')`
15. `('visible', 'Local server is not responding')`
16. `('enabled', 'Retry', 'button')`
17. `('click', 'Retry', 'button')`
18. `('enabled', 'Retry', 'button')`
19. `('visible', 'without stopping running sessions')`
20. `('resume_daemon',)`
21. `('absent', 'Server — Local')`
22. `('same_layout',)`
23. `('same_pids',)`
24. `('run', 'printf daemon-recovered-without-restart')`
25. `('output', 'daemon-recovered-without-restart')`

## DIAG-002: A broken SSH path exposes inspection and Retry without enabling destructive actions

Fixture: `remote-creation-transport`.

Behaviors: `diagnostics`.

1. `('remote_shell',)`
2. `('peer_transport', True)`
3. `('visible', 'Server unavailable', 60)`
4. `('context', 'Fixture', 'machine')`
5. `('disabled', 'Update Server…', 'menu')`
6. `('disabled', 'Restart Server…', 'menu')`
7. `('absent', 'Take Over Server…')`
8. `('click', 'Server Details…', 'menu')`
9. `('visible', 'Server — Fixture')`
10. `('visible', 'without stopping running sessions')`
11. `('enabled', 'Retry', 'button')`
12. `('click', 'Retry', 'button')`
13. `('enabled', 'Retry', 'button')`
14. `('remote_workspace_preserved',)`
15. `('remote_server_stable', 2)`
16. `('peer_transport', False)`
17. `('absent', 'Server — Fixture', 90)`
18. `('remote_shell',)`
19. `('remote_workspace_preserved',)`

## UPDATE-SETTINGS-001: Settings prepares and cancels one managed upgrade sheet

Fixture: `update-available`.

Behaviors: `update-settings`.

1. `('remember_layout',)`
2. `('remember_pids',)`
3. `('settings', 'General')`
4. `('click', 'Check for Updates…', 'button')`
5. `('visible', '0.0.5 is available')`
6. `('enabled', 'Upgrade…', 'button')`
7. `('click', 'Upgrade…', 'button')`
8. `('single_sheet', 'Jam 0.0.5')`
9. `('enabled', 'Upgrade and Restart', 'button')`
10. `('click', 'Cancel', 'button')`
11. `('no_control', 'Upgrade and Restart', 'button')`
12. `('installed_version', '0.0.4')`
13. `('same_layout',)`
14. `('same_pids',)`

## ACCOUNT-001: A configured login appears without any active agent session

Fixture: `usage-configured-login`.

Behaviors: `accounts`.

1. `('target_visible', 'Show Codex usage details', 'button')`
2. `('no_control', 'Show usage details', 'button')`
3. `('click', 'Show Codex usage details', 'button')`
4. `('visible', 'Codex usage')`
5. `('visible', 'fixture@example.invalid')`
6. `('target_visible', 'Done', 'button')`
7. `('key', 'ESCAPE')`
8. `('pane_field', 'agent_provider', None)`
9. `('run', 'printf configured-account-shell-usable')`
10. `('output', 'configured-account-shell-usable')`

## RENDER-001: Synchronized output hides partial redraws

Fixture: `isolated local installation`.

Behaviors: `rendering`.

1. `('remember_pids',)`
2. `('synchronized_frames', 'complete')`
3. `('run', 'printf input-after-synchronized-output')`
4. `('output', 'input-after-synchronized-output')`
5. `('same_pids',)`

## RENDER-002: An unterminated synchronized redraw releases its frame after the deadline

Fixture: `isolated local installation`.

Behaviors: `rendering`.

1. `('remember_pids',)`
2. `('synchronized_frames', 'timeout')`
3. `('run', 'printf input-after-synchronized-output')`
4. `('output', 'input-after-synchronized-output')`
5. `('same_pids',)`

## RENDER-003: A focused terminal renders steady, blinking and concealed cursor states

Fixture: `isolated local installation`.

Behaviors: `rendering`.

1. `('remember_pids',)`
2. `('cursor_frames',)`
3. `('run', 'printf input-after-cursor-changes')`
4. `('output', 'input-after-cursor-changes')`
5. `('same_pids',)`

## SIDEBAR-001: A narrow inset sidebar keeps the status legible beside a long machine name

Fixture: `remote-long-sidebar`.

Behaviors: `rendering`, `diagnostics`.

1. `('remote_shell',)`
2. `('resize', 840, 560)`
3. `('peer_transport', True)`
4. `('visible', 'Server unavailable', 60)`
5. `('sidebar_status_pixels', 'Fixture diagnostics with a name that exceeds the narrow sidebar', 'Server unavailable')`
6. `('peer_transport', False)`
7. `('remote_shell',)`
8. `('absent', 'Server unavailable')`
9. `('remote_workspace_preserved',)`

## CREATE-004: A pending worktree becomes one selected workspace with a usable terminal

Fixture: `isolated local installation`.

Behaviors: `creation`.

1. `('hold_worktree_checkout',)`
2. `('command', 'New Worktree')`
3. `('fill', 'Branch name', 'pending-creation')`
4. `('fill', 'Base revision', 'HEAD')`
5. `('click', 'Create', 'button')`
6. `('checkout_pending',)`
7. `('visible', 'Opening workspace')`
8. `('release_worktree_checkout',)`
9. `('created_workspace', 'wt/Project ü with spaces/pending-creation', False)`
10. `('absent', 'Opening workspace')`
11. `('run', 'printf pending-worktree-ready > creation-result.txt')`
12. `('home_file_text', 'wt/Project ü with spaces/pending-creation/creation-result.txt', 'pending-worktree-ready')`
13. `('settle_count', 'workspaces', 2)`

## CREATE-005: An interrupted creation resumes its existing operation after Retry

Fixture: `isolated local installation`.

Behaviors: `creation`, `creation-recovery`.

1. `('hold_worktree_checkout',)`
2. `('command', 'New Worktree')`
3. `('fill', 'Branch name', 'pending-creation')`
4. `('fill', 'Base revision', 'HEAD')`
5. `('click', 'Create', 'button')`
6. `('checkout_pending',)`
7. `('visible', 'Opening workspace')`
8. `('suspend_daemon',)`
9. `('visible', 'Retry', 35)`
10. `('resume_daemon',)`
11. `('release_worktree_checkout',)`
12. `('click', 'Retry', 'button')`
13. `('created_workspace', 'wt/Project ü with spaces/pending-creation', False)`
14. `('absent', 'Opening workspace')`
15. `('run', 'printf pending-worktree-ready > creation-result.txt')`
16. `('home_file_text', 'wt/Project ü with spaces/pending-creation/creation-result.txt', 'pending-worktree-ready')`
17. `('settle_count', 'workspaces', 2)`

## CLOSE-001: A workspace with no live terminals closes without a confirmation

Fixture: `isolated local installation`.

Behaviors: `focus-close`.

1. `('write_config', 'close_empty_tabs = false\nclose_empty_workspaces = false\n')`
2. `('relaunch',)`
3. `('type_terminal', 'exit')`
4. `('key', 'ENTER')`
5. `('live_panes', 0)`
6. `('visible', 'Start Shell')`
7. `('count', 'workspaces', 1)`
8. `('command', 'Close Workspace')`
9. `('count', 'workspaces', 0)`
10. `('absent', 'Close project and its open worktrees?')`
11. `('settle_count', 'workspaces', 0)`
12. `('file_text', 'tracked.txt', 'first\nsecond\n')`

## CLOSE-002: A live worktree requires confirmation before closing an empty project

Fixture: `dirty-checkout`.

Behaviors: `focus-close`.

1. `('write_config', 'close_empty_tabs = false\nclose_empty_workspaces = false\n')`
2. `('relaunch',)`
3. `('click', 'Fixture', 'row')`
4. `('type_terminal', 'exit')`
5. `('key', 'ENTER')`
6. `('visible', 'Start Shell')`
7. `('remember_pids',)`
8. `('live_panes', 1)`
9. `('context', 'Fixture', 'row')`
10. `('click', 'Close Workspace', 'menu')`
11. `('visible', 'Close project and its open worktrees?')`
12. `('click', 'Cancel', 'button')`
13. `('same_pids',)`
14. `('context', 'Fixture', 'row')`
15. `('click', 'Close Workspace', 'menu')`
16. `('visible', 'Close project and its open worktrees?')`
17. `('click', 'Close', 'button')`
18. `('count', 'workspaces', 0)`
19. `('settle_count', 'workspaces', 0)`
20. `('settle_count', 'panes', 0)`
21. `('file_text', 'tracked.txt', 'first\nsecond\n')`
22. `('file_text', '../Fixture checkout/dirty.txt', 'Keep this uncommitted work\n')`
23. `('git_branch', 'feature/existing')`

## CLOSE-003: A live coordinator requires confirmation before closing its otherwise empty project

Fixture: `single-coordinator`.

Behaviors: `focus-close`.

1. `('write_config', 'close_empty_tabs = false\nclose_empty_workspaces = false\n')`
2. `('relaunch',)`
3. `('click', 'Fixture', 'row')`
4. `('type_terminal', 'exit')`
5. `('key', 'ENTER')`
6. `('visible', 'Start Shell')`
7. `('remember_pids',)`
8. `('live_panes', 1)`
9. `('context', 'Fixture', 'row')`
10. `('click', 'Close Workspace', 'menu')`
11. `('visible', 'Close project and its open worktrees?')`
12. `('click', 'Cancel', 'button')`
13. `('same_pids',)`
14. `('context', 'Fixture', 'row')`
15. `('click', 'Close Workspace', 'menu')`
16. `('visible', 'Close project and its open worktrees?')`
17. `('click', 'Close', 'button')`
18. `('count', 'workspaces', 0)`
19. `('settle_count', 'workspaces', 0)`
20. `('settle_count', 'panes', 0)`
21. `('file_text', 'tracked.txt', 'first\nsecond\n')`

## CLOSE-004: A project and worktree with no live terminals close together without confirmation

Fixture: `dirty-checkout`.

Behaviors: `focus-close`.

1. `('write_config', 'close_empty_tabs = false\nclose_empty_workspaces = false\n')`
2. `('relaunch',)`
3. `('click', 'Fixture checkout', 'row')`
4. `('type_terminal', 'exit')`
5. `('key', 'ENTER')`
6. `('live_panes', 1)`
7. `('click', 'Fixture', 'row')`
8. `('type_terminal', 'exit')`
9. `('key', 'ENTER')`
10. `('live_panes', 0)`
11. `('count', 'workspaces', 2)`
12. `('context', 'Fixture', 'row')`
13. `('click', 'Close Workspace', 'menu')`
14. `('count', 'workspaces', 0)`
15. `('absent', 'Close project and its open worktrees?')`
16. `('settle_count', 'workspaces', 0)`
17. `('file_text', '../Fixture checkout/dirty.txt', 'Keep this uncommitted work\n')`
18. `('git_branch', 'feature/existing')`

## IMAGE-007: Control-V is delivered as ordinary terminal input outside an agent pane

Fixture: `isolated local installation`.

Behaviors: `images`.

1. `('probe',)`
2. `('clipboard_image', 'png', True, False)`
3. `('chord', 'ctrl+v')`
4. `('probe_hex', '16')`

## IMAGE-008: A failed upload keeps prior files and leaves the terminal usable

Fixture: `isolated local installation`.

Behaviors: `images`.

1. `('block_clipboard_storage',)`
2. `('probe',)`
3. `('clipboard_image', 'png', True, False)`
4. `('paste',)`
5. `('visible', 'state/runtime directory must be an owned private directory')`
6. `('probe_no_input',)`
7. `('clipboard_storage_unchanged',)`
8. `('probe_key', 'x')`
9. `('probe_hex', '78')`

## CREATE-006: Opening a local directory twice selects its one existing workspace

Fixture: `isolated local installation`.

Behaviors: `creation`.

1. `('open_directory', 'Opened folder ü')`
2. `('created_workspace', 'Opened folder ü', False)`
3. `('run', 'printf preserved > open-result.txt')`
4. `('home_file_text', 'Opened folder ü/open-result.txt', 'preserved')`
5. `('remember_layout',)`
6. `('remember_pids',)`
7. `('open_directory', 'Opened folder ü')`
8. `('same_layout',)`
9. `('same_pids',)`
10. `('settle_count', 'workspaces', 2)`

## CREATE-007: Opening a remote directory twice keeps one remote workspace

Fixture: `remote-connected`.

Behaviors: `creation`.

1. `('remote_shell', 'mkdir -p /home/fixture/opened-directory')`
2. `('open_workspace',)`
3. `('visible', 'Open Remote Workspace')`
4. `('fill', 'Folder path', '/home/fixture/opened-directory')`
5. `('click', 'Go', 'button')`
6. `('enabled', 'Open Workspace', 'button')`
7. `('click', 'Open Workspace', 'button')`
8. `('created_workspace', '/home/fixture/opened-directory', True)`
9. `('open_workspace',)`
10. `('fill', 'Folder path', '/home/fixture/opened-directory')`
11. `('click', 'Go', 'button')`
12. `('enabled', 'Open Workspace', 'button')`
13. `('click', 'Open Workspace', 'button')`
14. `('created_workspace', '/home/fixture/opened-directory', True)`

## TAKEOVER-003: A newer server offers a client upgrade and preserves its live sessions

Fixture: `update-required`.

Behaviors: `takeover`, `update-settings`.

1. `('visible', 'Update Jam required', 60)`
2. `('context', 'Fixture', 'machine')`
3. `('enabled', 'Update Jam…', 'menu')`
4. `('absent', 'Take Over Server…')`
5. `('disabled', 'Update Server…', 'menu')`
6. `('key', 'ESCAPE')`
7. `('click', 'Upgrade available')`
8. `('single_sheet', 'Jam 0.0.5')`
9. `('visible', 'Fixture')`
10. `('visible', '1 running terminal')`
11. `('click', 'Cancel', 'button')`
12. `('remote_workspace_preserved',)`
13. `('remote_server_stable', 2)`

## FOCUS-001: A background agent's completion is acknowledged only when its tab gains focus

Fixture: `isolated local installation`.

Behaviors: `focus-close`, `identity`.

1. `('remember_pane',)`
2. `('program_identity', 'codex', 'done-on-file')`
3. `('pane_field', 'agent_source', 'reported')`
4. `('command', 'New Tab')`
5. `('target_visible', 'Tab 2', 'button')`
6. `('release_program_completion',)`
7. `('remembered_pane_field', 'status', 'done')`
8. `('run', 'printf foreground-other-tab')`
9. `('output', 'foreground-other-tab')`
10. `('remembered_pane_field', 'status', 'done')`
11. `('click', 'Tab 1', 'button')`
12. `('remembered_pane_field', 'status', 'unknown')`
13. `('remembered_pane_field', 'agent_provider', 'codex')`
14. `('program_phase', 'exit')`
15. `('remembered_pane_field', 'agent_provider', None)`

## FOCUS-002: An inactive window keeps completion unread and repeating workspace selection acknowledges it

Fixture: `isolated local installation`.

Behaviors: `focus-close`, `identity`.

1. `('remember_pane',)`
2. `('program_identity', 'codex', 'done-on-file')`
3. `('remembered_pane_field', 'agent_source', 'reported')`
4. `('open_client', 'second')`
5. `('command', 'New Tab')`
6. `('target_visible', 'Tab 2', 'button')`
7. `('remember_pids',)`
8. `('release_program_completion',)`
9. `('remembered_pane_field', 'status', 'done')`
10. `('run', 'printf second-window-keeps-focus')`
11. `('output', 'second-window-keeps-focus')`
12. `('remembered_pane_field', 'status', 'done')`
13. `('use_client', 'primary')`
14. `('click', 'Tab 1', 'button')`
15. `('remembered_pane_field', 'status', 'unknown')`
16. `('program_phase', 'done')`
17. `('remembered_pane_field', 'status', 'done')`
18. `('click', 'Project ü with spaces', 'row')`
19. `('remembered_pane_field', 'status', 'unknown')`
20. `('remembered_pane_field', 'agent_provider', 'codex')`
21. `('program_phase', 'exit')`
22. `('close_client', 'second')`
23. `('same_pids',)`

## ACCOUNT-002: The same configured login on two machines shares one account page

Fixture: `usage-remote-account`.

Behaviors: `accounts`.

1. `('remote_shell',)`
2. `('usage_requests_from_both_hosts',)`
3. `('visible', 'fixture@example.invalid')`
4. `('visible', 'Claude')`
5. `('absent', 'Next usage account')`
6. `('click', 'Show Codex usage details', 'button')`
7. `('visible', 'Codex usage')`
8. `('key', 'ESCAPE')`
9. `('context', 'Fixture', 'machine')`
10. `('click', 'Disconnect', 'menu')`
11. `('click', 'Show Codex usage details', 'button')`
12. `('visible', 'Codex usage')`
13. `('absent', 'Showing last known usage from Fixture.')`
14. `('key', 'ESCAPE')`
15. `('remote_workspace_preserved',)`

## ACCOUNT-003: Distinct accounts retain separate selectable pages across hosts

Fixture: `usage-remote-other-account`.

Behaviors: `accounts`.

1. `('remote_shell',)`
2. `('usage_requests_from_both_hosts',)`
3. `('visible', 'second@example.invalid')`
4. `('click', 'Next usage account', 'button')`
5. `('visible', 'fixture@example.invalid')`
6. `('visible', 'Claude')`
7. `('click', 'Previous usage account', 'button')`
8. `('visible', 'second@example.invalid')`
9. `('click', 'Show Codex usage details', 'button')`
10. `('visible', 'Codex usage')`
11. `('key', 'ESCAPE')`
12. `('context', 'Fixture', 'machine')`
13. `('click', 'Disconnect', 'menu')`
14. `('click', 'Show Codex usage details', 'button')`
15. `('visible', 'Showing last known usage from Fixture.')`
16. `('visible', '25%')`
17. `('key', 'ESCAPE')`
18. `('context', 'Fixture', 'machine')`
19. `('click', 'Reconnect', 'menu')`
20. `('remote_shell',)`
21. `('click', 'Show Codex usage details', 'button')`
22. `('absent', 'Showing last known usage from Fixture.')`
23. `('key', 'ESCAPE')`
24. `('remote_workspace_preserved',)`

## ACCOUNT-004: One email shared by different organizations does not combine provider accounts

Fixture: `usage-remote-other-organization`.

Behaviors: `accounts`.

1. `('remote_shell',)`
2. `('usage_requests_from_both_hosts',)`
3. `('visible', '67%')`
4. `('usage_page_cycle', ('67%', '25%', '38%'))`
5. `('remote_workspace_preserved',)`

## ACCOUNT-005: Disabling a provider hides its usage and leaves the other provider available

Fixture: `usage-configured-login`.

Behaviors: `accounts`.

1. `('visible', 'Claude')`
2. `('visible', 'Codex')`
3. `('settings', 'Agents')`
4. `('click', 'Claude', 'toggle')`
5. `('save',)`
6. `('config', 'enabled_agents', ['codex'])`
7. `('absent', 'Claude')`
8. `('click', 'Show Codex usage details', 'button')`
9. `('visible', 'Codex usage')`
10. `('key', 'ESCAPE')`
11. `('run', 'printf terminal-available-with-integration-disabled')`
12. `('output', 'terminal-available-with-integration-disabled')`

## ACCOUNT-006: Agents running under the same account on two machines share one usage details page

Fixture: `usage-remote-account`.

Behaviors: `accounts`.

1. `('run', "bash -c 'exec -a codex /bin/sleep 180' & :")`
2. `('remote_shell', "bash -c 'exec -a codex /bin/sleep 180' & :")`
3. `('usage_requests_from_both_hosts',)`
4. `('click', 'Show Codex usage details', 'button')`
5. `('visible', 'Codex usage')`
6. `('visible', 'fixture@example.invalid')`
7. `('key', 'ESCAPE')`
8. `('absent', 'Next usage account')`
9. `('remote_workspace_preserved',)`

## ACCOUNT-007: A rejected remote login shows its own error with no local authorization action

Fixture: `usage-remote-auth-error`.

Behaviors: `accounts`.

1. `('remote_shell',)`
2. `('usage_requests_from_both_hosts',)`
3. `('visible', 'Login required')`
4. `('no_control', 'Show Codex usage details', 'button')`
5. `('click', 'Login required')`
6. `('absent', 'Codex usage')`
7. `('absent', 'Allow Keychain Access')`
8. `('click', 'Next usage account', 'button')`
9. `('click', 'Show Codex usage details', 'button')`
10. `('visible', '25%')`
11. `('absent', 'Login required')`
12. `('key', 'ESCAPE')`
13. `('remote_workspace_preserved',)`

## TAKEOVER-004: A replacement refused by the remote service rolls back to the previous server

Fixture: `remote-takeover-failure`.

Behaviors: `takeover`.

1. `('visible', 'Takeover required', 60)`
2. `('context', 'Fixture', 'machine')`
3. `('click', 'Take Over Server…', 'menu')`
4. `('enabled', 'Take Over and Reconnect', 'button')`
5. `('click', 'Take Over and Reconnect', 'button')`
6. `('visible', 'Try Again', 150)`
7. `('takeover_rolled_back',)`
8. `('remote_file_text', 'takeover-executions', 'x')`
9. `('enabled', 'Try Again', 'button')`
10. `('click', 'Cancel', 'button')`

## TAKEOVER-005: An interrupted remote installation requires explicit recovery before replacing its sessions

Fixture: `remote-update-available`.

Behaviors: `takeover`.

1. `('remote_run', 'printf x >> recovery-executions')`
2. `('interrupt_remote_install',)`
3. `('context', 'Fixture', 'machine')`
4. `('click', 'Update Server…', 'menu')`
5. `('enabled', 'Update and Restart', 'button', 90)`
6. `('click', 'Update and Restart', 'button')`
7. `('visible', 'Could not complete the server action.', 95)`
8. `('observed_interrupted_install',)`
9. `('remote_file_text', 'recovery-executions', 'x')`
10. `('click', 'Cancel', 'button')`
11. `('context', 'Fixture', 'machine')`
12. `('click', 'Take Over Server…', 'menu')`
13. `('enabled', 'Recover and Reconnect', 'button', 90)`
14. `('visible', 'Finish the interrupted server operation and reconnect')`
15. `('absent', 'Could not complete the server action.')`
16. `('remote_file_text', 'recovery-executions', 'x')`
17. `('click', 'Recover and Reconnect', 'button')`
18. `('remote_server_changed', 'restart')`
19. `('observed_recovered_install',)`
20. `('remote_file_text', 'recovery-executions', 'x')`
21. `('remote_run', 'printf y >> recovery-executions')`
22. `('remote_file_text', 'recovery-executions', 'xy')`

## TAKEOVER-006: A takeover confirmation expires when the inspected peer process changes

Fixture: `remote-legacy`.

Behaviors: `takeover`.

1. `('visible', 'Takeover required', 60)`
2. `('context', 'Fixture', 'machine')`
3. `('click', 'Take Over Server…', 'menu')`
4. `('enabled', 'Take Over and Reconnect', 'button')`
5. `('restart_peer_outside_client',)`
6. `('click', 'Take Over and Reconnect', 'button')`
7. `('visible', 'Could not complete the server action.', 60)`
8. `('click', 'Details', 'disclosure')`
9. `('visible', 'The server changed. Inspect it again before taking over', 60)`
10. `('restarted_peer_preserved',)`
11. `('click', 'Try Again', 'button')`
12. `('enabled', 'Take Over and Reconnect', 'button')`
13. `('click', 'Take Over and Reconnect', 'button')`
14. `('visible', 'Remote project', 120)`
15. `('click', 'Remote project', 'row')`
16. `('remote_server_changed', 'takeover')`
17. `('remote_file_text', 'takeover-executions', 'x')`
18. `('remote_shell', 'printf y >> takeover-executions')`
19. `('remote_file_text', 'takeover-executions', 'xy')`

## TAKEOVER-007: Explicit local takeover replaces a foreign daemon and restores the saved workspace

Fixture: `update-foreign-server`.

Behaviors: `takeover`.

1. `('visible', 'Takeover required', 45)`
2. `('run', 'printf x >> local-takeover-executions')`
3. `('remember_layout',)`
4. `('remember_local_server',)`
5. `('context', 'Local', 'machine')`
6. `('click', 'Take Over Server…', 'menu')`
7. `('visible', 'The server belongs to another Jam installation')`
8. `('enabled', 'Take Over and Reconnect', 'button')`
9. `('click', 'Take Over and Reconnect', 'button')`
10. `('local_server_replaced',)`
11. `('same_layout',)`
12. `('absent', 'Daemon is preparing an upgrade', 0.25)`
13. `('absent', 'Takeover required')`
14. `('file_text', 'local-takeover-executions', 'x')`
15. `('run', 'printf y >> local-takeover-executions')`
16. `('file_text', 'local-takeover-executions', 'xy')`

## RENAME-001: The inline tab editor replaces the old rendered label and returns focus

Fixture: `isolated local installation`.

Behaviors: `rendering`, `focus-close`.

1. `('context', 'Tab 1', 'button')`
2. `('click', 'Rename', 'menu')`
3. `('fill', 'Tab name', 'BEFORE 9374')`
4. `('key', 'ENTER')`
5. `('tab_name', 'BEFORE 9374')`
6. `('rendered_label', 'BEFORE 9374', None, 'BEFORE 9374', 'button')`
7. `('context', 'BEFORE 9374', 'button')`
8. `('click', 'Rename', 'menu')`
9. `('fill', 'Tab name', 'AFTER 2846')`
10. `('rendered_label', 'AFTER 2846', 'BEFORE 9374', 'Tab name', 'field')`
11. `('key', 'ENTER')`
12. `('tab_name', 'AFTER 2846')`
13. `('run_focused', 'printf rename-returned-terminal-focus')`
14. `('output', 'rename-returned-terminal-focus')`

## CREATE-008: Completing a pending worktree keeps the workspace subsequently selected by the user

Fixture: `isolated local installation`.

Behaviors: `creation`.

1. `('hold_worktree_checkout',)`
2. `('command', 'New Worktree')`
3. `('fill', 'Branch name', 'background-creation')`
4. `('fill', 'Base revision', 'HEAD')`
5. `('click', 'Create', 'button')`
6. `('checkout_pending',)`
7. `('visible', 'Opening workspace')`
8. `('click', 'Project ü with spaces', 'row')`
9. `('release_worktree_checkout',)`
10. `('created_workspace', 'wt/Project ü with spaces/background-creation', False)`
11. `('run', 'printf original-selection-kept > selection-result.txt')`
12. `('file_text', 'selection-result.txt', 'original-selection-kept')`
13. `('settle_count', 'workspaces', 2)`

## CREATE-009: A remote checkout completed through a transport outage is found by explicit Retry

Fixture: `remote-creation-transport`.

Behaviors: `creation`, `creation-recovery`.

1. `('remote_shell',)`
2. `('hold_worktree_checkout', 'remote')`
3. `('command', 'New Worktree')`
4. `('fill', 'Branch name', 'transport-creation')`
5. `('fill', 'Base revision', 'HEAD')`
6. `('click', 'Create', 'button')`
7. `('peer_checkout', 'transport-creation')`
8. `('visible', 'Opening workspace')`
9. `('peer_transport', True)`
10. `('visible', 'Retry', 45)`
11. `('visible', 'Server unavailable', 90)`
12. `('release_peer_checkout',)`
13. `('created_workspace', '/home/fixture/wt/project/transport-creation', True)`
14. `('peer_transport', False)`
15. `('enabled', 'Retry', 'button', 90)`
16. `('click', 'Retry', 'button')`
17. `('absent', 'Opening workspace')`
18. `('enabled', 'Terminal', 'terminal', 90)`
19. `('visible', 'fixture@jam-fixture:~/wt/project/transport-creation$', 90)`
20. `('click', 'Terminal', 'terminal')`
21. `('type_shell_command', 'pwd > /home/fixture/project/transport-result.txt')`
22. `('key', 'ENTER')`
23. `('remote_file_text', 'transport-result.txt', '/home/fixture/wt/project/transport-creation\n')`
24. `('peer_checkout', 'transport-creation')`
25. `('remote_server_stable', 2)`

## CREATE-010: Local New Workspace opens one ready terminal at the user's home

Fixture: `isolated local installation`.

Behaviors: `creation`.

1. `('command', 'New Workspace')`
2. `('created_workspace', '.', False)`
3. `('run', '[ "$PWD" = "$HOME" ] && printf home-shell-ready > new-workspace.txt')`
4. `('home_file_text', 'new-workspace.txt', 'home-shell-ready')`
5. `('settle_count', 'workspaces', 2)`

## CREATE-011: A pending checkout prevents reordering until the new workspace is ready

Fixture: `isolated local installation`.

Behaviors: `creation`.

1. `('open_directory', 'Second workspace')`
2. `('created_workspace', 'Second workspace', False)`
3. `('click', 'Project ü with spaces', 'row')`
4. `('hold_worktree_checkout',)`
5. `('command', 'New Worktree')`
6. `('fill', 'Branch name', 'reorder-creation')`
7. `('fill', 'Base revision', 'HEAD')`
8. `('click', 'Create', 'button')`
9. `('checkout_pending',)`
10. `('visible', 'Opening workspace')`
11. `('drag', 'Second workspace', 'Project ü with spaces', 0.5, 0.12, 'row')`
12. `('workspace_prefix', 'Project ü with spaces', 'Second workspace')`
13. `('release_worktree_checkout',)`
14. `('created_workspace', 'wt/Project ü with spaces/reorder-creation', False)`
15. `('drag', 'Second workspace', 'Project ü with spaces', 0.5, 0.12, 'row')`
16. `('workspace_prefix', 'Second workspace', 'Project ü with spaces')`
17. `('settle_count', 'workspaces', 3)`
18. `('run', 'printf reordered-selection-ready > selected-workspace.txt')`
19. `('home_file_text', 'Second workspace/selected-workspace.txt', 'reordered-selection-ready')`

## CREATE-012: Retry finds a persisted checkout after the remote daemon restarts

Fixture: `remote-creation-transport`.

Behaviors: `creation`, `creation-recovery`.

1. `('remote_shell',)`
2. `('hold_worktree_checkout', 'remote')`
3. `('command', 'New Worktree')`
4. `('fill', 'Branch name', 'restart-creation')`
5. `('fill', 'Base revision', 'HEAD')`
6. `('click', 'Create', 'button')`
7. `('peer_checkout', 'restart-creation')`
8. `('peer_transport', True)`
9. `('visible', 'Retry', 45)`
10. `('visible', 'Server unavailable', 90)`
11. `('release_peer_checkout',)`
12. `('created_workspace', '/home/fixture/wt/project/restart-creation', True)`
13. `('restart_peer_outside_client',)`
14. `('peer_transport', False)`
15. `('enabled', 'Retry', 'button', 90)`
16. `('click', 'Retry', 'button')`
17. `('absent', 'Retry')`
18. `('enabled', 'Terminal', 'terminal', 90)`
19. `('type_shell_command', 'pwd > /home/fixture/project/restart-result.txt')`
20. `('key', 'ENTER')`
21. `('remote_file_text', 'restart-result.txt', '/home/fixture/wt/project/restart-creation\n')`
22. `('created_workspace', '/home/fixture/wt/project/restart-creation', True)`
23. `('peer_checkout', 'restart-creation')`

## CREATE-013: Retry refuses to resubmit an unconfirmed checkout after the remote daemon restarts

Fixture: `remote-creation-transport`.

Behaviors: `creation`, `creation-recovery`.

1. `('remote_shell',)`
2. `('hold_worktree_checkout', 'remote')`
3. `('command', 'New Worktree')`
4. `('fill', 'Branch name', 'restart-creation')`
5. `('fill', 'Base revision', 'HEAD')`
6. `('click', 'Create', 'button')`
7. `('peer_checkout', 'restart-creation')`
8. `('peer_transport', True)`
9. `('visible', 'Retry', 45)`
10. `('visible', 'Server unavailable', 90)`
11. `('restart_peer_outside_client',)`
12. `('peer_transport', False)`
13. `('enabled', 'Retry', 'button', 90)`
14. `('click', 'Retry', 'button')`
15. `('visible', 'The server restarted. Check the workspace list before starting again.')`
16. `('click', 'Dismiss', 'button')`
17. `('remote_shell', 'printf original-shell-recovered')`
18. `('remote_server_changed', 'restart')`
19. `('peer_checkout', 'restart-creation')`

## CREATE-014: Opening an existing remote worktree starts a shell in its selected branch

Fixture: `remote-creation-transport`.

Behaviors: `creation`.

1. `('remote_shell', 'git worktree add -b peer-existing /home/fixture/remote-existing HEAD')`
2. `('command', 'Open Worktree')`
3. `('fill', 'Filter by branch or path', 'peer-existing')`
4. `('visible', 'peer-existing')`
5. `('enabled', 'Open', 'button')`
6. `('key', 'ENTER')`
7. `('created_workspace', '/home/fixture/remote-existing', True)`
8. `('enabled', 'Terminal', 'terminal', 90)`
9. `('type_shell_command', '{ pwd; git branch --show-current; } > /home/fixture/project/open-branch.txt')`
10. `('key', 'ENTER')`
11. `('remote_file_text', 'open-branch.txt', '/home/fixture/remote-existing\npeer-existing\n')`

## CREATE-015: A pending worktree protects the previous terminal from input during handoff

Fixture: `isolated local installation`.

Behaviors: `creation`, `focus-close`.

1. `('probe', 'raw', '180')`
2. `('hold_worktree_checkout',)`
3. `('command', 'New Worktree')`
4. `('fill', 'Branch name', 'isolated-handoff')`
5. `('fill', 'Base revision', 'HEAD')`
6. `('click', 'Create', 'button')`
7. `('checkout_pending',)`
8. `('visible', 'Opening workspace')`
9. `('key', 'ESCAPE')`
10. `('probe_no_input',)`
11. `('release_worktree_checkout',)`
12. `('created_workspace', 'wt/Project ü with spaces/isolated-handoff', False)`
13. `('run', 'printf handed-off > creation-focus.txt')`
14. `('home_file_text', 'wt/Project ü with spaces/isolated-handoff/creation-focus.txt', 'handed-off')`
15. `('probe_no_input',)`
16. `('click', 'Project ü with spaces', 'row')`
17. `('probe_key', 'x')`
18. `('probe_hex', '78')`

## UPDATE-SETTINGS-002: A slow Settings download shows one progress sheet and can be cancelled

Fixture: `update-slow-prepare`.

Behaviors: `update-settings`.

1. `('remember_layout',)`
2. `('remember_pids',)`
3. `('settings', 'General')`
4. `('click', 'Check for Updates…', 'button')`
5. `('visible', '0.0.5 is available')`
6. `('enabled', 'Upgrade…', 'button')`
7. `('click', 'Upgrade…', 'button')`
8. `('single_sheet', 'Downloading and verifying the update…')`
9. `('disabled', 'Upgrade and Restart', 'button')`
10. `('click', 'Cancel', 'button')`
11. `('no_control', 'Upgrade and Restart', 'button')`
12. `('installed_version', '0.0.4')`
13. `('same_layout',)`
14. `('same_pids',)`

## UPDATE-SETTINGS-003: Update preparation routes a foreign live server to a takeover confirmation

Fixture: `update-foreign-server`.

Behaviors: `update-settings`, `takeover`.

1. `('remember_layout',)`
2. `('remember_pids',)`
3. `('settings', 'General')`
4. `('click', 'Check for Updates…', 'button')`
5. `('visible', '0.0.5 is available')`
6. `('enabled', 'Upgrade…', 'button')`
7. `('click', 'Upgrade…', 'button')`
8. `('visible', 'Take over the server on Local?', 60)`
9. `('visible', 'The server belongs to another Jam installation')`
10. `('enabled', 'Take Over and Reconnect', 'button')`
11. `('click', 'Cancel', 'button')`
12. `('same_layout',)`
13. `('same_pids',)`
14. `('installed_version', '0.0.4')`

## UPDATE-SETTINGS-004: An unmanaged installation reports a release in Settings without offering an upgrade

Fixture: `update-unmanaged`.

Behaviors: `update-settings`.

1. `('remember_layout',)`
2. `('remember_pids',)`
3. `('settings', 'General')`
4. `('click', 'Check for Updates…', 'button')`
5. `('visible', '0.0.5 is available')`
6. `('disabled', 'Upgrade…', 'button')`
7. `('no_control', 'Upgrade and Restart', 'button')`
8. `('click', 'Cancel', 'button')`
9. `('absent', '0.0.5 is available')`
10. `('installed_version', '0.0.4')`
11. `('same_layout',)`
12. `('same_pids',)`

## UPDATE-SETTINGS-005: An unavailable minimum client release leaves the newer server untouched

Fixture: `update-required-without-compatible-release`.

Behaviors: `update-settings`.

1. `('visible', 'Update Jam required', 60)`
2. `('settings', 'General')`
3. `('enabled', 'Check for Updates…', 'button')`
4. `('click', 'Check for Updates…', 'button')`
5. `('visible', 'This machine requires 0.0.5')`
6. `('visible', 'no matching published update is available')`
7. `('absent', 'Upgrade…')`
8. `('click', 'Cancel', 'button')`
9. `('remote_workspace_preserved',)`
10. `('remote_server_stable', 2)`

## UPDATE-SETTINGS-006: Settings offers an explicitly requested upgrade after the user skipped its notice

Fixture: `update-available`.

Behaviors: `update-settings`, `update-notices`.

1. `('click', 'Upgrade options')`
2. `('click', 'Skip This Version', 'menu')`
3. `('absent', 'Upgrade available')`
4. `('settings', 'General')`
5. `('visible', '0.0.5 is available')`
6. `('enabled', 'Upgrade…', 'button')`
7. `('click', 'Upgrade…', 'button')`
8. `('single_sheet', 'Jam 0.0.5')`
9. `('enabled', 'Upgrade and Restart', 'button')`
10. `('click', 'Cancel', 'button')`
11. `('visible', 'Automatically check for updates')`
12. `('installed_version', '0.0.4')`

## UPDATE-SETTINGS-007: Settings opens one recovery sheet for an actual unfinished app upgrade

Fixture: `update-interrupted`.

Behaviors: `update-settings`.

1. `('remember_layout',)`
2. `('remember_pids',)`
3. `('click', 'Recover…', 'button')`
4. `('enabled', 'Recover', 'button')`
5. `('click', 'Cancel', 'button')`
6. `('settings', 'General')`
7. `('click', 'Recover Interrupted Upgrade…', 'button')`
8. `('single_sheet', 'Recover Interrupted Upgrade')`
9. `('enabled', 'Recover', 'button')`
10. `('click', 'Cancel', 'button')`
11. `('target_visible', 'Recover Interrupted Upgrade…', 'button')`
12. `('installed_version', '0.0.4')`
13. `('same_layout',)`
14. `('same_pids',)`

## UPDATE-SETTINGS-008: A manual check on the current release briefly shows an inline confirmation

Fixture: `update-current`.

Behaviors: `update-settings`.

1. `('settings', 'General')`
2. `('absent', 'Up to date')`
3. `('click', 'Check for Updates…', 'button')`
4. `('stable_visible', 'Up to date', 1)`
5. `('absent', 'Up to date', 5)`
6. `('enabled', 'Check for Updates…', 'button')`

## THEME-001: Warm is applied only on Save and survives relaunch without changing dark appearance

Fixture: `isolated local installation`.

Behaviors: `theme-and-selection`.

1. `('settings', 'Appearance')`
2. `('click', 'Dark')`
3. `('click', 'Midnight')`
4. `('save',)`
5. `('config', 'appearance', 'dark')`
6. `('theme_pixels', 'midnight')`
7. `('settings', 'Appearance')`
8. `('click', 'Warm')`
9. `('click', 'Cancel')`
10. `('theme_pixels', 'cancelled', 'midnight', 'same')`
11. `('settings', 'Appearance')`
12. `('click', 'Warm')`
13. `('save',)`
14. `('theme_pixels', 'warm', 'midnight', 'different')`
15. `('relaunch',)`
16. `('theme_pixels', 'restored', 'warm', 'same')`
17. `('config', 'appearance', 'dark')`
18. `('settings', 'Appearance')`
19. `('click', 'Midnight')`
20. `('save',)`
21. `('theme_pixels', 'restored-midnight', 'midnight', 'same')`
22. `('run', 'printf shell-survives-theme-changes')`
23. `('output', 'shell-survives-theme-changes')`

## SELECT-003: An untouched profile copies a native drag selection and its confirmation clears

Fixture: `isolated local installation`.

Behaviors: `theme-and-selection`.

1. `('run', "printf '\\033[2J\\033[H\\123\\105\\114\\105\\103\\124\\111\\117\\116\\n'")`
2. `('clipboard', 'before-default-selection')`
3. `('select_word', 'SELECTION')`
4. `('visible', 'Copied to clipboard', 3)`
5. `('clipboard_equals', 'SELECTION')`
6. `('absent', 'Copied to clipboard', 5)`
7. `('copy',)`
8. `('clipboard_equals', 'SELECTION')`
9. `('absent', 'Copied to clipboard', 3)`
10. `('config_default', 'copy_on_select', True)`

## LAYOUT-003: A split previews geometry before an unavailable daemon can commit it

Fixture: `isolated local installation`.

Behaviors: `optimistic-layout`, `render-lifecycle`.

1. `('resize', 1100, 650)`
2. `('remember_pane',)`
3. `('remember_pids',)`
4. `('remember_terminal_width',)`
5. `('suspend_daemon',)`
6. `('chord', 'ctrl+shift+e')`
7. `('visible', 'Starting terminal', 5)`
8. `('narrower_terminal',)`
9. `('resume_daemon',)`
10. `('count', 'panes', 2)`
11. `('remaining_original_pids',)`
12. `('absent', 'Starting terminal')`
13. `('run_focused', 'printf committed-split-terminal')`
14. `('output', 'committed-split-terminal')`

## LAYOUT-004: A second tab appears before the daemon replies and becomes one live terminal

Fixture: `isolated local installation`.

Behaviors: `optimistic-layout`.

1. `('remember_pids',)`
2. `('suspend_daemon',)`
3. `('chord', 'ctrl+shift+t')`
4. `('target_visible', 'Tab 2', 'button')`
5. `('visible', 'Starting terminal', 5)`
6. `('resume_daemon',)`
7. `('count', 'tabs', 2)`
8. `('count', 'panes', 2)`
9. `('remaining_original_pids',)`
10. `('run', 'printf optimistic-tab-now-live')`
11. `('output', 'optimistic-tab-now-live')`

## LAYOUT-005: Closing the bottom-right pane delivers the next input to its nearest sibling

Fixture: `isolated local installation`.

Behaviors: `optimistic-layout`.

1. `('resize', 1280, 560)`
2. `('chord', 'ctrl+shift+e')`
3. `('count', 'panes', 2)`
4. `('remember_split_pane', 'b')`
5. `('click', 'Terminal', 'terminal', 1)`
6. `('chord', 'ctrl+shift+o')`
7. `('count', 'panes', 3)`
8. `('click', 'Terminal', 'terminal', 2)`
9. `('chord', 'ctrl+shift+w')`
10. `('count', 'panes', 2)`
11. `('run_focused', "printf 'NEAREST PANE %s' 3524")`
12. `('remembered_output', 'NEAREST PANE 3524')`

## RECOVERY-009: Opening a restored workspace shows pending startup until its shell is live

Fixture: `isolated local installation`.

Behaviors: `optimistic-layout`, `render-lifecycle`.

1. `('run', 'mkdir Other && jam workspace create "$PWD/Other" > other.json')`
2. `('target_visible', 'Other', 'row')`
3. `('stop_local_daemon',)`
4. `('relaunch',)`
5. `('suspend_daemon',)`
6. `('click', 'Other', 'row')`
7. `('visible', 'Starting shell…', 5)`
8. `('no_control', 'Start Shell', 'button')`
9. `('resume_daemon',)`
10. `('target_visible', 'Terminal', 'terminal')`
11. `('run_focused', "printf 'restored-shell-%d' 42")`
12. `('output', 'restored-shell-42')`

## RECOVERY-006: A manually started agent restores its conversation after a daemon restart and returns to a shell

Fixture: `provider-detected`.

Behaviors: `agent-recovery`.

1. `('remember_layout',)`
2. `('remember_pane',)`
3. `('click', 'Terminal', 'terminal', 0)`
4. `('type_shell_command', 'claude --dangerously-skip-permissions')`
5. `('key', 'ENTER')`
6. `('output', 'fixture-agent-resumed')`
7. `('agent_field', 'shell_launched', True)`
8. `('remember_agent_session',)`
9. `('remember_provider_inputs',)`
10. `('restart_server',)`
11. `('same_layout',)`
12. `('same_agent_session',)`
13. `('provider_resumed_conversation',)`
14. `('provider_inputs_unchanged',)`
15. `('click', 'Terminal', 'terminal', 0)`
16. `('chord', 'ctrl+c')`
17. `('pane_field', 'agent_provider', None)`
18. `('pane_field', 'exited', False)`
19. `('run', 'pwd; printf resumed-agent-returned-to-shell')`
20. `('output_repo',)`
21. `('output', 'resumed-agent-returned-to-shell')`
22. `('no_registered_agents',)`
23. `('same_layout',)`

## RECOVERY-007: Exiting a manually launched agent leaves the original shell responsive

Fixture: `provider-detected`.

Behaviors: `agent-recovery`.

1. `('remember_layout',)`
2. `('remember_pids',)`
3. `('click', 'Terminal', 'terminal', 0)`
4. `('type_shell_command', 'claude --dangerously-skip-permissions')`
5. `('key', 'ENTER')`
6. `('output', 'fixture-agent-resumed')`
7. `('agent_field', 'shell_launched', True)`
8. `('type_terminal', 'exit')`
9. `('key', 'ENTER')`
10. `('pane_field', 'agent_provider', None)`
11. `('run', 'pwd; printf original-shell-after-agent')`
12. `('output_repo',)`
13. `('output', 'original-shell-after-agent')`
14. `('same_layout',)`
15. `('same_pids',)`
16. `('no_registered_agents',)`

## USAGE-007: The same signed-in account keeps its last successful usage after a daemon restart

Fixture: `usage-configured-login`.

Behaviors: `persistent-usage`.

1. `('click', 'Show Codex usage details', 'button')`
2. `('visible', '25%')`
3. `('key', 'ESCAPE')`
4. `('remember_usage_requests',)`
5. `('usage_service_error', 503)`
6. `('restart_server',)`
7. `('relaunch',)`
8. `('click', 'Show Codex usage details', 'button')`
9. `('visible', '25%')`
10. `('visible', '50%')`
11. `('usage_requests_unchanged',)`

## USAGE-008: Rate-limit backoff is shared by the client and survives daemon and app restarts

Fixture: `usage-rate-limited`.

Behaviors: `accounts`, `persistent-usage`.

1. `('target_visible', 'Show Codex usage details', 'button')`
2. `('absent', 'Usage service rate limited. Retrying later')`
3. `('absent', 'Login required')`
4. `('remember_usage_requests',)`
5. `('click', 'Show Codex usage details', 'button')`
6. `('visible', 'Codex usage')`
7. `('absent', 'Usage service rate limited. Retrying later')`
8. `('key', 'ESCAPE')`
9. `('run', 'printf usage-rate-shell-alive')`
10. `('output', 'usage-rate-shell-alive')`
11. `('usage_service_error', None)`
12. `('remember_local_server',)`
13. `('stop_local_daemon',)`
14. `('relaunch',)`
15. `('local_server_replaced',)`
16. `('click', 'Show Codex usage details', 'button')`
17. `('visible', 'Codex usage')`
18. `('absent', 'Usage service rate limited. Retrying later')`
19. `('usage_requests_unchanged',)`

## USAGE-009: A throttled Claude usage endpoint and a rejected profile show Login required

Fixture: `usage-throttled-invalid-login`.

Behaviors: `accounts`.

1. `('visible', 'Login required')`
2. `('absent', 'Usage service rate limited. Retrying later')`
3. `('no_control', 'Show Claude usage details', 'button')`
4. `('click', 'Login required')`
5. `('absent', 'Claude usage')`

## UPDATE-014: Expiry hides the interrupted-upgrade notice while Settings still offers recovery

Fixture: `update-interrupted`.

Behaviors: `update-notices`.

1. `('visible', 'A Jam upgrade was interrupted')`
2. `('enabled', 'Recover…', 'button')`
3. `('absent', 'A Jam upgrade was interrupted', 15)`
4. `('absent', 'Recover…')`
5. `('settings', 'General')`
6. `('click', 'Recover Interrupted Upgrade…', 'button')`
7. `('single_sheet', 'Recover Interrupted Upgrade')`
8. `('click', 'Cancel', 'button')`
9. `('installed_version', '0.0.4')`

## UPDATE-015: The upgrade chip persists on the toolbar and returns after a cancelled confirmation

Fixture: `update-available`.

Behaviors: `update-notices`, `update-settings`.

1. `('enabled', 'Upgrade available', 'button')`
2. `('stable_visible', 'Upgrade available', 10, 'any')`
3. `('click', 'Upgrade available', 'button')`
4. `('enabled', 'Upgrade and Restart', 'button')`
5. `('click', 'Cancel', 'button')`
6. `('enabled', 'Upgrade available', 'button')`
7. `('installed_version', '0.0.4')`

## PREVIEW-001: A quoted path opens a drawer that stays with its tab and returns focus when closed

Fixture: `isolated local installation`.

Behaviors: `file-previews`, `toolbar-tabs`.

1. `('open_file_preview', 'quoted')`
2. `('visible', 'Private drawer content')`
3. `('click', 'Expand preview', 'button')`
4. `('visible', 'Private drawer content')`
5. `('click', 'Close preview', 'button')`
6. `('enabled', 'Expand preview', 'button')`
7. `('command', 'New Tab')`
8. `('target_visible', 'Tab 2', 'button')`
9. `('absent', 'Close preview')`
10. `('click', 'Tab 1', 'button')`
11. `('visible', 'Private drawer content')`
12. `('click', 'Close preview', 'button')`
13. `('run_focused', 'printf drawer-restored-shell')`
14. `('output', 'drawer-restored-shell')`

## PREVIEW-002: Markdown starts formatted and exposes its original table and diagram source on demand

Fixture: `isolated local installation`.

Behaviors: `file-previews`.

1. `('open_file_preview', 'markdown')`
2. `('visible', 'Fixture heading')`
3. `('visible', 'Pear')`
4. `('click', 'Raw', 'preview_mode')`
5. `('visible', '| Fruit | Pear |')`
6. `('visible', 'North --> South')`
7. `('click', 'Formatted', 'preview_mode')`
8. `('visible', 'Fixture heading')`
9. `('absent', '| Fruit | Pear |')`

## PREVIEW-003: A Markdown line reference opens raw source and the editor opens on its owning machine

Fixture: `isolated local installation`.

Behaviors: `file-previews`.

1. `('open_file_preview', 'line')`
2. `('visible', '**Source marker**')`
3. `('click', 'Edit in terminal', 'button')`
4. `('count', 'tabs', 2)`
5. `('click', 'Tab 1', 'button')`
6. `('visible', '**Source marker**')`

## PREVIEW-004: Large Markdown stays raw and streams source in both scroll directions

Fixture: `isolated local installation`.

Behaviors: `file-previews`.

1. `('open_file_preview', 'large')`
2. `('visible', 'Markdown over 2 MiB opens in Raw view.')`
3. `('visible', 'First page')`
4. `('scroll_source_to', 'Later source marker', 'down')`
5. `('absent', 'First page')`
6. `('scroll_source_to', 'First page', 'up')`
7. `('visible', 'First page')`

## PREVIEW-005: An image displays its pixels in the drawer and at actual size in the expanded preview

Fixture: `isolated local installation`.

Behaviors: `file-previews`.

1. `('open_file_preview', 'image')`
2. `('preview_pixels', 'magenta')`
3. `('click', 'Expand preview', 'button')`
4. `('click', '100%', 'button')`
5. `('enabled', 'Fit', 'button')`
6. `('preview_pixels', 'magenta')`
7. `('click', 'Close preview', 'button')`
8. `('enabled', 'Expand preview', 'button')`

## PREVIEW-006: MP4 playback retains its current frame when expanded

Fixture: `isolated local installation`.

Behaviors: `file-previews`.

1. `('open_file_preview', 'movie')`
2. `('preview_pixels', 'magenta', True)`
3. `('preview_playback', True)`
4. `('preview_pixels', 'cyan', True)`
5. `('preview_playback', False)`
6. `('click', 'Expand preview', 'button')`
7. `('preview_pixels', 'cyan')`
8. `('click', 'Close preview', 'button')`
9. `('enabled', 'Expand preview', 'button')`

## PREVIEW-007: MOV playback retains its current frame when expanded

Fixture: `isolated local installation`.

Behaviors: `file-previews`.

1. `('open_file_preview', 'quicktime')`
2. `('preview_pixels', 'magenta', True)`
3. `('preview_playback', True)`
4. `('preview_pixels', 'cyan', True)`
5. `('preview_playback', False)`
6. `('click', 'Expand preview', 'button')`
7. `('preview_pixels', 'cyan')`
8. `('click', 'Close preview', 'button')`
9. `('enabled', 'Expand preview', 'button')`

## PREVIEW-013: A published pane link can be renamed, copied and removed from its header

Fixture: `isolated local installation`.

Behaviors: `file-previews`.

1. `('clipboard', 'Before copying the pane link')`
2. `('publish_preview_link', 'Docs', 'http://localhost:9000/manual')`
3. `('context', 'Docs', 'button')`
4. `('click', 'Rename…', 'menu')`
5. `('fill', 'Name', 'Documentation')`
6. `('click', 'Rename', 'button')`
7. `('context', 'Documentation', 'button')`
8. `('click', 'Copy URL', 'menu')`
9. `('clipboard_equals', 'http://localhost:9000/manual')`
10. `('context', 'Documentation', 'button')`
11. `('click', 'Remove Chip', 'menu')`
12. `('absent', 'Documentation')`
13. `('run', 'echo link-removed')`
14. `('output', 'link-removed')`

## PREVIEW-008: A remote terminal reads its own file when the local checkout has the same filename

Fixture: `remote-connected`.

Behaviors: `file-previews`.

1. `('open_file_preview', 'text', True)`
2. `('visible', 'Remote-only preview content')`
3. `('absent', 'Local-only preview content')`
4. `('click', 'Close preview', 'button')`
5. `('open_file_preview', 'markdown', True)`
6. `('visible', 'Remote heading')`
7. `('preview_pixels', 'magenta')`
8. `('click', 'Close preview', 'button')`
9. `('open_file_preview', 'movie', True)`
10. `('preview_pixels', 'magenta', True)`
11. `('preview_playback', True)`
12. `('preview_pixels', 'cyan')`
13. `('click', 'Close preview', 'button')`
14. `('remote_workspace_preserved',)`

## PREVIEW-009: Integrations checks each supported local file format and can refresh its results

Fixture: `isolated local installation`.

Behaviors: `file-previews`.

1. `('settings', 'Integrations')`
2. `('visible', 'File previews')`
3. `('visible', 'Text')`
4. `('visible', 'Images')`
5. `('visible', 'Formatted Markdown')`
6. `('visible', 'Mermaid diagrams')`
7. `('visible', 'MP4 playback')`
8. `('visible', 'MOV playback')`
9. `('preview_integrations', 'Available')`
10. `('click', 'Check again', 'button')`
11. `('preview_integrations', 'Available')`
12. `('click', 'Cancel', 'button')`

## PREVIEW-011: A modified file opens a split Git comparison

Fixture: `isolated local installation`.

Behaviors: `file-previews`.

1. `('open_file_preview', 'git_modified')`
2. `('click', 'Show Git changes', 'button')`
3. `('visible', 'HEAD')`
4. `('visible', 'Working Tree')`
5. `('click', 'Show file', 'button')`
6. `('visible', 'working preview marker')`
7. `('click', 'Close preview', 'button')`
8. `('enabled', 'Expand preview', 'button')`

## PREVIEW-012: An untracked file opens a new-file comparison

Fixture: `isolated local installation`.

Behaviors: `file-previews`.

1. `('open_file_preview', 'git_new')`
2. `('click', 'Show Git changes', 'button')`
3. `('visible', 'New file')`
4. `('visible', 'working preview marker')`
5. `('click', 'Show file', 'button')`
6. `('visible', 'working preview marker')`
7. `('click', 'Close preview', 'button')`
8. `('enabled', 'Expand preview', 'button')`

## PROGRESS-001: Replacing a pane's steps updates its average, individual percentages and clear state

Fixture: `isolated local installation`.

Behaviors: `pane-progress`.

1. `('program_identity', 'codex')`
2. `('pane_field', 'agent_provider', 'codex')`
3. `('set_progress', 'Build=20', 'Check=80')`
4. `('control_value', 'Task progress', '50 percent across 2 steps')`
5. `('click', 'Task progress', 'button')`
6. `('control_value', 'Build', '20 percent')`
7. `('control_value', 'Check', '80 percent')`
8. `('key', 'ESCAPE')`
9. `('set_progress', 'Review=75')`
10. `('control_value', 'Review', '75 percent')`
11. `('absent', 'Task progress')`
12. `('set_progress',)`
13. `('no_control', 'Review')`
14. `('program_phase', 'exit')`
15. `('run', 'printf progress-cleared')`
16. `('output', 'progress-cleared')`

## PROGRESS-002: Invalid duplicate steps leave the previous progress attached only to its owning tab

Fixture: `isolated local installation`.

Behaviors: `pane-progress`.

1. `('program_identity', 'codex')`
2. `('pane_field', 'agent_provider', 'codex')`
3. `('set_progress', 'Upload=40')`
4. `('control_value', 'Upload', '40 percent')`
5. `('reject_progress', 'Build=50', 'Build=80')`
6. `('control_value', 'Upload', '40 percent')`
7. `('command', 'New Tab')`
8. `('target_visible', 'Tab 2', 'button')`
9. `('no_control', 'Upload')`
10. `('click', 'Tab 1', 'button')`
11. `('control_value', 'Upload', '40 percent')`

## TAB-005: A new toolbar tab accepts typing immediately and a background tab can be closed in place

Fixture: `isolated local installation`.

Behaviors: `toolbar-tabs`.

1. `('command', 'New Tab')`
2. `('target_visible', 'Tab 2', 'button')`
3. `('run_focused', 'printf toolbar-keyboard-owner')`
4. `('output', 'toolbar-keyboard-owner')`
5. `('context', 'Tab 1', 'button')`
6. `('click', 'Close Tab', 'menu')`
7. `('count', 'tabs', 1)`
8. `('target_visible', 'Tab 2', 'button')`
9. `('output', 'toolbar-keyboard-owner')`

## TAB-006: Closing the selected tab follows its displayed position and focuses the surviving shell

Fixture: `isolated local installation`.

Behaviors: `toolbar-tabs`, `focus-close`.

1. `('command', 'New Tab')`
2. `('target_visible', 'Tab 2', 'button')`
3. `('run', 'slot=two')`
4. `('command', 'New Tab')`
5. `('target_visible', 'Tab 3', 'button')`
6. `('command', 'New Tab')`
7. `('target_visible', 'Tab 4', 'button')`
8. `('run', 'slot=four')`
9. `('click', 'Tab 3', 'button')`
10. `('context', 'Tab 3', 'button')`
11. `('click', 'Close Tab', 'menu')`
12. `('no_control', 'Tab 3', 'button')`
13. `('run_focused', 'printf \'%s\' "$slot" > after-middle')`
14. `('file_text', 'after-middle', 'four')`
15. `('chord', 'ctrl+shift+w')`
16. `('no_control', 'Tab 4', 'button')`
17. `('run_focused', 'printf \'%s\' "$slot" > after-last')`
18. `('file_text', 'after-last', 'two')`
19. `('middle', 'Tab 1')`
20. `('no_control', 'Tab 1', 'button')`
21. `('run_focused', 'printf \'%s\' "$slot" > after-background')`
22. `('file_text', 'after-background', 'two')`

## TAB-007: The coordinator hides its parent's tab bar and returning restores the selected shell

Fixture: `single-coordinator`.

Behaviors: `toolbar-tabs`.

1. `('click', 'Fixture', 'row')`
2. `('command', 'New Tab')`
3. `('target_visible', 'Tab 2', 'button')`
4. `('run', 'slot=second')`
5. `('click', 'Coordinator', 'row')`
6. `('visible', 'Codex · Coordinator')`
7. `('no_control', 'Tab 1', 'button')`
8. `('no_control', 'Tab 2', 'button')`
9. `('no_control', 'New Tab', 'button')`
10. `('target_visible', 'Settings', 'button')`
11. `('click', 'Fixture', 'row')`
12. `('target_visible', 'Tab 1', 'button')`
13. `('target_visible', 'Tab 2', 'button')`
14. `('target_visible', 'New Tab', 'button')`
15. `('run_focused', 'printf \'%s\' "$slot" > restored-tab')`
16. `('file_text', 'restored-tab', 'second')`
17. `('click', 'Coordinator', 'row')`
18. `('command', 'New Tab')`
19. `('target_visible', 'Tab 3', 'button')`
20. `('target_visible', 'New Tab', 'button')`

## CLOSE-005: A pending group closure shows progress and preserves the checkout's working files

Fixture: `dirty-checkout`.

Behaviors: `workspace-removal`.

1. `('click', 'Fixture', 'row')`
2. `('context', 'Fixture', 'row')`
3. `('click', 'Close Workspace', 'menu')`
4. `('visible', 'Close project and its open worktrees?')`
5. `('suspend_daemon',)`
6. `('click', 'Close', 'button')`
7. `('visible', 'Closing workspace')`
8. `('no_control', 'Tab 1', 'button')`
9. `('resume_daemon',)`
10. `('settle_count', 'workspaces', 0)`
11. `('file_text', '../Fixture checkout/dirty.txt', 'Keep this uncommitted work\n')`

## UPDATE-016: Reopening a verified upgrade reuses the downloads and refreshes the session plan

Fixture: `update-available`.

Behaviors: `staged-upgrade`.

1. `('click', 'Upgrade available', 'button')`
2. `('enabled', 'Upgrade and Restart', 'button')`
3. `('remember_release_downloads',)`
4. `('click', 'Cancel', 'button')`
5. `('enabled', 'Upgrade available', 'button')`
6. `('command', 'New Tab')`
7. `('count', 'tabs', 2)`
8. `('click', 'Upgrade available', 'button')`
9. `('enabled', 'Upgrade and Restart', 'button')`
10. `('visible', '2 running terminals')`
11. `('same_release_downloads',)`
12. `('click', 'Cancel', 'button')`
13. `('count', 'panes', 2)`

## PREVIEW-010: An older machine explains missing preview support while local integrations remain available

Fixture: `remote-limited`.

Behaviors: `file-previews`.

1. `('open_file_preview', 'text', True)`
2. `('visible', 'Update this machine’s Jam server to preview files.')`
3. `('click', 'Close preview', 'button')`
4. `('settings', 'Integrations')`
5. `('preview_integrations', 'Available')`
6. `('click', 'Local', 'picker')`
7. `('click', 'Fixture', 'menu')`
8. `('preview_integrations', 'Update the Jam server')`
9. `('click', 'Cancel', 'button')`
10. `('remote_workspace_preserved',)`

## RESET-001: Codex listed reset requires confirmation and refreshes the remaining balance

Fixture: `usage-configured-login`.

Behaviors: `free-resets`.

1. `('reset_offer', 'listed')`
2. `('click', 'Show Codex usage details', 'button')`
3. `('visible', 'Use reset…')`
4. `('absent', 'Free resets')`
5. `('absent', 'No usage limits reported')`
6. `('absent', '1 reset available')`
7. `('click', 'Use reset…', 'button')`
8. `('visible', 'Use one free reset for fixture@example.invalid?')`
9. `('click', 'Cancel', 'button')`
10. `('reset_receipts', 'codex', 0, 'listed')`
11. `('visible', 'Use reset…')`
12. `('click', 'Use reset…', 'button')`
13. `('click', 'Use free reset', 'button')`
14. `('visible', '13%')`
15. `('visible', '7%')`
16. `('absent', '0 resets available')`
17. `('no_control', 'Use reset…', 'button')`
18. `('reset_receipts', 'codex', 1, 'listed')`
19. `('click', 'Done', 'button')`
20. `('visible', '7%')`

## RESET-002: Codex count reset requires confirmation and refreshes the remaining balance

Fixture: `usage-configured-login`.

Behaviors: `free-resets`.

1. `('reset_offer', 'count')`
2. `('click', 'Show Codex usage details', 'button')`
3. `('visible', 'Use reset…')`
4. `('absent', 'Free resets')`
5. `('absent', 'No usage limits reported')`
6. `('absent', '1 reset available')`
7. `('click', 'Use reset…', 'button')`
8. `('visible', 'Use one free reset for fixture@example.invalid?')`
9. `('click', 'Cancel', 'button')`
10. `('reset_receipts', 'codex', 0, 'count')`
11. `('visible', 'Use reset…')`
12. `('click', 'Use reset…', 'button')`
13. `('click', 'Use free reset', 'button')`
14. `('visible', '13%')`
15. `('visible', '7%')`
16. `('absent', '0 resets available')`
17. `('no_control', 'Use reset…', 'button')`
18. `('reset_receipts', 'codex', 1, 'count')`
19. `('click', 'Done', 'button')`
20. `('visible', '7%')`

## RESET-003: Claude claude reset requires confirmation and refreshes the remaining balance

Fixture: `usage-configured-login`.

Behaviors: `free-resets`.

1. `('reset_offer', 'claude')`
2. `('click', 'Show Claude usage details', 'button')`
3. `('visible', 'Use reset…')`
4. `('absent', 'Free resets')`
5. `('absent', 'No usage limits reported')`
6. `('absent', '1 reset available')`
7. `('click', 'Use reset…', 'button')`
8. `('visible', 'Use one free reset for fixture@example.invalid?')`
9. `('click', 'Cancel', 'button')`
10. `('reset_receipts', 'claude', 0, 'claude')`
11. `('visible', 'Use reset…')`
12. `('click', 'Use reset…', 'button')`
13. `('click', 'Use free reset', 'button')`
14. `('visible', '13%')`
15. `('visible', '7%')`
16. `('absent', '0 resets available')`
17. `('no_control', 'Use reset…', 'button')`
18. `('reset_receipts', 'claude', 1, 'claude')`
19. `('click', 'Done', 'button')`
20. `('visible', '7%')`

## RESET-004: An unconfirmed Codex reset reuses its attempt ID after the app relaunches

Fixture: `usage-configured-login`.

Behaviors: `free-resets`.

1. `('reset_offer', 'unconfirmed')`
2. `('click', 'Show Codex usage details', 'button')`
3. `('visible', 'Use reset…')`
4. `('click', 'Use reset…', 'button')`
5. `('click', 'Use free reset', 'button')`
6. `('visible', 'Codex did not confirm this reset.')`
7. `('reset_receipts', 'codex', 1, 'unconfirmed')`
8. `('click', 'Done', 'button')`
9. `('relaunch',)`
10. `('click', 'Show Codex usage details', 'button')`
11. `('click', 'Use reset…', 'button')`
12. `('click', 'Use free reset', 'button')`
13. `('visible', '13%')`
14. `('reset_receipts', 'codex', 2, 'unconfirmed')`

## RESET-005: A cached free reset survives reopening and relaunching the app without another provider read

Fixture: `usage-configured-login`.

Behaviors: `free-resets`.

1. `('reset_offer', 'listed')`
2. `('click', 'Show Codex usage details', 'button')`
3. `('visible', 'Use reset…')`
4. `('remember_reset_reads',)`
5. `('click', 'Done', 'button')`
6. `('relaunch',)`
7. `('click', 'Show Codex usage details', 'button')`
8. `('stable_visible', 'Use reset…', 2)`
9. `('same_reset_reads',)`
10. `('reset_receipts', 'codex', 0, 'listed')`

## RESET-006: An account mismatch blocks redemption and an explicit retry loads the verified account

Fixture: `usage-configured-login`.

Behaviors: `free-resets`.

1. `('reset_offer', 'mismatch')`
2. `('click', 'Show Codex usage details', 'button')`
3. `('visible', 'Codex could not verify the selected account')`
4. `('no_control', 'Use reset…', 'button')`
5. `('reset_receipts', 'codex', 0, 'mismatch')`
6. `('reset_offer', 'listed')`
7. `('click', 'Retry', 'button')`
8. `('visible', 'Use reset…')`
9. `('enabled', 'Use reset…', 'button')`

## RECOVERY-008: An interrupted working Claude session gets one continuation in its original conversation

Fixture: `provider-detected`.

Behaviors: `agent-recovery`.

1. `('run', 'mkdir Worker && jam workspace create "$PWD/Worker" --agent claude > worker-created.json')`
2. `('count', 'workspaces', 2)`
3. `('click', 'Worker', 'row')`
4. `('output', 'fixture-agent-resumed')`
5. `('agent_field', 'verified_launch', True)`
6. `('remember_layout',)`
7. `('click', 'Terminal', 'terminal', 0)`
8. `('remember_agent_session',)`
9. `('type_terminal', 'fixture pending job')`
10. `('key', 'ENTER')`
11. `('agent_field', 'activity', 'working')`
12. `('restart_server',)`
13. `('agent_output', 'fixture-continuation-received')`
14. `('same_agent_session',)`
15. `('one_launch_continuation',)`
16. `('same_layout',)`

## WORKER-001: A standalone worker receives provider defaults

Fixture: `provider-detected`.

Behaviors: `worker-permissions`.

1. `('run', 'mkdir Worker && jam workspace create "$PWD/Worker" --agent codex > worker-created.json')`
2. `('count', 'workspaces', 2)`
3. `('target_visible', 'Worker', 'row')`
4. `('worker_permission', False)`
5. `('click', 'Worker', 'row')`
6. `('visible', 'fixture-agent-resumed')`

## WORKER-002: A standalone worker receives explicit full access

Fixture: `provider-detected`.

Behaviors: `worker-permissions`.

1. `('run', 'mkdir Worker && jam workspace create "$PWD/Worker" --agent codex --yolo > worker-created.json')`
2. `('count', 'workspaces', 2)`
3. `('target_visible', 'Worker', 'row')`
4. `('worker_permission', True)`
5. `('click', 'Worker', 'row')`
6. `('visible', 'fixture-agent-resumed')`

## LAYOUT-006: Switching machines and reconnecting preserves the remote toolbar tabs and their live terminals

Fixture: `remote-connected`.

Behaviors: `toolbar-tabs`, `optimistic-layout`.

1. `('remote_shell', 'printf x > remote-tabs')`
2. `('command', 'New Tab')`
3. `('target_visible', 'Tab 2', 'button')`
4. `('remember_remote_tabs',)`
5. `('type_shell_command', 'printf y >> remote-tabs')`
6. `('key', 'ENTER')`
7. `('remote_file_text', 'remote-tabs', 'xy')`
8. `('click_workspace_row', 'Fixture', 'main')`
9. `('no_control', 'Tab 2', 'button')`
10. `('click', 'Remote project', 'row')`
11. `('target_visible', 'Tab 2', 'button')`
12. `('context', 'Fixture', 'machine')`
13. `('click', 'Disconnect', 'menu')`
14. `('context', 'Fixture', 'machine')`
15. `('click', 'Reconnect', 'menu')`
16. `('remote_shell', 'printf z >> remote-tabs')`
17. `('target_visible', 'Tab 2', 'button')`
18. `('same_remote_tabs',)`
19. `('remote_file_text', 'remote-tabs', 'xyz')`

## CREATE-016: Sidebar plus creates a home workspace and transfers focus to its terminal

Fixture: `isolated local installation`.

Behaviors: `creation`.

1. `('click', 'New Workspace', 'button')`
2. `('created_workspace', '.', False)`
3. `('target_visible', '~', 'row')`
4. `('run_focused', 'printf sidebar-home > sidebar-home.txt')`
5. `('home_file_text', 'sidebar-home.txt', 'sidebar-home')`
6. `('settle_count', 'workspaces', 2)`

## KEY-008: New Worktree shortcut from the terminal opens the focused branch field

Fixture: `isolated local installation`.

Behaviors: `creation`.

1. `('click', 'Terminal', 'terminal')`
2. `('chord', 'ctrl+shift+m')`
3. `('target_visible', 'Branch name', 'field')`
4. `('click', 'Cancel', 'button')`
5. `('settle_count', 'workspaces', 1)`
