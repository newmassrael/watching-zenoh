# Reassembly chains as one session-wide pool

Status: design, 2026-12-01. Built on the cooperative engine in the same change (section 6).

## 1. What is measured

A listener of the pico ABI on the host's default build reserves 12,464,176 bytes when it opens,
12,300,288 of them (98.7%) for reassembly: `REASSEMBLY_CHAINS` (3) buffers of
`PICO_FRAG_MAX_BYTES` (4096) for each face the session may read where it lies, the dial role's
place and `MAX_FACES` (1000) besides it, 3 x 1001 x 4096. Since a session of the pico ABI opens
at the build's values, the reservation grows with the face bound. The messages being rejoined
at once do not: a chain is open only from the first fragment of a message to its last.

## 2. What exists

The pool is already built; only its size is reckoned per face.

- `crates/wz-session-core/src/chain_staging.rs` `LentStaging`: a chain claims a buffer of the
  session's one table (`LentByteCells`) at its first fragment and gives it back when it ends:
  completed, aborted, timed out (the Router's sweep), or when the message kept out of the table
  by the round's read is let go. A first fragment that finds no buffer free, or that finds the
  staging's own chains at their count, is refused; the staging counts it (`refused()`) and the
  Router answers `IngestOutcome::Refused(RefuseReason::PoolExhausted)`, dropping the message.
  Nothing is allocated.
- Each face read where it lies has a Router of its own over that table
  (`crates/wz-capi-coop/src/engine/direct.rs`, `chain_router`), holding at most `LENT_CHAINS`
  (2, one per reliability) chains open (`face_chains` in `crates/wz-capi-coop/src/arena.rs`).
- A face that loses its link ends its chains (`abort_peer(&[])` in `direct.rs` `lose`), and a
  dropped Router gives the buffers of its open chains back (`ByteBuf`'s `Drop`).
- The limit `REASSEMBLY_CHAINS` is declared in `deploy/wz-config.toml` as the count of buffers
  "the links of a session share", default 3: a chain of each reliability and the message the
  last of them rejoined. The arena multiplied it by the faces (`chain_table`), so the code
  decided a different quantity than the declaration states.

## 3. Decision

The session's chain table is one pool of `REASSEMBLY_CHAINS` buffers, the value the session
opened under (under the build's), laid out once whatever `MAX_FACES`, the faces read where they
lie or the links. No new limit: the existing one already states this, and the code moves to it.

- A face's Router still holds at most `min(REASSEMBLY_CHAINS, LENT_CHAINS)` chains open, so one
  face cannot take the whole pool.
- Claim, return and timeout are unchanged (section 2). A departed face returns its chains.
- `link_buffers` loses its `beside` argument: the report's count is the pool, as the plan's is.

## 4. Sizing

- pico preset and every session that dials only: 3 before, 3 after (one place, one share).
- A listener: 3 x (MAX_FACES + 1) before, 3 after. At the host's defaults the reassembly part
  goes from 12,300,288 to 12,288 bytes, and the door's total from 12,464,176 to 176,176 bytes
  (derived from the measured rows; the door test reads the pool's count, section 6).
- The host build keeps the declared default 3 until a measurement of concurrent fragmented
  messages shows it needs more. A fragmented message exists only between the batch (2048) and
  `PICO_FRAG_MAX_BYTES` (4096), two or three fragments, so a chain is open only while its link
  is between those batches. Raising the host's value apart from the pico preset would be
  `default = N` with `[limit.pico_preset] value = 3` in `deploy/wz-config.toml`; no value is
  chosen without that measurement.

## 5. Exhaustion, against zenoh-pico

wz drops the message whose first fragment finds no buffer, counts it in the face's staging, and
keeps the link. zenoh-pico 1.10.2 does more than drop the message: on a defragmentation buffer it
cannot allocate it returns an error from the message's handler
(`vendor/zenoh-pico/src/transport/unicast/rx.c` @
`_Z_ERROR("Not enough memory to allocate transport defragmentation buffer");`), and the read
that called it closes the session of a client
(`vendor/zenoh-pico/src/transport/unicast/read.c` @ `_Z_INFO("Read task failed, closing session\n");`)
or drops the peer of a peer-mode transport
(`vendor/zenoh-pico/src/transport/unicast/read.c` @ `_Z_ERROR("Dropping peer due to processing error");`).
This is a deliberate difference: wz keeps the link and the session available and loses the one
message, where zenoh-pico loses the link with it. A reliable message dropped this way is lost on
that link, so the drop must be observable: section 7.

## 6. Built here

- `crates/wz-capi-coop/src/arena.rs`: the table is the pool (`reassembly_pool`), `chain_table`
  and its multiplication removed; `link_buffers` reports the pool.
- `crates/wz-capi-pico/src/session_memory.rs`: the cooperative engine's `link reassembly` row is
  based on `REASSEMBLY_CHAINS`, its count the pool.
- `deploy/wz-config.toml`: the help of `REASSEMBLY_CHAINS` says what zenoh-pico does on a
  buffer it cannot allocate (section 5) instead of calling it the same drop.
- Tests: two faces' Routers over a pool of one, the second chain refused and counted while the
  first completes; a face that loses its link returns its chain to the pool; a plan's reassembly
  bytes are pool x buffer bytes at 0, a few and the build's `MAX_FACES`; the door test reads one
  pool for the dialler and the listener.

## 7. The count of dropped messages

Each face's staging counts what it refused (`refused()`), but a departed face's count goes with
its Router, and no stats surface reads it. The session keeps one counter of the messages dropped
for want of a reassembly buffer, which every face's refusal adds to and which outlives the face,
read by the session's existing stats and door surface. It lands as its own change.
