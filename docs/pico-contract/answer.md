# The contract of zenoh-pico: answering queries

What a program is promised of a queryable and of the queries it is handed: which it hears, what it
may read of one, what its answers carry, and when a query is over. The form of this document is
`README.md`'s; the class of a clause is the verdicts of its cells and is printed by the gate, never
written here.

Subjects: `z_declare_queryable`, `z_declare_background_queryable`, `z_undeclare_queryable`,
  `z_queryable_drop`, `z_queryable_options_default`, `z_queryable_keyexpr`, `z_queryable_id`,
  `z_query_keyexpr`, `z_query_parameters`, `z_query_payload`, `z_query_encoding`,
  `z_query_attachment`, `z_query_source_info`, `z_query_accepts_replies`, `z_query_reply`,
  `z_query_reply_del`, `z_query_reply_err`, `z_query_reply_options_default`,
  `z_query_reply_del_options_default`, `z_query_reply_err_options_default`, `z_query_drop`

## answer.hears-the-queries-of-its-key

A queryable tells every peer the key expression it was declared under and whether it is complete,
and its callback is called once for each query whose key meets that one. One declared in the
background goes on until its session is closed.

- protocol: `commons/zenoh-protocol/src/network/declare.rs` @ `pub struct DeclareQueryable {`
- documents: `vendor/zenoh-pico/include/zenoh-pico/api/primitives.h` @
  `* Declares a queryable for a given keyexpr.`,
  `vendor/zenoh-pico/include/zenoh-pico/api/primitives.h` @
  `to proccess incoming queries until the corresponding session is closed or dropped.`,
  `vendor/zenoh-pico/tests/z_multi_queryable_test.c` @ `z_declare_queryable(`
- source: `vendor/zenoh-pico/src/net/primitives.c` @
  `_z_make_decl_queryable(&wire_expr, q._id, q._complete, _Z_QUERYABLE_DISTANCE_DEFAULT);`,
  `vendor/zenoh-pico/src/session/queryable.c` @ `qle_info->_callback(&query, qle_info->_arg);`
- cells: `z_declare_queryable [13] [bt]*`, `z_declare_queryable 2 [!n]*`,
  `z_declare_queryable 4 live`, `z_declare_background_queryable [12] [bt]*`,
  `z_declare_background_queryable 3 live`

## answer.lends-what-a-query-says

A query lends its key expression, its parameters, its payload with its encoding, its attachment and
its source, each as the node that asked stated it, and says whether it takes replies of any key.

- protocol: `zenoh/src/api/queryable.rs` @
  `/// parameters, the payload, and the attachment, if any.`
- documents: `vendor/zenoh-pico/include/zenoh-pico/api/primitives.h` @
  `* Gets a query keyexpr by aliasing it.`,
  `vendor/zenoh-pico/include/zenoh-pico/api/primitives.h` @ `* Gets a query parameters field.`,
  `vendor/zenoh-pico/tests/z_api_queryable_test.c` @
  `assert(z_query_accepts_replies(z_loan(query)) == Z_REPLY_KEYEXPR_ANY);`
- source: `vendor/zenoh-pico/src/api/api.c` @
  `const z_loaned_keyexpr_t *z_query_keyexpr(const z_loaned_query_t *query) { return &_Z_RC_IN_VAL(query)->_key; }`
- cells: `z_query_[aeks]* 1 [bt]*`, `z_query_pa* 1 [bt]*`, `z_query_parameters 2 junk`

## answer.sends-each-reply

A reply, a delete and an error are sent as they are given, any number of each, and reach the node
that asked with all their options state.

- protocol: `commons/zenoh-protocol/src/network/response.rs` @ `/// ~  ResponseBody ~ -- Payload`,
  `zenoh/src/api/queryable.rs` @
  `/// The reply to the query should be made with one of its methods:`
- documents: `vendor/zenoh-pico/include/zenoh-pico/api/primitives.h` @
  `be called multiple times to send multiple replies to a query. The reply will be considered complete when the callback`,
  `vendor/zenoh-pico/include/zenoh-pico/api/types.h` @
  `*   z_moved_bytes_t* attachment: An optional attachment to the response.`
- source: `vendor/zenoh-pico/src/net/primitives.c` @
  `if (_z_send_n_msg(zn, &z_msg, Z_RELIABILITY_RELIABLE, Z_CONGESTION_CONTROL_BLOCK, NULL) != _Z_RES_OK) {`,
  `vendor/zenoh-pico/src/protocol/codec/message.c` @
  `bool has_attachment = pshb->_is_put && _z_bytes_check(&pshb->_body._put._attachment);`
- cells: `z_query_reply* [12] [bt]*`, `z_query_reply 3 live`, `z_query_reply_err 2 live`,
  `z_query_reply_del 0 scene-attachment`

## answer.replies-under-a-key-the-query-meets

A reply under a key expression the query's own does not meet is refused where it is given, unless
the query takes replies of any key.

- protocol: `zenoh/src/api/queryable.rs` @ `which does not intersect with query`
- documents: `vendor/zenoh-pico/tests/z_api_queryable_test.c` @ `assert(ret != _Z_RES_OK);`
- source: `vendor/zenoh-pico/src/net/primitives.c` @
  `if (!query->_anyke && !_z_declared_keyexpr_intersects(&query->_key, keyexpr)) {`
- cells: `z_query_reply 0 scene-key-the-query-does-not-meet`

## answer.passes-no-part-for-the-whole

The end of a query says to the node that asked that its answer is complete, so an answer that lacks a
reply the call refused to send does not end as a whole one does.

- protocol: silent
- documents: `vendor/zenoh-pico/include/zenoh-pico/api/primitives.h` @
  `be called multiple times to send multiple replies to a query. The reply will be considered complete when the callback`
- source: `vendor/zenoh-pico/src/net/primitives.c` @
  `if (_z_send_n_msg(zn, &z_msg, Z_RELIABILITY_RELIABLE, Z_CONGESTION_CONTROL_BLOCK, NULL) != _Z_RES_OK) {`
- cells: `z_query_reply 0 scene-answer-short-of-a-reply`

## answer.ends-a-query-at-its-last-hold

A query is over when the last hold of it goes, in its callback or after it, and the node that asked
is told then, once, by a ResponseFinal.

- protocol: `commons/zenoh-protocol/src/network/response.rs` @ `/// # ResponseFinal message`,
  `zenoh/src/api/queryable.rs` @ `self.primitives.send_response_final(&mut ResponseFinal {`
- documents: `vendor/zenoh-pico/include/zenoh-pico/api/primitives.h` @
  `* This function must be called inside of a :c:type:`,
  `vendor/zenoh-pico/tests/z_api_null_drop_test.c` @ `TEST(z_owned_query_t)`
- source: `vendor/zenoh-pico/src/net/query.c` @
  `if (!_Z_RC_IS_NULL(&q->_zn) && _z_query_send_reply_final(q) != _Z_RES_OK) {`
- cells: `z_query_drop 1 *`, `z_query_drop 0 scene-held-past-its-callback`

## answer.ends-with-its-last-call

Once an undeclaration or a drop has returned, the callback runs no more and its context has been
dropped, and the peers have been told.

- protocol: `commons/zenoh-protocol/src/network/declare.rs` @ `pub struct UndeclareQueryable {`
- documents: `vendor/zenoh-pico/include/zenoh-pico/api/primitives.h` @
  `* Note that dropping queryable drops its callback.`,
  `vendor/zenoh-pico/tests/z_api_callback_drop_on_undeclare_test.c` @
  `z_undeclare_queryable(z_queryable_move(&queryable));`
- source: `vendor/zenoh-pico/src/net/primitives.c` @
  `? _z_sync_group_wait(&qle->_callback_drop_sync_group)`
- cells: `z_undeclare_queryable 1 live`, `z_queryable_drop 1 live`

## answer.takes-what-it-is-given

The closure of a queryable, and the payload, the encoding and the attachment of a reply, are the
library's from the call on, whatever the call answers. A closure that holds nothing makes a
queryable that calls nothing, and a payload that holds nothing is an empty one.

- protocol: silent
- documents: `vendor/zenoh-pico/docs/concepts.rst` @ `it takes ownership of the passed object.`
- source: `vendor/zenoh-pico/src/api/api.c` @ `z_internal_closure_query_null(&callback->_this);`,
  `vendor/zenoh-pico/src/api/api.c` @ `z_bytes_drop(payload);`
- cells: `z_declare_queryable 4 [gm]*`, `z_declare_background_queryable 3 [gm]*`,
  `z_query_reply 3 [gm]*`, `z_query_reply_err 2 [gm]*`

## answer.lends-its-key-and-its-id

A queryable lends the key expression it was declared under, and none once its session is closed, and
says the id its declaration was sent as.

- protocol: `commons/zenoh-protocol/src/core/mod.rs` @ `pub struct EntityGlobalIdProto {`
- documents: `vendor/zenoh-pico/include/zenoh-pico/api/primitives.h` @
  `* Gets the keyexpr from a queryable.`, `vendor/zenoh-pico/tests/z_api_queryable_test.c` @
  `z_keyexpr_as_view_string(z_queryable_keyexpr(z_loan(q1)), &sv1);`
- source: `vendor/zenoh-pico/src/api/api.c` @ `egid.eid = queryable->_entity_id;`
- cells: `z_queryable_keyexpr 1 [blt]*`, `z_queryable_id 1 [blt]*`

## answer.takes-back-only-what-is-held

Undeclaring or dropping a queryable that was moved away or never declared touches no other.

- protocol: silent
- documents: `vendor/zenoh-pico/tests/z_api_null_drop_test.c` @ `TEST(z_owned_queryable_t)`
- source: `vendor/zenoh-pico/src/net/primitives.c` @
  `if (qle == NULL || _Z_RC_IS_NULL(&qle->_zn)) {`
- cells: `z_undeclare_queryable 1 [gm]*`, `z_queryable_drop 1 [gm]*`

## answer.asks-for-no-options

No options are the default ones, those `z_queryable_options_default` and its like write. A member
the call cannot use is refused.

- protocol: silent
- documents: `vendor/zenoh-pico/include/zenoh-pico/api/primitives.h` @
  `z_queryable_options_t` with default values.`,
  `vendor/zenoh-pico/include/zenoh-pico/api/primitives.h` @
  `z_query_reply_options_t` with default values.`
- source: `vendor/zenoh-pico/src/api/api.c` @ `z_query_reply_options_default(&opts);`
- cells: `z_declare_queryable 5 *`, `z_declare_background_queryable 4 *`, `z_query_reply 4 *`,
  `z_query_reply_del 3 *`, `z_query_reply_err 3 *`, `z_*_options_default 1 [dmz]*`

## answer.refuses-what-is-no-key

A key expression that holds nothing names no data: no queryable is declared under it, and no reply
is sent under it.

- protocol: `commons/zenoh-keyexpr/src/key_expr/borrowed.rs` @
  `These chunks are not allowed to be empty.`
- documents: silent
- source: `vendor/zenoh-pico/src/net/primitives.c` @
  `if (!query->_anyke && !_z_declared_keyexpr_intersects(&query->_key, keyexpr)) {`
- cells: `z_declare_queryable 3 l*`, `z_declare_background_queryable 2 l*`, `z_query_reply 2 l*`, `z_query_reply_del 2 l*`

## answer.is-refused-by-a-closed-session

A session that is closed or holds none takes no queryable. A query that holds nothing, or whose
session is closed, sends no reply and lends nothing, and what the reply was given is dropped all the
same.

- protocol: `zenoh/src/api/session.rs` @ `zread!(self.0.state).primitives.is_none()`
- documents: `vendor/zenoh-pico/docs/concepts.rst` @ `it takes ownership of the passed object.`
- source: `vendor/zenoh-pico/src/api/api.c` @
  `_z_session_rc_t sess_rc = _z_session_weak_upgrade_if_open(&_Z_RC_IN_VAL(query)->_zn);`
- cells: `z_declare_*queryable 1 l*`, `z_query_[aekprs]* 1 l*`

## answer.refuses-a-null-it-needs

A null session, query, key expression, closure or place is refused, and nothing is declared, sent or
written. A drop of null does nothing, a queryable declared with no place for it is one in the
background, and a null payload is an empty one.

- protocol: silent
- documents: `vendor/zenoh-pico/include/zenoh-pico/api/primitives.h` @ `if undeclare is successful,`
- source: `vendor/zenoh-pico/src/api/api.c` @
  `return z_declare_queryable(zs, NULL, keyexpr, callback, options);`
- cells: `z_declare_queryable [1234] null`, `z_declare_background_queryable [123] null`,
  `z_undeclare_queryable 1 null`, `z_queryable_* 1 null`, `z_query_[aekprs]* 1 null`,
  `z_query_parameters 2 null`, `z_query_reply [23] null`, `z_query_reply_del 2 null`,
  `z_query_reply_err 2 null`
