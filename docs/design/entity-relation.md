# The session's declared entities as one relation keyed by (kind, id)

Status: reference, 2026-12-11.

Design D9, refused by measurement and folded back to its base, 2026-12-03 (section 9); the lane's
state against main and the verdict of every remaining step are section 10. Designed 2026-12-02,
base `origin/main` `3af2362244`. Sections 1 to 8 are the design as written then.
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
(`vendor/zenoh-pico/src/session/subscription.c` @
`_z_subscription_rc_t _z_register_subscription(_z_session_t *zn, _z_subscriber_kind_t kind`). One door declares and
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
  Column-Oriented Database Systems", SIGMOD 2006). Here the kind is one column of the relation,
  stored once per row, and a kind's count is kept beside the rows rather than read by a walk (2.2).
- Generational indices: a row named by its slot and the generation the slot was at, so a stale name
  names nothing (the slot map today, `slot_map::Handle`).
- Branded indices: a place proved in range once per scope and read with no test after
  (Yanovski, Dang, Jung and Dreyer, "GhostCell: Separating Permissions from Data in Rust", ICFP 2021;
  lane D8's branded scope, its note's 2.1, `Places<'id>`, `Branded<'id>`).
- The zero-overhead principle: a kind a build does not use costs it nothing; what it uses could not
  be written smaller by hand (Stroustrup, "Foundations of C++", ESOP 2012).

### 2.2 The relation's layout

One relation per session, `Entities<F, P>`, in the session's region, replacing `keyexprs`,
`subscribers`, `subscriber_bounds`, `write_filters`, `plane_bounds`, `matching`, `pending_gets` and
`get_bounds` of `SessionTables`.

**The kind column, a byte of each row's `meta`.** A row's kind is stored once, in its slot's
`slot_map::Meta`, in a byte the struct already had as padding (it stays 8 bytes, held by a const
assertion). Every kind's rows share one run of slots and one free list: a slot freed of one kind is
taken again for any other. The kinds, with today's bounds:

| kind | what | bound | payload |
|---|---|---|---|
| 0 | key expression | `MAX_DECLARED_KEYEXPRS` | holders |
| 1 | subscriber | `MAX_SUBSCRIPTIONS` | `F::Subscriber`, origin |
| 2 | queryable | `MAX_QUERYABLES` | `F::Queryable`, origin, complete |
| 3 | token | `MAX_LOCAL_TOKENS` | none (`Uncalled` takes no room) |
| 4 | liveliness subscriber | `MAX_LIVELINESS_SUBSCRIPTIONS` | `F::LivelinessSubscriber`, history |
| 5 | publisher's filter | `MAX_PUBLISHERS` | filter (one payload type for kinds 5 to 7) |
| 6 | querier's filter | `MAX_QUERIERS` | filter |
| 7 | a key listener's filter | `MAX_MATCHING_LISTENERS` | filter |
| 8 | query get | `MAX_PENDING_QUERIES` | get (one payload type for kinds 8 and 9) |
| 9 | liveliness get (`GetKind::Snapshot`) | `MAX_PENDING_QUERIES`, kinds 8 and 9 together | get |
| 10 | matching listener | `MAX_MATCHING_LISTENERS` | `F::Matching`, the filter's handle, last verdict |

Each bound is the one the kind has today (`caps`, lowered by the open's `TableRows`). A kind the
build does not keep has the bound 0, a constant: its admission is refused before any slot is read,
and a walk whose mask names no kept kind folds away.

**The kind directory** is a count of the rows each kind holds (`held_of`, one `u16` a kind),
beside the free list's head and the high-water mark the table has today. The untyped core keeps it
in the same body that takes or frees a slot (`slot_map::Core::take_free`, `free`), so every storage
policy (fixed, lent, region, on use, growable) has one body for it; a retired row is counted until its
last unpin frees it. A kind's bound is the directory's other column: today's, from `caps` and the
open's `TableRows`, enforced where the storage policy enforces a bound (a growable table's is
`UNBOUND`). Admission (`SlotMap::vacant_of(kind)`) reads the count against the bound, O(1), and a kind
past the table's own is refused with nothing taken. Zero bytes are the empty relation: no row held, no
free slot, every count zero (D5's `ZeroEmpty`).

**Walks by kind mask.** A walk names the kinds it reads as a `KindMask`, a bit a kind; the core's
walk (`next_in_slots`) tests a slot's kind against the mask in the pass that tests its state, so no
typed code matches a row's variant to skip it. A walk of one kind reads the slots of every kind, as
the walk of today's one table does; what it no longer has is a count by walking.

**The columns.** A column has one stride and is as long as the slots of the kinds it covers:

| column | kinds | what |
|---|---|---|
| `meta` | every kind | today's `slot_map::Meta`: the generation, the free link or the pins, the state, the kind |
| `id` | 0 to 9 | the key expression id, the entity id or the request id, by kind |
| `key` | 0 to 9 | the key in the key arena with the declarations it holds (`EntityKey`); a get's gate key |
| `links` | 1 to 7 | `RowLinks` |
| `loan` | 1 to 7 | the ABI's key loan words (`KeyLoan`) |
| payload | its kind's | the rest of the kind's row |

What a row of a kind holds is what today's row holds; the columns move fields between structs, not
facts. How a kind's payload is laid out was read at D9.2 with `size_of` (6.2, M1), the two forms
being one column of the largest payload, as today's one table is, and a dense ordinal per kind that
indexes a payload column as long as the kind's bound.

**The payload layout, as `size_of` read it.** Bytes of `Option<row>`, in the api form
(`queryable`, `liveliness`, `liveliness-get`, `query`) and the client form (default features).
Every entity row keeps a head of 120 B: the id, the `EntityKey` (56), the facts, the origin, the
flags and the `KeyLoan` (48). The callbacks are a subscriber's 56, a queryable's 88, a liveliness
subscriber's 56 and a token's 0. Today's one row holds any of them as a `Listener` of 88 B (api) or
56 B (client), so it is 208 or 176 B. A write filter's row is 168 B, a matching listener's 56 B, a
slot's `Meta` 8 B. Over the D9.2 scope (entities, filters, matching listeners), rows and meta at the
default limits (216 entity slots in the api form, 100 in the client form):

| layout | api | client |
|---|---:|---:|
| today's tables | 70,912 | 42,656 |
| one column of the largest row over every slot | 78,624 (+7,712) | 45,632 (+2,976) |
| a meta column over every slot, a payload column a kind as long as its bound | 66,752 (-4,160) | 42,656 (equal) |

The first form fails M1 and is not taken; the second is the layout. The -4,160 B is all in kinds 1
to 4: the queryable's 88 B callback no longer sizes the other kinds' rows. A row's place in its
kind's column is its ordinal, kept in its slot's `Meta.next` while the slot holds a row, so it costs
a slot no byte. A place is an `Option<row>` whose `None`, a free place, fills the row's niche, so a
column is its rows alone and needs no unsafe; the tests
`each_kinds_column_keeps_its_rows_at_their_own_size` and `a_place_is_as_large_as_its_row` hold
it. A kind's free place is the first `None` of its column, found by a walk of that column. Kinds 5
to 7 share one filter column. Each row keeps its head (the id, key, links and loan columns of the
table above) in its kind's column, beside its payload: a row's fields lie in one line, read
together.

### 2.3 Operations

Each is one body of no row type, the kind a value; the typed shell around it does what only the type
can (the cast of a payload place to `K::Payload`, a value's move in or out), as section 2 of
`docs/design/session-table-core.md` states the rule.

| operation | what it does | replaces |
|---|---|---|
| `insert(..)` | the declaration, whole (below) | `declare_entity_on`'s per-kind arms, `put_filter`, `begin_get`'s admission, and their inlined copies in the engine |
| `admit(kind, common) -> Result<RawHandle, Full>` | inside `insert`: refuses at the kind's bound by its count, else takes a slot (the one free list, then the high-water), writes `meta` with the kind and the common columns | `SlotMap::insert` per table; the three counting walks; `SubscriberBounds`, `PlaneBounds`, `GetBounds` |
| `find(handle) -> Option<Place>` | the slot's kind is the one asked, the generation is the handle's, the row is live | `get` per table; `DeclaredRow::handle`'s table test; `entity_row`'s variant test |
| `find_id(kind, id) -> Option<Place>` | the kind's row whose `id` is `id` (a key expression by its id, a get by its request id) | `keyexpr_row_by_id`, `pending_get` |
| `retire(handle) -> Retired` | live and unpinned: freed to the free list now; pinned: retired, freed by the last unpin (P11) | `remove`, `retire_at` per table; `undeclare_slot`'s per-kind reach |
| `pin` / `unpin` | today's pins, any kind | the per-kind `begin_*` and `release_*` pairs |
| `next(kinds, cursor) -> Option<Place>` | the next live row at or after `cursor` of a kind in the mask, in slot order | `slots_of` and `iter` per table, the replay's walk of `ORDER`, the skip of other kinds in `pin_queryables`, `each_token`, `OwnTokens`, `OwnQueryables`, `LivelinessSubscribers` |
| `pin_fan(kinds, reaches, calls)` | one pinned walk of the kinds a record reaches, each row the predicate admits begun into `calls` | `pin_subscribers`, `pin_queryables` |
| `release_drained(kinds, cursor)` | the next retired row whose last call ended, taken out | `release_drained_subscriber`, `release_drained_row`'s match |

**The insert, whole.** A declaration of any kind is one operation of the relation, `insert`: one
out-of-line body of no row type, which the cooperative engine calls once and whole under the session's
lock; a link's refusal takes the entity back by its undeclaration (`undeclare_row`), the one walk
that takes a row and its holds back, read at D9.2 to replace a second body (`undo`, +1,779 B api at
D9.1). Its shape is lane D3's (D3-2,
`docs/design/one-call-path.md` section 6.1 on its branch):

```rust
#[inline(never)]
fn insert(&mut self, ask: InsertAsk<'_>, entity: EntityAsk<'_, F>, usable: &dyn Fn(ExprId) -> bool)
    -> Result<Inserted, InsertRefused<TakenRow<F>>>;

struct InsertAsk<'a> {
    key: &'a str,                        // the key's text
    own: OwnKey,                         // None, Declare { len }, Held { declaration, len, handed }
    announced_on: Option<KeyexprRef>,    // a declaration the caller announces on
    retraction: RetractionAsk,           // ById, OwnKey, Named(key): read by the kind's rule
    links: RowLinks,
}
```

The kind is the entity's (`EntityAsk`), and its rule reads the retraction asked: a token named by a
key retracts as it was announced, a liveliness subscriber by its id alone. In the one body, in this
order: the own-prefix declaration declared or held (today's `declare_keyexpr_where`, the
shared-key-ids test the caller's `usable`), the row owning that hold from the start; the key form
(declared, own, handed) made by the insert, with `announced_on` and the retraction as its only
overrides; the kind's room; the entity id; for a filter, the filter row after the id
(zenoh-pico's order: key, id, filter), the router-peer rule read in the same lock and the filter's
write key the declaration's id with the length of the rest; then the slot, the columns and the payload.
A refusal at any point gives back every hold the operation took, inside it. `Inserted` names the row
and any declaration the insert newly made. The engine announces that declaration, then the row; on a
link's refusal it undeclares the row once, which lets go of the declaration made with it (the links
that took that one took it back), retracts any other declaration the row held last, and answers
`ExceedsCapacity`.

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
listeners with it by a walk of kind 10 for the filter's handle, as `undeclare_write_filter` hands back
each of its listeners today.

### 2.4 How a door reaches its row

**The C doors.** A door's object keeps one word for its row, as it keeps `DeclaredRow::to_bits` today:
the slot and the generation (`Handle::to_bits`). The table half of today's word is no longer needed,
since one relation numbers its rows once; the word's kind is the kind byte of its slot. A door that takes
a word of the wrong kind (a subscriber's object handed to a queryable's door) is refused by `find`'s
kind test, as `DeclaredRow::handle` refuses it by the table code today. A door that finds its row
from the key loan's address (`entity_of_key_loan`, `filter_of_key_loan`) reads the slot off the loan
column's base and stride (`handle_over`), now one column for both.

**The Rust API and the engine.** A row is named by `Handle<K>`, as today: the slot and generation
with a zero-sized kind marker, so a subscriber's handle does not type-check where a queryable's is
asked for (P10). `K: Kind` (sealed) states the kind (`const KIND`) and the payload type
(`type Payload`), so a payload read through `Handle<K>` has its one type by construction, and
`DeclaredRow` becomes `RawHandle` (the handle with its marker erased, its kind its slot's byte).

**One test per operation (D8).** With lane D8's branded scope, an operation opens one `Places<'id>`
scope over the relation; `admit(handle)` makes `find`'s test once (kind, generation, state) and hands
back `Branded<'id, K>`. Every read of a common column, and of `K`'s payload column at the row's place in
it (2.2), is then made with no test: the brand proves the slot holds a live row of `K`, and the
scope tested once that each column is as long as the slots it covers. A handle kept across calls (a
door's object, a pinned call, a retired row) is D8's `Place`: it proves nothing until the next
operation admits it.

## 3. Alternatives, and why each is rejected

- **One column of an enum of every kind's row.** Every slot is as large as the largest row (a filter's
  or a get's), and every walk still matches the variant. Today's `Subscribers` table is this form for
  four kinds, and pays the counting walk and the skip of section 1.4.
- **The kind column as its runs: a fixed range of slots a kind (bands).** A kind's walk would read its
  band alone and its kind would need no byte. But a fixed range is a second layout beside the free list
  every storage policy shares: a growable table and a bound of `UNBOUND` have no fixed range, so the
  core would keep two code paths, one per layout, and a slot a kind freed could not serve another. The
  kind byte (2.2) is one body for every storage policy; the count a kind keeps beside the rows replaces
  the walk that counted, and the byte's test lies in the pass that already tests the slot's state.
- **A table per kind behind one trait object.** The tables and their typed code stay, and a call
  through a vtable is added.
- **Erase only the typed halves of the tables** (`docs/design/session-table-core.md`, T3). It deletes
  copies, but keeps a table, a bound and a walk per kind. D9 deletes the tables, which T3's bodies
  then serve once.
- **The peers' declarations in the same relation.** Their key is (face, kind, the peer's id), their
  rows go with the face, and they live in the face's chain of the peers' pools (rowstore RS3; lane U1's
  face row `peer`). They already take the kind as a value (`declare::remote::DeclKind`, one body per
  step for every kind). They stay where they are.

## 4. Contracts it changes

- **A kind's bound** is the same bound it has today (`TableRows` and `caps`); only how it is checked
  changes, from a walk that counts to the kind's count. The rows of every kind share the slots as they
  do today, so the table's own bound still holds them all.
- **The replay's order** keeps what it is for: the key expressions first (an entity or an
  Interest may name one), the entities, then the write filters' Interests. Among the entities it is
  slot order across the kinds, as today; no declaration of one entity kind names another's.
- **A door object's word** loses its table half. The word lives in the C library's own objects and
  never crosses the ABI or the wire.
- **Memory.** The kind byte takes padding `Meta` had, and the counts are a `u16` a kind. How each
  kind's payload is laid out (one column of the largest, or a column a kind indexed by a dense ordinal)
  is chosen at D9.2 by `size_of`; the acceptance holds that the region's tables do not grow (6, M1).

## 5. Lanes it meets, and the order

| lane | where D9 meets it | order |
|---|---|---|
| D8 (the branded scope) | the door's one test per operation (2.4) is D8's `Places<'id>` and `Branded<'id>` over the relation's columns; D8.3's rule that columns one place reads are of one table is what 2.2 lays out | D8.1 first. D9.1 may land on checked reads and take the brand when D8.1 lands; D8.2's scans of the entity tables are dropped where D9 removes the table (`ExtListenerRows` is not D9's) |
| D1 (one reader, one dispatch) | D1.2's arms call each kind's pin (`self.subscribers.pin`, `self.queryables.pin`); after D9.5 each arm calls `pin_fan` with its kinds. D1's `Pins` holds (row handle, call kind), which is the relation's `RawHandle`, its kind its slot's byte. The slot observer's dispatch and drains (`SlotObserverOf`, 9,513 B api) are D1's to delete, not D9's | D1.2 before D9.5, so the dispatch is rewritten once; D9.1 to D9.4 do not touch the dispatch |
| D5 (the session laid out by the build) | D5.1 makes every stored count the difference from its `caps` bound: the kind directory's counts follow it. D5.2 puts a table's rows inline in the region: with D9 that is one relation's columns, not five tables' | D5.1 before or with D9.1; D9.1 to D9.4 before D5.2, so D5.2 lays one relation out once. On use (`tables-on-use`), each column is taken at the first row of a kind it covers (`on_use::take_rows` per column) |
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
| **D9.1** | `insert` and `undo` (2.3) for every kind of today's one table, called whole by the cooperative engine (`SessionEngine::declare_entity`, `declare_row`); the kind byte in `slot_map::Meta`, the kind directory's counts kept by `slot_map::Core` (`take_free`, `free`, the last unpin) for every storage policy, admission by `SlotMap::vacant_of(kind)`, walks by `KindMask`; the bounds stay `SubscriberBounds`, the kind directory's bound column | `subscriber_kind_has_room`'s counting walk; the matches of a row's variant in `pin_queryables`, `pin_subscribers`, `fan_reaches`, `each_token`, `entity_row` and the views `OwnTokens`, `OwnQueryables`, `LivelinessSubscribers` (each now a walk by its mask); the engine's per-kind retraction mapping and its two calls for a key and an entity | `keeps_the_kinds_contract` on each storage policy (`a_fixed_table_keeps_the_kinds_contract` and its lent, region, on-use and growable twins); `a_table_of_one_kind_counts_none_and_refuses_another_kind`; `a_kind_at_its_bound_is_refused_while_another_kind_admits`; `a_pinned_row_retired_is_freed_by_its_last_unpin`; `an_insert_reads_the_retraction_by_its_kinds_rule`; the undo's of I2 | -1,500 to -2,500 / -1,000 | -400 to -800 / -250 |
| **D9.2** | write filters (kinds 5 to 7, one filter payload) and matching listeners (kind 10, the filter's handle in its payload); the payload layout read by `size_of` (2.2): a column a kind, kinds 1 to 4 in their own commit first (api -4,160 B, client equal in rows and meta); the filters' declaration through `insert` | `WriteFilters`, `MatchingListeners` and their typed halves; `PlaneBounds`, `plane_has_room`'s walk; `WriteFiltersKept`, `MatchingListenersKept`; `filter_of_key_loan`'s own lookup | `a_publishers_filter_at_its_bound_leaves_room_for_a_queriers`; `undeclaring_a_filter_undeclares_its_listeners` restated on kind 10; `each_kinds_column_keeps_its_rows_at_their_own_size` | -2,500 to -4,000 / -1,700 | -1,800 to -3,000 / -1,200 |
| **D9.3** | gets (kinds 8 and 9, one get payload); `get_due`, `ended_gets` and the held replies stay the relation's | `PendingGets` and its typed halves; `GetBounds`, `kind_has_room`'s walk; `PendingGetsKept` | `a_liveliness_get_at_its_bound_leaves_room_for_a_query`; `a_get_is_found_by_its_request_id` | -1,500 to -2,500 / -1,000 | 0 (no gets) |
| **D9.4** | key expressions as kind 0 | `Keyexprs` and its typed halves; `keyexpr_row_at`, `keyexpr_row_by_id` as a find of their own | `a_key_expression_is_found_by_its_id`; `the_replay_walks_key_expressions_first_then_the_entities` | -1,200 to -2,000 / -800 | -900 to -1,500 / -600 |
| **D9.5** | one word and one walk: `DeclaredRow` is `RawHandle`; one `begin` and one `release` for every kind; `pin_fan` for every fan; the replay one walk (after D1.2) | the table half of the door word and `DeclaredTable::of_code`; the `begin_*` and `release_*` pairs; the matches in `undeclare_row` and `release_drained_row`; `pin_subscribers`, `pin_queryables`; `slots_of` per table | `a_handle_of_one_kind_names_no_row_of_another` (a word of each kind handed to every other kind's door); `compile_fail`: a `Handle<Subscriber>` where a `Handle<Queryable>` is asked | -2,000 to -3,500 / -1,300 | -800 to -1,500 / -500 |
| sum | | | | -8,700 to -14,500 / -5,800 | -3,900 to -6,800 / -2,550 |

The estimates are from the readings of section 1: a table's typed halves at the average of 1.2, less
the payload's typed shell (about a third of it) for the tables a step removes; the outlined bodies of
1.3 a step removes or folds into one, less the one body that stays. D9.0 replaces each estimate with
the reading of the bytes the step's deletes hold, and the floors move with it, before D9.1 is written.

### 6.2 Guards, every step

| row | ruler | holds |
|---|---|---|
| M1 memory | `size_of` of the relation against the tables it replaces, in a test; the region's bytes in the ledger | not larger; read at D9.2 as -4,160 B (api) and equal (client), 2.2 |
| M2 receive | Ir of the subscriber cells lane D8 read (eight subscribers over TCP; 4,000 B samples), one host | not higher: a fan walks by its mask, with no match of a row's variant |
| M3 the modules of 1.1 | explain | each only falls |
| I the insert | `nm -S` and `objdump -d -l` of both images, the gate's form | `insert` and `undo` are one body each; no line of the key step, `take_holds` or the slot's take lies inside `declare_row`, `declare_filtered` or `get_on`; `KeyStep` and `take_keyexpr` are not in the cooperative engine; `.text` and the declaration's path (`declare_row` with every body it calls) only fall against the base, in both images. An insert that reads as D3-2 did (a rise from spills across an inlined call) is not kept |
| I2 the undo | the session core's tests | `an_undo_takes_back_the_row_and_the_declaration_it_made` (the undo is `undeclare_row` from D9.2); `a_refused_insert_gives_back_every_hold_it_took`; `a_refused_declaration_spends_no_id_and_keeps_no_key`; `a_filter_takes_its_entity_id_after_its_key_and_before_its_row` (at D9.2, when a filter's declaration goes through `insert`) |
| M4 features | `cargo check` and `clippy -D warnings` of `wz-session-core` with each of `query-queryable`, `liveliness-token`, `liveliness-subscriber`, `liveliness-get`, `session-matching` off, and of `wz-capi-coop` with each of `queryable`, `liveliness`, `query` off | a kind not built has the bound 0 and no code |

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

## 9. Re-read at the tip, before D9.3

Read 2026-12-03 from built images, not from the estimates of 6.1. Ruler: the sum of `nm -S` sizes of
the `t`, `T`, `w`, `W` symbols of `libwz_capi_pico.so`, profile `capi-nostd` with line tables,
one host; client = `os-host, link-udp, single-thread`; api = the ledger's api set. The base is the
merge D9 starts from (8144b77036); the tip is d8b95485ce, whose tree is e6ccdbf87e's. At 5beb7275ca
this ruler reads client +5,389, the size ledger's figure (its §7.2), and api +4,512 against its
+4,545.

### 9.1 Where D9 stands

| image | base | tip | tip - base |
|---|---:|---:|---:|
| client | 189,367 | 193,986 | +4,619 |
| api | 596,614 | 601,083 | +4,469 |

| commit | client | client - base |
|---|---:|---:|
| ee8ddb224d (the kind byte, `insert` and `undo` whole) | 194,147 | +4,780 |
| a23b7e7374 (a column a kind) | 200,546 | +11,179 |
| c8ee3ad9a7 | 194,681 | +5,314 |
| 5beb7275ca | 194,756 | +5,389 |
| 00a2b28971, e6ccdbf87e | 193,986 | +4,619 |

The rise is D9.1's `insert`. Its first commit moved the declaration out of the engine's
`declare_row` (client 6,124 to 1,564 B) into `SessionTables::insert` (6,690 B) and `undo`
(1,160 B). At the tip, client: `insert` 4,467, `undeclare_entity` 1,841, `EntityAdmission::admit`
1,690, `declare_keyexpr_where` 997, `declare_listener` 986 B are new, against `declare_row`
-4,232, the table's `undeclare_row` -1,559, `undeclare_slot` -516, `admit_listener` -432 B.
Api: `insert` 5,536, `declare_listener` 3,106, `admit` 1,693, `undeclare_entity` 1,509,
`declare_keyexpr_where` 999, `Entities::take_at` 994 B new, against `declare_row` -6,520, the
one table's typed halves -1,242 and -581, `admit_listener` -728, `undeclare_slot` -516 B. Guard I of
6.2 (the declaration's path only falls) does not hold at the tip. The -1,242 and -581 B carry
`key_arena::KeyRef` in their names, which is most likely why the size ledger files a keyexpr fall
under D9; no key's code fell.

### 9.2 The remaining steps, read at the tip

Typed slot code is the bytes whose innermost inlined frame is in `slot_map.rs`, `kinds.rs` or
`erased.rs` (`objdump -d -l --inlines`), filed under the nearest `session_tables.rs` frame that
calls it. All of it at the tip: client 5,235, api 8,649 B (base 4,353 and 7,733 B); of that, client
2,163 and api 3,056 B are the shared bodies (`find`, `free`, `take_of`, ...) that every kind keeps.
The ceiling of a step is the typed slot code under its callers and the out-of-line bodies it deletes,
as if what replaces them cost nothing.

| step | what it deletes, read at the tip | client ceiling | api ceiling | read |
|---|---|---:|---:|---|
| D9.2 | typed slot code under the filters' and listeners' callers (948 client, 1,091 api) | -948 | -1,091 | built: client +60, api +1,111 (0deef08c7f), reverted by d8b95485ce |
| D9.3 | typed slot code under the gets' callers (0, 872, of it `kind_has_room`'s count 117); `PendingGetRow`'s drop (0, 147) | 0 | -1,019 | not built |
| D9.4 | typed slot code under the keys' callers (551, 616); `keyexpr_row_at` 159, `keyexpr_row_by_id` 161/163, `release_keyexpr` 175, drop and write 28 | -1,074 | -1,141 | not built |
| D9.5 | `pin_subscribers` (784, 1,064), `pin_queryables` (0, 1,137), `undeclare_row` (900, 3,221) and its closure (0, 124); one `pin_fan` stays | -900 | -4,409 | not built; after D1.2 |

D9.2 shows what a ceiling is worth here. The filters' and listeners' tables were `SlotMap`s over
`RawSlots` already: their take, find and remove were one body each, shared with every table. What the
step deleted was the 948 B of typed slot code; what it added (the relation's walks of a kind, the room
check of a kind, the views over the relation, `take_slot` out of line for its second caller) cost
1,008 B client and 2,202 B api. `PendingGets` and `Keyexprs` are `SlotMap`s over `RawSlots` too
(`session_tables.rs`, `type PendingGets`, `type Keyexprs`), so D9.3 and D9.4 delete the same kind of
bytes and add the same kind of code.

### 9.3 D9 complete, against the base

| reading | client | api |
|---|---:|---:|
| now | +4,619 | +4,469 |
| every remaining ceiling reached (D9.2 at its build) | +2,645 | -2,100 |
| D9.3, D9.4 as D9.2 read (no gain); D9.5 at 6.1's low estimate | +3,819 | +2,469 |
| D9.3, D9.4 as D9.2 read; D9.5 at 6.1's high estimate | +3,119 | +969 |

D9 complete does not come below the base in the client by any reading, the ceilings included. In api
it does only at the ceilings, which need D9.3 to D9.5 to delete their bytes at no cost; D9.2's build
shows they cost more than they delete. In the size ledger's job reading D9's rise is in collections
and session, so those jobs stay above the base.

### 9.4 The fold

Return the session tables and the engine's declaration to the base, and keep what stands without the
relation:

- this note, with its measurements (sections 1, 7 and 9);
- the declaration's contract, restated on the base's declaration path:
  `a_refused_declaration_spends_no_id_and_keeps_no_key`, `a_refused_insert_gives_back_every_hold_it_took`,
  `a_kind_at_its_bound_is_refused_while_another_kind_admits`;
- the facts of an entity retracted by its id (b9e340d66f): `an_entity_retracted_by_its_id_hands_its_facts_past_its_row`
  and `a_queryable_retracted_by_its_id_while_its_callback_runs_hands_its_key_past_the_row`, restated on the base. If
  either fails at the base, the base's path is fixed for it in its own commit and read on its own.

The rest of D9's tests are the relation's own (the kinds' and columns' contracts on each storage
policy, the erased reads, `a_kind_the_tables_keep_none_of_reaches_no_column`) and go with it. Expected
after the fold: the base, client -4,619 and api -4,469 against the tip, plus whatever the restated
tests need, read when they are written.

## 10. After the fold, against main

Read 2026-12-04, after the lane took main at `2ce0c67a4d` (`e15afda459`). Nothing in this section was
built by the lane; the image figures are section 9's, on the ruler named there.

### 10.1 What the lane carries against main

| path | what | in an image |
|---|---|---|
| `crates/wz-session-core/src/session_tables/tests.rs` | the three tests of the declaration's contract of 9.4, on main's declaration path | no, `#[cfg(test)]` |
| this note, `docs/design/rust-only-residue.md` | design notes | no |
| `scripts/lib/rust_residue_census.py`, its selftest leg in `scripts/run-ci.sh` | lane D8's census of a library's Rust-only residue | no |

The crates' code is main's: the client and api images are main's, a difference of 0 B in each, which
the main session reads once on the merged lane. The facts of an entity retracted by its id (9.4) reached
main by their own path, with the form its key was named by on the wire; the merge took main's.

### 10.2 Every step, by its bytes

Client and api bytes against the base of section 9; a step's "deletes" is its ceiling from 9.2, "adds"
what its build added, or, for a step not built, what D9.2's build added for the same kind of code.

| step | built | deletes client / api | adds client / api | net client / api | verdict |
|---|---|---:|---:|---:|---|
| D9.1 the kind byte, `insert`, `undo` | ee8ddb224d to e6ccdbf87e | 6,739 / 9,587 (the bodies 9.1 names) | 9,981 / 13,837 (the bodies 9.1 names) | +4,619 / +4,469 at the tip | refused: both images rise; folded |
| D9.2 a column a kind, kinds 1 to 4 | a23b7e7374 | - | - | +6,399 client over D9.1 | refused: the code rose though the rows' memory fell (M1, api -4,160 B); client back to +5,314 at c8ee3ad9a7 |
| D9.2 filters and listeners | 0deef08c7f | 948 / 1,091 | 1,008 / 2,202 | +60 / +1,111 | refused; reverted by d8b95485ce |
| D9.3 gets | no | 0 / 1,019 | (1,008 / 2,202) | 0 at best / +1,183 | refused on D9.2's reading |
| D9.4 key expressions | no | 1,074 / 1,141 | (1,008 / 2,202) | -66 / +1,061 | refused on D9.2's reading |
| D9.5 one word, one fan | no; its deletes are lane D3-2's, without the relation (`one-call-path.md` 11.6) | 900 / 4,409 | not read | at best -900 / -4,409 | the relation's form stands on D9.1, which is refused |
| D9 complete, every ceiling reached | - | - | - | +2,645 / -2,100 (9.3) | refused: the client rises at every reading |

The D9.1 row's deletes and adds sum the bodies 9.1 names; the rest of its net is in bodies 9.1 does not
name, and the net is the reading, which is what binds. D9.3 and D9.4 were not built because their
tables are `SlotMap`s over `RawSlots` as the filters' were (9.2): their
take, find and removal are already one body each, so a step removes the typed shell at the callers and
adds the relation's walk of a kind, its room check of a kind and its views, which D9.2's build read at
1,008 B client and 2,202 B api, more than either ceiling.

### 10.3 Why the relation does not pay here

The relation trades per-kind tables for a kind read per row. The tables it replaces already share their
untyped core (`slot_map::Core`, `RawSlots`, one take, find and removal for every table) and one
declaration and one undeclaration body (`declare_entity`, `undeclare_row`). What a step can remove is
therefore the typed shell inlined at each caller, 948 B client and 1,091 B api for the filters and
listeners (9.2), and what it must add, a walk of a kind, a room check of a kind and the views over the
relation, read more than that at D9.2. 6.1's estimates (-3,900 to -6,800 B client) were averages over
the tables of 1.2; the readings of 9.1 and 9.2 replace them, and they do not come below the base.

### 10.4 What stays open, and whose it is

- The per-kind `begin_*` and `release_*` pairs, `pin_subscribers` and `pin_queryables` (D9.5's
  deletes; the two pins alone are client 784 and api 2,201 B) can become one fan over main's one table of
  entities without the relation, its kind the variant it holds today. D1.2 landed (`8f001280bc`)
  without them; lane D3-2 takes them over main's `slot_map::Core` (`one-call-path.md` 11.6), and
  D9 does not.
- The rows' memory: a payload column a kind read api -4,160 B and client equal (2.2). It stands on the
  kind byte and the kind directory of D9.1, and is not taken without them.
- A step of this note comes back only with a reading of its build in which neither image rises against
  the base it is built on.

### 10.5 Read on main `66025eb6bf` (lane sz-dleft-1210, 2026-12-10)

Read by the source at that commit, not by a build. 10.4's first item is in by another path: the
one pin over the entity table (`wz_session_core::session_tables::PinReach`, a fan, a query or a
verdict), through which the cooperative engine pins and calls every kind (`pin_and_call`,
`call_pinned`; `54ff885f90`, `17abee41fc`); `pin_queryables` is gone and `pin_subscribers` is
that pin's fan arm. 10.4's second item stands on D9.1, which 10.2 refused. Every other step of the
relation was refused by its reading (10.2) or not built for the same reason.

So D9 leaves no step that a reading has not refused. Its row in the size register is withdrawn with
this as its reason; the cells it named are reached by the steps that hold their bodies (the
declarations' rem-P4 and S2, the gets' G1b to G3, the matching's D4-left). A step of this note
comes back only as 10.4's last item says.
