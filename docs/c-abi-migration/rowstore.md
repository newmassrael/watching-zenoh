# One row store for the session's relations (rowstore)

Lane design under the owner's ruling of `twin-budget.md` section 3.0 (L3: one session, every
face a row, entities and gets rows, the kind data; shared state holds data only) and its section
3.5 ("the tables' code one non-generic slot core and, per row type, a column's move in and out").
It reads how zenoh-pico holds its rows and what it spends on them, prices each of wz's row stores
from the explain runs, fixes the one store that replaces them and a byte target per case, and
orders the steps. Nothing here was built or measured by this lane: every figure is a reading named
in section 1 or an estimate said to be one.

## 1. Readings

| reading | what it gives |
|---|---|
| `explain-pico-api-coop-nostd.json`, `explain-pico-client-coop-nostd.json` of 2026-11-28 (`size_ledger_gate.py --explain`, report schema 5, pin `6a881c21dad1`) | every body of the twin and of the client, and zenoh-pico's, by symbol, by owner (the source module of each byte's line) and by area |
| `per-feature-1129.txt` (main, 2026-11-29) | each feature step of the twin by area: `peer` +40,370 against zenoh-pico's +3,792, its sessions +21,039 |
| `ts10-api.json`, `tt7-client.json` (2026-11-29) | bodies by name, newer than the explain run; used to check that the bodies named here still stand |

An owner's bytes are the bytes of the lines of that module wherever the compiler placed them: an
owner of a container counts the container's code inlined into every body that uses it, not a body
of its own. The owners below are read that way.

## 2. How zenoh-pico holds its rows, and what it spends

- **One list body for every element type, the size a value.** A singly linked list's push, find,
  drop and filter are compiled once and take the element's size and its copy and clear functions
  as arguments (`vendor/zenoh-pico/src/collections/list.c` @
  `_z_slist_t *_z_slist_push(_z_slist_t *node, const void *value, size_t value_size, z_element_copy_f d_f,`);
  a table of a given type is a macro of inline one-line calls into it
  (`vendor/zenoh-pico/include/zenoh-pico/collections/list.h` @ `#define _Z_SLIST_DEFINE`). The
  intmap is one hashmap body over `void *` the same way
  (`vendor/zenoh-pico/include/zenoh-pico/collections/intmap.h` @ `typedef _z_hashmap_t _z_int_void_map_t;`).
- **Every table of the session is one of those lists or maps**
  (`vendor/zenoh-pico/include/zenoh-pico/net/session.h` @ `_z_subscription_rc_slist_t *_subscriptions;`,
  `_z_keyexpr_intmap_t _remote_tokens;`, `_z_declare_data_slist_t *_remote_declares;`).
- **What every peer declared is one list with the peer and the kind as fields**
  (`vendor/zenoh-pico/include/zenoh-pico/session/session.h` @ `_z_transport_peer_common_t *_peer;`
  in `_z_declare_data_t`, beside `uint8_t _type;`), found by a walk that compares the id and the
  kind (`vendor/zenoh-pico/src/session/interest.c` @
  `static _z_declare_data_t *_unsafe_z_get_declare(_z_session_t *zn, uint32_t id, uint8_t type) {`).
  A peer's key aliases are a list of its own row (`vendor/zenoh-pico/include/zenoh-pico/transport/transport.h`
  @ `_z_resource_slist_t *_remote_resources;`).

What those bodies cost (zenoh-pico's language area, the explain runs above):

| file | twin | client |
|---|---:|---:|
| `include/zenoh-pico/collections/intmap.h` | 3,268 | 1,201 |
| `src/collections/list.c` | 2,525 | 2,525 |
| `include/zenoh-pico/collections/internal/hashmap_template_internal.h` | 2,460 | 2,811 |
| `src/collections/vec.c` | 1,867 | 1,867 |
| `src/collections/hashmap.c` | 1,614 | 1,614 |
| `include/zenoh-pico/collections/vec.h`, `list.h` | 689 | 695 |
| **sum** | **12,423** | **10,713** |

The rows themselves are `malloc`ed, with no bound: no wz case may compile that (P3), so a wz
store also carries a bound, a refusal and the arena's lend, which zenoh-pico has none of.

## 3. wz's row stores, priced

### 3.1 The stores

| store | what it holds | twin | client |
|---|---|---:|---:|
| `wz_session_core::slot_map` | every table of the session's one table set (`SessionTables`: keys, subscribers, queryables, tokens, liveliness subscribers, write filters, matching listeners, gets): a meta column and a column of `Option<T>` per table, one untyped core | 13,727 | 6,129 |
| `wz_session_core::row_pool` | what the peers write by their own choice in a lent session (aliases, subscribers, queryables, tokens, the repeats, the interests): a pool per kind shared by the faces, each face's table a chain; or, for a lent session of one face, a span of each table's own (a second layout of the same rows) | 9,947 | 107 |
| `wz_session_core::id_map` | the id-keyed form of each policy (`FixedIdMap`, `PooledIdMap`, `CountedIdMap`, `GrowableIdMap`) | 949 | 716 |
| `wz_session_core::peer_tables` | the per-kind pools' lend and directory (`PeerPools`, `PeerSpaces`) and a face's tables | 904 | 45 |
| **sum** | | **25,527** | **6,997** |

Beside them, the sequence forms of the region and static policies (`BoundedVec<T, N, Static>` over
`heapless::Vec<T, N>`, the peer side's `Storage::Pooled` in the client) are counted under
`wz_session_core::bounded` (twin 16,365, client 4,595) and `heapless::vec` (11,116, 1,426) with
every other use of those types, which this lane does not separate.

The twin's bodies by name confirm the cost is inlined code, not bodies of the stores: the
`row_pool` and `id_map` bodies by name are 2,839 B in the twin (`RawRows::detach` 365,
`find_id` 259, `reserve` 241, `retain` 236, `Pool::take` 190, ...); the other 7,000 B of
`row_pool`'s owner lie in `dispatch_iteration_event_with_local` (1,337 and 748),
`Registry::new` (978: `PeerPools::lent` and `direct`), `apply_undeclared` (535), `lend_set`
(530), `bind_declared` (445), `declared_answers_for` (425) and some forty more.

### 3.2 What is not a row store

The brief named two owners that hold no rows:

- `wz_capi_coop::engine::direct` (twin 24,771, client 5,512) is the read of the faces: the read
  task's body (`run_body` 4,022 of it), `drive_link`, `open_links`, `face_turn`,
  `zext_session_step`. The faces are rows of one table already (`DirectFaces`, `docs/size/steps/peer-rows.md` R2);
  the bytes are the walk over them, the receive walk lane's and the group-as-face-rows lane's.
- `wz_session_core::time_range` (twin 5,769, client 0) is the grammar of the `_time` selector
  parameter (`decimal_digits` 1,789, `parse_edge` 1,601, `add_secs` 655), read by advanced's
  cache, against zenoh-pico's `_z_time_range_*` 2,078. A parser, priced by `twin-budget.md`
  section 2.4; not a row store and not this lane's.

## 4. The target structure

As section 3.0 writes L3, for the rows:

- **One storage engine.** The slot core (`slot_map`) holds the rows of every relation of the
  session: a row is its item and its meta (generation, pins and state, a link), with the free list,
  the bound and the count; a relation's index (the rows a face holds of it) is a chain through the
  rows' links, a head of two `u16`s; the row's shape (stride, drop) is a value, so every operation
  is one body for every relation, compiled once. Shared access is the holder's: the faces' tables
  reach one relation through the session's one thread, as `row_pool` reaches its pools today.
- **The relations on it.** (a) The session's own entities and gets (`SessionTables`), slot tables
  already. (b) What the peers write by id: a relation per row shape, every face a column (the chain
  that holds its rows), one form whatever the number of faces: a session of one face is the same
  relation with one face in it (`docs/size/steps/peer-rows.md` P13). (c) The region form of the same relation for
  the client, laid in its region, where today the face's tables are `FixedIdMap`s and `heapless`
  sequences inline.
- **Shared state holds data only.** A relation is rows; what a call changes is the call's (the face
  it names, the key arena it holds).

What the structure deletes:

| what goes | where | bytes it carries (read) |
|---|---|---|
| `row_pool`'s own-span form: `OwnSpans`, `RowSpace::lent_own` and `own_bytes`, `RowSource::own` and its hand-out, `RowLender`'s groups, the `Lay::Own` arm of every core walk, `decl_end`, `PeerPoolRows::shared` | `row_pool.rs`, `peer_tables.rs` | inside the core bodies above and the lend (estimate 600 to 1,200 of the twin's) |
| `row_pool`'s pool core and typed kinds: `Pool`, `RawRows`, `RawSpace`, `RowShape`, `RowKind`, `Seq`, `Keyed`, `RowPool`, `RowSpace`, `PooledRows`, `LentRows`, `LentRowsRef` | `row_pool.rs` (deleted) | the owner's 9,947 less what the slot core's chain paths add back (estimate +2,000 to +3,000) |
| the lent id form `PooledIdMap` and `LentIds`, the per-kind directory `PeerSpaces` and its seven spaces | `id_map.rs`, `peer_tables.rs` | `PeerPools::lent` and `direct` 978, `keep_rows_in` 562, the lend in `lend_set` |
| the region form's `FixedIdMap` and the peer side's `BoundedVec<_, _, Static>` sequences, onto the slot core's region form | `id_map.rs`, `bounded.rs` | `id_map` 716 of the client, and the `heapless` share of the peer side |

## 5. Targets, fixed before the code

- **Twin**: the four stores of section 3.1 from 25,527 to at most 18,000 (-7,500), the sessions
  area by the same. Basis: `row_pool`'s owner and the per-kind lend leave, the slot core's chain
  paths come in once.
- **Client**: the stores from 6,997 to at most 6,300 (-700): the region form's id tables onto the
  slot core, whose typed shims the client compiles already.
- **Receive Ir**: no step raises it. A pushed sample whose key a peer named by an id still walks
  that face's own chain of aliases, one loop, as `RawRows::find_id` walks it today.

The other owners the brief counted (`direct` 24,771 and `time_range` 5,769, section 3.2) are not
in these targets; nor is the share of `slot_map`'s 13,727 that the per-kind declare, undeclare and
hand-off bodies inline, which shrinks as those bodies become one (`entity-machine.md`, the L3
entity machine lane).

## 6. The steps

Each step is one commit that compiles in every feature combination it touches and carries a test
that turns red if it is undone. Main compiles each SHA (this lane builds nothing).

| step | the structure | deletes | twin | client | receive Ir |
|---|---|---|---:|---:|---|
| RS2 | one form of the peer relation: a lent session's peer rows lie in the session's pools whatever its faces, a session of one face the same pools with one face in them | the own-span form (section 4, first row) | -600 to -1,200 | 0 (no pools) | 0: the walk loses an arm |
| RS3 | the pools on the slot core: a peer relation is a slot table shared by the faces, each face's table a chain head into it, reached through the session's directory as now | `row_pool.rs`, `PooledIdMap`, `LentIds`, `PeerSpaces` | -4,000 to -6,000 | 0 | 0: one loop over the face's chain |
| RS4 | the region form: the client's peer id tables and sequences one relation laid in its region on the slot core | `FixedIdMap` as a peer table, the peer side's static sequences | 0 to -500 | -500 to -1,000 | 0 |
| RS5 | the heap and on-use forms of the same relation (the tokio engine's `GrowableIdMap`, `CountedIdMap`), `Storage::Ids` and `Storage::Pooled` one relation type | `GrowableIdMap`, `CountedIdMap`, `CountedSeq` | 0 | 0 | 0 |

RS2's cost in memory: a lent session of one face keeps a link in each peer row (four bytes, in the
row's padding where it has any) and one pool state per pool, where its own spans kept neither; a
session of many faces is unchanged.

## 7. Seams and the files outside this lane's own

- The L3 entity machine lane (`client-transport-1128`) owns the declaration rows and kinds: its E2
  (a peer's tokens as rows of `RemoteDeclPeer`) changes which tables chain into the token rows,
  not the store; no step here touches `session_tables.rs` or `declare/*.rs` beyond a table's
  attach call where the store's form changes.
- The one-receive-walk lane (`capi-c-engine-1128`) edits `pubsub.rs`, `peer_tables.rs` (14 lines)
  and the observers: RS2 touches `pubsub.rs`'s interest pool lend and `peer_tables.rs`'s pools;
  each such edit is named in the step's report.
- The group-as-face-rows and advanced-as-kind lanes touch no store file.

## 8. What this note does not claim

- No figure here was built or measured by this lane; the step figures are estimates from the
  bodies named in section 3.
- The 54 KB the brief named (`direct`, `slot_map`, `row_pool`, `time_range`) is owners'
  attribution: `direct` and `time_range` hold no rows (section 3.2), and most of `slot_map`'s is
  the per-kind bodies' inlined use of it. This lane's targets are the stores' own share.

## 9. The steps as written

| step | SHA | what it did |
|---|---|---|
| RS2 | `f3cd67207f` | one form of the peer relation: a session of one face keeps its peer's rows in the session's pools, as a session of many does; the own-span form (`OwnSpans`, `RowSpace::lent_own`, `RowSource`, `RowLender`, rows handed out by handle), the attach of a table to its pool (`keep_rows_in`, `keep_*_rows_in`, `attach`) and the `PeerPools` type (now `lend_peer_pools` and `peer_pool_counts`, read through the session's key arena) deleted |
| RS3 | `1619838bb5` | the pools on the slot core: a pool is a slot table (`slot_map::ChainSlots`) whose free list, generations and bound are the one core's, a row its item alone, a table's chain link the slot's metadata link; the pool's own state, link and counts deleted |
| RS3b | `3a7d21de04` | a pool is a slot map of the lent policy in its own span: its head holds the same two lent columns and core as every lent and region table, its slots taken and added by the same body (`take_lent_slot`); the pool's own lazy growth deleted |

| RS4a | `20f615dc33` | the peers' row directory as data: each slot its rows and the layout they were laid out for, one out-of-line read for every kind; `InterestSpace` and `RowSpace::as_kind` deleted |
| RS4b | `86175e47de` | every slot table walked by the one shared walk: `iter`, `iter_mut` and the walks of places step by the untyped walk, no zip loop per caller |
| RS4c | `7796105480` | a pooled id bound in one walk (`RawRows::bind_place`) |
| RS4d | `50e3c768a9`, `24ad415578` | a pooled table's push, bind, removal and release one body per value type; a peer's declaration, its token bind, its reach, a face set's give-back and unpeered write one body each |
| taken back | `89b900a8e2` | the inline id table's shared scan and the repeats as an id table (`9a7fb7d84b`, `96ad3e9b0f`): the client grew 265 B with them (178,763 against 178,498) |

Measured: `051d10419d` twin 605,764 (-6,878), client 178,341 (-157); `e6208eaed7` twin 605,439
(-7,203), client 178,763 (+265, taken back by `89b900a8e2`). What is left of the stores' share
in the twin lies in the per-kind entity bodies (`declare_entity_on_wire`, the drive's `close`,
`replay::told`, `deliver`), each kind's typed insert, removal and row move: the entity tables
merged into one store with the kind as data, which is the entity machine lane's step (E3).

What is left of section 6: RS4 and RS5 as planned there are read again against the explain of RS3,
since the region form's pools would add to the client the pool code it links none of today.

## 10. The replacement, closed

**What was replaced.** Before this lane the rows of the session lived in three stores: the
session's own tables (`slot_map`, a meta column and a row column over one untyped core), the
peers' pools (`row_pool`, an engine of its own: a pool state, a free list and links inside the
rows, with a second layout for a session of one face, each table attached to its pool), and the
per-policy id tables. Now every row of an arena-lent session lies in one store, the slot core:

- a peer relation is a pool, and a pool is a slot map of the lent policy in a span of its own
  (`slot_map::ChainSlots`), its slots taken, added and freed by the same bodies as every lent and
  region table, a table of a face a chain through the slots' metadata;
- one form of the relation whatever the faces: a session of one face is the same pools with one
  face in them;
- the directory of the pools is data, each slot its rows and the layout they were laid out for,
  read by one body for every kind;
- the walks of every slot table are the one shared walk.

**What was deleted.** `OwnSpans`, `RowSpace::lent_own`, `own_bytes`, `RowSource`, `RowLender`,
rows handed out by handle (`RowPool::take`, `give_back`, `RowHandle`), `PooledRows::attach`
and every `keep_rows_in`, `keep_repeat_rows_in`, `keep_alias_rows_in`, `keep_interest_rows_in`,
`DeclaredAliases::attach`, the `PeerPools` type, `Arena::lend_own`, `decl_end`, the pool's own
state, link and counts (`PoolState`, `Link`, `STATE_BYTES`, `RowCounts`), the pool's own lazy
growth, `InterestRows`, `InterestSpace`, `RowSpace::as_kind` and the per-kind directory match, the
registry's `push_rowless`.

**What stays, and why it is no second store.** The policy's id tables are the storage axis of the
same relation (the owner's ruling of 2026-11-27: storage is a preset axis): on the lent policy a
pooled table on the slot core, on the region and static policies an inline table of the face's
bound (`FixedIdMap`), on the on-use policy a table taken at its first row, on the heap one a map.
Every holder reaches them through the policy's type selection (`Storage::Ids`, `Storage::Pooled`, `Storage::Aliases`, which keeps a peer's repeats as
a pooled id table where the peers' rows are pooled and as the policy's sequence elsewhere)
and the one `IdMap` trait: no call site outside `bounded.rs` and `id_map.rs` names a backing
(`Static::ids` makes the static policy's for a `const` holder). The region form is kept because
moving it onto the slot core adds to the client the pool code it links none of today, which the
measure forbids.

**Sizes per step** (the size ledger's reading of both cases; base `1a462b7ffa`: twin 612,642,
client 178,498):

| at | twin | client |
|---|---:|---:|
| `f3cd67207f` (RS2) | 607,851 (-4,791) | 178,498 (0) |
| `051d10419d` (RS2 to RS3b, the walk) | 605,764 (-6,878) | 178,341 (-157) |
| `e6208eaed7` (with the scan and the repeats as ids, taken back after) | 605,439 (-7,203) | 178,763 (+265) |
| `d60ad8a3fc` (the take-back, the single copies) | 606,576 (-6,066) | 178,300 (-198) |
| `3b67e06e56` (the pooled single copies taken back) | 605,728 (-6,914) | 178,300 (-198) |
| `845d2c4bf1` (the repeats as ids where rows are pooled; closing) | 605,249 (-7,393) | 178,300 (-198) |

The stores' remaining share lies in the per-kind entity bodies (section 9), the entity machine
lane's step.
