# Reassembly chains as one session-wide pool

Status: reference, 2026-12-13.

Why a session's reassembly buffers are one pool of `REASSEMBLY_CHAINS` whatever its faces, and what
a fragment does when the pool is empty. Built on the cooperative engine; the code
(`chain_staging.rs`, `crates/wz-capi-coop/src/arena.rs`) owns the mechanism.

## 1. What is measured

A listener of the pico ABI on the host's default build reserves 12,464,176 bytes when it opens,
12,300,288 of them (98.7%) for reassembly: `REASSEMBLY_CHAINS` (3) buffers of
`PICO_FRAG_MAX_BYTES` (4096) for each face the session may read where it lies, the dial role's
place and `MAX_FACES` (1000) besides it, 3 x 1001 x 4096. Since a session of the pico ABI opens
at the build's values, the reservation grows with the face bound. The messages being rejoined
at once do not: a chain is open only from the first fragment of a message to its last.

## 2. The pool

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
  last of them rejoined. The arena used to multiply it by the faces, so the code decided a
  different quantity than the declaration states.

## 3. Decision

The session's chain table is one pool of `REASSEMBLY_CHAINS` buffers, the value the session
opened under (under the build's), laid out once whatever `MAX_FACES`, the faces read where they
lie or the links. No new limit: the existing one already states this, and the code moves to it.

- A face's Router still holds at most `min(REASSEMBLY_CHAINS, LENT_CHAINS)` chains open, so one
  face cannot take the whole pool.
- Claim, return and timeout are unchanged (section 2). A departed face returns its chains.
- What a fragment that finds the pool empty does depends on its reliability (section 5).
- `link_buffers` loses its `beside` argument: the report's count is the pool, as the plan's is.

## 4. Sizing

- pico preset and every session that dials only: 3 before, 3 after (one place, one share).
- A listener: 3 x (MAX_FACES + 1) before, 3 after. At the host's defaults the reassembly part
  goes from 12,300,288 to 12,288 bytes, and the door's total from 12,464,176 to 176,176 bytes,
  as the listener of the door test (`session_memory_door`) reads them.
- The host build keeps the declared default 3 until a measurement of concurrent fragmented
  messages shows it needs more. A fragmented message exists only between the batch (2048) and
  `PICO_FRAG_MAX_BYTES` (4096), two or three fragments, so a chain is open only while its link
  is between those batches.

## 5. Exhaustion, by reliability

A reliable channel promises in-order delivery with no loss, so a reliable message is not dropped
for want of a buffer; a best-effort one may be.

- **Reliable: held, not lost.** Before a reliable fragment's SN is judged, the receive asks the
  face's Router whether it would open a chain the staging has no buffer for
  (`ReassemblyDispatcher::start_waits_for_buffer`: no chain of its channel open, it begins one
  under the markers rule, the peer under its quota and a slot free, no buffer to give). If so,
  and the link keeps its datagram, the walk stops at that fragment with nothing consumed
  (`DatagramPath::FragmentHeld`); the link keeps the datagram and the reader notes that the stop
  waits for a buffer (`DatagramReader::waits_for_buffer`). The face then reports no input to
  read at once and waits for a buffer (`LinkRx::waits_for_chain_buffer`, told in its
  `ReadFacts`), so the read still waits on the other faces and the link's later input stays in
  the socket, where TCP flow control reaches the sender. The face is looked at each pass, as a
  link that waits for a receive buffer is, and reads on from the held fragment once the pool has
  a buffer.
- **Best-effort: dropped and counted.** Its first fragment is refused as pool exhaustion
  (`RefuseReason::PoolExhausted`), the face's staging counts it, and the session counts it in
  its received drops (section 7).
- **Timeout.** A best-effort chain held past its own deadline is ended by the Router's sweep and its
  buffer returned; a reliable one has no deadline, and its link's end returns its buffer.

Liveness. A face waits only when it would open a chain; a fragment that continues an open chain
needs no new buffer. With one chain per reliability on a face (`LENT_CHAINS`), a face held at a
reliable first fragment has no reliable chain open on that channel, so the holders of the
buffers are faces whose next fragments are continuations or ends, which take no new buffer:
they are read, complete and give their buffers back, and the held face then goes on. No cycle of
waits forms. Two cases the argument does not cover, a best-effort holder's bounded by the chain timeout
(`reassembly_timeout_ms`, when the sweep ends the chain and frees its buffer) and a reliable
one's by its link's lease, rather than ruled out: a face that holds a chain of another channel (its best-effort chain, or a
reliable chain of another priority, since a chain's key carries its priority) while it waits,
whose own continuation lies behind the held fragment; and a rejoined message kept past its
delivery, whose buffer stays out of the pool while it is kept.

Where the link cannot hold the fragment, the session fails stop instead of losing the message: a
link that keeps no datagram (said with the unit it lends, `OnUnit`; and a datagram its owner read and lends for
one walk) and a build with no allocator (whose reader keeps no place to read on from) have no
storage to leave the fragment in, so the session is closed before the fragment's SN is judged
(`DatagramPath::FragmentClosed`), as zenoh-pico closes one. Giving those links a keep would mean
storage they do not have; the close costs none. The round form (`wz_round`) holds as the direct
read does, through the same walk and its links' keep; its held link is stepped again at each pass
of its tasks until a buffer frees, and its best-effort drops are counted in the session's round
(`Round::count_chain_refused`). A Router that the links of several peers share (the round
form's) holds a start that finds every slot another peer's as it holds one that finds no buffer.

### Against zenoh-pico

zenoh-pico 1.10.2 fails stop: on a defragmentation buffer it cannot allocate it returns an error
from the message's handler (`vendor/zenoh-pico/src/transport/unicast/rx.c` @
`_Z_ERROR("Not enough memory to allocate transport defragmentation buffer");`), and the read that
called it closes the session of a client
(`vendor/zenoh-pico/src/transport/unicast/read.c` @ `_Z_INFO("Read task failed, closing session\n");`)
or drops the peer of a peer-mode transport
(`vendor/zenoh-pico/src/transport/unicast/read.c` @ `_Z_ERROR("Dropping peer due to processing error");`).
wz holds the reliable link back instead and keeps it, and drops only a best-effort message: a
deliberate difference, for the availability of the link.

## 6. Tests

Two faces over a pool of one rejoin every reliable message whole and in order, a fragment held
being the CONTROL; two faces' best-effort messages over a pool of one, one dropped and counted; a
departed face's chain returns to the pool; a plan's reassembly bytes are pool x buffer bytes at 0,
a few and the build's `MAX_FACES`; the door test reads one pool for the dialler and the listener.

## 7. The count of dropped messages

Each face's staging counts what it refused (`refused()`), and its count goes with its Router. The
session keeps one counter of the messages dropped for want of a chain buffer
(`CoopEngine::reassembly_drops`, with `transport-stats`), which every face's refusal adds to and
which outlives the face, read in `rx.n_dropped` of `CoopEngine::transport_stats`. The direct
read counts it in the engine (`DirectSink::hand`), the round form in the session's round
(`FaceDispatch`), and the report sums the two. A message whose fragments take it past the longest
the session rejoins (`PICO_FRAG_MAX_BYTES`) is added to the same counter, with the Router or without
it, and said in the log: by the Router once where the policy is on, else at the first and at each
doubling (`wz_session_core::dropped`). Its sender is told nothing, as zenoh-pico's is not: it does not
know the bound of a peer, which may be larger than its own.

## 8. Without the Router, every claim (2026-12-22)

Sections 3 and 4 sized one pool for both forms. In the form without the Router (the zenoh-pico
preset, policy `reassembly-router` off) that was a defect: zenoh-pico allocates a buffer for
each peer and each reliability at a message's first fragment
(`vendor/zenoh-pico/src/transport/unicast/rx.c` @
`*dbuf = _z_wbuf_make(Z_FRAG_MAX_SIZE, false);`) and drops a peer only when the allocator fails,
so a peer-mode listener rejoins a message from each of its peers at once. Over a pool of 3, a
listener whose faces each sent a fragmented message at once found the pool empty at the
fourth face's first fragment, and the face form closes its session there (`Rejoin::NoBuffer` in
`drive::fragment_in_face`, `session.close`, reason 0). The close came from concurrency alone,
which the preset's contract does not allow.

Decision: the session's table holds every chain its links and groups claim at once
(`chains_claimed`: a link's own buffers one for each channel (section 9), a member row's, a Router's
slots and its kept message where the build may hold one), and the plan is refused rather than
laid out short of it. A link that rejoins in its own buffers so never finds the table empty:
`Rejoin::NoBuffer` in the face form is left to a staging that has no table, and on use, to a
buffer the allocator refuses, as in zenoh-pico. `REASSEMBLY_CHAINS` is the part of the table a
session whose policy `reassembly-router` is on lends its Routers (`TransportRows::lent_chains`),
so sections 3 to 5 hold for that form unchanged.

Memory. The table is a span of the session's one block, which the open takes zeroed of the
allocator; laying it writes only its 16-byte record, and a buffer's pages are first written by
the fragment staged into it. Its free list hands back the buffer given back last, so the pages a
host makes resident follow the chains open at once, not the faces. The reservation grows back to
section 1's reckoning (a buffer for each claim of each face the session may hold); the door's
reassembly row reports it, its basis the faces and the group members.

## 9. A buffer for each priority (2026-12-26)

A session of zenoh's QoS transport numbers the frames of each priority apart, so the fragments of
two priorities may interleave on one link. One buffer for a reliability lost a message there: the
second priority's first fragment found the first's message under way and ended it. zenoh keeps a
buffer in each priority's channel (`io/zenoh-transport/src/common/priority.rs` @
`pub(crate) defrag: DefragBuffer,`).

Decision: a link's own buffers, and a group member's, are one for each channel its peer numbers
its fragments on (`wz_session_core::sn::PEER_CHANNELS`, `face_rejoin::PeerRejoin`): each
reliability of each priority in a build with `transport-qos`, 16; each reliability in one without,
2, as before. The most messages one link holds under way is then 16 or 2, each at most the
session's `transport/link/rx/max_message_size`; a channel holds one message, so no fragment asks
for one more, and a message past its length is dropped at its last fragment. A buffer is claimed at
a message's first fragment as before. A table an open lends holds the larger count of a QoS build
by section 8's rule; a build whose chains grow with its peers lends none.

A session whose faces rejoin in Routers (`reassembly-router` on) keeps its quota of two chains a
face: its chains are keyed by their priority, so two interleave, and a third is refused, as the
policy states.
