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

- **The head.** Every buffer of a session's receive pool (`LentByteCells`,
  `crates/wz-session-core/src/byte_cells.rs`) is laid out behind a head of its own: `refs` (an
  `AtomicUsize`, the holders of the buffer) and `room` (its bytes, with a bit that says it is a
  receive buffer). 16 bytes, aligned to 16, the layout of the payload block's head of the C ABI
  (`BlockHead`, `bytes.rs`), which becomes this one type, defined in `wz-session-core`.
  `refs == 0` is a free buffer: a claim is one compare-and-swap 0 to 1, the link's release a
  `fetch_sub`. The separate flags of the table (`CellFlag`) go: a count says what a flag said.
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

## 4. The receive store (driver lane)

- `PooledRx::bytes` (`crates/wz-runtime-coop/src/link_storage.rs`): a held buffer whose `refs` is
  above 1 is not written; the link claims another first.
- `StreamDriver::receive` (`crates/wz-runtime-coop/src/stream_link.rs`, the move of an unread part
  to the front, `part.copy_within(start.., 0)`): the move goes to the new buffer when the held one is
  shared.
- `udp_link` reads a datagram whole into a buffer it idles after (`buf.idle()`): no change beyond the
  claim's.

## 5. Steps

| step | what | test |
|---|---|---|
| X1 | the head in `wz-session-core`: `LentByteCells` buffers behind a counted head; claim and release by the count; the arena's layout of the table | `byte_cells`: a buffer claimed, shared and let go by its link is claimed by none until its last share goes |
| X2 | the receive store (driver lane): a link reads into another buffer while one it held is shared, its unread part moved there | `stream_link`: a link reads into another buffer while one is held, and the unread part arrives whole |
| X3 | the lent path: `SampleRef::payload_cell`, set by the engine's in-place walk; `ByteBuf::lent` keeps it; `try_clone` shares | `bytes.rs`: a clone of a lent payload shares its buffer and copies no byte; the last drop returns it to the pool |
