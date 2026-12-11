# S2 at the level of code: one writer of the declarations

What `docs/size/steps/s2-s3-declare-and-put.md` section 3 calls S2 ("one writer of the declaration
tables"), read function by function on `origin/main` of 2026-12-12 (`d18e3baac2`), with the owner
of every fact it moves (`docs/c-abi-architecture.md` section 5.6) and every wz body it deletes named,
before a line of code. Nothing here is measured at the tip yet; the reading of the tip is section 7.

## 1. What is two today

A declaration of the session's own (a subscriber, a queryable, a token, a liveliness subscriber, a
publisher's or a querier's write filter, a key expression) is decided by two writers of one table:

- the C ABI engine (`crates/wz-capi-coop/src/engine.rs`): `Session::declare_row` and its doors
  (`declare_entity`, `declare_filtered`, `declare_on`, `declare_filter_on`,
  `declare_entity_on_wire`, `declare_entity_on_link_set`, `acquire_keyexpr_on`), over
  `trait Declarations`, whose one implementation (`impl Declarations for EngineState`) makes the
  key step (`name_key`, `declare_own_key`, `declare_key_row`, `tell_named_key`, `give_back_own`),
  takes rows back (`remove_row`, `take_back_row`, `take_back_keyexpr`, `let_go_of_keyexpr`,
  `retract_keyexpr`) and keeps what the core's rows already say in values of its own
  (`Stepped`, `KeyNaming`, `RowMade`, `RetractAs`, `Naming`);
- the session core (`crates/wz-session-core/src/session_tables.rs`): `declare_keyexpr_on`,
  `tell_keyexpr`, `untell_keyexpr`, `evict_retired_keyexpr`, `admit_declared`,
  `declare_entity_on`, `declare_listener_on`, `admit_key`, `Declaring::admit_if`,
  `number_and_hold`, `let_go_of_keyexpr`, `undeclare_entity`, `undeclare_retracted`, and in
  `session_tables/told.rs` the rows' told sets (`name_retraction`, `tell_again`, `owe_every`).

Every step of a declaration crosses between the two several times under one take of the session:
the engine asks the core to make the key's row, reads it back to see whether the peers are told it,
judges it by the outbound gate and asks the core to take it back, asks the core to move each of two
keys to the wire, and for each refusal asks the core to give back each hold it took one at a time,
each answer mapped from `RegisterError` to `Declined` to `DeclareRefusal` on the way.

### 1.1 The wz bodies, by the readings there are

Peer image (`pico-peer-coop`, `size_ledger_gate.py --explain pico-peer-coop --lines .` at
`b8e1c846cb`, the reading of `docs/size/readings/session-job-closure.md`): the declare unit is
20,411 B against zenoh-pico's 8,036 B; the engine's half (`Declarations`, `declare_row`,
`declare_on`, `declare_filtered`, the registry) 7,834 B, the core's (`session_tables` 10,937 B and its
neighbours) 11,562 B. By function (each with what is inlined into it at its source):
`EngineParts::declare_row` 1,266, `declare_filtered` 457, `declare_on` 360,
`Declarations::name_key` 390, `declare_own_key` 289, `remove_row` 291;
`SessionTables::declare_entity_on` 535, `admit_key` 444, `Declaring::admit_if` 426,
`undeclare_retracted` 427.

Client image (`pico-client-coop-nostd`, the same gate with `--bodies "declare_row|declare_entity"`
at 2026-12-09): `Session::declare_row` is one body of 4,827 B (`session_tables` 2,066,
`engine` 1,635, `slot_map` 727, `wz_capi_port` 129); `SessionTables::undeclare_row` 1,879;
`Session::declare_entity` 1,013; the door `declare_entity` 771. The api image's `declare_row` is
7,620 B.

## 2. zenoh-pico's same job, line by line

zenoh-pico at the pin (`vendor/zenoh-pico`, 1.10.2), bytes of the client case of the same reading,
each line given to the function that defines it (a macro's expansion to the line of the macro):

| file | function | B |
|---|---|---:|
| `src/net/primitives.c` | `_z_register_subscriber` | 589 |
| | `_z_add_interest` (a write filter's Interest) | 451 |
| | `_z_undeclare_subscriber` | 411 |
| | `_z_declare_resource` | 273 |
| | `_z_remove_interest` | 263 |
| | `_z_undeclare_resource` | 209 |
| | `_z_declare_publisher` | 206 |
| | `_z_declare_subscriber` | 155 |
| | `_z_send_declare`, `_z_send_undeclare` | 152 |
| | `_z_undeclare_publisher` | 74 |
| `src/session/resource.c` | `_z_register_resource_inner` | 571 |
| | `_z_unregister_resource` | 146 |
| | `_z_get_resource_by_id_inner`, `_by_key_inner`, `_z_get_resource_id` | 152 |
| | `_z_register_resource`, `_z_get_entity_id` | 89 |
| | `_z_resource_free`, `_copy`, `_eq`, `_clear`, `_size`, `_z_flush_local_resources` | 129 |
| `src/session/subscription.c` | `_z_register_subscription` | 253 |
| | `_z_unregister_subscription`, `_z_subscription_clear`, `_eq`, `_z_flush_subscriptions` | 220 |
| `include/zenoh-pico/session/session.h` | the lists and counts of resources, subscriptions, interests, declare data (`_Z_SLIST_DEFINE`, `_Z_REFCOUNT_DEFINE`, `_Z_ELEM_DEFINE`) | 2,327 |
| `src/session/keyexpr.c` | `_z_keyexpr_declare_prefix` 214, `_z_keyexpr_wire_declaration_undeclare` 119, `_new` 97, `_z_declared_keyexpr_declare_non_wild_prefix` 84, `_z_declared_keyexpr_declare` 40, `_clear` 9 | 563 |
| `src/net/filtering.c`, `include/zenoh-pico/net/filtering.h` | the write filter (`_z_write_filter_create` 442 and its context) | 2,209 |
| `src/net/matching.c` | the matching listener | 403 |
| `src/session/interest.c` | `_z_register_interest`, `_z_unregister_interest` | 110 |

The shape: one call registers and sends. `_z_register_subscriber` takes the entity's id, declares
the key's prefix (`_z_declared_keyexpr_declare_non_wild_prefix`), registers the row and sends the
declaration, and on a refused send unregisters what it registered
(`vendor/zenoh-pico/src/net/primitives.c` @
`_z_unregister_subscription(_Z_RC_IN_VAL(zn), _Z_SUBSCRIBER_KIND_SUBSCRIBER, &sp_s);`);
`_z_declare_resource` registers the key and sends it, unregistering it on a refused send
(`vendor/zenoh-pico/src/net/primitives.c` @ `_z_unregister_resource(zn, *out_id, NULL);`).
There is no second table of what was declared and no value carried between the steps: the row is
the declaration.

## 3. The target

### 3.1 Target bytes

The coordinator's rule: a structural replacement ends at what zenoh-pico spends on the same job
plus what only wz does, and what it leaves above that is named by body.

| reading | wz now | zenoh-pico | wz-only features | target |
|---|---:|---:|---:|---:|
| the declare unit of `docs/size/readings/session-job-closure.md` (peer, `b8e1c846cb`) | 20,411 | 8,036 | about 2,100 | at most 10,100 |
| the own-declarations unit of `docs/size/steps/s2-s3-declare-and-put.md` (e/c/port 7,294/14,028/1,043) | 22,365 | 10,290 | about 2,100 | at most 12,400 |

The wz-only features are the two the readings name: write-filter plans and verdicts (about 900)
and the key announce and retire policies with their ledger (about 1,200). By layer, in the first
reading: the engine at most 1,200 B (the door and the telling, section 3.3), the port at most
200 B, the core the rest, at most 8,700 B.

Every image the size verdict reads (nostd, api, pdef) at or below its base; `engine.rs` and
`engine/direct.rs` fewer lines than their 28,203 and 15,167 at the base. Each figure is read
again at the tip from `size_ledger_gate.py --explain pico-peer-coop --lines .` (and the client's),
the base reading the coordinator runs on `d18e3baac2` replacing the 2026-12-09 figures above
where they differ.

### 3.2 Owners (`docs/c-abi-architecture.md` 5.6)

Every fact of a declaration is L3's; the engine is the C ABI's view (its door: the program's
request in, the answer out) and the driver of the sends the core asks for.

| fact | owner today | owner after |
|---|---|---|
| the key step: the own declaration of the key's prefix made or held once more, a retired one evicted for room, the outbound gate's judgement, the shared key ids an id must not take | L4 (`declare_own_key`, `declare_key_row`, `OwnKeyStep::resolve` in the port) over L3 rows | L3, inside `SessionTables::declare` |
| the closed gate's admission, whether a link set is honoured, a write filter's id between its key and its Interest | L4 (`name_key`, `filter_interest`, `take_entity_id`) over L3 | L3, inside `declare`; the link-set rule set in the tables at the open as `rule_keyexprs` sets the key rules |
| the moving of a key to the wire with its first entity, and its taking back | L4 (`tell_named_key`, `give_back_own`) over L3 `tell_keyexpr`, `untell_keyexpr` | L3, inside `declare` |
| the holds a refused or failed declaration gives back | L4, three loops over L3 `let_go_of_keyexpr` | L3, one give-back inside `declare` and `undeclare` |
| which aggregate stands on which rows (`open-plan`) | L4 (`engine/aggregation.rs`, `stand_on_aggregate`, `take_back_row`) | L3: the aggregate's row and its holders in the tables (`declaration-aggregation` is the core's feature already) |
| what a face is owed of a declaration and a retraction | L3 told sets, owed by L4 (`owe_every_face`, `name_retraction` after the core's undeclaration) | L3, marked by `declare` and `undeclare` themselves |
| a write filter's verdict (holds back, shut own, shut peers, wanted here) | L4 (`publish_verdicts_at` reading L3 rows, `write_filter_row_answer`) | L3, `SessionTables::judge_filters`; the engine keeps the list a put reads without the lock (`engine/published.rs`), the view |
| sending a declaration where a build tells at once, telling the groups, a client's one link failing it whole, router hosting, matching listeners and the own token told after the lock | L4 | L4, unchanged: the driver of what the core answers |

### 3.3 The one writer

- `SessionTables::declare<X>(&mut self, order: Order<'_, X>, make: impl FnOnce(X) -> Callback)
  -> Result<Made, Refused<X>>`: every kind (an entity of the one table, a write filter, a key
  expression alone, an aggregate's row) in zenoh-pico's order: the admission (closed gate, link
  set, room), the key step (find or make the own declaration, evict a retired one for room, judge
  it by the outbound gate, take no id the shared key ids hold), the id, the row written with the
  callback `make` builds, the faces owed it. Refused, everything taken is given back here and
  the order's callback comes back whole. `Made` is the row, its id, its key as the row keeps it,
  and the rows a build that tells at once sends now (at most the own declaration and the row).
- `SessionTables::undeclare(&mut self, row) -> Option<Undeclared>`: the row out, its retraction
  owed to the faces told it, its holds given back, an aggregate's last holder taking the
  aggregate's row with it; answers what a build that tells at once sends and what the program's
  callback is dropped with.
- `SessionTables::judge_filters(&self, inputs, peers) -> impl Iterator<(row, RowVerdict)>`.

The engine after: one door, `Session::declare(request)` (the closing check, the take, the order
handed over whole, the answer told: `at_once` or the groups, a client's failure undeclared in the
core under the same take, then the router, matching and own-token calls after the lock) and one
`Session::undeclare(row)` over `SessionTables::undeclare`.

### 3.4 What may stay above the target, named

If the tip's reading is above the target, the excess is read against these bodies before the lane
reports, and each is either removed or named in the report with its bytes:

- an entity's two holds (`EntityKey::prefix` and `named`, `take_holds`, `HeldKeyexprs`):
  zenoh-pico's entity holds one declared key (`_z_declared_keyexpr_declare_non_wild_prefix`);
  wz holds the program's declaration and its own. One hold, the own declaration holding its
  prefix, is the structural step left if this is where the bytes are;
- the link sets (`RowLinks` in each row and in the key step): wz-only, not counted in the 2,100.
  zenoh-pico has no set of links an entity is limited to: every declaration goes to the
  session's one send path (`vendor/zenoh-pico/src/net/primitives.c` @
  `ret = _z_send_n_msg(zn, n_msg, Z_RELIABILITY_RELIABLE, Z_CONGESTION_CONTROL_BLOCK, NULL);`);
- the told sets' marking (`owe_every`, `name_retraction`): S2-4's writer, counted where the
  reading puts it.

## 4. Bodies the replacement deletes

In `crates/wz-capi-coop/src/engine.rs`:

- `trait Declarations` and its implementation, every method: `name_key`, `declare_own_key`,
  `declare_key_row`, `tell_named_key`, `give_back_own`, `take_back_keyexpr`, `filter_interest`,
  `let_go_of_keyexpr`, `retract_keyexpr`, `remove_row`, `take_back_row`, `take_entity`,
  `unwatch_filter`, `stand_on_aggregate`, `ask_liveliness_subscriber`, `hold_unasked` (into
  `declare`), `publish_verdicts`, `publish_verdicts_at`, `verdict_inputs`, `wanted_here` (into
  `judge_filters` and the view's one publish), `install_key_gates`, `keep_peer_interests` (the
  open's rule setting), `peers`, `hand` (where they are the faces' and the deliveries', their
  own modules);
- `RowOrder`, `FilterAsk`, `Naming`, `KeyNaming`, `RetractAs`, `RowMade`, `Stepped`,
  `built_ask`, `counts_own`, `owned_filter`;
- the doors that each build an order: `declare_row`, `declare_on`, `declare_filter_on`,
  `declare_entity`, `declare_filtered`, `declare_entity_on_wire`, `declare_entity_on_link_set`,
  `declare_write_filter`, `declare_write_filter_on_link_set`, `acquire_keyexpr_on` become one
  `declare`; `undeclare_row_as`'s body over `take_entity` becomes `undeclare`.

`crates/wz-capi-coop/src/engine/aggregation.rs` goes (its facts into the core's tables).

In `crates/wz-capi-port/src/declare_request.rs`: `OwnKeyStep` and `OwnDeclaration::own_in`,
`naming`, `retraction` (the key step is the core's); `DeclareRequest` stays, the ABI's request.

In `crates/wz-session-core/src/session_tables.rs`, as steps of their own: `tell_keyexpr`,
`untell_keyexpr`, `evict_retired_keyexpr`, `declare_entity_on`, `declare_listener_on`,
`declare_aggregate_filter`, `declare_write_filter_as`, `take_entity_id`, `key_form` (their
callers outside the C ABI engine, `wz-capi-core` and the core's own planes, keep the ones they
call, then over `declare`).

## 5. The other lanes

- **perfdecl** (`perfdecl-bitmap-1211`, at `3115d5abc0`): the owed walk of the told sets steps to
  the rows marked owed (`session_tables/told.rs`: `next_owed`, the marks; `engine/replay.rs`:
  `tell_owed`). It is S2-4's walk, the writer of what a face is owed; it stays a lane of its own.
  This lane marks rows owed through `owe_every`, `tell_again` and `name_retraction`, whose
  signatures perfdecl keeps, and does not touch the walk. Whichever lands second merges the
  other's `engine.rs` lines (six there, three in `direct.rs`).
- **S3** (the put) reads the verdicts through the view; `judge_filters` is the one judgement it
  meets.

## 6. Steps on the branch

| step | change |
|---|---|
| S2-3a | `SessionTables::declare` and `undeclare` with the key step, the give-back and the owed marks; the engine's one door over them; the key-step methods of `Declarations`, the order types and `OwnKeyStep` go |
| S2-3b | the aggregates in the core; `engine/aggregation.rs`, `stand_on_aggregate`, `take_back_row` go |
| S2-3c | `judge_filters` in the core; `trait Declarations` goes whole |
| S2-3d | the doors become one `declare` and one `undeclare` |
| S2-3e | read the tip; where section 3.4's bodies hold the excess, one hold per entity |

## 7. Tests and measures

- Kept and run by name on the tip: wz-session-core `session_tables` (the key step's tests:
  `tell_keyexpr`, `evict_retired_keyexpr`, `declare_keyexpr_on` on a set, `admit_declared`,
  moved onto `declare`), `told`; wz-capi-coop `held_keys`, `link_sets`, `entity_tables`,
  `declared_put`, `shared_key_ids`, `liveliness`, `told_at_once`, `replay`, `aggregation`
  (`open-plan`), `decl_watch`, `link_interest`, `closure_drops`, `filter_verdicts`.
- Added in the core: `declare` evicts a retired declaration only on a full table and owes its
  retraction; refuses a key the outbound gate refuses with nothing left; takes no id the shared
  key ids hold; refuses a set where none is honoured and a gated key with nothing declared; gives
  back every hold when the filter's id is exhausted; `undeclare` owes the retraction to exactly
  the faces told the row and takes an aggregate's row with its last holder; `judge_filters`
  answers each filter's verdict as the engine's did (the engine's test cases moved).
- Measures at the tip: `size-verdict.sh nostd api pdef` from this lane's own base tree; the
  declare unit of the peer and client images by `size_ledger_gate.py --explain ... --lines .`
  (the coordinator's); no rise in the receive's and the put's instructions (`opprofile` of the
  receive and the put on pc5, the coordinator's): the put meets this lane at the verdicts alone.
