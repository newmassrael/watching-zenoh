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

Read at the start of G0-a (2026-12-17), the push alone deletes no writer. A link's writer of each
kind is a method of `SessionLinkActions` over the link's runtime (`send_declare_entity_in`,
`send_undeclare_kexpr`, `send_interest_final`, ...), with the link's policy around the shared
encoder; the group's is an arm of `tell_group` with the group's policy around the same encoder. Over
a push the group's arms would move into the group's side of it, not go: about -200 to -600 B, and
`send_change` over a trait object would put an indirect call on every image's link declarations.
zenoh-pico has one sender of each message for both transports (the `_z_send_n_msg` family), so the
two writers are a cell with no counterpart all the same. The step that makes them one is G0-L: the
link's writers of each kind lifted above the face's push, so a group face is told by them; it
reopens GKN-4's question at the writer, not at the transmit. It is designed, with measurement,
once G0-g is done, and asks first whether one face type (a generic face, or an enum of the link's
and the group's sends) gives the writers one monomorphic body with no indirect call.

Read for G0-L's design at `9965c630f0` (`api`, `pico-peer-coop`, `pico-client-coop-nostd`): each
image holds one copy of each link writer (`send_change` 947 / 1,043 / 751, one runtime type an
image), so a push as a trait object deletes no copy on the link's side and puts an indirect call on
every control message. The writer is one body over an enum of the link's and the group's sends, the
group's arm under `group`, so an image with no group holds one arm and does not move. Over it go
`tell_group`'s own policy and encoder path (1,425), `Replays::tell_groups` (101) and
`tell_groups_declared` (265): the group's policy (`announced_id`, `names`, `declares_keyexprs`,
its egress) stays as a face fact the one writer reads. The answer's walk (`answer_interest`) is one
body already, over a trait object (in `api` the 1,085 B inlined in `GroupNotes::answer_owed`), and
the group's replies (`StageReplies`, `MulticastReplySink`, about 1,400) are its transmit below the
push: neither goes. The step is taken for its structure, one policy read and one encoder path for
every face, more than for its bytes.

### 2.2 The steps

Bytes are `api` / `pdef` / `ship` whole symbols at `80538a862c`. "Goes" is what the step
deletes; "estimate" is the step's net in `api`, the deleted bytes less what the step adds, the added
part estimated from the bodies it is folded into.

| step | goes | bytes now | adds | estimate (`api`) |
|---|---|---:|---|---:|
| G0-L the link's writers of each kind lifted above the face's push (GKN-4 reopened at the writer; G0-a to G0-c folded into it) | `group::tell_group`, `Replays::tell_groups`, `Replays::tell_groups_declared`, `Legs::tell_group` | 1,425 + 101 + 265 in `api` at `9965c630f0` | one writer of each kind over an enum of the link's and the group's sends, the group's policy a face fact | -500 to -1,000 |
| G0-d a group's face made by the one face maker | the row's making and the tables' telling copied in `Groups::make_group_face` (inlined in `Session::settle_groups`, 2,844 / 2,953 / 3,608 in all) | a part of `settle_groups` | the group's row taken by `FaceLinks::take_row`, as an added face's; its tables told by `FaceLinks::link_tables`, its link a group | 0 to -800 |
| G0-e a group's join placed as a link's | `GroupPump::seat`, `GroupRow::place`, the `LendTx` call of `group_last`, the group arms of `Session::look` (`group_after`, `group_last`) | 2,561 / 1,526 / 3,217, and the arms inlined in the look | the join's send part placed by the look's one placing of a link (`owe_placing`, `begin_handshake`) | -1,500 to -2,500 |
| G0-f a group's step the walk's | `Session::group_step` (`step_group`, `answer_owed` inlined), `GroupStep::stop`, `GroupPlace::stop`, `perform_link_duties`'s group copy | 4,806 / 4,626 / 6,375 (`ship`'s `GroupStep::read_one` apart, which stays) | the group's pump stepped by `Session::walk` as a face's receive (`face_read::walk::FaceRx` over `GroupStep`), its wait in the receive a face's wait; a `FaceRx`, not a `HandedRx`, as its read stops inside a datagram the socket keeps (`ReadOne::Kept`), which `take_held` states | -2,000 to -3,000 |
| G0-g the member table as the face's peers (GKN-5 (a)) | `MulticastDispatcher`'s `find_by_src`, `depart`, `session_duties`, `peer_zid`, `PeerSlot::leave` as named bodies | 1,087 / 1,316 / 1,070 | one body of the member's peer row | -600 to -1,100 |

Sum of the estimates of G0-d to G0-g: `api` -4,100 to -7,400; G0-L is estimated by its own
design. Kept: `join_group` (the group's join, zenoh-pico's `_z_multicast_transport_create`), the
member reports told to the program (`next_group_member`, `DirectSink::retract_member`) and
`GroupFace::due_us`. `pdef` moves as `api` does; `ship` by the same bodies and its two stacks'
opens (G2 below).

G0-d was first drawn as the open's groups joined by each row's life. Read at its start
(2026-12-17), that changes what the open answers: the open joins each group at the pace of the
listen persistence, refuses a group on another's port at once, and names the group whose link did
not open, while the life joins at the group's redial pace, and its dial arm joins again only a
group joined once (`join_group_again` reads the face a first join makes). The open's join stays
the open's, as a port's listen does, and G0-d is narrowed to the face's making, which the group's
open had copied from an added face's.

### 2.3 Order, each step at or below base

Each step is judged alone at its tip, against the main it merged, on `nostd`, `pdef`, `api`,
`ship` and the two MCU images (`deploy/mcu-multicast-e2e` on both triples,
`mcu-freertos-two-session`): none may grow. The order takes the choreography first, where the
duplicated bodies are, and the writers last:

1. G0-d: the face's making, which no other step touches.
2. G0-e: the placing, after G0-d, over the open G0-d leaves.
3. G0-f: the step, after G0-e, as the step's try of the place and its owed sends go through the
   placing G0-e made the link's, and after the read turn's L1 and L2
   (`docs/design/read-life-by-events.md`), which change `Session::walk` and `row_turn` for the
   links' rows: the group's row is walked over the shape they leave, its end and due G0-f's.
4. G0-g: the member table, after the read turn's L3, as G0-f decides where the member's row is
   reached from.
5. G0-L: the one writer, last.

The MCU images build neither `wz-capi-coop` nor its engine: their group is
`wz-session-mcu`'s `MulticastPump` and `wz-session-lwip`'s `multicast_drive`, with
`MulticastReplySink` and `GroupTxCore`. No step deletes those; a step that moves a body of
`wz-session-core` the MCU images link (G0-f's `GroupStep`, G0-g's dispatcher) is read on them.
`nostd` builds no group (236 B: `opened_group`, `is_group_endpoint`) and must read 0.

## 3. The withdrawn steps, judged again under G0

- GKN-4 (the group's transmit state a `TxRoute` over a `LinkBody`): its five reasons (the
  `LinkBody::Added` arms, eight conduit send places a group, a compare on every unicast message, a
  room-wait flag in the shared path, the kept batch built again) still hold against moving the
  transmit, and G0-d to G0-g reach none of them. Its question is reopened one layer up as G0-L: the
  link's writers of each kind over a face's push, the group's transmit state (`GroupTxCore`, its
  held datagram, coalescing, the reply quota, its counters) left below the push.
- group-declare-writer (one out-of-line writer of every declaration a group is told, +128): its
  reason still holds for any writer over the group's own arms. A writer shared by a link and a group
  arises only where the link's writers of each kind are lifted off the link's runtime (G0-L), which
  that step did not do.

## 4. After G0

- G2, one open of a group for both stacks (`ship`): `IpLinks::open_group` 7,568 and
  `AppLinks::open_group` 1,364 each build the group's transport; one body builds the halves and the
  stack answers the socket alone. `ship` -3,000 to -5,000, `api` 0. Read after G0-d.
- G4, the doors: `DocumentRows::read_groups` 1,059, `admit_at_open` 2,187 read by the document's
  one reader of rows. `ship` -1,000 to -2,000, no pico image moves.

## 5. Not decided here

- Whether a link's record of its declarations for the replay (`declare_*_recorded`, the heap form)
  is a face fact a group states as "keeps none" or stays above the push in the link's hand: read at
  G0-L's design; it moves no byte of the `api` image, which keeps no record.
