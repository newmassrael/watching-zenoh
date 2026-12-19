# watching-zenoh — AI Agent Operating Guide

Auto-read at every session start. Defines the operating rules for the Mnemosyne
atomic store, the project's SSOT. Detail that matters only
for one action (push, license header, upstream citation, pin bump) lives in
`docs/agent-reference.md` — read the named section when you take that action.

Prior-session context comes from the atomic store changelog
(`query_section(.., include_changelog=true)` or `list_sections` →
ChangelogEntry traversal), not from a session log file.

## SSOT contract

The atomic store (`docs/.atomic/workspace.atomic.json`) is the single,
directly-validated SSOT. Its Section / ChangelogEntry bodies change only through
the typed `set_section_*` / `add_section_*` / `append-changelog-entry`
primitives, never through `Edit` / `Write` on the sidecar JSON: a typed
primitive validates against tier rules (T1 cross-ref orphan, frozen ledger)
before persisting, while a regex `Edit` silently drifts structure.

ARCHITECTURE.md, README.md and docs/*.md are ordinary
human-readable design notes: not parsed, not validated, may drift
from the store. Edit them directly. Read the SSOT with `mnemosyne-cli query` /
`query_section`. There is no `GENERATED.md` and no NarrativeSection /
`prose_blocks` escape hatch (`anti-patterns` #9); un-decomposable prose means
restructure the prose. Background: `docs/agent-reference.md` § Atomic store.

## Before mutating the atomic store

1. Read the Mnemosyne concepts not yet read this session, in order
   (`anti-patterns` is must-read second): `mnemosyne://concepts/` `overview`,
   `anti-patterns`, `atomic-store`, `frozen-ledger`, `tier-rules`, `workflow`.
   **Unreachable resources mean the MCP server is STALE, not absent** (it dies
   parsing a `mnemosyne.toml` field it does not know; the client says only
   `Connection closed`). Run `bash scripts/install-mnemosyne-mcp.sh`, restart
   the session, and do NOT edit `mnemosyne.toml` to make the old server start.
   Pin-bump procedure: `docs/agent-reference.md` § Stale MCP server and the
   tool pin.
2. Run `validate_workspace` and snapshot the baseline (T1 orphan count, ledger
   entries/sections, style violations) to compare after your mutation.
3. For section-targeted changes: `query_section(section_id,
   include_related=true, include_changelog=true)` first.

## Mutation rules

- Section body edits → `set_section_*` / `add_section_*` (MCP or
  `mnemosyne-cli`). Never `Edit` / `Write` the sidecar JSON.
- Changelog entries (atomic ledger and `rfc-open-questions-log.md::Change log`)
  → pass `scripts/append-round.sh`'s arguments, without `--entry-id`, after
  `--` to **`bash scripts/land.sh`**: `--decision-file <path> --changes-file
  <path> --verification-file <path> --impact <id>[,<id>...] --carry-file
  <path>`. The queue integrator files the round under the number the store
  gives it (`scripts/file-round.sh`). **`--impact` takes STORE SECTION IDS**
  (copy from `mnemosyne-cli query --list-sections`), not the §-number you
  would say aloud. `land.sh` checks them before submitting; once an entry
  freezes, a bad ref costs a whole re-citing round.
- After every mutation → `validate_workspace`: orphan delta 0, T3 warn count
  not increased, entries/sections delta matches the call.
- If a mutation references a section that does not exist yet, add the target
  section first.

## Local CI gates

One-time per clone: `git config core.hooksPath .githooks`, and the merge
driver of `deploy/tokio_exit_ratchet.json` (`docs/agent-reference.md`
§ Local CI gates). Requires `mnemosyne-cli` and `python3` on `PATH` (a missing python3 is a hard FAIL).

- **pre-commit** — Cargo.toml ↔ Cargo.lock pairing, `cargo fmt --check`,
  schema pin (store `schema_version` ≤ `MNEMOSYNE_MAX_SCHEMA`; bump
  `MNEMOSYNE_REV` and `MNEMOSYNE_MAX_SCHEMA` together in their own commit),
  `mnemosyne-cli validate-workspace` (no new T1 orphan), and the identity,
  home paths and shell syntax the commit would publish.
- **commit-msg** — enforces `COMMIT_FORMAT.md`: subject and body ≤72 bytes per
  line, no multi-line bullet wraps, no Co-Authored-By / "Generated with Claude
  Code" / emoji.
- **Push to `main` only with `bash scripts/land.sh`** (owner, 2026-10-27). It
  submits HEAD to the landing queue (`bx --land`, `[land]` in `bx.toml`),
  prints `LAND_ITEM=<id>` and ends; `bash scripts/land.sh --wait <item>`
  waits for its end and moves the branch onto `origin/main`. The queue's one
  integrator merges it, files its ledger round with the number the store
  gives it there, judges it with the pre-push hook and pushes.
  No lane runs before `land.sh`, and neither it nor the queue runs one
  (owner, 2026-12-05: local verification and a landing each within five
  minutes). Hosted CI judges the lanes on every push to main, and a red there
  is a round with an owner. `bash scripts/verify-once.sh` is used only to run
  again a red lane named by that run (`--only-red`); it is no step of a
  landing. Never chain the whole gate by hand.
  Append-round arguments after `--` (no `--entry-id`) become a round
  descriptor committed under `docs/rounds/pending/` (`scripts/file-round.sh`).
  Pre-push gate 0p refuses a push to main from any clone but the integrator's
  (`wz.land-integrator`).
- **pre-push** — the publication gates, main's one writer, the schema pin, no
  pending ABI record on main, and the SSOT; everything else belongs to hosted
  CI (owner, 2026-09-23, 2026-10-27 and 2026-12-05). Deferral is printed and is
  not a local pass. Before `land.sh` an author checks the crates it touched
  (`cargo check`) and runs the tests it wrote or changed, by name; do not
  repeat a broad sweep because a push is near.
  The hook has no opt-in sweep: `bash scripts/verify-once.sh` re-runs a named
  red lane and `bash scripts/run-ci.sh` is the full local CI.
  Gate list and timings: `docs/agent-reference.md` § Local CI gates.
- **One lane, one item** (owner, 2026-12-10; 2026-12-05 for what a worker
  runs). A worker on one item verifies only that item: `cargo check` of the
  crates it touched and the tests it wrote or changed, by name — not clippy,
  the full gate array, the Layer C0 family or the count-guard oracle, which
  hosted CI runs on each push to main. Each lane lands as an item of its own
  with `bash scripts/land.sh`; no branch merges lanes by hand to be judged
  as one, so the queue returns only the item that broke. The queue's compile
  of the forms a change reaches (pre-push gate 1l) is a compile check, not a
  lane run. The cost the batch
  of 2026-10-09 shared is shared by the input-keyed receipts: a lane or build
  shape whose key holds a pass is run by nobody again. Do not hold work
  waiting for a hosted run; read its result when it arrives. Never skip a
  failing gate and never bypass the hooks.

## A change keeps its name

Every commit carries a `Change-Id:` trailer (`COMMIT_FORMAT.md` §3a; the
commit-msg hook writes it). A branch's work is judged merged by that name when
its patch differs on main (bx RFC 0087), so:

- take another branch's work with `git cherry-pick`, never by retyping it;
- a commit that writes another commit's work again carries
  `Supersedes: <that commit's Change-Id>`;
- work that will not land is abandoned on the record
  (`bx-wt abandon <name> --reason "..." --apply`), not left as a branch.

## License + SPDX header policy

Source-available, non-commercial or commercial:
`LicenseRef-watching-zenoh-NonCommercial-1.0` OR
`LicenseRef-watching-zenoh-Commercial` (see `LICENSE`, `LICENSE-COMMERCIAL.md`).
Author-side source files carry this header:

```
SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
```

Applies to `sources/**.scxml`, `crates/**/*.rs`, `deploy/**.yaml`. Do NOT add it
to `out/**` (generated; SCE owns that header policy) and do not overwrite an
SCE-emitted one. Vendored code keeps its original header; Markdown/JSON/TOML
inherit `LICENSE`. `scripts/lib/relicense_spdx.py` requires an explicit mode
(`--check` / `--apply` / `--selftest`). Detail: `docs/agent-reference.md`
§ License.

## Hard prohibitions

- Do not `Edit` / `Write` `mnemosyne.toml` to bypass validation. If a violation
  genuinely cannot be fixed, raise it explicitly.
- Do not retroactively rewrite an existing changelog entry body — frozen-ledger
  anti-pattern. Corrections arrive as new entries.
- Do not drive T3 warn / T4 info counts to zero by mass prose rewrite — the
  warning surface is intentionally non-zero (Round 138 tier mobility ratify).

## External references

Reference sources, not dependencies — wz is written from scratch, and upstream
zenoh / zenoh-c / zenoh-pico are presets of wz, not its boundary; these sources
are what those presets are measured against.
Read them directly whenever SCE / Zenoh state is in question; never infer from
memory. **Machine-local absolute paths are NOT recorded here** (committed file;
resolve per machine, keep in agent memory).

- **SCE** — codegen engine; pinned, read-only from wz sessions.
- **Zenoh (Rust), at the PINNED version** — core crates (`zenoh`,
  `zenoh-protocol`, `zenoh-codec`, `zenoh-buffers`, `zenoh-keyexpr`,
  `zenoh-config`, `zenoh-link-*`). The version compared against and enforced is
  `UPSTREAM_VERSION` in `scripts/lib/upstream_feature_census.py` (1.10.2). The
  number written here is HELD by `scripts/lib/claude_md_upstream_pin_gate.py`,
  which fails on any version token in this bullet that differs from the
  constant, and on a bullet that no longer names the constant or states a
  version; move the constant and this number in one commit. Do NOT locate the
  tree yourself: `upstream_root()` in
  `scripts/lib/upstream_citation_anchor_gate.py` is the one resolver, and it
  accepts only a checkout of exactly that version (none found is a FAIL). Never
  cite from a checkout of any other version left on the machine.
- **Zenoh STORAGE upstream** (`zenoh-plugin-storage-manager`,
  `zenoh-backend-traits`) — needs a DELIBERATE checkout of the `zenoh` repo's
  `plugins/` tree at the pinned version; no build provisions it. Whether it
  exists on THIS machine is a fact to establish per session, never to inherit
  from a note. Absent → A3-UNAUDITED is the honest state.
- **zenoh-pico**, **`vendor/sce`** — git SUBMODULES; empty in a clone that did
  not init submodules (`git submodule update --init`).

Full detail and the failure history: `docs/agent-reference.md` § External
references.

## Response style

- Korean for prose; file paths and code identifiers in English.
- Cite file:line for any source claim. No memory-only assertions about
  SCE / Zenoh state — verify by direct read.
- Complex multi-line regex on a registered doc → ask the user to apply it
  manually rather than risk corruption.

## Auto-kickoff trigger

사용자가 첫 메시지로 `/kickoff`, `시작`, `이어가자`, `kickoff` 중 하나만
입력하면 `kickoff` 스킬(`.claude/skills/kickoff/SKILL.md`)을 그대로 수행한다.
절차는 그 스킬에만 있다.
