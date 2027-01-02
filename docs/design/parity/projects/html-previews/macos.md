# macOS · HTML previews

The user requested these changes on 2 January in project `html-previews`. Compare the original desktop cases at `9704a68` with the [Linux results](linux.md) from `083dcdf`. The Swift changes passed parsing and formatting on Linux. Build and verify them on macOS before checking off these items.

- [ ] **JavaScript setting** (`html-setting`, `settings.integrations`). Check the inline **Allow JavaScript** checkbox beside HTML. It starts unchecked and the renderer status stays separate. Cancel a change, then save it and reopen Settings.
- [ ] **Interactive preview** (`html-scripts`, `previews.html`). Run `PREVIEW-002` and `PREVIEW-009`. Turn scripts on and off with the page open. Check Find, isolated temporary storage and blocked requests.
- [ ] **Default browser** (`html-browser`, `previews.html`). Open a local HTML file with spaces and a # in its name. Check the original file opens in the default browser. Narrow the drawer to check the icon. Remote files should omit this action.
- [ ] **Size limit** (`html-limit`). Verify that 100 MiB of HTML renders through the last line. Check that Raw still scrolls in pages and Markdown keeps its 2 MiB limit.
- [ ] **Size warning** (`preview-warning`). Open HTML one byte over the limit. Check the warning fits the text or wraps within the drawer. Dismiss it without moving the first line. Run `PREVIEW-004` for Markdown.

Refresh and inspect `settings.integrations` and `previews.html` on macOS. Remote sites with multiple files use the existing SSH preview links.
