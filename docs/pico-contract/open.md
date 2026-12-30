# The contract of zenoh-pico: opening a session

What a program is promised when it opens a session, and what of the link under it: which endpoint it
is opened over, the terms agreed with its peer, and how long it stands. The form of this document is
`README.md`'s; the class of a clause is the verdicts of its cells and is printed by the gate, never
written here.

Subjects: `z_open`, `z_open_options_default`, `zp_start_read_task`, `zp_stop_read_task`,
  `zp_read_task_is_running`, `zp_start_lease_task`, `zp_stop_lease_task`,
  `zp_task_read_options_default`, `zp_task_lease_options_default`

## open.opens-a-session

An open of a config makes a session and answers 0 once a link of it is up. The config is the
library's from the call on.

- protocol: `io/zenoh-transport/src/unicast/establishment/open.rs` @
  `state.transport.batch_size = state.transport.batch_size.min(init_ack.batch_size);`
- documents: `vendor/zenoh-pico/include/zenoh-pico/api/primitives.h` @ `* Opens a Zenoh session.`,
  `vendor/zenoh-pico/include/zenoh-pico/api/primitives.h` @ `if open is successful`,
  `vendor/zenoh-pico/docs/concepts.rst` @ `it takes ownership of the passed object.`
- source: `vendor/zenoh-pico/src/api/api.c` @ `ret = _z_open(&zs->_rc, cfg, &zid);`
- cells: `z_open 1 [!n]*`, `z_open 2 live`

## open.tries-its-endpoints-in-turn

The endpoints a client is to connect to are alternatives: each is tried until one opens or the time
the config allows is over, and one that answers nothing takes no more of it than that. A host whose
name does not resolve now is tried again as any other that failed.

- protocol: `zenoh/src/net/runtime/orchestrator.rs` @
  `let e = zerror!("Unable to connect to any of {:?}! ", peers);`
- documents: `vendor/zenoh-pico/docs/config.rst` @
  `In client mode, configured connect locators are alternatives.`,
  `vendor/zenoh-pico/docs/config.rst` @
  `Zenoh-Pico tries them until one succeeds or the configured timeout expires.`
- source: `vendor/zenoh-pico/src/net/session.c` @
  `if (!_z_backoff_sleep(&now, timeout_ms, &sleep_ms)) {`
- cells: `z_open 0 scene-silent-endpoint-first`, `z_open 0 scene-unresolved-host`

## open.refuses-an-endpoint-it-cannot-read

An endpoint whose text names no link or no host is a fault of the config, and the open that meets
one is refused by its own code, whatever stands beside it.

- protocol: `commons/zenoh-protocol/src/core/endpoint.rs` @
  `Endpoints must be of the form <protocol>/<address>[?<metadata>][#<config>]`
- documents: `vendor/zenoh-pico/include/zenoh-pico/utils/result.h` @
  `_Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN = -92,`
- source: `vendor/zenoh-pico/src/net/session.c` @ `peer->_state = _Z_PENDING_PEER_STATE_FAILED;`,
  `vendor/zenoh-pico/src/link/endpoint.c` @ `host_start = _z_cptr_char_offset(host_start, 1);`
- cells: `z_open 0 scene-a-host-*`, `z_open 0 scene-an-endpoint-*`

## open.reads-each-key-as-stated

A value of the config is read under its own key alone, whole, and in any order, and a key of an
endpoint its link does not know hides none of those after it. A number that is no number is refused.

- protocol: `commons/zenoh-protocol/src/core/parameters.rs` @
  `iter(s).find(|(key, _)| *key == k).map(|(_, value)| value)`
- documents: `vendor/zenoh-pico/include/zenoh-pico/config.h.in` @ `* A locator to listen on.`
- source: `vendor/zenoh-pico/src/collections/hashmap.c` @
  `return _z_list_find(map->_vals[idx], map->_f_equals, &e);`,
  `vendor/zenoh-pico/src/protocol/config.c` @ `if (found == false) {`
- cells: `z_open 0 scene-a-key-of-the-listen-keys-bucket`, `z_open 0 scene-*unread-key`,
  `z_open 0 scene-unreadable-*`

## open.keeps-a-links-own-timeout

The time an endpoint states for its link is how long one read of it waits, where the program does
the reading.

- protocol: silent
- documents: silent
- source: `vendor/zenoh-pico/src/link/unicast/tcp.c` @ `tout = (uint32_t)strtoul(tout_as_str, NULL, 10);`
- cells: `z_open 0 scene-[es]*-link-timeout`

## open.agrees-the-terms-with-its-peer

Each side states its batch, its resolutions and its extensions, and the session runs under the
smaller of the two batches. A size left out has the value the protocol gives it. Terms wider than
were offered end the handshake, and the peer is told so.

- protocol: `commons/zenoh-protocol/src/transport/init.rs` @
  `//! - S: Size params    If S==1 then size parameters are exchanged`,
  `commons/zenoh-protocol/src/transport/close.rs` @
  `///     1) in response to an INIT or OPEN message which are not accepted;`
- documents: `vendor/zenoh-pico/include/zenoh-pico/protocol/definitions/transport.h` @
  `1) in response to an OPEN message which is not accepted;`,
  `vendor/zenoh-pico/include/zenoh-pico/protocol/definitions/transport.h` @
  `- Z: Extensions   if Z==1 then zenoh extensions will follow.`
- source: `vendor/zenoh-pico/src/transport/unicast/transport.c` @
  `if (iam._body._init._batch_size <= param->_batch_size) {`
- cells: `z_open 0 scene-unstated-batch`, `z_open 0 scene-init-ack-no-extension`,
  `z_open 0 scene-refused-answer`

## open.knows-whom-it-opened-with

The peer of a session is another node, which said an id, and the one that answers with the cookie is
the one the cookie was given to.

- protocol: `io/zenoh-transport/src/unicast/manager.rs` @ `if config.zid == self.zid() {`,
  `commons/zenoh-protocol/src/transport/open.rs` @
  `//! (**)    The cookie MUST be the same received in the`
- documents: `vendor/zenoh-pico/include/zenoh-pico/protocol/definitions/transport.h` @
  `The cookie MUST be the same received in the`
- source: `vendor/zenoh-pico/src/transport/unicast/transport.c` @
  `param->_remote_zid = iam._body._init._zid;`
- cells: `z_open 0 scene-own-id`, `z_open 0 scene-peer-of-a-zero-id`,
  `z_open 0 scene-foreign-cookie`

## open.holds-a-peer-for-the-lease-it-said

A peer that says nothing for the lease its own Open stated is let go then, not before and not a turn
later.

- protocol: `commons/zenoh-protocol/src/transport/open.rs` @
  `//! %     lease     % -- Lease period of the sender of the OPEN message`,
  `io/zenoh-transport/src/unicast/universal/link.rs` @ `lease_tracker.reset();`
- documents: `vendor/zenoh-pico/docs/config.rst` @
  `* `Z_TRANSPORT_LEASE`: Maximum time without receiving messages from a connection before closing it, in milliseconds.`
- source: `vendor/zenoh-pico/src/transport/unicast/lease.c` @ `return !peer->common._received;`
- cells: `z_open 0 scene-accepted-lease`, `z_open 0 scene-dialled-lease`, `z_open 0 scene-dead-peer`

## open.says-it-is-alive

A link that has nothing to send says so often enough that its peer hears it within the lease,
whatever the program is doing, and one that nobody dialled has nobody to tell.

- protocol: `commons/zenoh-protocol/src/transport/keepalive.rs` @
  `/// The [`KeepAlive`] message SHOULD be sent periodically to avoid the expiration of the`,
  `commons/zenoh-protocol/src/transport/keepalive.rs` @
  `///       interval between two subsequent [`KeepAlive`] messages SHOULD be set to one fourth of`
- documents: `vendor/zenoh-pico/docs/config.rst` @
  `* `Z_TRANSPORT_LEASE_EXPIRE_FACTOR`: Ratio used to calculate the interval for sending keep alive messages.`
- source: `vendor/zenoh-pico/src/transport/unicast/lease.c` @ `if (!ztu->_common._transmitted) {`,
  `vendor/zenoh-pico/src/runtime/background_executor.c` @
  `_z_executor_status_t res = _z_executor_spin(&be->_executor);`
- cells: `z_open 0 scene-callback-past-the-lease`, `z_open 0 scene-keep-alive-after-a-send`,
  `z_open 0 scene-listener-keep-alive`

## open.dials-again-when-its-link-is-lost

A client whose link is lost dials it again until it has one, whatever a dial before ended with, and
a peer lets the lost node go.

- protocol: `zenoh/src/net/runtime/orchestrator.rs` @
  `Unable to connect to configured peer {}! {}. Retry in {:?}.`
- documents: `vendor/zenoh-pico/docs/config.rst` @
  `* `Z_FEATURE_AUTO_RECONNECT`: (DEFAULT: ON) Toggle the auto reconnection feature.`,
  `vendor/zenoh-pico/tests/connection_restore.py` @ `ROUTER_INIT_TIMEOUT_S`
- source: `vendor/zenoh-pico/src/net/session.c` @ `Reopen failed, will not retry`,
  `vendor/zenoh-pico/src/transport/unicast/lease.c` @ `if (mode == Z_WHATAMI_CLIENT) {`
- cells: `z_open 0 scene-lost-link-of-a-peer`, `z_open 0 scene-redial-refused`

## open.loses-no-packet-it-read

Every message of every packet that came in is handled once, however many packets one read brought
and however many the program asked for.

- protocol: `io/zenoh-transport/src/unicast/universal/rx.rs` @ `while !batch.is_empty() {`
- documents: `vendor/zenoh-pico/include/zenoh-pico/api/types.h` @
  `Read a single packet instead of the whole buffer`
- source: `vendor/zenoh-pico/src/transport/unicast/read.c` @ `_z_zbuf_reset(&ztu->_common._zbuf);`,
  `vendor/zenoh-pico/src/transport/unicast/rx.c` @
  `_z_zbuf_t zbuf = _z_zbuf_view(&ztu->_common._zbuf, to_read);`
- cells: `z_open 0 scene-packets-together`, `z_open 0 scene-single-read`

## open.ends-each-query-it-is-asked

A query the session cannot route, whose key is a number no declaration gave, is ended with its
ResponseFinal like any other, so the node that asked does not wait out its time limit.

- protocol: `zenoh/src/net/routing/dispatcher/queries.rs` @ `Route query with unknown scope`,
  `commons/zenoh-protocol/src/network/response.rs` @ `/// # ResponseFinal message`
- documents: silent
- source: `vendor/zenoh-pico/src/session/queryable.c` @
  `_Z_CLEAN_RETURN_IF_ERR(_z_session_queryable_get_infos(zn, &qle_infos, q_key, peer), _z_wireexpr_clear(q_key);`
- cells: `z_open 0 scene-query-on-an-undeclared-id`

## open.runs-its-own-tasks

The library reads and keeps its links by a thread of its own from the open on, unless its options
say not to. The calls that start and stop the reading do so and answer 0, those for the leases have
nothing left to do, and the question says whether the thread runs.

- protocol: silent
- documents: `vendor/zenoh-pico/include/zenoh-pico/api/primitives.h` @
  `* Deprecated, if Z_FEATURE_MULTI_THREAD is enabled background tasks are now started automatically when session is`,
  `vendor/zenoh-pico/include/zenoh-pico/api/primitives.h` @ `if task started successfully,`,
  `vendor/zenoh-pico/include/zenoh-pico/api/primitives.h` @ `if task stopped successfully,`
- source: `vendor/zenoh-pico/src/api/api.c` @
  `return _z_background_executor_start(&_Z_RC_IN_VAL(zs)->_runtime, options == NULL ? NULL : options->task_attributes);`,
  `vendor/zenoh-pico/src/api/api.c` @
  `return _z_background_executor_is_running(&_Z_RC_IN_VAL(zs)->_runtime);`
- cells: `zp_* 1 typical`, `zp_* 1 boundary`, `zp_* 1 aliased`, `zp_start_*_task 2 *`

## open.asks-for-no-options

No options are the default ones, those `z_open_options_default` and its like write.

- protocol: silent
- documents: `vendor/zenoh-pico/include/zenoh-pico/api/primitives.h` @
  `z_open_options_t` with default value.`
- source: `vendor/zenoh-pico/src/api/api.c` @ `z_open_options_default(&opts);`
- cells: `z_open 3 *`, `z_open_options_default 1 [dmz]*`, `zp_task_*_options_default 1 [dmz]*`

## open.refuses-a-config-or-a-session-that-holds-none

A config that was moved away or never held one opens nothing, and the tasks of a session that is
closed or holds none are not started. Stopping them is no fault, and they are not running.

- protocol: silent
- documents: `vendor/zenoh-pico/include/zenoh-pico/api/primitives.h` @
  `if task started successfully,`
- source: `vendor/zenoh-pico/src/api/api.c` @ `_z_id_t zid = _z_session_get_zid(cfg);`
- cells: `z_open 2 gravestone`, `z_open 2 moved-from`, `zp_* 1 live-empty`,
  `zp_* 1 loan-of-gravestone`

## open.refuses-a-null-it-needs

A null place for the session, config, session or place for options is refused, and nothing is opened
or written.

- protocol: silent
- documents: silent
- source: `vendor/zenoh-pico/src/api/api.c` @ `_Z_ERROR("A valid config is missing.");`
- cells: `z_open [12] null`, `z_open_options_default 1 null`, `zp_* 1 null`
