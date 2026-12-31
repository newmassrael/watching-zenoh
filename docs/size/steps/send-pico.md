# The send as zenoh-pico's: one lock, one frame, one write

Status: approved, 2026-12-20, lane `fold-codec`, structural replacement `SND`. Closed after three
steps, 2026-12-21: SND-1, SND-2a and SND-2c. Section 10 says why the other steps are not built and
what is left. The probes are in section 8, which replaces the order of section 6.

It stands on the link replacement `LNK` (`links-pico.md`, approved): a link's `write` answers how
much it took, owes nothing after a call, reads no clock and takes no lock, and the sender writes a
begun frame to its end under the transmit lock it holds. `TxHalf`, `write_owed`, `owes`, the face's
`written` and `drained` and `batch_written` are that lane's to delete and are in no step here.

A pair is nostd / api (`pico-client-coop-nostd`, `pico-api-coop-nostd`). wz bytes are whole symbols
of the size receipts of `04b3e7db12`. zenoh-pico bytes are its symbols in the explain reports, pin
`6a881c21dad1`. Figures under "measured" come from receipts; every target is an estimate until its
step has a probe.

## 1. What zenoh-pico does, function by function

| function | B | what it does |
|---|---:|---|
| `_z_write` (`net/primitives.c`) | 295 / 295 | the QoS made, the locality judged, the Push made, `_z_send_n_msg`, then the local delivery |
| `_z_publisher_put_impl`, `_delete_impl` | 446 / 953, 233 / 568 | the options over the publisher's, the write filter asked, `_z_write` |
| `_z_send_n_msg` (`common/tx.c`) | 443 / 397 | the transport chosen; a client has one link, a peer takes the peer lock and hands its list on |
| `_z_transport_tx_send_n_msg` and its inner | 1,272 / 1,328 | the transmit lock taken, or tried for a message that may be dropped; a frame opened unless the batch holds data (length bytes, number, header); the message encoded once; flushed when express or not batching, else counted; past the buffer, the batch flushed and the message encoded again, or fragmented when it was alone |
| `_z_transport_tx_send_fragment`, `__unsafe_z_serialize_zenoh_fragment` | 396, 194 | the message encoded into a buffer of its own, then fragment by fragment into the link's, each flushed |
| `__unsafe_z_prepare_wbuf`, `__unsafe_z_finalize_wbuf`, `_z_link_send_wbuf` | 78, 72, 252 | the length reserved, the length written, the buffer written whole |
| `_z_sn_increment`, `_z_sn_half` (`transport/utils.c`) | 8, 7 | the next number |
| `_z_transport_tx_send_t_msg`, `_z_send_t_msg`, `_z_link_send_t_msg` | 408 / 424, 46, 247 | a transport message through the same buffer; the last before a transport stands |
| `_z_send_close`, `_zp_unicast_send_keep_alive` | 60, 46 | the message made, `_z_send_t_msg` |
| `_z_send_n_batch`, `_z_transport_start_batching`, `_stop_batching`, `zp_batch_start`, `_flush`, `_stop` | 260 / 514, 62, 35, 25, 29, 53 | the flag set, the flush of the one buffer |
| `_z_transport_common_clear` (`common/transport.c`) | 33 | the buffers and locks freed |

One record is written to (`_wbuf`), under one lock (`_mutex_tx`), by one encode. The send reads no
clock. No function asks for room, keeps a chain for later or tries a link twice.

## 2. Where wz does the same work

| work | bodies of wz | wz | after `LNK`, measured | zenoh-pico |
|---|---|---:|---:|---:|
| the session's half | `put_on_links` 629 / 1,154, `decide_put` 1,814 / 1,619, `put_on_dial` 2,183 / 0, `put_on_faces` 0 / 2,620, `write_lane` 0 / 1,112, `FaceSite::lend` of its step 0 / 1,133, `send_to_publish` 0 / 154, `leg_outcome` 131 / 0 | 4,757 / 7,792 | 4,757 / 7,637 | 1,417 / 2,213 |
| a message into a frame, the frame out | `dispatch_network_message_in` 659 / 891, `TxRoute::write` 3,285 / 512, `push_within` 0 / 1,715, `chain_from` 0 / 1,838, `RingLend::lend` 663 / 682, `count` 30, `send_batch` 306 / 368, `emit_on_link` 190 / 191, `batch_from` 61 / 69, `release` 87 / 34, `offer_held` 0 / 180, `room_behind_held` 0 / 170, the calls of `PlaceIo`, `PushIo` and `TxNumbers` 0 / 1,182 | 5,281 / 7,862 | 5,276 / 7,863 | 2,279 / 2,335 |
| a transport message | `send_lent_on` 1,019 / 302, `send_control_lent` 55 / 67 with its writer 0 / 492, `send_keep_alive` 135, `hand_close` 234, `write_close_on_this_link` 0 / 70 | 1,443 / 1,300 | the same | 807 / 823 |
| the batch window | `batch_door` 1,658 / 2,781, `batch_link` 205 / 227, `drain_conduits` 52 / 89, `flush_conduit` 56 / 82, `set_window` 14 / 19, `begin_drain` 15 / 22 | 2,000 / 3,220 | 907 / 1,652 | 464 / 718 |
| a wait spent | `settle_blocking_expiry` | 85 / 119 | the same | 0 |
| the send | | 13,566 / 20,293 | 12,468 / 18,571 | 4,967 / 6,089 |

The encoders (`write_publication`, `lay_push`, `PushWire`, `EncodeBuf::append`) are the codec job's,
which wz holds even, and the C doors (`write_family`, `SendParts`) are the doors job's: neither is
counted here. The "after `LNK`" column is the probe `probe/put-write-in-call` (`8e5a71833f`), which only
stubs the owed write out: the probe as a whole is -2,037 / -3,891 B, RAM 0. It has no bound on the
wait and drops nothing for room, so `LNK` itself will give some of that back.

## 3. The first question: what `LNK` leaves without a use

| file | what loses its use | what does not |
|---|---|---|
| `link_life.rs` (2,249 in the nostd job) | one question, `read_departure`'s `owes` | the rest. It is the automaton of the dial, the handshake and the departure. It holds no state of the send and asks for no room, so this replacement takes nothing out of it |
| `drive.rs` (2,285) | nothing | it reads. Its one send, the owed KeepAlive, is the lease lane's |
| `session_actions.rs` (5,272) | where a send ends in its call: the answers `Dispatched::NoRoom` and `Chain` with the loop of `put_by` over them, `asked_pass`, `refused_for_room`, `room_refused`, `chain_sender`, the stages `Probe`, `Spent` and `ToEnd` with `HeldRoom`, `tx_slot_claimable` | `settle_blocking_expiry`: the policy that keeps a session past a spent wait (`tx-expiry-keeps-session`) is a capability |
| `transport_tx.rs`, `send_place.rs` | `RingLend`, `LentFrame`, `RingFrame`, `batch_slots`, `Handover`, `Reserved`, the room asked inside the place | the batch, its number, the chain |
| `tx_deadline.rs` (288 / 548 by line) | the arithmetic of fragments and probes | the one bound of the wait |
| `engine/room_wait.rs` | in the images nothing is left to delete but 301 B of api, the answer kept in `SendWait`: every body of the wait is already out of a build whose sends end in their call | see 3.1 |

### 3.1 `room_wait.rs`

| body | nostd, api | the package profile (`host-peer-ext-admin`) |
|---|---:|---:|
| the pass over a send's faces (`SendPass`) | 0 | 1,419 |
| `passes_until_room` | 0 | 1,190 |
| `spend_at_links`: the deadline of each link, two clock reads a pass | 0 | 800 |
| `write_owed_now`, called by it | 0 | 478 |
| `wait_owed`, the wait itself | 0 | 265 |
| `LaterPass` | 0 | 18 |
| together | 0 | 4,170 |

They stand only where the profile names `reader-never-waits`. Waiting at the one lock of a link's
send place deletes all six, the lines a send stands in, the deadline spent per link beside the
session's, and the look of 1 ms (`ROOM_LOOK_MS`, `LOOK_US`). The look `da38f7563f` has just fixed is
the app link's own and stays.

The condition that one blocked link stops no other link's send holds so: the lock is the link's, not
the session's. A send to several faces first writes each face whose lock is free and whose socket
takes bytes, then waits in place for the others, one after the other. A send to another link alone
never meets the blocked one's lock.

What a program loses is `reader-never-waits` itself: the read that answers on a blocked link waits for
that link's lock, so two sessions whose reads fill each other's streams stop until the bound
(clause 6 of `docs/design/reader-stops-for-room.md` section 7). That is a capability, so it is
question 1 of section 7 and no step.

## 4. Locks and clocks of a put

| taken on the way of one put | where | images | after |
|---|---|---|---|
| the send lock of the session | `send_to_publish`, the kept put | api, once | stays: zenoh-pico's `_mutex_tx` |
| the session's lock | `Fresh::live`, a put that is not a kept one | once | stays for a put whose row moved; a kept put takes none |
| the place of the face | `FaceSite::lend` of `write_face`; `on_dial` in nostd | once a face | stays, as zenoh-pico's peer lock |
| the conduit | `TxRoute::push`, with the flag of its sender (`SenderInside`) | once a face | deleted where the send lock or the place is held: every sender has it already (SND-3) |
| the link's send half | `TxHalf::hold` in the room asked, the record lent and the hand-over | three a face | `LNK` |

| clock read | where | images | after |
|---|---|---|---|
| the wait for room | `PosixTcpSocket::wait_writable`, before and after its poll | only when the socket is full | `LNK` |
| the wait of a pass | `spend_at_links` | package: two a pass | question 1 |
| the stamp of the last send | `TxRoute::emit` (`stamp_sent`) | package | with `emit` (SND-1): stamped where the frame is written, once a frame and not once a put of a window |
| the gate of a link's history | `key_of` (`gated_by`) | package | stays, its feature's |
| the pace of a datagram link | `TxRoute::tell_time` | package | stays, its feature's |

A put of the images reads no clock while its link has room. The package's counts per put (locks,
clocks, table lookups) are not split by body here: no run of the opcount names them by caller yet.

## 5. What a publisher's row holds, and what each put makes again

| | in the row since the declaration | made again at each put |
|---|---|---|
| the key | its text, its row in the key table | looked up by `leg_of` (`named_at`) and asked whether every link knows its id (`names_everywhere`); a kept put has it |
| the head | `PutHead`: the Push header, the id, the QoS extension and the Put header, at most 8 bytes | compared with the key (`names`) in `push_on` |
| how it rides | the levels, packed in one word | unpacked to `QosLevels`, to `PlainPutParams`, to `SendAs` with `PushMetadata`, to `Conduit` with `QosLevel`, to `Lane` with `FrameHead`: five forms of one value |
| whether it is dropped | the same word | asked of `drops_put`, of `Outbound::droppable` and of `PushDeadline` |
| the encoding | id and schema | laid by `FilterFacts::options` for a put with any option |
| the faces it reaches | a kept put's set (api); nothing in nostd | `faces_reached`, `up_alone` |

The row already holds all zenoh-pico computes at a declaration. What is made again is the five
forms. SND-4 hands the row's `SendAs` and head to the place as they are and deletes the forms between.

## 6. The structure

A put takes the send lock, reads its row, and for each face writes length, frame, head and value
into the link's one record, then writes the record out unless the window is open. One body for each of
zenoh-pico's:

| body that stays | zenoh-pico's | now | target | why it stays larger |
|---|---|---:|---:|---|
| `put_on_links`, with `put_on_dial` or `put_on_faces` and `write_lane` behind it, and `decide_put` | `_z_publisher_put_impl`, `_z_write`, `_z_send_n_msg` | 4,757 / 7,792 | 2,400 / 3,600 | a key's id is used only where every link knows it; api: the groups beside the faces |
| `TxRoute::write`, with `push_within` | `_z_transport_tx_send_n_msg`, `__unsafe_z_prepare_wbuf` | | 1,450 / 1,600 | the budget of a frame, the ring of numbers and the peer's reassembly cap read for each link, and the loss told to the sender |
| `PlaceState::chain_from` | `_z_transport_tx_send_fragment`, `__unsafe_z_serialize_zenoh_fragment` | | 700 / 800 | a chain cut short is ended with its drop marker |
| `send_batch`, with the sender's loop of `LNK` | `__unsafe_z_finalize_wbuf`, `_z_link_send_wbuf` | | 450 / 500 | the bound of the wait, and the message dropped without room |
| (the three above together) | | 5,281 / 7,862 | 2,600 / 2,900 | |
| `send_lent_on`, with its three makers | `_z_transport_tx_send_t_msg`, `_z_link_send_t_msg`, `_z_send_close`, `_zp_unicast_send_keep_alive` | 1,443 / 1,300 | 850 / 950 | a KeepAlive and a Close wait for no window |
| `batch_door`, with `flush_conduit` | `_z_send_n_batch` and the five doors | 2,000 / 3,220 | 500 / 900 | api: the groups' windows |
| `settle_blocking_expiry` | | 85 / 119 | 85 / 119 | the policy |
| the send | | 13,566 / 20,293 | 6,435 / 8,469 | zenoh-pico 4,967 / 6,089 |

The targets above zenoh-pico's bytes are the reasons of the last column and no more: a step that ends
over its row's target says which line of it is over before it lands.

RAM: `LinkTx::batch_slots`, `PlaceState::claimed` and the conduit's sender flags go; nothing is added.
Instructions: each step deletes calls and questions of a put and adds none. The put stands at 2,275.8
against 2,072.3, and no step may raise it.

### Steps

One replacement, each step measured on its own and recorded in the row `SND-1`. A step whose probe
does not show its body leaving the image is not built.

| step | what changes | deletes | its probe |
|---|---|---|---|
| SND-1 | the frame is written in the link's record, reached by the link's `lend_in`, and handed on by `send_batch` | `RingLend` (`lend`, `hand_on`, `count`), `LentFrame`, `RingFrame`, `emit`, `emit_on_link`, `Handover`, `batch_slots`, `PlaceIo::offer_lent`, `offer`, `release`, `wait_room`, `PushIo::claim`, `reserve`, `holds_claim`, `unlent`, `reopened`: 883 / 1,574 B by symbol | `probe/put-record` |
| SND-2 | one encode. A frame is opened if the batch is empty, the message written, and past the room the batch leaves and the message is written again, or goes as a chain when it was alone | the second encode of `push_within`, the room asked twice there (`push_whole` is in neither image), `offer_held`, `room_behind_held`, `admit_chain` | `probe/put-one-encode` |
| SND-3 | one dispatch. The conduit's number and batch are reached under the lock the sender holds | `put_by`, `asked_pass`, the stages and answers of section 3, the conduit's lock and `SenderInside` | `probe/put-one-dispatch` |
| SND-4 | the row's `SendAs` and head go to the place as they are | `PutFacts`, `Decided`, `Publication`, `PushParts`, `PlainPutParams` on this path, the second and third question whether a put is dropped | `probe/put-row-form` |
| SND-5 | a transport message is written by `send_lent_on` alone | `send_unframed`, `hand_close`'s and `write_close_on_this_link`'s own path, `send_control_lent` as a layer | `probe/put-one-control` |
| SND-6 | the window is one flag and one flush | `batch_link`, `BatchSteps`, `WindowStepped`, `begin_drain` | `probe/put-window` |

SND-1 waits for `LNK` step 1. The others are probed now, on the tree as it is. Each names the same
files as the one before it, so they land in this order.

The branches taken over: of `put-one-record-1220` the put's content recorded once and lent to each
link (`4baab99628`, `774fcb4017`) is SND-4's shape and is read there first. `put-send-1220` and
`tx-actions-1219-14` are read commit by commit at the step that deletes the body they touch; nothing
of them is taken as it is.

### Tests

Those that hold the contract stay as they are: `ends_in_the_call.rs` (a put that waits holds no
reader; a blocking put waits no longer than the bound), `send_place.rs` (a push without room is
answered before it is numbered), `listen.rs` (a put held behind a send on one face is kept for the
other). Added red before their step: a message past the batch leaves the batch first and is written
once more under the next number; a chain ended short is followed by a frame the peer takes; a Close
in an open window leaves after what the window holds.

## 7. What was decided

1. **`reader-never-waits` stays a capability.** In that form too the bodies that write a frame
   (`TxRoute::write`, `chain_from`, `send_batch`) are one; only where the rest of a frame waits
   differs, in the one session module `LNK` leaves.
2. **The send lock of api is one for the session**, as zenoh-pico's `_mutex_tx` (clause 5 of
   `docs/design/reader-stops-for-room.md`, section 7). That a blocked link stops no other link's send
   is a condition of the form whose places each hold a lock.
3. **A droppable message** waits `wait_before_drop` once, before its number is taken, in
   `send_batch` (clause 4 there).

## 8. What the probes measured

Flash, nostd / api, each against the tree it stands on; RAM 0 in all. A step is built where its probe
reaches half of its target.

| step | probe | measured | target | |
|---|---|---:|---:|---|
| SND-1 | `4d300d6620` | -768 / -1,461 | -900 / -1,600 | built |
| SND-2 | `2e75fa9957`, nothing kept for later | -128 / -464 | -700 / -1,400 | not built |
| SND-2 | `169e051315`, the one encode alone | +48 / +176 | | not built |
| SND-3 | `1f19b3a0b3`, the conduit's lock gone | -160 / -384 | -1,076 / -1,963 | not built |
| SND-4 | `5dcf53aa2f` | -32 / +272 | -2,357 / -4,037 | not built |
| SND-5 | `10b0284896` | no measurement | -593 / -350 | not built (section 10) |
| SND-6 | `37d20ab57c` | +32 / -128 | -407 / -752 | not built; the window's bytes leave with `LNK`'s owed write |

Taken one at a time, a step deletes a body whose callers keep their own ways to it, and the compiler
places its code in them. So the rest is one list, the bodies of the send that have no counterpart in
section 1, deleted in one probe and cut into steps only after that probe is read (register row
`SND-2`).

That probe, `7dc36f4765`, measured -4,004 / -6,501 with SND-1 in it, and its counted operations
split the list. A get fell on both sides (12,188.8 to 12,012.9 asking, 10,606.0 to 10,187.6
answering); a put rose from 2,081.1 to 2,922.0 with the plan a publisher's row keeps for its next
put deleted. So the plan stays, and the list is cut in two:

| step | deletes | keeps, and why |
|---|---|---|
| SND-2a | a get's own walk of the faces (the put's `write_lane` is the one), `TxRoute::write` apart from the push, the flush of a frame the place sends itself, the second claim of a chain's first fragment, the drain of an express message in a build of one conduit | the conduit's lock and the plan |
| SND-2b | the conduit's lock, where every send is made under the send lock | the lock in the form of `reader-never-waits`, and the sender's flag: built once the read's sends took the send lock (`put-locks.md` section 7) |
| SND-2c | the buffers between the place and a message's writer, and the bytes kept apart to be copied in (section 9) | the copies of the batch's end that the link owns |

The plan is read under the send lock alone where the faces share one. The lock of its own
(`prepared_lock`) is in the form of a place a face, which has no lock its puts share.

What a send that does not end in its call still needs stays in the source and leaves the images of
the others by `SENDS_END_IN_CALL`: the stages `Probe`, `Spent`, `ToEnd` and `Reserved`, the chain
kept for its sender (`resume_chain`) and the try of the conduit's lock. Those senders are the form
of `reader-never-waits` and the router's probes.

In a send that ends in its call each fragment of a chain asks for room within the message's whole
wait, as each write of zenoh-pico's chain has its socket's whole timeout. The probe gave the
fragments after the first no wait, and two tests of a link that takes a chain slowly failed on it;
they pass here.

What SND-1 leaves in: the ring's lender behind `PushIo`, as a build whose link lends slots shares the
place with it; and, in api, the place's calls through that trait.

### Who reaches a conduit, and the lock each holds

| who | holds |
|---|---|
| `put_by`, `send_get_parts`, `send_declare_entity_in`, `dispatch_written`, the batch's step and stop, `tell_link_end` | the send place |
| `send_keep_alive`'s `flush_open_batch`, in the read | the read's seat and a slot |
| `reseed_tx_sn` at the handshake's OpenSyn and OpenAck, in the read | the read's seat and a slot |

Read by a lockset run over SND-2a that wrote each taker's locks (`71bec553ec`). A put holds the send
lock and the place; the read holds neither. So the conduit's own lock is all that a put and the
read's KeepAlive share, and with the conduit under no lock of its own the check fails the put.
`settle_class` reaches no conduit: the limits lie with the link.

zenoh-pico's KeepAlive takes the transmit lock a put takes (`vendor/zenoh-pico/src/transport/common/tx.c`
@ `z_result_t _z_transport_tx_send_t_msg(`). The read does too since LNK-2a, and waits for it, so SND-2b holds the
conduit under that lock: `put-locks.md` section 7.

## 9. The sends of a get: one buffer under one writer

Instructions a message, package form, both sides of a get. wz is the count of `e8918acb25` (SND-2a),
its inner shares of an answer, and the shares of zenoh-pico, split by the call tree of an
earlier count, in which zenoh-pico's asking side reads the same. "Asked"
is the `Request`, "reply" the `Response`, "final" the `ResponseFinal`. Pairs are wz / zenoh-pico.

| part | wz | zenoh-pico | asked | reply | final |
|---|---|---|---:|---:|---:|
| the door: the face found, held, marked | `write_lane`, `RequestLeg::send_on`, `GetSend::send_to`; `Answer::send_to` | `_z_send_n_msg` and its peer lock | 392 / 150 | 129 / 127 | 43 / 127 |
| drop or wait, the limits, the conduit's lock | `dispatch_network_message_in`, `TxRoute::push` | `_z_transport_tx_send_n_msg`, `_mutex_tx` | 231 / 218 | 231 / 211 | 231 / 214 |
| the frame opened and numbered | `push_within` | `_z_transport_message_encode`, `__unsafe_z_prepare_wbuf`, `_finalize_wbuf` | 300 / 321 | 303 / 321 | 303 / 321 |
| the record claimed | `RingLend::lend`, `wait_for_room_lent` | none | 176 / 0 | 176 / 0 | 176 / 0 |
| the size counted first | none: `size_hint` measures nothing in these builds | none | 0 / 0 | 0 / 0 | 0 / 0 |
| the message encoded | `store_tx`, `write_layout`; the reply's `ResponseWriter::new` | `_z_network_message_encode` | 944 / 998 | 1,215 / 1,335 | 247 / 153 |
| the batch handed over | `send_batch`, `RingLend`, `hand_over` | `_z_link_send_wbuf` | 346 / 169 | 346 / 169 | 346 / 169 |
| together | | | 2,389 / 1,856 | 2,400 / 2,163 | 1,346 / 984 |

Of the claim 96 and of the handing over 241 are the link's (`LNK`). No encoder here is generated: the
writers and `encode_zint_out` are written by hand.

### What is done twice

A message is walked once, as zenoh-pico's is. Its bytes are not laid once:

- The place makes a `SliceTxBuf`, an `EncodeBuf` over it and a `TxSink` over that; the writer asks
  that sink for the room, makes a `Layout` over the room and then gives the length back through the
  three. Each writer of a message ends in that one call (`store_tx`), and `Layout` is already a
  codec's sink. zenoh-pico hands one `_z_wbuf_t` from the frame's header to the last byte.
- A VLE is encoded into an array of nine bytes and copied from it by a call of `memcpy`: 76 each, of
  which the encoding is 25. A get's `Request` has seven with its frame's, its two answers ten.
- The frame's header is laid in an array and copied.
- A reply's responder is laid in an array, the array copied twice into the writer, and copied from
  there into the record: 301, where zenoh-pico writes the id where it goes (`_z_response_encode`).

### The structure

`WireWrite::write_wire` takes the `Layout`. The place makes one over the record, the frame's header
is laid in it, the message after it, and what is left of it is the length. A fragment's window is
the sink of a layout in turn, which exists. A VLE is written where it goes while nine bytes are left.

| deleted | api B | nostd B |
|---|---:|---:|
| `store_tx` | 517 | 517 |
| `EncodeBuf`: `append`, `reserve`, `reserve_rest`, `len`, `truncate`, `again`; with it `SliceTxBuf` and `TxSink` on this path | 690 | 460 |
| `PlaceState::batch_from` | 69 | 61 |
| `IdentityBody` with `new`, and `ResponseWriter::new` with the two bodies it keeps | 641 | inlined |
| together | 1,917 | 1,038 |

What comes in is the identity laid in place, the layout's end at each of the place's writes, and the
test of nine bytes.

### SND-2c as built

Deleted with the table's bodies: `CountTxBuf`, the encoders handed a buffer beside the ones handed a
sink (`RequestWriter::encode_tx`, `ResponseWriter::encode_tx`, `store_push`, `encode_close_into`), the
frame's header laid in an array (`frame_head`), and `as_encoder`. No type came in.

| | nostd | api | pdef | RAM |
|---|---:|---:|---:|---:|
| SND-2a and SND-2c, `9bc8e731b7` against main `8b63f26613`, B | -3,296 | -5,360 | -5,136 | 0 |
| SND-2a alone, against main `fa9e07fbbd`, B | -1,104 | -2,112 | -2,032 | 0 |

The first part alone, a VLE written where it goes (`45464f6610`), counted: asking 12,162.6 to 11,957.1,
answering 10,510.1 to 10,235.5, a put 2,061.0 as before. It is about 29 a VLE, where 34 was estimated.

**The store apart stays** (`Layout::vle_apart`, 59 B). A message that fills its batch to the byte can
have a VLE in the last eight bytes of it. Refused there, it would leave as two fragments and not one
frame, so the wire would change. A layout in turn and a count have no window, and write every VLE so.

### What held the end of the bytes, and what holds it now

| the end | held before by | held now by |
|---|---|---|
| the link's record | `RingLend::lend` claims it and lends its bytes | the same; the layout is made over those bytes |
| the batch | `SliceTxBuf::hold_to`, each `reserve` and `append` through `EncodeBuf`, and `batch_from` | `write_at`: the window ends where the batch does, and `over_slice` asks once whether the message fitted |
| the turn to fragments | `BufferOverflow` out of the sink | `BufferOverflow` out of `over_slice`, read by `push_within` as before |
| a refused message | the buffer truncated to where it began | nothing to take back: the batch's length moves only when the message was written |

`a_batch_one_byte_short_of_its_message_does_not_hold_it` holds the batch's end to the byte, for a frame
and for a message that joins one. With `over_slice` answering the bytes counted and not the bytes
stored it fails.

Counted at `fa4a429671`, SND-2a and SND-2c, package form, instructions an operation:

| | before | at `fa4a429671` | zenoh-pico |
|---|---:|---:|---:|
| put | 2,061.0 | 2,035.2 | 2,071.8 |
| get, asking | 11,957.1 | 11,818.0 | 10,394.6 |
| get, answering | 10,235.5 | 9,820.9 | 8,859.0 |

"Before" is `45464f6610`, the first part of SND-2c with SND-2a under it.

Not in it: the claim and the handing over. What of them is the place's is about 80 and 105 a message
and 570 B of api (`RingLend`, `claimed` and the calls of `PushIo` that read one record three ways).
Until the link owes nothing after a call (`LNK` step 2) the claim has an answer to wait for, so it
goes after that step. This lane holds it: the place's 185 of a message, after `LNK` step 2.

## 10. Where the replacement ends

Closed after SND-2c. The bodies the other steps name, with zenoh-pico's for the same work, nostd / api,
whole symbols of the receipts of `3319245c77`:

| step | bodies of wz | wz | zenoh-pico | what deleting gives |
|---|---|---:|---:|---|
| SND-4, the session's half of a put | `put_on_links` 627 / 1,163, `decide_put` 1,865 / 1,583, `put_on_dial` 1,963 / 0, `leg_outcome` 131 / 0, `put_on_faces` 0 / 2,543, `write_lane` 0 / 1,161, `LinkLeg::send_on` 0 / 624, `send_to_publish` 0 / 154 | 4,586 / 7,228 | 1,417 / 2,213 | probe `5dcf53aa2f`: -32 / +272 |
| SND-5, a transport message | `send_lent_on` 1,040 / 700, `hand_close` 171, `send_keep_alive` 86, `write_close_on_this_link` 69, `send_control_lent` 67, `send_unframed` 0 / 63 | 1,433 / 1,156 | 807 / 823 | not measured; its four small bodies hold 307 / 370, and that only if their callers grow by nothing |
| SND-6, the window | `batch_door` 1,460 / 2,360, `batch_link` 138 / 156, `drain_conduits` 53 / 110, `flush_conduit` 30 / 78, `flush_open_batch` 53 / 53, `begin_drain` 15 / 22, `set_window` 14 / 19 | 1,763 / 2,798 | 464 / 718 | probe `37d20ab57c`: +32 / -128 |

The three together are at most -498 of api: SND-6 as measured, SND-5 unmeasured and its small bodies
taken whole, SND-4 none. The bound set for going on was -1,500.

What the probe of the whole list (`7dc36f4765`) took and no step landed, api, by symbol:

| bytes | where | why it stays |
|---:|---|---|
| 1,221 | `put_on_links` 597, `put_on_faces` 445, `decide_put` 179, where the kept plan stands | without the plan a put costs 2,922.0 instructions |
| 276 | `admit_chain`, `settle_blocking_expiry` | a chain that asks for its room, a session kept past a spent wait |
| 177 | `chain_from` | each fragment waits within the message's wait: two tests of a slow link |

What is left, and whose it is:

| left | bytes or instructions | who |
|---|---|---|
| the write owed above the link, in `batch_door` and the window | 1,093 / 1,568 at the probe `8e5a71833f` | `LNK-2` |
| the place's claim and handing over (`RingLend`, `claimed`, the calls of `PushIo`) | 185 instructions a message, 570 B of api | this lane, after `LNK-2` (register row `SND-2`) |
| the five forms of one value between a row and the place (section 5) | no gain measured | no step |

## 11. TL-1: a send's stage is one word, and a wait is made where a link can wait

A send passes one body (`dispatch_network_message_in`), told which pass it is on. The pass was an
enumeration of up to ten cases beside a flag, and the body asked it nine questions by matching the
cases again: whether it is observed, whether it probes, whether it holds its room, whether it is a
group's. The session's deadline for the message was made in the same body, by a closure that matched
them once more, and was handed down to the link by reference though a link that answers at once has
no wait to spend. zenoh-pico passes two words, the reliability and the congestion control, and waits
in its lock and its socket's write (`vendor/zenoh-pico/src/transport/common/tx.c` @
`static z_result_t _z_transport_tx_send_n_msg_inner(`).

| what | before | after |
|---|---|---|
| the stage | `DispatchStage` of up to ten cases, `HeldRoom`, `DispatchPass` | `DispatchStage(u16)`, a bit for each question asked of it |
| a send that ends in its call | its stage replaced, the group's kept beside it | `DispatchStage::made`, once, where the body begins |
| the deadline | a closure of the body, laid in it | `deadline_at`, out of line |
| when the deadline is made | where a frame opens | where a frame opens on a link that may be waited for (`PlaceWire::waits_for_room`) |
| the wait of a claim | `&mut PushDeadline` down to the lender, spent in three lenders | `RoomWait` down, the time waited back, spent in `claim_up_to` alone |

What a send does is unchanged. The sizes are not measured yet. The split of the send into the half
that hands over and the half that answers (TL-2) is built on this step, and so are the link's rare
states as one word (S2W-2).

## 12. TL-2: a send is answered by one body and written by one

A send's one body judged the message, wrote it, handed the batch to the link and answered it, all in
one frame, which stood under the stream's write. The first form of the split (one body that wrote or
answered, told by a type which) kept two of everything a send reads: the band and the drop were read
in both bodies, the group's mark was set on the route in both, and a build that aggregates links
answered in the body that wrote. The send is now two bodies with one part each:

| body | what it does | what stands on its frame |
|---|---|---|
| `dispatch_network_message_in` | the deferral, the gate, the link chosen, the Control barrier; then the filled batch's hand-over and the answer | the link's own write |
| `push_message` | the conduit's lock, the room, the number and the frame (`TxRoute::push`) | the message's encoder, and nothing of the link |

Where the session's senders hold it across a send whole (`SessionRuntime::SENDS_UNDER_ONE_HOLD`), the
writing body has a frame of its own, gone before the batch leaves. Where each conduit has a lock of
its own, the batch leaves under that lock as it did, and the writing body lies in the answering one.
What a send does is unchanged.

| deleted | what stands for it |
|---|---|
| `Written` | the push's own answer (`Pushed`) |
| `SENDS_BEHIND`, `dispatch_whole`, `dispatch_behind` | the one body, in every form |
| the band and the drop read by the answer | the answering body's, handed on |
| the group's mark set twice on the route | `message_route` |
| the tail that told the link's writer in a session whose links have none | `SessionRuntime::LINKS_HEAR_STAGED` |

The split did not stand (section 14): the writing body's frame was as deep as the one it left, and the
two bodies cost every message 69 instructions.

## 13. TL-3, taken back (TL-3b): a put's decision is gone before its legs

Taken back: it deepened what it was to lower. Read on the machine at 7e78ed868962, one thread, default
settings (the deepest call of a session, bytes):

| scene, session | before | with the step |
|---|--:|--:|
| fan, 1 | 3,320 | 5,176 |
| main, 1 | 3,272 | 4,520 |
| second, 1 | 3,096 | 4,520 |
| pair, 2 | 3,720 | 4,520 |

`put_on_faces` stood at 1,120 bytes and came to 2,192, with `take_for_faces` 1,344 below it while a put
is decided or its plan kept. The take handed its record and the faces it reached back by value: the
answer's place and the places they were moved to both lie on the frame of the body that sends the
legs, and the take's own copy under them. The interval of a put of 8 bytes whose plan
stands reads 1,016 with the step as without it. The frame of 600 bytes it was built
on was a sum of slots on paper and was read on no image. A step that parts these bodies writes what
the take leaves into one place its caller lends, and is judged by frames read off the built images
before it is handed in.

What the step said follows.

The deepest put of a session with one thread goes to its faces through `Session::put_on_faces`,
which took the session, decided the put and sent its legs in one frame of 1,120 bytes. What lay in it
while the link was written, each size read by the compiler in a build of one thread with a place for
each face, reports, node lists and groups beside the links:

| what the frame held | bytes | who reads it once the session is let go of |
|---|---|---|
| the decision (`PutGoes`): the put's record 144, its reach 88 | 240 | the record alone |
| the faces it reached (`DroppedOn`) | 144 | every pass of the legs |
| the groups it reached | 144 | the groups' legs, where groups lie beside the links |
| the places a report is kept by | 136 | the legs of a put that states a report |
| the leg | 64 | every leg |
| the put as its group is sent it, the wait, the take's arguments and saved registers | the rest | the wait |

The take is a body of its own, `take_for_faces`, whose frame is gone before the first leg:

| body | what lies on its frame |
|---|---|
| `take_for_faces` | the decision, the reach, the answer of `decide_put`, what a plan is kept by |
| `put_on_faces` | what the take left (`LeftToSend`: the record, the key's name, the faces), the leg, the wait |
| `put_on_faces_told` | the places of a report, for a put that states one |

| deleted | what stands for it |
|---|---|
| the reach and the decision under the legs | `LeftToSend`, the record alone |
| the groups' places under the legs of a session whose groups are no leg of a face | `TakenTo::Groups` |
| a report's places under a put that states none | `put_on_faces_told` |
| a leg made in the take where each face has a place | `named_of`, which names the key alone |

What a put does is unchanged. The frame and the bytes go in row TL-3 once measured; the put's chain
stands at 3,160 bytes and is to stand below 2,984.

## 14. TL-4: a send in one body, its chain of fragments out of it

Section 12's split left 144 bytes under the link's write and put 448 under the message's encoder, and
the encoder is the deeper of the two wherever a put brings an encoding. What a message ran, d9's count
at 6223d1bba190 against 545bf673f81, one put of 8 bytes:

| body | before the split | after |
|---|--:|--:|
| `dispatch_network_message_in` | 294 | 128 |
| the writing body | - | 235 |
| both | 294 | 363 |

The 69 are what a second body costs and nothing the message needs:

| what is done twice | how |
|---|---|
| a frame entered and left | the six saved registers, the reservation, the call |
| the route made | the group's mark, the link, the session's transmit state |
| the message's band, channel and ride read | off the message, in each body |
| the answer | packed as the write returns, unpacked, and packed again once the batch left |

What lay on the writing body's frame, read off its code in the image of one thread and one link (320
bytes):

| slots | bytes | who reads them |
|---|--:|---|
| the chain of fragments: its plan, its span, its bounds, its own copy of the deadline | about 130 | a message that does not fit one frame |
| the answers of the two encoder calls | 48 | every message, one of them |
| the deadline | 32 | a message that waits for room |
| the route, the body, what the registers do not hold | the rest | every message |

So the chain is a body of its own, `PlaceState::chain`, with its plan and its bounds on its frame, and
the send is one body again. A chain kept for its sender is the same body, gone on with from what the
place keeps.

| deleted | what stands for it |
|---|---|
| `push_message_apart`, `SessionRuntime::SENDS_UNDER_ONE_HOLD`, `PushOn::behind` | the one body |
| `Pushed::Filled`, `TxRoute::send_filled`, `SendPlace::write_riding`, `filled`, `send_filled`, the place's `waits` | the batch sent where it is filled |
| `chain_from` beside `chain`, the deadline copied into each | `chain`, which spends the sender's own |

The step is judged by three numbers: what a message runs no more than before the split, the send's one
frame below 336 bytes, and no image larger. Frames read off the built images, in bytes with the
return address:

| image | a message, before | with the step | a chain of fragments, before | with the step |
|---|--:|--:|--:|--:|
| one thread, no std | 384 | 208 | 384 | 464 |
| default | 464 | 272 | 464 | 528 |

The images grew (row TL-4): 16 bytes in the one of one thread, 320 to 384 in the others. Read on the
default image, call site by call site, there are two causes:

- The send and its chain are 2,958 bytes in two bodies, where the two bodies before were 2,831: the
  chain lends, releases and refuses for itself.
- Each body that sends grew by 1 to 37 bytes, some 200 together, though it is written as it was. A
  session's handle is two pointers, its core and its link. While the send handed the handle on to its
  second body it took the handle's address; now it only reads the two pointers, so the compiler has
  every caller load both and pass them, and the callers of those callers too.

The second is paid by a handle of one pointer in a build whose session has one link, its core and its
link in one place, not by keeping the compiler from passing the two. What a message runs is not
measured yet.
