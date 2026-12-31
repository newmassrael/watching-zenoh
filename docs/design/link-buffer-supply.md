# Link buffer supply as a policy of the cooperative engine

Status: reference, 2026-12-11.

One engine, and where a link's batches come from is a policy of it; steps S2 to S5 are built.

## 1. What is wrong today

Since the zenoh-c ABI's default build runs on the cooperative engine (`os-host`), two keys of
zenoh's configuration have no effect on it:

- `transport/link/tx/queue/allocation/mode`: when a link's transmit batches are allocated;
- `transport/link/rx/buffer_size`: how many receive buffers a link keeps.

The engine carries both to the session (`CoopConfig::tx_queue.allocation`, `tx_queue.sizes`,
`link_rx.buffer_size` in `crates/wz-capi-coop/src/engine.rs`), and the session hands the link its
queue's shape at Established (`BoxedLinkDriver::shape_tx_queue`, `TxQueueShape` in
`crates/wz-session-core/src/link.rs`), but no cooperative link reads them: a stream link takes from
the shape only its send low-water mark and its close wait (`StreamFlow::shape_tx_queue` in
`crates/wz-runtime-coop/src/stream_link.rs`). The links' buffers are the session's arena's
(`TransportRows::links_from` in `crates/wz-capi-coop/src/arena.rs`): a pool of receive buffers the
links share, sized by the build's limits, and one transmit ring of `LINK_TX_SLOTS` = 1 batch per link,
held to one by a const assert. The rule that read the two keys (`QueueAllocation`, `LinkRxConf`)
was the tokio engine's (`crates/wz-runtime-tokio/src/frame_arena.rs`, `link_tx_pool.rs`), which the
zenoh-c ABI no longer runs on (`docs/design/tokio-engine-exit.md`).

Two legs of Layer C1cc read the keys off the heap of a C program, one program linked against wz and
against libzenohc (`crates/wz-integration-tests/tests/it/files/zenoh_c_link_resources_twice_and_diff.rs`):
an `init` queue allocates its batches at the open and a `lazy` one on traffic, and a larger
`rx/buffer_size` keeps more receive buffers. Both are red on wz: every batch is one row of one arena
block, allocated with the session.

## 2. Upstream's rule (zenoh 1.10.2)

Transmit. A link's pipeline is made when the link joins an established transport, one queue per
priority where the transport negotiated QoS and one queue of the `Priority::DEFAULT` size otherwise
(`io/zenoh-transport/src/common/pipeline.rs` @ `let size_iter = if priority.len() == 1 {`). Each queue
holds at most its configured size of batches. Under `init` its refill ring is filled with that many
when the pipeline is made (`io/zenoh-transport/src/common/pipeline.rs` @
`if *config.queue_alloc.mode() == QueueAllocMode::Init {`); under `lazy` the serializing stage
allocates one only while fewer than the size were made
(`io/zenoh-transport/src/common/pipeline.rs` @ `None if self.batch_allocs < self.batch_config.0 => {`).
A batch is one block of the link's negotiated batch (`io/zenoh-transport/src/common/batch.rs` @
`buffer: BBuf::with_capacity(config.mtu as usize),`; `io/zenoh-transport/src/unicast/universal/link.rs` @
`mtu: link.config.batch.mtu,`), kept for the link's life and refilled after it is written. A queue
with no batch to give is congestion, answered by the message's congestion control. The tx task pulls
the highest priority that has a batch ready (`io/zenoh-transport/src/common/pipeline.rs` @
`while let Some(prio) = self.status.get_pending() {`, the lowest set bit of the pending mask, so
`Control` first), and within a priority in the order the batches were filled. The handshake writes
each of its messages from a batch of its own (`io/zenoh-transport/src/unicast/link.rs` @
`let mut batch = WBatch::new(self.inner.config.batch);`).

Receive. The receive task of a link pools `rx_buffer_size / mtu` buffers, at least one
(`io/zenoh-transport/src/unicast/universal/link.rs` @ `let mut n = rx_buffer_size / mtu;`), each a block
of the negotiated batch made when the task starts (`io/zenoh-transport/src/unicast/universal/link.rs` @
`let pool = RecyclingObjectPool::new(n, move || vec![0_u8; mtu].into_boxed_slice());`). A read takes a
pooled buffer, or, the pool dry, one of its own that does not go back
(`io/zenoh-transport/src/unicast/universal/link.rs` @ `pool.try_take().unwrap_or_else(|| pool.alloc())`;
`commons/zenoh-sync/src/object_pool.rs` @ `pub fn alloc(&self) -> RecyclingObject<T> {`). The handshake
reads each message into a buffer of its own (`io/zenoh-transport/src/unicast/link.rs` @
`.recv_batch(|| zenoh_buffers::vec::uninit(mtu).into_boxed_slice(), None)`).

## 3. Where the policy sits

The seam already exists. A link's buffers come from its kind's source,
`CountKind::Buffers: BufferSource` (`crates/wz-runtime-coop/src/link_cells.rs`,
`crates/wz-runtime-coop/src/link_storage.rs`), which the open hands the stack once
(`SessionLinks::lend_buffers`). One source exists beside the one this note adds:

| source | kind | buffers |
|---|---|---|
| `LentBuffers` | `OnLent` | the arena's tables: a receive pool the links share and a ring of `LINK_TX_SLOTS` batches per link |

The other is upstream's pipeline shape:

| source | kind | buffers |
|---|---|---|
| `PipelineBuffers` | `Piped` | before Established, each handshake message its own block; at Established, a lane of batches per priority (sizes, `init`/`lazy`) and a receive pool of `max(1, rx_buffer_size / batch)` buffers, every block the negotiated batch |

The buffer source is an axis apart from the table policy (`TablePolicy` in
`crates/wz-capi-coop/build.rs`). The table policy says where the session's tables lie (the region or
the arena); the buffer policy says where a link's batches come from. A
`Piped` kind keeps every other part of the `OnLent` kind it wraps: the links' driver cells, ports
and group buffers stay the arena's, and the cells' table still bounds the links a session holds
(`TransportRows::links_from`). Only the link rows of the plan go: under the pipeline policy the plan
lays out no `LinkReceiveBuffers`, `LinkReceiveHeads`, `LinkTransmitRecord` or `LinkTransmitSlots`,
and `BufferSource::tables` answers none, so no payload names a pooled cell
(`RxShares::cell_of` in `crates/wz-capi-coop/src/engine.rs`) and what a callback keeps is copied, as
the zenoh-c ABI copies it today.

The policy is fixed when the build is compiled. `wz-capi-coop`'s feature `link-pipeline` (which
turns on `wz-runtime-coop/link-pipeline`) has the build script choose the supply (`LinkSupply` in
`crates/wz-capi-coop/build.rs`) and print `wz_link_pipeline`; the arena's supply prints
`wz_links_lent`, which every item of the plan's link rows reads. `LinkCount` names the `Piped`
kind of the form's count, and the session's lock kind wraps the table policy's in `LinksPiped`
(`crates/wz-runtime-coop/src/sync.rs`), whose `LinkCount` is that same kind. The zenoh-c ABI's `os-host` names the
feature; the pico ABI names none, so none of the lanes, the receive pool or the source is compiled
into it: its library bytes, its arena and its stacks do not move, and `LINK_TX_SLOTS` with its
assert stays the arena's rule.

## 4. The pipeline source

### 4.1 Transmit: lanes of batches

`TxRegion` keeps one interface for every link kind (`crates/wz-session-core/src/link/records.rs`):
lend, publish, abort, send at once, the writer's `first_mark` / `write_first` / `discard`. Its bytes
become one of two forms, the ring over one buffer (the arena's, or the heap's under `OnHeap`) and,
under `link-pipeline`, lanes of blocks (`TxLanes`, `link/lanes.rs` beside it). A record of the lanes
is a whole block.

- Before Established each lend takes a block of its own of the record length the session sized
  (the configured batch, or the handshake's room where that is wider) and the block is let go once
  written or aborted, as upstream writes each handshake message from its own batch, but for the
  first of a link that opens a session: a handshake writes one message at a time, so its block is
  made with the link and kept until the shape, and the heap refuses the link, never a message. At most
  `RING_RECORDS` such blocks live at once, the ring's bound.
- At Established (`shape_tx_queue`) the lanes take the shape: one lane per priority where QoS was
  negotiated, one of the `DEFAULT` size otherwise; each block the frame of the negotiated batch
  (`StreamFraming::frame_bound`). Under `init` every block of every lane is allocated then; under
  `lazy` a lend that finds its lane with no free block allocates one while the lane made fewer than
  its size. A block is kept for the link's life and lent again once written.
- The Close (`tx_last`) takes a block of its own, outside the lanes, as upstream's close writes its
  message from its own batch.

### 4.2 Receive: a pool per link

At Established the session tells the link the count upstream pools, `max(1, buffer_size / batch)`
of the negotiated batch (`BoxedLinkDriver::shape_rx_pool`, beside `shape_tx_queue`). The link's
receive region becomes a pool of that many blocks of the frame of the batch, made at the end of the
receive that read the session's Established (`StreamFlow::keep_pool`), so the pool stands before
the open returns; a receive that still holds more unread than one block takes leaves the pool for
the receive that reads it down; the bytes
of the handshake's buffer not yet read are carried to the first block, and the handshake's buffer
is let go. The link reads into one block at a time. Under this source no payload keeps a share of
a link's buffer (section 3), so no read finds its block held and the link reads into its first
block; the pool's other blocks stand ready, as upstream's stand while its read loop takes the same
buffer again. A source that lets payloads share its blocks would leave a held one for another of
the pool (`RxRegion::leave`) and take one of its own where none is free, upstream's `alloc`; none
does today.

### 4.3 Order and backpressure

- Within a lane, records leave in the order they were lent; a record still reserved at a lane's
  front holds that lane alone.
- Across lanes the writer takes the highest priority whose front record is published, `Control`
  first, upstream's pull. A record a stream took in part is finished before any other starts: a
  batch is one unit of the stream, as upstream writes a batch whole.
- A control message is a barrier (`BoxedLinkDriver::tx_fence`): it leaves after every record
  published before the session raised the fence, and before every record published after it,
  whatever their lanes, so a retraction does not pass the puts that name what it retracts.
  Upstream's pull has no such rule.
- A KeepAlive is answered sent unwritten while any other record is lent or published, whatever its
  lane (`hand_over`'s rule today, upstream's tracker reset by every batch).
- The Close is written last: it leaves once no other record is lent or published in any lane, as
  upstream drains its pipeline before its close
  (`io/zenoh-transport/src/unicast/universal/link.rs` @ `let mut batches = pipeline.drain();`), and
  is not written on a stream that takes nothing, as today.
- A datagram link sends each record as it is published and its block is free at once.
- A lend with no block to give is refused before anything is numbered (`docs/design/link-tx-ring.md`
  section 2); the session's congestion answer is unchanged (`WouldBlock` / congested, the waits of
  `congestion_control`). The ring form keeps its order: the no-heap preset writes in the order
  lent, whichever priority, as zenoh-pico's one buffer does.

### 4.4 Size and stack

- No-heap preset (pico ABI, arena): nothing compiled; the size and the stack bound
  lanes are the verdict (`C1cs`, `stack_bound_gate.py`), each run by the coordinator.
- zenoh-c preset: the arena loses `links` receive buffers, heads and rings (`link_bytes` each); the
  heap holds, per link, the lanes' blocks the sizes and the mode allow and the receive pool, as
  upstream's does. The text grows by the lanes and the pool, which only this preset links.

## 5. Steps

| step | what | crates | red first (the line whose change turns it red) |
|---|---|---|---|
| S1 | this document | docs | - |
| S2 | `BoxedLinkDriver::shape_rx_pool` and `LinkRxConf::pool_shape`, told at Established beside `shape_tx_queue` | wz-session-core | the count of a stated batch and of one past the size (red on a divisor other than the negotiated batch, or a count of 0) |
| S3 | `TxLanes`, the receive pool form, `PipelineBuffers` and the `Piped` kind, under `link-pipeline` | wz-runtime-coop | init allocates every block at the shape and none after; lazy one per lane on its first lend up to the size; a full lane refuses; priority order and a partly taken record first; the Close last; the pool keeps its count through a read |
| S4 | the feature, `wz_link_pipeline`, `LinkCount`, the plan without link rows | wz-capi-coop | a plan of the pipeline policy lays out no link row; a build without the feature keeps them |
| S5 | `os-host` names the feature; a wz-side test that observes the heap of two peers of the zenoh-c ABI as the legs do | wz-capi-c | the legs' relations on wz alone, by name |
| S6 | the two C1cc legs, the size and stack lanes | coordinator | - |

## 6. Open questions

- A datagram link whose socket lends what it reads (`DatagramSocket::LENT_CAPACITY`) reads into no
  memory of its own, so it keeps no pool under either policy. A datagram link that reads into its
  own buffer keeps that one buffer (`LinkBody::shape_rx_pool` does nothing for it), where
  upstream's receive task pools for every unicast link; a datagram is read whole into one buffer,
  so a second buffer holds nothing the first does not, and the leg reads a stream link.
- The multicast group's send and receive are not read here.