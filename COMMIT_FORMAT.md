# Commit Message Format Guide (watching-zenoh)

## Structure

```
<type>(<scope>): <subject>

- <detail 1>
- <detail 2>
- <detail 3>

Change-Id: I<40 hex digits>
```

## Rules

### 1. Subject Line
- Format: `<type>(<scope>): <subject>` (scope is optional)
- Types: `feat`, `fix`, `refactor`, `test`, `docs`, `build`, `chore`
- Subject: Clear and concise description of the change
- No period at the end
- Max 72 characters

### 2. Scope (Optional)
- Mnemosyne workspace: `mnemosyne`, `atomic`, `meta`
- RFC body: `rfc`
- ARCHITECTURE: `arch`
- Open Questions log: `oq`
- FSM docs (session/scouting/reassembly): `fsm`
- Intrinsics runtime symbols: `intrinsics`
- Wire spec subset: `wire`
- Runtime crate (tokio/lwip): `runtime`
- Deploy skeletons: `deploy`
- SCXML authoring: `scxml`
- Activity notes: `notes`

### 3. Body
- One blank line after subject
- Bullet points (`- ` prefix) only — no prose lead paragraph
- Bullets must be **contiguous** — no blank line between bullets
- **1-3 items** — focus on key changes (fewer is better)
- The `commit-msg` hook enforces bullet-only + contiguity + the 1-3
  cap (a prose body line, a blank line between bullets, or a 4th
  bullet is rejected, not just discouraged)
- **One bullet = one line, max 72 bytes total (incl. `- ` prefix)**
  - No continuation / indented wrap lines. If a bullet does not fit in
    72 bytes, rewrite it tighter or split into a separate bullet.
  - Verify with: `git log -1 --format=%B | awk '{print length, $0}'`
- Be specific and technical
- Reference RFC sections in `§N.M` form (e.g., §5.O, §6.2.6, §5.J.2)
- Reference Open Questions explicitly (e.g., OQ-W15, Q13)
- Reference SCE land via 8-char commit SHA when catching up upstream

### 3a. Trailers: the change's identity
- The message ends with one blank line and a trailer paragraph:
  `Change-Id: I<40 hex digits>`, and `Supersedes: I<40 hex digits>` and
  `Repays: <unit>` lines when there are any. A trailer anywhere else is
  rejected.
- The `commit-msg` hook writes the Change-Id (`bx-change-id`, installed with
  bx) when the message has none; do not write one by hand. Rebase,
  cherry-pick and amend keep it. A commit made where bx is not installed
  (the landing queue's integrator account) keeps what its message has.
- The Change-Id names the change whatever its commits look like: `bx-wt`
  judges a branch commit whose every Change-Id is on main as merged, though
  its patch differs (bx RFC 0087).
- Work taken from another branch is taken with `git cherry-pick`, which keeps
  its Change-Id. Work written again in a commit of its own names what it
  replaces: `Supersedes: <that commit's Change-Id>`.
- A commit that takes back what landed says so the same way, one line for each
  commit it takes back. Without it, a commit on main that writes main's older
  text back is refused, by the `commit-msg` hook and before a landing
  (`scripts/lib/stale_base_gate.py`): that is what `git reset --soft
  origin/main` makes once main has moved.
- A commit that repays a unit red on main (a row of `deploy/red-lanes.json`)
  says so with `Repays: <unit>` in the same paragraph, one line per unit
  (`C1co`, a part `C1cs:shard-0-of-2`, a hosted job `job:pico-dll-windows`,
  or a test case `<unit> :: <package>|<target>|<test path>`). Main takes no
  landing that names a unit that is not red, or one it does not move, and
  none that moves a red test case without naming it (pre-push gate 0t,
  `scripts/lib/red_lanes.py --judge`, docs/design/red-lifecycle.md 5-6).
- A commit that moves a job ceiling of `deploy/size_ledger.json` up says why
  in the same paragraph: `Size-Move: <case> <from> -> <to> <bytes>` (bytes
  moved between two jobs or families of the case, the one lowered by at
  least what the other is raised), `Size-Profile: <case>` (the change moves
  the profile the case's features are read from) or `Size-Rebase: <case>`
  (a rebase, with the record it adds to the case's `rebases`; each after
  the first names the owner's decision, `approved_by`). Main takes no landing
  that raises a ceiling no trailer accounts for (pre-push gate 0s,
  `scripts/lib/size_ledger_gate.py --ceilings`).
- Work nobody wants is abandoned on the record (`bx-wt abandon <name>
  --reason "..." --apply`), not left as a branch.

### 3b. A merge carries its conflict resolution and nothing else

A merge commit's tree is git's own merge of its parents (`git merge-tree --write-tree
P1 P2`, what `git show --remerge-diff` compares with), except inside the regions git
left in conflict, whose replacement is the resolution. A region git merged cleanly is
kept as git merged it, on both sides; a fix the merged tree needs (a generic parameter
one side's new caller lacks, an import, a renamed call) is a commit of its own after
the merge, with its own subject. The re-merge runs the merge drivers `.gitattributes`
names as `git merge` runs them (HEAD at P1, `GITHEAD_<P2>`), so a file a driver derives
from the merged tree (a `Cargo.lock`, a generated file) is what the driver wrote, and
the merge carries that, not git's text merge of it. A file every landing derives again
from other files (`docs/size/README.md`) is not compared: what a merge left in it does
not land. Pre-push gate 0m (`scripts/lib/merge_keeps_parents_gate.py`)
refuses a pushed merge that differs from the re-merge outside its conflict regions, and
names the file, the lines and the commits that brought them. The commit hook asks the
same of a merge as it is committed, and prints the steps that commit the resolution
alone and the rest after it. To repair one that is committed, merge
again with `git merge`, resolve only the conflicts and commit; then bring the old
merge's adaptation over (`git checkout <old merge> -- <file>`) and commit it on top,
with a subject of its own. `git reset --soft` keeps the refused tree and repairs nothing.

### 4. Style
- **English only** — subject and body must be written in English so the
  log stays accessible to every collaborator. ASCII printable (U+0020 to
  U+007E) plus the typographic whitelist below are the only permitted
  code points; any character outside this set (Hangul, Kana, CJK
  ideographs, Cyrillic, Greek, etc.) is rejected by the commit-msg hook.
  - Typographic whitelist: `§` (U+00A7), `–` (en-dash U+2013), `—`
    (em-dash U+2014), `•` (bullet U+2022), `…` (ellipsis U+2026), `→`
    (rightwards arrow U+2192). These are the only non-ASCII code points
    the hook lets through.
  - Korean round summaries / progress notes belong in auto-memory under
    `memory/` or the project's narrative docs, never in the commit message.
- **No emojis** (Unicode pictograph ranges U+1F300-U+1FAFF and
  U+1F1E6-U+1F1FF are rejected; the typographic symbols above are allowed)
- **No "Generated with Claude Code"**
- **No "Co-Authored-By" tags**
- **No protected vocabulary** — the words and patterns in the local term list
  (`.git/wz-nda-terms.txt`, never tracked) are refused by the commit-msg hook
  and again by the push gate. The list includes a pattern for a consumer's
  ticket ids: say what the change requires in this repository's own words,
  not what the request was called elsewhere. A clone without the list is not
  blocked at commit time; the push gate refuses on an absent list.
- Professional and technical tone
- Focus on "what" and "why", not "how"
- Quantify progress when possible (e.g., "entries 9 → 11", "T3 warn 843 → 851")

## Type Guidelines

| Type | When to Use | Examples |
|------|-------------|----------|
| `feat` | New section, kind, OQ entry, decision, Phase milestone | Register OQ-W24 spec restructure track, Land Phase A6 CRC16 gate |
| `fix` | Spec correctness fix, catch-up to SCE land, cross-ref repair | §6.2.6 verify CLI rename to sce-codegen, Fix orphan cross-ref in §5.M |
| `refactor` | Structural change without semantic shift | Scope-correction via workspace.docs membership, Move kickoff doc to notes/ |
| `test` | Round-trip / orphan / validation regression coverage | Add OQ-W24 round-trip regression, Cover atomic-entry-ref orphan ledger |
| `docs` | Comment-only fix, README, doc clarification | Clarify R7 scope-correction mechanism in mnemosyne.toml comment |
| `build` | Tooling, hooks, mnemosyne.toml schema | Pin mnemosyne-cli v0.1.0, Add .githooks/pre-commit validate gate |
| `chore` | Project structure, gitignore, housekeeping | Add docs/GENERATED.md to .gitignore, Reorganize notes/ |

## Examples

### Good: Mnemosyne Phase close (feat)
```
feat(mnemosyne): Phase D close — typed-populate ARCH + 4 docs subs (R9)

- ARCHITECTURE 34 sub-sections + 4 §-prefix docs 69 subs populated
- atomic sections 102 → 205; validate clean (T1=0, RT 11/11)
- Round 8 'parser limit' carry retired (empirical falsification)
```

### Good: Round close with OQ outcome (feat)
```
feat(mnemosyne): R11 OQ-W15 (a) closure + OQ-W24 registration

- OQ-W15 open → answered (Q1=No RNG / Q2=Yes HMAC ratified to plugin)
- OQ-W24 reg: §5.I Architectural-tier vs Peripheral-tier separation
- entries 10 → 11, parser sections 297 → 298, T1=0 preserved
```

### Good: RFC body catch-up to SCE (fix)
```
fix(rfc): §6.2.6 verify CLI rename + template-hash catch-up to SCE

- `sce-build verify` → `sce-codegen verify` (SCE 97836fa0 unified CLI)
- template-hash now `template tree + Cargo.lock` (binary-id proxy)
- raw-Edit carve-out; R10 audit; T1=0, RT 11/11 preserved
```

### Good: OQ resolution (feat)
```
feat(oq): OQ-W22 close — listener-link trust-class lifecycle (R6)

- Option 3 (codegen split) ratified; sibling-pair emit pattern
- RFC §5.M + §5.C amended; 2 new diagnostics; 5 cross-doc cascade
- deploy.yaml schema unchanged; status open → answered
```

### Good: FSM detail addition (feat)
```
feat(fsm): session §2.7 stateless_accept hardening detail (G-SFM-5)

- Three-step hardening (half-open cap / accept-rate cap / cookie HMAC)
- Cross-ref to RFC §5.K stateless_accept block; OQ-W15 raised
- 4 typed mutations; impact_scope expanded to §5.K + §5.M
```

### Good: Intrinsics doc ratify (feat)
```
feat(intrinsics): §2.5 RNG / §2.6 HMAC ratify plugin path (R11)

- intent + 4 caveats + impact_scope on §2.5; same shape on §2.6
- OQ-W15 (a) Q1=No / Q2=Yes outcome encoded in atomic fields
- impact_scope: OQ-W15 + OQ-W24; T1=0, RT 11/11 preserved
```

### Good: Phase A milestone (feat)
```
feat(scxml): Phase A6 — CRC16 byte-equivalent gate (Rust + C11)

- sources/algorithms/crc16_ccitt.scxml authored; 6-backend codegen
- forge_conformance fixture: 2 entries (bit-by-bit + table form)
- numerical_reference.json 7-vector oracle; matches SCE 758aea3f
```

### Good: Comment-only fix (docs)
```
docs(mnemosyne): Clarify R7 scope-correction via membership, not ledger

- mnemosyne.toml comment cited R254; mechanism is membership 13 → 11
- Comment-only; validate baseline unchanged (T1=0, RT 11/11)
```

### Good: Concise (1-2 items when sufficient)
```
refactor(notes): Move SESSION_KICKOFF.md out of workspace.docs scope

- Activity-log genre is not Mnemosyne-governed; relocate to notes/
- R7 scope correction; workspace.docs 13 → 12 (SESSION_KICKOFF only)
```

### Bad: Too Many Details
```
feat(rfc): Update various RFC sections

- §5.A note
- §5.B note
- §5.C note
- §5.D note
- §5.E note
- Update mnemosyne.toml
- Add tests
```
**Problem**: 7 items - condense to 2-3 key changes

### Bad: Multi-line bullet (continuation/indented wrap)
```
fix(rfc): §6.2.6 drift detection wording catch-up to SCE

- Update CLI name from sce-build verify to sce-codegen verify
  matching SCE commit 97836fa0 unified codegen orchestrator
- Template hash composition now includes Cargo.lock as a binary
  identity proxy per SCE forge::drift implementation
```
**Problem**: each bullet wraps onto continuation lines. Rule is
**one bullet = one line ≤72 chars**. Rewrite tighter or split:
```
fix(rfc): §6.2.6 verify CLI rename + template-hash catch-up to SCE

- `sce-build verify` → `sce-codegen verify` (SCE 97836fa0 unified)
- template-hash includes Cargo.lock (binary-id proxy, forge::drift)
- raw-Edit carve-out; T1=0, RT 11/11 preserved
```

### Bad: Too Vague
```
feat: Update Mnemosyne workspace

- Edit some sections
- Update OQ entries
- Fix issues
```
**Problem**: Which sections? Which OQ? No § / OQ-W## reference or metric

## Common Mistakes to Avoid

### Bad
```
feat: Add new OQ-W24 entry for tier separation! 🎯

- Register §5.I tier-explicit separation 🛡️
- Cross-ref OQ-W15 resolution

🤖 Generated with Claude Code

Co-Authored-By: Claude Opus 4.6 <noreply@anthropic.com>
```
**Problems**: Emojis, attribution tags, exclamation marks

### Good
```
feat(oq): OQ-W24 reg — RFC §5.I Architectural vs Peripheral tier

- SCE counter-offer for baseline boundary hardening (R11)
- parser sections 297 → 298; T1=0, RT 11/11 preserved
```

## Domain-Specific Guidelines

### Mnemosyne workspace mutations
- Reference primitive name (e.g., set_section_intent,
  append_changelog_entry_v2, set_section_impact_scope)
- Cite atomic ledger delta: `entries N → M`, `sections N → M`,
  `parser sections N → M`
- Cite validate metrics: `T1=0`, `RT N/N`, `T3 warn N → M`
- Round N audit entry as the close marker

**Example**:
```
feat(mnemosyne): R8 ARCHITECTURE densify — §2.4 + §10-16 populate

- §2.4 rationale_bullets (6 invariants); §10-16 intent + impact_scope
- §11.4 + §11.5 detailed (intent + 5 rationale + impact_scope each)
- 22 typed mutations; entries 7 → 8; T1=0, RT 11/11, T3 warn 895 → ...
```

### RFC body edits
- `§N.M` reference style (e.g., §5.O, §6.2.6, §5.J.2)
- Cite SCE land commit (8-char SHA) when catching up upstream
- Carve-out vs typed-primitive path explicitly

**Example**:
```
feat(rfc): §5.O sourcemap JSON sidecar contract for 6 backends

- Add `out/{lang}/sce_sourcemap.json` byte-identical sidecar
- Pin §5.O.b symbol naming OQ-W16 (a) delimiter choice
- raw-Edit carve-out; SCE Atomic 0a parity (commit 4716f4d5)
```

### Open Questions tracking
- Reference OQ-W## or Q## explicitly
- Status transition: `open → answered`, `→ deferred`, `→ withdrawn`
- Resolution block cites SCE source / external evidence
- Bundle count when multiple OQs close together

**Example**:
```
feat(oq): OQ-W13/W17/W18/W19 bundled close at deploy/ skeleton authoring

- W13 worker_slot_budget_us defaults pinned per Cortex-M class
- W17 F4 fuzz: libFuzzer baseline; W19 stage_copy_policy=error
- W18 VLE/TLV coefficients estimate-quality (HIL measure carry)
```

### Phase rollout milestones
- Phase A/B/C/D/E in title or body
- Specific milestone tag (e.g., A3, A6, B9, C13)
- Bundle land count when batched

**Example**:
```
feat(scxml): Phase B9 — generated source drift detection wiring

- forge::drift + verify CLI lands; per-file SCE-GENERATED headers
- 19 unit tests cover hash determinism + idempotent prepend
- SCE 97836fa0 commit alignment; round-trip 11/11 preserved
```

### Atomic store metric format

Always quantify mutations with validate output deltas:

- **Entries**: `entries 9 → 11` (atomic ledger growth)
- **Sections**: `sections 102 → 205` (atomic typed-populate)
- **Validate**: `T1=0` (orphan), `T3 warn 843 → 851` (style advisory
  delta) — R408: round-trip / GENERATED.md-sync dimensions retired
- **Orphan delta**: `T1 orphan total=0 (ledger=N, new=+0, resolved=-0)`

**Key Points**:
- 1-3 items (use fewer when sufficient)
- No emojis, no attribution tags
- Specific §N.M sections, OQ-W##, primitive names, SCE commit SHAs
- Quantify atomic-ledger delta and validate metrics
- Note carve-out vs typed-primitive mutation path
