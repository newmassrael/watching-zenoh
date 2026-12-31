# The contract of zenoh-pico: subscribing to data

What a program is promised of a subscriber: which data it hears, what of a peer's traffic it
survives, and when its callback is over. The form of this document is `README.md`'s; the class of a
clause is the verdicts of its cells and is printed by the gate, never written here.

Subjects: `z_declare_subscriber`, `z_declare_background_subscriber`, `z_undeclare_subscriber`,
  `z_subscriber_drop`, `z_subscriber_options_default`, `z_subscriber_keyexpr`, `z_subscriber_id`

## subscribe.hears-what-meets-its-key

A subscriber tells every peer the key expression it was declared under, and its callback is called
once for each sample whose key meets that one. One declared in the background goes on until its
session is closed.

- protocol: `commons/zenoh-protocol/src/network/declare.rs` @ `pub struct DeclareSubscriber {`,
  `zenoh/src/api/session.rs` @
  `body: DeclareBody::DeclareSubscriber(DeclareSubscriber { id, wire_expr }),`
- documents: `vendor/zenoh-pico/include/zenoh-pico/api/primitives.h` @
  `* Declares a subscriber for a given keyexpr.`,
  `vendor/zenoh-pico/include/zenoh-pico/api/primitives.h` @
  `* Declares a background subscriber for a given keyexpr. Subscriber callback will be called to process the messages,`,
  `vendor/zenoh-pico/tests/z_wildcard_subscription_test.c` @ `z_declare_subscriber(`
- source: `vendor/zenoh-pico/src/net/primitives.c` @
  `_z_declaration_t declaration = _z_make_decl_subscriber(&wire_expr, s._id);`,
  `vendor/zenoh-pico/src/session/subscription.c` @ `sub_info->_callback(&sample, sub_info->_arg);`
- cells: `z_declare_subscriber [13] [bt]*`, `z_declare_subscriber 2 [!n]*`,
  `z_declare_subscriber 4 live`, `z_declare_background_subscriber [12] [bt]*`,
  `z_declare_background_subscriber 3 live`

## subscribe.hears-all-a-message-says

A sample has everything its message carried, the attachment of a delete as that of a put.

- protocol: `commons/zenoh-protocol/src/zenoh/del.rs` @
  `pub type Attachment = zextzbuf!(0x2, false);`
- documents: silent
- source: `vendor/zenoh-pico/src/protocol/codec/message.c` @
  `case _Z_MSG_EXT_ENC_ZBUF | 0x03: {  // Attachment`
- cells: `z_declare_subscriber 0 scene-delete-attachment`

## subscribe.hears-a-key-its-peer-numbered

A peer that names a key by a number saves the wire its text and changes nothing of what a subscriber
hears. Where the link lost the message that said the key, the values after it are heard again on that
link, once the peer says the key anew.

- protocol: `commons/zenoh-protocol/src/core/wire_expr.rs` @
  `zenoh will automatically map key expressions to small integers. The mapping is automatic,`,
  `commons/zenoh-protocol/src/network/interest.rs` @
  `The INTEREST message is sent to request the transmission of current and optionally future`
- documents: silent
- source: `vendor/zenoh-pico/src/session/subscription.c` @
  `_Z_RETURN_IF_ERR(_z_get_keyexpr_from_wireexpr(zn, &out->ke, wireexpr, peer, true));`
- cells: `z_declare_subscriber 0 scene-a-key-number-never-said`

## subscribe.joins-the-fragments-of-a-message

A message cut into fragments is handed on where all of them came in order. One that is lost costs
the message it was of and no other, and a head of a number already seen changes nothing.

- protocol: `commons/zenoh-protocol/src/transport/fragment.rs` @
  `/// The [`Fragment`] message flow is the following:`,
  `io/zenoh-transport/src/unicast/universal/rx.rs` @ `// Defrag errors don't close transport`,
  `io/zenoh-transport/src/common/defragmentation.rs` @ `if sn != self.sn.get() {`
- documents: `vendor/zenoh-pico/docs/config.rst` @
  `* `Z_FRAG_MAX_SIZE`: Size of the defragmentation buffer, in bytes. Any packet bigger than this cannot be received by the node.`,
  `vendor/zenoh-pico/tests/z_test_fragment_rx.c` @ `z_declare_subscriber(`
- source: `vendor/zenoh-pico/src/transport/unicast/rx.c` @
  `if (!consecutive && _z_wbuf_len(dbuf) > 0) {`, `vendor/zenoh-pico/src/transport/unicast/rx.c` @
  `consecutive = _z_sn_consecutive(ztu->_common._sn_res, peer->_sn_rx_reliable, msg->_sn);`
- cells: `z_declare_subscriber 0 scene-f*-fragment-after-a-gap`,
  `z_declare_subscriber 0 scene-fragment-*`,
  `z_declare_subscriber 0 scene-stale-head-amid-fragments`

## subscribe.survives-what-the-protocol-defines

A message or an extension the protocol defines ends no session and costs no other message, whether
the node reads it or leaves it. What cannot be measured is refused, and nothing is made up of the
bytes behind it.

- protocol: `commons/zenoh-protocol/src/transport/frame.rs` @ `pub type QoS = zextz64!(0x1, true);`,
  `commons/zenoh-protocol/src/network/interest.rs` @ `pub type NodeId = zextz64!(0x3, true);`,
  `commons/zenoh-codec/src/common/extension.rs` @ `let body = match self.header & iext::ENC_MASK {`
- documents: silent
- source: `vendor/zenoh-pico/src/protocol/codec/transport.c` @
  `_Z_RETURN_IF_ERR(_z_msg_ext_skip_non_mandatories(zbf, 0x04));`,
  `vendor/zenoh-pico/src/protocol/codec/ext.c` @
  `z_result_t _z_msg_ext_unknown_body_decode(_z_msg_ext_body_t *body, uint8_t enc, _z_zbuf_t *zbf) {`
- cells: `z_declare_subscriber 0 scene-frame-qos`, `z_declare_subscriber 0 scene-interest-node-id`,
  `z_declare_subscriber 0 scene-reserved-extension`, `z_declare_subscriber 0 scene-transport-oam`

## subscribe.ends-with-its-last-call

Once an undeclaration or a drop has returned, the callback runs no more and its context has been
dropped, and the peers have been told.

- protocol: `commons/zenoh-protocol/src/network/declare.rs` @ `pub struct UndeclareSubscriber {`,
  `zenoh/src/api/subscriber.rs` @
  `/// Block in undeclare operation until all currently running instances of subscriber callbacks (if any) return.`
- documents: `vendor/zenoh-pico/include/zenoh-pico/api/primitives.h` @
  `* Note that dropping subscriber drops its callback.`,
  `vendor/zenoh-pico/tests/z_api_callback_drop_on_undeclare_test.c` @
  `z_undeclare_subscriber(z_subscriber_move(&subscriber));`,
  `vendor/zenoh-pico/tests/z_api_callback_drop_on_undeclare_test.c` @ `assert(arg.dropped == true);`
- source: `vendor/zenoh-pico/src/net/primitives.c` @
  `? _z_sync_group_wait(&sub->_callback_drop_sync_group)`
- cells: `z_undeclare_subscriber 1 live`, `z_subscriber_drop 1 live`

## subscribe.takes-its-closure

The closure is the library's from the call on, whatever the call answers, and one that holds nothing
makes a subscriber that calls nothing.

- protocol: silent
- documents: `vendor/zenoh-pico/docs/concepts.rst` @ `it takes ownership of the passed object.`
- source: `vendor/zenoh-pico/src/api/api.c` @ `z_internal_closure_sample_null(&callback->_this);`
- cells: `z_declare_subscriber 4 [gm]*`, `z_declare_background_subscriber 3 [gm]*`

## subscribe.lends-its-key-and-its-id

A subscriber lends the key expression it was declared under, and none once its session is closed,
and says the id its declaration was sent as.

- protocol: `commons/zenoh-protocol/src/core/mod.rs` @ `pub struct EntityGlobalIdProto {`
- documents: `vendor/zenoh-pico/include/zenoh-pico/api/primitives.h` @
  `* Gets the keyexpr from a subscriber.`, `vendor/zenoh-pico/include/zenoh-pico/api/primitives.h` @
  `* Gets the entity global Id from a subscriber.`
- source: `vendor/zenoh-pico/src/api/api.c` @
  `ret = (const z_loaned_keyexpr_t *)&_Z_RC_IN_VAL(val)->_key;`
- cells: `z_subscriber_keyexpr 1 [bl]*`, `z_subscriber_keyexpr 1 typical`,
  `z_subscriber_id 1 [bl]*`, `z_subscriber_id 1 typical`

## subscribe.takes-back-only-what-is-held

Undeclaring or dropping a subscriber that was moved away or never declared touches no other.

- protocol: silent
- documents: `vendor/zenoh-pico/tests/z_api_null_drop_test.c` @ `TEST(z_owned_subscriber_t)`
- source: `vendor/zenoh-pico/src/net/primitives.c` @
  `if (sub == NULL || _Z_RC_IS_NULL(&sub->_zn)) {`
- cells: `z_undeclare_subscriber 1 [gm]*`, `z_subscriber_drop 1 [gm]*`

## subscribe.asks-for-no-options

No options are the default ones, those `z_subscriber_options_default` writes.

- protocol: silent
- documents: `vendor/zenoh-pico/include/zenoh-pico/api/primitives.h` @
  `z_subscriber_options_t` with default values.`
- source: `vendor/zenoh-pico/src/api/api.c` @ `z_subscriber_options_default(&opt);`
- cells: `z_declare_subscriber 5 *`, `z_declare_background_subscriber 4 *`,
  `z_subscriber_options_default 1 [dmz]*`

## subscribe.refuses-what-is-no-key

A key expression that holds nothing names no data, and nothing is declared under it.

- protocol: `commons/zenoh-keyexpr/src/key_expr/borrowed.rs` @
  `These chunks are not allowed to be empty.`
- documents: silent
- source: `vendor/zenoh-pico/src/api/api.c` @
  `return _z_declare_subscriber(&sub->_val, zs, keyexpr, closure.call, closure.drop, closure.context,`
- cells: `z_declare_subscriber 3 l*`, `z_declare_background_subscriber 2 l*`

## subscribe.is-refused-by-a-closed-session

A session that is closed or holds none takes no subscriber.

- protocol: `zenoh/src/api/session.rs` @ `zread!(self.0.state).primitives.is_none()`
- documents: silent
- source: `vendor/zenoh-pico/src/session/subscription.c` @
  `if (_z_session_mutex_lock_if_open(zn) != _Z_RES_OK) {`
- cells: `z_declare_*subscriber 1 l*`

## subscribe.refuses-a-null-it-needs

A null session, subscriber, key expression, closure or place for options is refused, and nothing is
declared or written. A drop of null does nothing, and a subscriber declared with no place for it is
one in the background.

- protocol: silent
- documents: `vendor/zenoh-pico/include/zenoh-pico/api/primitives.h` @ `if undeclare is successful,`
- source: `vendor/zenoh-pico/src/api/api.c` @
  `return z_declare_subscriber(zs, NULL, keyexpr, callback, options);`
- cells: `z_declare_subscriber [1234] null`, `z_declare_background_subscriber [123] null`,
  `z_undeclare_subscriber 1 null`, `z_subscriber_* 1 null`
