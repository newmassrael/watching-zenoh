# one-drive: the read stepped by one body, with no ledger beside it

Kind: structural replacement `one-drive`, step 0 of 5 (this note and its register row; no code).
Lane: `one-drive-1219`. Register row: `deploy/size-steps/register/one-drive.toml`.

The drive part of the API twin is the largest axis of the entity image: wz 131,030 B against
zenoh-pico's 44,948 B. This note reads zenoh-pico's read line by line with its bytes, lists every
wz body of the drive part with the ledger it belongs to, names the one existing body that stays,
the bodies that go, the target bytes per entity, the steps, their risks, and how the steps sit
with the one-engine stages.

## 1. The reading

Every number below is read from the explain reports of main `e4e36427fe`, the commit the entity
image gate last judged (its receipt's reports of `pico-api-coop-nostd`, `pico-client-coop-nostd`
and `pico-peer-coop`), zenoh-pico at its pin `6a881c21dad1` (1.10.2) built by the same reference
build, GCC 13.3.0. A body's bytes are the bytes of its out-of-line symbol in the image, given to
parts and entities by the rules of `scripts/lib/entity_image_gate.py` (`SHAPE`: wz's engine
layer `wz-capi-coop` and runtime layer `wz-runtime-coop` are the drive part; zenoh-pico's
`src/transport`, `src/link` and `src/runtime` are). A line's bytes are the line table's address
ranges given to that line. File and line citations of wz are of `e4e36427fe`; this branch's base
`88695c4b12` moved `engine.rs` by 330 lines and `direct.rs` by 45, so a line cited here is the
line as measured, not as on the base.

The gate's drive part, wz against zenoh-pico, api / client / peer (bytes):

| entity | wz drive | zenoh-pico drive | one-drive's share (api) | held by other live rows (api) | held by no row (api) |
|---|---:|---:|---:|---:|---:|
| session | 35749 / 9555 / 15803 | 4015 / 1386 / 1548 | 2828 | 20014 | 12907 |
| link | 33994 / 12557 / 23495 | 20291 / 14666 / 17812 | 2816 | 19231 | 11947 |
| group | 17702 / 0 / 0 | 7169 / 157 / 157 | 169 | 15116 | 2417 |
| decl | 11714 / 5852 / 6185 | 231 / 0 / 0 | 0 | 1644 | 10070 |
| publisher | 8953 / 4781 / 5446 | 174 / 133 / 133 | 448 | 6821 | 1684 |
| interest | 5505 / 1958 / 2205 | 0 / 0 / 0 | 0 | 3490 | 2015 |
| scout | 2140 / 0 / 2136 | 25 / 21 / 25 | 0 | 1621 | 519 |
| query | 2950 / 0 / 0 | 1846 / 1144 / 1168 | 0 | 1943 | 1007 |
| advanced | 1234 / 0 / 0 | 408 / 0 / 0 | 0 | 797 | 437 |
| keyexpr | 749 / 639 / 642 | 0 / 0 / 0 | 0 | 0 | 749 |
| token | 579 / 0 / 0 | 0 / 0 / 0 | 0 | 0 | 579 |
| all entities | 131030 / 40253 / 62360 | 44948 / 24212 / 27548 | | | |

The other entities of the drive (subscriber, value, containers, language, abi, connectivity, admin,
system, codec) hold the other 9,761 B of the api's drive. The eleven entities above are the gate's parts-over cells:
121,269 B of wz against 34,159 B of zenoh-pico.

## 2. zenoh-pico's read

### 2.1 The path

zenoh-pico reads a unicast transport with one task, `_zp_unicast_read_task_fn`
(`vendor/zenoh-pico/src/transport/unicast/read.c` @ `_z_fut_fn_result_t _zp_unicast_read_task_fn(`), run by the executor. In client mode it
reads its one peer (`_z_unicast_client_read`) and processes what it read
(`_z_unicast_process_messages`), and a failed process returns
`_zp_unicast_failed_result` (`vendor/zenoh-pico/src/transport/unicast/lease.c` @ `_z_fut_fn_result_t _zp_unicast_failed_result(`), which is the life's whole answer to a loss. In peer mode
it waits once on every peer's socket (`_z_unicast_wait_peer_event`, which builds the
socket iterator and calls `_z_socket_wait_readable`), then walks the peer list once
(`_zp_unicast_process_peer_event`, inlined): each peer that has data is read through its flow
state (`_z_unicast_peer_read` and `_z_unicast_handle_remaining_data`, inlined: the stream's
length prefix and its partial reads), processed, and a peer whose process failed is
dropped from the list there, its departure told (`vendor/zenoh-pico/src/transport/unicast/read.c` @
`_z_interest_peer_disconnected(zs, &curr_peer->common);`). Nothing is kept for later: no
pass, no look, no ledger of what a peer owes. The lease (`_zp_unicast_lease_task_fn`, lease.c)
and the keep-alive are their own tasks that wake after their own time
(`_z_fut_fn_result_wake_up_after`).

The network message is handled inside the process: `_z_unicast_process_messages` decodes each
transport message and calls `_z_unicast_handle_transport_message`, which hands each network
message to `_z_handle_network_message` (`vendor/zenoh-pico/src/session/rx.c` @ `z_result_t _z_handle_network_message(`, the owner part,
not the drive).

### 2.2 The bodies, line by line

The bytes of each line of each body of the read path, api case (the client and the peer carry the
same lines; their whole sizes are in each heading). Lines of zenoh-pico's own headers inlined
into a body are summed per header under its table.

#### `_zp_unicast_read_task_fn`: 1627 / 252 / 1432 B (api / client / peer)

Lines of `vendor/zenoh-pico/src/transport/unicast/read.c` @ `_z_fut_fn_result_t _zp_unicast_read_task_fn(void *ztu_arg, _z_executor_t *executor)`:

| line | B (api) | text |
|---:|---:|---|
| 173 | 80 | `_z_socket_wait_iter_t iter = {` |
| 181 | 23 | `return _z_socket_wait_readable(&iter, Z_CONFIG_SOCKET_TIMEOUT);` |
| 187 | 10 | `if (extra_size < _Z_MSG_LEN_ENC_SIZE) {` |
| 188 | 7 | `peer->flow_state = _Z_FLOW_STATE_PENDING_SIZE;` |
| 189 | 21 | `peer->flow_curr_size = _z_zbuf_read(&ztu->_common._zbuf);` |
| 193 | 15 | `*to_read = _z_read_stream_size(&ztu->_common._zbuf);` |
| 194 | 5 | `if (_z_zbuf_len(&ztu->_common._zbuf) < *to_read) {` |
| 195 | 7 | `peer->flow_state = _Z_FLOW_STATE_PENDING_DATA;` |
| 196 | 7 | `peer->flow_curr_size = (uint16_t)*to_read;` |
| 197 | 52 | `peer->flow_buff = _z_zbuf_make(peer->flow_curr_size);` |
| 198 | 20 | `if (_z_zbuf_capacity(&peer->flow_buff) != peer->flow_curr_size) {` |
| 202 | 27 | `_z_zbuf_copy_bytes(&peer->flow_buff, &ztu->_common._zbuf);` |
| 212 | 17 | `switch (ztu->_common._link->_cap._flow) {` |
| 214 | 31 | `switch (peer->flow_state) {` |
| 216 | 7 | `peer->flow_state = _Z_FLOW_STATE_INACTIVE;` |
| 217 | 9 | `peer->flow_curr_size = 0;` |
| 218 | 12 | `_z_zbuf_clear(&peer->flow_buff);  // fall through` |
| 221 | 22 | `read_size = _z_link_socket_recv_zbuf(ztu->_common._link, &ztu->_common._zbuf, peer->_socket);` |
| 222 | 9 | `if (read_size == 0) {` |
| 225 | 10 | `} else if (read_size == SIZE_MAX) {` |
| 228 | 6 | `if (_z_zbuf_len(&ztu->_common._zbuf) < _Z_MSG_LEN_ENC_SIZE) {` |
| 234 | 11 | `*to_read = _z_read_stream_size(&ztu->_common._zbuf);` |
| 237 | 9 | `if (read_size < *to_read) {` |
| 238 | 7 | `peer->flow_state = _Z_FLOW_STATE_PENDING_DATA;` |
| 239 | 7 | `peer->flow_curr_size = (uint16_t)*to_read;` |
| 240 | 52 | `peer->flow_buff = _z_zbuf_make(peer->flow_curr_size);` |
| 241 | 28 | `if (_z_zbuf_capacity(&peer->flow_buff) != peer->flow_curr_size) {` |
| 250 | 18 | `read_size = _z_link_socket_recv_zbuf(ztu->_common._link, &ztu->_common._zbuf, peer->_socket);` |
| 251 | 9 | `if (read_size == 0) {` |
| 254 | 10 | `} else if (read_size == SIZE_MAX) {` |
| 257 | 21 | `peer->flow_curr_size += (uint16_t)(_z_zbuf_read(&ztu->_common._zbuf) << 8);` |
| 258 | 3 | `*to_read = peer->flow_curr_size;` |
| 259 | 13 | `if (_z_zbuf_len(&ztu->_common._zbuf) < *to_read) {` |
| 260 | 7 | `peer->flow_state = _Z_FLOW_STATE_PENDING_DATA;` |
| 261 | 52 | `peer->flow_buff = _z_zbuf_make(peer->flow_curr_size);` |
| 262 | 25 | `if (_z_zbuf_capacity(&peer->flow_buff) != peer->flow_curr_size) {` |
| 271 | 18 | `read_size = _z_link_socket_recv_zbuf(ztu->_common._link, &peer->flow_buff, peer->_socket);` |
| 272 | 9 | `if (read_size == 0) {` |
| 275 | 10 | `} else if (read_size == SIZE_MAX) {` |
| 278 | 7 | `*to_read = peer->flow_curr_size;` |
| 279 | 9 | `if (_z_zbuf_len(&peer->flow_buff) < *to_read) {` |
| 282 | 12 | `peer->flow_state = _Z_FLOW_STATE_READY;` |
| 289 | 18 | `*to_read = _z_link_socket_recv_zbuf(ztu->_common._link, &ztu->_common._zbuf, peer->_socket);` |
| 290 | 22 | `if (*to_read == SIZE_MAX) {` |
| 302 | 9 | `_z_transport_peer_unicast_slist_t *curr_list = ztu->_peers;` |
| 303 | 3 | `_z_transport_peer_unicast_slist_t *prev = NULL;` |
| 306 | 10 | `while (curr_list != NULL) {` |
| 309 | 9 | `if (curr_peer->_pending) {` |
| 310 | 7 | `curr_peer->_pending = false;` |
| 318 | 19 | `if (_z_unicast_process_messages(ztu, curr_peer, to_read) != _Z_RES_OK) {` |
| 324 | 13 | `} else if (curr_peer->flow_state != _Z_FLOW_STATE_READY) {` |
| 327 | 13 | `if (extra_data > 0) {` |
| 342 | 3 | `prev = curr_list;` |
| 345 | 3 | `curr_list = _z_transport_peer_unicast_slist_next(curr_list);` |
| 351 | 15 | `_z_connectivity_peer_event_data_t disconnected_peer = {0};` |
| 356 | 22 | `_z_connectivity_peer_event_data_copy_from_common(&disconnected_peer, &curr_peer->common);` |
| 358 | 11 | `_z_interest_peer_disconnected(zs, &curr_peer->common);` |
| 359 | 7 | `ztu->_peers = _z_transport_peer_unicast_slist_drop_element(ztu->_peers, prev_drop);` |
| 362 | 45 | `_z_connectivity_peer_disconnected(zs, &disconnected_peer, false, mtu, is_streamed, is_reliable);` |
| 363 | 8 | `_z_connectivity_peer_event_data_clear(&disconnected_peer);` |
| 365 | 7 | `curr_list = ztu->_peers;` |
| 366 | 3 | `prev = NULL;` |
| 379 | 20 | `_z_fut_fn_result_t _zp_unicast_read_task_fn(void *ztu_arg, _z_executor_t *executor) {` |
| 381 | 14 | `if (ztu->_common._state == _Z_TRANSPORT_STATE_CLOSED) {` |
| 383 | 9 | `} else if (ztu->_common._state == _Z_TRANSPORT_STATE_RECONNECTING) {` |
| 384 | 10 | `return _z_fut_fn_result_suspend();` |
| 387 | 9 | `z_whatami_t mode = _z_transport_common_get_session(&ztu->_common)->_mode;` |
| 388 | 9 | `if (mode == Z_WHATAMI_CLIENT) {` |
| 391 | 9 | `size_t to_read = 0;` |
| 393 | 24 | `if (!_z_unicast_client_read(ztu, curr_peer, &to_read)) {` |
| 401 | 24 | `if (_z_unicast_process_messages(ztu, curr_peer, to_read) != _Z_RES_OK) {` |
| 403 | 29 | `return _zp_unicast_failed_result(ztu, executor);` |
| 407 | 5 | `if (mode == Z_WHATAMI_PEER) {` |
| 409 | 14 | `if (!has_peers) {` |
| 413 | 8 | `if (read_res == _Z_NO_DATA_PROCESSED) {` |
| 421 | 11 | `if (read_res != _Z_RES_OK \|\| _zp_unicast_process_peer_event(ztu) != _Z_RES_OK) {` |
| 424 | 10 | `return _z_fut_fn_result_ready();` |
| 429 | 24 | `}` |

Inlined from headers: `include/zenoh-pico/transport/transport.h` 159, `include/zenoh-pico/runtime/executor.h` 130, `include/zenoh-pico/protocol/iobuf.h` 125, `include/zenoh-pico/session/weak_session.h` 3.

#### `_zp_unicast_read`: 226 / 226 / 226 B (api / client / peer)

Lines of `vendor/zenoh-pico/src/transport/unicast/read.c` @ `z_result_t _zp_unicast_read(_z_transport_unicast_t *ztu, bool single_read)`:

| line | B (api) | text |
|---:|---:|---|
| 117 | 17 | `z_result_t _zp_unicast_read(_z_transport_unicast_t *ztu, bool single_read) {` |
| 119 | 12 | `if (curr_peer == NULL) {` |
| 121 | 7 | `_Z_ERROR_RETURN(_Z_ERR_TRANSPORT_RX_FAILED);` |
| 124 | 5 | `if (single_read) {` |
| 126 | 20 | `_Z_RETURN_IF_ERR(_z_unicast_recv_t_msg(ztu, &t_msg));` |
| 127 | 37 | `_Z_CLEAN_RETURN_IF_ERR(_z_unicast_handle_transport_message(ztu, &t_msg, curr_peer), _z_t_msg_cle` |
| 128 | 8 | `_z_t_msg_clear(&t_msg);` |
| 130 | 12 | `_Z_RETURN_IF_ERR(_z_unicast_update_rx_buffer(ztu));` |
| 134 | 9 | `size_t to_read = 0;` |
| 136 | 22 | `if (_z_unicast_client_read(ztu, curr_peer, &to_read)) {` |
| 138 | 20 | `_Z_RETURN_IF_ERR(_z_unicast_process_messages(ztu, curr_peer, to_read))` |
| 140 | 5 | `return _Z_NO_DATA_PROCESSED;` |
| 143 | 10 | `return _Z_RES_OK;` |
| 144 | 22 | `}` |

Inlined from headers: `include/zenoh-pico/transport/transport.h` 12, `include/zenoh-pico/protocol/iobuf.h` 8.

#### `_z_unicast_client_read`: 264 / 264 / 264 B (api / client / peer)

Lines of `vendor/zenoh-pico/src/transport/unicast/read.c` @ `static bool _z_unicast_client_read(_z_transport_unicast_t *ztu, _z_transport_peer_unicast_`:

| line | B (api) | text |
|---:|---:|---|
| 82 | 17 | `static bool _z_unicast_client_read(_z_transport_unicast_t *ztu, _z_transport_peer_unicast_t *pee` |
| 83 | 19 | `switch (ztu->_common._link->_cap._flow) {` |
| 85 | 6 | `if (_z_zbuf_len(&ztu->_common._zbuf) < _Z_MSG_LEN_ENC_SIZE) {` |
| 86 | 14 | `_z_link_socket_recv_zbuf(ztu->_common._link, &ztu->_common._zbuf, peer->_socket);` |
| 87 | 18 | `if (_z_zbuf_len(&ztu->_common._zbuf) < _Z_MSG_LEN_ENC_SIZE) {` |
| 89 | 2 | `return false;` |
| 93 | 12 | `*to_read = _z_read_stream_size(&ztu->_common._zbuf);` |
| 95 | 5 | `if (_z_zbuf_len(&ztu->_common._zbuf) < *to_read) {` |
| 96 | 20 | `_z_link_socket_recv_zbuf(ztu->_common._link, &ztu->_common._zbuf, peer->_socket);` |
| 97 | 10 | `if (_z_zbuf_len(&ztu->_common._zbuf) < *to_read) {` |
| 98 | 8 | `_z_zbuf_set_rpos(&ztu->_common._zbuf, _z_zbuf_get_rpos(&ztu->_common._zbuf) - _Z_MSG_LEN_ENC_SIZ` |
| 99 | 13 | `_z_zbuf_compact(&ztu->_common._zbuf);` |
| 105 | 12 | `_z_zbuf_compact(&ztu->_common._zbuf);` |
| 106 | 24 | `*to_read = _z_link_socket_recv_zbuf(ztu->_common._link, &ztu->_common._zbuf, peer->_socket);` |
| 107 | 7 | `if (*to_read == SIZE_MAX) {` |
| 115 | 38 | `}` |

Inlined from headers: `include/zenoh-pico/protocol/iobuf.h` 39.

#### `_z_unicast_process_messages`: 281 / 281 / 281 B (api / client / peer)

Lines of `vendor/zenoh-pico/src/transport/unicast/read.c` @ `static z_result_t _z_unicast_process_messages(_z_transport_unicast_t *ztu, _z_transport_pe`:

| line | B (api) | text |
|---:|---:|---|
| 41 | 24 | `size_t to_read) {` |
| 44 | 13 | `if (peer->flow_state == _Z_FLOW_STATE_READY) {` |
| 45 | 59 | `zbuf = _z_zbuf_view(&peer->flow_buff, to_read);` |
| 47 | 42 | `zbuf = _z_zbuf_view(&ztu->_common._zbuf, to_read);` |
| 50 | 4 | `peer->common._received = true;` |
| 51 | 38 | `while (_z_zbuf_len(&zbuf) > 0) {` |
| 54 | 11 | `z_result_t ret = _z_transport_message_decode(&t_msg, &zbuf);` |
| 56 | 4 | `if (ret != _Z_RES_OK) {` |
| 60 | 14 | `ret = _z_unicast_handle_transport_message(ztu, &t_msg, peer);` |
| 61 | 4 | `if (ret != _Z_RES_OK) {` |
| 69 | 9 | `if (peer->flow_state == _Z_FLOW_STATE_READY) {` |
| 70 | 7 | `_z_zbuf_set_rpos(&peer->flow_buff, _z_zbuf_get_rpos(&peer->flow_buff) + to_read);` |
| 72 | 5 | `_z_zbuf_set_rpos(&ztu->_common._zbuf, _z_zbuf_get_rpos(&ztu->_common._zbuf) + to_read);` |
| 75 | 12 | `if (_z_unicast_update_rx_buffer(ztu) != _Z_RES_OK) {` |
| 77 | 14 | `_Z_ERROR_RETURN(_Z_ERR_SYSTEM_OUT_OF_MEMORY);` |
| 80 | 19 | `}` |

Inlined from headers: `include/zenoh-pico/protocol/iobuf.h` 2.

#### `_z_unicast_recv_t_msg`: 340 / 340 / 340 B (api / client / peer)

Lines of `vendor/zenoh-pico/src/transport/unicast/rx.c` @ `z_result_t _z_unicast_recv_t_msg(_z_transport_unicast_t *ztu, _z_transport_message_t *t_ms`:

| line | B (api) | text |
|---:|---:|---|
| 32 | 20 | `z_result_t _z_unicast_recv_t_msg(_z_transport_unicast_t *ztu, _z_transport_message_t *t_msg) {` |
| 38 | 17 | `switch (ztu->_common._link->_cap._flow) {` |
| 41 | 10 | `if (_z_zbuf_len(&ztu->_common._zbuf) < _Z_MSG_LEN_ENC_SIZE) {` |
| 42 | 10 | `_z_link_recv_zbuf(ztu->_common._link, &ztu->_common._zbuf, NULL);` |
| 43 | 10 | `if (_z_zbuf_len(&ztu->_common._zbuf) < _Z_MSG_LEN_ENC_SIZE) {` |
| 44 | 8 | `_z_zbuf_compact(&ztu->_common._zbuf);` |
| 51 | 11 | `to_read = _z_read_stream_size(&ztu->_common._zbuf);` |
| 53 | 9 | `if (_z_zbuf_len(&ztu->_common._zbuf) < to_read) {` |
| 54 | 14 | `_z_link_recv_zbuf(ztu->_common._link, &ztu->_common._zbuf, NULL);` |
| 55 | 9 | `if (_z_zbuf_len(&ztu->_common._zbuf) < to_read) {` |
| 56 | 8 | `_z_zbuf_set_rpos(&ztu->_common._zbuf,` |
| 58 | 10 | `_z_zbuf_compact(&ztu->_common._zbuf);` |
| 60 | 12 | `ret = _Z_ERR_TRANSPORT_NOT_ENOUGH_BYTES;` |
| 67 | 12 | `_z_zbuf_compact(&ztu->_common._zbuf);` |
| 68 | 17 | `to_read = _z_link_recv_zbuf(ztu->_common._link, &ztu->_common._zbuf, NULL);` |
| 69 | 6 | `if (to_read == SIZE_MAX) {` |
| 71 | 5 | `ret = _Z_ERR_TRANSPORT_RX_FAILED;` |
| 83 | 17 | `_z_zbuf_t zbuf = _z_zbuf_view(&ztu->_common._zbuf, to_read);` |
| 84 | 11 | `ret = _z_transport_message_decode(t_msg, &zbuf);` |
| 86 | 4 | `if (ret == _Z_RES_OK) {` |
| 88 | 5 | `peer->common._received = true;` |
| 91 | 8 | `_z_zbuf_set_rpos(&ztu->_common._zbuf, _z_zbuf_get_rpos(&ztu->_common._zbuf) + _z_zbuf_get_rpos(&` |
| 94 | 4 | `_z_zbuf_set_rpos(&ztu->_common._zbuf, _z_zbuf_get_rpos(&ztu->_common._zbuf) + to_read);` |
| 97 | 8 | `return ret;` |
| 98 | 25 | `}` |

Inlined from headers: `include/zenoh-pico/protocol/iobuf.h` 55, `include/zenoh-pico/transport/transport.h` 15.

#### `_z_unicast_update_rx_buffer`: 136 / 136 / 136 B (api / client / peer)

Lines of `vendor/zenoh-pico/src/transport/unicast/rx.c` @ `z_result_t _z_unicast_update_rx_buffer(_z_transport_unicast_t *ztu)`:

| line | B (api) | text |
|---:|---:|---|
| 327 | 11 | `z_result_t _z_unicast_update_rx_buffer(_z_transport_unicast_t *ztu) {` |
| 329 | 6 | `if (_z_zbuf_get_ref_count(&ztu->_common._zbuf) != 1) {` |
| 332 | 14 | `_z_zbuf_t new_zbuf = _z_zbuf_make(buff_capacity);` |
| 333 | 7 | `if (_z_zbuf_capacity(&new_zbuf) != buff_capacity) {` |
| 334 | 7 | `_Z_ERROR_RETURN(_Z_ERR_SYSTEM_OUT_OF_MEMORY);` |
| 338 | 14 | `if (leftovers > 0) {` |
| 339 | 11 | `_z_zbuf_copy_bytes(&new_zbuf, &ztu->_common._zbuf);` |
| 342 | 8 | `_z_zbuf_clear(&ztu->_common._zbuf);` |
| 343 | 31 | `ztu->_common._zbuf = new_zbuf;` |
| 345 | 2 | `return _Z_RES_OK;` |
| 346 | 12 | `}` |

Inlined from headers: `include/zenoh-pico/collections/arc_slice.h` 9, `include/zenoh-pico/protocol/iobuf.h` 4.

#### `_z_link_recv_t_msg`: 246 / 246 / 246 B (api / client / peer)

Lines of `vendor/zenoh-pico/src/transport/common/rx.c` @ `z_result_t _z_link_recv_t_msg(_z_transport_message_t *t_msg, const _z_link_t *zl, _z_sys_n`:

| line | B (api) | text |
|---:|---:|---|
| 74 | 35 | `z_clock_t recv_deadline) {` |
| 76 | 18 | `_z_zbuf_t zbf = _z_zbuf_make(Z_BATCH_UNICAST_SIZE);` |
| 80 | 5 | `while (ret == Z_ETIMEDOUT) {` |
| 81 | 9 | `switch (zl->_cap._flow) {` |
| 83 | 14 | `ret = _z_link_recv_t_msg_cap_flow_stream(zl, &zbf, socket);` |
| 86 | 14 | `ret = _z_link_recv_t_msg_cap_flow_datagram(zl, &zbf, socket);` |
| 87 | 2 | `break;` |
| 93 | 4 | `if (ret == Z_ETIMEDOUT) {` |
| 94 | 15 | `z_clock_t now = z_clock_now();` |
| 95 | 23 | `if (zp_clock_elapsed_ms_since(&recv_deadline, &now) == 0) {` |
| 96 | 16 | `ret = _Z_ERR_TRANSPORT_RX_DURATION_EXPIRED;` |
| 101 | 4 | `if (ret == _Z_RES_OK) {` |
| 103 | 16 | `ret = _z_transport_message_decode(&l_t_msg, &zbf);` |
| 104 | 4 | `if (ret == _Z_RES_OK) {` |
| 105 | 22 | `_z_t_msg_copy(t_msg, &l_t_msg);` |
| 110 | 12 | `_z_zbuf_clear(&zbf);` |
| 113 | 24 | `}` |

Inlined from headers: `include/zenoh-pico/protocol/iobuf.h` 9.

#### `_zp_unicast_failed_result`: 469 / 220 / 220 B (api / client / peer)

Lines of `vendor/zenoh-pico/src/transport/unicast/lease.c` @ `_z_fut_fn_result_t _zp_unicast_failed_result(_z_transport_unicast_t *ztu, _z_executor_t *e`:

| line | B (api) | text |
|---:|---:|---|
| 75 | 26 | `_z_fut_fn_result_t _zp_unicast_failed_result(_z_transport_unicast_t *ztu, _z_executor_t *executo` |
| 78 | 12 | `_z_liveliness_subscription_undeclare_all(zs);` |
| 81 | 25 | `_z_connectivity_peer_event_data_t disconnected_peer = {0};` |
| 87 | 16 | `if (!_z_transport_peer_unicast_slist_is_empty(ztu->_peers)) {` |
| 90 | 22 | `_z_connectivity_peer_event_data_copy_from_common(&disconnected_peer, &curr_peer->common);` |
| 95 | 42 | `_z_connectivity_peer_disconnected(zs, &disconnected_peer, false, mtu, is_streamed, is_reliable);` |
| 96 | 8 | `_z_connectivity_peer_event_data_clear(&disconnected_peer);` |
| 99 | 13 | `_z_unicast_transport_close(ztu, _Z_CLOSE_EXPIRED);` |
| 105 | 18 | `_z_transport_clear(&zs->_tp);` |
| 109 | 10 | `ztu->_common._state = _Z_TRANSPORT_STATE_RECONNECTING;` |
| 110 | 9 | `ztu->_common._session = weak_session_clone;` |
| 112 | 5 | `f._fut_arg = &ztu->_common;` |
| 113 | 10 | `f._fut_fn = _z_client_reopen_task_fn;` |
| 115 | 26 | `if (_z_fut_handle_is_null(_z_executor_spawn(executor, &f))) {` |
| 117 | 10 | `ztu->_common._state = _Z_TRANSPORT_STATE_CLOSED;` |
| 119 | 5 | `return _z_fut_fn_result_ready();` |
| 126 | 25 | `}` |

Inlined from headers: `include/zenoh-pico/transport/transport.h` 92, `include/zenoh-pico/session/weak_session.h` 55, `include/zenoh-pico/session/utils.h` 21, `include/zenoh-pico/runtime/executor.h` 19.

#### `_zp_unicast_lease_task_fn`: 673 / 237 / 484 B (api / client / peer)

Lines of `vendor/zenoh-pico/src/transport/unicast/lease.c` @ `_z_fut_fn_result_t _zp_unicast_lease_task_fn(void *ztu_arg, _z_executor_t *executor)`:

| line | B (api) | text |
|---:|---:|---|
| 38 | 14 | `if (dropped_peers == NULL \|\| *dropped_peers == NULL) {` |
| 51 | 5 | `while (it != NULL) {` |
| 54 | 11 | `_z_interest_peer_disconnected(zs, &peer->common);` |
| 56 | 43 | `_z_connectivity_peer_event_data_t disconnected_peer = {0};` |
| 57 | 16 | `_z_connectivity_peer_event_data_alias_from_common(&disconnected_peer, &peer->common);` |
| 58 | 40 | `_z_connectivity_peer_disconnected(zs, &disconnected_peer, false, mtu, is_streamed, is_reliable);` |
| 128 | 20 | `_z_fut_fn_result_t _zp_unicast_lease_task_fn(void *ztu_arg, _z_executor_t *executor) {` |
| 130 | 10 | `if (ztu->_common._state == _Z_TRANSPORT_STATE_CLOSED) {` |
| 132 | 9 | `} else if (ztu->_common._state == _Z_TRANSPORT_STATE_RECONNECTING) {` |
| 133 | 10 | `return _z_fut_fn_result_suspend();` |
| 136 | 9 | `z_whatami_t mode = _z_transport_common_get_session(&ztu->_common)->_mode;` |
| 138 | 5 | `if (mode == Z_WHATAMI_CLIENT) {` |
| 141 | 12 | `if (curr_peer->common._received) {` |
| 143 | 4 | `curr_peer->common._received = false;` |
| 144 | 7 | `return _z_fut_fn_result_wake_up_after((unsigned long)ztu->_common._lease);` |
| 148 | 16 | `return _zp_unicast_failed_result(ztu, executor);` |
| 153 | 9 | `if (mode == Z_WHATAMI_PEER) {` |
| 154 | 9 | `_z_transport_peer_unicast_slist_t *dropped_peers = _z_transport_peer_unicast_slist_new();` |
| 156 | 7 | `ztu->_peers = _z_transport_peer_unicast_slist_extract_all_filter(ztu->_peers, &dropped_peers,` |
| 159 | 14 | `while (curr_list != NULL) {` |
| 161 | 4 | `curr_peer->common._received = false;` |
| 166 | 7 | `return _z_fut_fn_result_wake_up_after((unsigned long)ztu->_common._lease);` |
| 170 | 28 | `}` |

Inlined from headers: `include/zenoh-pico/transport/transport.h` 192, `include/zenoh-pico/runtime/executor.h` 169, `include/zenoh-pico/session/weak_session.h` 3.

#### `_zp_unicast_keep_alive_task_fn`: 464 / 253 / 456 B (api / client / peer)

Lines of `vendor/zenoh-pico/src/transport/unicast/lease.c` @ `_z_fut_fn_result_t _zp_unicast_keep_alive_task_fn(void *ztu_arg, _z_executor_t *executor)`:

| line | B (api) | text |
|---:|---:|---|
| 172 | 16 | `_z_fut_fn_result_t _zp_unicast_keep_alive_task_fn(void *ztu_arg, _z_executor_t *executor) {` |
| 174 | 10 | `if (ztu->_common._state == _Z_TRANSPORT_STATE_CLOSED) {` |
| 176 | 9 | `} else if (ztu->_common._state == _Z_TRANSPORT_STATE_RECONNECTING) {` |
| 177 | 10 | `return _z_fut_fn_result_suspend();` |
| 180 | 9 | `z_whatami_t mode = _z_transport_common_get_session(&ztu->_common)->_mode;` |
| 181 | 5 | `if (mode == Z_WHATAMI_CLIENT) {` |
| 183 | 16 | `if (!ztu->_common._transmitted) {` |
| 184 | 21 | `if (_zp_unicast_send_keep_alive(ztu) < 0) {` |
| 187 | 16 | `return _zp_unicast_failed_result(ztu, executor);` |
| 190 | 7 | `ztu->_common._transmitted = false;` |
| 191 | 26 | `return _z_fut_fn_result_wake_up_after((unsigned long)ztu->_common._lease / Z_TRANSPORT_LEASE_EXP` |
| 195 | 9 | `if (mode == Z_WHATAMI_PEER) {` |
| 196 | 11 | `if (!ztu->_common._transmitted) {` |
| 199 | 13 | `_z_transport_message_t t_msg = _z_t_msg_make_keep_alive();` |
| 201 | 12 | `if (!_z_transport_peer_unicast_slist_is_empty(ztu->_peers)) {` |
| 202 | 11 | `if (_z_transport_tx_send_t_msg(&ztu->_common, &t_msg, ztu->_peers) != _Z_RES_OK) {` |
| 209 | 7 | `ztu->_common._transmitted = false;` |
| 210 | 26 | `return _z_fut_fn_result_wake_up_after((unsigned long)ztu->_common._lease / Z_TRANSPORT_LEASE_EXP` |
| 214 | 24 | `}` |

Inlined from headers: `include/zenoh-pico/runtime/executor.h` 170, `include/zenoh-pico/transport/transport.h` 36.

### 2.3 zenoh-pico's drive part by entity

The bodies of each entity's drive part, api bytes as the gate gives them to the entity (a body
whose lines the gate gives to two entities is counted in each by its lines), with the entity's
api / client / peer totals:

- session (4015 / 1386 / 1548): `_z_executor_spin` 511, `_z_background_executor_inner_run_forever` 292, `_z_background_executor_inner_spawn` 254, `_z_background_executor_inner_cancel_fut` 228, `_z_background_executor_inner_suspend_and_lock` 197, `_z_background_executor_inner_resume` 190, `_z_executor_spawn` 184, `_zp_unicast_keep_alive_task_fn` 170, and 28 more bodies of 1989 B.
- link (20291 / 14666 / 17812): `_zp_unicast_read_task_fn` 1499, `_z_transport_tx_send_n_msg` 1328, `_z_transport_peer_unicast_add` 923, `_z_new_transport` 845, `_zp_unicast_accept_task_fn` 757, `_zp_unicast_lease_task_fn` 670, `_z_udp_unicast_open` 590, `_z_unicast_transport_create` 571, and 130 more bodies of 13108 B.
- group (7169 / 157 / 157): `_z_listen_udp_multicast` 1386, `_zp_multicast_lease_task_fn` 609, `_z_multicast_transport_create` 540, `_z_open_udp_multicast` 538, `_z_multicast_open_peer` 409, `_zp_multicast_keep_alive_task_fn` 348, `_z_new_link_udp_multicast` 333, `_z_read_udp_multicast` 297, and 35 more bodies of 2709 B.
- decl (231 / 0 / 0): `z_declare_transport_events_listener` 121, `z_declare_link_events_listener` 110.
- publisher (174 / 133 / 133): `_z_f_link_write_udp_unicast` 52, `_z_f_link_write_tcp` 27, `_z_f_link_write_all_udp_multicast` 18, `_z_f_link_write_all_udp_unicast` 18, `_z_f_link_write_udp_multicast` 18, `_z_udp_unicast_write` 15, `_z_f_link_write_all_tcp` 11, `_z_tcp_write` 10, and 1 more bodies of 5 B.
- interest: none (0 / 0 / 0).
- scout (25 / 21 / 25): `_z_s_msg_copy_hello` 21, `_z_scout_process_hello` 4.
- query (1846 / 1144 / 1168): `_z_socket_get_endpoints` 442, `_z_executor_get_next_fut` 395, `__get_ip_from_iface` 275, `_z_background_executor_inner_get_fut_status` 248, `_z_executor_get_status` 172, `_z_transport_get_peers_count` 126, `_z_pending_query_process_timeout_task_fn` 54, `_z_executor_get_fut_status` 38, and 7 more bodies of 96 B.
- advanced (408 / 0 / 0): `_ze_advanced_subscriber_periodic_query_handler` 263, `_ze_advanced_publisher_heartbeat_handler` 89, `ze_declare_advanced_publisher` 26, `__unsafe_ze_advanced_subscriber_spawn_periodic_query` 20, `_ze_advanced_subscriber_sequenced_state_clear` 5, `_ze_advanced_publisher_state_clear` 5.
- keyexpr: none (0 / 0 / 0).
- token: none (0 / 0 / 0).

So zenoh-pico's read of a peer is one task body of 1,627 / 252 / 1,432 B with the read path's
eight bodies beside it: `_zp_unicast_read` 226, `_z_unicast_client_read` 264,
`_z_unicast_process_messages` 281, `_z_unicast_recv_t_msg` 340,
`_z_unicast_handle_transport_message` 191, `_z_unicast_update_rx_buffer` 136,
`_z_link_recv_t_msg` 246 and `_z_socket_wait_readable` 340 (the same in the three cases), 3,651 /
2,276 / 3,456 B in all. Its life answers a loss in `_zp_unicast_failed_result` (469 / 220 / 220)
and its time in the lease and keep-alive tasks (673 / 237 / 484 and 464 / 253 / 456). There is no
other body of the read.

## 3. wz's drive

### 3.1 The read today

Bytes in this section are of a symbol whole (every layer's lines inlined into it), as the
explain report gives them; 3.2 and 3.3 give the drive part's alone.

`Session::pump` is the read: the read task's run, a program's read and the open's read call it.
It has three forms by cfg, set in `crates/wz-capi-coop/build.rs`:

- `wz_one_face_read` (direct.rs:9787), a session that takes no face past its dial role's, with no
  other reader leading and no driver (the client image): one wait on that face's entry and the
  session's own (`one_face_wait`, direct.rs:9833), the face's turn (`one_face_turn`,
  direct.rs:9799, which calls `row_turn`), the session's books (`pass_books`, direct.rs:10607:
  the ledger's arm `serve_ledger` and the jobs due), and the periodic jobs due. 1,501 B in the
  client image, of which `one_face_wait` 192, `net.rs poll_on` 165, `one_face_turn` 62,
  `pass_books` 52, the wait's rows (`WaitRows` `put` 60, `clear` 45, `of` 32, `rows` 24).
  This is the body zenoh-pico's `_zp_unicast_read_task_fn` is: one wait, one walk, the time.
- the multi-row form (direct.rs:9732, `not(any(wz_leaders, wz_one_face_read))`, the api and the
  peer images): the pass's wait (`pump_wait`, direct.rs:9932, which calls `seat_wait`,
  direct.rs:10828), the rows' turns (`turn_rows` 10066, `walk_rows` 10152, `mark_found` 10456,
  `pass_reading` 10795), the pass's end (`end_pass` 10281) and the session's own turn
  (`session_came` 10322 into `session_turn` 10352). 1,715 B in the api, of which the lines of
  that form are `pump_wait` 234, `walk_rows` 179, `turn_rows` 85, `pass_reading` 73, `pump` 72,
  `rest_groups_on_their_input` 72, `mark_found` 66, `settle_timers` 55, `end_pass` 34,
  `session_came` 10.
- `wz_leaders` (`concurrent-reads` without the one lock: the shipped DLL): reads from several
  threads lead and follow each other on the reader's seat (`lead_read`, direct.rs:8447, and
  `src/engine/leader_seat.rs`, 438 lines). None of the three measured images carries it.

Beside the pump, the rows' life and the session's own work are three ledgers:

- the **turn**: `row_turn` (direct.rs:12105) steps a row (`walk`, direct.rs:12933, then
  `walk_read` 12841, `RowRx`'s `serve` and `take_held`, `StreamFlow::receive`, the core's
  dispatch) and then decides whether to look: it looks when the step moved, when the life's
  time came, when the face's end is over, when a placing is left or when the dial role's open is
  owed. `session_turn` (direct.rs:10352) is the session's own turn in the multi-row form: accept
  (`accept_links` 284 B of its lines, `take_link` 304, `LinkSupervisor::accept_at` 320), the
  periodic jobs (`take_next_due` 437, `rearm` 180, `run_due_tickers` 155) and the standing-by
  wake. The group's turn is its own (`group_turn`, `step_group` direct.rs:11741, `group_step`).
- the **look**: `Session::look` (direct.rs:12231) takes the session's lock, chooses the life's
  input (`look_input`), calls the carry (`SessionState::look`, `wz-session-core/src/link_life.rs:2224`
  for the face's life machine), reads the place after it, arms the life's next due, tells the faces
  and hands out what a loss ended. 4,968 B whole in the api, its own lines 803, the face's read
  (`read_node` 250, `dial_face` 266, `place_for` 131) and the face table's access the rest. The
  group's life is a second look (`group_life`, direct.rs:11142, 5,793 B whole in the api:
  `move_group_life` 517, `with_life` 422, group.rs:2946).
- the **walk and wait**: the multi-row form gathers every face's entry into the pass's wait
  (`seat_wait` 3,735 B whole in the api: its own lines 622, `Timing::dues` 291, `face_waits` 211,
  `gather` 202, `WaitRows::put` 180), finishes it (`finish_wait`), waits idle
  (`IdleWait::wait`), and puts the session's own entries (`LinkSupervisor::put_session_waits`);
  the dues are read by `Timing::dues` (engine.rs:13685) and `left_dues` (engine.rs:13649) over
  every row, and walked by `walk_dues`.

The client image already reads in the one-face form, which is why its read-turn holds little:
`row_turn` 746, `Session::look` 1,105, `pump` 1,501 whole. The api and the peer pay the
multi-row form, the seat, `session_turn`, the group's second turn and look.

### 3.2 The drive part by ledger

Every body of the api's drive part of 64 B or more, given a ledger by its name (the rules: `read`
the read path that stays; `turn`, `look`, `wait/walk`, `due` the ledgers; `life` a link's or a
group's life: open, dial, accept, close, join; `open/close` the session's; `entity` an entity's
own work done in the engine), and what live rows of the register already delete:

| ledger | bodies | api B | deleted by other live rows | deleted by one-drive | by no row |
|---|---:|---:|---:|---:|---:|
| look | 5 | 14398 | 10293 | 4105 | 0 |
| open/close | 21 | 9482 | 5857 | 0 | 3625 |
| entity | 161 | 50744 | 21698 | 0 | 29046 |
| wait/walk | 10 | 5819 | 4121 | 1486 | 212 |
| turn | 8 | 7711 | 5282 | 0 | 2429 |
| life | 65 | 29105 | 21581 | 0 | 7524 |
| read | 9 | 6619 | 3726 | 95 | 2798 |
| due | 4 | 1470 | 534 | 485 | 451 |

283 bodies of 64 B or more hold 125,348 B; 229 smaller bodies hold the other 5,682 B, none over 63.
The ledgers (turn, look, wait/walk, due) are 29,398 B of the api's drive: the structural cause the
brief names is real, and it is a quarter of the gap. The two larger shares are the entities' own
work done in the engine (50,744 B: declarations 9,454 B with no row, `issue_order` 4,353 B with no
row) and the links' and groups' life (29,105 B, 21,581 B of it under ONE-link 5,672, G0-o 5,503,
OL-8b 2,829, PF-4 2,795 and thirteen more rows). Of the ledgers, the live rows already take 20,230 B (ONE-link: `seat_wait`,
`SessionState::look`; RD-1: `session_turn`, `walk_dues`, `left_dues`; ONE-group: `group_life`;
G0-f: `step_group`, `group_step`; G0-s2: `group_turn`; ONE-interest: `Telling::read_row`; OL-8f: `tell_faces`; WP-4: `wait_links_room`; WP-7:
`poll_on`); one-drive
takes 6,076 B of them that no row names; `row_turn` (936) stays as the one turn of a row, and `lookup_turn`,
`close_turn`, `walk_turn`, `walk_column`, `start_ticker` and `stop_ticker` are work a name
classed as a ledger: the dial role's node lookup (`lookup-walk`), a link's close, the advanced
subscriber's column, and the program's periodic-job doors (`ticker`), which stay with their
entities.

### 3.3 Every body of the drive part, api 64 B or more

`defined at` is the body's `fn` at `e4e36427fe` (`capi-coop/` is `crates/wz-capi-coop/src/`,
`runtime-coop/` `crates/wz-runtime-coop/src/`, `session-core/` `crates/wz-session-core/src/`); the
bytes are of the drive part in each case; `row` is the live row whose `deletes` name the body
(the register's matching: the name's parts end the body's path), `one-drive` this lane's row, `none`
no row.

| # | body | defined at (e4e36427fe) | api / client / peer | entity (api) | ledger | existing body doing the same work | row |
|---:|---|---|---:|---|---|---|---|
| 1 | `<engine::Session>::group_life` | capi-coop/engine/direct.rs:11142 | 5222 / 0 / 0 | group 5201, decl 21 | look | `Session::look` / `SessionState::look` (a face's life) | ONE-group |
| 2 | `<engine::Session>::assemble` | capi-coop/engine.rs:15283 | 4488 / 2342 / 3186 | session 4228, link 204 | open/close | - | ONE-session |
| 3 | `<engine::Session>::issue_order` | capi-coop/engine.rs:20461 | 4353 / 0 / 0 | session 4047, group 184 | entity | - | none |
| 4 | `<engine::Session>::look` | capi-coop/engine/direct.rs:12231 | 4105 / 878 / 3049 | session 2327, link 1778 | look | the event read at the step (`row_turn` after `walk`) and the carry `SessionState::look` (link_life.rs:2224) | one-drive |
| 5 | `<engine::Session>::seat_wait` | capi-coop/engine/direct.rs:10828 | 3421 / 0 / 1947 | session 1791, link 1490 | wait/walk | `Session::pump` one-face form: `one_face_wait` (direct.rs:9833) | ONE-link |
| 6 | `<engine::Session>::session_turn` | capi-coop/engine/direct.rs:10352 | 3397 / 0 / 2234 | session 2065, link 1332 | turn | `pass_books` (direct.rs:10607), the session's own entry of the one-face form | RD-1 |
| 7 | `<engine::Session>::declare_row` | capi-coop/engine.rs:19705 | 3106 / 2301 / 2219 | decl 3064, interest 42 | entity | - | none |
| 8 | `<engine::Session>::settle_groups` | capi-coop/engine/direct.rs:8277 | 2933 / 0 / 0 | group 2933 | life | `Session::open_links` (direct.rs:8156), a face's open | G0-o |
| 9 | `<core::session_state::SessionState as engine::told::Telling>::read_row` | capi-coop/engine/told.rs:364 | 2574 / 0 / 0 | link 2224, group 343 | look | - | ONE-interest |
| 10 | `wz_capi_pico::session::batch_door` | wz-capi-pico/src/session.rs:7391 | 2221 / 1296 / 1251 | session 1459, link 744 | entity | - | ONE-put |
| 11 | `<core::session_state::SessionState>::look` | session-core/link_life.rs:2224 | 2129 / 902 / 1253 | session 1673, link 286 | look | kept: the carry, zenoh-pico `_zp_unicast_failed_result` | ONE-link |
| 12 | `<engine::Session>::put_on_faces` | capi-coop/engine/push/put.rs:2882 | 2002 / 0 / 0 | publisher 1937, interest 58 | entity | - | OL-3a |
| 13 | `<core::session_state::SessionState as engine::group::GroupFaces>::join_group` | capi-coop/engine/group.rs:2203 | 1972 / 0 / 0 | group 1933, containers 39 | life | - | G0-o |
| 14 | `<engine::Session>::put_on_links` | capi-coop/engine/push/put.rs:1273 | 1931 / 539 / 971 | publisher 1931 | entity | - | OL-3a, WP-4 |
| 15 | `<rc::stream_link::StreamFlow>::receive` | runtime-coop/stream_link.rs:3251 | 1930 / 1475 / 1799 | link 1930 | read | - | ONE-link |
| 16 | `<engine::Session>::send_by_passes` | capi-coop/engine.rs:19266 | 1755 / 0 / 0 | session 1383, link 336 | entity | - | WP-4 |
| 17 | `<engine::Session>::place_link_session` | capi-coop/engine/direct.rs:14150 | 1668 / 1170 / 1569 | link 1631, containers 37 | life | - | OL-8b |
| 18 | `<engine::Session>::call_pinned` | capi-coop/engine/pinned.rs:288 | 1661 / 167 / 167 | session 1419, query 242 | entity | - | ONE-put |
| 19 | `<engine::Session>::decide_put` | capi-coop/engine/push/deciding.rs:102 | 1542 / 1184 / 1340 | publisher 1542 | entity | - | OL-3a |
| 20 | `<engine::Session>::pump` | capi-coop/engine/direct.rs:9732 | 1455 / 1030 / 657 | session 1337, link 118 | read | - | ONE-link |
| 21 | `<core::session_state::SessionState as engine::LinkPlan>::open_ports` | capi-coop/engine.rs:11761 | 1412 / 0 / 1408 | link 1241, value 171 | life | - | PF-4 |
| 22 | `<rc::ip_stack::IpLinks as rc::session_drive::SessionLinks>::begin_initiator_for` | runtime-coop/ip_stack.rs:1103 | 1398 / 1506 / 1419 | link 1398 | life | - | ONE-link |
| 23 | `core::network_message::pull::lend_view` | session-core/network_message/pull.rs:178 | 1333 / 335 / 445 | subscriber 1160, session 127 | read | - | none |
| 24 | `<engine::Session>::open_links` | capi-coop/engine/direct.rs:8156 | 1283 / 493 / 845 | link 1283 | life | - | ONE-link |
| 25 | `<engine::Session>::step_group` | capi-coop/engine/direct.rs:11741 | 1246 / 0 / 0 | group 1246 | turn | `Session::walk` (direct.rs:12933), the row's step | G0-f |
| 26 | `<engine::direct::DirectSink>::declare` | capi-coop/engine/direct.rs:2174 | 1074 / 0 / 0 | decl 1074 | entity | - | none |
| 27 | `<engine::Session>::close` | capi-coop/engine.rs:24665 | 976 / 400 / 397 | session 976 | open/close | - | ONE-session |
| 28 | `<engine::group::LendTx>::new::call` | closure in engine/group.rs | 962 / 0 / 0 | group 649, decl 188 | entity | - | none |
| 29 | `<engine::Session>::row_turn` | capi-coop/engine/direct.rs:12105 | 936 / 609 / 848 | session 673, link 256 | turn | - | none |
| 30 | `<engine::group::GroupNotes>::answer_owed` | capi-coop/engine/group.rs:4590 | 903 / 0 / 0 | interest 755, group 148 | life | - | G0-L2 |
| 31 | `<core::peer_row::PeerRow as engine::direct::SessionRowOwn>::lookup_turn` | capi-coop/engine/direct.rs:6183 | 896 / 0 / 896 | session 845, scout 51 | turn | - | none |
| 32 | `<engine::Session>::engine_of` | capi-coop/engine.rs:16180 | 862 / 394 / 279 | session 848, containers 14 | life | - | OL-8b, ONE-link |
| 33 | `<engine::Session>::retire_gets_by` | capi-coop/engine.rs:19538 | 854 / 0 / 0 | session 854 | entity | - | ONE-query |
| 34 | `<engine::Session>::undeclare_row_as` | capi-coop/engine.rs:20066 | 827 / 359 / 374 | decl 827 | entity | - | none |
| 35 | `<engine::Session>::begin_handshake` | capi-coop/engine/direct.rs:13931 | 790 / 0 / 645 | subscriber 790 | life | - | ONE-link |
| 36 | `engine::group::tell_group` | capi-coop/engine/group.rs:5300 | 754 / 0 / 0 | group 754 | life | - | G0-L |
| 37 | `<rc::ip_stack::LinkPlace>::link` | runtime-coop/ip_stack.rs:437 | 741 / 0 / 753 | link 741 | life | - | ONE-link |
| 38 | `scout_port::open` | capi-coop/scout_port.rs:154 | 681 / 0 / 681 | scout 681 | entity | - | WW-S |
| 39 | `<rc::stream_link::StreamFlow>::room_for` | runtime-coop/stream_link.rs:4106 | 680 / 0 / 0 | link 680 | life | - | ltx-T2 |
| 40 | `<engine::Session>::reply_query` | capi-coop/engine/query.rs:412 | 642 / 0 / 0 | query 642 | entity | - | ONE-query |
| 41 | `<rc::transport::state::TransportState>::open_group` | runtime-coop/transport/state.rs:956 | 598 / 0 / 0 | group 598 | life | - | G0-o, ONE-link |
| 42 | `<core::peer_row::PeerRow as engine::direct::DirectRowOwn>::drop_link` | capi-coop/engine/direct.rs:5477 | 594 / 214 / 202 | link 594 | life | - | none |
| 43 | `<engine::Session>::hand_lent_push_held` | capi-coop/engine/push/receive.rs:116 | 586 / 543 / 538 | subscriber 536, decl 50 | entity | - | ONE-sub |
| 44 | `<core::session_state::SessionState as engine::Declarations>::tell_gone` | capi-coop/engine.rs:13225 | 578 / 232 / 215 | decl 409, interest 169 | entity | - | none |
| 45 | `core::ptr::drop_in_place` | compiler drop glue | 575 / 288 / 512 | language 526, link 49 | entity | - | none |
| 46 | `<core::session_state::SessionState as engine::Declarations>::publish_verdicts_at` | capi-coop/engine.rs:13084 | 573 / 0 / 0 | decl 573 | entity | - | OL-8d |
| 47 | `engine::replay::at_once::tell_rows` | capi-coop/engine/replay/at_once.rs:300 | 559 / 426 / 432 | interest 559 | entity | - | ONE-interest |
| 48 | `<engine::Session>::declare_filtered` | capi-coop/engine.rs:23085 | 556 / 555 / 555 | decl 556 | entity | - | none |
| 49 | `rc::faces::wait::gather` | runtime-coop/faces/wait.rs:615 | 552 / 0 / 0 | link 552 | wait/walk | `Session::pump` one-face form: `one_face_wait` (direct.rs:9833) | one-drive |
| 50 | `<engine::direct::DirectSink as core::driver_loop::EventSink>::event` | capi-coop/engine/direct.rs:2245 | 535 / 0 / 0 | subscriber 535 | entity | - | none |
| 51 | `<core::session_state::SessionState as engine::Timing>::left_dues` | capi-coop/engine.rs:13649 | 534 / 0 / 0 | session 466, link 68 | due | the row's due word (`word_due_us`, direct.rs:6436) taken as the wait's timeout | RD-1 |
| 52 | `<engine::Session>::pin_walk` | capi-coop/engine/pinned.rs:231 | 528 / 103 / 103 | session 381, decl 147 | entity | - | ONE-put |
| 53 | `<rc::faces::FaceSite>::carry_left` | runtime-coop/faces.rs:992 | 523 / 0 / 0 | link 523 | life | - | none |
| 54 | `<engine::Session>::write_at_query_place` | capi-coop/engine.rs:21478 | 521 / 0 / 0 | query 521 | entity | - | none |
| 55 | `<rc::faces::LinkSupervisor>::drain_closes` | runtime-coop/faces.rs:5249 | 520 / 0 / 580 | link 520 | life | - | none |
| 56 | `<engine::Session>::declare_matching` | capi-coop/engine.rs:21883 | 516 / 272 / 281 | decl 358, interest 158 | entity | - | OL-2a |
| 57 | `<engine::direct::DirectSink>::retract_member` | capi-coop/engine/direct.rs:1437 | 498 / 0 / 0 | language 301, decl 197 | life | - | ONE-group |
| 58 | `<core::session_state::SessionState as engine::Ending>::end_links` | capi-coop/engine.rs:14037 | 490 / 0 / 0 | link 419, group 64 | life | - | none |
| 59 | `<core::session_state::SessionState as engine::Timing>::dues` | capi-coop/engine.rs:13685 | 485 / 0 / 0 | session 457, group 28 | due | the row's due word (`word_due_us`, direct.rs:6436) taken as the wait's timeout | one-drive |
| 60 | `<core::session_state::SessionState as engine::replay::Replays>::transfer` | capi-coop/engine/replay/at_once.rs:423 | 473 / 366 / 435 | interest 473 | entity | - | ONE-interest |
| 61 | `<rc::faces::LinkSupervisor>::put_session_waits` | runtime-coop/faces/wait.rs:841 | 448 / 0 / 0 | publisher 448 | wait/walk | `Session::pump` one-face form: `one_face_wait` (direct.rs:9833) | one-drive |
| 62 | `<rc::session_drive::InPlace as rc::session_drive::MadeHold>::open` | runtime-coop/session_drive.rs:2711 | 445 / 0 / 445 | session 412, link 33 | entity | - | none |
| 63 | `<engine::direct::DirectSink>::request` | capi-coop/engine/direct.rs:2142 | 442 / 0 / 0 | query 289, subscriber 134 | entity | - | ONE-query |
| 64 | `wz_capi_pico::advanced::declare_subscriber_state` | wz-capi-pico/src/advanced.rs:1663 | 433 / 0 / 0 | advanced 433 | entity | - | WS-4 |
| 65 | `<engine::Session>::hand_lost_tokens` | capi-coop/engine/pinned.rs:45 | 431 / 0 / 0 | token 296, decl 135 | entity | - | none |
| 66 | `engine::replay::send_change` | capi-coop/engine/replay.rs:1738 | 425 / 239 / 265 | interest 425 | entity | - | ONE-interest |
| 67 | `<open_source::OpenEndpoints>::walk` | capi-coop/open_source.rs:210 | 424 / 384 / 384 | value 424 | read | - | none |
| 68 | `<engine::Session>::open_besides` | capi-coop/engine/direct.rs:8312 | 416 / 0 / 371 | session 219, link 197 | life | - | PF-4 |
| 69 | `<engine::Session>::group_step` | capi-coop/engine/direct.rs:11551 | 414 / 0 / 0 | group 414 | turn | `Session::walk` (direct.rs:12933), the row's step | G0-f |
| 70 | `<scout_port::Scouting>::step` | capi-coop/scout_port.rs:355 | 412 / 0 / 412 | scout 412 | entity | - | OL-8i |
| 71 | `rc::dial::begin` | runtime-coop/dial.rs:271 | 403 / 403 / 403 | link 403 | life | - | none |
| 72 | `wz_capi_pico::session::place_session` | wz-capi-pico/src/session.rs:5335 | 393 / 193 / 303 | session 381, containers 12 | open/close | - | ONE-session |
| 73 | `<engine::direct::RowRx as core::face_read::walk::FaceRx>::take_held` | capi-coop/engine/direct.rs:3661 | 387 / 359 / 359 | link 387 | read | - | none |
| 74 | `<core::session_state::SessionState as engine::Declarations>::undo` | capi-coop/engine.rs:13178 | 383 / 241 / 233 | decl 383 | entity | - | none |
| 75 | `<rc::stream_link::StreamFlow>::close_turn` | runtime-coop/stream_link.rs:4646 | 377 / 421 / 421 | link 377 | turn | - | none |
| 76 | `<engine::RuntimeTables>::laid_runtime` | capi-coop/engine.rs:11191 | 373 / 373 / 373 | session 274, containers 85 | open/close | - | none |
| 77 | `<engine::direct::RowRx as core::face_read::walk::FaceRx>::serve` | capi-coop/engine/direct.rs:3667 | 370 / 418 / 418 | link 370 | read | - | none |
| 78 | `<engine::Session>::next_group_member` | capi-coop/engine.rs:25319 | 370 / 0 / 0 | group 370 | life | - | ONE-group |
| 79 | `<engine::Session>::tell_faces` | capi-coop/engine.rs:18850 | 368 / 0 / 0 | link 368 | look | - | OL-8f |
| 80 | `<rc::faces::FaceSite>::carry_late` | runtime-coop/faces.rs:1083 | 367 / 0 / 0 | link 367 | life | - | none |
| 81 | `<rc::faces::LinkSupervisor>::accept_at` | runtime-coop/faces.rs:4307 | 366 / 0 / 372 | link 366 | life | - | PF-4 |
| 82 | `engine::replay::at_once::retracted` | capi-coop/engine/replay/at_once.rs:388 | 366 / 160 / 152 | interest 366 | entity | - | ONE-interest |
| 83 | `rc::locator_text::reading` | runtime-coop/locator_text.rs:504 | 361 / 361 / 361 | value 361 | life | - | none |
| 84 | `<engine::Session>::walk_dues` | capi-coop/engine/direct.rs:12562 | 343 / 0 / 351 | session 325, link 18 | wait/walk | the row's due word (`word_due_us`, direct.rs:6436) taken as the wait's timeout | RD-1 |
| 85 | `<engine::Session>::refuse_unplaced` | capi-coop/engine/direct.rs:14579 | 342 / 0 / 342 | link 175, session 167 | life | - | none |
| 86 | `<rc::stream_link::StreamFlow>::hand_over` | runtime-coop/stream_link.rs:4436 | 341 / 353 / 353 | subscriber 341 | read | - | S3-6-3, ltx-T1 |
| 87 | `<engine::reach::EngineRows>::claim` | capi-coop/engine/reach.rs:362 | 340 / 0 / 0 | link 340 | life | - | none |
| 88 | `<engine::push::put::LinkLeg>::send_as` | capi-coop/engine/push/put.rs:1086 | 335 / 0 / 308 | publisher 335 | entity | - | OL-3a |
| 89 | `<engine::Session>::declare_entity` | capi-coop/engine.rs:23046 | 327 / 282 / 282 | decl 327 | entity | - | none |
| 90 | `<engine::Session>::leave_group_rows` | capi-coop/engine/direct.rs:11645 | 317 / 0 / 0 | group 317 | life | - | none |
| 91 | `<engine::Session>::entity_call_ended` | capi-coop/engine.rs:19635 | 313 / 0 / 0 | session 313 | open/close | - | none |
| 92 | `rc::dial::dial_step` | runtime-coop/dial.rs:208 | 310 / 310 / 310 | link 310 | life | - | none |
| 93 | `<engine::Session>::acquire_keyexpr_on_links` | capi-coop/engine.rs:24608 | 308 / 249 / 266 | keyexpr 308 | entity | - | none |
| 94 | `<scout_port::Scouting>::begin` | capi-coop/scout_port.rs:306 | 302 / 0 / 302 | scout 302 | life | - | OL-8i |
| 95 | `<arena::TransportRows>::laid` | capi-coop/arena.rs:1965 | 301 / 235 / 235 | link 301 | life | - | none |
| 96 | `<engine::Session>::next_peer` | capi-coop/engine.rs:24539 | 299 / 300 / 299 | session 299 | open/close | - | none |
| 97 | `<engine::Session>::face_link_at` | capi-coop/engine.rs:25449 | 299 / 0 / 0 | link 299 | life | - | OL-8b |
| 98 | `<rc::faces::LinkSupervisor>::link_to_node` | runtime-coop/faces.rs:5013 | 292 / 0 / 292 | link 292 | life | - | none |
| 99 | `<engine::registry::Dispatch>::pin_request` | capi-coop/engine/registry.rs:2878 | 292 / 0 / 0 | decl 292 | entity | - | none |
| 100 | `<engine::Session>::let_go_links` | capi-coop/engine/direct.rs:10749 | 291 / 0 / 211 | link 291 | life | - | PR-2 |
| 101 | `<rc::stream_link::StreamFlow>::write_owed` | runtime-coop/stream_link.rs:3833 | 288 / 287 / 287 | publisher 288 | life | - | ltx-T1 |
| 102 | `<engine::CoreGuard as core::ops::drop::Drop>::drop` | capi-coop/engine.rs:5020 | 286 / 98 / 98 | session 274, group 12 | open/close | - | none |
| 103 | `<engine::Session>::walk_read` | capi-coop/engine/direct.rs:12841 | 284 / 251 / 251 | link 270, containers 14 | read | - | none |
| 104 | `<engine::Session>::tell_token` | capi-coop/engine.rs:21820 | 283 / 0 / 0 | token 283 | entity | - | none |
| 105 | `<engine::Session>::wait_links_room` | capi-coop/engine.rs:18329 | 282 / 0 / 0 | link 282 | wait/walk | - | WP-4 |
| 106 | `engine::open::let_go_state` | capi-coop/engine/open.rs:200 | 279 / 158 / 213 | session 266, decl 5 | open/close | - | none |
| 107 | `<rc::faces::FaceSite>::lend` | runtime-coop/faces.rs:879 | 277 / 0 / 0 | link 251, publisher 26 | life | - | none |
| 108 | `<rc::faces::LinkSupervisor>::end_dial` | runtime-coop/faces.rs:4478 | 274 / 53 / 274 | link 274 | life | - | WW-E |
| 109 | `<engine::GetSend as engine::replay::SendTo>::send_to::{closure#1}` | capi-coop/engine.rs:10201 | 274 / 0 / 0 | interest 274 | entity | - | none |
| 110 | `<engine::Session>::has_transport` | capi-coop/engine.rs:24317 | 270 / 56 / 139 | link 233, group 37 | life | - | none |
| 111 | `<engine::Session>::stop_reader` | capi-coop/engine.rs:22528 | 265 / 0 / 0 | link 265 | life | - | none |
| 112 | `wz_host_sync::run_body` | wz-host-sync | 260 / 0 / 0 | session 217, subscriber 43 | open/close | - | none |
| 113 | `<core::peer_row::PeerRow as engine::direct::SessionRowOwn>::init_at` | capi-coop/engine/direct.rs:6280 | 260 / 0 / 214 | session 260 | life | - | none |
| 114 | `<core::session_state::SessionState as engine::FaceLinks>::remove_face` | capi-coop/engine.rs:14696 | 256 / 0 / 130 | link 245, decl 11 | life | - | none |
| 115 | `<engine::Session>::refuses_unlinked_step` | capi-coop/engine.rs:24376 | 255 / 79 / 162 | session 125, link 93 | life | - | none |
| 116 | `<engine::Session>::decide_alone` | capi-coop/engine/push/put.rs:1584 | 254 / 0 / 213 | publisher 183, subscriber 38 | entity | - | OL-3a |
| 117 | `<engine::replay::MemberAnswer as engine::replay::InterestAnswer>::entity` | capi-coop/engine/replay.rs:2071 | 251 / 0 / 0 | interest 251 | entity | - | none |
| 118 | `<core::session_tables::SessionTables>::declare` | session-core/session_tables/own_key.rs:825 | 251 / 43 / 43 | decl 251 | entity | - | none |
| 119 | `<wz_ext_pubsub::advanced_subscriber::host::Rows>::retract` | wz-ext-pubsub | 250 / 0 / 0 | advanced 250 | entity | - | WS-4 |
| 120 | `<engine::Session>::make_row` | capi-coop/engine/direct.rs:14439 | 248 / 0 / 66 | session 150, link 98 | life | - | none |
| 121 | `engine::replay::at_once::declared` | capi-coop/engine/replay/at_once.rs:354 | 246 / 244 / 230 | interest 246 | entity | - | none |
| 122 | `<core::session_state::SessionState as engine::LinkPlan>::port_refused` | capi-coop/engine.rs:11952 | 244 / 0 / 244 | link 244 | life | - | PF-4 |
| 123 | `<engine::group::GroupPump>::seat` | capi-coop/engine/group.rs:4786 | 241 / 0 / 0 | group 241 | life | - | G0-s1b |
| 124 | `wz_capi_pico::get::order_get` | wz-capi-pico/src/get.rs:1492 | 241 / 0 / 0 | query 229, containers 12 | entity | - | ONE-query |
| 125 | `<engine::direct::DirectIo as core::link_life::FaceIo>::end_handshake` | capi-coop/engine/direct.rs:7539 | 238 / 211 / 224 | subscriber 238 | entity | - | none |
| 126 | `<engine::Session>::faces_reached` | capi-coop/engine/direct.rs:15415 | 237 / 0 / 0 | link 189, publisher 48 | entity | - | none |
| 127 | `<engine::Session>::hand_reply` | capi-coop/engine/replies.rs:39 | 235 / 0 / 0 | query 143, decl 92 | entity | - | ONE-query |
| 128 | `image::take_block` | capi-coop/image.rs:84 | 235 / 235 / 235 | abi 235 | entity | - | none |
| 129 | `<core::session_state::SessionState as engine::replay::Replays>::announce_key` | capi-coop/engine/replay.rs:1039 | 233 / 0 / 0 | interest 233 | entity | - | none |
| 130 | `<engine::group::GroupRows>::over` | capi-coop/engine/group.rs:613 | 232 / 0 / 0 | group 232 | entity | - | none |
| 131 | `<engine::Session>::start_ticker` | capi-coop/engine.rs:25755 | 229 / 0 / 0 | session 229 | due | - | none |
| 132 | `rc::locator_text::read_dial_host` | runtime-coop/locator_text.rs:238 | 228 / 228 / 228 | value 228 | entity | - | none |
| 133 | `core::ptr::drop_glue` | compiler drop glue | 226 / 72 / 14 | language 102, group 57 | entity | - | none |
| 134 | `<engine::CoreGuard>::let_go_moved` | capi-coop/engine.rs:4903 | 225 / 466 / 563 | session 203, group 12 | open/close | - | none |
| 135 | `<engine::Session>::group_turn` | capi-coop/engine/direct.rs:11088 | 225 / 0 / 0 | group 225 | turn | `Session::walk` (direct.rs:12933), the row's step | G0-s2 |
| 136 | `<engine::Session>::stop_ticker` | capi-coop/engine.rs:25790 | 222 / 0 / 0 | session 222 | due | - | none |
| 137 | `engine::lend_on` | capi-coop/engine.rs:9230 | 220 / 0 / 104 | interest 79, link 71 | entity | - | none |
| 138 | `<engine::Session>::walk_turn` | capi-coop/engine.rs:20392 | 220 / 0 / 0 | session 220 | turn | - | none |
| 139 | `rc::faces::wait::finish_wait` | runtime-coop/faces/wait.rs:555 | 219 / 0 / 0 | link 219 | wait/walk | `Session::pump` one-face form: `one_face_wait` (direct.rs:9833) | one-drive |
| 140 | `<engine::Session>::release_keyexpr` | capi-coop/engine.rs:25729 | 219 / 203 / 189 | keyexpr 219 | entity | - | none |
| 141 | `<engine::Session>::start_reader` | capi-coop/engine.rs:22361 | 217 / 0 / 0 | link 205, containers 12 | life | - | none |
| 142 | `<rc::stream_link::StreamFlow>::tx_slot_send` | runtime-coop/stream_link.rs:4321 | 217 / 214 / 214 | link 217 | life | - | ltx-T1 |
| 143 | `<engine::Session>::walk_column` | capi-coop/engine.rs:25264 | 212 / 0 / 0 | session 212 | wait/walk | - | none |
| 144 | `engine::direct::let_group_go` | capi-coop/engine/direct.rs:4971 | 205 / 0 / 0 | group 205 | life | - | G0-s3 |
| 145 | `<engine::Session>::run_peer_queryable` | capi-coop/engine/queries.rs:263 | 201 / 0 / 0 | query 201 | entity | - | ONE-query |
| 146 | `wz_capi_pico::session::declaration_prologue` | wz-capi-pico/src/session.rs:1044 | 201 / 77 / 156 | decl 201 | entity | - | none |
| 147 | `<core::session_state::SessionState as engine::Timing>::seat_waits` | capi-coop/engine.rs:13759 | 199 / 0 / 0 | session 89, group 58 | entity | - | none |
| 148 | `<engine::Session>::key` | capi-coop/engine.rs:25864 | 196 / 187 / 187 | keyexpr 196 | entity | - | none |
| 149 | `<engine::Session>::read_dialled` | capi-coop/engine.rs:17304 | 194 / 0 / 0 | link 194 | entity | - | none |
| 150 | `<engine::Session>::standing` | capi-coop/engine.rs:18035 | 193 / 176 / 176 | session 193 | open/close | - | none |
| 151 | `wz_capi_pico::connectivity::declare_listener` | wz-capi-pico/src/connectivity.rs:1293 | 193 / 0 / 0 | connectivity 193 | entity | - | none |
| 152 | `arena::admit_region` | capi-coop/arena.rs:1277 | 191 / 0 / 0 | session 191 | open/close | - | none |
| 153 | `<engine::Session>::put_as_kept` | capi-coop/engine/push/put.rs:5256 | 189 / 189 / 189 | publisher 189 | entity | - | S3-6-1m |
| 154 | `<rc::faces::wait::IdleWait>::wait` | runtime-coop/faces/wait.rs:744 | 188 / 0 / 188 | link 188 | wait/walk | `Session::pump` one-face form: `one_face_wait` (direct.rs:9833) | one-drive |
| 155 | `<engine::Session>::end_answer` | capi-coop/engine.rs:21754 | 186 / 0 / 0 | session 186 | open/close | - | none |
| 156 | `<engine::group::GroupNotes>::tell_member` | capi-coop/engine/group.rs:4384 | 186 / 0 / 0 | group 186 | life | - | ONE-group |
| 157 | `<core::session_state::SessionState as engine::Declarations>::ask_liveliness_subscriber` | capi-coop/engine.rs:13331 | 185 / 0 / 0 | interest 124, decl 61 | entity | - | none |
| 158 | `engine::replay::at_once::send` | capi-coop/engine/replay/at_once.rs:118 | 181 / 185 / 169 | interest 181 | entity | - | none |
| 159 | `<core::session_state::SessionState as engine::LinkPlan>::goes_on_without` | capi-coop/engine.rs:12019 | 180 / 0 / 101 | link 153, group 27 | entity | - | none |
| 160 | `<rc::faces::LinkSupervisor>::hold_dialled` | runtime-coop/faces.rs:4566 | 175 / 110 / 175 | link 175 | entity | - | none |
| 161 | `<core::session_state::SessionState as engine::Declarations>::tell_keys` | capi-coop/engine.rs:13312 | 175 / 241 / 224 | decl 175 | entity | - | none |
| 162 | `z_scout` | wz-capi-pico/src/scout.rs:828 | 173 / 0 / 173 | scout 173 | entity | - | none |
| 163 | `<engine::group::GroupTx>::publish` | capi-coop/engine/group.rs:3350 | 171 / 0 / 0 | publisher 171 | entity | - | none |
| 164 | `rc::locator_text::endpoint_extent` | runtime-coop/locator_text.rs:382 | 171 / 171 / 171 | value 171 | entity | - | none |
| 165 | `<core::peer_row::PeerRow as engine::direct::SessionRowOwn>::dial_endpoint` | capi-coop/engine/direct.rs:6142 | 171 / 130 / 171 | value 171 | entity | - | none |
| 166 | `<core::session_state::SessionState as engine::replay::Replays>::tell_groups_declared` | capi-coop/engine/replay.rs:1073 | 164 / 0 / 0 | interest 164 | entity | - | G0-L |
| 167 | `wz_capi_pico::pubsub::write_family` | wz-capi-pico/src/pubsub.rs:5404 | 164 / 155 / 155 | publisher 156, containers 8 | entity | - | ONE-put |
| 168 | `<core::face_table::FaceTable as engine::registry::FaceSets>::split_with` | capi-coop/engine/registry.rs:1258 | 154 / 91 / 145 | decl 154 | entity | - | none |
| 169 | `<engine::OpenError as core::convert::From>::from` | capi-coop/engine.rs:2855 | 152 / 0 / 128 | session 152 | open/close | - | none |
| 170 | `zp_start_read_task` | wz-capi-pico/src/session.rs:6957 | 152 / 0 / 0 | link 152 | open/close | - | none |
| 171 | `<engine::Session>::undeclare_entity_as` | capi-coop/engine.rs:24183 | 148 / 148 / 148 | decl 148 | entity | - | none |
| 172 | `<engine::Session>::write_filter_active` | capi-coop/engine.rs:23554 | 143 / 106 / 106 | publisher 123, decl 20 | entity | - | none |
| 173 | `<core::face_table::FaceTable as engine::registry::FaceSets>::any_declares` | capi-coop/engine/registry.rs:1297 | 143 / 102 / 102 | decl 143 | entity | - | none |
| 174 | `<rc::faces::EndpointTexts>::write` | runtime-coop/faces.rs:2603 | 143 / 143 / 143 | publisher 143 | entity | - | none |
| 175 | `<rc::link_body::LinkBody as core::link::BoxedLinkDriver>::send_blocking` | runtime-coop/link_body.rs:203 | 142 / 142 / 142 | link 142 | life | - | ltx-T1 |
| 176 | `<open_source::OpenEndpoints>::admit::{closure#0}` | capi-coop/open_source.rs:156 | 142 / 128 / 128 | value 142 | entity | - | none |
| 177 | `scout_port::drain` | capi-coop/scout_port.rs:176 | 141 / 0 / 141 | scout 141 | entity | - | WW-S |
| 178 | `engine::session_zid` | capi-coop/engine.rs:2994 | 137 / 121 / 121 | session 137 | open/close | - | none |
| 179 | `<rc::pump_rows::PumpRows>::hold_face` | runtime-coop/pump_rows.rs:418 | 136 / 0 / 161 | link 136 | entity | - | none |
| 180 | `rc::faces::clear` | runtime-coop/faces.rs:3361 | 136 / 0 / 113 | link 136 | entity | - | none |
| 181 | `<core::session_state::SessionState as engine::replay::Replays>::end_interest` | capi-coop/engine/replay.rs:1122 | 135 / 47 / 47 | interest 135 | entity | - | none |
| 182 | `rc::locator_text::socket_addr` | runtime-coop/locator_text.rs:906 | 135 / 0 / 135 | value 135 | life | - | PF-4 |
| 183 | `<engine::Session>::pin_and_call` | capi-coop/engine/pinned.rs:207 | 134 / 99 / 99 | session 134 | open/close | - | none |
| 184 | `<rc::session_drive::LinkSession>::init_in` | runtime-coop/session_drive.rs:4491 | 134 / 143 / 134 | link 129, containers 5 | life | - | WW-ROW |
| 185 | `<core::face_table::FaceTable as engine::registry::FaceSets>::next_id` | capi-coop/engine/registry.rs:1304 | 133 / 0 / 0 | decl 133 | entity | - | none |
| 186 | `<rc::link_body::LinkBody as core::link::BoxedLinkDriver>::tx_last` | runtime-coop/link_body.rs:349 | 131 / 131 / 131 | link 131 | life | - | ltx-T1 |
| 187 | `<engine::registry::ControlParts>::lose_face` | capi-coop/engine/registry.rs:1900 | 131 / 86 / 76 | decl 131 | entity | - | none |
| 188 | `<engine::reach::ReachEngine>::fan_ended` | capi-coop/engine/reach.rs:599 | 130 / 0 / 0 | session 84, link 46 | entity | - | none |
| 189 | `<rc::faces::SiteFacts>::node` | runtime-coop/faces.rs:1638 | 129 / 0 / 129 | link 129 | entity | - | none |
| 190 | `<scout_port::Scouting>::window` | capi-coop/scout_port.rs:343 | 129 / 0 / 129 | scout 129 | entity | - | none |
| 191 | `<rc::faces::SiteSend as core::ops::drop::Drop>::drop` | runtime-coop/faces.rs:1254 | 128 / 61 / 61 | link 128 | open/close | - | none |
| 192 | `core::bounded::drop_row` | session-core/bounded.rs:2686 | 128 / 0 / 0 | group 128 | entity | - | none |
| 193 | `<engine::Session>::read_matching` | capi-coop/engine.rs:21955 | 128 / 125 / 125 | publisher 89, decl 39 | entity | - | LG-2 |
| 194 | `<rc::faces::LinkSupervisor>::put_link` | runtime-coop/faces.rs:4395 | 128 / 114 / 128 | publisher 128 | entity | - | none |
| 195 | `<rc::faces::SiteFacts>::forget_link` | runtime-coop/faces.rs:1908 | 126 / 118 / 126 | link 126 | entity | - | none |
| 196 | `<engine::Session>::read_listen` | capi-coop/engine.rs:17284 | 125 / 0 / 0 | link 125 | entity | - | none |
| 197 | `z_open` | wz-capi-pico/src/session.rs:1305 | 124 / 60 / 60 | session 124 | open/close | - | none |
| 198 | `<engine::Session>::filter_schema` | capi-coop/engine.rs:23257 | 124 / 112 / 112 | publisher 124 | entity | - | none |
| 199 | `wz_capi_pico::session::row_entity_id` | wz-capi-pico/src/session.rs:7609 | 121 / 0 / 0 | session 117, containers 4 | entity | - | none |
| 200 | `<rc::stream_link::StreamFlow>::close` | runtime-coop/stream_link.rs:4559 | 120 / 135 / 124 | link 120 | open/close | - | none |
| 201 | `wz_capi_pico::advanced::declare_advanced_in` | wz-capi-pico/src/advanced.rs:539 | 120 / 0 / 0 | advanced 120 | entity | - | none |
| 202 | `image::take_tail` | capi-coop/image.rs:265 | 119 / 119 / 119 | abi 119 | entity | - | none |
| 203 | `<engine::Session>::read_group` | capi-coop/engine.rs:17294 | 118 / 0 / 0 | group 118 | entity | - | none |
| 204 | `<core::session_state::SessionState as engine::faces_added::AddedFaces>::hold_ports_while_handshaking` | capi-coop/engine/faces_added.rs:523 | 117 / 0 / 117 | subscriber 117 | life | - | PF-4 |
| 205 | `<rc::kept::Shared>::last_placed_retiring` | runtime-coop/kept.rs:338 | 116 / 58 / 58 | containers 65, session 51 | entity | - | none |
| 206 | `<engine::group::StageReplies as engine::replay::MemberReplies>::offer` | capi-coop/engine/group.rs:3736 | 116 / 0 / 0 | interest 116 | entity | - | G0-L3 |
| 207 | `<rc::stream_link::StreamFlow>::link_ends` | runtime-coop/stream_link.rs:4760 | 115 / 0 / 0 | link 115 | entity | - | none |
| 208 | `<core::session_state::SessionState as engine::faces_added::AddedFaces>::push_face` | capi-coop/engine/faces_added.rs:558 | 114 / 0 / 106 | subscriber 114 | life | - | WP-1 |
| 209 | `engine::router_among` | capi-coop/engine.rs:6841 | 112 / 113 / 111 | session 112 | entity | - | none |
| 210 | `<core::session_state::SessionState as engine::faces_added::AddedFaces>::let_go_if_spent` | capi-coop/engine/faces_added.rs:623 | 111 / 0 / 0 | link 100, decl 11 | entity | - | none |
| 211 | `<rc::faces::FaceSite>::hold_send` | runtime-coop/faces.rs:1163 | 110 / 52 / 0 | link 110 | entity | - | none |
| 212 | `<engine::Session>::undeclare_row_as::{closure#4}` | capi-coop/engine.rs:20066 | 110 / 0 / 0 | decl 110 | entity | - | none |
| 213 | `rc::faces::close_held` | runtime-coop/faces.rs:1273 | 108 / 89 / 75 | link 108 | entity | - | none |
| 214 | `<engine::Session>::filter_facts` | capi-coop/engine.rs:23242 | 108 / 0 / 0 | publisher 108 | entity | - | none |
| 215 | `<core::peer_row::PeerRow as engine::group::GroupRowPlace>::hold_tx` | capi-coop/engine/direct.rs:6744 | 106 / 0 / 0 | group 106 | entity | - | none |
| 216 | `<engine::Session>::publish_on_wire_all` | capi-coop/engine/push/put.rs:5153 | 106 / 106 / 106 | publisher 106 | entity | - | OL-3a |
| 217 | `<rc::faces::ports::Ports>::settle` | runtime-coop/faces/ports.rs:72 | 105 / 0 / 105 | link 105 | life | - | PF-4 |
| 218 | `<look_up::Lookup>::rows::{closure#1}` | capi-coop/look_up.rs:450 | 102 / 0 / 102 | abi 85, link 13 | entity | - | none |
| 219 | `<core::face_table::FaceTable as engine::registry::FaceSets>::retracting` | capi-coop/engine/registry.rs:1318 | 102 / 0 / 0 | decl 102 | entity | - | none |
| 220 | `<engine::deliveries::Deliveries>::pay_owed` | capi-coop/engine/deliveries.rs:526 | 102 / 0 / 0 | subscriber 102 | entity | - | none |
| 221 | `<core::peer_row::PeerRow as engine::group::GroupRowPlace>::try_tx` | capi-coop/engine/direct.rs:6729 | 101 / 0 / 0 | group 101 | entity | - | none |
| 222 | `<engine::registry::BesideSets as engine::registry::OtherSets>::any` | capi-coop/engine/registry.rs:1343 | 101 / 0 / 77 | decl 101 | entity | - | none |
| 223 | `<engine::direct::DirectSink>::publish_request` | capi-coop/engine/direct.rs:2110 | 101 / 36 / 36 | publisher 101 | entity | - | none |
| 224 | `<rc::stream_link::StreamFlow>::wait_for_room_lent` | runtime-coop/stream_link.rs:4137 | 98 / 552 / 552 | link 98 | life | - | ltx-T2 |
| 225 | `<rc::stream_link::StreamFlow>::lend_in` | runtime-coop/stream_link.rs:4274 | 97 / 97 / 97 | link 97 | life | - | ltx-T1 |
| 226 | `<core::group_step::StepReads as core::face_read::walk::FaceRx>::take_held` | session-core/group_step.rs:1337 | 95 / 0 / 0 | group 95 | read | `RowRx`'s `FaceRx` (direct.rs:3661, 3667) | one-drive |
| 227 | `<core::face_table::FaceTable as engine::registry::FaceSets>::each` | capi-coop/engine/registry.rs:1289 | 94 / 94 / 94 | decl 94 | entity | - | none |
| 228 | `<engine::Session>::hand_ended_gets` | capi-coop/engine.rs:18815 | 94 / 0 / 0 | subscriber 94 | entity | - | none |
| 229 | `<engine::deliveries::Deliveries>::leave` | capi-coop/engine/deliveries.rs:600 | 94 / 0 / 0 | subscriber 94 | entity | - | none |
| 230 | `<engine::Session>::live_to_send` | capi-coop/engine.rs:18095 | 93 / 0 / 0 | session 93 | entity | - | none |
| 231 | `<core::session_state::SessionState as engine::FaceLinks>::lose_link` | capi-coop/engine.rs:14717 | 93 / 84 / 84 | decl 72, link 21 | life | - | PR-2 |
| 232 | `<core::session_state::SessionState as engine::Declarations>::tell_key_gone` | capi-coop/engine.rs:13255 | 93 / 41 / 41 | interest 60, decl 33 | entity | - | none |
| 233 | `wz_capi_pico::query::send_reply` | wz-capi-pico/src/query.rs:1757 | 93 / 0 / 0 | query 93 | entity | - | ONE-query |
| 234 | `<engine::Session>::send_to_publish` | capi-coop/engine/push/put.rs:5480 | 93 / 0 / 0 | publisher 93 | entity | - | OL-3a |
| 235 | `<engine::Session>::live` | capi-coop/engine.rs:18017 | 92 / 64 / 64 | session 92 | entity | - | none |
| 236 | `<core::session_state::SessionState as engine::FaceLinks>::take_row` | capi-coop/engine.rs:14212 | 91 / 0 / 86 | decl 71, link 20 | entity | - | none |
| 237 | `<engine::Session>::tell_matching` | capi-coop/engine.rs:18832 | 90 / 55 / 55 | publisher 90 | entity | - | none |
| 238 | `<open_source::OpenEndpoints>::write_into::{closure#0}` | capi-coop/open_source.rs:184 | 90 / 87 / 87 | publisher 90 | entity | - | none |
| 239 | `rc::faces::told_owes` | runtime-coop/faces.rs:1309 | 89 / 81 / 81 | link 89 | entity | - | none |
| 240 | `<engine::Session>::publish_filtered` | capi-coop/engine/push/put.rs:5217 | 89 / 89 / 89 | publisher 89 | entity | - | OL-3a |
| 241 | `<engine::Session>::send_reply::{closure#2}::{closure#0}` | capi-coop/engine.rs:21345 | 88 / 0 / 0 | query 88 | entity | - | ONE-query |
| 242 | `<engine::Session>::dial_face::{closure#1}` | capi-coop/engine/faces_added.rs:698 | 87 / 0 / 60 | link 87 | life | - | none |
| 243 | `<engine::replay::Answer as engine::replay::SendTo>::answer_group` | capi-coop/engine/replay.rs:259 | 87 / 0 / 0 | interest 87 | entity | - | OL-3a |
| 244 | `<engine::direct::DirectSink>::take_session` | capi-coop/engine/direct.rs:1088 | 86 / 5 / 5 | session 86 | entity | - | none |
| 245 | `<engine::registry::Departed>::take_lost_token::{closure#0}` | capi-coop/engine/registry.rs:430 | 86 / 0 / 0 | decl 86 | entity | - | none |
| 246 | `engine::batch_link` | capi-coop/engine.rs:9848 | 85 / 85 / 89 | link 85 | entity | - | none |
| 247 | `<rc::faces::SiteFacts>::tell_node` | runtime-coop/faces.rs:1751 | 85 / 0 / 0 | link 85 | entity | - | none |
| 248 | `<rc::stream_link::StreamFlow>::end` | runtime-coop/stream_link.rs:3117 | 85 / 85 / 85 | link 85 | entity | - | none |
| 249 | `<engine::replay::Answer as engine::replay::SendTo>::send_to` | capi-coop/engine/replay.rs:255 | 85 / 0 / 0 | interest 85 | entity | - | OL-3a |
| 250 | `<core::peer_row::PeerRow as engine::direct::SessionRowOwn>::leave_to_place` | capi-coop/engine/direct.rs:6091 | 84 / 0 / 0 | link 67, session 17 | entity | - | none |
| 251 | `<core::face_table::FaceTable as engine::registry::FaceSets>::each_retracting` | capi-coop/engine/registry.rs:1324 | 84 / 0 / 0 | decl 84 | entity | - | none |
| 252 | `<core::face_table::FaceTable>::take` | session-core/face_table.rs:305 | 83 / 0 / 0 | decl 75, link 8 | life | - | none |
| 253 | `<core::peer_row::PeerRow as engine::direct::SessionRowOwn>::read_word` | capi-coop/engine/direct.rs:6462 | 82 / 0 / 75 | link 82 | entity | - | none |
| 254 | `<rc::faces::wait::SeatWaits>::reserved` | runtime-coop/faces/wait.rs:506 | 82 / 0 / 0 | link 82 | entity | - | none |
| 255 | `engine::direct::keep_final` | capi-coop/engine/direct.rs:683 | 82 / 0 / 0 | subscriber 82 | entity | - | none |
| 256 | `scout_port::send` | capi-coop/scout_port.rs:167 | 82 / 0 / 82 | scout 82 | entity | - | none |
| 257 | `<engine::Session>::declare_filter_matching_listener` | capi-coop/engine.rs:23441 | 81 / 81 / 81 | decl 81 | entity | - | none |
| 258 | `<rc::faces::SiteFacts>::wait` | runtime-coop/faces.rs:1660 | 79 / 0 / 0 | link 79 | wait/walk | `Session::pump` one-face form: `one_face_wait` (direct.rs:9833) | one-drive |
| 259 | `<core::session_state::SessionState as engine::replay::Replays>::tell_groups` | capi-coop/engine/replay.rs:1172 | 78 / 0 / 0 | interest 78 | entity | - | G0-L |
| 260 | `engine::column::finisher::defer` | capi-coop/engine/column.rs:60 | 78 / 0 / 0 | subscriber 48, abi 30 | entity | - | none |
| 261 | `<wz_capi_pico::advanced::AdvSubState>::keyexpr` | wz-capi-pico/src/advanced.rs:1460 | 78 / 0 / 0 | advanced 78 | entity | - | WS-4 |
| 262 | `<engine::Session>::leave_group_row` | capi-coop/engine/direct.rs:11629 | 77 / 0 / 0 | group 77 | life | - | G0-s3 |
| 263 | `<wz_capi_pico::entity_handle::EntityHandle>::key_loan` | wz-capi-pico/src/entity_handle.rs:93 | 77 / 0 / 0 | subscriber 73, containers 4 | entity | - | none |
| 264 | `<rc::ip_stack::LinkShape>::claim` | runtime-coop/ip_stack.rs:513 | 76 / 0 / 76 | link 76 | life | - | none |
| 265 | `wz_runtime_posix::net::poll_on` | wz-runtime-posix/src/net.rs:214 | 75 / 0 / 75 | session 75 | wait/walk | - | WP-7 |
| 266 | `<core::session_state::SessionState as engine::FaceLinks>::link_tables` | capi-coop/engine.rs:14239 | 75 / 48 / 46 | link 47, decl 28 | entity | - | none |
| 267 | `<engine::seat::ReaderSeat>::sit` | capi-coop/engine/seat.rs:279 | 75 / 73 / 73 | link 75 | entity | - | none |
| 268 | `<core::group_step::StepReads>::take` | session-core/group_step.rs:1255 | 75 / 0 / 0 | group 75 | life | - | ONE-group |
| 269 | `<core::face_table::FaceTable as engine::registry::FaceSets>::held` | capi-coop/engine/registry.rs:1279 | 74 / 74 / 74 | decl 74 | entity | - | none |
| 270 | `<engine::Session>::end_answer::{closure#1}::{closure#0}` | capi-coop/engine.rs:21754 | 73 / 0 / 0 | session 73 | open/close | - | none |
| 271 | `<engine::group::RowSends as core::group_step::GroupHost>::write_own` | capi-coop/engine/group.rs:4025 | 73 / 0 / 0 | publisher 73 | entity | - | none |
| 272 | `<rc::stream_link::StreamFlow>::end_for_failed_write` | runtime-coop/stream_link.rs:4007 | 73 / 73 / 73 | publisher 73 | entity | - | none |
| 273 | `rc::dial::held` | runtime-coop/dial.rs:350 | 72 / 72 / 72 | link 72 | entity | - | none |
| 274 | `<scout_port::Taker>::take` | capi-coop/scout_port.rs:424 | 72 / 0 / 72 | scout 72 | life | - | WS-3 |
| 275 | `engine::column_hold_of` | capi-coop/engine.rs:7126 | 71 / 0 / 0 | session 42, abi 29 | entity | - | none |
| 276 | `<engine::Session>::join` | capi-coop/engine.rs:20238 | 71 / 0 / 0 | session 71 | entity | - | none |
| 277 | `engine::reach::clear_row` | capi-coop/engine/reach.rs:567 | 70 / 0 / 0 | link 70 | entity | - | none |
| 278 | `<engine::registry::sets::SetSource>::build` | capi-coop/engine/registry/sets.rs:211 | 70 / 42 / 70 | decl 70 | entity | - | PF-2 |
| 279 | `rc::link_cells::let_go` | runtime-coop/link_cells.rs:859 | 70 / 60 / 60 | containers 70 | life | - | none |
| 280 | `<wz_capi_pico::entity_handle::EntityHandle>::declared` | wz-capi-pico/src/entity_handle.rs:53 | 69 / 0 / 0 | decl 69 | entity | - | none |
| 281 | `<engine::deliveries::Deliveries>::enter` | capi-coop/engine/deliveries.rs:544 | 67 / 0 / 0 | subscriber 67 | entity | - | none |
| 282 | `engine::direct::drop_receive` | capi-coop/engine/direct.rs:4949 | 66 / 75 / 75 | subscriber 66 | entity | - | none |
| 283 | `<engine::Session>::end_held` | capi-coop/engine.rs:18784 | 65 / 0 / 0 | session 65 | entity | - | none |

## 4. The structure

### 4.1 The body that stays

`Session::pump` in its one-face form (direct.rs:9787) is kept, and it becomes the read of every
build that has no leading reader and no driver. It is the existing body closest to zenoh-pico's
`_zp_unicast_read_task_fn`: one wait (`one_face_wait`) on the entries of a table that exists
(`WaitRows` of `crates/wz-runtime-coop/src/faces/wait.rs`, which the multi-row form's
`seat_wait` fills too: `WaitRows::put` is 180 B of `seat_wait` and 60 B of the client's `pump`),
one walk of the rows the wait found (`one_face_turn`), each row stepped by `row_turn`, and the
session's own work at the end (`pass_books`). It is also the smallest form: 1,501 B whole in the
client against the multi-row form's 1,715 B in the api with `seat_wait` 3,735 and `session_turn`
4,694 beside it. Nothing new is written: no type, no trait, no wrapper, no place. The one-face
form already takes the dial role's row and the session's own entries; what it takes besides, in
a build that listens or joins a group, is the entries of the rows it does not take today, which
the gather's per-face loop puts into the same table. `wz_one_face_read`'s condition in
`build.rs` loses `!takes_faces`; the cfg goes with the form it chose between once the multi-row
form is gone.

With it stay, each the one body of its work:

| wz body (stays) | drive B api / client / peer | zenoh-pico's body of the same work |
|---|---:|---|
| `Session::pump`, one-face form | 1,455 / 1,030 / 657 (both forms today) | `_zp_unicast_read_task_fn`, `_z_unicast_wait_peer_event` inlined |
| `Session::row_turn` with `walk` | 936 / 609 / 848 | `_zp_unicast_process_peer_event`'s per-peer body (`vendor/zenoh-pico/src/transport/unicast/read.c` @ `int res = _z_unicast_peer_read(ztu, curr_peer, &to_read);`) |
| `Session::walk_read` | 284 / 251 / 251 | `_zp_unicast_read` |
| `RowRx` `serve`, `take_held` | 370 + 387 / 418 + 359 / 418 + 359 | `_z_unicast_peer_read`, `_z_unicast_client_read` |
| `StreamFlow::receive` | 1,930 / 1,475 / 1,799 | `_z_link_recv_t_msg`, `_z_unicast_recv_t_msg`, `_z_unicast_update_rx_buffer` |
| `SessionLinkActions::dispatch_network_message_in` | 10 / 0 / 0 | `_z_unicast_handle_transport_message` |
| `SessionState::look`, the carry | 2,129 / 902 / 1,253 | `_zp_unicast_failed_result` and the lease's answer |
| `lend_view` | 1,333 / 335 / 445 | `_z_unicast_process_messages`' view of the buffer |
| sum | 8,834 / 5,379 / 6,030 | read path, failed result, lease, keep-alive: 5,257 / 2,986 / 4,616 |

The rows' life, the session's books (`serve_ledger`: the gets timed out, the matching read) and
the periodic jobs stay as the carry and the books, called from the one walk: zenoh-pico's are
`_zp_unicast_failed_result`, the executor's timed tasks
(`_z_pending_query_process_timeout_task_fn`) and `_z_executor_spin`.

### 4.2 What goes

| step | body | defined at (e4e36427fe) | drive B api / client / peer | its work goes to | row |
|---|---|---|---:|---|---|
| 1 | the multi-row form of `Session::pump` (`pump_wait`, `turn_rows`, `walk_rows`, `mark_found`, `pass_reading`, `end_pass`, `session_came`, inlined) | direct.rs:9732, 9932, 10066, 10152, 10281, 10322, 10456, 10795 | 753 B of `pump`'s api lines | the one-face form | ONE-link (`Session::pump`), see 8 |
| 1 | `Session::seat_wait` | direct.rs:10828 | 3,421 / 0 / 1,947 | `one_face_wait` | ONE-link, see 8 |
| 1 | `faces::wait::gather` | runtime-coop/faces/wait.rs:615 | 552 / 0 / 0 | `one_face_wait`'s `WaitRows::put` per row | one-drive |
| 1 | `wait::finish_wait` | runtime-coop/faces/wait.rs:555 | 219 / 0 / 0 | `one_face_wait` | one-drive |
| 1 | `IdleWait::wait` | runtime-coop/faces/wait.rs:744 | 188 / 0 / 188 | `one_face_wait`'s `poll_on` | one-drive |
| 1 | `LinkSupervisor::put_session_waits` | runtime-coop/faces/wait.rs:841 | 448 / 0 / 0 | the session's own entries `one_face_wait` puts | one-drive |
| 1 | `SeatMonitor::wait`, `SiteFacts::wait` | engine.rs:4766, runtime-coop/faces.rs:1660 | 44 + 79 / 0 / 0 | `one_face_wait` | one-drive |
| 2 | `Session::session_turn`, `serve_session`, `walk_dues` | direct.rs:10352, 12562 (`serve_session` inlined) | 3,397 + 343 / 0 / 2,234 + 351 | the port's row stepped in the walk (accept, as `_zp_unicast_accept_task_fn`), `pass_books` | RD-1, see 8 |
| 3 | `Session::look` and `look_input` | direct.rs:12231 | 4,105 / 878 / 3,049 | `row_turn` calls the carry with the event its step read | one-drive |
| 3 | `row_turn`'s look test | direct.rs:12105 | in `row_turn` | none: the step tells the life | one-drive |
| 3 | `Timing::dues` | engine.rs:13685 | 485 / 0 / 0 | each row's due word (`word_due_us`, direct.rs:6436), read by the wait | one-drive |
| 3 | `Timing::left_dues` | engine.rs:13649 | 534 / 0 / 0 | the same | RD-1, see 8 |
| 4 | `StepReads` `take_held`, `serve` (a group step's `FaceRx`) | session-core/group_step.rs:1337 | 95 + 46 / 0 / 0 | `RowRx`'s `FaceRx` | one-drive |
| 4 | `group_life`, `group_turn`, `step_group`, `group_step` | direct.rs:11142, 11088, 11741, 11551 | 5,222 + 225 + 1,246 + 414 / 0 / 0 | a group's row stepped by `walk`, told by the carry | ONE-group, G0-s2, G0-f, see 8 |
| 5 | `RowRx`'s hold of the second engine's link (`session_drive.rs` `take_input`, `take_or_lose`; `once_rows.rs`; `pump_rows.rs`) | runtime-coop | 1,076 + 897 + 488 B of lines in the api's drive | the row's own read (stage 5's `PeerRow`) | after stage 4 |

The register row of this lane deletes only the bodies no live row names (`one-drive` above): the
bodies other rows name are this structure's too, and section 8 asks the coordinator whose rows
they are.

### 4.3 The target per entity

The target of every entity's drive part is zenoh-pico's, case by case, as the entity image gate
reads it (`deploy/entity_image.toml` has no allowance): session 4,015 / 1,386 / 1,548, link
20,291 / 14,666 / 17,812, group 7,169 / 157 / 157, decl 231 / 0 / 0, publisher 174 / 133 / 133,
interest 0, scout 25 / 21 / 25, query 1,846 / 1,144 / 1,168, advanced 408 / 0 / 0, keyexpr 0,
token 0 (api / client / peer).

This lane's share of that gap is the read's: the ledgers' bodies all go (29,398 B in the api
less `row_turn`, which stays, and the six bodies of 3.2 that are entity work), and the bodies that
stay (4.1) are held at zenoh-pico's read, failed result, lease and keep-alive: 5,257 / 2,986 /
4,616 B against today's 8,834 / 5,379 / 6,030. By entity, the read's bodies are session and link
bytes: of the bodies 4.2 lists by name (the multi-row lines and step 5 aside), the api's session
part holds 7,475 B, its group part 7,395 B and its link part 5,724 B (the gate's attribution of
each body's lines). The rest of each entity's gap is its
own work in the engine (3.2: 50,744 B in the api) and the links' and groups' life (29,105 B), the
ONE-* entity rows', which this lane does not take. What no row takes is named in 8.

## 5. The steps

Each step is one commit series on this lane's branch, measured with `scripts/size-verdict.sh`
against its merge base in the four images (nostd, pdef, api, ship), its deltas written into the
register row, landed as soon as it is ready (a step of a structural replacement), judged at the
finished replacement: the drive part's session and link cells reduced, no old path beside the
new one, no RAM grown.

1. **One wait.** The multi-row form waits as the one-face form does: `one_face_wait` puts every
   row's entry and the session's own into `WaitRows` and waits once. Deletes the multi-row
   form's wait (`pump_wait`'s lines), `seat_wait`, `gather`, `finish_wait`, `IdleWait::wait`,
   `put_session_waits`, `SeatMonitor::wait`, `SiteFacts::wait`. Images: api and peer move; the
   client already reads so (0). In two parts. 1a: the kept seat goes, so every wait over the rows
   is written anew under one take of the session's lock, as the one-face wait reads its session's
   half under one take (`Timing::own_waits`) and as a session that joins groups already waited:
   `SeatWaits`, `faces::seat_wait`, `LinkSupervisor::seat_waits`, `entries_moves`, `hold_owed`,
   the seat's reservation at the open (`seat_wait_room`), `Timing::seat_moved` and the due's
   count of the seat, `SeatTarget`, and `gather` and `finish_wait` folded into `head_wait`, their
   one caller. A steady round trip then takes the lock three times a side (the wait, the dispatch,
   the put's decision), as zenoh-pico takes its peer's mutex, its session's and its transmit
   mutex. 1b: the rows' entries put in `WaitRows` in place, as `one_face_wait` puts its one face's:
   both forms put the faces' entries (`put_face_entries`), the session's own (`Timing::own_waits`,
   one body for both), bound the wait (`wait_bound`) and make it (`wait_rows`) in the reader's
   rows, cleared as each wait begins. Deletes `IdleWait` with its `wait`, `WaitRoom`,
   `FacesWaited`, `face_waits`, `SessionLooks`, `SeatHead`, `lost_buffer`, `head_wait`,
   `LinkSupervisor::seat_into` and `Timing::seat_waits`.
2. **One turn.** `one_face_turn` walks every row the wait found, each by `row_turn`, and the
   session's port is a row of the walk (accept), its jobs and ledger `pass_books`. Deletes
   `turn_rows`, `walk_rows`, `mark_found`, `pass_reading`, `end_pass`, `session_came`,
   `session_turn`, `serve_session`, `walk_dues`; the multi-row `pump` is gone after it.
   Taken first, in two parts, as the reading of the ledger's events found (the counts a let-go
   compares lie in three crates' types, which no event site can reach the session's word from, so
   the turn keeps its compare). 2a: the rows' bound goes. A wait reads every due off the rows it
   walks (`unlent_due_us`: each row's entries and its link's word), as zenoh-pico's read task
   reads each peer, in every form; an entry is written in its row alone (`TimerEntry::set`,
   `lower`) and a link's word is lent with no bound. Deletes `RowsTimers`, `SessionTimers` with
   its `arm`, `arm_earlier`, `lower`, `walk` and `begin_walk`, `walk_dues`,
   `timers_due_us`, `due_bound`, `settle_timers`, `bound_came`, the multi-row `wait_due`,
   `DueWord::lower_bound` and the bound of `DueLend`, `DueWord::Lent` and `RowWake`. 2b: the
   cache of the session's due beside the let-go (`due_left`, `LeftDue`, `Timing::left_dues`,
   `quiet_dues`) goes: the let-go's memo alone decides whether the word is written, and a read's
   wait reads the session's timers (`Timing::own_timers_us`) under the hold it makes.
   2c, the one reader's faces turned by the claimed faces' loop (`step_lent`), is withdrawn: a
   claim and a give-back a message cost a get over 300 instructions on each side. A claim kept
   across the passes would hold the face's read slot through each wait, where a close and a
   callback's reading of the next due take it, and its row lent, which the wait passes over: it
   asks a second mark of the rows the seat's reader holds itself.
   2d, one walk: the walk that gathers the rows' entries reads their dues as it passes them
   (`face_entries`). Deletes `pass_wait_due` and the wait's second walk. 2e: a session whose
   config names no port and no scouting socket gives a wait no entry of its own but a dial's
   answer, which that walk reads off the rows, so a quiet read waits with no take of the
   session's lock. 2f: every session's entries (its ports', its scouting socket's and its wake's)
   stay in the rows from one wait to the next (`ReaderOwn::kept_ms`), so a listening session's
   quiet wait takes no lock either. They are put anew after each turn of the session, which every
   move of the links owes, and after a pass that lent a row, whose reader settles the session off
   the seat; a session that joins groups, or whose dial or port is asked at each step, keeps none.
   The wait's due is the word the last hold left: whatever falls due earlier while a read sleeps
   (a get's deadline, a replay's next turn, a job, a refused port) lowers the one value
   `Timing::quiet_due_us` takes, `ledger.next_due_us().min(timers_us)`, and wakes the read by the
   one wake kept in its rows. Deletes `Session::own_wait`, which 2e added,
   `Timing::dues` with `Dues`, and the due's reading of the ports. The whole wait with no group,
   port, dial or lock in it measured -3,256 B in the api: the most any step of this body gives.
3. **The life told at the step.** `row_turn` hands the carry the event its step read (the
   step that moved, the life's time, the open owed, a placing left, a dial owed), at the site
   that read it, as zenoh-pico's read calls `_zp_unicast_failed_result` from its failed
   process; the life's next due is written into the row's due word in the same step and read by
   the one wait. Deletes `Session::look`, `look_input`, `row_turn`'s look test.
   3a, what the life already says is read off it: its next look (`UnicastLink::wake_at`) and not a
   copy in each answer, its link's rise and not a note in the face's place, and the phase the dial
   role stands in and not a mark kept of it. An endpoint dialled beside the dial role's has its
   first dial made by its own life's first look, as every dial after it is, where a body of its own
   began it, read its refusal and told the life both; and one walk gives the endpoints their
   faces, each once, so one that refuses its dial leaves its place to the next. Every face a
   session adds asks one body for its place (`Session::free_place`). Deletes `Effects::wake_at`,
   `FaceUp::brought_up`, `Besides::look_at` and its `Due`, the endpoint arm of
   `AddedFaces::dial_face` with `Beside`, `AddedFaces::besides_dialled` and
   `AddedFaces::room_for_taken`.
   3b, what a batch asks once is asked once. A link taken off a port is written in its face's
   record and its life told, and the look that places a dial's made link places it, where a body of
   its own placed it and took the face out again. Whether a look is owed is judged in the turn
   alone (`Session::row_turn`), and the look judges no second time whether its link moved. A row's
   own time is judged once a turn (`Session::step_due`), for whether the step is owed and for what
   it serves. A standing link's due is its row's word alone: the step no longer copies it into the
   pump's due. A get is ended by the step's one reading of the clock; only an error reads it
   again. A due job is found by the one due the jobs keep. Deletes `Session::take_link` and
   `Session::drop_taken`, the walk of the ports' second judging of a refused one, and the jobs'
   second walk for their earliest due.
   This takes the two steps `docs/size/steps/look-by-events.md` (RD-1-P2)
   left after its first.
4. **The group as a row.** A group's row is stepped by `walk` and told by the carry, as a
   face's is; its second `FaceRx` goes for `RowRx`'s. Deletes `StepReads`'s `take_held` and
   `serve`, and with the group rows' consent `group_life`, `group_turn`, `step_group`,
   `group_step`. Images: api (the only measured image with `group`), ship.
5. **After stage 4.** `RowRx` reads the row's link without the second engine's `LinkSession` glue
   (`session_drive.rs`, `once_rows.rs`, `pump_rows.rs` lines in the coop's drive); with stage 5
   the row's read is the `PeerRow`'s own.

Each step's tests are the existing ones of its area by name (the read, the open, the lease, the
fan-in oracle, the group join), plus a unit test for each branch a step adds; none is written in
this note.

## 6. Risks

- **Fan-in, DEFECT 0.** The one wait must step every row it found before it waits again and keep
  a row's readiness across passes, as zenoh-pico's wait iterator sets each peer's `_pending` and
  its walk clears it only when it reads the peer (`vendor/zenoh-pico/src/transport/unicast/read.c` @
`curr_peer->_pending = false;`). A row skipped is a sample lost
  under fan-in, the defect stage 0 of the one-engine ruling closes. Step 1 lands after stage 0,
  and the fan-in oracle reads DEFECT 0 on every step.
- **Order on the writer lanes.** A control frame must not overtake the staged data on a link's
  writer lanes. The hand-outs the look makes after its lock (the answers owed, the faces told,
  the replay, the router's hold) move into `row_turn` after the step, which already writes the
  owed declarations before its input (`walk`'s `not(wz_told_at_once)` lines) and the answers a link
  had no room for (`wz_owes_answers`). Step 3 keeps that order: the step's writes, then the
  carry's hand-outs, in one row's turn; the order-fence tests run on it.
- **Deadlines.** The lease's expiry (`lease-expiry-close`, in the api), the keep-alive, the
  open's timeouts by state, the dial's retry, a group's JOIN period and the gets' timeouts are
  each a row's due word after step 3, and the wait's timeout is the least of them. A row that
  moved and did not write its word again in the same step is a lease that never expires or a
  read that never sleeps. The lease, open-timeout and get-timeout tests run on steps 1 and 3.
- **The leading reader and the driver.** `wz_leaders` (`concurrent-reads`, in the shipped DLL)
  and `driven-reader` keep their own read: `lead_read` and `leader_seat.rs`, which call
  `IdleWait` too (direct.rs:9696). Steps 1 to 4 leave those forms as they are, so the ship image
  does not grow, and the bodies they still call stay in the ship until those forms are ruled on:
  whether several threads read by the one wait (zenoh-pico has one read task per transport) is a
  decision for the owner, asked in 8.
- **RAM.** No table grows: `WaitRows` is the table both forms fill today, sized by the rows the
  build reserves; the seat's state goes with `seat_wait`.

## 7. The one-engine stages

The one-engine ruling's stages are: 0 the fan-in sample-loss defect, 1 no allocation after the
open, 2 the lwIP port, 3 the board re-verdict, 4 the second engine deleted (`SessionPump`,
`PumpCell`, `PumpSlots`, `OwnedPump`, `RouterSessionTask`, the slot profile), 5 `LinkRecord` and
`LinkSession` unfolded into `PeerRow`.

- Before stage 4: steps 1 to 4. They delete bodies of the coop engine (`wz-capi-coop`) and of
  `faces/wait.rs`, which the second engine does not call (no caller of `gather`, `finish_wait`,
  `IdleWait` or `put_session_waits` outside `wz-capi-coop` and `faces/wait.rs` at `e4e36427fe`), so
  they need nothing of stage 4. Step 1 follows stage 0 (6, fan-in). Stages 1 to 3 are independent
  of them: no step here allocates.
- After stage 4: step 5. The lines of `session_drive.rs`, `once_rows.rs` and `pump_rows.rs` that
  the coop's `RowRx` inlines serve the second engine's link body as well; they go when the
  second engine has gone, and with stage 5 the row reads its own link, as zenoh-pico's peer reads
  its `flow_state` and `flow_buff` in place.

## 8. What the coordinator decides

Decided 2026-12-19: `Session::pump`'s one-face form is the body that stays; ONE-link's row drops
`Session::pump`, `StreamFlow::receive`, `SessionState::look`,
`SessionLinkActions::dispatch_network_message_in` and `Session::seat_wait`, the last with the
multi-row form now this row's; RD-1, G0-f and G0-s2 are folded into this row, with ONE-group's
`group_life`, `issue_order` and `lookup_turn`; `one-drive-1218` is abandoned; the leading reader
reads by the one wait. The declarations' engine bodies go to the declarations' lane and the
link-life bodies to the link lane. The questions as they were asked:

- **The kept body against ONE-link.** `docs/size/steps/one-owner.md` 6.3 (ONE-link-1) plans a new
  read body on the peer row, and ONE-link's row deletes `Session::pump`, `StreamFlow::receive`,
  `SessionState::look` and `SessionLinkActions::dispatch_network_message_in`. The 2026-12-19 ruling
  keeps one existing body and writes no new one; this note keeps `Session::pump`'s one-face form
  and those three bodies as the read. Asked: ONE-link's row drops those four from its `deletes`,
  and its `Session::seat_wait`, with the multi-row form, moves to this row.
- **The read-turn rows of one-owner-1218.** RD-1 (`session_turn`, `serve_session`, `walk_dues`,
  `Timing::left_dues` and the quiet dues), the remaining steps of RD-1-P2, and the group turn's
  rows (ONE-group's `group_life`, G0-f's `step_group` and `group_step`, G0-s2's `group_turn`) are
  steps 2 to 4 here. Asked: fold them into this row, or keep them and let this row follow them
  (`after`). Until then this row names none of their bodies.
- **The earlier one-drive branch.** `one-drive-1218` (never landed, no worktree) holds an older
  note under `docs/size/steps/`, a row `DRIVE-1` and a spike that looks at a group's row by the
  face's look; its tables were read on an older main. This note replaces it; it is to be
  abandoned on the record.
- **What no row takes.** In the api's drive: the declarations' engine work (`declare_row` 3,106,
  `DirectSink::declare` 1,074, `undeclare_row_as` 827, `tell_gone` 578, `declare_filtered` 556 and
  more: 9,454 B), `issue_order` 4,353, the dial role's node lookup `lookup_turn` 896, `lend_view`
  1,333 (kept here as the read's view; its size against zenoh-pico's view is the codec's), and
  link-life bodies of 7,524 B (`drop_link` 594, `carry_left` 523, `drain_closes` 520,
  `end_links` 490, `dial::begin` 403 and more). They are no ledger; they want an entity row each.
- **The leading reader.** Whether `concurrent-reads` reads by the one wait, so that steps 1 to 4
  reach the ship's form too.
