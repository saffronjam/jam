---
name: platform-parity
description: Use when implementing or changing a Jam feature that already exists on another desktop or another phone platform. Compare the existing experience with the target and verify the user interaction.
---

# Platform parity

**Look at the existing feature before designing the change.** Choose a reference that already ships the feature on the same kind of device. Either platform can be the reference. Use `just design list` to find the relevant cases, then open the PNG returned by `just design get <case> --platform <platform>` in an image viewer. Read the case’s design note in the gallery or manifest. If the gallery lacks that state, inspect the running reference app or its implementation and tests.

**Identify what the user should experience.** Follow the feature from its entry point through the action to the visible result. Pick the details that matter for this change, such as which actions are available, what stays aligned when selection moves, or where focus returns after dismissal. Use the reference implementation or tests for behavior a still image cannot show. Honor the requested design and documented corrections. Use the target’s native controls, gestures and shortcut conventions where they serve the same interaction.

**Verify the target in the same state.** Use matching fixture data, appearance and comparable window or device size. Capture the target, view it alongside the reference, and exercise the action through its normal entry point. Judge layout, hierarchy and behavior directly. `just design check` tests screenshot reproducibility on one platform. At handoff, identify the reference case or source, link the target evidence, and state what interaction you verified. Explain intentional differences. If the target could not run, identify what remains unverified.

When a visible product or fixture change lands, flag every affected platform and case with `just design mark-stale --platform macos --case workspaces.find --reason "Describe the visible change"`. Use `--group` for shared frames and include cases where the surface appears behind a dialog. Run `just design list --platform macos --stale` for the Mac handoff. On each desktop, `just design capture --platform <platform> --stale` builds the checked-out commit and refreshes the pending screenshots. Visually inspect the resulting pairs before signing off.

For the Linux preview chip menu, use these two macOS references together.

```sh
just design get menus.chip --platform macos
just design get chips.rename --platform macos
```

The menu offers Rename and the sheet opens with the current label selected. On Linux, open the chip menu, choose Rename, type over the selection, and confirm. Check that the same chip displays the new label.
