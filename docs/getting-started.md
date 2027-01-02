# Getting started

Download Jam for your platform from the [latest release](https://github.com/saffronjam/jam/releases/latest).

## macOS

On an Apple Silicon Mac running macOS 14 or later, unzip the Mac download, move `Jam.app` to `~/Applications`, and open it. The app is ad-hoc signed. If macOS blocks the first launch, approve Jam in **System Settings → Privacy & Security**.

To use `jam` from your shell, run the command below and add `~/.local/bin` to your `PATH`.

```sh
~/Applications/Jam.app/Contents/Resources/bin/jam install-cli
```

## Linux

The x86-64 AppImage runs on Wayland with glibc 2.39 or later (Ubuntu 24.04 or newer, for example). Save the AppImage in a writable folder and run it there.

```sh
chmod +x Jam-x86_64.AppImage
./Jam-x86_64.AppImage
```

The AppImage includes GTK, the offline PDF, Markdown and syntax renderers, image and movie decoders, Jam's CLI, and its server.

For CLI commands, run `./Jam-x86_64.AppImage --cli --help`. On systems without FUSE, launch with `APPIMAGE_EXTRACT_AND_RUN=1 ./Jam-x86_64.AppImage`.

## Open a workspace

Choose **Open Workspace…** and select your project folder. Use **New Worktree** to work on a new or existing Git branch.

To work with Claude Code or Codex, install and sign in to the agent on the machine where it will run. Enable it in **Settings → Agents**. To delegate tasks across worktrees, right-click a workspace and add a [coordinator](coordinators.md).

To work over SSH, choose **Add Machine** in the sidebar and enter your SSH destination. See [remote workspaces](remote-workspaces.md) for server requirements and connection options.

Check for updates in **Settings → General**. See [upgrading Jam](upgrading.md) for CLI commands and what happens to running sessions.

## Select several workspaces

Click a workspace or worktree, then Shift-click another to select the visible range. Ctrl-click adds or removes one row. On macOS, Command-click works too. The last selected row stays selected. Click normally to return to a single selection.

Right-click any selected row to see the actions shared by the whole selection. Machine headings, repository headings and coordinators are skipped. To close a parent, include all its open worktrees. Jam lists the targets before closing workspaces or deleting checkouts. Each checkout is processed separately. If Git refuses a deletion, Jam reports the failure and leaves local changes in place.

## Window placement

Jam remembers the window size and whether it was maximized or full screen. On macOS it returns to the previous display when available. On Wayland the compositor places normal windows. Jam requests the saved display for full screen.

## Arrange panes

On Linux, drag a terminal or preview by its header. The remaining panes fill the space while you drag. Move to the edge of a terminal to see where the pane will land. Release to dock it or press Escape to cancel.

## File previews

Control-click a file path in terminal output to preview it beside the terminal. On Linux, the preview opens on the right. Drag the filename to a terminal edge to share its space, or to the outer edge of the tab to span the full height or width. Opening another file reuses that pane. The expand button opens a larger view.

With a text preview open, press **Ctrl+F** on Linux or **Cmd+F** on macOS to search it. **Enter** and **Shift+Enter** move between matches. **Escape** closes Find. You can search source files, formatted Markdown and HTML, table cells, Git comparisons and PDFs with a text layer.

Scroll through long text files in either direction. Jam fetches more text as you approach it and highlights common source and config files, including Python, Rust, TypeScript, JavaScript, JSON, TOML, and YAML.

In source previews, use the **15 px** menu to adjust text size from 12 to 20 px. The drawer and expanded view have separate settings. Follow the vertical guides to see which lines belong together. Line numbers stay out of copied text. If Jam opens partway through a large file without a known line number, it leaves the numbers blank.

Markdown opens formatted with tables and Mermaid diagrams. By default, HTML files (`.html` and `.htm`) open as static pages with inline styles and scripts turned off. Both formats can show images from the document’s directory and its subdirectories. Choose **Raw** to read the source. Links to specific lines, HTML over 100 MiB and Markdown over 2 MiB open in Raw view. Dismiss the size warning with **×** to see the lines beneath it.

For trusted, self-contained HTML, go to **Settings → Integrations → File previews**, turn on **Allow JavaScript** on the right of the **HTML** row, and save. This reloads open HTML previews and applies to local and remote files. Scripts run in a sandbox that allows inline JavaScript, styles and embedded images and fonts. It blocks requests for other files and network resources. Each page gets temporary storage that clears when you reload or close the preview.

Use **Open in browser** in a local HTML preview to open the original file in your default browser. In a narrow pane, use the browser icon. For a multi-file site on a remote machine, serve the site there and open its loopback URL through a Jam pane preview link. Jam forwards the port over SSH.

On Linux, use the percentage menu to zoom a formatted HTML page from 25% to 300%. With the page focused, use **Ctrl++** and **Ctrl+−** to zoom or **Ctrl+0** to reset. The drawer and expanded preview keep separate zoom levels.

CSV, TSV (`.tsv` or `.tab`) and pipe-separated (`.psv`) files open as tables. The first row stays visible as a header. Use the arrows to page through up to 250 rows at a time. Jam reads more data as needed, even for files over 2 MiB. If the columns look wrong, choose Comma, Semicolon, Tab or Pipe from the footer.

Click a column heading to sort the whole table in ascending order. Click again for descending order, then once more to restore file order. Sorting reads the selected column in the background. The index supports up to two million data rows and 16 million characters of sort keys. Larger files still support paging and Find.

Tables use UTF-8. Choose **Raw** to read long fields in full or inspect records over 2 MiB or 4,096 columns. Links to specific lines open in Raw view.

In Raw view, **Show Git changes** opens a read-only side-by-side comparison of HEAD and the working file with syntax highlighting. New files open in a single pane. Split comparisons support text up to 16 MiB per side.

Images open fitted to the preview. Choose **100%** to inspect individual pixels and drag to pan. On Linux, **Fit** also enlarges small images. SVG files open in **Preview**. Choose **Raw** to read the SVG source. Line links and SVG files over 2 MiB open in Raw view.

PDFs open at page width. Scroll continuously, use the arrows or enter a page number, and select text to copy it. The percentage button resets zoom to 100%. **Fit width** follows the pane as you resize it. The drawer and expanded view keep your place and remember their own zoom settings. Jam previews unencrypted PDFs up to 128 MiB and 5,000 pages.

Animated GIFs play while visible. MP4 and MOV previews support 0.25×, 0.5×, 1× and 2× playback. Linux also supports WebM recordings. Expanding a video keeps its position and speed. Jam reads the requested ranges from the machine that owns the pane. **Settings → Integrations** shows which file previews are available for each machine.
