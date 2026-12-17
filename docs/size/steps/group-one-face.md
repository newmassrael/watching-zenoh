# A group is a face, not a second session beside the faces (group-one-face)

Status: design, 2026-12-17, lane `l3-group`, on main `02113e1a2d`. A structural size lane (owner
ruling 2026-11-29; the L3 ruling of 2026-12-15, sessions first): this note fixes, before any code,
the steps that take the group's own session plumbing out of the engine and what each deletes. It
continues `group-face-kind.md` (GK and GKN steps) and `docs/c-abi-migration/group-face.md`, and
applies `docs/c-abi-architecture.md` P1 (one fact, one owner) and P5 (static composition).
Nothing here was built or measured by this lane: every byte figure is a whole symbol of the size
verdict's receipts of `80538a862c` (images `pdef`, `api`, `ship`), and every estimate states
its basis.

## 1. The cells the group cannot win as it is

The receipts' symbols whose own name is a group's (`group`, `multicast`, `Multicast`,
`GroupStep`; the scouting family's left out), job by job, beside zenoh-pico's bodies of the same
job (`docs/c-abi-migration/group-rows.md` section 1, `group-face-kind.md` section 6.2):

| job | `api` | `pdef` | `ship` | zenoh-pico's |
|---|---:|---:|---:|---|
| the engine's choreography of a group: its open pass, step, seat, placing, join | 12,301 | 11,803 | 16,704 | none: a group is a transport of the one session |
| what a group is told and answers: its writer of a change, its answers, its replies | 5,189 | 4,679 | 6,213 | none: the session's one handler and one send |
| receive, JOIN, lease | 7,155 | 7,368 | 10,025 | `rx.c` 3,043, `lease.c` 1,928, `read.c` and the receive 1,278 |
| member table | 1,553 | 1,733 | 1,537 | the peer entries of `rx.c` (in the receive) |
| transmit | 4,982 | 4,282 | 7,911 | the common `tx.c`, JOIN made and encoded 1,102 |
| open of the link | 5,597 | 5,663 | 17,518 | 3,370 |
| endpoint, socket, doors | 3,690 | 3,625 | 9,471 | about 1,150 |
| the rest (paces, the push's small arms, sequence numbers) | 340 | 329 | 1,693 | - |
| all | 40,807 | 39,482 | 71,072 | about 12,200 |

The first two rows, 17,490 B in `api`, have no counterpart at all: zenoh-pico's group is a
`_z_transport_multicast_t` the one session holds, its network messages handed to the session's
one handler (`_z_handle_network_message`, the call unicast makes) and its sends written by the
session's one writer of each message over the transport's `_send_f`. wz's group is a row of the one
face table and is turned by the one row turn already (`Session::row_turn`, its `Group` arm
`row_step` -> `group_step`), but beside every link's path it keeps a path of its own: its open
pass, its step, its seat and placing, its writer of a change, its answer and its reply sink. While
those stay, the area loses whatever the rest does, so they are the head of the work (G0).

## 2. G0: a group is a face whose send and member table are its own

Target: the group's row is a face of the one session in every path a face takes. Two things are the
group's, and only these: the face's send (one datagram reaches every member: `GroupTxCore` and the
group's link, below the seam of section 2.1) and its member table (the members as peers of the face:
`MulticastDispatcher`, G0-g). The receive of the group's transport, `GroupStep::read_one`, is
zenoh-pico's `rx.c` and `lease.c` and stays (GKN-2 read it by line).

### 2.1 The seam: a face's push

Every message a face is told, answered or replied is already written by one encoder for a link and a
group alike (`LentDeclaration::written_as`, `crates/wz-session-core/src/lent_control.rs`; the
group's `multicast_tx_declaration` calls it) and lent as one type,
`transport_tx::OutboundMessage`. What differs is the hand above the encoder:

- a link's: `SessionLinkActions::send_declare_entity_in` and its siblings (the record kept for the
  replay, the key gate, the egress gate, the namespace, the interest's envelope), reached by the one
  writer of a change `replay::send_change`, the answer of a peer's Interest `replay::answer_link`
  and the link's `ResponseSink`;
- a group's: `group::tell_group` and `GroupPush::push` (its own writer of a change, its own naming
  by `GroupDeclarations`), `replay::answer_member` into `StageReplies`, and
  `MulticastReplySink`.

The seam is one trait, the face's push: an `OutboundMessage` handed to the face's send, with what
the face states about how it is told (its declare form, its naming of a declaration's key and id,
whether it is told key expressions, retractions, liveliness and filter asks, its egress verdict).
`GroupPush` (`crates/wz-capi-coop/src/engine/group.rs`) is that trait for the group today; it
becomes the face's, and a link's actions implement it over `dispatch_written`. The group's rules
(`GroupDeclarations`: `announced_id`, `names`, `declares_keyexprs`, `retracts`,
`asks_for_liveliness`, `asks_for_filters`) and the link's (`entity_key_on_link`,
`retraction_on_link`) are then two values of one face fact read by one writer, not two writers.
Everything below the push, the group's transmit state, stays the group's (section 3).

The writers above it take the push as a trait object: one indirect call per message of the control
plane (a declaration, an answer's row, a reply), none on a put, which keeps its own leg
(`Session::group_leg`, `put_on_faces`). The receive Ir of a member's Frame and the put Ir are not
moved by any step below; the declare and query paths gain that call.

### 2.2 The steps

Bytes are `api` / `pdef` / `ship` whole symbols at `80538a862c`. "Goes" is what the step
deletes; "estimate" is the step's net in `api`, the deleted bytes less what the step adds, the added
part estimated from the bodies it is folded into.

| step | goes | bytes now | adds | estimate (`api`) |
|---|---|---:|---|---:|
| G0-a one writer of a change for every face | `group::tell_group`, `Replays::tell_groups`, `Replays::tell_groups_declared`, `Legs::tell_group`, the group's walk of a change apart from the faces' | 1,791 / 1,792 / 2,225 | the face's push implemented by a link's actions; the group's naming as a face fact read by `send_change` | -1,100 to -1,500 |
| G0-b one answer of an Interest | `GroupNotes::answer_owed`, `GroupNotes::answer_member`, `DirectSink::answer_member`, `MemberAnswer` beside `answer_link`, the `LendTx` calls of `answer_member` and `answer_owed` | 1,684 + 955 / 1,653 + 945 / 1,157 + 1,043 | one visitor of `answer_interest` over the face's push; the owed answer kept where a link's is | -1,700 to -2,300 |
| G0-c one reply sink | `MulticastReplySink`'s use by the engine, `StageReplies`, `MemberReplies` | 1,451 / 1,425 / 1,580 | the reply of a query to a group face written by the face's `ResponseSink` over its push; the group's staging of a reply made inside its read stays below the push | -800 to -1,100 |
| G0-d the open's groups in the open's one walk of rows | `Session::settle_groups` (`open_groups`, `first_group_steps` inlined) | 2,844 / 2,953 / 3,608 | the group's row made and joined by the open's placing of rows, its first turn the walk's | -1,500 to -2,300 |
| G0-e a group's join placed as a link's | `GroupPump::seat`, `GroupRow::place`, the `LendTx` call of `group_last`, the group arms of `Session::look` (`group_after`, `group_last`) | 2,561 / 1,526 / 3,217, and the arms inlined in the look | the join's send part placed by the look's one placing of a link (`owe_placing`, `begin_handshake`) | -1,500 to -2,500 |
| G0-f a group's step the walk's | `Session::group_step` (`step_group`, `answer_owed` inlined), `GroupStep::stop`, `GroupPlace::stop`, `perform_link_duties`'s group copy | 4,806 / 4,626 / 6,375 (`ship`'s `GroupStep::read_one` apart, which stays) | the group's pump stepped by `Session::walk` as a face's receive (`face_read::walk::FaceRx` over `GroupStep`), its wait in the receive a face's wait | -2,000 to -3,000 |
| G0-g the member table as the face's peers (GKN-5 (a)) | `MulticastDispatcher`'s `find_by_src`, `depart`, `session_duties`, `peer_zid`, `PeerSlot::leave` as named bodies | 1,087 / 1,316 / 1,070 | one body of the member's peer row | -600 to -1,100 |

Sum of the estimates: `api` -9,200 to -13,800 of the 17,490 that have no counterpart, with
`join_group` (the group's join, zenoh-pico's `_z_multicast_transport_create`), the member reports
told to the program (`next_group_member`, `DirectSink::retract_member`) and `GroupFace::due_us`
kept. `pdef` moves as `api` does; `ship` by the same bodies and its two stacks' opens (G2 below).

### 2.3 Order, each step at or below base

Each step is judged alone at its tip, against the main it merged, on `nostd`, `pdef`, `api`,
`ship` and the two MCU images (`deploy/mcu-multicast-e2e` on both triples,
`mcu-freertos-two-session`): none may grow. The order puts the seam first, in the step that
deletes the most beside it:

1. G0-a: makes the face's push (the seam's cost) and pays it with `tell_group`.
2. G0-b and G0-c: the answer and the reply over the same push; no new seam.
3. G0-d: the open, which no step above touches.
4. G0-e: the placing, after G0-d, as the open places the group's first send part through it.
5. G0-f: the step, after G0-e, as the step's try of the place and its owed sends go through the
   placing G0-e made the link's.
6. G0-g: the member table, last, as G0-f decides where the member's row is reached from.

The MCU images build neither `wz-capi-coop` nor its engine: their group is
`wz-session-mcu`'s `MulticastPump` and `wz-session-lwip`'s `multicast_drive`, with
`MulticastReplySink` and `GroupTxCore`. No step deletes those; a step that moves a body of
`wz-session-core` the MCU images link (G0-f's `GroupStep`, G0-g's dispatcher) is read on them.
`nostd` builds no group (236 B: `opened_group`, `is_group_endpoint`) and must read 0.

## 3. The withdrawn steps, judged again under G0

- GKN-4 (the group's transmit state a `TxRoute` over a `LinkBody`): its reasons still hold. G0's
  seam lies above the transmit, at a written message handed to the face's send; the group's
  transmit state (`GroupTxCore`, one send place, its held datagram, coalescing, the reply quota,
  its counters) stays below it. None of the five reasons (the `LinkBody::Added` arms, eight conduit
  send places a group, a compare on every unicast message, a room-wait flag in the shared path, the
  kept batch built again) is reached by a step of G0, so GKN-4 stays withdrawn.
- group-declare-writer (one out-of-line writer of every declaration a group is told, +128): its
  reason does not hold under G0. It added a group-only writer over encoders already written once and
  deleted nothing; G0-a deletes the group's writer, `tell_group`, and tells a group through the
  link's one writer, `send_change`, whose encoders both already share. What G0-a adds is the
  push's indirect call and the group's naming as a face fact, which its own tip is judged by.

## 4. After G0

- G2, one open of a group for both stacks (`ship`): `IpLinks::open_group` 7,568 and
  `AppLinks::open_group` 1,364 each build the group's transport; one body builds the halves and the
  stack answers the socket alone. `ship` -3,000 to -5,000, `api` 0. Read after G0-d.
- G4, the doors: `DocumentRows::read_groups` 1,059, `admit_at_open` 2,187 read by the document's
  one reader of rows. `ship` -1,000 to -2,000, no pico image moves.

## 5. Not decided here

- Whether a link's record of its declarations for the replay (`declare_*_recorded`, the heap form)
  is a face fact a group states as "keeps none" or stays above the push in the link's hand: read at
  G0-a's start; it moves no byte of the `api` image, which keeps no record.
- Whether G0-f's group pump is a `FaceRx` or a `HandedRx` (`face_read::walk`): the group reads a
  datagram at a time from its socket, which `HandedRx::walk_datagram` states, but its run of reads
  bounded by `GROUP_READS_PER_MOVE` and its wait in the receive are its own; read at G0-f's start.
