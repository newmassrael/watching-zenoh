# The sessions area of the api image, body by body: a map of its jobs and their owners

Status: reading, 2026-12-18, lane sessions-map-1218. Nothing was built, run or measured by this
lane. Every figure is read from the explain report of main `40e52bfc6e` that the coordinating
session ran for `pico-api-coop-nostd` (`size_ledger_gate.py --explain --lines '.'`, zenoh-pico pin
`6a881c21dad1`; the report names its measured commit `e54abad383`, which differs from
`40e52bfc6e` in `engine/replay.rs` and a test file only). Every estimate is marked as one. The
register is read at origin/main `61a260ac02`.

Area `sessions`, api: wz 153,760 B in 693 bodies against zenoh-pico 50,259 B in 340 bodies, over by
103,501. It is the largest losing cell of the image.

## 1. Method

- **A body's bytes in the area** are the report's (`areas.sessions.wz.symbols`): each byte by the
  source line its line table names, an inlined `core` line by its caller's file. A body here is a
  symbol of the image, so a function inlined into several symbols is counted in each.
- **A job** is the work a body does, read from its name and, where the name does not say, from the
  source function that holds most of its area bytes. The jobs follow
  `docs/size/win-design/win-sessions.md` section 3, split where one of its jobs mixes two works
  (KEYS out of DECL, SEND out of PUT, DUES out of READ, FACES apart from CONN). zenoh-pico's 340
  bodies are given to the same jobs by name. The register's families
  (`deploy/size_register.toml`) are not the jobs: a family's pattern takes bodies of several jobs
  (`SessionTables` puts `take_get` and `settle_leg` in `declare`; `call_pinned` and
  `pin_walk` are `publish-tx`), so they are named only where a row is read.
- **A job zenoh-pico does in another area** has zenoh-pico 0 here; its bytes elsewhere are given by
  name (whole bodies whose names say the work, an indication only, not a bound).
- **An owner** is a step of `deploy/size-steps/register/` still to land (`branch` or
  `not-started`, no row in `landed.toml`) whose design takes the job. "Named" is the bytes of the
  job's bodies that a row's `deletes` names; a job a design's job table takes with no body named is
  "by design".
- **Not read here:** whether each owner's lane is alive (worktree, last commit), and the peer and
  client images.

## 2. The jobs

wz and zenoh-pico are bytes in the area (bodies); "over" is wz minus zenoh-pico. Ordered by over.

| job | wz | zenoh-pico | wz over | wz bodies (largest, B) | zenoh-pico bodies (largest, B) |
|---|---:|---:|---:|---|---|
| DECL own declarations and undeclarations, every kind | 20,351 (39) | 8,377 (51) | 11,974 | `session_tables::SessionTables::declare` 4,400, `engine::Session::declare_row` 4,082, `session_tables::SessionTables::undeclare` 1,996 | `src/net/liveliness.c` @ `_z_register_liveliness_subscriber` 643, `src/net/primitives.c` @ `_z_register_queryable` 608, `include/session/session.h` @ `_z_register_subscription` 605 |
| OPEN the open and the close | 13,894 (42) | 3,110 (25) | 10,784 | `engine::Session::assemble` 3,999, `engine::Session::close` 1,501, `session::batch_door` 927 | `src/session/utils.c` @ `_z_session_init` 545, `src/net/session.c` @ `_z_open` 505, `src/net/session.c` @ `_z_open_locators_peer` 423 |
| GROUP a multicast group: join, members, step | 7,974 (48) | 0 (0) | 7,974 | `group_step::StepReads::take` 1,136, `engine::Session::settle_groups` 1,008, `engine::Session::group_life` 993 | - (elsewhere about 11,867) |
| CONN the faces' watchers: link and transport events, `z_info_*` | 8,862 (19) | 996 (13) | 7,866 | `engine::Session::tell_faces` 2,706, `connectivity::declare_listener` 1,975, `Telling::read_row` 1,269 | `include/session/utils.h` @ `z_declare_link_events_listener` 163, `src/net/session.c` @ `_z_info` 146, `include/session/utils.h` @ `z_declare_transport_events_listener` 127 |
| TEXT locators, endpoints and addresses as text | 7,164 (26) | 0 (0) | 7,164 | `group_locator::parse_group_locator` 1,359, `endpoint::read_endpoint` 662, `json::escape_pieces` 586 | - (elsewhere about 6,267) |
| GET a get issued, its replies admitted, its end | 15,345 (26) | 8,260 (69) | 7,085 | `engine::Session::get_on` 6,251, `engine::registry::admit_to` 2,295, `engine::Session::retire_gets_by` 1,253 | `src/net/primitives.c` @ `_z_query` 851, `src/session/query.c` @ `_z_trigger_query_reply_partial_inner` 651, `src/session/loopback.c` @ `_z_session_deliver_reply_locally` 471 |
| PUT a put decided and placed on the faces | 7,180 (13) | 481 (5) | 6,699 | `engine::Session::put_on_faces` 2,692, `engine::Session::decide_put` 1,795, `engine::push::put::LinkLeg::send_as` 711 | `src/net/primitives.c` @ `_z_write` 255, `include/session/weak_session.h` @ `_z_publisher_put_impl` 145, `include/session/weak_session.h` @ `_z_publisher_delete_impl` 61 |
| REST small bodies of no job | 5,883 (124) | 67 (1) | 5,816 | `engine::Session::walk_column` 342, `ptr::drop_in_place` 221, `byte_run::ChainRun::of` 192 | `src/session/query.c` @ `_z_flush_pending_queries` 67 |
| DELIVER a received sample handed to the subscribers | 8,586 (23) | 3,242 (24) | 5,344 | `engine::Session::call_pinned` 3,058, `engine::Session::hand_lent_push_held` 1,999, `engine::Session::pin_walk` 1,256 | `src/session/subscription.c` @ `_z_trigger_subscriptions_impl` 1,110, `src/net/sample.c` @ `_z_sample_copy` 306, `src/net/sample.c` @ `_z_sample_copy_data` 285 |
| READ the read's turn, the look, a link's receive | 6,560 (35) | 1,318 (2) | 5,242 | `session_state::SessionState::look` 1,910, `face_rejoin::RejoinPair::fragment` 528, `stream_link::StreamFlow::receive` 512 | `src/session/rx.c` @ `_z_handle_network_message` 691, `src/session/rx.c` @ `_z_handle_request` 627 |
| REPLY a peer's query to the queryables, the replies sent | 8,336 (31) | 3,179 (16) | 5,157 | `engine::Session::hand_reply` 1,665, `engine::Session::reply_query` 1,385, `engine::registry::Dispatch::pin_request` 1,186 | `src/session/queryable.c` @ `_z_trigger_queryables` 1,658, `src/net/primitives.c` @ `_z_send_reply` 440, `include/net/query.h` @ `z_query_take_from_loaned` 298 |
| SEND the send place: batch, frame, chain | 4,961 (55) | 0 (0) | 4,961 | `send_place::PlaceState::push_within` 1,733, `send_place::PlaceState::chain_from` 1,194, `send_place::PlaceState::send_batch` 368 | - (elsewhere about 5,816) |
| REMOTE what a peer declares | 5,374 (11) | 2,044 (8) | 3,330 | `slot_observer::SlotObserverOf::dispatch_declare_record` 2,123, `engine::direct::DirectSink::declare` 1,499, `declare::remote::KindDecls::read_token_view` 711 | `src/session/interest.c` @ `_z_interest_process_declares` 672, `src/session/interest.c` @ `_z_interest_process_undeclares` 568, `src/session/liveliness.c` @ `_z_liveliness_process_remote_token_declare` 271 |
| DUES periodic jobs and tickers | 3,094 (11) | 0 (0) | 3,094 | `engine::Session::session_turn` 1,467, `Timing::left_dues` 335, `engine::Session::stop_ticker` 326 | - (elsewhere about 7,812: the executor, `_z_executor_*`, `_z_background_executor_*`, `z_sleep_*`) |
| ADV advanced publisher and subscriber | 3,379 (35) | 992 (16) | 2,387 | `advanced::declare_subscriber_state` 572, `advanced_block::answer_cache` 415, `advanced_publisher::stamp_and_send` 369 | `include/session/weak_session.h` @ `_ze_advanced_subscriber_run_query` 138, `include/session/weak_session.h` @ `ze_advanced_publisher_delete` 122, `include/session/weak_session.h` @ `ze_advanced_publisher_put` 122 |
| SCOUT a scout and the open's lookup | 4,272 (25) | 2,407 (10) | 1,865 | `scout_port::open` 840, `z_scout` 496, `scout_port::Scouting::step` 487 | `src/session/scout.c` @ `_z_scout_inner` 1,930, `src/session/scout.c` @ `_z_scout_process_hello` 228, `src/net/primitives.c` @ `_z_scout` 95 |
| KEYS declared keys and wire expressions resolved | 3,883 (28) | 2,042 (18) | 1,841 | `session_tables::SessionTables::declare_keyexpr_on` 693, `session_tables::admit_key` 604, `wireexpr_resolve::resolve_rows` 501 | `src/session/resource.c` @ `_z_register_resource_inner` 583, `src/session/resource.c` @ `_z_get_keyexpr_from_wireexpr` 272, `src/net/primitives.c` @ `_z_declare_resource` 240 |
| FILTER write filters and matching listeners | 4,520 (16) | 2,889 (23) | 1,631 | `Declarations::publish_verdicts_at` 1,200, `engine::Session::declare_matching` 845, `engine::Session::declare_filtered` 821 | `src/net/filtering.c` @ `_z_write_filter_create` 938, `src/net/filtering.c` @ `_z_write_filter_callback` 501, `src/net/filtering.c` @ `_z_write_filter_session_unregister` 295 |
| REPLAY interests, declarations told again | 7,778 (27) | 6,155 (33) | 1,623 | `engine::replay::at_once::tell_rows` 1,244, `Replays::tell_groups_declared` 1,110, `engine::group::GroupNotes::answer_owed` 1,100 | `src/session/interest.c` @ `_z_interest_send_decl_queryable.part.0` 722, `src/session/interest.c` @ `_z_interest_send_decl_subscriber.part.0` 707, `src/session/interest.c` @ `_z_interest_send_decl_resource.part.0` 685 |
| FACES the face table, peers and their links | 4,169 (48) | 2,755 (9) | 1,414 | `engine::Session::next_peer` 360, `face_table::FaceTable::take` 281, `peer_tables::lend_peer_pools` 245 | `src/net/session.c` @ `_z_open_connect_locator` 1,125, `include/session/weak_session.h` @ `_z_client_reopen_task_fn` 769, `src/net/session.c` @ `_zp_start_transport_tasks` 336 |
| LIVE liveliness tokens and their subscribers | 1,518 (6) | 844 (5) | 674 | `engine::Session::hand_lost_tokens` 507, `Declarations::ask_liveliness_subscriber` 335, `engine::registry::Departed::take_lost_token::{closure#0}` 251 | `src/net/liveliness.c` @ `_z_liveliness_subscription_trigger_history` 329, `src/session/liveliness.c` @ `_z_liveliness_clear` 147, `src/session/subscription.c` @ `_z_trigger_liveliness_subscriptions_undeclare` 134 |
| ADMIN the admin space | 677 (5) | 1,101 (12) | -424 | `admin_space::Answerer::answer::{closure#1}` 404, `FaceRows::row_at` 168, `zp_start_admin_space` 75 | `include/session/weak_session.h` @ `zp_start_admin_space` 421, `include/session/weak_session.h` @ `_ze_admin_space_query_handler_impl` 102, `include/session/utils.h` @ `_ze_admin_space_encode_pico` 85 |
| total | 153,760 (693) | 50,259 (340) | 103,501 | | |

The jobs zenoh-pico does in another area: GROUP (`_z_multicast_handle_transport_message`,
`_z_listen_udp_multicast`, `_z_join_encode` ...), TEXT (`_z_str_intmap_from_strn`,
`_z_locator_from_string` ...), SEND (`_z_transport_tx_send_n_msg`, `_z_wbuf_write_bytes` ...),
DUES (`_z_executor_*`, `_z_background_executor_*`, `z_sleep_*`, in the language and driver areas,
with the periodic queries 472 and 730). Their figures above are by name over the whole image.

CONN is two areas on both sides: zenoh-pico's listeners and their history are in the doors area
(`vendor/zenoh-pico/src/api/connectivity.c` @ `static void _z_connectivity_replay_link_history(`, 4,789 B by line
over the image), wz's pico door `connectivity.rs` holds 3,799 B by line over the image beside the
8,862 here. Read over both areas the job is about 12,661 against 5,785: over by about 6,900. Read as
whole bodies, which counts zenoh-pico's containers too, it is 14,522 against 12,580: over by 1,942
(`docs/size/steps/conn-one-reader.md` section 2, which replaces both figures).

## 3. The owners

| job | wz over | rows (owner: ids, status) | named in `deletes` (B) | state |
|---|---:|---|---:|---|
| DECL | 11,974 | `decl-table-1218`: DT-1, DT-2, DT-3, DT-4, DT-5; `l3-decl`: OL-2a (branch), OL-3e; `doors-struct-1218`: KH-2; `ws-conn-1216`: OL-2d; `sz-dleft-1210`: irb-R2 | 2,032 of 20,351 | owned |
| OPEN | 10,784 | `session-open-s1c-1216`: OI-1, OI-1a, OI-1b, OI-1c, OI-2, OI-3, OI-4, OI-R1, OI-R2, OI-6; `session-open-1215`: WP-2; `sessionsback`: cfg-L1 | 2,593 of 13,894 | owned |
| GROUP | 7,974 | `group-one`: G0-f, G0-o, G0-g, G0-L, OL-8c, OL-6c; `unowned`: left-reread | 2,928 of 7,974 | owned |
| CONN | 7,866 | `ws-conn-1216`: OL-8f, OL-2d | 2,884 of 8,862 | partly: named 2,884, the rest by design only |
| TEXT | 7,164 | `ws-text-scout-1216`: WS-2; `ws-text-scout`: OL-8g, left-text; `link-words`: WP-6 | 3,607 of 7,164 | owned |
| GET | 7,085 | `perf-tx`: GQ-1, GQ-2, GQ-3, GQ-4, GQ-5; `sz-get-1215`: F5-1r, F5-2r, F5-7, F5-8; `sz-get`: F5-2g, F5-2t, F5-4; `ax-form-1216`: AX-2b | 339 of 15,345 | owned (by design) |
| PUT | 6,699 | `perf-tx`: OL-3a; `perf-tx-struct-1215`: WP-4; `doors-struct-1218`: TB-PUT, TB-PUT-a4; `sz-get-1215`: F5-7 | 6,648 of 7,180 | owned |
| REST | 5,816 | `ws-conn-1216`: OL-8j, OL-4b, OL-5; `own-kernel-1217`: OK-2, OK-3a, OK-3b, OK-3c, OK-4a, OK-4b | 630 of 5,883 | owned (by design) |
| DELIVER | 5,344 | `perf-rx`: OL-2b; `ws-conn-1216`: OL-2d; `doors-struct-1218`: TB-PUT-a3 | 0 of 8,586 | by design only |
| READ | 5,242 | `l3-readturn`: l3-W1, l3-W2, l3-W1-L4, l3-W1-L5, l3-W1-L6, l3-W1-L7a, l3-W1-L7b, l3-W2-a1, l3-W2-a2A, l3-K1; `readturn`: OL-3b, OL-8b, OL-6a; `a27f`: LR-6, left-read; `pp-wait`: WP-7 | 2,295 of 6,560 | owned |
| REPLY | 5,157 | `perf-tx`: GQ-6; `sz-get`: F5-6, qa-Q5a, qa-Q5b; `ax-form-1216`: AX-7 | 1,415 of 8,336 | owned |
| SEND | 4,961 | `perf-tx`: OL-8d, OL-6b, OL-8d1; `sized-gap2-1211`: ltx-S5r; `a731`: S3-5b | 3,143 of 4,961 | owned |
| REMOTE | 3,330 | `perf-rx`: OL-2b; `pp-wait`: WP-3 | 0 of 5,374 | by design only |
| DUES | 3,094 | `link-slots`: WW-E; `l3-readturn-1215`: WP-1; `readturn`: OL-8b | 1,729 of 3,094 | owned |
| ADV | 2,387 | `doors-struct-1218`: ADV-1, ADV-2; `ws-adv-1216`: WS-4; `preset-api-b`: OL-8h; `unowned`: left-advanced | 1,381 of 3,379 | owned, rest `unowned` |
| SCOUT | 1,865 | `preset-scout`: OL-8i; `win-peer`: WP-8, WP-9; `ws-text-scout-1216`: WS-3; `unowned`: WW-S, left-scouting | 2,865 of 4,272 | owned, rest `unowned` |
| KEYS | 1,841 | `decl-table-1218`: DT-2, DT-4; `doors-struct-1218`: KH-2 | 501 of 3,883 | owned |
| FILTER | 1,631 | `l3-decl`: OL-2a (branch); `decl-table-1218`: DT-5; `perf-tx`: OL-8d; `unowned`: left-matching | 2,949 of 4,520 | owned, rest `unowned` |
| REPLAY | 1,623 | `l3-session-owners`: WP-5; `group-one`: G0-L; `size-request-sendchange-1215`: S2-R1; `decl-table-1218`: DT-2 | 4,067 of 7,778 | owned |
| FACES | 1,414 | `sz-get-1215`: PR-1, PR-2, router-egress-one-form; `link-slots`: WW-ROW; `l3-readturn-1215`: WP-1 | 570 of 4,169 | owned |
| LIVE | 674 | - | 0 of 1,518 | **none** |
| ADMIN | -424 | `unowned`: left-platform | 0 of 677 | none (under) |

"Named" counts a body once per job whatever rows name it; a row of another job may name a body of
this one (`GQ-4` names `SessionTables::retire_marked`, read under DECL). The rows owned by
`unowned` (`left-*`, `WW-S`) are readings still to be taken, not owners.

Every job but LIVE and ADMIN has a step still to land. Three jobs are owned in a weak sense only:

- **CONN**: `OL-8f` (`ws-conn-1216`, estimate 577 to 772) names `tell_faces` and
  `link_of_row`; `OL-2d` (`ws-conn-1216`, the engine's row view: `registry`, `pinned`,
  `deliveries`, `reach` ...; CONN and DECL, 5,000 to 7,000 for both) names no body. The faces'
  watcher steps of `win-sessions.md` (WS-1, WS-1s, WS-1f, WS-1o) landed. 5,978 B of the job's
  bodies are named by no row: the row reader `Telling::read_row`, `connectivity::declare_listener`,
  `LinkTexts::read`, `ListenerGate::tell` and `retire`, `z_info_links`. (`win-sessions.md`
  read CONN as 5,535 B over `tell_faces`, `Connectivity::declare` and `link_of_row`; this map
  also counts the row reader's own body, the listeners' gates and the `z_info_*` doors in it.)
- **DELIVER** and **REMOTE**: `OL-2b` (`perf-rx`, not-started, estimate 8,000 to 11,000 for
  both, `docs/size/win-design/sessions-one-layer.md` section 4) with no `deletes`; DELIVER's
  `pinned` and `deliveries` are in `OL-2d`'s modules, REMOTE's tables in `WP-3`'s
  (`pp-wait`), neither with `deletes`. The step `win-sessions.md` gave DELIVER first,
  `rx-route`, is withdrawn. No body of the two jobs (13,960 B) is named.

LIVE (over by 674) has no row in the area; `S4-liveliness` walks the driver's liveliness bodies.

## 4. The three largest jobs no step names

Each is read from the line table: the bytes of a source function inside every body of the job, and
the number of bodies it appears in. A function in several bodies is a copy. The causes are
hypotheses read from the table and the source; nothing was measured. They are looked for inside
one procedure (a key resolved again, a row walked again, a lock taken again), not in the layer
seam: removing a record between two layers grew the nostd image by 480 B in DT-1, because the
shared body it fed was inlined at every call. The inlined `core` share (28% of the area) is not a
cause either: `docs/size/steps/core-inline.md` bounds what any structure inside it takes back at
2.9%.

### 4.1 CONN, over by 7,866 here (about 6,900 over both areas)

By source owner: engine 4,221 B, core 4,388 B; inlined `core` 2,753 B.

| source function (file @ function) | B | bodies |
|---|---:|---|
| `wz-capi-coop/src/engine/told.rs` @ `read_row` | 2,342 | 3: `Telling::read_row` 743, inlined in `tell_faces` 839 and `connectivity::declare_listener` 760 |
| `wz-session-core/src/face_listener_rows.rs` @ `ListenerRows::declare`, `ListenerRows::tell`, `ListenerGate::tell`, `retire`, `init_at` and nine smaller | 1,905 | 7 |
| `wz-capi-coop/src/engine.rs` @ `face_link_at` | 428 | 2: `z_info_links`, `z_info_transports` |
| `wz-capi-coop/src/engine/told.rs` @ `Pick::offer` | 184 | 2 |
| `wz-session-core/src/plane_lock.rs` @ `Queued::with` | 143 | 2 |
| `wz-capi-coop/src/engine.rs` @ `announced_face_link_at` | 129 | 1 |

What the table says:

- **The one row reader is written three times.** `read_row` (the walk of the faces' rows, then the
  group members', that picks the asked row) is a trait method of the session's state, called from
  the tell of the changes and from the history a listener's declare reads, and kept out of line for
  the rest.
- **A history reads a row per lock and per walk.** `connectivity.rs` @ `fn declare_listener` asks
  `announced_face_link_at(at)` for `at` = 0, 1, ...; each call takes the session's lock
  (`lock_called`) and walks the rows from the first to the `at`-th. n rows cost n holds and n
  walks.
- **Each `z_info_*` door has its own copy of the face walk** (`face_link_at`, 214 B each).

zenoh-pico's shape: a history is one walk of the transport's peers under one hold of the peer
mutex, calling the listener for each (`vendor/zenoh-pico/src/api/connectivity.c` @ `static void _z_connectivity_replay_link_history(`);
an event is told off one clone of the listener map taken under the session mutex
(`vendor/zenoh-pico/src/api/connectivity.c` @ `snapshot = _z_connectivity_link_listener_intmap_clone(&session->_connectivity_link_event_listeners);`).

Hypothesis (estimate): the history read as one walk of the rows under one hold, its rows copied out
for the listener as the tell copies them, leaves one caller of the row walk per kind of read; the
two inlined copies (1,599 B) and the second `face_link_at` (214 B) are the bytes in question,
about 1,500 to 2,000 B on the api image. wz calls the listener with no lock held, so a program may
call back into the session; zenoh-pico calls it under the peer mutex. The copy-out stays.

### 4.2 DELIVER, over by 5,344

By source owner: engine 3,258 B, core 5,078 B; inlined `core` 1,640 B.

| source function (file @ function) | B | bodies |
|---|---:|---|
| `wz-capi-coop/src/engine/pinned.rs` @ `call_pinned`, `pin_walk`, `pin_and_call`, `pin_history` and their frames | 1,558 | 3 |
| `wz-session-core/src/reply_hold.rs` @ `HeldReply::record` | 554 | 1: `call_pinned` |
| `wz-session-core/src/pubsub/in_place.rs` @ `sample_of`, `lent_body`, `SubscriberPeer::lend_sample_apart` and its frame | 870 | 1: `hand_lent_push_held` |
| `wz-session-core/src/session_tables.rs` @ `SubscriberPlace::write_listener`, `PinReach::reaches` | 386 | 2 |
| `wz-session-core/src/row_callback.rs` @ `AtomicWord::update` | 177 | 2: `call_pinned`, `pin_walk` |
| `wz-session-core/src/declare/liveliness_subscriber.rs` @ `RemoteTokens::next_known_token`, `wz-capi-coop/src/engine/registry.rs` @ `next_history_token` | 231 | 1: `pin_walk` |
| `wz-capi-coop/src/engine/deliveries.rs` (`Deliveries`, `Entered::drop`) | 721 | 9 |

What the table says:

- **The reached rows are walked twice and each row's word written twice.** The delivery pins each
  subscriber the key reaches under the session's lock (`pin_walk`, over `PinReach::reaches`),
  then calls each pinned row with the lock let go of (`call_pinned`); the row's word
  (`AtomicWord::update`) is written in both.
- **One hand-out carries the other jobs' arms.** `call_pinned` holds the get's reply consolidation
  (`HeldReply::record`, 554 B) and `pin_walk` the liveliness history tokens (231 B): the hand-out
  is the one every sample, token and reply goes through, so its body grows with each kind.
- **The sample is laid out where the record lies** (`hand_lent_push_held`, 1,999 B) and the deliveries'
  bookkeeping (`Deliveries`, 721 B over nine bodies) keeps a callback that steps the session from
  handing out inside itself.

zenoh-pico's shape: the key is resolved once and the matching subscriptions taken as one rc clone of
a cached list under the session mutex
(`vendor/zenoh-pico/src/session/subscription.c` @ `static z_result_t _z_subscription_get_infos(`); the list is
walked once with the mutex let go of, one sample for all but the last subscriber, which a copy
serves (`vendor/zenoh-pico/src/session/subscription.c` @ `ret = _z_sample_copy(&sample_copy, &sample);`).
`_z_trigger_subscriptions_impl` is 1,110 B.

Hypothesis (estimate): the reached rows taken once, as one list the call walks, deletes one of the
two walks and one of the two writes of each row's word; how much of 1,558 B that is was not read.
The arms of other jobs in the hand-out (785 B) are F5-8's subject, which wants them there; they move
with the hand-out, not out of it.

### 4.3 REMOTE, over by 3,330

By source owner: engine 875 B, core 4,326 B; inlined `core` 806 B.

| source function (file @ function) | B | bodies |
|---|---:|---|
| `wz-session-core/src/slot_observer.rs` @ `SlotObserverOf::declarations_of_record` | 362 | 3: `dispatch_declare_record`, `KeyMeets::new::call`, its closure |
| `wz-session-core/src/wireexpr_resolve.rs` @ `resolve_parts` | 196 | 3: `dispatch_declare_record`, `DirectSink::declare`, `KindDecls::read_token_view` |
| `wz-session-core/src/wireexpr_resolve.rs` @ `MappingSpaces::of_aliases` | 168 | 2: `dispatch_declare_record`, `DirectSink::declare` |
| `wz-session-core/src/id_map.rs` @ `PooledIdMap::count_refused` | 130 | 3 |
| `wz-session-core/src/declare/remote.rs` (frames, `apply_undeclared`, `apply_declared`, `reach_of`, `Met::read` and twenty smaller) | 1,437 | 9 |
| `wz-capi-coop/src/engine/pinned.rs` @ `hand_peer_token`, `engine/replies.rs` @ `hand_token` | 205 | 1: `DirectSink::declare` |

What the table says:

- **A declaration's wire key is resolved in two bodies.** The core's
  `dispatch_declare_record` resolves it to dispatch the record to its kind's table; the engine's
  `DirectSink::declare` (`direct.rs` @ `fn declare`) resolves it again for a token it hands to a
  liveliness get or subscriber, and `KindDecls::read_token_view` a third time for tokens read apart.
- **The record's read is copied** (`declarations_of_record` in three bodies) and the id map's refusal
  count with it.
- **Tokens take their own path** (`read_token_view`, 711 B) beside the other kinds'.

zenoh-pico's shape: one switch over the kind, one resolve of the key
(`vendor/zenoh-pico/src/session/interest.c` @ `if (_z_get_keyexpr_from_wireexpr(zn, &key, decl_key, peer, true) != _Z_RES_OK) {`),
one hold of the session mutex in which the declaration is kept and the interests it reaches are
collected (`vendor/zenoh-pico/src/session/interest.c` @ `__unsafe_z_get_interest_by_key_and_flags(zn, flags, &key, decl->_interest_id);`),
then the callbacks with the mutex let go of. `_z_interest_process_declares` is 672 B, the
undeclares' 568.

Hypothesis (estimate): the key resolved once, by the dispatch, and handed with the record to the
token's hand-out takes out the second and third resolve (up to 364 B of `resolve_parts` and
`of_aliases`) and the token path's own read; this is OL-2b's "one dispatcher, one hand-out", read
by line. Not measured. Replaced by `docs/size/steps/remote-one-relation.md` section 3: the three
resolves are three paths, not one repeated, and the find that is repeated is the row's.

## 5. What the map does not say

- A job's "over" is not a target. The bound of a job zenoh-pico does elsewhere is 0 here, and moving
  such a body to its layer's area is a place, not a step (`win-sessions.md` section 2).
- The jobs are read by name; a body doing two works is counted in the one its name says (`call_pinned`
  under DELIVER holds 554 B of GET's work).
- The peer and client images and the four-image verdict of any hypothesis above are not read.

## 6. The owners by live lane, 2026-12-18 13:05

Section 3 named owners by the register. This section names them by the lanes that are alive (a
worktree or a commit within the last hours), asked by the coordinating session after OL-2d was
withdrawn. The jobs and their bytes are section 2's, unchanged: every one of the 693 bodies is in
one job (the 22 rows add up to 153,760 against 50,259, over by 103,501), read off the same line
table (`40e52bfc6e`). The lanes are named by the coordinating session's keys where it gave one: GQ
`perf-tx`, D5 the doors' half (`doors-struct-1218`), `one-drive`, G0 the multicast group
(`group-one`), OC `session-open`, and `codec-rx` and `codec-tx`, whose work lies in the codec area
and touches the sessions area only where a record kind is handed over (REMOTE, READ).

| job | wz over | wz | zenoh-pico (same job) | live lane (its branch) | state |
|---|---:|---:|---:|---|---|
| DECL | 11,974 | 20,351 | 8,377 | `decl-table-1218` DT (`dt6-code-1218`); D5 (`doors-d5-1218`, a filtered entity's facts in its declaration) | owned |
| OPEN | 10,784 | 13,894 | 3,110 | OC (`oc-1218`) | owned |
| GROUP | 7,974 | 7,974 | 0 (about 11,867 elsewhere) | G0 (`g0o-w2`); `one-drive` (a group's row by the face's one look) | owned |
| CONN | 7,866 | 8,862 | 996 (4,789 in the doors area) | `rx-deliver-1218`: RXD-C1 landed; by whole bodies about 1,650 over and no cause left (`conn-one-reader.md` section 6) | read, closed |
| TEXT | 7,164 | 7,164 | 0 (about 6,267 elsewhere) | `ws-text-scout-1216` WS-2 (`ws2c-land-1218`) | owned |
| GET | 7,085 | 15,345 | 8,260 | GQ (`get-one-1218`); `sz-get` F5 | owned |
| PUT | 6,699 | 7,180 | 481 | `perf-tx-struct-1215` (`put-one-1218`); doors TB-PUT | owned |
| REST | 5,816 | 5,883 | 67 | none: `ws-conn-1216` (OL-8j, OL-4b, OL-5) has no worktree, last commit 19 hours ago | **no owner** |
| DELIVER | 5,344 | 8,586 | 3,242 | `rx-deliver-1218`: read, no replacement (the sample's path over by 1,502, the rest the other jobs' arms and attribution; `deliver-one-hand-out.md`), RXD-D1 deferred | read, closed |
| READ | 5,242 | 6,560 | 1,318 | `l3-readturn` (`l3-wait-mut`, `l3-lease-pace`); `one-drive` (`one-drive-1218`) | owned |
| REPLY | 5,157 | 8,336 | 3,179 | GQ-6; `sz-get` F5-6; the doors' query (`door-query-1218`) | owned |
| SEND | 4,961 | 4,961 | 0 (about 5,816 elsewhere) | GQ's OL-8d1 (`ol8d1-s4`); `put-one-1218` | owned |
| REMOTE | 3,330 | 5,374 | 2,044 | `rx-deliver-1218` RXD-R1 (api -1,840 with its switches, to land); `codec-rx` (`codec-rx-c3`, every record kind by one body) | owned |
| DUES | 3,094 | 3,094 | 0 (about 7,812 elsewhere, the executor) | `one-drive` (the unit-receive lane's reading) | closed: under by job |
| ADV | 2,387 | 3,379 | 992 | D5's ADV-1, ADV-2; `ws-adv-1216` | owned |
| SCOUT | 1,865 | 4,272 | 2,407 | `preset-scout` (`preset-scout-ship-1217`, 24 hours) | weak |
| KEYS | 1,841 | 3,883 | 2,042 | D5's KH; DT; `kxsize` | owned |
| FILTER | 1,631 | 4,520 | 2,889 | D5 (`d5-engine-1218`); DT-5 | owned |
| REPLAY | 1,623 | 7,778 | 6,155 | none: WP-5 (`l3-session-owners`) and S2-R1 (`size-request-sendchange-1215`) have no live branch | **no owner** |
| FACES | 1,414 | 4,169 | 2,755 | `link-slots` WW-ROW (`ww-row-r6-spike`); `sz-get-1215` PR-1 | owned |
| LIVE | 674 | 1,518 | 844 | none | no owner (small) |
| ADMIN | -424 | 677 | 1,101 | - | under |

The three largest jobs with no live owner, the next design targets:

1. **REST, over by 5,816**: 124 small bodies of no job (`Session::walk_column` 342,
   `ptr::drop_in_place` 221, `byte_run::ChainRun::of` 192 ...). Its rows (OL-8j "REST to its bound",
   OL-4b fields not cells, OL-5 rows proven by their handle) are a dead lane's. A design reads the
   bodies by what they do first: a small body is often a job's own piece the map could not name.
2. **DUES, over by 3,094 in the area and under by job**: the session's periodic work and its tickers
   (`Session::session_turn` 1,467, `Timing::left_dues` 335, `Session::stop_ticker` 326). zenoh-pico
   does the same job in its executor, in the language and driver areas (`_z_executor_*`,
   `_z_background_executor_*`, `z_sleep_*`, the periodic queries 472 and 730 among them): 7,812 api,
   4,475 client, 4,475 peer, against wz's whole timer machine of about 3,953, 1,358 and 1,855. Closed
   with no step, as the unit-receive lane read it; the coordinating session gave the job to the
   `one-drive` lane.
3. **REPLAY, over by 1,623**: interests and declarations told again (`replay::at_once::tell_rows`
   1,244, `Replays::tell_groups_declared` 1,110, `GroupNotes::answer_owed` 1,100) against
   zenoh-pico's `src/session/interest.c`. Next after it: SCOUT (1,865, a lane 24 hours quiet) and
   LIVE (674, never owned).

CONN and DELIVER were read and closed by this lane: each is over in the area by more than its job
is over by whole bodies, zenoh-pico's share lying in other areas, and neither holds a cause of the
replacement kind. They are not targets.
