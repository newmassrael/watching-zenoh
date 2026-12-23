# The sessions area as one layer, measured: the engine above the core is the gap

This note reads the sessions area whole on main at `e54abad383`. It does this in the form of a
structural replacement: zenoh-pico's area by file and line, every wz body, the causes, one target,
one experiment that proves it, and the steps.

It is the measured re-read of `docs/size/win-design/sessions-one-layer.md` (2026-12-16). That note
gives the structure (S0 to S6) and its steps (the rows `OL-*`); this one gives their bars and the
bodies they delete. Its first step is the declaration,
`docs/size/steps/one-declaration-table.md` (DT-1 to DT-5). It files no row of its own: each job
below is already a row with an owner, named in section 6.

Readings:

- the explain of main at `e54abad383` (schema 6, run by the coordinator on the measuring host),
  for the cases pico-api-coop-nostd, pico-client-coop-nostd and pico-peer-coop; jobs are the
  register's families (`deploy/size_register.toml`), and a body's layer is its crate and type;
- the receipts of main at `e54abad383` from the size verdict of `a66a995b12` (nostd, pdef,
  api), for the linked bytes of whole bodies (every area). The all-doors DLL was not measured: its
  build failed (`size-ship`, exit 1), an input defect owned elsewhere.

## 1. The cell

| case | wz sessions | zenoh-pico sessions | over | bodies wz / pico |
|---|---:|---:|---:|---:|
| api | 153,760 | 50,259 | +103,501 (3.06) | 693 / 340 |
| client | 53,259 | 24,076 | +29,183 (2.21) | |
| peer | 64,942 | 26,811 | +38,131 (2.42) | |

The area's bodies by the layer that owns them (api / client / peer):

| layer | bytes | what it is |
|---|---:|---|
| the session core (`wz_session_core`) | 47,867 / 22,258 / 25,809 | the tables, the hand-outs, the transport and group code placed here |
| the coop engine's session (`wz_capi_coop`, `Session` and its modules) | 70,080 / 22,308 / 27,843 | each op's other half |
| the seam (engine traits implemented on core types) | 12,444 / 1,923 / 3,924 | 67 / 16 / 30 bodies |
| the engine's view of the rows (`registry`, `pinned`, `told`, `reach`, `filter_scope`, ...) | 5,465 / 872 / 1,085 | a second index |
| the doors (`wz_capi_pico`) | 9,311 / 2,948 / 2,545 | |
| the runtime (`wz_runtime_coop`) | 2,296 / 1,811 / 1,964 | |
| the rest (no crate in the name, `core`, `wz_ext_pubsub`, `wz_session_mcu`, ...) | 6,297 / 1,139 / 1,772 | |

The engine side (its session, the seam and the view) is 87,989 / 25,103 / 32,852 B: 85, 86 and
86 % of each case's gap. The client's core alone is 22,258 B against zenoh-pico's 24,076 for the
whole area.

## 2. zenoh-pico's area, by job

`vendor/zenoh-pico`, bytes in the sessions area, the four largest bodies of each job with the
line they start at. zenoh-pico's session is one struct (`include/zenoh-pico/net/session.h:121`), an
op is one function of `src/net/` and a received message one of `src/session/`.

| job | bytes api / client / peer | bodies (api) | largest bodies (api), file:line under `vendor/zenoh-pico/` |
|---|---:|---:|---|
| declare | 5,474 / 4,561 / 4,561 | 44 | `_z_register_subscription` `src/session/subscription.c:164` 605; `_z_register_subscriber` `src/net/primitives.c:210` 604; `_z_register_resource_inner` `src/session/resource.c:130` 583; `_z_undeclare_subscriber` `src/net/primitives.c:265` 505 |
| publish-tx | 540 / 522 / 522 | 6 | `_z_write` `src/net/primitives.c:170` 255; `_z_publisher_put_impl` `src/api/api.c:1481` 145; `_z_publisher_delete_impl` `src/api/api.c:1588` 61; `z_internal_sample_check` (header) 59 |
| multicast | 83 / 0 / 0 | 2 | `_zp_multicast_failed_result` `src/transport/multicast/lease.c:48` 80; `_zp_multicast_lease_task_fn` `src/transport/multicast/lease.c:136` 3 |
| read-turn | 3 / 0 / 0 | 1 | `_zp_unicast_read_task_fn` `src/transport/unicast/read.c:379` 3 |
| open-close | 3,032 / 2,223 / 2,517 | 17 | `_z_session_init` `src/session/utils.c:57` 545; `_z_open` `src/net/session.c:510` 505; `_z_open_locators_peer` `src/net/session.c:309` 423; `_z_open_locators` `src/net/session.c:393` 402 |
| query | 14,226 / 1,084 / 1,084 | 103 | `_z_trigger_queryables` `src/session/queryable.c:232` 1,658; `_z_query` `src/net/primitives.c:539` 851; `_z_trigger_query_reply_partial_inner` `src/session/query.c:106` 651; `_z_register_queryable` `src/net/primitives.c:320` 608 |
| inbound | 2,586 / 2,409 / 2,409 | 4 | `_z_trigger_subscriptions_impl` `src/session/subscription.c:266` 1,110; `_z_handle_network_message` `src/session/rx.c:177` 691; `_z_handle_request` `src/session/rx.c:93` 627; `_z_trigger_push` `src/session/push.c:25` 158 |
| connectivity | 100 / 0 / 0 | 4 | `z_info_links` `src/api/api.c:1117` 48; `z_info_transports` `src/api/api.c:1072` 20; `_z_connectivity_dispatch_link_event` `src/api/connectivity.c:279` 16; `_z_connectivity_dispatch_transport_event` `src/api/connectivity.c:259` 16 |
| peers | 2,755 / 2,461 / 2,540 | 9 | `_z_open_connect_locator` `src/net/session.c:189` 1,125; `_z_client_reopen_task_fn` `src/net/session.c:554` 769; `_zp_start_transport_tasks` `src/net/session.c:746` 336; `_z_open_bind_listener` `src/net/session.c:285` 297 |
| scouting | 2,407 / 55 / 2,407 | 10 | `_z_scout_inner` `src/session/scout.c:314` 1,930; `_z_scout_process_hello` `src/session/scout.c:241` 228; `_z_scout` `src/net/primitives.c:79` 95; `_z_scout_wait_readable_next` `src/session/scout.c:200` 54 |
| transport | 153 / 28 / 28 | 3 | `_z_transport_events_listener_drop` `src/api/connectivity.c:425` 101; `_z_transport_common_clear` `src/transport/common/transport.c:23` 28; `_z_transport_events_listener_clear` `src/api/connectivity.c:402` 24 |
| advanced | 882 / 166 / 166 | 18 | `ze_advanced_publisher_delete` `src/api/advanced_publisher.c:410` 122; `ze_advanced_publisher_put` `src/api/advanced_publisher.c:394` 122; `_ze_advanced_subscriber_sequenced_state_clear` `src/api/advanced_subscriber.c:129` 85; `_ze_advanced_publisher_state_clear` `src/api/advanced_publisher.c:44` 79 |
| matching | 2,846 / 2,474 / 2,474 | 20 | `_z_write_filter_create` `src/net/filtering.c:228` 938; `_z_write_filter_callback` `src/net/filtering.c:194` 501; `_z_write_filter_session_unregister` `src/net/filtering.c:165` 295; `_z_write_filter_clear` `src/net/filtering.c:313` 209 |
| lease | 79 / 47 / 57 | 2 | `_zp_unicast_failed_result` `src/transport/unicast/lease.c:75` 76; `_zp_unicast_lease_task_fn` `src/transport/unicast/lease.c:128` 3 |
| platform | 142 / 76 / 76 | 6 | `_z_timestamp__z_sample_sortedmap_entry_elem_free` (header) 33; `z_timestamp_new` `src/api/api.c:416` 33; `_z_timestamp_move` `src/session/utils.c:40` 27; `_z_timestamp_duplicate` `src/session/utils.c:38` 20 |
| links | 125 / 0 / 0 | 2 | `_z_link_events_listener_drop` `src/api/connectivity.c:458` 101; `_z_link_events_listener_clear` `src/api/connectivity.c:436` 24 |
| tasks | 1,091 / 829 / 829 | 20 | `_z_cancellation_token_call_handlers` `src/session/cancellation.c:128` 180; `_z_cancellation_token_create` `src/session/cancellation.c:87` 153; `_z_cancellation_handlers_storage_add` `src/session/cancellation.c:49` 138; `_z_cancellation_token_cancel_with_timeout` `src/session/cancellation.c:152` 91 |
| admin | 971 / 0 / 0 | 10 | `zp_start_admin_space` `src/api/admin_space.c:1195` 421; `_ze_admin_space_encode_pico` `src/api/admin_space.c:599` 85; `zp_stop_admin_space` `src/api/admin_space.c:1356` 85; `_ze_admin_space_publish_link_event` `src/api/admin_space.c:1124` 74 |
| payload | 1,721 / 1,688 / 1,688 | 13 | `_z_sample_copy` `src/net/sample.c:81` 306; `_z_sample_copy_data` `src/net/sample.c:34` 285; `_z_sample_move` `src/net/sample.c:51` 282; `_z_sample_steal_data` `src/net/sample.c:19` 224 |
| interest-replay | 7,301 / 5,173 / 5,173 | 26 | `_z_interest_send_decl_queryable` `src/session/interest.c:103` 722; `_z_interest_send_decl_subscriber` `src/session/interest.c:64` 707; `_z_interest_send_decl_resource` `src/session/interest.c:35` 685; `_z_interest_process_declares` `src/session/interest.c:365` 672 |
| liveliness | 3,742 / 280 / 280 | 20 | `_z_register_liveliness_subscriber` `src/net/liveliness.c:169` 643; `_z_declare_liveliness_token` `src/net/liveliness.c:52` 396; `_z_liveliness_subscription_trigger_history` `src/net/liveliness.c:133` 329; `_z_liveliness_process_remote_token_declare` `src/session/liveliness.c:37` 271 |

zenoh-pico's put, read task and multicast sit in its transport area, so three jobs compare whole
only over every area (wz vs zenoh-pico, api | client | peer):

| job | api | client | peer |
|---|---|---|---|
| publish-tx | 30,700 vs 4,398 | 14,232 vs 4,069 | 16,690 vs 4,069 |
| multicast | 40,599 vs 10,462 | 35 vs 164 | 318 vs 164 |
| read-turn | 31,842 vs 3,183 | 11,617 vs 1,914 | 20,059 vs 3,006 |
| declare | 33,619 vs 5,705 | 17,381 vs 4,561 | 17,804 vs 4,561 |
| open-close | 15,572 vs 3,414 | 7,375 vs 2,682 | 11,110 vs 2,976 |
| peers | 18,208 vs 7,160 | 6,230 vs 4,199 | 14,020 vs 5,713 |
| inbound | 12,285 vs 2,586 | 5,455 vs 2,409 | 5,958 vs 2,409 |
| query | 21,536 vs 14,756 | 37 vs 1,151 | 37 vs 1,151 |

## 3. wz's area, every body

By job, the bytes of the area (api: engine side, that is the engine with its seam and view / core /
other, then client and peer), ordered by api's gap:

| job | api: engine / core / other = wz vs pico | client: wz vs pico | peer: wz vs pico | api over pico |
|---|---|---:|---:|---:|
| declare | 13,932 / 15,479 / 2,941 = 32,352 vs 5,474 | 17,140 vs 4,561 | 17,580 vs 4,561 | +26,878 |
| publish-tx | 15,143 / 5,461 / 1,843 = 22,447 vs 540 | 9,892 vs 522 | 11,139 vs 522 | +21,907 |
| multicast | 5,300 / 3,924 / 1,313 = 10,537 vs 83 | 35 vs 0 | 35 vs 0 | +10,454 |
| read-turn | 4,035 / 2,290 / 777 = 7,102 vs 3 | 2,199 vs 0 | 2,771 vs 0 | +7,099 |
| open-close | 7,774 / 529 / 803 = 9,106 vs 3,032 | 4,609 vs 2,223 | 6,359 vs 2,517 | +6,074 |
| query | 13,570 / 3,058 / 2,780 = 19,408 vs 14,226 | 37 vs 1,084 | 37 vs 1,084 | +5,182 |
| text | 250 / 4,258 / 537 = 5,045 vs 0 | 2,784 vs 0 | 3,776 vs 0 | +5,045 |
| inbound | 2,601 / 4,786 / 0 = 7,387 vs 2,586 | 3,822 vs 2,409 | 3,776 vs 2,409 | +4,801 |
| rest | 2,284 / 912 / 166 = 3,362 vs 0 | 721 vs 0 | 849 vs 0 | +3,362 |
| connectivity | 2,706 / 0 / 331 = 3,037 vs 100 | 0 vs 0 | 0 vs 0 | +2,937 |
| peers | 4,084 / 1,002 / 175 = 5,261 vs 2,755 | 1,642 vs 2,461 | 3,415 vs 2,540 | +2,506 |
| scouting | 2,296 / 1,424 / 552 = 4,272 vs 2,407 | 0 vs 55 | 4,268 vs 2,407 | +1,865 |
| transport | 149 / 1,672 / 155 = 1,976 vs 153 | 1,283 vs 28 | 1,315 vs 28 | +1,823 |
| advanced | 0 / 0 / 2,702 = 2,702 vs 882 | 0 vs 166 | 0 vs 166 | +1,820 |
| matching | 4,306 / 0 / 10 = 4,316 vs 2,846 | 2,756 vs 2,474 | 2,753 vs 2,474 | +1,470 |
| lease | 511 / 757 / 171 = 1,439 vs 79 | 785 vs 47 | 908 vs 57 | +1,360 |
| platform | 442 / 0 / 228 = 670 vs 142 | 1,359 vs 76 | 1,438 vs 76 | +528 |
| links | 0 / 0 / 629 = 629 vs 125 | 301 vs 0 | 301 vs 0 | +504 |
| residue | 27 / 0 / 459 = 486 vs 0 | 187 vs 0 | 282 vs 0 | +486 |
| tasks | 1,156 / 62 / 199 = 1,417 vs 1,091 | 0 vs 829 | 0 vs 829 | +326 |
| admin | 0 / 673 / 273 = 946 vs 971 | 0 vs 0 | 0 vs 0 | -25 |
| payload | 0 / 209 / 860 = 1,069 vs 1,721 | 529 vs 1,688 | 529 vs 1,688 | -652 |
| interest-replay | 6,330 / 235 / 0 = 6,565 vs 7,301 | 3,178 vs 5,173 | 3,411 vs 5,173 | -736 |
| liveliness | 1,093 / 1,136 / 0 = 2,229 vs 3,742 | 0 vs 280 | 0 vs 280 | -1,513 |

Every body of 400 B or more, by job, with its layer (`eng` the engine, `seam`, `view`, `core`,
or the crate) and its bytes api / client / peer; the bodies under 400 B are counted. The whole list
is the explain's.

**declare.** `&session_tables::SessionTables>::declare` (core) 4,400 / 4,089 / 4,089; `Session::declare_row` (eng) 4,082 / 2,146 / 2,191; `engine::registry::admit_to` (view) 2,295 / 0 / 0; `&session_tables::SessionTables>::undeclare` (core) 1,996 / 1,616 / 1,616; `connectivity::declare_listener` (wz_capi_pico) 1,975 / 0 / 0; `&engine::registry::Dispatch>::pin_request` (view) 1,186 / 0 / 0; `&session_tables::SessionTables>::admit_listener` (core) 964 / 653 / 653; `Session::undeclare_row_as` (eng) 955 / 295 / 314; `&session_tables::SessionTables>::take_get` (core) 871 / 0 / 0; `&session_state::SessionState as Declarations>::tell_gone` (seam) 803 / 315 / 293; `&session_tables::SessionTables>::declare_keyexpr_on` (core) 693 / 684 / 684; `Session::declare_entity` (eng) 605 / 381 / 381; `session_tables::admit_key` (core) 604 / 604 / 604; `&session_tables::SessionTables>::settle_leg` (core) 589 / 0 / 0; `Session::entity_call_ended` (eng) 554 / 0 / 0; `&session_tables::SessionTables>::declare_own` (core) 506 / 500 / 500; `&session_tables::SessionTables>::entity_as` (core) 478 / 0 / 0; `&session_tables::SessionTables>::name_key` (core) 423 / 423 / 423; `&session_state::SessionState as Declarations>::undo` (seam) 421 / 275 / 262; `&session_tables::SubscriberPlace>::write_listener` (core) 410 / 325 / 325; `&session_tables::PinReach>::reaches` (core) 408 / 393 / 393; 66 bodies under 400 B, 7,134 / 4,441 / 4,852.

**publish-tx.** `Session::call_pinned` (eng) 3,058 / 167 / 167; `Session::put_on_faces` (eng) 2,692 / 0 / 0; `Session::hand_lent_push_held` (eng) 1,999 / 1,244 / 1,298; `Session::decide_put` (eng) 1,795 / 1,591 / 1,580; `&send_place::PlaceState>::push_within` (core) 1,733 / 0 / 0; `&transport_tx::TxRoute>::write` (core) 216 / 1,525 / 1,643; `Session::put_on_dial::{closure#0}` (eng) 0 / 1,596 / 0; `Session::pin_walk` (eng) 1,256 / 325 / 325; `&send_place::PlaceState>::chain_from` (core) 1,194 / 0 / 0; `Session::put_on_links` (eng) 599 / 538 / 941; `session::batch_door` (wz_capi_pico) 927 / 712 / 633; `&engine::push::put::LinkLeg>::send_as` (eng) 711 / 0 / 711; `&engine::RequestLeg as LegAfterTake>::send_on` (seam) 590 / 0 / 0; `Session::send_by_passes` (eng) 570 / 0 / 0; `Session::send_on_links` (eng) 0 / 0 / 515; `Session::fan_out_unheld` (eng) 0 / 0 / 479; 72 bodies under 400 B, 5,107 / 2,194 / 2,847.

**multicast.** `group_locator::parse_group_locator` (core) 1,359 / 0 / 0; `&group_step::StepReads>::take` (core) 1,136 / 0 / 0; `&engine::group::GroupNotes>::answer_owed` (eng) 1,100 / 0 / 0; `Session::settle_groups` (eng) 1,008 / 0 / 0; `Session::group_life` (eng) 993 / 0 / 0; `&engine::group::LendTx>::new::call` (eng) 664 / 0 / 0; `&multicast_reply_sink::MulticastReplySink as response_sink::ResponseSink>::send_` (core) 501 / 0 / 0; 36 bodies under 400 B, 3,776 / 35 / 35.

**read-turn.** `&session_state::SessionState>::look` (core) 1,910 / 327 / 441; `Session::session_turn` (eng) 1,467 / 0 / 251; `Session::link_wait` (eng) 862 / 144 / 269; `&wz_runtime_coop::stream_link::StreamFlow>::receive` (wz_runtime_coop) 512 / 579 / 572; `Session::row_turn` (eng) 495 / 295 / 314; 26 bodies under 400 B, 1,856 / 854 / 924.

**open-close.** `Session::assemble` (eng) 3,999 / 2,215 / 3,174; `Session::close` (eng) 1,501 / 389 / 422; `&open_source::OpenEndpoints>::write_into` (eng) 452 / 405 / 405; `engine::open::let_go_state` (eng) 436 / 187 / 242; 26 bodies under 400 B, 2,718 / 1,413 / 2,116.

**query.** `Session::get_on` (eng) 6,251 / 0 / 0; `Session::hand_reply` (eng) 1,665 / 0 / 0; `Session::reply_query` (eng) 1,385 / 0 / 0; `Session::retire_gets_by` (eng) 1,253 / 0 / 0; `Session::run_peer_queryable` (eng) 663 / 0 / 0; `&query::QueryMarshal>::reply` (wz_capi_pico) 597 / 0 / 0; `&reply_acceptance::ReplyKeyExpr>::from_parameter_bytes_in` (core) 491 / 0 / 0; `&lent_request::RequestWriter>::write_layout` (core) 455 / 0 / 0; `advanced_block::answer_cache` (wz_capi_pico) 415 / 0 / 0; `&admin_space::Answerer>::answer::{closure#1}` (wz_capi_pico) 404 / 0 / 0; 57 bodies under 400 B, 5,829 / 37 / 37.

**text.** `&face::LinkTexts>::read` (core) 696 / 0 / 0; `endpoint::read_endpoint` (core) 662 / 662 / 662; `endpoint::kept_text` (wz_capi_pico) 133 / 592 / 143; `address_text::read_socket_addr` (core) 516 / 0 / 516; `&endpoint::EndpointView>::link_config` (core) 502 / 0 / 468; `&endpoint::EndpointText>::write` (core) 418 / 439 / 439; 15 bodies under 400 B, 2,118 / 1,091 / 1,548.

**inbound.** `&slot_observer::SlotObserverOf>::dispatch_declare_record` (core) 2,123 / 1,072 / 1,250; `&engine::direct::DirectSink>::declare` (eng) 1,499 / 0 / 0; `&engine::deliveries::OneThreadDeliveries>::hand::{closure#0}` (view) 0 / 567 / 567; `wireexpr_resolve::resolve_rows` (core) 501 / 512 / 501; `&engine::direct::DirectSink>::request` (eng) 466 / 0 / 0; 40 bodies under 400 B, 2,798 / 1,671 / 1,458.

**rest.** `&session_state::SessionState as Telling>::read_row` (seam) 1,269 / 0 / 0; `&face_listener_rows::ListenerGate>::tell` (core) 467 / 0 / 0; 19 bodies under 400 B, 1,626 / 721 / 849.

**connectivity.** `Session::tell_faces` (eng) 2,706 / 0 / 0; 1 bodies under 400 B, 331 / 0 / 0.

**peers.** `&session_state::SessionState as LinkPlan>::open_ports` (seam) 635 / 0 / 631; `Session::engine_of` (eng) 627 / 186 / 207; `Session::place_link_session` (eng) 549 / 437 / 477; 37 bodies under 400 B, 3,450 / 1,019 / 2,100.

**scouting.** `scout_port::open` (eng) 840 / 0 / 840; `z_scout` (undefined) 496 / 0 / 496; `&scout_port::Scouting>::step` (eng) 487 / 0 / 487; `scouting_host::parse_multicast_locator` (core) 412 / 0 / 412; 21 bodies under 400 B, 2,037 / 0 / 2,033.

**transport.** `drive::fragment_in_face` (core) 235 / 668 / 668; `&face_rejoin::RejoinPair>::fragment` (core) 528 / 0 / 0; 32 bodies under 400 B, 1,213 / 615 / 647.

**advanced.** `advanced::declare_subscriber_state` (wz_capi_pico) 572 / 0 / 0; 31 bodies under 400 B, 2,130 / 0 / 0.

**matching.** `&session_state::SessionState as Declarations>::publish_verdicts_at` (seam) 1,200 / 0 / 0; `Session::declare_matching` (eng) 845 / 689 / 686; `Session::declare_filtered` (eng) 821 / 822 / 822; 11 bodies under 400 B, 1,450 / 1,245 / 1,245.

**lease.** 18 bodies under 400 B, 1,439 / 785 / 908.

**platform.** `&engine::CoreGuard>::let_go_moved` (eng) 227 / 1,196 / 1,207; 5 bodies under 400 B, 443 / 163 / 231.

**links.** 8 bodies under 400 B, 629 / 301 / 301.

**residue.** 5 bodies under 400 B, 486 / 187 / 282.

**tasks.** 9 bodies under 400 B, 1,417 / 0 / 0.

**admin.** `json::escape_pieces` (core) 586 / 0 / 0; 5 bodies under 400 B, 360 / 0 / 0.

**payload.** 13 bodies under 400 B, 1,069 / 529 / 529.

**interest-replay.** `engine::replay::at_once::tell_rows` (eng) 1,244 / 1,321 / 1,303; `&session_state::SessionState as Replays>::tell_groups_declared` (seam) 1,110 / 0 / 0; `&engine::group::StageReplies as MemberReplies>::offer` (seam) 497 / 0 / 0; `engine::replay::at_once::retracted` (eng) 430 / 229 / 223; `engine::replay::send_change` (eng) 425 / 265 / 313; `&session_state::SessionState as Replays>::transfer` (seam) 418 / 316 / 380; 26 bodies under 400 B, 2,441 / 1,047 / 1,192.

**liveliness.** `&declare::remote::KindDecls>::read_token_view` (core) 711 / 0 / 0; `Session::hand_lost_tokens` (eng) 507 / 0 / 0; 5 bodies under 400 B, 1,011 / 0 / 0.

## 4. The causes, measured

**4.1 Two layers for one op: confirmed for the declaration, the gap's main shape.**

- The declaration was read line by line (`one-declaration-table.md` section 3). Both layers
  resolve the key, hold it, number the row, tell it and undo it (D1 to D6). The engine's
  `declare_row` and the core's `SessionTables::declare` are 4,350 and 5,307 B on api, against
  zenoh-pico's own declarations of 4,974.
- The put was read at its heads (`crates/wz-capi-coop/src/engine/push/deciding.rs:102`,
  `crates/wz-capi-coop/src/engine/push/put.rs:2484`). The engine decides the put: the filter's
  row, the key, the plan, the groups and the router. The core places it (`send_place`). That is
  one op split across the seam (`FreshState`) rather than the same work twice. Its gap is the
  engine's own branches: the plan, the link sets, a group's leg, the router hand-over, droppable
  places and the write reports. Which of them the api image needs is OL-3a's first read.
  zenoh-pico's `_z_write` (`src/net/primitives.c:170`) is 255 B.
- The size of the engine side is the measurement behind the hypothesis: 85 % of every case's gap.
  The jobs it is largest in are the put (15,143 on api), the declaration (13,932), the get
  (13,570), the open (7,774), the replay (6,330) and the group (5,300).

**4.2 Two tables.** The engine's view of the rows indexes rows the core holds: 5,465 / 872 /
1,085 B in the area. Its bodies whole are 1,658 / 8,532 / 7,319 B (nostd / pdef / api). The
largest are `Session::call_pinned` (176 / 3,768 / 3,659), `Session::tell_faces` (- / - / 3,013),
`DirectSink::declare` (- / 1,751 / 1,831) and `registry::admit_to` (- / 2,587 / 2,652).

**4.3 The seam.** 12,444 / 1,923 / 3,924 B in 67 / 16 / 30 bodies. On api: `Declarations` 3,047,
`Replays` 1,884, `Telling` 1,269, `LinkPlan` 1,128, `FaceSets` 971, `SendTo` 891,
`LegAfterTake` 738, `FaceLinks` 629 and `MemberReplies` 497. Whole bodies: 2,127 / 16,212 /
18,506 B (nostd / pdef / api). A seam body does its job's work. The seam itself costs the orders
built to cross it and the calls through `dyn`.

**4.4 Generic shims: not a cause.** The explain's generic bodies of the area sum to under 2 KB on
api. The largest is `LendTx::new::call`, 664 B in 4 bodies; `Session::end_answer` is 390 in 2.
The engine's type parameters cost no copies of note.

**4.5 Closures and drops.** Closure bodies are 10,458 / 6,828 / 5,344 B. One closure,
`Session::put_on_dial::{closure#0}`, is 1,596 B of client alone. Drop glue is 409 / 138 / 227 B.

**4.6 Core library inlined.** The area's bodies carry 43,331 / 15,020 / 17,810 B of
library code inlined into them:

- on api, `option` 10,702, `ptr` 5,772, `sync::atomic` 5,640, `num::uint_macros` 3,305,
  `result` 3,121 and `mem` 2,060;
- frame code is 13,391 / 4,635 / 5,921 B more.

The atomics are the single-thread api image's: 5,640 B against the client's 849. This is S6 of the
earlier note (rows proven by their handle, plain words where no thread runs) and its row OL-5.

**4.7 Code of another layer.** The core's transport code is in the area: `send_place`,
`face_*`, `unit_walk`, `byte_run`, `due_word`, `tx_ring`, `periodic_jobs`, `link_life`,
`transport_tx`. So are the group's `multicast_*`, `group_step` and `group_locator`.
They are 9,165 / 15,294 / 16,581 and 0 / 11,820 / 10,974 B whole (nostd / pdef / api). These
are a placement (S4), not a wz-only layer. They are the reason the put, the read and the group
compare only over every area (section 2).

## 5. The target, and the bodies it deletes

One layer (S0 to S3 of the earlier note):

- every op is one method of the core's session, which builds its message, writes its rows and calls
  its transport;
- the engine keeps the read task, the waits, the timers and the links, and no session work;
- a door calls the core's method through its handle.

What goes is each op's engine half, the engine's view and the seam with its orders. Whole bodies,
receipts of `e54abad383`, nostd / pdef / api:

| op | the engine's bodies that go | bytes | zenoh-pico's op, client / api / peer | row |
|---|---|---:|---:|---|
| declaration | `declare_row`, `declare_entity`, `declare_filtered`, `Declarations::{tell_keys, undo, tell_gone, tell_key_gone}`, `undeclare_row_as` with the core's copies (DT note, 4.2) | 13,496 / 16,808 / 16,662 declared, 3,965 / 5,884 / 5,693 undeclared, to about 5,200 and 2,200 | 4,561 / 4,974 / 4,561 (own) | DT-1 to DT-7 |
| put | `decide_put`, `put_on_faces`, `put_on_links`, `send_by_passes`, `hand_lent_push_held`, `call_pinned`, `pin_walk`, `decide_alone`, `next_peer`, `wait_links_room`, `LinkLeg::send_as`, `RequestLeg::send_on` | 4,815 / 18,067 / 19,384 | 4,069 / 4,398 / 4,069 (every area) | OL-3a, OL-8d, OL-8d1 |
| read | `session_turn`, `SessionState::look`, `link_wait`, `row_turn`, `pump`, `RowRecord::hand`, `Session::look` | 5,749 / 19,871 / 24,059 | 1,914 / 3,183 / 3,006 (every area) | OL-3b, OL-8b |
| get | `get_on`, `retire_gets_by`, `hand_reply`, `reply_query`, `registry::admit_to`, `Dispatch::pin_request`, `take_get`, `settle_leg`, `entity_call_ended`, `entity_as` | 0 / 19,302 / 20,201 | - / 14,226 / - | OL-2c, OL-3c, OL-8e |
| group | `settle_groups`, `group_life`, `GroupNotes::answer_owed`, `LendTx::new::call`, `StepReads::take`, `parse_group_locator`, `next_group_member`, `group_step` | 0 / 19,081 / 19,462 | 10,462 (api, every area) | OL-6c, OL-8c |
| the view | `tell_faces`, `DirectSink::declare`, `hand_lost_tokens`, `EngineRows::claim`, `SetSource::build`, `ControlParts::lose_face` | 154 / 3,725 / 6,303 | none | OL-2d |
| the seam | every engine trait implemented on a core type | 2,127 / 16,212 / 18,506 | none | OL-2d with each op |

The open and the close (`Session::assemble`, `engine/open/region.rs`) are the open-close lane's
(OI-Z, `docs/size/steps/open-close-one-image.md`), and this note deletes none of their lines.

A step's bar is zenoh-pico's op at 1.0 in its area. Deleting the engine half is where the bytes
come from; the core body that takes the op is new and is counted against it.

## 6. The proof and the steps

**The proof is one monomorphic experiment per step**, measured by the size verdict on nostd and
api. It holds when `new - deleted <= 0` on every image and RAM does not grow; when either fails, the
later steps do not start and this note is read again.

**The first experiment failed, and what it measured redraws section 5.** DT-1
(`one-declaration-table.md` sections 3 and 5) moved the declaration's telling whole into one core
body over a trait the engine implements once, and deleted the engine's copy and the records
between the layers. nostd grew by 480 B (RAM +0). The engine's half moved about byte for byte, and
the telling the records had let both callers share was inlined at each caller once they were gone.

- **Moving an op's engine half into the core deletes nothing by itself.** A step deletes bytes only
  where a body does the same work twice, in one layer or across two.
- **The engine side's 85 % of the gap (section 1) is where the bytes are, not why.** Each op's step
  first reads its bodies by line, inlined callees counted, and names the lines it deletes before
  its experiment.
- **The order stands: the declaration first.** Its next experiment is the one the line reading
  names (`one-declaration-table.md` section 5).

| order | step | rows (owner) | the bodies it deletes (section 5) |
|---:|---|---|---|
| 1 | the declaration, one table | DT-1 to DT-7 (decl-table-1218) | the declaration's |
| 2 | the engine's view out | OL-2d (ws-conn-1216) | the view, its seam traits |
| 3 | the put, one method | OL-3a, OL-8d, OL-8d1 (perf-tx) | the put's |
| 4 | the read, one method | OL-3b, OL-8b (readturn) | the read's |
| 5 | the get, one method | OL-2c, OL-3c, OL-8e (sz-get) | the get's |
| 6 | the group, one method | OL-6c, OL-8c (l3-group) | the group's |
| 7 | the inbound dispatcher, one | OL-2b (perf-rx) | the second dispatcher |
| 8 | rows proven by their handle, plain words without threads | OL-5 (ws-conn-1216) | the inlined checks and atomics (4.6) |
| 9 | fields, not cells | OL-4b (ws-conn-1216) | the runtime cells |
| 10 | text once | WS-2, OL-8g (ws-text-scout) | the text readers |

The rows' estimates were set on the explain of 2026-12-16. Their re-reading on these bodies is each
row's owner's: this note gives the bytes and does not move another lane's row.
