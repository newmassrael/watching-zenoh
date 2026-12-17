# The link's send as one ring per link (LK2-U)

Status: design, 2026-12-07. Replaces LK2 of `edge-parity-2.md` section 3.4 and the owed-queue reading
recorded there. Asked of the links lane as the long-term structure, cost not weighed.

## 1. What is wrong with the send today

The session encodes each frame into a slot its link lends (ARCHITECTURE section 9.1;
`BoxedLinkDriver::tx_lend`, `tx_slot_acquire`, `_storage`, `_send`, `_abort`, `_spare`, `_claimable`,
`tx_reserve` at `crates/wz-session-core/src/link.rs` 1420-1502). It may hold one slot per conduit for
an open batch across calls, and one more for the frame that leaves meanwhile (`SESSION_TX_SLOTS`,
`link.rs` 1555-1574). So a link must keep a book of what it lent (`SlotBook`, `TxRegion` and its four
forms of bytes, `PoolClaim`, the reserved slot: `crates/wz-session-core/src/link/records.rs`), and
a stream link must owe its socket every slot it was handed and could not write, in order
(`OwedQueue`, `crates/wz-runtime-coop/src/stream_link.rs` 1344-1448, written by `write_owed`
2375-2426). A slot already lent cannot be refused at its send without loss: the frame in it was numbered
when it opened (`SendPlace::push_within`, `crates/wz-session-core/src/send_place.rs` 1647-1672) and
its messages were answered `Pushed`. The twin's links spend 4,555 B on these bodies (explain of
2026-12-07 at origin/main 8e0b3c7fac, function bytes of the links job).

zenoh-pico has none of it: one write buffer per transport, the frame numbered as it opens
(`vendor/zenoh-pico/src/transport/common/tx.c` @ `sn = _z_transport_tx_get_sn(ztc, reliability);`),
and the buffer written whole by a write that blocks under the transmit lock and fails the transport
on a short stream write (`vendor/zenoh-pico/src/link/link.c` @ `if (link_is_streamed && wb != n) {`).
wz keeps the rule that nothing waits under the session's lock, so it cannot take pico's blocking
write.

## 2. The invariant

**No byte the session has accepted can be refused later.** A message is accepted (answered `Pushed`)
only into memory already reserved for it, and the step that hands the batch to the link (the commit)
cannot fail. Every refusal then happens before acceptance, as `WouldBlock` / `Congested`, where nothing
was numbered and nothing was written.

A note on numbering at commit. Minting the frame's number when the batch is committed instead of when
the frame opens does not by itself make a refusal harmless: a refused batch still loses messages that
were answered `Pushed`, and on the reliable channel a silent loss is worse than a number gap, which the
peer at least sees. With the invariant above the commit cannot be refused, and the number may be minted
where the frame opens inside reserved memory, as zenoh-pico does. The frame header is therefore written
as today (`begin_frame` at the frame's open); no reserved header room or late patch is needed.

## 3. The structure

1. **One transmit ring per link**, of the session's memory (the arena on the no-heap profile, one ring
   for each link the session may hold, claimed as the link opens: `TransportRows::links_from` in
   `crates/wz-capi-coop/src/arena.rs`). The ring keeps a table of records beside its bytes
   (`TxRing`, `crates/wz-session-core/src/tx_ring.rs`; at most `RING_RECORDS` =
   `SESSION_TX_SLOTS` + 1), each record one contiguous reservation, wrapping to the front when the end
   is short. A record holds `[the link's headroom][batch]`; the ring stores no length of its own: a
   stream link's headroom is zenoh's `u16 LE` length, written by its seal, and a datagram link's
   headroom is empty.
2. **Reserve, write, publish.** A batch opens by reserving the longest frame at the ring's write cursor;
   the frame is numbered and written there in place (zero copy, as section 9.1 asks); messages join it;
   the publish writes the link's seal (the stream length, a ws mask, a serial frame's code), shrinks the
   record to what was written, and marks it published. The publish has no failure path. One that holds
   nothing is aborted, giving the reservation back.
3. **Records leave in the order they were reserved.** The session may hold several reservations at once
   (an open batch for each conduit and the frame that leaves meanwhile, `SESSION_TX_SLOTS`); a stream
   writes the published records from the oldest, and a record still reserved at the front holds those
   behind it, so frames leave whole, in the order the session opened them, whichever conduit each is of.
   A datagram link sends each record as it is published, out of the ring's turn (the socket takes the
   datagram whole and at once), and its bytes come back once the records before it are gone. A
   KeepAlive published behind another record is answered sent and let go: that record speaks the line
   once written. A Close is published behind every record before it; a ring that has no room for its
   two bytes, once what is published was written as far as the stream takes it, writes none, as
   upstream writes no Close on an unresponsive pipeline
   (`io/zenoh-transport/src/unicast/universal/tx.rs` @
   `// Do not enqueue a Close frame on an unresponsive pipeline:`).
4. **The link is "ring to socket", one body.** `flush(reader)`: write the published bytes from the read
   cursor as far as the socket takes them without waiting; a short stream write advances the cursor and
   the rest is the ring's one tail. A datagram link sends one record per call. The driver flushes on its
   own steps (the pump's service, the writable wait) and after each commit; the session never waits.
   The ring follows the send place (`docs/design/d4a-one-send-place.md` section 1): one place, so one
   ring, per transport where the build carries one conduit, zenoh-pico's form; one place and one ring
   per conduit where `transport-qos` holds a place per conduit, as upstream zenoh holds one queue per
   priority (`io/zenoh-transport/src/common/pipeline.rs` @ `// Each priority queue has its own Mutex`).
   A ring has one reservation, so two places never share one; the link takes the rings in ascending
   priority, as the conduits drain today. The place numbers its frames from whatever holder D4a gives
   it (`TxNumbers`); the ring does not number.
5. **Full is `WouldBlock`.** A reservation the ring has no room for is answered before anything is
   numbered: a droppable message is dropped as congested, a blocking one waits outside every lock of the
   session for the writable signal, as `wait_for_room` does today. A ring the stream owes nothing is
   held only by the reservations the session holds, which its own sends settle (a message joins its open
   batch, or the batch is published and its room reserved again, as zenoh-pico appends to its one write
   buffer or flushes it first), so it answers room.
6. **One contract for every engine.** The reader side is a span API, `take_published(|span| written)`
   (the contiguous published bytes, and how many of them the wire took), or `take_record` for a
   datagram link; one writer and one reader share the ring, on one thread or two: the coop links write it to their sockets; the tokio
   pipelines' writer tasks drain it in place of their queues of lent slots; lwIP, whose link copies each
   datagram into a pbuf by `sendto` today (`crates/wz-session-lwip/src/datagram.rs` 24), sends the span
   and may later hand it as a referenced pbuf for a send with no copy.

As built for S3 and S4 (coordinator, 2026-12-07: the records table, publish in reservation order, a
datagram sent at once, no length of the ring's own): `k` is `LINK_TX_SLOTS` = 1 batch per link on the
pico ABI's arena, zenoh-pico's one write buffer per transport, and at least `SESSION_TX_SLOTS` batches for
a link of the heap (`TxRegion::for_link`). The shared pool of transmit slots is gone with its limit
`TX_POOL_SLOTS` (a public break of the pico ABI, `docs/abi/pending/link-transmit-ring.toml`), and with it
the links' places and reserve slots: a link fills its own ring and none of another link's.

Deleted at the end: the trait's `tx_lend` and `tx_slot_*` entries and `tx_reserve`; `TxLease`,
`OpenSlot` and the lend records of `transport_tx` (`batch_slots`, `LinkLend`'s slot paths,
`transport_tx/link_place.rs` 669-850); in the coop runtime `SlotBook`, `TxRegion`'s transmit forms,
`PoolClaim`'s transmit use, `OwedQueue`, `copied_send` (`link_storage.rs` 570-640) and the per-flow
`tx_slot_*` and `wait_for_room_lent`; the tokio pipelines' slot queues.

## 4. Steps

Each step lands on its own, its tests green, the shipped send unchanged until the step that switches it.
No landing may grow the pico or Windows release library, so S3 lands together with S4 on one branch.
S3 keeps the session's lend contract (coordinator, 2026-12-07): the link holds its ring, and its lend is the
ring's reservation, so the change is the cooperative links' alone and the session core is not touched
until S5 renames the contract and deletes the slot lend, once T9 has removed its last other user. Nothing here touches the pico C ABI's public surface (its symbols,
headers, error codes and struct layouts): the ring is the session's and the links' inside. The ring is laid
when the session opens, in the memory the open reserves, so nothing is allocated after the open.

| step | what | crates | red tests (the line whose change turns each red) | verdicts |
|---|---|---|---|---|
| S1 | `TxRing`: the bipartite ring, reserve / abort / commit, one writer and one reader on one thread or two, reader `take_published` / `take_record` | wz-session-core | a reservation past the free bytes is refused and changes nothing; a wrap reserves at the front only when the end is short and the front is free; a partial `consume` leaves the tail first in `published`; a commit of zero bytes publishes nothing; the record length is the batch's | unit tests; not linked by any image, size 0 |
| S2 | the send place over the ring (`RingBatch`, a `BatchLend`): the open batch is the ring's reservation, a frame of another conduit commits it first, full answers before numbering | wz-session-core | `next_sn` is unchanged by a push the ring had no room for (red if the number is minted before the reservation); a driver that takes no byte leaves the batch owed and the next push `Congested`, never refused after `Pushed`; two conduits leave in commit order | session tests with a test driver; the selector off in every shipped build |
| S3 | each cooperative link holds one ring of `SESSION_TX_SLOTS` batches, laid in the link's transmit memory of the arena (today's slots' bytes, so no more RAM); the session's lend contract is kept as it is and means the ring: `tx_lend` reserves, `tx_slot_send` and `tx_offer` commit and flush (never `None`, never refused), `tx_slot_abort` aborts; stream, datagram, ws and serial write the ring to their wires on their own steps, a stream's short write leaving the ring's one tail | wz-runtime-coop, wz-capi-coop | a commit of a reserved batch is always taken (red if `tx_offer` answers `None` or a refusal); a short write keeps one tail and writes it before the next record (red if the next record is written first); a datagram send writes the batch without the ring's length; a reservation behind an owed tail is answered from the ring's room (`SESSION_TX_SLOTS` batches) | twin and client explain (links, session, heap jobs) at a net decrease; RAM per link at or below today's `SESSION_TX_SLOTS` slots; opprofile of the send (`docs/size/win-budget/ir-send-query.md` section 1) at or below the base; wz-capi-pico named tests and the C examples |
| S4 | delete the cooperative lend that the ring replaces: `SlotBook`, `TxRegion`'s transmit forms, `PoolClaim`'s transmit use, `Owed` / `waiting` / `last`, `OwedQueue`, `copied_send`, the flows' slot bookkeeping; lands with S3 on one branch | wz-runtime-coop, wz-capi-coop | the tests of the deleted bodies go with them; the S3 tests stay | twin links job read against 4,555 B of send bodies |
| S5 | the session's contract named for what it is and the slot lend deleted: `tx_lend` / `tx_slot_send` / `tx_slot_abort` become `tx_reserve` / `tx_commit` / `tx_abort`; `TxLease`, `OpenSlot` and the lend records of `transport_tx` go; the send places write through `RingBatch` over the link's ring, reaching its bytes through the wire for each call (`BatchLend::bytes_on`), so no lender keeps an address of them; the `transport-tx-lend` / `tx-lend-only` selector's sites (about 470 in wz-session-core) are folded into the one ring path; lwIP on the ring. Decided, not optional. Its precondition is T9 (`docs/design/tokio-engine-exit.md`): the tokio engine's slot-lending drivers are the last users of the slot contract | wz-session-core, wz-session-lwip, wz-runtime-coop | the session tests over a ring driver (the S2 tests carried to the link place); the lwIP send test over a span | twin explain at or below S4's; the lanes' own gates |

### 4.1 S5 and the one record (2026-12-11)

The register's `ltx-S5` and `rem-P3` are one lane's, the cooperative side first. The tokio engine's
deletion (`tokio-T9`, a step of the register) and S5 split the slot contract: T9 deletes
`tx_slot_acquire`, `tx_slot_storage` and the provided `tx_lend` (`TxLent::of`), whose only
drivers are tokio's. `tx_reserve` is another thing and stays: the slot a link keeps back for the
frames its peer waits on (`link.rs`), which a session sets around a query's `Final`. S5a to S5c
wait for nothing; S5d and S5e follow T9 and are the register's `ltx-S5r`, whose `after` names it.

The client's send, read off the symbols of the image without std (2026-12-11, 224,288 B): the send
place 6,300 B (`TxRoute::write` 2,814, `PlaceState::chain_from` 1,642, `TxRoute::send_lent_on` 602,
`LinkLend::lend` 413, `send_batch` 265, `emit_on_link` 167, `room_lent` 162), the ring 3,600
(`TxRing::hand_through` 758 and the book's own bodies), the two links' hand over 2,400. zenoh-pico's
is one write buffer, one lock and a loop.

The book costs what it does for records the client never holds: `LINK_TX_SLOTS` is one batch, a
session of one conduit settles its open batch before it opens another, and every frame is lent the
whole of the ring. The one form that can hold a second record is a control frame of a few bytes
behind a tail the stream owes, which section 3.3 already lets a full ring refuse: the tail speaks the
line for a KeepAlive, and a Close is not written to a stream that takes nothing.

| sub-step | change | red test first |
|---|---|---|
| S5a | the ring of a build whose links hold one batch and whose session sends on one conduit (`wz_one_record`: lend-only, no QoS conduits, no pipeline, no slot) keeps one record and no book: free, the writer's, or the reader's with its part taken; replaced by the one book of any number of records (above) | `tx_ring::book`: the record is reserved again only once the reader took the whole of it (red if `place` answers while it is held, or a part taken gives it back) |
| S5b, S5c | replaced by section 4.2: the send place rewritten over the one record, the in-place wait its R5 | |
| S5d | `tx_lend` / `tx_slot_send` / `tx_slot_abort` and the grants deleted, the ring's contract (`ring_reserve` / `ring_commit` / `ring_abort`, section 4.2) the one each link answers (`tx_reserve` is another thing, a slot kept back for a conduit, `link.rs`), after `tokio-T9` | none: a deletion; the ring tests carry over |
| S5e | the `transport-tx-lend` / `tx-lend-only` selector's sites folded into the one ring path, the selector's features deleted, lwIP on the ring, after `tokio-T9` | a build that names the old features is refused by Cargo; the lwIP send over a span (red if the span is copied into a lent slot) |

One book serves a ring of any number of records (2026-12-16), so the build of one batch keeps no book
of its own and `wz_one_record` is `wz_ring_of_batches`. A record names its own turn, its bytes are
those left to take (`at .. end`), and its state says whose it is, the reader that takes of it
included; the book holds nothing beside its records. So a record gone frees its place at once and
nothing is settled, a part taken moves where the record starts, a reader needs no flag beside the
book, and every end of a hold on a record is one change (`Book::leave`). A reservation is itself the
writer's hold on its bytes, so they are reached without asking the book. Whether a frame leads is told
to its seal in the take that finds it (`TxRing::hand_through`), where a link leaves out a KeepAlive
behind another frame.

A window's put that its open frame has no room for is sent by the full push, and not by the one-step
put opening the next frame itself: that second opening was tried and folded (2026-12-16), because the
frame it opens is `push_within`'s own, reached by a body and a writer of its own that no image had, so
the release's library grew by about 860 bytes (`PlaceState::open_next`, the branch of
`LinkLeg::in_one_step`, the step's `write_wire`) and nothing of the full push went with them.

### 4.2 The send place on the link's one record (2026-12-11)

zenoh-pico's send is one write buffer per transport under one lock (`vendor/zenoh-pico/src/transport/common/tx.c` @ `ret = _z_transport_tx_mutex_lock(ztc, cong_ctrl == Z_CONGESTION_CONTROL_BLOCK);`):
a message is written behind the open frame, the batch is sent and the message written again where it
does not fit, and a message past the batch is sent as fragments, each written into the buffer and sent
before the next. wz's place does the same work over a lender, a wire, a lent slot with its raw lease and
the records by which a lent slot finds its link again: the 8.3 KB of send bodies read off the client's
image in section 4.1 against pico's few hundred bytes. The large gap is a structure, so the structure is
replaced and not dieted (owner, "큰 격차는 구조 교체").

The place of a build of one record (`wz_one_record`, which also leaves out `transport-multilink` from
R2 on, so a conduit's link is the session's own for the session's life) keeps the open frame's head,
the batch's length and its message count, and nothing of the bytes: the batch is the link's one record,
reserved with its room (`ring_reserve`), written where it lies (`RingRecord::bytes_mut`), handed over
(`ring_commit`) or given back (`ring_abort`). What wz keeps that pico does
not: no heap (a chain's fragments are encoded again window by window, `FragmentBody::Encoded`, where pico
copies the message into a growing buffer), each message's deadline (`PushDeadline`: the drop and close
waits, the no-progress window), no wait inside a callback, no wait under a lock another thread waits on,
and no copy of a frame between the encoder and the link.

| step | change | crates | red test first |
|---|---|---|---|
| R1 | the ring's contract on `BoxedLinkDriver`: `ring_reserve`, `ring_write`, `ring_commit`, `ring_abort`, and `RingRecord`; defaults over the slot lend, so every driver answers it | wz-session-core | a record is written past the link's headroom and handed over from it (red if a write measures from the slot's first byte or starts past the record); a link with no room reserves nothing and keeps no slot |
| R2 | the place's batch in the link's ring record (`RingLend`, cfg `wz_ring_place`: one record, every conduit on the binding's one link): reserved with the frame's room (`ring_reserve`, no wait where the sender holds the room), recorded on the link at the conduit's index, written where it lies (the lender's bytes are the record's, `RingRecord::bytes_mut`), committed through the emit seam (`LentFrame`, `ring_commit`); the place's one body unchanged, so push, join, overflow, chain and settle are its, and no second copy of it is made for the ring. A frame outside a window is claimed as a batch is (`wz_whole_frames` is off in that form): a record is recorded on its link with one store, so the one-call send of a frame (`BatchLend::send_whole`) would only be a second way to send. R1's `ring_write` goes: a write handed to the link through a closure made each write site a closure and its vtable shim, +1.8 to +2.1 KB on the api and pdef images, for a driver that does not exist | wz-session-core | a batch is written in its record past the link's headroom and committed from it; a link with no room keeps no record; a batch whose link let go of its record is lost (`bundle_tests::ring_lend`); a frame claimed in what its link reserves and a short batch refused (`bundle_tests::ring_lend`) |
| R3 | folded into S5r: the cooperative links already lend from their ring and hand over where the frame lies (`lend_in`, `hand_over`), and the defaults of the contract reach them through a concrete driver, so answering it apart moves no byte of an image until the slot lend is deleted | wz-runtime-coop | none apart |
| R4 | the lent writes of transport messages (`send_lent_on`: the handshake's messages) through the ring in that form: reserved with no room asked, written in the record where it lies, committed through the emit seam (`RingFrame`); `TxLease` and `lease_on` out of that form's image | wz-session-core | a lent transport message is written in its record past the link's headroom and committed, one its writer refuses gives the record back (`bundle_tests::ring_lend`); the lend-only handshake tests carried over (`lent_handshake`) |
| R5 | where one thread runs one link, `ring_reserve` waits in place up to the message's deadline (the link's `write_owed` and `wait_writable`), the engine sends as `RoomAsk::Waits`, and the kept chain (`KeptChain`, `message_digest`) goes behind a session-core feature (`tx-kept-chain`) the engine's `threads`, `listen`, `group` and `app-transport` turn on, the program's own transport being a sender that comes back; the put no longer lets go of its face's place to wait and comes back to send again, which is S3-4 (docs/size/steps/s2-s3-declare-and-put.md, section 4.3) whole; the lease bound and the callback's no-wait move to the session's deadline and `RoomAsk::Tries` | wz-session-core, wz-runtime-coop, wz-capi-coop | a chain goes on within its wait once its link has room (`tests::tx_expiry`); a send inside a callback waits for nothing |

Estimate, read off the client's image before S5a (2026-12-11): the bodies R2 to R4 replace hold about
8.3 KB (`TxRoute::write` 3,181, `PlaceState::chain_from` 1,522, `send_lent_on` 602, the place's lender
and wire 709, `send_batch` and its neighbours 430, the lend path 405, the links' side about 1,300), to
3.5 to 5 KB after: -2,000 to -3,500 B in the cell without std, R5 -600 to -1,000 more. The register's
`ltx-R1` to `ltx-R5` hold these steps; `rem-P3` is folded into `ltx-R2`.

## 5. Open questions

- The ring's size per link is `k` batches. `k = 1` is zenoh-pico's memory and its behaviour: while a
  tail is owed no batch opens. A larger `k` lets a batch open behind a tail. Section 3 states `k` per
  form as built; a profile that asks for a larger `k` on the arena does so by its RAM verdict.
- A multilink session that moves a conduit to another link with a batch open commits it on the link it was
  reserved on; today that batch is copied or lost (`link_place.rs` 775-832).
- Batch compression builds a copy (`send_place.rs` 1407-1415); over the ring it is written into a second
  reservation, or stays a refusal on the no-heap profile as it is under `tx-lend-only` today.
- The multicast group's send place (`wz-session-mcu`'s `group_drive::tx_state`) is not read here.
