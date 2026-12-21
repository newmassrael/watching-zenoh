# The session of the zenoh-pico preset: zenoh-pico's structure, by budget

Status: in progress, 2026-12-21.

The design of the session of every build of the zenoh-pico preset, held to zenoh-pico's own bytes
job by job. It replaces `docs/design/sessions-one-send-path.md` for the preset: that note kept the
lock form of the owner's delegated ruling of 2026-12-01 in every build and reached about a tenth of
the session's excess. Figures marked [measured] are read from the size ledger's explain report of
case `pico-api-coop-nostd` (`size-ledger/explain-pico-api-coop-nostd.json`, 2026-12-09, zenoh-pico
pin `6a881c21dad1`, zenoh-pico 1.10.2), each owner placed in its job by the job rules of
`deploy/size_ledger.json` (`jobs.wz`, `jobs.pico`, first match); figures marked [estimate] are this
note's, and the ledger's reading after each stage replaces them.

## 1. The rule and the decision

The owner's principle (2026-12-09): in a combination zenoh-pico also builds, wz's function is
zenoh-pico's, so its size is at most zenoh-pico's; only an extension combination may be larger.
The coordinator's decision under that delegation: a combination of the zenoh-pico preset takes
zenoh-pico's structure. A form zenoh-pico has not (each face's send lock and the plans, legs and
owed answers built around it, the engine's own copies of rows, a replay engine of its own) is an
extension switch, off in the preset; a profile names it where a measurement says so. The
ruling of 2026-12-01 (`docs/design/u1-one-session-core.md` 3.8 and 3.8.1, a send lock per face) holds
in the builds that name the switch and in no other.

The budget is set from the top: the session job of a preset build is at most zenoh-pico's session
job, and each unit of it at most the same unit of zenoh-pico's. A stage is sized by the bodies it
removes from a measured listing, never by adding up estimates of what it keeps.

## 2. What zenoh-pico's session is [measured]

zenoh-pico's session job (`session/` and `net/`) is 55,865 B in the like-for-like case. Its
structure, read in `vendor/zenoh-pico`:

- **One transmit lock per transport.** Every network message goes through one function, which picks
  the transport (`vendor/zenoh-pico/src/transport/common/tx.c` @ `z_result_t _z_send_n_msg(`) and encodes it once into
  the transport's one batch under its one transmit lock
  (`vendor/zenoh-pico/src/transport/common/tx.c` @
  `ret = _z_transport_tx_mutex_lock(ztc, cong_ctrl == Z_CONGESTION_CONTROL_BLOCK);`).
  A peer's unicast transport writes that batch to every peer it holds
  (`vendor/zenoh-pico/src/transport/common/tx.c` @
  `ret = _z_transport_tx_send_n_msg(ztc, z_msg, reliability, cong_ctrl,`). A droppable message
  whose lock is held is dropped. Nothing is planned, owed or kept for a later write.
- **One table set under one session lock.** The session's tables (`include/zenoh-pico/session/session.h`)
  are written under the session's mutex; an operation registers its row, lets the lock go and sends.
- **One push of the declarations to a new peer.** A peer that comes up is sent each declaration of
  the session's tables in one walk (`vendor/zenoh-pico/src/session/interest.c` @
  `z_result_t _z_interest_push_declarations_to_peer(`), ended by the `DeclareFinal` of interest 0.
- **One dispatch of a received message** (`vendor/zenoh-pico/src/session/rx.c` @
  `z_result_t _z_handle_network_message(`): the read
  of the links and their frames is the transport's (`vendor/zenoh-pico/src/transport/unicast/read.c` @ `z_result_t _zp_unicast_read(`), another job.

By unit, file and function (the unit's bytes are line bytes, as the job counts them; a function's
are its whole body, inlined helpers in it):

**operations**: 12,460 B

| file | B | its largest functions (whole body, B) |
|---|---:|---|
| `src/net/primitives.c` | 6,413 | `_z_query` 951, `_z_register_queryable` 671, `_z_register_subscriber` 657, `_z_undeclare_subscriber` 567, `_z_undeclare_queryable` 540, `_z_send_reply` 517 |
| `src/net/liveliness.c` | 3,064 | `_z_register_liveliness_subscriber` 716, `_z_liveliness_query` 525, `_z_declare_liveliness_token` 441, `_z_liveliness_pending_query_register_cancellation` 411, `_z_liveliness_subscription_trigger_history` 382, `_z_undeclare_liveliness_subscriber` 300 |
| `src/net/filtering.c` | 1,785 | `_z_write_filter_create` 991, `_z_write_filter_callback` 538, `_z_write_filter_session_unregister` 343, `_z_write_filter_clear` 241, `_z_write_filter_ctx_add_callback` 214, `_z_write_filter_ctx_clear` 98 |
| `include/zenoh-pico/net/filtering.h` | 683 | `___z_write_filter_ctx_z_void_rc_deleter` 9, `z_publisher_get_matching_status` 7, `z_querier_get_matching_status` 7 |
| `src/net/matching.c` | 403 | `_z_matching_listener_undeclare` 153, `_z_matching_listener_declare` 132, `_z_matching_listener_register` 125, `_z_matching_listener_free` 51, `_z_matching_listener_clear` 40 |
| `src/net/subscribe.c` | 88 | `_z_subscriber_clear` 61, `_z_subscriber_free` 51 |
| `include/zenoh-pico/net/matching.h` | 8 | `z_internal_matching_listener_check` 8 |
| `include/zenoh-pico/net/publish.h` | 8 | `z_internal_publisher_check` 8 |
| `include/zenoh-pico/net/subscribe.h` | 8 | `z_internal_subscriber_check` 8 |

**declarations told to a face**: 5,545 B

| file | B | its largest functions (whole body, B) |
|---|---:|---|
| `src/session/interest.c` | 5,545 | `_z_interest_send_decl_queryable.part.0` 767, `_z_interest_send_decl_subscriber.part.0` 752, `_z_interest_send_decl_resource.part.0` 750, `_z_interest_process_declares` 725, `_z_interest_process_undeclares` 627, `_z_interest_send_decl_token.part.0` 608 |

**tables**: 15,822 B

| file | B | its largest functions (whole body, B) |
|---|---:|---|
| `include/zenoh-pico/session/session.h` | 4,339 | `_z_register_subscription` 682, `_z_register_session_queryable` 530, `_z_register_interest` 318, `_z_unregister_subscription` 201, `_z_unregister_session_queryable` 153, `_z_declared_keyexpr_intmap_entry_elem_clone` 124 |
| `src/session/query.c` | 2,013 | `_z_trigger_query_reply_partial_inner` 688, `_z_pending_query_register_cancellation` 454, `_z_trigger_query_reply_final` 284, `_z_trigger_query_reply_err` 242, `_z_trigger_query_reply_partial` 172, `_z_cancel_pending_query` 142 |
| `src/session/subscription.c` | 1,776 | `_z_trigger_subscriptions_impl` 1,588, `_z_trigger_liveliness_subscriptions_undeclare` 177, `_z_trigger_liveliness_subscriptions_declare` 156, `_z_flush_subscriptions` 144, `__z_get_subscription_by_id` 92, `_z_get_subscription_by_id` 90 |
| `src/session/liveliness.c` | 1,507 | `_z_liveliness_process_remote_token_declare` 324, `_z_liveliness_pending_query_reply.isra.0` 313, `_z_liveliness_process_remote_token_undeclare` 217, `_z_liveliness_subscription_undeclare_all` 206, `_z_liveliness_clear` 188, `_z_liveliness_init` 162 |
| `src/session/queryable.c` | 1,416 | `_z_trigger_queryables` 2,086, `_z_get_session_queryable_by_id` 146, `_z_flush_session_queryable` 113, `_z_session_queryable_clear` 53, `_z_queryable_cache_data_compare` 24, `_z_session_queryable_eq` 14 |
| `src/session/resource.c` | 1,408 | `_z_register_resource_inner` 621, `_z_get_keyexpr_from_wireexpr` 298, `_z_unregister_resource` 260, `_z_register_resource` 124, `_z_get_resource_by_id_inner` 92, `_z_get_resource_by_key_inner` 79 |
| `src/session/cancellation.c` | 1,121 | `_z_cancellation_token_call_handlers` 217, `_z_cancellation_token_create` 190, `_z_cancellation_handlers_storage_add` 138, `_z_cancellation_token_cancel_with_timeout` 123, `_z_cancellation_handlers_storage_cancel` 106, `_z_cancellation_token_remove_on_cancel_handler` 89 |
| `include/zenoh-pico/session/subscription.h` | 842 | `_z_subscription_cache_data_clear` 78, `_z_unsafe_subscription_cache_invalidate` 23, `_z_subscription_elem_clear` 9 |
| `include/zenoh-pico/session/cancellation.h` | 603 | `_z_pending_query_clear` 184, `_z_liveliness_pending_query_clear` 122, `_z_cancellation_token_on_cancel_handler_intmap_entry_elem_free` 108, `z_cancellation_token_drop` 43, `z_cancellation_token_new` 43, `z_cancellation_token_clone` 17 |
| `include/zenoh-pico/session/queryable.h` | 561 | `_z_queryable_cache_data_clear` 78, `_z_unsafe_queryable_cache_invalidate` 23, `_z_queryable_elem_clear` 9 |
| `include/zenoh-pico/session/matching.h` | 136 | `_z_closure_matching_status_intmap_entry_elem_free` 89 |
| `include/zenoh-pico/session/liveliness.h` | 100 | `_z_liveliness_pending_query_intmap_entry_elem_free` 81 |

**receive dispatch**: 2,040 B

| file | B | its largest functions (whole body, B) |
|---|---:|---|
| `src/session/rx.c` | 1,217 | `_z_handle_network_message` 749, `_z_handle_request` 603 |
| `src/session/loopback.c` | 628 | `_z_session_deliver_reply_locally` 510, `_z_session_deliver_reply_err_locally` 265, `_z_session_deliver_reply_final_locally` 20, `_z_session_deliver_push_locally` 7, `_z_session_deliver_query_locally` 7 |
| `src/session/push.c` | 125 | `_z_trigger_push` 203 |
| `src/session/reply.c` | 70 | `_z_trigger_reply_partial` 38, `_z_trigger_reply_final` 23, `_z_trigger_reply_err` 9 |

**values**: 5,085 B

| file | B | its largest functions (whole body, B) |
|---|---:|---|
| `src/net/sample.c` | 1,432 | `_z_sample_copy_data` 329, `_z_sample_copy` 306, `_z_sample_move` 282, `_z_sample_duplicate` 252, `_z_sample_steal_data` 228, `_z_sample_free` 51 |
| `include/zenoh-pico/net/query.h` | 888 | `z_query_take_from_loaned` 296, `z_query_drop` 43, `z_query_clone` 17, `z_internal_querier_check` 8, `z_internal_queryable_check` 8 |
| `include/zenoh-pico/net/encoding.h` | 783 | `_z_err_encode` 77, `_z_msg_query_required_extensions` 24, `z_internal_reply_err_check` 20, `z_internal_encoding_check` 19, `_z_push_body_encode` 17 |
| `src/net/reply.c` | 631 | `_z_reply_data_copy` 115, `_z_reply_move` 107, `_z_reply_err_steal_data` 102, `_z_reply_data_clear` 87, `_z_reply_steal_data` 86, `_z_reply_data_free` 51 |
| `src/net/query.c` | 436 | `_z_query_send_reply_final` 165, `_z_session_send_reply_final.part.0` 103, `_z_query_clear` 82, `_z_queryable_clear` 61, `_z_query_free` 51, `_z_queryable_free` 51 |
| `include/zenoh-pico/net/sample.h` | 431 | `_ze_advanced_cache_new` 76, `_z_reply_check` 75, `_ze_advanced_cache_query_handler` 73, `z_internal_sample_check` 59, `_z_sample_elem_free` 51, `_z_timestamp__z_sample_sortedmap_entry_elem_free` 33 |
| `src/net/encoding.c` | 354 | `_z_encoding_make` 164, `_z_encoding_move` 69, `_z_encoding_copy` 61, `_z_encoding_wrap` 60 |
| `include/zenoh-pico/net/reply.h` | 130 | `_z_pending_reply_elem_clear` 9, `_z_pending_reply_elem_copy` 5 |

**open, close, session values**: 14,913 B

| file | B | its largest functions (whole body, B) |
|---|---:|---|
| `include/zenoh-pico/session/weak_session.h` | 5,071 | `zp_start_admin_space` 425, `z_querier_get_with_parameters_substr` 174, `z_queryable_keyexpr` 170, `z_subscriber_keyexpr` 170, `_z_publisher_put_impl` 145, `_ze_advanced_subscriber_run_query` 138 |
| `src/net/session.c` | 4,641 | `_z_open_connect_locator` 1,146, `_z_client_reopen_task_fn` 830, `_z_open` 558, `_z_open_locators_peer` 458, `_z_open_locators` 447, `_zp_start_transport_tasks` 357 |
| `include/zenoh-pico/session/utils.h` | 3,219 | `_z_interest_push_declarations_to_peer` 251, `z_declare_link_events_listener` 153, `z_declare_transport_events_listener` 127, `_ze_admin_space_encode_pico` 88, `_ze_admin_space_encode_pico_session` 59, `_ze_admin_space_encode_pico_transport_0_peers` 57 |
| `src/session/utils.c` | 1,074 | `_z_session_init` 721, `_z_session_close` 245, `_z_session_clear` 119, `_z_timestamp_move` 31, `_z_session_generate_zid` 24, `_z_timestamp_duplicate` 24 |
| `include/zenoh-pico/net/session.h` | 746 | `_z_connectivity_link_listener_intmap_entry_elem_clone` 188, `_z_connectivity_link_listener_intmap_entry_elem_free` 172, `_z_connectivity_link_listener_intmap_entry_elem_free` 172, `_z_connectivity_transport_listener_intmap_entry_elem_clone` 156, `_z_connectivity_transport_listener_intmap_entry_elem_free` 150, `_z_connectivity_transport_listener_intmap_entry_elem_free` 150 |
| `src/net/memory.c` | 157 | `_z_hello_free` 51, `_z_value_free` 51, `_z_hello_check` 38, `_z_value_clear` 9, `_z_hello_clear` 8 |
| `src/net/logger.c` | 5 | `_z_init_logger` 5 |

## 3. What wz's session job is [measured]

wz's session job in the same case is 213,824 B (`wz_capi_coop`, `wz_capi_port` and the rest of
`wz_session_core`): 3.83 times zenoh-pico's. By the same units (`engine.rs` and `direct.rs` split
by their bodies' lines; the smaller bodies of the two files are not yet placed):

- **operations** (20,583): `engine.rs` `get_on` 4,814, `engine.rs` `put_on_faces` 3,262, `engine.rs` `declare_row` 2,337, `engine.rs` `declare_entity` 1,197, `engine.rs` `hold_leg` 845, `engine.rs` `decide_put` 791, `direct.rs` `get_on` 754, `engine.rs` `undeclare_row_as` 616, `engine.rs` `Core` (its inlined code) 613, `direct.rs` `declare_row` 611, and 30 owners of less.
- **declarations told to a face** (13,698): `wz_capi_coop::engine::replay` 7,417, `wz_session_core::face_rejoin` 2,320, `wz_capi_coop::engine::faces_added` 1,584, `wz_session_core::declare::remote` 1,467, `wz_capi_coop::engine::ledger` 255, `wz_capi_coop::engine::replay::send_to` 105, `wz_capi_coop::engine::replay::declared_value` 70, `wz_session_core::declare::remote::bind` 70, `wz_session_core::interest_build` 55, `wz_session_core::declare::remote::apply_undeclared` 52, and 19 owners of less.
- **tables** (54,848): `wz_session_core::session_tables` 17,422, `wz_session_core::face_table` 3,821, `wz_capi_coop::engine::registry` 3,596, `wz_session_core::wireexpr_resolve` 2,735, `wz_session_core::query_rows` 2,497, `wz_session_core::reply_hold` 2,432, `wz_session_core::row_callback` 2,221, `wz_session_core::key_arena` 1,897, `wz_session_core::get_legs` 1,541, `wz_session_core::declare::liveliness_subscriber` 1,332, and 78 owners of less.
- **receive dispatch** (29,377): `direct.rs` `pump` 4,010, `engine.rs` `SessionState` (its inlined code) 1,778, `wz_capi_coop::engine::pinned` 1,716, `direct.rs` `look` 1,662, `engine.rs` `group_look` 1,444, `wz_capi_coop::engine::deliveries` 1,402, `direct.rs` `session_turn` 1,385, `direct.rs` `group_look` 1,344, `wz_session_core::face_plane` 1,235, `wz_session_core::reply::in_place` 1,208, and 30 owners of less.
- **values** (7,219): `wz_session_core::sample` 2,855, `wz_session_core::selector_params` 929, `wz_session_core::ascii_split` 893, `wz_session_core::query_options` 723, `wz_session_core::publish_options` 692, `wz_session_core::encoding_hint` 434, `wz_session_core::metadata` 180, `wz_session_core::qos` 179, `wz_session_core::query_mode` 63, `wz_session_core::locality` 57, and 7 owners of less.
- **open, close, session values** (36,118): `wz_session_core::send_place` 4,872, `wz_session_core::face` 3,595, `wz_capi_coop::arena` 3,526, `engine.rs` `open_links` 2,782, `engine.rs` `assemble` 2,566, `direct.rs` `open_links` 2,191, `wz_capi_coop::look_up` 2,026, `wz_capi_port` 1,812, `wz_session_core::periodic_jobs` 1,740, `engine.rs` `lend_session` 1,655, and 47 owners of less.
- **lock form** (13,294): `wz_capi_coop::engine::plan` 5,025, `wz_capi_coop::engine::owed` 4,114, `direct.rs` `write_leg` 1,742, `direct.rs` `send_answers_owed` 1,139, `direct.rs` `write_plan` 577, `wz_capi_coop::engine::replay::told_of` 347, `wz_capi_coop::engine::replay::delta` 326, `wz_capi_coop::engine::owed::next_place` 12, `wz_capi_coop::engine::owed::release` 12.
- **another job's work** (3,512): `wz_capi_coop::engine::told`, the connectivity events'
  telling of the faces, which zenoh-pico's connectivity job holds; its owner rule is the
  attribution lane's to move.

## 4. The budget

| unit | zenoh-pico (its budget) | B | wz now | over |
|---|---|---:|---:|---:|
| operations | declare, undeclare, put, get, reply: `src/net/primitives.c`, `src/net/liveliness.c`, `src/net/filtering.c`, `src/net/matching.c` | 12,460 | 20,583 | 8,123 |
| declarations told to a face | the push to a new peer and the interest answer: `src/session/interest.c` | 5,545 | 13,698 | 8,153 |
| tables | the session's tables: `session.h`, `subscription.c`, `queryable.c`, `resource.c`, `query.c`, `liveliness.c`, `cancellation.c` | 15,822 | 54,848 | 39,026 |
| receive dispatch | one dispatch of a network message: `src/session/rx.c`, `push.c`, `reply.c`, `loopback.c` | 2,040 | 29,377 | 27,337 |
| values | samples, replies, queries, encodings: `src/net/{sample,reply,query,encoding}.c` and their headers | 5,085 | 7,219 | 2,134 |
| open, close, session values | open, close, the session's inline helpers: `src/net/session.c`, `src/session/utils.c`, `weak_session.h`, `session/utils.h` | 14,913 | 36,118 | 21,205 |
| lock form | none: one transmit lock per transport | 0 | 13,294 | 13,294 |
| another job's work | none (zenoh-pico's connectivity job holds it) | 0 | 3,512 | 3,512 |
| not yet placed | the smaller bodies of `engine.rs` and `direct.rs`, read at the stage that takes them | 0 | 35,175 | 35,175 |
| **the session job** | | **55,865** | **213,824** | **157,959** |

Units over their budget by more than half their bytes are structure, not diet: the tables
(`session_tables` alone is 17,422 against zenoh-pico's whole table set of 15,822), the read and
dispatch of the faces (29,377 against 2,040: most of it is the read of links, which zenoh-pico holds
in its transport job, and is placed there or removed), and the lock form, which the preset does not
build at all.

## 5. The extension switches

| switch | what it builds | in the zenoh-pico preset | who names it |
|---|---|---|---|
| `face-send-places` (capability `WZ_CAP_FACE_SEND_PLACES`) | each face of a session that takes faces past the dial role's its own send place: in a build of one thread a lock-free place per face (`wz_face_places`); with `threads`, the place of each face apart from the session's send lock, the plans decided under the session's lock and written after it (`wz_plans`: `engine/plan.rs`, `replay::told_of`, `Told::delta`, `write_leg`, `write_plan`), the read team's leaders (`wz_leaders`) and the transmit hold (`wz_transmit_hold`) | off: every face shares one send place; with `threads`, zenoh-pico's three locks, the send-lock form (`wz_send_lock`) | profiles `host-peer-all`, `host-peer-all-st`, `host-peer-raweth`, `host-peer-ext`, `host-peer-ext-admin` and `host-peer-ext-admin-st`; the zenoh-c ABI and the Rust API, whose presets are zenoh's (a transmit queue per link); `wz-capi-coop`'s own default build; `router` and `transmit-hold`, which need it |
| `concurrent-reads` | reads of one session from several threads at once | off | `host-peer-ext`, `host-peer-ext-admin` |
| `read-team` | the read task as a team of threads | off | none of the `host-peer-ext` profiles |
| the `declaration-sync-pacing` policy's `on` | a replay told in paced turns (`ReplayPacing::REACHABLE`) | off (the domain leaves it out) | a document that states it, where the build reaches it |

Later stages add a switch for each further form they find zenoh-pico without, named in the commit
that adds it, with its row here.

The profile `host-peer-ext-admin` carries every capability that leaves a session's default
behaviour zenoh-pico's (`docs/release-proof-pico-windows.md` section 9.1), so it names
`face-send-places` and `concurrent-reads`, each a behaviour held apart (`RELEASE_BEHAVIOURS` of
`scripts/lib/pico_windows_package.py`) with a ratchet row of its own. Its twin (`host-peer-admin`),
which holds zenoh-pico's size, names none of the four and takes the send-lock form of stage 1.

## 6. Stages

Each stage is a commit or a short series, checked by the compiler in the forms it moves; the
coordinator reads the ledger after each, and its reading replaces the stage's estimate here.

### Stage 1: zenoh-pico's three locks (this branch)

`face-send-places` decides the multi-threaded library too. Before it, a `threads` build kept each
face's send place whatever was named, and with it the plans. After it, a
`threads` build of a target with the host's locks keeps each
face's own place only where the switch is named; otherwise it takes zenoh-pico's locks, the
send-lock form (`wz_send_lock`, `crates/wz-capi-coop/build.rs`). A first cut of this stage put
those builds in the one-lock form (`wz_one_lock`), one lock for session and transmit; it is not
zenoh-pico's structure and the form above replaces it. The one-lock form stays what it was: the
form of a `threads` image whose target gives no host's lock. The Finals kept in their rows and
the answers owed to a link with no room are of no form: every build that answers queries keeps
them (`engine/owed.rs`, `docs/design/reader-stops-for-room.md` section 6), the send-lock form
taking its send lock before a face's place to send them.

The send-lock form's locks, each against the zenoh-pico lock it stands for (`vendor/zenoh-pico`,
1.10.2):

| zenoh-pico | where | wz, send-lock form | where |
|---|---|---|---|
| the session's lock `_mutex_inner`, taken by `_z_session_mutex_lock` | `include/zenoh-pico/net/session.h:123`, `include/zenoh-pico/session/utils.h:45` | the session's lock (`Session::lock`, rank `Session`) | `crates/wz-capi-coop/src/engine.rs` |
| the transport's transmit lock `_mutex_tx`, taken by `_z_transport_tx_mutex_lock(ztc, block)`: a lock, or a try where the message may be dropped | `include/zenoh-pico/transport/transport.h:179`, `:332-338`; `src/transport/common/tx.c:274` (session messages, blocking), `:294-297` (a dropped message on a failed try) | the session's send lock (`Session::send_lock`, rank `SendPlace`), one per session as zenoh-pico's session has one transport, taken before the session's lock by every send made under it (`Session::live_to_send`) and before every wait on a face's or a group row's send place; a droppable put tries it and is dropped for every face on a failed try | `crates/wz-capi-coop/src/engine.rs` (`SendHeld`, `send_held`, `try_send_held`, `group_row_place`) |
| the receive side's lock `_mutex_peer` (recursive), held by the read task over the peers it reads and let go across a callback | `include/zenoh-pico/transport/transport.h:180`, `:340-343`; `src/transport/unicast/read.c:301`, `:361-364`, `:374` | each face's read slot (`UnderFaceLocks`, rank `ReadSlot`), under which the read steps its face with neither of the others held, taking the session's lock for what a record changes and letting it go while it hands a record out | `crates/wz-capi-coop/src/engine/direct.rs` |

The order is the read slot, then the send lock, then a face's place, then the session's lock. Each
face keeps a send place, which every send tries under the send lock: with the send lock held no
other sender holds a place, so the try finds it free and the place carries only what lends the
link (`wz_one_send_place`). An operation and a put run in their caller as in the one-lock form: a
put is one leg that reaches every face, and a send that waits for room waits with nothing held
(`engine/room_wait.rs`).

A put decides under both locks and writes under the send lock alone, as zenoh-pico decides under
the session's lock and writes under the transmit lock after it (`src/net/primitives.c:583-621`,
`_z_session_mutex_unlock` before `_z_send_n_msg`): its take reads the faces it reaches and the
groups, lets the session's lock go and keeps the send lock, and writes each face and group row
waiting for its place (`Session::fan_out_after_take`, `legs_after_take`,
`put_on_group_rows_after_take`). A read's step that needs the session's lock does not wait for
that write. The invariant this rests on: every lend of a face's link for a send, and every read of
a link's state by the session, holds the send lock (`Session::live_to_send`), so a place found
held under the session's lock is a bug; a debug build on `std` fails such a send at once
(`found_held`, `SendHere`). Still under both locks: the operations other than a put (declare,
get, reply), the step's own sends and the batch window's flush; a batch window of a session none of
whose faces is awake takes neither lock, as zenoh-pico's multicast batch takes no session lock.

The dial role's face alone (a client) with a read task takes the send lock too, as zenoh-pico's
unicast transport of a client has the same `_mutex_tx`: its KeepAlives and the sends of its step are
made under that lock and not under the face's place, so a put under the place alone would write the
link beside them. A client whose reader waits for no room (`reader-never-waits`) keeps its send place
apart from the session's lock, and its link holds its own ring for each send. A client of one thread
has no second sender, and `pico-client-coop-nostd` does not move.

Not compiled in a preset build with `threads` that takes faces (whole bodies of the case, every
job they lie in, 24,669 B [measured]): `write_leg` 4,875, `send_answers_owed` 3,838, `told_of` 3,471,
`write_plan` 3,041, `Told::delta` 2,375, `OwedAnswers` and `Held::release` 2,052, `send_owed` 1,163,
`legs_unheld` 915, `send_owed_before` 833, `try_leg` 500, `begin_plan` 426,
`lap_on_its_place` 417 and the plan's own 211, beside the plan region the open reserves. With them
go the parts of the plan form inlined into the bodies that
stay (`declare_row`, `put_on_faces`, `get_on`). The send-lock form compiles parts of its own: the
session's send lock and the holds that carry it (`SendHeld`, `Session::live_to_send`,
`Session::group_row_place`), and the publishes a droppable leg kept for the faces it found no
room on (`HandedTable`, `DroppedOn` of `src/arena.rs`) and their walk. Expected: the session job -18,000 to -28,000, the whole case
-20,000 to -32,000 [estimate].

Held by `tests::the_send_lock_form_is_kept_by_exactly_the_threads_builds_whose_faces_share_one_place`
and `tests::the_one_lock_form_is_kept_by_exactly_the_threads_builds_without_the_face_locks` (the
rules above, every build), `tests::send_lock::an_operation_waits_for_the_send_lock_and_the_session_lock_stays_free`
(an operation waits for the send lock and the session's lock is free beside it),
`tests::send_lock::listener` and `tests::send_lock::group` (a listener and a group member answer
a peer while their program puts, bounded by a stall), `tests::group::a_put_on_a_group_is_written_with_the_session_free`
(a group's put written after the take), and the crate's
whole suite and the pico ABI's suites in the send-lock form, which a build without the switch
reaches by its features.

### Stage 2: one push of the declarations to a face

Budget 5,545 against 13,698. The preset reaches no paced turn, so the replay is one lap of the
session's tables when a face comes up and each declaration told to every face as it is made
(`engine/replay.rs`, `ReplayPacing::REACHABLE`). What the lap still carries of the cursor (its
places in the order, the insertions and removals it is asked about) is the paced replay's and goes
under the policy's `on`; the lap is one walk of the tables, as
`_z_interest_push_declarations_to_peer` is. `face_rejoin` (2,320) and `faces_added` (1,584) are
read against zenoh-pico's peer add (`vendor/zenoh-pico/src/transport/peer.c` @
`z_result_t _z_transport_peer_unicast_add(`) at
this stage.

### Stage 3: one body per operation

Budget 12,460 against 20,583. Sections 3 and 4 of `sessions-one-send-path.md` (one message value, one
write of it to a link and to a group, one room wait, one leg body for a get, a put's tail in one
body) apply to the bodies the preset builds; its section 4a (the lock form's copies) applies only
where `face-send-places` is named. `get_on` (4,814 by line) and `put_on_faces` (3,262) are read
against `_z_query` (951) and `_z_write` (328).

### Stage 4: one table set (P1)

Budget 15,822 against 54,848, the largest gap. `docs/c-abi-architecture.md` P1 and L3: one table per
fact in the session core, the engine naming rows by handle. Read at this stage, each against its
zenoh-pico twin: `session_tables` (17,422) against `session.h` and the `_z_register_*` bodies;
the engine's registry and the face table (`engine::registry` 3,596, `face_table` 3,821) against
zenoh-pico's one list of peers; the get's legs (`get_legs` 1,541, `hold_leg`, `hand_ended_gets`,
`retire_gets_by`) against `_z_pending_query_t`; the held replies (`reply_hold` 2,432) against
`_z_trigger_query_reply_partial_inner`. What zenoh-pico has no form of becomes a switch here.

### Stage 5: the read is the transport's, the dispatch one body

Budget 2,040 against 29,377. The read of the links (`pump`, `look`, `session_turn`, `link_wait`,
`walk`, `group_look`, the rest of `direct.rs`) is what zenoh-pico's transport job holds
(`vendor/zenoh-pico/src/transport/unicast/read.c` @ `z_result_t _zp_unicast_read(`); its owner rule is the attribution lane's, and what is left of the
session's is one dispatch of a record, as `_z_handle_network_message` is.

### Stage 6: the open and the session's values

Budget 14,913 + 5,085 against 36,118 + 7,219. The open of the faces (`open_links`, `assemble`,
`lend_session`) against `_z_open`; the region the open lays out (`arena`, `region`) is the
no-heap form the owner's decision takes and is held to this unit's budget, not
taken out of it.

## 7. Overlaps

- `engine/owed.rs` (the owed answers' lane): after stage 1 the preset builds none of it; its
  changes stand for the builds that name `face-send-places`.
- The size attribution lane: `engine::told` (connectivity) and the read's steps (stage 5) are
  placed by owner rules, which are that lane's.
- The batch gate (the fact owner lane): no gate changes here.
- `docs/design/sessions-one-send-path.md`: superseded for the preset by this note (its head says
  so); its stages on shared bodies continue as stage 3 here.
