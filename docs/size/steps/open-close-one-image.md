# The open and the close as one image: the open-close cell's replacement

Design of the structural replacement of the open-close cell of the size register (family
`open-close`, areas sessions, driver and transport) for `pico-api-coop-nostd`,
`pico-client-coop-nostd` and `pico-peer-coop`. It takes over the open-close rows of
`docs/size/win-design/sessions-one-layer.md` (OL-3d, OL-4a) and the walk the lane
`session-open-1215` wrote of the open and the close beside zenoh-pico's (commit `0f32cd3bb7`,
`docs/design/open-close-one-body.md`, not on main), and it states where the cell's driver and
transport rows end. Figures are marked as `win-wire.md` marks them: **L** read from the explain
reports, **R** read from the code or from symbol sizes (an estimate until the step is measured),
**M** a measurement the main session is asked for.

## 0. The cell

Read from the explain reports of 2026-12-17 (zenoh-pico pin `6a881c21dad1`), with the families of
the register as of `42aa1a64cd` (`FaceLinks::take_row` and `link_tables` in this family), function
bytes of each body attributed to the three areas, each body once **L**:

| case | sessions wz / pico | driver wz / pico | transport wz / pico | cell wz / pico | over |
|---|---:|---:|---:|---:|---:|
| api-coop-nostd | 9,026 / 3,032 | 3,409 / 190 | 2,577 / 192 | 15,012 / 3,414 | 11,598 |
| client-coop-nostd | 5,380 / 2,223 | 1,965 / 267 | 671 / 192 | 8,016 / 2,682 | 5,334 |
| peer-coop | 6,795 / 2,517 | 2,667 / 267 | 1,850 / 192 | 11,312 / 2,976 | 8,336 |

The wz bodies, the cell's bytes of each over the three areas (api, client, peer) **L**:

| wz body | api | client | peer |
|---|---:|---:|---:|
| `engine::Session>::assemble` | 5192 | 2779 | 4178 |
| `engine::Session>::close` | 1883 | 492 | 500 |
| `engine::Session>::open_links` | 1296 | 661 | 1303 |
| `session::place_session` | 675 | 337 | 424 |
| `open_source::OpenEndpoints>::write_into` | 452 | 405 | 405 |
| `engine::Session>::open_besides` | 425 | - | - |
| `engine::Session>::let_go_links` | 383 | - | 322 |
| `engine::open::let_go_state` | 372 | 185 | 259 |
| `engine::open::OpenHold>::runtime` | 369 | 369 | 369 |
| `session_state::SessionState as engine::FaceLinks>::take_row` | 309 | - | 269 |
| `engine::session_zid` | 296 | 212 | 212 |
| `engine::CoreGuard>::let_go_moved` | 261 | 994 | 994 |
| `arena::TransportRows>::lent_from` | 251 | 206 | 206 |
| `open_source::write_text` | 247 | 221 | 221 |
| `engine::CoreGuard>::drop` | 241 | 101 | 101 |
| `image::take_block` | 235 | 235 | 235 |
| `engine::OpenPersistence>::listen_next` | 235 | - | 235 |
| `arena::admit_region` | 191 | - | - |
| `engine::OpenError from` | 152 | - | 128 |
| `z_open` | 133 | 60 | 60 |
| `image::take_tail` | 127 | 127 | 127 |
| `session::open_request` | 120 | 35 | 47 |
| `session_zid::SessionZid>::new` | 111 | 111 | 111 |
| `engine::wire_zid` | 110 | 113 | 113 |
| `engine::Session>::dial_face::{closure#1}` | 105 | - | 86 |
| `credential_identity::lowercase_hex` | 103 | - | - |
| `session_state::SessionState as engine::FaceLinks>::link_tables` | 89 | 54 | 53 |
| `engine::Session>::end_with_links` | 87 | 8 | 8 |
| `face_plane::FacePlane>::close` | 82 | - | - |
| `credential_identity::zid_from_wire` | 75 | 69 | 75 |
| `zid::enumerate_peers` | 59 | 24 | 24 |
| `z_info_zid` | 53 | 53 | 53 |
| `z_session_id` | 50 | - | - |
| `arena::lent_under` | 33 | 16 | 33 |
| `process_pool::give_back` | 26 | 26 | 26 |
| `process_pool::take_slot` | 26 | 26 | 26 |
| `image::give` | 22 | 22 | 22 |
| `arena::HostPages as arena::ArenaMemory>::reserve` | 20 | 20 | 20 |
| `engine::Session>::let_go_when_joined::{closure#0}` | 17 | - | - |
| `z_close` | 16 | 11 | 11 |
| `session_ext::PicoSessionExt>::close_listeners` | 16 | - | - |
| `arena::HostPages as arena::ArenaMemory>::release` | 12 | 12 | 12 |
| `z_session_is_closed` | 12 | 12 | 12 |
| `session::declaration_prologue` | 9 | 9 | 9 |
| `session::open_session_handle` | 9 | - | - |
| `process_pool::Reserved>::region` | 8 | 8 | 8 |
| `session::place_requested` | 7 | - | 5 |
| `open_source::as_written` | 7 | - | 7 |
| `arena::HostPages as arena::ArenaMemory>::reserves_zeroed` | 3 | 3 | 3 |

The zenoh-pico bodies, the same way **L**:

| zenoh-pico body | api | client | peer |
|---|---:|---:|---:|
| `_z_session_init` | 608 | 360 | 360 |
| `_z_open` | 505 | 308 | 505 |
| `_z_open_locators_peer` | 423 | 326 | 423 |
| `_z_open_locators` | 402 | 387 | 387 |
| `_z_session_close` | 252 | 58 | 58 |
| `_z_config_client` | 183 | 183 | 183 |
| `_z_open_locators_client` | 150 | 150 | 150 |
| `_z_info` | 146 | 143 | 143 |
| `_z_session_weak_upgrade_if_open` | 133 | 133 | 133 |
| `_z_session_clear` | 120 | 158 | 158 |
| `_zp_unicast_info_session` | 108 | 108 | 108 |
| `_z_open_socket` | 103 | 103 | 103 |
| `_zp_unicast_fetch_zid` | 84 | 84 | 84 |
| `z_open` | 60 | 44 | 44 |
| `z_session_drop` | 50 | 50 | 50 |
| `_z_config_empty` | 43 | 43 | 43 |
| `_z_session_generate_zid` | 20 | 20 | 20 |
| `_z_session_is_closed` | 16 | 16 | 16 |
| `_z_config_default` | 7 | 7 | 7 |
| `_z_init_logger` | 1 | 1 | 1 |

## 1. zenoh-pico line by line

Each body of the cell, read from the objects of the reference build the cost gate links for
`pico-api-coop-nostd` (zenoh-pico at the pin, its shared library target, x86-64, `-O3`, with
`Z_FEATURE_MULTI_THREAD`, `UNICAST_PEER`, `UNSTABLE_API`, `ADMIN_SPACE`, `CONNECTIVITY`,
`QUERY` and `AUTO_RECONNECT` on): the bytes of the instructions each source line of the body's own
file compiled to (`objdump -d -l`), and the bytes the body took from inlined headers. The client
case's reference is built with most of those features off, so its bodies are smaller (section 0);
its lines are a subset of these. The object's bytes of a body differ from the cell's by what the
explain report gives to other areas (the header lines, a helper's file) **L**.

#### `_z_session_init` (`src/session/utils.c`): 736 B in the object, 598 B on its own lines; the cell's api 608, client 360, peer 360

| line | bytes | source |
|---:|---:|---|
| 57 | 40 | `z_result_t _z_session_init(_z_session_t *zn, const _z_id_t *zid) {` |
| 59 | 7 | `_z_atomic_bool_init(&zn->_is_closed, true);` |
| 62 | 15 | `_Z_RETURN_IF_ERR(_z_mutex_init(&zn->_mutex_inner));` |
| 63 | 15 | `ret = _z_mutex_rec_init(&zn->_mutex_transport);` |
| 64 | 8 | `if (ret != _Z_RES_OK) {` |
| 68 | 18 | `ret = _z_mutex_init(&zn->_mutex_last_timestamp);` |
| 69 | 8 | `if (ret != _Z_RES_OK) {` |
| 70 | 8 | `_z_mutex_rec_drop(&zn->_mutex_transport);` |
| 71 | 8 | `_z_mutex_drop(&zn->_mutex_last_timestamp);` |
| 72 | 8 | `_z_mutex_drop(&zn->_mutex_inner);` |
| 73 | 8 | `_Z_ERROR_RETURN(ret);` |
| 76 | 20 | `ret = _z_mutex_init(&zn->_mutex_admin_space);` |
| 77 | 15 | `if (ret != _Z_RES_OK) {` |
| 78 | 8 | `_z_mutex_rec_drop(&zn->_mutex_transport);` |
| 79 | 8 | `_z_mutex_drop(&zn->_mutex_inner);` |
| 80 | 8 | `_Z_ERROR_RETURN(ret);` |
| 84 | 7 | `zn->_mode = Z_WHATAMI_CLIENT;` |
| 85 | 10 | `zn->_tp._type = _Z_TRANSPORT_NONE;` |
| 87 | 10 | `zn->_entity_id = 1;` |
| 88 | 12 | `zn->_resource_id = 1;` |
| 89 | 11 | `zn->_query_id = 1;` |
| 90 | 11 | `zn->_last_timestamp = 0;` |
| 92 | 17 | `_z_config_init(&zn->_config);` |
| 94 | 11 | `zn->_declaration_cache = NULL;` |
| 98 | 11 | `zn->_local_resources = NULL;` |
| 101 | 11 | `zn->_liveliness_subscriptions = NULL;` |
| 107 | 7 | `zn->_local_queryable = NULL;` |
| 117 | 8 | `_z_liveliness_init(zn);` |
| 121 | 11 | `zn->_write_filters = NULL;` |
| 126 | 11 | `zn->_admin_space_queryable_id = 0;` |
| 132 | 11 | `zn->_admin_space_transport_listener_id = 0;` |
| 139 | 11 | `zn->_connectivity_next_listener_id = 1;` |
| 140 | 7 | `_z_connectivity_transport_listener_intmap_init(&zn->_connectivity_transport_event_listeners);` |
| 141 | 7 | `_z_connectivity_link_listener_intmap_init(&zn->_connectivity_link_event_listeners);` |
| 144 | 23 | `zn->_callback_drop_sync_group = _z_sync_group_null();` |
| 145 | 8 | `_Z_SET_IF_OK(ret, _z_sync_group_create(&zn->_callback_drop_sync_group));` |
| 146 | 4 | `_Z_SET_IF_OK(ret, _z_runtime_init(&zn->_runtime));` |
| 148 | 4 | `if (ret == _Z_RES_OK) {` |
| 150 | 12 | `fut._fut_fn = _z_pending_query_process_timeout_task_fn;` |
| 151 | 5 | `fut._fut_arg = zn;` |
| 152 | 19 | `ret = _z_fut_handle_is_null(_z_runtime_spawn(&zn->_runtime, &fut)) ? _Z_ERR_FAILED_TO_SPAWN_TASK : _Z_RES_OK;` |
| 158 | 10 | `_z_mutex_drop(&zn->_mutex_admin_space);` |
| 160 | 8 | `_z_mutex_rec_drop(&zn->_mutex_transport);` |
| 161 | 8 | `_z_mutex_drop(&zn->_mutex_last_timestamp);` |
| 162 | 8 | `_z_mutex_drop(&zn->_mutex_inner);` |
| 164 | 10 | `_z_sync_group_drop(&zn->_callback_drop_sync_group);` |
| 166 | 11 | `_Z_ERROR_RETURN(ret);` |
| 169 | 8 | `_z_interest_init(zn);` |
| 171 | 12 | `zn->_local_zid = *zid;` |
| 173 | 15 | `return ret;` |
| 174 | 47 | `}` |

Inlined from headers: `collections/atomic.h` 28, `collections/intmap.h` 47, `runtime/background_executor.h` 11, `runtime/executor.h` 9, `runtime/runtime.h` 43.

#### `_z_open` (`src/net/session.c`): 744 B in the object, 558 B on its own lines; the cell's api 505, client 308, peer 505

| line | bytes | source |
|---:|---:|---|
| 53 | 20 | `char *opt_as_str = _z_config_get(config, Z_CONFIG_SCOUTING_WHAT_KEY);` |
| 55 | 14 | `opt_as_str = (char *)Z_CONFIG_SCOUTING_WHAT_DEFAULT;` |
| 57 | 14 | `z_what_t what = strtol(opt_as_str, NULL, 10);` |
| 59 | 13 | `opt_as_str = _z_config_get(config, Z_CONFIG_MULTICAST_LOCATOR_KEY);` |
| 60 | 13 | `if (opt_as_str == NULL) {` |
| 61 | 12 | `opt_as_str = (char *)Z_CONFIG_MULTICAST_LOCATOR_DEFAULT;` |
| 65 | 20 | `opt_as_str = _z_config_get(config, Z_CONFIG_SCOUTING_TIMEOUT_KEY);` |
| 67 | 14 | `opt_as_str = (char *)Z_CONFIG_SCOUTING_TIMEOUT_DEFAULT;` |
| 69 | 12 | `uint32_t timeout = (uint32_t)strtoul(opt_as_str, NULL, 10);` |
| 72 | 34 | `_z_hello_slist_t *hellos = _z_scout_inner(what, *zid, &mcast_locator, timeout, true);` |
| 73 | 9 | `if (hellos != NULL) {` |
| 75 | 4 | `_z_string_svec_copy(locators, &hello->_locators, true);` |
| 92 | 27 | `_Z_RETURN_IF_ERR(_z_config_get_all(config, listen_locators, Z_CONFIG_LISTEN_KEY));` |
| 93 | 22 | `_Z_RETURN_IF_ERR(_z_config_get_all(config, connect_locators, Z_CONFIG_CONNECT_KEY));` |
| 108 | 15 | `if (listen_len > 0) {` |
| 109 | 20 | `_zp_config_insert(config, Z_CONFIG_MODE_KEY, Z_CONFIG_MODE_PEER);` |
| 117 | 16 | `char *s_mode = _z_config_get(config, Z_CONFIG_MODE_KEY);` |
| 118 | 6 | `*mode = Z_WHATAMI_CLIENT;  // By default, zenoh-pico will operate as a client` |
| 119 | 5 | `if (s_mode != NULL) {` |
| 120 | 19 | `if (_z_str_eq(s_mode, Z_CONFIG_MODE_CLIENT) == true) {` |
| 122 | 23 | `} else if (_z_str_eq(s_mode, Z_CONFIG_MODE_PEER) == true) {` |
| 123 | 11 | `*mode = Z_WHATAMI_PEER;` |
| 510 | 30 | `z_result_t _z_open(_z_session_rc_t *zn, _z_config_t *config, const _z_id_t *zid) {` |
| 512 | 30 | `_Z_RC_IN_VAL(zn)->_tp._type = _Z_TRANSPORT_NONE;` |
| 520 | 10 | `ret = _z_config_get_mode(config, &mode);` |
| 522 | 8 | `_Z_RC_IN_VAL(zn)->_mode = mode;` |
| 524 | 12 | `if ((_z_string_svec_len(&listen_locators) > 0) \|\| (_z_string_svec_len(&connect_locators) > 0)) {` |
| 529 | 32 | `if (_z_string_svec_len(&connect_locators) == 0) {` |
| 530 | 5 | `ret = _Z_ERR_SCOUT_NO_RESULTS;` |
| 532 | 30 | `ret = _z_open_locators(zn, &listen_locators, &connect_locators, zid, config, mode);` |
| 542 | 58 | `}` |

Inlined from headers: `collections/string.h` 123, `collections/vec.h` 34, `protocol/core.h` 29.

#### `_z_open_locators_peer` (`src/net/session.c`): 462 B in the object, 458 B on its own lines; the cell's api 423, client 326, peer 423

| line | bytes | source |
|---:|---:|---|
| 312 | 63 | `bool connect_exit_on_failure) {` |
| 325 | 15 | `if (listen_locator != NULL) {` |
| 326 | 8 | `z_result_t ret = _z_open_bind_listener(zn, listen_locator, zid, config, listen_timeout_ms);` |
| 327 | 8 | `if (ret == _Z_RES_OK) {` |
| 335 | 4 | `if (listen_exit_on_failure) {` |
| 341 | 26 | `_z_pending_peers_t pending_peers = _z_pending_peers_null();` |
| 342 | 14 | `if (connect_len > 0) {` |
| 343 | 39 | `_Z_RETURN_IF_ERR(_z_pending_peers_copy_from_locators(&pending_peers, connect_locators));` |
| 349 | 51 | `_Z_CLEAN_RETURN_IF_ERR(_z_open_connect_locator(zn, &pending_peers, zid, config, connect_timeout_ms,` |
| 353 | 11 | `remaining_timeout_ms = connect_result.remaining_timeout_ms;` |
| 356 | 11 | `if (!transport_opened) {` |
| 358 | 8 | `_z_pending_peers_clear(&pending_peers);` |
| 359 | 10 | `return _Z_ERR_TRANSPORT_OPEN_FAILED;` |
| 363 | 16 | `if (_z_pending_peers_has_pending(&pending_peers)) {` |
| 364 | 11 | `pending_peers._timeout_ms = remaining_timeout_ms;` |
| 365 | 15 | `pending_peers._start = z_clock_now();` |
| 366 | 8 | `pending_peers._sleep_ms = _Z_SLEEP_BACKOFF_MIN_MS;` |
| 369 | 28 | `z_result_t ret = _z_add_peers(&_Z_RC_IN_VAL(zn)->_tp, zid, &pending_peers, config, connect_exit_on_failure);` |
| 370 | 9 | `if (connect_exit_on_failure) {` |
| 371 | 8 | `if (ret == _Z_ERR_TRANSPORT_OPEN_FAILED) {` |
| 372 | 8 | `_z_pending_peers_clear(&pending_peers);` |
| 373 | 10 | `return _Z_ERR_TRANSPORT_OPEN_PARTIAL_CONNECTIVITY;` |
| 375 | 12 | `_z_pending_peers_clear(&pending_peers);` |
| 376 | 5 | `return ret;` |
| 380 | 8 | `_z_pending_peers_clear(&pending_peers);` |
| 381 | 7 | `return _Z_RES_OK;` |
| 382 | 45 | `}` |

Inlined from headers: `collections/vec.h` 4.

#### `_z_open_locators` (`src/net/session.c`): 455 B in the object, 447 B on its own lines; the cell's api 402, client 387, peer 387

| line | bytes | source |
|---:|---:|---|
| 385 | 22 | `return (timeout_ms >= -1) ? _Z_RES_OK : _Z_ERR_CONFIG_INVALID_VALUE;` |
| 390 | 5 | `: Z_CONFIG_CONNECT_EXIT_ON_FAILURE_PEER_DEFAULT;` |
| 395 | 43 | `z_whatami_t mode) {` |
| 401 | 16 | `return _Z_ERR_CONFIG_LOCATOR_INVALID;` |
| 404 | 35 | `if (listen_len > 1) {` |
| 409 | 16 | `if ((mode == Z_WHATAMI_CLIENT) && (listen_len > 0)) {` |
| 420 | 32 | `_Z_RETURN_IF_ERR(_z_config_get_i32_default(config, Z_CONFIG_LISTEN_TIMEOUT_KEY, Z_CONFIG_LISTEN_TIMEOUT_DEFAUL` |
| 422 | 10 | `_Z_RETURN_IF_ERR(_z_validate_open_timeout(listen_timeout_ms));` |
| 424 | 29 | `_Z_RETURN_IF_ERR(_z_config_get_bool_default(config, Z_CONFIG_LISTEN_EXIT_ON_FAILURE_KEY,` |
| 427 | 25 | `_Z_RETURN_IF_ERR(_z_config_get_i32_default(config, Z_CONFIG_CONNECT_TIMEOUT_KEY, Z_CONFIG_CONNECT_TIMEOUT_DEFA` |
| 432 | 57 | `_Z_RETURN_IF_ERR(_z_config_get_bool_default(config, Z_CONFIG_CONNECT_EXIT_ON_FAILURE_KEY, connect_exit_default` |
| 454 | 10 | `switch (mode) {` |
| 456 | 36 | `return _z_open_locators_client(zn, connect_locators, zid, config, connect_timeout_ms);` |
| 459 | 8 | `_z_string_t *listen_locator = (listen_len == 1) ? _z_string_svec_get(listen_locators, 0) : NULL;` |
| 460 | 60 | `return _z_open_locators_peer(zn, listen_locator, connect_locators, zid, config, listen_timeout_ms,` |
| 467 | 43 | `}` |

Inlined from headers: `collections/vec.h` 8.

#### `_z_session_close` (`src/session/utils.c`): 303 B in the object, 174 B on its own lines; the cell's api 252, client 58, peer 58

| line | bytes | source |
|---:|---:|---|
| 176 | 11 | `z_result_t _z_session_close(_z_session_t *zn) {` |
| 180 | 4 | `_Z_RETURN_IF_ERR(_z_session_mutex_lock(zn));` |
| 181 | 7 | `_z_atomic_bool_store(&zn->_is_closed, true, _z_memory_order_release);` |
| 188 | 11 | `_Z_RETURN_IF_ERR(_z_runtime_stop(&zn->_runtime));` |
| 189 | 4 | `_Z_RETURN_IF_ERR(_z_session_mutex_lock(zn));` |
| 191 | 7 | `_z_network_message_slist_free(&zn->_declaration_cache);` |
| 194 | 8 | `_z_flush_local_resources(zn);` |
| 196 | 8 | `_z_flush_subscriptions(zn);` |
| 200 | 8 | `_z_flush_session_queryable(zn);` |
| 203 | 8 | `_z_flush_pending_queries(zn);` |
| 206 | 8 | `_z_liveliness_clear(zn);` |
| 208 | 8 | `_z_flush_interest(zn);` |
| 211 | 8 | `_Z_RETURN_IF_ERR(_z_session_mutex_lock(zn));` |
| 212 | 7 | `_z_connectivity_transport_listener_intmap_clear(&zn->_connectivity_transport_event_listeners);` |
| 213 | 7 | `_z_connectivity_link_listener_intmap_clear(&zn->_connectivity_link_event_listeners);` |
| 214 | 11 | `zn->_connectivity_next_listener_id = 1;` |
| 219 | 11 | `zn->_admin_space_queryable_id = 0;` |
| 225 | 11 | `zn->_admin_space_transport_listener_id = 0;` |
| 235 | 12 | `_z_sync_group_wait(&zn->_callback_drop_sync_group);` |
| 236 | 5 | `return _Z_RES_OK;` |
| 237 | 10 | `}` |

Inlined from headers: `collections/atomic.h` 15, `collections/intmap.h` 24, `protocol/definitions/network.h` 12, `runtime/runtime.h` 7, `session/utils.h` 71.

#### `_z_config_client` (`src/net/config.c`): 239 B in the object, 215 B on its own lines; the cell's api 183, client 183, peer 183

| line | bytes | source |
|---:|---:|---|
| 28 | 32 | `z_result_t _z_config_client(_z_config_t *ps, const char *locator) {` |
| 29 | 29 | `*ps = _z_config_empty();` |
| 30 | 24 | `_Z_RETURN_IF_ERR(_zp_config_insert(ps, Z_CONFIG_MODE_KEY, Z_CONFIG_MODE_CLIENT));` |
| 31 | 5 | `if (locator != NULL) {` |
| 33 | 20 | `_Z_CLEAN_RETURN_IF_ERR(_zp_config_insert(ps, Z_CONFIG_CONNECT_KEY, locator), _z_config_clear(ps));` |
| 36 | 24 | `_Z_CLEAN_RETURN_IF_ERR(` |
| 39 | 24 | `_Z_CLEAN_RETURN_IF_ERR(` |
| 42 | 26 | `_Z_CLEAN_RETURN_IF_ERR(_zp_config_insert(ps, Z_CONFIG_SCOUTING_TIMEOUT_KEY, Z_CONFIG_SCOUTING_TIMEOUT_DEFAULT)` |
| 46 | 31 | `}` |

Inlined from headers: `collections/intmap.h` 24.

#### `_z_open_locators_client` (`src/net/session.c`): 180 B in the object, 180 B on its own lines; the cell's api 150, client 150, peer 150

| line | bytes | source |
|---:|---:|---|
| 269 | 34 | `_z_config_t *config, int32_t timeout_ms) {` |
| 272 | 7 | `if (connect_len == 0) {` |
| 274 | 7 | `return _Z_ERR_CONFIG_LOCATOR_INVALID;` |
| 277 | 28 | `_z_pending_peers_t pending_peers = _z_pending_peers_null();` |
| 278 | 17 | `_Z_RETURN_IF_ERR(_z_pending_peers_copy_from_locators(&pending_peers, connect_locators));` |
| 280 | 35 | `z_result_t ret = _z_open_connect_locator(zn, &pending_peers, zid, config, timeout_ms, false, &connect_result);` |
| 281 | 8 | `_z_pending_peers_clear(&pending_peers);` |
| 282 | 2 | `return ret;` |
| 283 | 42 | `}` |

#### `_z_info` (`src/net/session.c`): 225 B in the object, 181 B on its own lines; the cell's api 146, client 143, peer 143

| line | bytes | source |
|---:|---:|---|
| 716 | 31 | `_z_config_t *_z_info(const _z_session_t *zn) {` |
| 717 | 13 | `_z_config_t *ps = (_z_config_t *)z_malloc(sizeof(_z_config_t));` |
| 718 | 5 | `if (ps != NULL) {` |
| 719 | 8 | `_z_config_init(ps);` |
| 720 | 18 | `_z_string_t s = _z_id_to_string(&zn->_local_zid);` |
| 721 | 13 | `_zp_config_insert_string(ps, Z_INFO_PID_KEY, &s);` |
| 724 | 18 | `switch (zn->_tp._type) {` |
| 726 | 18 | `_zp_unicast_info_session(&zn->_tp, ps, zn->_mode);` |
| 727 | 2 | `break;` |
| 730 | 18 | `_zp_multicast_info_session(&zn->_tp, ps);` |
| 738 | 37 | `}` |

Inlined from headers: `collections/slice.h` 44.

#### `_z_session_weak_upgrade_if_open` (`src/net/session.c`): 181 B in the object, 101 B on its own lines; the cell's api 133, client 133, peer 133

| line | bytes | source |
|---:|---:|---|
| 708 | 28 | `_z_session_rc_t _z_session_weak_upgrade_if_open(const _z_session_weak_t *weak) {` |
| 709 | 9 | `_z_session_rc_t sess_rc = _z_session_weak_upgrade(weak);` |
| 710 | 14 | `if (!_Z_RC_IS_NULL(&sess_rc) && _z_session_is_closed(_Z_RC_IN_VAL(&sess_rc))) {` |
| 713 | 9 | `return sess_rc;` |
| 714 | 41 | `}` |

Inlined from headers: `session/weak_session.h` 80.

#### `_z_session_clear` (`src/session/utils.c`): 136 B in the object, 99 B on its own lines; the cell's api 120, client 158, peer 158

| line | bytes | source |
|---:|---:|---|
| 239 | 13 | `void _z_session_clear(_z_session_t *zn) {` |
| 240 | 5 | `_z_session_close(zn);` |
| 241 | 7 | `_z_runtime_clear(&zn->_runtime);` |
| 242 | 7 | `_z_config_clear(&zn->_config);` |
| 244 | 12 | `_z_transport_clear(&zn->_tp);` |
| 249 | 9 | `_z_mutex_drop(&zn->_mutex_admin_space);` |
| 251 | 8 | `_z_mutex_rec_drop(&zn->_mutex_transport);` |
| 252 | 12 | `_z_mutex_drop(&zn->_mutex_last_timestamp);` |
| 253 | 8 | `_z_mutex_drop(&zn->_mutex_inner);` |
| 255 | 12 | `_z_sync_group_drop(&zn->_callback_drop_sync_group);` |
| 256 | 6 | `}` |

Inlined from headers: `collections/intmap.h` 12, `runtime/runtime.h` 5, `session/utils.h` 20.

#### `_zp_unicast_info_session` (`src/transport/unicast.c`): 189 B in the object, 123 B on its own lines; the cell's api 108, client 108, peer 108

| line | bytes | source |
|---:|---:|---|
| 43 | 30 | `void _zp_unicast_info_session(const _z_transport_t *zt, _z_config_t *ps, int mode) {` |
| 44 | 14 | `uint_fast8_t config_entry = (mode == Z_WHATAMI_CLIENT) ? Z_INFO_ROUTER_PID_KEY : Z_INFO_PEER_PID_KEY;` |
| 45 | 7 | `_z_transport_peer_unicast_slist_t *xs = zt->_transport._unicast._peers;` |
| 46 | 18 | `while (xs != NULL) {` |
| 48 | 8 | `_z_string_t remote_zid_str = _z_id_to_string(&peer->common._remote_zid);` |
| 49 | 14 | `_zp_config_insert_string(ps, config_entry, &remote_zid_str);` |
| 53 | 32 | `}` |

Inlined from headers: `collections/slice.h` 44, `transport/transport.h` 22.

#### `_z_open_socket` (`src/link/link.c`): 148 B in the object, 148 B on its own lines; the cell's api 103, client 103, peer 103

| line | bytes | source |
|---:|---:|---|
| 24 | 40 | `z_result_t _z_open_socket(const _z_string_t *locator, const _z_config_t *session_cfg, _z_sys_net_socket_t *soc` |
| 30 | 17 | `_Z_RETURN_IF_ERR(_z_endpoint_from_string(&ep, locator));` |
| 31 | 12 | `if (_z_endpoint_tcp_valid(&ep) == _Z_RES_OK) {` |
| 32 | 15 | `ret = _z_new_peer_tcp(&ep, socket);` |
| 39 | 5 | `ret = _Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN;` |
| 41 | 8 | `_z_endpoint_clear(&ep);` |
| 42 | 7 | `return ret;` |
| 43 | 44 | `}` |

#### `_zp_unicast_fetch_zid` (`src/transport/unicast.c`): 129 B in the object, 110 B on its own lines; the cell's api 84, client 84, peer 84

| line | bytes | source |
|---:|---:|---|
| 33 | 30 | `void _zp_unicast_fetch_zid(const _z_transport_t *zt, _z_closure_zid_t *callback) {` |
| 34 | 3 | `void *ctx = callback->context;` |
| 35 | 7 | `_z_transport_peer_unicast_slist_t *l = zt->_transport._unicast._peers;` |
| 36 | 21 | `for (; l != NULL; l = _z_transport_peer_unicast_slist_next(l)) {` |
| 38 | 8 | `z_id_t id = val->common._remote_zid;` |
| 39 | 9 | `callback->call(&id, ctx);` |
| 41 | 32 | `}` |

Inlined from headers: `transport/transport.h` 19.

#### `z_open` (`src/api/api.c`): 648 B in the object, 566 B on its own lines; the cell's api 60, client 44, peer 44

| line | bytes | source |
|---:|---:|---|
| 884 | 9 | `_z_id_t zid = _z_id_empty();` |
| 885 | 16 | `char *opt_as_str = _z_config_get(config, Z_CONFIG_SESSION_ZID_KEY);` |
| 886 | 9 | `if (opt_as_str != NULL) {` |
| 887 | 10 | `_z_uuid_to_bytes(zid.id, opt_as_str);` |
| 889 | 24 | `_z_session_generate_zid(&zid, Z_ZID_LENGTH);` |
| 891 | 10 | `return zid;` |
| 895 | 8 | `z_internal_session_null(zs);` |
| 896 | 13 | `_z_session_t *s = (_z_session_t *)z_malloc(sizeof(_z_session_t));` |
| 897 | 9 | `if (s == NULL) {` |
| 898 | 10 | `_Z_ERROR_RETURN(_Z_ERR_SYSTEM_OUT_OF_MEMORY);` |
| 901 | 18 | `z_result_t ret = _z_session_init(s, zid);` |
| 902 | 8 | `if (ret != _Z_RES_OK) {` |
| 904 | 8 | `z_free(s);` |
| 909 | 17 | `if (zsrc._cnt == NULL) {` |
| 910 | 8 | `_z_session_clear(s);` |
| 911 | 8 | `z_free(s);` |
| 914 | 5 | `zs->_rc = zsrc;` |
| 919 | 41 | `z_result_t z_open(z_owned_session_t *zs, z_moved_config_t *config, const z_open_options_t *options) {` |
| 920 | 5 | `z_internal_session_null(zs);` |
| 922 | 9 | `if (options == NULL) {` |
| 923 | 15 | `z_open_options_default(&opts);` |
| 925 | 18 | `opts = *options;` |
| 928 | 9 | `if (config == NULL) {` |
| 930 | 10 | `_Z_ERROR_RETURN(_Z_ERR_GENERIC);` |
| 934 | 10 | `_z_id_t zid = _z_session_get_zid(cfg);` |
| 937 | 8 | `z_config_drop(config);` |
| 938 | 8 | `return _Z_ERR_INVALID;` |
| 943 | 8 | `z_config_drop(config);` |
| 944 | 8 | `return ret;` |
| 947 | 16 | `ret = _z_open(&zs->_rc, cfg, &zid);` |
| 951 | 28 | `_Z_OWNED_RC_IN_VAL(zs)->_config = config->_this._val;` |
| 952 | 8 | `z_internal_config_null(&config->_this);` |
| 954 | 15 | `_Z_SET_IF_OK(ret, _zp_start_transport_tasks(_Z_RC_IN_VAL(&zs->_rc)));` |
| 955 | 4 | `if (ret != _Z_RES_OK) {` |
| 960 | 11 | `if (opts.auto_start_read_task) {` |
| 961 | 52 | `_Z_CLEAN_RETURN_IF_ERR(_z_runtime_start(&_Z_RC_IN_VAL(&zs->_rc)->_runtime, opts.executor_task_attributes),` |
| 967 | 7 | `if (opts.auto_start_admin_space) {` |
| 968 | 41 | `_Z_CLEAN_RETURN_IF_ERR(zp_start_admin_space(z_session_loan_mut(zs)), z_session_drop(z_session_move(zs)));` |
| 973 | 45 | `}` |

Inlined from headers: `protocol/core.h` 23, `runtime/runtime.h` 12, `session/weak_session.h` 47.

#### `z_session_drop` (`src/api/api.c`): 87 B in the object, 37 B on its own lines; the cell's api 50, client 50, peer 50

| line | bytes | source |
|---:|---:|---|
| 977 | 5 | `void z_session_drop(z_moved_session_t *zs) {` |
| 978 | 7 | `if (!_Z_RC_IS_NULL(&zs->_this._rc)) {` |
| 980 | 10 | `z_close(&zs->_this._rc, NULL);` |
| 983 | 15 | `}` |

Inlined from headers: `session/weak_session.h` 50.

#### `_z_config_empty` (`src/net/config.c`): 84 B in the object, 84 B on its own lines; the cell's api 43, client 43, peer 43

| line | bytes | source |
|---:|---:|---|
| 20 | 28 | `_z_config_t _z_config_empty(void) {` |
| 22 | 8 | `_z_config_init(&config);` |
| 23 | 18 | `return config;` |
| 24 | 30 | `}` |

#### `_z_session_generate_zid` (`src/session/utils.c`): 24 B in the object, 24 B on its own lines; the cell's api 20, client 20, peer 20

| line | bytes | source |
|---:|---:|---|
| 50 | 8 | `z_result_t _z_session_generate_zid(_z_id_t *bs, uint8_t size) {` |
| 52 | 9 | `z_random_fill((uint8_t *)bs->id, size);` |
| 54 | 7 | `}` |

#### `_z_session_is_closed` (`src/net/session.c`): 36 B in the object, 20 B on its own lines; the cell's api 16, client 16, peer 16

| line | bytes | source |
|---:|---:|---|
| 681 | 8 | `bool _z_session_is_closed(const _z_session_t *session) {` |
| 682 | 7 | `return _z_atomic_bool_load((_z_atomic_bool_t *)&session->_is_closed, _z_memory_order_acquire);` |
| 683 | 5 | `}` |

Inlined from headers: `collections/atomic.h` 16.

#### `z_close` (`src/api/api.c`): 27 B in the object, 27 B on its own lines; the cell's api -, client -, peer -

| line | bytes | source |
|---:|---:|---|
| 985 | 4 | `z_result_t z_close(z_loaned_session_t *zs, const z_close_options_t *options) {` |
| 987 | 7 | `if (_Z_RC_IS_NULL(zs)) {` |
| 990 | 13 | `return _z_session_close(_Z_RC_IN_VAL(zs));` |
| 991 | 3 | `}` |


What the reading shows:

- **zenoh-pico makes its session once and writes each field once** (`_z_session_init`): the
  mutexes, nulls and counters, the runtime, the one task. A third of its 598 own bytes (200) are
  the mutexes and their undo; the rest is one store a field (7 to 12 B each) and the runtime's
  spawn. There is no plan, no lend and no second writer.
- **A refusal is undone where it happens**, by the same few calls in each branch
  (`_z_mutex_drop` 8 B a call), or after the session is made by one call (`z_session_drop`).
- **The transport's open is the locators' walk** (`_z_open`, `_z_open_locators`, `_client`,
  `_peer`: 1,841 B in the object with their inlined vectors), most of it the config's reading and the
  retry and backoff of the locators. That walk is the read and peers lanes' in wz (section 4).
- **The close is a flag, the runtime's stop and one flush a table** (`_z_session_close` 174 own
  bytes, the flushes in their own families), and the memory is one free (`_z_session_clear`).
- **The zid is the config's or 16 random bytes** (`_z_session_generate_zid`, 24 B); its text is
  made only when asked (`_z_info`).

## 2. The wz bodies

By what each does, the api bytes of the cell **L**, and the code that does it (`wz-capi-coop`):

| group | bodies | api | client | peer | what it does |
|---|---|---:|---:|---:|---|
| the lend and its undo | `OpenHold::runtime`, `let_go_state`, `arena::admit_region`, `TransportRows::lent_from`, `arena::lent_under`, `HostPages` (`ArenaMemory`), `image::take_tail`, `OpenError::from` | 1,530 | 938 | 1,157 | the open asks the arena for each table's span after the image is taken (`engine/open/region.rs`, `arena.rs`), and a refusal after the lend lets go of each part the lend wrote (`let_go_state(Written::Lent)`) |
| the take | `image::take_block`, `image::give`, `process_pool` | 317 | 317 | 317 | the session's one block, as zenoh-pico's one `z_malloc` |
| the lock's let-go | `CoreGuard::let_go_moved`, `CoreGuard::drop` | 502 | 1,095 | 1,095 | not the open's: every hold of the session's lock publishes the verdicts and the due as it lets go (`engine.rs`, `CoreGuard`); the family's pattern `CoreGuard` gives it to this cell (section 4) |
| the assembly | `Session::assemble` | 5,192 | 2,779 | 4,178 | the open in one body (`engine.rs`, `assemble`): the config judged (`plan_session`), the region asked whether it admits it, the lend, the endpoints written, the entropy's cell, the zid, the rooms, the waits held, the admission, the wait room, the claims, the runtime, then about sixty fields written one by one over the image, fifteen refusals among them |
| the close | `Session::close`, `let_go_links`, `end_with_links`, `FacePlane::close`, `let_go_when_joined`, `close_listeners`, `z_close`, `z_session_is_closed` | 2,496 | 523 | 853 | the close's walk (`engine.rs`, `close`): closing, the reader stopped, the faces' watchers, the groups left, the lock, the key counts, the links ended, the periodic jobs moved into a second table to be dropped after the lock (`Tickers::take_all`), the gets retired, the rows let go of, what is owed on other threads joined |
| the zid | `session_zid`, `wire_zid`, `SessionZid::new`, `lowercase_hex`, `zid_from_wire`, `z_info_zid`, `z_session_id`, `enumerate_peers` | 857 | 582 | 588 | the zid made in the door, made again in the open in its wire form and checked again (`engine.rs`, `session_zid`, `wire_zid`), its text made at the open |
| the endpoints' texts | `OpenEndpoints::write_into`, `write_text`, `as_written` | 706 | 626 | 633 | each endpoint's text copied out of the config into the row the plan laid out for it (`open_source.rs`) |
| the door | `place_session`, `open_request`, `open_session_handle`, `declaration_prologue`, `place_requested`, `z_open` | 953 | 441 | 545 | the C door's open: the request read, the session's handle placed, the open called (`wz-capi-pico`, `session.rs`); the rest of `place_session` is the doors cell's |
| the links' open | `open_links`, `open_besides`, `listen_next`, `dial_face`, `take_row`, `link_tables` | 2,459 | 715 | 1,946 | the transport's open, zenoh-pico's locators' walk: the read lane's `direct` (section 4) |

## 3. The structure

**The session's image is its state.** zenoh-pico takes one block and writes each field once; a
refusal before the block is the config's, and one after it is undone by the session's drop. wz has
taken the image zeroed since D5.3 (`image::take`), and the build lays each table at a fixed offset
(D5.2, D5.4: `region_plan`, `lay_out_open`), but the open still asks the arena for every span
after the take, and keeps a hold of the parts it lent so that each of the refusals after it can let
them go. The replacement leaves nothing to refuse after the parts are written, so the open has
nothing to undo but the block (section 6.1 reads the open to the line and says why the tables
stay laid out by the plan rather than becoming fields of a type):

1. **One take, one refusal.** The config is judged before anything is taken (`plan_session`, every
   refusal that costs nothing); the image is taken zeroed in one call, the one refusal the memory
   gives; every span of the arena is lent in the lend's one pass, under its one refusal; the
   endpoints' texts and the ports' book, the two refusals the image's rows answer, come before any
   part is written. Every host resource a later step takes (a socket, a group's socket, a shared
   segment) is taken by the links' open, which closes its own. There is no hold and no
   `Written::Lent`: a refusal after the take gives the block back, as `z_session_drop` does.
2. **The open writes what the config states, over the zero.** One body writes the fields the
   config, the policy and the zid decide, each once, where it differs from zero: the dial role's
   row made in place by the face table's own make, the links' supervisor in place, the config
   moved once. A field whose empty state is zero is not written (`bounded::left_empty`), and the
   pattern that names every field of the state stays, so a field added is a compile error until the
   open says what it holds.
3. **The close is one walk of the image's rows, then one give.** Closing, the tasks stopped, each
   face's link told Close and let go of, then each row of the image let go of in one walk of the
   rows that hold something (a callback, a get's sink, a periodic job), after the lock, and the
   block given back. No second table of jobs (`Tickers::take_all`) and no let-go of its own for
   the links and the faces' watchers: each is a row the walk meets.
4. **The zid is made once, in its wire form,** at the door where the config gives it or the
   entropy draws it; its text is made where it is asked (`z_info_zid`, the admin space).
5. **The door's open is one call** that hands the request to the open and places the handle.

Why it is not larger than zenoh-pico's by construction: one take where zenoh-pico mallocs once,
one store a field where it stores a field, one walk where it flushes each list, and no plan or lend
it does not have; what wz keeps beyond it is the dial role's row made at the open (zenoh-pico makes
its transport's peer in the locators' walk) and the policy written beside the config.

## 4. Boundaries

- **The driver row** (api 3,409 against 190): every wz body in it is one of section 2's, its bytes
  the parts of the open the driver's crates inline into it (`assemble` 987, `OpenHold::runtime`
  261, `TransportRows::lent_from` 251, `image::take_block` 235, `arena::admit_region` 191,
  `image::take_tail` 127, `Session::close` 358, `place_session` 253, `open_links` 265, and the
  rest under 70 each). They go with their bodies: the driver row is this replacement's, but for
  `open_links` and `dial_face`, which are the read lane's. zenoh-pico's driver row is the
  socket's open (`_z_open_socket` 103) and two inlined lines; the socket is the links' lane's.
- **The transport row** (api 2,577 against 192): `open_links` 834, `open_besides` 425,
  `let_go_links` 298, `listen_next` 170 and the zid's helpers. `let_go_links` and the zid's are
  this replacement's; `open_links`, `open_besides` and `listen_next` are the links' open, which
  zenoh-pico does in its locators' walk: the read lane's (`l3-readturn`, its S1 and S4), named
  here and not deleted here.
- **The lock's let-go** (`CoreGuard`, api 502, client and peer 1,095) is every hold's, not the
  open's. The family pattern `CoreGuard` is moved to `platform` (section 7), the family of
  zenoh-pico's lock and unlock; it is not counted in this replacement's target.
- **The texts** (`read_endpoint`, `LinkTexts::copied`, `dialled_text`) are WS-2's
  (`ws-text-scout-1216`); the open's copy of the endpoints stays (section 6).
- **The doors** hold the rest of `place_session` (3,605 B over every area, 675 in this cell) and `z_open`'s
  argument reading: the doors lane's.

## 5. The target

The cell after the replacement, by case, against zenoh-pico's **R** (the estimates of section 6
as read to the line in 6.1):

| case | now | the read lane's (links' open) | the lock's (moved) | this replacement deletes | target | zenoh-pico |
|---|---:|---:|---:|---:|---:|---:|
| api-coop-nostd | 15,012 | 2,459 | 502 | 2,350 to 4,000 | 10,510 to 12,160 | 3,414 |
| client-coop-nostd | 8,016 | 715 | 1,095 | 1,050 to 2,000 | 4,921 to 5,871 | 2,682 |
| peer-coop | 11,312 | 1,946 | 1,095 | 1,300 to 2,350 | 7,867 to 8,917 | 2,976 |

Without the read lane's bodies, the part this replacement owns lands at 8,051 to 9,701 in the api
case against zenoh-pico's 2,336 for the same duties (its locators' walk and socket left out): the
config's judgments, the region's plan and lend, the dial role's row and the policy, which zenoh-pico
does not have, are the rest. The figures are read from symbol sizes; each step is measured on the
four images as it lands (**M**).

## 6. The steps

Each step deletes what it names in its own commit and lands as soon as it is ready; the
replacement is judged when it is finished (owner, 2026-12-17).

| step | change | deletes | test, red when | estimate api / client / peer |
|---|---|---|---|---|
| OI-1 | nothing refuses after the parts are written: one take, one lend, one refusal (6.1) | in the region form, `OpenHold` and its methods, `LentBeside`, `Written::Lent` and the lent branches of `let_go_state`, the refusals of `OpenHold::vacant`, `place`, `listen_rows` and `runtime`, `look_up`'s | an open refused by the memory took one block and gave it back once, and an open refused by its config took none (red when a refusal is answered after a part is written); every span is lent before the lend's one refusal (red when one is asked after it) | 500 to 900 / 300 to 600 / 400 to 750 |
| OI-2 | the open writes what the config states, over the zero | the stores of zero, `None`, `false` and empty cells of the engine's place (about thirty fields of `Session::assemble`'s writes), each left as the take zeroed it (`bounded::left_empty`) under the pattern that names every field | the state after an open reads as the config states and zero elsewhere (red when a field the config does not name is written) | 300 to 700 / 200 to 500 / 250 to 600 |
| OI-3 | the close one walk of the image's rows, then one give (6.3) | `Tickers::take_all` and its second table: the waiting jobs go in the rows' walk | a close lets go of each waiting job once, after the lock (red when one is let go of under the lock or left past the close) | 50 to 250 / 0 / 0 |
| OI-4 | the zid made once, in its wire form, at the door (6.4) | `wire_form`, `wire_zid` (into `WireZid::trimmed`), pico's trim at the door | a session announces the zid its config states as it is (red when the open writes it in a form of its own); a zid with a trailing zero is not in its wire form | 50 to 150 / 50 to 150 / 50 to 150 |
| OI-6 | the door's open one call (6.5) | `requested`, `open_request`, `place_requested`, `open_on_coop`, `OpenRequest` and its drop, the second reading of the endpoint keys | the door's open tests as they read now (`wz-capi-pico` open and close) | 200 to 500 / 100 to 250 / 150 to 300 |

OI-5 (an endpoint read where the config holds it) is withdrawn: the config holds no text of its
endpoints (`OpenInput`); the texts are the ABI's, borrowed for the open alone, so the session
copies them. Their write moves into OI-1's lend, before any part is written. OI-2 and OI-3 are read
to the line, as OI-1 is in 6.1, in 6.2 and 6.3; OI-4 in 6.4, OI-6 in 6.5.

### 6.1 The open read to the line (2026-12-17)

Read in `crates/wz-capi-coop/src/engine.rs` (`Session::assemble`), `engine/open.rs`,
`engine/open/region.rs` and `image.rs` at `dce126d326`.

- **The tables stay laid out by the plan.** A region is laid out when the build is compiled
  (`open_regions`, `ArenaRegion::of`), one for each shape the build opens, five on the api; the
  rows of each table are counts of the build's limits, and the tables are generic over the engine's
  types. A type with each table a field would be one type a shape, each count a const expression of
  generic types, which stable Rust does not have. The plan holds each table's place already, and the
  lend makes the tables over it in one pass (`lend_session`, one refusal: `Placer::whole`). What
  goes is what refuses after it.
- **What refuses after the take**, in `assemble` after `lend_session`: the endpoints' texts
  (`write_into`: a text too long, or past the rows the config counted); the entropy's cell, the
  zid (`session_zid`, the listen texts read for `address-ports`), the keys drawn of the entropy
  (groups, namespace, router) and the node clock, all the config's or the heap's; the faces'
  rooms (`OpenHold::vacant`), the ports' rows (`listen_rows`), the admission's place
  (`OpenHold::place`) and the runtime's span (`OpenHold::runtime`), all the arena's; the waits'
  hold of the links, the admission's rows, the wait room and the claim room, the heap's; and the
  ports' book (`lend_ports`), the heap's.
- **Each moves where it costs nothing to undo.** The config's and the heap's that read nothing of
  the image go before the take (the zid reading the input's listen texts as the open writes them);
  the arena's are lent in the lend's one pass, before its one refusal; the endpoints' texts are
  written into their rows and the ports' book is made from the lend's ports before any part is
  written at the engine's place. After that nothing refuses: the parts are written, and there is no
  hold to give up.
- **The region form alone.** Where the tables take their memory on use (`wz_on_use`), every table
  is the allocator's at its first row, and a refusal after a part is written lets it go: `OpenHold`
  stays in `engine/open/on_use.rs`, the one form that takes memory after the take.
- **The take and the lend stay.** `image::take_tail`, `arena::admit_region`,
  `TransportRows::lent_from` and the arena's memory are the take and the lend themselves.

Order: OI-1 in three commits, each green, each a step of the register (`OI-1a` to `OI-1c`): the
refusals that read nothing of the image before the take (a); every span of the arena in the
lend's pass, under its one refusal (b); the texts and the ports' book before the parts,
`OpenHold` out of the region form (c). The zid is the first refusal of (a), drawn of the source
before it takes its cell of the heap, as zenoh-pico's `z_open` checks its zid before it allocates
its session or reads a locator (`src/api/api.c`): a config refused at its zid and at its memory
or its texts is refused at its zid in both.

### 6.2 The open's writes of an empty value read to the line (2026-12-17)

Read in `Session::assemble`'s write of the engine's state and in the lend's writes
(`engine/open/region.rs`, `engine/open/on_use.rs`) at `c657ab02ae`. The take zeroes the
image's head, the engine's place with it (`image::take_block`), so a field whose empty value is
all zero bytes holds it before the open writes anything.

- **Left as the take zeroed it** (`bounded::left_empty`, each type `ZeroEmpty`): `released`,
  `link_came_up` (`bool`); `peer_table`, `links_lost`, `declared_links_lost`,
  `group_places_made` (integers); the test counters (`Cell<usize>`); `replays_under_way`
  (`ReplaysUnderWay`, `u16`s), `lives` (`LifeCensus`), `standing` (`FacesStanding`),
  `seat` (`SeatMark`, a flag and counts), `matching` (`MatchingRead`, two counts) and the
  lend's `departed` (`Departed`). Each type states its zero is its empty value, with a test that
  a zeroed value reads as the empty one.
- **Written still**: a field whose empty value is an `Option` the language does not fix at zero
  bytes (`ended_by`, `verdicts_at`, `plans_at`, `let_go_at`, `due_left`, `key_set`,
  `routed_matches`, `paced_wake`, `face_stats`), one whose empty value is not zero
  (`router_tick_us` at `u64::MAX`, `peer_slots` an empty slice, `Ledger::new`,
  `Tickers::reserved`), and the units (`router`, `entities`, `local_requests`, and
  `watchers`, `key_ids`, `plane` where their feature is off), which write no byte.
- **The pattern stays**: `_every_field_is_written` names every field, so a field added and
  neither written nor left does not compile.

### 6.3 The close read to the line (2026-12-17)

Read in `Session::close`, `let_go_of_rows` and the session's drop (`engine.rs`), `let_go_link`,
`let_go_links`, `close_row`, `read_ends` and the callers of `end_with_links`
(`engine/direct.rs`, `engine/path_tasks/dispatch.rs`), `FacePlane::close` (`face_plane.rs`)
and `PeriodicJobs` (`periodic_jobs.rs`) at `cf7f7744eb`. Bytes are whole symbols of the api
case (explain report of 2026-12-17); the client and the peer build no periodic jobs.

- **Before the lock, stays.** The closing mark, the transmit hold let go of, the read task and
  the paths' tasks stopped, the closed mark and the runs cut, the owners' faces reclaimed, the
  groups' sessions left: each waits for a different thread and none is a row.
- **`FacePlane::close` (130), stays.** The faces' watchers stop before the links end, so no
  face the close ends is told; the body is also the plane's drop's. Left to the rows' walk,
  each sink would be told of the faces the links' end closes, unless every hand-out read a
  closed mark of the plane: more than the call it saves.
- **Under the lock, stays.** The released mark, the reach cleared, the key counts closed, each
  face's link told Close (`end_links`, 747), the declaration watches closed.
- **`Tickers::take_all`, goes (OI-3).** It moved each waiting job into a second table of
  `MAX_TICKERS` rows on the close's stack, dropped after the lock. The close now marks each row
  stopped and due never (`PeriodicJobs::close`), and the rows' walk takes the waiting jobs
  under the lock one at a time and lets each go after it (`take_closed`), before the
  declarations' rows, whose columns a job may hold a place of.
- **`let_go_links` (383), stays.** It is the one body of three callers: the close under the
  reader's seat (`let_go_link`), a read whose callback closed the session (`read_ends`, its
  seat held) and the session's drop (no reader left). Each face's row is closed under its read
  slot (`close_row`), which the walk of the tables' rows does not hold: this is the close's walk
  of the links' rows that section 3 names.
- **`end_with_links` (87), stays.** It is not the close's: five steps that end the session
  under its lock (a group's life, the dial role's walk, a port refused) mark it closed, cut the
  runs and wake the owners and the paths' tasks, which a close cannot do there, as it waits for
  the reader and takes the lock.
- **After the lock, stays.** The watches' sinks, the publishes never sent, the gets retired
  (`retire_gets_by`, shared with the gets' other ends), the rows, the let-goes owed on other
  threads joined.

So OI-3 deletes `Tickers::take_all` and its second table, and its estimate is that body and
that table's drop (api 50 to 250, client and peer 0) and the table's place on the close's stack.

### 6.4 The zid read to the line (2026-12-17)

Read in `session_zid`, `wire_zid`, `wire_form`, `fresh_zid` and `derived_zid` (`engine.rs`),
`stated_zid` and `pico_uuid_wire` (`wz-capi-pico`, `session.rs`), `ConfiguredZid`
(`wz-open-plan`) and `credential_identity` (`wz-session-core`) at `295310e2e6`. Bytes are
whole symbols of the api case (explain report of 2026-12-17).

- **The doors made the wire form already.** pico's door reads its UUID and trims it
  (`pico_uuid_wire`, 265, through `id_len` and `SessionZid::new`); the plan's reads zenoh's hex,
  trimmed (`ConfiguredZid`). The open trimmed and checked a configured zid again
  (`wire_form` through `wire_zid`, 110, and `SessionZid::new` once more).
- **`wire_form`, goes (OI-4).** `CoopConfig::zid` is a `WireZid`, a zid whose last byte is not
  zero, so the open takes a configured one as it is.
- **`wire_zid`, goes into `WireZid::trimmed`.** The one trim of the pico door, the draw and the
  derivation (`wz-session-core`, `session_zid.rs`); pico's own trim at the door goes with it.
  `ONE-session-3` takes `WireZid` itself: a `SessionZid` is its sixteen bytes and its length is
  read from them, so every zid is in its wire form and none is trimmed.
- **`session_zid` (326), stays.** A zid drawn or derived needs the session's entropy and its
  listeners, which only the open holds; the configured arm is a copy now.
- **`lowercase_hex` and `zid_from_wire`, stay.** Not the open's: the scout's and the lookup's
  reading of a peer's zid (`scout/autoconnect.rs`, `look_up.rs`, `engine/gossip.rs`).
- **The text, not the open's.** The open makes no text of its zid; `z_info_zid` and the admin
  space make it where it is asked.

So OI-4 deletes the configured zid's second trim and check and pico's trim at the door, about
50 to 150 bytes in each case.

### 6.5 The door read to the line (2026-12-18)

Read in `z_open`, `requested`, `open_request`, `place_requested`, `place_session`,
`open_on_coop`, `plan_open`, `open_before_links`, `open_session_handle` and
`declaration_prologue` (`wz-capi-pico`, `session.rs`) at `e1d61aedbe`. Bytes are each body's
share of the cell in the api case (explain report of 2026-12-17): the code of the open-close
family it inlines.

- **The door's open was four bodies and a carrier.** `z_open` called `place_requested`, which
  took the config (`taken_config`) and read it in `open_request`, a frame of its own that
  answered an `OpenRequest`: every value the reading made (the policy and the limits, the zid,
  the persistence, the TLS material, the time base and the entropy cloned out of the config, the
  groups, the key ids, the link statements, the entity sets, the `zext/e2e` table), the config
  moved in beside them. `place_session` then read the config's two endpoint keys a second time
  (`endpoint_keys`), as the reading's `OpenConfig` borrows the config and could not be carried
  beside it, and moved each value out of the request into the engine's input. The plan's door and
  `zext_open` took a third path (`open_on_coop`), which dropped the request between the place
  and the links.
- **One call (OI-6).** Every door that opens a session takes its config and calls `open_of`
  once, which places the session (`place_session`) and then takes the steps past the place
  (`open_placed`). `place_session` reads the config and assembles the engine in one frame: the
  reading's values are its locals, handed to the engine's input where they lie; the endpoints are
  the reading's, read once where the config holds them; the time base and the entropy are borrowed
  from the config, which stands until the frame returns. Deleted: `requested`, `open_request`,
  `place_requested`, `open_on_coop`, `OpenRequest` and its drop, `endpoint_keys` and the
  second reading of the two keys, and the clones of the time base and the entropy.
- **The frame still returns before any link is opened,** and the config's place goes back with
  it, as the request's did.
- **`open_session_handle` and `declaration_prologue`, stay.** They are the gets' and the
  declarations' doors, not the open's: their share of the cell (9 B each in the api case) is the
  session's closed mark, read where each is asked.

So OI-6's estimate is the bodies and the copies it deletes: api 200 to 500, client 100 to 250,
peer 150 to 300.

## 7. Folds and owners



Decided by the main session (2026-12-17):

- `OL-3d` (the op once: the open and the close) is folded into OI-2 and OI-3, and `OL-4a` (fields,
  not cells: the open's regions and places) into OI-1: the same bodies, one owner.
- `D5-left`, `rem-P5` and `rem-P5b` are landed (`deploy/size-steps/landed.toml`: `6f27e81dfe`,
  `4b7ba0df89`, `0d9ce17e95`) and reach no cell; what their designs leave of the open, the
  refusals after the lend, is OI-1's (6.1).
- The family pattern `CoreGuard` is moved from `open-close` to `platform`, the family that holds
  zenoh-pico's lock and unlock (`_z_mutex_lock`, `_z_mutex_unlock`, `z_mutex_take`): what a hold
  of the lock does as it lets go is the lock's.

## 8. OI-R: the region a generated type (a candidate)

What is left of the cell after OI-1 to OI-6 that zenoh-pico does not have is mostly the region's
placement: the plan read at the open and the tables lent over it. A candidate to take it, read on
2026-12-17 and not yet a step:

**Is it possible?** In the three cases the limits and the shapes are fixed when the build is
compiled: each forbids `config-limits` (`scripts/lib/capability_cost_gate.py`, `CONFIG_LIMITS`),
so `wz_preset_regions` holds (`crates/wz-capi-pico/build.rs`) and every session opens by a region
laid out in a const (`PRESET`, `preset_over`, `open_regions_over`). In `wz-capi-pico` the engine's
types are concrete (`HostLinks`, the host's clock, `PicoCallbacks`), so a struct of a shape with each
table a field of `[Row; N]`, `N` a const expression of concrete consts (the shape's rows under the
build's limits, as `ArenaRegion::of` counts them), compiles on stable Rust: no
`generic_const_exprs`, and no generator is needed. `build.rs` or SCE would only be needed to write
the struct for each shape the build holds. The engine in `wz-capi-coop` is generic, so it would
reach the tables through a trait the generated struct implements.

**The bytes it could take** **L** (explain reports of 2026-12-17; owners of `assemble` and the out-of-line
bodies of the lend):

| case | the lend inlined in `assemble` (`arena`, `open::region`, `bounded`, `placed_rows`) | the placer's bodies (`Placer::place`, `place_rows`, `cells_record`, `short`) | `TransportRows::lent_from`, `admit_region` | total |
|---|---:|---:|---:|---:|
| api-coop-nostd | 1,619 | 452 | 251 + 191 | about 2,500 |
| client-coop-nostd | 927 | 462 | 206 | about 1,600 |
| peer-coop | 1,588 | 462 | 206 | about 2,250 |

zenoh-pico has no body for this: its session is one struct whose fields the compiler places,
each list a pointer that takes its rows of the heap at its first element. That cost falls in the
heap and the tables' families, not in this cell.

**What decides it is the number of shapes.** A client build holds one shape, so its typed region
is one struct. The open takes each table at a constant offset and makes nothing over a plan, and
the zero the image is taken in is each table empty (`ZeroEmpty`). Estimate **R**: client -1,000 to
-1,300 (the 1,600 above less the field writes left).

An api build holds a region for each kind it opens (up to nine, `REGION_KINDS`) under each
`held-publish-drop` layout its `config-policy` allows (`HELD_PUBLISH_DROP_LAYOUTS`), and the
open finds the kind from the config at run time. There are two ways to reach the typed regions:

- **Generic over the region type:** one copy of the lend for each shape, a net loss past two
  shapes.
- **Through one table of offsets for each shape:** this is the plan read as constants. It takes
  the placer's refusals and bump (`cells_record`, `place_rows`, `short`, `lent_from`), not the
  reading. Estimate **R**: api -400 to -900; peer between the two, by its shapes.

**Judgment** (main session, 2026-12-17). OI-R1: the builds of one shape (the client, the MCU
images) take the typed region after OI-1, the ultimate structure there. OI-R2: a build of several
shapes reads each region as a table of constant offsets, with no bump and no refusal. One region
at the largest for every kind is not taken: it adds RAM to every session, and no RAM increase is a
condition of the verdict.

### 8.1 OI-R read to the line (2026-12-18)

Read in `lend_session` (`wz-capi-coop`, `engine/open/region.rs`), `Placer`
(`wz-session-core`, `bounded.rs`, `placed.rs`), `ArenaPlan::put` and `put_table`,
`TransportRows::lent_from`, `LinkRows::lent_from` and `AbiPlaces::lent_from` at `8a72dcbf34`;
symbol bytes from the explain reports of 2026-12-17 (`abd85582c6`) **L**.

**zenoh-pico at the same place.** Its session's resources are placed by the compiler: one
`z_malloc` of the whole `_z_session_t` with one refusal, and each list head a store at a constant
offset of it. Read from the objects of section 1 (api reference, x86-64, `-O3`), the lines that
take the block or place a field of it; the compiler merges the other heads' stores into these:

| body | line | bytes | source |
|---|---:|---:|---|
| `z_open` | 896 | 13 | `_z_session_t *s = (_z_session_t *)z_malloc(sizeof(_z_session_t));` |
| `z_open` | 897 | 9 | `if (s == NULL) {` |
| `z_open` | 898 | 10 | `_Z_ERROR_RETURN(_Z_ERR_SYSTEM_OUT_OF_MEMORY);` |
| `z_open` | 904 | 8 | `z_free(s);` (the init refused) |
| `z_open` | 911 | 8 | `z_free(s);` (the count refused) |
| `_z_session_init` | 94 | 11 | `zn->_declaration_cache = NULL;` |
| `_z_session_init` | 98 | 11 | `zn->_local_resources = NULL;` |
| `_z_session_init` | 101 | 11 | `zn->_liveliness_subscriptions = NULL;` |
| `_z_session_init` | 107 | 7 | `zn->_local_queryable = NULL;` |
| `_z_session_init` | 121 | 11 | `zn->_write_filters = NULL;` |
| `_z_session_init` | 140 | 7 | `_z_connectivity_transport_listener_intmap_init(...)` |
| `_z_session_init` | 141 | 7 | `_z_connectivity_link_listener_intmap_init(...)` |
| `_z_session_init` | `intmap.h` | 47 | the two maps' heads, inlined |

160 B: one take, one refusal, and 7 to 11 B for each field, the immediate of a store. The rows
are taken later, of the heap, at each list's element (`_z_list_push` 58, `_z_slist_push` 109,
`_z_svec_append` 84 in the client reference), in the heap and the tables' families, not here.

**wz at the same place.** The image is one take with one refusal too (`take_with_arena`). Then
a placer bumps a cursor through the arena, table by table, and tests each span against what is
left; the first short table is kept as the refusal and every later table is made empty, and
`whole()` answers that refusal once, after them all. The plan counted every span and sized the
arena to their sum before it was taken (`ArenaPlan::put`, `reserve`), so the test never fails
for a plan that holds: it guards the plan against the lend, two walks of one layout. The bodies
it costs **L**:

| wz body | client | api | peer | at the end of OI-R |
|---|---:|---:|---:|---|
| `Placer::place` | 139 | 139 | 139 | deleted |
| `Placer::place_rows` | 154 | 144 | 154 | deleted |
| `Placer::cells_record` | 221 | 221 | 221 | deleted; `lay_record` on the laid span stays |
| `Placer::short` | 21 | 21 | 21 | deleted |
| `TransportRows::lent_from` | 422 | 502 | 422 | deleted; each table made at its offset |
| the lend inlined in `assemble` (section 8) | 927 | 1,619 | 1,588 | the bumps and tests go |
| `admit_region` | inlined | 191 | inlined | stays: the admission of the config |

`admit_region` is not the placer's: it refuses a config the build laid out no region for (more
endpoints, other limits), which no layout answers. `Placer::shortfall`, `Placer::whole`,
`Placer::vacant` (`placed.rs`), `SessionArena::placer` and the lend's `ArenaRefused::Lend` of
the placer go with it.

**The structure: the plan lays each table at an offset, the lend reads it.** `ArenaPlan::put`
already adds each table's span to `reserved` as it lays it out; it answers the offset it laid the
table at, the sum before it, as an `At` (offset and span) only a plan's laying makes, and each
layer keeps its tables' `At` beside their rows (`TransportRows`, `SessionRows`, `PlaceRows`,
the ABI's `KindRows` places). The lend makes each table at the arena's base plus its offset, of
the rows the plan counted: no cursor, no test, no refusal, and no order, since an offset does not
depend on what was lent before it. What holds the soundness the test held: the offsets and the
reserved bytes are one sum made once, so every `At` lies inside the arena the open takes of
`reserved` bytes (a test reads every plan of every shape the tests lay out for it); each table's
rows are under its ceiling where the plan counts them under the table's own const
(`lent_to::<N>`), which refuses a config past it, and a table the plan counts under no ceiling
of its type is given one in the step, so `place_rows`'s test of the ceiling has nothing left to
refuse; and `Arena::byte_cells_bytes` of a table is at most the two
spans `put_table` reserves for it, a const assertion beside it. Where the arena is not zero, the
lend zeroes the spans of the tables it lays a record in, as `place` did.

**One structure for both rows of section 8.** In a build of one shape the region is a constant
and its offsets are read where they lie in it, so each table is made at the base plus an
immediate: what a struct of the region's fields compiles to, the field offsets the compiler
places, with no type to generate. A struct for that build alone would be a second lend beside the
one the several-shape builds and the builds that lay their plan out at the open (`runtime-plan`)
need, the old path beside the new that the verdict refuses. So OI-R1 is this replacement in every
form, judged on the client; OI-R2 is what the several-shape builds then keep of each region, the
offsets and the counts the lend reads, and no field only the walk reads (`len`, `refused`: a
region's plan answered them when it was compiled). That the client's
offsets are immediates is read in the step's measurement (no load of the region in the open's
lend); where they are not, an open over a set of one region names it by the constant.

**What the lend still bumps.** Where faces come and go (`wz_face_spans`) the open lends the
peers' pools, the face table's sets and a program's link queues from the same arena after the
placer, each through the arena's own bump and refusal. Their rows are the plan's too
(`PeerAliasPool` to `PeerRowDirectory`, `FaceRows`, `ProgramLinkQueues`), so in OI-R1 each
is made at its `At` as well, a lender that lends several spans inside its row doing so over that
row's span alone. None of them is in the client.

**Targets.** Client: -1,000 to -1,300 **R** (section 8's 1,600 less the stores left, about 10 B
for each of its tables, as zenoh-pico's are). Api and peer are measured at OI-R1 and recorded;
each region then holds 4 B more for each table, read from the region the open names, so their
judgment is at OI-R2, -400 to -900 **R**. RAM: none in the three cases, whose plans are the
regions' constants and whose arenas hold the same spans; a build that lays its plan out at the
open (`runtime-plan`) holds the offsets in the open's frame, 4 B for each table, read by the stack
bound in its step.

**Steps.** OI-R1 is one step: the arena cannot be lent by a cursor and by offsets at once, so
the plan's `At`, every lender (`LinkRows::lent_from`, the transport's, `HandlePlace`,
`GossipRows`, `AbiPlaces::lent_from` of `wz-capi-port` and its implementations, the faces'
and the listeners' rows, the groups', the rooms', the admission's, the runtime's span) and the
deletion of `Placer` land together, with a test of the offsets of each lender and the test above
of every plan. Its crates: `wz-session-core`, `wz-runtime-coop`, `wz-capi-port`,
`wz-capi-coop`, `wz-capi-pico`.

**Completion proof (2026-12-18).** (a) the bodies OI-R1 deletes, as the images link them at
`4640adf282`; (b) what the new path links at `af959cdbf5`, the step itself (one form, no
`dyn`, no closure of its own), measured by `scripts/size-verdict.sh` against that base; the
step's whole delta so far, OI-R1 being one step:

| image | (a) deleted | (b) added | (b) - (a) |
|---|---:|---:|---:|
| nostd | 1,569 | 2,574 | +1,005 |
| pdef | 0 | 0 | 0 |
| api | 2,063 | 3,696 | +1,633 |
| ship | not measured | not measured | the base's `size-ship` failed on its build machine |

(a) nostd: `Placer::place` 139, `place_rows` 154, `cells_record` 221, `short` 21,
`vacant` 96, `TransportRows::lent_from` 422, `PicoPlaces::lent_from` 57, the lend's runtime
closure 459. (a) api: the same bodies (`place_rows` 144, `lent_from` 502 and 176), the faces'
`LentOnceRows` lend 79, `assemble` -170, the lend 515. (b) nostd: `TransportRows::laid`
1,355, `assemble` +795, the runtime's placing out of line 384, `PRESET_REGIONS` +40. (b) api:
`TransportRows::laid` 1,618, `PicoPlaces::laid` 1,117, `PRESET_REGIONS` +528, the runtime 401,
the lend +32. (b) - (a) is above 0 in two images: the step does not start its next part, and the
coordinator decides.

Why it grew, read from the symbols: a table is not a store. The placer laid each table's record
in one out-of-line body (`cells_record`, 221), which every table called; `Laid` lays it in a
body the compiler inlines at each of its callers, so `TransportRows::laid` carries one copy for
each table of cells and `PicoPlaces::laid` one for each row of the ABI's places, unrolled. The
regions of a build of several shapes hold 4 B for each table and shape (api's 528 of rodata),
which OI-R2 was to fold. The cursor and its test, the part the offsets delete, were the smaller
part of the placer's bytes (`place`, `place_rows`, `short`, `vacant`: 410 on nostd).

### 8.2 OI-Z: each table made at its offset by its shape alone (design, 2026-12-18)

OI-R1 deleted the cursor and kept the make of every table at the open; the completion proof of
8.1 shows the make is the cost. This section replaces the make itself. zenoh-pico read at
`6a881c21` (1.10.2); wz bytes from the coordinator's explain of `e54abad383` (origin/main,
2026-12-18; client, peer and api, each body's bytes by the source line it is read from; pdef is
not an explain case and lays none of these tables, as its tables are taken on use, so it is 0;
ship is not measured). zenoh-pico's bytes are a symbol summed over the areas it is split into.

**(1) What zenoh-pico does not lay at its open.**

| what | where | what the open does | bytes (client / api) |
|---|---|---|---:|
| the session's lists | `vendor/zenoh-pico/src/session/utils.c` @ `zn->_local_resources = NULL;` | a store of `NULL` each | in `_z_session_init` 764 / 683 |
| a declaration's row | `vendor/zenoh-pico/src/session/subscription.c` @ `_z_subscription_rc_slist_push_empty(`, `vendor/zenoh-pico/src/session/queryable.c` @ `_z_session_queryable_rc_slist_push_empty(` | nothing: the declare pushes a node (`vendor/zenoh-pico/src/collections/list.c` @ `_z_slist_t *_z_slist_push_empty(`, which takes a node of `z_malloc`) | `_z_slist_push_empty` 37, `_z_slist_push` 109 |
| a peer's defragmentation buffers | `vendor/zenoh-pico/src/transport/peer.c` @ `peer->common._dbuf_reliable = _z_wbuf_null();` | `_z_wbuf_null()`, a store | - |
| the same, at the first fragment | `vendor/zenoh-pico/src/transport/unicast/rx.c` @ `if (*dbuf_state == _Z_DBUF_STATE_NULL) {` | `if (*dbuf_state == _Z_DBUF_STATE_NULL)` makes it, tests its capacity, marks it: the first-use check, in place | in `_z_unicast_handle_transport_message` 191 / 191 |
| the link's two batch buffers | `vendor/zenoh-pico/src/transport/unicast/transport.c` @ `ztu->_common._wbuf = _z_wbuf_make(wbuf_size, false);` | made at the open, two `z_malloc` and one capacity test | `_z_unicast_transport_create` 424 / 571, `_z_wbuf_make` 226, `_z_zbuf_make` 252 |

zenoh-pico lays at its open the two buffers its link cannot run without and nothing else; every
other table is empty as `NULL` and made where it is first used, by the code that uses it.

**(2) What wz lays at its open.** Every table of the arena, in the open, whatever is used.
Deleted by OI-Z, out of line:

| wz body | client | peer | api | what it does |
|---|---:|---:|---:|---|
| `Placer::place` | 139 | 139 | 139 | the cursor and its test |
| `Placer::place_rows` | 154 | 149 | 144 | a table of rows: ceiling test, span |
| `Placer::cells_record` | 221 | 221 | 221 | a table of cells: span, `lay_record` (checks, shape) |
| `Placer::vacant` (rooms) | 96 | 96 | 96 | a place for one value |
| `Placer::short` | 21 | 21 | 21 | the refusal |
| `TransportRows::lent_from` | 438 | 448 | 517 | the transport's tables, one call each |
| `PicoPlaces::lent_from` | 57 | 57 | 175 | the ABI's places |
| `LentOnceRows::placed` | - | 79 | 79 | the faces' rows |
| `lend_peer_pools` | - | 489 | 489 | the peers' pools, a record each |
| out of line, sum | 1,126 | 1,699 | 1,881 | |

Deleted by OI-Z, inlined in `Session::assemble` (3,108 / 4,774 / 5,808 B), read by its lines:

| lines of `assemble` | client | peer | api |
|---|---:|---:|---:|
| the lend's calls and its one refusal (`region.rs` 147-215, 311-312) | 253 | 584 | 555 |
| the placer's own lines inlined (`bounded.rs`) | 48 | 218 | 265 |
| the lend's helpers inlined (`arena.rs` 2219, 2260) | 0 | 5 | 12 |
| inlined, sum | 301 | 807 | 832 |
| (a) deleted, out of line and inlined | **1,427** | **2,506** | **2,713** |

Moved, not deleted: the handles stored into the engine and the links (`region.rs` 353-359,
397-400, 423, 439, 473, 490: 203 / 282 / 385) go with the owners that stop holding a handle and
are counted only where a step removes the field.

The runtime made in its span (`lend_session`'s closure, 484 / 573 / 573) is a target too. Its
rows are no task and no timer (`RuntimeTables::ROWS`, `TASKS_SLEEP` false), so what
`CoopRuntime::placed` does there (`wz-runtime-coop/src/runtime_impl.rs` @ `pub fn placed(`) is
lay empty tables: test the span's size and alignment the plan already fixed, lay a store of no
cell, an empty timer queue, the runtime's state and its local set's owner, each a claim taking a
count of the block, and map a short span to a refusal (`lend_exhausted`). Reached as a table
is, the runtime's parts lie at offsets the plan fixes, the arena's own count of the block holds
them all, and every part but the clock is empty in zeros: the tests and the refusal go, and the
claims and the counts stay (3). Its remainder is measured in (4) and not counted in (a).

The bound of this replacement is (a), about 2.5 kB in peer and api. The rest of `assemble` and of
the sessions area is the session layer's own lane's; the two share `assemble` and
`engine/open/region.rs`, and the boundary is: OI-Z owns the lend and the making of tables at the
open (`region.rs` 147-215, 311-312, the handle stores listed above, `Placer`,
`TransportRows::lent_from`, the places' `lent_from`/`placed`, the runtime's making), the
session layer's lane everything else in those two bodies. The access paths
(`SharedChunks::take_place` 106 / 106 / 189, `give_place` 138 / 138 / 211,
`CountedByteCells::claim` 73 / 73 / 78) are kept as they are.

The record a table of cells is laid with is already empty in zeros: its list and its links are
"every chunk free" at zero (`wz-heap/src/chunks/shared.rs:21-25`), and `SharedChunks::lay`
over zeroed memory writes the shape alone, size and count (`shared.rs:596-622`). What the
open pays for a table is not the store of its shape but the checks and branches around it: the
cursor and its test, the tests of a shape the plan already tested, the zeroing branch, the
refusal threaded through every table, the handle made and stored in its owner, and a call for
each table. Those are the target; the two stores of a shape are not.

**(3) The structure: each table made at its offset by its shape alone.** The plan's row is the
table's description (part, count, entry bytes, and its offset, the sum of the rows before it),
and the plan is the one proof the arena holds it: `ArenaPlan::put_table` refuses a table of more
cells than a record holds or of an entry a record cannot state, a build of one shape refuses its
plan when it is compiled (the `const` assert on `PRESET.refused()` in
`wz-capi-pico/src/session.rs`), and a build that lays its plan out at the open refuses it once,
there (`ArenaPlan::settled`). The arena is zero when it is taken: `ImageTail::into_arena` zeroes
memory not said zero, whole, once, and an arena over zeroed memory is the only kind
(`Laid::over`). So the open makes a table with the handle, the base plus the offset, and the
two stores of its record's shape (`SharedChunks::shape_zeroed`): no cursor, no test, no zeroing
branch, no refusal, no `Placer`. The runtime is made the same way: its span is a row of the plan
of the bytes of `RuntimeTables::placed_bytes`, refused when the plan is laid out where it is none,
and `RuntimeTables::laid_runtime` makes it there untested (`CoopRuntime::placed_laid`), one
out-of-line body, so its layout folds to the constant of its rows. Its claims and counts are not
zeros: each part takes a count of the block, which the open still writes. An ABI's row of places
is made by one out-of-line body (`PlaceRow::lend`), not unrolled for every row.

The offsets of a build of several shapes are rodata (`PRESET_REGIONS`, api +528, nostd +32):
they belong to OI-R2's cell and are listed apart below.

Not taken: the shape laid at the table's first reach (zenoh-pico's `_Z_DBUF_STATE_NULL`
check). The handle is one word, the record's address, so a first reach needs the region's base
and its rows in RAM beside the handle and a call at every site. Its access function, linked by the
experiment and called by nothing (`first_reach_probe`), measured 55 B fixed before any site; the
two stores at the open cost no site. The shape laid through a handle of the record and its shape
widens every copy of a handle, `ByteBuf` among them, by 8 B of RAM; a descriptor table walked at
the open (as `write_laid_out` walks the region's columns, 98 / 194) keeps a row of rodata per
table and shape.

**(4) Completion proof.** Measured by the size verdict of the experiment's tip against its merge
base, every build bound to one toolchain; the probe's 55 B are taken out of (b), and the offsets'
rodata is OI-R2's line:

| image | (a) deleted | (b) new path | (b) - (a) | of it, OI-R2's offsets (rodata) |
|---|---:|---:|---:|---:|
| nostd (client) | 1,427 | | -839 (text -871) | +32 |
| api | 2,713 | | -359 (text -887) | +528 |
| pdef | 0 | 0 | 0 | 0 |
| ship | | | not measured: its base does not build | |
| RAM, every image | | | 0 | |

What grew, nostd / api: `TransportRows::laid` 470 / 559, `RuntimeTables::laid_runtime`
373 / 373, `PlaceRow::lend` 79 / 325, `PicoPlaces::laid` 71 / 216. What went: the runtime's
closure 484 / 573, `TransportRows::lent_from` 438 / 517, `Placer` 631 / 621, `assemble` 243 /
423, `PicoPlaces::lent_from` 57 / 175, `LentOnceRows::placed` - / 79. The peer's pools
(`lend_peer_pools`, 489 in peer and api) are lent as before; they are the next step.

**(5) Steps.** Z1 (this tip): every table of the open but the peer's pools made at its offset by
its shape, the runtime made untested in its span, `Placer` and the lend's refusals deleted. Z2:
the peer's pools (`lend_peer_pools`) made the same way. Each step lands as it is ready and
records its measured deltas in its register row; the replacement is judged at Z2.

## 9. What this note does not claim

No figure past section 5 until a step is measured. It does not change what a caller sees: no wire
byte, no C return, no callback's order. It does not take the links' open (`open_links` and its
walk), the lock's let-go, the texts' readers or the doors' part of the door.

## 10. The remaining share (read 2026-12-18)

Read from the explain reports of `3123ff3d5f` (zenoh-pico pin `6a881c21dad1`, section 0's), with
the register's families of that commit, each body once over the three areas **L**; the code read at
that commit. The figures the main session gave the cell (api over 8,364, peer over 6,135) are the
size view's sessions row alone, read at `59a1f16e3d` on 2026-12-15 (`docs/size/README.md`); this
section reads the three areas, as section 0 does.

### 10.0 The cell now

| case | sessions wz / pico | driver wz / pico | transport wz / pico | cell wz / pico | over |
|---|---:|---:|---:|---:|---:|
| api-coop-nostd | 8,641 / 3,032 | 2,975 / 190 | 2,650 / 192 | 14,266 / 3,414 | 10,852 |
| client-coop-nostd | 4,184 / 2,223 | 1,942 / 267 | 596 / 192 | 6,722 / 2,682 | 4,040 |
| peer-coop | 5,716 / 2,517 | 2,347 / 267 | 2,017 / 192 | 10,080 / 2,976 | 7,104 |

Against section 0 the cell lost api 746, client 1,294, peer 1,232; figures below read api / client /
peer. The lock's let-go went to `platform` (section 7: 502 / 1,095 / 1,095). The steps of 10.1 deleted
`OpenHold::runtime` (369 in each case), `open_request` (120 / 35 / 47), `wire_zid`
(110 / 113 / 113) and `dial_face`'s closure (105 / - / 86), and took `assemble` down by
204 / 73 / 275, `Session::close` by 375 / 7 / 7 and `session_zid` by 128 / 60 / 60. What grew:
`WireZid::trimmed` 269 in each case (OI-4's one trim, which took the pico door's own,
`pico_uuid_wire` 265, out of the doors cell), `declaration_prologue` +218 / +68 / +149 (10.3),
`open_besides` +162 / 0 / +576 and `open_links` +118 / -99 / -366 (the read lane's, 10.3),
`let_go_state` +116 / +17 / +3, `FacePlane::close` +108 / 0 / 0, and `TransportRows::laid`
over the `lent_from` it replaced, +60 / +39 / +39 (OI-Z's, 8.2).

### 10.1 What landed

Every step of section 6 but the withdrawn OI-5 is on main. None committed a pending record, so the
register read them as not started; this note's commit files each late, by the commit of main that
carries its change (`deploy/size-steps/pending/`), and folds OI-1 into its three steps.

| step | commit of main | what it did |
|---|---|---|
| OI-1a | `d7cfd4a248` | the refusals that read nothing of the image asked before the take, the zid first |
| OI-1b | `6dbb3d8e93` | the rooms, the admission's place, the ports' rows and the runtime made in the lend, under its one refusal |
| OI-1c | `42dd8d8af2` | the texts, the gossip's fill and the ports' book before any part; `OpenHold` in the on-use form alone |
| OI-2 | `6041393bd8` | the fields whose empty value is zero left as the take zeroed them |
| OI-3 | `295310e2e6` | the closed jobs let go of in the rows' walk, no second table |
| OI-4 | `ba345137b5` | the configured zid taken in its wire form from the door |
| OI-6 | `b4e3119f54` | the door's open one call that reads the config once |
| OI-Z | `fec795e663` | each table made at its offset by its shape (filed by its landing) |

`46f9ff6a6e` (the lend and `state_parts` inlined into `assemble`, their one caller) landed
with them and is no step of its own.

### 10.2 zenoh-pico line by line

Section 1 stands: the pin is the same and every zenoh-pico body reads the bytes section 0 gives it.
For the share this replacement owns, zenoh-pico is read without its locators' walk and its socket
(`_z_open_locators_peer`, `_z_open_locators`, `_z_open_locators_client`, `_z_open_socket`,
which the read lane and the links' lane compare against): api 2,336, client 1,716, peer 1,913.

### 10.3 The wz bodies left, by owner

The bodies this replacement owns, bytes api / client / peer **L**:

| group | bodies | api | client | peer |
|---|---|---:|---:|---:|
| the open | `Session::assemble` | 4,988 | 2,706 | 3,903 |
| the take and the lay | `TransportRows::laid` 311 / 245 / 245, `image::take_block` 235, `arena::admit_region` 191 / 0 / 0, `OpenError::from` 152 / 0 / 128, `image::take_tail` 119, `process_pool` 60, `HostPages` 35, `arena::lent_under` 33 / 16 / 33, `image::give` 22 | 1,158 | 732 | 877 |
| the state's drop | `let_go_state` | 488 | 202 | 262 |
| the close | `Session::close` 1,508 / 485 / 493, `let_go_links` 383 / 0 / 299, `FacePlane::close` 190 / 0 / 0, `end_with_links` 87 / 8 / 8, `z_close` 28 / 11 / 11, `let_go_when_joined` 17 / 0 / 0, `z_session_is_closed` 12 | 2,225 | 516 | 823 |
| the texts | `OpenEndpoints::write_into` 423 / 375 / 375, `write_text` 260 / 240 / 240 | 683 | 615 | 615 |
| the zid | `WireZid::trimmed` 269, `session_zid` 168 / 152 / 152, `SessionZid::new` 111, `enumerate_peers` 59 / 24 / 24, `z_info_zid` 53, `z_session_id` 50 / 0 / 0 | 710 | 609 | 609 |
| the door | `place_session` 651 / 296 / 445, `z_open` 132 / 60 / 60, `open_session_handle` 9 / 0 / 0 | 792 | 356 | 505 |
| **this replacement's** | | **11,044** | **5,736** | **7,594** |

The bodies the family's patterns give this cell that are neither the open's nor the close's:

| bodies | api | client | peer | whose |
|---|---:|---:|---:|---|
| the links' open: `open_links` 1,414 / 562 / 937, `open_besides` 587 / 0 / 576, `FaceLinks::take_row` 306 / 0 / 269, `OpenPersistence::listen_next` 235 / 0 / 235, `FaceLinks::link_tables` 89 / 54 / 53 | 2,631 | 616 | 2,070 | the read lane's (section 4) |
| `StreamFlow::close` | 186 | 224 | 183 | a link's close: the pattern `::close\b` takes it before the links family's `StreamFlow` |
| `declaration_prologue` | 227 | 77 | 158 | the declarations' door (6.5): its 9 B of section 0 grew as it inlines `declaration_unlinked` and `declared_whole_on`, code of no open |
| `credential_identity::lowercase_hex` 103 / 0 / 0, `zid_from_wire` 75 / 69 / 75 | 178 | 69 | 75 | a peer's zid read off the wire: the scout's and the lookup's (6.4) |
| **not this replacement's** | **3,222** | **986** | **2,486** | |

`lend_peer_pools` (OI-Z2's, 489 in api and peer) is no body of this cell: the family `peers`
holds its sessions bytes (245) and `language` the rest (244).

### 10.4 The structure of what is left

Section 3's five parts, read against what is left of each:

1. **One take is not finished.** The open still takes, beside its image, cells of the heap that it
   refuses before the take and gives back at the drop, each by its own path: the entropy source's
   counted cell (`SessionEntropy::try_held_by` or `try_locked`, a `CellRc` of `HeapCells`), the
   read's wait room (`WaitRoom::reserved`, a `Vec<LinkWait>` of `wz_heap::take_block`) and,
   where the build has them, the claim room (`ClaimRoom::reserved`, `wz_leaders`) and the link
   admission's rows (`admission_rows`, `link-admission`). The plan knows each count when it lays
   the image out (`read_wait_room`, `plan.peers().sets()`, `plan.links()`) and the entropy
   source's type is the build's, so each becomes a span of the arena made at its offset by its
   shape, as OI-Z made the tables (the counted cell over the arena's cells, `in_cells_of` of a
   `CellSource` other than `HeapCells`): the refusals, their maps into `OpenError` and the gives go, and
   the image is the one block the session takes, as `_z_session_init`'s session is one
   `z_malloc`. Two stay the heap's: the ports' book (`lend_ports`, `udp-listen`), which grows
   with the ports a listener takes after the open, and the links' hold (`hold_links`), the
   stack's own (a completion port). Step OI-7.
2. **The zid is made once (OI-4), and trimmed in two scans.** `WireZid::trimmed` (269 in each
   case) finds the last byte that is not zero, then hands the bytes to `SessionZid::new`, which
   copies them through `Bounded::from_slice` and scans them all again for zero. After the trim the
   bytes are all zero only where no byte was found, and their length is the trim's, so one scan
   from the end answers both refusals, by the same `ZidError`, and one copy writes the wire form.
   `SessionZid::new` stays the reader's of a zid off the wire. Step OI-8.
3. **The close's periodic jobs are marked row by row.** `PeriodicJobs::close` writes `stopped`
   and `due_ms` into every row of the table, a loop the compiler lays out row after row in the api
   image: 286 B of `periodic_jobs` inlined into `Session::close` **L**. One mark of the table,
   its count of rows at none (`is_closed`), read by the due, by a job taken for its run and by a
   run's end (`next_due_ms`, `take_next_due`, `rearm`), answers each as the marks of every row
   did; the rows' walk still takes each waiting job under the lock (6.3). The client and
   the peer build no periodic jobs. Step OI-9.
4. **The open's body** (`assemble`): its api bytes by the source its lines name are `engine.rs`
   2,099 (client 1,161), `engine/open/region.rs`, the lend inlined, 1,236 (615), `arena.rs` 482
   (380), `engine/assemble.rs` 178 (143), `runtime_coop::faces` 162 (64), `bounded` 152,
   `capi_port::abi_places` 129, `image` 113 (94), then under 100 each **L**. The report does not
   split `engine.rs`'s part by line: the config's judgments (`plan_session`, inlined), the keys
   drawn of the entropy, the dial role's row, the links' supervisor and the writes of the state
   each cost what only a reading by line says, and no structure for them is claimed before it is
   read (**M1**, 10.6). The lend's part is OI-R2's (section 8.1).
5. **The close's body** (`Session::close`, api 1,508 against `_z_session_close` 252 and
   `_z_session_clear` 120): 6.3 read each step it takes and why each stays; past OI-9, no
   structure is claimed before its `engine.rs` part (955 of the api's) is read by line (**M2**).
6. **What stays, read.** `let_go_state` is, in the region form, each part's drop in the
   state's order (`Written` has one value there); its bytes are the parts' own drops inlined
   (`engine/open` 266, `placed` 77, `face_plane` 51, `face_table` 34 in the api), and OI-7
   takes the admission's give out of it. `write_into` and `write_text` copy each endpoint's text
   once, into its row (`row_text` borrows the extent the driver's reading reads; only a `tls/`
   endpoint over `dtls` is written anew), as zenoh-pico's open reads its locators out of its
   config's strings. `place_session`'s share is the open's helpers it inlines: the dial views and
   counts of `open_source` (242 / 142 / 192) and the arena's admitted counts.

### 10.5 Boundaries: the family's patterns

Four sets of bodies (10.3) are in this cell by the family's patterns and are not the open's or the
close's. As section 7 gave `CoreGuard` to `platform`, the main session is asked to give them to
their owners' families: `open_links`, `open_besides`, `OpenPersistence`, `dial_face` and
`FaceLinks::(take_row|link_tables)` to `read-turn`; `::close\b` narrowed to the session's and
the plane's closes, so `StreamFlow::close` falls to `links`; `declaration_prologue` to
`declare` and `open_session_handle` to `query`, the doors that call them; `credential_identity::`
to `scouting`. That moves api 3,222, client 986, peer 2,486 out of the cell and no byte of any
image.

### 10.6 The target and the completion proof

The cell after the steps, by case **R**; OI-R2's estimate is section 8.1's:

| case | now | moved (10.5) | OI-7 | OI-8 | OI-9 | OI-R2 | this replacement's after | zenoh-pico (10.2) |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| api-coop-nostd | 14,266 | 3,222 | 100 to 300 | 50 to 150 | 200 to 260 | 400 to 900 | 9,434 to 10,294 | 2,336 |
| client-coop-nostd | 6,722 | 986 | 80 to 200 | 50 to 150 | 0 | 0 | 5,386 to 5,606 | 1,716 |
| peer-coop | 10,080 | 2,486 | 100 to 300 | 50 to 150 | 0 | 400 to 900 | 6,244 to 7,044 | 1,913 |

These steps leave this replacement's share at 3.1 to 4.4 times zenoh-pico's. The rest is
`assemble` and the close, whose structure waits on M1 and M2; this note does not claim the
replacement finished at these steps.

The completion proof of each step, read before it starts (owner, 2026-12-18): (a) the linked bytes
of what it deletes, from the explain reports where they are a body of their own (**L**, the
`nostd` image is the client case's), from the owners inlined into another body otherwise (**R**);
(b) the new path, measured by a spike of the step against its merge base (**M**, every image of
the verdict, one toolchain). A step starts when (b) - (a) is at most 0 in every image and RAM does
not grow.

| step | image | (a) deleted | (b) new path | (b) - (a) |
|---|---|---:|---:|---:|
| OI-7 | nostd | at least 65 **R** (`faces::wait` 41, `session_runtime` 3, `host_sync::raw` 21 in `assemble`) | M | M |
| OI-7 | api | at least 74 **R** (`faces::wait` 61, `session_runtime` 13 in `assemble`) | M | M |
| OI-7 | pdef, ship | M | M | M |
| OI-8 | nostd, api | 269 (`WireZid::trimmed`) **L** | M | M |
| OI-8 | pdef, ship | M | M | M |
| OI-9 | nostd | 0 | 0 | 0 |
| OI-9 | api | 286 (`periodic_jobs` in `Session::close`) **L** | M | M |
| OI-9 | pdef, ship | M | M | M |

OI-7's RAM: its cells leave the heap for the image, so where the image is a process pool's slot
(the no-heap builds) the slot grows by their bytes and the heap's reservation shrinks by as much
for RAM to stay; the spike reads both.

Measurements asked of the main session: **M1**, `Session::assemble` of the api and nostd images
disassembled by source line (`objdump -dl`), `engine.rs`'s lines summed by the statement they
belong to; **M2**, the same for `Session::close` of the api image. Each is read here before a
step is designed for that body.

### 10.7 Steps

| step | change | deletes | test, red when | estimate api / client / peer |
|---|---|---|---|---|
| OI-7 | the open's cells of the heap made in its image, at their offsets by their shape | the heap takes of the entropy's cell, the wait room, the claim room and the admission's rows, their refusals before the take and their gives | an open takes one block and nothing of the heap (red when a cell is taken of the heap); a refused open gives back that one block | 100 to 300 / 80 to 200 / 100 to 300 |
| OI-8 (carried by `ONE-session-3`, which trims none) | the zid trimmed into its wire form in one scan | `WireZid::trimmed`'s call of `SessionZid::new` and its second scan and copy | a zid with trailing zeros, one of all zeros and one past `ZID_MAX` are answered as now (red when a refusal changes) | 50 to 150 each |
| OI-9 | the periodic jobs' close one mark of the table | `PeriodicJobs::close`'s writes of every row | a job waiting at the close is let go of once, after the lock, and none starts or comes due after (red when one does) | 200 to 260 / 0 / 0 |

Each step lands as it is ready and records its measured deltas in its register row; the
replacement is judged when it is finished (owner, 2026-12-17).

### 10.8 M1 and M2 read (2026-12-18)

Read from the main session's explain of the open's and the close's bodies by source line (main of
2026-12-18, the same toolchain), each byte by the file and line its owner is read from **L**. The
lines are put in kinds by what they are: a refusal (a `?`, `ok_or`, `map_err`, or the line
of a call whose `Result` is read there), a scope's end (the drops of the locals made so far, on a
refusal's path), a write of a value into its place, a line no line table names, and the rest.

`Session::assemble`:

| kind | api | client | peer |
|---|---:|---:|---:|
| refusals | 704 | 450 | 555 |
| scopes' ends: the drops on a refusal's path (`engine.rs` at the body's last brace, `region.rs` at the lend's) | 330 | 221 | 272 |
| writes into place | 1,257 | 755 | 883 |
| no line | 598 | 359 | 602 |
| `engine.rs`'s other lines | 712 | 276 | 414 |
| other code inlined (the makers of the parts) | 1,782 | 840 | 1,409 |
| whole body | 5,383 | 2,901 | 4,135 |

The largest refusals of the api are the texts' write (`write_into`'s `?`, 123), the zid (136
over two lines), the config's judgments (`plan_session`, 112), the region asked (43), the wait
room (74 with its layout) and the entropy's cell (28); the largest writes are the links'
supervisor made in place (`faces.rs`, 123), the ledger (79), the ABI's places (73), the arena's
hold (62), the entropy (44), the lookup (43) and the zid (41).

`Session::close` of the api (1,773 with the rows' walk, `let_go_of_rows`, inlined): the rows'
walk about 600, the periodic jobs' close 275 (the row-by-row loop OI-9 deletes, `periodic_jobs.rs`
lines 200 to 204 of that commit), refusals 151, scopes' ends 147, no line 152; every other line is
a call or a mark under 60 B. Past OI-9 no structure is claimed for the close.

So the open's own cost is less its writes than its refusing while it writes: about a fifth of
`assemble` (api 1,034, client 671, peer 827) is the refusals and the drops on their paths,
because each refusal after the first value that owns something (the links, the entropy, the
config) drops every such value made so far and builds an `OpenError` in the return place.
Step OI-10 (below) takes that structure out; the writes stay, each the part's one store.

**OI-10: judge, then make.** The open is two bodies: one that judges and takes, answering every
refusal while it holds nothing that drops (the config's judgments, the region asked, the zid, the
texts' extents and rows counted, the image and, after OI-7, nothing of the heap); and one that
makes and writes the parts over the image and cannot refuse (no `?`, no drop on a refusal's
path). The texts' write moves to the making body as a copy the judging body has counted rows for,
so its refusal (`write_into`'s 123) goes too. Deletes: the scopes' ends of `assemble` and of the
lend (api 330), and the refusals' share that is the copy of an `OpenError` past a value that
drops. Estimate **R** api 300 to 700, client 200 to 450, peer 250 to 550; completion proof as 10.6,
(a) the scopes' ends and the refusals' lines it deletes **L** (api 330 + up to 704), (b) **M**.

Its first step, **OI-10a**, judges the texts: `OpenEndpoints::admit` asks of every text, before
the lend takes the image, that its row holds it, that it states nothing its reader refuses, and
that the plan counts a row of its role for it, answering the same refusal by role and row as the
write did; the write after the take (`write_into`) is then refused nothing in the region form
(its error type is `Infallible`) and, where the tables take their memory on use, only the memory
of a role's rows. Deletes: `write_into`'s `?` in the lend and `unwritten`.

**OI-10b** judges the lookup's room the same way: `look_up::admit` asks, before the take, that the
cells the plan gives the looks (`ArenaPlan::lookup_room_bytes`: its table of one, or a transmit
slot of the links) hold a look's place, by the one test a lookup's holder is made by
(`room_holds`); the lookup made after the take refuses nothing in the region form.

**OI-10c** takes the last two: the peers' pools and the faces' places are made over the spans the
plan laid out, through the plan's certificate, the `Laid` arena (`Laid::over`, unsafe, whose
contract is that the plan laid each table it is handed): `peer_tables::lay_peer_pools` lends the
pools of the plan's rows at their offset, and `registry::Sets::laid` takes the faces' run as
`Laid::span` gives it; neither can refuse, and each checks its span only by a debug assertion
inside it. The pools' span is the plan's own count of the same rows; the faces' run is the plan's
place bytes, which a region laid out for another engine may hold fewer of, so the open judges this
engine's place against the span before the take (`admit_face_rows`, the refusal the lend gave).
`lend_peer_pools` over a free arena and `Sets::reserved` stay for the tests. Past it the region
form's lend refuses after the take only where a feature takes the heap or judges a limit there
(the gossip's fill, the udp ports' book, the late rows' commit, the declaration watches' rows, the
chains that grow with the peers); the making half apart is the step after.

**The making half apart, as a closure: read and not taken.** A spike moved everything of
`assemble` past its last refusal into one out-of-line body, `open::make_apart`, called with a
`move` closure over every value the judging half made. Against its merge-base: api +16, pdef +64,
nostd +16, RAM 0. The closure's body is api 1,572, pdef 1,439 and nostd 840 B: the copy of the
captures into the closure takes about all the inlined makers gained by lying in one body, so a
body apart is neutral in that form. The making half is therefore not a closure but a function that
takes one value: the judging half borrows its inputs, so a refusal drops nothing it holds, and
answers either its refusal, through one exit, or a single `Judged` value that holds what it made;
the making half takes that value alone and refuses nothing (step OI-10d, withdrawn once the open
was read past OI-10c, below).

**OI-10a to OI-10c as first built, read.** Against their merge-base the three came to api +16, RAM
0 (pdef and nostd unread), by the api image's symbols:

| body | before | after | delta |
|---|---:|---:|---:|
| the texts' walks: `write_into` and `write_text`, then also `admit` and `admit_text` | 683 | 895 | +212 |
| the pools: `lend_peer_pools` out of line, then `lay_peer_pools` with it inlined | 489 | 638 | +149 |
| `Session::assemble` (the lend inlined) | 5,383 | 5,152 | -231 |
| drop glue of the image's claim and the open's places, and the rest | | | -114 |

The refusals and their drops went as estimated (-231 in `assemble`, -74 of drop glue), but two
bodies were built twice. The admission walked both roles' lists, each over its views and then its
strings, in a loop of its own beside the write's (`admit` 458 against `write_into`'s 259 after),
and `lay_peer_pools` counted the pools' bytes again (`PeerPoolRows::arena_bytes`) that the plan had
counted. So the admission and the write now hand one out-of-line walk (`OpenEndpoints::walk`) a
visit each, and `lay_peer_pools` takes the plan's bytes, checking them only by a debug assertion.

**The open at OI-10c's tip, read.** By the main session's explain of `Session::assemble` of the api
at the tip that carries OI-10a to OI-10c and the shared walk (5,218 B, the lend inlined), each line
put in a kind:

| kind | api |
|---|---:|
| the judgments before anything is taken (`plan_session` and its helpers, the region asked, the zid, the lend's plan, the texts', the looks' and the faces' admissions) | 1,309 |
| the heap's takes before the image (the engine's row, the entropy's cell, the links' waits, the wait room) | 198 |
| the image's take (`take_with_arena`, the heap's take, the zeroing) | 236 |
| the lend's call | 36 |
| the lend's lays of the tables over the arena, past the take | 413 |
| the makers inlined (the links' supervisor 165, the ABI's places 129, the bounded rows 102, the links' buffers 80, the ports' rows 76, the queryables' plane 73, the faces' table 72, the rooms 62, the rest under 60 each) | 1,367 |
| the writes of the state's fields (`engine.rs` and the lend's `unsafe` block) | 778 |
| `engine_of`'s call | 139 |
| the drops at the body's last brace | 162 |
| no line (the frame and its spills) | 580 |

The drops at the last brace are one chain: a vector's free is in it once (52, the config's
groups), so the refusals already share one drop of each value, as the compiler builds the drops of
a body's exits as one tree whose deeper exits run on into the shallower ones' drops. A judging half
that borrows the inputs and answers through one exit leaves the inputs with its caller, which drops
them on that exit as this body does: it deletes no drop. What a refusal costs past its judgment is
its error written in the return place, which a half apart writes too, and the spike above showed a
body apart paying its arguments' copy. So OI-10d, the making half apart behind a `Judged` value,
is withdrawn. What is left of OI-10's structure is OI-7's: the heap's four takes before the image
(198 here, and their gives in the chain) made in the image, which leaves the image's take the one
refusal of the open that holds anything.

The makers stay where they are. Each is inlined at the open, its one caller in this image (the
rooms' maker calls `RoomTable::over`, which is out of line), so its bytes are its own stores, the
plain field writes zenoh-pico's `_z_*_init` functions make, without their calls; a maker out of
line would add a call and the moves of its arguments.

One judgment is read many times: `FacePeers::sets`, 158 B over its sites (the faces' admission,
the rooms' places, the faces' rows and sets), each copying the peers out of the plan
(`ArenaPlan::peers`, 28) and saturating again. **OI-10e** reads it once: the plan keeps the count
as it lays the peers out (`ArenaPlan::face_sets`), the open and the plan's own lays read it at each
site, `Sets::laid` takes it, and `ArenaPlan::peers` lends the peers rather than copying them.
OI-10 is then OI-10a to OI-10c and OI-10e, judged whole; past it, the open's one structure left of
this kind is OI-7's.

### 10.9 OI-7: the open's cells of the heap in its image

Status: reading, 2026-12-18. The six parts of a structural step's note; parts 5 and 6 wait on the
main session's measurements (**M**). Basis: section 10.4's first part and the explain of
`Session::assemble` of the api at OI-10c's tip (section 10.8).

**1. zenoh-pico's same work.** `z_open` takes the session's one block and the block of its counted
handle (`src/api/api.c` @ `_z_session_t *s = (_z_session_t *)z_malloc(sizeof(_z_session_t));` and
@ `_z_session_rc_t zsrc = _z_session_rc_new(s);`) and nothing else at the open: it keeps no cell
for its entropy, which it draws of the platform at each ask (`src/system/unix/system.c` @
`void z_random_fill(void *buf, size_t len) {`), and a read waits on its sockets through a set made
on its stack at each wait (`src/system/unix/network.c` @ `fd_set read_fds;` in
`_z_socket_wait_readable`). So its open has one refusal of memory and its close one give.

**2. wz's bodies today.** Besides its image the open takes, refuses and gives back at the close up
to four cells of the heap, each by its own path (section 10.4, part 1):

| cell | taken by | given back by | api, in `assemble` **L** | other images |
|---|---|---|---:|---|
| the entropy source's counted cell | `SessionEntropy::try_held_by` (`try_locked` where reads lead), a `CellRc` of `HeapCells` | the last handle's drop | 25 | client 19, peer 24 |
| the read's wait room | `WaitRoom::reserved`, a `Vec<LinkWait>` of `wz_heap::take_block` | the room's drop, the `Vec`'s | 118 (the layout, the take, the refusal) | client 103, peer 105 |
| the claim room (`wz_leaders`) | `ClaimRoom::reserved` | its drop | 0 (not in the api) | **M** |
| the link admission's rows (`link-admission`) | `admission_rows` | the admission's drop | 0 (not in the api) | **M** |

Read by line at OI-10's tip (f440d10fa5; `assemble` 5,091 in the api, 2,747 in the client,
3,832 in the peer). The gives: `let_go_state` drops one `Vec` of the state through
`drop_part` (`alloc::raw_vec`, api 31, client 24, peer 24), which the spike left as it was, so it is
another `Vec`'s; the wait room's give lay in the session's drop glue (`drop_in_place` of
`Session`), which the spike shrank (part 5); the entropy
cell's give lies in its handle's drop, not read by line in these three. None of the four
has a body of its own in the api or the pdef image at the merge base (by their symbols): each is
inlined at its taker and its giver.

**3. The structural cause.** Each count is the plan's before the image is taken
(`read_wait_room`, `ArenaPlan::face_sets`, `plan.links()`), and the entropy source's type is
the build's, but the cells were made before the plan laid the image out by shape, so each kept
its own take, its own refusal mapped into `OpenError` and its own give.

**4. The step and the bodies it deletes.** Each cell becomes a span of the arena laid out by the
plan and made at its offset by its shape, as OI-Z made the tables: the entropy cell a cell of a
table of one, lent its flags, through `in_cells_of` of the lent table (`LentCells`, whose claim
the links' cells already link in an image whose links are lent theirs); the wait room the plan's
span of `LinkWait` rows held by the room as a lent buffer of that count instead of a `Vec`, the
read's waits gathered into it as they are now (`put_wait`, `IdleWait::Input`, `wait_ready`
reads a slice already); the claim room and the admission's rows likewise spans of their rows.
Deletes, in every image that has the cell: the four heap takes, their refusals and their maps into
`OpenError`, and their gives. Two cells stay the heap's (section 10.4): the ports' book and the
links' hold.

**5. The new shape, measured.** One spike before the steps (OI-7a): the wait room as a span of
the image, the largest of the four in the api. The plan lays the read's waits out as one row of
its arena by its shape (`PlanShape::read_waits`, which counts the scouting socket of a build
that answers Scouts whatever its config asks, so a region admits a config that does), the
region's lend makes the room over that span (`PlaceRows::wait_room_from`), and the room holds
`WaitRows`, rows it does not own, in place of a `Vec`: no take, no refusal, no give. An open
whose tables take their memory on use keeps its rows in a `wz_heap::Block` the reader holds
beside the room. The rows move from the heap to the image, (2 + groups' rows + faces + ports)
entries of a `LinkWait` each on the arena's 16-byte span.

Read by line at the spike (5be356eeae) against OI-10's tip (f440d10fa5), the two differing by the
spike alone, the images' function bytes by the explain's line table:

| image | `assemble` | `drop_in_place` of `Session` | `let_go_state` | image's wz total |
|---|---:|---:|---:|---:|
| api | 5,091 to 4,662 (-429) | 677 to 625 (-52) | 847 (0) | 486,633 to 485,657 (-976) |
| client | 2,747 to 2,819 (+72) | 248 to 220 (-28) | 225 (0) | 194,073 to 193,396 (-677) |
| peer | 3,832 to 3,771 (-61) | 543 to 521 (-22) | 321 (0) | 240,843 to 240,226 (-617) |

A body of the face table the explain matched at OI-10's tip (client 265, peer 317), its `take`
with `assemble`'s closure, is no body of its own at the spike: the compiler inlined it into
`assemble`, whose client body holds the same lines (`face_table.rs`, `placed_rows.rs`,
`registry.rs`, the open's take of the face) for about 227 bytes of the 265, which is the
client's `assemble` growing by 72 while the image shrinks.
The rest of each image shrank where the read gathered into a `Vec` (`IdleWait::wait` among them:
peer -132, client -32). pdef and ship, and
RAM: **M** (the size verdict).

**6. The completion proof.** Starts only when, in every image, (b) the new path less (a) the
bodies deleted is at most 0, and RAM does not grow (the cells leave the heap for the image, so the
image's slot grows by their bytes where the image is a process pool's, and the heap's reservation
shrinks by as much):

| image | (a) deleted | (b) new path | (b) - (a) | RAM |
|---|---:|---:|---:|---|
| nostd | at least 65 (section 10.6) | **M** | **M** | **M** |
| api | at least 146 **L** (the entropy's 28 and the wait room's 118 in `assemble`), gives **M** | **M** | **M** | **M** |
| pdef | **M** | **M** | **M** | **M** |
| ship | **M** | **M** | **M** | **M** |
