# One row store for the session's relations (rowstore)

A closed structural replacement under the owner's ruling of `twin-budget.md` section 3.0 (L3: one
session, every face a row, entities and gets rows, the kind data; shared state holds data only)
and its section 3.5 ("the tables' code one non-generic slot core and, per row type, a column's
move in and out"). Section 2 reads how zenoh-pico holds its rows, section 6 names the steps, and
section 10 states what replaced what. The step-by-step readings are the commits and the ledger.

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

## 6. The steps

RS2 and RS3 landed as written; RS4 landed as RS4a to RS4d (the directory as data, the one shared
walk, the pooled tables' bodies one per value type); RS4's region form and RS5 were not taken,
for the reason section 10 gives.

| step | the structure | deletes |
|---|---|---|
| RS2 | one form of the peer relation: a lent session's peer rows lie in the session's pools whatever its faces, a session of one face the same pools with one face in them | the own-span form (`OwnSpans`, `RowSpace::lent_own`) |
| RS3 | the pools on the slot core: a peer relation is a slot table shared by the faces, each face's table a chain head into it, reached through the session's directory as now | `row_pool.rs`, `PooledIdMap`, `LentIds`, `PeerSpaces` |
| RS4 | the region form: the client's peer id tables and sequences one relation laid in its region on the slot core | `FixedIdMap` as a peer table, the peer side's static sequences |
| RS5 | the heap and on-use forms of the same relation (the tokio engine's `GrowableIdMap`, `CountedIdMap`), `Storage::Ids` and `Storage::Pooled` one relation type | `GrowableIdMap`, `CountedIdMap`, `CountedSeq` |

RS2's cost in memory: a lent session of one face keeps a link in each peer row (four bytes, in the
row's padding where it has any) and one pool state per pool, where its own spans kept neither; a
session of many faces is unchanged.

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

The stores' remaining share lies in the per-kind entity bodies (`declare_entity_on_wire`, the
drive's `close`, `replay::told`, `deliver`), each kind's typed insert, removal and row move: the
entity machine lane's step (`entity-machine.md`, E3).
