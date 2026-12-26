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
| GET-2 | withdrawn, handed to the receive-decode lane (section 10.5): `reply::decode_responder_ext_body` (`reply.rs` line 509) and its call from `reply/in_place.rs`, once the slot keeps the responder's body (SCE R3); `ChainAdmission::show` on the lent reads, once the document states the target's range (SR16 of `codec-parity.md`) |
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
get still loses, 1.07 asking and 1.05 answering. This section names the structure that puts the
get's cells under zenoh-pico, cell by cell, and the bodies it deletes. It replaces sections 6 and 7 as
the plan; the steps already landed stay landed.

The cells are shared out: this lane owns the entry, the register, the executor and the send; the read
and the decode of a received message, on both sides, are the receive-decode lane's (DEC), which
replaces the one decoder both sides read with. Section 10.5 hands it this note's readings.

Figures: the package form's run of section 0 (`opcount`, host-peer-admin, tcp, 8 B, zenoh-pico
1.10.2, GET-4's run), Ir a get by function. Bytes: wz's are the symbols of the api image at GET-4
(Linux, the size verdict's receipt); zenoh-pico's are `nm -S` of a host build of its shared
library, its build flags not the package's, so they are of the same order, not the same figure.
**Ir by line of zenoh-pico's bodies is not measured**: the run gives them by function, and its
per-line reading of wz (section 6.1) has no twin for zenoh-pico yet (section 10.7).

### 10.1 What loses, read by pairs of stages

A stage boundary is drawn by the rules' function names, and zenoh-pico and wz cut one piece of work
at different functions. Where two stages hold one piece of work, they are read as their sum.

| side | cells | zenoh-pico | wz | wz less zenoh-pico | lane |
|---|---|---:|---:|---:|---|
| asking | entry | 258 | 536 | +278 | GET (10.2) |
| asking | register | 1,031 | 1,117 | +86 | GET (10.2) |
| asking | executor | 173 | 391 | +218 | GET (10.3) |
| answering | executor | 161 | 418 | +257 | GET (10.3) |
| answering | send + reply-encode | 3,319 | 2,650 | -669 | GET (10.4) |
| asking | decode | 1,434 | 2,235 | +801 | DEC (10.5) |
| answering | decode | 861 | 1,730 | +869 | DEC (10.5) |
| both | read | 1,235 / 451 | 1,310 / 696 | +75 / +245 | DEC (10.5) |
| asking | request | 1,971 | 1,815 | -156 | wz wins |
| asking | reply + final | 2,935 | 2,324 | -611 | wz wins |
| answering | trigger | 3,440 | 2,651 | -789 | wz wins |

### 10.2 The entry and the register: a get written once, into its row, by its door

zenoh-pico, line by line (its API, its primitives and its session's query table):

| body | bytes | Ir | what its lines do |
|---|---:|---:|---|
| `z_get` | 87 | 43 | `strlen(parameters)`, then the substring form |
| `z_get_with_parameters_substr` | 372 | 90 | the closure copied and nulled (2 words); `opt = *options` (one struct copy) or the defaults; `timeout_ms == 0` made 10,000; the token's pointer; `_z_n_qos_make`; one call of `_z_query` with 18 arguments; three drops of what was moved in (null tests) |
| `z_get_options_default` | 76 | 21 | eleven stores |
| `_z_strstr`, `_z_bstrstr`, `_z_parameters_has_anyke` | 49, 178, 131 | 80 | the time selector and `_anyke` searched in the parameters (counted as entry by the rules, called from `_z_query`) |
| `_z_query` | 1,153 | 440 | the peers counted; the key copied; AUTO resolved; the session's lock; **the pending query filled in place**, field by field (eleven stores); the lock let go; the wire key; `_z_n_msg_make_query`; `_z_send_n_msg` |
| `_z_unsafe_register_pending_query` | 74 | 461 | `qid = zn->_query_id++` and one list push, its `malloc` |
| `_z_n_msg_make_query` | 423 | 60 | the Request built on the stack from the arguments |
| `_z_session_is_closed`, `_z_pending_query_register_cancellation`, `_z_declared_keyexpr_alias_to_wire` | 36, 485, 111 | 70 | |

The work is: one door that reads the options once and searches the parameters, one write of the
pending record in place, and the message built from what the call holds.

wz, as GET-4 left it:

| body | bytes | Ir | what it does that zenoh-pico's does not |
|---|---:|---:|---|
| `z_get`, `c_str_len` | 126, 14 | 37, 17 | the same `strlen`, out of line (54 against 43) |
| `write_defaults` (the program's `z_get_options_default`) | 121 | 71 | a 144-byte image copied and the rest set, two library calls, where zenoh-pico makes eleven stores |
| `order_get` | 2,872 | 322 | reads the options into a `QueryAsk` (`state_defaults`, `stated_by` 46, `write_query`, `lend_value`), then writes a `GetOrder` over it: the get described twice before the engine sees it. Alone larger than zenoh-pico's whole entry |
| `ReplyKeyExpr::from_parameter_bytes_in` | 491 | 16 | the parameters' search: zenoh-pico's 80 |
| `Session::issue_order` (`ask_legs` inlined) | 6,506 | 950 | reads the `GetOrder` into a `GetAsked`, the `GetAsked` into a `PendingGetAsk` and a `GetSend` of eleven cells, reserves the row from the `PendingGetAsk`, and writes the Request from the `GetSend` |
| `Session::faces_reached` | 399 | 167 | the faces the get reaches; zenoh-pico asks its one transport |

The get passes through four records (`QueryAsk`, `GetOrder`, `GetAsked`, `PendingGetAsk` with
`GetSend`) before its row is written; zenoh-pico passes its arguments and writes its pending record
once. The records mostly borrow (`GetOrder` holds `&QueryAsk`, `GetAsked` holds it again), so they
are not copies of the get's values, and by Ir they are not where the door's cost lies: in the
measuring session's per-line reading of `order_get` (274 a get, before GET-4) no line is above 14,
and the lines this structure deletes are the `GetOrder`'s build (`get.rs` 1673 and 1686, 23),
`QueryAsk::PLAIN` (4) and the three `GetFrom` matches (13): about 40 of the entry's 536.
`stated_by` (46) is the refusal of six enum values at the door (the owner's ruling of 2026-12-21),
which zenoh-pico does not make; it stays wherever the options are written. What of
`issue_order`'s 950 the records cost is not measured (section 10.7), and the register's target
waits on that reading. Section 10.2.1 reads the door line by line.

**The structure: one door, one row.** As a declaration is (`docs/design/one-decl-body.md`, the row
filled by its door): the door is one body that reads the options once and searches the parameters,
as zenoh-pico's substring form does, and nothing else. It asks the engine for the get's row, under the
hold that reserves it, and writes what the options state into the row where it stands (target,
consolidation, timeout, QoS, acceptance, destination, the value, the attachment and the encoding lent
for the call, the key's wire form). The engine owes the legs and writes the Request from the row and
the lent parts, under the same hold. One description, the row, read by the one writer of the Request.
Nothing of the get is copied between the door and the row.

| cell | zenoh-pico | wz now | wz target |
|---|---:|---:|---:|
| entry | 258 | 536 | at most 200 |
| register | 1,031 | 1,117 | at most 900 |

Read by the parts zenoh-pico's own figures give: `strlen` and the call at zenoh-pico's 43; the door's
read of the options at its substring form's 90; the defaults as stores, at its 21; the parameters'
search at wz's 16 against its 80. The register's row is written once, as zenoh-pico's `_z_query` writes
its record, and wz has no `malloc` for the record (zenoh-pico's 461); what `issue_order`'s 950 keep
past the copies is the legs' walk, which section 10.7 asks to be read by line.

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
- `write_defaults`' image copy for the get's options, where its rows' stores are fewer bytes than
  the image (read at its step; zenoh-pico's 76 bytes and 21 Ir are the figure to beat).

Kept: the walk of the faces a get reaches (`Reach`, the leg columns), which zenoh-pico does not
have; the leg columns are the row's, not a copy.

### 10.2.1 The door, line by line, by what zenoh-pico does at that place

The measuring session's per-line reading of `order_get` (274 Ir a get, at `eb32b96fd58`, whose code
is `4727cc1049c`'s, before GET-4; lines of `crates/wz-capi-pico/src/get.rs` there). Each line is
read by what zenoh-pico does at that place in `z_get_with_parameters_substr` (its API's get door):

- **S**, the same work, which zenoh-pico's door does too;
- **E**, work zenoh-pico does elsewhere, in a body the rules count as register (`_z_query`) or as
  entry under another name;
- **R**, the refusal at the door the owner ruled (enum values, 2026-12-21), which zenoh-pico does not
  make: kept, and counted in the target;
- **B**, a wz feature zenoh-pico has not;
- **F**, form: none of zenoh-pico's lines does it, and no event needs it.

| line | what | Ir | kind | zenoh-pico at that place |
|---|---|---:|---|---|
| get.rs:0 | the frame | 6 | F | boundary and compiler code of the frame |
| 1205 | state_defaults: timeout default | 2 | S | `opt.timeout_ms == 0` made the default |
| 1230 | state_query!: the call of `stated_by` | 7 | R | none: the options are copied whole, no enum judged |
| 1270 | write_query: parameters | 3 | S | the parameters handed to `_z_query` |
| 1275 | write_query: `_anyke` searched | 6 | E | `_z_parameters_has_anyke` in `_z_query` (entry by the rules) |
| 1307 | lend_value: a moved value as one slice | 11 | S | `_z_bytes_from_moved(opt.payload)` |
| 1319 | lend_value: value and encoding | 7 | S | the payload and encoding handed to `_z_query` |
| 1321 | lend_value: attachment | 2 | S | `_z_bytes_from_moved(opt.attachment)` |
| 1341 | adopted: a moved value with no room refused | 4 | F | none: a moved value is the caller's, never copied |
| 1425 | adopt_reply_closure: the closure read | 3 | S | `closure = callback->_this._val` |
| 1426 | adopt_reply_closure: the source nulled | 3 | S | `z_internal_closure_reply_null` |
| 1433 | or_answer!: a refusal matched | 5 | F | none: its door returns `_z_query`'s code once |
| 1434 | or_answer!: the value taken | 6 | F | as above |
| 1473 | order_get's prologue | 11 | F | a prologue of 6 arguments; wz's frame holds the order |
| 1489 | QueryAsk::PLAIN | 4 | F | `z_get_options_t opt` (the copy is pico's line 1789, counted in its 90) |
| 1496 | match on GetFrom: the options | 4 | F | none: one door a kind |
| 1498 | options null test | 2 | S | `if (options != NULL)` |
| 1517 | take_moved_bytes: payload, encoding | 9 | S | `_z_bytes_from_moved`, `_z_encoding_from_moved` |
| 1520 | take_moved_bytes: attachment | 2 | S | as above |
| 1526 | source info, cancellation token | 5 | S | `opt.source_info`, `opt.cancellation_token` |
| 1549 | tokens: the kind tested | 5 | F | none: one door a kind |
| 1553 | match on GetFrom: where asked | 4 | F | none: one door a kind |
| 1576 | open_session_handle (GET-4 inlined it) | 3 | E | `_z_session_is_closed` in `_z_query` (register) |
| 1579 | keyexpr_str: the key as text | 3 | E | the key copied in `_z_query` (register) |
| 1582 | wire_key_of: the wire form | 13 | E | `_z_declared_keyexpr_alias_to_wire` in `_z_query` (register, 16) |
| 1632 | the querier as the get's owner | 2 | B | none: a querier's release in zenoh-pico ends no get |
| 1673 | GetOrder written | 13 | F | none: `_z_query` takes 18 arguments |
| 1686 | order_get's epilogue and the issue's answer | 10 | F | `return ret` and the three drops (null tests) |
| inlined | core::ptr (moves of the order and the closure) | 25 | F | |
| inlined | core::option (the Option combinators) | 16 | F | |
| inlined | other inlined files, not matched to a name | 26 | F | |

| kind | Ir |
|---|---:|
| S | 49 |
| E | 25 |
| R | 7 (and `stated_by`'s own 46) |
| B | 2 |
| F | 139 |
| lines under 2 Ir each, not listed by the reading | 52 |
| **sum** | **274** |

The rest of the entry, by function (the GET-4 run): `z_get` 37 and `c_str_len` 17 against zenoh-pico's
`z_get` 43 (S); the program's `z_get_options_default` as `write_defaults` 71 against 21 (S, its 50
over zenoh-pico's are the image's copy and its two library calls, F); `stated_by` 46 (R);
`from_parameter_bytes_in` 16 against zenoh-pico's search of the parameters, 80 (S, wz under it).

**What one door, one row reaches.** It deletes `GetOrder`'s build (1673, 23), `QueryAsk::PLAIN` (4)
and the matches on `GetFrom` (1496, 1549, 1553, 13): about 40, the entry at about 496 against the
target of 200. It does not reach it.

**What reaches it: the door as zenoh-pico's, one a kind, its work handed to the engine in one call.**
Counted from the table, the entry keeps its S and R and its parameters' search, and loses its F:

| part | Ir |
|---|---:|
| `z_get` with `strlen`, at zenoh-pico's | 43 |
| the defaults as stores, at zenoh-pico's | 21 |
| the door's S lines | 49 |
| the door's R: the call and `stated_by` | 53 |
| the door's B | 2 |
| the parameters' search: `from_parameter_bytes_in` and the `_anyke` test | 22 |
| a prologue and an epilogue of one call | 10 |
| **entry** | **200** |

So the target is reached only where:

1. every F line goes: one door a kind with no `GetFrom` dispatch, the options read typed into the
   arguments of the engine's one call (no `QueryAsk` image written over by its defaults, no
   `GetOrder`), one refusal answer for the door (no `or_answer!` a line), no moved value refused for
   room (a moved value borrowed as it lies), and no struct moved through the frame;
2. the E lines (the key as text, its wire form, the session's handle, 19) are made where zenoh-pico
   makes them, in the engine's hold that writes the get's row: they leave the entry and are counted
   in the register;
3. the 52 Ir of lines under 2 Ir each are F in the same proportion as the listed lines; if they are S,
   the entry is about 230, over the target by about 30, and the target is read again.

The register's share, and so the form of the engine's one call (section 10.6, GET-S1), is set by
`issue_order`'s per-line reading, which this section does not have yet.

### 10.2.2 The engine's one call: its form, and what it deletes of `issue_order`

**The call.** One door a kind writes one value on its frame and hands it to the engine's one issue of
a get. It is `GetOrder` made the get's only record: the query held in it by value, written in place
by its door, no `QueryAsk` beside it, no `GetFrom`; what the issue reads it reads there. The
cancellation token stays an argument: it holds a count of the token, which the engine keeps past the
order, so taking it out of an order lent by reference would write a replacement into it.

```rust
// wz-capi-port
pub enum GetOf<'a> {
    // by value: the door writes the query's slots here once, from its typed options
    Query(QueryAsk<'a>),
    Tokens { timeout_ms: u32, told: DeadlineTold },
}
pub struct GetOrder<'a> {
    pub keyexpr: &'a str,
    pub wire: &'a WireKey,     // formed by the door now; see "the E lines" below
    pub of: GetOf<'a>,
    pub links: LinkRestriction,
    pub filter: Option<FilterId>,
}
pub trait SessionApi {
    fn issue_get(&self, order: &GetOrder<'_>, token: Option<TokenRef>, callback: Reply)
        -> Result<usize, Refusal>;
}
```

- **What it takes:** the order by reference (one pointer), the callback by value, moved once into the
  get's row or dropped on a refusal.
- **Where it writes:** the get's row, reserved, then filled by one call, every column at once
  (`GetSlot::fill` takes the callback, `expose`, the owner and the arrival; `GetSlot::arriving` and
  `GetSlot::asked_for` go, each a move of the slot by value). The request is written from the order
  where it lies, by the get's leg as it is now.
- **What it refuses with:** `Refusal` as now (`Closed`, `NotStarted`, `TableFull`, `KeyTooLong`,
  `NotHonoured`, `NotBuilt`, `Unavailable`, `ExceedsCapacity`, `Cancelled`); the door keeps
  only its own (the closure null, an enum value, the key not a text, the link statement), answered
  once.

**The E lines.** The key's text (`keyexpr_str`) and the session's handle are the door's: they read
the ABI's loan, which no engine knows. The wire form (`wire_key_of`, 13) reads the ABI's declared
key, also the ABI's; the engine reads it again in its hold (`sent_wire`). Moving it into the hold
takes a port form of a declared key that every ABI lends, which is not in this step but
its own (GET-S1b): the 19 stay the door's until it, and the entry's target is read with them (section 10.2.1's sum, 200, is then 219, and
the target of the entry and register together is what is judged).

**The 218 places.** `GetOrder` and `GetOf` are named on 218 lines: 77 in 18 files of the bodies
(the port 11, `wz-capi-coop` 8, `wz-capi-core` 31, `wz-capi-pico` 6, `wz-capi-c` 5, `wz-zenoh`
12, `wz-ext-pubsub` 4), 141 in tests. The call changes the order's `of` to a value: every line
that builds an order changes (`GetOf::Query(&query)` to `GetOf::Query(query)`), every match on it
reads it by reference, and the borrowed form goes from every engine's `issue_get`. A test that
builds its query beside the order keeps its lines but the one that builds the order.

**What it deletes of `issue_order`, line by line** (the measuring session's reading at GET-4,
`e9e44fbb192`, `issue_order` self 548 Ir, 950 inclusive; lines of `crates/wz-capi-coop/src/engine.rs`
there):

| line | Ir | what | in the call's form |
|---|---:|---|---|
| line 0 | 87 | the frame and code no line owns | smaller with the frame: `GetAsked`, `GetBy` and the slot moves leave it; how much is read at the step |
| `core::ptr` 1966 | 37 | moves of values | deleted in part: the slot moved by `arriving` and `asked_for`, the `GetAsked` built from the order; which moves are which is read from the step's assembly |
| `core::mem` 978 | 12 | a value replaced | deleted: `by.take()`, the callback taken out of its `Option<GetBy>` where the call moves it once |
| 20386 | 17 | `let send = GetSend {` | in part: `keyexpr`, `request`, `shm` and `report` read from the order; the cells the legs write (`rid`, `refused`, `legs`, `ended_now`, ...) stay |
| 20575 | 9 | `slot.asked_for(...)` | deleted: the owner written with the row's ask |
| `core::option` 634, 2877 | 11, 9 | `asked_for.query.map`, `and_then`, `Option::take` | in part: the kind read once off the order, not asked of an `Option` at each use |
| `session_tables.rs` 4683 | 5 | `Self { owner, ..self }`, the slot moved by `asked_for` | deleted, with 20575 |
| `core::iter` macros, `zip` 300 | 24, 14 | walks of the legs and their notes | stay: the walk of the faces a get reaches, which zenoh-pico has not (it asks its one transport) |
| 20620, 20634 | 13, 4 | `self.faces_reached(core, reach)`; `while let Some(at) = next(from)`, the walk of the set | GET-S4: a read of the kept set, walked once for one face |
| 20199, 20260, 20265 | 10, 7, 8 | the body's entry; its call carrying the token, the callback and `ended`; its return | stay: one body, one call |
| `session_tables.rs` 8089 | 11 | `settle_leg(.., LegSettle::OweLinks { links })`, a leg's links settled | stays: the leg's settle |
| `session_tables.rs` 3867, 4889, 7710 | 7, 5, 4 | the row's kind, its deadline against the tables' next, the kind's bound | stay: the reserve, as zenoh-pico's pending query is inserted with its timeout |
| 18994 | 9 | `write_lane(&leg, ..)`, the leg's write in place | the send's (LC-7) |
| 20712 | 5 | a remote get of a group | stays (`group`) |
| `ptr` 2163, 848; `option` 2876, 744; `atomic` 4320; `non_null` 1663; `iter` 279; `uint` 2526 | 9, 6; 9, 5; 7; 7; 7; 9 | library lines inlined into the body | read at the step's assembly; the moves among them are S1's |
| an unnamed file, 199 | 10 | not matched to a name | read at the step |

Read so, the call deletes about 60 to 80 of `issue_order`'s 548 (37 and 12 in part or whole, 9, part
of 17 and of 20, and the frame's share). The register is 1,117 against a target of 900; with the call,
about 1,040 to 1,060. **The call does not reach the register's target either.** What stays is the walk
of the legs (`faces_reached` 167, the `iter` and `zip` lines, the legs' notes), which zenoh-pico does
not have because it asks one transport; and `_z_unsafe_register_pending_query`'s 461 is mostly its
`malloc`, which wz does not pay. Read like with like, register less zenoh-pico's `malloc` (461 inclusive, 20 its own) is about
590 for zenoh-pico against wz's 1,117: the walk of the legs is the cell's loss.

**The structure that closes it: the faces a get reaches, decided where routes change.** Which faces
a get of a key reaches moves only when a declaration or a face moves (a queryable declared or
undeclared, a face opened, closed or its interest answered); a get itself moves none of it. So the
set is kept ahead, written at those changes, and the get walks that set alone: no judging of every
face at every get, and no second path beside the walk. A set of one face is walked once and the
walk ends, which is what zenoh-pico's one transport costs. `faces_reached`, read at each get now
(13 Ir at its call), becomes a read of the kept set; what it judges moves to the places that change
routes (GET-S4). The measuring session's third reading, by line, with zenoh-pico built for line
reading and its code checked unchanged (a get 10,550.0 against 10,549.6), asking side:

| body | wz Ir | its lines | in GET-S4 |
|---|---:|---|---|
| `faces_reached` | 71 | the walk of the up wires under the reach (16101 9, `Iterator` 2503 9 and line 0 6, 16104 4, an unnamed file's 80, 103, 110: 9, the atomic read 3, `uint` 3: 43 in all); the set's mark (16100) and its return (16095 7, 16105 8) | the walk and its judging go to the route changes; the read of the set and its mark stay: at most 30 |
| `issue_order` 20620, 20634 | 13, 4 | the call, the walk of the set | stay, once for one face |
| `write_face`'s closure | 64 | the place's sending mark (888, 890, 893: 24), the leg's `send_on` | the send's (LC-7) |
| `PlaceState::push_within` | 115 (answering 230) | the message into the link's record | the send's (LC-7) |
| `LinksLent` | 73 (answering 146) | the face's link lent under its lock | the send's (LC-7) |
| `TxRegion::lend` | 30 (answering 60) | the record's region lent | the send's (LC-7) |
| `dispatch_network_message_in`, `tx_slot_send` | 150, 120 | the message's dispatch, the slot's send | the send's (LC-7) |

zenoh-pico walks nothing here: `_z_query` (181, its line 0 now 0) asks its one transport, and its
send's three layers are `_z_transport_tx_send_n_msg` 118, `_z_link_send_wbuf` 65 and
`_z_send_n_msg` 53 on the asking side. A kept set of one face costs its read and one turn of the
walk, which is what that one transport costs.

### 10.2.3 GET-S4: the faces a get reaches, decided where routes change

Each get now calls `Session::faces_reached(core, reach)`. It draws the take's number
(`Session::next_put`, which marks the set so a link placed after the take is written nothing). Then
it walks every placed face (`up_wires_on`, `faces.placed()`) and judges each face against the get's
reach (`filter_scope::Reach`). Every judgement reads a fact about the face that only a change of
routes moves. None of them reads the get, except to say which kept set it asks for:

| judgement, today per get and per face | where it is read now | the route change that decides it ahead | kept where, and as what | what the get reads |
|---|---|---|---|---|
| a face is placed | `faces.placed()`, the walk | a face's place taken or let go (an open, a close) | the face table: the set of placed faces, one bit a place | the set |
| its link is up | `FaceRec::up_wire`, an atomic read a face | the link established, or closed or lost at its lease | the same set: a place's bit is set when its link comes up, cleared when it goes | the set |
| its link is in the get's set of links | `Reach::face`: `RowLinks::admits(face_link(row))` | a face placed on a link slot (`PeerTables::face_link`, fixed for the face's life) | the faces of each link slot, written as the face is placed | the up set AND the slots the get's set names; for a set of every link, the up set itself |
| its peer declared what a querier's filter counts (`write-filter-scope = link`) | `FilterMatch::declared_on(row)`: the face's remote queryables against the filter's key | a peer's queryable declared or undeclared on a key the filter counts; its face closed | the filter's row: the faces whose peers declared a match, which the filter's own answer already reads face by face | the up set AND the row's set |
| its peer is the node a get is addressed to (`get-to-peer`) | `Reach::reaches_peer`: the face's facts' peer | the face's link came up and its peer announced its zid | the place of each node's face, written at that open, cleared at its close | the one place, or none |

What stays per get: the take's number, the AND of at most three words, and the walk of the set's
bits, once for each face it holds. The put shares `faces_reached`; a put held by a gate
(`link-history-gate`) is judged by time, which no route change decides, so a gated put tests its
gate on each face of its set, out of line as it is now (`reaches_node`), and no second walk
stands beside the set's.

Deleted: the walk of every placed face and its four judgements at each get and each put;
`up_wires_on` as a filter over the face table. Measured against the asking side's
`faces_reached` (71 Ir, 43 of them the walk and its judgements): at most 30.

Step S4a, the faces up. The links' generation (`LinkSupervisor::generation`) already counts every
change that can move a face's up state: a link put in, brought up or ended, and a face placed or
let go. The put's verdicts and prepared puts stand on the same count. The session core keeps the set
of faces whose link is up, marked with the generation it was read at (`handed::FacesUp`), in the
layer that owns which faces a publish goes to. A take
under the same generation reads the set and walks no face. The first take after a change reads the
faces once and keeps the set again, so the walk runs once per route change, not once per get. A
test build checks the kept set against a fresh read at every take whose generation stands.
`faces_reached` copies the set, stamped with the take's number (`FaceSlots::stamped`). For a
reach that takes every face up (`Reach::takes_every_face`: no set, no filter, no node, no gate),
that copy is the answer. Deleted in S4a: the walk of every placed face and its up judgement at each
get and each put that states none of them. The link-slot, filter and node judgements stay per face
for a reach that states them, until the steps after S4a keep their sets as the table above says. The
measured get states none of them.

Step S4c, S4a's image paid back. S4a left three walks in `faces_reached`: the refill of the kept set
(`FacesUp::at`), and the walk that judged a reach over it, which the compiler made twice, once for
each answer of its every-face test. The body was out of line and called, not copied to its callers.
Its first form had one walk of the placed faces serve both, and a reach that stated a set, a filter,
a node or a gate gave the kept set up for it, on the reading that the set saved such a reach only the
up judgement of the faces placed and not up. That reading was wrong: a get on a set of links took 88
Ir more (`faces_reached` 158.0 to 246.0), since the kept set also spares the walk of the face table,
one place at a time. So every reach reads the kept set now. One loop walks its bits, or every place
where a link has changed since the set was kept, judges each face by `FaceWires::reaches_face` where
the reach states something, and keeps the faces up again. Deleted: `FacesUp::at`,
`FaceWires::faces_up` and the second compiled copy of the judging walk.

The images of the first form alone against its merge base 8a91d32cad9, RAM 0 in each:

| | nostd | pdef | api | ship |
|---|---:|---:|---:|---:|
| flash | -16 | -688 | -608 | -608 |
| `faces_reached` | none | -623 | -605 | -611 |

So S4c gives back most of what S4a added to the body (751, 727, 723).

S4 is complete when a get's op side costs no more than zenoh-pico's in the same run, and when no
judged image is larger than at its base. S1 measured the op side at 11,255 Ir against 10,553
(1.07), so S4 and the steps after it owe that gap.

S1's images, judged on its landing against main: nostd -16, pdef +880, api +1,760, ship +1,736, RAM
0. The growth is S1's doors, read by symbol:

| image | `order_get` deleted | `get_on_session` | `get_on_querier` | `snapshot_on_session` | the rest |
|---|---|---|---|---|---|
| api | -2,686 | +1,886 | +2,065 | +534 | -84 |
| ship | -2,773 | +1,981 | +2,032 | +568 | -80 |
| pdef | -2,430 | +1,377 | +1,678 | +382 | -144 |

The rest of each row is `open_session_handle` (-66), the exported `z_*get*` entries (-9 to -25
each), `issue_order` (-33 to +35) and one ask of the advanced subscriber (+43 to +47). The one
body for every kind became three doors. Each door got its own inlined copy of the part every kind
shares: the moves of the closure and the token (`Moved::take`, `Moved::adopt`, `Moved::lend`),
the refusal of a door (`door_refused`) and the call into the engine (`issue`). That copying is the
+1.7K that S4 owes the images. Each shared part becomes one body out of line, so each door keeps
only the reading of its own kind. The target is the three doors together at most `order_get`'s
bytes in each image (api 2,686). This is judged with the finished replacement, beside the op side.

Measured by stages (`opcount`, host-peer-admin, tcp, 8 B, the asking side, Ir a get):

| | S1 | S4a | S4b's first form |
|---|---:|---:|---:|
| op | 11,258.2 | 11,145.2 | 11,198.4 |
| entry | 495.0 | 495.0 | 548.0 |
| register | 1,118.9 | 1,006.9 | 1,006.9 |
| `faces_reached` | 167.0 | 55.0 | 55.0 |

S4a takes 113, and the register is under zenoh-pico's 1,031.1. `faces_reached` is 25 over its target
of 30. S4b's first form put the five shared parts out of line for every get and gave 53 back, all in
the entry: `Moved::take` 40, `Moved::lend` 37, `Moved::adopt` 24 and `write_query` 18. The measured
get moves no value in, so three of those four made, asked and lent a record of nothing.

Step S4b, its form now: a door keeps a record of what its options move in only where they move
something in. `Moved::take` tests the options' pointers for null, as zenoh-pico's door does at its
drops, and the bodies that take a value and lend it (`Moved::taken`, `Moved::lend_held`) are one
each, out of line, run by a get that carries one. A get that carries none states no value, or its
querier's encoding over no bytes. The closure is adopted in the door. `write_query` and `issue` are
one body each, called by the doors that need them: every get completes its query and is issued.
The entry of this form is 459.1 at `101af0bce23` (section 10.8), under S4a's 495.

The images of S4a, S4b and S2 together (HEAD 032a8fc196 against merge base cd00a9bd7d): nostd +16,
pdef +1,200, api +464, ship +548, RAM 0 in each. By symbol, bytes:

| | pdef | api | ship |
|---|---:|---:|---:|
| `faces_reached` (S4a) | +751 | +727 | +723 |
| the shared bodies `lend_held`, `write_query`, `taken`, `issue` (S4b) | +702 | +781 | +825 |
| the three doors and `has_bare_flag` (S4b) | -487 | -586 | -559 |
| `issue_order` with its closure in api and ship (S2) | -128 | -511 | -603 |

S4b misses its image target: its shared bodies cost more than the doors gave back, +215, +195 and
+266. The three doors are about 4,030 bytes in api without the shared bodies, against the 2,686 of
`order_get`. So S4b stands only if its entry measures under S4a's 495, and the doors' bytes are
still owed.

### 10.2.4 GET-S2: the issue one body over the order

`Session::issue_order` judges the get, walks its legs and settles them, in one body. `ask_legs` and
`GetAsked` are deleted: what the get asks, its timeout, its links and what its querier's filter
counts are read off the door's `GetOrder` where it lies. The ends the issue's holds wrote are handed
out after what the legs hold is let go of, as they were when the legs were a body of their own.
`GetSend` holds the order in place of a key and a query's parts of its own. The row is written in
place: `GetSlot` lends the `PendingGetAsk` its caller wrote and `GetSlot::fill` reads the row's
columns off it, where the slot carried a copy of three of them.

What section 10.2 lists and this step keeps, and why:

- `GetSend`'s `rid` and `abi`. They are decided under the session's lock and read by each leg's write
  after it is let go of, where the row cannot be read.
- `GetSend`'s `shm` and `report`. No order states the buffer, and the report is the issue's own notes
  over the caller's.
- `GetBy` and its `Option`. A get refused inside the hold drops its callback once the hold is let go
  of, so the callback stays outside the hold until the row takes it.
- `PendingGetAsk` as a type: it is what the reservation judges.

Compiled, `ask_legs` was already inlined into `issue_order`, so this step is not expected to close the
register's gap by itself. Its images are in 10.2.3, with S4's. Its Ir is counted only together with S4a, S4b and
S4c (section 10.8).

### 10.3 The executor: a wake runs the row its wait found

zenoh-pico, line by line (its runtime's executor and its background executor):

| body | bytes | Ir | what its lines do |
|---|---:|---:|---|
| `_z_executor_spin` | 1,065 | 72.3 | the sleeping queue's context set; a loop that takes the next future and skips an idle or suspended one; the future's call; its schedule written by what it answered (running, sleeping, ready, suspended) |
| `_z_executor_get_next_fut` | 838 | 69.4 | the sleeping queue's head peeked; its wake time against the clock; the ready deque popped |
| `_z_executor_get_status` | | 21 | what the executor holds, for the run's wait |
| `_z_background_executor_inner_run_forever` | 377 | 19 | the waiters' count; the spin; a wait on the condition until the next wake |

A wake is: take the one future whose time came, call it, write its schedule. (`_z_executor_spin` and
`_z_executor_get_next_fut` are the measuring session's second reading, by body; the others are the
first.)

wz (asking 391, answering 418):

| body | bytes | Ir | what it does that zenoh-pico's does not |
|---|---:|---:|---|
| `Session::pump` (`pump_wait`, `turn_rows` inlined) | 1,405 | 214 | the pass: the wait gathered over the rows, the pass's reading, the walk of the rows, `settle_pass`, `end_pass`, whether the run goes again |
| `Session::row_turn` | 1,189 | 177 | for each row the walk meets: `step_due`, `step_owed` (six tests), the walk, and four tests of whether the life is looked at (`moved`, the life's time, `look_unwaited`, `dial_opened`) |

wz judges every row at every wake, and books the pass around it; zenoh-pico runs the one future whose
time came.

**The structure: a wake runs the row its wait found.** The wait answers the rows it found ready and the
one row whose time came; the wake steps those rows, no walk of the others and no pass's books around
it; the life of a face is told by the events that move it, not judged at each turn. This is the
structure `docs/design/read-life-by-events.md` (`l3-W2`, the read waits on its rows' entries and
looks at no input) and `docs/size/steps/look-by-events.md` (`RD-1-P2`, the look told by its events)
already name, and their rows already list what it deletes (`Session::row_turn`'s look test and
client form, `Session::look`, `Session::look_input`, `KeptWaits`, `Session::pass_on_kept`,
`Session::settle_kept`, `Session::rows_due_us`, `Session::end_wait`, `FoundPorts`, ...). One body
does this work: the get's executor is theirs finished, not a second turn beside them.

| cell | zenoh-pico | wz now | wz target |
|---|---:|---:|---:|
| executor, asking | 173 | 391 | at most 165 |
| executor, answering | 161 | 418 | at most 155 |

What it deletes beyond those rows: the pass's `settle_pass` and `end_pass` on a wake that stepped
one row; `step_owed`'s tests that the wait's answer decides.

### 10.4 The send: the put's one body, and no loss

zenoh-pico's send stage is the flush alone: `_z_transport_tx_send_n_msg` (1,026 B, 399 Ir),
`_z_send_n_msg` (813 B, 254), `_z_link_send_wbuf` (276 B, 130), `send` (128), the TCP write
(41 B, 28): four layers and the system's `send`. The message's bytes are written into its batch by
`_z_wbuf_write_bytes` (448 B, 795 Ir), `_z_wbuf_write` (250 B, 198) and the encoders, which the rules
count as reply-encode (2,374). wz writes the message into its link's record in the send stage
(`PlaceState::push_within` 230, `write_message` 136, `RingLend::lend` 146, `TxRoute::push` 142,
`tx_slot_send` 240 for the two messages, `dispatch_network_message_in` 300 for the two) and encodes
in reply-encode (845). The pair is 2,650 against 3,319: wz writes a reply's two messages 669
instructions under zenoh-pico.

**The structure: a get's sends take the put's send body.** The Request, the Reply and the Final are
written where they go by the one body a put sends by, `send_on_place` of the link-choice lane's step
LC-7 (`docs/design/put-link-choice.md`, lane `link-pick-1221`): the face's place claimed, the message
encoded into the link's record where it stands, the record flushed. The get keeps no send body of its
own; what of `dispatch_network_message_in`, `tx_slot_send`, `TxRoute::push` and `RingLend::lend` the
put no longer takes, the get no longer takes either.

| cell | zenoh-pico | wz now | wz target |
|---|---:|---:|---:|
| answering send + reply-encode | 3,319 | 2,650 | at most 2,400 |
| answering send, the message's write counted where zenoh-pico counts its own (`_z_wbuf_write_bytes` in reply-encode) | 945 | not split yet | at most 900 |

The second row asks the rules to count wz's write of a message's bytes with its encoders, as
zenoh-pico's are, so that the send stage holds the same work on both sides (section 10.7).

What it deletes: the get's own way into the place, named at LC-7's design when its `send_on_place` is
written (it is not in the register yet).

### 10.5 Handed to the receive-decode lane

The read and the decode of a received message are DEC's. What this lane read of them, for its note:

- zenoh-pico's decode is a hand-written straight-line reader: `_z_network_message_decode` (373 B; one
  header byte, one `switch`), `_z_request_decode` (317 B) and `_z_response_decode` (296 B) reading
  each field once into the message where it lies, a chain read by `_z_msg_ext_decode_iter` (157 B) with
  one `switch` a message on the entry's full identity, and its VLE a call of `_z_uint8_decode` a byte
  (`_z_zint64_decode` 240 and `_z_uint8_decode` 140 of the Request's 861).
- wz's excess is the chain's walk and the admission's judgment, on both sides: `walk_chain_with` 309 /
  326, `ChainAdmit::admit_judged` 206 / 206, `lend_view` 113 / 148, `read_request` 326 /
  `read_response` 152, `SceCursor::read_vle_inner` 111 / 277; `query-decode.md` splits the Request's.
- GET-2 (`reply::decode_responder_ext_body`, the lent reads' `ChainAdmission::show`) is withdrawn and
  its bodies are DEC's to delete.

### 10.6 Steps

Each step lands when ready and its tests are green; a step between may grow an image, measured and
written in `deploy/size-steps/register/GET.toml`. Judged when finished: the four cells of 10.2 and
10.3 at their targets, the send at its, no old body beside a new one, RAM not grown.

| step | what | cell | waits on |
|---|---|---|---|
| GET-S1 | the query held in the order by value and written there by one door a kind; `GetFrom`, the door's `QueryAsk` beside the order, `GetSlot::arriving` and `asked_for` and the borrowed `GetOf::Query` go | entry, register | |
| GET-S1b | a port form of a declared key every ABI lends, so the engine forms the wire key in its hold and the door's 19 go | entry | GET-S1 |
| GET-S2 | `issue_order` and `ask_legs` one body; `GetAsked`, `PendingGetAsk` as a copy, and `GetSend`'s request cells go | register | GET-S1 |
| GET-S3 | the get's options defaults written as stores where they are fewer bytes than the image | entry | GET-S1 |
| GET-S4 | the faces a get reaches kept ahead, written where routes change; the get walks that set alone | register | the walk's lines by line |
| GET-X | the wake runs the row its wait found: `l3-W2` and `RD-1-P2` finished, then `settle_pass` and `end_pass` off a wake of one row | executor | the coordinator's word on those rows' owners |
| GET-S5 | the door's F lines that are left in `get_on_session` (section 10.2.1) | entry | GET-S1b |
| GET-T | the get's Request, Reply and Final sent by `send_on_place` | send | LC-7 |

### 10.7 What this section does not know

- The files the per-line reading leaves unnamed (`issue_order`'s line 199, `faces_reached`'s 80,
  103 and 110): their lines are read again when a run names them.
- `issue_order`'s line 0 (87): how much of it is the frame S1 shrinks, read on S1's own run.
- The send stage split like with like: a rule that counts wz's write of a message's bytes in
  reply-encode, as zenoh-pico's `_z_wbuf_write_bytes` is.
- LC-7's `send_on_place`: its design is not in this clone.
- zenoh-pico's bytes in the package's own build.

### 10.8 What is left, by cell and by step

Counted at `101af0bce23` against its base `f296cfbac0f` (opcount, host-peer-admin, tcp, 8 B, zenoh-pico
1.10.2; both trees with the measuring lane's uncommitted change of `op_probe.c`). The base holds none of
S4a, S4b, S2 and S4c, so the asking side's 11,297.9 to 11,106.9 is the four together; S4c alone is in
10.9. zenoh-pico is at 10,553.2 asking and 8,970.2 answering; wz at 11,106.9 and 9,488.8.

| cell | zenoh-pico | wz | over | step | takes | whose |
|---|---:|---:|---:|---|---:|---|
| entry, asking | 258.0 | 459.1 | +201 | GET-S1b: the key as text, its wire form and the session's handle made in the engine's hold | 19, moved to the register | GET |
| | | | | GET-S3: `write_defaults` 71 as stores, zenoh-pico's 21 | 50 | GET |
| | | | | GET-S5: what is left of the door's F lines in `get_on_session` (225) | 132, all of them | GET |
| executor, asking | 173.5 | 391.4 | +218 | `l3-W2`: `Session::pump` 214 | with the next row, to at most 165 (10.3) | l3-W2 |
| | | | | `PC-4`: `Session::row_turn` 177 | | PC-4 |
| decode, asking | 1,434.0 | 2,233.7 | +800 | the straight read of a chain | 528, measured on the spike S0 | DEC, SCE |
| | | | | the responder's second read; the record's place and hand | 40; 98, a target | DEC, wz |
| | | | | the fields, the key, the Reply, the Put | 213, targets | DEC, SCE |
| decode, answering | 861.0 | 1,824.0 | +963 | the straight read of a chain; the Query read in place | 446, on S0; 154, an older tree | DEC, SCE |
| | | | | `read_request` and `lend_view`, their own | at most 214 | DEC, wz |
| | | | | no step yet | 149 | DEC |
| send, answering | 945.0 | 1,807.0 | +862 | no loss: read with reply-encode, below | | GET-T through LC-7 |

- **The entry's three steps are exactly its excess**: 19, 50 and 132 are 201. The refusal of enum values
  (`stated_by`, 46) stays by the owner's ruling, and the parameters' search under zenoh-pico's pays it.
  The 132 is by subtraction from section 10.2.1's S, R and B lines, not a reading of the landed door.
- **The send is read with reply-encode, as one cell.** The two stages do one work, writing a message
  and sending it, and the rules cut it at different places: zenoh-pico's write of a message's bytes
  (`_z_wbuf_write_bytes` 795, `_z_wbuf_write` 198) is counted in reply-encode, and wz's
  (`PlaceState::write_message` 136 and the place's push) in send. A stage alone compares two
  different works. Together they are 3,359.0 (945.0 + 2,414.0) against 2,802.0 (1,807.0 + 995.0):
  wz is 557 under. LC-7's step 7c takes more off the layers a put and a reply both send through.
- **The executor is two rows' target, split by body**: `pump` (214) goes with `l3-W2`'s waits, and
  `row_turn` (177) with `PC-4`'s one turn. The two together are to end at most at 165; how the 165
  divides is theirs. `RD-1-P2`'s first step (`e37bec855c3`) is in both trees counted, so the +218 is
  what is left with it in. GET-X is their result and no body of its own.
- **The decode's steps**, and which are measured, are `dec.md` 8.2's.

### 10.9 S4c alone, and what each build switch adds to a get

Counted on main `bd712704361` (tcp, 8 B, 800 gets by difference). S4c's first form takes 14 Ir off the
asking side of the default form, 11,117.6 to 11,103.6 (the register 19 less), and added 86 to a get on
a set of links; the kept set read by every reach (10.2.3) is to take that back, and is not counted yet.

What a switch adds to the get, against a form with none of them (asking 11,253.8, answering 9,357.9):

| form | asking | answering |
|---|---:|---:|
| `reader-never-waits` | +555 | +1,323 |
| `reader-never-waits` and `face-send-places` | +461 | +1,466 |
| those of `app-transport`, which brings `reader-never-waits` | +735 | +1,410 |
| `shared-key-ids` | +135 | +135 |

`app-transport`'s own part is 181 asking and 87 answering. The answering side's largest new bodies
under `reader-never-waits` are `write_owed` 340, `send_answers_owed` 181 and `send_owed_at` 135, and
`read_request_view` 300 beside the 286 `read_request` loses.

### 10.10 A candidate: a Final written in place under `reader-never-waits`

Not a step yet. Under the switch a reply already goes where the face's place is free
(`reply_behind_owed`). The Final alone goes round: it is left unsent in its row, the face is marked, and
the same record's end walks the marked faces and writes it (`mark_left_unsent`, `send_answers_owed`,
`send_owed_at`, `write_owed`). Writing it at once where the place is free would spare that walk; the 656
Ir of the three bodies in 10.9 are the most it can take. To settle first:

- the order of a Final written at once against one still left in a row of the same face;
- an answer cut short, which is owed no Final;
- the link's generation, read inside the place as every send reads it (`FaceGate::link`), and the rule
  for a face whose link closes meanwhile;
- the form with a send lock, where the try is of that lock.

### 10.11 Closed

The replacement is the five steps landed: GET-S1, GET-S2, GET-S4, GET-S4b and GET-S4c. A query costs
fewer instructions than zenoh-pico's on main `705ac2c67ac`: 26,780 against 38,893 with one thread and
28,542 against 43,155 with two. No reading of the cells before and after each step is kept, so no cell's
move is claimed for one of them.

What was left is given up, or is another row's:

- GET-S1b, GET-S3 and GET-S5 take instructions off the entry and move no losing cell. Of GET-S3, the
  defaults are written where a NULL options pointer states them, and no more under options or a
  querier that state each of them.
- GET-X is `l3-W2`'s and `PC-4`'s result. GET-T is LC-7's `send_on_place`, which landed.
- The candidate of 10.10 is not built.

The door's `COMPOSED` restated what `QueryParts::composed` rules and is deleted: the door asks
`QueryParts::compose` where the query lies. `state_defaults` stays, twelve lines: an image of the
defaults in its place was measured as GET-1 and withdrawn.

**A get's request id.** It was the row's handle, whose generation lies above a 16-bit index: a row
held again was named in three bytes from its second get and in four from its 33rd, and each reader of
the id took the decode of a long ZInt. The generation now lies above the index's low byte
(`wire_id::request_id_of_word`), two bytes until the row's 64th generation in a table of up to 255
rows. The generation keeps its 16 bits, so an id is repeated no sooner than it was.
