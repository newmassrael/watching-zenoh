# The contract of zenoh-pico: declaring what is written and asked under

What a program is promised when it declares a key expression, a publisher or a querier, asks whether
any other node matches one, and takes the declaration back. The form of this document is
`README.md`'s; the class of a clause is the verdicts of its cells and is printed by the gate, never
written here.

Subjects: `z_declare_keyexpr`, `z_undeclare_keyexpr`, `z_declare_publisher`,
  `z_undeclare_publisher`, `z_publisher_drop`, `z_publisher_options_default`, `z_publisher_keyexpr`,
  `z_publisher_id`, `z_publisher_get_matching_status`, `z_publisher_declare_matching_listener`,
  `z_publisher_declare_background_matching_listener`, `z_declare_querier`, `z_undeclare_querier`,
  `z_querier_drop`, `z_querier_options_default`, `z_querier_keyexpr`, `z_querier_id`,
  `z_querier_get_matching_status`, `z_querier_declare_matching_listener`,
  `z_querier_declare_background_matching_listener`, `z_undeclare_matching_listener`,
  `z_matching_listener_drop`

## declare.gives-a-key-a-number

Declaring a key expression tells every peer the number that stands for it from then on, and
undeclaring it takes the number back once the last hold of it goes. Until then both name the same
data.

- protocol: `commons/zenoh-protocol/src/network/declare.rs` @ `pub struct DeclareKeyExpr {`,
  `commons/zenoh-protocol/src/network/declare.rs` @ `pub struct UndeclareKeyExpr {`
- documents: `vendor/zenoh-pico/include/zenoh-pico/api/primitives.h` @
  `* Declares a keyexpr, so that it is mapped on a numerical id.`,
  `vendor/zenoh-pico/include/zenoh-pico/api/primitives.h` @ `if undeclare is successful,`
- source: `vendor/zenoh-pico/src/net/primitives.c` @
  `_z_declaration_t declaration = _z_make_decl_keyexpr(*out_id, &expr);`,
  `vendor/zenoh-pico/src/net/primitives.c` @
  `_z_declaration_t declaration = _z_make_undecl_keyexpr(rid);`
- cells: `z_declare_keyexpr [13] [bt]*`, `z_declare_keyexpr 2 [!n]*`, `z_undeclare_keyexpr 1 [bt]*`,
  `z_undeclare_keyexpr 2 live`

## declare.asks-its-peers-who-matches

A publisher or a querier asks each peer, by an Interest in its key expression, which subscribers or
queryables it holds now and which it comes to hold, so what nobody asked for need not be sent.

- protocol: `commons/zenoh-protocol/src/network/interest.rs` @
  `/// The INTEREST message is sent to request the transmission of current and optionally future`,
  `zenoh/src/api/session.rs` @ `options: InterestOptions::KEYEXPRS + InterestOptions::SUBSCRIBERS,`
- documents: `vendor/zenoh-pico/include/zenoh-pico/api/primitives.h` @
  `* Declares a publisher for a given keyexpr.`,
  `vendor/zenoh-pico/include/zenoh-pico/api/primitives.h` @ `if declare is successful, `
- source: `vendor/zenoh-pico/src/api/api.c` @
  `_z_write_filter_create(zs, &pub->_val._filter, &pub->_val._key, _Z_INTEREST_FLAG_SUBSCRIBERS,`,
  `vendor/zenoh-pico/src/api/api.c` @
  `_z_write_filter_create(zs, &querier->_val._filter, &querier->_val._key, _Z_INTEREST_FLAG_QUERYABLES,`
- cells: `z_declare_publisher [13] [bt]*`, `z_declare_publisher 2 [!n]*`,
  `z_declare_querier [13] [bt]*`, `z_declare_querier 2 [!n]*`

## declare.takes-back-what-it-asked

Undeclaring a publisher or a querier, or dropping it, ends its Interest at every peer that was told
of it, a client's and a peer's alike.

- protocol: `zenoh/src/api/session.rs` @
  `// Before calling forget_publishers(key_expr), check if this was the last one.`,
  `commons/zenoh-protocol/src/network/interest.rs` @ `///     | INTEREST FINAL    |`
- documents: `vendor/zenoh-pico/include/zenoh-pico/api/primitives.h` @
  `* Undeclares the publisher.`, `vendor/zenoh-pico/tests/z_api_null_drop_test.c` @
  `TEST(z_owned_publisher_t)`
- source: `vendor/zenoh-pico/src/net/primitives.c` @
  `// Build the declare message to send on the wire (only needed in client mode or multicast transport)`
- cells: `z_*_drop 0 scene-peer-of-a-router`, `z_undeclare_publisher 0 scene-peer-of-a-router`,
  `z_undeclare_publisher 1 live`, `z_undeclare_querier 1 live`, `z_publisher_drop 1 live`,
  `z_querier_drop 1 live`

## declare.says-whether-any-matches

The matching status says whether a subscriber of the publisher's key expression, or a queryable the
querier's target can take, is there now, by the last thing each peer said of it.

- protocol: `zenoh/src/api/matching.rs` @
  `/// A struct that indicates if there exist entities matching the key expression.`,
  `zenoh/src/api/session.rs` @ `state.remote_subscribers.insert(m.id, expr.clone());`
- documents: `vendor/zenoh-pico/include/zenoh-pico/api/primitives.h` @
  `* Gets publisher matching status - i.e. if there are any subscribers matching its key expression.`,
  `vendor/zenoh-pico/tests/z_api_matching_test.c` @
  `assert(_check_publisher_status(&pub, z_loan_mut(s1), z_loan_mut(s2), true));`
- source: `vendor/zenoh-pico/src/api/api.c` @
  `matching_status->matching = !_z_write_filter_active(&publisher->_filter);`
- cells: `z_*_get_matching_status 1 [bt]*`, `z_*_get_matching_status 2 valid`,
  `z_publisher_get_matching_status 0 scene-redeclared-id`

## declare.tells-each-change-of-matching

A matching listener is told when the first match comes and when the last goes, and nothing in
between. One that is owned is told until it is undeclared or dropped, one in the background until
its publisher or querier goes.

- protocol: `zenoh/src/api/matching.rs` @
  `/// A listener that sends notifications when the [`MatchingStatus`] of a`
- documents: `vendor/zenoh-pico/include/zenoh-pico/api/primitives.h` @
  `called every time the matching status of the publisher changes (If last subscriber disconnects or when the first`,
  `vendor/zenoh-pico/tests/z_api_matching_test.c` @
  `assert(_context_wait(&context, UNMATCH, DEFAULT_TIMEOUT_S));`
- source: `vendor/zenoh-pico/src/net/matching.c` @
  `return _z_write_filter_ctx_add_callback(_Z_RC_IN_VAL(ctx), *listener_id, &c);`,
  `vendor/zenoh-pico/src/net/matching.c` @
  `_z_write_filter_ctx_remove_callback(_Z_RC_IN_VAL(&write_filter), listener->_id);`
- cells: `z_*_matching_listener 1 [bt]*`, `z_*_declare_matching_listener 2 [gjl]*`,
  `z_*_matching_listener [23] live`, `z_undeclare_matching_listener 1 live`,
  `z_matching_listener_drop 1 live`

## declare.takes-its-closure

The closure of a matching listener is the library's from the call on, and one that holds nothing is
a listener that is told nothing.

- protocol: silent
- documents: `vendor/zenoh-pico/include/zenoh-pico/api/primitives.h` @
  `* listener's callback will be automatically dropped when the publisher is dropped. callback: A closure that will be`,
  `vendor/zenoh-pico/docs/concepts.rst` @ `it takes ownership of the passed object.`
- source: `vendor/zenoh-pico/src/net/matching.c` @
  `*callback = (_z_closure_matching_status_t){NULL, NULL, NULL};`
- cells: `z_*_declare_matching_listener 3 [gm]*`, `z_*_declare_background_matching_listener 2 [gm]*`

## declare.lends-its-key-and-its-id

A publisher and a querier lend the key expression they were declared under and say the id their
samples and queries are sent as.

- protocol: `commons/zenoh-protocol/src/core/mod.rs` @ `pub struct EntityGlobalIdProto {`
- documents: `vendor/zenoh-pico/include/zenoh-pico/api/primitives.h` @
  `* Gets the keyexpr from a publisher.`, `vendor/zenoh-pico/include/zenoh-pico/api/primitives.h` @
  `* Gets the entity global Id from a publisher.`
- source: `vendor/zenoh-pico/src/api/api.c` @ `egid.eid = (uint32_t)publisher->_id;`
- cells: `z_publisher_keyexpr 1 typical`, `z_publisher_keyexpr 1 boundary`,
  `z_querier_keyexpr 1 [bt]*`, `z_*_id 1 [bt]*`, `z_*_keyexpr 0 scene-session-dropped`

## declare.takes-back-only-what-is-held

Undeclaring or dropping what was moved away or never declared does nothing to any other declaration,
and a second drop is none.

- protocol: silent
- documents: `vendor/zenoh-pico/tests/z_api_null_drop_test.c` @ `TEST(z_owned_publisher_t)`
- source: `vendor/zenoh-pico/src/net/primitives.c` @
  `if (pub == NULL || _Z_RC_IS_NULL(&pub->_zn)) {`, `vendor/zenoh-pico/src/api/api.c` @
  `if (_Z_RC_IS_NULL(declaration)) {`
- cells: `z_undeclare_[pqm]* 1 [gm]*`, `z_undeclare_keyexpr 2 [gm]*`, `z_publisher_drop 1 [gm]*`,
  `z_querier_drop 1 [gm]*`, `z_matching_listener_drop 1 [gm]*`

## declare.asks-for-no-options

No options are the default ones, those `z_publisher_options_default` and its like write. A member
the declaration cannot use is refused as it is, on a session whose link is lost too.

- protocol: silent
- documents: `vendor/zenoh-pico/include/zenoh-pico/api/primitives.h` @
  `z_publisher_options_t` with default values.`,
  `vendor/zenoh-pico/include/zenoh-pico/api/primitives.h` @ `Constructs the default value for :c:type:`
- source: `vendor/zenoh-pico/src/api/api.c` @ `z_publisher_options_default(&opt);`
- cells: `z_declare_publisher 4 *`, `z_declare_querier 4 *`, `z_*_options_default 1 [dmz]*`,
  `z_declare_* 0 scene-unnamed-congestion-on-lost-link`

## declare.refuses-what-is-no-key

A key expression that holds nothing names no data, and nothing is declared under it.

- protocol: `commons/zenoh-keyexpr/src/key_expr/borrowed.rs` @
  `These chunks are not allowed to be empty.`
- documents: silent
- source: `vendor/zenoh-pico/src/api/api.c` @
  `return _z_declared_keyexpr_declare(zs, &key->_val, keyexpr);`
- cells: `z_declare_* 3 live-empty`, `z_declare_* 3 loan-of-gravestone`

## declare.is-refused-by-a-closed-session

A session that is closed takes no declaration, and a publisher, a querier or a session that holds
none is refused with a negative value or answers as one that says nothing: no id, no match.

- protocol: `zenoh/src/api/session.rs` @ `zread!(self.0.state).primitives.is_none()`
- documents: silent
- source: `vendor/zenoh-pico/src/net/primitives.c` @
  `return _z_session_is_closed(zn) ? _Z_ERR_SESSION_CLOSED : _Z_RES_OK;`,
  `vendor/zenoh-pico/src/api/api.c` @ `egid = _z_entity_global_id_null();`
- cells: `z_* 1 live-empty`, `z_* 1 loan-of-gravestone`

## declare.refuses-a-null-it-needs

A null session, publisher, querier, key expression, closure or place is refused, and nothing is
declared or written. A drop of null does nothing, and a matching listener with no place for it is
one in the background.

- protocol: silent
- documents: silent
- source: `vendor/zenoh-pico/src/api/api.c` @
  `return z_publisher_declare_matching_listener(publisher, NULL, callback);`
- cells: `z_* 1 null`, `z_declare_* [23] null`, `z_undeclare_keyexpr 2 null`,
  `z_*_matching_listener [23] null`, `z_*_get_matching_status 2 null`
