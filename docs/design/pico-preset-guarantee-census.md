# Guarantees of the zenoh-pico preset image beyond zenoh-pico 1.10.2

A census, no code. Each row is a guarantee the wz C ABI of the zenoh-pico preset
(`crates/wz-capi-pico`) gives that zenoh-pico 1.10.2's own contract does not, cited both
ways: the wz site that gives it and the vendored zenoh-pico line whose behaviour it exceeds.
The column "row" names its capability row in `deploy/wz-config.toml`, or "none". Under the
preset ruling a stronger guarantee is a switch, off in the zenoh-pico preset, so a "none" row
here is a defect unless the ruling states it as an exception, which the row then says.

Bytes are estimated from the symbol table of the size reading `pico-api-coop-nostd` at
`a770e5724a` (x86_64, `nm`, 2310 symbols, 625,734 bytes of symbols). A check inlined into
its callers has no symbol of its own; its bytes are estimated from the doors that carry it, and
marked so. That reading is the like-for-like twin, not the zenoh-pico preset itself; the two
feature sets are set out side by side below ("The twin's features beside the preset's").

## Rows

| # | guarantee beyond zenoh-pico | wz site | zenoh-pico behaviour it exceeds | row | bytes (estimate) |
|---|---|---|---|---|---|
| G1 | A null loaned or owned pointer handed to a door where zenoh-pico reads through it is answered with a value: a conservative answer for an accessor, `Z_ERR_NULL` for a door that returns a code, null for one that returns a pointer | `crates/wz-capi-pico/src/pubsub.rs` @ `return Z_SAMPLE_KIND_PUT;`; `crates/wz-capi-pico/src/get.rs` @ `unsafe fn reply_marshal<'a>(reply: *const z_loaned_reply_t)`; `crates/wz-capi-pico/src/connectivity.rs` @ `unsafe fn value_clone(obj: *mut u8, src: *const u8, facts: &ValueFacts) -> ZResult {` | dereferences the pointer: `vendor/zenoh-pico/src/api/api.c` @ `z_sample_kind_t z_sample_kind(const z_loaned_sample_t *sample) { return sample->kind; }`, @ `bool z_reply_is_ok(const z_loaned_reply_t *reply) { return reply->data._tag != _Z_REPLY_TAG_ERROR; }` | `null-as-value`, off in the zenoh-pico preset (note 1) | 4,000 to 7,000 B, inlined: 555 `is_null()` tests outside the tests of `crates/wz-capi-pico/src`, of which the doors in this image carry part; an accessor with the test is 16 to 22 B (`z_reply_is_ok` 16, `z_sample_kind` 20, `z_query_accepts_replies` 22) where the bare load and return is 3 to 7 B; 775 door symbols, 33,330 B together |
| G2 | A reply accessor of the other kind answers null: `z_reply_ok` of an error reply, `z_reply_err` of a data reply | `crates/wz-capi-pico/src/get.rs` @ `Some(marshal) if marshal.is_ok => marshal.sample.as_loaned(),` | answers the union's other member: `vendor/zenoh-pico/src/api/api.c` @ `const z_loaned_sample_t *z_reply_ok(const z_loaned_reply_t *reply) { return &reply->data._result.sample; }` | `null-as-value`, off in the zenoh-pico preset (note 1) | about 20 B: `z_reply_ok` 29 B and `z_reply_err` 19 B, each with its test |
| G3 | The text of a key is UTF-8: a text that is not is refused with `Z_ERR_INVALID` before any key is made | `crates/wz-capi-pico/src/keyexpr.rs` @ `return crate::abi::text_of(bytes);` | judges bytes alone, with no test of their encoding: `vendor/zenoh-pico/src/session/keyexpr.c` @ `zp_keyexpr_canon_status_t _z_keyexpr_is_canon(const char *start, size_t len) { return __zp_canon_prefix(start, &len); }` | none: a stated exception (note 2) | 487 B: `core::str::converts::from_utf8`, shared with every other UTF-8 read of the image, plus the readers' calls |
| G4 | A config's session id text that is not a UUID's shape (36 bytes, dashes at 8, 13, 18, 23, hex digits) is refused | `crates/wz-capi-pico/src/session.rs` @ `if digits.len() != 36 {` | reads fixed indexes whatever the text's length: `vendor/zenoh-pico/src/utils/uuid.c` @ `char val[5] = {'0', 'x', uuid_str[i + n_dash], uuid_str[i + 1 + n_dash], '\0'};` | none: a stated exception (note 3) | about 150 B, inlined into `z_open` (3,945 B); `SessionZid::new` 176 B is the id's own constructor, needed without the check |
| G5 | An undeclare or a drop made from inside one of the program's callbacks does not wait for that callback's closure to be let go of; it is let go of after the callback returns | `crates/wz-capi-pico/src/ffi.rs` @ `if InCallback::here() {` | waits for every drop notifier of the entity, the running callback's included: `vendor/zenoh-pico/src/net/primitives.c` @ `? _z_sync_group_wait(&sub->_callback_drop_sync_group)` | none: a stated exception (note 3) | under 100 B for the test itself, inlined; the count it reads (`OpenClosures::count_one` 119 B, `CountIn::let_go` 231 B) is the one zenoh-pico's own wait needs too |

Note 1. G1 and G2 are one switch, `null-as-value` (`deploy/wz-config.toml`), on in a build
that names nothing and in wz's own profiles, off in `configs/zenoh-pico_defconfig`. Off, every
door that zenoh-pico reads a pointer through tests it and branches to one shared stop
(`crates/wz-capi-pico/src/ffi.rs` @ `pub(crate) fn null_handed() -> !`, cold and out of line),
which ends the process as a panic of the library does: never a read through null and never the
union's other member, and no error value carried back. A door that reads nothing through its
pointer (a loan that is the pointer's own address, as zenoh-pico's `&obj->_val` is) does not test
it in either form. A null zenoh-pico itself tests (a drop, an
options pointer, an undeclare of a publisher, subscriber, queryable, querier or advanced entity)
is answered as zenoh-pico answers it in both forms, and so is a null wz itself hands out (a
sample's encoding when the sample carried none). Off is the zenoh-pico preset's form, so the
release profiles (`configs/profiles/host-peer-ext.conf`) keep it on and the twin
(`configs/profiles/host-peer.conf`) has it off.

Note 2. G3 is a stated exception (ruled 2026-12-02): a key is text in zenoh 1.10.2 itself, the
type a key expression is made of being a `str`
(`commons/zenoh-keyexpr/src/key_expr/borrowed.rs` @ `pub struct keyexpr(str);`), and a key
read off the wire is text too, its suffix a `str` (`commons/zenoh-protocol/src/core/wire_expr.rs`
@ `pub suffix: Cow<'a, str>,`) whose reader refuses bytes that are not UTF-8
(`commons/zenoh-codec/src/core/mod.rs` @ `String::from_utf8(vec).map_err(|_| DidntRead)`). wz
holds a key as a `str` from the door on, as zenoh does, so a key that is not UTF-8 is one no
zenoh peer reads; a switch off would be a key of bytes through the whole session.

Note 3. G4 and G5 are stated exceptions (ruled 2026-12-02). Each is stronger than zenoh-pico
only where zenoh-pico's behaviour is undefined (a read past the text) or does not return (a wait
for itself); a switch off would have to give that behaviour, so neither has a weaker form to
switch to.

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
`dial-*` rows, and the rest). One site was found outside its switch and is fixed: the
advanced publisher's declare judged its `@adv` key with the outbound key gate whether
`outbound-key-canon` was on or not. It now goes through the door's gate
(`crates/wz-capi-pico/src/advanced_block.rs` @ `crate::keyexpr::pico_safe_key(widest)?;`),
which judges the key where the switch is on and admits every key where it is off, as zenoh-pico
declares that key unjudged. `advanced` is off in the preset and on in the twin, so the twin's
reading above carried the gate (`check_outbound_keyexpr_pico_safe`, 572 B) and a reading after
the fix does not.

## The twin's features beside the preset's

The reading above is `pico-api-coop-nostd`, whose features are those of the profile
`configs/profiles/host-peer.conf` (`pico_windows_package.LIKE_PROFILE`), merged onto
`configs/zenoh-pico_defconfig` as every profile whose base is zenoh-pico is. The preset is that
defconfig alone. The two differ only in these lines:

| Kconfig line | zenoh-pico preset | twin (`host-peer`) | whose switch |
|---|---|---|---|
| role | `CONFIG_WZ_ROLE_CLIENT=y` | `CONFIG_WZ_ROLE_PEER=y` | zenoh-pico's (its `mode`) |
| table memory | `CONFIG_WZ_TABLE_MEMORY_ON_USE=y` | `CONFIG_WZ_TABLE_MEMORY_AT_OPEN=y` | wz's form, the release library's (D12) |
| engine | cooperative, the build's default | `CONFIG_WZ_ENGINE_COOP=y`, the same | none |
| `CONFIG_WZ_CAP_ADVANCED` | `n` | `y` | zenoh-pico's |
| `CONFIG_WZ_CAP_UNSTABLE_API` | `n` | `y` | zenoh-pico's |
| `CONFIG_WZ_CAP_CONNECTIVITY` | `n` | `y` | zenoh-pico's |

Every other line is the defconfig's in both: each `advanced-*` behaviour, `config-limits`,
`outbound-key-canon`, `null-as-value` and the rest of wz's own behaviours are off in both, and no
`zext_*` door is in either. Built as one crate, the twin is the library crate
`wz-capi-pico-lib` with `--no-default-features --features`
`abi/os-host,abi/link-udp,abi/scout,abi/peer,abi/multicast-transport,abi/query,abi/queryable,`
`abi/liveliness,abi/liveliness-get,abi/advanced,abi/unstable-api,abi/connectivity,abi/multi-thread`
under the `capi-nostd` profile, as a build of it on 2026-12-02 named them; that list is read from
that build's command, not resolved from the profile here (`wz_config.py` resolves it).

So the twin's bytes include the peer role, the advanced plane, the unstable API and the
connectivity events, which the preset leaves out. Each row above is a guarantee of the ABI's own
code and is in both images where its door is: G1's tests sit in doors of both, G2 in the reply
doors of both, G3 to G5 in the open and the declarations of both.

## Total

G1 and G2, now the switch `null-as-value`, were estimated at about 4,000 to 7,000 B of the
593,571 B the size ledger counts for this reading. That estimate is the cost of the null tests,
and the tests are in both forms: off, a door still tests the pointer and branches to the trap
instead of answering a value, since the ruling forbids a read through null. So the switch off
takes no bytes out of the twin. Built both ways at `bbb477a3a5` (the twin's features above, with
and without `abi/null-as-value`, `size -A` of `libwz_capi_pico.so`):

| twin | `.text` | `.text.run` | `.rodata` | Total |
|---|---|---|---|---|
| `null-as-value` on | 597,580 | 6,608 | 11,652 | 702,845 |
| `null-as-value` off | 597,596 | 7,031 | 11,652 | 703,284 |

Off is 439 B larger (941 B of symbols by `nm`). On carries 757 B of code off does not (the
deferred copy of a query's marshal and its binding, 586 B with their drop; the config value
reader, 171 B). Off is larger in 265 symbols: 250 doors by 1 to 11 B each, where a branch to the
out-of-line trap is a longer instruction than the near return of a value, and 15 by 12 to 332 B,
led by `z_open` (332 B), the get door (149 B) and a query's copy (117 B), which test several
pointers; it is smaller in 48 symbols by 1 to 47 B. Eight of
those doors were the connectivity values' loans, which tested a pointer zenoh-pico does not read
through (`&obj->_val`, an address); they now hand back the owned pointer in both forms
(`crates/wz-capi-pico/src/connectivity.rs` @ `const _: () = assert!(core::mem::offset_of!($owned, _val) == 0);`),
11 B each by the reading above. Built again after that fix, on is byte for byte the image above
and off is 703,268 B (`.text` 597,580, `.text.run` 7,031), 423 B larger than on: the 88 B of
the eight loans' symbols are 16 B of the image once the doors' alignment is counted. Off is the
zenoh-pico preset's form for what it does, a defined stop where zenoh-pico's behaviour is
undefined, not for its bytes.

G3, the stated exception of the key type, is about 500 B. G4 and G5, stated exceptions, are
under 300 B together.
