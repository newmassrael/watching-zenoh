# A received payload shared by count, not copied (rx-share)

Status: design of the rtt lane, ruled P2 by the coordinator. Nothing here is built, run or measured.
The receive store of `wz-runtime-coop` (`stream_link`, `udp_link`, `link_storage::PooledRx`) is
the driver lane's; its part (section 4) waits for that lane's answer.

## 1. Why

A callback that keeps its sample's payload (`z_bytes_clone`, the pong of the round-trip cell) copies
it into a payload block of the process pool today: `ByteBuf::try_clone` of a lent payload
(`crates/wz-capi-pico/src/bytes.rs`, `None => Self::copy_of(self.as_slice())`) takes a block under
the pool's lock (`process_pool::take_block`, `RESERVED.with`) and the put that consumes it gives it
back under the lock again (`process_pool::give_back`). zenoh-pico's payload is an arc slice of the
receive buffer (`vendor/zenoh-pico/src/protocol/codec.c` @ `_z_arc_slice_wrap_slice_rc`); its clone
counts a holder, and the transport reads into a new buffer while the old one is held
(`vendor/zenoh-pico/src/transport/unicast/rx.c` @ `if (_z_zbuf_get_ref_count(&ztu->_common._zbuf) != 1)`).

## 2. The structure

- **The head.** The session's receive pool becomes a table of its own kind (`CountedByteCells`,
  `crates/wz-session-core/src/byte_cells.rs`) whose every buffer is laid out behind a head:
  `refs` (an `AtomicUsize`, the holders of the buffer) and `room` (its bytes, with a bit that says
  it is a receive buffer). 16 bytes, aligned to 16, the layout of the payload block's head of the C
  ABI (`BlockHead`, `bytes.rs`), which becomes this one type, defined in `wz-session-core`.
  `refs == 0` is a free buffer: a claim is one compare-and-swap 0 to 1, the link's release a
  `fetch_sub`. Every other table of `LentByteCells` (link cells, groups, outbound slots, chain
  staging, places, entity cells) keeps its flags and its layout: only a buffer a payload is lent
  from needs a count, and a head on every cell would grow every table. The receive pool's users
  move to the new kind: `LinkTables::rx` and `PooledRx` (`link_storage.rs`), the datagram link's
  `LentRx` (`udp_link.rs`), and the arena that lays the pool out (`Arena::counted_cells`,
  `crates/wz-session-core/src/bounded.rs`; `crates/wz-capi-coop/src/arena.rs`). A chain's staging
  claims from its own table, which keeps its layout, so `LentStaging`'s capacity does not move.
- **Who holds it.** The link that claimed it holds one count while it holds something of its own in
  it (`PooledRx`, as today). A payload that a callback keeps holds one more for each holder
  (`Block::share`, the same `fetch_add` a payload block's clone makes). The buffer is free again
  when the last count goes, whoever lets it go, on any thread.
- **The spare.** No buffer is made for a held one: the link reads into another buffer of the same
  pool, bounded by the preset's own limit (`rx_pool_buffers`, `crates/wz-capi-coop/src/arena.rs`).
  A clone shares only while at least one other buffer of the pool is free; past that it copies, as
  today, so a program that keeps payloads never leaves the session's links without a buffer.
- **The lent path.** `SampleRef` (`crates/wz-session-core/src/sink.rs`) gains `payload_cell`, the
  head of the receive buffer the payload lies in, `None` where it lies in none (a buffer a link owns,
  a reassembled chain, the session's own put). The engine sets it where it hands a Push read in
  place (`crates/wz-capi-coop/src/engine/pinned.rs`, the in-place walk) from the session's receive
  table: the head of the buffer an address lies in is found by the address alone (the table's span
  and its stride), so no link's API carries it. `SampleMarshal::lent`
  (`crates/wz-capi-pico/src/pubsub.rs`) passes it to `ByteBuf::lent`, which keeps it beside the
  borrowed bytes; `try_clone` of such a payload shares the buffer (`Block` over the head, the
  payload's own start and length) and copies no byte.
- **The drop.** The payload's last holder drops its `Block`: `refs` falls to 0 and the buffer is
  the pool's again; a receive buffer's head (its bit in `room`) is never given to the process pool
  (`Block::drop`, beside the alias's release).
- **The link while a buffer is held** (section 4): before a link writes into the buffer it holds
  (its next receive, or the move of an unread part to the front), it reads `refs`; above 1, it
  claims another buffer, copies its unread part there (none for a datagram), and lets its count of
  the held one go.

## 3. The contract

- No heap: a share is a count in memory the session reserved at its open; the bound is the
  preset's number of receive buffers.
- Size: each receive buffer grows by its head, 16 bytes, and loses its flag byte; nothing else of
  the arena moves. The C ABI's payload head is the same type, so no second form is linked.
- A payload the program keeps past its callback keeps one receive buffer of its session out of the
  pool until it is let go, as zenoh-pico keeps its receive buffer; a session's close waits for no
  payload: the buffers lie in the session's arena, so a payload kept past the close copies at its
  clone (the share rule finds the table gone) and none is shared across the close.

## 4. The receive store (agreed with the driver lane, made in this lane)

- Only a write below the link's `start` (its spent bytes) can reach what a payload holds: every byte
  a payload was lent lies below it. A read into the bytes after `held` overwrites nothing held, so
  a shared buffer is not left at every ask for the bytes, which would add a claim and a copy to the
  fragment path for nothing.
- `StreamDriver::receive` (`crates/wz-runtime-coop/src/stream_link.rs`) leaves a shared buffer
  where the front would be written: a partial front with `start > 0` (the move,
  `part.copy_within(start.., 0)`), and the start-over of a buffer handed over whole (`start == held`,
  which reads into its first byte with no move). The switch claims another buffer, carries
  `[start..held)` to its first byte and rebases `held -= start`, `spent = 0` in the same step, as
  `Behind::Whole`, `Behind::Part` and `input_held` read those places. A shared buffer that holds a
  whole batch is not left until a partial front or a start-over comes.
- A batch the link was asked to keep (`rx.keeping`: lent again by the next receive, `start` not
  moved) is never switched while it is kept: its bytes stay where `start` points.
- A chain kept by `keep()` (`KeptBytes`) takes the chain's buffer out of its staging, which never
  writes it after. The staging's table is not the receive pool, so its layout, its capacity and the
  test helpers that lay its cells out (`reassembly_dispatch.rs`) do not move; the receive pool's
  bytes are counted by its own sizing (`Arena::counted_cells_bytes`), heads included.
- `udp_link` reads a datagram whole into a buffer it idles after (`buf.idle()`): the buffer goes back
  only when its last count goes. `PooledRx::starved` reads `in_use`, so a shared buffer counts as in
  use until its last payload goes: the subscribers that keep payloads can starve a link of buffers
  down to the one the share rule keeps free (section 2, the spare).

## 5. Steps

| step | what | test |
|---|---|---|
| X1 | the head in `wz-session-core`: `CountedByteCells`, buffers behind a counted head, claim and release by the count, its arena layout and sizing; the receive pool's users moved to it | `byte_cells`: a buffer claimed, shared and let go by its link is claimed by none until its last share goes |
| X2 | the receive store (driver lane): a link reads into another buffer while one it held is shared, its unread part moved there | `stream_link`: a link reads into another buffer while one is held, and the unread part arrives whole |
| X3 | the lent path: `SampleRef::payload_cell`, set by the engine's in-place walk; `ByteBuf::lent` keeps it; `try_clone` shares | `bytes.rs`: a clone of a lent payload shares its buffer and copies no byte; the last drop returns it to the pool |
