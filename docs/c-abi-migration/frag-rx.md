# The fragmented receive: every copy and every pass, priced, and the structure (frag-rx)

Status: design and steps, 2026-11-29. Scope: what one received PUT whose message is longer than a
batch costs a subscriber, from the socket to the return of its callback, on the cooperative engine
(`pico-client-coop-nostd`, `pico-api-coop-nostd`) and in zenoh-pico. It follows the owner's
ultimate structure ([twin-budget.md section 3.0](twin-budget.md)): one transport state per link,
its fragments part of it; one session whose faces are rows; machines compiled. The Ir cells are
main's callgrind of the integration tip; a cell marked *to measure* is one main fills.

## 1. What is measured

The 3,072 B fragmented receive read W/P 1.21 on the SCE 0168 branch (wz loses). Both arms send
with a 2,048 B unicast batch (`PICO_UNICAST_BATCH_BYTES`, `Z_BATCH_UNICAST_SIZE`), so one message
of about 3,090 B (push header, key, 3,072 B payload) crosses as two Fragments: about 2,040 B and
about 1,050 B of payload. Every per-fragment cost below is paid twice per message, every per-chain
cost once.

| reading | W | P | W/P |
|---|---:|---:|---:|
| SCE 0168 branch, frag 3,072 B | *main's figure* | *main's figure* | 1.21 |
| integration tip `cbdfcef433`, by function | *to measure* | *to measure* | *to measure* |

## 2. The bytes: every copy and every pass over the payload

| # | pass over the payload | wz (cooperative engine) | zenoh-pico | bytes per message |
|---|---|---|---|---:|
| B1 | socket to user memory | `StreamDriver::receive` reads into the link's buffer (`wz-runtime-coop/src/stream_link.rs`, `self.socket.try_read`) | `_z_link_recv_zbuf` into `_common._zbuf` (`vendor/zenoh-pico/src/transport/unicast/rx.c`) | 3,090 + headers, both: the kernel's copy |
| B2 | partial batch moved to the front | `part.copy_within(start.., 0)` when a read leaves part of a batch and the stream must be read for the rest | `_z_zbuf_compact` before such a read | 0 to 2,048, both; same rule (moved only before a read for the rest) |
| B3 | fragment header read | `parse_frame_in_place` probe, then `parse_fragment_in_place` (`wz-session-core/src/inbound.rs`): header bytes only | `_z_fragment_decode`: header bytes only, payload aliased (`_z_slice_alias_buf`) | header only |
| B4 | **payload staged into the chain** | `LentStaging::append`, `into.copy_from_slice(payload)` (`wz-session-core/src/chain_staging.rs`) from where the unit lies | `_z_wbuf_write_bytes(dbuf, msg->_payload.start, ...)` | 3,090, both: the one copy |
| B5 | chain buffer obtained | a cell of the session's lent table claimed (`LentByteCells::claim`), no zeroing | `_z_wbuf_make(Z_FRAG_MAX_SIZE)`: `malloc` of 4,096 B, no zeroing | none touched |
| B6 | rejoined message decoded | `walk_records_in_place` over the kept buffer: record header and key only, payload a view | `_z_network_message_decode` over the moved buffer: header and key, payload an arc slice of it (`_z_bytes_decode`) | header only |
| B7 | payload to the callback | a view of the chain buffer (the sample read where it lies) | an arc slice of the moved buffer | none |

**Verdict on the bytes: parity.** Each side copies the payload exactly once in user memory (B4),
besides the kernel's copy and the same compaction rule. Neither zeroes a buffer, checksums or
decodes the payload. The 1.21 is not in the bytes: it is the control work paid per fragment and
per chain, section 3.

## 3. The control work per fragment and per chain

What each side does besides touching the payload. "Per" says how often per message (F: twice, one
per fragment; C: once, per chain).

| # | per | wz: what runs | where | zenoh-pico | Ir W | Ir P |
|---|---|---|---|---|---:|---:|
| W1 | F | the stream's front read and the batch handed through `dyn FnMut` | `StreamDriver::receive` | the stream size read and a view | *to measure* | *to measure* |
| W2 | F | the units loop with the round's resume (`DatagramReader`, `holds_datagram`, `UnitStep`) | `drive::dispatch_units` | none | *to measure* | 0 |
| W3 | F | compression and low-latency gates, a Frame probe, then the Fragment head and its extension admission | `drive::in_place_unit` | `_z_transport_message_decode`, `_z_fragment_decode` | *to measure* | *to measure* |
| W4 | F | the unit accounted, the receive stamped with the clock, the conduit SN gate through the session's actions | `drive::admit_head_in_place`, `refuse_by_sn` | `_z_sn_precedes`, `_z_sn_consecutive`, `_received = true` | *to measure* | *to measure* |
| W5 | F | **an observer event no plane reads**: `IterationEvent::InPlaceFragment` handed to the engine's sink, which takes the session (`CoopEngine::live`), splits the face's tables as a write (`Registry::split`, `faces_written`), fans the event to every plane (`dispatch_event_but_samples`), takes the face's answers and notes ended gets; and the write it counted owes the session's bookkeeping at the next look (`services`) | `drive::fragment_in_place`, `DirectSink::hand` (`wz-capi-coop/src/engine/direct.rs`), `Registry::dispatch_event_to` | none | *to measure* | 0 |
| W6 | F | the session's facts taken under their lock to read the patch level, the peer's caps and (keyed Routers) the peer's zid | `actions.with_facts` in `fragment_in_place` | `peer->common._patch`, `_common._sn_res`, read as fields | *to measure* | about 0 |
| W7 | F | the Router told the markers rule and the message bound again, and the SN ring derived from the caps | `set_fragmentation_markers`, `set_max_message_bytes`, `sn_mask_for` | none (constants and fields) | *to measure* | 0 |
| W8 | F | a walk of the Router's slots for the channel's chain, a free slot and the peer's count | `ReassemblyDispatcher::census` | the buffer picked by the R flag | *to measure* | *to measure* |
| W9 | F | the chain's slot machine stepped (table engine) and its duty outbox drained | `Slot::drive_chunk`, `turn_slot_engine` | `*dbuf_state`, one byte | *to measure* | *to measure* |
| W10 | F | the chain's room judged twice (`chain_admits` before the machine, `fits` inside `append`) and the buffer reached through three bound checks | `admit_continuation`, `LentStaging::append` | one overflow test | *to measure* | *to measure* |
| W11 | C | a cell claimed from the session's table (a walk of the chain places, an atomic take) | `LentStaging::claim` | `malloc(4096)` | *to measure* | *to measure* |
| W12 | C | the buffer kept and handed to the delivery, given back to its table when the delivery drops it | `finish`, `keep`, `KeptBytes` | `_z_wbuf_moved_as_zbuf` (an rc `malloc`), `_z_zbuf_clear` (two `free`) | *to measure* | *to measure* |
| W13 | F | the ingest's outcome mapped to observer reasons (`displaced_by_last_ingest`, `from_ingest`) | `fragment_in_place` | none | *to measure* | 0 |

Reading before the measure: W5 is the one row with no counterpart at all and the dearest by its
body (a lock, a fan over every plane, and bookkeeping owed after it, twice per message); W6, W7
and W9 are the rows the structure removes; W11 and W12 are where wz already pays less than pico's
heap.

## 4. The structure

The textbook receive of a fragmented message, which is what zenoh-pico's `_z_unicast_handle_fragment_inner`
does in shape and what wz must do in fewer instructions:

1. **One copy at most.** Each fragment's payload is written once, from where the link's buffer
   holds it, at the end of its chain's buffer (B4). No second staging, no zeroing, no copy out of
   the rejoined buffer. (Reading the stream straight into the chain's buffer would save B4 too, but
   needs the fragment's head before its body is read and breaks the read of whole batches; neither
   pico nor upstream does it, and the one copy is the target.)
2. **Dispatched in place.** The completed message's records are read where the chain's buffer lies
   and its sample handed out as a view of it (B6, B7); the buffer goes back to the session's table
   when the last reader lets go.
3. **Reassembly state is the session's data.** The chain of a channel is a row of the link's receive
   state, found by the channel (reliability and priority), not by a walk; what the handshake settled
   (the markers rule, the SN ring, the message bound) is written into that state once when the
   session is established, not read under a lock per fragment; the chain's progress is a field the
   step reads and writes, its machine compiled (one function per transition, section 3.0).
4. **Nothing per fragment that no reader takes.** No observer event reaches the session's tables;
   a host that counts fragments (the MCU acceptor, the allocation tests) still is told, by a sink
   method whose default is the event.

Per fragment the shipped step is then: the head read, the conduit SN gate on the link's state, the
chain row by index, the room test, the copy, and on the last fragment the in-place walk. That is
pico's step without its heap.

## 5. The steps

Each step is one compiling commit; main builds and measures it. A step whose Ir does not fall is
reverted; no image may grow.

| step | what | removes | test (the line whose change turns it red) | bytes expected | Ir expected |
|---|---|---|---|---|---|
| F1 | a fragment staged where its unit lies is told through `EventSink::fragment`, defaulting to the event; the engine's direct sink answers nothing | W5 | `wz-capi-coop` `a_stream_of_fragmented_messages_runs_no_bookkeeping` (red on `DirectSink::fragment` removed, which brings back the dispatch and its counted write); `wz-runtime-tokio` `session_glue` `a_fragment_staged_in_place_is_told_through_the_sinks_fragment_door` (red on `drive::fragment_in_place` calling `event` again) | both cases fall: the event's construction and the call into the sink's dispatch leave the fragment path | W5 twice per message, plus the bookkeeping the counted write owed |
| F2 | the fragment facts (markers rule, SN ring, message bound) written into the Router when the session is established and when a link's handshake moves them, not read under the facts' lock per fragment | W6, W7 | *with the step* | fall: the facts closure leaves the fragment path | W6 and W7 twice per message |
| F3 | the chain found by its channel's index in a one-peer Router (`OnePeer`), not by a walk | W8 | *with the step* | flat or fall | W8 twice per message |
| F4 | one room test per staged fragment | W10 | *with the step* | fall | W10 twice per message |
| F5 | the slot machine compiled (the SCE ADR 0159 follow-up, section 3.0) | W9 | SCE's, not this lane's | fall | W9 twice per message |

The order is by the reading of section 3 until main's Ir by function says otherwise; a row the
measure prices under its body's cost moves down.

## 6. What this document does not claim

- No Ir figure here is measured; section 3's cells are main's to fill from the callgrind of the
  integration tip.
- The round form (`wz_round`, a build with `threads`) hands the event through `FaceDispatch`, whose
  dispatch of a stream of samples is not yet free of bookkeeping either; F1 changes the direct sink,
  which is the form of the two measured cases. The round form's sink is changed when its stream is.
- The multicast member's fragments are staged by `multicast_dispatch` and raise no
  `InPlaceFragment`; they are out of this document.
