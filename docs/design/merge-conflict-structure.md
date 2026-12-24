# Where the lanes' merges with main meet, and the structure that keeps them apart

Status: in progress, 2026-12-17.

S1 and S2 are built, S3 is folded after its measurement, and S4 and S5 are open.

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
  Measured again 2026-12-24, `engine/direct.rs` too, over the 1,074 merges of three days, main's and
  the lanes': 27 stopped in the two files, and all 27 still stop with every function, method and
  type a file of its own (99 hunks, 94 left). No division into modules is finer than that one.
- S4: `deploy/wz-config.toml` as one file an item, its order an `order` key of the item.
- S5: the rows of `files.md` by crate, so a lane that adds a file writes its own crate's rows.
