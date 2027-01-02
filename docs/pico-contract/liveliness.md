# The contract of zenoh-pico: telling who is alive

What a program is promised of a liveliness token, of a subscriber of tokens and of a get of them.
The form of this document is `README.md`'s; the class of a clause is the verdicts of its cells and
is printed by the gate, never written here.

Subjects: `z_liveliness_declare_token`, `z_liveliness_undeclare_token`, `z_liveliness_token_drop`,
  `z_liveliness_token_options_default`, `z_liveliness_declare_subscriber`,
  `z_liveliness_declare_background_subscriber`, `z_liveliness_subscriber_options_default`,
  `z_liveliness_get`, `z_liveliness_get_options_default`

## liveliness.is-seen-while-it-lives

A token stands on the network under its key expression from its declaration until it is undeclared
or dropped, or its session is gone.

- protocol: `commons/zenoh-protocol/src/network/declare.rs` @ `pub struct DeclareToken {`,
  `commons/zenoh-protocol/src/network/declare.rs` @ `pub struct UndeclareToken {`
- documents: `vendor/zenoh-pico/include/zenoh-pico/api/liveliness.h` @
  `* is achieved, and a DELETE sample if it's lost.`,
  `vendor/zenoh-pico/tests/z_api_liveliness_test.c` @ `assert(context.token1_drop);`
- source: `vendor/zenoh-pico/src/net/liveliness.c` @
  `_z_declaration_t declaration = _z_make_decl_token(&wireexpr, id);`,
  `vendor/zenoh-pico/src/net/liveliness.c` @
  `_z_declaration_t declaration = _z_make_undecl_token(id, &wireexpr);`
- cells: `z_liveliness_declare_token [13] [bt]*`, `z_liveliness_declare_token 2 [!n]*`,
  `z_liveliness_undeclare_token 1 live`, `z_liveliness_token_drop 1 live`

## liveliness.tells-each-token-that-comes-and-goes

A subscriber of tokens is called with a put for each token under a key its own meets that comes and
with a delete for each that goes, the session's own among them. One declared in the background goes
on until its session is closed.

- protocol: `zenoh/src/api/session.rs` @
  `options: InterestOptions::KEYEXPRS + InterestOptions::TOKENS,`
- documents: `vendor/zenoh-pico/include/zenoh-pico/api/liveliness.h` @
  `called each time a liveliness token status is changed.`,
  `vendor/zenoh-pico/tests/z_api_liveliness_test.c` @ `assert(context.token2_put);`
- source: `vendor/zenoh-pico/src/session/liveliness.c` @
  `z_result_t _z_liveliness_subscription_undeclare_all(_z_session_t *zn) {`
- cells: `z_liveliness_declare_subscriber [13] [bt]*`, `z_liveliness_declare_subscriber 2 *`,
  `z_liveliness_declare_subscriber 4 live`, `z_liveliness_declare_subscriber 0 scene-own-token`,
  `z_liveliness_declare_subscriber 0 scene-own-link-to-a-group-lost`,
  `z_liveliness_declare_background_subscriber [12] [bt]*`,
  `z_liveliness_declare_background_subscriber 3 live`

## liveliness.answers-with-the-tokens-there-are

A get of tokens is answered with one reply for each token there is under a key its own meets, the
session's own among them, and is over then.

- protocol: `commons/zenoh-protocol/src/network/interest.rs` @
  `/// sent to request the transmission of all current subscriptions matching`
- documents: `vendor/zenoh-pico/include/zenoh-pico/api/liveliness.h` @
  `* Queries liveliness tokens currently on the network with a key expression intersecting with`,
  `vendor/zenoh-pico/tests/z_api_liveliness_test.c` @
  `assert(z_fifo_handler_reply_recv(z_fifo_handler_reply_loan(&handler), &reply) == Z_CHANNEL_DISCONNECTED);`
- source: `vendor/zenoh-pico/src/net/liveliness.c` @
  `_Z_INTEREST_FLAG_RESTRICTED | _Z_INTEREST_FLAG_CURRENT);`,
  `vendor/zenoh-pico/src/session/liveliness.c` @
  `ret = _z_liveliness_unregister_pending_query(zn, decl->_interest_id.value);`
- cells: `z_liveliness_get [12] [bt]*`, `z_liveliness_get 3 live`,
  `z_liveliness_get 0 scene-own-token`

## liveliness.takes-its-closure

The closure is the library's from the call on, whatever the call answers, and one that holds nothing
makes a subscriber or a get that calls nothing.

- protocol: silent
- documents: `vendor/zenoh-pico/docs/concepts.rst` @ `it takes ownership of the passed object.`
- source: `vendor/zenoh-pico/src/api/liveliness.c` @
  `z_internal_closure_sample_null(&callback->_this);`
- cells: `z_liveliness_declare_subscriber 4 [gm]*`,
  `z_liveliness_declare_background_subscriber 3 [gm]*`, `z_liveliness_get 3 [gm]*`

## liveliness.takes-back-only-what-is-held

Undeclaring or dropping a token that was moved away or never declared touches no other.

- protocol: silent
- documents: silent
- source: `vendor/zenoh-pico/src/net/liveliness.c` @
  `if (token == NULL || _Z_RC_IS_NULL(&token->_zn)) {`
- cells: `z_liveliness_undeclare_token 1 [gm]*`, `z_liveliness_token_drop 1 [gm]*`

## liveliness.asks-for-no-options

No options are the default ones, those `z_liveliness_token_options_default` and its like write.

- protocol: silent
- documents: `vendor/zenoh-pico/include/zenoh-pico/api/liveliness.h` @
  `* Constructs default value for :c:type:`,
  `vendor/zenoh-pico/include/zenoh-pico/api/liveliness.h` @
  `0 corresponds to default get request timeout.`
- source: `vendor/zenoh-pico/src/api/liveliness.c` @ `z_liveliness_get_options_default(&opt);`
- cells: `z_liveliness_declare_token 4 *`, `z_liveliness_declare_subscriber 5 *`,
  `z_liveliness_declare_background_subscriber 4 *`, `z_liveliness_get 4 *`,
  `z_liveliness_*_options_default 1 [dmz]*`

## liveliness.refuses-what-is-no-key

A key expression that holds nothing names no token, and nothing is declared or asked under it.

- protocol: `commons/zenoh-keyexpr/src/key_expr/borrowed.rs` @
  `These chunks are not allowed to be empty.`
- documents: silent
- source: `vendor/zenoh-pico/src/api/liveliness.c` @
  `return _z_declare_liveliness_token(zs, &token->_val, keyexpr);`
- cells: `z_liveliness_declare_token 3 l*`, `z_liveliness_declare_subscriber 3 l*`,
  `z_liveliness_declare_background_subscriber 2 l*`, `z_liveliness_get 2 l*`

## liveliness.is-refused-by-a-closed-session

A session that is closed or holds none takes no token, no subscriber and no get, and the closure it
was given is dropped once, inside the call.

- protocol: `zenoh/src/api/session.rs` @ `zread!(self.0.state).primitives.is_none()`
- documents: silent
- source: `vendor/zenoh-pico/src/net/liveliness.c` @ `return _Z_ERR_SESSION_CLOSED;`
- cells: `z_liveliness_declare_* 1 l*`, `z_liveliness_get 1 l*`,
  `z_liveliness_get 0 scene-closed-session`

## liveliness.refuses-a-null-it-needs

A null session, token, key expression, closure or place is refused, and nothing is declared, asked
or written. A drop of null does nothing, and a subscriber declared with no place for it is one in
the background.

- protocol: silent
- documents: `vendor/zenoh-pico/include/zenoh-pico/api/liveliness.h` @ `if declare is successful,`
- source: `vendor/zenoh-pico/src/api/liveliness.c` @
  `return z_liveliness_declare_subscriber(zs, NULL, keyexpr, callback, options);`
- cells: `z_liveliness_declare_token [123] null`, `z_liveliness_undeclare_token 1 null`,
  `z_liveliness_token_drop 1 null`, `z_liveliness_declare_subscriber [134] null`,
  `z_liveliness_declare_background_subscriber [123] null`, `z_liveliness_get [123] null`,
  `z_liveliness_*_options_default 1 null`
