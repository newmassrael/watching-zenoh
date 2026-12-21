# One send place for every transport

Status: reference, 2026-12-13.

Built, read in main's code on 2026-12-13: D4a to D4d are on main. Of the slot calls the
links keep, `tx_slot_send` and `tx_slot_abort` go with the slots themselves
(`link-tx-ring.md` 4.2, step ltx-S5r). Written 2026-12-06 as design and record. Owner: the D4
lane (branch `d4-1206`). The steps below
were agreed with the coordinator by message and were not written down anywhere else. They were lost
twice, so this file now holds them: which steps landed, which wait on the branch, and what is out
of scope and why.

## 1. D4 and where D4a sits

D4 gives a unicast link and a multicast group one transmit structure. zenoh-pico has one:
`_z_transport_common_t` (`include/zenoh-pico/transport/transport.h`), holding `_wbuf`, `_sn_tx_*`,
`_mutex_tx` and `_transmitted`, which both its unicast and its multicast transports embed.

| step | what | state |
|---|---|---|
| D4a | one send place (`send_place::SendPlace`): batch bytes, conduit and channel numbers, a held datagram, written by links and groups alike; the driver seam is `offer` / `wait_room` | in, by the steps of section 2 |
| D4b | one sequence-number holder for links and groups | pulled into D4a as step 2c |
| D4c | one transmitted column (`transmitted::Transmitted`) in a link's transmit half and a group's transmit state, each tick ended by its one rule; a pico group gains its KeepAlive in a tick it sent nothing in (`lease.c` @ `if (ztm->_common._transmitted == false) {`), and its JOIN stays unconditional and marks the tick | landed with D4d, one item |
| D4d | what is left of `Core::join_group` once D2-2b is subtracted: the join's parameters held once, in its transmit state (`GroupTxCore::params`), which the session the join runs reads (`GroupRun::params`), as a link's session reads its own where its transmit half lies. D2-2b's, named and not written here: the carrier's place of the join (`GroupRow::place`'s two halves, the face-table place it takes) | landed with D4c, one item |

Rulings that bind every step:

- Each commit keeps the API image (`pico-api-coop-nostd`) at or below its merge base. The
  coordinator measures size and transmit Ir (cooperative and tokio).
- D4 does not wait on TR6. Charts come after D5 (U5-7 is TR6).
- `transport_tx::GroupTx` is deleted by T9 (`tokio-engine-exit.md`), not here. D4a only stops the
  cooperative engine and the MCU paths from using it.
- In lend-only and heap builds alike the cooperative engine has one body (`SendPlace`). The tokio
  slot path stays until T9.
- One send place is the pico contract. A `transport-qos` build holds one per conduit, as an array
  with the same body.

## 2. D4a's steps

| step | commit | subject | on main |
|---|---|---|---|
| D4a-1 | `92800158b6` | Name the group's send place a transport's (`group_send.rs` becomes `send_place.rs`) | yes |
| 2a | `0b882e39fa` | Write a send place's batch where it is lent (`BatchLend`; the group keeps `OwnBatch`) | yes |
| 2b | `576992da5c` | Let a send place's sender decide how a message rides (`push_riding`, `PlaceWire::frame_room`) | yes |
| 2c | `153d8c8de6` | Number a send place's frames from one SN holder (`TxNumbers`, D4b) | yes |
| 2d-1 | `87e28018e9`, `b9380cc8c4` | Lend a send place's batch through its wire; tell the lender what each batch opens (`BatchFor`) | yes |
| 2d-2 | `c4425cc42d` | Give a link's conduit a send place's wire and bytes (`LinkWire`, `LinkLend`) | yes |
| 2e-1 | `6aedd3581b` | Hold each conduit's frame numbers under its lock (`ConduitTxSn`) | yes |
| 2e-2 | `3895eaf12e`, `882f16d4d1`, `598b565855`, `7d7ad412ec` | Write a link's conduits through send places; the lend-only slot; no frame past the batch | yes |
| 2e-3 | `fe45512ad6` | Answer a conduit's push as its send place did (no outcome round trip for a group) | yes |
| fix | `3c241ce771` | Sum no lent frame in a build that sends no data | yes |
| 2f | `bbf5f34bb9` | Send a link's own messages by one door (the unframed transport messages, section 4) | yes |
| D4a-3 | section 6 | a stream link's held batch, the remaining drivers, a slot and its memory lent in one answer (section 5) | yes |

What 2e-2 settled, approved by the owner's delegate:

- A message past the negotiated batch, in a build that cuts no chain, is refused. A heap build
  answers `Codec(BufferOverflow)`. A lend-only build answers `LinkRefused(Oversize)` and counts it.
  The peer reads each frame into a buffer of the batch size the two ends settled on, so a larger
  frame is a wire it cannot take. zenoh-pico sends nothing of such a message. The citations sit on
  `PlaceWire::past_batch`.
- A chain's first fragment is written in the frame's slot.
- A lend-only frame meeting a slot shorter than it is refused `NoTxSlot`, not cut into a chain.
- A build with the heap but without `transport-tx-lend` copies each frame once more, into the
  place's own buffer. No image built today is that build (the tokio, cooperative and no-heap images all
  lend), so the copy is accepted. The note is in the module doc of `transport_tx/link_place.rs`.
- 2e-2 also tests the multilink conduit move against upstream zenoh's multilink: a transport's
  links share its priority queues.

## 3. The send paths and the send place

Production paths only; tests are left out. Line numbers are left out because they move.

| path | through a send place | where |
|---|---|---|
| unicast network messages (push, request, response, declarations, interest) | yes, the conduit's `SendPlace<LinkLend, ConduitTxSn>` | `TxRoute::push` / `TxRoute::write` |
| tokio group network messages | yes, the same `TxRoute` over the group's link | `transport_tx::GroupTx::send_within` |
| MCU and cooperative group network messages | yes, `SendPlace<OwnBatch<GroupBatch>>` | `group_drive::stage::push_encoded` |
| MCU and cooperative group JOIN and Close | yes, `SendPlace::send_unframed` | `group_drive::tx_state` |
| 1. lowlatency network messages | yes, the conduit's place, as a batch of their own | `TxRoute::write`, `SendPlace::push_lean` |
| 2. handshake: InitSyn, InitAck, OpenSyn, OpenAck | no | `send_init_syn`, `send_init_ack_with_cookie`, `send_open_syn`, `send_open_ack`; lend-only `send_init_lent`, `send_open_lent` |
| 3. replay of a held establishment answer | no | `resend_held_answer` |
| 4. Close | no, the link's last write | `write_close_on_this_link`, `send_link_close`, `close_and_take_down` |
| 5. KeepAlive | no | `send_keep_alive_apart` |
| 6. tokio group JOIN and Close | no | `multicast_pipeline::Link::enqueue_control` |

Rows 2 to 5 leave by `TxRoute::send_wire`, `send_wire_this_link`, `send_wire_urgent_this_link`
or `send_lent_on`, and from there by `TransportTx::emit_on_link`. Below that sit the link drivers
(`send_prioritized`, `send_framed`, `send_urgent`), which a send place writes through too.
Scouting is not a transport's send and is not in the table.

## 4. 2f

In scope (coordinator, 2026-12-06): rows 4, 5 and 6. A KeepAlive, the Closes and the tokio group's
JOIN and Close leave through one door. `send_wire_this_link` and `send_wire_urgent_this_link` are
deleted once nothing uses them.

The rule (coordinator, 2026-12-06): a link's message goes through the link's door, data goes
through the place. `SendPlace::send_unframed` flushes one conduit's place and offers on the
control conduit's reliable channel through that place's wire, which on a link routes by the
conduit (`select_link`). A link's transport messages take their own link instead. A KeepAlive is
urgent: it overtakes what the link holds, and it takes no conduit lock, so it never waits behind a
sender that holds its conduit while it waits for room. The peer's lease judges it. A Close queues
at Background. Only `send_keep_alive` and `close_and_take_down` drain the open batches first.

So the door is `TxRoute::send_unframed(datagram, Unframed)`. It always takes its own link. It
drains the conduits through their places' `flush` only when asked, and takes a conduit lock only
to drain. The tokio group's JOIN and Close use it through `GroupTx`, after the advertise that
reads the numbers. Behaviour stays the same. If the counts or the compression of
`emit_on_link` differ from `Link::enqueue_control`'s `count_control`, the difference is
reported, because it may be a defect, and is not hidden behind a field of `Unframed`.
`SendPlace::send_unframed` stays the MCU and cooperative group's door, where the socket is the
group's one link.

Out of scope:

- Row 1 was out of scope here, and moved in D4a-3: handed to the link to wait in its one place
  for a waiting frame, a lowlatency message was lost when that place was taken. The conduit's
  place now writes it as a batch of its own, which no frame wraps, nothing joins and no number
  is taken for, waits for room as a frame does and is kept where the link cannot begin it yet.
  Upstream's lean link writes each message whole and waits for the write
  (`io/zenoh-transport/src/unicast/lowlatency/link.rs` @ `pub(crate) async fn send_with_link(`).
- Rows 2 and 3. A lend-only build already writes each in one lent slot, and a heap build in one
  vector, so a move gains little.
## 5. D4a-3 and what lies outside D4a

- D4a-3, the next step after 2f lands, is what the 2b to 2f plan first called 2f: a stream link's
  held batch (`owes_held`), the remaining drivers (lwIP, Zephyr, serial), and deleting
  `tx_slot_*` on the cooperative path.
- `transport_tx::GroupTx` is deleted by T9.
- `wz-session-core --no-default-features --features storage-profile,session-unicast,codec-response-final`
  does not compile. No lane selects that form (every no-heap unicast lane form adds
  `session-slot`), so it is a dead form, recorded as a debt and not as a red of this lane.

## 6. D4a-3 steps

| step | what | state |
|---|---|---|
| 3a | `9e385268b9`: a link lends a slot and its memory in one answer (`tx_lend`, `TxLent`) | in |
| 3b | a stream link owes one frame; a batch it cannot begin is kept by its send place (from `855929f153`) | in |
| 3b2 | a link owes its rest in its own place; `TX_POOL_SLOTS` counts the spare slots (`cfecd6c85d`) | in |
| 3c | lwIP's and Zephyr's streams write what the stack takes now; serial already did (`780720bfa9` for lwIP) | in |
| 3d | a cooperative driver lends by `tx_lend` alone (`34e5566cf3`); the trait's `tx_slot_acquire` and `tx_slot_storage` stay for T9, `tx_slot_send` and `tx_slot_abort` until ltx-S5r | in |

### 3b, as agreed with the coordinator

- A stream link seals a frame where it lies: it writes the length into the headroom and, for a
  WebSocket, masks the batch in place. Once a byte of a frame has left, only the link knows the
  rest, so the link keeps that one frame (`Owed`: slot, from, end) and writes its rest without
  a conduit lock. The ring of owed frames (`OwedQueue`) is gone.
- A frame is begun only when nothing is owed before it. Otherwise
  `BoxedLinkDriver::tx_offer` answers `None`: nothing of the frame is sealed or read, and the
  slot is still the sender's. The default `tx_offer` begins every frame, so a datagram link
  or a link with a queue is unchanged.
- A link's send place offers its batch through `tx_offer`. On `None`, `LinkLend` takes the
  slot back and records it on the link for the conduit again. The place keeps the batch
  (`held`; the cfg `wz_place_keeps` is a group's place or a lending link place). A message
  behind a kept batch finds no room, and its sender waits with nothing held, as it does for a
  frame's room.
- The lend-only build, the pico preset's, keeps nothing (`wz_link_keeps` is off there), as
  zenoh-pico keeps no batch its link did not take: its sender writes the batch under the
  transmit lock until the stream took all of it, a stream that takes less fails the send
  (`src/link/link.c` @ `if (link_is_streamed && wb != n) {`), and a message that may not be
  dropped waits for that lock (`src/transport/common/tx.c` @
  `ret = _z_transport_tx_mutex_lock(ztc, cong_ctrl == Z_CONGESTION_CONTROL_BLOCK);`). There a
  batch is handed to the link to wait behind the owed frame (`waiting`), and a sender asks the
  link's room before it writes: a message that may not be dropped has room only while that cell
  is free, and waits for the link otherwise. A batch handed over with no room asked first (a
  window's flush, the drain before a KeepAlive) that finds the cell taken waits in the link for
  the stream to take what is before it (`StreamFlow::begin`), as pico's sender waits under its
  lock; it is not dropped. A KeepAlive behind an owed or waiting frame is answered sent. pico reads
  its peer on a task of its own while it waits; a cooperative link is not read then, so two ends
  that fill each other's stream would wait for each other for good. The wait is bounded by the
  session's lease (`BoxedLinkDriver::set_lease`, stated at establishment): a lease with no byte
  taken ends the link as lost (`Timeout`), as upstream's link ends when its lease runs out, and
  every byte taken starts it again. The frame lets go of the link's send half for each wait, so
  no send or read of the link on another thread spins for the half meanwhile; the stack's own
  wait for room is what wakes the frame, and the bytes the stream took, counted under the half
  (`TxHold::took`), are its progress, whichever thread wrote them.
- The drive offers the kept batches: `SessionLinkActions::offer_kept` walks the conduits in
  ascending band under a try of each lock, and only while the transport's `kept` mark is up. A
  pump step calls it after the link's service (`session_drive`), and so does every
  `FaceWire::write_owed_now` (the C engine's wait for room). A link's `owes_write` now means
  that the link owes the rest of its one frame.
- A Close is always the link's last write. The session first sends the batches open in the
  conduits no sender holds, then hands the link the Close's two bytes
  (`BoxedLinkDriver::tx_last`). Every profile takes that path, the lend-only one included: the
  bytes are encoded on the stack, and no slot is asked for them. A stream link keeps them in a
  cell of their own (`last`) and writes them behind the frame it owes, the frame waiting in
  `waiting`, and every batch a send place keeps for it. A refused `tx_offer` raises
  `hold_last`; `TxRoute::offer_kept` lowers it (`BoxedLinkDriver::tx_kept_none`) once its
  walk leaves no batch kept, and only then is the Close begun, in the slot the frames before it
  gave back. A link has one Close to write, so a second one is answered sent. The default
  `tx_last` queues the bytes at `Priority::Background`, or overtakes the queue for a link taken
  down at once: a link that writes each frame whole has nothing of its own to finish first.
- Upstream's order is the same. Its Close is pushed into the Background queue
  (`io/zenoh-transport/src/unicast/universal/transport.rs` @
  `p.push_transport_message(msg, Priority::Background);`), and its transmit task pulls the most
  urgent priority that has a batch pending first
  (`io/zenoh-transport/src/common/pipeline.rs` @
  `while let Some(prio) = self.status.get_pending() {`, the lowest set bit of the pending mask,
  `fn get_pending` at `:843`). So the Close leaves behind every batch staged before it,
  including the batches of more urgent priorities.
- One difference is kept on purpose. Upstream writes no Close on a link it takes down as
  unresponsive (`io/zenoh-transport/src/unicast/universal/tx.rs` @
  `// Do not enqueue a Close frame on an unresponsive pipeline:`), because the push could wait for
  a batch without end. wz never waits for room to keep its Close (the bytes sit in their own
  cell), so it writes the Close there too, and the peer is told why.
- A handshake message waits sealed in one cell of the link behind the owed frame (`waiting`).
  One cell is enough: a handshake sends one message at a time. A KeepAlive behind a frame the
  link owes or holds in that cell is answered sent and not written, and gives its slot back,
  because that frame speaks the line once written: upstream resets its tracker after every batch
  (`link.rs:337`, `keep_alive_tracker.reset();`), and zenoh-pico sends no KeepAlive in a period
  it transmitted in (`src/transport/unicast/lease.c`, `if (!ztu->_common._transmitted) {`). So
  the cell stays free for a frame that has something to say. A KeepAlive with nothing owed
  before it is written at once, as upstream's tx task writes one between batches, outside the
  pipeline, at the control priority (`io/zenoh-transport/src/unicast/universal/link.rs` @
  `_ = keep_alive_tracker.wait_if(write_priority.unwrap_or(Priority::Control) == Priority::Control) => {`).
- A message that must not be dropped is answered room behind an owed frame only while the cell is
  free, unless its session keeps it in its place (`link::SESSION_KEEPS_REFUSED`).
- Left open:
  - A build without `transport-tx-lend` hands every batch over as bytes, so its batches wait in the
    cell too. A batch behind a full cell is lost there. No form built today is that build.
- A link taken down at once (`close_and_take_down`) gets its Close through the same last
  write in every profile, the lend-only one included. Upstream's close pushes a Close on every
  link (`io/zenoh-transport/src/unicast/universal/transport.rs` @
  `async fn close(&self, reason: u8) -> ZResult<()> {`); the unresponsive case
  is the difference above.
- When the link closes (`carry_link_intents`, `LinkIntent::Close`), the batches the places
  still keep are offered to it once more before `close_blocking`, ahead of its Close. Upstream's
  transmit task, cancelled, drains its pipeline and writes every batch left
  (`io/zenoh-transport/src/unicast/universal/link.rs` @
  `// Drain the transmission pipeline and write remaining bytes on the wire`), each within the keep-alive
  period. The coop link writes what its stream takes without waiting, as it writes what it owes
  at close; a batch the stream does not take is lost, as upstream's is on its flush timeout.

### 3b2, as agreed with the coordinator

Superseded by LK2-U (`docs/design/link-tx-ring.md`): each link writes from a ring of its own, and
the pool of spare slots, its limit `TX_POOL_SLOTS`, the places and the reserve slots are gone.

- A listening session's outbound pool is a place for each link, its own slot, and spare slots
  the links borrow: `TX_POOL_SLOTS` of them and no more than the links. So the pool is
  links + min(`TX_POOL_SLOTS`, links). The place is claimed as the link opens (a session with no
  place left refuses the link), and only the frames its peer waits on take it
  (`TxRegion::reserved_for`), as before.
- A frame the stream took in part moves its rest into the link's place and gives the spare slot
  back (`TxRegion::settle`, called by `write_owed`). While the place is out the link borrows
  none (`TxRegion::claim`, `claimable`), so a peer that reads slowly holds one place of its own
  and no spare slot: the other links send through the pool, and there is no head-of-line block
  between links. Where the place is out when the frame is cut (a frame its peer waits on is
  being written), the rest stays in the borrowed slot until it is written.
- On use each link holds two slots of its own under a count of no bytes; `settle` moves the rest
  into the second, and the count is given back the same way.
- The arena is unchanged: the places and the spare slots were laid out before this step, so the
  bytes are the same before and after. For a batch B and L links, the outbound rows are
  span(T) + span(T B) + span(L) + span(L B), T = min(`TX_POOL_SLOTS`, L), each span rounded up
  to 16. At B = 2048 and `TX_POOL_SLOTS` = 4 (pico preset 2):

| links | spare slots | outbound bytes, before | after | pico preset, before | after |
|---:|---:|---:|---:|---:|---:|
| 1 | 1 | 4,128 | 4,128 | 4,128 | 4,128 |
| 4 | 4 (2) | 16,416 | 16,416 | 12,320 | 12,320 |
| 8 | 4 (2) | 24,608 | 24,608 | 20,512 | 20,512 |

- Unchanged: `OWING_WAITS` (min of `TX_POOL_SLOTS` and the faces), the `tx_slots` array, the
  pico preset's value 2, and `hold_remainder` / `hold_remainder_within`. More links may owe
  than `OWING_WAITS` holds now; the drive waits on the first, and the write after the wait looks
  at every link.

### 3c, as agreed with the coordinator

- Every stack's stream link is `StreamFlow` (3b); what differed was the stack's write and its
  wait for room. Zephyr's write looped a blocking `send` until every byte was taken, and its
  waits answered room unasked. lwIP's write polled lwIP for up to five seconds for the send
  buffer. A write that waits stops the thread's reads and its other links, and two ends that
  fill each other's stream wait on each other.
- Zephyr: a write asks `poll` for `POLLOUT` and sends with `MSG_DONTWAIT`, taking what the
  stack takes now (`errno` is out of the FFI's reach, so room is asked first, as a read's bytes
  are). `wait_writable`, `ZephyrWaits::wait_room` and a wait entry that asks for room poll for
  `POLLOUT`.
- lwIP: `LwipTcpSocket::send_some` queues what one `tcp_write` takes now
  (`wz_lwip_tcp_write_room`: the send buffer, none while the segment queue is full, held to a
  segment per place left in it); `ERR_MEM` queues nothing and is `0`. `wait_writable` polls
  lwIP on the port's clock. The five-second bound is gone: a peer that never reads ends the link
  at the session's lease (`LostCause::Timeout`), shown by a test.
- Serial: the line's write never waited and its wait for room polls the line; unchanged.
- lwIP's memory: `wz_lwip_tcp_write_room` is none while lwIP's segment pool is out (a port
  that takes segments from the heap never is), and an `ERR_MEM` stands
  (`LwipTcpSocket::refusal_stands`, room none) until an acknowledgement of the connection's
  (lwIP's `sent` callback) or a tick of lwIP's TCP timer, so `wait_writable` pumps lwIP
  until then and a write is tried once a tick at most; shown by a test that refuses every
  write for three ticks and then writes to the end.

### 3d, as agreed with the coordinator

- A cooperative driver lends a slot and its memory in one answer, `tx_lend`, and nothing else:
  the drivers did since 3a, and now the test drivers and fixtures do too (the stream link's
  tests, `ip_stack`'s, `wz-session-mcu`'s `MemoryEnd`, `wz-capi-coop`'s `SimEnd`, the
  slot session's fuzz end, `wz-session-lwip`'s wrappers), and the stream link's test-only
  `tx_slot_acquire` and `tx_slot_storage` are gone.
- The trait's `tx_slot_acquire`, `tx_slot_storage` and the default `tx_lend` made of them stay
  for the tokio engine's drivers; `tx_slot_send`, `tx_slot_abort`, `tx_slot_spare` and
  `tx_slot_claimable` keep their names, as `TxLease` and the send places ask them for both
  engines. T9 deletes or renames each (`tokio-engine-exit.md`, the link driver's slot seam).
  Gating them to tokio builds is not used: cargo unifies features, so such a gate holds nothing.
- A lend-only session counts a `NoTxSlot` its link answers as its refusal, as it counts its
  own: since 3b a Close is handed over as bytes (`tx_last`), and a datagram link that finds its
  slots out says so only in its answer. `tx_allocations`' refusal test shows it.

### The depth of a place

A send place holds one batch at a time, either open or kept: `send_place::PLACE_BATCHES` is 1,
asserted. zenoh-pico has one write buffer, so 1 is the pico preset's contract and the no-heap
client's.

Upstream zenoh at the pinned version holds a queue of batches per priority. Each priority's
refill ring is filled with `num` batches (`io/zenoh-transport/src/common/pipeline.rs` @
`for _ in 0..*num {`, with `RBLEN = QueueSizeConf::MAX`). `num` is the configured
queue size: 2 for every priority by default, at least 1 and at most 16
(`commons/zenoh-config/src/defaults.rs` @ `impl Default for QueueSizeConf {`, and
`QueueSizeConf::MIN` / `MAX`). A host preset that keeps that contract needs a depth of N per
conduit. What a depth of N needs, not done here:

- `PlaceState` holds a ring of N batches (claim, length, head) and offers the kept ones oldest
  first, the open one last.
- `LinkLend` holds N open slots, and the link records N slots per conduit
  (`LinkTx::batch_slots` records one now).
- A link's slots are conduits times N plus one, which sizes 3b2's pool.
- `offer_kept` offers each place's ring oldest first.
- The depth is a constant the preset chooses: 1 for pico and the no-heap client, upstream's
  per-priority sizes for a host preset. It replaces the assertion on `PLACE_BATCHES`.

The tokio runtime keeps its own writer queue until T9, so no host preset reaches a send place's
depth before then.
