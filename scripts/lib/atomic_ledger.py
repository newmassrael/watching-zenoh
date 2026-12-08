#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#
# The gate is its port, run as scripts/wz-verify.sh atomic_ledger by every
# caller of the gate. This file keeps only store_files and changelog_entries,
# the reader of the ledger the modules that import it share, until they are
# ported: lib/atomic_store_merge.py, lib/zephyr_board_table_gate.py.
"""The atomic store's ledger as one mapping, read without `mnemosyne-cli`.

R4403 (no register item) -- the store's ledger is sealed into segment files
(mnemosyne Round 1344, schema v49): the main file `docs/.atomic/workspace.atomic.json`
keeps the unsealed entries and lists each segment under `ledger_layout` with the sha256
of its bytes; the segments are `docs/.atomic/ledger/segment-NNNN.json`. A publishable
field is written only where it differs from its audit twin. A script that read
`changelog_entries` out of the main file alone would now see a few hundred entries of
four thousand and take that for the ledger, so every script reads it here.

This reads the ledger the way mnemosyne's `AtomicStore::load` does, and refuses what it
refuses: a segment that is missing, whose bytes are not the ones the main file pins,
written at another generation, or holding an entry the main file or an earlier segment
holds. An absent publishable field is filled from its audit twin, so an entry here is
the entry mnemosyne holds in memory.
"""

from __future__ import annotations

import hashlib
import json
import pathlib

ROOT = pathlib.Path(__file__).resolve().parents[2]
STORE = pathlib.Path("docs") / ".atomic" / "workspace.atomic.json"

# The audit field each publishable field mirrors, and what an absent audit field is.
TWINS = {
    "publishable_decision_summary": ("decision_summary", None),
    "publishable_changes_bullets": ("changes_bullets", []),
    "publishable_verification_bullets": ("verification_bullets", []),
    "publishable_impact_refs": ("impact_refs", []),
    "publishable_carry_forward_bullets": ("carry_forward_bullets", []),
}


class LedgerRefused(Exception):
    """The store's ledger cannot be read as one; the message names the file and why."""


def store_files(root: pathlib.Path | None = None) -> list[pathlib.Path]:
    """The main file and every segment it lists, in the order `load` reads them."""
    root = root or ROOT
    main = root / STORE
    data = json.loads(main.read_text(encoding="utf-8"))
    segments = (data.get("ledger_layout") or {}).get("segments") or []
    return [main] + [main.parent / s["file"] for s in segments]


def changelog_entries(root: pathlib.Path | None = None) -> dict:
    """Every changelog entry of the store at `root`, by id, publishable fields filled."""
    root = root or ROOT
    main = root / STORE
    if not main.is_file():
        return {}
    data = json.loads(main.read_text(encoding="utf-8"))
    version = data.get("schema_version")
    entries = dict(data.get("changelog_entries") or {})
    for segment in (data.get("ledger_layout") or {}).get("segments") or []:
        name = segment.get("file", "?")
        path = main.parent / name
        try:
            raw = path.read_bytes()
        except OSError as err:
            raise LedgerRefused(f"ledger segment `{name}`: it cannot be read: {err}") from err
        got = hashlib.sha256(raw).hexdigest()
        if got != segment.get("sha256"):
            raise LedgerRefused(
                f"ledger segment `{name}`: its sha256 is {got}, the main file records "
                f"{segment.get('sha256')}"
            )
        body = json.loads(raw)
        if body.get("schema_version") != version:
            raise LedgerRefused(
                f"ledger segment `{name}`: written at schema {body.get('schema_version')}, "
                f"the main file at {version}"
            )
        for entry_id, entry in (body.get("changelog_entries") or {}).items():
            if entry_id in entries:
                raise LedgerRefused(
                    f"ledger segment `{name}`: entry `{entry_id}` is also in the main file "
                    "or an earlier segment"
                )
            entries[entry_id] = entry
    if isinstance(version, int) and version >= 49:
        for entry in entries.values():
            for publishable, (audit, empty) in TWINS.items():
                if publishable not in entry:
                    entry[publishable] = entry.get(audit, empty)
    return entries
