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

### 3.1 Owners (`docs/c-abi-architecture.md` 5.6)

| fact | owner today | owner after |
|---|---|---|
| a declaration's key step: the session's own declaration of the key's prefix made, or the one made already held once more, a retired one evicted for room, judged by the outbound gate, moved to the wire with its first entity | L4 engine (`declare_own_key`, `declare_key_row`, `tell_named_key`) over L3 rows | L3, `SessionState::declare_own` and `SessionState::name_entity` |
| the shared key ids a declaration's id must not take | engine state's part (`SessionState::key_ids`), read by the engine's closure | L3, read by the state's own key step (`KeyIdsHeld`) |
| the closed key gate's admission of a local declaration | L3 (`SessionTables::admit_declared`), called by the engine | L3, inside `name_entity` |
| whether the session honours a link set | the engine's policy, read by `name_key` | the engine's policy, handed to `name_entity` as one flag (the session's policy is the engine's config) |
| a write filter's entity id between its key and its Interest | L3 ids, taken by the engine | L3, inside `name_entity` |
| the holds a refused declaration gives back | engine loops over L3 (`let_go_of_keyexpr` once per hold) | L3, one give-back (`SessionTables::give_back`) answering what went |
| the told set of a retracted row | L3 rows, named by the engine after the core's undeclaration | L3, named by `undeclare_entity` itself |
| telling the faces and the groups, a client's one link failing a declaration whole, aggregation, router hosting, matching listeners told, liveliness history | L4 engine | L4 engine, unchanged (the driver of the telling, `Replays`) |

Nothing is copied above its owner: the engine keeps no value of what the step did beyond the
handles the core answers.

### 3.2 The core's bodies

- `SessionState::<P>::declare_own(&mut self, prefix: &str, set: RowLinks, judge: impl Fn(&str) -> bool)
  -> Result<OwnMade, RegisterError>`: the one key step. Finds or makes the row
  (`declare_keyexpr_on`) under an id `P::KeyIds` leaves usable; on a full table evicts one
  retired row and tries once more; refuses (row taken back, nothing told) a new key `judge`
  refuses; answers the row, whether it is new, whether the peers are told it now (`Told::New`, or
  `Told::Again` for one held again that the session tells again), and the retired row evicted
  (`KeyexprGone`) for the engine to tell the groups.
- `SessionState::<P>::name_entity(&mut self, step: KeyStep<'k>, kind: Option<EntityKind>,
  restricted: bool, numbered: bool) -> Result<Named<'k>, NameRefused>`: the one naming of an
  entity's key, in zenoh-pico's order: the link set honoured or refused by name, the gate's
  admission, the own declaration made or found (`declare_own`), the entity's id where it is
  numbered apart (a write filter), the order's key and the own declaration moved to the wire.
  Answers the own declaration, the rows the engine tells now (at most two, in the replay's order),
  the evicted row, and the id; refused, it has given back every hold it took and answers what went.
- `SessionTables::give_back(&mut self, holds: [Option<KeyexprHandle>; 3]) -> [Option<KeyexprGone>; 3]`:
  the holds of a refused declaration given back in one walk, the retraction of each one that went
  owed to the faces told it.
- `SessionTables::undeclare_entity` names the retraction it hands out in the told set itself
  (`name_retraction`), where the told sets are kept.

### 3.3 The engine after

`Session::declare_row` keeps the take, the order's callback made into its row, the telling of what
the core answers, the take-back of a declaration a client's one link fails whole (one call of the
core), and the work after the lock. `trait Declarations` goes: what it kept that is not the
declaration's step (the write filters' verdicts, `publish_verdicts`, `verdict_inputs`,
`publish_verdicts_at`, `wanted_here`, `peers`; the gates' installation; `hand`) becomes inherent
methods of `EngineState`, in the modules of the facts they publish (`engine/published.rs` for the
verdicts), with no copy.

### 3.4 Target bytes

- The declare unit of the peer image: 20,411 B to at most 18,400 B (S2-3's -1,500 to -3,000 of
  `docs/size/steps/s2-s3-declare-and-put.md`, read at its middle).
- The client's `declare_row` closure (4,827 B with `declare_entity` 1,013 and `undeclare_row`
  1,879): down by at least the two copies of the key's telling and the three give-back loops it
  inlines (an estimate of 600 to 1,200 B).
- Every image the size verdict reads (nostd, api, pdef) at or below its base; `engine.rs` and
  `engine/direct.rs` fewer lines than their 28,203 and 15,167 at the base.

## 4. Bodies the replacement deletes

In `crates/wz-capi-coop/src/engine.rs`:

- `trait Declarations` and its implementation as a trait;
- `Declarations::name_key`, `declare_own_key`, `declare_key_row`, `tell_named_key`,
  `give_back_own`, `take_back_keyexpr`, `filter_interest` (its rule read where the order is made);
- the three loops that give back a refused declaration's holds one at a time (`declare_row`'s
  refusal, `stand_on_aggregate`'s refusal, `give_back_own`), and `remove_row`'s call of
  `name_retraction`;
- `struct Stepped`, `struct KeyNaming`, `impl Naming::refused` (the core answers which step refused).

In `crates/wz-session-core/src/session_tables.rs`: `tell_keyexpr`, `untell_keyexpr`,
`evict_retired_keyexpr` and `admit_declared` stop being separate public steps (their one caller is
the core's key step; their tests move to it).

## 5. The other lanes

- **perfdecl** (`perfdecl-bitmap-1211`, at `3115d5abc0`): the owed walk of the told sets steps to the
  rows marked owed (`session_tables/told.rs`: `next_owed`, the marks; `engine/replay.rs`:
  `tell_owed`). It is S2-4's walk, the writer of what a face is owed. This lane does not touch
  `told.rs`'s walk, `write_owed`, `next_owed` or `Replays::tell_owed`: it calls only
  `owe_every`, `tell_again` and `name_retraction`, whose signatures perfdecl keeps. Whichever
  lands second merges the other's `engine.rs` lines (six there, three in `direct.rs`).
- **S3** (the put) meets this lane only in `publish_verdicts`, which moves unchanged.

## 6. Steps on the branch

| step | change |
|---|---|
| S2-3a | `declare_own` in the core with `KeyIdsHeld`; the engine's `declare_own_key` and `acquire_keyexpr_on` call it; `declare_key_row` goes |
| S2-3b | `name_entity` in the core; `name_key`, `tell_named_key`, `give_back_own`, `Stepped`, `KeyNaming` go |
| S2-3c | `give_back` in the core; the engine's give-back loops go |
| S2-3d | `undeclare_entity` names its retraction; `remove_row` shrinks |
| S2-3e | `trait Declarations` goes; its other methods become inherent methods where their facts are |

## 7. Tests and measures

- Kept and run by name on the tip: wz-session-core `session_tables` (the key step's tests:
  `tell_keyexpr`, `evict_retired_keyexpr`, `declare_keyexpr_on` on a set, `admit_declared`,
  moved onto `declare_own` and `name_entity`), `told`; wz-capi-coop `held_keys`, `link_sets`,
  `entity_tables`, `declared_put`, `shared_key_ids`, `liveliness`, `told_at_once`, `replay`,
  `aggregation` (`open-plan`), `decl_watch`, `link_interest`, `closure_drops`.
- Added: in the core, `declare_own` evicts a retired row only on a full table and answers it;
  refuses a key the judge refuses with its row taken back; takes no id the held key ids name;
  `name_entity` refuses a restricted set where none is honoured with nothing declared, refuses a
  gated key with nothing declared, gives back every hold it took when the filter's id is
  exhausted; `give_back` answers each declaration whose last hold went and nothing for one held
  still; `undeclare_entity` owes its retraction to exactly the faces told the row.
- Measures, at the tip: `size-verdict.sh nostd api pdef` from this lane's own base tree; the
  declare unit of the peer and client images by `size_ledger_gate.py --explain ... --lines .`
  (asked of the coordinator); no rise in the receive's and the put's instructions
  (`opprofile` of the receive and the put, asked of the coordinator on pc5): the put reads
  nothing this lane changes but `publish_verdicts`, which moves unchanged.
