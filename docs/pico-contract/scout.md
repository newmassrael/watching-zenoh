# The contract of zenoh-pico: finding the nodes there are

What a program is promised of a scout: whom it asks, what it says when it could not ask, and what a
Hello it is handed says. The form of this document is `README.md`'s; the class of a clause is the
verdicts of its cells and is printed by the gate, never written here.

Subjects: `z_scout`, `z_hello_zid`, `z_hello_whatami`,
  `z_hello_locators`, `zp_hello_locators`, `z_whatami_to_view_string`, `Z_WHAT_ROUTER`,
  `Z_WHAT_PEER`, `Z_WHAT_CLIENT`, `Z_WHAT_ROUTER_PEER`, `Z_WHAT_ROUTER_CLIENT`,
  `Z_WHAT_PEER_CLIENT`, `Z_WHAT_ROUTER_PEER_CLIENT`

## scout.asks-for-the-kinds-named

A scout asks for the kinds of node its program named, those alone, and with no kind named for those
of its configuration.

- protocol: `commons/zenoh-protocol/src/scouting/scout.rs` @
  `/// (*) What. It indicates a bitmap of WhatAmI interests.`
- documents: `vendor/zenoh-pico/include/zenoh-pico/api/types.h` @
  `*   z_what_t what: Type of entities to scout for.`, `vendor/zenoh-pico/docs/config.rst` @
  `Z_CONFIG_SCOUTING_WHAT_KEY`
- source: `vendor/zenoh-pico/src/session/scout.c` @
  `_z_scouting_message_t message = _z_s_msg_make_scout(what, *zid);`
- cells: `Z_WHAT_* 0 scene`

## scout.hands-each-hello-then-ends

The callback is called once for each Hello that came in the time the scout was given, and the
closure's context is dropped once when the scout is over.

- protocol: `commons/zenoh-protocol/src/scouting/hello.rs` @
  `message is used to advertise the locators a zenoh node is reachable at.`
- documents: `vendor/zenoh-pico/include/zenoh-pico/api/types.h` @
  `*   uint64_t timeout_ms: The maximum duration in ms the scouting can take.`,
  `vendor/zenoh-pico/tests/z_scout_test.c` @
  `assert(_z_scout_process_hello(&message, &hellos, false) == _Z_RES_OK);`
- source: `vendor/zenoh-pico/src/session/scout.c` @ `while (z_clock_elapsed_ms(&start) < timeout) {`
- cells: `z_scout 2 live`

## scout.says-that-it-could-not-ask

A scout that asked nobody, for its locator is of no kind it can ask on, or its host has no interface
to ask by or not the one named, says so.

- protocol: silent
- documents: `vendor/zenoh-pico/include/zenoh-pico/api/primitives.h` @
  `if scouting was successfully triggered,`
- source: `vendor/zenoh-pico/src/api/api.c` @
  `_z_scout(what, zid, &mcast_locator, timeout, __z_hello_handler, wrapped_ctx, callback->_this._val.drop, ctx);`
- cells: `z_scout 0 scene-interface-the-host-has-not`, `z_scout 0 scene-locator-it-cannot-ask-on`,
  `z_scout 0 scene-no-interface-to-ask-by`

## scout.reads-each-key-as-stated

A key of the configuration that says a number is read whole or the scout is refused, never read as
another number.

- protocol: silent
- documents: `vendor/zenoh-pico/docs/config.rst` @ `Z_CONFIG_SCOUTING_TIMEOUT_KEY`
- source: `vendor/zenoh-pico/src/api/api.c` @ `timeout = (uint32_t)strtoul(opt_as_str, NULL, 10);`
- cells: `z_scout 0 scene-unreadable-number`

## scout.takes-its-configuration-and-its-closure

The configuration and the closure are the library's from the call on. One moved away or empty is the
default configuration, or a scout that calls nothing.

- protocol: silent
- documents: `vendor/zenoh-pico/docs/concepts.rst` @ `it takes ownership of the passed object.`
- source: `vendor/zenoh-pico/src/api/api.c` @ `z_internal_closure_hello_null(&callback->_this);`
- cells: `z_scout 1 [glm]*`, `z_scout 2 [gm]*`

## scout.lends-what-a-hello-says

A Hello says the id and the kind of the node that sent it and the locators it is reached at, lent or
copied, and one that holds nothing says the empty ones.

- protocol: `commons/zenoh-protocol/src/scouting/hello.rs` @
  `/// (*) WhatAmI. It indicates the role of the zenoh node sending the HELLO message.`
- documents: `vendor/zenoh-pico/include/zenoh-pico/api/primitives.h` @
  `* Returns id of Zenoh entity that transmitted hello message.`,
  `vendor/zenoh-pico/include/zenoh-pico/api/primitives.h` @
  `* Returns an array of locators of Zenoh entity that sent hello message.`
- source: `vendor/zenoh-pico/src/api/api.c` @
  `z_id_t z_hello_zid(const z_loaned_hello_t *hello) { return hello->_zid; }`
- cells: `z_hello_[wz]* 1 [blt]*`, `z_hello_locators 1 [blt]*`, `z_hello_locators 2 [gjl]*`,
  `zp_hello_locators 1 [blt]*`

## scout.names-a-kind-in-words

A kind of node has a name to print, and a number that is no kind has none and is refused.

- protocol: silent
- documents: `vendor/zenoh-pico/include/zenoh-pico/api/primitives.h` @
  `*   whatami: A whatami bitmask of zenoh entity kind.`
- source: `vendor/zenoh-pico/src/api/api.c` @
  `z_result_t z_whatami_to_view_string(z_whatami_t whatami, z_view_string_t *str_out) {`
- cells: `z_whatami_to_view_string 1 *`, `z_whatami_to_view_string 2 junk`

## scout.asks-for-no-options

No options are the default ones of the configuration, those `z_scout_options_default` writes.

- protocol: silent
- documents: `vendor/zenoh-pico/include/zenoh-pico/api/primitives.h` @
  `z_scout_options_t` with default value.`
- source: `vendor/zenoh-pico/src/api/api.c` @ `if (options != NULL) {`
- cells: `z_scout 3 *`

## scout.refuses-a-null-it-needs

A null configuration, closure, Hello or place is refused, and nobody is asked and nothing written.

- protocol: silent
- documents: `vendor/zenoh-pico/include/zenoh-pico/api/primitives.h` @
  `if scouting was successfully triggered,`
- source: `vendor/zenoh-pico/src/api/api.c` @ `void *ctx = callback->_this._val.context;`
- cells: `z_scout [12] null`, `z_hello_* [12] null`,
  `zp_hello_locators 1 null`, `z_whatami_to_view_string 2 null`
