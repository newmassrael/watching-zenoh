# One table set for the cooperative engine (twin-tables, step B6)

Lane design for step B6 of `twin-budget.md` (section 4, structure E of section 3.5), under the
owner's ruling of section 3.0: L3 is one session whose entities and gets are rows and whose kind
is data. It reads the bodies of the cooperative engine that are written once per kind of entity,
prices each family from the explain run, and orders the steps that make each family one body.

Nothing here was built or measured by this lane. "Read" figures are whole-body bytes, summed over
the areas the line tables split a body into, from main's explain runs (section 1); "est." marks an
estimate with its basis beside it.

## 1. Readings

| reading | what it gives |
|---|---|
| `size_ledger_gate.py --explain pico-api-coop-nostd pico-client-coop-nostd` on int-1128m `cd4e64b41a` (report schema 6) | every body of the twin and the client, and zenoh-pico's, by symbol and area |
| `per-feature.txt` of the same tree | each feature step's increment by area |
| the lane's base | main `93f372edb8` with twin-driver `e21e58a928` and twin-doors `de529100e2` merged (section 6) |

A body the compiler inlined into its caller is counted in the caller: `declare_queryable_on_wire`
lies in `wz_capi_pico::query::declare_queryable_on` (2,678, of which sessions 1,356), and the
liveliness subscriber's undeclaration in `undeclare_subscriber`.

## 2. The families, read

### 2.1 Undeclaration (one body per kind in the engine, one instance per kind in the tables)

| body | twin | client |
|---|---:|---:|
| `SessionEngine::undeclare_subscriber` (the liveliness subscriber's inlined) | 2,104 | 827 |
| `SessionEngine::undeclare_queryable` | 990 | |
| `SessionEngine::undeclare_liveliness_token` | 585 | |
| `wait_until_let_go`, one copy per kind (subscriber, queryable, liveliness subscriber) | 978 (3 x 326) | |
| engine, sum | **4,657** | **827** |
| `session_tables::undeclare_entity::<Subscriber, ..>` | 1,524 | 1,907 |
| `SessionTables::undeclare_queryable` | 1,418 | |
| `SessionTables::undeclare_liveliness_subscriber` | 1,135 | |
| `SessionTables::undeclare_token` | 802 | |
| tables, sum | **4,879** | **1,907** |

zenoh-pico: `_z_undeclare_subscriber` 577, `_z_undeclare_queryable` 550,
`_z_undeclare_liveliness_token` 389, `_z_undeclare_liveliness_subscriber` 300: 1,816 for the
four kinds, against wz's 9,536.

Each engine body is the same sequence (read the row's id and held declarations, read the replay
places, tell the groups, take the row out, tell the links the entity's retraction and the
declarations it held last, re-read the matching listeners, let the row go after the lock or wait
for the last call); they differ in the table, the retraction's message, whether the groups are
told a retraction or an Interest's end, and whether the session's own matching listeners count
the kind. Each of those is a fact of the row's table, which `DeclaredRow` already carries.

### 2.2 Declaration

| body | twin | client |
|---|---:|---:|
| `declare_subscriber_on_wire` | 2,318 | 1,942 |
| `declare_liveliness_subscriber_on_wire` | 2,672 | |
| `declare_liveliness_token_on_wire` | 954 | |
| `declare_queryable_on_wire` (sessions part of `declare_queryable_on`) | 1,356 | |
| `announce_subscriber_to_groups`, `announce_queryable_to_groups`, `announce_token_to_groups` | 1,787 (623, 620, 544) | |
| engine, sum | **9,087** | **1,942** |
| `SessionTables::admit_subscriber`, `Declaring::keyed` | 1,088 (422, 666) | 1,074 |

zenoh-pico: `_z_register_subscription` 682, `_z_register_queryable` 685,
`_z_declare_liveliness_token` 759, `_z_register_liveliness_subscriber` 716: 2,842.

### 2.3 Write filters and matching listeners (a row kind declared beside the entities)

`declare_write_filter` 2,720 (client 1,581), `undeclare_write_filter` 732 (263),
`SessionTables::undeclare_write_filter_quietly` 838 (838), `declare_filter_matching_listener`
533 (568), `undeclare_matching_listener` 309 (305) and its table's 439 (439): 5,571 in the twin.
zenoh-pico: `_z_declare_publisher` 266, `_z_undeclare_publisher` 215, `_z_declare_querier` 298,
`_z_undeclare_querier` 364, the two matching listener doors 566.

### 2.4 Hand-offs (one receive body per record kind)

| body | twin |
|---|---:|
| `hand_lent_reply` | 4,780 |
| `hand_lent_push` | 4,239 |
| `hand_lent_query` | 2,342 |
| `hand_history::{closure#0}` | 2,204 |
| `hand_lent_token` | 1,134 |
| `hand_row_by_row::{closure#0}` | 1,053 (client 851) |
| `hand_token_row_by_row` and its closure | 744 |
| `hand_lent_declare`, two instances | 370 |
| sum | **16,866** |

zenoh-pico: `_z_trigger_subscriptions_impl` 1,908, `_z_trigger_queryables` 2,508,
`_z_trigger_liveliness_subscriptions_declare` 245 and `_undeclare` 220,
`_z_liveliness_subscription_trigger_history` 425: 5,306.

### 2.5 The tables made per kind, and the peers' tables per kind

`Registry::new` 5,028 (the application's and the faces' tables made at the open, one plan row per
kind); `RemoteQueryableTable::dispatch_iteration_event_with_local` 3,080 and
`RemoteSubscriberTable`'s 1,796 (client 1,182): what a face's peer declared, dispatched once per
kind.

### 2.6 Against the plan's estimate

The plan priced section 3.5's families at 28,986 (declare and undeclare 13,917, hand-offs 15,069)
from the engine's bodies. Read whole, with the tables' per-kind instances and the bodies the
compiler inlined: undeclaration 9,536, declaration 10,175, filters 5,571, hand-offs 16,866, tables
and peers' tables 9,904: **52,052 B** in the twin against zenoh-pico's 11,673 for the bodies named above.

## 3. The structure

The rows are the session's `SessionTables` (`docs/c-abi-l3-tables.md` section 3), already the
one owner of every entity. What is still per kind is the engine's code over them. The target:

- **The kind is data.** An entity of any kind is named by its `DeclaredRow` (its table and its
  handle's bits). An operation over entities is one body that reads the kind off the row: what
  differs per kind (the retraction's message, the groups' message, whether the session's own
  matching listeners count it) is a function of `DeclaredTable`, not a body.
- **Typed only where the row is.** The tables' typed code is the column of each kind and the few
  lines that move a row in and out of it (P5). What a caller drops of a row of any kind is one
  value (`TakenRow`), its kind the variant.
- **One wait.** An undeclaration of any kind waits on `SessionTables::holds_row`, read off the
  table's slots, which are not typed.
- **Shared state holds data.** No step adds a field to the engine; a call's state stays in the
  call (the ruling's concurrency line).

## 4. The steps

Each step is one commit; "red" names the line whose change turns its test red.

| step | what | expected (twin) | expected (client) | receive Ir |
|---|---|---:|---:|---|
| T1 | one undeclaration over a row of any kind: `CoopEngine::undeclare_row`, `SessionTables::undeclare_row`, `entity_of`, `holds_row`, `Slots::holds`; the close's let-go one loop over the kinds | sessions -2,500 to -3,000 (engine 4,657 to about 1,700, tables dispatch about +250) | 0 to +150 | 0 (not on the receive path) |
| T2 | the tables' undeclaration core non-generic: one body over the slot core and a row's facts, a column shim per kind | sessions -2,500 to -3,200 (4,879 to about 1,900) | -300 to -600 | 0 |
| T3 | one declaration over a kind: an `EntityAsk` (origin, completeness, history, retraction form as data), one announcement to the groups by `DeclaredRow` | sessions -4,000 to -5,500 (9,087 to about 4,000) | 0 to -300 | 0 |
| T4 | write filters and matching listeners on the same declare and undeclare | sessions -1,500 to -2,500 | -500 to -900 | 0 |
| T5 | one hand-off: a record lent, admitted and pinned to the rows of the kind its message reaches, the calls made after the lock by one body | sessions -5,000 to -7,000 | -200 to -500 | must not rise (`subprofile` receive) |
| T6 | the peers' tables dispatched by one body over a kind; `Registry::new`'s plan one row set (`TableRows`) | sessions -4,000 to -6,000 | -300 to -600 | must not rise |
| sum | | **-19,500 to -27,200** | **-1,300 to -3,200** | |

T1 and T3 change the engine's `SessionEngine` impl in `engine.rs`; T5 changes `direct.rs`,
`pinned.rs`, `replies.rs`, `queries.rs`, which twin-driver's per-face send places border (section
6). T5 is held by `subprofile`'s receive and taken back if it rises.

### 4.1 T1 in detail

- `SessionTables::undeclare_row(DeclaredRow)` answers every kind's undeclaration as that kind's
  own does, its callback a `TakenRow`; `entity_of` reads the id and the held declarations before
  it; `holds_row` reads the slot through `Slots::holds` (live or retired, as
  `SlotMap::holds_slot`).
- `CoopEngine::undeclare_row` is the one engine body; `undeclare_subscriber`,
  `undeclare_queryable` and `undeclare_liveliness_token` pass it the row when its table is one of
  the kinds they retract. `retraction_of(table, ..)` and `counted_locally(table)` are the kind's
  facts.
- Behaviour now alike for every kind: a token and a liveliness subscriber retract the declaration
  of their own key when they held it last, as a subscriber and a queryable did; before, the two
  let that declaration go from the tables without telling the links.
- Tests: `session_tables::tests::one_undeclaration_takes_a_row_of_every_kind_by_its_table` (red:
  an arm of `undeclare_row` that undeclares another table, or wraps another kind's variant);
  `a_row_undeclared_while_called_is_held_until_its_last_call_ends` (red: `Slots::holds` passing
  `retired_too = false`); `tests::entity_tables::each_undeclaration_takes_only_the_rows_of_its_own_kinds`
  (red: a port call that drops its table filter); and the standing
  `a_liveliness_subscribers_row_reaches_its_own_table_alone`, `closure_drops`, `held_keys`,
  `liveliness` and `replay` tests, which every undeclaration now runs through.

### 4.2 T3a: one announcement to the groups

The first part of T3. `announce_subscriber_to_groups` (623), `announce_queryable_to_groups` (620)
and `announce_token_to_groups` (544) become `Core::announce_row_to_groups(DeclaredRow)`, which
reads what the peer is told off the row through `SessionTables::declaration_of` (id, key, origin,
`GroupDeclaration`). Expected: twin sessions -900 to -1,200 (1,787 to about 650); the client
links no group and moves 0; receive Ir 0.

- Tests: `session_tables::tests::every_declared_kind_is_told_as_its_row_states_it` (red: an arm of
  `declaration_of` that reads another table or drops a queryable's completeness); the standing
  `tests::group` legs, which tell a group every declared kind through the one body.

### 4.3 T4's declare side, and T6 read against the code

- T4 declare: a write filter is `EntityAsk::WriteFilter` of `SessionTables::declare_entity`
  (its row in the Interests' table, holding the declaration its key is named by, the form's
  `prefix`; one asking nothing spends its id there, given back on a refusal) and
  `EntityOrder::WriteFilter` of `declare_entity_on_wire`, each order carrying its kind's wire
  key. Test: `session_tables::tests::a_write_filter_is_declared_by_the_one_declaration`.
- The matching listeners stay on `matching_declared`: no `DeclaredRow` names a listener (it is
  not a table told to the peers), a listener on a filter tells no link anything, and the twin
  links one of the two declarations (`declare_matching_listener` is `key-matching-listener`'s),
  so folding them saves nothing there.
- T6, the peers' tables: `RemoteSubscriberTable` and `RemoteQueryableTable` are two copies of
  one sequence (`apply_declared`, `apply_undeclared`, the view and owned dispatch) that differ
  in the row (a key, or a key and its completeness), the criterion (`PublisherCriterion`,
  `QuerierCriterion`), the reach (`declared_reaches`, `declared_answers`) and the Declare
  variants they read. Generic code over a kind would be written out once per kind again; one body
  needs one row type (a key and its completeness, which a subscriber's leaves unset) and one
  criterion, in `wz-session-core`, which the tokio engine reads too. That is a design step
  before any code. `Registry::new` already lends every table of its own by one walk of its
  description (`lend_region` over `Self::LINES`); what of its 5,028 B is per kind is to be read
  off the explain run by owner before a step is written for it.

### 4.4 T6 designed: the peers' declarations, one row, one body

What is written twice today, in `declare/subscriber.rs` and `declare/queryable.rs`: the peer's
side (`RemoteSubscriberPeer`, `RemoteQueryablePeer`: the declared rows, the quotas, the counts,
the key handle, the epoch, the repeats) and the application's side (`RemoteSubscriberTable`,
`RemoteQueryableTable`: the observers and the matching watches), with `apply_declared`,
`apply_undeclared`, the owned and the lent dispatch and the re-evaluation once per kind. The
twin's two `dispatch_iteration_event_with_local` bodies are 4,876 B (section 2), the client's
1,182.

The structure, in `wz-session-core` (`declare/remote.rs`), which the tokio engine reads too:

| part | what it is | what it replaces |
|---|---|---|
| `DeclKind` | `Subscriber`, `Queryable`: a value. It names the Declare variants a table reads, the slots its rows and repeats are lent (`PeerSlot`), and whether a final ends the peer's first declarations | the two copies of each body |
| `PeerDeclaration<P>` (`id_map`) | the one row: a key and its completeness; a subscriber's is `false`, as the kind fixes it | `KeyText<P>` for subscribers, `DeclaredQueryable<P>` for queryables |
| `Criterion` | `Publisher(PublisherCriterion)`, `Querier(QuerierCriterion)`: the watch key and the argument of the local half | two watch lists' key types |
| `declared_reach(rows, criterion)` | one function: a publisher is reached by an intersecting row, a querier answered as `declared_answers_for` reads it | `declared_reaches`, `declared_answers` |
| `RemoteDeclPeer<P>`, `RemoteDeclTable<D, U, P, M>` | the one peer side and the one application side; every body takes the kind as an argument | the two pairs of structs |

The kind is passed, not stored: a region's tables are made by zeroing (`ZeroEmpty`), and a zero
kind would be one kind for both. `RemoteSubscriberPeer` / `RemoteQueryablePeer` and the two
tables stay as names, each a field-less wrapper of the one type that passes its kind; their
methods forward and inline, so each body has one instance per storage policy, not per kind. No
code is generic over the kind.

Steps:

| step | what | expected (twin) | expected (client) | receive Ir |
|---|---|---:|---:|---|
| T6a | the one row, criterion, reach and the two sides above; subscribers' rows take `PeerDeclaration` (`PeerSpaces`, `PeerPools`, `decl_end`) | sessions -2,000 to -2,600 (4,876 to about 2,600, and the wrappers' adapters of the local half) | -100 to -500 | 0: a data record leaves at `record.declare()` as before; a Declare reads the kind once |
| T6b | the observer's fan (`SlotObserverOf`) and the tokio session hand the one table a `&dyn Fn(&Criterion)` local half and call it by kind, so the adapters go | -150 to -400 | 0 to -100 | 0 |
| T6c | `Registry::new`'s plan per kind as one row set (`TableRows`), read first off owner's explain run | to be priced from that run | | 0 |

T6a's cost in memory: a subscriber's row carries the completeness byte, up to 8 B more per row
with its padding (a pooled `KeyedSlot`), counted by the plan as before. Behaviour unchanged: a
subscriber's completeness is always `false`, so the repeats and the withdrawal compare what they
compared; only a subscriber table ends its first declarations on the initial interest's final.

Tests (T6a): `declare::remote::tests::one_table_reads_only_its_kinds_declarations` (red: an arm of
`DeclKind::declaration` that reads the other kind's variant), and
`a_querier_is_answered_by_completeness_and_a_publisher_by_intersection` (red: `declared_reach`'s
publisher arm reading the completeness, or its querier arm dropping it); the standing subscriber
and queryable tests, which every declaration now runs through.

### 4.5 T6c read off the explain run

Read off the twin's explain run of int-1128m (report schema 6, `pico-api-coop-nostd`):
`Registry::new` is 5,028 B, one body, by the owner of each byte's source:

| owner | bytes | what it is |
|---|---:|---|
| `wz_capi_coop::engine::registry` | 1,971 | the body itself: the counts, the registry made rowless, `lend_region`, the sets' loop |
| `wz_session_core::row_pool` | 978 | `PeerPools::lent` and `direct` inlined: six `RowLender::next`, seven `RowSource::space` |
| `wz_session_core::bounded` (language) | 665 | the bounded tables' runtime code inlined |
| `wz_session_core::session_tables` | 334 | `TableRows::counts`, `limit_to` |
| `wz_session_core::peer_tables` | 232 | `decl_end`, the pools' fields |
| `registry::new`, `held`, `slot_observer`, `arena`, `described`, `decl_sink`, others | 848 | |

What is per kind is the peers' pools: a named field and a typed call for each kind of row the
peers write (`PeerPools`, `PeerSpaces`), about 1,210 B with `decl_end`. One row set there is
`PeerPools` and `PeerSpaces` as arrays over `PeerSlot`, lent by one loop over a description of
each slot's shape and group, a typed space read through the slot with the shape check
`RowSpace::as_kind` makes today. Expected: twin -400 to -700, client 0 (the client builds no
`peer-row-pools`). Those types are `peer_tables.rs`'s, the peer's own rows (section 5, B11), so
the step is B11's or is made with it. The body's own 1,971 B need its line table read before a
step is written; the frame it builds the registry in (2,488 B of stack at sessions-shape-1128,
the registry made in the frame and moved out) is the first thing to read there.

## 5. What this lane does not change

The tokio engine's half (`c-abi-l3-tables.md` section 7, E6b of the plan), the peer's own rows
(`PeerTables`, B11), the group's rows (B2) and advanced's (B7) are other lanes'.

## 6. Coordination

Merged before any shared file was touched: twin-driver `e21e58a928` (its per-face send places,
W1 to W5, S1, R3b-1 and R3b-2) and twin-doors `de529100e2` (AS1 to AS5, with twin-query and
get-querier as that branch holds them). T1 touches `engine.rs`'s undeclarations and close, which
neither lane's commits change; T5 is to be taken only after twin-driver's per-face send places land.
