# Jam interface

When building or changing a user-facing feature, check whether Jam already has it on another platform of the same type (desktop to desktop, phone to phone). If it does, use the [platform-parity skill](.agents/skills/platform-parity/SKILL.md).

Animate visible layout changes at the container that positions the affected views. When an item appears, disappears, or changes width, keep its identity stable and let adjacent items move smoothly into place. Keep unaffected items stationary. Use the existing Jam motion timing and respect Reduce Motion.
