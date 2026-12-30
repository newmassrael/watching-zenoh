# The contract of zenoh-pico: put and delete

What a program is promised when it puts or deletes data, on a session or through a publisher it
declared. The form of this document is `README.md`'s; the class of a clause is the verdicts of its
cells and is printed by the gate, never written here.

Subjects: `z_put`, `z_delete`, `z_publisher_put`, `z_publisher_delete`, `z_put_options_default`,
  `z_delete_options_default`, `z_publisher_put_options_default`,
  `z_publisher_delete_options_default`, `z_priority_default`, `z_reliability_default`,
  `Z_CONGESTION_CONTROL_BLOCK`, `Z_CONGESTION_CONTROL_DROP`, `Z_PRIORITY_REAL_TIME`,
  `Z_PRIORITY_INTERACTIVE_HIGH`, `Z_PRIORITY_INTERACTIVE_LOW`, `Z_PRIORITY_DATA_HIGH`,
  `Z_PRIORITY_DATA`, `Z_PRIORITY_DATA_LOW`, `Z_PRIORITY_BACKGROUND`, `Z_RELIABILITY_RELIABLE`,
  `Z_RELIABILITY_BEST_EFFORT`, `Z_LOCALITY_ANY`, `Z_LOCALITY_SESSION_LOCAL`, `Z_LOCALITY_REMOTE`

## put.leaves-under-its-key

A put sends its payload, and a delete the word that the data is gone, once under the key expression
it names, on every link of the session.

- protocol: `commons/zenoh-protocol/src/network/push.rs` @
  `/// - N: Named          If N==1 then the key expr has name/suffix`,
  `commons/zenoh-protocol/src/zenoh/put.rs` @ `///  ~ pl: <u8;z32>  ~  -- Payload`,
  `commons/zenoh-protocol/src/zenoh/del.rs` @ `///  |Z|X|T|   DEL   |`
- documents: `vendor/zenoh-pico/include/zenoh-pico/api/primitives.h` @
  `* Puts data for a given keyexpr.`, `vendor/zenoh-pico/include/zenoh-pico/api/primitives.h` @
  `* Deletes data for a given keyexpr.`
- source: `vendor/zenoh-pico/src/api/api.c` @
  `ret = _z_write(_Z_RC_IN_VAL(zs), keyexpr, payload_bytes, encoding, Z_SAMPLE_KIND_PUT, opt.congestion_control,`
- cells: `z_put 1 typical`, `z_put 1 boundary`, `z_put 2 typical`, `z_put 2 boundary`,
  `z_delete 1 typical`, `z_delete 1 boundary`, `z_delete 2 typical`, `z_delete 2 boundary`,
  `z_publisher_* 1 typical`, `z_publisher_* 1 boundary`

## put.needs-no-word-of-a-subscriber

A put through a publisher is sent though no peer has declared a subscriber yet: that a peer has not
told is no proof that nobody listens.

- protocol: `commons/zenoh-protocol/src/network/interest.rs` @ `///     |     DECL FINAL    |`
- documents: `vendor/zenoh-pico/include/zenoh-pico/api/primitives.h` @
  `* Puts data for the keyexpr bound to the given publisher.`
- source: `vendor/zenoh-pico/src/net/filtering.c` @ `ctx->state = WRITE_FILTER_ACTIVE;`
- cells: `z_publisher_put 0 scene-group-nobody-declared`, `z_publisher_put 0 scene-untold-peer`

## put.takes-what-is-moved

The payload, the encoding and the attachment a call is handed are the library's from the call on,
whatever the call answers, and a payload that is null or was moved away is an empty one.

- protocol: silent
- documents: `vendor/zenoh-pico/docs/concepts.rst` @ `it takes ownership of the passed object.`,
  `vendor/zenoh-pico/docs/concepts.rst` @ `are consumed by the ` z_publisher_put` function`
- source: `vendor/zenoh-pico/src/api/api.c` @ `z_bytes_drop(payload);`
- cells: `z_put 3 *`, `z_publisher_put 2 *`, `z_publisher_put 0 scene-null-encoding`

## put.answers-what-came-of-it

The answer is 0 where the session took the message for every link it has, none included, and
negative where a link did not take it or the session is closed.

- protocol: silent
- documents: `vendor/zenoh-pico/include/zenoh-pico/api/primitives.h` @
  `if put operation is successful`
- source: `vendor/zenoh-pico/src/net/primitives.c` @ `ret = _Z_ERR_TRANSPORT_TX_FAILED;`
- cells: `z_put 0 scene-peer-no-link`, `z_put 0 scene-peer-leaves-a-full-link`,
  `z_put 1 live-empty`, `z_put 1 loan-of-gravestone`, `z_delete 1 live-empty`,
  `z_delete 1 loan-of-gravestone`, `z_publisher_* 1 live-empty`,
  `z_publisher_* 1 loan-of-gravestone`

## put.refuses-what-is-no-key

A key expression that holds nothing names no data, and a put on it is refused and sent nowhere.

- protocol: `commons/zenoh-keyexpr/src/key_expr/borrowed.rs` @
  `These chunks are not allowed to be empty.`
- documents: silent
- source: `vendor/zenoh-pico/src/api/api.c` @
  `ret = _z_write(_Z_RC_IN_VAL(zs), keyexpr, NULL, NULL, Z_SAMPLE_KIND_DELETE, opt.congestion_control, opt.priority,`
- cells: `z_put 2 live-empty`, `z_put 2 loan-of-gravestone`, `z_delete 2 live-empty`,
  `z_delete 2 loan-of-gravestone`

## put.block-waits-for-room

A message of BLOCK is lost to no full link: the call waits until the link has room or has ended.

- protocol: `commons/zenoh-protocol/src/core/mod.rs` @
  `/// When transmitting a message in a node with a full queue, the node will wait for queue to`
- documents: `vendor/zenoh-pico/include/zenoh-pico/api/constants.h` @
  `Messages are not dropped in case of`, `vendor/zenoh-pico/tests/z_client_test.c` @ `opt.congestion_control = Z_CONGESTION_CONTROL_BLOCK;`
- source: `vendor/zenoh-pico/src/transport/common/tx.c` @
  `ret = _z_transport_tx_mutex_lock(ztc, cong_ctrl == Z_CONGESTION_CONTROL_BLOCK);`
- cells: `Z_CONGESTION_CONTROL_BLOCK 0 scene`, `z_put 0 scene-peer-full-link`

## put.drop-may-be-lost

A message of DROP may be dropped where a link has no room for it. The protocol says that it may, and
not when: how long it waits first, and which links lose it, is a policy.

Under `held-publish-drop = every-face`, zenoh-pico's value, a put beside a send that waits is judged on
each link before any is sent it, and one link that drops it drops it on all. Two cases still differ from
zenoh-pico's one lock. A link that is short of room itself is waited for within `wait_before_drop` and
loses the put alone, so the others may have it. And where each link keeps its own send place, a blocking
send that begins its wait after the judgement stands ahead of the put there, which then waits for that
room as for any.

- protocol: `commons/zenoh-protocol/src/core/mod.rs` @
  `/// When transmitting a message in a node with a full queue, the node may drop the message.`
- documents: `vendor/zenoh-pico/include/zenoh-pico/api/constants.h` @ `Messages are dropped in case`
- source: `vendor/zenoh-pico/src/transport/common/tx.c` @
  `_Z_INFO("Dropping zenoh message because of congestion control");`
- cells: `Z_CONGESTION_CONTROL_DROP 0 scene`, `z_put 0 scene-behind-a-send-that-waits`,
  `z_put 0 scene-beside-a-send-that-waits`, `z_*t* 0 scene-unnamed-congestion`

## put.states-its-priority

A message carries the priority its options state, `Z_PRIORITY_DATA` where they state none.

- protocol: `commons/zenoh-protocol/src/core/mod.rs` @ `pub enum Priority {`
- documents: `vendor/zenoh-pico/include/zenoh-pico/api/constants.h` @
  `Z_PRIORITY_DATA: Default priority for ` `Data` ` messages.`
- source: `vendor/zenoh-pico/src/api/api.c` @ `options->priority = Z_PRIORITY_DEFAULT;`
- cells: `Z_PRIORITY_* 0 scene`, `z_priority_default 0 call`

## put.states-its-reliability

A reliable message leaves in the sequence that loses none and a best-effort one in the sequence that
may, reliable where the options state neither.

- protocol: `commons/zenoh-protocol/src/core/mod.rs` @ `/// Messages may be lost.`,
  `commons/zenoh-protocol/src/core/mod.rs` @ `/// Messages are guaranteed to be delivered.`
- documents: `vendor/zenoh-pico/include/zenoh-pico/api/constants.h` @
  `Z_RELIABILITY_RELIABLE: Defines reliability as ` `RELIABLE` ``
- source: `vendor/zenoh-pico/src/api/api.c` @ `options->reliability = Z_RELIABILITY_DEFAULT;`
- cells: `Z_RELIABILITY_* 0 scene`, `z_reliability_default 0 call`

## put.reaches-the-locality-it-names

A put reaches the subscribers of its own session, those of the others or both, as its locality says,
both where it says nothing.

- protocol: `zenoh/src/api/sample.rs` @
  `/// Request / serve data only to entities in the same session`
- documents: `vendor/zenoh-pico/include/zenoh-pico/api/constants.h` @
  `Z_LOCALITY_ANY: Allow both session-local and remote traffic.`,
  `vendor/zenoh-pico/include/zenoh-pico/api/constants.h` @
  `Z_LOCALITY_REMOTE: Allow remote traffic only.`
- source: `vendor/zenoh-pico/src/api/api.c` @ `allowed_destination = opt.allowed_destination;`
- cells: `Z_LOCALITY_* 0 scene`

## put.asks-for-no-options

No options are the default ones, those `z_put_options_default` and its like write. A member the call
cannot use is refused.

- protocol: silent
- documents: `vendor/zenoh-pico/include/zenoh-pico/api/primitives.h` @ `* Builds a :c:type:`
  z_put_options_t` with default values.`
- source: `vendor/zenoh-pico/src/api/api.c` @ `z_put_options_default(&opt);`
- cells: `z_put 4 *`, `z_delete 3 *`, `z_publisher_put 3 *`, `z_publisher_delete 2 *`,
  `z_*_options_default 1 [dmz]*`

## put.refuses-a-null-it-needs

A null session, publisher, key expression or place for options is refused, and nothing is sent or
written.

- protocol: silent
- documents: silent
- source: `vendor/zenoh-pico/src/api/api.c` @
  `ret = _z_write(_Z_RC_IN_VAL(zs), keyexpr, payload_bytes, encoding, Z_SAMPLE_KIND_PUT, opt.congestion_control,`
- cells: `z_put [12] null`, `z_delete [12] null`, `z_publisher_* 1 null`,
  `z_put_options_default 1 null`, `z_delete_options_default 1 null`
