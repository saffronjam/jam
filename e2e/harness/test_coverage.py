from copy import deepcopy

import pytest

from jam_e2e.coverage import inventory, validate


def test_every_behavior_has_executable_coverage():
    ledger, owners = inventory()
    assert owners["BIND-009"] == owners["BIND-013"] == "native"
    assert owners["BIND-001"] == "desktop"
    assert owners["TERM-005"] == "pty"
    assert all(owners[key] == "native" for key in ("GIT-001", "GIT-002", "GIT-003"))
    assert owners["COORD-001"] == "native"
    assert owners["COORD-012"] == "desktop"
    assert len(owners) == len({case for row in ledger["behaviors"] for case in row["cases"]})


@pytest.mark.parametrize("defect", [
    "duplicate-behavior", "missing-native", "missing-desktop", "unmapped", "duplicate-owner",
    "duplicate-case", "no-cases", "empty-assertion", "no-assertions", "schema",
])
def test_incomplete_behavior_inventory_fails(defect):
    desktop, native = ["TAB-001"], ["COORD-001"]
    row = dict(id="tasks", cases=desktop + native, assertions=["Task label is visible"])
    ledger = dict(schema=2, behaviors=[row])
    if defect == "duplicate-behavior":
        ledger["behaviors"].append(deepcopy(row))
    elif defect == "missing-native":
        native.clear()
    elif defect == "missing-desktop":
        desktop.clear()
    elif defect == "unmapped":
        desktop.append("NEW-001")
    elif defect == "duplicate-owner":
        native.extend(desktop)
    elif defect == "duplicate-case":
        row["cases"].extend(native)
    elif defect == "no-cases":
        row["cases"].clear()
    elif defect == "empty-assertion":
        row["assertions"] = [" "]
    elif defect == "no-assertions":
        row["assertions"].clear()
    elif defect == "schema":
        ledger["schema"] = 1
    with pytest.raises(ValueError):
        validate(ledger, desktop, native)
