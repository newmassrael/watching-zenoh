# The advanced feature's C doors as data (ext-doors)

What the doors of the advanced feature (`ze_advanced_publisher_*`, `ze_advanced_subscriber_*`,
the miss listeners and closures, the option structs) cost the API twin, which of those bytes are
a door's own, and the steps that take them under twin-budget section 3.0, layer L4: a thin
boundary, one body per door family, the type as data. Nothing in this document was built or run by
the lane; every figure is read from main's explain run and per-feature report of 2026-11-28
(`reports-1128m`), and every estimate says so.

## 1. Readings

The advanced step of `size-ledger --per-feature` on `pico-api-coop-nostd` (step 8):

| area | wz | zenoh-pico | wz - pico |
|---|---:|---:|---:|
| doors | +61,519 | +25,725 | +35,794 |
| sessions | +20,328 | +2,966 | +17,362 |
| driver | +4,822 | +389 | +4,433 |
| all | +94,906 | +33,748 | +61,158 |

Main's run of 2026-11-29 on the integration tip `cbdfcef433` (this lane's base) reads the step at
wz +91,270 against zenoh-pico +33,748, an excess of +57,522, of which doors +32,458, sessions
+17,564 and driver +4,531. The steps below are judged against that run; the bodies of section 2
are read from the earlier explain run, the last one by symbol.

The doors area of the step is not only this lane's files: the line tables put `wz-ext-pubsub`
(the host, the machine, the cache ring) in it too. By owner in the explain run, the advanced
bodies of the doors area are the host and machine (`advanced_subscriber::host` 8,570,
`advanced_cache::ring` 7,970, `advanced_subscriber::state` 5,598, `advanced_publisher`
3,689, `advanced_cache` 3,008, `state::sources` 2,762, `plans` 2,694, `advanced_ke`
1,227) and the C doors (`wz_capi_pico::advanced` 7,248, `advanced_forms` 1,956,
`advanced_plane` 1,857). The first group is the twin-advanced lane's (`twin-advanced.md`); this
lane takes the second.

## 2. The doors, body by body

Whole bodies, summed over the areas the line tables split them into (a body that inlines a host
body counts it):

| body | whole | its own lines | inlined from | zenoh-pico |
|---|---:|---:|---|---:|
| `declare_subscriber_state` | 7,741 | 1,797 | host 3,950, keyexpr 343, ffi 276, port 242 | `ze_declare_advanced_subscriber` 3,241 |
| `ze_declare_advanced_publisher` | 5,240 | 1,203 | `advanced_publisher` 2,405, pubsub 382 | 2,606 |
| `PicoSubscriberForms::form` | 2,410 | 1,218 | keyexpr 672, lodge 274 | (none: pico's entities name their keys) |
| `ze_declare_background_advanced_subscriber` | 1,170 | 381 | host 542 | 102 |
| `ze_undeclare_advanced_subscriber` | 689 | 483 | host 112, object_slot 48 | 447 |
| `fire_adv_miss` | 624 | 528 | | |
| `ze_undeclare_advanced_publisher` | 594 | 100 | object_slot 241, `advanced_publisher` 202 | 460 |
| `ze_advanced_publisher_put` | 583 | 351 | encoding 79, boundary 64 | 348 |
| `PicoPlane::declare_publisher` | 512 | 279 | pubsub 190 | |
| `ze_advanced_subscriber_detect_publishers`, `_background` | 239, 227 | 234, 219 | | 390 |
| `ze_advanced_publisher_take`, `ze_advanced_subscriber_take` | 119, 95 | | | 175 |
| `ze_internal_advanced_publisher_null` | 82 | | | 249 |

The ownership doors of the two advanced handles, of the miss closure and of the miss listener are
written out one by one: each `take` copies its own block size, each `null` stores its own, each
`drop` and `undeclare` holds its own guard and its own copy of the release. Every other handle
family of this crate is already data (`crate::abi`: `TypeFacts`, `obj_null`, `obj_check`,
`obj_move`, `obj_drop`; the closures' `CLOSURE`, `closure_check`, `closure_drop`).

## 3. The structure

- **One ownership body per family, the type as data.** The advanced publisher and subscriber are
  emitted by `impl_handle_ownership7!` with a free function each; `ze_undeclare_advanced_*` is
  the family's drop answering `Z_OK`. The miss closure is a closure block
  (`closure_shares_the_block!`) whose null, check, take and drop are the closures' bodies.
- **One declaration body per door family, the form as data.** The owned and background forms of a
  door differ in one fact (a handle to write, or none); they are one body over that fact, as the
  subscriber's two declares already are (`declare_subscriber_state`).
- **What a door builds is the session's.** The forms, the anchors and the places the host reads
  past the state go when the advanced subscriber and publisher are rows of the session
  (`twin-doors.md` 7.3, R1 to R7; twin-advanced's AS6 to AS9). This lane does not step them: they
  are the host's interface (`DeclarationForms`, `LentCore`, `EngineSubscriber::declare_in`).

## 4. Steps

Each step is one compiling commit with its tests. `pico-client-coop-nostd` does not build the
`advanced` feature, so every step moves it by 0 B; no step touches a receive path, so the Ir of
the measured subprofiles moves by 0. The API twin's figures are estimates from the bodies of
section 2.

| step | what | estimate, `pico-api-coop-nostd` |
|---|---|---:|
| ED1 | the advanced publisher's and subscriber's ownership families by `impl_handle_ownership7!`, the undeclares their drop; the miss closure's family on the closure bodies | -400 to -600 |
| ED2 | `ze_advanced_subscriber_detect_publishers` and its background form as one body over the handle it writes | -150 to -300 |
| ED3 | the miss listener's ownership family (null, check, loan, move, take) by `impl_owned_family!`, after twin-advanced's AS6 (listener rows) lands on main | -100 to -200 |

Not stepped:
- The advanced publisher's prologue through `session::declaration_prologue`: `keyexpr_str` and
  `outbound_keyexpr` are already one out-of-line body each (11 B and 6 B in the run), so the step
  would move tens of bytes and the order of the refusals with them.
- The put's option reading through the plain publisher's `publisher_put_options`: the advanced
  put hands `AdvancedPutOptions`, the host's type; the shared reader comes with the publisher row
  (R1), not before it.
- `wz-capi-pico-ext` holds no advanced door: it compiles the additional-feature doors
  (`zext_*`) again for a library of their own, and no case of the per-feature report builds it.

## 5. Coordination with twin-advanced

twin-advanced's branch rewrites `advanced.rs`'s miss listeners (`MissRooms` to the session's
extension listener rows), `AdvSubKept`, `declare_subscriber_state`'s tail,
`free_advanced_subscriber` and the listener doors. ED1 and ED2 edit only hunks that branch leaves
as they are (the publisher's family, the subscriber's family after `fire_miss`, the miss closure's
bodies after its type, the two detection doors), each at least three unchanged lines from that
branch's nearest change, so the two merge without a conflict; ED3 waits for it.

## 6. Where the steps stand

| step | commit | expected | measured |
|---|---|---|---|
| ED1 | `b8b899be0d` | -400 to -600 (est.) | main's run |
| ED2 | `bbf185cf7a` | -150 to -300 (est.) | main's run |
