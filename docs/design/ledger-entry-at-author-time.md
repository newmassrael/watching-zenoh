# The ledger entry in its author's commit, its round stamped by the integrator

Status: design, 2026-12-04.

Where the round's gates run is `land-submit-side.md` section 2 (on the integrator), which supersedes
the author-time gates of section 1; the stamp serves that flow equally. Depends on mnemosyne Round
1349 (content-id keys, `seq`, schema 50), on a mnemosyne verb that proves a store diff is a stamp
(section 2), and on one bx change (`ledger-entry-at-author-time.bx-request.md`).

## 1. What changes

Today an item carries its round as a descriptor (`docs/rounds/pending/*.toml`, written by
`scripts/land.sh`). The integrator's `file-round` derive action reads the store's last
`Round N`, appends `Round N+1` with `append-round.sh --entry-id`, deletes the descriptor and
commits the result as a separate derived commit through the commit hooks. That is a fleet action
(`bx --actions`, minutes of fixed cost) plus a hooked commit (validate-workspace, about 20 s since
mnemosyne Round 1348), once per item, inside the queue's one serial section.

After the change the author appends the entry at author time. `land.sh -- <append-round args>`
runs `append-round.sh` (impact ids, prose gates, home-path scan, upstream-citation gate), which
runs `mnemosyne-cli append-changelog-entry` with no `--entry-id`. The store derives the key
(`E-<16 hex>`), the entry is pending, and it rides in the item's own commit, where the author's
pre-commit validates it (T1 at author time). The integrator merges (the store's merge driver
unions the new key), then stamps `seq` with `mnemosyne-cli sequence-changelog-entries`, an
O(landed) local step that runs no validate. The stamp is folded into the merge commit, and the
pre-push hook judges the merged tree as it does now. The descriptor, `file-round.sh` and the
`file-round` action are deleted.

## 2. The stamp runs no validate: a stamp is proved, not re-validated (decided: option b)

Folding the stamp into the merge commit passes the commit hooks, and wz's pre-commit runs
`validate-workspace` whenever the store is staged. The stamp must not pay that. A full validate
would only judge the same tree again.

- mnemosyne adds a verb on the Round 1349 branch, as its own commit:
  `mnemosyne-cli check-sequence-stamp --against <git rev>`. It reads the store committed at
  `<rev>` (segments spliced, as validate's committed-store reader does) and the store in the
  index. It exits 0 only when the two differ in exactly one way: some entries that were pending
  at `<rev>` gained a `seq`, and the new seqs run consecutively upward from the high water at
  `<rev>`. Entries may also have moved between the main file and a segment. Every other byte of
  the spliced document must be equal. Exit 1 names the first other difference, and exit 2 means
  it cannot read one side. Its cost is O(store), with no T1, T2 or T3 run.
- wz's `.githooks/pre-commit`: when the store is staged and
  `check-sequence-stamp --against HEAD` exits 0, it skips `validate-workspace` and prints why.
  Otherwise it validates as now. An amended merge commit has `HEAD` = the unstamped merge, so the
  stamp is exactly what the verb is asked about.
- The merged tree is still validated in full, once, by the pre-push SSOT gate (gate 2).

## 3. Ordering rules

- Main never holds a pending entry after the cutover; gate 2 enforces it (item C).
- One ledger entry per item, as today: `land.sh -- ...` refuses when `origin/main..HEAD`
  already adds one. A retry of a returned item keeps its entry commit, and running `land.sh`
  alone lands it again.
- `stamp-round.sh` names the entries in order. Entries already pending on the target come first
  (only during the transition, see item B), then the item's, then by key. It never takes a number.

## 4. Landing order and the files each item changes

The integrator reads `[land]` from the TARGET's `bx.toml` (bx `land/integrator.rs`), so an item
that changes `[land]` lands under the old one.

### Before item B: the descriptor in flight

`mnpin-1204`'s descriptor (the Round 1348 pin bump) lands under the old flow first. A descriptor
filed by the Round 1349 CLI fails, because that CLI refuses `--entry-id`.

### Item B: pin to Round 1349 and the author-time append

Item B lands under today's `derive = ["file-round"]`. It carries no descriptor, so `file-round.sh`
exits 0 before it reads the store and adds no commit. B's own entry is appended at author time
with the new CLI, lands pending, and is stamped by item C.

- `mnemosyne.toml` `[tool] pin` and `scripts/install-mnemosyne-cli.sh` (`MNEMOSYNE_REV` to the
  Round 1349 commit, `MNEMOSYNE_MAX_SCHEMA` 49 -> 50) change together, in their own commit.
  `schema-pin-gate.sh` and `verify-mnemosyne-pin.sh` read these values; confirm that they need no
  edit.
- The store: B's append is the first save under the new CLI. It migrates the store to v50 and
  rewrites the nine sealed segments once (each entry gains `seq`). The migration evidence goes
  with the item: bodies byte-identical, and every `Round N` resolving to the same entry.
- `scripts/land.sh`: with `-- <args>` it runs `append-round.sh` and commits the store
  (`docs: Carry the ledger entry of this landing`) instead of writing a descriptor. It refuses a
  second entry.
- `scripts/append-round.sh`: usage without `--entry-id`; it reports the derived id and refuses
  `--entry-id` itself.
- `.githooks/pre-commit`: the stamp-only skip (section 2).
- `bx.toml` `[land]`: `derive`, `derived` and `derive_message` are replaced by
  `stamp = "bash scripts/stamp-round.sh"` and `stamp_outputs = ["docs/.atomic/**"]`. They take
  effect from the next landing.
- New `scripts/stamp-round.sh`: resolves the pinned CLI as `file-round.sh` does and stamps in the
  section 3 order. Its selftest covers the order, and checks that a second run writes nothing.
- The exact-key readers marked B in section 5.

### Item C: the old path goes

Item C lands under B's `[land] stamp`. That stamp also stamps B's pending entry, and stamps it
first.

- Delete `scripts/file-round.sh`, `scripts/lib/round_descriptor.py`, `scripts/lib/ledger-round.sh`,
  `docs/rounds/pending/`, and `[actions.file-round]` in `bx.toml`. `[tools.mnemosyne-cli]
  needed_by` names `stamp-round` instead.
- `.githooks/pre-push` gate 2: also refuse a push to main whose store holds a pending entry, read
  from validate-workspace's `ledger dating` line. Its header (lines 180-186) describes the stamp.
- The readers marked C in section 5.

## 5. Every reader of a round by its key (audit, 2026-12-04)

Sweep: `scripts/`, `.githooks/`, `.github/`, `tools/`, `bx.toml` and `mnemosyne.toml`, for
store reads, `--changelog-entry` and `--list-changelog`, and `Round N` or `R<n>` parsing.
No Rust crate reads the store. Migrated `Round N` keys keep resolving by key, so a reader breaks
only on a round filed after the cutover (key `E-...`, round in `seq`), or on an author-time
citation, which can only name the content id.

| Reader | What it reads today | After the cutover | Change | Item |
|---|---|---|---|---|
| `scripts/lib/ledger-round.sh` `wz_last_round` | `Round N` lines of `--list-changelog` | numbers live in `seq` | delete (only caller is file-round) | C |
| `scripts/file-round.sh` | last round + 1, `--entry-id "Round N"` | the CLI refuses `--entry-id` | delete; replaced by `stamp-round.sh` | B/C |
| `scripts/lib/round_descriptor.py` | descriptor form, refuses `--entry-id` | no descriptor | delete | C |
| `scripts/lib/atomic_ledger.py` `changelog_entries` | keys only; selftest at schema 49 | unchanged by key | add `entry_for_round(n)` (seq, else legacy key); selftest at 50 | B |
| `scripts/lib/zephyr_board_table_gate.py` `record_text` | `witness.record` (`Round N`, 6 rows in `deploy/zephyr-boards.json`) by exact key | a record naming a post-cutover round finds no key | resolve through `entry_for_round`; also accept an `E-` id; selftest case keyed `E-` with `seq` | B |
| `scripts/lib/atomic_store_merge.py` | per-key merge; fixtures `Round 2/3/5` | `E-` keys and `seq` | rule unchanged (a `seq` both sides set differently is already a refused key); add an `E-` + `seq` fixture at 50 | B |
| `scripts/lib/debt_plane_census.py` `round_stamp` | first `R<n>` / `Round <n>` in a closed register item's header dates it | an item closed in its own landing can only cite the `E-` id: unstamped count rises above baseline | accept `E-<16 hex>` and date it by its `seq` from the store; a pending one dates as the newest | B |
| `scripts/lib/reason_review_pin_gate.py` `ROUND_ID` | pin row's round column must be `seed` or `R\d+...` | an author-time pin can only name the `E-` id | widen `ROUND_ID` to `E-<16 hex>` | B |
| `scripts/lib/gate_provenance_lint.py` `PROVENANCE` | `R<round> (<item>)` in a gate header | same as above | accept `E-<16 hex> (<item>)` | B |
| `scripts/lib/self_report_lint.py` `TRACKER` | `R\d+` counts as a tracker | an `E-` id is not one | add `E-[0-9a-f]{16}` | B |
| `scripts/run-ci.sh` Layer C0i | arms at 5116 (`--entry-id "Round 0"`) and 5203-5213 (`file-round --check`) | both moot | replace with a `stamp-round.sh` arm (refuses what it cannot stamp, writes nothing twice) | C |
| `scripts/lib/round_fed_gate_reach.py` R4392 row | descriptor as its subject | no descriptor | subject is the stamp | C |
| `.githooks/pre-push` gate 2 and header | validate-workspace; prose on file-round | — | add the no-pending check; prose | C |
| mnemosyne `validate-code-refs` (through validate-workspace) | `Round N` in comments | resolves through `seq` (Round 1349); `E-` ids resolve as keys | none | — |
| mnemosyne commit-ledger gate (default severity, not configured here) | `(R<n>)` in commit subjects vs filed rounds | reads `seq` (Round 1349) | none; an author's subject cannot cite its own number, as today | — |
| `depth_axis_census.py`, `grading_pin_ratchet.py` | prose mentions only | — | none | — |

## 6. Open items

1. `window_max`: bx decides it once the stamp and bx's speculative pipelining are in. The stamp
   stays serial but is O(landed).
2. Whether the `E-` id grammar used by the four lints moves into one shared helper
   (`scripts/lib/atomic_ledger.py`) rather than four regexes.
