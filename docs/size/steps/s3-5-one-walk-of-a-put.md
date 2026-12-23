# S3-5: one walk of a put

Status: design, 2026-12-12. The owner chose the structure on 2026-12-12 (a structural lane): the
put goes as `docs/size/steps/s2-s3-declare-and-put.md` section 4 says, one walk of the links,
and not by a planned lane laid over the walks that are (that adds a layer). Read in main's code on
2026-12-13: of section 3.2 the engine's one walk of the send lock's forms is built
(`ac00d513fe`). `send_put` is not built, and every body section 4 names stands:
they are step S3-5b of the register. The numbers of section 2 are readings, named with where they
were read.

## 1. What is three

A put is walked over its links three times, each layer resolving the face's link and its send
state again and keeping its own answer for a link with no room:

1. **The engine (L3 today, `wz-capi-coop`).** `Session::put_on_links` asks the put's way, takes
   the session per form, decides it (`decide_put`, or `decide_alone` for a put no take decided)
   and walks the faces by one of five bodies, by form: `put_legs` and `put_leg` (one lock, dial
   alone), `put_on_faces` and `legs_unheld` (each face's place), `send_prepared` and
   `legs_after_take` (the send lock), `fan_out_unheld` and its passes, `publish_alone`. Each
   face is sent a `LinkLeg` (`leg_of`, `LinkLeg::send_as`, `push_on`, `send_to`), and a face
   with no room is walked again by the passes (`Passes`, `SendWait`, `passes_until_room`,
   `spend_at_links`, `RoomTable`).
2. **The core's entry (`wz-session-core` `session_actions`).** `SessionLinkActions::push_as`,
   `send_push_at`, `dispatch_network_message_at`, `dispatch_asked` and
   `dispatch_network_message_in` read the link's state again for each face (the gate, the
   limits, the drop flag, the deferrals, the room ask) and send again by themselves: a probe's
   chain is dispatched a second time (`dispatch_asked`), a held conduit is answered
   `Dispatched::NoRoom` for the engine's passes.
3. **The transport (`transport_tx`, `send_place`).** `TxRoute::push` loops on the conduit's lock
   with a wait for room of its own (`room_within` under `tx-held-wait`), `TxRoute::write` opens,
   joins or flushes the frame, and the send place (`PlaceState::push_within`, `chain_from`,
   `resume_chain`, `send_batch`) keeps the frame's room and resumes a chain.

zenoh-pico makes the message once (`_z_write`), walks its peers once (`_z_send_n_msg`) and writes
each in one body under its transmit lock
(`vendor/zenoh-pico/src/transport/common/tx.c` @ `static z_result_t _z_transport_tx_send_n_msg_inner(_z_transport_common_t *ztc, const _z_network_message_t *n_msg,`);
a peer with no room is the one place the send answers it, and nothing above it walks again.

## 2. The same work, both sides

### 2.1 zenoh-pico, line by line

The pico reference build of the client case (the build `size_ledger_gate.py --explain
pico-client-coop-nostd` read on 2026-12-09), each instruction's bytes given to the source line its
line table names, inlined code to its own line.

`_z_write`, 361 B (`vendor/zenoh-pico/src/net/primitives.c` @ `z_result_t _z_write(_z_session_t *zn,`):

| lines | what | B |
|---|---|---:|
| 174-176 | entry, the QoS made from the call | 94 |
| 179 | the key to its wire form (`_z_declared_keyexpr_alias_to_wire`) | 29 |
| 181-190 | the Push made in place, a put or a delete (`_z_n_msg_make_push_put` inlined) | 147 |
| 192-194 | one send of the message | 37 |
| 205 | return | 54 |

`_z_send_n_msg`, 459 B (`tx.c`):

| lines | what | B |
|---|---|---:|
| 487-502 | entry, the transport chosen by its type, client or peer | 67 |
| 504-519 | the peers: every one, or the one named, copied into a list | 284 |
| 301 | the send under the transmit lock (`_z_transport_tx_send_n_msg` inlined) | 52 |
| 529-532 | multicast, raw ethernet | 12 |
| 540 | return | 44 |

`_z_transport_tx_send_n_msg_inner`, 1,341 B (`tx.c`):

| lines | what | B |
|---|---|---:|
| 225 | entry | 48 |
| 54-59, 216, 230-233 | a frame opened: the buffer prepared, the SN taken, the header written | 270 |
| 236-238 | the message encoded into the frame | 38 |
| 39-47, 132, 163-165, 194, 199, 239 | express or batched | 234 |
| 140-157 | the flush: the length written, the link or every peer sent the buffer | 495 |
| 180-192, 251 | the batch overflowed: flushed, reopened, encoded again | 137 |
| 248 | too large: sent as fragments | 47 |
| 253 | return | 72 |

Beside them: `_z_transport_tx_send_fragment` 433, `__unsafe_z_serialize_zenoh_fragment` 247,
`__unsafe_z_prepare_wbuf` 86, `__unsafe_z_finalize_wbuf` 72. The same work is **2,999 B**:
`_z_write` 361, `_z_send_n_msg` 459, the transport 2,179. The door (`z_put`,
`_z_publisher_put_impl`), the encoders (`_z_push_encode` and the codec job) and the link's write
(`_z_link_send_wbuf` 276) are outside it, as wz's door, codec and link driver are.

### 2.2 wz, by body

Whole bodies, read by function and line with `size_ledger_gate.py --explain ... --lines` on main
`d18e3baac2` (2026-12-11), in the client's package image (nostd), the api image (api) and the peer
image (peer):

| unit | nostd | api | peer |
|---|---:|---:|---:|
| L3 decide: `put_on_links`, `decide_put`, `decide_alone`, `live_to_publish`, `publish_filtered`, `publish_on_wire_all` | 3,139 | 5,844 | 3,424 |
| L3 walk and legs: `put_legs` (nostd), `fan_out_unheld` and its closure, `legs_after_take` and `send_prepared` (api), `send_on_links` (peer), `passes_until_room`, `until_room`'s closures, `spend_at_links`, `RoomTable`, `LinkLeg::send_as`, `leg_of` | 1,792 | 11,444 | 5,145 |
| core entry: `push_as`, `send_push_at`, `dispatch_asked`, `dispatch_network_message_in` | 1,677 | 2,235 | 2,251 |
| transport: `TxRoute::write`, `TxRoute::send_lent_on`, `RingLend::lend`, `PlaceState::*`, `emit_on_link` | 4,890 | 6,307 | 5,877 |
| total | 11,498 | 25,830 | 16,697 |

(In the nostd image `TxRoute::write` holds the send place inlined, 2,954 B; in the peer image it is
1,975 B beside `PlaceState::chain_from` 1,613; in the api image the place's `push_within` 1,952 and
`chain_from` 1,826 are bodies of their own and `TxRoute::write` is 452. The api image sends under
the session's send lock, the peer image under the session's lock, the nostd image on the dial role's
one face: the three forms of the walk section 3.2 replaces. The size verdict reads the crate's
default image (pdef) in the peer image's place.)

`docs/size/readings/session-job-closure.md` read the same three layers in the peer case at
`b8e1c846cb`: the engine's 7,253 B, the core's `send_place`, `chunks` and `publish_options`
3,957 B, `transport_tx` 2,410 B.

### 2.3 The put's instructions

pc5, `pico-compare.sh opprofile put,none 8`, the package arm `host-peer-ext-admin`, 2026-12-11:
a put of 8 B costs zenoh-pico 2,541 Ir, wz as packaged 2,835 (1.12 times). By inclusive cost:

| layer | wz | zenoh-pico |
|---|---:|---:|
| the decision and the walk (wz `put_on_links` less `LinkLeg::send_as`; pico `_z_write` less `_z_transport_tx_send_n_msg`) | 715 | 312 |
| the core's entry (`LinkLeg::send_as` less `TxRoute::write`) | 424 | none |
| the transport (`TxRoute::write`; `_z_transport_tx_send_n_msg`) | 1,205 | 1,427 |

wz's transport is already under zenoh-pico's; what is over is above it, 827 Ir.

## 3. The structure

### 3.1 Owners

As `docs/c-abi-architecture.md` section 5, phase 6, assigns them:

- **L3 decides which faces a publish goes to**: the put's way, its filter's answer, its key and
  head, the faces it reaches (`up_wires_on` of its reach), the walk's order, the answer to the
  caller and the session's own subscribers after the links.
- **L2 owns each face's send state**: the gate, the limits, the drop flag, the deferrals, the
  conduit and its lock, the frame and its SN, the held drop and `sending_on`, and the hand-off of
  a publish dropped on one face to the others (phase 6c: "L3's routing names the faces; L2's face
  sends, drops or hands the publish off").

### 3.2 The target

- **One record.** `decide_put` returns the put's plan once per put: the `Publication` (already
  the one record, S3-1b) and the faces it reaches, read under the same take. `decide_alone` goes:
  the walk makes the one take whether or not a face is up, and a put no face takes is answered from
  that take's decision.
- **One body per face, in L2.** `SessionLinkActions::send_put(face_state, &Publication, key,
  how) -> LegFate`, out of line, one per build: the per-put inputs of section 3.3 read once, the
  key named on this link (`key_wire_on_link`), the conduit taken as `how` says, the Push written
  into the frame the place opens or joins, numbered and emitted, and the outcome told as one
  `LegFate` (took, no room, took nothing). It is `dispatch_network_message_in` with
  `TxRoute::push` and `TxRoute::write` folded in, entered from the walk with the put's parts and
  not through `push_as`, `send_push_at`, `dispatch_network_message_at` and `dispatch_asked`. In
  a build whose reader waits (`wz_in_place`, the zenoh-pico preset's) a blocking put waits for its
  room once, inside `send_put` and within its deadline, a cfg arm of the one body and not a second
  one; a build whose reader never waits answers a conduit another sender holds and a link with no
  room both `LegFate::NoRoom`, which the walk waits for. The preset's contract is zenoh-pico's
  blocking send.
- **One walk, in L3.** `Session::put_walk(&PutOn) -> FilteredPut`, in place of `put_on_links` and
  the five walks of section 1: the refusals and the prepared put as now; the take the form makes
  (`PutHold`: the session's lock, the send lock or each face's place, the one thing the forms
  differ in); the plan; one loop over its faces calling `send_put`; the faces that answered
  `NoRoom` kept in one `FaceSlots`. Where the put may wait and that set is not empty (a build whose
  reader never waits), the hold is
  let go of, one wait for any of those faces' room within the put's deadline
  (`passes_until_room`, its one body since S3-1e), and the loop again over that set alone; a
  spent deadline drops a droppable put and expires a blocking one, as now. The local subscribers
  after it, as now.
- **The room answered once.** The three answers of section 1 become the walk's one: `TxRoute::push`'s
  loop and its `room_within`, `dispatch_asked`'s second dispatch, and the engine's `FaceSend::Probe`
  and `FaceSend::Spent` passes over every face go; a chain a link put down is resumed by the next
  `send_put` on that face, which the place already does (`resume_chain`).

### 3.3 What `send_put` reads on every put

Each can change between two puts, so none is kept by the walk:

| input | where it is read today | why per put |
|---|---|---|
| `sends_open()`: no congestion close ordered, and the session's send available | `dispatch_network_message_in`, before any conduit lock | a close or a reopen between two puts |
| `negotiated_tx_limits_for(class)`: the frame budget and the SN ring | `dispatch_network_message_in`, behind the gate | a reopen withdraws them behind the closed gate |
| `drops_for_room` | `dispatch_network_message_in`, beside the message's own droppable | the owner sets it while the session runs |
| `deferred_sends.engaged()` | `dispatch_network_message_in`, first | the owner defers sends while the session runs |
| `room_ask()` | `dispatch_network_message_at` | a send inside a callback asks without waiting |
| the conduits: `control_left_open()`, `is_auto()`, `caller_window_open()` | `dispatch_network_message_in`, `TxRoute::join` | a control message or a window opened by another sender |
| the link's key form: `rewrites_originated_keys()`, `key_wire_on_link` | `send_push_at`, `LinkLeg::push_on` | a declaration on the link names the key anew |
| the egress gate (`judges_egress`, `wz_egress_gate` builds) | `push_as` | its rules are the link's |

Fixed for a session once it is established, and read from the face's state as they are now, not
again per layer: `conduit_priority` (whether QoS was negotiated), `is_lowlatency`, the wire
reliability, `max_reassembly_bytes`, the queue's waits (`params.tx_queue`, which
`PushDeadline::new`, `probe` and `spent` read), whether a put may be dropped
(`Outbound::droppable`), the take of the conduit (`ConduitTake::Try`, `Once`, `Wait`), the
block-first schedule and the control barrier (`drain_conduits`, `tx_fence`).

After the push, as now: `tell_staged`; on `Pushed`, `count_pushed` (with `expiry_run_ends` under
`tx-expiry-run`), `settle_blocking_expiry`, `count_lost_message` under `link-loss-count`;
`flush_express` for an express put.

## 4. What goes

In the one change, by name:

- Landed: `push_as`, `send_push_at` and its encoder closure, `push_in_one_step` and
  `join_push_qos` are `send_put` and its step, and the `rest-puts` switch is gone: the step is
  `send_put`'s own in every build whose links each lend their one ring record.

- `wz-capi-coop` `engine.rs`: `put_on_links` (into `put_walk`), `decide_alone`, `put_legs`,
  `put_leg`, `put_on_faces`, `legs_unheld`, `send_prepared` (both forms), `fan_out_unheld` and
  its closures, `publish_alone`, `send_on_links`, `leg_of`, `LinkLeg` and its impl (`push_on`,
  `owned_push`, `offer_shm`, `send_to`, `send_as`), `Fan`, `Asked`, the put's arm of
  `legs_after_take` (its get's arm, `RequestLeg`, stays until the get walks the same way), and
  `dropped_leg` (the hand-off goes to L2's `send_put`).
- `wz-session-core` `session_actions.rs`: `push_as`, `send_push_at` and its encoder closure,
  `dispatch_asked`, and `dispatch_network_message_at`'s put callers; `dispatch_network_message_in`
  becomes `send_put`'s body for a put and stays the chokepoint of every other message.
- `transport_tx.rs`: `TxRoute::push`'s loop and its `room_within` wait; `TxRoute::write` folded
  into `send_put`'s body.
- What `docs/size/readings/session-job-closure.md` names for the put and the step does not delete
  (`PlaceState::*`, `chunks::*`, `PublishOptions::push_metadata`) is the frame's keeper and the
  Push's writers, under S3-2 and the link-tx-ring lane (`docs/design/link-tx-ring.md`).

## 5. Verdict

On the finished replacement, measured once:

- **Size.** `scripts/size-verdict.sh` nostd, api and pdef: no image grows. Target for the unit of
  section 2.2: nostd 11,498 to at most 4,100 (zenoh-pico's 2,999 and the 1,100 of wz-only work
  `session-job-closure.md` names: lent pushes 700, encoding hints 400); api 25,830 and peer 16,697
  to at most 7,000 each, their batching, QoS conduits and fragmentation beside zenoh-pico's 3,475
  for the same in its api build (`_z_send_n_batch` 514 with it); pdef, which the verdict reads in
  the peer image's place, to the same. A target missed is read by body and named in the verdict.
- **Put instructions.** pc5 `opprofile put,none 8` on `host-peer-ext-admin`: wz's put under
  2,835 Ir, the target zenoh-pico's 2,541; the decision, the walk and the entry of section 2.3
  (1,139 together) at most 450.
- **Receive instructions.** `opprofile sub` on the same arm: not above main's.

## 6. Tests

Written first, on main, and run there before any code moves:

- The behaviour the walk keeps, green on main and on the change: `wz-capi-coop`
  `tests::plain_put`, `declared_put`, `congestion`, `compression`, `tx_pool`, `tx_expiry`,
  `reader_room`, `shared_key_ids`, `listen`, `send_lock`
  (`chains_cut_on_a_full_link_go_on_under_their_name`), `group` and `group_congested` in a
  `group` build; `wz-session-core` `send_place`, `transport_tx`, `session_actions`
  (`bundle_tests`).
- New, red on main and green after:
  - a put to N faces enters the face's send body N times and reads each face's gate and limits
    once (a `cfg(test)` count in `send_put`): red where a layer above it reads them again;
  - a put whose second face has no room sends the first once, and its second again alone once room
    comes: red where a pass walks every face again;
  - a reopen between two puts refuses the second on that face (`TransportUnavailable`), and a drop
    flag set between them drops the second: red where an input of section 3.3 is kept across puts.

## 7. Order

| functions | lanes in flight that change them |
|---|---|
| `dispatch_network_message_in`, `send_push_at`, `push_as` | S3-1c (`sizes-1211`) |
| `PlaceState::push_within`, `chain_from`, `TxRoute::write`, `RingLend::lend` | S3-2 (`sizes-1211`); ltx-S5, ltx-R1 to ltx-R5 (`sized-ring*-1211`) |
| `put_on_links`, `send_prepared`, `legs_after_take` | the put's lent key-wire load (`coop-key-wire-alike`, unlanded, measured first) |

The walk (section 3.2, L3) meets none of them and is built first, on main. `send_put` (L2) takes
S3-1c and S3-2 in, which the register folds into this step, and reads the link-tx-ring lane's
commits one at a time: one that still holds under `send_put` is taken by cherry-pick, one the new
body replaces is closed by its Change-Id (`Supersedes:`). No step that rewrites a function this
change deletes is waited for.
