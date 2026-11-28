# Lane peer-pool-reds: the reds of the pico peer build without the preset's behaviours

The build `wz-capi-pico --no-default-features --features os-host,peer,multi-thread,link-udp`
(with `object-pool` where the merged target `it` is built) is the peer form of the zenoh-pico
preset on the cooperative engine: none of the behaviours of wz's own that the preset turns off,
the outbound key gate (`outbound-key-canon`, contract switch C32) and the advanced plane among
them. Tests that landed on main between 2026-11-24 and 2026-11-26 were red in it, and no gate
built its library whole. The branch is `peer-pool-reds-1128`, from `8289476b43`.

## 1. The reading

1. `keyexpr::bound_tests::a_key_past_the_bound_is_refused_only_where_it_is_stored` asserted that
   `outbound_keyexpr` of a view past `MAX_KEYEXPR_BYTES` is `Z_ERR_SYSTEM_OUT_OF_MEMORY`. That
   answer is `written_key`'s, which holds the bound through `canon_key` only when
   `wz_session_core::keyexpr_canon::OUTBOUND_KEY_GATE` is on; without the gate every key is
   read as it is held, as zenoh-pico sends a view's text. The bound itself is not skipped where
   it must hold: a key that is STORED is refused past it in every build (the owned constructor
   through `judge_canon(.., true)`, a declaration through `fits` in `DeclaredKeyexpr`), and
   the test asserts both. The fault was the test's expectation, not the code.
2. Clippy `--all-targets` of the same build: `drop_non_drop` at the two `drop(wire)` of
   `arena_key_tests`. A `WireKey` has drop glue only with `wz-capi-port`'s `key-anchors` or
   `owned-key-rests`, which only `advanced` reaches (through `wz-ext-pubsub`'s
   `engine-host`); the build has no `advanced`, so the key holds nothing to drop.
3. The integration target `it` requires `object-pool`; a run of it without the door is no
   red of the code.

## 2. The steps

- R1: the test's expectation follows the switch it reads (`OUTBOUND_KEY_GATE`): the refusal
  with the gate, the view's own text without it.
- R2: the first test keeps its wire key in a block across the let-goes it is read beside, so
  "the wire key held nothing" is read in every build, and the drop is the block's end; the
  second reads the id from a temporary, which it needs alone.
- R3: `scripts/lib/nondefault-tests-gate.sh` runs the build's whole library (`--lib`) as one
  hook leg. The four rows that ran filtered parts of the same build
  (`session::coop_open_refusal_tests::`, `config::tests::a_build_without_the_limits_key_...`,
  `session::opening_limits_tests::a_session_of_a_build_without_...`,
  `keyexpr::door_reading_tests::`) give way to it, so a lib test that reads a switch the preset
  turns off runs the day it is written. The pools' door is left out, as the whole-crate legs
  leave it; the `it` files of the same build keep their rows with the door.

Not a step: clippy of the build. The lint-only class at a configuration smaller than the
crate's declared sets is the reduced-points gate's (`scripts/lib/reduced_points_gate.py`): the
point "host without `advanced`" is this build's lint surface, and it is graded when a push names
`advanced` in a changed file, within the gate's cap. No lane clippies the preset's shipped forms
(the zenoh-pico preset, `host-peer`) whole; that is a residue of this lane, stated, not closed.

## 3. Landed

| Step | Commit | What it did | What its tests hold |
|---|---|---|---|
| R1 | `b1ec562f3e` | `bound_tests`' outbound answer follows `OUTBOUND_KEY_GATE` | with the gate, the view past the bound is out of memory; without it, its text; the owned key past the bound is out of memory in both |
| R2 | `0bf453f05f` | the wire keys of `arena_key_tests` scoped, no `drop` of a value with no drop | a declaration goes with its last holder while a wire key of it stands; a copy's wire key names the row's id |
| R3 | `80035af4a5` | one `--lib` hook leg of the build in place of four filtered rows | every lib test of the build, the four rows' tests and `bound_tests` among them |
