# macOS · HTML previews

The user requested these changes on 2 January in project `html-previews`. Compare the original desktop cases at `9704a68` with the [Linux results](linux.md) through `6e4e5f1`. The Swift changes passed parsing and formatting on Linux. Build and verify them on macOS before checking off these items.

- [ ] **JavaScript switch** (`html-setting`, `6e4e5f1`). The user chose a compact switch to replace the checkbox in `3011762`. In Settings → Integrations → File previews, compare [settings.integrations · off](../../../linux/settings/integrations.png) and [settings.integrations-javascript · on](../../../linux/settings/integrations-javascript.png). Keep **Allow JavaScript** and the switch on the right of the HTML row, just before the separate availability check. Verify the label and check stay put in both themes.
- [ ] **JavaScript preference** (`html-setting`). Start with a fresh profile and confirm the switch is off. Click the label and confirm it stays off. Turn it on and cancel. Reopen Settings, turn it on again and save. Verify it stays on after reopening, then save it off again.
- [ ] **Startup** (`html-startup`, `3011762`). Open a dark self-contained HTML app with scripts enabled. Confirm the empty white frame stays hidden during loading. Check that a plain, unstyled page remains legible.
- [ ] **Interactive preview** (`html-scripts`, `previews.html`). Run `PREVIEW-002` and `PREVIEW-009`. Turn scripts on and off with the page open. Check Find, isolated temporary storage and blocked requests.
- [ ] **Default browser** (`html-browser`). Open a local HTML file with spaces and a # in its name. Check the original file opens in the default browser. Narrow the drawer to compare the icon against [previews.html](../../../linux/previews/html.png). Remote files should omit this action.
- [ ] **Size limit** (`html-limit`). Verify that 100 MiB of HTML renders through the last line. Check that Raw still scrolls in pages and Markdown keeps its 2 MiB limit.
- [ ] **Size warning** (`preview-warning`). Open HTML one byte over the limit. Check the warning fits the text or wraps within the drawer. Dismiss it without moving the first line. Run `PREVIEW-004` for Markdown.

Refresh and inspect `settings.integrations`, `settings.integrations-javascript` and `previews.html` on macOS. Remote sites with multiple files use the existing SSH preview links.
