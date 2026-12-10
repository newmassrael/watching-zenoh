# S3-1 at the level of code: one record of a put

What `docs/size/steps/s2-s3-declare-and-put.md` section 4 calls S3-1 ("one walk of the links for a put"), read
function by function in the peer base (b8e1c846, `size_ledger_gate.py --explain pico-peer-coop
--lines`, the same reading as `docs/size/readings/session-job-closure.md`), written down so that the step starts the
day the lanes over the same functions land. Nothing here is built or measured yet.

## 1. What the peer image holds

The peer image builds the arm where every face is sent under the session's lock: no
`wz_face_places`, no `wz_send_lock`, no `wz_dial_alone` (`put_legs` and `fan_out_unheld` carry
its bytes; `put_on_faces`, `publish_alone` and `on_dial_unheld` none). The put's path there, by
the bytes of each function's own lines (what is inlined into it counts at its source):

| function | B | what its lines are |
|---|---:|---|
| `EngineParts::put_leg` | 1,577 | the decision moved out of `PutGoes::Sent` (450 at one line), the key taken apart (`LegKey` into `PutKey`, 235 + 109), the `Publication` built (154 + 55), the planned `LinkLeg` built (168), the metadata and the send (93) |
| `EngineParts::decide_put` | 634 | the filter's row, the key, the plan, the plain way |
| `EngineParts::fan_out_unheld` | 582 | the passes and their wait |
| `EngineParts::leg_of` | 271 | the `Publication` taken apart and every field of it copied into a `LinkLeg` |
| `EngineParts::send_on_links` | 258 | the walk of the faces |
| `LinkLeg::send_as`, `push_on`, `send_to` | 320 | the send of one leg on one link |

One put is held in four records, each made of the one before by copying its fields: the caller's
`PutOn`, the take's `SentPut` (with `LegKey` and `PutKey` in it), the `Publication`, and a
`LinkLeg` for each pass, which repeats the `Publication`'s payload, kind, metadata, send, head,
buffer and reach beside the one thing it adds, the key as the session's tables name it. About
1,100 of `put_leg`'s 1,577 B and most of `leg_of`'s 271 are those copies.

zenoh-pico builds the message once and hands it on by reference: `_z_write` makes one
`_z_network_message_t` (`vendor/zenoh-pico/src/net/primitives.c` @
`_z_n_msg_make_push_put(&msg, &wireexpr, payload, encoding, qos, timestamp, attachment, reliability,`)
and sends that one value (`vendor/zenoh-pico/src/net/primitives.c` @
`if (_z_send_n_msg(zn, &msg, reliability, cong_ctrl, NULL) != _Z_RES_OK) {`).

## 2. Target: the put is one record, every leg borrows it

- `Publication<'p>` is the put's one record: built once, by the take that decides the put, in the
  frame of the leg that holds that take, and read by reference after.
- A leg holds the record and the one thing it adds:

  ```rust
  struct LinkLeg<'a> {
      put: &'a Publication<'a>,
      named: NamedKey<'a>,
      planned: bool,
  }
  ```

  `LinkLeg::push_on`, `send_as`, `offer_shm`, `send_shm_to` and `owned_push` read
  `self.put.payload`, `self.put.meta` and the rest where they read `self.payload` today.
- `leg_of` names the key and nothing else:
  `fn leg_of<'p>(core: &EngineState<L, C, Abi>, put: &'p Publication<'p>) -> Option<LinkLeg<'p>>`,
  its body `tables(&core.app).named_at(put.keyexpr, put.wire.declared())` and the three words.
- The decision is the record: `decide_put` resolves the key, the head, the plain way or the
  options, and how the put rides, into the `Publication` it returns in
  `PutGoes::Sent(Decided<'p>)`, `Decided` being the record and the two facts no leg reads (the
  planned key, whether the put plans its way). `SentPut`, `LegKey` and the fields of `PutKey`
  that the record repeats go. The plain put's metadata, a local of `put_leg` today
  (`plain_meta`) that the record borrows, becomes a field of the record by value
  (`meta: PutMeta<'p>`: the plain put's QoS, or the options' metadata by reference), so the record
  borrows nothing of the leg's frame and can be returned.
- Every arm keeps its walk; only what it walks with changes. The constructions to change, all in
  `crates/wz-capi-coop/src/engine.rs`: `decide_put` (three `SentPut`), `put_leg` (two
  `Publication`, one `LinkLeg`), `put_on_faces` (one `Publication`, one `LinkLeg`), `leg_of`,
  `group_put`, `send_handed_now`, and the two destructurings in `LinkLeg::send_as` and
  `owned_push`.

## 3. Steps

Each one commit, measured on pc5 against the commit before it (peer, client, client-small,
default-lean, api), and reverted where the image does not fall.

| step | change | functions | estimate (peer) |
|---|---|---|---:|
| S3-1a | `LinkLeg` borrows the `Publication`; `leg_of` names the key alone | `LinkLeg` and its impl, `leg_of`, `put_leg`'s planned leg, `put_on_faces`'s planned leg, `group_put` | -300 to -600 |
| S3-1b | the decision is the record: `decide_put` returns the `Publication`; `SentPut` and `LegKey` go; the metadata is the record's | `decide_put`, `put_leg`, `put_on_faces`, `send_handed_now`, `PutKey` | -400 to -800 |
| S3-1c | the core's entry for a put (`SessionLinkActions::send_push_at` 431, `build_placed` 218, `route` 214) read the same way once a and b are measured: whether the link's send takes the record as zenoh-pico's `_z_send_n_msg` takes its message, or the parts again | to read | to read |

S3-1a and S3-1b replace the earlier -2,000 to -4,000 for S3-1 with -700 to -1,400 for what is read
here; S3-1c is not estimated until read.

## 4. Tests

- Kept as they are, and run by name on each step: wz-capi-coop `tests::plain_put` (its
  `takes.plans` and `takes.namings` counters read which way a put was named), `tests::declared_put`,
  `tests::congestion`, `tests::compression`, `tests::tx_pool`, `tests::tx_expiry`,
  `tests::reader_room`, `tests::shared_key_ids` (a key each link names its own way), `tests::listen`
  (`face_marks`), `tests::group` and `tests::group_congested` in a `group` build.
- Added with S3-1a, in the module of `LinkLeg`: a leg holds the put by reference and its key, and
  nothing of the put by value: `size_of::<LinkLeg>()` is at most
  `size_of::<NamedKey>() + 2 * size_of::<usize>()`, checked at compile time. Red where a field of
  the put is copied into the leg again.
- Added with S3-1b: a put by options and a plain put of a filter's way each reach a link with the
  metadata they ride with (the plain put's QoS alone, the options' whole), read off the Push the
  test's link was written: red where the record's metadata is taken from the wrong arm.

## 5. Order

| function | lanes in flight that change it |
|---|---|
| `put_leg` | hostcpu, opcost |
| `put_on_links`, `put_on_faces` | hostcpu, opcost, redc1cc |
| `fan_out_unheld` | hostcpu, opcost |
| `send_on_links` | nr-tests (its send lock) |
| `PutOn`, `leg_outcome` | redc1cc |
| `leg_of`, `LinkLeg` and its impl, `decide_put`, `group_put` | none |

S3-1a and S3-1b start once hostcpu, opcost, redc1cc and nr-tests have landed. Before the first
line of code: the peer image's `--lines` read again on the main they landed on, and the copies of
section 1 found again in it (a lane that changed `put_leg` may have moved them); the estimates are
written again from that reading if they moved.

## 6. S3-1d: a prepared put's passes after its first are the put's own

A bare put whose plan stands is sent under the send lock alone (`Session::send_prepared`), and where a face
had no room for it the put goes on by the take's passes. In the builds that share one send lock (`wz_send_lock`,
the api twin's) that function made those passes itself: `put_leg`, inlined whole where it is called, was called
there a second time, beside the one call every other put makes (`put_legs`), for a put that found a face full.
`send_prepared` read 1,349 B in the api twin at 852d5b65c2 (2,701 B at 5dd31e1361, before S3-1a and S3-1b).

The put has one `Passes`, made in the frame of `put_on_links` and lent to whatever sends: `send_prepared` tells
in it what its first pass came to, and the passes after it are made by the same `put_legs` a put that was not
prepared calls. A put sent whole on its first pass, the one a message takes each time, sends what it did.

| form | `put_on_links` | `send_prepared` | api twin |
|---|---:|---:|---:|
| 852d5b65c2, the copy | 2,635 | 1,349 | 643,888 |
| 134981700b, the pass handed back by value | 3,263 | 809 | 643,951 |
| the pass told in place | not measured | not measured | not measured |

The copy was worth 540 B, not the 2,701 B the function was when it was named. Handed back by value the pass cost
`put_on_links` 628 B, more than the copy saved: it is moved through each of the calls between
`send_prepared` and `fan_out_unheld`. Told in place it is moved through none.

The test is `tests::send_lock`'s `chains_cut_on_a_full_link_go_on_under_their_name`, which puts on a full link
from two threads: red where the passes after a prepared first are made under a name of their own, or not made.

## 7. S3-1e: a send's wait for room is one walk of the lines and one hold of the links

`Session::passes_until_room` is the one wait every blocking send makes for its links' room. The size-verdict
difference of 2a232b66c6 to 5dd31e1361 names it at 3,131 B in the api twin and 1,784 B in the client twin. It is
not that much new code: the same difference takes the copies it replaced out with the functions that held them. What
it compiled more than once, read off the source and not off the image:

| what | copies before | now |
|---|---:|---|
| a walk of the table of rooms (`RoomTable::join`, `leave`, `lined`, the count of the faces passed over) | 4 for a pass that goes on, 3 for the first stand, 2 for each end | `RoomTable::stand`, one walk that does each of them, behind one hold of the table |
| the session taken, its links walked, the clock read and the wait spent | 2, before the look and after it | `Session::spend_at_links` |
| the room for each owing link's wait, made to read its first (where other threads send) | 1 | `LinkSupervisor::first_owing`; the list is built only where the look waits on all of it |

A send whose first pass finds room on every face returns before the wait is called, where it went through it once.

What a send does is unchanged: the same stands and leaves in the same order, the same waits, the same expiry. Not
measured yet; no estimate is given.
