# Linux · HTML previews

The user requested these changes on 2 January in project `html-previews`. The original cases are at `9704a68`. The desktop changes landed in `ab0adb8` and `3a32540`, with Linux pointer alignment in `083dcdf`. See the [macOS checklist](macos.md).

- [x] **JavaScript setting** (`html-setting`). The user's follow-up in `3011762` supersedes the original placement beside the HTML label. In [settings.integrations](../../../linux/settings/integrations.png), the 14 px checkbox and **Allow JavaScript** label sit just before the availability check on the right. Verified clicks on the label and checkbox, Save and Cancel in both themes.
- [x] **Startup** (`html-startup`, `3011762`). Sampled the dark preview while opening a self-contained HTML app. The empty white frame appeared before the change. The updated preview kept the Jam loading surface until the page rendered.
- [x] **Interactive preview** (`html-scripts`). `PREVIEW-002` covered the static default, inline scripts, blocked requests and Find. Verified separate temporary storage in the drawer and expanded view, then reopened the document with empty storage.
- [x] **Default browser** (`html-browser`). Checked the icon in [previews.html](../../../linux/previews/html.png) and the label in a wide drawer. A test default browser received the original local path with spaces and a #. Remote files use Jam’s existing preview links for multi-file sites.
- [x] **Size limit** (`html-limit`). Rendered a marker at the end of a 100 MiB HTML document with scripts off and on. Switched to paged Raw. The fixture in `PREVIEW-002` also splits a UTF-8 character across two chunks.
- [x] **Size warning** (`preview-warning`). Opened HTML one byte over the limit. The card fit its text in a wide drawer and wrapped in a narrow one. Pointer clicks dismissed both without moving the first line. `PREVIEW-004` checked dismissal and scrolling for Markdown over 2 MiB.
