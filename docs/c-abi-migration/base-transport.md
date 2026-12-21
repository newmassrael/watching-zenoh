# The client case's transport area against zenoh-pico

Status: in progress, 2026-11-28.

What wz's transport area costs in `pico-client-coop-nostd` against zenoh-pico's, body by body,
the steps that take the form out, and why the steps not taken were declined. Current figures are
the size register's (`docs/size/README.md`, generated from `deploy/size-steps/register`); the
tables below are the reading of 2026-11-27 the steps were chosen from, and the estimates are
estimates.

The case is `wz-capi-pico` without its defaults, `os-host,link-udp`, profile `capi-nostd`: one
thread, the dial face alone, the four send behaviours beyond zenoh-pico's transport off
(`tx-probe`, `tx-expiry-run`, `tx-fragment-credit`, `tx-held-wait`), `transport-qos` off.
The reading is the size ledger's explain document of 2026-11-27 (case total 205,921 B against
170,500 B): the transport area is 28,108 B in 146 bodies against zenoh-pico's 13,951 B in 100. A
body's bytes are those of its lines the area rule places here, so a body inlined across areas is
counted in each by its lines.

## 1. The table

zenoh-pico's functions are its 1.10.2 build of the same capabilities (`vendor/zenoh-pico`), read
off the same document. "wz - pico" is the row's difference. The verdict names the kind of the
difference: **form** (overlapping layers, generic copies, inline copies, over-generalisation, a
value moved) or **work** (a behaviour wz has and zenoh-pico does not).

| row | job | wz bodies (bytes in the area) | wz | zenoh-pico functions | pico | wz - pico | verdict | step |
|-----|-----|-------------------------------|---:|----------------------|-----:|----------:|---------|------|
| T1 | the session, link and slot machines' runtime | `Turn::run` 1,269, `exit_states_from_rows` 643, `enter_states_from_rows` 544, `select_transition_from_rows` 447, `Turn::take_microstep` 379, `exit_interpreter` 254, `UnicastLink::input` 190, `Engine::run_turn` 468 in 3, `Engine::new_in_place` 353 in 3, the `EngineHost` hooks, queue and store | 5,777 | none as a body: the handshake is straight-line code in `_z_unicast_handshake_open` (T3) | 0 | +5,777 | form: over-generalisation (the general turn for three machines of the reactive class) and generic copies (793 bytes of per-machine monomorphs beyond each one's largest) | S-SCE |
| T2 | receive: a datagram's units and a frame's records | `UnicastRx::dispatch_datagram` 1,727, `drive::dispatch_copied` 466, `CoopEngine::link_turn` 398, `drive::walk_records_in_place` 289 and its record closure 59, `CoopEngine::drive_link` 88, `place_session_with_router` 35, `take_input` 8 | 3,070 | `_z_unicast_process_messages` 332, `_z_unicast_handle_frame` 329, `_z_unicast_recv_t_msg` 322, `_z_link_recv_t_msg` 281, `_zp_unicast_read` 277, `_z_unicast_client_read` 225, `_zp_unicast_read_task_fn` 206, `_z_unicast_handle_transport_message` 191, `_z_link_recv_t_msg_cap_flow_stream` 176, `_z_unicast_update_rx_buffer` 168, four more 83 | 2,590 | +480 | form: overlapping layers (the link's datagram reader, the unit's dispatch and the record walk are three bodies where pico's read and process are two) | none: the receive's hot path |
| T3 | receive: control messages and the handshake's answers | `drive::read_control_in_place` 2,034 (`decide_admitted` and `judge_handshake_step` inlined), `dispatch_control_in_place` 153, `credential_identity::zid_is_bound` 144, `LinkLease::reserve` 76, `ext_chain::read_walk` 53 | 2,460 | `_z_unicast_handshake_open` 873, which also builds and sends the InitSyn and the OpenSyn | 873 | +1,587 | work, about 600 to 1,000: what zenoh's establishment checks and pico's does not (the peer's region name and remote bound, read and refused when malformed; the node's admission of a link and the `MaxLinks` close; a dial's expected peer; the stray-message policy and its replay of a held answer); form, the rest: every role's and extension's decision compiled into one inlined body | W1 to W4 |
| T4 | receive: fragments | `drive::fragment_in_place` 2,152 (1,277 of it the rejoin router's lines), `ReassemblyDispatcher::init_in` 187, `Slot::end` 148, `turn_slot_engine` 127, `start_slot_engine` 77, `engine::lend_session`'s lines 64 | 2,755 | `_z_unicast_handle_fragment_inner` 825 | 825 | +1,930 | form: over-generalisation (a router of slots, each a machine of its own, over a lent staging area of two 4 KiB chains, for a session of one peer, where pico appends to one buffer per reliability); the behaviour is the same (sequence gaps, the start and drop markers of a negotiated patch, `vendor/zenoh-pico/src/transport/unicast/rx.c` @ `if (_Z_PATCH_HAS_FRAGMENT_MARKERS(peer->common._patch)) {`) | B4 |
| T5 | timers: lease, keep-alive, handshake deadlines | `LinkSession::service_due` 891, `UnicastTransport::due_ms` 712, `drive::keepalive_deadlines` 511, `drive::deliver_session_event` 164, `LinkSession::init_in` 105, `zp_send_keep_alive` 86, `stamp_rx_activity` 18 | 2,487 | `_zp_unicast_failed_result` 195, `_zp_unicast_keep_alive_task_fn` 192, `_zp_unicast_lease_task_fn` 167, `_zp_unicast_send_keep_alive` 93, `_z_send_keep_alive` 30 | 677 | +1,810 | form: the driver's write reports and the companion carriage compiled for a runtime none of whose drivers has them (B1); inline copies (the lease's deadlines read inline in both `fire_due` and `next_due_ms`); work, about 400 to 700: the watch of the peer's initial declarations (the `reliable-gap-reconnect` policy), the application layer's wake, a deadline per handshake state where pico has one connect deadline | B1 (built), B2, W5 |
| T6 | send: the dispatch | `dispatch_network_message_in::<false>` 1,599 and its closure 10 | 1,609 | `_z_transport_tx_send_n_msg_inner` 1,341, `_z_send_n_msg` 459 | 1,800 | -191 | won; the Control barrier is still compiled on one conduit (form) | B5 |
| T7 | send: the writer and the link's slot | `write_n_msg` 1,498, `emit_on_link` 216, `flush_conduit` 169, `send_lent_on` 168, `TxLease` 416 in 10 bodies, `batch_link` 107, `try_encoded_len` 93, `write_vle_u64` 91 in 2, `CountTxBuf` 72 in 6, `drain_conduits` 59, `batch_door` 24, six more 71 | 2,984 | `_z_link_send_t_msg` 300, `_z_send_n_batch` 260, `__unsafe_z_prepare_wbuf` 86, `__unsafe_z_finalize_wbuf` 72, `_z_transport_start_batching` 66, `_z_transport_stop_batching` 39 | 823 | +2,161 | form: overlapping layers (each frame a slot the link lends, `TxLease`, written through `&dyn TxBuf`, with a counting pass, `CountTxBuf` and `try_encoded_len`, before the writing one) where pico writes into the transport's one batch buffer | B3 |
| T8 | send: fragments | `emit_fragment_chain` 643, `send_fragment`'s writer 175, `emit_fragments_encoded` 145, `send_fragment` 123 | 1,086 | `_z_transport_tx_send_fragment` 433, `__unsafe_z_serialize_zenoh_fragment` 247 | 680 | +406 | form: the chain planned from the message's encoded length and each fragment lent a slot of its own (the credit and the stop fragment are off here) | with B3 |
| T9 | send: control messages | `send_control_lent`'s writer 376, `send_open_syn` 231, `send_init_syn` 151, `write_init` 102, `send_close_with_reason` 69, `send_control_lent` 68, `send_close_frame_with_reason` 53, `encode_open_head_into` 36, the close reasons 35 | 1,121 | `_z_transport_tx_send_t_msg` 408, `_z_unicast_send_close` 112, `_z_send_close` 60, `_z_send_t_msg` 54, `_z_transport_tx_send_t_msg_wrapper` 11 (and the sends inside `_z_unicast_handshake_open`, T3) | 645 | +476 | form: a lent writer per control message; work, about 50 to 100: the Open stages the remote bound the session decided | with B3, W1 |
| T10 | network messages written inside the transport's writers | `dispatch_declare_lent`'s writer 1,177, `send_push_at`'s writer 220, `lent_push::write_push` 171, `dispatch_interest_lent`'s writer 58, three codec writers 52 | 1,678 | none here: pico encodes them in its codec area | 0 | +1,678 | form: inline copies of codec and session work, placed here by the writer's file; moving them is an area move, not a cut | none |
| T11 | engine bodies that carry transport lines | `CoopEngine::place_link_session` 634, `replay::told` 393, `CoopEngine::send_on_links` 374, `Retract::tell` 178, `faces::pay_held` 62, `DirectSink::drain_pushes` 50, `RegistryOf::dispatch_to` 48, six more 104 | 1,843 | none here: pico's are in its sessions area | 0 | +1,843 | form: inline copies of `session_actions` lines in the cooperative engine's bodies | none in this lane |
| T12 | establishment | `record_established_at` 476, `init_core` 470, `derive_initial_sn::absorb` 182, `LinkState`'s drop 63, `release_link` 30, `link_driver_open` 17 | 1,238 | `_z_new_transport` 647, `_z_unicast_handshake_listen` 646, `_z_unicast_transport_create` 469, `_z_transport_peer_unicast_add` 326, `_z_new_peer` 311, `_z_unicast_open_peer` 156, `_z_unicast_open_client` 17 | 2,572 | -1,334 | won | none |
| T13 | pico's manager, peers, pending peers, SN helpers, multicast and raw-Ethernet entries | none here: wz holds them in its sessions and driver areas | 0 | 57 functions, the largest `_z_pending_peers_copy_from_locators` 301, `_z_conduit_sn_list_copy` 173, `_z_pending_peers_move` 167 | 2,466 | -2,466 | won | none |
| | **total** | | **28,108** | | **13,951** | **+14,157** | | |

### 1.1 The two shares

| share | rows | bytes |
|-------|------|------:|
| form, the losing rows | T1 to T5, T7 to T11 | about 16,350 to 17,100 |
| of which the statechart runtime (SCE's) | T1 | 5,777 |
| of which attribution, an area move only | T10, T11 | 3,521 |
| of which the receive's hot path, no step | T2 | 480 |
| of which wz's to walk | T3 to T5, T7 to T9 | about 6,550 to 7,300 |
| work, the losing rows | T3, T5, T9 | about 1,050 to 1,800 |
| the won rows | T6, T12, T13 | -3,991 |

## 3. The steps, by expected bytes on this case's transport row

Work steps follow the owner's ruling of 2026-11-27: a behaviour zenoh-pico does not have is a
Kconfig capability of its own (`deploy/wz-config.toml`, `[[capability]]` with
`upstream_off = ["zenoh-pico"]`, as `tx-probe` and `tx-expiry-run` are), off in the zenoh-pico
preset, its key path refused by a build without it. That holds for a behaviour seen on the wire
too: the preset's contract is zenoh-pico's.

| step | rows | kind | what | expected | receive Ir | before it |
|------|------|------|------|---------:|------------|-----------|
| S-SCE | T1 | form, SCE's | the reactive turn, exit paths beside entry paths, `process_event` out of line and the per-machine halves folded (`docs/size/win-budget/size.md` section 6.4; the reactive turn of branch `sz-transport2`, section 10.3) | -1,000 to -1,100 (section 7.3 corrects -2,000 to -2,900) | none per sample | an SCE session |
| B3 | T7, T8, T9 | form | for a single-threaded lend-only build, a frame written in place into the link's one batch slot held for the batch: no counting pass (`CountTxBuf`, `try_encoded_len`), no per-frame `TxLease`; a fragment written into the same slot. Split by its lines into B3a to B3d (section 5.3) | -640 to -1,105 | none (send only) | B3a, B3b and B3d built; B3c declined (sections 5.5, 7.2) |
| B4 | T4 | form | for a session of one peer, the rejoin of a fragment chain into one lent chain per reliability, with the slot machine kept (P8) and the router's ingest folded into it. Split into B4a and B4b (section 5.3) | -350 to -650 | none per sample (a fragment is the cold path) | built as section 5.6 corrects it (5.7) |
| B1 | T5 (and T7's `emit_on_link`) | form | the four write facts of a link driver (whether it reports its writes, its last write, a class carried apart, that carriage's last write) compiled only with `link-wire-reports`, which only the tokio runtime names | -350 to -500 | lower: no clock read and four indirect calls fewer at each keep-alive deadline read; two fewer at each frame handed over | **built** (section 4) |
| W1 | T3, T9 | work | the handshake's regions: the peer's region name and remote bound read and refused when malformed, the bound the session decides and stages on its Open | -250 to -450 | none | **built** (section 6.1) |
| W5 | T5 | work | the watch of the peer's initial declarations (its deadline in the lease, its expiry in `judge_lease`) | -250 to -400 | none | **built, changed** (section 6.2): form, not work; a feature only the tokio runtime names |
| W2 | T3 | work | the node's admission of a link (`LinkAdmission`, `LinkLease`) and the `MaxLinks` close | -200 to -400 | none | **built** (section 6.3), under the capability `link-admission` |
| B2 | T5 | form | the lease's deadlines read once, out of line, for `fire_due` and `next_due_ms` | -150 to -300 | none: both readers run only when a held reading no longer holds | **built** (CT2, section 7.1) |
| W4 | T3 | work | the stray-message policy's replay of a held answer | -100 to -200 | none | **stopped** (section 6.4): already a switch, the policy's domain |
| B5 | T6 | form | no Control barrier on one conduit | -60 to -150 | none | merging `sz-transport2` |
| W3 | T3 | work | a dial's expected peer (the InitAck's zid against the node the dial was made for) | -80 to -150 | none | **stopped** (section 6.5): the MCU shell's dialer names it; its split is the shell's step |

Together, the wz steps (B and W) are about -2,430 to -4,305 on the row with B3 and B4 as section
5.3 splits them (-2,850 to -4,850 before that reading), S-SCE another -2,000 to -2,900; the rest of
the gap is attribution (T10, T11) and the hot receive walk (T2).

## 4. B1 as built

`link::BoxedLinkDriver`'s four write facts (`reports_wire_writes`, `ms_since_wire_write`,
`carries_apart`, `ms_since_wire_write_for`) exist only with `wz-session-core`'s
`link-wire-reports`, which only `wz-runtime-tokio` names. Without it `emit_on_link` marks the
line at every frame handed over, as zenoh-pico sets its transmitted flag at every write it flushes
(`vendor/zenoh-pico/src/transport/common/tx.c` @ `static z_result_t _z_transport_tx_flush_buffer(`),
and the keep-alive deadline is counted from the establishment and the tick alone. The feature's
comment in `crates/wz-session-core/Cargo.toml` and the tests of
`session_actions::bundle_tests::link_stamps` hold both builds.

## 5. B3 and B4 read line by line

The two steps' bytes lie in lines inlined into `write_n_msg` and `fragment_in_place`, which the
explain document places by body and owner but not by line. They are read here in a library with
line tables: the `capi-nostd` build of `wz-capi-pico` of 2026-11-27, disassembled with
`objdump -d -l --inlines`, each instruction's bytes given to the line of the read body that holds
it, the deepest such line of its inline stack. That build is not the case: it has threads (its
locks and SN counters are atomics), the accept side, `tx-fragment-credit`, the probe and a
`ManyPeers` Router, and its source is main before B1. Its figures are its own; what only it has
is said where it matters. The case's library carries no line tables, so no line of the case is
read here.

### 5.1 `write_n_msg` (1,557 bytes in that build; 1,498 in the case's transport area)

| part | bytes |
|------|------:|
| **join the frame the conduit holds open** (`batch.stage.lent`) | **514** |
| the window's test and the open slot taken out of the stage | 54 |
| its holder found (`with_batch_holder`, one record read) and the holder-gone arm | 42 |
| picked up as a lease (`TxLease::pick_up`) | 53 |
| the frame's reliability read off its first byte | 45 |
| the message written (`TxSink`, `write_body`) | 45 |
| joined: the count, and the slot put down again (`keep_open`) | 92 |
| not joined: the roll-back 26, the record and the count cleared 27, the frame sent (`send_lent_batch`, inlined) 130: of it 52 the lease copied whole into the callee's parameter, 37 the emit call, 41 the lease's drop test and give-back call | 183 |
| **the congestion ask** (`congested_within`) | **113** |
| **the lend's budget and band** | **29** |
| **lend a slot and write a frame** (the `with_conduit_link` closure) | **672** |
| the lend (`lease_on`, the `acquire` call, the `None` test) and a window slot's shortness | 55 |
| the SN minted (an atomic add in that build, a cell in the case) | 42 |
| held to the budget (`hold_to`) | 40 |
| the envelope and the message (`encode_frame_envelope_into`: the `begin_frame` call, `TxSink`, `write_body`) and its answer | 130 |
| a window's frame kept open: the window's test 11, the stale-record arm 41, the frame counter 3, `tx_slot_spare` and its test 22 (accept side only), `keep_open` and the record 70, the count 18 | 165 |
| a frame sent whole: the emit call | 38 |
| the lease's drop at the closure's end (the sent test and the give-back call) | 80 |
| the SN handed on, the frame counter, the closure's own lines | 122 |
| **the lend-only answer** (refusals, the chain's call, the SN given back) | **156** |
| **entry and exit** | **73** |

The lease is per-frame code in four places of this one body: picked up 53, put down 64 and 70,
copied 52, dropped 41 and 80, 360 bytes; the holder record that says which link lent the open
frame is 42, 19, 41 and 13 more, 115 bytes. Around the body, in the case: `TxLease::acquire` 149,
the lease's `TxBuf` table 267, its drop glue 33. The counting pass is the fragment chain's alone (a
lend-only frame asks for the whole budget and measures nothing): `emit_fragments_encoded` 145,
`try_encoded_len` 93, `CountTxBuf`'s table 72, 310 bytes in the case.

### 5.2 `fragment_in_place` (3,581 bytes in that build; 2,152 in the case's transport area)

| part | bytes |
|------|------:|
| **the Router's ingest** (`ingest_keeping`, `judge`) | **2,594** |
| the chain's machine driven and the chain delivered (`drive_open_chain`): `finish` 481 with the delivery closure 113, the stage's append 255, the rest 179 | 915 |
| a chain opened (`admit_chain_start`): the staging's `acquire` 237, the quota's count 228, the open chain written 111, a full pool's policy (`make_room`) 80, the chain's key 58, the bound 38, the rest 110 | 862 |
| a continuation admitted (`admit_continuation`) | 240 |
| the open chain found (`find_active`) | 185 |
| the chain markers | 100 |
| the rest of `judge` and the slot ended | 292 |
| **the facts read in one hold** (a lock in that build, a cell in the case) | **158** |
| **the head's gates, the events and the reports around the ingest** | **829** |

Of the Router's 2,594, about 360 are `ManyPeers`' own: the peer comparison in the quota's count
and in `find_active` (105 and 117), the peer key written into the open chain (58) and a full
pool's eviction (80), which a `OnePeer` Router refuses at once. The case's Router has none of
them, so this build cannot say which lines hold the case's 1,277 router bytes; it says where a
fold can cut. The search for the open chain, the free
slot and the quota's count are three walks of the same two slots; the `Judged` and `admitted`
answers carry a slot index and an outcome between `judge`, the two admissions and the drive; the
delivery is compiled once, but `finish` keeps two hand-up orders (released first for a kept or
lent chain, after for a borrowed one).

### 5.3 The steps, split by what the lines hold

| step | what | expected | send Ir | receive Ir | before it |
|------|------|---------:|---------|------------|-----------|
| B3a | **built** (commit "Borrow the open frame's lease into its send"): the open frame's lease lent to `send_lent_batch` by reference, so a message that does not join the open frame copies no lease whole (the 52 of 5.1) | -40 to -55 | lower: one 56-byte copy fewer on that message, no call added | none | built |
| B3b | the conduit's open frame written where it lies: one write cursor over the slot's memory, the one `TxBuf` table of a lent frame, which the lease holds as a field, so neither the pick-up nor the put-down copies the frame's state (its change read in 5.4) | -150 to -250 | lower | none | **built** (5.5) |
| B3c | the slot held for the batch: a single-conduit lend-only link lends the batch one slot, and a frame that does not join leaves before the next opens in it, as zenoh-pico's batch does; no per-frame `acquire`, no holder record | -250 to -500 | lower: no lend per frame | none | **declined** (section 7.2) |
| B3d | the chain's length read off its first fragment's run (`BodyWindow` counts the message's position already): no counting pass, so `emit_fragments_encoded`, `try_encoded_len` and `CountTxBuf`'s table leave the lend-only build | -200 to -300 | none (a chain only) | none | **built** (section 7.2) |
| B4a | one open chain per reliability in a `OnePeer` Router: the slot is the reliability's index, so no search, no free-slot walk and no quota count | -150 to -250 | none | none per sample (a fragment is the cold path) | a line reading of the case's own Router |
| B4b | the ingest one body: the admissions and the drive without the `Judged` and `admitted` hand-offs, one hand-up order | -200 to -400 | none | none per sample | B4a |

B3 is -640 to -1,105 by these lines, below the earlier -800 to -1,300 at both ends; B4 is -350
to -650, below the earlier -600 to -1,000. None of the steps touches the receive's hot path (a
frame's records are walked as before), and none adds a call to the send path.

### 5.5 B3b as built

`FrameCursor` (private to `tx_lease.rs`) is the one `TxBuf` of a lent slot; `TxLease` and
`OpenSlot` hold it and lend it as `&mut dyn TxBuf<Error = CodecError>` (`TxLease::frame_mut`,
and `OpenSlot::frame_mut`, unsafe). A cursor reached by `&mut FrameCursor` could be swapped
between two leases by safe code, which would send one slot with another's lengths, so it is never
lent as its own type. The join (`write_n_msg`) writes through `TxSink::new(open.frame_mut())`
where the stage keeps the open slot; only a frame that does not take the message is picked up for
`send_lent_batch`. `HeldSlot`, `TxLease::hold` and `TxLease::resume`, which no sender called,
are gone.

### 5.6 B4 read on the case, and B4a's premise corrected

The case's explain report (`explain-pico-client-coop-nostd.json`, 2026-11-27, pin `6a881c21dad1`)
gives each inlined byte to the source file, the owner, of the line it came from, and no finer: it
splits a body by file, not by line. What it gives of the receive's fragment path:

| where | bytes |
|-------|------:|
| `drive::fragment_in_place`, by the file of its lines: `reassembly_dispatch.rs` (the Router) 1,199, `drive.rs` 699, `chain_staging.rs` 625 (counted in the sessions area), `session_drive.rs` 111, `sn.rs` 103, `byte_cells.rs` 96, its own 61, `peer_init_caps.rs` 38, `driver_loop.rs` 33, `runtime_cell.rs` 26, `qos.rs` 24 | 3,015 |
| the Router out of line: `ReassemblyDispatcher::init_in` 187, `Slot::end` 148 (and 70 of the staging's), `abort_rejected_channel` 67 and 7 | 479 |
| the slot machine: the SCE engine of `ReassemblySlotPolicy` (`run_turn` 151, `new_in_place` 111, `initialize` 66), `turn_slot_engine` 24, 46 and 57, `start_slot_engine` 26 and 31 | 512 |

So the case's Router is 1,199 bytes inside the fragment path, not the 2,594 of the threaded build of
5.2: its `ManyPeers` lines and its lock are not in the case, as 5.2 expected.

**B4a as 5.3 states it is not built: its premise does not hold.** Under `OnePeer` a chain is still
keyed by its channel, the reliability and the priority (`ChainKey::matches`): a session that
negotiated QoS interleaves the fragments of two priorities of one reliability, each on its own
sequence numbers, as zenoh's transport keeps a defragmenter per channel. The slot cannot be the
reliability's index without ending one priority's chain when the other opens, a behaviour the
preset's peer (a router with QoS) can reach. zenoh-pico keys by reliability alone because it
negotiates no QoS; wz does, so that cut would be a narrower behaviour, not a smaller form.

**B4a, corrected: one walk of the slots answers the three questions.** `judge` walks the slots for
the open chain of the fragment's channel (`find_active`); a first fragment walks them again for the
peer's count (`peer_chain_count`) and a third time for a free slot (`Iterator::position(Slot::is_free)`
in `admit_chain_start`). One pass over the same slots gives all three: the slot of the channel's
open chain, the first free slot, and the count of open chains of the peer (under `OnePeer` the open
slots, `OnePeer::is` being constant). `judge` takes that answer, and `admit_chain_start` takes the
free slot and the count from it instead of walking. The quota stays first (§5.M), the eviction of
`make_room` stays `ManyPeers`'s alone. Expected -80 to -150 of the Router's 1,199; receive Ir: a
first fragment walks once instead of three times (the cold path). Tests: the existing quota, pool
and continuation tests of `reassembly_dispatch` hold the behaviour; a new one counts, over a
`OnePeer` Router of two slots, that a continuation finds its chain with the other slot free and a
start refused on quota leaves both slots as they were.

**B4b** stands as 5.3 states it, after the corrected B4a.

### 5.7 B4a and B4b as built

**B4a**, "Answer a fragment's slot questions in one walk", as 5.6 corrects it. `census` walks the
slots once and answers `SlotCensus { active, free, of_peer }`: the slot of the open chain on the
fragment's channel, the first free slot and the peer's open chains (under `OnePeer` the open
slots, `ChainKey::same_peer` being constant there). `ChainKey::matches` became `on_channel`, read
only for a chain of the same peer. `judge` takes the census, `admit_chain_start` reads the quota
and the slot from it, and `abort_channel` reads its `active`; `find_active` and the quota's count
went (`peer_chain_count` stays for the tests, over the census).

What `apply_chain_boundary_markers` asked: a `First` on a channel whose chain is open evicts that
chain before the start is admitted, so the census taken before it is stale in two answers. The
rules now take and give the census, and an eviction answers `SlotCensus::ended`: no chain on the
channel, the evicted slot free if it is below the first free one, and one chain fewer the peer's,
which is what a second walk would find, since `Slot::end` frees the slot whichever way the machine
answers. Without that a restart in a full pool would be refused as one, and a restart at the quota
on the quota.

Tests (`one_peer_tests`): `one_walk_finds_a_continuations_chain_and_refuses_a_start_past_the_quota`
(red if the walk answers the free slot as the chain's, or its count misses an open chain) and
`a_restart_in_a_full_pool_at_the_quota_takes_the_slot_it_ended` (red if `ended` keeps the slot
taken or the count). The quota, pool and marker tests of `reassembly_dispatch` hold the rest, and
`peer_chain_count`'s callers now read the census's count. Expected as 5.6 says, -80 to -150 of
the Router's 1,199; a first fragment walks the slots once instead of three times.

**B4b, corrected: `Judged` stays.** The case's explain report (5.6) places the Router's lines
inside `fragment_in_place`: `judge`, both admissions and the drive are inlined into the one body,
and only `init_in`, `Slot::end` and `abort_rejected_channel` are out of line. Inlined, `Judged`
and the admissions' answers are values the compiler keeps in registers, not hand-offs through
memory, and `Judged` is what lets the five places a judgement ends a chain (the drop marker, the
two aborts of a continuation, a machine that disagrees, a refused stage) share one call of
`Slot::end`; ending each where it is judged would be five call sequences for one. So 5.3's
"without the `Judged` and `admitted` hand-offs" is not a smaller form here. What was built,
"Release a delivered chain's slot in one order":

- `finish` delivers and then releases the slot, whichever hand it took: a kept or lent chain's
  staging is taken out of the slot before the delivery as before, so the release after it only
  turns the slot's machine, and the delivery holds the Router borrowed, so it cannot see the
  order. The branch on `released_first` and the second call of `Slot::end` go.
- Each admission answers only what it decides: `admit_continuation` `Result<(), Judged>` (its
  slot is the one it was handed), `admit_chain_start` `Result<usize, IngestOutcome>`; `judge`
  pairs the slot with whether the chain starts. Source only; no bytes expected.

Expected -20 to -60 of the Router's 1,199 (one call of `Slot::end` with its slot's address and
one branch), well under 5.3's -200 to -400, whose share was the hand-offs. Receive Ir: one branch
fewer at a completed chain. Test: `a_kept_chain_holds_its_buffer_until_the_delivery_drops_it`
now holds that a kept chain's slot machine is back at `Empty` after the ingest (red if the one
release after the delivery is skipped for a kept chain, which `active_chains` alone cannot see,
the chain having left the slot before the delivery).

## 6. The work steps as built

Each work step follows the owner's ruling of section 3 and the shape of the send's four
(`tx-probe` and its siblings): the session core's feature, on by default, which the tokio engine's
runtime keeps whatever is named; the pico ABI's capability of the same name (`deploy/wz-config.toml`,
`upstream_off = ["zenoh-pico"]`), forwarded by `wz-capi-pico`, `wz-capi-core` and
`wz-capi-coop`; off in the zenoh-pico preset and on in the profiles `host-peer`,
`host-peer-ext` and `host-peer-raweth`. A step whose reading here did not match the code is
changed or stopped, and the reason is written under it.

### 6.1 W1, the handshake's regions (`handshake-regions`)

Without the feature neither region extension is read: each is one the build does not know, which
zenoh-pico's decoders skip as they skip any extension that is not mandatory
(`vendor/zenoh-pico/src/protocol/codec/transport.c` @ `z_result_t _z_init_decode_ext(`), and
neither is.

- the readers of a chain, held or read where it lies (`inbound::ExtChainRead`), answer the
  region and the bound as none whatever the entries hold, so an InitSyn or an InitAck with a
  malformed region name and an Open with a bound of neither value refuse nothing, and the session
  holds no region and no bound of its peer; the walk of a chain read in place keeps no answer for
  either (`ChainAnswers`), and the slot profile's keeper keeps neither entry;
- the acceptor's admission of the OpenSyn's bound and the decision of the bound announced on the
  Open (`decide_local_remote_bound`) are not compiled into the dispatch, so no bound is decided and
  none is announced, as zenoh-pico's Open carries none;
- a build that stages no handshake extension (`ext_chains_cfg`) writes its Open with no chain;
  a build that holds the chains keeps their staging of the bound, which shares the patch level's
  place in the chain machinery (`ext_chain::StagedExt`): with nothing decided it stages none.

`south-subregions` implies the feature, a bound decided by a rule being one announced. The receive's
hot path is untouched: every line removed reads a handshake message. The tests that hold it are the
readers' (`inbound::control_read_tests`) and the lent Open's
(`session_actions::bundle_tests::lent_handshake`), each stating what both builds read and write,
run without the feature by two legs of `scripts/lib/nondefault-tests-gate.sh`.

### 6.2 W5, the watch of the peer's initial declarations (`declaration-sync-watch`)

**Changed from the table.** The watch begins on the first event an engine notes of a session
(`SessionLinkActions::note_declare_finals_in`), and only the tokio runtime notes them
(`crates/wz-runtime-tokio/src/session_glue.rs` and `src/session/mod.rs`); the cooperative engine,
and so every build of the case and of the C libraries over it, never does, so its progress
stays at the "no engine notes" mark and the watch never runs there, whatever the policy and the
limit say (`DECLARATION_SYNC_RX_NO_PROGRESS_MS` already reads "Only the tokio engine reads it").
The row's bytes are code no driver of those builds can reach, which is B1's kind and not a
behaviour a capability would switch: a capability turned on in a profile would compile a
watch that still never runs. So it takes B1's shape: the session core's feature, a default, named
by the tokio runtime alone.

Without it the session keeps no progress word, an event noted begins nothing, the lease's
deadlines are its expiry alone (`drive::LeaseDeadlines`), `judge_lease` judges no watch, and no
quiet window settles an accepted link's sync under `until-declarations-synced-when-begun`, as
with the window at 0. The test that holds it is
`session_actions::bundle_tests::link_stamps::a_build_without_the_declaration_watch_wakes_for_the_lease_alone`,
run without the feature beside the line-mark row of `scripts/lib/nondefault-tests-gate.sh`; the
watch's own tests are compiled with the feature only.

What is left: a statement of `DECLARATION_SYNC_RX_NO_PROGRESS_MS` is still taken by a build that
reads it nowhere. Its refusal by name is the limit's `read_by`, which names a capability, and this
is not one; it waits for an engine of the C library that notes the peer's declarations.

### 6.3 W2, the node's admission of a link (`link-admission`)

The capability is the one the peer lane declared (`deploy/wz-config.toml`, `link-admission`,
taken here by `git cherry-pick` of its commit and of its test fix, the same changes as on the
integration branch): it gates the cooperative engine's admission, the arena row and the install in
each link's handshake, and turned on nothing of the session core, whose half stayed compiled into
every build with an allocator, the dial-only case included. This step is that half: the session
core's feature of the same name, a default, which `wz-runtime-coop`'s `link-admission` and the
tokio runtime name. Without it:

- a link carries no lease (`SessionLinkActions::link_lease`), and the install, the three
  questions the handshake asks (`link_admitted`, `link_admitted_for_remote`, `link_confirmed`),
  the room check, the `MaxLinks` refusal and the release are not compiled; the node a link's
  admission was asked about (`link_admission_node`), which the engine reads of a listening
  session's faces either way, is none;
- the dispatch asks nothing, so every link that ends its handshake is a face of its own;
- a peer's `MaxLinks` Close before the establishment is a Close like any other. A build with it
  reports the link refused (`DriverLoopOutcome::LinkRefused`) only on a link whose node admits it,
  one that carries a lease: every link of a tokio peer or router, and a cooperative session's only under
  its `link-admission` policy, off by default as upstream's pico has it.

The node's tables (`link_admission::LinkRegistry`, `LinkBook`) and the tie rule stay in
`link_admission`, ungated: they are the node's, which a build that links none of the session's
questions does not instantiate. The test is
`session_actions::bundle_tests::unicast_transport::a_peers_max_links_close_is_a_refused_link_only_where_links_are_admitted`,
which states both builds, and a link with and without a lease in the build with it, and runs
without the feature in a leg of
`scripts/lib/nondefault-tests-gate.sh`; the engine's own tests of one face to a node and of a
face per link are the peer lane's (`tests::one_face`, `tests::one_thread::listen`).

### 6.4 W4, the replay of a held answer: stopped

**Stopped, as the code has the switch already.** `ignore-and-replay` is a value of the
`handshake-stray-message` policy, and a policy's values are build switches of their own: each is
allowed by its Kconfig symbol (`deploy/Kconfig.policies`,
`WZ_POLICY_HANDSHAKE_STRAY_MESSAGE_ALLOWS_IGNORE_AND_REPLAY`), and an allowance a build does not
state keeps the default alone where nothing selects a policy after the build
(`policy::policy_defaults_only`, no `policy-selection`). Where the domain leaves the value out the
replay is compiled out already: the session holds no answer
(`session_actions::HELD_ANSWER_SLOTS` is 0, so `held_answer` is an array of none and a lend-only
writer holds nothing, `holds_answer`), `resend_held_answer` answers at once, and where the domain
is the one value `fail` the policy is read as that constant (`policy_binding::Bound::get`), so
`judge_handshake_step` folds to zenoh-pico's own verdict, the attempt ended on a message out of its
step (`vendor/zenoh-pico/src/transport/unicast/transport.c` @
`_Z_ERROR_RETURN(_Z_ERR_MESSAGE_UNEXPECTED);`), with neither `ignore` nor the replay reachable.

The zenoh-pico preset selects no policy (its `config-policy` is off, the one door of the pico ABI
that names `policy-selection`), so its domain is the default alone and the case links none of the
replay; a profile whose door selects policies (`host-peer-ext`, `config-policy`) keeps
every value. A capability beside the allowance would be a second switch of the one value, so none
is added. The row's estimate was read before this domain was: if the case's line reading still
shows a body of the replay, the domain the case was built with is the thing to read, not a new
switch.

### 6.5 W3, a dial's expected peer: stopped

**Stopped, as the cut is not the transport's.** No key path of the pico ABI names a node a dial
is made for: the cooperative engine of the C library sets no expectation, so a capability would
switch nothing a program can ask for. The expectation is a property of the dialers that dial for
a node, which is B1's and W5's shape (the session core's feature, named by them): the tokio
runtime's mesh (`crates/wz-runtime-tokio/src/accept_loop.rs` @ `actions.expect_peer_zid(zid);`)
and the MCU shell's dialers, whose connect manager dials a directory's nodes
(`crates/wz-session-mcu/src/connect_manager.rs` @ `self.dialer.dial_for(&locator, zid)`;
`crates/wz-session-mcu/src/dial.rs` @ `actions.expect_peer_zid(zid);` and
`crates/wz-session-mcu/src/slot_host.rs` @ `opened.actions.expect_peer_zid(zid);`).

That shape does not take the check out of the case: the cooperative engine names the shell's
`dial` (`crates/wz-capi-coop/Cargo.toml`, its `wz-session-mcu` line), which is where its session
core takes the opening role from (`dial = ["wz-session-core/connect-endpoints",
"wz-session-core/session-unicast-open", ...]` in `crates/wz-session-mcu/Cargo.toml`), and the
shell's `dial` compiles its dialers, which set expectations, so it would name the feature for
every build that dials, the case's included. The step that cuts it is the shell's: its dial for a
node (`dial_for` and `dial_expecting` of `dial.rs` and `slot_dial.rs`, the expected zid of
`slot_host`'s `dial`, the connect manager's directory) made a feature of its own that names the
session core's, which the images that dial a directory name, and the cooperative engine taking
the opening role from the session core directly. It reaches the MCU images and the lwIP host, so
it is not built in this lane.

## 7. Later steps on the case, and what is left

The D9 ruling (`docs/size/steps/size-steps.md` 8, item 6) placed seven `wz-session-core`
modules in the transport area as zenoh-pico places the same work (`link_life.rs`,
`chain_staging.rs`, `session_init_params.rs`, `unicast_transport.rs`, `datagram_peer.rs`,
`peer_init_caps.rs`, `session_timeouts.rs`), so the row went over its ratchet by attribution.
The steps below were read off the case's own inline frames (the size ledger's
`frames-pico-client-coop-nostd.json.gz`, `size_ledger_gate.frames_bytes`: each byte of a body
given to the deepest frame that holds it), at `cd4e64b41a` (2026-11-28).

### 7.1 The timers, the link life and the fragment stage (CT1 to CT4, built)

- CT1: the earliest timer by two-word compares (`earlier(a, b)` of two `Option<u64>` instants:
  the one present, or the least, never an absent one, which `Option`'s own order puts first) in
  `next_due_ms` and `read_link_due`, where an array iterator and a `min` fold stood.
- CT2 (B2): `lease_deadlines` and `keepalive_deadlines` one out-of-line body each, read by the
  wait and by the check.
- CT3: a link's times converted to microseconds once where the link is built (`TimesUs::of`),
  the wake read once per input, the walk past an endpoint one body for the five arms that take it.
- CT4: the fragment's staging one out-of-line body for both paths of the drive.

### 7.2 B3c declined, B3d built

**B3c** (the slot held for the batch) is declined: -100 to -170 B against a change of the driver
seam (a send that hands the slot back) and of `TxLease::pick_up`'s SAFETY argument. A lent slot is
the link's from `tx_slot_send` on and goes back to its pool once its bytes are written
(`BoxedLinkDriver::tx_slot_send`, `link.rs`), which is why a frame asks for its slot again. The
holder record (`LentRecord`) is how a leaving link finds the slots it lent
(`move_lent_batches_off`), how a link's drop gives back a slot a session left held
(`impl Drop for LinkTx`), and in every build the SAFETY argument of `TxLease::pick_up`; taking it
out under one link moves an unsafe contract.

**B3d** ("Admit a fragment chain on its first fragment's write") reads the chain's length off its
first fragment's run, so the counting pass (`emit_fragments_encoded`, `try_encoded_len`,
`CountTxBuf`) leaves the lend-only build. What its first reading left out, and the built form
keeps:

- the chain asks three things before its first byte leaves, in this order, between the first
  fragment's write and its emit (`TxRoute::admit_chain`): the reassembly cap, the probe's lane
  (`tx-probe`) and the first fragment's credit (`tx-fragment-credit`, which has no give-back), so
  a message past the cap spends no credit;
- every end before the first fragment leaves gives the frame's SN back once, so no refusal before
  a byte leaves a gap in the reliable ring;
- a write refused for another reason than room is the encoder's (`SendWireError::Codec`), not
  want of a slot; the group's lent chain (`multicast_tx_emit_lent`) is measured the same way.

### 7.3 S-SCE: the per-machine copies, a request to SCE

On the frames, the bodies of SCE's Rust runtime (`vendor/sce/backends/rust/runtime/src`) are
4,895 B, and 259 B more are inlined into wz bodies. Three machines are built:
`SessionFsmUnicastPolicy`, `UnicastLinkPolicy` and `ReassemblySlotPolicy`.

| per-machine body (`engine.rs`) | copies | bytes | beyond the first |
|-------------------------------|-------:|------:|-----------------:|
| `run_turn` | 3 | 156, 156, 156 | 312 |
| `new_in_place` | 3 | 121, 121, 111 | 232 |
| `process_event` | 2 | 164, 164 | 164 |
| `initialize` | 3 | 66, 66, 66 | 132 |
| `execute_transition_content` | 3 | 80, 44, 48 | 92 |
| `queue` | 2 | 67, 70 | 67 |
| `store` | 2 | 57, 57 | 57 |
| `enter_state` | 2 | 136, 44 | 44 |
| total | | | **1,100** |

One body already, whatever the number of machines: `run` 664, `enter_states_from_rows` 544,
`take_event` 467, `select_transition_from_rows` 447, `exit_active` 235, `exit_states_from_rows`
191, the rest under 100 each.

**The request.** The per-machine bodies differ in the policy's constants (the workspace's length,
the tables' address, an event's id), not in their steps. SCE generates each as one body over the
engine's core reached as the trait object `run_turn` already hands `Turn::run` (its ADR 0135),
with the machine's constants as a `'static` description the generated code passes, and keeps per
machine only what is typed by the machine: the conversion of its event and the binding of its
payload. The families are those of the table; `new_in_place` writes constants but for the policy,
so its per-machine part is the policy's write. It saves up to the 1,100 bytes of copies beyond the
first, all in this area (-1,000 to -1,100 on the row), at a pin move. Receive Ir 0: the sample's
path tells no machine an event, and a reassembly slot's turn is the fragment's cold path.

This corrects section 3's S-SCE estimate, which counted all of the copies (about 1,900 B) and a
share of the shared bodies. Below that are the shared bodies' forms, SCE's to read (`take_event`
and `run` the largest). The compiled machines of `api-twin-budget.md` (B1) take this place.

### 7.4 Candidates read but not built

| candidate | where | bytes the frames show | why not yet |
|-----------|-------|----------------------:|-------------|
| one dial readied per input | `UnicastLink::input`: `dial_row` inlined six times (21 to 27 each) | about 150 | after CT3 lands: with `walk_on` out of line two of the copies leave, and the rest is a choice of the arms' shape that the frames of the new build should be read for first |
| the two classes' limits in one pass | `record_established_at`: `settle_tx_limits` 425, of it `batch_mtu_for` 270, the loop over two reliability classes written out | 100 to 200 | establishment runs once; the loop's body is unswitched on the peer's caps (the comment at `batch_mtu_for`), so the cut needs a build to see |
| the kernel's fields written in place | `init_core`: two 122-byte `ptr::write` and one of 30 | 100 to 150 | which fields they are needs the build with names; it is the sessions area's `write_fields!` |
| a datagram peer's address compared as stored | `datagram_peer::admit`: the derived `SocketAddr` equality 98 | 50 to 80 | driver-adjacent; the stored form of the peer's address is the driver's |

### 7.5 R-1: the write buffer split by owner

`wz_session_core::tx_buf` is the write buffer's primitives (as zenoh-pico's `_z_wbuf_*` in
`src/protocol/iobuf.c`, placed in language) and the message writer and count (as zenoh-pico's
codec). The split is a module boundary, since the ledger places a line by its file's owner:
`tx_buf` (language) keeps the buffers and the sink's byte writes, `tx_buf::encode` (codec) the
message writer (`WireWrite`, `write_body`, `wire_body`) and the count, re-exported by `tx_buf`
(`deploy/size_ledger.json`). The VLE writer's body stays the sink's one out-of-line body in
`tx_buf`: made a forward to a body in `encode`, the forward would be inlined at every encoder's
VLE write and its bytes placed in the forward's file, an inline family at every site
(`deploy/inline_copies.json`). The VLE's encoding is already the codec's, in SCE's runtime
(`codec::encode_vle` under `write_vle_inner`).

### 7.6 The open's refusals (sessions area)

S1 (`impl From<ArenaRefused> for OpenError`) makes every reserving step of the open answer the
arena's refusal in the place the open returns, where a cold maker wrote a 104-byte `OpenError`
into a slot of the open's frame and the `?` copied it. The main session then ruled that a refusal
names its endpoint by its role and its row of the config (`EndpointAt`) and not by a copy of its
text; the text is read where it is printed, from the config row it came from
(`CoopConfig::endpoint_text`, `EndpointRefusal::reads_as`), and the C ABIs' result codes stay
what they were (built as R1 to R3: `EndpointRefusal` is `Copy`, `WalkRefusal` is gone).

Declined on their premises:

- **`lend_session`'s writes (391).** 228 of them are the region's description written by
  `place_seqs` (`bounded.rs`), unrolled by LLVM over the description's constant lines: per line a
  `lea` and the sequence's base, then its length and room as one merged 64-bit store
  (`movabs`, `mov`). A loop would carry the same facts as data (a `SeqPlace` a line) beside its
  body; the length's zero is already merged into the room's store. The rest are the key arena's
  handle (`join_keys`, 35, and `over`, 48) and the lodgings' heads (69), each written once. No
  form takes them out at a smaller size; they go only with N6's offsets (open-next 3).
- **`byte_cells_of` (284).** Its lend is out of line since open-next's N1 bytes (`5af56285f1`:
  `TableLender::cell_spans` is `#[inline(never)]` and `Arena::cell_spans` is written into it);
  what is left at each table of buffers is the call and `CellSpans::table`. The figure is of the
  base before it.
- **`live_on_link` (11 copies, 230).** Each copy is the hold's call (`hold_dial`), its `None`
  test and its drop's call, 5 to 50 bytes, the least a hold that runs `f` in the operation's own
  body can be; out of line, `f` would be called through a pointer, a stack contract rule in every
  image and an indirect call on each operation. The other families of the two owners with more
  than one copy are smaller still (`within` 88 bytes beyond the first copy, `let_go` 75,
  `drop_pump` 65, `tables_mut` 53, `dispatch` 38), each on the read or the put path.
- **`KeyFacts::of` (two copies, 341 and 268).** One is in `declare_subscriber_on_wire`, the
  other in the receive's `event` (`hand_lent_push`, `pinned::new`, `from_origin`): out of
  line, every Push would pay a call. Not taken.

**What sets the size now.** On a 64-bit target an `EndpointRefusal` is about 40 bytes: `EndpointAt`
16 (a row is a `usize`, the index type of `DialEndpoint` and the session's texts) and `Refusal`
24, which `GroupLocatorError`'s `&'static str` keys (`BadValue`, `KeyNotCarried`) set. An
`OpenError` is no smaller than its arena's refusal either (`ArenaRefused::Lend`'s `LendRefused`,
about 24). Rows of `u16` would take 8 bytes off each refusal and cost a conversion at each site
that names one; a key of `GroupLocatorError` held as a small enum would take `Refusal` to a few
bytes. Neither is taken here: the first is a measure for the main session's next reading, the
second is `wz-session-core`'s group grammar, outside this lane.
