# The group's receive as the link's receive

Status: reference, 2026-12-13.

Step D4r, built and on main (`191e04dc2f`, `9e1a18174b`, `9d0d7aef2b`, `fc07446f91`):
a member's datagram and a link's are walked by one body. Design of 2026-12-07, kept below as it was
written; it asked for D4c and D4d first (`one-send-place.md` 1). Lines below are at `a4a4faa20f`; bytes are the main session's
explain of 2026-12-07 at `8e0b3c7fac`, case `pico-api-coop-nostd`, each byte given to its job
by `deploy/size_ledger.json`'s rows. Both are read again on the tip D4c and D4d land on before
the first edit.

## 1. The seam

D4 gives a link and a group one transmit. The receive has the same split: a group's datagram and
a link's datagram are walked by two bodies that do the same work, message by message, where the
datagram lies.

| work | the link (`drive.rs`) | the group (`multicast_rx.rs`, `unit_walk.rs`) |
|---|---|---|
| walk the messages of a datagram, stop and resume in a kept one | `dispatch_units` 1449 | `unit_walk::walk_units` 70, `walk_kept` 1654 |
| read a message's head once, refuse a chain | `read_unit` 2750 | `unit_walk::read_head` 32 |
| the `Frame` arm: gate the head, then lend the records | `frame_in_place` 2343, `admit_head_in_place` 985 | `member_frame_in_place` 861 |
| lend the records | `walk_records_in_place` 2536 | `lend_member_records` 951 |
| the `Fragment` arm | `RxReassembly::take_fragment`, `fragment_in_face` 1933 | `stage_member_fragment` 1410 |
| a gate-dropped channel | `RxReassembly::frame_dropped` | `clear_member_channel` 1352 |
| the control arm | `control_unit` 2077, `read_control_in_place` 2158 | `group_control` 533, `member_closed` 1375 |
| a refused head | `refused_unit` 2096 | `Head::Refused` in `walk_kept` |

`unit_walk.rs` says why the link keeps its own copy: a call out of its dispatch cost more than
the copy. That holds only in a build that links one kind. `pico-api-coop-nostd` links both, so it
carries both walks.

zenoh-pico keeps the split as well: `_z_unicast_handle_frame` (`src/transport/unicast/rx.c:100`)
and `_z_multicast_handle_frame` (`src/transport/multicast/rx.c:179`) are the same body over
two peer types, and so are the two `handle_fragment_inner` (`:145`, `:233`). Each kind's
records still reach `_z_handle_network_message` once. wz goes past that: one walk of a unit for
both kinds.

## 2. What merges and what each kind keeps

One body walks a datagram and reads each unit: `dispatch_units`, `dispatch_unit`, `read_unit`,
and the `Frame` arm's order (gate the head, pass a dropped frame's records over, lend the rest,
resume where a kept walk stopped). `unit_walk::walk_units` and `read_head` are deleted, and so are
`walk_kept`'s unit loop and `member_frame_in_place`'s admission and resume logic.

Each kind's own half becomes one seam, the receive's kind. It extends `RxReassembly` and holds:

| the kind answers | the link | the group |
|---|---|---|
| the head's gate | the session's SN gate (`admit_head_in_place`) | the member's row (`admit_member_head`, `multicast_dispatch.rs` 2435), and `gap_lets_go`'s let-go |
| the records' ingress | the session's namespace | the member's scope, ingress and aliases |
| a fragment | the face's chains | the member's chains (`ingest_multicast_fragment_in_place` 2781) |
| a dropped channel | the face's chain | `clear_member_channel` |
| a control message | the session machine | JOIN, KeepAlive, Close (`group_control`) |
| a refused head, a bad payload | the session's framing error | nothing: a member has no session to tell |

The member table, the member's chains, `multicast_member_scope`, the departed rows and
`settle`'s sweep stay where they are: D5 makes them the peer's. `GroupStep::begin` is D4c's
send side, and `group_look` and `step_group` are the turn's (D2). This step does not touch them.

The owned forms (`dispatch_multicast_inbound*`, `walk_multicast_batch*`) are not in this step.
They are the heap builds' forms, which decode a batch whole.

## 3. The seam's form

Generic over the kind, the one body is monomorphised twice in a build that links both kinds: the
source is one, the bytes stay two. There are two forms that make the bytes one:

- the kind as `&mut dyn` at both call sites: one body, and an indirect call per unit, not per
  record, since a unit's records go through `walk_lent` as they do now;
- a closed tag, `Link` and `Group`, the `Group` arm under `session-multicast` and holding the
  group's half as `&mut dyn`: one body, a static link arm, and in a unicast-only build a one-arm
  match that folds away. This is T3's shape (`api-one-body-per-job.md` T3): a closed set over one
  common part.

The second form is the proposal. It is adopted on measurement, under two rules:

- bytes: `pico-api-coop-nostd` and `pico-client-coop-nostd` each read no more than before;
- speed: none of `one-owner-per-value.md` 6.2's cells (throughput and cpu/msg fan-in, rtt) leaves that
  run's interval on the losing side.

If the static link arm costs a cell, the fallback is the first form. If both forms cost a cell,
the step is a source merge only, and this file records the reading.

## 4. Size

Read off the bodies at `8e0b3c7fac`:

| body | bytes | by job |
|---|---:|---|
| `GroupStep::read_one` (the kept walk inlined) | 7,490 | multicast 4,134, session 1,447, unicast 1,053, codec 522, tasks 137, system 186, heap 11 |
| `UnicastRx::dispatch_datagram` | 2,031 | tasks 1,455, codec 278, unicast 177, session 100, system 21 |
| `fragment_in_face` | 2,111 | tasks 809, session 612, unicast 594, heap 92, codec 4 |
| `read_control_in_place` | 1,969 | tasks 937, unicast 563, codec 150, session, system, links and collections 319 |
| `admit_head_in_place` | 285 | tasks 172, unicast 61, system 50, session 2 |

Inside `read_one`, these are copies of what the link's body already holds:

- the walk and head read: `unit_walk` 418 (session);
- the head decode inlined twice: `inbound`, `extpatch`, `ext_*` and the codec runtime, about
  500 (codec);
- `walk_kept`'s loop and `member_frame_in_place`'s order: about 400 to 600 of `multicast_rx`'s
  1,182 (multicast).

Kept by the group until D5: `multicast_dispatch` 1,927 (the JOIN and the member table),
`face_rejoin` 999 and `chain_staging` 740 (the member's chains, `MemberRejoin`, the peer's in
D5).

Estimate: -1,300 to -1,500 B of copies, +200 to +400 B for the seam. The net is -700 to -1,300 B
in `pico-api-coop-nostd`. `pico-client-coop-nostd` is read, not assumed: where it links no
group, the tag has one arm and folds away.

By job: session -418; codec about -500; multicast -400 to -600; the seam lands with the body. The
body is `drive`'s, so it counts in tasks, and tasks' ceiling (23,407) only moves down. The
ledger defines the transport common as the unicast job's. So the one body moves out of `drive`
into a module of the transport common, `unit_walk.rs` (now counted in session), and the ledger's
row moves it to unicast. The ceilings move with the bytes in the same branch, as `b6a484a2ca`
moved `open_group`'s lines to multicast.

## 5. Overlap

D4c and D4d (`d4c-1207` at `781e423274`, compared with `a4a4faa20f`):

- `group_step.rs`: `begin` and `settle`'s due, and tests. This step changes `read_one` alone.
- `drive.rs`: `judge_keepalive` alone. This step changes the bodies in section 1.
- `multicast_dispatch.rs` (the lapse walk) and `peer_rx.rs` (`lease_ms`): this step reads
  `admit_member_head` and changes nothing in either.
- `multicast_rx.rs`, `unit_walk.rs`, `unicast_rx.rs`: D4c touches none of them.

The D4 lane checked this list against `d4c-1207` at `be595cff7b` and found no conflict. Three
of its seams bind this step's code:

- a member's admission and a restated lease set the dispatcher's lapse re-arm, and the next
  `settle`'s sweep reads the least member lease off that walk (`transport-keepalive`). The
  group's half of the seam keeps that: the gate and the control arm call what sets the re-arm,
  as they do now;
- `GroupHost` gains a required `end_keep_alive_tick`, so a host this step adds implements it;
- `peer_rx` gains `lease_ms`, which this step only reads.

D5: the group's half of the seam calls the member's chains and row through the dispatcher. D5
replaces what that half calls (the member a peer, its chains the peer's), not the seam. So D4r
lands first, and D5's diff to the receive is the group arm's body alone.

## 6. Tests and checks

The tests that judge the group's kept walk in `multicast_rx.rs` stay and must pass unchanged, a
red one being this step's defect. That includes
`a_members_fragments_rejoin_in_its_own_buffers_on_the_kept_walk`,
`a_members_two_frames_in_one_datagram_are_both_lent`,
`a_members_close_and_no_stale_frame_ends_its_partial_message_on_the_kept_walk` and
`a_reliable_jump_lets_the_member_go_from_the_walks_that_reassemble`. So do the link's
`drive.rs` and `unicast_rx.rs` tests and `group_step.rs`'s. New tests:

- a datagram holding a group member's `Frame`, `Fragment` and KeepAlive walks the same units
  through the one body as a link's does: the same offsets, stops and resumes;
- a refused head ends the group's walk with no event, and the link's with its framing error.

Size: `size_ledger_gate.py --explain` on both cases, before and after. Speed: the O0 cells of
`one-owner-per-value.md` 6.2 on the merged tip.

## 7. Order

D4c and D4d land, then D4r (this file), then D5.

## 8. What is left, 2026-12-14

The one walk is on main. These are the bytes it and the group's step still carry.

1. The 1,130 B by which the group's step is over the 6,000 aimed at
   (`docs/size/steps/group-face-kind.md`, `group-turn`): first `begin`, 863 of `Session::group_step`
   (the carrier, the beacon and the tick, the sends held back), then the row's place, its check and
   what the step came to, 840.
2. Done: the all-doors DLL walked a member's datagram by two copies of the one walk. It carries both
   places a member's fragments rejoin, the face's Router and the member's own buffers, and
   `ChosenChains` chose between them outside the walk: `GroupStep::read_one` was 12,053 B there, read
   at `9e87b15e86`, against 5,192 of the same reads in `pico-api-coop-nostd`, which carries one.
   `ChosenChains` is now itself the chains the walk is given (`MemberChains`), and chooses at each
   call of them, so the walk is one body in that build too: the DLL's flash is 6,036 B less, and the
   images that carry one place (`nostd`, `pdef`, `api`) are unchanged.
