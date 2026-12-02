# Guarantees of the zenoh-pico preset image beyond zenoh-pico 1.10.2

A census, no code. Each row is a guarantee the wz C ABI of the zenoh-pico preset
(`crates/wz-capi-pico`) gives that zenoh-pico 1.10.2's own contract does not, cited both
ways: the wz site that gives it and the vendored zenoh-pico line whose behaviour it exceeds.
The column "row" names its capability row in `deploy/wz-config.toml`, or "none: always on".
Under the preset ruling a stronger guarantee is a switch, off in the zenoh-pico preset, so a
"none" row here is a defect.

Bytes are estimated from the symbol table of the size reading `pico-api-coop-nostd` at
`a770e5724a` (x86_64, `nm`, 2310 symbols, 625,734 bytes of symbols). A check inlined into
its callers has no symbol of its own; its bytes are estimated from the doors that carry it, and
marked so. Whether that reading's features are exactly the zenoh-pico preset's is not
established here: the reading carries no `zext_*` symbol, so the wz-own doors are off in it.

## Rows

| # | guarantee beyond zenoh-pico | wz site | zenoh-pico behaviour it exceeds | row | bytes (estimate) |
|---|---|---|---|---|---|
| G1 | A null loaned or owned pointer handed to a door is answered with a value: a conservative answer for an accessor, `Z_ERR_NULL` for a door that returns a code, null for one that returns a pointer | `crates/wz-capi-pico/src/pubsub.rs` @ `return Z_SAMPLE_KIND_PUT;`; `crates/wz-capi-pico/src/get.rs` @ `unsafe fn reply_marshal<'a>(reply: *const z_loaned_reply_t)`; `crates/wz-capi-pico/src/connectivity.rs` @ `unsafe fn value_clone(obj: *mut u8, src: *const u8, facts: &ValueFacts) -> ZResult {` | dereferences the pointer: `vendor/zenoh-pico/src/api/api.c` @ `z_sample_kind_t z_sample_kind(const z_loaned_sample_t *sample) { return sample->kind; }`, @ `bool z_reply_is_ok(const z_loaned_reply_t *reply) { return reply->data._tag != _Z_REPLY_TAG_ERROR; }` | none: always on (defect) | 4,000 to 7,000 B, inlined: 555 `is_null()` tests outside the tests of `crates/wz-capi-pico/src`, of which the doors in this image carry part; an accessor with the test is 16 to 22 B (`z_reply_is_ok` 16, `z_sample_kind` 20, `z_query_accepts_replies` 22) where the bare load and return is 3 to 7 B; 775 door symbols, 33,330 B together |
| G2 | A reply accessor of the other kind answers null: `z_reply_ok` of an error reply, `z_reply_err` of a data reply | `crates/wz-capi-pico/src/get.rs` @ `Some(marshal) if marshal.is_ok => marshal.sample.as_loaned(),` | answers the union's other member: `vendor/zenoh-pico/src/api/api.c` @ `const z_loaned_sample_t *z_reply_ok(const z_loaned_reply_t *reply) { return &reply->data._result.sample; }` | none: always on (defect) | about 20 B: `z_reply_ok` 29 B and `z_reply_err` 19 B, each with its test |
| G3 | The text of a key is UTF-8: a text that is not is refused with `Z_ERR_INVALID` before any key is made | `crates/wz-capi-pico/src/keyexpr.rs` @ `return crate::abi::text_of(bytes);` | judges bytes alone, with no test of their encoding: `vendor/zenoh-pico/src/session/keyexpr.c` @ `zp_keyexpr_canon_status_t _z_keyexpr_is_canon(const char *start, size_t len) { return __zp_canon_prefix(start, &len); }` | none: always on (defect, see note 1) | 487 B: `core::str::converts::from_utf8`, shared with every other UTF-8 read of the image, plus the readers' calls |
| G4 | A config's session id text that is not a UUID's shape (36 bytes, dashes at 8, 13, 18, 23, hex digits) is refused | `crates/wz-capi-pico/src/session.rs` @ `if digits.len() != 36 {` | reads fixed indexes whatever the text's length: `vendor/zenoh-pico/src/utils/uuid.c` @ `char val[5] = {'0', 'x', uuid_str[i + n_dash], uuid_str[i + 1 + n_dash], '\0'};` | none: always on (see note 2) | about 150 B, inlined into `z_open` (3,945 B); `SessionZid::new` 176 B is the id's own constructor, needed without the check |
| G5 | An undeclare or a drop made from inside one of the program's callbacks does not wait for that callback's closure to be let go of; it is let go of after the callback returns | `crates/wz-capi-pico/src/ffi.rs` @ `if InCallback::here() {` | waits for every drop notifier of the entity, the running callback's included: `vendor/zenoh-pico/src/net/primitives.c` @ `? _z_sync_group_wait(&sub->_callback_drop_sync_group)` | none: always on (see note 2) | under 100 B for the test itself, inlined; the count it reads (`OpenClosures::count_one` 119 B, `CountIn::let_go` 231 B) is the one zenoh-pico's own wait needs too |

Note 1. wz holds a key as a `str` from the door on, so G3 is the price of the key type, not
a check a switch can leave out alone: its switch would be a key of bytes through the session.

Note 2. G4 and G5 are stronger than zenoh-pico only where zenoh-pico's behaviour is undefined
(a read past the text) or does not return (a wait for itself). A switch off would have to give
that behaviour, so neither has a weaker form to switch to; the coordinator decides whether
they stand as rows or as stated exceptions to the ruling.

## Not rows: zenoh-pico's own contract

- An allocation refused is answered as a value, `_Z_ERR_SYSTEM_OUT_OF_MEMORY` (ruling).
- A table at its build bound is refused with the code zenoh-pico answers an entity it has no
  room for (`crates/wz-capi-pico/src/refusal.rs` @ `Door::Entity => match refusal {`), which
  zenoh-pico's contract allows at any declare (`vendor/zenoh-pico/src/net/primitives.c` @
  `_z_subscription_rc_t sp_s = _z_register_subscription(_Z_RC_IN_VAL(zn), _Z_SUBSCRIBER_KIND_SUBSCRIBER, &s);`).
  The bound itself is the build's (`config-limits` states its values); a group's members are
  not bounded in this preset, as zenoh-pico's are not (`crates/wz-capi-pico/src/session.rs` @
  `max_sessions: None,`).
- A view's text not in canon form is refused, as zenoh-pico's view constructor refuses it
  (`vendor/zenoh-pico/src/api/api.c` @ `if (_z_keyexpr_is_canon(name, len) != Z_KEYEXPR_CANON_SUCCESS) {`).
- `zp_start_read_task` from inside a callback answers `_Z_ERR_INVALID`, as zenoh-pico's does
  from its executor's thread.
- `z_clock_elapsed_*` clamps a later instant to zero, as zenoh-pico's arithmetic does.

## Already switches

Every row of `deploy/wz-config.toml` whose `upstream_off` names `zenoh-pico` is a stronger
guarantee or a wz-own door, off in this preset (`ext-body-rules`, `outbound-key-canon`,
`scouting-ext-read-past`, `multicast-locator-keys`, the `advanced-*` rows, the `tx-*` and
`dial-*` rows, and the rest). One site found outside its switch: the advanced publisher's
declare judges its `@adv` key with the outbound key gate whether `outbound-key-canon` is on or
not (`crates/wz-capi-pico/src/advanced_block.rs` @
`wz_session_core::keyexpr_canon::check_outbound_keyexpr_pico_safe(widest)`); it is under
`advanced`, which is off in this preset, so it is no defect of the preset, but the reading
above carries the gate (`check_outbound_keyexpr_pico_safe`, 572 B).

## Total

The three defect rows G1 to G3 come to about 4,500 to 7,500 B of the 593,571 B the size
ledger counts for this reading, most of it G1. G4 and G5 together are under 300 B.
