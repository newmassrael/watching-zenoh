# The doors as rows: one body per door family

Status: in progress, 2026-12-18.

The design of L4 in `api-twin-budget.md` section 3.0 (the owner's ruling of 2026-11-29): a door is a
thin boundary that validates its arguments, maps them to a session command and maps the answer to
the preset's code, with one body per door family and the type as data. It reads how zenoh-pico
writes the same doors, prices wz's door bodies family by family, states the structure that
replaces each family, the bodies the replacement deletes and the bytes each case is expected to
keep, and orders the steps. Sections 11 and 12 are the design home of the size register's rows
that cite them (`deploy/size-steps/register/`). "Measured" numbers are the readings of section 1
or of the section that names them; "est." numbers are estimates with their basis beside them.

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
- Base of these readings: `1a462b7ffa` with ext-doors `4509c0b563` merged (`5654a01317`).

## 2. How zenoh-pico writes a door

zenoh-pico's API file holds a door and nothing under it. Every family is one macro or one
function, and the work is a call into the session's layer, counted there.

- Ownership. `vendor/zenoh-pico/include/zenoh-pico/api/olv_macros.h` @
  `#define _Z_OWNED_FUNCTIONS_VALUE_IMPL_PREFIX_INNER` writes null, check, loan, move, take,
  drop and clone of a type from its `f_check`, `f_null`, `f_copy`, `f_move`, `f_drop`;
  `@ #define _Z_OWNED_FUNCTIONS_CLOSURE_IMPL_PREFIX` the same for every closure. Measured: 289
  ownership bodies, 6,876 B in the twin; wz's are 88 bodies, 2,805 B, each export a call into
  `abi::obj_null`, `obj_check`, `obj_move`, `obj_drop` with the type's `TypeFacts`, the closures
  into `closure_check` and `closure_drop` (`api-twin-budget.md` section 3.7). This family is already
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
link's text once as the peer is made (`api-twin-budget.md` section 3.7).

### 3.4 Options defaults

Fourteen `z_*_options_default` bodies, 468 B (`z_put_options_default` 62, `z_querier_options_default`
60, `z_get_options_default` 59, ...); zenoh-pico's 23 are 566 B. Already under zenoh-pico's; a
static image per type and one copy body is the row form, priced in section 5 and taken only if it
measures smaller.

### 3.5 What the doors area holds that is not a door family

Read by owner of the bodies, so the remainder is not mistaken for this note's:

| part | wz (doors) | zenoh-pico | the structure that removes it | lane |
|---|---:|---:|---|---|
| the advanced feature (`wz_ext_pubsub::*`, `advanced`, `advanced_forms`, `advanced_plane`) | about 45,300 | about 29,000 (`advanced_subscriber.c`, `advanced_publisher.c` and their headers) | D: advanced on the session's rows | twin-advanced (B7, B8) |
| `z_open` with `open_request` | 7,525 | 1,323 | the open's region plan, the config read once | open-next, client-l2 |
| `z_scout`, `ScoutConfig::read`, the window | 3,583 | 451 | the scout window in the session core | twin-edge (B12) |
| `clone_query_marshal`, `QueryMarshal::reply`, `flush_one` | 3,307 | 359 | the query object a row handle | B12 with B6 |
| the per-kind key and declaration inside 3.1's bodies, `FilteredKey::declare_at` 859, `declare_queryable_on` 930, `declare_token` 421 | 2,210 | (sessions) | one declare of the session with the kind as data | entity machine (E2, E3), B6 |
| `keyexpr` bodies of the doors | 7,063 | 1,742 (+ its keyexpr area) | attribution: the twin's keyexpr area is 2,564 under zenoh-pico's | ledger rule |
| `bytes` | 6,134 | (language area) | attribution (`api-twin-budget.md` section 2.4) | ledger rule |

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
- The client's doors: -60 to -180 from these steps; its base excess (`z_open`, `keyexpr`, `pubsub`)
  is client-l2's and open-next's.

## 7. Files the steps touch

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

## 9. The families after L4-3, and what the steps cannot reach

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

After L4-1 to L4-7 the door families total -3,450 to -7,000 B est. in the twin (sections 5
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
| `keyexpr` and `bytes` bodies | about 11,000 | ledger attribution (`api-twin-budget.md` section 2.4) | ledger rule |

Each door kind's function (section 4) is the one place a lane's structure plugs in: when E2/E3
make a declaration one session call with the kind as data, each row's `declare` is that call and
its place's fill, and no door body changes.

Each of L4-1 to L4-7 is a coherent measurement point.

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

SC-2 and OP-1 need the compiled machines and the region plan's owner; SC-1 is taken here.

| step | commit | tests |
|---|---|---|
| SC-1 | `a26fcd47fd` `refactor(capi-pico): Read the scouted node where the window keeps it` | `session::unicast_endpoint_tests::a_config_that_states_nothing_dials_the_scouted_ones` (the scouted ones are the dial's views, no strings: copying them into strings reds it); `wz-capi-coop` `scout::tests` read the first row's locators where the table keeps them |

### 10.4 OP-1 read against the code: the region plan is already the open's

OP-1 (section 10.3) priced reading the open's `pico_*` numbers once into the region plan the build
fixes. Read against the code, both measured cases already open that way, so OP-1 has no bytes to
take there:

- Neither case has a source of a stated policy or limit: `pico-client-coop-nostd` is built with
  `abi/os-host,abi/link-udp` alone, and `pico-api-coop-nostd` with `pico_windows_package.py`'s
  `LIKE_PROFILE`, which leaves `config-policy` and `config-limits` to the all-doors library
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
follow-up of SCE ADR 0159 that prints each machine a build carries as its transition bodies; wz's half is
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

Read on the twin's bodies at `c0142831b6` (doors area, whole bodies): no door family of this note is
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

## 11. The doors against zenoh-pico's, paired by the work (2026-12-14)

Status: the plan of the register's step `left-doors` (`deploy/size_register.toml`). Read from the
explain document of `pico-api-coop-nostd` at `8b5c98e026` and its `--lines` output on main of
2026-12-14. A target is an estimate from the code until its step is measured.

### 11.1 The count

The area reads 115,792 B against 74,440 B. Most of that gap is where the same work is counted:
zenoh-pico's doors call its collections (`language`), its session layer (`sessions`) and its time
range (`language`), and wz's door crates hold that work themselves (`base-doors.md` section 1).
So the count here is by work and crosses the areas. On wz's side it is every body of
`wz-capi-pico` and `wz-ext-pubsub` whole, and the door lines inlined into the engine's bodies. On
zenoh-pico's side it is its doors whole, and the functions of other areas that do what a wz door
body does, found by name: 60,823 B. What wz's engine does (the link's open, the register of a
declaration) is on neither side.

| job | wz | zenoh-pico | difference |
|---|---:|---:|---:|
| advanced | 56,298 | 33,855 | +22,443 |
| open, close, tasks | 11,104 | 3,086 | +8,018 |
| query, get, reply | 14,508 | 10,101 | +4,407 |
| scout, hello | 2,787 | 1,482 | +1,305 |
| places of objects | 1,087 | 0 | +1,087 |
| put, publisher, matching | 8,060 | 7,572 | +488 |
| key expressions | 5,172 | 5,130 | +42 |
| encoding | 1,894 | 2,063 | -169 |
| config, endpoints | 2,158 | 3,408 | -1,250 |
| subscriber, liveliness, sample | 2,515 | 4,140 | -1,625 |
| closures, handlers | 2,549 | 4,677 | -2,128 |
| connectivity, info | 11,223 | 13,663 | -2,440 |
| bytes, strings, serialisation | 9,970 | 20,304 | -10,334 |
| admin space | 5,646 | 19,958 | -14,312 |
| the rest, the engine's door lines and the clocks with it | 8,169 | 5,824 | +2,345 |
| **total** | **143,140** | **135,263** | **+7,877** |

The doors hold 7,877 B more than zenoh-pico's for the same work, and the api image's other
excess is not theirs.

### 11.2 The one cause, and the rules that remove it

In the area's bodies 16,281 B are lines of `core::ptr` (7,472), `core::option` (5,797) and
`core::result` (3,012): a value made, carried and taken apart. No body holds much of it, so it
does not go body by body. Five shapes make it, and each has one rule.

| rule | the shape it ends | read in the bodies by line |
|---|---|---:|
| **R1 An empty place is zero.** A place a door fills is lent zeroed, by one body, and its fill writes only what is not empty. The type says its zero is its empty state (`wz_session_core::bounded::ZeroEmpty`, the session image's own contract) | `write_in`, `make_in` and `default()` writing each empty field | 3,068 |
| **R2 A refusal is a code, a value lies where it is kept.** A maker that may refuse writes into its caller's place and answers the code alone | a large value returned in a `Result`, then `map_err`, `?` and a move | 3,653 |
| **R3 A carrier is read, not taken apart.** What a step made is lent to the next by reference, and only what is consumed is moved out | a struct destructured into locals and written again as the next struct | in the bodies' own lines |
| **R5 One body writes one grammar, and none is the zero word.** A key's or a link's grammar is written by one body from a list of its parts, and an index that may be none is a non-zero word, so no reader compares it with a mark of its own | one body for each caller's list of parts; `== NONE` beside each read | 1,300 |
| **R4 Judge, then take.** Every refusal is asked before a value with a drop is taken, so a body lets go of it at one exit | the same values dropped at each early return | 1,821 |

### 11.3 The targets

The bodies the steps change. A body not named keeps its size.

| body | now | target | by |
|---|---:|---:|---|
| `advanced::declare_subscriber_state` | 7,019 | 5,200 | R1 (the state, the host's part and its tables), R2, R4 |
| `advanced::declare_advanced_in` | 4,278 | 3,700 | R1, R2 |
| `Block::publish` | 3,875 | 3,600 | R2, R4 |
| `advanced_subscriber::host::step` | 2,444 | 2,300 | R2 |
| `host::retract`, `let_go_part`, `Block::retract` | 2,313 | 2,000 | R4 |
| `pico_time_range::age_seconds_text` | 1,682 | 350 | the seventeen places by one 64-bit product, not by the double's bits |
| `advanced::detect_publishers_on` | 886 | 780 | R1, R2 |
| `plans::parse_pico_adv_key` | 814 | 600 | one walk of the key (zenoh-pico's is 638) |
| `session::place_session` with its closure | 4,511 | 3,700 | R3, R2: the request lent to the engine's input |
| `session::open_request` | 2,405 | 2,150 | R2 |
| `get::get_family` | 3,746 | 3,000 | R3: the source read where its maker wrote it; R4 |
| `z_owned_query_t::keep_copy` | 1,286 | 1,050 | R1 |
| `QueryMarshal::reply`, `RowCall::keep` | 1,669 | 1,500 | R2 |
| the publisher's declaration (`PlainPublisher::declare`, `declare_publisher_into`, `write_filter::declare_filtered`, `door::declare`, `door::declare_by`, the engine's `declare_filtered`) | 3,989 | 3,300 | R2: one code from the engine to the door |
| `SampleParts::write_kept` | 839 | 690 | R1 |
| `z_scout` | 1,454 | 1,350 | R2 |
| **these bodies** | **43,210** | **35,270** | **-7,940** |

The doors then read 135,200 B, under zenoh-pico's 135,263 B. The sum holds only if every step
gives its estimate.

### 11.4 What wz alone does

Two parts have no body in zenoh-pico and stay, so every other job has to pay for them:

- **The samples kept with no memory taken after the open**, about 9,900 B: an advanced publisher's
  cache and an advanced subscriber's hold-back are records in chunks the session lends
  (`advanced_cache/chunks.rs` 3,726, `advanced_subscriber/held.rs` 2,035, `walked.rs` 1,737,
  `advanced_cache/memory.rs` 692, `wz-session-core`'s `chunks.rs` 673, `sample_head.rs` 663,
  `byte_run.rs` 374). zenoh-pico allocates each sample and each map entry.
- **The places of objects**, 1,087 B: `object_slot.rs` and `process_pool.rs`, where zenoh-pico
  calls `z_malloc`.

### 11.5 The steps

| step | what | state |
|---|---|---|
| LD-1 | the seconds of a history get by one 64-bit product | landed |
| LD-1b | R5: the `@adv` keys by one writer of chunks; a chunk's name a non-zero word, and a cache's queue read where it lies | landed |
| LD-2 | R1: an entity's place lent zeroed, the advanced states and what they keep `ZeroEmpty`; R2: the subscriber's rows and the publisher's cache made where they stay | landed |
| LD-3 | R3 and R4 in the get family: what a get is asked under, lent to its source | landed |
| LD-4 | R3 and R2 in the open: the session placed from its request where the request lies | landed |
| LD-5 | R2 in the publisher's declaration: one body for the plain, the advanced and the beacon publisher | landed |
| LD-6 | R4 in the advanced publish: an admitted sample kept or withdrawn at one end. R5: the five chunks of an `@adv` key by one walk, and a source named once. R1: a kept sample and a kept query written in their place | landed |
| LD-7 | R2 and R4 in the advanced publisher's declaration: what it holds of its cache waits in one place, let go of at one way out; its own key by one body. A pool's share walked by a call a step, and a key judged yes or no with no refusal's text | landed |
| LD-8 | R3 in the rest: the put's options, a get's question and a cache's sample lent to the body that reads them; a miss listener's record handed out once; a fraction of a second written by one body for the query's text and the time range's. R5: a key judged yes or no asks nothing of the body that names its refusal | landed |

The branch is measured at its tip, and a step that leaves an image larger is undone.

### 11.6 What was measured

| tip | base | api | default | client |
|---|---|---:|---:|---:|
| `0a879dd1d5` (LD-1 to LD-6) | `7018e3b413` | -5,465 | -1,228 | -464 |
| `2ca2378001` (LD-7 too) | `8e94dc5bee` | -7,145 | -1,132 | -464 |
| `73a05d3e2e` (LD-8 too) | `8e94dc5bee` | -8,466 | -1,132 | -464 |

Flash; RAM is the same in the three images at each. The all-doors DLL reads -8,792 B at
`73a05d3e2e` against `8e94dc5bee`, its RAM the same.

The targets of 11.3 take back 7,940 B in the api image, and **the tip takes back 8,466 B, so the
step is met there**. Of them 8,184 B are lines 11.1 counts (the door crates' bodies, and the
engine's `declare_filtered`), so by that count the doors read 134,956 B against zenoh-pico's
135,263 B, 307 B under. The sum is met and not each target: what one body is short of, another gave.
The count was made in the api image alone. The doors of the default and the client image are not
paired by the work yet; the register keeps that as `left-doors-small`.

In the api image at `73a05d3e2e`, each target with the bodies taken out of it and the shared ones it
now calls:

| body | target | measured | |
|---|---:|---:|---|
| `Block::publish`, with the one put's end | -275 | -1,096 | met |
| the publisher's declaration | -689 | -1,192 | met |
| the three retracts, with `let_go_of`, `end_kept` and the turn they run in | -313 | -377 | met |
| `plans::parse_pico_adv_key`, with `last_chunk` and `c_strtoul` | -214 | -400 | met |
| `advanced::detect_publishers_on` | -106 | -143 | met |
| `get::get_family`, with `session_source`, `session_get` and `Getting::ask` | -746 | -743 | short |
| `pico_time_range::age_seconds_text` | -1,332 | -1,226 | short |
| `advanced::declare_subscriber_state` | -1,819 | -1,593 | short |
| `session::place_session`, with `place_requested` | -811 | -459 | short |
| `advanced::declare_advanced_in`, with `write_own_key` and `key_copy` | -578 | -312 | short |
| `z_owned_query_t::keep_copy` | -236 | -29 | short |
| `QueryMarshal::reply`, `RowCall::keep` | -169 | -6 | short |
| `session::open_request`, `z_scout` | -359 | 0 | not begun |
| `advanced_subscriber::host::step` | -144 | +11 | grew |
| `SampleParts::write_kept` | -149 | +20 | grew |

At `bcc472dc81` the DLL read 104 B more than at `a557518bbc` while the api image read less: the body
that judges a key had become short enough for the DLL's build to lay out in its callers, each with
the refusal's text it then dropped. A judge that answers yes or no is therefore a body of its own,
out of line, and the text is made only where it is told.

`declare_advanced_in` had grown by 538 B at the first tip, and its lines said why: the writer of its
own `@adv` key had become a short body laid out at both its calls, and the publisher and its cache
came back as one value in a `Result`, taken apart and moved again, with the cache let go of at each
refusal. LD-7 writes the key by one body and lets the cache go at one way out.

## 12. The doors of the smaller images in one form (2026-12-17)

Status: design of the register's step `left-doors-small`, lane edge-doors. Nothing here is built
or measured. Readings: the explain documents of `pico-client-coop-nostd` (2026-12-14) and
`pico-peer-coop` (2026-12-15), zenoh-pico pin `6a881c21dad1`. Every body is counted whole, wz's by
the module that defines it and zenoh-pico's by its file, and given a job and a family by the rows of
`deploy/size_ledger.json` `jobs`. So the count crosses the areas, as section 11.1's did: it holds
zenoh-pico's `_z_open` and its locator openers, which its doors call and wz's doors do themselves.
The area's own reading is the register's rows: client 30,697 against 19,034, peer 33,942 against
19,616.

### 12.1 The two sides, paired by family

| family | client wz | client zenoh-pico | peer wz | peer zenoh-pico |
|---|---:|---:|---:|---:|
| declare | 3,036 in 11 | 845 in 8 | 2,995 in 9 | 845 in 8 |
| keyexpr | 5,850 in 47 | 2,329 in 37 | 6,794 in 47 | 2,329 in 37 |
| pubsub (write, sample) | 5,259 in 54 | 2,362 in 63 | 5,319 in 58 | 2,362 in 63 |
| session (open, close, config, batch) | 4,610 in 35 | 2,971 in 40 | 7,241 in 31 | 3,380 in 40 |
| ownership and the rest | 1,463 in 28 | 759 in 26 | 1,694 in 29 | 759 in 26 |
| payload (bytes, strings, serde, encoding, channels) | 10,770 in 194 | 10,849 in 219 | 10,766 in 191 | 10,916 in 220 |
| query and get | 0 | 829 in 38 | 0 | 829 in 38 |
| **total** | **30,988 in 369** | **20,944 in 431** | **34,809 in 365** | **21,420 in 432** |

wz already holds fewer bodies than zenoh-pico (369 against 431). Its excess is the weight of a few
bodies in four families; payload is at zenoh-pico's bytes, and the client and the peer build no
query door.

The bodies of each family, largest first (client; the peer's where it differs):

| work | zenoh-pico | wz |
|---|---|---|
| declare a publisher, a subscriber, a matching listener | `z_declare_publisher` 223 (`vendor/zenoh-pico/src/api/api.c` @ `z_result_t z_declare_publisher(`), `z_declare_subscriber` 222 (`vendor/zenoh-pico/src/api/api.c` @ `z_result_t z_declare_subscriber(`), `z_publisher_declare_matching_listener` 283 (`vendor/zenoh-pico/src/api/api.c` @ `z_result_t z_publisher_declare_matching_listener(`), five undeclare and background doors 117; the work below them is the session's (`_z_declare_publisher`, `vendor/zenoh-pico/src/net/primitives.c` @ `z_result_t _z_declare_publisher(`; `_z_write_filter_create` 1,054, `vendor/zenoh-pico/src/net/filtering.c` @ `z_result_t _z_write_filter_create(`, called by the door) | `PlainPublisher::declare` 1,211 (`pubsub.rs:2126`), `door::declare_entity` 790 (`door.rs:376`), `z_declare_publisher` 463 (peer 1,750, the publisher's declaration inlined), `matching::declare_on_filter` 212, `write_filter::door_entity` 124, six doors 236 |
| make, copy, declare and let go of a key | the view and owned makers 44 to 185 each (`z_view_keyexpr_from_substr` 140, `vendor/zenoh-pico/src/api/api.c` @ `z_result_t z_view_keyexpr_from_substr(`; `z_keyexpr_from_substr_autocanonize` 185), `_z_keyexpr_append_suffix` 287, `z_subscriber_keyexpr` 280, `z_declare_keyexpr` (`vendor/zenoh-pico/src/api/api.c` @ `z_result_t z_declare_keyexpr(`), `z_undeclare_keyexpr` 99; the object is the session's `_z_declared_keyexpr_t` (`vendor/zenoh-pico/include/zenoh-pico/session/keyexpr.h` @ `} _z_declared_keyexpr_t;`) | `lent_of` 1,004 (`keyexpr.rs:298`), `key_from` 670 (peer 908), `z_declare_keyexpr` 646, `kept_with` 552, `store_canonized` 507 (peer 938), `key_compose` 330, `z_undeclare_keyexpr` 220, `judge_canon` 217 (peer 496), `DeclaredKeyexpr::drop` 205, `key_pair` 172, `wire_key_on` 151, `z_keyexpr_clone` 138, `kept_text` 137, `owned_text` 95 |
| put and delete, on a session and a publisher | `_z_publisher_put_impl` 483 (`vendor/zenoh-pico/src/api/api.c` @ `z_result_t _z_publisher_put_impl(`), `_z_publisher_delete_impl` 263, `z_put` 207, `z_delete` 155: each reads its options where they lie and calls `_z_write` (`vendor/zenoh-pico/src/net/primitives.c` @ `z_result_t _z_write(`) with them | `write_family` 1,049 (`pubsub.rs:4933`), `SendParts::of` 561 (`:3252`) and `SendParts::fold` 351, `PlainPublisher::apply` 249, `PublisherQos::apply` 133 (deleted since, by DS-6 of `docs/size/steps/one-filtered-declaration.md`), `QosLevels::apply` 99, `read_moved_bytes` 58, the doors 260 |
| a sample, lent and kept | the loaned sample is the session's `_z_sample_t` (`vendor/zenoh-pico/include/zenoh-pico/net/sample.h` @ `typedef struct _z_sample_t {`), read by field; `z_sample_take` 175; a kept one is `_z_sample_copy` (`vendor/zenoh-pico/src/net/sample.c` @ `z_result_t _z_sample_copy(`) | `SampleParts::write_kept` 966 (`pubsub.rs:648`), the views written on call (`SampleMarshal::encoding_view` 158, `timestamp_view` 154, `attachment_view` 116, `claim` 48, `pubsub.rs:308`), `z_timestamp_new` 318 |
| open a session | `z_open` 549 (`vendor/zenoh-pico/src/api/api.c` @ `z_result_t z_open(`), `_z_open` 430 (peer 744, `vendor/zenoh-pico/src/net/session.c` @ `z_result_t _z_open(`), `_z_open_locators` 447, `_z_open_locators_peer` 367, `_z_open_locators_client` 180, the config's copy and nulls 371 | `place_session` 1,794 (`session.rs:5195`; in the peer inlined into `z_open`, 3,297), `open_request` 936 (peer 1,903, `:1681`), `opened_group` 150 (peer 715, `:198`), `batch_door` 306, `pico_uuid_wire` 265, `place_requested` 115, `declaration_prologue` 148 |
| ownership and the rest | one macro body per type and closure (`include/zenoh-pico/api/olv_macros.h`), 8 to 47 each | `abi::element_copy_into` 316, `obj_retire` 93, `option_defaults::write_defaults` 121, `refusal::refusal_code` 119, `z_random_fill` 88, `CountIn::let_go` 84, `release_entity_handle` 76, `InCallback` 138 |

### 12.2 The one cause: every value has two forms at the door

In each losing family a value crosses the door twice: the door reads the C object into a value of
its own, and builds the engine's input from that value, or the reverse on a delivery.

| value | the C object | the door's own form | the engine's form |
|---|---|---|---|
| a put's options | `z_put_options_t` and its kin | `SendParts`, read through a table of offsets (`SendFacts`) | `PublishOptions`, filled by `fold` and three `apply` |
| a sample | `z_loaned_sample_t` | `SampleMarshal`, its views written on the first call of each accessor | `SampleRef` |
| a key | `z_loaned_keyexpr_t`, four words in three tagged forms (a view, a kept key, a row's loan) | `Lent`, `Covering`, `Declaration` | `KeyHold` parts, `WireKey` |
| a declaration | the door's arguments | `door::declare_entity` over a row, `PlainPublisher`, the filter's `door_entity` | the engine's declare |
| an open | `z_owned_config_t` | `OpenRequest` (`open_request`, `place_requested`) | the engine's open plan |

zenoh-pico has one form: the C object is the session's struct, so a door checks its arguments and
calls the session with pointers to what the caller holds. What wz does beyond zenoh-pico at these
doors is already a policy of zero size where the build does not ask for it (`DoorLinks`,
`DoorRetry`, `WriteStatements`: `switch-doors`, `publish-retry`, `publication-options`; a key on
a set of links: `keyexpr-on-links`), so the excess is the second form itself. The structure takes
it away: one form for each value, the engine's, laid out as the C object, and no door body between.

### 12.3 The structure

- **D1, one key form.** Every `z_loaned_keyexpr_t` is the same four words, `{ text, len, held,
  engine }`: the text where it lies (the caller's for a view, the session's key arena or the
  declaration's row for a kept key), and `held` the address of the declaration's count or 0. A
  row's loan is the row's own words in that layout, so no tag and no lookup reads a loan: a door
  reads fields. One body makes a key (`key_make`: judge, canonize where asked, keep the text, take
  the hold), one gives it back (the drop). Deleted whole: `lent_of`, `Lent`, `Covering`,
  `ROW_TAG` and `write_row_loan`'s tag, `SessionApi::key_of_loan`, `kept_with`, `extended_from`,
  `key_compose`'s and `store_canonized`'s own bodies (one `key_make` with the join's parts),
  `kept_text`, `owned_text`. Target: zenoh-pico's 2,329 B in at most 37 bodies.

  The rules a move of D1 keeps, and the tests that hold them, which every commit of D1 runs by
  name:
  1. Every door that makes a key refuses a text not in canon form, and no door judges or rewrites
     one after (owner rulings 2026-11-25 and 2026-12-19; `docs/size/steps/key-form.md`).
     `key_make` calls the session core's judgement and the preset's canonizer and keeps no copy
     of either in a door: `the_owned_constructors_refuse_a_text_not_in_canon_form`,
     `every_canon_refusal_answers_picos_code`.
  2. A concatenation refuses a seam (`*` meeting `*`) first, then a result not in canon form;
     folding `key_compose` into `key_make` keeps that order:
     `a_concatenation_is_taken_only_as_it_is`.
  3. Whether a copy or an extension still holds the declaration is one condition,
     `wz_capi_port::still_covered`, which the zenoh-c ABI calls too. Deleting `Covering` moves the
     call into `key_make`'s choice of the hold (`DeclaredKeyexpr::begins` until that function is
     on main); the function stays in the port and its judgement does not change:
     `a_key_covered_in_part_keeps_its_text_and_its_copy_holds_the_row`,
     `every_kind_of_loan_is_copied_through_one_body`,
     `a_rows_loan_is_read_as_a_key_and_copied_through_the_same_body`.
  4. The last holder's drop retracts the declaration, which D1's drop keeps:
     `a_declaration_lasts_as_long_as_its_last_holder`,
     `a_keys_loan_names_its_row_and_a_copy_holds_it_past_the_original`.
- **D2, one write form.** The engine's write takes the door's options struct where it lies,
  through one `#[repr(C)]` description of the fields a put, a delete and a publisher's put share
  (the encoding, the levels, the express flag, the timestamp, the attachment), as `_z_write`
  takes its arguments. `PublishOptions` is built nowhere. Deleted whole: `SendParts` (`of`,
  `fold`), `SendFacts`, `PlainPublisher::apply`, `QosLevels::apply`, and `write_family`'s two
  senders folded into one body. `PublisherQos::apply` is gone already: the declaration's plain way
  is read off its levels (DS-6, `docs/size/steps/one-filtered-declaration.md`).
- **D3, one sample form.** The engine writes a delivered sample once, in the C layout, before the
  callback, and hands its address; an accessor reads a field. A kept sample is one copy of that
  record and its bytes into one block, with the payload's share where it lies. Deleted whole: the
  views written on call (`SampleMarshal::*_view`, `claim`, `bound`) and `SampleParts`' own
  reading of the marshal.
- **D4, one open.** The config's entries are read once into the engine's open plan where the
  plan lies, as `_z_open` reads its locators once. Deleted whole: `open_request`, `OpenRequest`,
  `place_requested`, `opened_group`'s own reading of the group's endpoints (the plan's rows
  name it), `pico_uuid_wire` (the plan's zid reader).
- **D5, one declaration.** A declaration door is zenoh-pico's shape: refuse a null out-parameter,
  call the engine's one declare with the kind as data, write the handle. The engine's declare makes
  the write filter, as zenoh-pico's door calls `_z_write_filter_create`. Deleted whole:
  `PlainPublisher::declare`, `door::declare_entity`, `write_filter::door_entity`,
  `matching::declare_on_filter`.
- **D6, the rest.** A copy of an element by its type's facts in the macro's row, as zenoh-pico's
  `f_copy`; the refusal codes a table. Deleted: `element_copy_into`'s own walk, `refusal_code`'s
  match.

### 12.4 The size the structure reaches

The target of every family is zenoh-pico's bytes, 1.0 of it; payload keeps its bytes.

| family | client now | client target | peer now | peer target | estimate (each image) |
|---|---:|---:|---:|---:|---:|
| keyexpr (D1) | 5,850 | 2,329 | 6,794 | 2,329 | 2,300 to 2,900 |
| pubsub (D2, D3) | 5,259 | 2,362 | 5,319 | 2,362 | 2,300 to 2,900 |
| session (D4) | 4,610 | 2,971 | 7,241 | 3,380 | 2,900 to 3,400; peer 3,300 to 4,000 |
| declare (D5) | 3,036 | 845 | 2,995 | 845 | 850 to 1,300, and 0 to 300 more in the engine for the filter |
| ownership and the rest (D6) | 1,463 | 759 | 1,694 | 759 | 750 to 1,000 |
| payload | 10,770 | 10,770 | 10,766 | 10,766 | unchanged |
| **total** | **30,988** | **20,036** | **34,809** | **20,441** | **client 19,870 to 22,570; peer 20,266 to 23,166** |

Against zenoh-pico's 20,944 (client) and 21,420 (peer): the target reads 0.96 and 0.95 of it, and
0.996 and 0.993 against its doors without the query family wz does not build. The estimate reads
0.95 to 1.08 in both: the low end is every family at zenoh-pico's bytes, the high end every family
at the top of its range. Each estimate is the family's door bodies at zenoh-pico's shape (an
argument check and one call) plus the reading that stays wz's (`judge_canon`, the key arena's
keep, the channels' rows), from the bodies of section 12.1.

### 12.5 Steps, the largest first

| step | deletes | estimate (client; peer) | owner and the lane beside |
|---|---|---:|---|
| D1 | as 12.3, with KH-2 (`b6346ffdc2`) as its first piece if KH-2 reads 0 or less (`docs/size/steps/key-hold-one-life.md` section 7.5) | -2,900 to -3,500; -3,900 to -4,500 | edge-doors; preset-keyexpr owns `still_covered`, l3-decl the declaration's entry |
| D4 | as 12.3 | -1,200 to -1,700; -3,200 to -3,900 | open-next and client-l2 own the open; the door's half is here |
| D5 | as 12.3 | -1,400 to -2,200, net of the engine's filter | the entity machine (E2, E3) and l3-decl own the engine's declare |
| D2 | as 12.3 | -1,600 to -2,000 | edge-doors |
| D3 | as 12.3 | -750 to -950 | edge-doors; the one-receive-walk lane hands the sample |
| D6 | as 12.3 | -450 to -700 | edge-doors |

Each step deletes the old bodies in the commit that adds the new one, and is measured in the three
images against its base; a step that leaves any image larger is undone, not kept beside a later
one. Payload has no step: it is at zenoh-pico's bytes.

### 12.6 D1 read again on the explain of 2026-12-18

Status: reading, lane edge-doors, nothing built. Readings: the size ledger's explain (function bytes
by area and by job) of `pico-client-coop-nostd` and `pico-api-coop-nostd` on `658235b02c` and of
`pico-peer-coop` on `03ed6315f0` for the jobs, and of all three on `f11c065625` / `03ed6315f0` for
the bodies; each body counted whole over every area its lines are placed in.

**What of D1 is already on main.** The one form of a key's loan landed with `024c3ef4db`
(2026-12-17): `lent_of`, `Lent`, `Covering`, `ROW_TAG`, `kept_with` and `extended_from` are
gone, and `key_compose`, `store_canonized`, `kept_text` and `owned_text` are folded into
`key_make`. The estimate of 12.5 was read before that, on the bodies of 12.1; it is not the
remainder.

**What the losing family is.** The doors' `keyexpr` family loses, the key's own job wins:

| case | doors/keyexpr wz | zenoh-pico | keyexpr job wz | zenoh-pico | both wz | both zenoh-pico | both, wz less zenoh-pico |
|---|---:|---:|---:|---:|---:|---:|---:|
| client | 3,757 | 1,538 | 8,757 | 12,387 | 12,514 | 13,925 | -1,411 |
| api | 4,645 | 1,730 | 9,863 | 13,237 | 14,508 | 14,967 | -459 |
| peer | 3,840 | 1,538 | 8,804 | 12,387 | 12,644 | 13,925 | -1,281 |

zenoh-pico's key doors are calls into `src/session/keyexpr.c` and `src/protocol/keyexpr.c`, whose
bytes the `keyexpr` job counts (`z_declare_keyexpr` 5 B, `z_keyexpr_clone` 5 B in its api.c); wz
makes the key in the door (`key_make`, `key_from`, `DeclaredKeyexpr::keeping` and `made_of`), so
the same work is counted in the doors. Most of the family's excess is that placement, not a second
form: the key's work as a whole is already under zenoh-pico's in each case. So D1 deletes neither
the key engine (`wz_keyexpr_match`, `wz_session_core::keyexpr_canon`) nor the door's making of a
key, which is that work; it deletes only what the door holds twice.

**The bodies, whole (api / client / peer).**

| body | bytes | what it is |
|---|---:|---|
| `key_make` | 600 / 954 / 954 | making an owned key (the canonizing walk inlined where it has one caller) |
| `key_from` | 591 / 589 / 589 | the constructors' judgement and keep |
| `DeclaredKeyexpr::keeping` | 489 / 489 / 489 | the declaration's hold of the text |
| `z_declare_keyexpr` | 432 / 428 / 428 | the declaration |
| `key_pair` | 376 / 376 / 376 | reading two keys for a relation |
| `DeclaredKeyexpr::made_of` | 347 / 347 / 347 | a made key kept with the declaration it begins with |
| `judge_canon`, `let_go`, `z_undeclare_keyexpr`, `z_keyexpr_clone`, `wire_key_on` | 941 / 906 / 906 | the rest of the key's own work |
| `canonized_then`, one copy per caller of `with_sent_key` | 1,662 / 532 / 532 | each caller's whole operation compiled a second time behind the rewriting of a key not in canon form: `session_get` 508, `declare_advanced_publisher` 345, `send_on_session` 331 (305), `declare_querier_into` 251, `declare_publisher_into` 227 |

The only body held twice is the last: `canonized_then` is generic over the caller's operation, so
each caller's put, get or declaration is laid out once in the caller and once again in the cold
copy. Folding it so the operation is one body leaves one call of the canonizer in each copy
(about 60 to 100 B each). What D1 can still delete: about -350 to -450 (client and peer) and
-1,100 to -1,400 (api), less what the one body costs in the call it adds; to be read on a spike
before a step is drawn, as 12.5 asks of every step.

Superseded (owner, 2026-12-19): no door sends a rewriting, and `canonized_then` and every caller of
it are deleted (`docs/size/steps/key-form.md`). What follows, and 12.7, are the design they had.

**Can a key be put in canon form where it is made, so that no door sends a rewriting?** Read
against the ABI, no, for two of the keys that reach the rewriting:

- A view made unchecked (`z_view_keyexpr_from_str_unchecked`, `_from_substr_unchecked`) lends the
  caller's `const char *` where it lies, as zenoh-pico's does
  (`vendor/zenoh-pico/src/api/api.c` @ `keyexpr->_val = _z_declared_keyexpr_alias_from_substr(name, len);`):
  there is no byte of the key's own to write a form into, so a put or a get of it still needs the
  form made where it is sent.
- An owned key made of a text taken as given keeps the text as given, by the decision of
  2026-12-17 (the pico preset takes a text not in canon form and returns 0): a subscriber, a
  queryable and a declaration of it send the same bytes zenoh-pico sends, the text as given; only a
  put and a get send its canon form. Writing the form where the key is made would change those
  bytes and what `z_keyexpr_as_view_string` answers.

So the one body needs a place for the form that is neither the sender's frame (256 B, the bound)
nor a second copy of the operation. The session's key arena is that place: a form kept in it for
the call (an ask of the arena that copies the text into a block of its own length and canonizes
it there, the form never longer than the text) is read by the operation once and let go of after
it. The door then has one non-generic, out-of-line `sent_key` and each operation one body; the
rare path takes the session's lock twice and may be refused for no room in the arena
(`_Z_ERR_SYSTEM_OUT_OF_MEMORY`), which today's rewriting is not. The ask is the session core's
(`key_arena`), not the door's.

### 12.7 D1-a: a declaration's key canonized where the tables keep it

Status: the publisher's and the querier's on branch `doors-d1a-1218` (register row D1-a); the
advanced publisher's is not, for the reason at the end of this section. Lane edge-doors; the
coordinator's decision of 2026-12-18. What it changes is structure only. Behaviour,
refusals and RAM stay as they are today: a publisher, a querier and an advanced publisher declared on a
text not in canon form keep, announce and answer its canon form (the declaration message's key and
`z_publisher_keyexpr`, `z_querier_keyexpr`, `ze_advanced_publisher_keyexpr`). The step deletes
the three declarations' `canonized_then` (api 227 + 251 + 345, and DS-5's +278 on the querier's;
client and peer 227). The door hands the engine the caller's text and passes the caller's
declaration on only where that text is in canon form, the one judgement `with_sent_key` makes
today. The engine keeps the form in the arena first, under the take that makes the row.

Held by name, written with the step, red on main's behaviour changing:

- a publisher declared on an unchecked view of a text not in canon form announces the canon form
  in its declaration message, byte for byte;
- `z_publisher_keyexpr`, `z_querier_keyexpr` and `ze_advanced_publisher_keyexpr` of an entity
  declared on such a text answer its canon form;
- a declaration whose text is in canon form keeps no second block in the arena (the arena's
  `counts` before and after).

**The session core's ask, the least API it needs** (`wz-session-core`, its owner's lane):

1. `keyexpr_canon::canon_len(input, dialect) -> Result<usize, KeyexprCanonError>`: the length of
   the form, written nowhere. This is `verdict_walk`'s reader length, already the pass `canon_verdict` runs.
2. `keyexpr_canon::is_form_of(kept: &[u8], input, dialect) -> bool`: whether `kept` is
   `input`'s form, compared as the pass writes. This is `is_canon_walked`'s comparison against
   given bytes instead of the input itself.
3. `KeySpace::canon_key(&self, text, dialect) -> Result<KeyRef, CanonUnkept>`: a text in canon
   form is `Self::key(text)` as today, with no copy and no second block. Otherwise the block that
   keeps its form, one holder more (the walk `kept` makes, comparing by `is_form_of`). If none
   keeps it, a new block of the form's length (`canon_len`) written by `canonize_into` straight
   from the caller's text. `CanonUnkept` is the arena's `KeysExhausted` or the pass's refusal.

The block is never longer than the form, and no room is taken for the text first. So the arena
holds what it holds today: the form, which the declaration keeps whether it is written on the
sender's frame or here. A declaration the arena takes today is not refused by this ask. The rows
read the kept text: the key step's lookup (`find` / `key_found`), the own declaration's prefix
(`order_of`) and the filter's Interest name (`named_by`) must read the kept form and not the
caller's text. So the engine calls `canon_key` first under the take, before the order is made.
That reordering of the coop engine's `declare_filtered` and `declare_entity` belongs to the
step. The ask is items 1 to 3 alone.

**put and get (`send_on_session`, `session_get`, 839 B api).** The codec-tx lane's answer of
2026-12-18: the key's field can be canonized where the batch holds it (one `Layout` method beside
`lay_push`'s suffix write, the form never longer, the zint length one byte shorter only across 128
and the body moved back by one). Two conditions: the counted path of `store_tx` rewinds to
what was written, as the window path does, and the step comes after S4 to S7 land, after S7c.
Left open there: the local subscribers' delivery reads the key before the writer. The step is
drawn only once that is read. Until then, put and get keep their rewriting; the door-query lane's
non-generic cold reader for get (`ask_canonized`) is a separate, interim form for those two, not
for the declarations.

**What the step did not take: the advanced publisher.** Its block writes the `@adv/pub/...` keys
from the key's text before anything is declared (`Block::begin`: the widest key's length and the
outbound gate first, then the beacon's), so the door needs the form's text before the engine keeps
it. Reading it from the inner publisher's row would declare first and retract on a refused derived
key, which a peer sees. So `declare_advanced_publisher` keeps `with_sent_key` until its derived
keys are written where the engine keeps the form. `canonized_then` itself stays for put and get.
The pins as written: `a_key_not_in_canon_form_is_declared_and_lent_in_its_canon_form` (pico: both
keys lent in the form, the declaration each names on the wire covering the whole form, a text
with no form refused with `Z_EINVAL`), `a_filtered_key_named_in_a_dialect_is_declared_on_its_canon_form`
(coop: the form takes what its own text takes, and shares its block) and the arena's
`a_texts_form_is_one_block_found_again_from_any_text_of_it`.
