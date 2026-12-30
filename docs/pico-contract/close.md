# The contract of zenoh-pico: closing a session

What a program is promised when it closes a session or drops the last hold of one. The form of this
document is `README.md`'s; the class of a clause is the verdicts of its cells and is printed by the
gate, never written here.

Subjects: `z_close`, `z_session_drop`, `z_session_is_closed`

## close.ends-the-session

A close ends the session it is given and answers 0, and `z_session_is_closed` says so from the call
of the close on, while the close still waits.

- protocol: `zenoh/src/api/session.rs` @ `zread!(self.0.state).primitives.is_none()`
- documents: `vendor/zenoh-pico/include/zenoh-pico/api/primitives.h` @ `* Closes a Zenoh session.`,
  `vendor/zenoh-pico/include/zenoh-pico/api/primitives.h` @ `if close is successful`,
  `vendor/zenoh-pico/include/zenoh-pico/api/primitives.h` @ `if session is closed`
- source: `vendor/zenoh-pico/src/session/utils.c` @
  `_z_atomic_bool_store(&zn->_is_closed, true, _z_memory_order_release);`
- cells: `z_close 1 typical`, `z_close 1 boundary`, `z_session_is_closed 1 typical`,
  `z_session_is_closed 1 boundary`, `z_session_is_closed 0 scene-asked-while-the-close-waits`

## close.tells-its-peers

A close sends each peer a Close, so the peer lets the session go then and not at the end of its
lease.

- protocol: `commons/zenoh-protocol/src/transport/close.rs` @
  `///     2) at any time to arbitrarily close the transport with the corresponding zenoh node.`,
  `io/zenoh-transport/src/unicast/universal/transport.rs` @ `let msg: TransportMessage = Close {`
- documents: silent
- source: `vendor/zenoh-pico/src/session/utils.c` @
  `z_result_t _z_session_close(_z_session_t *zn) {`
- cells: `z_close 0 scene-told-peer`

## close.loses-nothing-that-was-put

What the session took before the close reaches its peers, though a peer's bytes lie unread as the
link ends.

- protocol: `io/zenoh-transport/src/unicast/universal/link.rs` @
  `// Drain the transmission pipeline and write remaining bytes on the wire`
- documents: silent
- source: `vendor/zenoh-pico/src/link/transport/tcp/tcp_posix.c` @ `shutdown(sock->_fd, SHUT_RDWR);`
- cells: `z_close 0 scene-peer-unread`

## close.leaves-no-callback-running

Once a close has returned no callback of the session runs or will run, and the context of each
closure it held has been dropped.

- protocol: silent
- documents: `vendor/zenoh-pico/tests/z_api_callback_drop_on_undeclare_test.c` @
  `assert(z_close(z_session_loan_mut(&session1), NULL) == Z_OK);`
- source: `vendor/zenoh-pico/src/session/utils.c` @ `// no more callbacks will be running`,
  `vendor/zenoh-pico/src/session/utils.c` @ `_z_sync_group_wait(&zn->_callback_drop_sync_group);`
- cells: `z_close 0 scene-callback-running`

## close.closes-once

A session that is closed, or holds none, closes again with 0 and says it is closed.

- protocol: silent
- documents: `vendor/zenoh-pico/include/zenoh-pico/api/primitives.h` @ `if close is successful`
- source: `vendor/zenoh-pico/src/api/api.c` @ `if (_Z_RC_IS_NULL(zs)) {`
- cells: `z_close 1 live-empty`, `z_close 1 loan-of-gravestone`, `z_session_is_closed 1 live-empty`,
  `z_session_is_closed 1 loan-of-gravestone`, `z_close 1 aliased`

## close.follows-the-last-hold

Dropping an owned session closes it and leaves it holding nothing, and one that held nothing already
is left alone.

- protocol: `zenoh/src/api/session.rs` @ `if let Err(error) = self.close().wait() {`
- documents: `vendor/zenoh-pico/tests/z_api_null_drop_test.c` @ `TEST(z_owned_session_t)`
- source: `vendor/zenoh-pico/src/api/api.c` @ `_z_session_rc_drop(&zs->_this._rc);`
- cells: `z_session_drop 1 gravestone`, `z_session_drop 1 live`, `z_session_drop 1 moved-from`

## close.asks-for-no-options

The options of a close hold nothing it reads, so none, the default ones and zeroed ones are the
same.

- protocol: silent
- documents: `vendor/zenoh-pico/include/zenoh-pico/api/primitives.h` @
  `options: Pointer to a :c:type:` z_close_options_t` to configure the operation.`
- source: `vendor/zenoh-pico/src/api/api.c` @ `_ZP_UNUSED(options);`
- cells: `z_close 2 *`

## close.refuses-a-null-it-needs

A null session is refused by the close and by the question, and a drop of null does nothing.

- protocol: silent
- documents: silent
- source: `vendor/zenoh-pico/src/api/api.c` @
  `bool z_session_is_closed(const z_loaned_session_t *zs) { return _z_session_is_closed(_Z_RC_IN_VAL(zs)); }`
- cells: `z_close 1 null`, `z_session_is_closed 1 null`, `z_session_drop 1 null`
