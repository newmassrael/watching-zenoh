# Where the lanes' merges with main meet, and the structure that keeps them apart

Status: S1, S1b and S2 built (2026-12-17); S3, S4 and S5 folded, each on its measure.

## 1. The measure

The last 200 merges of origin/main (2026-12-14 to 12-17: 111 by the landing's integrator, 89 by
lanes) stopped in 35. Most of the files that stopped them were generated, and most of those
stopped second: `derived_merge.py` refused to derive a generated file while any other path of the
merge was unmerged, so one conflict in a source file brought twenty generated files with it. The
first causes were a few large source files and two single declaration files, `deploy/wz-config.toml`
and `deploy/size_register.toml`.

## 2. The steps

- S1: the driver refuses only where a path the generator reads is unmerged, and keeps the main
  side of every generated file, which the landing's derive `wz-config-write` (bx.toml) writes
  again on the merged tree. The generated files stay committed: the builds read them.
- S1b: the feature model of the session core's state machines
  (`sources/features/wz-session-core.scxml`), generated from its manifest, is written by the
  landing's derive `sce-model-write` and merged as a derived file; the submission no longer refuses
  a lane that left it as it was (its gate `model` is gone), as the landing writes it.
- S2: the size register's steps are a file each (`deploy/size-steps/register/<id>.toml`), a
  case's reading and rows one (`deploy/size-steps/readings/<case>.toml`); the head keeps the
  families, whose order is their meaning, the accepts and the documents.
- S3, folded: splitting the large source files. Replayed with `git merge-tree` over the same 200
  merges, `crates/wz-capi-coop/src/engine.rs` (27,608 lines, 520 commits in 7 days) stopped 5,
  in 8 hunks, every one an edit of the same lines on both sides (three `use` lists, the bodies of
  `take_entity` and `unwatch_filter`, a get's leg, the read task's stop): moved to another file,
  the same lines meet there. None was two additions at one end of a long file.
  `crates/wz-capi-coop/src/tests.rs` stopped none. A move would instead stop every lane in flight
  that changes the moved code. The `use` lists meet because rustfmt flows a list again when one
  name is added; `imports_granularity = "Item"` reads on the stable rustfmt 1.11.0 and would end
  that, at the price of rewriting the imports of every file once (252 files of wz-capi-coop alone).
- S4, folded: `deploy/wz-config.toml` as one file an item. Over the same 200 merges it stopped 2:
  two lanes adding a profile at the end of the profiles (one file an item would part them), and two
  changing the same line of one profile's policies (it would not); 22 of the 24 merges where both
  sides changed it merged clean. A move of its 12,764 lines and 85 readers, among them an
  `include_str!` of the conformance suite, would stop every lane in flight that changes it.
- S5, folded: the rows of `files.md` stopped none of the 200 merges; the doc-rows driver merges them.

## 3. What the submission refused in a day

The preflights of 2026-12-16 15:00 to 12-17 14:23 (62 submissions); the integrator's own returns
are not among them.

| Refusal | Items | Cause | Taken by |
|---|---|---|---|
| a conflict with an item ahead in the queue | 2 | both on `deploy/size_register.toml` against the item of S2 | once, by S2 |
| a conflict with main | 1 | two rows of a doc-rows file given one id | the lane |
| gate 0m: a merge changes more than its conflicts | 2 | the merge's generated files fell to git's text merge while another path was unmerged | S1 |
| gate 0m: the same | 2 | a lane's hand edit inside its merge (one line of a source, two of the declaration) | the lane |
| gate `model`: the feature model is stale | 3 | a lane changed a manifest and not the model it gives | S1b |
| gate 1g: a test outside its layer | 2 | not a merge | the lane |

No file stopped two submissions against the queue but the register S2 split.
