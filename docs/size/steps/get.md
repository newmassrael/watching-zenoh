# One get, by instructions, against zenoh-pico (replacement GET)

Kind: a structural replacement, `GET`, of the get's instruction cell (register rows
`deploy/size-steps/register/GET-1.toml` to `GET-3.toml`). Status: design, 2026-12-22, lane `get-1222`, read at
origin/main `4727cc1049`. No code is changed by this note; the steps of section 7 change it.
`query-speed.md` and `query-decode.md` (lane `fold-codec`, 2026-12-21) read the same path at
`fa4a429671` and `41c1b4726e`; their QS-1 and QS-2 are in the tree measured here. This note reads
the run after them, classifies what that run left unread, and orders what is left.

## 0. The cell and where the figures come from

Counted by the measuring session: `scripts/pico-compare.sh opcount`, package form `host-peer-admin`,
first link, tcp, 8 B payload, the operation's thread under callgrind, the start and the end taken off
by the difference of two counts (400 and 1,200 gets), against zenoh-pico 1.10.2. One peer asks, one
answers, over the relay `scripts/host-bench/get_relay.c`; one reply a query, `Latest`
consolidation, the probe's own `op_get` and callbacks counted on both arms alike. Two runs, both on
2026-12-22: the first on core `f1fd4603227`, which this note was read against; the second on
`4727cc1049c` with this note's rules of `op_stages.tsv` (`03a3063f972`), whose figures are used
below.

| role | zenoh-pico | wz | wz / zenoh-pico | difference |
|---|---:|---:|---:|---:|
| asking (op) | 10,549.6 | 11,317.3 | 1.07 | +768 |
| answering (peer), in the window | 8,959.6 | 9,479.9 | 1.06 | +520 |
| answering (peer), net of the idle run | 8,878.4 | 9,319.2 | 1.05 | +441 |

The first run gave 10,550.1 against 11,326.5 (+776) and, answering, 8,895.8 against 9,340.6 net
(+445). For contrast, in the first run a put is 1,924.9 against 2,227.0 (0.86) and the declarations
0.90 to 0.96: the losing operation is the one that reads a reply.

Every Ir figure below is a stage or a function's exclusive count of a run, per operation
(`scripts/host-bench/op_stages.py read`, rules `op_stages.tsv`). A figure marked **R** is read from
the code and not counted. No Ir split was estimated from reading a body.

## 1. The asking side by stages, with what the run left unclassified

The second run's stage table, read by the twelve rules this note added to `op_stages.tsv`, and the
same table with the functions it still left unclassified given a stage by the rules GET-0 adds
(section 7).

| stage | zenoh-pico | wz, run | wz, GET-0's rules | difference | wz / zenoh-pico |
|---|---:|---:|---:|---:|---:|
| probe | 834.0 | 833.9 | 833.9 | 0 | 1.00 |
| entry | 258.0 | 537.0 | 537.0 | **+279** | 2.08 |
| register | 1,031.1 | 1,116.9 | 1,116.9 | +86 | 1.08 |
| request | 1,971.0 | 1,831.5 | 1,831.5 | -140 | 0.93 |
| wait | 676.5 | 696.0 | 696.0 | +20 | 1.03 |
| executor | 173.4 | 390.9 | 390.9 | **+218** | 2.25 |
| read | 1,235.0 | 1,286.9 | 1,286.9 | +52 | 1.04 |
| decode | 1,434.0 | 2,226.0 | 2,235.0 | **+801** | 1.56 |
| reply | 1,298.6 | 1,161.9 | 1,190.9 | -108 | 0.92 |
| final | 1,636.5 | 1,049.9 | 1,102.9 | -534 | 0.67 |
| unclassified | 1.5 | 186.5 | 95.5 | +94 | |
| **sum** | **10,549.6** | **11,317.3** | **11,317.3** | **+768** | **1.07** |

The run names twelve of its 186.5 unclassified, 152 Ir, and GET-0 gives each a stage:

| function | Ir | stage |
|---|---:|---|
| `drop_glue<GetSink<PicoReply>>` | 24.0 | final |
| `CountedByteCells::claim` | 22.0 | @caller |
| `SessionTables::time_out_gets` | 16.0 | final |
| `SessionTables::take_ended_gets` | 13.0 | final |
| `SampleMarshal::write_cell` | 12.0 | reply |
| `ArenaBytes::as_bytes` | 10.0 | @caller |
| `BlockRows<PeerRow, 12>::row` (`RowStore`) | 10.0 | @caller |
| `DynCount::release` | 10.0 | @caller |
| `cold::take_slice` (SCE runtime) | 9.0 | decode |
| `ArenaBytes`'s drop | 9.0 | @caller |
| `ReplyMarshal::bind_cells` | 9.0 | reply |
| `SampleMarshal::viewing` | 8.0 | reply |

The five `@caller` bodies, 61 Ir, go to their callers' stages, which the next run reads; until then
they are counted in the unclassified 95.5 above with the 34.5 Ir of functions under 8 Ir each, which
the run does not name.

**Where the get loses:** entry +279, executor +218, read +52, decode +801 (+1,350). **Where it
wins:** request -140, reply -108, final -534 (-782). The stages that are the get's own bodies (entry,
register, reply, final) come to -277 together; the get loses in the door (+279) and in the three
stages every received message passes through (+1,071).

**The first run, read by the rules before this note**, gave decode 1,874.0, request 1,529.0, read
1,286.9, register 955.9, reply 1,063.9 and 1,155.3 unclassified; this note's twelve rules
(`ChainAdmit::admit_judged` 206.0, `Session::write_lane` 126.0, `get::marshal_reply` 98.0,
`RequestLeg::send_on` 92.0, `KeySpace::kept` 85.0, `faces::Placed::next` 75.9,
`DirectSink::take_session` 70.0, `FaceSite::lend` 64.0, `get::stated_by` 46.0,
`PublicationBody::lent` 38.0, `ChainAdmission::show` 34.0, `TxRegion::lend` 30.0) are what moved
those stages to the second run's.

**Allocation and locks.** zenoh-pico's asking side spends 1,619 Ir of exclusive count in its allocator
(`malloc` 339.5, `_int_malloc` 524, `free` 212, `_int_free` 416, `_int_free_merge_chunk` 127) and
743 in its mutexes (`pthread_mutex_lock` 420, `pthread_mutex_unlock` 323) (first run). wz's has no
allocator function in its counted functions (the get takes no heap after the open, owner ruling
2026-12-19) and 108 in `pthread_mutex_lock` and 115 in `pthread_cond_wait`. So **wz's own bodies
outspend zenoh-pico's by more than 2,000 Ir** on the asking side: the gap is not in what zenoh-pico
pays for its heap and locks but in what wz's bodies do.

## 2. zenoh-pico's get, body by body

At 1.10.2 (`vendor/zenoh-pico`, `6a881c21`). Locks and allocations named where they are made.

**Door.** `z_get` (`src/api/api.c` @ `z_result_t z_get(`, line 1774) takes `strlen` and calls
`z_get_with_parameters_substr` (line 1780): the closure moved out (one copy), the options struct copied
whole (`opt = *options;`, line 1789) or defaulted (line 1791), `timeout_ms` 0 made the default (line
1794), the QoS made from three fields, one call of `_z_query` with the fields as arguments (line
1808), the three moved values dropped (line 1816). No validation of an enum field, no record built.
`z_get_options_default` (line 1754) writes up to thirteen fields. Judgments: 2 (options null, timeout zero).

**Register.** `_z_query` (`src/net/primitives.c` @ `z_result_t _z_query(`, line 539):

1. parameters null with a length: refused (line 547);
2. the peers counted, **peer lock** (line 553, `src/transport/transport.c` line 32);
3. no target: the dropper, out (line 562);
4. the key copied, **allocation** (`_z_keyexpr_copy`, line 565);
5. `AUTO` consolidation resolved by a scan of the parameters for the time selector (line 568);
6. the parameters scanned for `_anyke` (line 575);
7. **session lock** if open (line 583); the pending query pushed on the session's list,
   **allocation** of its node (`_z_unsafe_register_pending_query`, `src/session/query.c` line 100);
   thirteen fields written, the clock read (line 605), the cancellation registered (line 608);
   unlock (line 612);
8. the key aliased to its wire form (line 617), the message made on the stack (line 619), and
   `_z_send_n_msg` (line 621).

**Request.** `_z_send_n_msg` (`src/transport/common/tx.c` @ `z_result_t _z_send_n_msg(`, line 486):
a switch on the transport, the **peer lock** (line 506) in the peer mode, then
`_z_transport_tx_send_n_msg` (line 286): the **transmit lock** (line 294), the frame header encoded
when the batch is empty (line 233), `_z_network_message_encode` (line 237) to `_z_request_encode`
(`src/protocol/codec/network.c` line 114: header, rid, key, one ext header and VLE per extension) and
`_z_query_encode` (`src/protocol/codec/message.c` line 399), then flushed (line 244). Every byte goes
through `_z_wbuf_write` or `_z_wbuf_write_bytes`.

**Wait, executor, read.** The read task is a future of the executor: `_z_executor_spin` picks the next
future by its wake time and runs `_zp_unicast_read_task_fn` (`src/transport/unicast/read.c` line 379):
two state tests, the mode, whether there are peers, `_z_unicast_wait_peer_event` (the `select`), then
`_z_unicast_process_messages` (line 40): a view of the read bytes, one transport message decoded at a
time, `_z_unicast_handle_frame` (`src/transport/unicast/rx.c` line 100: the SN judged, then each network
message decoded, line 138, and handled). The lease and the keep-alive are futures of their own, judged
only when their wake time comes.

**Decode.** `_z_network_message_decode` (`src/protocol/codec/network.c` line 630) zeroes the message and
switches on the id; `_z_response_decode` (line 337): rid, key, the extensions by
`_z_msg_ext_decode_iter` (`src/protocol/codec/ext.c` line 226) whose callback is one `switch` on the
id (`_z_response_decode_extension`, line 306: QoS kept, timestamp read, responder read once into the
message's field), then `_z_reply_decode` (`src/protocol/codec/message.c` line 535) and
`_z_push_body_decode` (line 337). The Final: `_z_response_final_decode` (line 378), the rid alone.

**Reply.** `_z_handle_network_message` (`src/session/rx.c` line 177) to `_z_handle_response` (line 154)
to `_z_trigger_query_reply_partial` (`src/session/query.c` line 187): the key resolved from the wire
form under the **session lock**, aliased where it can be (line 191, `src/session/resource.c` @
`z_result_t _z_get_keyexpr_from_wireexpr(`); then the inner body: **session lock**
(line 109), the pending query found by a walk of the list (line 112), the key intersection unless
`_anyke` (line 121), the reply's data stolen (line 130); under `Latest` the pending replies walked for the
same key (line 140), the reply moved into a new node, **allocation** (lines 168 and 172), the timestamp
duplicated; unlock (line 176); the callback not called under `Latest` (line 181); the reply cleared.

**Final.** `_z_trigger_query_reply_final` (`src/session/query.c` line 222): **session lock**, the query
found by a walk, its count of finals down, and at zero (line 237) each pending reply handed to the
callback **under the session lock** (line 245) and popped, the query dropped from the list (line 253),
which runs its dropper (line 31) and frees the key, the replies and the node: **four frees** and more
of the sample's parts (`_z_sample_clear`, `_z_arc_slice_elem_clear`, `_z_default_deleter` in the run).

zenoh-pico's asking side: **locks** taken 7 (peers count, session at register, peers and transmit at
send, session twice at the reply, session at the Final) plus the read task's peer lock;
**allocations** at least 3 and their frees (the key, the pending node, the pending reply's node), plus
the reply's own copies.

## 3. wz's get, layer by layer

The form measured is a `threads` build with face locks (`wz_send_lock`, `wz_request_after_take`,
`crates/wz-capi-coop/build.rs`): the Request is decided under the session's lock and written to each face
after that take, with the face's link lent.

**Door** (`crates/wz-capi-pico/src/get.rs`). `z_get` (line 1712) takes `c_str_len` and calls the
substring door, which calls `order_get` (line 1473). Its judgments, in order:

1. `QueryAsk::PLAIN`, then `state_defaults` (line 1202) writes six fields;
2. the options' kind (`GetFrom`) matched; for a session's get with options, `state_query!` (line 1218)
   reads `allowed_destination` and calls `stated_by` (line 1160), which writes the same six fields again,
   each enum field refused when the enum does not name it (`Z_EINVAL`, owner ruling 2026-12-21);
3. three moved values taken (`take_moved_bytes` twice, `take_moved_encoding`);
4. the closure adopted (`adopted`, line 1331) and the options' verdict answered;
5. the extension door's refusal (`get-options`, `get-to-peer`, `switch-doors` builds);
6. the source matched again (`on`): the addressed node, the entity's admitted links, the session
   handle opened, the key's text, the engine's hold, the key's wire form (`wire_key_of`), and a clone of
   the engine's hold kept by the callback (`EngineHold::into_let_go`, line 1588);
7. `reply_callback` (line 690), the token's reference, `write_query` (line 1268: the two parameter
   scans, AUTO resolved, the composition's constants), `lend_value` (line 1299), the link set, the
   `targeted-query` constant;
8. the `GetOrder` record, and `issue_get` (`crates/wz-capi-coop/src/engine.rs` line 20164), a shell over
   `issue_order`.

zenoh-pico's door has no counterpart for 1 (the defaults written before the options), 2's enum
refusal (ruled, stays), 6's engine hold kept by the callback and its link set, and 8's record. The
`options_default` door is `write_defaults` (`crates/wz-capi-pico/src/option_defaults.rs` line 197), one
out-of-line body for every options struct, copying an image and zeroing its tail: 71 Ir against
zenoh-pico's 21, kept by the one-body choice of that file.

**Register** (`crates/wz-capi-coop/src/engine.rs`). `issue_order` (line 20199): the session's life
closed and started, a link restriction the engine refuses, a querier's filter row read (`link-sets`), the
`GetAsked`; `ask_legs` (line 20290): the query's link refusal, `Reach` made and narrowed, `GetBy`, the
`GetSend` of eleven cells, then under the session's lock (`Self::decided`, line 17631) the closure
`decide`: closing, unlinked, the declared key's wire form, the ended-links policy, the clock and the
deadline, the timestamp policy, `PendingGetAsk` with `ReplyAcceptance::for_query`, `reserve_get`
(`crates/wz-session-core/src/session_tables.rs` line 7748: the room, the reply gate's key made by
`KeySpace::key`, which walks every block of the key arena for an equal text, `key_arena.rs` line 1119,
85 Ir, and the vacant row), `GetSink::new`, `slot.fill`, `ledger.owe_leg_due`, the callback accepted,
the token registered, `faces_reached` (`direct.rs` line 16095, the walk of the faces by `Placed::next`),
the legs owed in one write (`owe_legs`). After the take: the request written (below), the notes folded,
a settling hold only where a leg came back (`settle_issue`, line 21032), `end_gets`.

Against zenoh-pico: the same table row, its key and its deadline, with no heap; what has no
counterpart is the `GetSend` cells, the reach, the timestamp and ended-links policies read per get,
and the arena walk where zenoh-pico mallocs. +86 in all.

**Request.** `own_after_take` (line 18985) to `write_lane` (line 18809), `write_face` (line 18842),
`lend_after_take` (line 18889), `RequestLeg::send_on` (line 10293), `GetSend::offer_to`, then the session
core's `dispatch_network_message_in`, `RequestWriter::write_wire` (`crates/wz-session-core/src/
lent_request.rs` line 119), `Layout::vle` (`lent_layout.rs` line 144) calling `encode_zint_out`
(`crates/wz-codecs/src/vle.rs` line 79) out of line for every VLE, `push_within`, `tx_slot_send`. One send
lock. Already under zenoh-pico's by 130.

**Wait and executor** (`crates/wz-capi-coop/src/engine/direct.rs`). `pump` (line 10458): `pump_wait` (line
10632: the walk's mark, `seat_wait` 319 Ir in the wait stage, `wait_rows`, the clock read, `mark_found`,
`pass_reading`, which asks whether the session closed), `turn_rows` (line 10812: `walk_rows`,
`settle_pass`, `run_over`, `end_pass`) and, per face, `row_turn` (line 12647): the group kind,
`step_due`, `step_owed`, the walk, then four judgments of whether to look (the step moved, the life's due
time, `look_unwaited`, the `dial_opened` atomic). zenoh-pico's executor picks one future by its wake time;
its lease is a future judged only at its time. The per-face look judged at every wake, and the pass's
settle and end, have no counterpart per wake. **+218**, the lanes of `pass-wait.md` (`l3-W2`) and
`look-by-events.md` (`RD-1-P2`).

**Read.** `StreamFlow::receive` (`crates/wz-runtime-coop/src/stream_link.rs` line 3509) 766, then
`DirectSink::walk_lent` (`direct.rs` line 2570) 186, `Session::walk_read` (line 13458) 117,
`RowRx::take_held` 110, `recv` 64, `holds_input` 31, and `take_session` (line 1131) 70. **+52** (+122 in the first run), the
lanes of `stream-read.md` and `unit-receive.md`.

**Decode.** `read_response` (`crates/wz-session-core/src/network_message.rs` line 2853) 152 through the
generated views and the SCE runtime: `walk_chain_with` (`vendor/sce/backends/rust/forge-runtime/src/
chain.rs` line 2643) 326, `ChainAdmit::admit_judged` (line 1368) 206, `judge_entry_body` 138 (the
responder's body read by its codec in the judgment), `SceCursor::read_vle_inner` (`codec.rs` line 930)
277 and `SceReader::read_vle_inner` (`reader.rs` line 415) 140, `MsgPutView::read_into_with` 152,
`ChainAdmission::show` 34, `PublicationBody::lent` 38. Without counterpart: the judgment of each entry
against the admission set before the hook sees it, the show of each entry, the responder's body read
in the judgment and again by `decode_responder_ext_body` (`crates/wz-session-core/src/reply.rs` line
509) in the reply stage, and the view of a body copied out of a temporary (`query-decode.md` section 3).
**+801** (+718 in the first run); of it wz's own bodies are `read_response`, `show` and `lent`, 224 Ir; the rest is the SCE
runtime's and the generated views'.

**Reply.** `Session::hand_reply` (`crates/wz-capi-coop/src/engine/replies.rs` line 39): the face's reply
found, the reply lent from the frame, `admit` through `admit_to` (`registry.rs` line 462) to the table's
`admit_reply` (held under `Latest`, `HeldReply::keep`), the lock let go, and `call_pinned`
(`pinned.rs` line 288) to the callback through `marshal_reply` (`get.rs` line 707). Under zenoh-pico's
by 137, with no heap.

**Final.** The hold that reads the Final settles its leg (`SessionTables::settle_leg`,
`session_tables.rs` line 8029) and marks the get ended; `end_held` (`engine.rs` line 18455) takes the
ended gets and `hand_ended_gets` (line 18490) runs `retire_gets_by` (line 19264): `take_get`
(`session_tables/get_end.rs` line 118) finds it by `next_to_end` (line 194), retires it
(`retire_marked`, `session_tables.rs` line 7994), lets the lock go, and `call_pinned` hands the held
reply and the end with no lock held. Under zenoh-pico's by 587: zenoh-pico frees four allocations here
and calls the callback under its session lock.

## 4. Side by side

Asking side, a row a layer. "Shared" names the other operations whose cells move when the layer's
bodies change.

| layer | zenoh-pico | wz | wz judgments with no counterpart | difference | target | owner | shared |
|---|---|---|---|---:|---:|---|---|
| entry | `z_get`, the options copied, one call with locals; 2 judgments | `order_get`: defaults, then options, then the record | the defaults written before the options; the engine hold the callback keeps; `GetOrder` | +279 | 258 | GET-1, this lane | none (the get door) |
| register | `_z_query`: count peers, copy key, register node; 2 locks, 2 allocations | `issue_order`, `ask_legs`, `reserve_get` under one lock | policies read per get; the arena walk for the gate's key | +86 | 1,031 | none planned (section 6) | none |
| request | `_z_send_n_msg`, byte by byte into the batch; 2 locks | the leg after the take, `RequestWriter`; 1 lock | none that costs: below zenoh-pico | -140 | | | put (the leg path, `Layout::vle`, `encode_zint_out`, `push_within`) |
| wait | `select` on the peers | `seat_wait`, `poll` | | +20 | | | every read |
| executor | the next future by its time | `pump`, `turn_rows`, `row_turn` | the look judged per face at every wake; the pass's settle and end | +218 | 173 | `l3-W2`, `RD-1-P2` | every read: subscription receive, declarations received, the answering side |
| read | `_z_unicast_process_messages`, `_z_unicast_handle_frame` | `StreamFlow::receive`, `walk_lent`, `walk_read` | | +52 | 1,235 | `stream-read`, `unit-receive` | every read |
| decode | one `switch` an extension, responder read once | the SCE chain walk and judgment, the views | the per-entry judgment and show; the responder read twice; the view's copy | +801 | 1,434 | SCE (R1 to R3), then GET-2 | subscription receive (`MsgPutView`, the chain walk), declarations received, the answering side's Request |
| reply | key resolved, reply moved into a node; 2 locks, 1 allocation and more for the reply's copies | `hand_reply`, `admit_to`, `call_pinned`, the marshals | | -108 | | | none |
| final | callback under the lock, 4 frees | `end_held`, `retire_gets_by`, `take_get`, the ended gets' time-out | | -534 | | | none |
| unread | | 95.5 Ir: 61 of `@caller` bodies their callers' stages take, 34.5 no rule names | | +94 | | the next run | |

**Targets.** The cell: wz at or under zenoh-pico on both sides, the asking side **at most 10,550**,
the answering side **at most 8,878** net. Each losing stage's line is zenoh-pico's figure: entry 258,
executor 173, read 1,235, decode 1,434. All four met leave the asking side near 9,967 (0.94); any set
of them worth 768 closes it. The answering side's stages are counted from the run after GET-0 (section 5).

## 5. The answering side

The first run gives the answering side's largest functions and no stage table: no rule of
`op_stages.tsv` read the peer's role, and `op_stages.py` read the op's files alone. GET-0 adds both.
Net of the idle run, per query:

| zenoh-pico | Ir | wz | Ir |
|---|---:|---|---:|
| `_z_wbuf_write_bytes` | 559.0 | `encode_zint_out` | 269.7 |
| `_int_free` | 486.0 | `memcpy` | 221.9 |
| `malloc` | 399.0 | `PlaceState::push_within` | 184.0 |
| `_z_trigger_queryables` | 308.0 | `walk_chain_with` | 179.0 |
| `memcpy` | 274.4 | `dispatch_network_message_in` | 164.0 |
| `free` | 264.0 | `Layout::vle` | 140.0 |
| `pthread_mutex_lock` | 251.5 | `ChainAdmit::admit_judged` | 138.0 |
| `_z_zint64_decode` | 236.6 | `TxRoute::push` | 114.0 |
| `_z_transport_tx_send_n_msg` | 235.1 | `QueryView::read_with` | 102.0 |
| `_z_wbuf_write` | 197.9 | `CoreGuard::drop` | 99.0 |
| `pthread_mutex_unlock` | 192.6 | `StreamFlow::receive` | 97.6 |
| `_z_zint64_encode` | 180.0 | `registry::Dispatch` | 96.0 |
| `_z_response_encode` | 166.0 | `read_request` | 93.0 |
| `_z_uint8_decode` | 137.9 | `ResponseWriter::write_wire` | 93.0 |
| `_z_link_send_wbuf` | 129.7 | `Tlsf::take_holding` | 92.0 |
| `_zp_unicast_read_task_fn` | 122.2 | `Session::write_at_query_place` | 92.0 |
| `_z_zint64_encode_buf` | 117.9 | `SceCursor::read_vle_inner` | 86.1 |

Read against section 3: the answering side pays the same SCE chain walk and judgment on the Request
(`walk_chain_with` 179, `admit_judged` 138, `QueryView::read_with` 102: `query-decode.md` section 2), and
writes each VLE through an out-of-line call (`encode_zint_out` 270 and `Layout::vle` 140, 410 Ir, where
zenoh-pico's `_z_zint64_encode` and `_z_zint64_encode_buf` are 298 and write each byte through
`_z_wbuf_write`). `Tlsf::take_holding` is the payload arena laid at the open (`process_pool.rs`
`take_payload`) giving the probe's reply payload a block, where zenoh-pico mallocs it.

The answering side's stages are counted by the rules of `get-peer` GET-0 adds (read, decode, trigger,
reply-encode, send, beside the wait and the executor), from the run after it: `op_stages.py read
--role peer` reads the window each run's queryable left, per query it answered there.

## 5.1 What the get shares with the put

The put wins (0.86) through the same request layer: `write_lane`, `write_face`, `lend_after_take`,
`dispatch_network_message_in`, `push_within`, `tx_slot_send`, `Layout::vle` and `encode_zint_out`. A change
to any of them moves the put's cell, and is judged on both. The decode's bodies (`walk_chain_with`,
`admit_judged`, `read_vle_inner`, `MsgPutView`) are not on the put's sending side; they are on every
received Push (subscription receive) and Declare (declarations received), whose cells move with them.

## 6. The replacement

The get's own bodies are already level with zenoh-pico's or under it once it is counted that wz
takes no heap: register, reply and final come to -638 together, register alone +86. What is left
is (a) the door, which writes the query three times and builds records zenoh-pico passes as
arguments, and (b) the three layers every received message passes through, of which the decode is
the largest and is the SCE runtime's.

The structure aimed at, layer by layer:

- **the door writes each field of the query once**, where the query lies: the defaults are the
  query's starting value (a constant), a field the options state written over it once, and nothing
  else built; the engine's hold the callback keeps is read for what it guards and goes where it
  guards nothing (GET-1);
- **one read of an extension entry**: the entry known to the set and with no body codec takes no
  search for one; an entry's body read once, into the slot its document keeps; a view read where its
  message lies (SCE R1 to R3, then GET-2 deletes wz's second reads);
- **one judgment of what a wake owes**: the face's look and step judged by one due word, as
  zenoh-pico's executor picks its next future by time (the lanes that own the turn);
- **the read of a stream unit** as the lanes that own the link's read state it.

What the replacement deletes, by step (bodies named as `file` @ the item):

| step | deletes |
|---|---|
| GET-1 | withdrawn by its measurement (section 6.1); `state_defaults` stays |
| GET-4 | `session::open_session_handle` (the engine's `issue_order` answers a closed session); `order_get`'s second match of `GetFrom` and its `tokens` read (one match reads where the get is asked from with its options); `declared_of`'s NULL read inside `wire_key_on`, which takes the loan the door read by reference (`declared_in`). `write_defaults`' two library calls wait on the per-line count's ruling |
| GET-2 | withdrawn, folded into GET-D1 (section 10.3): `reply::decode_responder_ext_body` (`reply.rs` line 509) and its call from `reply/in_place.rs`, once the slot keeps the responder's body (SCE R3); `ChainAdmission::show` on the lent reads, once the document states the target's range (SR16 of `codec-parity.md`) |
| GET-3 | the out-of-line call of `encode_zint_out` from `Layout::vle` for a value under 128 (a one-byte VLE written in place); judged on the put as well |

Nothing is added beside an existing body: each step rewrites the body it names and deletes the old
path in the same commit (owner ruling 2026-12-19). The executor's and the read's work are rows of
their own lanes (`l3-W2`, `RD-1-P2`, `stream-read`, `unit-receive`), named here with their target and
not designed twice.

## 6.1 The door, line by line against zenoh-pico's

GET-1 as first written (the defaults as the query's starting value) was measured and withdrawn: a
get 11,317.3 to 11,312.3 Ir (-5.0), the entry 537 to 531, for api +112 and ship +80 bytes, the
144 bytes of the defaults' image (`deploy/size-steps/register/GET-1.toml`). The entry's gap is not
in the defaults' writes. What the entry counts, n=1200 past n=400, `host-peer-admin` (the build
has `liveliness-get` and `unstable-api`, and none of `get-options`, `switch-doors`, `link-report`):

| | zenoh-pico | Ir | wz | Ir |
|---|---|---:|---|---:|
| the program's defaults | `z_get_options_default`, eleven stores | 21 | `option_defaults::write_defaults`: the image copied and the rest zeroed, each a call | 71 |
| the length | `z_get`, `strlen` | 43 | `z_get`, `abi::c_str_len` out of line | 37 + 17 |
| the door | `z_get_with_parameters_substr` | 90 | `get::order_get` (179 of it on `get.rs` lines, 119 inlined from other files) | 298 |
| the options' enums | read raw, in the 90 above | | `get::stated_by` | 46 |
| the session | not read at the door | 0 | `session::open_session_handle` | 17 |
| the AUTO and `_anyke` reads | `_z_strstr`, `_z_bstrstr`, `_z_parameters_has_anyke` (in `_z_query`) | 80 | `write_query`, inlined in `order_get` | in 298 |
| the rest | | 24 | | 45 |
| entry | | 258 | | 537 |

`order_get` (`crates/wz-capi-pico/src/get.rs`), line by line, against
`vendor/zenoh-pico/src/api/api.c` @ `z_result_t z_get_with_parameters_substr(` and the head of
`vendor/zenoh-pico/src/net/primitives.c` @ `z_result_t _z_query(`:

| line | wz | zenoh-pico | pico has it | read |
|---:|---|---|---|---|
| 1486 | `MovedAt::NONE`, five words | `z_get_options_t opt;` | yes | |
| 1489-1490 | `QueryAsk::PLAIN`, then `state_defaults` | `z_get_options_default(&opt)` for NULL options only | the writes for NULL options only | measured: -5 Ir for the one write (GET-1 withdrawn) |
| 1497-1501 | the door's arm read, `moved_at`, `state_query!` -> `stated_by` | `opt = *options;` | the copy; not the judgment | the judgment is the owner's ruling of 2026-12-21 (a value outside an enum is refused at the door): kept |
| 1517-1530 | `take_moved_bytes` x2, `take_moved_encoding`, `source_info_hint_of`, `take_moved_cancellation_token` | `_z_bytes_from_moved` x2, `_z_encoding_from_moved` in the call's arguments, the token read from `opt` | yes | |
| 1538 | `adopted`: closure NULL, adopt, a payload or attachment with no room | `closure = callback->_this._val; z_internal_closure_reply_null` | the adopt; not the NULL check (pico dereferences) nor the no-room check (pico has no join) | kept: NULL refused by contract, no-room is wz's chain join |
| 1539 | `options_read` answered | none | no | the ruling above |
| 1549, 1553 | `from` matched a second time, `tokens` | none: three bodies | no | one body for three doors; the second match is a few Ir |
| 1572-1574 | `addressed`, `fallback`, `admitted_links` | none | no | constants of `OnSession::of` in this build: folded |
| 1576 | `open_session_handle`: handle NULL, **session closed** | `_z_query` reads it once, under its lock (`_z_session_mutex_lock_if_open`) | **once, not at the door** | the engine's `issue_order` reads the session's life first (closed or closing) and answers `Declined::Closed`, which `refusal_code` gives `_Z_ERR_SESSION_CLOSED` at `Door::Get`: the door's read is a second judgment |
| 1578-1580 | `keyexpr_str`: key NULL, view's start and length | none at the door; `_z_keyexpr_copy` in `_z_query` | the read, later | |
| 1584 | `wire_key_of` -> `wire_key_on` -> `declared_of`: key NULL **again**, the declaration's slot | `_z_keyexpr_copy` | the read once | the key's NULL is judged twice, in two calls out of line |
| 1588 | `engine.clone()`, `into_let_go` | none | **no** | kept: the session's place stands for a close made from inside the closure's drop |
| 1612-1613 | `reply_callback` (`PicoReply::c`), the token's `TokenRef` | the pending query's fields (`_callback`, `_dropper`, `_arg`) | yes | |
| 1630 | `write_query`: parameters, `_anyke`, AUTO on `_time=`, `deadline_told` | the same in `_z_query` | yes, but `deadline_told` | |
| 1632-1650 | `owner`, `lend_value` (encoding, its fallback, the value, the source info, the attachment), `links`, `link_rule` | the call's arguments | yes, but the fallback (a querier's encoding) | |
| 1660-1664 | `TARGETED` | none | no | a `const` false in this build: no code |
| 1673-1685 | `GetOrder`, `issue_get`, `refusal_code` | `_z_query(...)`, its return | yes | |
| 1686 | the drops of the payload, attachment, encoding and token | `z_bytes_drop` x2, `z_encoding_drop`, `z_cancellation_token_drop` | yes | |

What zenoh-pico's door does not judge or write, and what it costs where the run names it:

1. the session's closed read at the door (`open_session_handle`, 17 Ir with its call), judged again
   by `issue_order`;
2. the key's NULL judged twice, in `keyexpr_str` and `declared_of`, two calls out of line;
3. the defaults' write through the one body of every options default (`write_defaults`, 71 against
   21): two calls into the C library (`ptr::copy_nonoverlapping` of the image, `ptr::write_bytes`
   of the struct past it) where zenoh-pico makes eleven stores;
4. `from` matched twice and `deadline_told` written: a few Ir, not worth a body of their own.

The run does not split `order_get`'s 298 by line, and the rows above account for less than half
of it by reading: its 119 Ir inlined from other files, and how much of the 298 is `memcpy` handed
to it by `@caller`, are what the per-line count of the next run names (section 9). The step that
deletes 1 to 3 is GET-4 (section 7); its figures are judged by that count, not by reading.

## 7. Steps and their order

Each step lands when it is ready and its tests are green; its instructions are counted by the
measuring session's `opcount` (get, put and the received-message cells it shares), its bytes by the
size verdict, and both go in its register row. The replacement is judged when finished: the asking
side at most 10,550 and the answering side at most 8,878, no old body beside a new one, RAM not grown.

| order | step | layer | target it is read by | owner | waits on |
|---:|---|---|---|---|---|
| 0 | this note, the register rows, the twelve rules of `op_stages.tsv` | | the second run reads 186.5 unclassified | `get-1222` | |
| 0 | GET-0: the second run's twelve given a stage; the peer's rules (`get-peer`) and `op_stages.py read --role peer`, called by `pico-compare.sh` | | the next run gives the answering side by stages, and the asking side at most 95.5 unclassified | `get-1222` | |
| 1 | GET-1, the defaults as the query's starting value: withdrawn, -5.0 Ir for api +112 and ship +80 bytes | entry | | `get-1222` | |
| 1 | GET-4, the door's judgments zenoh-pico's door does not make (section 6.1) | entry | entry at most 258 | `get-1222` | the per-line count of `order_get` |
| 2 | GET-3, the one-byte VLE in place | request (asking), the reply's write (answering) | the put not grown; the answering side's `encode_zint_out` and `Layout::vle` under 410 | `get-1222` | |
| 3 | SCE R1 and R2 (`query-decode.md` section 5): the known entry with no body codec judged without the search; the bodiless view read in place | decode | decode at most 1,434 | SCE, raised by the coordinator | SCE's answer |
| 4 | GET-2, the second reads deleted | decode, reply | the responder read once | `get-1222` | R3 (or the field form of `query-decode.md` QD-1) |
| 5 | the wake's one due word | executor | executor at most 173 | `l3-W2`, `RD-1-P2` | those lanes |
| 6 | the stream unit's read | read | read at most 1,235 | `stream-read`, `unit-receive` | those lanes |

1 and 2 are this lane's and come first: no other lane's work waits on them. 3 is the largest and is
SCE's. 5 and 6 are named so that the get's gap is owned whole; their lanes judge them on every read.

## 8. What goes to SCE

From `query-decode.md` section 5, with this run's figures (asking side, a Response of two entries):

| | body | asked | this run |
|---|---|---|---:|
| R1 | `ChainAdmit::admit_judged`, `judge_entry_body` | an entry known, first of its identity and with no body codec takes no search of the bodies' tables; the responder's body read once | 206 + 138 |
| R1 | `walk_chain_with` | `since` and `failed` asked once an entry; the table's end, depth and flag not read each turn; no `keep` for a rank with no slot | 326 |
| R2 | `MsgPutView::read_into_with`, `QueryView::read_into_with` | a view read where its message lies, not copied out of a temporary | 152 (asking), 102 (answering) |
| R3 | the `keep` of an identity with a `body` | the slot holds the body's view, so no second reader | 40 of `decode_responder_ext_body` |
| | `SceCursor::read_vle_inner`, `SceReader::read_vle_inner` | the two-byte short read inline at the call; the long read out of line | 277 + 140 |

The VLE read is new here: the run counts 417 Ir of it on the asking side against zenoh-pico's
`_z_zint64_decode` 384 and `_z_uint8_decode` 210 together, so it is not a loss alone; it is listed as
part of the walk's cost, for SCE to read with R1.

## 9. What is not known

- `order_get`'s 298 Ir by line: the run gives it by function and file only; GET-4 waits on a count
  by line (callgrind_annotate of the asking side's window, n=1200 past n=400, on `get.rs` and the
  files inlined into `order_get`).

- The 34.5 Ir of functions under 8 Ir each the second run left unclassified and unnamed, and the stages
  the 61 Ir of GET-0's `@caller` bodies go to: the next run.
- The answering side by stages: the run after GET-0; until then its +441 is read only from its
  largest functions, and the rules of `get-peer` were written from those alone.
- The executor's and the read's split of the shared turn between the get and the other received
  messages: their lanes' figures.

## 10. The structural replacement

The steps GET-1 to GET-5 each took a few instructions off a body that stays (-5 to -25 a get): the
get still loses, 1.07 asking and 1.05 answering. This section names the structure that puts it under
zenoh-pico, cell by cell, and the bodies it deletes. It replaces sections 6 and 7 as the plan; the
steps already landed stay landed.

Figures: the package form's run of section 0 (`opcount`, host-peer-admin, tcp, 8 B), Ir a get by
function; GET-4's own run where named. Bytes: wz's are the symbols of the api image at `800fb3f26bb`
(Linux, the size verdict's receipt); zenoh-pico's are `nm -S` of a host build of its shared
library, its build flags not the package's, so they are of the same order, not the same figure.
**Ir by line of zenoh-pico's bodies is not measured**: the run gives them by function, and its
per-line reading of wz (section 6.1) has no twin for zenoh-pico yet (section 10.6).

### 10.1 What loses, read by pairs of stages

A stage boundary is drawn by the rules' function names, and zenoh-pico and wz cut one piece of work
at different functions. Where two stages hold one piece of work, they are read as their sum.

| side | cells | zenoh-pico | wz | wz less zenoh-pico | reading |
|---|---|---:|---:|---:|---|
| asking | entry + register | 1,289 | 1,657 | +368 | the door and the get's record: wz's structure (10.2) |
| asking | decode | 1,434 | 2,235 | +801 | the Response's read: SCE's structure (10.3) |
| asking | request | 1,971 | 1,815 | -156 | wz wins |
| asking | reply + final | 2,935 | 2,324 | -611 | wz wins |
| asking | executor, read, wait | 2,084 | 2,399 | +315 | the wake's word, the stream's read: `l3-W2`, `RD-1-P2`, `stream-read` (section 7) |
| answering | decode | 861 | 1,730 | +869 | the Request's read: SCE's structure (10.3) |
| answering | send + reply-encode | 3,319 | 2,650 | -669 | **no loss** (10.4) |
| answering | trigger | 3,440 | 2,651 | -789 | wz wins |
| answering | executor, read, wait | 1,274 | 1,898 | +624 | as asking |

So the get loses in two structures of its own and one shared with every received message: the
asking door with the get's record, and the read of a message (the decode of both sides). The peer's
send is not one of them.

### 10.2 The asking door and the get's record (entry + register, +368)

zenoh-pico, line by line (its API, its primitives and its session's query table):

| body | bytes | Ir | what its lines do |
|---|---:|---:|---|
| `z_get` | 87 | 43 | `strlen(parameters)`, then the substring form |
| `z_get_with_parameters_substr` | 372 | 90 | the closure copied and nulled (2 words); `opt = *options` (one struct copy) or the defaults; `timeout_ms == 0` made 10,000; the token's pointer; `_z_n_qos_make`; one call of `_z_query` with 18 arguments; three drops of what was moved in (null tests) |
| `z_get_options_default` | 76 | 21 | eleven stores |
| `_z_strstr`, `_z_bstrstr`, `_z_parameters_has_anyke` | 49, 178, 131 | 80 | the time selector and `_anyke` searched in the parameters (counted as entry by the rules, called from `_z_query`) |
| `_z_query` | 1,153 | 440 | the peers counted (`_z_transport_get_peers_count`); the key copied; AUTO resolved; the session's lock; **the pending query filled in place**, field by field (`pq->_target = target;` ... eleven stores); the lock let go; the wire key; `_z_n_msg_make_query`; `_z_send_n_msg` |
| `_z_unsafe_register_pending_query` | 74 | 461 | `qid = zn->_query_id++` and one list push, its `malloc` |
| `_z_n_msg_make_query` | 423 | 60 | the Request built on the stack from the arguments |
| `_z_session_is_closed`, `_z_pending_query_register_cancellation`, `_z_declared_keyexpr_alias_to_wire` | 36, 485, 111 | 70 | |

The work is: read the options once, write the pending record once, in place, and build the message
from the arguments. The record is written once; the message is built from what the call holds.

wz, as GET-4 left it:

| body | bytes | Ir | what it does that zenoh-pico's does not |
|---|---:|---:|---|
| `z_get`, `c_str_len` | 126, 14 | 37, 17 | the same `strlen`, out of line (54 against 43) |
| `write_defaults` (the program's `z_get_options_default`) | 121 | 71 | a 144-byte image copied and the rest set, two library calls, where zenoh-pico makes eleven stores |
| `order_get` | 2,872 | 322 | reads the options into a `QueryAsk` (`state_defaults`, `stated_by` 46, `write_query`, `lend_value`), then writes a `GetOrder` over it: the get described twice before the engine sees it |
| `ReplyKeyExpr::from_parameter_bytes_in` | 491 | 16 | |
| `Session::issue_order` (`ask_legs` inlined) | 6,506 | 950 | reads the `GetOrder` into a `GetAsked`, the `GetAsked` into a `PendingGetAsk` and a `GetSend` of eleven cells, reserves the row from the `PendingGetAsk`, and writes the Request from the `GetSend` |
| `Session::faces_reached` | 399 | 167 | |

The get is described four times (`QueryAsk`, `GetOrder`, `GetAsked`, `PendingGetAsk` with
`GetSend`) and written once into its row. zenoh-pico describes it once (its arguments) and writes it
once (its pending record).

**The structure: a get is written once, into its row, by its door.** As a declaration is
(`docs/design/one-decl-body.md`, the row filled by its door): the door asks the engine for the
get's row, under the hold that reserves it, and writes what the options state into the row where it
stands (target, consolidation, timeout, QoS, acceptance, destination, the value, the attachment and
the encoding lent for the call, the key's wire form); the engine owes the legs and writes the Request
from the row and the lent parts, under the same hold. One description, the row, read by the one
writer of the Request. Nothing of the get is copied between the door and the row.

| target | zenoh-pico | wz now | wz target |
|---|---:|---:|---:|
| entry + register | 1,289 | 1,657 | at most 1,100 |

Read by the parts zenoh-pico's own figures give: the door's reads of the options (zenoh-pico's
substr, 90) and the record's write (its `_z_query` less its send, about 300) need no more in wz;
wz has no `malloc` for the record (zenoh-pico's 461); the `strlen` door is zenoh-pico's 43.

What it deletes (wz bodies):

- `wz_capi_port::GetOrder`, `GetOf` and `SessionApi::issue_get`'s order form, in every engine and
  ABI that writes one (`wz-capi-pico`, `wz-capi-c`, `wz-zenoh`, `wz-capi-core`, `wz-capi-coop`);
- the door's `QueryAsk` as a record of its own: `get::state_defaults`, `get::stated_by` writing it,
  `get::write_query`, `get::lend_value`, `get::COMPOSED`, and the querier's `ask_into` copy of
  its row into it;
- in `wz-capi-coop`: `GetAsked` and its `query`, `snapshot` and `kind`; `PendingGetAsk` as the
  issue's copy (the row is written in place); the cells of `GetSend` that carry the request's parts
  (`request`, `abi`, `rid`), read from the row instead; `Session::issue_order` and `ask_legs` as
  two bodies, one body left that reserves, writes and sends;
- `write_defaults`' image copy for the get's options, if its rows' stores are fewer bytes than
  the image (read at its step; zenoh-pico's 76 bytes and 21 Ir are the figure to beat).

Kept: the walk of the faces a get reaches (`Reach`, the leg columns), which zenoh-pico does not
have (it asks its one transport); the leg columns are the row's, not a copy.

### 10.3 The read of a message (decode, +801 asking, +869 answering)

zenoh-pico, line by line (its network, message, extension and scalar codecs), the answering side's
Request (861 Ir in the run):

| body | bytes | Ir | what its lines do |
|---|---:|---:|---|
| `_z_network_message_decode` | 373 | 82 | the message zeroed, one header byte, one `switch` on its id |
| `_z_request_decode` | 317 | 66 | the QoS default; the id (`_z_zsize_decode`); the key (`_z_wireexpr_decode`, 199 B); the chain if Z; one byte; one `switch` on the body's id, the Query read into `msg->_body._query` where it stands |
| `_z_msg_ext_decode_iter` | 157 | 66 | a loop: read an entry, call the message's callback, test the Z bit |
| `_z_msg_ext_decode` | 76 | 56 | one entry: its header, its body by its encoding |
| `_z_request_decode_extensions` | 307 | (not in the top six) | one `switch` on the entry's full id; each known entry written into its field; an unknown one refused if mandatory |
| `_z_query_decode`, `_z_query_decode_extensions` | 242, 388 | (not in the top six) | consolidation and parameters by the header's flags, the chain if Z |
| `_z_zint64_decode` | 202 | 240 | a VLE, **one call of `_z_uint8_decode` a byte** |
| `_z_uint8_decode` | 46 | 140 | one byte with a bound test |

zenoh-pico's read is one pass: each field is read once into the message where it lies, each entry by
one `switch`. Its cost is the call a byte of its VLE reader (380 of its 861).

wz (the run's six largest; the rest of the 1,730 is not in the top six):

| body | bytes | Ir | what it does that zenoh-pico's does not |
|---|---:|---:|---|
| `network_message::read_request` | 1,295 | 326 | the admission set chosen, the read's `Result` and its verdict, the record's bytes (section 3 of `query-decode.md`) |
| `walk_chain_with<ExtEntryWalk, ..>` | 1,128 | 309 | each entry: mark, entry by value, carrier, since, judgment, show, failed, counted, advance, keep, scan's after |
| `ChainAdmit::admit_judged` | 718 | 206 | each entry: reserved encoding, identity under its mask, find of its rank among 128, seen, body codec searched in two tables |
| `WireexprView::read_into` | 338 | 119 | the key: as zenoh-pico's `_z_wireexpr_decode` |
| `pull::lend_view<RequestRead, ..>` | 657 | 113 | the view lent to the walk of records |
| `SceCursor::read_vle_inner` | 523 | 111 | the VLE past its first byte, out of line |
| `QueryView::read_with`, `walk_chain_with<QueryExtensionsWalk, ..>` | 817, 913 | (not in the top six) | the Query built in a temporary and copied over a default the caller installed (three writes of each slot) |

The asking side's Response reads alike: `walk_chain_with` 326, `read_vle_inner` 277,
`admit_judged` 206, `read_response` 152 (2,042 B), `MsgPutView::read_into_with` 152 (1,597 B),
`lend_view<ResponseRead, ..>` 148, against zenoh-pico's `_z_zint64_decode` 384, `_z_uint8_decode`
210, `_z_network_message_decode` 162, `_z_zsize_decode` 91, `_z_response_decode_extension` 79,
`_z_bytes_decode` 78.

`query-decode.md` (lane `fold-codec`) splits the Request's excess: at most 135 is wz's own bodies,
427 is SCE's runtime (the walk and the judgment), 184 the generated view's copy.

**The structure: one generated read a message, each field read once into the view where it lies, each
chain read by one `switch` over the identities its document names.** What zenoh-pico's hand-written
read does, generated: the header's flags decide the fields; each field is read once, in place, into
the view the walk of records lends (no temporary, no default installed first); a chain is a loop whose
turn reads one entry and `switch`es on its full identity, known identities written into their field
(the body of an identity with a codec read there, once, into its field), an unknown one skipped or
refused by the mandatory bit; a VLE's first byte read inline, the rest out of line. The judgments the
document states of an entry (a value's range, a repeated identity) are lines of that `switch`, not a
search of tables at run time. The view handed to the trigger is the view the read wrote.

This is an SCE emission: the codecs are generated (`out/wz-codecs`) and the walk is SCE's runtime. It
merges `query-decode.md`'s R1 (the judgment's path), R2 (the view read in place) and R3 (a body kept
in its slot) into one shape, and asks for it of every chain, not of the Request alone.

| target | zenoh-pico | wz now | wz target |
|---|---:|---:|---:|
| answering decode (the Request) | 861 | 1,730 | at most 700 |
| asking decode (Response and Final) | 1,434 | 2,235 | at most 1,150 |

Read by `query-decode.md`'s table: the key (151) and the entries' reads (116) are under
zenoh-pico's already; with the judgment at a `switch` (zenoh-pico's 33) and the loop at its turn
(zenoh-pico's 88 less its call a byte), the Query in place (zenoh-pico's 36), and wz's wrapper at its
verdict alone, the Request reads in about 600 against zenoh-pico's 792 in that note's count. The
asking side's target is the same ratio.

What it deletes, once the emission is pinned (wz bodies; SCE's own are SCE's to name):

- `ext_admit::chain::ChainAdmission`'s lent-read path: `show`, `admitted`, the per-read choice of the
  set in `read_request` and `read_response`; `network_message::read_request_view`;
- the second readers of a kept body: `reply::decode_responder_ext_body`,
  `sample::decode_source_info_payload`, the lent callers of `declare_ext_keyexpr::parse_ext_keyexpr_body`,
  and the four `BodyHook` impls (`query-decode.md` section 4);
- the generated temporaries the views are copied from (`QueryView::read_into_with`'s copy and the
  arm's default before it), and `walk_chain_with` with `ChainAdmit::admit_judged` from every lent
  read (SCE's runtime keeps what an observer's read needs, if anything);
- GET-2 (section 7) is folded into this step.

### 10.4 The peer's send is not a loss

zenoh-pico's send stage is the flush alone: `_z_transport_tx_send_n_msg` (1,026 B, 399 Ir),
`_z_send_n_msg` (813 B, 254), `_z_link_send_wbuf` (276 B, 130), `send` (128), the TCP write
(41 B, 28). The message's bytes are written into its batch by `_z_wbuf_write_bytes` (448 B, 795 Ir),
`_z_wbuf_write` (250 B, 198) and the encoders, which the rules count as reply-encode (2,374). wz
writes the message into its link's record in the send stage (`PlaceState::push_within` 230,
`write_message` 136, `RingLend::lend` 146, `TxRoute::push` 142, `tx_slot_send` 240 for the two
messages, `dispatch_network_message_in` 300 for the two) and encodes in reply-encode (845). The
pair is 2,650 against 3,319: wz writes a reply's two messages 669 instructions under zenoh-pico. No
step replaces it; the rules are left as they are, and the pair is read together.

### 10.5 Steps

Each step lands when ready and its tests are green; a step between may grow an image, measured and
written in `deploy/size-steps/register/GET.toml`. Judged when finished: the two cells of 10.2 and 10.3
at their targets, no old body beside a new one, RAM not grown.

| step | what | layer | waits on |
|---|---|---|---|
| GET-S1 | the get's row lent to its door: the engine's reserve answers the row, the door writes the options into it; `GetOrder` and the door's `QueryAsk` go; `issue_order` reads the row | entry, register | the coordinator's word on the port's change (every engine's `issue_get`) |
| GET-S2 | `issue_order` and `ask_legs` one body; `GetAsked`, `PendingGetAsk` as a copy, and `GetSend`'s request cells go | register | GET-S1 |
| GET-S3 | the get's options defaults written as stores where they are fewer bytes than the image | entry | GET-S1 |
| GET-D0 | the emission's shape asked of SCE (10.3), with `fold-codec`'s R1 to R3 merged into it | decode | the coordinator, to SCE |
| GET-D1 | the pin that emits it, and the wz bodies of 10.3 deleted | decode | SCE's answer, GET-D0 |

### 10.6 What this section does not know

- zenoh-pico's Ir by line, for `z_get_with_parameters_substr`, `_z_query`, `_z_request_decode`,
  `_z_msg_ext_decode_iter`, `_z_zint64_decode` and the Response's reads: the same per-line reading
  the measuring session made of `order_get`, on the zenoh-pico arm's `callgrind` file of the same run.
- `issue_order`'s Ir by line: which of its 950 are the copies 10.2 deletes and which the legs' walk,
  which stays.
- The rest of each decode stage past its six largest functions (546 of the Request's 1,730).
- zenoh-pico's bytes in the package's own build.
