# D9: the session's declared entities as one relation keyed by (kind, id)

Status: design, 2026-12-02, base `origin/main` `3af2362244`. Nothing here was built by this lane.
Every byte figure is read from the readings lane D8 took at `a770e5724a` (on main): `nm -S` of the
api twin `pico-api-coop-nostd` and of the client `pico-client-coop-nostd`, and the size ledger's
explain of the same two builds under the 12-02 ruler. `nm` gives the size of an outlined body; the
explain gives a module's bytes by line table, so code inlined into a caller counts to the module that
wrote it. Where a figure is an estimate it is named as one. Section 6 fixes the acceptance before any
code.

## 1. The problem, measured

### 1.1 Where the entities' code is

The explain of those readings puts the sessions area at 244,084 B in the api twin and 60,292 B in the
client (the brief's 244,783 B and 60,258 B are another reading of the same area). The modules that hold
the session's own declarations:

| module (explain, by line table) | api B | bodies | client B | bodies |
|---|---:|---:|---:|---:|
| `wz_session_core::session_tables` | 18,190 | 81 | 9,216 | 46 |
| `wz_session_core::slot_map` | 12,943 | 106 | 7,547 | 59 |
| `wz_capi_coop::engine::replay` | 2,686 | 19 | 1,631 | 13 |
| `wz_session_core::reply_hold` | 2,374 | 15 | - | - |
| `wz_session_core::get_legs` | 2,284 | 12 | - | - |
| sum | 38,477 | | 18,394 | |

That is 15.8% of the api twin's sessions area and 30.5% of the client's. The engine's doors around
them (`wz_capi_coop::engine`, 48,116 B api and 15,477 B client) hold the rest of each kind's code.

### 1.2 Instantiations

`SessionTables<F, P>` is instantiated once in each image (one `F`, one `P`), and so is
`SlotObserverOf` (api: `<CoopSinks, Lent, NoWatch>`, 9,513 B in 4 bodies; client: `<CoopSinks,
Region, NoWatch>`, 854 B in 1). The cost of a kind is therefore not a second copy of the tables but
the code each kind's own table, bound and walk carries.

The slot map's untyped core is already one body for every table (`slot_map::Core`, `RawSlots`,
`take_lent_slot`, `find_lent_row`, `next_lent_row`): 1,972 B outlined in 23 bodies in the api twin,
1,573 B in 19 in the client. What the explain counts to `slot_map` beyond that, **10,971 B api and
5,974 B client**, is the typed halves of `SlotMap<K, T, N, P>` (get, find, insert, iter, the
`Option<T>` column's moves) inlined into their callers, once per row type. The api twin has five
typed tables (`Keyexprs`, `Subscribers`, `WriteFilters`, `MatchingListeners`, `PendingGets`), the
client four (no gets): on average 2,194 B a table in the api twin and 1,494 B in the client. The
per-table split is not in the explain; D9.0 reads it.

### 1.3 Per kind

The outlined bodies of `session_tables`, `reply_hold`, `get_legs` and the engine's entity code, by
the kind each serves (`nm`; a body's inlined callees count to it):

| kind | api B | bodies | client B | bodies | the largest |
|---|---:|---:|---:|---:|---|
| every kind, one body today | 19,199 | 7 | 10,199 | 8 | `CoopEngine::declare_row` 11,690 / 6,124, `undeclare_row` 3,657 / 753, `declare_entity` 2,992 / 837, `SessionTables::undeclare_row` (client) 1,559, `undeclare_slot` 516 |
| subscriber, liveliness subscriber, token, queryable | 8,150 | 12 | 1,165 | 3 | `call_queryables` 1,494 + 811, `undeclare_retracted` 1,242, `pin_queryables` 1,052, `pin_subscribers` 787 / 511, `admit_listener` 728 / 432 |
| key expression | 3,714 | 11 | 3,156 | 10 | `declare_keyexpr_where` 881 / 878, `admit_key` 813 / 822, `acquire_keyexpr` 500 / 418, `retraction_names` 411 |
| write filter (publisher, querier) | 3,535 | 8 | 2,654 | 6 | `declare_filtered` 1,410 / 1,115, `undeclare_write_filter_quietly` 623 / 623, `keep_write_filter_plain` 490 / 481 |
| matching listener | 1,364 | 3 | 1,404 | 3 | `declare_filter_matching_listener` 605 / 617, `retire_matching_listener` 416 / 416, `read_matching` 343 / 371 |
| pending get | 12,386 | 21 | - | - | `get_on` 7,039, `make_get_call` 1,270, `HeldReply::fill` 1,143, `Legs::forget` 534, `cancel_get` 510, `retire_get` 430 |

The peers' declarations (`RemoteDeclTable`, `RemoteDeclPeer`, `PeerTokens`, `TokenAnswers`: 6,616 B
api, 2,271 B client) and the slot observer's dispatch and drains are not in this note (section 5).

### 1.4 What each kind costs that the kind as data would not

Four kinds are already one table: `Subscribers<F, P>` holds the subscribers, the liveliness
subscribers, the tokens and the queryables, the kind the variant of the row's callback
(`row_callback::Listener`), as zenoh-pico keeps both subscriber kinds as one subscription row
(`vendor/zenoh-pico/src/session/subscription.c` @ `_z_subscription_rc_t
_z_register_subscription(_z_session_t *zn, _z_subscriber_kind_t kind`). One door declares and
undeclares every kind (`CoopEngine::declare_row`, `undeclare_row`, `SessionTables::declare_entity_on`),
and a row is named by a word that carries its table as data (`DeclaredRow`). What is still per kind:

- **Five typed tables** (1.2), each with its own typed halves inlined at its callers.
- **Three counting walks, one per declaration.** A kind's own bound in a shared table is checked by
  walking the table and counting the rows of that kind: `subscriber_kind_has_room` (the four listener
  kinds), `plane_has_room` (a publisher's, a querier's and a key listener's filters) and
  `kind_has_room` (a query's and a liveliness get's rows), each beside its own bounds value
  (`SubscriberBounds`, `PlaneBounds`, `GetBounds`).
- **A walk per kind over rows of every kind.** `pin_queryables` walks the whole one table and skips
  each row whose callback is not a queryable's; `each_token` and the views `OwnTokens`,
  `OwnQueryables` and `LivelinessSubscribers` read the one table for theirs.
- **A pair of calls per kind** for a call's begin and release (`begin_subscriber`, `begin_queryable`,
  `begin_liveliness_subscriber`, `begin_matching_listener` and their `release_*`), and a match on the
  table in `undeclare_row` and `release_drained_row`.
- **A presence wrapper per optional table** (`WriteFiltersKept`, `MatchingListenersKept`,
  `PendingGetsKept`), so a build without a kind still names its table's type.

## 2. The structure

### 2.1 Sources

- The relational model: one relation per fact, a row named by its key, the kind a value of a column
  rather than a separate table (Codd, "A Relational Model of Data for Large Shared Data Banks",
  CACM 13(6), 1970).
- Column storage: each attribute a column, a row the same place in each (Stonebraker et al.,
  "C-Store: A Column-oriented DBMS", VLDB 2005); a column sorted by its value stored as runs, read
  without being expanded (Abadi, Madden and Ferreira, "Integrating Compression and Execution in
  Column-Oriented Database Systems", SIGMOD 2006). Here the kind column is sorted: the rows are
  clustered by kind, and the column is stored as its runs (2.2).
- Generational indices: a row named by its slot and the generation the slot was at, so a stale name
  names nothing (the slot map today, `slot_map::Handle`).
- Branded indices: a place proved in range once per scope and read with no test after
  (Yanovski, Dang, Jung and Dreyer, "GhostCell: Separating Permissions from Data in Rust", ICFP 2021;
  lane D8's `bounded::slot`, `Places<'id>`, `Branded<'id>`).
- The zero-overhead principle: a kind a build does not use costs it nothing; what it uses could not
  be written smaller by hand (Stroustrup, "Foundations of C++", ESOP 2012).

### 2.2 The relation's layout

One relation per session, `Entities<F, P>`, in the session's region, replacing `keyexprs`,
`subscribers`, `subscriber_bounds`, `write_filters`, `plane_bounds`, `matching`, `pending_gets` and
`get_bounds` of `SessionTables`.

**The kind column, stored as its runs (bands).** The rows of one kind lie in one contiguous run of
slots, its band. The bands follow the replay's order today (`engine::replay::ORDER`: the key
expressions, then the one table of entities, then the write filters' Interests), so the replay is one
walk of bands 0 to 7 from slot 0:

| band | kind | bound | payload column |
|---|---|---|---|
| 0 | key expression | `MAX_DECLARED_KEYEXPRS` | holders |
| 1 | subscriber | `MAX_SUBSCRIPTIONS` | `F::Subscriber`, origin |
| 2 | queryable | `MAX_QUERYABLES` | `F::Queryable`, origin, complete |
| 3 | token | `MAX_LOCAL_TOKENS` | none (`Uncalled` takes no room) |
| 4 | liveliness subscriber | `MAX_LIVELINESS_SUBSCRIPTIONS` | `F::LivelinessSubscriber`, history |
| 5 | publisher's filter | `MAX_PUBLISHERS` | filter (one column for bands 5 to 7) |
| 6 | querier's filter | `MAX_QUERIERS` | filter |
| 7 | a key listener's filter | `MAX_MATCHING_LISTENERS` | filter |
| 8 | query get | `MAX_PENDING_QUERIES` | get (one column for bands 8 and 9) |
| 9 | liveliness get (`GetKind::Snapshot`) | `TableRows::pending_snapshots` | get |
| 10 | matching listener | `MAX_MATCHING_LISTENERS` | `F::Matching`, the filter's handle, last verdict |

Each bound is the one the kind has today (`caps`, lowered by the open's `TableRows`).

A kind the build does not keep has the bound 0, a constant: its band has no slot, and every walk and
admission of it folds away (the work `Presence` does today, with no type per table).

**The band directory** is the kind column's run table, one entry per kind: the band's first slot and
bound (constants in the region form, the open's lowered counts with `config-limits`), its free list's
head, its high-water mark (the slots past it never held a row) and the rows it holds. A row's kind is
the band its slot falls in; no row stores a kind byte. Zero bytes are the empty relation: no free slot,
nothing held, every band's high-water at its first slot (D5's `ZeroEmpty`).

**The columns.** A column has one stride and covers one contiguous run of bands, as long as their
bounds' sum; a row is at its slot less the run's first slot in each column it has. The band order is
chosen so that every column's bands are contiguous:

| column | bands | what |
|---|---|---|
| `meta` | 0 to 10 | today's `slot_map::Meta`: the generation, the free link or the pins, the state |
| `id` | 0 to 9 | the key expression id, the entity id or the request id, by band |
| `key` | 0 to 9 | the key in the key arena with the declarations it holds (`EntityKey`); a get's gate key |
| `links` | 1 to 7 | `RowLinks` |
| `loan` | 1 to 7 | the ABI's key loan words (`KeyLoan`) |
| payload | its kind's bands | the rest of the kind's row; two kinds of one payload type share one column |

What a row of a kind holds is what today's row holds; the columns move fields between structs, not
facts. The match memo (`MatchMemo`) is over the subscriber band's places as it is over the one
table's today.

**The free list** is today's: a link in `meta` per free slot, now with one head per band, so a kind's
admission takes a slot of its own band in O(1) and a kind at its bound is refused by its band's count,
not by a walk. A freed slot goes back to its band's list; the generation moves as today.

### 2.3 Operations

Each is one body of no row type, the band a value; the typed shell around it does what only the type
can (the cast of a payload place to `K::Payload`, a value's move in or out), as section 2 of
`docs/design/u1-table-core.md` states the rule.

| operation | what it does | replaces |
|---|---|---|
| `insert(..)` | the declaration, whole (below) | `declare_entity_on`'s per-kind arms, `put_filter`, `begin_get`'s admission, and their inlined copies in the engine |
| `admit(band, common) -> Result<RawHandle, Full>` | inside `insert`: refuses at the band's bound, else takes a slot of the band (its free list, then its high-water), writes `meta` and the common columns | `SlotMap::insert` per table; the three counting walks; `SubscriberBounds`, `PlaneBounds`, `GetBounds` |
| `find(handle) -> Option<Place>` | the band holds the slot, the generation is the handle's, the row is live | `get` per table; `DeclaredRow::handle`'s table test; `entity_row`'s variant test |
| `find_id(band, id) -> Option<Place>` | the band's row whose `id` is `id` (a key expression by its id, a get by its request id) | `keyexpr_row_by_id`, `pending_get` |
| `retire(handle) -> Retired` | live and unpinned: freed to its band now; pinned: retired, freed by the last unpin (P11) | `remove`, `retire_at` per table; `undeclare_slot`'s per-kind reach |
| `pin` / `unpin` | today's pins, any band | the per-kind `begin_*` and `release_*` pairs |
| `next(bands, cursor) -> Option<Place>` | the next live row at or after `cursor` in a set of bands, in band order | `slots_of` and `iter` per table, the replay's walk of `ORDER`, the skip of other kinds in `pin_queryables`, `each_token`, `OwnTokens`, `OwnQueryables`, `LivelinessSubscribers` |
| `pin_fan(bands, reaches, calls)` | one pinned walk of the bands a record reaches, each row the predicate admits begun into `calls` | `pin_subscribers`, `pin_queryables` |
| `release_drained(bands, cursor)` | the next retired row whose last call ended, taken out | `release_drained_subscriber`, `release_drained_row`'s match |

**The insert, whole.** A declaration of any kind is one operation of the relation, `insert`: one
out-of-line body of no row type, which the cooperative engine calls once and whole under the session's
lock, with a second out-of-line body, `undo`, for a link's refusal. Its shape is lane D3's (D3-2,
`docs/design/d3-one-call-path.md` section 6.1 on its branch):

```rust
#[inline(never)]
fn insert(&mut self, ask: InsertAsk<'_>, payload: ErasedPayload) -> Result<Inserted, Refused>;
#[inline(never)]
fn undo(&mut self, inserted: Inserted) -> Undone;

struct InsertAsk<'a> {
    band: Band,
    key: &'a str,              // the key's text
    own_prefix: usize,         // the length of the own-prefix part
    held: Option<KeyexprHandle>, // the caller's held declaration, if it has one
    announced_on: Option<ExprId>, // a key the caller announces on: replaces the declared part
    retracts_naming_key: bool, // the retraction names the entity's own key
    links: RowLinks,
}
```

In the one body, in this order: the band's room; the own-prefix declaration declared or held (today's
`declare_keyexpr_where`, the shared-key-ids test among it), the row owning that hold from the start;
the key form (declared, own, handed) made by the insert, with `announced_on` and
`retracts_naming_key` as its only overrides; the entity id; for a filter, the filter row after the id
(zenoh-pico's order: key, id, filter), the router-peer rule read in the same lock and the filter's
write key the declaration's id with the length of the rest; then the slot, the columns and the payload.
A refusal at any point gives back every hold the operation took, inside it. `Inserted` names the row
and any declaration the insert newly made. The engine announces that declaration, then the row; on a
link's refusal it calls `undo` once, which takes both back, and answers `ExceedsCapacity`.

Why whole: D3 measured D3-2 as a step of the engine's declaration, beside an inlined L3 call. What left
the image: `OwnDeclaration::take` -339, `settle` -72, `has_router_peer` -196, `declare_filtered` -481
client and -722 api. What came in was more: `.text` +976 B client and +2,032 B api in the one form read
on both images (`declare_row` 11,690 to 15,274 B api, and an out-of-line drop of `Option<RowOrder>`
+299), +928 to +1,888 B client in the six other forms. In the +928 B form (`KeyNames`, read on the
client alone) the growth is on the call line of the lock's closure, 1,742 B against 732 B in the parent:
spills and re-packs of the step's values (the key's names, the anchor, `KeyStep`, the handle taken) and
of the filter's branches, all live across `declare_entity_on`, which is inlined into the same frame (4.1
to 4.4 KB of it). With the key step and the row one operation of the relation, those values live inside
one body that is not inlined, and `KeyStep` and `take_keyexpr` leave the cooperative engine. Rows I and
I2 of 6.2 hold it.

A row's undeclaration stays one body (`undeclare_row`); a write filter's takes its matching
listeners with it by a walk of band 10 for the filter's handle, as `undeclare_write_filter` hands back
each of its listeners today.

### 2.4 How a door reaches its row

**The C doors.** A door's object keeps one word for its row, as it keeps `DeclaredRow::to_bits` today:
the slot and the generation (`Handle::to_bits`). The table half of today's word is no longer needed,
since one relation numbers its rows once; the word's kind is the band its slot is in. A door that takes
a word of the wrong kind (a subscriber's object handed to a queryable's door) is refused by `find`'s
band test, as `DeclaredRow::handle` refuses it by the table code today. A door that finds its row
from the key loan's address (`entity_of_key_loan`, `filter_of_key_loan`) reads the slot off the loan
column's base and stride (`handle_over`), now one column for both.

**The Rust API and the engine.** A row is named by `Handle<K>`, as today: the slot and generation
with a zero-sized kind marker, so a subscriber's handle does not type-check where a queryable's is
asked for (P10). `K: Kind` (sealed) states the band (`const BAND`) and the payload type
(`type Payload`), so a payload read through `Handle<K>` has its one type by construction, and
`DeclaredRow` becomes `RawHandle` (the handle with its marker erased, its kind its band).

**One test per operation (D8).** With lane D8's `bounded::slot`, an operation opens one `Places<'id>`
scope over the relation; `admit(handle)` makes `find`'s test once (band, generation, state) and hands
back `Branded<'id, K>`. Every read of a common column, and of `K`'s payload column at the place less
the band's first slot, is then made with no test: the brand proves the slot is in the band, and the
scope tested once that each column is as long as the bands it covers. A handle kept across calls (a
door's object, a pinned call, a retired row) is D8's `Place`: it proves nothing until the next
operation admits it.

## 3. Alternatives, and why each is rejected

- **One column of an enum of every kind's row.** Every slot is as large as the largest row (a filter's
  or a get's), and every walk still matches the variant. Today's `Subscribers` table is this form for
  four kinds, and pays the counting walk and the skip of section 1.4.
- **A kind byte per row, any kind in any slot.** It needs a count per kind beside the rows (or the
  walk of today) and a test of the byte in every walk of one kind. Clustering by kind keeps the same
  column as runs: the count is the band's, and a kind's walk reads its band alone.
- **A table per kind behind one trait object.** The tables and their typed code stay, and a call
  through a vtable is added.
- **Erase only the typed halves of the tables** (`docs/design/u1-table-core.md`, T3). It deletes
  copies, but keeps a table, a bound and a walk per kind. D9 deletes the tables, which T3's bodies
  then serve once.
- **The peers' declarations in the same relation.** Their key is (face, kind, the peer's id), their
  rows go with the face, and they live in the face's chain of the peers' pools (rowstore RS3; lane U1's
  face row `peer`). They already take the kind as a value (`declare::remote::DeclKind`, one body per
  step for every kind). They stay where they are.

## 4. Contracts it changes

- **A kind's bound** is its band's, the same bound it has today (`TableRows` and `caps`); only how it
  is checked changes. Rows of one kind can no longer lie in a slot another kind could have used, which
  no contract allowed: each kind's bound is its own today.
- **The replay's order** keeps what it is for: the key expressions first (an entity or an
  Interest may name one), the entities, then the write filters' Interests. Among the entities it is
  band order where today it is slot order across the four kinds; no declaration of one entity kind
  names another's.
- **A door object's word** loses its table half. The word lives in the C library's own objects and
  never crosses the ABI or the wire.
- **Memory.** Each payload column is as long as its kind's bound, and a token keeps no callback room,
  where today every row of the one table is as large as the largest of four callbacks. The acceptance
  holds that the region's tables do not grow (6, M1).

## 5. Lanes it meets, and the order

| lane | where D9 meets it | order |
|---|---|---|
| D8 (`bounded::slot`, brands) | the door's one test per operation (2.4) is D8's `Places<'id>` and `Branded<'id>` over the relation's columns; D8.3's rule that columns one place reads are of one table is what 2.2 lays out | D8.1 first. D9.1 may land on checked reads and take the brand when D8.1 lands; D8.2's scans of the entity tables are dropped where D9 removes the table (`ExtListenerRows` is not D9's) |
| D1 (one reader, one dispatch) | D1.2's arms call each kind's pin (`self.subscribers.pin`, `self.queryables.pin`); after D9.5 each arm calls `pin_fan` with its bands. D1's `Pins` holds (row handle, call kind), which is the relation's `RawHandle`, its kind its band. The slot observer's dispatch and drains (`SlotObserverOf`, 9,513 B api) are D1's to delete, not D9's | D1.2 before D9.5, so the dispatch is rewritten once; D9.1 to D9.4 do not touch the dispatch |
| D5 (the session laid out by the build) | D5.1 makes every stored count the difference from its `caps` bound: the band directory's counts follow it. D5.2 puts a table's rows inline in the region: with D9 that is one relation's columns, not five tables' | D5.1 before or with D9.1; D9.1 to D9.4 before D5.2, so D5.2 lays one relation out once. On use (`tables-on-use`), each column is taken at the first row of a band it covers (`on_use::take_rows` per column) |
| D3 (one call path) | D3-2's key step and entity row under one lock is `insert` and `undo` (2.3); D3-2 as a separate step did not dominate | `insert` lands with D9.1 for the four kinds of the one table, takes the filters at D9.2 and the gets at D9.3; D3-2's tests move onto it, and D3's removals (`OwnDeclaration::take`, `settle`, `has_router_peer`) are counted to the step that lands them |
| U1 table core (T3) | T3's untyped insert and removal bodies are what the relation's operations call | if T3 has not landed, its bodies come with D9.1 |
| U2 (doors as data) | U2's declare and get families call `declare_row`, `undeclare_row` and `get_on`, whose signatures D9 keeps | none |

## 6. Acceptance, fixed before code

Each step deletes its old path in the same commit, keeps every test, adds the tests named, and is read
on the cells below before it stays. A step that does not reach its floor is reverted or redesigned, not
kept at a smaller gain. Floors are about two thirds of the low estimate. Rulers: the size ledger's
explain under the 12-02 ruler (sessions area, and the modules of 1.1), `nm -S` for the bodies named.

### 6.1 Steps

| step | change | deletes | tests | api est. / floor | client est. / floor |
|---|---|---|---|---:|---:|
| **D9.0** | measurement only: the bytes of `session_tables.rs` and `slot_map.rs` by function and by row type (`objdump -d -l` of both images, the 12-02 ruler); `size_of` of every row type and of the planned columns, held by a test | nothing | the row sizes' test | 0 | 0 |
| **D9.1** | `insert` (2.3) for every kind of today's one table; the banded core: `slot_map::Core` over a band directory (one free head, high-water and count a band, the band a value in every body); `Entities` with `meta`, `id`, `key`, `links`, `loan`; the four kinds of today's one table of entities as bands 1 to 4 with their payload columns | `SubscriberBounds`, `subscriber_kind_has_room`'s walk; the skip of other kinds in `pin_queryables`, `each_token`; the views `OwnTokens`, `OwnQueryables`, `LivelinessSubscribers`; `DeclaredTable::listener`, `of_listener` | `a_kind_at_its_bound_is_refused_while_another_kind_admits`; `a_zeroed_relation_is_empty_and_admits_into_each_band`; `a_freed_slot_returns_to_its_own_band`; `a_pinned_row_retired_is_freed_by_its_last_unpin` (per band) | -1,500 to -2,500 / -1,000 | -400 to -800 / -250 |
| **D9.2** | write filters (bands 5 to 7, one filter column) and matching listeners (band 10, the filter's handle in its payload) | `WriteFilters`, `MatchingListeners` and their typed halves; `PlaneBounds`, `plane_has_room`'s walk; `WriteFiltersKept`, `MatchingListenersKept`; `filter_of_key_loan`'s own lookup | `a_publishers_filter_at_its_bound_leaves_room_for_a_queriers`; `undeclaring_a_filter_undeclares_its_listeners` restated on band 10 | -2,500 to -4,000 / -1,700 | -1,800 to -3,000 / -1,200 |
| **D9.3** | gets (bands 8 and 9, one get column); `get_due`, `ended_gets` and the held replies stay the relation's | `PendingGets` and its typed halves; `GetBounds`, `kind_has_room`'s walk; `PendingGetsKept` | `a_liveliness_get_at_its_bound_leaves_room_for_a_query`; `a_get_is_found_by_its_request_id` | -1,500 to -2,500 / -1,000 | 0 (no gets) |
| **D9.4** | key expressions as band 0 | `Keyexprs` and its typed halves; `keyexpr_row_at`, `keyexpr_row_by_id` as a find of their own | `a_key_expression_is_found_by_its_id`; `the_replay_walks_key_expressions_first_then_each_band_in_order` | -1,200 to -2,000 / -800 | -900 to -1,500 / -600 |
| **D9.5** | one word and one walk: `DeclaredRow` is `RawHandle`; one `begin` and one `release` for every kind; `pin_fan` for every fan; the replay one walk (after D1.2) | the table half of the door word and `DeclaredTable::of_code`; the `begin_*` and `release_*` pairs; the matches in `undeclare_row` and `release_drained_row`; `pin_subscribers`, `pin_queryables`; `slots_of` per table | `a_handle_of_one_kind_names_no_row_of_another` (a word from each band handed to every other band's door); `compile_fail`: a `Handle<Subscriber>` where a `Handle<Queryable>` is asked | -2,000 to -3,500 / -1,300 | -800 to -1,500 / -500 |
| sum | | | | -8,700 to -14,500 / -5,800 | -3,900 to -6,800 / -2,550 |

The estimates are from the readings of section 1: a table's typed halves at the average of 1.2, less
the payload's typed shell (about a third of it) for the tables a step removes; the outlined bodies of
1.3 a step removes or folds into one, less the one body that stays. D9.0 replaces each estimate with
the reading of the bytes the step's deletes hold, and the floors move with it, before D9.1 is written.

### 6.2 Guards, every step

| row | ruler | holds |
|---|---|---|
| M1 memory | `size_of` of the relation against the tables it replaces, in a test; the region's bytes in the ledger | not larger |
| M2 receive | Ir of the subscriber cells lane D8 read (eight subscribers over TCP; 4,000 B samples), one host | not higher: a fan walks its band alone |
| M3 the modules of 1.1 | explain | each only falls |
| I the insert | `nm -S` and `objdump -d -l` of both images, the gate's form | `insert` and `undo` are one body each; no line of the key step, `take_holds` or the slot's take lies inside `declare_row`, `declare_filtered` or `get_on`; `KeyStep` and `take_keyexpr` are not in the cooperative engine; `.text` and the declaration's path (`declare_row` with every body it calls) only fall against the base, in both images. An insert that reads as D3-2 did (a rise from spills across an inlined call) is not kept |
| I2 the undo | the session core's tests | `an_undo_takes_back_the_row_and_the_declaration_it_made`; `a_refused_insert_gives_back_every_hold_it_took`; `a_refused_declaration_spends_no_id_and_keeps_no_key`; `a_filter_takes_its_entity_id_after_its_key_and_before_its_row` |
| M4 features | `cargo check` and `clippy -D warnings` of `wz-session-core` with each of `query-queryable`, `liveliness-token`, `liveliness-subscriber`, `liveliness-get`, `session-matching` off, and of `wz-capi-coop` with each of `queryable`, `liveliness`, `query` off | a kind not built has a band of bound 0 and no code |

## 7. D9.0: the sessions area by mechanism, and the targets after D9

Read from the same `nm -S` files and explains as section 1 (`a770e5724a`). This is the reading of
the area as a whole that D9.0 adds; the per-row-type split of 6.1's D9.0 needs the images' line tables
(`objdump -d -l`) and is read when D9.1 starts.

### 7.1 The ledger's areas

| area | api wz B (line) | api zenoh-pico B | client wz B (line) | client zenoh-pico B |
|---|---:|---:|---:|---:|
| sessions | 244,084 | 55,128 | 60,292 | 27,508 |
| doors | 122,119 | 61,195 | 32,527 | 19,034 |
| driver | 72,963 | 26,087 | 20,656 | 16,049 |
| codec | 63,837 | 36,707 | 31,936 | 35,440 |
| transport | 39,508 | 27,246 | 20,834 | 13,951 |
| language | 33,902 | 59,485 | 9,052 | 45,028 |
| keyexpr | 11,334 | 14,439 | 9,609 | 13,490 |
| heap | 5,684 | 1,521 | 2,958 | 1,521 |

The sessions area is the crates `wz_capi_coop` and `wz_session_core` less the modules
`deploy/size_ledger.json` gives other areas (`session_actions`, `transport_tx`, `drive`,
`driver_loop`, the codec's modules, `bounded` and others). The session's actions and its transport
dispatch are therefore not here: they are the transport area's 39,508 B.

### 7.2 Why by symbol

The explain counts by line table, and names only its 30 largest modules (199,667 B of 244,084);
`engine.rs` alone is 48,116 B of every mechanism the engine has. A mechanism is read here by symbol:
each outlined body of the area with what is inlined into it, placed by its name. The ledger puts the
area at 292,573 B by symbol in the api twin and 70,767 B in the client; this note's classifier, which
places a trait impl by its type's owner, reads 295,711 B in 506 bodies and 72,749 B in 151 (1.1% and
2.8% over). By symbol counts code of other areas inlined into the area's bodies (48,489 B more than by
line in the api twin), so a mechanism's figure is what its bodies hold, not what removing it saves by
line.

### 7.3 By mechanism

| mechanism | api B | bodies | client B | bodies |
|---|---:|---:|---:|---:|
| receive dispatch and delivery | 64,140 | 176 | 8,013 | 18 |
| entity tables and declare paths | 59,728 | 113 | 23,280 | 62 |
| group | 46,841 | 35 | - | - |
| driver loops | 43,691 | 21 | 10,745 | 7 |
| open, close, region tables | 29,006 | 31 | 10,583 | 18 |
| link and face state | 21,492 | 41 | 6,128 | 17 |
| put path | 9,442 | 10 | 7,423 | 7 |
| interest answers, peers' declarations | 8,753 | 16 | 2,271 | 5 |
| scouting | 5,331 | 9 | - | - |
| replay | 3,242 | 4 | 2,645 | 4 |
| other | 4,045 | 50 | 1,661 | 13 |
| sum | 295,711 | 506 | 72,749 | 151 |

What each holds, the largest bodies (api; client):

- **Receive dispatch and delivery**: `CoopEngine::deliver`'s closure 7,762, `hand_lent_push_held`
  4,205, the slot observer's `drain_query_replies` 3,244, `dispatch_record_but_samples` 3,006 and
  `drain_declare_replies` 3,000, `DirectSink::hand_response` 2,476, `hand_request` 2,205,
  `hand_declare` 1,872, `hand_history` 2,248; client `hand_lent_push_held` 2,230, `deliver` 1,330.
- **Entity tables and declare paths** (section 1, with the engine's doors to them): `declare_row`
  11,690, `get_on` 7,039, `undeclare_row` 3,657, `declare_entity` 2,992, `hold_leg` 2,375,
  `Core::announce_row` 1,648; client `declare_row` 6,124, `SessionTables::undeclare_row` 1,559.
- **Group**: `GroupStep::step` 12,300, `Core::join_group` 8,994, `group_turn` 6,002,
  `GroupPlace::step` 5,246, `answer_asks` 2,203, `GroupPlace::build` 1,889; none in the client.
- **Driver loops**: `pump` 13,432, `drive_link` 6,328, `look` 6,270, `link_wait` 5,937,
  `pump_turn` 5,673; client `row_turn` 4,037, `pump` 2,794, `look` 1,934, `drive_link` 1,916.
- **Open, close, region tables**: `close` 5,808, `assemble` 5,025, `lend_session` 4,604,
  `LinkTexts::copied` 3,453, `PartsAt::init` 3,201; client `lend_session` 3,909, `assemble` 2,499.
- **Link and face state**: `open_links` 5,769, `place_link_session` 2,963, `Core::end_links` 1,600,
  `face_link_at` 1,125; client `place_link_session` 2,039.
- **Put path**: `put_on_faces` 5,549 (and a closure of 671), `decide_put` 1,834; client
  `put_on_links` 4,117, `decide_alone` 1,457, `send_on_links` 1,298.
- **Interest answers and peers' declarations**: `RemoteDeclTable::dispatch_record_with_local` 1,429,
  `Core::settle_faces` 888, `RemoteDeclTable::apply_undeclared` 856, `TokenAnswers::answer_record`
  814, `PeerTokens` 2,039 in four bodies.
- **Scouting**: `window_hellos` 2,869, `HelloTable::stage` 1,208.
- **Replay**: `told` 1,760, `announce_on` 972, `Retract::tell` 472.
- **Other**: no body over 460 B (zids, the endpoints' texts, reply views, compiled machines' small
  bodies).

### 7.4 The targets after D9

By api bytes, with the lane that holds each and what of it that lane's design names:

| target | api B | client B | lane | what it names |
|---|---:|---:|---|---|
| receive dispatch and delivery | 64,140 | 8,013 | D1 (one dispatch D1.2; calls by their producer D1.3) | the per-kind entries, `hand_lent_push`, the slot observer's dispatch and drains, `deliver`'s closure and its passes (D1.3 alone: api -6 to -9 KB) |
| group | 46,841 | 0 | D2 (D2-3 to D2-8) | the group's step, join and turn as the session's one transport |
| driver loops | 43,691 | 10,745 | D1 (one reader, D1.5), with U1's pump (S1) | the per-face read slot, `link_wait`'s lock, `look` and the dues gathered per pass in `pump`, `pump_turn`, `row_turn` |
| open, close, region tables | 29,006 | 10,583 | D5 (D5.2 to D5.4), U1 region | `assemble`, `lend_session`, `PartsAt::init`, `engine_of`'s second write; `close` as the region's one release |
| link and face state | 21,492 | 6,128 | U1 (face rows), D8.3 (face columns as one table) | `open_links`, `place_link_session`, `end_links`, the face table and the registry's faces |
| put path | 9,442 | 7,423 | U1 ("one put" in the session core) | `put_on_faces`, `put_on_links`, `decide_put`, `decide_alone` |
| interest answers, peers' declarations | 8,753 | 2,271 | D4 | `settle_faces`, `TokenAnswers`, `PeerTokens`, the remote declarations' dispatch |
| scouting | 5,331 | 0 | none | `window_hellos`, `HelloTable` |

In the client, after the entities (23,280 B, D9) the order is the driver loops, the open, the
dispatch and the put path, each 7 to 11 KB. The replay (3,242 B api, 2,645 B client) is D9.5's.

## 8. What this note does not claim

- The per-kind split of the inlined typed halves (10,971 B api, 5,974 B client) is an average over the
  tables until D9.0 reads it per row type.
- The engine's doors (`declare_row` 11,690 B, `get_on` 7,039 B) hold each kind's arm inline; how much
  of them the relation removes is read at each step, not claimed here. Their families are lane U2's.
- Nothing here changes what a peer is told or when: the declarations, the Interests and the replay's
  order are today's.
