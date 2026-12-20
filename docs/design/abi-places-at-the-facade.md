# 6a: the ABI's places as the façade's own tables (design)

Status: design, fixed before code. Nothing below is built yet. Read on `aeb1524596` (main
`38ed7c45b7` with the router's local face on top). The code of 6a lands after the m2b2 lane
(section 7), on its tip.

## 1. What 6a is

`docs/c-abi-architecture.md` section 5 step 6 sends each fact the cooperative engine holds to the
layer that owns it, and puts "the places of the ABI's handle and objects" in L4. Step 6a, the
region, states the form: the arena's plan is the sum of each layer's rows (`TransportRows` for L2,
`SessionRows` for L3, `PlaceRows` for L4), L0 adds them up, reserves the region and opens one
`TableLender` over it, and each layer lends its own tables from it. Section 4 adds the lock: "one
session lock at the façade (as zenoh-pico's session mutex); rows are plain data".

The fact register (`deploy/fact_owners.json`) files seven rows under step 6a:

| module | fact | sites | step of this note |
|---|---|---|---|
| `wz-capi-coop::arena` | abi-places | `HeldPlaces.entities`, `EntityPlaces.cells`, `EntityPlaces.kinds`, `PlaceTables.handle`, `PlaceTables.abi_value`, `PlaceTables.lookup` | 6a-1, all six paid there (section 3.5) |
| `wz-capi-coop::arena` | link-records | `TransportTables.cells` | 6a-2, paid there (section 5) |
| `wz-runtime-coop::link_region` | link-records | `RxBytes::Pool.pool` | 6a-2, paid there |
| `wz-runtime-coop::link_storage` | link-records | `LinkTables.rx`, `LinkTables.tx` | 6a-2, paid there |
| `wz-capi-coop::engine::open::region` | link-session | `FormBeside.cells` | 6a-2, paid there |
| `wz-capi-coop::engine::open::region` | replay | `StateTables.cache` | 6a-1d, paid there (section 3.6) |
| `wz-capi-coop::region` | keys | `StateRegion.keys` | 6a-3 |

This note designs 6a-1 in full and fixes the frame 6a-2 and 6a-3 follow. The coordinator's
rulings on its three questions (2026-12-09) are in section 9 and written through the note. 6a-2
follows 6b's steps, all of which are built (`docs/c-abi-migration/arch-l0-driver.md`).

## 2. What stands today

The ABI states its places as a value the engine's plan reads
(`crates/wz-capi-coop/src/arena.rs` @ `pub struct HeldPlaces {`): a layout for its handle of the
session, one for each kind of entity whose object it keeps in a place of the session's
(`entities`, indexed by the port's `EntityKind`), one for the one value of its own the engine
keeps for the session's life (`abi_value`), and, with `lookup-walk`, one for the sockets a dial
walk looks its node up by (`lookup`). The pico ABI builds it as a constant
(`crates/wz-capi-pico/src/object_slot.rs` @ `pub(crate) const fn held_places(handle: core::alloc::Layout)`);
the C ABI over the cooperative engine passes `HeldPlaces::NONE`
(`crates/wz-capi-c/src/session/coop_engine.rs` @ `&wz_capi_coop::arena::HeldPlaces::NONE,`).

The plan turns it into rows (`PlaceRows`: `handle_bytes`, `entity_bytes` by kind, `held`,
`abi_value_bytes`, `lookup_bytes`), lays one record and one table of places for each, and the open
lends them into `PlaceTables` (`arena.rs` @ `pub(crate) fn lent_from(&self, lend: &mut TableLender<'_>, rows: EntityRows) -> PlaceTables {`).
The engine then holds each part:

| part | held by the engine as | reached by the ABI through |
|---|---|---|
| the handle's place | `handle_place` of the session and of its drive (`engine.rs` @ `handle_place: Option<HandlePlace>,`) | `CoopDrive::handle_place` |
| the ABI's one value | `abi_value: AbiValue`, its drop run after the session's state (`engine.rs` @ `struct AbiValue {`) | the port's `SessionApi::keep_abi_value` |
| the entities' places | `places: EntityPlaces` in the session's state (`engine.rs` @ `places: EntityPlaces,`), two forms: tables of the arena, or one allocation per place where the tables take their memory on use (`arena.rs` @ `pub(crate) struct EntityPlaces {`) | the port's `PlaceLender` (`crates/wz-capi-port/src/entity_place.rs` @ `pub trait PlaceLender {`), as `&dyn PlaceLender` or by name, each call under the session's lock (`engine.rs` @ `self.lock().0.engine.places.claim(kind)`) |
| the lookup's sockets | `PlaceTables.lookup`, opened by the engine's dial walk | the engine alone (`crates/wz-capi-coop/src/look_up.rs` @ `pub port: &'static LookupPort,`) |

Of the fourteen kinds the port's `EntityKind` names, two keep a place
(`entity_place.rs` @ `pub const fn keeps_place(self) -> bool {`): the advanced publisher and the
advanced subscriber, both pico's objects. The other twelve are the session's rows and need no place.

What is wrong with it, by the architecture's own rules:

1. **An L4 fact held below L4.** The places, their layouts, their counts and who holds which are
   the façade's (section 5 step 6's table), and the engine keeps them as state, claims and gives
   them back. That is the register's abi-places row.
2. **One ABI's vocabulary in the port.** `keeps_place`, `EntityPlace`, `PlaceLender` and the
   place parts of `ArenaPart` exist for two objects of one ABI; the C ABI holds none and pays the
   contract.
3. **A crossing where none is needed.** The pico ABI reaches its own places through a trait of the
   port and, where it holds the engine as an object, a vtable (`SessionApi::place_lender` answers
   `Option<&dyn PlaceLender>`); section 3 L4 wants "one call into L3 with plain data".
4. **The plan's input is a value per ABI.** `PlanFrom::Config(&'static HeldPlaces)` carries one
   ABI's places as a run-time argument of every open, though they are a constant of the ABI's
   type.

## 3. The structure

### 3.1 The ABI's places are an associated type of its callback set

The port's `EngineCallbacks` is today a blanket alias of L3's `AbiCallbacks`
(`crates/wz-capi-port/src/lib.rs` @ `pub trait EngineCallbacks:`). It becomes the one contract an
ABI states to the engine, with its places as an associated type:

```
// wz-capi-port
pub trait EngineCallbacks: AbiCallbacks<...> + Send + Sync {
    /// The tables of the ABI's own the session's region holds (L4).
    type Places: AbiPlaces;
}

/// The places an ABI keeps in a session's region: the rows it asks the plan for, and its tables
/// lent from them. The engine adds the rows, lends them and keeps the value; it reads nothing in it.
pub trait AbiPlaces: Sized {
    /// The ABI's rows, a constant of its type: each a layout, and one place for the session or
    /// one for each row the session keeps of an entity kind. The plan walks them in a const fn,
    /// so a region the build lays out as a constant holds them (a trait's methods cannot be
    /// const, its constants can).
    const ROWS: &'static [PlaceRow];
    /// The tables, lent from the region in the order of the rows, counted by the session's rows.
    fn lent_from(lend: &mut TableLender<'_>, rows: &EntityRows) -> Self;
    /// The same tables where the tables take their memory on use: counted, nothing taken.
    fn counted(rows: &EntityRows) -> Self;
}

pub struct PlaceRow { pub layout: Layout, pub per: PlacesPer }
pub enum PlacesPer { Session, RowOf(EntityKind) }

/// An ABI that keeps no place of its own: no row, no field, no code.
impl AbiPlaces for () { /* ROWS is empty */ }
```

- **Which ABI states what.** `PortCallbacks` (the tokio engine's and the Rust ABIs' set) and the
  C ABI's set take `()`. The pico ABI's `PicoCallbacks`
  (`crates/wz-capi-pico/src/callbacks.rs` @ `impl AbiCallbacks for PicoCallbacks {`) takes a type
  of its own crate holding: its handle's place, its hub value, and a table for each of its two
  kinds of object that keep one, each a table of slots of the object's own layout.
- **Why an associated type, not a parameter.** An ABI has one set of places, as it has one set of
  callbacks: one implementation per implementing type is the case for an associated type ("The
  Rust Programming Language", chapter 20, "Specifying placeholder types in trait definitions with
  associated types"). A fourth parameter of `Session<L, C, Abi>` would be named at every site
  that names the engine and could disagree with the callback set it belongs to.
- **Why on the port's trait, not L3's.** `AbiCallbacks` is L3's (`wz_session_core::callbacks`), and
  L3 lays no region; the place a session's memory gives an ABI is the contract between L4 and the
  driver that reserves the region, which is the port's trait.

### 3.2 The plan sums the layers' rows; the L4 term is the ABI's

`ArenaPlan` keeps its three terms (`transport`, `session`, `places`), and the third is read
from `Abi::Places` at the plan's making, not from a `HeldPlaces` value. `PlaceRows` loses its
kind-indexed arrays: it is the ABI's rows with their counts resolved from the session's limits,
so a refusal still says which limit it ran out under (`ArenaRefused`). The per-kind parts of
`ArenaPart` (`AdvancedPublisherPlaceRecord` and the three like it) and the handle's and the
value's parts become two parts of the ABI's (a record and its places), named by the limit the row
states. `PlanFrom::Config` carries no places: an open over the config lays its rows from it, and
the places from the type.

A region the build lays out as a constant (`PlanFrom::Regions`) is planned with the same rows, so
a region of the pico ABI holds its places and one of the C ABI holds none, as today.

### 3.3 The engine keeps the value and lends nothing out of it

The session's state keeps one field, `places: Abi::Places`, lent at the open and dropped with the
state. The engine never reaches into it. The façade reaches it by one method of the session that
holds the session's lock for the length of a closure over it, `with_places`, and through nothing
else: no trait object, no `EntityPlace` token, no claim and give-back of the engine's. The pico
ABI's claim of a place for an advanced publisher is a method of its own table, called inside that
closure; its give-back is the same.

What leaves the engine and the port with it: `EntityPlaces` (both forms), `PlaceTables` but its
lookup part (section 3.5), `HeldPlaces` but its lookup layout, `HandlePlace` as the engine's, `AbiValue`, the session's `handle_place`, the
port's `PlaceLender`, `EntityPlace` and `keeps_place`, `SessionApi::place_lender` and
`SessionApi::keep_abi_value`, and `ENTITY_PLACE_ROWS`, `HANDLE_ROWS` and `ABI_VALUE_ROWS` of the
row count, replaced by the ABI's own count of rows, a constant of its type. `EntityKind` stays, and
moves: the session's rows are counted by it (`EntityRows`, `arena.rs` @ `pub struct EntityRows {`),
which is L3's count of its own tables, not a place, so its home is `wz-session-core`, the layer
whose limits the counts are (ruling Q3, step 6a-0).

**The order the hub value is dropped in.** The engine drops the ABI's value after the session's
state today, because the watchers of the faces in that state may borrow it
(`engine.rs` @ `struct AbiValue {`). With the value a field of the ABI's places, the places are
the state's last field, so Rust's drop of the state in declaration order runs them after every
watcher, and a test holds the order (section 6).

### 3.4 One session lock

The façade's tables are a field of the session's state, so the session's lock is theirs: the
lock D6 makes the session's one monitor (`docs/design/d6-one-lock.md` section 4.2, "side tables of
the session ... become fields of the state, under the monitor"). The façade takes it through
`with_places` and holds nothing of its own. This is zenoh-pico's shape: every table of a session
lies in its `_z_session_t` under one mutex
(`vendor/zenoh-pico/include/zenoh-pico/net/session.h` @ `_z_mutex_t _mutex_inner;`), which each
API function takes as it reaches them
(`vendor/zenoh-pico/include/zenoh-pico/session/utils.h` @ `static inline z_result_t _z_session_mutex_lock(_z_session_t *zn) { return _z_mutex_lock(&zn->_mutex_inner); }`).
It is the monitor of Hoare (1974) and Brinch Hansen (1973): the data and the one lock that guards
it are one object, and nothing outside reaches the data except through the monitor's procedures.

The place's own `Send` and `Sync` claims (`entity_place.rs` @ `unsafe impl Send for EntityPlace {}`)
go with the type: a slot of the façade's table is a pointer the façade's object holds, reached by
the façade under the session's lock.

### 3.5 The lookup's sockets

The lookup's place is not a fact of the façade. The sockets are the platform's
(`look_up.rs`, "Which sockets is the ABI's" only because the platform's modules still live in the
pico crate, which section 3 L4 sends to L0), and the engine's dial walk alone opens and closes
them. Its place is an L0 row: laid by the driver from the layout of the `LookupPort` the walk is
given (`look_up.rs` @ `pub port: &'static LookupPort,`), held with the walk the face lifecycle
owns (step 6b). The path that does the work owns the row, so the row moves once, with the walk,
in 6b (ruling Q1). 6a-1 leaves its row as it is: the plan's lookup term and the layout the pico ABI states for it
stay (`HeldPlaces` but its lookup layout goes). With `PlaceTables` gone, the open hands the
lookup the table each look claims its place of, the links' transmit slots or, where those are too
short, one of its own (`PlaceRows::lookup_from`), so no field keeps rows of it and the register's
`PlaceTables.lookup` site is paid with the other five.

### 3.6 The advanced caches' memory

After m2b2 the advanced caches keep their samples in a chunk table the engine lends through a
port trait of its own (`CacheChunks` on that branch; today the ring, `StateTables.cache`, the
register's replay row). It is memory of the pico ABI's advanced objects, so it is a fact of the
façade's: the target is that one place, the façade's places, owns the memory of the ABI's
objects (ruling Q2). In 6a-1d, after 6a-1 and after m2b2 lands, the chunk table becomes one
kind of the pico ABI's places: a row of the ABI's `ROWS`, counted for each advanced subscriber
row where m2b2 adds the hold-back share, lent with the rest and reached through `with_places`.
The port's chunk trait and the session's cache term go with it, and the C ABI, which keeps no
advanced object, lays none of it.

As built, the row is a count of its own (`PlacesPer::SessionCache`): one place a session, its
bytes a head and the bytes the session's plan gives its caches (`ADVANCED_CACHE_BYTES` and a share
for each advanced subscriber), which the engine alone resolves, as it resolves every limit, and
hands the ABI with the rows of each kind (`KindRows::cache_bytes`). What lies in the place is the
extension's own value, `wz_ext_pubsub`'s `CacheMemory`: the chunk table and its lock. A cache over
bytes a program lends is the same value over those bytes, so a publisher reaches its cache one way
wherever the memory lies (`CacheIn`), and a subscriber's hold-back names the memory its share goes
back to. The memory is made in its place at the first declaration that asks for it; `with_places`
is used for its address alone, so its lock is never taken under the session's.

## 4. Alternatives considered

| alternative | why not |
|---|---|
| Keep `PlaceLender` and move only the storage of `EntityPlaces` to the pico crate | the engine still reserves by the port's `EntityKind` and lends through the port; the fact stays below L4 and the register row stays open |
| Each ABI allocates its places itself, outside the region (its own heap or a static pool) | the region is one reservation at the open, sized by the session's limits (`docs/c-abi-no-heap-pools.md` section 5); a static pool is sized for no session and shared by all |
| The façade's tables under a lock of their own | two locks and an order between them for one session; section 4 asks one lock, and D6 deletes the side locks |
| The engine stores `Box<dyn AbiPlaces>` or a pointer to the ABI's tables | a vtable and an indirection where one type per build is known; section 3 L4 asks "a generic parameter instantiated once, not a trait object" |
| A fourth type parameter of `Session` for the places | section 3.1: one name per ABI, and a parameter that can disagree with the callback set |
| `type Places` on L3's `AbiCallbacks` | L3 would name the region's L4 term; L3 lays no region |

The sources this follows: the dependency inversion principle (R. C. Martin, "The Dependency
Inversion Principle", C++ Report, 1996, and "Agile Software Development: Principles, Patterns,
and Practices", 2002, chapter 11): the engine depends on the contract, each ABI implements it.
Ports and adapters (A. Cockburn, "Hexagonal Architecture", 2005): the engine states the port, the
façade is the adapter. Storage as a type parameter of the container (A. Alexandrescu, "Modern C++
Design", 2001, chapter 1, policy-based design; the allocator parameter of the C++ standard
library's containers): the engine is generic over what its user keeps in its memory. Region-based
memory (D. R. Hanson, "Fast allocation and deallocation of memory based on object lifetimes",
Software: Practice and Experience 20(1), 1990): one block per lifetime, each part lent from it.

## 5. The frame for 6a-2 and 6a-3

Each layer's rows lend its own tables, the same way:

- **L2** (6a-2): the links' records are L2's, so they lie where L2 does: what a link reads into
  and encodes into (`RxRegion`, `TxRegion`), the tables a session lends them from (`LinkTables`)
  and the rows those are lent by (`LinkRows`) are `wz_session_core::link::records`. The rows lend
  one value (`LinkRecords`: the tables and the cells of the links' drivers), which the open hands
  the links whole, so the cells are no field of the engine's. The engine's plan counts the rows
  (`TransportRows::link_rows`) beside the transport's others, whose tables are 6b's and 6c's
  facts (the Routers' chains, the endpoints' texts, the kept publishes). It moves no byte of the
  image on purpose: the same bodies in the crate that owns the fact.
- **L3** (6a-3): `SessionRows` lends the key arena; its table moves to `wz-session-core`, which
  already owns `KeySpace` (`wz_session_core::key_arena`). The advanced caches' memory the same
  rows lend today is not L3's: it goes to the pico ABI's places in 6a-1d (section 3.6).
- **L0** adds the three terms, reserves, opens the one `TableLender` and hands each layer its
  span, asking one refusal at the end, as the arena does now.

## 6. Tests of 6a-1

Each in the commit that makes its branch, asserting what the code does:

1. An ABI of no places lays no row: the plan of the C ABI's set and of `PortCallbacks` has the same
   bytes as a plan with no L4 term (red if `()` lays a record).
2. The pico ABI's places hold one slot of each kind for each row the session's limit of the kind
   admits, and refuse the next (red if the count is read from the build's bound and not the
   session's).
3. A slot given back to the session that lent it is lent again; one of another session is handed
   back untouched (the test `crates/wz-capi-coop/src/tests.rs` @ `assert_eq!(one.give_back_place(first), Ok(()));`
   moves to the pico crate over its own tables).
4. A claim made while the thread holds the session's lock fails a debug build instead of waiting,
   as `a_place_given_back_under_its_sessions_lock_fails_instead_of_waiting` holds today.
5. The hub value is dropped after the state's watchers (red if the places are not the state's last
   field).
6. The on-use form takes one allocation per slot and none past the count; a build without
   `advanced` lays no slot of an object table.
7. A build with `lookup-walk` lays the same lookup row before and after 6a-1, and none of it in
   `Abi::Places` (red if the row moves into the ABI's places; it is 6b's).

Measured, not assumed, before it is called a gain: the size ledger of `pico-api-coop-nostd` and of
the C ABI's coop image, the families the dyn crossing and the place parts lie in.

## 7. Overlap with the lanes on `arena.rs`

The base is m2b2-1209 (`46c5bd0232`, merge base `764beb29cb`); m2b-1209 (`533721acc5`) is
absorbed into it; doors-1209 (`ac5725a357`) holds the same chunk-table change (`242edce067`)
without the hold-back share. None of them touches a place; they touch the parts beside them.

| file, item | m2b2-1209 | doors-1209 | 6a-1 | kind of overlap |
|---|---|---|---|---|
| `entity_place.rs`: the advanced caches' trait | the ring's trait becomes the chunk table's, over the chunk module's `CacheTable` (an arena since, `wz_session_core::cache_arena`) | the same | removes `PlaceLender`, `EntityPlace`, `keeps_place` from the same file | text: neighbouring hunks |
| `arena.rs` `ArenaPart`: the cache ring's two parts | become the chunk table's two parts and their limits | the same | removes the place parts beside them | text |
| `arena.rs` `ARENA_ROWS` and the row constants | `CACHE_RING_ROWS` renamed for the chunk table | the same | removes `ENTITY_PLACE_ROWS`, `HANDLE_ROWS`, `ABI_VALUE_ROWS` from the same sum and keeps `LOOKUP_ROWS` (6b's) | text, one expression |
| `arena.rs` `SessionRows`: `cache_bytes` | adds a hold-back share for each advanced subscriber, read by `EntityKind::AdvancedSubscriber` of the session's rows | the chunk table without the share | keeps `EntityRows`; `EntityKind` has moved to L3 in 6a-0 | the share's read of `EntityKind` takes the new path: one import |
| `arena.rs` `CacheSpan` and its `claimed` | `CacheChunkSpan`, a table over its span | the same | the place tables used the same helper to claim a buffer for good; the ABI's tables keep their own | text |
| `engine.rs` the session's fields | `cache: Mutex<CacheRing>` becomes the chunk table | the same | removes `handle_place`, `abi_value`, `places` beside it | text: neighbouring fields |

Order: m2b2 lands first; 6a-1 is written on its tip. 6a-0 touches none of these items but the
imports of `EntityKind`, so it may land before m2b2; whichever lands second takes the new path.
6a-1d then takes m2b2's chunk table itself into the pico ABI's places (section 3.6).

## 8. Steps

- **6a-0.** `EntityKind` moves from the port to `wz-session-core`, its own commit, every user's
  import with it; the port re-exports nothing of it. Independent of 6a-1, so it may go first.
- **6a-1a.** The port's contract: `EngineCallbacks` with `type Places: AbiPlaces`, `AbiPlaces`,
  its `()`; the engine plans and keeps `Abi::Places` and offers `with_places`; every set but
  pico's takes `()`. `HeldPlaces` still feeds pico's type for one commit.
- **6a-1b.** The pico ABI's places type over its two object tables, its handle and its hub value;
  its object slots and hub call `with_places`. The engine's `EntityPlaces`, `PlaceTables`,
  `HeldPlaces` (but the lookup's layout), `AbiValue`, `handle_place` and the port's
  `PlaceLender`, `EntityPlace`, `keeps_place` go. The abi-places row's six sites paid and
  `REPAY_CEILING` lowered by six in the same commit, the lookup's among them (section 3.5).
- **6a-1d.** After m2b2: the advanced caches' chunk table becomes a kind of the pico ABI's
  places, the port's chunk trait absorbed, the register's replay row paid (section 3.6). Built.
- **6a-2** as section 5: the links' records in L2's crate, the register's four link rows paid.
  Built. **6a-3** as section 5.
- **6b** moves the lookup's row with the dial walk (section 3.5).

## 9. Rulings (coordinator, 2026-12-09)

- **Q1, the lookup's row.** Re-filed to 6b. The path that does the work, the dial walk, decides
  the owner; moving the row alone in 6a would have 6b move it again (section 3.5).
- **Q2, the advanced caches' chunk table.** Joins the pico ABI's places in the step after 6a-1,
  after m2b2 lands: one place, the façade's places, owns the memory of the ABI's objects, and the
  port's chunk trait is absorbed as one kind of them (section 3.6, step 6a-1d).
- **Q3, `EntityKind`.** Moves to L3 (`wz-session-core`) in its own commit, independent of 6a-1
  and free to go first: the limits of the row counts are the session's (step 6a-0).
