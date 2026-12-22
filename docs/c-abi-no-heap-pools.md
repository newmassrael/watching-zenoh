# The C ABI with no heap: inventory, pools and the conversion units

Status: design note, the pool design of decision E3 of `docs/c-abi-engine-and-memory.md`. It
states where the C ABI path the cooperative engine links takes heap memory today, what bounds each
kind of object, the form its memory takes once it is reserved at open, what is refused when a pool
is exhausted, and the order the work is done in. It is not a specification and the atomic store
does not parse it.

## 1. The method, and what the counts are

The path is what a cooperative pico library links: `crates/wz-capi-pico/src`,
`crates/wz-capi-coop/src`, `crates/wz-capi-port/src`, and the session code `wz-capi-coop` names
in its `Cargo.toml` (`wz-session-core`, `wz-runtime-coop`, `wz-session-mcu` with `alloc`,
`dial`, `transport-keepalive` and `reassembly`, and each capability's features). Test files
and a file's trailing test module are left out.

A site is a source line that names a heap type or makes one (`Vec`, `String`, `Box`, `Arc`,
`Rc`, the maps, sets and deques, `to_vec`, `to_owned`, `to_string`, `format!`, `collect`).
That over-counts (a type in a signature counts as an allocation does, and a file that holds both
storage policies counts its heap half) and it is a map of where to look, not a measurement. The
measurement is the allocator count of the P2 ratchet (`no_heap_ratchet_gate.py`), which counts
what a call allocates and not what a file names. The library without `std` is counted by a C
program (`crates/wz-capi-pico/tests/c/pico_no_heap_after_open.c`) in front of glibc's allocator on
Linux and in the slots of the DLL's import address table on Windows, so on Windows what a system
DLL allocates inside a call the library makes of it (Winsock's own bookkeeping) is the system's and
is not counted, where on Linux the C library's own allocations are.

A link made after the open asks which interfaces its local address sits on. On Linux with the
`interface-list-no-heap` capability that is read from the kernel's routing socket into a buffer of
the walk's own, and on Windows from the system's table of unicast addresses, which the system
allocates and is given back. Without the capability on Linux, and on macOS and the BSDs either way,
it is `getifaddrs`' list, which the C library takes from its own heap: the no-heap contract's open
cell, declared as zenoh-pico's own (its link reads the same list the same way). The release
profiles and the every-capability profiles turn the capability on, so Layer C1nh holds a Linux link
made after the open to no heap; the zenoh-pico preset and its twin leave it off, and the open cell
on macOS and the BSDs is measured by no lane.

Read on the tree of this note (base `c72460b306`): **2,595 site lines in 186 files.** By crate:
`wz-session-core` 1,520 in 90 files, `wz-capi-pico` 443 in 47, `wz-capi-coop` 323 in 15,
`wz-runtime-coop` 162 in 15, `wz-capi-port` 79 in 13, `wz-session-mcu` 68 in 6. Left out as
modules a cooperative pico build does not compile: 850 lines of `wz-session-core` (the dissector,
the transport counters, shared memory, the raw-Ethernet and serial links, the passive reader, the
parity tables, namespaces, the scout responder, the logs of the analysis plane, among others),
`bounded.rs` and `slot_observer.rs` (the fixed-memory mechanism itself), and `wz-session-mcu`'s
in-memory test network and heap admin node.

## 2. The mechanism is the one the MCU images already use

Nothing here invents a second fixed-memory mechanism. What exists, and is reused:

- **The storage policy** (`crates/wz-session-core/src/bounded.rs`): a container names its backing
  as a type parameter, `Heap` (growable `Vec`, `String`) or `Static` (fixed arrays, a push past
  the capacity refused with `CapacityFull`), so a registry's algorithm exists once and the
  backing is the instantiation. The selectors `bounded-heapless`, `tx-lend-only` and
  `session-slot` (`crates/wz-session-core/Cargo.toml`) make a session's state fixed in size, its
  frames encoded into slots a link lends, and its tables per session.
- **The forms with no copy**: decoding in place (`query/in_place.rs`, `pubsub/in_place.rs`),
  frames encoded into a slot the link lends (`crates/wz-runtime-coop/src/link_storage.rs`,
  `TxStore`), a link's buffers handed in as parameters (`IpDriver`, shared by both profiles), the
  reassembly pool generated with a fixed size (`out/wz-runtime-coop/reassembly_pool_mcu.rs`).
- **The task and timer tables** (`executor.rs`, `timer.rs`, `local.rs` of `wz-runtime-coop`):
  one executor for both profiles, its tasks and timers in tables that lie in a `static` the image
  declares (`RuntimeCell`), are reserved when the runtime is made (`CoopRuntime::reserved`,
  `RuntimeRows`) or grow on demand (`CoopRuntime::new`); a waker is a reference to its task's
  cell.
- **The ABI's object pools** (`crates/wz-capi-pico/src/object_pool.rs`, `object_slot.rs`): one
  pool per kind of handle object, slot classes from 16 bytes to 16 KiB, a full pool answering
  `_Z_ERR_SYSTEM_OUT_OF_MEMORY` having declared or opened nothing, the counts held to the session
  limit that bounds each kind.
- **The limits and their bindings** (`deploy/wz-config.toml`, `[[limit]]`): 69 limits, each with
  its storage (`capacity`, `quota`, `both`) and when it binds on each profile
  (`binding_heap`, `binding_fixed`: `build`, `open`, `live`, `none`); the document's
  `zext/limits` states them by id (`crates/wz-session-core/src/policy_document.rs`).
- **The worst-memory rows** on the unlanded branch `poc-q4-worst-memory` (commits `f44a06b0a`,
  `3487efa2d`, `17dc471ea`; referred to, not merged here): `session_tables` computes rows per
  table from `SessionLimits` and each registry's `ROW_BYTES`, and `memory_basis` in
  `wz-capi-pico`'s `session.rs` adds the handle and each link's queue, buffer and reassembly.

**The one addition: storage lent at open.** The `Static` policy sizes a table at build (const
`N`); a C library whose limits come from the configuration document at `z_open` needs the size
at open. A third policy of `bounded.rs`, `Lent`: the same container over a slice of the session's
arena whose length is the limit the open resolved, with the build's `N` as the ceiling where the
limit has one. The algorithm, the refusal and its error are those of `Static`; only where the
array lives differs. In the limits' declaration this is `binding_fixed = "open"` for every limit
that sizes a pool of the C ABI: 36 limits bind `build` on the fixed profile today, 8 bind
`open`. The MCU images keep `Static`, and a later unit may express `Static` as `Lent` over a
static array if the measurement shows no cost.

## 3. The inventory, by kind of object

Sites are the site lines of section 1, files in the order of their count. A limit in backticks is
in `deploy/wz-config.toml` today; a NEW one is written in plain text and is added by the unit that
first needs it, with its pico-preset default (decision Q3 of the record: zenoh-pico's own constant
where pico has one, else a value stated with its reason).

| kind | site lines | files | where most of them are |
|------|----------:|------:|------------------------|
| pending queries and replies | 468 | 18 | `session-core` `query.rs`, `reply.rs`; `capi-pico` `query.rs`, `get.rs`, `querier.rs`, `cancellation.rs`; `capi-coop` `engine/query.rs`, `engine/get.rs`; `capi-port` `cancellation.rs` |
| session, faces, handshake | 374 | 21 | `capi-coop` `engine.rs`; `session-core` `session_actions.rs`, `reconnect.rs`, `face.rs`, `link_admission.rs`; `capi-pico` `session.rs` |
| entity tables | 361 | 17 | `session-core` `pubsub.rs`, `observer.rs`, `declare/*`; `capi-pico` `connectivity.rs`, `liveliness.rs`, `write_filter.rs`, `matching.rs`; `session-mcu` `client_node.rs`, `app_layer.rs` |
| batch buffers and links | 281 | 19 | `runtime-coop` `app_link.rs`, `ip_stack.rs`, `session_drive.rs`, `stream_link.rs`, `udp_link.rs`; `session-core` `link.rs`, `frame_encode.rs`, `drive.rs`, `inbound.rs` |
| configuration, document, locators | 229 | 9 | `session-core` `locator.rs`, `json5.rs`, `facilities.rs`, `limit_corpus.rs`, `policy_document.rs`; `capi-pico` `config.rs`, `device_requires.rs` |
| multicast group | 187 | 13 | `capi-coop` `engine/group.rs`, `host_group.rs`; `session-mcu` `group_drive.rs`, `group_drive/stage.rs`; `session-core` `multicast_*` |
| wire messages (owned forms) | 140 | 15 | `session-core` `network_message.rs`, `response_build.rs`, `put_payload.rs`, `ext_chain.rs`, `request_build.rs` |
| key expressions | 97 | 7 | `session-core` `shared_key_ids.rs`, `wireexpr_resolve.rs`; `capi-pico` `keyexpr.rs` |
| owned objects handed to the program | 86 | 11 | `capi-pico` `bytes.rs`, `string_array.rs`, `encoding.rs`; `session-core` `sample.rs` |
| history and replay caches | 64 | 6 | `capi-pico` `advanced.rs`, `replay_subscriber.rs`, `replay_publisher.rs` |
| runtime: tasks, timers, wakers | 54 | 9 | `runtime-coop` `local.rs`, `executor.rs`, `session_runtime.rs`, `runtime_impl.rs` |
| scouting | 50 | 6 | `session-core` `scouting_host.rs`; `capi-coop` `scout.rs`; `capi-pico` `scout.rs` |
| callbacks' closures, handlers, latches | 42 | 7 | `capi-pico` `ffi.rs`, `handlers.rs`; `session-core` `reply_sink.rs`, `decl_sink.rs`, `sink.rs` |
| admin space | 40 | 1 | `capi-pico` `admin_space.rs` |
| the port's vocabulary | 37 | 3 | `capi-port` `engine.rs`, `lib.rs` |
| catalog tables | 25 | 4 | `capi-pico` `message_payload.rs`, `message_catalog.rs`, `instance_key.rs`, `proto_file.rs` |
| end-to-end protection state | 20 | 5 | `capi-pico` `stream_supervision.rs`, `segment_sender.rs`, `e2e_receiver.rs`, `e2e_sender.rs` |
| peer-written tables | 20 | 7 | `session-core` `id_map.rs`, `declaration_sync.rs`, `peer_table.rs`, `declare/subscriber.rs` |
| observation (clock, snapshot, time base) | 16 | 6 | `capi-pico` `time_base.rs`; `capi-port` `observation/*` |
| fragment reassembly | 4 | 2 | `runtime-coop` `reassembly_rx.rs`; `session-core` `chain_staging.rs` |
| **total** | **2,595** | **186** | |

## 4. Each kind: bound, form, lifetime, refusal, lock

The concurrency rule is one for every kind and is stated once: **the session's arena and every
pool in it are touched only under the session's lock** (decision D8 of
`docs/capi-pico-on-coop-engine.md`: `host-lock` on a host, the image's critical section on an
MCU), and no C callback runs under it; **the process pools of section 4.1 are under the port's
`sync::Lock`**, as `object_pool.rs` already is. A slot is reached through a handle that carries
its generation, so a handle kept past its object's release is refused, never read.

### 4.1 Owned objects handed to the program

Samples, replies and queries the program holds (`z_sample_clone`, `z_reply_clone`, a query kept
past its callback), payload bytes (`bytes.rs`: `ByteBuf` over a shared `Block`), strings and
string arrays, encodings and their schema, owned key expressions not declared on a session, and
what a program makes before any session: its configs and the hellos it keeps.

- Bound: the counts of `zext_object_pool_counts_t` are limits: `HELD_SESSIONS`,
  `HELD_SAMPLES`, `HELD_REPLIES` and `HELD_QUERIES` (the entities take their session limits
  times `HELD_SESSIONS`), `HELD_CONFIGS`, `HELD_HELLOS` and the three counts of payload blocks
  for the bytes the payloads, strings and slices carry (an owned payload lies in its own value
  and takes no place of its own); NEW
  HELD_OBJECTS for the handles of strings, slices, string arrays and encodings and owned key
  expressions. One payload is at most the largest payload block, one key at most
  `MAX_KEYEXPR_BYTES`. The C struct
  stays the door that states them in C.
- Form: the per-kind object pools for the objects (`crate::process_pool`), each slot the
  smallest of the reported sizes (16 bytes to 16 KiB) that holds its object, or for an object past
  them (a config of the build's text) the object's own size; the bytes in one area beside the
  pools, a buddy allocator of power-of-two blocks from 32 bytes, a payload taking the smallest
  that holds its bytes and a 16-byte head. A payload is shared by the count in its block's head,
  not by `Arc`; a hello the program keeps holds its locators' text inline in its slot.
- Lifetime: process pools reserved at the library's first call (decision Q1 of the record),
  in one block of the memory a session's arena is reserved from (section 5): a host's fresh
  pages, never the program's `malloc`, and an image's heap; a slot is returned by the drop of
  the owned object, from any thread.
- Exhausted: the call that would make or copy the object answers `_Z_ERR_SYSTEM_OUT_OF_MEMORY` and
  leaves the source untouched. A sample delivered to a callback is a loan of the delivery lane
  (4.10) and takes no slot unless the program clones it.

### 4.2 Key expressions

`DeclaredKeyexpr` (a `String` and an `Arc<WireDeclaration>`), the key of every entity, the
port's `keyexpr: String` arguments, `format!` joins and concatenations, the peer's aliases
(`wireexpr_resolve.rs`), the shared key ids (`shared_key_ids.rs`).

- Bound: `MAX_KEYEXPR_BYTES` per key; `MAX_PEER_KEYEXPR_ALIASES` per face;
  `MAX_SHARED_KEY_IDS`; NEW MAX_DECLARED_KEYEXPRS per session (`z_declare_keyexpr`).
- Form: a key is a bounded string inline in the row that owns it (the entity's, the alias's), as
  the fixed profile's registries already hold it; the port takes `&str` and the engine copies into
  the row; a join or a concatenation writes into the destination's bounded string.
- Lifetime: the owning row's.
- Exhausted: a key longer than `MAX_KEYEXPR_BYTES` is refused with `Z_EINVAL` (a value this build
  cannot take); a table past its count with `_Z_ERR_SYSTEM_OUT_OF_MEMORY`; a peer's alias
  past its table is refused and counted, as the session core does today.

### 4.3 Entity tables

The cooperative engine's `Core` tables (`subscribers`, `keyexprs`, `filters`, `interests`,
`matches`, `queryables`, `tokens`, `live_subs`, all `Vec`), the observer's registries, the
ABI's write filters, matching listeners, declaration watchers and connectivity listeners.

- Bound: `MAX_SUBSCRIPTIONS`, `MAX_QUERYABLES`, `MAX_LOCAL_TOKENS`,
  `MAX_LIVELINESS_SUBSCRIPTIONS`, `MAX_DECL_OBSERVERS`, `MATCH_MEMO_SLOTS` (with
  `MATCH_MEMO_KEY_BYTES`); NEW MAX_PUBLISHERS, MAX_QUERIERS (each holds a write filter and its
  interest), MAX_MATCHING_LISTENERS, MAX_CONNECTIVITY_LISTENERS.
- Form: `Lent` tables in the session arena; an entity's id is its slot and generation.
- Lifetime: declare to undeclare; the session's close releases every row.
- Exhausted: the declaration answers `_Z_ERR_SYSTEM_OUT_OF_MEMORY` having sent nothing (the
  registries already refuse with `TableFull` past a stated quota, `crates/wz-session-core/src/limits.rs`).

### 4.4 Pending queries and replies

Requester side: a get's legs, the reply gate, the reply callback (`Arc<CReplyClosure>`), the
cancellation token's handlers (`BTreeMap<u64, Box<dyn FnOnce>>`), the observer's pending entries.
Answering side: every query is held on the cooperative engine (`OwnedQuery`: key, parameters,
payload, attachment), its Final owed until the hold is dropped; the replies a queryable stages.

- Bound: `MAX_PENDING_QUERIES`, `QUERIER_MAX_PENDING_QUERIES`, `MAX_PENDING_LIVELINESS_GETS`,
  `MAX_PENDING_FINALS` (held queries), `MAX_PENDING_REPLIES`, `MAX_REPLY_PAYLOAD_BYTES`,
  `QUERY_PARAMETERS_MAX_BYTES`, `QUERY_ATTACHMENT_MAX_BYTES`, `MAX_MULTICAST_REPLIES`; a query's
  payload at most `PICO_FRAG_MAX_BYTES`. The three whose 0 is no bound need a finite value
  (record, section 3).
- Form: `Lent` tables; one table of pending gets for each face the session may hold, lent at open
  and taken by a face when it comes (a face dialled past the faces the config admits reserves its
  own from the session's memory); the held queries' Finals in a fixed table of the query plane,
  `MAX_PENDING_FINALS` rows resolved at open, as the plane is shared outside the session's lock; a
  held query's bytes in a per-session block pool of the query's own rows (each row sized by the
  parameter, attachment and payload limits); a cancellation token is a slot of the get's row with
  a fixed number of handlers (one leg on the cooperative engine).
- Lifetime: a get from `z_get` to its last reply's drop or its deadline; a held query from its
  dispatch to the drop of the program's hold.
- Exhausted: `z_get` answers `_Z_ERR_SYSTEM_OUT_OF_MEMORY` having sent nothing; a query that
  finds no held-query row is answered with its Final at once and counted (the request is not left
  without an end); a reply past `MAX_PENDING_REPLIES` is refused to the replier, as the session
  core does today.

### 4.5 Peer-written tables

What a face's peer declares: its subscribers, queryables and tokens, its aliases, its interests,
the declarations owed it (`id_map.rs`, `declaration_sync.rs`, `peer_table.rs`,
`declare/subscriber.rs`, `declare/queryable.rs`).

- Bound: `MAX_REMOTE_DECLS`, `MAX_PEER_KEYEXPR_ALIASES`, `MAX_INBOUND_SUB_INTERESTS`,
  `LINK_NOTED_REQUESTS`, each per face; and what the faces together hold
  of the first three, `SESSION_MAX_REMOTE_DECLS`, `SESSION_MAX_PEER_KEYEXPR_ALIASES`,
  `SESSION_MAX_INBOUND_SUB_INTERESTS` (section 9.6).
- Form: the fixed profile's split already holds them per session (`PeerTables`,
  `docs/no-heap-multi-session.md` section 2). Here what is owed to a peer (the `Final`s owed to its
  queries) is `Lent` tables in the face's part of the arena, and the answers to its interests are
  written where they are read, in no row; its reply stage is lent no row, as this engine's queryable answers into a stage of its
  own. What a peer writes by its own choice (its aliases, its subscribers, queryables and tokens
  and the repeats of them, its interests) is laid out by how many faces the session holds
  (`crates/wz-session-core/src/row_pool.rs`). A session of many faces lends one pool of each row
  kind: a slab of rows, a free list through the rows no face holds, each row carrying a `u16` link
  and a `u16` generation beside its item's fields, so a handle kept past its row's return names
  nothing, and the pool's state `u16` counters; a pool names at most 0x7FFE rows, which the open
  holds its limits to. A face's table is a list of the rows its peer holds, at most the bound of
  one peer (`PooledIdMap`, `PooledRows`), and a lookup walks that face's rows as the scan of an
  inline table did. A session of one face (a client, dial-only) shares with no one: each of its
  tables takes a span of its own of that face's bound, laid out as the inline table laid its rows
  out, with no link and no pool state. An own span is not copied: the session's pools hand it to
  the first face's tables that ask and to no others, so no two tables lay rows over each other.
  What a pool and a table do to their rows (the free list, the links, a walk, a removal and the
  compaction of an own span, a clear, carving spans) is one untyped core that knows a row kind
  only as values (its bytes and alignment in either layout, where a pool's row keeps its link, how
  its item is dropped), compiled once for every kind and every bound and kept out of line; a row
  kind is a thin typed wrapper that writes, reads and lends its item, and every `unsafe` of the
  pools lies in that one module. The pools are a build's choice (`wz-session-core`'s
  `peer-row-pools`, named by the engine's `listen` and `group`): a build that holds one face
  (pico's client) keeps those tables inline at one peer's bound in the face's tables, lends no
  pool and no span, and links none of the pools' code.
- Lifetime: the face's; a lost link takes them with it (the observer's link-loss flush), and a face
  that goes gives its rows back to the pools, one step each and no other face's.
- Exhausted: the peer's declaration is refused and counted, whether its face's table is at the
  bound of one peer or the session's pool has no row left (which the pool counts too); no call of
  the program sees it.

### 4.6 Session, faces, handshake

The engine's `Core` (faces, listeners, groups, admission), `McuActions` behind `Rc`, the link
admission registry, reconnect state, the handshake's cookie and signing key, the zid, the
`Arc<CoopEngine>` the ABI holds (its drive, a `Box<dyn SessionDrive>` until U10, is that `Arc`).

- Bound: one dial face; `MAX_FACES` for a listening session (default 1,000, zenoh's
  `max_sessions`; 10 at the pico preset) and `MAX_ACCEPT_PENDING` (default 100; 1 at the pico
  preset), which `CoopConfig::max_faces` and `accept_pending` are held to (section 9.6);
  `MAX_STATIC_CONNECT` endpoints, each at most `MAX_LOCATOR_LEN`; `HANDSHAKE_COOKIE_BYTES`.
- Form: the session object is a slot of the process session pool (`object_pool.rs` already has
  the kind); its arena holds the faces in a `Lent` table; references between the session's parts
  are indices into it, not `Rc`.
- Lifetime: `z_open` to `z_close`; the arena is returned when the session is closed and no
  object lent from it is held (a sample loaned to a callback is not held past it).
- Exhausted: `z_open` answers `_Z_ERR_SYSTEM_OUT_OF_MEMORY` when the arena cannot be reserved,
  having dialled nothing; a connection past MAX_FACES is closed unread, as
  `a_connection_past_max_faces_is_closed_unread` holds, and one past MAX_ACCEPT_PENDING is not
  taken off its port: it waits in the stack's queue of connections until a handshake ends, as
  `a_connection_past_accept_pending_waits_on_its_port_until_a_handshake_ends` holds.

### 4.7 Batch buffers and links

Each link's receive buffer (`vec![0u8; rx_capacity]`), its transmit storage (`HeapTx`), the
frames built on the heap (`frame_encode.rs`), the received frame copied out (`RxFrame::new(batch.to_vec())`
in `stream_link.rs`), the program-supplied transport's queues (`app_link.rs`), the TLS channel.

- Bound: `PICO_UNICAST_BATCH_BYTES` (the batch; each buffer and slot is the larger of it and the
  room of the widest handshake message, `LINK_HANDSHAKE_BYTES` in `crates/wz-capi-coop/src/arena.rs`,
  as the handshake is sent before any batch is negotiated), `PICO_TX_QUEUE_SIZE` (batches per priority),
  `APP_LINK_QUEUE_BYTES`, `DATAGRAM_FRAGMENT_BURST`; the TLS channel keeps its own arena
  (`wz-tls-mbedtls`), sized by its build.
- Form: the link's buffers are slices of the face's part of the arena, handed to `IpDriver` as
  its parameters already are; every frame is encoded into a lent slot (`tx-lend-only`, named by
  the C ABI's final build and never by a library's dependency line, as the feature's own note in
  `crates/wz-session-core/Cargo.toml` requires); a received batch is read in place.
- Lifetime: the face's.
- Exhausted: a send that finds no slot is refused and counted (`tx-lend-only`), and `z_put`
  answers the code this ABI gives a failed send today.

### 4.8 Wire messages

Owned message forms: `NetworkMessage::Push(Box<Push>)`, payloads and extensions as `Vec`
(`put_payload.rs`, `ext_chain.rs`), the request and response builders.

- Bound: the batch, `PICO_FRAG_MAX_BYTES`.
- Form: none of its own: a message is read in place from the batch it arrived in and written into
  the slot it leaves in. This kind goes to zero by the in-place forms, not by a pool.
- Lifetime: one step of the engine.
- Exhausted: nothing to exhaust.

### 4.9 Fragment reassembly

- Bound: `PICO_FRAG_MAX_BYTES`, for each of the two reliabilities a link rejoins apart (the
  memory rows of `poc-q4-worst-memory` count it so).
- Form: the generated pool (`reassembly_pool_mcu.rs`), its storage lent from the face's arena
  instead of `Box<ReassemblyPoolMcu>`.
- Exhausted: a chain longer than the bound is dropped and counted, as today.

### 4.10 The delivery lane

The engine queues what it hands out after its lock (D8): `samples`, `matching`, liveliness
samples, held queries, get events, handed publish legs (`VecDeque` each, with owned keys and
payloads).

- Bound: `DELIVERY_LANE_EVENTS`, `DELIVERY_LANE_BYTES` (the session's lane rather than an
  offloaded subscriber's: the scope moves from entity to session for this use).
- Form: one byte ring per session, the delivery lane's own form (a sample that does not fit
  before the end skips to the start and stays in one piece), each event a header and its bytes; a
  callback gets a view of its event in the ring.
- Lifetime: from the dispatch that queued it to the return of the callback it was handed to.
- Exhausted: as the event's congestion control says (decision Q4 of the record): for reliable,
  blocking traffic the engine stops reading the link until the lane drains, so the transport's
  flow control holds the sender; drop-policy and best-effort traffic is dropped and counted.
- Where it stands: the subscribers' samples are in the lane (`crates/wz-capi-coop/src/lane.rs`,
  a span of the arena, `DELIVERY_LANE_BYTES` under the build's), and each link is read only while
  the lane can take a whole batch of it (`LaneGate`); the matching changes are a fixed table of one
  row per listener. A sample that holds its sender and still finds no room (a batch whose samples
  take more than its own length: a key resolved longer than it travelled, a sample many
  subscribers take) is counted apart (`LaneCounts::held_over`). Still queued on the heap: the
  liveliness samples, the held queries, the get events and the handed publish legs, which take
  their own records of the same lane next. Until the reassembly of 4.9 is bounded, a sample longer
  than `DELIVERY_LANE_BYTES` that a link rejoins is refused at the lane; the pico preset states a
  lane at least as long as the longest message its links rejoin.

### 4.11 Runtime: tasks, timers, wakers

The session's tasks (one for each face, each group face), the deadlines they wait on, the ticker's
jobs. Before U11 the heap profile boxed each task's future and gave it an `Rc` join state and
two `Arc<AtomicBool>` flags, and its timers grew a `BinaryHeap`; the executor is now one for both
profiles (`executor.rs`, `timer.rs`), and a spawn writes the future into a cell of the table.

- Bound: `MAX_TASKS` and `MAX_TIMERS`, per session (`RuntimeRows`); the bytes of a link's cell
  are those of the task a link's session runs as (`RouterSessionTask`), a constant of its types
  and no limit; `MAX_TICKERS` for the ticker's jobs.
- Form: a table of task cells and one of timer entries, reserved when the runtime is made
  (`CoopRuntime::reserved`), one block for the cells; a waker points at its task's cell and holds
  a count on the table (no allocation), so a waker kept past the session still points at memory.
  A grown table (`CoopRuntime::new`) keeps each cell's bytes for the next task that fits them, so
  it allocates only when the session holds more tasks or deadlines at once than it ever did.
- Exhausted: the engine reserves its runtime at open (`CoopRuntime::opening`): a cell for each
  link its config admits (the dial role's, each face `max_faces` admits, each handshake
  `accept_pending` admits) in the bytes of a link's session task, and a cell added while the open
  lasts for each group it joins, together at most `MAX_TASKS`; the open seals the table once it
  is over. An open whose link or group finds no cell answers `_Z_ERR_SYSTEM_OUT_OF_MEMORY`
  (`OpenError::NoTask`); a link accepted after it is closed unread, as one past `max_faces` is;
  a sleep past `MAX_TIMERS` is refused an entry, counted, and ends by polling; a periodic job
  past `MAX_TICKERS` is refused, as an engine with no periodic jobs refuses it.

### 4.12 Callbacks' closures, handlers, latches

The port's sink factories (`Arc<dyn Fn() -> Box<dyn FnMut(..)>>`), `Arc<CClosure>`, `RcBlock`,
the FIFO and ring channels (`handlers.rs`), `ReleaseLatch` and `LatchList`, the sets of threads
inside a callback (`IN_CALLBACK`, `delivering`).

- Bound: a C closure is three words (context, call, drop); a channel's capacity is stated by the
  program at its creation, from NEW CHANNEL_SLOTS (process); the latches follow their entities.
- Form: the closure triple stored by value in its entity's row, its kinds a closed enum instead of
  a boxed trait object (the fixed profile's `Requesters` already names this: "a closed enum makes
  them allocation-free"); a channel's ring in the process block pool; a latch in its entity's row;
  the in-callback mark a thread-local of the OS layer instead of a shared `Vec`.
- Exhausted: a channel past CHANNEL_SLOTS answers `_Z_ERR_SYSTEM_OUT_OF_MEMORY` at its creation.

### 4.13 Configuration, document, locators

`ConfigState` (`BTreeMap<u8, String>`), the JSON5 reader building a tree of `String`s, the
policy document's statements (`Vec<LimitStatement>`), locator parsing into owned forms, the
device-requirements door's facilities, TLS material.

- Bound: `CONFIG_ENTRIES` numbered keys and `CONFIG_TEXT_BYTES` of value text per config
  (pico preset 8 and 256; the defaults, 32 and 16,384, hold every key zenoh-pico defines and the
  five inline certificates and keys of its TLS example); NEW CONFIG_DOCUMENT_DEPTH for the
  document; `MAX_LOCATOR_LEN`.
- Form: a config is one object of the build's size: a table of its keys and one text their values
  lie in, NUL-terminated, written in place by `z_config_default` and `z_config_clone`
  (`crates/wz-capi-pico/src/config.rs`, `ConfigEntries`). A key's new value is written over its
  old place when it fits there (zenoh-pico frees the value it replaces), the last place grows into
  the free text, and otherwise the value goes after the last place; a value's place never moves, so
  the pointer `zp_config_get` lends stays valid while the config lives and the key is not inserted
  again. The policy statements of `zext_config_set_policy` and `zext_config_set_profile` are the
  build's own ids (`PolicyStatements`, a row per policy), found by the door, so they hold no text
  of their own. The document is walked once by the no-heap lexer (`json5_lex::Lexer`), at most
  `CONFIG_DOCUMENT_DEPTH` deep (default 16; zenoh's reference document nests 7), and its `wz`
  member is written straight into rows of the build's ids (`DocumentRows`: the profile, a row per
  policy, a row per limit of a session), which `policy_document::resolve_layers_under` composes as
  `resolve_document_under` composes a tree; `zext/key-ids` is read where it lies by the same lexer
  into the rows of its entries (`shared_key_ids::read_member_in`), by the rules of the tree reader
  the other ABIs read it with, which a test holds the two to. The dictionary those rows make is
  the one an open is handed (`KeyIdsAtOpen`), shared by the session's links behind an `Arc` and
  made before the open. A locator is parsed into borrowed fields. The object itself is a slot of
  the process pools (`Kind::Config` of `object_slot.rs`, `HELD_CONFIGS` of them, each the
  config's own size), which a pico program's first config reserves, so the config allocates
  nothing; a full pool refuses `z_config_default` and `z_config_clone` with
  `_Z_ERR_SYSTEM_OUT_OF_MEMORY` and leaves the config null.
- Lifetime: a config from `z_config_default` to its move into `z_open` or its drop.
- Exhausted: `zp_config_insert` of a new key past the rows or a value past the text answers
  `_Z_ERR_CONFIG_FAILED_INSERT` (-95), zenoh-pico's code for an insert it could not make
  (`vendor/zenoh-pico/src/protocol/config.c` @ `ret = _Z_ERR_CONFIG_FAILED_INSERT;`), and the
  config keeps what it held; a policy, value or profile the build does not have is refused at its
  door with `Z_ERR_CONFIG_INVALID_VALUE`, the code the open's resolution gives it; a document
  deeper than its bound is refused at its door with the same.

### 4.14 Multicast group

The group face's state (`Rc<RefCell<Vec<PeerFacts>>>`, the announced declarations, the
keyexpr answers), the group transport, the members' reassembly.

- Bound: NEW MAX_GROUPS, NEW MAX_GROUP_MEMBERS (the tokio engine's `GROUP_FACE_ROWS`, 32, is the
  pico preset's value, `docs/upstream-parity.md` section 7), `MAX_MULTICAST_REPLIES`,
  `PICO_MULTICAST_BATCH_BYTES`; per member the per-peer bounds of `multicast_dispatch.rs`.
- Form: the fixed profile's group (`slot_group.rs`, its members a const `MEMBERS`) with its
  tables `Lent`.
- Exhausted: a Join past MAX_GROUP_MEMBERS is refused and counted, as the tokio engine's is.

### 4.15 History and replay caches; end-to-end state; catalogs; scouting; admin; observation

The planes of the unstable API and scouting, each its own unit (section 6, U15):

- **History and replay** (advanced publisher's cache, subscriber's miss detection):
  `REPLAY_DEPTH_MAX` samples per publisher, NEW REPLAY_CACHE_BYTES for their bytes, NEW
  MAX_ADVANCED_SOURCES per subscriber; a ring per publisher; the oldest sample leaves when the
  ring is full, as a cache of that depth does.
- **End-to-end protection**: `E2E_SENDER_SLOTS`, `E2E_SUPERVISED_STREAMS`,
  `SUPERVISION_CHECKPOINTS`; fixed tables. The last two are limits of the process's runtime
  (`zext_runtime_limits_apply_document`, stated before the first such machine is made), lent under the
  build's values (`ProcessRows`, `wz-session-core` `process_limits.rs`); a stream past them is
  refused at its door with `_Z_ERR_SYSTEM_OUT_OF_MEMORY`.
- **Catalogs**: `MESSAGE_CATALOG_ENTRIES` and `CATALOG_REPLAY_DEPTH_MAX` (the process's runtime, as
  above), `INSTANCE_KEY_FIELDS`,
  `INSTANCES_PER_MESSAGE`; a schema text read into the process block pool; past them, refused at
  the door.
- **Scouting**: NEW MAX_SCOUT_HELLOS per window and each Hello's locators at most
  `MAX_ADMIN_LOCATORS`; a Hello is handed to the callback from a buffer of the window and not kept.
  The ABI's half is done: the hello the callback reads lends the scouted Hello's own strings
  through a table of `MAX_ADMIN_LOCATORS` views on the delivering frame (`lend_hello`,
  `StringArrayState::lent`), so a delivery copies nothing, and the scout reads its config's keys
  in place; a Hello with more locators than the table is handed through copies, and
  `z_hello_clone` owns copies. The window's half: a cooperative window records its Hellos in a
  table (`HelloTable` in `crates/wz-session-core/src/scouting_host/hello_table.rs`) over bytes
  its host lends, at most `MAX_SCOUT_HELLOS` of them: its marks (where each Hello ends, what it
  counted) lie at the head of the bytes, and it reads each datagram into the free bytes after its
  Hellos, and a Hello it takes stays there as it arrived, so no read buffer lies beside the table,
  no Hello is copied and zeroing the bytes is all a table of none needs. It keeps the marks in 16
  bits, so `SCOUT_RECORD_BYTES` and `MAX_SCOUT_HELLOS` are held to 65,535 by Kconfig and by the
  build. A datagram longer than the bytes left is read cut short; a Hello
  cut so, or past the count, is counted (`HelloTable::refused`), and the Hellos are lent to the
  callback newest first (`deliver_in_upstream_order`). The pico C ABI lends the table
  `SCOUT_RECORD_BYTES`, by default the build's `PICO_MULTICAST_BATCH_BYTES`, the batch zenoh-pico
  reads a scout into, in storage lent for the scout's call alone (`window::storage` in
  `crates/wz-capi-pico/src/scout.rs`): `z_scout`'s own frame, or memory the program lends
  `zext_scout_in`, whose size `zext_scout_storage_size` answers. The library keeps no table of its own, so no image carries a
  scout's memory past a scout, and two scouts, on two threads or one asked from inside another's
  callback, run over two storages and wait for nothing (`docs/design/zext-session-edges.md`,
  2). Reading in place took `z_scout`'s frame from 39,096 bytes to about 4,000 (x86-64, the
  default limits), where it had held a read buffer of the largest datagram and a row of every Hello, for
  15 bytes more of `pico-api-coop-nostd` and none of the other judged images: the window's read
  is one body out of line that the scout and the open's lookup share, where each had its own loop
  over a buffer. The trade, a stack a microcontroller sizes for its worst call against 15 bytes of
  flash, was taken on 2026-12-12. The Rust
  preset's window (`ScoutingActions::new`, the tokio engine) keeps zenoh's collection on the
  heap, with no bound. A cooperative window allocates nothing: its state (`ScoutingActions`)
  lies in the place it is built in beside its machine, which reaches it by pointer and not
  through an `Arc` (`ScoutWindowPlace::build_over`); the Scout it stages is a frame of its own
  (`ScoutFrame`); what it discovered is read from the table's rows; the datagrams it drops are
  counted by verdict (`IgnoredCounts`) and not listed. What still allocates is
  `scout_first`'s owned Hello, which `z_open`'s lookup takes its locators from.
- **Admin space**: `MAX_ADMIN_REPLY_BYTES`, `MAX_ADMIN_LOCATORS`, `MAX_ADMIN_SESSION_LINKS`; the
  fixed profile's admin rows (`adminspace-fixed`, `wz-session-mcu`'s `admin_fixed`) replace the
  growable node; a reply past its buffer is an error reply, as there.
- **Observation**: `EVENT_RING_SLOTS`, `EVENT_RECORD_ARGS`, `SNAPSHOT_HISTOGRAM_BUCKETS`,
  `CLOCK_SOURCES`; the rings and records of `wz-node-time` (17 site lines, outside the counted
  scope of section 1) are read by this unit; the doors' copies go to the caller's buffer.
- **The registry of the session's links** (`transport-stats` with `admin-space`): open. A session
  that keeps no registry makes no partition of one for a link, so its redial takes no memory; the
  pico C ABI never keeps one. A session that keeps one (`SessionStats::registry`) still takes memory
  after the open: each link dialled again makes a partition, and the registry
  (`FaceStats` in `crates/wz-capi-coop/src/engine/face_stats.rs` over `StatsRegistry`) holds each
  lost link's until a read past the collection delay retires it, so what it holds grows with the
  redials between two reads. No family of `deploy/no_heap_ratchet.json` measures it.

### 4.16 Text of errors and diagnostics

Not a kind of object but a rule over all of them: `OpenError::Unreachable(format!(..))`,
`Listen(String)`, `Group(String)` and their kin carry text built on the heap. They become typed
reasons with static text; the C ABI returns codes and never showed the text.

## 5. The reservation at open, and the worst-memory report

A session's arena is one block reserved by `z_open` before it dials, from the OS layer (a page
reservation on a host, a region the image places on an MCU), never from a global allocator. Its
size is a function of the limits the open resolved and nothing else:

```
arena = handle
      + F x face
      + entities + pending + lane + runtime + groups

face     = batch_rx + PICO_TX_QUEUE_SIZE(all priorities) x PICO_UNICAST_BATCH_BYTES
         + 2 x PICO_FRAG_MAX_BYTES
         + MAX_REMOTE_DECLS x row(decl) x tables
         + MAX_PEER_KEYEXPR_ALIASES x (row(alias) + MAX_KEYEXPR_BYTES)
         + MAX_INBOUND_SUB_INTERESTS x row(interest)
         + LINK_NOTED_REQUESTS x row(noted) + HANDSHAKE_COOKIE_BYTES + machine
entities = sum over each entity table T of count(T) x (row(T) + MAX_KEYEXPR_BYTES)
         + MAX_DECLARED_KEYEXPRS x (row + MAX_KEYEXPR_BYTES)
         + MATCH_MEMO_SLOTS x (row + MATCH_MEMO_KEY_BYTES)
pending  = MAX_PENDING_QUERIES x row(get) + MAX_PENDING_LIVELINESS_GETS x row(lget)
         + MAX_PENDING_FINALS x (row(held) + MAX_KEYEXPR_BYTES + QUERY_PARAMETERS_MAX_BYTES
                                 + QUERY_ATTACHMENT_MAX_BYTES + PICO_FRAG_MAX_BYTES)
         + MAX_PENDING_REPLIES x (row(reply) + MAX_REPLY_PAYLOAD_BYTES)
lane     = DELIVERY_LANE_BYTES + DELIVERY_LANE_EVENTS x row(event)
runtime  = MAX_TASKS x cell(task) + MAX_TIMERS x row(timer)
groups   = MAX_GROUPS x (MAX_GROUP_MEMBERS x member + MAX_MULTICAST_REPLIES x row
                         + 2 x PICO_MULTICAST_BATCH_BYTES)
F        = 1 for a session that only dials; 1 + MAX_FACES + MAX_ACCEPT_PENDING for one that listens
```

`row(T)` is the registry's own `ROW_BYTES` (the branch states it per registry) and the capacity
of a table is its limit, so the function is exact by construction: the arena is the worst case,
not an estimate of it. The process pools (4.1, 4.12, 4.13) are a second sum of the same shape,
reserved once, at the library's first call (decision Q1; a reservation door is an addition,
never required).

**The report is the reservation.** One layout serves both: `z_open` reserves its total, and
`zext_session_get_memory` reports the rows of that layout, kept by the engine that reserved it
(`crates/wz-capi-coop/src/held_memory.rs`), `enforced` 1 by construction. A test opens a session,
fills every table to its limit and holds the arena's high-water mark to the reservation, and
others hold the report's total to the bytes the open asked its memory and the host for.

## 6. The conversion units

One unit at a time, each a worker's commit set, each moving one family of the P2 ratchet
(`deploy/no_heap_ratchet.json`) to zero or laying what the next needs. The families are those of
`allocation_faults.rs` (`z_open`, `z_declare_subscriber`, `z_declare_queryable`,
`z_declare_publisher`, `z_put`, `z_get`), the traffic between open sessions (a put received, a
reply received, a query answered, an idle step), and the objects the program makes (owned values,
liveliness, group, close); the gate's worker fixes their keys. Every unit's tests include: each
table it moves filled to its limit and refused at one more with the code of section 4, nothing
left behind by the refusal, and the family's count in the ratchet's instrument; the behaviour
suites (C1co, Layer Z) unchanged.

1. **U0. The `Lent` policy and open binding.** `wz-session-core` `bounded.rs` (the policy),
   `limit_binding.rs` and the limits' declaration (`binding_fixed = "open"`, the generator run by
   the main session), the arena type with its high-water mark. No family moves. Tests: every
   container's algorithm run on `Heap`, `Static` and `Lent`; a `Lent` table refuses at its
   open-time length below its build ceiling.
2. **U1. The arena and the reservation.** `wz-capi-coop` `engine.rs` (open computes and reserves),
   the rows a session reports (`held_memory.rs`), `wz-capi-pico`
   `session.rs`. Family: `z_open` (nothing beyond the reservation). Tests: the reservation
   equals the report; an open whose arena cannot be reserved answers the code and dials nothing.
3. **U2. Link buffers from the arena, frames into lent slots.** `wz-runtime-coop` `udp_link.rs`,
   `stream_link.rs`, `ip_stack.rs`, `link_storage.rs`, `session_drive.rs`; `tx-lend-only` for
   the C ABI build. Families: idle step, `z_put` (the send). Tests: a send with no free slot is
   refused and counted; the link reads into the arena's buffer.
4. **U3. Messages in place.** `wz-session-core` `network_message.rs`, `put_payload.rs`,
   `ext_chain.rs`, `response_build.rs`, `request_build.rs` and the `in_place` readers on the
   cooperative path; the query plane's `decode_one_record` conversions. Families: put received,
   reply received. Tests: a push and a reply dispatched with no allocation; the query case's text
   read before and after (record section 5).
5. **U4. The delivery lane.** `wz-capi-coop` `engine.rs` (`samples`, `matching`, `handed`),
   `engine/query.rs`, `engine/get.rs`, `engine/liveliness.rs`. Families: put received, reply
   received, query answered. Tests: a burst past the lane refused and counted; a callback that
   steps the session from inside itself still sees its event.
6. **U5. Entity tables.** `wz-capi-coop` `engine.rs` (`Core`'s tables), `engine/registry.rs`,
   `wz-session-core` `observer.rs`, `pubsub.rs`, `declare/*`, `wz-session-mcu`
   `client_node.rs`. Families: `z_declare_subscriber`, `z_declare_queryable`,
   `z_declare_publisher`. Tests: each table at its limit and one past it. The lent observer's
   watcher lists of what a peer declares (`remote_subscribers`, `remote_queryables`,
   `liveliness`) are lent at open too, `MAX_DECL_OBSERVERS` rows each (`binding_fixed = "open"`),
   one row of their spans in the arena's plan (`declaration watchers`).
7. **U6. Key expressions inline.** `wz-capi-pico` `keyexpr.rs`, `reply_keyexpr.rs`,
   `wz-capi-port` `lib.rs` (`WireKey`), `engine.rs` (`&str` arguments), `wz-session-core`
   `wireexpr_resolve.rs`, `shared_key_ids.rs`. Families: the declarations, `z_put`, `z_get`.
   Tests: a key one byte past `MAX_KEYEXPR_BYTES` refused; a join that would exceed it refused.
   Done in part: an object of the ABI keeps its key's text in the session's key arena, a block it
   holds through the port (`HeldKey`, `SessionKeys`, `SessionEngine::key_arena` in
   `wz-capi-port` `held_key.rs`), shared and let go of under the session's lock and read with
   none; a key a row of the engine's record keeps already is shared with it, so a publisher's key,
   its write filter's, its Interest's and the program's object take one block; a declared key's
   literal and a write filter's key are no copies of their own (`KeyText` in `wz-capi-pico`
   `keyexpr.rs`), and an Interest's row reads its form's rest of the key from its own key. A key
   the arena has no room for answers `_Z_ERR_SYSTEM_OUT_OF_MEMORY` having sent nothing, one past
   the session's `MAX_KEYEXPR_BYTES` `Z_EINVAL`. Tests: `held_key.rs` of the port,
   `tests/held_keys.rs` of `wz-capi-coop` (a cycle of holds and of declarations ten times past
   the arena gives every block back), `arena_key_tests` of `keyexpr.rs`. What is left is
   section 7's.
8. **U7. Closures by value.** `wz-capi-port` `lib.rs` (the sink factories), `wz-capi-pico`
   `ffi.rs`, `handlers.rs`, `matching.rs`, `write_filter.rs`, `wz-session-core` `sink.rs`,
   `reply_sink.rs`, `decl_sink.rs`, `query_sink.rs`. Families: the declarations. Tests: the drop
   of every closure runs exactly once on undeclare, on close and on a refused declaration.
9. **U8. Pending queries.** `wz-capi-pico` `get.rs`, `query.rs`, `querier.rs`,
   `cancellation.rs`, `wz-capi-port` `cancellation.rs`, `query.rs`, `wz-capi-coop`
   `engine/query.rs`, `engine/get.rs`, `wz-session-core` `query.rs`, `reply.rs`,
   `owed_replies.rs`. Families: `z_get`, query answered. Tests: a get past its table refused
   having sent nothing; a query with no held-query row answered with its Final at once. Its
   remainder done: a query's replies are staged nowhere. Each is written, as its queryable makes
   it, into the transmit slot of the link the query came in on under the session's lock
   (`Onward` in `engine/query.rs`, the link's `ResponseSink::send_reply_parts`), as zenoh-pico's
   `z_query_reply` sends at the call; a held query keeps its row of held Finals and no buffer of
   replies. The payload bound (`MAX_REPLY_PAYLOAD_BYTES`) still refuses a longer reply to its
   queryable; the count of replies to one query is bounded by nothing, as zenoh-pico's is not.
10. **U9. Handle objects and payloads from the process pools.** `wz-capi-pico` `object_slot.rs`
    (no heap fallback), `object_pool.rs` (reserved at the first call, decision Q1),
    `bytes.rs`, `string_array.rs`, `encoding.rs`, `config.rs`. Family: owned values. Tests:
    `z_bytes_copy_from_buf` past the largest payload block answers the code and leaves the source; every
    pool's count after a drop.
    Taken for the session: on the cooperative engine its handle lies in its own arena, not in a
    process pool (a table of HELD_SESSIONS places would be a count the program states nowhere for
    a library without the pool doors). `ArenaPlan::holding` adds the handle's place as the plan's
    last two rows, `CoopEngine::open_made_in` is handed its layout and lends it
    (`CoopDrive::handle_place`), `z_open` writes the handle there (`crate::session_place`) and
    `z_session_drop` moves it out before letting it go, the memory going back with the arena. A
    word beside the handle says whether the place holds it, so a copy of the owned session kept
    past its drop is refused, not read, for as long as the session's memory stands (a declared
    entity keeps it standing; past the last holder the copy names freed memory, as a copy of
    zenoh-pico's does). The tokio engine keeps `Slot::take`, and a build with the pool doors
    still reserves its session pool, which the cooperative engine does not use.
    Taken for the rest: the pools are apart from their doors. `src/process_pool.rs` holds them and
    is in every library without the tokio engine (`wz_process_pools`, set by `build.rs`), so a
    build without `unstable-api`, the speed matrix's and the release set's, has them and makes no
    allocation for its objects after its first; `object-pool` is only the doors
    (`zext_object_pool_*`), which still imply `unstable-api`, and on the tokio engine bring
    the pools with them. `Slot::take` has no heap fallback where the pools are. The config
    (`Kind::Config`, `HELD_CONFIGS`, a slot of its own size since the build's config is past
    the largest class) and a hello the program keeps (`Kind::Hello`, `HELD_HELLOS`: the hello, its
    lent array, `SCOUT_HELLO_LOCATORS` views and their text in one slot) are kinds of the pools,
    and so is an encoding (`Kind::Encoding`, `HELD_ENCODINGS`: its state and the room of its
    schema, `MAX_ENCODING_SCHEMA_BYTES`, in one slot, a longer schema refused with
    `_Z_ERR_SYSTEM_OUT_OF_MEMORY`): a put sends the moved encoding from its slot and a declared
    publisher keeps its own. An encoding of no schema is its well-known constant and takes no slot,
    as zenoh-pico allocates only for a schema, and a kept sample, reply or query copies its schema
    into the payloads' area with its other bytes.
    The bytes of payloads, strings and slices are blocks of one arena beside them, of
    `HELD_PAYLOAD_BYTES` bytes, its allocator's control among them (a TLSF allocator, each payload a
    block of its own bytes, refused only when no free block holds it; `bytes.rs` `Block` with its
    count in its head in place of `Arc<Backing>`; docs/size/steps/payload-arena.md); every constructor and copy is fallible and answers
    `_Z_ERR_SYSTEM_OUT_OF_MEMORY` with its output null, an alias's release run at once. A reply's and
    a query's payload and attachment are read where the view holds them, as a sample's were
    (the borrowed marshal), and copied only when kept past the callback. The doors' counts
    gained `configs` and `hellos`, and the three counts of payload blocks in place of
    `payload_bytes`, which is refused when not zero; a class reports the payload blocks of its size
    with the kinds' slots, and no class a slot past the largest. Tests: `process_pool::tests` (the
    smallest free block that holds a payload, a refusal counted in its class, a slot past the
    classes), `bytes::block_tests`, `object_pool_doors` ARM 4b (a copy no pool has a block for
    answers the code and leaves the source).
11. **U10. The port without heap types.** `wz-capi-port` `engine.rs`, `drive.rs`, `lib.rs`:
    methods returning `Vec` write into a caller's buffer, `Arc<dyn SessionEngine>` becomes the
    session's slot and generation, `Box<dyn SessionDrive>` the session object itself. Families:
    `z_open`, close. Tests: a handle kept past `z_close` is refused, not read.
    Taken: the cooperative engine hands its own `Arc` as the handle's drive (`CoopDrive`, kept by
    value in `PicoSessionHandle`, its drop the close), so the open makes no box for it; and every
    key a `SessionEngine` method takes is `&str`, so a declaration hands the engine its own text
    and the engine copies it into its key arena, where it was copied already. The tokio engine
    keeps its boxed drive, which holds its session's drop glue in its own crate. The peers are
    read one at a time (`next_peer`, `next_group_member`, walked by `each_peer` and
    `each_group_member`): each read takes the session and lets it go, and the identity is copied
    out before the C callback of `z_info_peers_zid` runs, so no callback runs under the lock and
    no list is made (a buffer of every face would be MAX_FACES rows on the stack); a Rust caller
    collects them through `PeerLists`. Left: the methods returning `Vec` that only the
    connectivity and admin planes and the Rust API read (`face_snapshots`, whose rows own their
    links' text, `listen_locators`, `linkstate_regions`, `keyexpr_declarations`).
    The dispatch is static where the build has one engine: the ABI's `Engine` is
    `CoopEngine<HostLinks, SessionClockOf>`, the links named as the open composes them
    (`ComposedLinks` over the host's, a secure channel and groups), and the handle's drive is
    `CoopDrive<L, C>`, whose operations call the engine's by name, so no table of the engine's
    functions is made and what the build never calls is not linked. A build with `app-transport`
    opens over the host's links or the program's: its drive is an enum of the two (`PicoDrive`),
    and its entities still keep the engine as the port's trait object, because the engine is made
    in its own `Arc` and an enum of two engines would be a second allocation; one engine type
    there needs the links to be one type (an enum of the two at `SessionLinks` and its pump, in
    `wz-runtime-coop`'s traits). The advanced subscriber's host and the periodic jobs are generic
    over the engine (`EngineSubscriber<E>`, `Ticker<T>`), so they take the ABI's `Engine` as
    it is; what keeps the trait object is the admin space's weak hold.
12. **U11. The static runtime under the engine.** `wz-runtime-coop` `local.rs`, `executor.rs`,
    `runtime_impl.rs`, `session_runtime.rs`, `wz-capi-coop` `engine/ticker.rs`. Family: idle
    step. Tests: the session's tasks placed at open; a timer table at its limit.
    Done in part. One executor for both profiles (`executor.rs`, `local.rs`, `join_handle.rs`):
    the slot profile's static table, a table reserved when the runtime is made
    (`CoopRuntime::reserved` over `RuntimeRows`: tasks, the bytes of a task's cell, timers) and
    a grown one (`CoopRuntime::new`); a spawn writes the future into a cell and its output after
    it, a waker is a reference to the cell, and none allocates where a cell or an entry is free.
    One timer table for both (`timer.rs`), reserved or grown the same way. The Zephyr OS layer's
    `k_mutex` and `k_condvar` are made in their owner's place, where they stay (`os::mutex_in`,
    `os::StaticMutex`), and its read-task record and stack come from a pool the image sizes
    (`CONFIG_WZ_OS_THREADS`), none from the kernel heap. Tests: `wz-runtime-coop` `table_tests` (a grown table spawns again with no
    allocation, a reserved runtime allocates when made and never after, each table refuses one
    past its rows, counted) and `static_tests`, unchanged, for the slot profile. The engine makes
    its runtime at open with `CoopRuntime::opening` over `RuntimeTables` (`MAX_TASKS`,
    `MAX_TIMERS`), a link's cell in the bytes of the session's named task (`RouterSessionTask`
    over `FaceDispatch`), and seals it when the open is over; the ticker's jobs are a table of
    `MAX_TICKERS` rows reserved at open. A local set's tasks go with its last handle, so a task
    that holds a handle of the runtime does not keep the runtime through its table. Remaining,
    each a seam of another unit: the link's readiness box and the read task's boxed body are the
    port's and the links' (U10, U2).
13. **U12. The group.** `wz-capi-coop` `engine/group.rs`, `host_group.rs`, `wz-session-mcu`
    `group_drive.rs`, `group_drive/stage.rs`, `wz-session-core` `multicast_*`. Family: group.
    Tests: a Join past MAX_GROUP_MEMBERS refused and counted.
14. **U13. Typed errors.** `wz-capi-coop` `engine.rs` (`OpenError`), `scout.rs`, `tls.rs`;
    `wz-session-core` `locator.rs`. Family: `z_open` on its failure paths. Tests: each failure
    answers its code with no allocation.
15. **U14. Configuration and the document.** `wz-capi-pico` `config.rs`, `config_policy.rs`,
    `wz-session-core` `policy_document.rs`, `json5.rs`. Family: owned values (the config),
    `config-document`. Done: the config's keys and values in a table and a text of the build's
    size (`CONFIG_ENTRIES`, `CONFIG_TEXT_BYTES`), written in place, an insert allocating nothing
    and a full one refused with zenoh-pico's `_Z_ERR_CONFIG_FAILED_INSERT`; the policy statements
    and the profile kept as the build's ids, so the open's composition borrows them and makes no
    list. Tests: an insert written over its old place, the last place grown in place, a value past
    the text and a key past the rows refused with the config kept, a clone apart from its source,
    the doors keeping the build's own ids. Done since: the document read with no tree into rows, at most
    `CONFIG_DOCUMENT_DEPTH` deep (the `config-document` row expected from 4 to 1, the config
    object; an estimate), `zext/key-ids` among it (`shared_key_ids::read_member_in`, held to the
    tree reader's verdicts by a test). Left: the config's slot in the process pools (U9).
16. **U15. The remaining planes, one commit set each.** Liveliness (`wz-capi-pico`
    `liveliness.rs`, `wz-capi-coop` `engine/liveliness.rs`), scouting (`scout.rs` of both,
    `scouting_host.rs`), connectivity, the admin space (`admin_space.rs` over `adminspace-fixed`),
    history and replay (`advanced*.rs`, `replay_*.rs`, `engine/replay.rs`), end-to-end, catalogs,
    observation. Family: each plane's own. Where each stands:
    - Scouting: both halves done (section 4.15): the window's table of rows and the lent hello,
      and the window's own state held in its place with the buffer its holder lends. Left: the
      locators `z_open` takes from a scout (`locators_by_scout`, a `Vec<String>` handed to the
      open, from `scout_first`'s owned Hello).
    - Liveliness: nothing of the `liveliness-token` and `liveliness-get` rows lies in
      `liveliness.rs` alone. A token's declaration takes the key's declaration
      (`DeclaredKeyexpr`, U6), the port's `String` key (`declare_liveliness_token_on_wire`, U10),
      the engine's row (U5) and the slot (U9); a liveliness subscriber adds the sink factory and its
      closures (`sample_sink`, `make_liveliness_callback`, `engine/liveliness.rs`, U7); a
      liveliness get adds the reply gate's key and the fan's legs (`crate::get`, U8). The plane
      follows those units; a liveliness get copies its key twice (`ke.to_owned()` and the gate's
      `clone`), once of which goes with U8's gate.
    - History and replay: done for the answer. The program's storage, sized by
      `zext_replay_publisher_storage_size`, holds past the rings an answer area (`AnswerArea`:
      the order of the cells, each frame's length, a copy of every frame and one frame's room for
      the release), aligned wherever the storage starts; one answer at a time copies into it under
      the cache's lock and replies after it, so an answer allocates nothing. zenoh-pico answers
      its cache the same way (one outbox held for the whole answer, the cache's lock only for the
      copy); zenoh-ext replies under a read lock of its cache, so its answers run side by side and
      a send waits for them. A query asked of the cache from inside a callback of its own answer,
      on the answering thread, would wait on that answer. The `replay` row's rounds put and do not answer, so the row does not move with it.
    - End-to-end and catalogs: the supervision's streams and the catalogs' entries are lent under
      the process's rows already (`ProcessRows`). In this crate their doors allocate the state's
      `Box<Mutex<..>>` when it is made (U9) and a refusal's text (`format!` and `to_string`
      before the copy into a `z_owned_string_t`, section 4.16, U13); the 24 allocations a round of
      the `e2e` row reads are not traced by this note.
    - Observation: the doors copy to the caller's buffer; the program time base's wait is the
      session's one wait, made with its open, which each read borrows and whose mark each look
      at the clock moves (`time_base.rs` `TimeBaseMoves::moved`), so a read makes none. An open
      over the program's transport after the session's (a dial again, a group joined again) waits
      on the one sleep set aside in the time base at the open, armed again in its place
      (`time_base.rs` `TimeBaseOpenSleep`), and a time base whose last hold goes returns to the
      place in its pool it took when it was made (`wz-node-time` `Pool::give_back`). What
      allocates after the open is the snapshot's JSON for the admin space (`latest_json`, a
      `String`, the admin space's row).
17. **U16. The flip.** `allocation_faults.rs`: `MEMORY_TAKEN_AT_OPEN` set from the build, so a
    failed allocation must be a named error and traffic must allocate nothing; every ratchet row
    locked at 0. The phase P2 ends here.

The order: U0 and U1 lay the ground; U2 to U4 are the traffic path, where the allocations per
message are and where a performance gain is expected; U5 to U8 the declarations and queries; U9 and
U10 the ABI's own objects; U11 to U15 the rest; U16 closes the phase.

## 7. The heap the C ABI build still links

What a cooperative C library still instantiates with the `Heap` policy, or on the heap, after the
units on the track so far (U0, U1, U2, U4 in part, U5 with the observer's watcher lists, U6 in part, U8, U9 in part,
U14 with the document's key ids, U15's scouting window and the time base's wait, the peer-written
tables of section 4.5, the links' reassembly of section 4.9 and U11, the Zephyr kernel objects and the hosts' half), read from the source and to be confirmed by the symbol diff of the library, and the
unit that takes each away. The process pools are in every such library, with or without their doors
(`object-pool`), so what U9 took is gone from a build without the unstable surface as well:

| what | where | taken away by |
|------|-------|---------------|
| the reply stage a held query is answered into (`ReplyStage::held_to`, the build's profile) | `wz-capi-coop` `engine.rs`, `engine/query.rs` | U8's remainder: the held query's row of the query plane |
| the keys canonized for the ABI's own key expressions (`canonize_keyexpr`, a `Heap` string) | `wz-capi-pico` `keyexpr.rs` | U6 |
| the held queries, get events and handed publish legs (`VecDeque`, owned keys and payloads) | `wz-capi-coop` `engine.rs`, `engine/query.rs`, `engine/get.rs` | U4's remainder |
| the faces' list, the keys the sample, reply and query marshals copy and the query marshal's parameters (their payloads and attachments are read where the view holds them), the closures | `engine/registry.rs` (`Vec<FaceTables>`), `wz-capi-pico` `pubsub.rs` (`SampleMarshal`), `get.rs` (`ReplyMarshal`), `query.rs` (`QueryMarshal`), the port's sink factories | 4.6, U9's borrowed marshal for the keys and parameters, U7 |
| the segment ends of a payload a writer appends whole payloads to (`ByteBuf::bounds`, a `Vec` that allocates on the first append), and the attachment a put's or an advanced put's options carry, copied into the `Vec` the options take (`take_moved_bytes_to_vec`) | `wz-capi-pico` `bytes.rs`, `serde.rs`, `pubsub.rs`, `advanced.rs`; `wz-session-core` `PublishOptions` | U9's remainder: the ends in the payload's block; options that read the attachment where it lies |
| what is left of an entity's own copies of its key: a declaration's `Arc<WireDeclaration>`, which every share of the key clones, and the anchor a subscriber's wire key keeps (an `Arc` of two shares of the keys, no copies of them now); a key that opens wild, held twice (the program's object's block and the record's row's, as the object is made before the row); a key the program builds with no session (`z_keyexpr_from_str`, `z_keyexpr_concat`, a clone of a view). The port's arguments are `&str` since U10, so no call makes a copy for the engine | `wz-capi-pico` `keyexpr.rs`, `pubsub.rs` | U6's remainder: the record's rows hold the declarations they name by count (the row of `MAX_DECLARED_KEYEXPRS` counts its holders already), which the publish leg handed to the next holder of a held session (`HandedLeg`) must take too though it is queued outside the session's lock, and the liveliness rows (`engine/liveliness.rs`) with them; U9 for a key of no session |
| each callback's `Arc<Mutex<..>>` in the engine's `targets`, and the `Vec` that holds them | `wz-capi-coop` `engine.rs` | U7 |
| a get's list of the faces it asks (`up_faces`, a `Vec` for each get) | `wz-capi-coop` `engine.rs` | U8's remainder |
| the handles of strings, slices, string arrays and payload writers (`Box<StringState>`, `Box<SliceState>`, `Box<StringArrayState>` and its entries, the writer's `Box<ByteBuf>`), and a hello lent to a scout's callback with more locators than `MAX_ADMIN_LOCATORS` | `wz-capi-pico` `bytes.rs`, `string_array.rs`, `serde.rs`, `scout.rs` | U9's remainder: their kinds in the process pools, counted by NEW HELD_OBJECTS; the lent hello's views in a table of `SCOUT_HELLO_LOCATORS` |
| the Hello a scout hands `z_open`'s lookup (`scout_first`'s `ScoutedHello`, its locators a `Vec<String>`) | `wz-capi-coop` `scout.rs`, `scout_datagram.rs`; `wz-capi-pico` `scout.rs` (`locators_by_scout`) | U15's remainder: the open's locators borrowed from the table's row. A host window's members, the set it waits on and the addresses it asks by take no allocation (`docs/c-abi-migration/feat-conn-scout.md`, SC5: rows of `MAX_SCOUT_INTERFACES`, a lost member dropped in place, the host's interface list walked where the system holds it) |
| the OS layer of a host library without `std` (`os-host`, on a POSIX host and on Windows): a thread's start record, its boxed body and its end flag (the read task's and a reception supervisor's polling task's), the start record of each `z_task_init` on Windows, and the list of sockets each wait over several links named to the system | `wz-host-sync` `lib.rs` (`spawn_fn`), `wz-capi-port` `os.rs` (`sys::spawn`), `wz-capi-pico` `os/windows.rs` (`task_spawn`), `wz-runtime-posix` `net.rs` and `windows/mod.rs` (`wait_ready_among`) | done (U11, the hosts' half, one structure on both systems): a thread's body and the word its end sets lie in a record its owner keeps (`wz_host_sync::spawn_on`: a program's task's in the task's own block), given back by the last of the thread and its handle; a thread whose owner may go before it ends (the engine's threads, a reception supervisor's polling task) keeps its record in a block of the heap that last end gives back (`spawn_fn`), so no record lies in static memory and no count bounds the threads but the system's; a program's task takes its function and argument from the spawning frame, which waits until it has; a wait's set lies on the waiting stack, `WAIT_SET_SOCKETS` sockets as zenoh-pico's Windows wait is an `fd_set` of 64 there, a wait over more the bounded look. The locks and condition variables were one word of their owner's already, with no system object of their own, and a thread's stack is the system's, as zenoh-pico's tasks' are |
| a host link's waits handed to the session: the boxed duplicate of its socket (`FdReadiness`, `SocketReadiness`) that each dial and each accepted link makes, the `Arc` the engine makes of it, and a wait for room as well (`AndRoom::of`) for each wait on a link that owes a write | `wz-runtime-posix` `net.rs`, `windows/mod.rs`; `wz-runtime-coop` `session_drive.rs`; `wz-capi-coop` `engine.rs` | U10's and U11's remainder: the wait a value the link lends (`SessionDatagramLink::readiness`) and not a box, the set of the session's waits kept in its arena. A scouting window's wait collects nothing: its set is made with its members (`ReadableAmong`) |

## 8. The decisions this design rests on

The product decisions this design needed are Q1 to Q4 of `docs/c-abi-engine-and-memory.md`
section 7, decided by the owner on 2026-11-21: the objects made before any session live in
process pools the library reserves at its first call (Q1); the document's `zext/limits` only
lowers a build value, so an arena never exceeds what the build fixes (Q2); every limit that sizes
a pool is finite in the pico preset, zenoh-pico's own constant where pico has one (Q3); and a full
delivery lane holds the reader for reliable, blocking traffic and drops and counts the rest (Q4).

## 9. What the speed matrix's image allocates

The image of `docs/mcu-speed-matrix.md` (`deploy/zephyr-mcu-speed`, arm W) links this ABI without
`std` (`os-zephyr`, with `queryable`, `liveliness` and `scout-mcu`; no `query` and no
`object-pool`), and its `heap_peak_bytes` is the peak of the kernel heap, which `k_malloc` serves to
the global allocator (`wz_runtime_zephyr::zephyr_image!`) and to the OS layer
(`deploy/zephyr-common/wz_os_zephyr.c`) alike. The rows are read from the source of the calls the
program makes (`z_open`, `z_declare_publisher`, `z_declare_background_subscriber`,
`z_bytes_copy_from_buf`, `z_bytes_clone`, `z_publisher_put`, `z_publisher_get_matching_status`,
`zp_spin_once`, `zp_start_read_task`). The bytes are estimates for a 32-bit core without the
heap's own header of each block, not a measurement.

| site | when | bytes | unit |
|------|------|------:|------|
| the session's arena (`ArenaPlan`, reserved through `AllocatorMemory`) | open | about 190 KB at the build's defaults, the measured peak less what lies outside it (a lane of 64 KiB, 224 rows of the engine's record each with a key of 256 bytes, eight reply rows of 1 KiB, two reassembly chains of 4 KiB, a batch and two slots); about 40 KB at the pico preset (section 9.1); about 22 KB under the limits `arm_w.conf` states | U1; the size is the image's limits |
| the engine (`Arc::new_cyclic`) and its lane (`SharedLane`), with the lane's storage of its event slots (`DELIVERY_LANE_EVENTS`, the build's: a bookkeeping entry, its rehearsal's copy, a place in the list handed on and a record for each) and its two queues of 64 handles, and the planes beside it (`QueryPlane`, `LinkRooms`, `MatchFlips`) | open | a few KB, and about 150 a lane event slot: about 9,600 at the build's 64, about 1,200 at the 8 `arm_w.conf` states | U4 (the records), U1 |
| the registry (`Rc<RefCell<Registry>>`) and a face's peer tables, whose rows of peer declarations and aliases are inline at the build's `MAX_REMOTE_DECLS` and `MAX_PEER_KEYEXPR_ALIASES`, each the id and the place of its key in the key arena (section 9.4) | open | about 1,500 bytes of rows at the build's defaults, about 400 under `arm_w.conf` (16 KB and 1.3 KB while each row held its key inline) | U5 |
| a `k_mutex` for each lock of the engine and of each entity that holds one, a `k_condvar` for each condition variable | open, and each declaration | none from the heap or a pool: made in place in the owner's memory (16 and 12 words kept for each, held to the kernel's sizes by `BUILD_ASSERT`), a static one on its first use; the callers' places move to the session region | in progress |
| the session's handle, in a place of the session's arena, and its drive, the engine's own `Arc` kept in the handle | open | none beyond the arena | done (U9, U10) |
| the config (`ConfigState`: `CONFIG_ENTRIES` rows of 16 bytes and `CONFIG_TEXT_BYTES` of text, one block written in place; `arm_w.conf` states 2 and 72) | before the open, dropped by it | about 110, alive while the arena is reserved (about 200 while it was a `BTreeMap<u8, String>` of the mode and the locator, and about 400 at the pico preset's 8 and 256) | U14 done; its pool slot U9 |
| a link's setup: the entropy source's `Arc` (`SharedEntropy`; the box inside holds a source of no size, which allocates nothing), the link's own key space (`LinkOwnSpace`), the lane's gate (`LaneGate`), the socket's `Closer` and its readiness box (`wz-runtime-zephyr` `fd.rs`) | open, each dial | about 200 | U10, U11 |
| the read task: its stack of `CONFIG_WZ_OS_THREAD_STACK_SIZE` and its `struct wz_os_thread` are a static array of `CONFIG_WZ_OS_THREADS` (1 in `arm_w_mt.conf`, 0 in the st cells), as zenoh-pico places its tasks' stacks (`vendor/zenoh-pico/src/system/zephyr/system.c` @ `K_THREAD_STACK_ARRAY_DEFINE(thread_stack_area, Z_THREADS_NUM, Z_PTHREAD_STACK_SIZE_DEFAULT);`); `start_reader`'s flag and boxed body | `zp_start_read_task` (the mt cells) | the flag and the body, some tens (estimate) | the stack and the record done (U11); the flag and the body U10 |
| a publisher: its handle's `Box`, its key's `Arc<WireDeclaration>` and the `k_mutex` of its write filter's listeners (its key's literal and its filter's key are one block of the key arena, which the record's rows of the key share); `acquire_keyexpr` and `declare_write_filter` take the key as a borrow (U10); dropped within the call, the Interest form's rest of the key | each declaration | about 200 kept (estimate) | U9, U6's remainder, U11 |
| a background subscriber: the closure's `Arc<CClosure>` and its `ReleaseLatch`, its key's declaration, the wire key's anchor (an `Arc` of two shares of the keys, whose text is the key arena's), the sink factory's `Arc`, the engine's `BoxedSink`, the callback's boxes, its `Arc<Mutex<..>>` and `k_mutex` in `targets`; and, dropped within the call, the key canonized as a `String`, which the port takes as a borrow (U10) | each declaration | about 300 kept (estimate) | U7, U6's remainder, U5 |
| a query a queryable answers: each reply written into the link's transmit slot as it is made (`Onward`), with no stage | each query answered | none in this ABI's half, read from the source (the session's own get still builds its owned reply) | done (U8) |
| `z_bytes_clone`: the payload's place (`box_bytes`) | each put of the put cell | 24, freed by the put | U9 |
| `z_bytes_copy_from_buf`: the place, the `Arc<Backing>` and the copied bytes | each round trip of the rtt cell | 56 and the payload, freed by the put | U9 |
| `z_publisher_put` on a publisher declared with no options of its own beyond the congestion control: `publish_plain`, `put_plain_filtered`, `send_plain_put_qos` into a slot the arena lent | each put | none, read from the source | done (U2) |
| a droppable publish that finds the session held (`HandedLeg`: the key, the wire key, the payload, the options, the faces it was dropped on) | not in these cells: their publishers block | the key, the payload and about 80 | U4's remainder |
| a read step and its delivery: the batch read into the arena's buffer, the sample into the lane, the callback handed `SampleMarshal::lent` | each sample | none in this ABI's half, read from the source; the host reading of C1nh counts what the receiving thread allocates as `subscriber-receive-*` | U3, U4 |
| `z_publisher_get_matching_status` | each poll of the wait for a match | none, read from the source | done |

**The peak is the open.** What a message or a declaration takes is a place freed by the put that
follows, or a few hundred bytes for each of the program's three entities at most; what the open
takes stays until the close and coincides with the config the open drops. So the image's
`heap_peak_bytes` is, within some hundreds of bytes, the arena and the objects of the open, and
the order this note's units are done in does not move it until the arena is the image's size:
the rows the image's limits state (`arm_w.conf`), not a host session's.

**The floor at zenoh-pico's constants.** Under the limits `arm_w.conf` states, the arena's buffers
are a receive buffer of the batch (2,048), two transmit slots of it (4,096), two reassembly chains of
the largest rejoined message (8,192) and a lane that holds one record of that message (4,180 at the
least): 18,516 bytes before any table, where zenoh-pico's client holds a receive and a transmit
buffer (`vendor/zenoh-pico/src/transport/unicast/transport.c` @
`ztu->_common._wbuf = _z_wbuf_make(wbuf_size, false);`), allocates a reassembly buffer when a
fragment first arrives (`vendor/zenoh-pico/src/transport/unicast/rx.c` @
`dbuf = &peer->common._dbuf_reliable;`), keeps no lane, and peaked at 8,360 bytes in the put cell.
A reservation of the worst case, which decision E3 asks for, is above a heap that grows only to
what a run uses until the run uses it: zenoh-pico's own worst case in these cells adds its two
reassembly buffers, 8,192 bytes. What would bring the reservation under zenoh-pico's peak is a
change of the engine's form and not of a limit: one transmit slot, as zenoh-pico's batching keeps
one buffer; one reassembly buffer for a link whose peer sends one reliability; and a single-threaded
session that hands a sample to its callback from the receive buffer, as zenoh-pico does, with no
lane. Each is a decision for the record of `docs/c-abi-engine-and-memory.md`, and none is taken
here.

### 9.1 The pico preset of the limits

zenoh-pico bounds its entity tables, its pending gets and its staged replies by no constant: it
holds them in lists on the heap. A wz limit that sizes the same table has a default that sizes a
host's session (sixteen of each entity, 224 rows of the engine's record), which the arena reserves
whole. The declaration now states, for each such limit, the value of the pico preset in
`[limit.pico_preset]` of `deploy/wz-config.toml`, with what of zenoh-pico's own build it holds; the
generated Kconfig makes each the limit's default under one switch, `WZ_LIMITS_ZENOH_PICO`, which
zenoh-pico's defconfig (`configs/zenoh-pico_defconfig`) turns on and every other build leaves off,
so the zenoh and zenoh-c presets and the Rust nodes keep their defaults. A limit an image states is
its own either way, and the build still refuses a document that raises a value (decision Q2).

| limit | default | pico preset | what it holds |
|-------|--------:|------------:|---------------|
| `MAX_SUBSCRIPTIONS` | 16 | 3 | the most subscribers pico's API tests hold on one session |
| `MAX_QUERYABLES` | 16 | 4 | the most queryables pico's API tests hold on one session |
| `MAX_LOCAL_TOKENS` | 8 | 2 | the most tokens pico's API tests hold on one session |
| `MAX_LIVELINESS_SUBSCRIPTIONS` | 8 | 2 | `z_advanced_sub`: its history's late-publisher detection and its own publisher detection |
| `MAX_PUBLISHERS` | 16 | 2 | the speed matrix's program, which holds two |
| `MAX_QUERIERS` | 16 | 2 | pico's queryable API test, which holds two |
| `MAX_MATCHING_LISTENERS` | 16 | 1 | one at a time, on the entity under test |
| `MAX_DECLARED_KEYEXPRS` | 80 | 14 | a key for each entity the preset admits, as the default is |
| `MAX_PENDING_QUERIES` | 16 | 2 | a get and a querier's get pending at once, in pico's cancellation test |
| `MAX_PENDING_LIVELINESS_GETS` | 8 | 1 | one at a time |
| `MAX_PENDING_REPLIES` | 8 | 2 | two queries replied to, in pico's queryable API test |
| `MAX_PENDING_FINALS` | 8 | 2 | two queries held, in the same test |
| `DELIVERY_LANE_BYTES` | 65,536 | 4,380 | the least lane the build accepts (`holds_a_read`), below |
| `MAX_FACES` | 1,000 | 10 | zenoh-pico's `Z_LISTEN_MAX_CONNECTION_NB`, a constant no switch sets (section 9.6) |
| `MAX_ACCEPT_PENDING` | 100 | 1 | zenoh-pico's accept task, which handshakes one link at a time |
| `SESSION_MAX_REMOTE_DECLS` | 16,016 | 32 | a peer's own bound for the one face of a client, twice it for a listener's faces together (section 9.6) |
| `SESSION_MAX_PEER_KEYEXPR_ALIASES` | 16,016 | 32 | as `SESSION_MAX_REMOTE_DECLS` |
| `SESSION_MAX_INBOUND_SUB_INTERESTS` | 16,016 | 16 | a peer's own bound: zenoh-pico remembers no interest of a peer |

The limits zenoh-pico has a constant for already default to it (`PICO_UNICAST_BATCH_BYTES` 2,048,
`PICO_MULTICAST_BATCH_BYTES` 2,048, `PICO_FRAG_MAX_BYTES` 4,096) and have no preset.
`MAX_KEYEXPR_BYTES` keeps 256: zenoh-pico bounds no key, and a shorter bound would refuse keys a
router declares and samples it delivers that zenoh-pico takes. The limits of what the peer writes
(`MAX_INBOUND_SUB_INTERESTS`, `MAX_REMOTE_DECLS`, `MAX_PEER_KEYEXPR_ALIASES`, and
`MAX_MEMBER_KEYEXPRS`, one group member's own keyexprs, whose default is one peer's 16) keep theirs too: the
peer, not the program, decides how many it sends, and zenoh-pico allocates each as it comes with no
bound, so a lower preset would refuse declarations zenoh-pico accepts. Their memory is cut by the
form of their rows instead: one pool of each kind the faces share, bounded by what the session's
faces hold together (the three `SESSION_MAX_` limits above), whose preset is at least one peer's
bound, so a client of the preset holds what it held (section 9.6).

The lane's preset is one record's room: the larger of the batch and the largest rejoined message
(4,096), a key of 256 bytes, a clock id of 16 and a 4-byte id for each of the 3 subscribers. Both
threading arms deliver from the call that reads (`CoopEngine::read`: a step, then the delivery
after the lock), so the room one record takes is what either needs; a link is read only while the
lane has that room, so at exactly the floor a pass hands on one record of a full lane, which is what
`arm_w.conf` states at its own limits, 4,180 bytes (section 9.5).

### 9.2 The heap each cell is expected to peak at

Estimates for a 32-bit core from the rows of section 9, a row of the engine's record about 52
bytes and every other keyed row its key's place in the key arena, 12 bytes, where a key of
`MAX_KEYEXPR_BYTES` and its length were inline before section 9.4 (260 bytes at 256, 68 at the 64
`arm_w.conf` states); not a measurement. `arm_w.conf` states every limit the preset
sets, so for the speed image as committed the preset changes nothing: its own limits are smaller
still. The preset is what an image of the pico C ABI that states no limit gets.

| part of the arena | build's defaults | pico preset alone | `arm_w.conf` |
|-------------------|------------------:|------------------:|---------------:|
| a receive buffer and one transmit slot of the batch (two slots before section 9.4) | 4,096 | 4,096 | 4,096 |
| the delivery lane | 65,536 | 4,380 | 4,180 |
| the session's two reassembly buffers of the largest rejoined message, which its links share (section 9.5) | 8,192 | 8,192 | 8,192 |
| the application's tables (48, 10 and 4 rows), each row its key's place | about 1,900 | about 420 | about 180 |
| the pending gets, each row its key's place | about 630 | about 100 | about 140 |
| the face's peer tables (its interests, declares, replies, finals), an interest's row its key's place | about 19,900 | about 4,200 | about 600 |
| the engine's record of declarations (224, 34 and 16 rows), each row holding its key's place (about 52 bytes a row) | about 11,700 | about 1,800 | about 900 |
| the key arena every keyed row keeps its key in (`KEY_ARENA_BYTES`: 97,152, 4,096 and the 1,024 `arm_w.conf` states, and its state) | about 97,200 | about 4,150 | about 1,060 |
| **the arena** | **about 209,100** | **about 27,300** | **about 19,400** |

Outside the arena the open takes the registry's rows of what the peer declares and its aliases,
inline at their build capacities and each the id and place of a key (24 bytes), the engine with its
lane's event records, the kernel objects and the handle (section 9's rows), and each declaration a
few hundred bytes: about 6,000 to 14,000 bytes at the defaults (the measured peak less the arena,
less the 15,900 bytes of key text the registry's 64 rows held inline), unchanged by the preset,
which lowers no limit of the peer's, and about 5,100 under `arm_w.conf`, whose peer tables hold
four rows of each.

| cell (threads, sizes) | zenoh-pico, measured | arm W, build's defaults, measured | arm W, pico preset alone | arm W, `arm_w.conf` |
|------------------------|---------------------:|----------------------------------:|-------------------------:|----------------------:|
| st, 8 and 64 bytes | 8,360 to 9,960 | 218,768 to 219,464 | about 34,000 to 42,000 | about 24,900 to 26,900 |
| st, 1,024 bytes | 8,360 to 9,960 | 218,768 to 219,464 | the same, and a copied payload of about 1,100 in the rtt cell | about 25,900 to 27,900 |
| mt, every size | 8,360 to 9,960 | 218,768 to 219,464 | st's, and about 250 for the read task's thread (its stack is the static pool `arm_w_mt.conf` places) | st's, and about 250 |

The arm W cells measured 42,800 to 43,500 bytes once the engine's record kept its keys in the key
arena (QEMU, `mps2-an385`), about 16,000 over the `arm_w.conf` column of the table before
the application's and the peers' rows followed. Section 9.5 says what of it is known: no thread,
and the lane's event slots at the build's 64.

### 9.3 What the reservation still holds that zenoh-pico's heap does not

Of the floor above, the receive buffer and one transmit slot are what zenoh-pico's client holds too.
The rest, and what each form of section 9 would take:

- **A second transmit slot, 2,048 bytes a link: taken (section 9.4); what follows is why it was
  kept.** Every cooperative build batches
  (`transport-batching` is in `wz-capi-coop`'s base), and the session core holds a batch frame open
  in a slot its link lent across the window's calls, one for each conduit with a frame open
  (`open_lent_batch` in `crates/wz-session-core/src/session_actions.rs`). A transport message sent
  while it is open (a KeepAlive, a Close: `send_control_lent`), a frame of another priority under
  `transport-qos`, and the next frame of a stream link that has not finished writing the last
  (`TxLender::seal`) each take a slot of their own, and under `tx-lend-only`, which the C
  library selects, a frame that finds none is refused and counted (`LinkDropCause::NoTxSlot`), not
  queued. zenoh-pico keeps one buffer because a transport message sends the open batch first
  (`vendor/zenoh-pico/src/transport/common/tx.c` @
  `static z_result_t _z_transport_tx_send_t_msg_inner(_z_transport_common_t *ztc, const _z_transport_message_t *t_msg,`).
  One slot is that change to the session core's send path: close the open frame before another frame
  takes the link's slot, and wait on a stream link's write rather than refuse; it is not a limit,
  and no build of the engine can take it as the send path stands.
- **The second reassembly buffer, 4,096 bytes a session: already zenoh-pico's own.** zenoh-pico keeps
  one defragmentation buffer for each reliability of a transport
  (`vendor/zenoh-pico/include/zenoh-pico/transport/transport.h` @ `_z_wbuf_t _dbuf_best_effort;`),
  each `Z_FRAG_MAX_SIZE` long when a fragment first arrives
  (`vendor/zenoh-pico/src/transport/unicast/rx.c` @
  `*dbuf = _z_wbuf_make(Z_FRAG_MAX_SIZE, false);`): two at its worst, which is what the arena lends
  each session (`LENT_CHAINS`, the per-peer quota of `reassembly_pool_mcu`, 2). One buffer would
  drop the chain of one reliability while the other's is open, which zenoh-pico rejoins. The
  difference left is only where they lie: a chain claims one when its first fragment comes, as
  zenoh-pico takes one, but from a table the open reserved (decision E3), which the session's links
  share (section 9.5); the two stage any two chains, where zenoh-pico's are one of each reliability.
- **Key text in every row, about 22,000 bytes at the preset: taken (section 9.4); what follows is
  the cost as it stood.** The lent
  policy holds a key inline in the row that owns it (`Lent`'s text is `heapless::String` of
  `MAX_KEYEXPR_BYTES`), so every row that keeps a key pays 260 bytes whatever the key's length. At
  the preset that is the engine's 34 rows, the application's 10, a face's 22 and the registry's 32
  rows of what the peer declares and its aliases, about 98 rows and 25,500 bytes, of which keys of
  30 bytes and their lengths would use about 3,300; under `arm_w.conf`'s 64-byte keys, 35 rows and
  about 2,400 bytes, of which such keys would use about 1,200. One shared arena of key bytes would
  need a limit of its own for the total (none is declared), an allocator of spans that frees and
  compacts under the session's lock, and each keyed row of the engine
  (`crates/wz-capi-coop/src/engine.rs`) and of the session core's registries to hold a span of it
  instead of a string. Section 9.4 took it, the engine's record first and then the session core's
  tables through the storage policy.

### 9.4 The key arena and the one transmit slot

**One key arena (`KEY_ARENA_BYTES`).** The rows of the engine's record of the session's own
declarations (`crates/wz-capi-coop/src/engine.rs`: its subscribers, queryables, tokens,
liveliness subscribers, declared keys, write filters, matching listeners and Interests) hold their
key as a `KeyRef` (`crates/wz-session-core/src/key_arena.rs`): the place of a block in one key
arena the open lends from the session's arena after the record, and the key's length, 12 bytes on
a 32-bit core where the row held 260. A block is a header of 8 bytes (its length and how many rows
hold it) and the key's bytes, rounded up to 4. A key takes the free block of the lowest address
that holds it, the rest of a longer block staying free, or else the next bytes above every block; a
block given back is merged with a free neighbour on either side, and one that ends where the
untouched bytes start is given back to them, so no two free blocks lie side by side and keys of the
lengths a program declares and undeclares reuse the same bytes. A clone shares the block. A key
the arena has no room for is refused as a full table refuses a row: the declaration is refused
before an id is taken or anything is sent, and the C program reads `Z_ERR_SYSTEM_OUT_OF_MEMORY`
(`crates/wz-capi-pico/src/pubsub.rs`), the refusal zenoh-pico returns for a declaration its heap has
no room for. The arena's state is cells reached under the session's
one lock, as the rest of the engine's state is.

**The session core's tables, through the storage policy.** The tables of
`crates/wz-session-core` are generic over the storage policy, and the policy now names the key a
row keeps and where the table makes it (`Storage::Key` and `Storage::Keys` in
`crates/wz-session-core/src/bounded.rs`): on the growable policy a `String` made by nothing, on
the static one a buffer of `MAX_KEYEXPR_BYTES` inline in the row, both unchanged, and on the lent
one a `KeyRef` made in the session's key arena, which each table is handed with its rows
(`LentKeys`). So every keyed row the C library lends keeps its key's place: the application's
subscribers, queryables, tokens and liveliness subscribers, each face's pending gets (the key a
get is asked under, none for one that accepts any key), each face's peer interests, and, inline
at their build capacities in the registry, each face's rows of the aliases, subscribers,
queryables and tokens its peer declares (`PeerTables::lend_rows` hands them the key space). A
registration of the program's whose key finds no room is refused as a full table refuses it
(`RegisterError::TableFull`), and the engine refuses the declaration before anything is sent. A
key a peer sends that finds no room is dropped and counted with its table's refusals
(`IdMap::count_refused`), and the arena counts it too (`KeyCounts::refused`); an interest whose
key finds none is answered by its `Final` alone. zenoh-pico answers a remote declaration its heap
cannot hold by dropping it. Every face's tables are handed the session's key arena, the
sets the open lent and a set of no rows for a face past them alike, and a side's interest rows lent
after it keep it (`SubscriberPeer::lend_rows`): a group's face, whose peers are the members, keeps
what they declare as a unicast face does.

The limit's default holds, with a key of `MAX_KEYEXPR_BYTES` in a block of 264 bytes, every
keyed row the build's defaults lend for one face: the record's 224, the application's 48, the
face's 16 pending gets and the 80 of what its peer declares and asks, 97,152 bytes, so a build that
states nothing refuses no key it took before. The pico preset is 4,096: the record's 34 rows, the
application's 10 and the face's 2 pending gets at the preset's other values with a key of up to 52
bytes, about twice the longest key of zenoh-pico's examples
(`vendor/zenoh-pico/examples/unix/c11/z_pub.c` @ `char *keyexpr = "demo/example/zenoh-pico-pub";`),
2,760 bytes, and 22 such keys of what the peers declare. `arm_w.conf` states 1,024: its 21 rows
with keys of nine bytes, 420 bytes, and 30 keys of that length that the router declares. A local
declaration's key is held twice, by the engine's record and by the application's table, each in a
block of its own.

**One transmit slot (`LINK_TX_SLOTS`, `crates/wz-capi-coop/src/arena.rs`).** A link is lent one
slot of the batch, as zenoh-pico keeps one write buffer. The batch a session holds open is sent
before anything else takes the slot: a transport message drains it first (`send_close_with_reason`
and `send_keep_alive` in `crates/wz-session-core/src/session_actions.rs`, as zenoh-pico's
`vendor/zenoh-pico/src/transport/common/tx.c` @
`static z_result_t _z_transport_tx_send_t_msg_inner(_z_transport_common_t *ztc, const _z_transport_message_t *t_msg,`
does), and a frame of the other reliability closes it. A datagram link has the slot back as soon as
it is sent. A stream link keeps it while the stream owes part of the frame: the next frame asks the
link for room within its message's wait, which writes what is owed (`wait_for_room` in
`crates/wz-runtime-coop/src/stream_link.rs`), each fragment of a chain does the same, and a message
that asks for a slot meanwhile writes what is owed first, as far as the stream takes it without
waiting (`tx_slot_acquire`); one the stream frees nothing for is refused and counted
(`LinkDropCause::NoTxSlot`), as a droppable message is dropped by the congestion policy. A build
that negotiates more than one conduit (`transport-qos`, which the C library does not select) would
hold a batch open on each, and one slot would refuse the second; it is not a build of this ABI.

**What each cell is expected to peak at.** With all of it, section 9.2's estimates: the pico
preset's arena about 27,300 bytes and its cells about 34,000 to 42,000 (about 21,000 less than with
the session core's keys inline, 15,900 of it the registry's rows of what the peer declares),
`arm_w.conf`'s arena about 19,800 and its cells about 24,900 to 27,900 (about 700 less: its keys
were already 64 bytes and its peer tables four rows), against zenoh-pico's 8,360 to 9,960. At the
build's defaults the arena is about 18,000 bytes larger and the registry about 15,900 smaller,
which no host measures as a peak. What is left above zenoh-pico's peak is section 9.5.

### 9.5 What each cell's heap still holds, against zenoh-pico's

The arm W cells as `arm_w.conf` builds them, for a 32-bit core; estimates read from the source, not a
measurement. zenoh-pico's put cell peaked at 8,360 bytes: its receive and transmit buffers and its
session's lists.

**The 16,000 bytes the measurement held beyond the estimate are not a thread.** The st cells start
no task: the open's start of the read task and `zp_start_read_task` are compiled only with
`multi-thread` (`crates/wz-capi-pico/src/session.rs`), which the st image's staticlib is built
without (`deploy/zephyr-mcu-speed/CMakeLists.txt` passes it for `mt` alone), `start_reader` is the
engine's one caller of `wz_os_thread_spawn` (`crates/wz-capi-coop/src/engine.rs`), and the st
cells' report (`MCU-SPEED STACK`) lists the kernel's, the network stack's and `main` and no other
thread, where the mt cells list `wz-os`. What the estimate left out that the source shows is the
lane's event slots: the lane's storage of them is the build's (`DELIVERY_LANE_EVENTS`, 64 unless the
image states fewer), on the heap beside the engine and not in the arena, about 150 bytes a slot (an
entry of the lane's bookkeeping and one of its rehearsal's copy, a place in the list handed on, and
the record of what a sample is besides its bytes), about 9,600 bytes at 64. `arm_w.conf` states
8: the samples of a datagram are one record, and a link is read only while the lane has a slot free
(`a_lent_batch_takes_one_event_slot_however_many_samples_it_holds` in
`crates/wz-capi-coop/src/tests/lane.rs`). About 7,000 bytes of the measurement are left that this
reading does not attribute; what they are is a measurement's to say (the heap after `z_open` and
after each declaration), not a further estimate's.

**The reassembly buffers are the session's, each claimed when a chain starts.** A link's Router
claims a buffer of the session's one table when a chain's first fragment arrives and gives it back
when the chain ends, completed, aborted or timed out (`LentStaging` in
`crates/wz-session-core/src/chain_staging.rs`), and the table holds `LENT_CHAINS` buffers however
many links the session may hold, one for each reliability a peer has a chain open in, as zenoh-pico
keeps one for each (`vendor/zenoh-pico/include/zenoh-pico/transport/transport.h` @
`_z_wbuf_t _dbuf_best_effort;`). A chain that finds none free is refused as pool exhaustion: the
Router drops it and the session counts it (`RefuseReason::PoolExhausted`, reported as
`ReassemblyDropReason::PoolExhausted`), as zenoh-pico drops a chain whose buffer it cannot allocate
(`vendor/zenoh-pico/src/transport/unicast/rx.c` @ `*dbuf = _z_wbuf_make(Z_FRAG_MAX_SIZE, false);`).
The table is still reserved at the open (decision E3), so a session of one link, which these cells
are, reserves the 8,192 bytes it did; one that listens no longer reserves two for each link it may
hold.

**The lane is one record's room.** Each call that reads hands what it read to the callbacks before it
returns, in both threading arms (`CoopEngine::read`: a step, then the delivery after the session's
lock), so the st arm delivers in the call that reads, as zenoh-pico does. What the lane holds a
call's records across is the lock: the callbacks run after it, so a callback may call into its
session (decision D8). `arm_w.conf` states the least lane the build accepts, one record of the
largest message at the image's limits, 4,180 bytes
(`the_speed_images_lane_is_the_room_of_one_record`), and a pass reads one datagram, as zenoh-pico's
read takes one batch. A lane of none would need the records the lane writes whole to be read where
they lie as well (a rejoined message in its reassembly buffer, held until its callbacks return as a
datagram is held), and a sample offered from inside a callback kept in a small area of its own; that
is the next cut, not taken here.

| what | bytes | zenoh-pico | the next structural cut |
|------|------:|------------|--------------------------|
| what the measurement held beyond the estimate and this reading does not attribute | about 7,000 | none | measure the heap after the open and after each declaration |
| the session's reassembly buffers, claimed by a chain while it is open | 8,192 | none until a fragment arrives, then one per reliability | a count of them the image states, none for an image whose messages fit a batch, its chains then refused and counted |
| the delivery lane | 4,180 | none: a sample is handed to its callback from the receive buffer | the records written whole read where they lie, and a re-entered callback's samples in a small area of their own |
| the lane's event slots (8) and its two queues of 64 handles | about 1,200 and about 1,150 | none | the queues' capacity is their document's (`sources/session/delivery_lane_queue.scxml`): one of the image's event slots needs the document to take it from the limit |
| a receive buffer and one transmit slot of the batch | 4,096 | the same, a read and a write buffer | none: this is zenoh-pico's own floor |
| the objects of the open outside the arena: the engine and its planes, the kernel objects, the handle, the registry's face tables | about 5,100 | its session and transport structs | the registry's face tables (their rows of what the peer declares, inline at the build's capacities, about 400) lent from the arena as the other tables are (section 4.5); the kernel objects one per lock the engine keeps, not one per entity |
| the tables lent from the arena: the record, the application's, the gets, a face's peer tables, and the key arena | about 2,900 | lists of what is declared, allocated per entity | the key held twice by a local declaration (the record's and the application's table's) shared as one block, by handing the record's `KeyRef` to the registration, about 100 here and 600 at the pico preset; the record's own rows and the program's objects already share one block for a key (U6) |
| each declaration and each message | some hundreds, freed by the put | the same order | the places the owned objects of section 9 still allocate (U6, U7, U9) |

What each cell is expected to peak at with the event slots `arm_w.conf` states (about 8,400 bytes
fewer than at 64) and its lane at the floor (428 fewer), from the cells measured before them; the
reassembly buffers move no cell, each holding one link:

| cell (threads, workload, size) | zenoh-pico, measured | arm W, measured before | arm W, expected |
|--------------------------------|---------------------:|-----------------------:|----------------:|
| st, put, 8 bytes | 8,360 | 42,792 | about 34,000 |
| st, sub, 8 bytes | 8,216 | 43,008 | about 34,200 |
| st, rtt, 8 bytes | 9,960 | 43,488 | about 34,700 |
| st, 64 and 1,024 bytes | 8,216 to 9,960 | not measured since section 9.4 | the 8-byte cell's, and a copied payload of about 1,100 in the rtt cell at 1,024 |
| mt, every workload and size | 8,312 to 10,072 | not measured since section 9.4 | st's, and about 250 for the read task's thread (its stack is the static pool `arm_w_mt.conf` places) |

### 9.6 The faces a session holds, and the pico preset of them

A session of the cooperative engine holds the dial role's face, a face for each group it joins and
as many faces besides as its config's `max_faces` admits: the links it accepts, a link still in its
handshake among them (`Core::accept_face` counts it), and those it attaches. Its open lends each of
those faces one set of a face's tables, and each link the buffers of one link; a listener's arena
also holds the buffers of `accept_pending` links more (`ArenaPlan::of` in
`crates/wz-capi-coop/src/arena.rs`).

**What it was.** The open lent a set for every link it might hold, the handshakes included, and the
pico interface stated zenoh's numbers for a listener with nothing to lower them by: 1,000 faces and
100 handshakes, so a listening session lent 1,101 sets and the buffers of 1,101 links, and a client
one of each.

**The two limits.** `MAX_FACES` (default 1,000, zenoh's `transport/unicast/max_sessions`) and
`MAX_ACCEPT_PENDING` (default 100, zenoh's `transport/unicast/accept_pending`) are limits of the
session, bound at the open and read from its snapshot, so a document's `zext/limits` states them; the
arena holds the config's two numbers to the session's values under the build's, and a config or a
document over either is refused by the limit's name (`ArenaRefused::Limit`), as a stage after the
build only lowers the memory the build fixes. The pico interface states the session's values for a
listener (`admitted_faces`, `admitted_handshakes`) and no face besides the dial for a session that
listens on nothing, as zenoh-pico's client holds its one transport. The sets are lent for the faces
alone: the dial role's, `max_faces` and the groups. The Rust and zenoh-c nodes run on the tokio
engine, which keeps zenoh's own `max_sessions` and `accept_pending` and reads neither limit.

**The pico preset.** zenoh-pico refuses an inbound link once its unicast transport holds
`Z_LISTEN_MAX_CONNECTION_NB` peers, a constant of its configuration template that no build switch
sets (`vendor/zenoh-pico/include/zenoh-pico/config.h.in` @ `#define Z_LISTEN_MAX_CONNECTION_NB 10`,
`vendor/zenoh-pico/src/transport/unicast/accept.c` @
`if (_z_transport_peer_unicast_slist_len(ztu->_peers) >= Z_LISTEN_MAX_CONNECTION_NB) {`), and its
accept task runs the whole handshake of one link before it takes the next
(`vendor/zenoh-pico/src/transport/unicast/accept.c` @
`ret = _z_unicast_handshake_listen(&param, ztu->_common._link,`). The preset is those: `MAX_FACES` 10
and `MAX_ACCEPT_PENDING` 1 (section 9.1).

**What one set holds.** A face's set is `FaceTables` (`crates/wz-capi-coop/src/engine/registry.rs`):
the face's pending gets and `PeerTables` of what its peer writes and is owed. What the peer is owed
is rows the arena lends each set at the open, sized by limits a document lowers; the reply stage is
lent none, as nothing stages there (this engine's queryable answers into a stage of its own, and the
sink it registers leaves the face's untouched). What the peer writes by its own choice is in the
session's pools or the face's own spans (below): the set holds a head for each of those tables, in
the registry, which names its rows by index and holds no pointer: its first row and its count, two
`u16`s, and for a table keyed by the peer's ids the `u32` count of refusals its inline twin keeps.
Where the rows lie is held once for the session, in a directory of one span its key arena names,
which every table of a face reaches through the key arena it already holds. Estimates, not a measurement; the arena's parts are
its row `peer tables` and its row `pending gets`:

| part | where | sized by | build's defaults | pico preset |
|------|-------|----------|-----------------:|------------:|
| the `Final`s owed to the peer's queries | arena | `MAX_PENDING_FINALS` | 8 rows | 2 |
| the face's pending gets | arena | `MAX_PENDING_QUERIES`, `MAX_PENDING_LIVELINESS_GETS` | 16 and 8 rows | 2 and 1 |
| the heads of the peer's aliases, subscribers, queryables, tokens, the two repeats and interests | registry | none: the rows lie in the pools or the face's spans | 7 heads, 44 bytes on every target | the same |

A set is about 7,600 bytes on a 64-bit host at the build's defaults and about 1,400 at the pico
preset, besides its 44 of registry heads, and a link's buffers about 4,100 at a batch of 2,048
bytes. Before the pools a set also held a reply stage (8 replies of a key and a payload, about 10,500
bytes at the defaults, 2,600 at the preset), its peer's interests (16 rows, about 640 bytes) and,
inline in the registry, its peer's declarations at the build's capacities (about 2,200 bytes on a
64-bit host, 2,100 on a 32-bit core), whatever its peer declared.

**What the peers write, by how many faces hold them.** `PeerPools` in
`crates/wz-session-core/src/peer_tables.rs`, the plan's rows `peer alias pool`, `peer declaration
pools` and `peer interest pool`, one area each, and `peer row directory`, the one span that names
where each kind's rows lie, which the session's key arena points every face's tables at. The plan
counts every span `PeerPools::lent` takes (`PeerPoolRows::arena_bytes`): a span it left out would
leave the open's arena short at the last place it lends. A build that keeps no interest of a peer
(`KEEPS_INTEREST_ROWS`; one that answers no peer's Interest, without `interest-answer`) is lent no
span of them, and its plan lays out no `peer interest pool`.

- A session of many faces lends one pool of each kind, holding the fewer of its `SESSION_MAX_` limit
  and what the faces could hold at one peer's bound. A row is its item and a link of two `u16`s,
  declared beside the item's fields: on a 32-bit core a row of an id and a key's place keeps the
  item's 24 bytes, the link in the room the id's alignment leaves; a row whose item leaves none
  (a queryable's, a repeat, an interest, and on a 64-bit host every one) is 8 bytes longer. A pool's
  state is a pointer and six `u16`s, one span of 16 bytes on a 32-bit core and 32 on a 64-bit host.
- A session of one face lends each table a span of its own of that face's bound (the session's
  limit, where lower), with no link and no state: the aliases' span, one span the declaration
  tables share, each table's rows after the one before's, and the interests' span. A face past
  such a plan is handed none of them and holds what its peer writes in nothing.

Estimates, not a measurement, on a 64-bit host:

| kind | one face at the pico preset (16 of each, its own spans) | a listener at the pico preset (pools of 32, 32, 16) | a listener at the build's defaults (pools of 16,016 of each) |
|------|---------------------------------------------------------:|-----------------------------------------------------:|-------------------------------------------------------------:|
| aliases | 384 | 1,056 | 512,544 |
| subscribers, queryables, tokens, the subscribers' and the queryables' repeats | 1,792 | 5,024 | 2,434,592 |
| interests | 640 | 800 | 768,800 |
| together | 2,816 | about 6,880 | about 3,716,000 |

The heads and the spans of one face together take no more than the inline tables of the same
bounds did, on every target wz builds for, checked by
`one_faces_own_spans_take_no_more_than_the_inline_tables` (`crates/wz-session-core/src/peer_tables.rs`),
and for one table by `a_lent_table_of_its_own_span_is_no_larger_than_the_inline_table`
(`crates/wz-session-core/src/id_map.rs`). Each table's rows are the inline table's, byte for byte,
and its head fits the room the inline table keeps beside them, each table kind counting what its
inline twin counts:

| target | a keyed head, against `FixedIdMap`'s room | a sequence's head, against a `BoundedVec`'s length | one face's heads, against the inline tables' rooms |
|--------|------------------------------------------:|-------------------------------------------------:|---------------------------------------------------:|
| a 64-bit host | 8 against 16 | 4 against 8 | 44 against 96 |
| a 32-bit core whose `u64` aligns to 8 (thumbv7m, armv7, Windows x86) | 8 against 16 | 4 against 8 | 44 against 92 |
| i386 System V, whose `u64` aligns to 4 | 8 against 8 | 4 against 4 | 44 against 52 |

The last row is why no head holds a pointer, nor any table's owner one of its own: there the room
is the head's counters exactly, and a face's whole slack, 8 bytes, is the interests' (an inline
lent table is a pointer and two `u32`s, its head two `u16`s). The directory of where the rows lie
is one span of the arena for the session, held once as the handles of the pools were. What the
spans may add is their rounding to an arena's spans, under 16 bytes for each of the three, none at
bounds whose rows fill 16 bytes. A row of a pool no face has ever held is never written (the pool hands
out the rows past those written last), so on a host only the rows the peers declared become
resident.

**What a session reserves.** The arena of a client, and of a peer, at the pico preset is checked by
`the_pico_presets_arena_for_a_client_and_a_peer_is_the_notes_sum`
(`crates/wz-capi-coop/src/tests/arena.rs`): a client lends one set, the buffers of one link and the
spans of its one face; a peer lends the client's rows, with a set and a link's buffers for each of
its 10 faces and a link's buffers for its one handshake, and pools at the preset's limits in place of
the spans, every other row item for item the client's. So a peer reserves about
10 × (1,400 + 4,100) + 4,100 + (6,880 − 2,816), about 63,200 bytes, beyond the client's arena, and
10 sets of registry heads, 440 bytes, beside it.

| session | sets | links | reserved by the faces (64-bit host, estimate) |
|---------|-----:|------:|----------------------------------------------:|
| a listener at the build's defaults, a set per handshake | 1,101 | 1,101 | about 25,100,000 in the arena and 2,400,000 of registry rows |
| a listener at the build's defaults, a set per face | 1,001 | 1,101 | about 23,200,000 and 2,200,000 |
| a listener at the build's defaults, with the pools | 1,001 | 1,101 | about 15,840,000 and 44,000, the pools' rows written only as peers declare |
| a listener at the pico preset, a set per face | 11 | 12 | about 100,000 and 24,000 |
| a listener at the pico preset, with the pools | 11 | 12 | about 71,500 and 480 |
| a client, a set per face | 1 | 1 | about 8,700 and 2,200 at the preset, 22,800 and 2,200 at the defaults |
| a client, with its own spans | 1 | 1 | about 8,300 and 44 at the preset, 14,500 and 44 at the defaults |

A client's tables take what its inline tables took; what it no longer reserves is the reply stage
nothing staged in. A listener's faces share the pools: a peer of the preset reserves about 51,000
bytes fewer than with a set of every table per face, about 28,600 of them the reply stages.

**On a host.** Only the pages a session writes are resident, so a listener's resident memory falls by
what its open wrote of the sets and links it no longer lends: up to the 12,000,000 bytes the
measured listener held above zenoh-pico's (38.9 MB against 26.9 MB), expected near zenoh-pico's for a
build of the preset, which is to be measured. The parity harness (`scripts/pico-compare.sh`) builds
wz's side with `wz_config.py --original-features zenoh-pico`, the capabilities of zenoh-pico's
defconfig and not its limits (the `WZ_LIMIT_*` environment `--resolve-env` gives), so as committed
its build keeps the defaults and moves only by the 100 sets of the handshakes, about 1,900,000 bytes
of reservation, until it states the preset's environment.

**On an MCU.** The speed image is a client that states its own limits (`arm_w.conf`: four
declarations of each kind, four aliases, two interests) and none of the session's, so its tables
take spans of their own of those bounds: on a 32-bit core 592 bytes of rows and a head of 8 bytes for
each keyed table and 4 for each sequence, where
its inline tables and its interests' table took about 688, and its set lends no reply stage. One
that listens at the preset reserves its 10 faces and one handshake, about 57,000 bytes of arena and
about 480 of registry heads on a 32-bit core, where before the pools it reserved about 87,000 and 21,000,
and states fewer where its memory is smaller. Estimates the speed matrix is to measure.

## 10. The core with no allocator: the cooperative engine's heap lines and their owners at open

The owner's ruling of 2026-12-19 states the ultimate structure: one engine (the cooperative one), every
place reserved when a session opens and none allocated after it, the core crates `no_std` with no
`alloc`, the process pools (`crates/wz-capi-pico/src/process_pool.rs`) the one owner of what no
session holds, and a platform only the implementation of its ports. This section is step 1 of that
replacement, a design note with no code: it reads every line of `wz-capi-coop` that names a heap
type, gives each its owner in the ultimate structure, sets zenoh-pico's body for the same work
beside it with its bytes, and names the wz bodies the replacement deletes and the target of each
case. Line numbers are of origin/main at 8f09edc596.

### 10.1 The count

A line is counted when it names `Box`, `Vec`, `String`, `Rc` or `Arc` as a word
(`rg -n '\b(Box|Vec|String|Rc|Arc)\b' crates/wz-capi-coop/src`), or, with none of the five,
one of the heap's other doors (`to_string`, `format!`, `collect`, `vec!`, `BTreeMap`,
`to_vec`, `to_owned`). A library line is one of a file that is no test file (`tests/`,
`tests.rs`), outside an in-file `#[cfg(test)]` module, and no comment.

| lines | count |
|-------|------:|
| naming one of the five, anywhere under `src` | 3,699 |
| of them in test files and in-file test modules | 3,259 |
| of them in comments | 15 |
| **library lines naming one of the five** | **440** |
| library lines with another door of the heap only | 79 |
| **library lines read below** | **519** |

The figure of 2,035 lines the brief of this step gave is reproduced by no count tried (3,699
every line, 3,259 the tests', 922 and 872 with the in-file modules and without, 1,155, 3,780 and
5,863 with other patterns); the table below reads the 519 lines a library build can compile.

Each line's form is the `cfg` of its item, of the statement it stands in and of the modules
that hold it, read against the features each image turns on in `wz-capi-coop`
(`cargo tree -e features -i wz-capi-coop -p wz-capi-pico` of each image's feature set):

| image | lines it compiles |
|-------|------------------:|
| client (`pico-client-coop-nostd`) | 15 |
| pdef (`pico-default`) | 23 |
| api (`pico-api-coop-nostd`) | 29 |
| ship (`pico-ship-dll`) | 63 |
| none of the four | 456 |

None of the four turns on `std`, `router`, `open-plan`, `admin-space`, `transport-shm`,
`gossip`, `read-team`, `lease-beside-read`, `driven-reader`, `interceptors`, `link-tasks`
or `tls-rustls`; `wz_owners` (`build.rs`) needs `read-team` and is off in all four.

### 10.2 The classes

| class | what the line becomes |
|-------|-----------------------|
| P | a place reserved at the open: a row of the session's arena, or a slot of the process pools for an object no session holds |
| F | a fixed form: by value, a borrowed view, an array of a build bound, a walk with a callback in place of a list |
| A | the work of an adapter outside the core (a host's std family, a TLS provider, the router role, a host's configuration reader), which hands the core views and places |
| D | deleted: the second path beside a body that already does the work |
| I | an import, gone with the last use in its file |
| T | a test seam in a library file under `cfg(test)`, which moves into the tests |

| class | lines | of them in one of the four images |
|-------|------:|---------------------------------:|
| P | 105 | 14 |
| F | 44 | 14 |
| A | 261 | 9 |
| D | 12 | 12 |
| I | 55 | 14 |
| T | 42 | 0 |

### 10.3 Every line

Lines of one file, one class and one form share a row.

| file under `crates/wz-capi-coop/src` | lines | count | images | class | owner in the ultimate structure |
|---|---|---:|---|---|---|
| `engine.rs` | 822, 1203, 1254, 1272, 1316 | 5 | all four | D | `CoopConfig<Counted>` is the one config form; the host form and its count are the second path |
| `engine.rs` | 906 | 1 | all four | P | the groups rows of the arena, each endpoint's text written as a dial's is (`EndpointTexts`) |
| `engine/push/put.rs` | 695 | 1 | all four | F | the Push by value (the session core's `NetworkMessage`), as zenoh-pico's `_z_network_message_t` on the stack; dead where no lent publication declines |
| `lib.rs` | 93, 95, 97 | 3 | all four | I | an import, removed with the last use in its file |
| `open_source.rs` | 18, 19 | 2 | all four | I | an import, removed with the last use in its file |
| `open_source.rs` | 56 | 1 | all four | D | `CoopConfig<Counted>` is the one config form; the host form and its count are the second path |
| `open_source.rs` | 112, 127 | 2 | all four | D | the views are the one form of an endpoint text list; the strings are the second path |
| `engine.rs` | 12361 | 1 | pdef, api, ship | P | the groups rows of the arena, each endpoint's text written as a dial's is (`EndpointTexts`) |
| `engine.rs` | 17036, 17037, 17043, 17044 | 4 | pdef, api, ship | D | test helpers' listing; the session reads its ports where its links hold them (`listening()` of the links) |
| `host_group.rs` | 176 | 1 | pdef, api, ship | P | the group's receive buffer a row of the arena, as a unicast link's buffers are (`link_cells`) |
| `look_up.rs` | 29 | 1 | pdef, api, ship | I | an import, removed with the last use in its file |
| `look_up.rs` | 97 | 1 | pdef, api, ship | F | a view of the config's text, borrowed for the open's lookup |
| `engine.rs` | 25385, 25387, 26427 | 3 | api, ship | F | the port walks the faces with a callback, as zenoh-pico's `z_info_transports` calls one per transport |
| `engine/told.rs` | 339, 680, 683 | 3 | api, ship | F | the port walks the faces with a callback, as zenoh-pico's `z_info_transports` calls one per transport |
| `engine.rs` | 33 | 1 | ship | I | an import, removed with the last use in its file |
| `engine.rs` | 1669 | 1 | ship | F | a reference to the program's time base object (a slot of the process pools), no count |
| `engine.rs` | 2034 | 1 | ship | F | a reference to the program's object, which lies in a slot of the process pools |
| `engine.rs` | 2925 | 1 | ship | P | the shared key ids' link rows in the arena, counted at the open |
| `engine/push/atomic.rs` | 14 | 1 | ship | I | an import, removed with the last use in its file |
| `engine/push/atomic.rs` | 49, 56 | 2 | ship | F | the owned Push by value in its promise's row |
| `program_port.rs` | 15 | 1 | ship | I | an import, removed with the last use in its file |
| `program_port.rs` | 78, 85, 92 | 3 | ship | P | the program port's lock and table in a slot of the process pools; the port itself the program's |
| `time_base.rs` | 9 | 1 | ship | I | an import, removed with the last use in its file |
| `time_base.rs` | 90, 130 | 2 | ship | F | a reference to the program's time base object (a slot of the process pools), no count |
| `tls.rs` | 24, 25 | 2 | ship | I | an import, removed with the last use in its file |
| `tls.rs` | 209, 212, 247, 368, 369, 402, 403 | 7 | ship | P | one row of the arena for each TLS endpoint, as the endpoints' texts are rows (`EndpointTexts`) |
| `tls/mbedtls.rs` | 25, 28 | 2 | ship | I | an import, removed with the last use in its file |
| `tls/mbedtls.rs` | 237, 320, 321, 327, 328, 334, 335, 341, 342 | 9 | ship | A | the TLS provider's material (`wz-tls-rustls`, `wz-tls-mbedtls`), held in the provider's own fixed arena |
| `admin_space.rs` | 34, 35 | 2 | none | I | an import, removed with the last use in its file |
| `admin_space.rs` | 77, 79, 81, 82, 91, 93, 94, 107, 240, 242 | 10 | none | A | the host's admin space (`wz-admin`); the C library answers with `wz-capi-pico`'s own `admin_space.rs` |
| `admin_space.rs` | 227, 229 | 2 | none | A | the router role's host family (`wz-router-core`), built for a host only |
| `admin_space/config.rs` | 20, 21, 22 | 3 | none | I | an import, removed with the last use in its file |
| `admin_space/config.rs` | 46, 55, 64, 68, 80, 81, 120, 125, 168, 169, 175, 181, 184, 189, 207, 215, 220, 234, 243, 246, 252, 257, 258, 263, 279 | 25 | none | A | the configuration document's reader (`wz-open-plan`), which hands the open counted views |
| `admin_space/entities.rs` | 21, 22, 23 | 3 | none | I | an import, removed with the last use in its file |
| `admin_space/entities.rs` | 34, 35, 36, 37, 38, 89, 98, 99, 111, 133, 141, 144, 147, 160, 169, 181, 183, 196, 203, 204 | 20 | none | A | the host's admin space (`wz-admin`); the C library answers with `wz-capi-pico`'s own `admin_space.rs` |
| `advertised.rs` | 9, 11 | 2 | none | I | an import, removed with the last use in its file |
| `advertised.rs` | 21, 23, 31, 38, 47, 78, 80, 84, 85 | 9 | none | F | each locator written into the Hello's or the reply's slot as it is walked, no list |
| `arena.rs` | 5230 | 1 | none | T | a test seam in a library file, under `cfg(test)`: no library form compiles it |
| `endpoint_tails.rs` | 20 | 1 | none | I | an import, removed with the last use in its file |
| `endpoint_tails.rs` | 213 | 1 | none | A | the configuration document's reader (`wz-open-plan`), which hands the open counted views |
| `engine.rs` | 1961, 1974, 1984, 1989, 1999, 2000, 9978, 10439, 10532 | 9 | none | A | shared memory is a host's (`wz-shm-host`); its resolver is the host adapter's value |
| `engine.rs` | 2066, 2070, 2082, 2097, 2104 | 5 | none | F | a waker is a reference to its task's cell in the runtime's table, no count |
| `engine.rs` | 4220, 4225, 4226, 16840, 16847, 16850, 16983, 16984, 16993, 17217, 17218, 17227, 17789, 17797, 17800, 17806 | 16 | none | T | a test seam in a library file, under `cfg(test)`: no library form compiles it |
| `engine.rs` | 6811, 6827, 6831, 19783, 23996, 24015 | 6 | none | A | the configuration document's reader (`wz-open-plan`), which hands the open counted views |
| `engine.rs` | 7260, 7261, 17716, 17722, 17723, 25364, 25365, 25367, 25373, 25375, 25379, 26421 | 12 | none | A | a host-only listing or thread, the host adapter's (`wz-zenoh`, `wz-capi-c`) |
| `engine.rs` | 7770, 7822, 7826 | 3 | none | P | the owner pool's rows of `MOST_OWNERS` in the process's static, the ready set in place, the session's reach a `kept::Shared` in its arena; repaid by RL-6 step 3 (`docs/size/steps/reloc-free.md` 3.8.3) |
| `engine.rs` | 17054, 17056, 17064, 17065, 17075, 18534, 18543, 18545, 18551 | 9 | none | A | the host's admin space (`wz-admin`); the C library answers with `wz-capi-pico`'s own `admin_space.rs` |
| `engine.rs` | 19775, 20076, 23971, 23980, 23982, 24109, 25423, 25430, 26433 | 9 | none | A | the router role's host family (`wz-router-core`), built for a host only |
| `engine.rs` | 25396, 25397, 25401 | 3 | none | F | the port walks the faces with a callback, no list |
| `engine/aggregation.rs` | 19, 20 | 2 | none | I | an import, removed with the last use in its file |
| `engine/aggregation.rs` | 40, 42, 50, 121, 123 | 5 | none | A | the configuration document's reader (`wz-open-plan`), which hands the open counted views |
| `engine/aggregation.rs` | 54, 164 | 2 | none | A | the router role's host family (`wz-router-core`), built for a host only |
| `engine/decl_watch.rs` | 850 | 1 | none | T | a test seam in a library file, under `cfg(test)`: no library form compiles it |
| `engine/direct.rs` | 331 | 1 | none | A | shared memory is a host's (`wz-shm-host`); its resolver is the host adapter's value |
| `engine/direct.rs` | 7629 | 1 | none | F | the pace word a reference to the engine's own wake (`kept`), no count of its own |
| `engine/direct.rs` | 9188 | 1 | none | P | the owner pool's rows of `MOST_OWNERS` in the process's static, the ready set in place, the session's reach a `kept::Shared` in its arena; repaid by RL-6 step 3 (`docs/size/steps/reloc-free.md` 3.8.3) |
| `engine/direct.rs` | 9309, 9322, 16652, 16656, 16668, 16669, 16676, 16846, 16854, 16869, 16875, 16890, 16902, 16994, 17000, 17033, 17037, 17051, 17067, 17546, 17884, 17888 | 22 | none | T | a test seam in a library file, under `cfg(test)`: no library form compiles it |
| `engine/driven.rs` | 18, 19 | 2 | none | I | an import, removed with the last use in its file |
| `engine/driven.rs` | 113, 179, 209, 228 | 4 | none | P | the owner pool's rows of `MOST_OWNERS` in the process's static, the ready set in place, the session's reach a `kept::Shared` in its arena |
| `engine/egress.rs` | 24, 25 | 2 | none | I | an import, removed with the last use in its file |
| `engine/egress.rs` | 42, 98 | 2 | none | F | views of the face's credential and key rows; the gate by value |
| `engine/face_stats.rs` | 22 | 1 | none | I | an import, removed with the last use in its file |
| `engine/face_stats.rs` | 32, 35, 44, 46 | 4 | none | A | the host's admin space (`wz-admin`); the C library answers with `wz-capi-pico`'s own `admin_space.rs` |
| `engine/gossip.rs` | 184, 185, 341, 346 | 4 | none | A | the router role's host family (`wz-router-core`), built for a host only |
| `engine/gossip/grown.rs` | 10 | 1 | none | I | an import, removed with the last use in its file |
| `engine/gossip/grown.rs` | 20, 28, 66 | 3 | none | A | the router role's host family (`wz-router-core`), built for a host only |
| `engine/group.rs` | 1199 | 1 | none | F | views of the face's credential and key rows; the gate by value |
| `engine/group.rs` | 2375, 2376 | 2 | none | A | the host's admin space (`wz-admin`); the C library answers with `wz-capi-pico`'s own `admin_space.rs` |
| `engine/group.rs` | 2857 | 1 | none | A | shared memory is a host's (`wz-shm-host`); its resolver is the host adapter's value |
| `engine/ingress.rs` | 29 | 1 | none | I | an import, removed with the last use in its file |
| `engine/ingress.rs` | 127, 148, 170, 179, 187 | 5 | none | F | views of the face's credential and key rows; the gate by value |
| `engine/lease_task.rs` | 24 | 1 | none | I | an import, removed with the last use in its file |
| `engine/lease_task.rs` | 48, 79, 85, 105, 126, 154, 155, 156, 168, 186, 189 | 11 | none | A | a host-only listing or thread, the host adapter's (`wz-zenoh`, `wz-capi-c`) |
| `engine/lease_turn.rs` | 40 | 1 | none | I | an import, removed with the last use in its file |
| `engine/lease_turn.rs` | 84, 101, 200, 215 | 4 | none | F | the pace word a reference to the engine's own wake (`kept`), no count of its own |
| `engine/owners.rs` | 51, 52, 53 | 3 | none | I | an import, removed with the last use in its file |
| `engine/owners.rs` | 319, 360, 387, 396, 403, 426, 427, 434, 442, 445, 454, 464, 479, 506, 572, 636, 637, 667, 676, 697, 863, 963, 1119, 1143, 1160, 1321, 1485, 1592, 1598, 1628, 1635, 1637, 1706 | 33 | none | P | the owner pool's rows of `MOST_OWNERS` in the process's static, the ready set in place, the session's reach a `kept::Shared` in its arena; repaid by RL-6 step 3 (`docs/size/steps/reloc-free.md` 3.8.3) |
| `engine/path_tasks.rs` | 30, 32, 33 | 3 | none | I | an import, removed with the last use in its file |
| `engine/path_tasks.rs` | 94, 102, 169, 230, 231, 233, 234, 253, 261 | 9 | none | P | the path tasks' table and lanes, rows of the arena counted from the open's link statements |
| `engine/path_tasks/dispatch.rs` | 27 | 1 | none | I | an import, removed with the last use in its file |
| `engine/path_tasks/dispatch.rs` | 82, 89, 247, 281 | 4 | none | P | the path tasks' table and lanes, rows of the arena counted from the open's link statements |
| `engine/path_tasks/reads.rs` | 17, 18 | 2 | none | I | an import, removed with the last use in its file |
| `engine/path_tasks/reads.rs` | 43, 46, 48, 87, 89 | 5 | none | P | the owner pool's rows of `MOST_OWNERS` in the process's static, the ready set in place, the session's reach a `kept::Shared` in its arena; repaid by RL-6 step 3 (`docs/size/steps/reloc-free.md` 3.8.3) |
| `engine/push/atomic.rs` | 80, 87 | 2 | none | A | shared memory is a host's (`wz-shm-host`); its resolver is the host adapter's value |
| `engine/push/put.rs` | 963 | 1 | none | A | shared memory is a host's (`wz-shm-host`); its resolver is the host adapter's value |
| `engine/query.rs` | 286, 288 | 2 | none | T | a test seam in a library file, under `cfg(test)`: no library form compiles it |
| `engine/registry.rs` | 719, 720, 771, 775, 778, 781 | 6 | none | A | shared memory is a host's (`wz-shm-host`); its resolver is the host adapter's value |
| `engine/router_role.rs` | 34 | 1 | none | I | an import, removed with the last use in its file |
| `engine/router_role.rs` | 125, 126, 130, 131, 143, 151, 166, 170, 171, 179, 182, 291, 346, 348, 352, 358, 359, 362, 369, 370, 421, 506, 534, 589, 694, 695, 730, 831, 832, 844, 854, 861, 950, 1057, 1108, 1113, 1119, 1123, 1124, 1163, 1217, 1218, 1221, 1232, 1233, 1243, 1410, 1447, 1448, 1472, 1627, 1640, 1649, 1788, 2048, 2263, 2265, 2268, 2324, 2328 | 60 | none | A | the router role's host family (`wz-router-core`), built for a host only |
| `engine/told.rs` | 355, 738, 775, 809 | 4 | none | A | the host's admin space (`wz-admin`); the C library answers with `wz-capi-pico`'s own `admin_space.rs` |
| `open_plan.rs` | 616, 617, 644 | 3 | none | A | the credential reader of the host's document (`wz-auth`, `wz-open-plan`) |
| `open_plan.rs` | 761, 786, 790 | 3 | none | A | the configuration document's reader (`wz-open-plan`), which hands the open counted views |
| `scout_answer.rs` | 21, 23 | 2 | none | I | an import, removed with the last use in its file |
| `scout_answer.rs` | 53, 84, 86, 90, 94, 108, 116, 117, 123, 145, 147, 263 | 12 | none | P | the scout window's rows, `MAX_SCOUT_INTERFACES` of them, and one datagram slot, reserved at the open |
| `scout.rs` | 18 | 1 | none | I | an import, removed with the last use in its file |
| `scout.rs` | 262, 277, 278 | 3 | none | P | the scout window's rows, `MAX_SCOUT_INTERFACES` of them, and one datagram slot, reserved at the open |
| `scout/autoconnect.rs` | 16 | 1 | none | I | an import, removed with the last use in its file |
| `scout/autoconnect.rs` | 44, 54, 56, 87, 88, 89, 90, 96 | 8 | none | P | the scout window's rows, `MAX_SCOUT_INTERFACES` of them, and one datagram slot, reserved at the open |
| `secure_material.rs` | 85, 98, 141, 200, 202, 221, 222, 226, 227, 267, 282, 285, 287, 288, 289, 294, 296, 303 | 18 | none | A | the configuration document's reader (`wz-open-plan`), which hands the open counted views |
| `start_window.rs` | 29, 56 | 2 | none | A | the configuration document's reader (`wz-open-plan`), which hands the open counted views |
| `tls.rs` | 289, 299 | 2 | none | P | one row of the arena for each TLS endpoint, as the endpoints' texts are rows (`EndpointTexts`) |
| `tls/dtls.rs` | 20, 21, 22 | 3 | none | I | an import, removed with the last use in its file |
| `tls/dtls.rs` | 46, 84, 95, 96, 115, 116, 189 | 7 | none | P | a DTLS port's memory a row of the arena; its endpoint the endpoint row's text |
| `tls/mbedtls.rs` | 369, 370, 375, 376 | 4 | none | A | the TLS provider's material (`wz-tls-rustls`, `wz-tls-mbedtls`), held in the provider's own fixed arena |
| `tls/rustls.rs` | 13, 14 | 2 | none | I | an import, removed with the last use in its file |
| `tls/rustls.rs` | 42, 43, 48, 51, 58, 59, 64, 67, 77, 78, 83, 86, 99 | 13 | none | A | the TLS provider's material (`wz-tls-rustls`, `wz-tls-mbedtls`), held in the provider's own fixed arena |

### 10.4 zenoh-pico's body for the same work, with its bytes

Bytes are of the explain reports of measured commit c93831f2fc (2026-12-19, zenoh-pico pin
6a881c21dad1, gcc 13.3.0): api, and client where it differs. wz's bytes are of the body each line
stands in: none of the lines in the four images links a symbol of its own heap work (10.6).

| work | wz lines | wz body, api bytes | zenoh-pico body | zenoh-pico, api bytes |
|------|----------|--------------------|-----------------|-----------------------|
| the endpoints of the config | `engine.rs` 822-1316, `open_source.rs` 56-127 | the open's walk of the views (`open_source`), 995 (client 809); the host form links nothing | a map of strings, parsed at the open: `include/zenoh-pico/utils/config.h` @ `typedef _z_str_intmap_t _z_config_t;`, `src/net/session.c` @ `z_result_t _z_open(_z_session_rc_t *zn, _z_config_t *config, const _z_id_t *zid) {` | `_z_open` 505 (308), `_z_open_connect_locator` 1,102, `_z_open_locators_peer` 423, `_z_open_locators` 402, `_z_open_bind_listener` 275, `_z_open_locators_client` 150, `_zp_config_insert` 79 + 123, `_zp_config_insert_string` 73 + 73, `_z_str_intmap_from_strn` 94 (421), `_z_config_client` 183 |
| an endpoint's text to a locator | the same | the same | `src/link/endpoint.c` @ `z_result_t _z_endpoint_from_string(_z_endpoint_t *ep, const _z_string_t *str) {` | `_z_endpoint_from_string` 89, `_z_locator_from_string` 423, `_z_endpoint_config_from_string` 294, `_z_locator_metadata_from_string` 184, `_z_endpoint_parse_port` 245, `_z_endpoint_parse_host` 181, `_z_locator_clear` 80, `_z_endpoint_clear` 14 |
| a group's endpoint and its receive buffer | `engine.rs` 906, 12361, `host_group.rs` 176 | the group's transport state (`host_group`), 439 | the batch buffer made on the heap at the transport's creation: `src/transport/multicast/transport.c` @ `ztm->_common._zbuf = _z_zbuf_make(Z_BATCH_MULTICAST_SIZE);` | `_z_multicast_transport_create` 540 (6), `_z_multicast_open_peer` 409, `_z_zbuf_make` 166, `_z_wbuf_make` 164 |
| the lookup's interface | `look_up.rs` 97 | the lookup (`look_up`), 783 | the interface's name cloned into the endpoint's map: `src/session/scout.c` @ `char *iface_name = _z_str_clone(iface);` | `_z_scout_inner` 1,930, `_z_scout_process_hello` 228, `_z_str_clone` 53, `_z_svec_expand` 229, `_z_svec_append` 84, `_z_svec_make` 60 |
| the faces a program lists | `engine.rs` 25385-26427, `engine/told.rs` 339-683 | the standing faces (`standing`), 657; `face_snapshots` links no symbol of its name | a callback for each transport and link: `src/api/api.c` @ `z_result_t z_info_transports(const z_loaned_session_t *zs, z_moved_closure_transport_t *callback) {` | `z_info_transports` 274 + 67, `z_info_links` 754 + 133, `_z_info_link_make` 202, `_z_info_link_move` 264 |
| a put's network message | `engine/push/put.rs` 695 | `owned_push` links no symbol (`LENT_PUBLICATION_MAY_DECLINE` is false, its early return at `put.rs` 672) | the message on the caller's stack: `src/net/primitives.c` @ `_z_n_msg_make_push_put(&msg, &wireexpr, payload, encoding, qos, timestamp, attachment, reliability,` | `_z_n_msg_make_push_put` 426, `_z_n_msg_make_push_del` 181 |
| the ports a session listens on | `engine.rs` 17036-17044 | links nothing outside the tests | none: zenoh-pico lists no ports | 0 |
| TLS, the time base, the program port, promises | `tls.rs`, `tls/mbedtls.rs`, `time_base.rs`, `program_port.rs`, `engine/push/atomic.rs` | ship only: no explain report of the ship image is measured | none at this pin: `src/link/transport` holds `bt`, `common`, `serial`, `tcp`, `udp` and `upper`, no TLS | not measured |

zenoh-pico does each of these jobs with its heap (`malloc` 371, `__malloc_grow_chunk` 283,
`realloc.c` 393, `free.c` 235 of picolibc in api, 1,521 bytes of the heap area); wz does them in
places it reserved at the open, and the lines above are what the replacement takes off the
library so that no `alloc` is left to link.

### 10.5 The wz bodies the replacement deletes

- `CoopConfig`'s host form: the default argument `E = Vec<String>` (`engine.rs` 822),
  `impl EndpointList for Vec<String>` (`open_source.rs` 56), `CoopConfig::counted`
  (`engine.rs` 1203-1272), the strings' arm of `CoopConfig::endpoint_text` (`engine.rs` 1316),
  `EndpointTextList::strings` (`open_source.rs` 112, 127) and
  `impl<F: FnOnce() -> CoopConfig> OpenSource for F` (`open_source.rs` 381). `CoopConfig<Counted>`
  with its views (`OpenInput`, `OpenEndpoints`) is the one form; the host programs
  (`wz-zenoh`, `wz-capi-c`, the fuzz target `coop_read.rs`) hand views of their own strings.
- `Session::listening` (`engine.rs` 17036): its callers are test worlds
  (`wz-capi-pico/src/sim_world_surface.rs`), which read the links' `listening()`.
- `Session::face_snapshots` and `Telling::standing_faces` returning a `Vec` (`engine.rs` 25385,
  26427; `engine/told.rs` 339, 680): one walk with a callback, which the host ports
  (`wz-capi-c`'s `events.rs`, `wz-zenoh`, `wz-capi-core`'s `engine_port.rs`) call through `SessionApi`.
- The `Box` of `owned_push` (`engine/push/put.rs` 695) and of `Promised::Owned`
  (`engine/push/atomic.rs` 49, 56): the `Push` by value.
- `GroupJoin::endpoint: String` (`wz-capi-port/src/group.rs`) and its clearing in `plan_group`
  (`engine.rs` 12361); `LookSockets::interface: Option<String>` (`look_up.rs` 97);
  `GroupRx<Vec<u8>, L>` (`host_group.rs` 176).
- `ClockMovesWord`'s and the link clock's `Arc` (`engine.rs` 1669, `time_base.rs` 90, 130);
  `SessionSampleJudge`'s `Arc` (`engine.rs` 2034); `HostTls`'s `Vec`s and
  `EndpointDial::endpoint: String` (`tls.rs` 209-403); `OpenKeyIds::links` (`engine.rs` 2925).
- The test seams of the T rows: into the tests that call them.
- Last, `extern crate alloc` of `lib.rs` and the prelude's `Box`, `String`, `ToString`
  and `Vec` (`lib.rs` 93-97).

The A rows are not rewritten in the core: their families (`router`, `admin-space`,
`open-plan`, `transport-shm`, `tls-rustls`, the host's `std` tasks) move into the adapter
crates that already hold the rest of that work (`wz-router-core`, `wz-admin`,
`wz-open-plan`, `wz-shm-host`, `wz-tls-rustls`, `wz-tls-mbedtls`, `wz-capi-c`), and the
core keeps only the port each calls.

Two bodies below the core keep the image on the allocator after the core's lines are gone, so the
replacement deletes them too (found by the design of the slot's nodes, `docs/coop-slot-nodes.md`
section 4):

- The `alloc` bound of `wz-runtime-coop`'s `faces`, `once_rows`, `pump_rows`, `transport`
  and `dial` (`wz-runtime-coop/src/lib.rs` 357-398, each built only with `alloc` and
  `target_has_atomic = "ptr"`): what each holds is a row the open reserves, so each is built
  without `alloc`, its rows lent by the open as the core's are.
- The heap forms of the three stores (`chunks`, `byte_cells`, `link_cells`): `HeapByteCells`,
  `link_cells::OnHeap` with `link_storage::HeapBuffers`, and `wz_heap::take_block` where the
  chunks' pool is taken of the heap. `link_cells::OnHeap` and `link_storage::HeapBuffers` are
  taken by the replacement `AO` (`docs/size/steps/listener-face-at-open.md` section 4), not by
  this one: one owner for each body. The lent forms the open already reserves (`LentByteCells`,
  `LentBuffers`, the arena's chunk table) are the one form, so no image reaches the heap
  through them. This takes the place of the ruling of 2026-12-17 that kept their heap
  (`docs/size/steps/per-session-bound.md`): without it no image is built without an allocator.

### 10.6 The target of each case

What the measured images link of the allocator, from the same explain reports:

| case | allocator bodies linked | bytes | where they come from |
|------|-------------------------|------:|----------------------|
| client | `RawVecInner::finish_grow` | 131 | callers not named by the report |
| client | `CHeap`'s `alloc` and `alloc_zeroed` (`wz-cdylib-runtime`) | 36 | the C heap the global allocator calls |
| api | `RawVec`'s `finish_grow`, `do_reserve_and_handle`, `capacity_overflow`, `handle_error` | 319 | callers not named by the report |
| api | `Arc<dyn Fn(&QueryRef, ..)>`'s drop | 92 | `wz-session-core`'s `query_sink` |
| api | `Arc<Answerer>`'s drop | 84 | `wz-capi-pico`'s `admin_space` |
| api | `Arc<AtomicBool>`'s drop | 14 | not named by the report |
| api | `OwnBatch<Box<[u8]>>` | 99 | `wz-session-mcu`'s `group_drive` |
| api | `CHeap`'s `alloc`, `alloc_zeroed`, `realloc` | 86 | the C heap the global allocator calls |
| pdef, ship | | not measured | no explain report of these images is taken |

So `wz-capi-coop`'s own lines link no allocator body in client and api: deleting them moves those
images by about 0, and the allocator bodies above (167 bytes in client, 694 in api) go only when
every core crate has no `alloc` (`wz-session-core`, `wz-session-mcu`, `wz-capi-pico`), the
steps after this replacement's. The targets:

| case | bytes | allocations after the open | RAM (data, bss and the heap's peak) |
|------|-------|---------------------------|-------------------------------------|
| client | at most 0 over each step of `wz-capi-coop`; -167 when no core crate links `alloc` | 0 | not measured: needs a size-verdict receipt of data and bss and the count of allocations after the open; target no growth |
| pdef | at most 0 | 0 | not measured, the same; target no growth |
| api | at most 0 over each step; -694 when no core crate links `alloc` | 0 | not measured, the same; target no growth |
| ship | at most 0; the TLS provider's caches move to its own fixed arena | 0 | not measured, the same; target no growth |

zenoh-pico's heap in the speed matrix's cells peaks at 8,360 to 9,960 bytes (9.2); a wz session's
reservation at the open is what holds the same work there, and its peak after the open is its
reservation, with nothing allocated beside it.

### 10.7 The steps

1. This note and its register row (`deploy/size-steps/register/NH-coop.toml`).
2. D: the host form of `CoopConfig`, `Session::listening`, the T seams into the tests.
3. F: the faces' walk, the `Push` by value, the views of the group's endpoint and the lookup's
   interface.
4. P: the group's receive buffer, the program port, the promises' rows, the TLS endpoints' rows, the
   clocks by reference.
5. P below the core: `wz-runtime-coop`'s `faces`, `once_rows`, `pump_rows`, `transport` and
   `dial` built without `alloc`, their rows reserved at the open; then the three stores' heap
   forms deleted, the lent form of each the one form (section 10.5).
6. A: the host families into their adapters, then `extern crate alloc` off `wz-capi-coop` and
   off the crates of step 5.

Each step measures the four images (`scripts/size-verdict.sh`), records its deltas in the
register row and lands as it is ready; the replacement is judged when step 6 lands: no `alloc` in
`wz-capi-coop` or below it in an image, no old path beside the new one and no growth of RAM.
