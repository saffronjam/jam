# Jam interface

When building or changing a user-facing feature, check whether Jam already has it on another platform of the same type (desktop to desktop, phone to phone). If it does, use the [platform-parity skill](.agents/skills/platform-parity/SKILL.md).

Animate visible layout changes at the container that positions the affected views. When an item appears, disappears, or changes width, keep its identity stable and let adjacent items move smoothly into place. Keep unaffected items stationary. Use the existing Jam motion timing and respect Reduce Motion.

## Button feedback

For compact actions such as the Settings gear, workspace Git counts, pane split controls and preview or modal close buttons, keep the button background transparent on hover and press. Preserve the surrounding row’s hover and selection styling. Dim only the icon or text while pressed, then restore it on release. On Linux, use `jam-toolbar-icon` for plain icon buttons. Follow the Settings gear in `apps/linux/src/desktop.css` with 60% opacity over 40 ms on press and full opacity over 100 ms on release.

## Dialog motion

Use the same motion for all floating dialogs and alerts. Start 48 logical pixels above the resting position at zero opacity. Slide down and fade in over 340 ms with sine ease-in-out. Reverse the same motion on close, starting from the current progress if interrupted. Keep the dialog at its final size throughout. Never zoom the dialog or move the background. Fade the dimming layer in place and respect Reduce Motion.

On Linux, present an `adw::Dialog` or `adw::AlertDialog` in the main window. `apps/linux/src/window.rs` installs `install_dialog_motion` from `apps/linux/src/motion.rs` once for the window. It places the live sheet at its measured size during frame-clock layout to override libadwaita’s spring scale. A non-interactive snapshot finishes the reverse animation after native dismissal without delaying focus or input. Reuse this handler for new dialogs. Keep the simulated sheets in `apps/linux/src/ui_debug/dialogs.rs` and `apps/linux/src/desktop.css` in sync.

Pointed usage popovers grow and fade in from the arrow tip and reverse on dismissal. Scale the entire panel uniformly around the tip, keeping its shape and all content intact. See `apps/linux/src/usage/popover.rs`. Ordinary menus and system pickers keep their native behavior.

## Linux host probes

Use `just test native` or `bash scripts/linux-test-session xvfb-run -a <command>` for ad hoc GTK checks. Set a fresh private `XDG_RUNTIME_DIR` **before** starting any private D-Bus session. Reusing the login directory can unmount the desktop document portal and prevent Flatpak apps from starting. See `docs/development.md`.
