# Doors as data: one body per door family over a table of its types (lane U2)

Status: design, 2026-11-30, on `aaba9523d4` (int-1129b with the receive walk, rx-share, the MCU stack,
U1 T1 and tokio); its code steps sit on int-1130a once that branch is merged in (entity-machine E4/E5, U1
K1b, driver F3/F4, U3, codec ADR 0171). Step U2 of the byte plan for `pico-api-coop-nostd` (the twin) under
zenoh-pico's 280,287 B, estimated there at -35,000 B of the doors area, after U1. It applies
`docs/c-abi-architecture.md` P7 (the C ABI a façade), P10 (one table of result codes per preset), P5 (shared
logic a non-generic core with thin typed wrappers) and P9 (the area's ratchet), and `twin-budget.md` 3.7
("a door validates its arguments once, maps the handle to a row, calls one body of the session core and maps
the result through its preset's one table of codes"). Nothing here was built or measured by this lane; every
figure is the size ledger's explain of the twin at `0fe9d340b8` (the receive-walk tip on int-1129b, which
this lane's base contains) or an estimate named as one.

## 1. Readings

The twin's doors area at `0fe9d340b8`: wz 123,923 B, zenoh-pico 61,195 B. Each doors-area body is placed in a
family by its name and owner (the classifier is by name, so a family's figure is within a few hundred bytes);
zenoh-pico's bodies by the same rule. "Exports" counts the `#[no_mangle]` doors among wz's bodies.

| family | exports | wz B | zenoh-pico B | excess | where the excess is |
|---|---:|---:|---:|---:|---|
| advanced (`ze_*`, `wz_ext_pubsub`) | 68 | 43,984 | 29,510 | +14,474 | advanced-as-kind's (D, U4), not this lane's |
| session doors (`z_open`, `z_scout`, `z_info_*`, `zp_*`, connectivity) | 24 | 15,289 | 2,993 | +12,296 | the open's request and assembly (`z_open` 4,196 whole, `open_request` 2,647), the scout window, a link's text |
| declare (entity doors and their kinds) | 19 | 14,360 | 4,607 | +9,753 | one kind function per entity (`declare_subscriber_row` 1,388 whole, `declare_querier_row` 1,208, `declare_liveliness_subscriber_in` 844, `declare_queryable_row` 809 and `_on` 986, `declare_publisher_row` 695) |
| get (`z_get`, `z_querier_get`, `z_liveliness_get`) | 10 | 10,296 | 1,459 | +8,837 | `get_door` 7,778 whole: the options moved, the closure counted, the issue |
| ownership (null, check, loan, move, take, drop, clone, the kept copies) | 102 | 8,586 | 9,184 | -598 | none: already one body per op over `TypeFacts` |
| payload values (bytes, slice, string, serializer, encoding) | 96 | 8,498 | about 4,100 | +4,400 | value types written per type |
| write and reply (put, delete, a publisher's, the three replies) | 10 | 7,066 | 3,252 | +3,814 | `session_write` 753, `publisher_write` 487, `PutCarried::fold`, `send_reply` 644, `QueryMarshal::reply` |
| key expressions (composition, canon, kept keys) | 14 | 4,665 | 1,774 | +2,891 | the doors compose and keep keys the key arena holds |
| the port's bodies placed in doors (`wz_capi_port`, `::lodge`, `::ext_listeners`, `::cancellation`) | 27 | 3,861 | 2,078 | +1,783 | the port trait's forwarding (U1 P1 deletes it) |
| accessors (a sample's, a query's, a reply's, a hello's fields) | 70 | 2,579 | 1,199 | +1,380 | one body per field per type |
| callback table, refusal | 15 | 2,044 | 0 | +2,044 | `ffi::callback_table::enter` 681: what P11's row callback removes |
| undeclare (entity retire) | 8 | 1,661 | 463 | +1,198 | a hand-written undeclare per entity beside its drop |
| options defaults | 14 | 468 | 566 | -98 | none |
| handlers, config | 20 | 566 | small | | |
| **total** | **477** | **123,923** | **61,195** | **+62,728** | |

Without advanced: wz 79,939 against zenoh-pico's 31,685 (the plan's "80,100 B against `api.c`, `encoding.c`
and `liveliness.c`"). The two families already written as data (ownership, options defaults) are under
zenoh-pico's; every family over it holds work that is not one of the four steps of a door.

## 2. What a door is

A door does four things and nothing else:

1. **validate** its arguments: null pointers, a moved block's state, a closure that must be there;
2. **map the handle to a row**: the session's place from the loaned session, the entity's row from its owned
   block's first word (the handle every owned block leads with, `abi::TypeFacts`);
3. **one call of the core**: `declare_entity`, `undeclare_entity`, `put`, `get`, `reply`, a key's hold,
   with a request built from the door's arguments where they lie (no options struct copied, no form built);
4. **one table of result codes**: the core's `Refusal` mapped by `refusal::refusal_code(refusal, door)`
   (P10), the preset's only place that knows zenoh-pico's codes.

What a door does today beyond those four, and where it goes:

| today in a door | goes to | step |
|---|---|---|
| an options struct read field by field into a typed copy (`PublisherQos::declared_by`, `GetShape::of_get`, `PutCarried`) | read where it lies by the family's field table, into the core's request | W1, G1 |
| the moved parts of options taken one by one per door (`GetMoved::of_get`, `moved_of`, `take_moved_bytes`) | one take over the family's table of moved fields | W1, G1 |
| a kind's place filled with per-kind state (`fill_subscriber_place`, `TokenState`, `PublisherState`) | the row's handle and its key loan, nothing else, once the core owns the row (U1 K1, E3) | D1, D2 |
| a closure adopted per closure type (`adopt_sample_closure`, the queryable's and the reply's copies) | one adoption of the three words every closure is (`abi::ClosureBlock`) | D1 |
| the open's request, the region's assembly, the scout window | the open a region plan built where it lies (U1 R1), the window a table of the core (B12) | S1, S2 |
| the port's per-door forwarding (`impl SessionEngine for CoopEngine`, the lodge) | the core's inherent method behind the session's one lock (U1 P1), reached through `SessionApi` (`docs/design/d3-one-call-path.md` D3-8) | D3 |
| a callback table entered around each call (`ffi::callback_table`) | the row's callback (P11) | X1 |

## 3. The family table format

A **family** is three things, the shape the ownership families already have (`abi.rs`: `TypeFacts`,
`obj_null`/`obj_move`/`obj_drop`, `impl_handle_ownership7!`):

- **one body**: an `#[inline(never)]`, non-generic function taking the door's raw arguments as they came and
  the row's facts LAST, so the export's arguments stay in the registers they arrived in and the export is the
  facts' address and a jump (measured on the ownership family: 12 to 17 B an export);
- **one facts type**: plain data a `static` holds, built by a `const fn` that refuses at compile time what
  the body cannot serve (a block too small for its handle, a size past `u16`): byte sizes, offsets
  (`core::mem::offset_of!`), kinds as enums, and a function pointer only where a typed move has no data form
  (a type's own release, a kind's request builder);
- **one generator**: a `macro_rules!` macro that takes the family's rows and emits, for each row, the
  `#[no_mangle] pub unsafe extern "C" fn` with the row's name and pico's signature, whose body is casts and
  one call of the family's body with the row's facts.

A row is one line of the table, beside the type it names, as `impl_handle_ownership7!` rows are:

```rust
crate::abi::retire_doors! {
    /// Undeclare a subscriber (pico `z_undeclare_subscriber`): the family's one drop.
    z_undeclare_subscriber(z_moved_subscriber_t => z_owned_subscriber_t) -> ZResult;
    /// Undeclare a publisher (pico `z_undeclare_publisher`).
    z_undeclare_publisher(z_moved_publisher_t => z_owned_publisher_t) -> ZResult;
}
```

Attributes on a row (its `///` doc, a `#[cfg(feature = "...")]`) pass through to the export, so a row of a
feature is gated where it stands and a build without the feature has neither the export nor its facts. A row
in a feature-gated module needs no gate of its own. Rows beside their types keep every in-crate path
(`crate::pubsub::z_undeclare_subscriber`, a test's `use super::*`) and the crate root's re-exports as they are.

Why `macro_rules!` and not a build script over a data file: a row's gate is a Rust `cfg` the expansion
keeps, which a generated file would have to re-derive from features; rustfmt, clippy and the totality lints
read the expansion as the crate's own code; the ownership families are the precedent the twin already
measures; and the header, which is the contract the gates read, stays the one hand-written statement of the
ABI (section 6). A build script would add a second statement of each door's signature.

What a family's facts never hold: a copy of a value the core holds (P1), a pointer into a session (the
row is reached by the handle the door was handed), or anything mutable (the facts are `static`, shared
by every thread with no lock).

## 4. The families and their order

| step | family | doors | body over | waits on | est. B (twin, doors unless named) |
|---|---|---|---|---|---:|
| **R1** | retire: undeclare and drop of every entity handle | `z_undeclare_subscriber`, `_publisher`, `_querier`, `_queryable`, `_matching_listener`, `_transport_events_listener`, `_link_events_listener`, `z_liveliness_undeclare_token`, `ze_undeclare_advanced_publisher`, `_subscriber`, and the drops of the token, the matching listener and the two event listeners | `TypeFacts` (the type's own release in `drop`) | nothing: the proof on the current tree | -300 to -600 |
| **D1** | declare: the entity kinds as data | `z_declare_subscriber`, `z_declare_background_subscriber`, `z_declare_queryable`, `z_declare_background_queryable`, `z_liveliness_declare_subscriber`, its background door, `z_liveliness_declare_token` | `EntityFacts`: the closure's kind, the place's `object_slot::Kind`, `OwnPrefix`, whether it is announced on the caller's key, the retraction rule, the order builder (options to `EntityOrder`) | E5's `DeclareRequest` (in int-1130a) | -2,500 to -4,000 |
| **D2** | declare: filtered entities | `z_declare_publisher`, `z_declare_querier`, the matching listener doors | `FilteredFacts` (the filter's plane, the interest rule, the place); none of the three is a kind's fact on main, and the form that is left is 4.6 | D1; U1 K1 for the place to be the row's handle | -1,500 to -2,500 (the place's, taken by the handle model: 4.6) |
| **W1** | write and reply | `z_put`, `z_delete`, `z_publisher_put`, `z_publisher_delete`, `z_query_reply`, `_del`, `_err` | `SendFacts`: the options struct's field table (encoding, attachment, timestamp, source info, QoS, each `offset_of!` or absent) and its moved fields | U1 P1 (the core's inherent put and reply); the option-field reader gate taught the table form (section 6) | -2,500 to -3,500 |
| **G1** | get | `z_get`, `z_get_with_parameters_substr`, `zext_get`, `z_querier_get`, `_with_parameters_substr`, `z_liveliness_get` | `GetFacts` (the options' field table and moved fields, from-session or from-querier) | U1 P1, U6 (the get a row with its legs) | -6,000 to -8,000 |
| **A1** | accessors | `z_sample_*`, `z_query_*`, `z_reply_*` fields, `z_*_keyexpr`, `z_*_id` | closed by measurement (4.3): each is already a load or a jump | none | 0 |
| **K1** | key expressions | the owned key and every door that makes or reads one (`z_declare_keyexpr`, the clone, the constructors, `z_keyexpr_concat`, `_join`, the drop) | the six words of the owned key (4.4) and the engine's declaration found by its block | nothing: the key arena is laid out at the open already | -1,500 to -2,500 |
| **O1** | options defaults | the `*_options_default` doors | the same field table W1 and G1 read, so a default and a read cannot disagree | W1 | about 0 (already under zenoh-pico) |
| **S1, S2** | the open, the scout | `z_open`, `z_scout` | not families: one door each, as in zenoh-pico; their session work goes to U1 R1 (the open a region plan) and B12 (the window in the core) | U1 R1, B12 | -8,000 to -10,000 |
| **X1** | the callback table | every door that enters it | the row's callback (P11) | U1 S1 | -1,500 to -2,000 |
| | the port's bodies in doors | | deleted with the port trait | U1 P1 | -3,000 to -3,800 |

Sum of the ranges: -26,800 to -36,900 of the doors area, about the plan's -35,000; the advanced doors are not
in it (advanced-as-kind D and U4 price them). The order is R1 now (the generator and its proof); D1 once
int-1130a is merged, because E5's request is the core call and only its receiver changes when U1 P1 lands
(`u1-one-session-core.md` 3.5: "named as the port's are now so the doors' diff is the receiver alone"); A1
was read and needs no step (4.3); K1 waits on nothing (4.4); then W1, G1, D2 behind U1's P1 and K steps; S1, S2 and X1 are U1's own
deletions read in this area.

### 4.0 State of the steps

Read on main at `9d23f37f95` (2026-12-07), by the bodies each row replaces. A step is done when
the bodies its row replaces are gone and the tests that accept it are on main, partly when some are,
open when none are, withdrawn when it was closed without being built. Paths are under
`crates/wz-capi-pico/src`.

| step | state | commit | what is on main | left, and what it waits on |
|---|---|---|---|---|
| R1 | done | `d9284a62cf` | `abi.rs` @ `macro_rules! retire_doors`; every retire door a row of it (4.1) | nothing |
| D1 | done | `a83e69f8f7` | `door.rs` @ `pub(crate) struct EntityFacts`, `unsafe fn declare_entity`, `declare_by`; no `DeclareKind` (4.2) | nothing |
| D2 | done | `d80751470a`, `a0f689cb88`, `b642ed0636`, `dcaafa286c` | the publisher's and the querier's doors, upstream and `zext`, are rows of the declaration body (`pubsub.rs` @ `pub(crate) static PUBLISHER: crate::door::DeclareRow`), each kind a function that writes its own handle (`Declare::Written`) and is handed what its door stated beside its options as one value (`door.rs` @ `pub(crate) struct Stated`); the key's loan and the id are written by the one body of both (`write_filter::declare_filtered`); every matching listener door calls one body, and every matching status door another (`matching.rs` @ `pub(crate) unsafe fn status_on_filter(`) | nothing: read to the line in 4.6, the kinds stay functions of their rows and no `FilteredFacts` is written |
| W1 | done | `21d607ee28`, `640a2769e0` | `pubsub.rs` @ `pub(crate) struct SendFacts`, one reader `SendParts::of`; a row for each of the four write and three reply doors (4.5) | nothing |
| G1 | done | `cd25909bbc`, `cdac12a031`, `2f24c4e479` | `get.rs` @ `pub(crate) struct GetFacts`, one take `GetMoved::of`, one shape reader `GetShape::of`, one body for every get door (4.5) | nothing |
| A1 | withdrawn | none | closed by measurement (4.3): no accessor is larger than the row that would replace it | nothing |
| K1 | done (K1a); K1b withdrawn | `e7d893b682` | the owned key is its six words, no box (7.1) | nothing; K1b is closed, not taken (7.1) |
| O1 | partly | `a5728f58db` | every `*_options_default` door hands the one writer a row (`option_defaults.rs` @ `pub(crate) unsafe fn write_defaults`, `pub(crate) struct Defaults`) | a default's row and a read's row are still two statics for one struct (`pubsub.rs` @ `static PUT_SEND: SendFacts` beside `static PUT_DEFAULTS: Defaults`), so a default and a read can name a field apart. An earlier form wrote the send doors' defaults from their `SendFacts` rows (`55b997d402`); `a5728f58db`, written over it, gave every door a `Defaults` row of its own. O1's own; W1 is done, so it can start |
| S1, S2 | done, by their owners | S1: `ac51facda9` and the commits of `u1-r1-region-open.md` 3.1; S2: `6f6faedabc`, `d73bcbc6cc` | the open is a region in every build that fixes its shape (U1 R1); the scout's window is the session core's (`crates/wz-session-core/src/scouting_host/window.rs` @ `pub struct ScoutWindow`), a scout and an open's lookup run on the one window (B12) | nothing of this note's: neither was a family |
| X1 | done | `0cab4c23a0` | no `ffi::callback_table`: a thread in a callback is marked with no table to fill, and no callback is refused | nothing |
| the port's bodies in doors | withdrawn | none | U1 P1 was closed with no bytes (`u1-one-session-core.md` 5.8): the doors reach the engine as its own type, and the contract they name stays (`SessionApi`, `d3-one-call-path.md`) | nothing |

Totals: 8 done (R1, D1, D2, W1, G1, K1a, S1 and S2 as one row, X1), 1 partly (O1), 0 open,
3 withdrawn (A1, K1b, the port's bodies). What can start now: the rest of O1.

### 4.1 R1, the retire family, read to the line

Every entity's undeclare is the type's drop with a code: the subscriber's, publisher's, querier's and
queryable's undeclare call the same release their `impl_handle_ownership7!` row gives `TypeFacts`
(`free_subscriber`, `free_publisher`, `free_querier`, `free_queryable`), and the advanced ones already are
`obj_drop` and `Z_OK`. The token, the matching listener and the two event listeners have their release
in a door of its own and `None` in their facts; R1 gives each its release in the facts, so the drop and the
undeclare of each are two rows of one body.

- `abi::obj_drop` answers `Z_OK` on every path. Its order stays the type's release, then the block nulled,
  as zenoh-pico's undeclare retracts the entity and then clears its value (`vendor/zenoh-pico/src/api/api.c` @
  `z_result_t ret = _z_undeclare_subscriber(&sub->_this._val);`, then `_z_subscriber_clear`). The subscriber's, queryable's, querier's and matching listener's undeclare
  nulled the block first; they now take the order their own `z_*_drop` already had, so the undeclaration and
  the drop of one type are one path.
- `abi::retire_doors!` is the generator: a row `name(Moved => Owned) -> ZResult;` emits the undeclare that
  answers the body's code, a row without `-> ...` the drop that answers nothing.
- The token's, the matching listener's and the two event listeners' releases (`undeclare_token`,
  `retract_handle`, `release_listener_handle`) become their facts' `drop`, so `undeclare_listener` and the
  hand-written undeclare and drop doors go; `z_owned_querier_t::null_value` and
  `z_owned_liveliness_token_t::null_value`, which only those doors read, go with them.
- What stays hand-written: `ze_undeclare_sample_miss_listener` (its row is in the block's second word, which
  no facts describe), `z_undeclare_keyexpr` (it takes the session the key was declared on).

### 4.2 D1, the declare family, read to the line

D1 has landed on doors-g's handle model (`docs/c-abi-migration/doors-g.md` section 10). Each kind whose
handle is its row of the session's tables is declared by one body, `door::declare_entity` over
`door::declare_by`, from its `EntityFacts` row. The row of each door is `DeclareRow { declare:
Declare::Entity(&FACTS), .. }`, and `DeclareKind` is gone from these kinds. The body:
1. read the set of links the door states;
2. run the prologue (`OnClosed::Refuse`), which drops the moved closure on a refusal;
3. let the facts' `order` adopt the closure and read the options where they lie;
4. take the key the facts announce the entity on (`EntityFacts::announced_on`);
5. make one `DeclareRequest { own, held, announced_on, retracts_naming_key, links, order }` and call
   `declare_entity`;
6. write the owned block as an `EntityHandle { engine, row }`, lending the key where the facts say so.

A refusal writes nothing, and a background door writes no handle.

| fact | subscriber | queryable | liveliness subscriber | token |
|---|---|---|---|---|
| `own` | `NonWild` | `NonWild` | `Whole` | `Whole` |
| `on_callers_key` (announced on the caller's key) | yes | no | no | no |
| `retraction` (names the key) | `ByRole` | `ByRole` | `ById` (never) | `NamingKey` (always) |
| `lends_key` (`z_*_keyexpr`) | yes | yes | yes | no |
| `door` (where a refusal is answered) | `Entity` | `Entity` | `Entity` | `Token` |
| `order` (options to `EntityOrder`) | `allowed_origin` | `complete`, `allowed_origin` | `history` | none |

The rows using these facts:
- `z_declare_subscriber` and its background door share `SUBSCRIBER_FACTS`.
- `z_declare_queryable` and its background door share `QUERYABLE_FACTS`.
- A history cache's queryable has `HISTORY_QUERYABLE_FACTS`: the queryable's facts with a cache's order.
- `z_liveliness_declare_subscriber` and its background door share `LIVELINESS_SUBSCRIBER_FACTS`.
- `z_liveliness_declare_token` has `TOKEN_FACTS`.
- The advanced subscriber declares its plain entities by `declare_by` with the same facts
  (`advanced::facts_of`).

Every kind is released by the one `entity_handle::release_entity_handle`, and so are a matching
listener and a declaration listener: their doors write the same `EntityHandle`, the engine's row
holds their C closure, and what each kind's undeclaration answers is read off its row's word
(`entity_handle.rs` @ `pub(crate) fn undeclare_code`: `Z_OK` for a matching listener's row, what the
undeclaration found for every other kind; `32c06ac2da` took the `UndeclareAnswer` fact of `TypeFacts`
out for it). The place, `SubscriberState`,
`fill_subscriber_place` and `settle_subscriber` are deleted. `token_state.rs` is the token's link-state
door, not the old store.

Tests (`door::tests`), each with the change that turns it red:
- `one_body_declares_each_kind_with_its_own_facts`: a body that reads `own` from another kind's facts.
- `each_declaring_door_reads_its_own_kinds_rules`: a door row naming another kind's facts (seen red:
  the queryable door pointed at the subscriber's facts), a rule written as another kind's, or an
  announce rule read from a row other than the kind's own.
- `each_kind_lends_its_key_by_its_own_facts`: a body that reads `lends_key` from the token's facts (the
  lending kinds would lend none). The other direction is not visible there: the cooperative engine
  answers a token's declaration with no key, so the token lends none whatever rule is read.
- `each_retraction_reads_the_role_only_where_its_kind_does`: a retraction rule that reads the role where
  its kind does not.

What D1 leaves to other steps:
- The connectivity listeners' five rows declare through `Declare::Written` (doors-g P1d): each kind
  writes its engine and its id on its session's hub into the block, none for a background door.
  No kind declared through `Declare::Place` and `DeclareKind` after that, so both are gone.
- The publisher and the querier write their own handle (`Declare::Written`), which is D2.
- The doors' bytes this step moved are measured by `nm` when the lane lands, against the estimate in
  section 4.

### 4.3 A1, closed by measurement

The accessors were read by their symbols' bytes in the client image (`pico-client-coop-nostd`, built from
93bd1fdaff, `nm --size-sort`) before any family was written for them. Twenty accessor exports
(`z_sample_*`, `z_source_info_id`, `z_timestamp_id`, `z_publisher_keyexpr`, `z_subscriber_keyexpr`)
come to 470 B: nineteen are 4 to 35 B each, a load of the marshal's field and a return, or a jump to the
type's shared body (`z_sample_loan` and its kin, 12 B). A family export is the facts' address and a jump,
12 to 17 B on the ownership family (section 3), so a row per accessor would be no smaller than the
accessor it replaced, and the facts table would be added to the image. No step is written for them.

The one accessor over 40 B is `z_subscriber_keyexpr` (140 B), which reads the key the subscriber's row
holds through the session. Its body is the session's lookup of the row's key, which shrinks with the
engine's key bodies (K1b, 4.4) rather than with a field table. The `z_view_keyexpr_*` constructors (4 to 20 B)
are not accessors and are as small.

### 4.4 K1, read to the line

Read in the client image (`pico-client-coop-nostd`, `nm --size-sort`, built at the coordinator's tree of
2026-12-06): the doors' key bodies come to about 6,800 B (`lent_of` 1,192, `store_canonized` 920,
`key_from` 914, `z_declare_keyexpr` 709, `DeclaredKeyexpr::kept_with` 608, `judge_canon` 496,
`key_compose` 330, `store_owned_keyexpr` 181, `WireDeclaration::held` 178, `KeyText::owned` and
`::kept` 281, the drops 223, the rest under 150 each); the engine's declaration about 2,700 B
(`SessionTables::declare_keyexpr_on` monomorphized for the engine's id rule 1,210, `acquire_keyexpr_on`
364, `SessionKeys::key` 350, the hold's release 466 and retain 206, the row lookups 424); the arena's
own bodies about 1,100 B.

What the doors still carry that no fact of the key asks for:

1. A key the program owns lies in a box of the heap, or for a declared one in a slot of the process's
   pool of kind 13, behind word 3 of its six words, and words 4 and 5 are padding. zenoh-pico's owned
   key is its own 48 bytes (`vendor/zenoh-pico/include/zenoh-pico/session/keyexpr.h` @
   `} _z_declared_keyexpr_t;`), and nothing in wz's key needs a place apart: it holds no pointer to
   itself, so a program that copies the struct moves it whole.
2. The declaration a key holds keeps its id, how many bytes it covers and its links beside the address
   of its row's count, though the row's head holds each of them where the count is: every holder keeps
   a copy of facts that never change while it holds the row.
3. The text keeps its block's place (`HeldKey::at`) beside its address, though a block lies a header's
   bytes before its text in its arena, which can say the one from the other.
4. `KeyText::engine`, `WireDeclaration::{taken, engine_at, with_engine, is_on}` and `key_arena`'s
   `Option` keep the shape of a second engine reached as a trait object, which the library no longer
   builds (`crate::session::Engine` is the cooperative engine alone).

**K1a: the owned key is its six words.** `DeclaredKeyexpr` is laid out over `z_owned_keyexpr_t`:

| word | what it holds |
|---|---|
| 0, 1 | the text, start and length (`HeldKey`, these two words): a block of the session's key arena, or a copy of its own |
| 2 | the address of the declaration's facts at the head of its row (`KeyexprFacts`: its count, its id, its links), the proof marks in the two low bits as now |
| 3 | the engine the text and the declaration lie in (one `EngineHold`), null for a key made with no session or after its session closed |
| 4 | how many bytes of the key the declaration covers, `0` for none |
| 5 | the declaration's row (its handle, whose generation the count is checked against), `0` for a hold that holds nothing |

So a loan of a kept key is the key: slot 3 of a loan is null for a view, the row's words tagged for an
entity's, and an engine's address, untagged, for a kept key, whose words 4 and 5 are read where the
loan points. No box, no pool of kind 13 (the `keyexprs` count of `zext_object_pool_counts_t` stays in
the struct, of no effect, as the counts of the kinds before it that left the pools); `z_declare_keyexpr`,
the clone, the constructors and the compositions write the words where the program's struct lies. The
arena gives back a held text's block by the text's address (`KeysLocked::adopt_text`), so `HeldKey` is
the two words of the loan. `KeyexprHead` begins with `KeyexprFacts` (`#[repr(C)]`), so a holder reads
the id and the links at the row's address with no lock, where it already takes and gives back its holds.

One reading changes: a key whose hold holds nothing (copied after its declaration was retracted, or made
of a key whose session closed) names no declaration on the wire and goes whole, where it named the id the
declaration had; that id may name another declaration by then. The rest reads as before, and the tests
of `keyexpr.rs`, `held_keys.rs` and `process_pool.rs` that name the box or the pool are rewritten to
the words.

**K1b: the declaration found by its block.** The text of a key lies once in a session whatever holds it:
the arena keeps one block per text, which a declaration's row, an entity's row and an object's `HeldKey`
share. Their counts are apart because they count different things: the block's holders hold the text, the
row's hold the declaration, and an entity that holds the text keeps no declaration standing. So the
three holders are one table of texts and one of declarations, and K1b makes the second found through the
first: `declare_keyexpr_on` holds the text first and finds a standing declaration by its block's address,
with no second compare of the text, and takes the id rule (the shared dictionary or none) as a value,
not a closure each engine monomorphizes. It is read to the line on K1a's tree and measured there; its
estimate is the engine's 2,700 B less what the walk and the closure carry.

Estimate: K1a -1,000 to -1,600 (the box and the pool's paths, the store, the copied facts, the second
engine's shape); K1b -500 to -900.

### 4.5 W1 and G1, as landed

**W1** (`21d607ee28` the write doors, `640a2769e0` the reply doors). `SendFacts` is where an options
struct of a write or reply door holds what the door sends beside its payload, each field's offset or
none (`pubsub.rs` @ `pub(crate) struct SendFacts`, the levels in `LevelFacts`); an offset is made by
`option_fields::field_at!`, which holds the field to its type when it is compiled. The rows are
`PUT_SEND`, `DELETE_SEND`, `PUBLISHER_PUT_SEND`, `PUBLISHER_DELETE_SEND` (`pubsub.rs`) and
`REPLY_SEND`, `REPLY_DEL_SEND`, `REPLY_ERR_SEND` (`query.rs`), all read by one out-of-line body
(`pubsub.rs` @ `pub(crate) unsafe fn of(options: *const c_void, facts: &'static SendFacts)`), which
takes the moved attachment and encoding first, so a refusal after has spent them. The per-door
readers and the replies' tail cast are gone.

Tests, each with the change that turns it red:
- `pubsub::tests::every_write_row_reads_its_own_struct`, `query::tests::every_reply_row_reads_its_own_struct`:
  a row whose offset names another field than the struct holds the value in, or a body that reads
  a field from another row's offsets.
- `pubsub::tests::each_write_door_reads_its_options_through_its_row`,
  `query::tests::each_reply_door_reads_its_options_through_its_row`: a door that keeps a reader of
  its own or hands the body another door's row.

**G1** (`cd25909bbc` the options through their tables, `cdac12a031` one body for every get door,
`2f24c4e479` the tables built only where they are read). `GetFacts` is where a get door's options hold
what the get moves in (`get.rs` @ `pub(crate) struct GetFacts`; the rows `GET_MOVED`,
`querier::QUERIER_GET_MOVED`, `liveliness::LIVELINESS_GET_MOVED`), taken once by `GetMoved::of`; what
a get states (target, consolidation, timeout, levels) is a second table (`ShapeFacts`) read by `GetShape::of`, one
reader for `z_get_options_t` and `z_querier_options_t`. `get_family` asks a query or a liveliness
snapshot as data of one get; `ask_snapshot`, `asked_on_session`, `issue_get` and `get_door` are
folded into it.

Tests: `get::tests::a_get_doors_options_move_their_parts_in_through_its_table_once`,
`a_get_doors_token_is_taken_through_its_table_once`, `a_gets_shape_reads_each_field_the_caller_set`,
`a_null_gets_shape_is_the_default_options_shape`.

The gate was taught the table form ahead of both, as section 6 asked: a field a `*Facts` static
names in `field_at!` or `offset_of!` is read (`scripts/lib/pico_option_field_reader_gate.py`), and a
`Defaults` row, which names the fields a default writes, reads nothing.

What was not recorded when they landed: the doors' bytes each moved, against the estimates of
section 4. They are read by `nm` on the twin and the client by the main session.

### 4.6 D2, read to the line

Read on main at `7d6093fac6` (2026-12-07). Section 4's row names `FilteredFacts` (the filter's
plane, the interest rule, the place). None of the three is a fact of a kind on this tree:

- **The place** is gone. A publisher's block is its engine and its filter's row (`pubsub.rs` @
  `pub(crate) struct PublisherHandle`, `42b837ad9e`), a querier's its engine, its filter and what
  its gets inherit (`querier.rs` @ `pub(crate) struct QuerierHandle`, `3c959b6f6c`). Neither takes
  a place of the arena, and no file of the crate names `PublisherState`.
- **The interest rule** is the session's, not the kind's: one function of the session's role
  (`write_filter.rs` @ `fn interest_rule(mode: WhatAmI)`), read inside the one body that declares
  the filter of both kinds (`write_filter.rs` @ `pub(crate) fn declare_filtered(`, `a0f689cb88`).
- **The plane** is a constant for a publisher and is read from the options for a querier
  (`querier.rs` @ `complete_required: shape.target`), so it is a value of the request, not of a
  `static`.

What the two kinds' functions do (`pubsub.rs` @ `unsafe fn declare_publisher_with(`, `querier.rs`
@ `unsafe fn declare_querier_into(`), in the order they do it:

| move | publisher | querier | written |
|---|---|---|---|
| take what the options move in, before any refusal | the encoding, read with the QoS (`PublisherQos::declared_by`) | the encoding (`querier_encoding`) | per kind: two options structs |
| admit the door's set | `links.admitted()` | the same | once (`door_links.rs` @ `pub(crate) const fn admitted(self) -> Result<LinkRestriction, ZResult>`) |
| admit the door's node and address the QoS to it | `node.admitted()`, `PublisherQos::addressed` | none: no door of a querier states a node | the publisher's |
| the session and the key, a closed session met by the declaration | `declaration_prologue(.., OnClosed::Declare)` | the same | once |
| the set the session's config gives the key | `entity_set` | the same | once |
| read the rest of the options | done in the first move (`QosLevels::stated`, the one body a put's and a delete's options are read by too) | `GetShape::of(options, &QUERIER_SHAPE)`, G1's field table | once each, the querier's as data |
| the request | the subscribers' plane, the session's own counted by the destination, the encoding's schema kept in the row, the node; an encoding id its bits cannot hold refused | the queryables' plane, complete ones alone by the target, the session's own by the destination, no schema, no node | per kind |
| the filter, the key's loan, the id | `declare_filtered` | the same | once |
| after the filter stands | the plain way kept in the row (`keep_plain`), the retry its session admits | none | the publisher's |
| the handle | engine, filter, bits, loan | engine, filter, loan, shape, encoding, links | per kind |

Every move the two share is one call of a body that is one already. What differs is typed on both
sides of the engine's call: before it, what the options state, in two structs and two value types;
after it, two handles of different members. The publisher's value is `PublisherQos`, which an
advanced publisher declares its two publishers with through no door (`advanced_block.rs` @
`PlainPublisher::declare(session, keyexpr, declared, options.links)`), so the publisher's
declaration is a body below its door (`PlainPublisher::declare_on`) and stays one. A facts type for
the two kinds would hold one function for the moves before the call, one for the moves after, and
a value of either kind's type carried between them with its type erased: more than the two
functions it replaces, and less typed. Section 3 keeps a function pointer where a typed move has no
data form (a kind's request builder), and the row holds that pointer: `Declare::Written(kind)`. So
the kinds stay functions of their rows and no `FilteredFacts` is written. This is a reading of the
bodies, not a measurement.

What D2 had left, both small, and both written since (`b642ed0636` D2a, `dcaafa286c` D2b):

- **D2a: one filtered door is not a row.** `zext_declare_publisher` (`publication.rs`) states a
  node beside its set, and the declaration body has no word for a node, so the door comes through
  `pubsub.rs` @ `pub(crate) unsafe fn declare_publisher_ext(`: a second copy of the body's refusal
  of a null block, its nulling and its answer. The form: what a declaring door states beside its
  upstream options is one value, `door::Stated { links, node }`, which the body hands the row's
  kind where it hands the set now (`door.rs` @ `pub(crate) type DeclareInto`). The door is then
  `door::declare_stated(&PUBLISHER, ..)`, as `zext_declare_querier` is
  `door::declare_on(&QUERIER, ..)` (`link_sets.rs` @ `&crate::querier::QUERIER,`);
  `declare_publisher_ext` is deleted and `declare_publisher_with`, left with one caller, is the
  row's kind. A kind no door hands a node reads none, as a listener's kind reads no set. A build
  with neither `switch-doors` nor `publication-options` keeps no byte of the value: `DoorLinks`
  and `DoorNode` hold nothing there.
- **D2b: the matching status is written three times** (`matching.rs` @
  `fn z_publisher_get_matching_status(`, `querier.rs` @ `fn z_querier_get_matching_status(`,
  `advanced.rs` @ `fn ze_advanced_publisher_get_matching_status(`), each the same two refusals
  and the same read of its filter. One body beside the listeners' (`matching.rs` @
  `pub(crate) unsafe fn declare_on_filter(`), each door its kind's filter and one call.

What is not written, and why:

- **A head both handles share.** Both blocks lead with the engine and then the filter, so one map
  from a block to its filter could serve `publisher_filter` and `querier_filter`. It would read a
  publisher's block through a type that is not the publisher's to save a body of three lines, and
  the publisher's filter lies in `PlainPublisher`, which an advanced publisher's block holds with
  no engine before it. Each kind keeps its own map.
- **A generator for the matching doors.** Nine exports of three shapes, each its kind's filter and
  one call after D2b; rows would state the same three names for each kind.

Estimate: the row's -1,500 to -2,500 priced a place and its fill for each kind, which the handle
model took before this reading (`42b837ad9e`, `3c959b6f6c`, `a0f689cb88`). D2a and D2b are about 0
on the images: D2a's door is in a build only with `switch-doors` or `publication-options`, both off
in the pico preset, and D2b moves two refusals and a read into one body. Neither may grow an image.
Nothing here was built or measured by this lane.

Tests, each with the change that turns it red:
- D2a: `door::tests::a_kind_that_writes_its_handle_is_handed_its_doors_node`: a body that hands its
  kind no node for a door that stated one, a node for an upstream door, or a handle for a refused
  node. `publication::tests::a_publisher_refused_for_its_statement_takes_its_encoding_and_leaves_its_block_null`:
  a door that answers its statement's refusal before its kind took what the options moved in, or
  that leaves the block as it was. The standing `a_publisher_declared_into_nothing_is_refused` and
  the `sessions` tests of a publisher for one node hold the door's answers as they were.
- D2b: `matching::tests::a_status_asked_of_no_filter_or_into_nothing_is_refused`: a body that
  writes a status for no entity or through a null pointer.

## 5. What stays hand-written, and why

- **The header** (`include/wz_capi_pico.h`) and the layout pins (`csrc/pico_layout_pins.c`, the
  `const _` size assertions in `lib.rs`): the ABI's contract, read by the gates; generation never writes them.
- **The types**: each `repr(C)` struct is pico's layout of its header, field by field; a family names the
  types, it does not define them.
- **The doors no family has**: `z_open`, `z_close`, `z_scout`, `zp_config_insert`, `z_info_links`,
  `z_info_transports`, the `zp_*` drive doors; zenoh-pico has one body each too.
- **Values with semantics of their own type**: the payload (`z_owned_bytes_t`'s borrow tag in its last
  word, `HandleOwnership`), the owned and view key expressions (their slot layout, `abi.rs`), the sample-miss
  listener (its row in the block), `z_undeclare_keyexpr` (it takes the session).
- **The closure family** (`impl_closure_doors!`) and the connectivity values (`ValueFacts`,
  twin-doors-data DD1): already families of this form.

## 6. The C ABI, the header, and how the gates see it

Generation changes bodies, never the ABI: each row's export keeps its name (the row's identifier is the
symbol), its parameters' C types and its return type; no struct changes layout; the header is unchanged.

| gate | what it reads | what U2 changes for it |
|---|---|---|
| `drop_in_header_gate.py` | the header against zenoh-pico's preprocessed header | nothing: the header is hand-written and unchanged |
| `abi_stamp_gate.py` | the artifact's `wz-abi-stamp` note | nothing: the revision moves only with a symbol or a layout, and neither moves |
| `nm`-based export reads (the size ledger, Layer E's drop-in leg) | the release library's defined symbols | the same set; an export's body becomes a jump |
| `pico_option_field_reader_gate.py` | text: `(*options).field` read in a function taking the options type | R1 and D1 read no options differently; W1, G1 and O1 read fields through a field table, which the gate must count as a read (a field named in a facts `static`'s `offset_of!(T, field)`) before they land: a gate change in its own commit, with its selftest fixture, ahead of W1 |
| `size_ledger_gate.py`, `inline_copies_gate.py` | function bytes by owner and area; inlined copies | the bodies stay in the doors area (owner `wz_capi_pico::abi`, `::door`), each `#[inline(never)]`: one copy. A row's facts are a few bytes of `.rodata`, which the ledger does not count; the main session reads the image's `.rodata` beside the area so a move from text to data is not read as a removal |
| totality lints (P6) | the crate's `deny` list | the bodies index nothing and do no unchecked arithmetic |
| cbindgen | not used for this library: the pico header is wz's own clean-room statement, checked against upstream's by the gate above; cbindgen appears only as zenoh-c's own header in `wz-capi-c`'s oracle | nothing |

## 7. Steps

Each step deletes the bodies it replaces in its own commit and adds the tests named here.

| step | commit | test, and the line whose change turns it red |
|---|---|---|
| U2-0 | this note | |
| R1 | `refactor(capi-pico)`: the entity retire doors as rows of one body | `abi::tests::a_retire_row_lets_its_handle_go_once_and_answers_what_it_found` (a generated row that calls anything but `obj_drop` with its own type's facts, frees twice, leaves the padding, or answers another code reds it; the test was written as `..._answers_ok` and took this name when an undeclaration came to answer what it found) and `abi::tests::a_retire_row_answers_its_gravestones_code_and_its_releases_code`; `abi::tests::every_retired_entity_names_its_release` (an entity type whose facts go back to `None` reds it: its undeclaration would answer `Z_OK` and retract nothing); the existing `obj_drop_frees_once_and_leaves_the_block_null`, `connectivity::tests::an_undeclared_null_listener_is_a_success` and the doors' round trips (`tests/it/files/pubsub_roundtrip.rs`'s self-undeclare leg, `matching_listener_release.rs`, `connectivity_events.rs`) |
| D1 | `refactor(capi-pico)`: the entity kinds of the declare family as facts | `door::tests`: one body over two facts rows declares each with its own `OwnPrefix` and announce rule (a body that reads either from the wrong row reds it); the declare round trips |
| A1 | none: closed by measurement (4.3) | |
| K1a | `refactor(capi-pico)`: the owned key is its six words | `keyexpr::tests`: a declared key, its clone and a join each read back their text, name the declaration on the wire and give the declaration back with the last of them (a word read from the wrong place, a hold not taken or given back twice reds it); a key copied after its declaration went goes whole; `process_pool::tests` with no pool of kind 13; the doors' round trips |
| K1b | `refactor(session-core)`: a declaration found by its text's block | `session_tables::tests`: a key declared twice holds one row, one declared on another set holds its own, and one whose row was retracted is declared apart (a find by text that no longer compares the block reds it) |
| W1, G1 | landed: 4.5 | 4.5 |
| D2 | partly: 4.0; its form on this tree and its two steps left, D2a and D2b: 4.6 | 4.6 |
| O1 | partly: 4.0 | written with the step |

What to measure for R1: the twin's doors area and the client's (the client has the subscriber, publisher
and their undeclares), the exports named in 4.1 and `obj_drop`, the image's `.rodata`.

### 7.1 K1, read by measurement

K1 was split in two. K1a makes the owned key six words long. On main it is `e7d893b682`. (It was
measured as `c56f12db05`, the merge that carried it on its branch, which ended at `219d5e9f6c`;
neither of those two is an ancestor of main, whose copy of the branch's tip is `3ec9396d6a`.) K1b would find a declaration by the block that holds its text, not by
the text itself. The main session measured the key symbols of K1a against its merge base `65b5d2c788`.
The symbols counted are the declare path, `mint_expr`, the lent keys' `shared`, the session keys'
`key` and every symbol whose name has `keyexpr` in it:

| image | merge base | K1a | delta |
|---|---|---|---|
| `pico-client-coop-nostd` | 19,817 | 19,540 | -277 |
| `pico-api-coop-nostd` | 20,601 | 20,329 | -272 |

K1a's own bodies account for the delta. The holder types (`held`, `owned`, `kept`) are gone, and so is
`store_owned_keyexpr`. In their place come `hold_shared`, `kept_text` and `owned_text`, and
`z_undeclare_keyexpr` grows to take its row's release.

K1b is closed, not taken, for two reasons:

- The bytes K1b was written for are not in the images. The plan was to merge the monomorphised copies
  of `declare_keyexpr_on` once the id rule became a value. Each image has one copy (1,209 and 1,233
  bytes), and `mint_expr` has no symbol of its own because it is inlined. With no copies to merge,
  K1b saves no bytes.
- The large key bodies left are the size of one body, not the number of copies: `declare_keyexpr_on`,
  `lent_of`, `acquire_keyexpr_on`, `kept_with` and `z_declare_keyexpr`. A step on the declare
  path's own structure reaches them; K1b does not.

Should the same text be held in two blocks? `KeySpace::key` makes a new block without looking for one
that already holds the text. Only `KeySpace::kept`, which `shared` calls first, shares a block. So two
blocks with the same text happen: a pending get's key is made by `key`, and a declaration of the same
text shares that block or makes its own. The current code has no path that goes wrong with two such
blocks, for three reasons:

- Each block counts its own holders. `ArenaBytes`'s clone and drop act on that block's count, and
  `release` gives that block back alone.
- Every comparison of keys is by text. `KeyRef`'s equality compares `as_str`, and
  `declare_keyexpr_on` finds a declaration by its text and its links.
- `kept` walks every held block and shares the first whose bytes equal the text. That block's
  holders read the same bytes either way.

The cost is only the bytes of the second block, which `used` counts and the arena's bound refuses like
any other block. The one thing that would go wrong with two blocks is a find by block identity, which is
K1b's own find: a declaration whose text lies in the other block would be missed and declared apart
under a new id. This is a further reason not to take K1b. It is not a fault of the current code.

## 8. Interlocks

| lane, step | seam | how U2 takes it |
|---|---|---|
| U1 P1 (the core's inherent methods) | the core call of every family body | the family bodies call the request methods by the port's names now; P1 changes the receiver alone |
| doors-g, P1's handle model (a C owned handle is the session row's slot handle, no second place per entity) | how a family maps the handle to the row; `TypeFacts.drop`; D1's place fill | the families read word 0 of the owned block as the handle and a zero block as null, which the slot handle keeps; once every entity's release is one call over its slot handle, the retire rows' releases are one function and D1 writes the handle the declaration answers in place of a filled place. D1 is written on doors-g's handle model, not beside it |
| U1 K1, K3, R1 | the place a declaration fills, a row's fields, the open | D2 and A1's row fields wait on them; S1 is R1's deletion read in this area |
| entity-machine E3, E5 | `DeclareRequest`, `EntityOrder`, one store | D1 builds on E5; the token joins D1's table with E3's one store |
| doors-l4 (`door::DeclareRow`) | the declare rows | D1 keeps the row and replaces its kind function by facts |
| twin-doors-data (`ValueFacts`) | the connectivity values | already a family of this form |
| advanced-as-kind (D, U4) | the advanced doors | not U2's; the two advanced undeclares are R1 rows because their bodies already are the family's |
| U3, codec ADR 0171, driver F3/F4 | none in the doors | |

## 9. What this note does not claim

- No figure here was built or measured by this lane: section 1's are the explain of `0fe9d340b8`, the
  steps' are estimates from the bodies named, each to be read on the main session's explain at its SHA.
- That R1 moves the doors area much: its value is the generator and the order of the drop, a few hundred
  bytes; the family's bytes are D1 onward, and most of them wait on U1.
- That the sum reaches the plan's -35,000 without U1: W1, G1, D2, S1, S2 and X1 are written on U1's
  structure.
