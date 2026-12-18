# The doors cell by layer: which layer each body is, and which zenoh-pico function does its work

Status: reading, 2026-12-18, lane doors-cell-1218, for the structural lane one-owner. Nothing here is
built or measured and no step is drawn: the coordinator's decision of 2026-12-18 is that the doors
cell takes no diet step of its own, because its excess is one cause shared with the other layers
(the same entity state kept by capi-pico, capi-coop and session-core), which one-owner replaces.
This note is the proof table that lane asked for, split by layer.

## 0. Reading and method

The explain reports of the size ledger at wz `bfcc727abc` against zenoh-pico `6a881c21dad1`, GCC
13.3.0: `pico-api-coop-nostd` (the cell's case), with `pico-client-coop-nostd` and
`pico-peer-coop` for the per-case figures. A body is one symbol, its bytes summed over every area
its lines are placed in.

- **A body's layer** is the crate its item path names (the v0 path, generic arguments left out);
  an exported C door (`z_*`, `zp_*`, `ze_*`, `zext_*`) is capi-pico's. Layers: capi-pico (the
  pico ABI's doors), ext-pubsub (the advanced plane the doors link), port (`wz-capi-port`),
  capi-coop (the engine), session-core. A body of one layer whose lines the explain places in
  another area is still that layer's: a capi-coop monomorph laid in the doors area is the engine's.
- **zenoh-pico's layer** is its file: `src/api` and `include/zenoh-pico/api` (api), `src/net` and
  `include/zenoh-pico/net` (net), `src/session` and `include/zenoh-pico/session` (session).
- **A body's job** is read from its name, the same reading on both sides (section 2), or from the
  size ledger's per-job rows (`deploy/size_ledger.json` `jobs`, section 1). The name reading is a
  regular expression, not a call graph: a body whose name names no job is left out of section 2
  (it falls to the other jobs of the image), and the counts are good to a few hundred bytes a job.
- **The zenoh-pico function that does a body's work** (section 3) is read from its source at the
  pin, the door and the one call under it; its bytes are its symbol's, summed over areas.

## 1. The doors cell, each body by its layer

The cell: wz 108,416 B against zenoh-pico's 62,948 B, +45,468. By the ledger's job of each body
and the layer that defines it:

| job (ledger family) | capi-pico | ext-pubsub | port | capi-coop | session-core | other | wz | zenoh-pico (api) | over | where zenoh-pico does the rest |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---|
| advanced | 14,154 | 20,472 | 1,004 | 0 | 0 | 252 | 35,882 | 21,927 | +13,955 | api (+ collections: advanced_cache, time_range) |
| doors/payload | 15,911 | 0 | 0 | 0 | 0 | 247 | 16,158 | 7,544 | +8,614 | api; the chain in collections (bytes.c, arc_slice, slice, string) |
| doors/query-get | 9,827 | 0 | 0 | 909 | 0 | 83 | 10,819 | 4,153 | +6,666 | api; _z_query, _z_send_reply in net; pending queries in session |
| doors/session | 7,456 | 0 | 0 | 0 | 0 | 0 | 7,456 | 1,100 | +6,356 | api; _z_open, _z_open_locators in net |
| doors/pubsub | 7,737 | 0 | 0 | 58 | 0 | 0 | 7,795 | 2,668 | +5,127 | api; _z_write, _z_sample_copy in net |
| session | 891 | 0 | 1,238 | 1,287 | 502 | 0 | 3,918 | 0 | +3,918 | none in api; pico's tables in session |
| text | 3,603 | 0 | 0 | 0 | 0 | 0 | 3,603 | 0 | +3,603 | none in api; config intmap and string vectors in collections |
| doors/keyexpr | 3,966 | 0 | 0 | 0 | 0 | 9 | 3,975 | 1,632 | +2,343 | api; the key's work in session/keyexpr.c |
| doors/declare | 2,787 | 0 | 0 | 0 | 0 | 0 | 2,787 | 881 | +1,906 | api; _z_declare_* in net, _z_register_* in session |
| doors/other | 1,186 | 0 | 0 | 480 | 46 | 102 | 1,814 | 325 | +1,489 | api |
| scouting | 2,168 | 0 | 0 | 0 | 0 | 0 | 2,168 | 711 | +1,457 | api; _z_scout in net |
| system | 598 | 0 | 0 | 0 | 0 | 0 | 598 | 0 | +598 | none (driver) |
| multicast | 0 | 0 | 0 | 292 | 19 | 0 | 311 | 0 | +311 | none |
| doors/ownership | 881 | 0 | 0 | 0 | 0 | 0 | 881 | 640 | +241 | api (macro bodies) |
| doors/connectivity | 98 | 0 | 0 | 0 | 20 | 0 | 118 | 0 | +118 | none |
| collections | 51 | 0 | 0 | 0 | 0 | 0 | 51 | 0 | +51 | none |
| codec | 43 | 0 | 0 | 0 | 0 | 0 | 43 | 0 | +43 | none |
| doors/liveliness | 376 | 0 | 0 | 0 | 0 | 200 | 576 | 685 | -109 | api; liveliness in net |
| connectivity | 4,629 | 0 | 0 | 0 | 210 | 0 | 4,839 | 8,622 | -3,783 | api |
| doors/admin | 4,438 | 0 | 0 | 0 | 0 | 186 | 4,624 | 12,060 | -7,436 | api |
| **the doors area** | **80,800** | **20,472** | **2,242** | **3,026** | **797** | **1,079** | **108,416** | **62,948** | **+45,468** | |

"other" is bodies whose path names no wz crate of the five (the runtime's cooperative cells,
compiler shims). Of the area's bytes 27,333 are lines of the language runtime inlined into these
bodies (`core::ptr` 6,980, `core::option` 5,619, `core::result` 2,904): a value made, moved and
taken apart between two forms.

What the table says:

- **The cell is capi-pico's and ext-pubsub's.** 101,272 of the 108,416 B are bodies those two
  crates define. zenoh-pico's 62,948 are all `src/api`: its doors are an argument check and a call,
  and the work under the call is in net and session, which zenoh-pico's own cells count.
- **The excess is work the door does that zenoh-pico's door hands down**, not a door that is
  larger: the open (`place_session`, 4,877 against `z_open`'s 528), the get's order
  (`order_get`, 3,046 against `z_get_with_parameters_substr`'s 318), the put's and the sample's
  door forms (`write_family`, `SendParts`, `SampleParts::write_kept`), the byte chain (16,158
  against 7,544; zenoh-pico's chain is `src/collections`), the config and its string arrays
  (text, 3,603 against 0 in api). Each of these builds, in the door, a second form of a value the
  engine and the session tables keep again (section 2).
- **capi-coop and session-core bodies in the cell, 3,823 B**, are the engine's and the tables'
  monomorphs over the door's types (`Session::run_peer_queryable`, `RowRecord::hand`,
  `SessionTables::declare::<(WireKey, EntityCallback)>`, the cancellation token's link): engine
  work whose lines the door's types bring into the doors area.

## 2. The entity jobs across the three layers

The whole image, each body once, by the layer that defines it and the job its name names
(zenoh-pico's api, net and session layers beside them):

| job | capi-pico | ext-pubsub | port | capi-coop | session-core | wz | zenoh-pico api | net | session | zenoh-pico | wz over |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| entity tables (declare, undeclare, announce, remote declarations) | 4,487 | 0 | 325 | 20,729 | 42,042 | 67,583 | 2,920 | 809 | 4,278 | 8,007 | +59,576 |
| publisher, put, delete, write filter | 5,946 | 0 | 0 | 7,616 | 1,865 | 15,427 | 2,376 | 2,932 | 370 | 5,678 | +9,749 |
| querier, get | 5,682 | 0 | 0 | 8,707 | 1,385 | 15,774 | 1,536 | 1,367 | 2,816 | 5,719 | +10,055 |
| queryable, query, reply | 4,808 | 285 | 0 | 4,847 | 3,232 | 13,172 | 2,406 | 3,381 | 6,283 | 12,070 | +1,102 |
| key expressions declared and kept | 4,475 | 0 | 0 | 622 | 7,990 | 13,087 | 1,319 | 413 | 9,223 | 10,955 | +2,132 |
| subscriber, sample | 2,516 | 1,540 | 0 | 603 | 847 | 5,506 | 1,089 | 2,951 | 3,479 | 7,519 | -2,013 |
| liveliness, token, cancellation | 778 | 0 | 891 | 1,135 | 1,312 | 4,116 | 918 | 3,323 | 3,984 | 8,225 | -4,109 |
| matching listener | 731 | 0 | 0 | 1,566 | 0 | 2,297 | 675 | 421 | 211 | 1,307 | +990 |
| advanced publisher and subscriber | 21,459 | 21,832 | 1,070 | 0 | 605 | 44,966 | 36,177 | 213 | 1,374 | 37,764 | +7,202 |
| **the entity jobs** | **50,882** | **23,657** | **2,286** | **45,825** | **59,278** | **181,928** | **49,416** | **15,810** | **32,018** | **97,244** | **+84,684** |

The three layers' figures for the entity jobs, the advanced plane left out: capi-pico 29,423,
capi-coop 45,825, session-core 58,673, against zenoh-pico's api 13,239, net 15,597 and session
30,644. The entity tables alone (declare, undeclare, announce, read a peer's declarations) are
67,583 B in wz, 62,771 of them in capi-coop and session-core, against zenoh-pico's 8,007.

### 2.1 One entity, three records

zenoh-pico keeps a declared subscriber once: the session's `_z_subscription_t` (its key, its id,
its origin, its callback, its dropper and argument, two drop notifiers;
`vendor/zenoh-pico/include/zenoh-pico/session/session.h` @ `} _z_subscription_t;`), in the
session's list, and the C handle `_z_subscriber_t` is its id and a weak hold of the session
(`vendor/zenoh-pico/include/zenoh-pico/net/subscribe.h` @ `} _z_subscriber_t;`). Its door
`z_declare_subscriber` (190 B) calls `_z_declare_subscriber` (170, net), which calls
`_z_register_subscription` (605, session) and sends the declaration.

wz keeps it three times, each layer with its own record and its own bodies to make, read and
let go of it:

| layer | the record | what it keeps | the bodies that make and unmake it (bytes) |
|---|---|---|---|
| capi-pico | `EntityHandle` (`crates/wz-capi-pico/src/entity_handle.rs`), the kind's `DeclareRow` and `EntityFacts` (`door.rs`) | a weak hold of the engine and the row's word; the key's loan written into the row's words | `door::declare` 642, `door::declare_by` 513, `row_entity_id` 308, `EntityHandle::declared` 282 |
| capi-coop | `RowRecord<S, A, K>` (`crates/wz-capi-coop/src/engine.rs`), counted by `EntityRows` (`arena.rs`) | the callback, what it is shown, the anchor of the ABI's key | `Session::declare_row` 5,224, `registry::admit_to` 2,652, `DirectSink::declare` 1,831, `Session::row_turn` 1,306, `undeclare_row_as` 979, `declare_filtered` 791, `entity_call_ended` 665, `declare_entity` 655 |
| session-core | the tables' row (`SessionTables`) and the kind's table (`SubscriberTable`, `crates/wz-session-core/src/pubsub.rs`: rows, quota, key quota, id source, epoch, local count) | the id, the key and the declaration that names it, the retraction | `SessionTables::declare` 5,584, `SessionTables::undeclare` 2,522, `SlotObserverOf::dispatch_declare_record` 2,787, `tell_groups_declared` 1,171, `admit_listener` 1,271, `LentDeclaration::lay` 1,112 |
| zenoh-pico | `_z_subscription_t` (session) and `_z_subscriber_t` (the handle) | all of it, once | `z_declare_subscriber` 190, `_z_declare_subscriber` 170, `_z_register_subscription` 605, `_z_undeclare_subscriber` 505, `_z_unregister_subscription` 201, `_z_interest_send_decl_subscriber` 707 |

The other kinds read the same: a queryable's (`_z_session_queryable_t`,
`vendor/zenoh-pico/include/zenoh-pico/session/session.h` @ `} _z_session_queryable_t;`) is one
record in zenoh-pico and `RowRecord` plus the tables' row plus the door's handle in wz; a
publisher's is `_z_publication_t` and its write filter in zenoh-pico, and in wz
`PlainPublisher` and `PublisherQos` (capi-pico), the engine's filter row and the tables' row.

## 3. The cell's bodies, each with the zenoh-pico function that does its work

Every body of the doors area of 300 B or more, the advanced plane apart (section 4): 34 of the 87.

| wz body | layer | bytes | what it does | zenoh-pico function(s) doing it (layer) | zenoh-pico bytes |
|---|---|---:|---|---|---:|
| `pico::session::place_session` | capi-pico | 4,877 | open: read the config into an open request, assemble the engine | z_open 528 (api) -> _z_open (net) -> _z_open_locators, _z_session_init; config read where it lies (intmap) | 2,395 |
| `pico::get::order_get` | capi-pico | 3,046 | get: options read, the core's order written | z_get_with_parameters_substr (api) -> _z_query (net) | 1,396 |
| `pico::bytes::ChainWriter::write_all` | capi-pico | 1,815 | payload writer | _z_bytes_writer_write_all, _ensure_cache, _init_cache (collections) | 613 |
| `pico::bytes::lend_runs::1: usize` | capi-pico | 1,462 | payload lent across chunks | _z_bytes_append_slice (collections, arc slices) | 144 |
| `pico::query::send_reply` | capi-pico | 1,201 | reply: a reply written from the door | z_query_reply (api) -> _z_send_reply (net) | 767 |
| `pico::query::z_owned_query_t::keep_copy` | capi-pico | 1,169 | a query kept past its callback | z_query_take_from_loaned / _z_query_rc copy (net) | 393 |
| `pico::pubsub::write_family` | capi-pico | 1,169 | put and delete of a session and a publisher | _z_publisher_put_impl, _z_publisher_delete_impl, z_put, z_delete (api) -> _z_write (net) | 2,122 |
| `pico::pubsub::SampleParts::write_kept` | capi-pico | 1,151 | a delivered sample kept | z_sample_take (api) -> _z_sample_copy (net) | 477 |
| `z_scout` | capi-pico | 941 | scout | z_scout (api) -> _z_scout (net) | 628 |
| `pico::bytes::slice_from` | capi-pico | 773 | a slice or string made into a payload | _z_bytes_from_slice, _z_slice_copy (collections) | 212 |
| `pico::bytes::ByteBuf::own_table` | capi-pico | 762 | a chain's table made or grown | _z_arc_slice_svec_append (collections) | 229 |
| `pico::get::hand_reply::{closure#0}` | capi-pico | 680 | a reply handed to the get's callback | _z_trigger_query_reply_partial_inner (session) | 704 |
| `pico::serde::deserialize_record` | capi-pico | 647 | serde record | ze_deserializer_deserialize_* (api) | 157 |
| `pico::pubsub::SendParts::of` | capi-pico | 622 | put options read into a door form | none: _z_write takes the options' fields as arguments | 0 |
| `pico::keyexpr::key_make` | capi-pico | 603 | make an owned key | z_keyexpr_from_substr_autocanonize (api) -> _z_keyexpr_canonize (session) | 1,087 |
| `pico::door::declare` | capi-pico | 597 | the one declaration door body | z_declare_subscriber (api) -> _z_declare_subscriber (net) | 360 |
| `pico::keyexpr::key_from` | capi-pico | 548 | judge and keep a key | _z_declared_keyexpr_alias_from_substr, _z_keyexpr_is_canon (session) | 94 |
| `pico::get::GetMoved::of` | capi-pico | 541 | get options read | none: read where they lie in z_get_with_parameters_substr | 0 |
| `pico::querier::declare_querier_into` | capi-pico | 515 | declare a querier | z_declare_querier (api) -> _z_declare_querier (net), _z_write_filter_create (net) | 1,677 |
| `pico::write_filter::declare_filtered` | capi-pico | 511 | a publisher's write filter declared | _z_write_filter_create (net) | 1,142 |
| `pico::pubsub::PlainPublisher::declare` | capi-pico | 476 | declare a publisher | z_declare_publisher (api) -> _z_declare_publisher (net) | 444 |
| `coop::engine::Session::run_peer_queryable` | capi-coop | 475 | a peer's query run on the own queryables (engine body, laid in the door crate) | _z_trigger_queryables (session) | 2,016 |
| `pico::query::QueryMarshal::write_at` | capi-pico | 469 | a query's C view written | none: the query is the session's _z_query_t, read by field | 0 |
| `pico::door::declare_by` | capi-pico | 467 | the declaration door's kind call | part of z_declare_subscriber | 0 |
| `pico::zid::enumerate_peers` | capi-pico | 450 | zid list of peers | z_info_peers_zid (api) over the transport's peers | 85 |
| `coop::engine::RowRecord::hand` | capi-coop | 434 | an engine row's callback called (engine body) | _z_trigger_query_reply_partial_inner (session) | 0 |
| `pico::string_array::StringArrayState::copied` | capi-pico | 429 | string array copied | _z_string_svec_copy (collections) | 188 |
| `z_open` | capi-pico | 412 | z_open's shell | z_open (api) | 611 |
| `z_declare_keyexpr` | capi-pico | 402 | declare a key expression | z_declare_keyexpr (api) -> _z_declare_resource (net) | 278 |
| `pico::config::entries::ConfigEntries::write` | capi-pico | 372 | config entries written | _zp_config_insert (intmap, collections) | 202 |
| `pico::pubsub::PlainPublisher::publish_stated` | capi-pico | 365 | a publisher's put with its stated options | part of _z_publisher_put_impl | 0 |
| `sc::session_tables::SessionTables::declare::(port::WireKey, sc::row_callback::En` | session-core | 347 | the tables' declare, laid in the port (core body) | _z_register_subscription (session) | 605 |
| `pico::pubsub::declare_publisher_into` | capi-pico | 341 | a publisher declared into its block | part of z_declare_publisher | 0 |
| `pico::pubsub::SendParts::fold` | capi-pico | 305 | put options folded into PublishOptions | none | 0 |

Read down the last column: where zenoh-pico's bytes are 0, the wz body is a second form of a
value (an options struct read into a door record, a query's view written for the callback, a
put's options folded into the engine's `PublishOptions`), which zenoh-pico does not have because
its C object is the session's struct. Where they are larger than the wz body (`write_family`,
`key_make`, `declare_querier_into`, `declare_filtered`, `run_peer_queryable`), zenoh-pico's
function does in one layer what wz splits between the door and the engine, and wz's whole is
the door's body plus the engine's and the tables' of section 2.

## 4. The advanced plane

35,882 B of the cell: capi-pico 14,154, ext-pubsub 20,472, port 1,004, against zenoh-pico's
`src/api/advanced_subscriber.c`, `advanced_publisher.c` and their headers, 21,927 (with its cache,
`src/collections/advanced_cache.c`, 2,478 in language). It is paired line by line, job by job, in
`docs/size/steps/adv-doors.md` sections 1 and 2 (steps ADV-1 to ADV-3 landed, WS-4 open). By layer:
the subscriber's state machine is ext-pubsub (`host::walk_machine` 2,152, `State::admit` 1,378,
`host::hand_run` 815, `Rows::retract` 763), its declaration capi-pico
(`declare_subscriber_state` 3,697, `declare_advanced_in` 2,663); zenoh-pico's are one file each
(`ze_declare_advanced_subscriber` 3,134, `__unsafe_ze_advanced_subscriber_handle_sample` 2,537).
Its rows are the same three-record shape (an advanced subscriber's state in ext-pubsub, its plain
subscriber's `RowRecord` and tables' row under it).

## 5. The other cases

The client and the peer cases' doors areas read wz 35,346 and 39,732 against zenoh-pico's 13,940
and 14,465. Every family there is a family of the api image's table with the same bodies (no
advanced, admin or query body is linked): payload 14,388 against 7,416, pubsub 5,467 against
1,760, keyexpr 3,746 against 1,522, declare 2,738 against 645, session 3,309 (peer 5,182) against
999, text 2,979 (peer 3,340) against 0. The layer of each body is as in section 1.

## 6. What this lane leaves, and to whom

- No step of the doors cell is drawn here; the cell is read for one-owner, which replaces the three
  records by one.
- The byte chain's steps BW-2 to BW-4 (`docs/size/steps/byte-writer-loop.md` section 6) are built
  and measured on branch `bw-land-1218` (api -1,104, nostd -1,072, pdef -1,120, RAM 0), not on main.
- KH-2's code is on main (`7a31d808d2`, `8a6d500efa`); its register row still reads not-started.
