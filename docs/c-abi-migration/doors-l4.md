# The doors as rows: one body per door family, the door a row (doors-l4)

This is the lane design of L4 in `twin-budget.md` section 3.0 (the owner's ruling of
2026-11-29): a door is a thin boundary that validates its arguments, maps them to a session
command and maps the answer to the preset's code, with one body per door family and the type as
data. It reads how zenoh-pico writes the same doors, prices wz's door bodies family by family,
states the structure that replaces each family, the bodies the replacement deletes and the bytes
each case is expected to keep, and orders the steps.

Nothing in this document was built or measured by it. "Measured" numbers are the readings of
section 1; "est." numbers are estimates with their basis beside them.

## 1. Readings

- The twin's explain run: `explain-pico-api-coop-nostd.json` (schema 6, zenoh-pico pin
  `6a881c21dad1`, 2026-11-28, main's run on int-1128m `cd4e64b41a`), whole-body bytes per
  symbol summed over the areas the line table splits them into. The doors area: wz 146,257 B in
  867 bodies, zenoh-pico 61,195 B in 833 bodies. The brief's 136,959 B is the same area after the
  landed lanes of 11-28 (`api-size.md`).
- The whole-binary per-symbol maps of 11-29: `ts10-api.json` (twin) and `tt7-client.json`
  (client).
- The per-feature run of 11-29 (`per-feature-1129.txt`): the doors cells, wz less zenoh-pico,
  advanced +32,458, query +10,723, queryable +7,358, scout +5,466, liveliness +1,285,
  liveliness-get +881, multi-thread +574.
- Base of this lane: `1a462b7ffa` with ext-doors `4509c0b563` merged (`5654a01317`).

## 2. How zenoh-pico writes a door

zenoh-pico's API file holds a door and nothing under it. Every family is one macro or one
function, and the work is a call into the session's layer, counted there.

- Ownership. `vendor/zenoh-pico/include/zenoh-pico/api/olv_macros.h` @
  `#define _Z_OWNED_FUNCTIONS_VALUE_IMPL_PREFIX_INNER` writes null, check, loan, move, take,
  drop and clone of a type from its `f_check`, `f_null`, `f_copy`, `f_move`, `f_drop`;
  `@ #define _Z_OWNED_FUNCTIONS_CLOSURE_IMPL_PREFIX` the same for every closure. Measured: 289
  ownership bodies, 6,876 B in the twin; wz's are 88 bodies, 2,805 B, each export a call into
  `abi::obj_null`, `obj_check`, `obj_move`, `obj_drop` with the type's `TypeFacts`, the closures
  into `closure_check` and `closure_drop` (`twin-budget.md` section 3.7). This family is already
  rows; it is the seed of the others.
- A declaration takes the closure, reads its options or their defaults and calls the session's
  one declare. `vendor/zenoh-pico/src/api/api.c`
  @ `_z_closure_sample_t closure = callback->_this._val;` (`z_declare_subscriber`, 222 B),
  `vendor/zenoh-pico/src/api/api.c` @ `_z_closure_query_t closure = callback->_this._val;`
  (`z_declare_queryable`, 205 B); the background door is the owned door with no out-parameter
  (`vendor/zenoh-pico/src/api/api.c`
  @ `return z_declare_subscriber(zs, NULL, keyexpr, callback, options);`, 20 B).
  `vendor/zenoh-pico/src/api/liveliness.c`
  @ `return _z_declare_liveliness_token(zs, &token->_val, keyexpr);` (9 B),
  `vendor/zenoh-pico/src/api/liveliness.c` @ `_z_closure_sample_t closure = callback->_this._val;`
  (`z_liveliness_declare_subscriber`, 244 B).
- A get copies its options or their defaults and calls the session's one query.
  `vendor/zenoh-pico/src/api/api.c`
  @ `ret = _z_query(zs, _z_optional_id_make_none(), keyexpr, parameters, parameters_len, opt.target,`
  (`z_get_with_parameters_substr`, 355 B); the querier's get is the same call with the querier's
  own options (`vendor/zenoh-pico/src/api/api.c` @ `z_querier_get_options_default(&opt);`,
  409 B); `vendor/zenoh-pico/src/api/liveliness.c` @ `ret = _z_liveliness_query(zs, keyexpr,`
  (198 B).
- Options defaults are field writes (`vendor/zenoh-pico/src/api/api.c`
  @ `void z_get_options_default(z_get_options_t *options) {`, 76 B); a door reading NULL options copies the defaults into a local and reads that.

## 3. wz's doors, family by family

Whole bodies from the twin's explain run (section 1), doors area unless named.

### 3.1 Declarations (subscriber, liveliness subscriber, queryable, token)

| body | wz | what it holds |
|---|---:|---|
| `pubsub::declare_subscriber_with` | 1,353 | closure adoption, the prologue, the place, the sink, the declaration, the settle |
| `liveliness::declare_liveliness_subscriber_with` | 397 | the same adoption, prologue and place for the second subscriber kind |
| `liveliness::declare_liveliness_subscriber_in` | 836 | the sink, the place's fill, the key, the declaration, the settle |
| `query::declare_queryable_in` | 709 | adoption, the options, the place's fill, the declaration |
| `z_declare_queryable`, `z_declare_background_queryable` | 221, 202 | each with `queryable_place` (the prologue, the place, the closure's drop on refusal) inlined |
| `z_liveliness_declare_token` | 253 | the prologue, the place, the declaration, the out-parameter |
| `z_declare_subscriber`, `z_declare_background_subscriber`, `z_liveliness_declare_subscriber`, `z_liveliness_declare_background_subscriber` | 83, 68, 81, 79 | the out-parameter's write or the background let-go |
| total | 4,282 | zenoh-pico's doors of the same seven: 942 (220, 20, 244, 20, 205, 20, 9 is the token; its `_z_declare_*` are sessions) |

The same five moves (refuse a null out-parameter before the closure is touched; consume the
closure on every path; read the session and the key; take the kind's place; write the handle or
let the background place go) are written once per kind. What differs per kind is the place's type,
the options read and the declaration call.

### 3.2 Gets (session, querier, addressed)

| body | wz | zenoh-pico |
|---|---:|---:|
| `get::get_inner` | 1,720 | `z_get_with_parameters_substr` 355 |
| `z_querier_get_with_parameters_substr` | 1,640 | 409 |
| `z_get`, `z_get_with_parameters_substr`, `zext_get_to_peer`, `z_querier_get` | 91, 32, 140, 60 | 73, -, -, 71 |
| total | 3,683 | 908 |

`get_inner` and the querier's body do the same work in the same order: take the moved options,
adopt the closure, read where the get is asked from, count the closure where its owner waits for
it, read the shape and the parameters, lend the ask, issue it. They part only in where the key,
the shape, the fallback encoding and the token come from (a session and the get's options, or a
querier's place).

### 3.3 Text of an endpoint

`PicoEndpoint::write_text` is generic over its sink and compiled three times: 743 (`text`), 344
(`kept_text`), 145 (`text_len`), 1,232 B for one loop over the link's keys. zenoh-pico writes a
link's text once as the peer is made (`twin-budget.md` section 3.7).

### 3.4 Options defaults

Fourteen `z_*_options_default` bodies, 468 B (`z_put_options_default` 62, `z_querier_options_default`
60, `z_get_options_default` 59, ...); zenoh-pico's 23 are 566 B. Already under zenoh-pico's; a
static image per type and one copy body is the row form, priced in section 5 and taken only if it
measures smaller.

### 3.5 What the doors area holds that is not a door family

Read by owner of the bodies, so the remainder is not mistaken for this lane's:

| part | wz (doors) | zenoh-pico | the structure that removes it | lane |
|---|---:|---:|---|---|
| the advanced feature (`wz_ext_pubsub::*`, `advanced`, `advanced_forms`, `advanced_plane`) | about 45,300 | about 29,000 (`advanced_subscriber.c`, `advanced_publisher.c` and their headers) | D: advanced on the session's rows | twin-advanced (B7, B8) |
| `z_open` with `open_request` | 7,525 | 1,323 | the open's region plan, the config read once | open-next, client-l2 |
| `z_scout`, `ScoutConfig::read`, the window | 3,583 | 451 | the scout window in the session core | twin-edge (B12) |
| `clone_query_marshal`, `QueryMarshal::reply`, `flush_one` | 3,307 | 359 | the query object a row handle | B12 with B6 |
| the per-kind key and declaration inside 3.1's bodies, `FilteredKey::declare_at` 859, `declare_queryable_on` 930, `declare_token` 421 | 2,210 | (sessions) | one declare of the session with the kind as data | entity machine (E2, E3), B6 |
| `keyexpr` bodies of the doors | 7,063 | 1,742 (+ its keyexpr area) | attribution: the twin's keyexpr area is 2,564 under zenoh-pico's | ledger rule |
| `bytes` | 6,134 | (language area) | attribution (`twin-budget.md` section 2.4) | ledger rule |

## 4. The structure

A door family is one body out of line and a table of rows; a door is its row and a jump.

- **`door::DeclareRow`**: `{ on_closed, declare }` where `declare` is the kind's one function of
  a `Declaring` (the session's handle, the admitted key, the caller's key, the moved closure, the
  options, background or not) answering the kind's place filled and declared, and `let_go` the
  kind's release of a background place. `door::declare` is the one body: it refuses a null
  out-parameter before the closure is touched, refuses a null closure, reads the session and the
  key (`session::declaration_prologue`) and on a refusal drops the closure through the one closure
  drop (`abi::closure_drop`), calls the row's `declare`, and writes the handle into the owned
  block or lets the background place go. The kinds' functions keep only what differs: the
  place's type and fill, the options, the declaration call. When the session core declares with
  the kind as data (E2, E3), each row's `declare` is that one call and its fill.
- **`get::GetFrom`** names where a get is asked from (a session with its options and addressee,
  or a querier), and **`get::get_door`** is the one body of every get door: the moved options taken,
  the closure adopted, the source read, the closure counted in its owner, the ask lent and issued.
  The five get doors are rows: a `GetFrom` and a call.
- **`PicoEndpoint::write_text`** takes its sink as `&mut dyn FnMut(&str)`: one body for every reader.

Shared state is not touched: no door holds data beside what it hands the session.

## 5. Steps

Each step deletes what it replaces in the same commit. Expected bytes are twin (`pico-api-coop-nostd`)
and client (`pico-client-coop-nostd`); receive Ir is 0 for every step (no body of the receive walk
changes: a delivery reads the sink a row holds, which each step builds as before).

| step | change | deletes | expected | the test, and the line whose change turns it red |
|---|---|---|---|---|
| L4-1 | `door::declare` and four rows (subscriber, liveliness subscriber, queryable, token); the seven doors rows | `declare_subscriber_with`'s and `declare_liveliness_subscriber_with`'s adoption and prologue, `queryable_place`, the doors' bodies | twin doors -500 to -1,100 (4,282 to about 3,300); client -0 to -120 (the background subscriber's door) | `door::tests::a_declaration_refused_before_its_session_drops_the_closure_once` (a body that returns before `closure_drop` leaves the drop count 0), `..._a_null_out_parameter_keeps_the_closure` (a body that drops before the out check reds the count), `..._a_background_declaration_writes_no_handle`; the existing `both_subscriber_doors_take_the_closure_and_refuse_alike`, `a_queryable_judges_its_key_before_it_takes_a_place` |
| L4-2 | `get::get_door` over `GetFrom`; the session's and the querier's get doors rows | `get_inner`, the body of `z_querier_get_with_parameters_substr` | twin doors -600 to -1,200 (3,683 to about 2,700); client 0 (no get in the client) | `get::tests::a_get_from_a_querier_and_from_a_session_adopt_alike` (a querier arm that reads the querier before adopting leaves the closure undropped on a null querier: the count assertion reds); the existing `a_get_adopts_its_closure_before_a_refusal_for_room` |
| L4-3 | `write_text` over `&mut dyn FnMut(&str)` | two of its three copies | twin connectivity's doors -500 to -800; client -40 to +20 (one copy before and after) | the existing `endpoint::tests` of the kept text and the order of the keys |
| L4-4 | the options defaults as static images and one copy | 14 bodies' stores | twin -100 to -250; client -20 to -40; taken only if smaller | `each_options_default_writes_its_image` per type |

Together: twin doors -1,700 to -3,350 est., client -60 to -180 est. A step that does not shrink a
case is reverted.

## 6. Targets

- The doors families of section 3: twin 136,959 B to about 133,600 to 135,300 after L4-1 to L4-4.
- The doors area at the ruling's structure: the rest of the excess (section 3.5) falls with its
  lanes, not with doors: advanced about -16,000 (to zenoh-pico's 29,000 plus its 2.4 rows), the
  open about -6,000, the scout about -3,100, the query object about -2,900, the per-kind declares
  about -2,200 with E2/E3, so the doors area's target is about 103,000 B before the ledger's
  attribution rows (keyexpr, bytes, about 11,000), about 92,000 after them, against zenoh-pico's
  61,195.
- The client's doors: -60 to -180 from this lane; its base excess (`z_open`, `keyexpr`, `pubsub`)
  is client-l2's and open-next's.

## 7. Edits outside this lane's files

The declarations' rows live in `pubsub.rs`, `liveliness.rs` and `query.rs` beside the kinds'
types (the doors are there); the get's in `get.rs` and `querier.rs`. get-querier and twin-query
change `get.rs` too: L4-2 moves the bodies they diet into one, so their next step reads
`get_door`. No file of `wz-session-core`, `wz-capi-coop` or `wz-capi-port` changes.

## 8. Where the steps stand

| step | commit | tests added |
|---|---|---|
| L4-1 | `b2b5c197d4` `refactor(capi-pico): Declare an entity through one door body and rows` | `door::tests`: `a_declaration_refused_before_its_session_drops_the_closure_once`, `a_null_out_parameter_keeps_the_closure`, `on_a_session::an_owned_declaration_writes_its_handle_and_zeroes_the_rest`, `on_a_session::a_background_declaration_lets_its_place_go` |
| L4-2 | `2fff82f4af` `refactor(capi-pico): Ask every get through one door body` | `get::tests::a_get_from_a_querier_and_from_a_session_adopt_alike` |
| L4-3 | `42eaec9189` `refactor(capi-pico): Write an endpoint's text through one body` | none new: `endpoint::tests` read `text_len` and the kept text through the sink's two arms |

| L4-4 | `bd49b4ac64` `refactor(capi-pico): Declare publishers and queriers as door rows` | `querier::declare_row_tests`: `a_refused_publisher_takes_its_moved_encoding_and_leaves_its_block_null`, `a_refused_querier_takes_its_moved_encoding_and_leaves_its_block_null`; `door::tests` updated (a refused door leaves its block null) |
| L4-5 | `5abf1d1cc3` `refactor(capi-pico): Copy a loaned element through one body` | `abi::tests::an_element_copy_nulls_its_block_then_holds_the_copy` |
| L4-6 | `4a0aa3a9af` `refactor(capi-pico): Emit every closure's doors over one body each` | `abi::tests::one_body_makes_and_one_calls_every_closure` |
| L4-7 | `295fcb4038` `refactor(capi-pico): Read a get's session and key through one body` | `liveliness::tests::a_liveliness_get_on_no_session_drops_its_closure_once` |

## 9. The families after L4-3, and what the lane cannot reach

### 9.1 Steps L4-4 to L4-7

| step | family | one body | deleted | expected (twin; client) |
|---|---|---|---|---|
| L4-4 | publisher and querier declarations | `door::declare`, a row stating what a refusal consumes (`refused`: the closure, the options' moved encoding, or nothing); the owned block nulled before the session is read, as zenoh-pico nulls it (`vendor/zenoh-pico/src/api/api.c` @ `querier->_val = _z_querier_null();`) | the bodies of `z_declare_publisher` and `z_declare_querier` (their prologue, out checks and handle writes) | doors -150 to -350; client -40 to -100 (the publisher door is in the client) |
| L4-5 | copies of a loaned element (`take_from_loaned`, `clone` of a sample, a reply, a reply error, a query) | `abi::element_copy_into` over the type's facts and its `keep_copy` | `clone_reply_into`, the copy arms inlined in `z_sample_clone`, `z_query_clone` and the four `take_from_loaned` of `impl_boxed_element!` | doors -300 to -550; client -60 to -120 (the sample's two) |
| L4-6 | closures (sample, query, reply, hello, zid, matching status, the four connectivity events) | `abi::closure_make`, `abi::closure_call` beside the existing check, drop, null and move; `impl_closure_doors!` writes the constructor, call, null, check, loan and move rows | ten hand-written constructors and calls, the connectivity family's own drop, take, check and null bodies | doors -400 to -700; client -60 to -120 |
| L4-7 | the session reads of a get (a query, a liveliness snapshot) | `get::asked_on_session` | the copy of the open session, count and key reads in `z_liveliness_get` | doors -100 to -250 (liveliness-get step); client 0 |

Receive Ir: 0 for each (no body of the receive walk changes; a closure's call from the receive
walk goes through the row's sink, not through `z_closure_*_call`).

### 9.2 Families read and not stepped, and why

- Options defaults (fourteen bodies, 468 B against zenoh-pico's 566 B): each is a few stores of
  constants; a static image per type costs its bytes in read-only data and a copy at each door,
  which reads larger than the stores for structs of 8 to 80 bytes. Not stepped: already under
  zenoh-pico's, and no row form reads smaller.
- Ownership of the handle and value types: already one body each over `TypeFacts` (88 bodies,
  2,805 B against zenoh-pico's 289 bodies, 6,876 B). The hand-written families (the liveliness
  token, the matching listener, the reply error, the connectivity listeners) call the same
  bodies; writing them through the macro moves no byte. The system types (mutex, condvar, task)
  keep their own take, whose source is not nulled, as zenoh-pico's system family leaves it.
- Entity ids (`z_*_id`): already one body (`entity_id_of`).
- Config doors: `zp_config_insert`'s bytes are the config table's insert inlined, which is the
  config's storage and not a door.
- The connectivity listener declarations and `z_info_links`, `z_info_transports`: under
  zenoh-pico's in the doors area (359 and 267 against 1,465 and 1,268; 579 and 624 against 799
  and 311 for the info doors, one over).

### 9.3 The doors area against its target

After L4-1 to L4-7 the lane's families total -3,450 to -7,000 B est. in the twin (sections 5
and 9.1), from 136,959 B to about 130,000 to 133,500 B. The target of about 92,000 B (section 6)
is not reachable by door families: what is left over zenoh-pico in the doors area is work held
below the doors, each part owned by the structure that replaces it:

| part | doors bytes over zenoh-pico (est.) | structure | lane |
|---|---:|---|---|
| the advanced feature | about 16,000 | advanced on the session's rows (B7, B8) | twin-advanced |
| `z_open` and `open_request` | about 6,000 | the open's region plan, the config read once | open-next, client-l2 |
| the scout, the window and the hello | about 3,500 | the scout window in the session core (B12) | twin-edge, twin-doors-data |
| the query object (`clone_query_marshal`, `QueryMarshal::reply`, `flush_one`) | about 2,900 | the query object a row handle (B12 with B6) | twin-query |
| the get's fan and legs (`issue_get`, `leg_callback::call`, `fan_get`, `ReplyMarshal::deep_copy`) | about 2,500 | the get a row of the table set (B6) | get-querier, twin-tables |
| the per-kind key and declaration calls inside the door kinds | about 2,200 | one declare of the session with the kind as data (E2, E3) | entity machine |
| `keyexpr` and `bytes` bodies | about 11,000 | ledger attribution (`twin-budget.md` section 2.4) | ledger rule |

Each door kind's function (section 4) is the one place a lane's structure plugs in: when E2/E3
make a declaration one session call with the kind as data, each row's `declare` is that call and
its place's fill, and no door body changes.

Nothing of L4-1 to L4-7 was built or run by this lane; main compiles each SHA, and each is a
coherent measurement point.

## 10. The open and the scout, read against zenoh-pico's

Readings: the twin's size ledger explain of 11-29 (`explain-grr5-api.json`, the same doors area
136,932 B), whole bodies by area.

### 10.1 What zenoh-pico does, line by line

- `vendor/zenoh-pico/src/api/api.c` @ `z_result_t z_open(z_owned_session_t *zs, z_moved_config_t *config, const z_open_options_t *options) {`
  (496 B, doors): the options or their defaults, the session allocated, `_z_open` called, the
  read and lease tasks started. `vendor/zenoh-pico/src/net/session.c` @
  `z_result_t _z_open(_z_session_rc_t *zn, _z_config_t *config, const _z_id_t *zid) {` (558 + 123 B)
  reads the locators once (`_z_locators_by_config`, or `_z_locators_by_scout` with neither) and
  opens the one transport (`_z_open_locators_client`, `_z_open_connect_locator` 1,115,
  `_z_open_locators_peer` 458, `_z_new_transport` 898): about 3,150 B in all, the transport's
  build included.
- `vendor/zenoh-pico/src/api/api.c` @ `z_result_t z_scout(z_moved_config_t *config, z_moved_closure_hello_t *callback, const z_scout_options_t *options) {`
  (145 + 82 B): the three keys read with `_z_config_get` and `strtol`, then
  `vendor/zenoh-pico/src/session/scout.c` @ `_z_hello_slist_t *_z_scout_inner(` (1,992 + 126 B)
  opens one link per interface, sends one Scout, reads Hellos into a list until the timeout
  (`_z_scout_process_hello` 255), and the list is handed to the callback.
  `_z_locators_by_scout` runs the same with `exit_on_first` and copies the first Hello's locators
  into the open's connect list (`@ _z_string_svec_copy(locators, &hello->_locators, true);`).

### 10.2 wz's bodies

| part | wz (area) | zenoh-pico |
|---|---:|---:|
| `z_open` (the cooperative open, `open_on_coop`, inlined) | 3,736 doors, 2,335 + 297 of it in other areas' lines | 496 |
| `open_request` (the reading, the pools, the scout lookup) | 2,103 doors | (in `_z_open`) |
| `z_scout` with `run_scout` and `lend_hello` | 1,910 doors | 145 + 82 |
| `ScoutConfig::read` | 915 doors | (inline in `z_scout`) |
| `window_hellos` (the window over the interfaces) | 1,387 driver, 326 language | `_z_scout_inner` 1,992 |
| `HelloTable::stage` | 727 codec | `_z_scout_process_hello` 255 |
| `HelloRow::to_hello` and the scouted `Vec<String>` | 806 sessions | `_z_string_svec_copy` |
| the scouting machine (`ScoutingPolicy` on the table engine) | about 600 transport | none: `_z_scout_inner` is straight-line |

The open is no door family: `z_open`'s doors bytes are the engine's open (its config's
`pico_*` numbers, the link stack, the arena's plan, the handle's place) inlined into the export,
the work zenoh-pico does in `_z_open` and `_z_new_transport` in its sessions area. Moving it
under another symbol moves no byte. What the open does twice is the read of the scouted node's
locators: copied into owned strings (`to_hello`), checked, then written into the engine's rows.

### 10.3 Steps

| step | change | deletes | expected (twin; client) | owner |
|---|---|---|---|---|
| SC-1 | the open reads the first Hello's locators where the window's table keeps them, the table held from the lookup until the engine has written its rows, as zenoh-pico copies them once into its connect list | `HelloRow::to_hello`, the scouted `Vec<String>` of the cooperative open, the strings' list of the dial | -900 to -1,300 (sessions, doors); client 0 (no scout) | this lane |
| SC-2 | the scouting machine compiled, its window a straight-line loop as `_z_scout_inner` | the table engine's `ScoutingPolicy` instance, `HelloTable::stage`'s staging | -1,500 to -2,500 | B1 (SCE ADR 0159 follow-up) |
| OP-1 | the open's `pico_*` numbers read once into the region plan the build fixes, where no config of the build states a limit | the derivations at each open | -800 to -1,500 twin, -300 to -600 client | open-next with B1 |

SC-2 and OP-1 need the compiled machines and the region plan's owner; this lane takes SC-1.

| step | commit | tests |
|---|---|---|
| SC-1 | `a26fcd47fd` `refactor(capi-pico): Read the scouted node where the window keeps it` | `session::unicast_endpoint_tests::a_config_that_states_nothing_dials_the_scouted_ones` (the scouted ones are the dial's views, no strings: copying them into strings reds it); `wz-capi-coop` `scout::tests` read the first row's locators where the table keeps them |

### 10.4 OP-1 read against the code: the region plan is already the open's

OP-1 (section 10.3) priced reading the open's `pico_*` numbers once into the region plan the build
fixes. Read against the code, both measured cases already open that way, so OP-1 has no bytes to
take there:

- Neither case has a source of a stated policy or limit: `pico-client-coop-nostd` is built with
  `abi/os-host,abi/link-udp` alone, and `pico-api-coop-nostd` with `pico_windows_package.py`'s
  `LIKE_PROFILE`, which leaves `config-policy` and `config-limits` to the release library
  (`scripts/lib/capability_cost_gate.py` @ `Nor \`config-limits\`, one of wz's doors`;
  `scripts/lib/pico_windows_package.py` @ `"app-transport", "config-document", "config-policy"`).
- Without both, `OpenSnapshots` is the zero-sized form (`crates/wz-capi-pico/src/session.rs` @
  `struct OpenSnapshots;`): its `policy()` and `limits()` are the build's `const fn` opening values,
  so every `pico_*` number the open hands the engine (the batch, the lease, the keep-alive, the
  link's receive, the timeouts, the transmit model) is a constant of the build, folded where it
  is read; the arena's memory and plan per link stack is the build's static (`PRESET_OPEN`), and
  the handle's place is lent by the arena the plan lays out.
- A build with `config-policy` or `config-limits` reads its statements once
  (`resolve_open`, composed into `OpenSnapshots`), which is what a config that may state them
  needs.

What `z_open` holds over zenoh-pico's `z_open` and `_z_open` is the open itself: the link stack
composed, the engine's config written field by field, the arena assembled and its handshake
turned. Its structure is L2's (one transport state per link, its machines compiled) and the open's
turns (`open-next.md` sections 5 and 7), not the doors'. B1, the compiled machines, is SCE's: the
follow-up of SCE ADR 0159 that prints each shipped machine as its transition bodies; wz's half is
the seam that calls the printed machine where the table engine runs today
(`docs/c-abi-migration/sce-seam.md`), and it waits on that SCE pin.

### 10.5 Steps after SC-1

| step | commit | what | tests |
|---|---|---|---|
| L4-8 | `3a49569611` | a kind takes the door's five values in registers and reads the session itself; `Declaring`, the rows' refusal hooks and `on_closed` gone (client measured 178,387, base 178,498) | `door::tests` rewritten (no session); the kinds' refusals by `both_subscriber_doors_take_the_closure_and_refuse_alike`, `querier::declare_row_tests` |
| SC-1b | `c0142831b6` | the scouted node's locators read once into views, out of line | `unicast_endpoint_tests` |
| SC-1c | `03c77da7db` | `HelloRow::locator`'s UTF-8 check one out-of-line body (the twin's explain at `c0142831b6` read `FirstHello::views` at 1,469 B, most of it that check inlined) | the existing `scouting_host` tests |
| L4-9 | `21f87a35fa` | the four connectivity listener declarations rows of `door::declare` with keyless kinds; both undeclarations one body; the listeners' ownership on `TypeFacts` | `connectivity::listener_door_tests` |

### 10.6 What is left in the doors area, by owner

Read on the twin's bodies at `c0142831b6` (doors area, whole bodies): no door family of this lane is
left with a body per door. The largest remaining door bodies are held work of other lanes:
`z_open` and `open_request` (the open, L2 and open-next), `z_scout` and `ScoutConfig::read` (the scout
window, B1 and twin-edge), `z_owned_query_t::keep_copy` and `QueryMarshal::reply` (the query object,
B12 with B6), `Connectivity::declare` and `link_of_row` (the face rows, B2 and B14),
`queryable_sink_at::call` and `get_callback::call` (the receive's hand-off, the one-receive-walk
lane), `z_liveliness_get` (its snapshot's own fan; one get body with the query's once B6 makes a get
a row of the table set), the keyexpr bodies (client-l2, ledger attribution).

| step | commit | what | tests |
|---|---|---|---|
| SC-1d | `acea086eea` | the scouted endpoints judged once, in the open, over its views (twin 611,285 measured) | as SC-1 |
| SC-1e | `1168c627d2` | `HelloRow::locator_views`: one loop over the kept ends (the adapter chain of `FirstHello::views` read 1,656 B) | `scouting_host` tests read the views against the kept locators |
| L4-10 | `486de92132` | `z_liveliness_get` a row of `get_door` (`GetFrom::Liveliness`); the snapshot's fan follows the shared adoption | `liveliness::tests::a_liveliness_get_on_no_session_drops_its_closure_once` |
| L4-3 undone | `41cd57f18e` | L4-3's `TextSink` read 1,279 B in the twin against the 1,232 B of the three generic copies; undone, as a step that does not shrink | the existing `endpoint::tests` |
