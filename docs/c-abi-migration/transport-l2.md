# Lane transport-l2: one transport state per link, read against zenoh-pico's transport

Status: design, 2026-11-29, branch `transport-1129` at base `1a462b7ffa`. Nothing in this document was
built, run or measured by the lane. The structure it states is `twin-budget.md` section 3.0, layer L2:
one transport state per link (sequence numbers, batches, fragments), its machines compiled. Every byte
figure is read off the size ledger's explain documents named in section 2; a step's figure is an
**estimate** until main measures it.

Judgement, fixed before any measure: the finished replacement shrinks both `pico-client-coop-nostd` and
`pico-api-coop-nostd`, does not raise the receive Ir of a Push, and leaves no old path beside the new.
Intermediate commits may grow; each names what it expects to move.

## 1. zenoh-pico's transport, by line

zenoh-pico 1.10.2 (`vendor/zenoh-pico`). Bytes are the explain documents' transport area (section 2's
readings) per file or function; a function inlined into its caller is counted in the caller.

| job | rooted path @ needle | what it does | client B | twin B |
|---|---|---|---:|---:|
| the transport a link is | `vendor/zenoh-pico/include/zenoh-pico/transport/transport.h` @ `} _z_transport_common_t;` | ONE struct for unicast and multicast: the link, one write buffer, one read buffer, the ring, the two TX numbers, the lease, the `_transmitted` flag, the batch state | - | - |
| a peer of it | `vendor/zenoh-pico/include/zenoh-pico/transport/transport.h` @ `} _z_transport_peer_common_t;` | ONE row for a unicast peer and a group member: zid, whatami, the `_received` flag, the two defragmentation buffers and their states, the patch; the unicast row adds the two RX numbers, the member row the address, its ring and its lease | - | - |
| kind as data | `vendor/zenoh-pico/include/zenoh-pico/transport/transport.h` @ `} _z_transport_type_t;` | a tag beside a union of the two transports, each of which starts with the common part | - | - |
| send a network message | `vendor/zenoh-pico/src/transport/common/tx.c` @ `static z_result_t _z_transport_tx_send_n_msg_inner(` | one body for both kinds: the frame opened (SN minted, header encoded) unless a batch holds data, the message encoded into the one write buffer, flushed if express or not batching; a message that does not fit is a fragment chain | 1,341 | 1,365 |
| who it goes to | `vendor/zenoh-pico/src/transport/common/tx.c` @ `z_result_t _z_send_n_msg(` | a switch on the transport's kind: unicast (to the one peer, or every peer of a peer-mode session), multicast (the group) | 459 | 397 |
| fragments | `vendor/zenoh-pico/src/transport/common/tx.c` @ `static z_result_t _z_transport_tx_send_fragment_inner(` | the message encoded once into a scratch buffer, then cut into the one write buffer fragment by fragment, a fresh SN for each after the first | 433 + 247 | 433 + 247 |
| send a transport message | `vendor/zenoh-pico/src/transport/common/tx.c` @ `z_result_t _z_transport_tx_send_t_msg(` | flush what the batch holds, encode, flush: KeepAlive, Close and the JOIN all take it (`_send_f` of a multicast transport is its wrapper, `vendor/zenoh-pico/src/transport/multicast/transport.c` @ `ztm->_send_f = _z_transport_tx_send_t_msg_wrapper;`) | 408 | 440 |
| SN arithmetic | `vendor/zenoh-pico/src/transport/utils.c` @ `bool _z_sn_precedes(` | precedes, consecutive, increment over one resolution; the same three for both kinds | in 454 | in 454 |
| unicast receive: read | `vendor/zenoh-pico/src/transport/unicast/read.c` @ `z_result_t _zp_unicast_read(` | a stream's length then its batch, or a datagram, into the one read buffer | 277 + 225 | 277 + 225 |
| unicast receive: walk | `vendor/zenoh-pico/src/transport/unicast/read.c` @ `static z_result_t _z_unicast_process_messages(` | `_received` set once per batch; each transport message decoded and handled before the next | 332 | 332 |
| unicast receive: dispatch | `vendor/zenoh-pico/src/transport/unicast/rx.c` @ `z_result_t _z_unicast_handle_transport_message(` | a switch on the MID: Frame, Fragment, KeepAlive (nothing), Init and Open (dropped), Close | 191 | 191 |
| unicast receive: frame | `vendor/zenoh-pico/src/transport/unicast/rx.c` @ `static z_result_t _z_unicast_handle_frame(` | the channel's SN gate (`_z_sn_precedes`), an out-of-order frame clears that channel's defragmentation buffer; each record decoded and handed to the session's one handler | 329 | 329 |
| unicast receive: fragment | `vendor/zenoh-pico/src/transport/unicast/rx.c` @ `static z_result_t _z_unicast_handle_fragment_inner(` | the same gate, plus `consecutive`; the start and drop markers of a negotiated patch; one buffer per channel made on the first fragment, appended to, overflow marked; on the last fragment the message decoded in place and handed to the handler | 825 | 825 |
| multicast receive | `vendor/zenoh-pico/src/transport/multicast/rx.c` @ `z_result_t _z_multicast_handle_transport_message(` | the member found by the datagram's address; its frame and fragment handled as the unicast ones are, over the member's row (a second copy of the two bodies above, `static z_result_t _z_multicast_handle_frame(` and `static z_result_t _z_multicast_handle_fragment_inner(`); a JOIN admits or refreshes a member row | 20 | 2,976 |
| establishment, dial | `vendor/zenoh-pico/src/transport/unicast/transport.c` @ `static z_result_t _z_unicast_handshake_open(` | straight-line: InitSyn sent, InitAck read under one connect deadline and its terms taken as the minimum, OpenSyn sent, OpenAck read; no machine | 873 | 873 |
| establishment, accept | `vendor/zenoh-pico/src/transport/unicast/transport.c` @ `z_result_t _z_unicast_handshake_listen(` | the same four messages from the other side | 646 | 646 |
| the transport made | `vendor/zenoh-pico/src/transport/unicast/transport.c` @ `static z_result_t _z_unicast_transport_create_inner(`, `vendor/zenoh-pico/src/transport/multicast/transport.c` @ `z_result_t _z_multicast_transport_create(` | buffers sized by the batch, the ring, the initial TX numbers, the lease | 469 | 616 + 593 |
| lease, unicast | `vendor/zenoh-pico/src/transport/unicast/lease.c` @ `_z_fut_fn_result_t _zp_unicast_lease_task_fn(` | every lease: a peer whose `_received` is still false has expired, else the flag is cleared | 167 | 546 |
| keep-alive, unicast | `vendor/zenoh-pico/src/transport/unicast/lease.c` @ `_z_fut_fn_result_t _zp_unicast_keep_alive_task_fn(` | every lease / 4: a KeepAlive when `_transmitted` is false, then the flag is cleared | 192 | 339 |
| lease and beacon, multicast | `vendor/zenoh-pico/src/transport/multicast/lease.c` @ `_z_fut_fn_result_t _zp_multicast_lease_task_fn(`, `_zp_multicast_send_join_task_fn(`, `_zp_multicast_keep_alive_task_fn(` | the members' `_received` swept as the unicast peers' are, the wake the least lease of any member; the JOIN every interval, through `_send_f` | 0 | 561 + 147 + 269 |

What zenoh-pico has: one transport struct with the kind as a tag, one peer row, one transmit body for
both kinds, one SN arithmetic, one lease rule (a flag set by input, judged and cleared on a period), one
keep-alive rule (a flag set by output), straight-line establishment, and no machine. What it has twice is
the receive of a frame and of a fragment (unicast and multicast copies, identical but for the row type);
the target below has it once.

Totals of the transport area: client 13,951 B in 100 bodies, twin 27,246 B in 129.

## 2. wz's transport, priced by job

Readings: the explain documents of 2026-11-28 (`reports-1128m`, schema 6, transport area, per body,
area-placed lines) for both cases, cross-checked against the whole-body maps of 2026-11-29 (`ts10-api`
11:30, `tt7-client` 12:14). On those readings the twin's transport area is 51,282 B (the coordinator's
later reading for this lane is 44,848 B); the difference is mostly the group's transmit walk becoming the
links' own instance (the whole-body map of 11:30 has one `write_n_msg` of 1,469 B where the 11-28
document has two, 2,367 B), which is why the rows below are named by body and not only summed.

| row | job | wz bodies (area bytes, 11-28; twin unless said) | twin | client | pico twin | pico client |
|---|---|---|---:|---:|---:|---:|
| M | machines: the link's life (`unicast_link`), the session (`session_fsm_unicast`), each reassembly slot, the group's session and each member's machine, all table-engine instances | `run_turn` 940 in 6, `process_event` 923 in 5, `run` 664, `new_in_place` 639 in 5, `lend_event` 594, `enter_states_from_rows` 544, `take_event` 467, `select_transition_from_rows` 447, `initialize` 443 in 6, and the generated tables | 7,978 | 5,155 | 0 | 0 |
| T | the link's transmit | `write_n_msg` 2,367 in 2, `emit_fragment_chain` 1,147 in 2, `dispatch_network_message_in` 886, `write_lent` 535, `flush_conduit` 311, `send_lent_on` 310, `emit_fragments_encoded` 290, the slot lend (`tx_lease` 1,083), the counting writer (`tx_buf` 2,235); and session bodies whose lines the area rule places here (`send_to` 491, `tell` 384, `told` 374, `send_to` 314) | 11,161 | 5,683 | 3,498 | 3,483 |
| GT | the group's transmit | `GroupTx::send_within` 922, `GroupTxStage`'s `admit_reply` 240 and `admit_reply_body` 185, the group's per-kind senders (`multicast_tx` 2,144 in 23: `publish` 233, `retract_from_groups` 180, `acquire_keyexpr` 121, `declare_write_filter` 100, ...), and the reply drains over the group's sink (`drain_declare_replies` 914, `drain_query_replies` 321, `owe_final` 279, `GroupEvents::event` 808) | 6,178 | 11 | (in the 3,498) | 0 |
| U | the link's receive and the link machine's carriage | `UnicastLink::input` 1,699, `UnicastRx::dispatch_datagram` 1,389, `drive_link` 697, `dispatch_copied` 447, `walk_records_in_place` 289, `admit_head_in_place` 185, the link's life read (`walk_on` 155, `phase` 131, `wake_at` 203) | 6,917 | 4,973 | 4,602 | 3,370 |
| GR | the group's receive | `GroupRun::step`'s `{closure#2}` 5,215 (the member walk, its gate, its chains, its JOIN), `sweep_reassembling` 525 | 5,765 | 0 | 3,807 | 20 |
| R | reassembly | `fragment_in_place` 2,748, `ReassemblyDispatcher::init_in` 524, `face_turn`'s slot lines 480, `Slot::end` 410, `census` 362, `lent_in` 129 | 4,935 | 4,157 | in U and GR | in U |
| E | establishment and control | `read_control_in_place` 1,826, `zenoh_hex_to_zid` 678, `init_core` 673, `place_link_session` 500, `record_established_at` 406, `send_init_ack_with_cookie` 350, `send_open_lent` 304, `DatagramPeer::admit` 289 | 6,001 | 4,306 | 10,279 | 5,840 |
| L | lease, keep-alive and deadlines | `TransportTimers::next_due_ms` 1,050, `LinkSession::service_due` 959, `wake_at` 203 | 2,229 | 2,215 | 2,457 | 666 |
| X | the rest (close reasons, stamps) | | 118 | 563 | 2,603 | 572 |
| | **total** | | **51,282** | **27,063** | **27,246** | **13,951** |

pico's establishment row holds its manager, its peer list and its pending peers (`manager.c`, `peer.c`,
`transport.c`); wz holds the same work in its sessions and driver areas, so row E is won on both cases
and is not a target here. pico's X row is its `transport.h` inlines and raweth.

## 3. The duplicated forms

Each is two or more forms of one transport job where zenoh-pico has one (or, for the receive, where
zenoh-pico has two and the target has one).

1. **Two dispatch bodies over the one write walk.** A link's message is dispatched by
   `crates/wz-session-core/src/session_actions.rs` @ `fn dispatch_network_message_in<const STAGED: bool>(`,
   a group's by `crates/wz-session-core/src/transport_tx.rs` @ `fn send_within(`. Both take the
   conduit's lock in the same three ways (wait, try and drop behind a sender, try and wait for room
   within the message's deadline), build the same `FrameEmit` and call `TxRoute::write`; the lock arms
   are written twice. pico: one `_z_transport_tx_send_n_msg_inner`.
2. **Two sets of per-kind senders.** A link's messages are written by the session's senders
   (`send_push_at`, `dispatch_declare_lent`, the reply stage) into `dispatch_network_message_at`; a
   group's by a second set (`crates/wz-session-core/src/multicast_tx.rs` @ `pub enum MulticastTxItem {`,
   `pub fn multicast_tx_publication<R>(`, `pub fn multicast_tx_declaration<R>(`, ...) handed through
   `MulticastTxEncoded` to `crates/wz-session-mcu/src/group_drive/stage.rs` @
   `pub fn push_encoded(&self, message: &MulticastTxEncoded<'_>) -> PushOutcome {` and `fn admit_reply_body(`.
   pico: one `_z_send_n_msg` whose switch on the kind is the only difference.
3. **Two receive gates and two fragment stages over one row type.** A link's frame is gated by
   `crates/wz-session-core/src/drive.rs` @ `fn admit_head_in_place` over the session core's
   `RxConduitWords`, a member's by `crates/wz-session-core/src/multicast_dispatch.rs` @
   `pub fn ingest_frame_by_src_qos(` over the member's own (`rx_sn: crate::sn::RxConduitWords<W>,`, the
   same type); a link's fragment is staged by `fragment_in_place`, a member's by
   `ingest_fragment_by_src_qos` and swept by `crates/wz-session-core/src/multicast_rx.rs` @
   `pub fn sweep_multicast_reassembling<`. The row a link keeps for its one peer (zid, role, the gates,
   the markers rule, the last-heard stamp, the chains) is spread over `SessionCore`, `LinkState`'s
   stamps and the reassembly router; a member's is `PeerSlot`. pico: one `_z_transport_peer_common_t`
   (two receive copies, one per kind).
4. **Three lease forms and two keep-alive forms.** A link's lease is its stamps
   (`crates/wz-session-core/src/session_actions.rs` @ `pub struct LinkStamps {`) read through
   `crates/wz-session-core/src/transport_timers.rs` @ `pub struct TransportTimers {` and judged by
   `crates/wz-session-core/src/drive.rs` @ `pub(crate) fn judge_lease<`, which raises an event of the
   session machine; a member's lease is `last_seen_ms` and `lease_ms` swept by
   `crates/wz-session-core/src/multicast_dispatch.rs` @ `pub fn sweep_with(`; a group's beacon is a due
   time of its own run. pico: the `_received` flag judged on a period, the `_transmitted` flag on a
   quarter of it, for every peer of either kind.
5. **A reassembly router of machines beside the member's chains.** A link's fragments go through
   `ReassemblyDispatcher` (`crates/wz-session-core/src/reassembly_dispatch.rs`), a router of slots each
   a machine of its own over a lent staging area, for a session of one peer; a member's chains are
   staged as a link's since `1a2d074644` (lane twin-sessions, not on this base). pico: one buffer per
   channel of the peer row.
6. **Machines per link.** One link runs the link's life (`crates/wz-session-core/src/link_life.rs` @
   `pub struct UnicastLink {`, the `unicast_link` machine), the session (`session_fsm_unicast`) and a
   machine per reassembly slot; a group runs its session machine and one machine per member row
   (`crates/wz-session-core/src/multicast_dispatch.rs` @ `struct PeerSlot<W: WordCell> {`). Each is a
   table-engine instance, and the runtime's bodies are compiled once per machine type (row M's
   monomorph copies: `run_turn` 780 B beyond its largest, `process_event` 670, `new_in_place` 496,
   `initialize` 330). pico: straight-line code over the fields of the transport and the peer row.

## 4. The target structure

Per `twin-budget.md` section 3.0, L2, and its concurrency rule (shared state holds data; what changes
per call is the call's context):

1. **One transport value per link.** `Transport<R>`: the kind (`Unicast { role }` or `Group`) and the
   role (dial, accepted) as data; the transmit state (`TransportTx`: the SN mint and the conduits) and
   the link's write half (`LinkTx`), which a link and a group already share (`GroupTx` is today the
   group's form of exactly this pair); the limits settled at establishment or at the join; the peer rows
   (one for a unicast link, the members for a group).
2. **One peer row.** `PeerRx<W>` (`crates/wz-session-core/src/peer_rx.rs`, defined first so the group lane builds its member rows on it): zid, whatami, the gates (`RxConduitWords<W>`), the markers rule and
   patch, the last-heard stamp and the lease it is held to, the chains by channel. A unicast transport
   has one, a group's members are its rows; the admit of a frame and the stage of a fragment are one body
   each over a `&PeerRx`.
3. **One transmit path.** Every message, of a link or of a group, is written by the session's one set of
   per-kind senders into one dispatch body (`TxRoute`'s), which takes the conduit's lock in the one way
   the message's class asks and writes with the one walk. The JOIN, KeepAlive and Close are transport
   messages through one control send.
4. **One lease and keep-alive job.** pico's rule on wz's due rows: input sets a peer row's heard flag,
   output the transport's spoke flag; each transport's due row holds the lease period, the keep-alive
   period (a group's beacon is its keep-alive) and the handshake deadline; the one job judges the flags at
   each due and clears them. The wait reads one due per transport (the driver lane's due column).
5. **One reassembly stage.** The chains are the peer row's, found by channel index; one stage appends
   and, on the last fragment, hands the message to the one walk in place.
6. **Machines compiled.** The link's life and the session's machine are one machine per transport
   (an SCXML merge, the owner's and SCE's), compiled per SCE ADR 0168; the member's and the group's
   machines likewise. The table engine is not linked into a shipped image.

## 5. Targets, fixed before the measure

At the finished replacement (all of section 4): the transport area at or under zenoh-pico's in both
cases.

| case | today | wz steps (TR1 to TR5) | with the machines compiled (TR6) | zenoh-pico |
|---|---:|---:|---:|---:|
| `pico-api-coop-nostd` transport area | 44,848 (coordinator) / 51,282 (11-28) | at or under 33,000 | at or under 27,246 | 27,246 |
| `pico-client-coop-nostd` transport area | 27,063 (11-28) | at or under 19,000 | at or under 13,951 | 13,951 |
| receive Ir of a Push (client) | | not up | not up | |

Per row, twin: T and GT together at or under 6,000 (pico's one transmit is 3,498; the session bodies
the area rule places in T are an area move, named and not counted as a cut); U, GR and R together at or
under 8,409 (pico's two receives); L at or under 2,457; E not up; M at or under 1,500 once compiled.
Client: T at or under 3,483 plus its session bodies; U and R at or under 3,370 plus the link machine's
carriage; L at or under 666; M at or under 1,000 once compiled.

## 6. Steps, each one compiling commit

| step | what | deletes | twin (est.) | client (est.) | test, red when | owner seams |
|---|---|---|---:|---:|---|---|
| TR1 | one push body: `TxRoute::push` takes the conduit's lock as the message's class asks (wait, try and drop behind a sender, try and wait for room, try once for a probe) and writes; the link's dispatch and the group's send both call it | the group's lock loop in `send_within`; the link's `stage_and_emit` and its loop | -300 to -500 | -40 to +40 | `group_tx_tests::a_probe_behind_a_holder_is_not_taken_and_asks_the_link_nothing` (the `Once` arm waiting or asking); the group's `behind_a_holder_*` tests keep the other arms | none |
| TR2 | one sender set: a group's messages written by the session's per-kind senders into TR1's body over the group's transport; `MulticastTxItem`, `MulticastTxEncoded`, `GroupTxStage::push_encoded` and `admit_reply_body` go, then the tokio and MCU group loops' items | `multicast_tx`'s encoders and tallies, the stage's second framing | -2,000 to -3,000 | 0 | with the step | twin-sessions R4 (the reply drains over the group's sink) |
| TR3 | one peer row `PeerRx`: the member's `PeerSlot` gate, lease and markers and the link's one row the same type; one frame admit over it | `ingest_frame_by_src_qos`'s gate beside `admit_head_in_place` | -800 to -1,500 | -100 to -300 | with the step | twin-sessions seam 3 (the gate column); one-receive-walk (the walk above it) |
| TR4 | one lease and keep-alive job: flags on the peer row and the transport, judged at each due row | `TransportTimers`' read-under cache and the link's lease deadlines, the member sweep's own walk, the group's beacon due | -800 to -1,500 | -1,000 to -1,500 | with the step | driver lane (the due column, the one wait) |
| TR5 | one reassembly stage: the chains as the peer row's by channel | `ReassemblyDispatcher`'s router of slots for one peer, `sweep_multicast_reassembling` | -2,000 to -3,000 | -1,500 to -2,500 | with the step | frag-rx F3, F4 (after them); the slot machine compiled is F5 |
| TR6 | one transport value per link, machines compiled, the link's life and the session one machine | `SessionCore`'s and `LinkState`'s transport halves as separate holders; the table engine in the image | -6,000 to -6,500 | -4,000 to -4,500 | with the step | SCE ADR 0168 stage 1 (pending in SCE), an SCXML merge (owner) |

Each step names its measurement point in its commit report: both cases built at the step's SHA, the
transport area and the case totals, and the receive Ir of one Push on the client for TR3 to TR5. No
budget or ratchet is raised by any step.

## 6.1 TR1 as built and measured

`3b19beef73`: `TxRoute::push` (`crates/wz-session-core/src/transport_tx.rs` @ `pub(crate) fn push(`) takes
the conduit's lock as the message's class asks (`ConduitTake`: wait, try behind a sender, one try for a
probe) and writes; the link's dispatch and `GroupTx::send_within` both end in it. Main measured twin
612,057 (-585 against the base's 612,642) and client 178,615 (+117 against 178,498). The client's growth
had two causes the code shows: the probe's arm was compiled wherever the heap is (`alloc` and
`session-unicast`), though only a build with probes (`tx-probe`, off in both cases) makes one; and the
message's deadline crossed the call as a cell and was copied back into the frame's emit, though only a
wait for room behind a holder (`tx-held-wait`, off in both cases) spends it. `4481600332` compiles the
probe's arm with `tx-probe` alone and passes the deadline as the frame's own value, a cell only under
`tx-held-wait`. Expected: client back to 178,498 or under, twin no higher than 612,057.

## 6.2 TR4 read against the code: what of the lease job waits on a ruling

The twin's lease row (L) is already under zenoh-pico's (2,229 against 2,457); the excess is the client's
(2,215 against 666), and it is three things:

1. **The handshake's deadline per state** (`crates/wz-session-core/src/transport_timers.rs` @
   `handshake: HandshakeDeadlineTracker,`), where zenoh-pico has one connect deadline in straight-line
   code. The owner ruled on 2026-11-25 that when the link's machine merges into the session's, each
   waiting state owns its step deadline as a delayed event of the chart and the composite opening state
   owns the open bound: so this tracker leaves with TR6, into the chart, and not before.
2. **An exact lease.** wz expires a link a lease after its last receipt
   (`crates/wz-session-core/src/drive.rs` @ `pub(crate) fn lease_deadlines<`), as zenoh does; zenoh-pico
   sets a flag on receipt and judges it once a lease
   (`vendor/zenoh-pico/src/transport/unicast/lease.c` @ `_z_fut_fn_result_t _zp_unicast_lease_task_fn(`),
   so it expires between one and two leases after the last receipt. The exact form needs the receipt
   stamp, the read of the stamps and the cache that keeps the receive from reading them
   (`TransportTimers`' `ReadUnder`); the flag form needs a store per receipt and one periodic judge, and
   is what one lease job over links and group members alike would be (a member's sweep is the same
   judge, `crates/wz-session-core/src/multicast_dispatch.rs` @ `pub fn sweep_with(`). Which form a
   preset keeps is a behaviour on the wire, so it is the owner's (section 6.4).
3. **The keep-alive tick** (`judge_keepalive`), already zenoh-pico's `_transmitted` rule.

Section 6.4 records the ruling that settles this: the exact form, re-armed lazily, for every preset.

## 6.3 TR2 read against the code: one outbound message, two transports

The twin-sessions lane's R4 (tip `4d64aabae9`) settles a group's records through the face sink and keeps
`GroupTxStage` and `MulticastReplySink::send_reply_parts` as the group's transmit; the sender set is this
lane's. Read at the code, both transports already hand their walk the same five things per message, built
twice:

| | the link (`session_actions.rs`) | the group (`multicast_tx.rs`, `group_drive/stage.rs`) |
|---|---|---|
| conduit and channel | `Conduit::new(priority, reliable)` per `dispatch_*_at` | `MulticastTxFraming` then `FrameMeta` (`MulticastTxMeta::group_message`) |
| congestion and express | `QosLevel` read off the message | the framing's `droppable`, `express` |
| size bound | `size_hint(..)` | `MulticastTxEncoded::size` (`encoded_size`, `multicast_tx_bytes`) |
| stats class | `NetworkStatsClass::..` | `MulticastTxTally` |
| body | `as_encoder(&encode_body)` | `ItemBody`, `ReplyBody`, a closure per kind |

The one sender set is one value, `Outbound<'a> { conduit, qos, size, class, body }`, made by one
constructor per kind (push, declare, interest, request, response, final, OAM) in the session core, sent by
the link's dispatch (`dispatch_network_message_at` takes it) and by the group's transmit state
(`GroupTx::send` takes it; droppable and express are read off its `qos` as the link reads them). Steps:

The conduit a message lands on is the transport's, not the sender's: zenoh's one pipeline, which its
unicast and multicast transports share, maps a message by the stages its transport was built with, one
when QoS was not negotiated (`io/zenoh-transport/src/common/pipeline.rs` @
`// If the queue is not QoS, it means that we only have one priority with index 0.`), the message's own
priority otherwise. So every kind takes its priority as a link gives it (a declaration, an interest and an
OAM the Control band; a request and a reply their own `ext_qos`'s; a publication its publisher's), and each
transport maps it by its own conduits (`GroupTx::conduit_of`, the link's `conduit_priority`). A group
framed its declarations on DEFAULT whatever it ran; `f3babbba3b` frames them on the Control band the
group's conduits map, which is the wire zenoh 1.10.2 sends on a group that runs QoS and the same wire as
before on one that does not.

- TR2a (built, `7ddc6afc9c`): `Conduit`, `SizeHint` and `Outbound` in `transport_tx`; `GroupTx` takes an
  `Outbound`; `GroupTxMessage` gone. The stats class stays beside the message (a group's tally has none
  without `transport-stats`). Before it was built the plan read:
- TR2a: `Outbound` and its constructors; the link's `dispatch_*_at` become calls of them. Test: the
  link's frame of each kind is the bytes it was (the existing frame tests), and an `Outbound` of each kind
  names the conduit, congestion and class the old sender did.
- TR2b: `GroupTx::send` takes an `Outbound`; `GroupTxStage::push_encoded`, `admit_reply_body` and the
  callers in `crates/wz-capi-coop/src/engine/group.rs` (20 sites), `registry.rs` (5), `replies.rs`,
  `crates/wz-session-mcu/src/group_drive.rs` and `slot_group.rs` make `Outbound`s; `MulticastTxEncoded`,
  `MulticastTxFraming`, `MulticastTxMeta`, `MulticastTxTally` and the per-kind `multicast_tx_*` encoders
  go.
- TR2c: `MulticastTxItem` (the owned queue's item) and the tokio group loop's `multicast_tx_emit`, the
  last owned form.
- TR2, group half as built: the lent message is `transport_tx::OutboundMessage { outbound, count, body }`
  and its counters' take `transport_tx::TxCount` (band and class, empty without `transport-stats`);
  `MulticastTxEncoded` (and its `size`, which `outbound.size` holds), `MulticastTxTally` and
  `MulticastTxMeta` are gone, and a group maps a band to its conduit by `GroupTxLimits::conduit_of`,
  which its send and its drop count read alike. The link half: the link's `dispatch_*` hand
  `dispatch_network_message_at` one `OutboundMessage`, the group's per-kind constructors become the
  session's, and the link's count rides in its `TxCount`.
- TR2 as built (link and group, main's rulings of 11-29): every message, a link's or a group's, is
  counted on the band of the conduit its frame rides (after the non-QoS clamp; a group by
  `GroupTxLimits::conduit_of`), so `TxCount` keeps only the class. Each kind is framed by one
  constructor of `OutboundMessage` (`publication`, `query`, `reply`, `response_final`,
  `declaration`, `interest`, `oam`), which the link's senders and the group's `multicast_tx_*` share.
  `MulticastTxItem` and its owned emit are gone: an owned message is the link's `NetworkMessage` in an
  `owned_send::OwnedSend` (channel and, for a publication, band), framed for the link and the group
  by `owned_send`; reply-ness is `NetworkMessage::is_reply`, read off the message, which the tokio
  reply gate asks.

## 6.4 The ruling on the lease and the merged machine (owner-delegated, 2026-11-29)

The question put: should the lease and the keep-alive be delayed events of the one merged chart in
zenoh-pico's flag form, for every preset or only zenoh-pico's, and should a member's lease and the
group's JOIN beacon be the same events on its rows. Decided:

1. **One lease rule for every preset: exact expiry one lease after the last receipt** (the zenoh
   protocol's semantics), as a delayed event of the one merged chart re-armed lazily. A receipt only
   stores the instant the peer was heard (one word, no timer operation on the receive path: the same
   receive cost as zenoh-pico's flag); the `lease` event fires at heard plus lease and, if heard moved,
   re-arms for the time left, else expires the peer. The keep-alive is the same pattern on the transmit
   side: an event at the start of a quarter lease that sends a KeepAlive only if nothing was sent since
   (zenoh-pico's `_transmitted` rule, which `judge_keepalive` already is). No preset split, no second
   form.
2. **A member's lease and the group's JOIN beacon are the same events** on the member rows
   (`PeerRx`) and the group row of that chart: a member's lease is a peer's lease, the JOIN beacon is
   the group's keep-alive with its advertisement as payload. One compiled transport machine serves a
   unicast link and a group (TR6 compiles one machine with rows of both kinds).

Until SCE ADR 0168 stage 1 compiles the chart, the rule is a due column with the same lazy re-arm: the
link's lease and keep-alive due is a word of the link the driver lane's one wait reads, written by
whatever may bring a deadline earlier (a lease adopted, a stamp changed through its door, a duty armed
or lowered, the declaration watch begun) and read anew at the due itself. TR4 is that column (section
6.5).

## 6.5 TR4 as built (link side)

The link's lease and keep-alive due is a word of the link (`crates/wz-session-core/src/session_actions.rs`
@ `due_ms: R::Word,`), the column the driver lane's one wait reads, re-armed lazily: a receipt or a frame
stores its stamp and nothing else; a door that may bring a deadline earlier (a lease adopted, a stamp
changed, a duty armed or lowered through `set_lease_armed`, `arm_keepalive`, `stop_keepalive`, the
declaration watch begun) re-arms it to be read at the next step; at the due the timers read the
deadlines, judge what has passed and hold what is left. `TransportTimers`' per-step comparison of what
the deadlines were read under (the move count and the two armed flags) and the link's move count are
deleted: a step before the due compares one word. A re-arm written while the timers read is kept by a
reading mark the hold must find (`begin_due_read`, `hold_due`). The group's members and beacon are the
group lane's, on `PeerRx` (section 7), built so (`aaceb5925a`, `3d42024b18`, `145f2809bd`): the group's due
holds its beacon (a `join_interval_ms` after the last JOIN, the group's keep-alive), its members' first
lapse and its chains' first deadline; a member's receipt stores its heard stamp in its `PeerRx` and
nothing else; an admission or a JOIN that restates a lease lowers the table's one first lapse
(`MulticastDispatcher::first_lapse_ms`), and each step's end states the due of the three; at that lapse one walk judges
each member's lease a whole lease after it was heard (`MulticastDispatcher::sweep_one` over a
`LapseWalk`) and reads the next lapse of those left, whatever the step read, in the direct form's step
(the due a word of the group's row) and the MCU pump alike (the pump's tick sweep is gone).

## 6.6 TR2c, TR3 (link side) and TR5 read against the code after TR2b

- **TR2c.** The owned item (`MulticastTxItem`) and its standalone emit (`multicast_tx_emit`,
  `multicast_tx_emit_lent`, `multicast_tx_emit_offer`, which mint numbers outside any transmit state)
  are on neither measured image: the twin's explain holds no `multicast_tx_emit*` body and no
  `MulticastTxItem` encoder of its own. Their callers are the tokio group pipeline (owned items through
  `GroupTx` since TR2a), the MCU end-to-end harness (`crates/wz-mcu-multicast-e2e/src/lib.rs` @
  `multicast_tx_emit_offer(offer, &mut tx_sn, &peer, &mut scratch, &mut |datagram| {`) and tests. Deleting
  the emit is a second transmit walk gone from the tree, not from either case; it is ordered after the
  steps that move bytes on the cases.
- **TR3, link side.** A link's one peer row is today the session core's gates, the link's receipt
  stamp and, on the frag-rx lane's branch (`twin-driver-1128` `504e6e1550`, not on this base), the markers
  rule written when the Open is admitted (`rx_fragment_markers`). Holding them as one `PeerRx` edits the
  same fields that commit adds, so it is built after that commit is on this branch.
- **TR5.** One reassembly stage for a link's one peer is the frag-rx lane's F3 (the chain found by its
  channel's index in a one-peer router, not by a walk) and F4 (one room test), built on its F1 and F2,
  with the slot machine compiled (F5, SCE ADR 0168). It is the same seam; taken here it would be a second
  writer of `fragment_in_place`. The client's reassembly row (4,157 B against zenoh-pico's 825 inside its
  receive) is closed there.

## 6.7 TR5 and TR3 as built (link side)

- F1, F2, F6 taken from the frag-rx lane (`0dbd70f9b0`, `8fd473e0c3`, `05bef93e91`, their Change-Ids kept).
- **F3, read and not built.** A one-peer Router's census (`ReassemblyDispatcher::census`) is already the
  walk of its slots by channel: `OnePeer::is` answers `true` as a constant, so the peer compare and its
  key fold away, and the Router's slots are the session's chain buffers (`SESSION_REASSEMBLY_SLOTS`, the
  per-peer quota, two). A slot per channel would need a slot for each of a QoS session's sixteen
  channels, chain buffers zenoh-pico does not keep either (one per reliability per peer); so the walk of
  two slots is the channel's index, and there is nothing left of W8 to take.
- **F4** (`0707395de2`): `ChainStaging::append_fitted` stages bytes `fits` admitted; the lent and owned
  arenas stage them without asking the room again; the Router's `stage` uses it. One room test a
  fragment.
- **TR3, link side** (`28ba0cbd98`): the session core's gates and its chains' patch level are one
  `PeerRx` (`peer`), seeded and cleared together. The receipt stamp stays the link's
  (`LinkStamps::last_inbound_at`): a session that aggregates links keeps a lease per link, which one
  instant on the peer's row would merge.

## 6.8 TR6: the merged chart (`sources/session/proposed/transport.scxml`)

SCE answered that the merged chart is wz's document to write and SCE's to review and compile (ADR 0168
stage 2). The document is one machine for every row of the one transport: a unicast link with its
session, a multicast group, a member of a group. It sits one directory below the documents the C11 lane
and the code generation read (`scripts/c11-lane.sh` @ `mapfile -t SOURCES < <(LC_ALL=C ls sources/*/*.scxml)`),
so no lane generates it before SCE takes a delay computed from host-written words; it moves up beside the
machines it replaces, and those four are deleted, at the SCE pin move that generates it.

### What each hand-written path becomes

| today (hand code or machine) | in the chart |
|---|---|
| `unicast_link.scxml` `Idle`, `Dialing`, `Handshaking`, `Up`, `Backoff`, `Held`, `Departing`, `Closed` | `Idle`, `Dialing`, `Opening` or `Accepting`, `Established`, `Backoff`, `Held`, `Departing`, `Closed`; a link that ended passes `Released`, where the host classifies (next endpoint, wait, end, face gone) as it does today |
| `session_fsm_unicast.scxml` `Init`, `LinkOpening`, `Opening{SentInitSyn,GotInitAck}`, `Accepting{AwaitingInitSyn,SentInitAck}`, `Established`, `Closing`, `Closed` | `Idle`, `Dialing`, `Opening{SentInitSyn,GotInitAck}`, `Accepting{AwaitingInitSyn,SentInitAck}`, `Established`, `Closing`, `Released` |
| `link_life::UnicastLink`'s dial deadline (`open_timeout_ms`) and `wake_at` | `Dialing`'s `dial.timeout` (`dial_ms`), then `give_up_dial` and the host's classification |
| `link_life::UnicastLink`'s handshake deadline (the dial's, carried) | `Opening`'s `open.timeout` (`open_bound_ms`), the composite's bound |
| `link_life::UnicastLink`'s backoff end (`redial_ms`) | `Backoff`'s `backoff.over` (`backoff_ms`) |
| `session_timeouts::HandshakeDeadlineTracker` (one deadline per handshake state, armed when the timers first see the state), raised by `TransportTimers::fire_due` | each waiting state's own delayed send, cancelled on its exit: `init_ack.timeout`, `open_ack.timeout`, the accept's two steps; the composites' bounds `open.timeout` and `accepting.inactivity_timeout`; `Closing`'s `closing.timeout` |
| `drive::lease_deadlines`, `drive::judge_lease`, `transport_timers::check_link_deadlines`'s lease half, `start_lease_monitor`/`stop_lease_monitor` | `Established`'s `lease.check` armed on entry and cancelled on exit, re-armed by the guard `heard_ms !== armed_heard_ms` for `heard_ms - armed_heard_ms` |
| `drive::keepalive_deadlines`, `drive::judge_keepalive`, `LinkState::end_keepalive_tick`, `LinkStamps::keepalive_tick_at`, `start_keepalive_worker`/`stop_keepalive_worker` | `Established`'s `keepalive.tick`, re-armed by `sent_ms !== armed_sent_ms`, else `send_keep_alive` and a whole interval |
| `LinkState`'s due word (`DueWord`) written by `TransportTimers` | the compiled machine's earliest pending delayed send, which the host stores in the same word (SCE's due seam), and SCE's timer entry the host calls when it passes |
| `session_fsm_multicast.scxml` `Idle`, `LinkOpening`, `Running`, `Stopped` | `Idle` (`group.create`), `GroupOpening`, `GroupRunning`, `GroupStopped` |
| the group's JOIN beacon due (the group's run in `crates/wz-capi-coop/src/engine/group.rs`, its stage's `write_join`) | `GroupRunning`'s `join.tick` (`join_interval_ms`), `send_join` |
| `multicast_peer.scxml` `Free`, `Discovered`, `Active`, `Expired` | `Idle` (`member.discovered`), `MemberActive`, `MemberExpired`; `member.recycle` back to `Idle` |
| `MulticastDispatcher::sweep_with` (a walk of every member row for a lapsed lease) | each member row's `lease.check`, the same rule as a link's peer (`PeerRx::lapse_due_ms` is the instant it fires) |

### The hand code the compiled form deletes

- `crates/wz-session-core/src/session_timeouts.rs`: `HandshakeDeadlineTracker` (the per-state deadline
  table); `SessionTimeouts` stays as the bounds the host states, written into the chart's data.
- `crates/wz-session-core/src/transport_timers.rs`: `TransportTimers` (`next_due_ms`, `fire_due`,
  `check_link_deadlines`, `read_link_due`); what remains is the host's store of the machine's due in the
  due word and its call of the timer entry.
- `crates/wz-session-core/src/drive.rs`: `lease_deadlines`, `LeaseDeadlines`, `judge_lease`,
  `check_lease_deadline`, `lease_wake_deadline`, `keepalive_deadlines`, `KeepaliveDeadlines`,
  `judge_keepalive`, `check_keepalive_deadline`, `keepalive_wake_deadline`.
- `crates/wz-session-core/src/session_actions.rs`: `LinkState::end_keepalive_tick`,
  `LinkStamps::keepalive_tick_at`, the `lease_armed` and `keepalive_armed` flags (the states are the
  duties), the due's `rearm` on arming and lowering a duty (a state's entry and exit arm and cancel).
- `crates/wz-session-core/src/link_life.rs`: `UnicastLink`'s deadline fields (`LinkTimes`), `wake_at`,
  and the input that turns a passed deadline into an event; the value becomes the host of one row of
  the one machine.
- `crates/wz-session-core/src/multicast_dispatch.rs`: `sweep_with` and the per-member engine instance
  of `multicast_peer` (group lane's file; its member rows become rows of this machine).
- The four documents `sources/session/unicast_link.scxml`, `session_fsm_unicast.scxml`,
  `session_fsm_multicast.scxml`, `multicast_peer.scxml` and their generated forms under `out/`, and with
  them the table-engine instance each runs (row M of section 2, the monomorph copies of section 3 item 6).

### Questions the document puts to SCE's review

1. How a field the host writes without an event (`heard_ms`, `sent_ms`) is bound: a receipt must store
   one word and touch no timer.
2. `sce:requires` on a `<send>` and a `<cancel>` (the keep-alive's, absent without
   `transport-keepalive`), or the form SCE prefers for a delayed send a feature removes.
3. The due seam's shape: the earliest pending delayed send as one value of the session's clock, and the
   entry that fires what has passed.

## 6.10 The ruling on one machine per transport (owner-delegated, 2026-12-03)

The question put (section 8): is a transport one machine, and of what. 6.4 already ruled that one
compiled machine serves a unicast link and a group. This ruling fixes the machine's shape and when the
code may stop waiting for it. Decided, by the statechart's own composition rules (Harel 1987, sections
2 and 6; W3C SCXML 1.0, sections 3.3 and 3.11), whatever the cost:

1. **One document, one instance per row.** `sources/session/proposed/transport.scxml` is the one
   transport chart. Each row of the face table that is a transport (a unicast link with its session, a
   group, a member of a group) runs its own instance, and the row's kind is the event that starts the
   instance (`link.open` or `link.taken`, `group.create`, `member.discovered`, as the document's `Idle` reads
   them today). The rows' number is
   known only at run time, so they are instances, not parallel regions of one session-wide instance:
   a parallel region is static.
2. **A link and its session are one machine, by refinement.** The session's handshake states are
   substates of the link's `Opening` and `Accepting`, its `Established` and `Closing` are the
   link's. Two charts that trade events over an internal queue to hold one life are retired: one life,
   one configuration, one set of delayed sends (the 2026-11-25 ruling on deadlines per state is this).
3. **What two kinds share is one superstate, not two copies.** A unicast peer and a group member are
   both a peer heard on a lease (6.4 item 2): `lease.check` and its lazy re-arm are written once, on a
   superstate both `Established` and `MemberActive` sit in. The keep-alive and the JOIN beacon share
   the transmit-side superstate the same way, the beacon's payload being the group's advertisement.
   The document as written holds `lease.check` in `Established` and the member's lapse apart; it is
   restructured to this before SCE's review.
4. **The host's words are data, not events.** `heard_ms` and `sent_ms` are written by the host with no
   event and no timer operation (6.8 question 1); the chart reads them in guards. The due seam is the
   earliest pending delayed send as one value of the session's clock (6.8 question 3).
5. **Compiled, not interpreted.** The chart ships as SCE's compiled form (ADR 0168; its delayed sends
   wait in the slots of the amendment of 2026-12-17). Deleting the four documents it replaces, their
   generated forms and their table-engine instances is the replacement's completion condition, read
   under the owner's ruling of 2026-12-17 on structural replacements: once the replacement is
   finished, no image carries both. Its steps land as they are ready, so an intermediate step may run
   one kind of row on the chart and another on its old machines (a unicast row before a group's), and
   each step's measured deltas go into the replacement's register row
   (`deploy/size-steps/register/WW-E.toml`).
6. **The contract is zenoh-pico's.** The chart adds no behaviour a preset can see beyond what 6.4
   already ruled; a capability that removes a delayed send (`transport-keepalive`) removes it by
   `sce:requires` on the `<send>` and its `<cancel>` (6.8 question 2), not by a second chart.

What waits and what does not. The code that does not depend on the compiled form goes now: a member
row's columns, the admission's one compare before the scan and the per-row resets (`multicast-parity.md`
MP2, its row half) are written over `PeerRx` as they would be under the chart, with the member's
machine still the table-engine instance it is today. The instance's replacement by a state byte of the
compiled chart (MP2's machine half, U5-7) is part of TR6's pin move. Until that move, TR4's due column
stays the one wait's source.

## 6.9 TR2c read to the code: the second group transmit path is the MCU pump's

The standalone emit is not only scaffolding. The MCU group pump (`crates/wz-session-mcu/src/group_drive.rs`
@ `pub struct MulticastPump<'a, C: ClockSource, T: GroupTransport, const MAX_PEERS: usize> {`) sends in one
of two forms: through a stage it was given (`staged`, which ends in `GroupTx`, a build with the heap and
the push codec and no session slot), or by its own numbers and scratch buffer (`tx_sn`, `tx_scratch`,
`tx_backlog`) through `multicast_tx_emit_offer`, which frames each datagram outside any transmit state:
the heap form by `multicast_tx_emit`, the fixed-memory form by `multicast_tx_emit_lent`. The fixed-memory
MCU node (`crates/wz-mcu-multicast-e2e/src/fixed.rs`) and every pump a holder starts without a stage
(`wz_session_lwip::run_multicast_session`) take the second form. One transmit path for groups is the pump
with one `GroupTx` in every build, which deletes:

- `MulticastPump`'s `tx_sn`, `tx_scratch` and the unstaged drain, and the `staged: Option<..>` branch
  (the pump always holds its transmit state);
- `multicast_tx_emit`, `multicast_tx_emit_lent`, `multicast_tx_emit_offer`, `MulticastTxFrames` and
  `MulticastTxPut`'s lent framing, and the tests that held those three framings to each other;
- the JOIN's own read of `tx_sn` (`encode_join_into_slice(params, tx_sn, ..)`): the JOIN advertises
  `GroupTx::advertise`, as the staged form already does.

What it needs, in this order:

1. A `GroupTx` the fixed-memory profile can hold: a `SessionRuntime` over the group's driver with no
   heap, the driver lending its transmit slot (`tx-lend-only`), as a link's driver lends its own. The
   group's driver implements the link driver's surface only in a build with the heap, the push codec and
   no session slot today (the module `driver` of `group_drive`)
   (`crates/wz-session-mcu/src/group_drive/driver.rs` @
   `impl<T: GroupTransport, P: GroupTxPace> BoxedLinkDriver for GroupDriver<T, P> {`).
2. The pump made with its transmit state on every profile, its pull seam drained through it
   (`GroupTx::send_at_once`, a socket with no room a congestion answer the backlog holds today).
3. The member simulator of the MCU end-to-end harness (`crates/wz-mcu-multicast-e2e/src/lib.rs` @
   `multicast_tx_emit_offer(offer, &mut tx_sn, &peer, &mut scratch, &mut |datagram| {`) sending through a
   `GroupTx` of its own, and the session-lwip tests likewise.
4. The emit and its types deleted.

Step 1 is a runtime-coop change of the group driver's no-heap surface; it is the step the rest waits on.

### As built (TR2c, steps 1-4)

- **The driver's port.** The group's driver is one generic type over how it reaches the socket, its
  host's wait and its slots (`crates/wz-session-mcu/src/group_drive/driver.rs` @
  `pub struct GroupLinkDriver<L, P, S: TxStore> {`). The port is the weak handle on the link the
  face shares (the heap stage's, `GroupDriver<T, P>` is that alias) or the transport its one holder
  lends for the length of a call (`LentPort`), and the slots are the heap's or a store of fixed size
  (`FixedTx`, one datagram without a batch window, `SESSION_TX_SLOTS` with one, one more with the
  hold). The held frames are a `heapless::Deque` in every build.
- **One transmit state.** The stage's body is `GroupTxCore` (`group_drive/tx_state.rs`), in every
  profile; the heap stage is an `Rc` of it. The pump's own is `GroupTransmit`
  (`group_drive/lent_tx.rs`): `GroupTxCore` in `CoopRuntime<C, LentDriver>`, its driver in a cell of
  the heap or, on the slot profile, in a `DriverSlot` (`crates/wz-session-core/src/session_slot.rs`
  @ `pub struct DriverSlot<D: 'static> {`), whose sink is the runtime's `SlotSink`.
- **The pump.** `MulticastPump` holds `PumpTx`: its own `GroupTransmit`, or the holder's stage
  (`MulticastPump::new_shared`, which replaced `attach_tx_stage`), or nothing where the heap refused
  the transmit state, which is a session lost at its open. `tx_sn`, `tx_scratch`, `TxBacklog`, the
  unstaged drain, `attach_stats` and `with_stats` are gone; the counters are the transmit state's
  (`MulticastPump::stats`). The JOIN advertises the walk's numbers in every build. On the slot
  profile a pump is made only in a cell of `MulticastSlots`, beside its driver's place; the
  synchronous loop and the task forms are the heap profile's.
- **The callers.** The MCU end-to-end member, the lwIP tests' peers and the FreeRTOS demo's member
  send through a `GroupTransmit` of their own.
- **Deleted.** `multicast_tx_emit`, `multicast_tx_emit_lent`, `multicast_tx_emit_offer`,
  `MulticastTxFrames` and the lent framing's refusal type, with the tests that held the three
  framings to each other: there is one framing. What they proved of the band, the chain and the
  compression is held of `GroupTx` (`session_actions/bundle_tests.rs`, `group_tx_tests`).
- **The reply writers.** A group's replies and declarations are written by the lent writers a link
  uses: `MulticastReply::Response`, `MulticastTxReply` and `ReplyBody` are gone; an owned
  `Response` a handler built is queued as its owned item.

Not measured here: the multicast 3500 B receive Ir and the client size are the main session's to
read on the merged branch.

## 7. Seams

- one-receive-walk (`capi-c-engine-1128`): the record view, the walk (`pull::hand_records`), the sink.
  This lane does not edit the walk; TR3 and TR5 hand the walk a frame or a rejoined message as they do
  today.
- twin-sessions, group as face rows (`twin-sessions-1128`): the group's row, turn, wait and fan-out
  (R1 to R3 landed there), the reply drains (R4), the walk's columns (seams 2 and 3). TR2 is the transmit
  below their fan-out; TR3 is the gate their seam 3 names, taken after it.
- frag-rx (`twin-driver-1128`): F2 (the markers rule in the session core), F6; F3, F4 next. TR5 builds
  on them.
- driver (`driver-1129`): the face table, the supervisor, the one wait and the due column. TR4's due
  rows are what that wait reads.
- codec: the generated codec. Not this lane's.
- Files this lane edits that others read: `crates/wz-session-core/src/transport_tx.rs`,
  `session_actions.rs` (the dispatch body only), `multicast_tx.rs`, `multicast_dispatch.rs` (TR3),
  `transport_timers.rs` and `drive.rs`'s lease bodies (TR4), `reassembly_dispatch.rs` (TR5),
  `crates/wz-session-mcu/src/group_drive/stage.rs` (TR2).

## 8. What this document does not claim

- Every byte figure of a step is an estimate from the code; the rows of section 2 are read off two
  explain runs whose SHAs differ from this base.
- Row T's session bodies and the area rule: moving a body to its area is not a cut and is not counted
  as one.
- TR6 needs SCE's compiled machines (ADR 0168, the delayed sends of its stage 2 class). The machine's
  shape is ruled in section 6.10.
