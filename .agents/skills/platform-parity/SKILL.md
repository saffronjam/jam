---
name: platform-parity
description: Use for Jam platform parity reviews, screenshot comparisons, applying saved decisions, continuing a platform handoff, or changing a shared desktop or phone feature.
---

# Platform parity

Start with the checked-in [parity projects](../../../docs/design/parity/projects/README.md). Check the relevant platform's open tasks and prior decisions before choosing a reference. A task may already be implemented on a newer branch. Verify it on that platform before checking it off.

**Look at the existing feature before designing the change.** Choose a reference that already ships the feature on the same kind of device. Either platform can be the reference. Use `just design list` to find the relevant cases, then open the PNG returned by `just design get <case> --platform <platform>` in an image viewer. Read the case’s design note in the gallery or manifest. If the gallery lacks that state, inspect the running reference app or its implementation and tests.

**Identify what the user should experience.** Follow the feature from its entry point through the action to the visible result. Pick the details that matter for this change, such as which actions are available, what stays aligned when selection moves, or where focus returns after dismissal. Use the reference implementation or tests for behavior a still image cannot show. Honor the requested design and documented corrections. Use the target’s native controls, gestures and shortcut conventions where they serve the same interaction.

## When either design could win

When both platforms have plausible designs and the request or existing decisions leave the choice open, give the user an interactive A/B review before changing that behavior. A review-only request ends at the report. Keep independent work moving.

1. Inspect each screenshot individually. Match state and data first. Skip equivalent cases and inherent platform conventions. Flag mismatched fixtures separately. A still can show a dim control but cannot prove what clicking it does.
2. Reuse [the offline decision page](../../../docs/design/parity/index.html). Copy it to `docs/design/<review-name>/index.html` beside the platform galleries. Keep the shared stylesheet and script links. Replace the title and the JSON in `#review`. Give the review a unique filename-safe ID, the Git revision containing the evidence, and two platform folder names with display labels in A/B order.
3. Give each independent choice a stable `id`, short `title`, matching gallery IDs in `cases`, and one concrete caption each in `a` and `b`. Lead with the clearest pair. Group repeated examples under one vote only when the same decision applies to all. Keep the page to screenshots, concise differences, a neutral choice and optional comment. Leave every choice open.
4. Open the page in a browser. Check both images and full-size links, navigation, draft recovery, and a Save answers → Load answers round trip in a disposable profile. Link the page and name the exported `<review-id>.json`. A browser draft is private to the browser. The downloaded file is the handoff.
5. When the user saves, read the matching export from their supplied location or Downloads. Check the review ID, revision, platforms and decision IDs against the page. Read each `keep` platform and comment together. Apply the chosen design only to that decision and within the user's authorized scope. Leave `unchanged` alone. Treat `null` as undecided and preserve comment-only feedback. Resolve conflicting instructions or changed evidence before acting. Verify each implemented choice on the affected platforms.

## Apply decisions and hand off across platforms

Use the [project format](../../../docs/design/parity/projects/README.md) for each reviewed set. When applying the export, translate every choice and its comment into the specific outcome for each affected platform. A comment can require changes to the winning platform too. Preserve explicit exceptions, theme preferences, interaction details and intentional differences. Distinguish stale samples and disabled states from product requirements. Never copy a defect or bypass a safety check to match a picture.

Work on the host you can exercise. Write actionable tasks for the other host in its project file and check them in with the local changes. Keep the original reference revision and case IDs. Give each task a concrete acceptance check and flag dependencies on the other platform. Leave outstanding items unchecked, including local work that still needs verification. A stale screenshot marker alone does not explain the desired change.

Before handoff, reconcile the project files against the export by decision ID. Each choice must have a task on the platform that needs to change or an explicit reason to leave it alone. Check both files for comments that affect both platforms. Link the project from the projects index so the next host can find it without the private export.

On the receiving host, read the matching file, check for intervening changes, implement and verify the outcome, then tick the task and record the evidence. Keep the decision history. When asked for a demo, provide a separate local before/after viewer of this platform's real captures, with the changed behaviors named and no voting controls.

## Verify the result

**Verify the target in the same state.** Use matching fixture data, appearance and comparable window or device size. Capture the target, view it alongside the reference, and exercise the action through its normal entry point. Judge layout, hierarchy and behavior directly. `just design check` tests screenshot reproducibility on one platform. At handoff, identify the reference case or source, link the target evidence, and state what interaction you verified. Explain intentional differences. If the target could not run, identify what remains unverified.

When a visible product or fixture change lands, flag every affected platform and case with `just design mark-stale --platform macos --case workspaces.find --reason "Describe the visible change"`. Use `--group` for shared frames and include cases where the surface appears behind a dialog. Run `just design list --platform macos --stale` for the Mac handoff. On each desktop, `just design capture --platform <platform> --stale` builds the checked-out commit and refreshes the pending screenshots. Visually inspect the resulting pairs before signing off.

For the Linux preview chip menu, use these two macOS references together.

```sh
just design get menus.chip --platform macos
just design get chips.rename --platform macos
```

The menu offers Rename and the sheet opens with the current label selected. On Linux, open the chip menu, choose Rename, type over the selection, and confirm. Check that the same chip displays the new label.
