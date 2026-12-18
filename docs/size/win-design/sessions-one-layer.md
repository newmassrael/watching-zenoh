# The sessions area as one layer: the structure that replaces the step pieces

Lane `ws-conn-1216` (design for `win-sessions`). Status: design, 2026-12-16. Nothing here was
built or measured by this lane. Every figure comes from the explain reports
`explain-pico-api-coop-nostd.json` and `explain-pico-client-coop-nostd.json` (size ledger
`--explain`, pin `6a881c21dad1`, 2026-12-15), read by body and by source owner. Every
estimate is marked as one. The owner's charge is that the area is won by structure, not by step
pieces of 0.3 to 1.3 KB. A step counts only where it deletes a layer, a copy or an indirection
whole.

Area, `pico-api-coop-nostd`: now 155,270 B / target at most 50,269 B / zenoh-pico 55,451 B
(over by 99,819). `pico-client-coop-nostd`: 49,480 / 27,004 (over by 22,476).

## 1. The jobs, wz body against zenoh-pico body

The job table of `win-sessions.md` section 3 stands, read again on the JSON. One fact of it
decides the structure: **every job that wz writes once, as one body over one table, is already at
or under zenoh-pico's same job.** Every job that is far over is a job wz writes in two layers.

| job | wz | zenoh-pico | wz / pico | how wz writes it |
|---|---:|---:|---:|---|
| REPLAY (Interests, replay) | 6,021 | 6,709 | 0.90 | the told sets, one table |
| LIVE (liveliness) | 2,345 | 6,154 | 0.38 | the key arena, one table |
| FILTER (write filters) | 3,414 | 3,227 | 1.06 | one filter row |
| TASKS (tasks, admin, encodings) | 1,876 | 2,561 | 0.73 | one body each |
| DECL | 24,342 | 5,283 | 4.6 | engine `declare_row`, `declare_entity`, `registry::admit_to` over core `SessionTables::declare`, `undeclare_row`, `admit_listener` |
| QUERY | 25,011 | 13,467 | 1.9 | engine `get_on`, `retire_gets_by`, `hand_reply`, `run_peer_queryable` over core `get_legs`, `query_rows`, `reply_hold` |
| READ | 19,368 | 1,782 | 10.9 | engine `Session::look`, `session_turn` over core `SessionState::look`, `face_table`, `face_read` |
| GROUP | 15,873 | 83 | - | engine `group_step`, `settle_groups` over core `multicast_dispatch`, `group_step` |
| PUT | 15,276 | 593 | 25.8 | engine `put_on_faces`, `decide_put` over core `send_place::push_within`, `chain_from` |
| OPEN | 9,522 | 4,718 | 2.0 | engine `assemble`, `lend_session` over core places |
| DELIVER | 7,232 | 3,696 | 2.0 | engine `call_pinned`, `pin_walk` over core `*::in_place`, `row_callback` |
| CONN | 5,535 | 848 | 6.5 | engine `tell_faces` over core `face_plane` (WS-1, on its branch, deletes the hub) |
| REMOTE | 5,264 | 1,650 | 3.2 | engine `DirectSink::declare` over core `dispatch_declare_record`, `resolve_rows` |
| ADV, SCOUT, TEXT, REST | 14,191 | 4,680 | 3.0 | doors and host beside the job (WS-2, WS-3, WS-4) |

The one-table jobs sit between 0.38 and 1.06 of zenoh-pico. That range is the bound by
construction used in section 4: a job rewritten as one body over one table lands where those four
already are.

## 2. The layers, zenoh-pico against wz

zenoh-pico's session is one struct, `_z_session_t` (`vendor/zenoh-pico/include/zenoh-pico/net/session.h`
@ `typedef struct _z_session_t {`):

- **The struct.** It holds its transport (`_tp`) and one list per kind (`_subscriptions`,
  `_local_queryable`, `_pending_queries`, `_local_resources`, `_local_tokens`,
  `_write_filters`, `_local_interests`, the connectivity listener maps), guarded by one mutex
  (`_mutex_inner`).
- **API side.** An API call is one function of `net/` (`_z_declare_subscriber`, `_z_write`,
  `_z_query`, in `primitives.c`, 6,413 B). Each one builds its message, writes its list and
  calls the transport.
- **Receive side.** A received message is one function of `session/` (`_z_handle_network_message`,
  746 B), which calls the one trigger of its kind (`_z_trigger_subscriptions_impl`,
  `_z_trigger_queryables`, ...). Each trigger walks its list.
- **Depth.** From a door to a list is one call deep, and from a message to a callback is two.

wz's same path, as it compiles into the image:

| zenoh-pico | wz | wz bytes (source owner) | wz-only? |
|---|---|---:|---|
| `_z_session_t` (one struct) | `PicoSessionHandle` → coop `Session<L, C, Abi>` → `StatePlaces` and the region → core `SessionState` → `SessionTables` → one plane per kind | - | four layers of holder for one |
| fields of the struct | `runtime_cell` accessors over tables placed in the session's region (`coop::region`, `open::region`, `placed`, `table_growth`, `plane_lock`) | 3,541 + 3,049 | **yes**: an indirection per table read |
| `net/primitives.c` (one function per API op) | coop engine session methods (`engine.rs`, `push`, `query`, `get`, `replies`, ...) | 35,762 in `engine.rs` alone; 59,439 in the engine's session modules | half: the op, written again over the core's half |
| (none) | the engine's own view of the rows: `registry` (`Dispatch`, `CoopSinks`, sets), `reach`, `hold`, `column`, `ledger`, `filter_scope` (`pinned` and `deliveries`, counted here before, are the hand-out and the threads' hold: no view, `docs/size/steps/deliver-one-hand-out.md` section 4) | 7,646 | **yes**: a second index of rows the core already holds |
| (none) | the seam: traits of the engine, most implemented on `SessionState` (`Declarations` 3,628, `LinkPlan` 1,128, `Replays` 1,101, `FaceSets` 1,017, `SendTo` 849, `LegAfterTake` 712, `AddedFaces` 598, `Timing` 428, `FaceLinks`, `MemberReplies`, `OtherSets`, `Ending`, `FaceWires`, `GroupFaces`, ...) and the order values built to cross it | 10,339 (bodies) | the trait is; its bodies are not: they are each job's own work, counted in that job (section 1). Only the five crossed through a vtable cost dispatch of their own |
| `session/*.c` lists and triggers | core `session_tables` (one plane per kind, `own_key`, `told`) | 20,555 | no, but per kind |
| one trigger per kind | per-kind copies of the hand-out: `pubsub::in_place`, `reply::in_place`, `query::in_place`, `slot_observer`, `row_callback`, `reply_hold`, `query_rows`, `declare::*` | 12,545 | copies: one per kind where pico's triggers share one list walk shape |
| `session/rx.c` | engine `registry::Dispatch` + `direct::DirectSink` + core `slot_observer::dispatch_declare_record` + engine `push::receive` | (in the rows above) | two dispatchers for one |
| `_tp` (its transport) | core `send_place`, `face_table`, `face_plane`, `face_read`, `face_rejoin`, `byte_run`, `due_word`, `unit_walk`, `tx_ring`, `periodic_jobs`, timers | 20,122 | no: transport code placed in the session crate |
| the transport's multicast | core `multicast_dispatch`, `group_step`, `multicast_*`, `group_locator` | 7,612 | no: transport code placed in the session crate |
| `_config` (strings it keeps) | `endpoint`, `address_text`, `locator_grammar`, text writers, `LinkTexts::copied` | 5,836 | **copies**: three readers and a copy per row |
| C's own null checks | inlined `core::option` 11,896, `core::ptr` 5,677, `core::sync::atomic` 5,266, `core::num` 3,236, `core::result` 3,110, `core::mem` 1,823, ... | 45,280 inside the rows above | cross-cutting: 29% of the area is library code inlined into wz bodies (zenoh-pico: 62 B) |

The client case has the same shape: engine 19,723, core 29,757, seam 2,465, the engine's row view
1,844, cells 934, tables 13,256, transport code 5,520, text 2,666, inlined library code 14,426.

**What wz has and zenoh-pico does not:**

1. a second index of the rows, the engine's (7.6 KB);
2. the seam between the engine and the core, with its orders: 10.3 KB of bodies, but those
   bodies are the jobs' own work; the seam itself is the dispatch of the five `dyn` traits;
3. the region placement and the cells over it (6.6 KB);
4. a per-kind copy of each hand-out (12.5 KB);
5. two dispatchers of a received message;
6. three text readers and a text copy per row (5.8 KB);
7. the job's op written twice, once in the engine and once in the core (the rest of the
   engine's 59 KB).

The transport code (27.7 KB) is not a wz-only layer. It is code of another layer that the ledger
counts here.

## 3. The structure that replaces them

**One session struct, one layer, one relation.**

- **S0. The session is the core's one struct.** `SessionState` becomes wz's `_z_session_t`.
  - It holds the transport handle, one relation of rows, the key arena, the gets and the told
    sets, as plain fields under the session's one lock.
  - A door calls one method of it through the session handle, so a door is one call deep, as in
    pico.
  - The coop engine crate keeps the read task, the waits, the timers and the links. These are
    counted in driver and transport since `0a76673413`. It keeps no session work: no session
    method, no row view, no seam.
- **S1. One relation of rows.**
  - Every entity kind is a row of one relation: subscriber, queryable, liveliness subscriber,
    token, publisher filter, matching listener, querier, face watcher and get.
  - The relation is one index and one body per operation over per-kind slot tables, each
    sized to its own row, not one row type. One row type sized to the largest kind costs RAM
    in every slot of the smaller kinds; the face plane showed it (a sink in a listener's row
    was 152 B where its own entry is 40 B).
  - The row's kind is a column of static facts: callback kind, wire declaration, Interest
    answer, key policy. Declare, undeclare, match, pin and end are one body each for every kind.
  - A received message is matched by one dispatcher, pico's `_z_handle_network_message`,
    against the relation. The relation is the one index of the rows: the engine's view goes.
- **S2. Fields, not placed cells.**
  - The relation and the arena are sized once at the open, from the session's limits, in one
    allocation (the no-heap image: one region with one header per table).
  - They are read as fields of the struct, with no `runtime_cell` accessor and no region
    lookup per table.
  - Runtime-sized tables stay (owner decision of the runtime config): the size is read once, not
    per access.
- **S3. A job's op written once.** Each API op is one method of S0 that builds its message,
  writes the relation and calls the transport. These are put, get, reply, declare, open and
  close. The engine's half of each op (`put_on_faces`, `decide_put`, `get_on`,
  `retire_gets_by`, `hand_reply`, `assemble`, `lend_session`, `declare_row`) is
  deleted with the engine layer.
- **S4. Transport code in the transport.**
  - The core's transport modules and the group's session move to the transport's crate, where
    pico counts them: `send_place`, `face_table`, `face_plane`, `face_read`,
    `face_rejoin`, the dues, `multicast_*`, `group_step`.
  - This is a place: it changes no image. It is listed apart and judged in the transport area
    against pico's transport.
- **S5. Text once.** One locator reader in L0, as WS-2 already plans:
  - WS-2a: one reader for the group and the scout.
  - WS-2b: the door's second reader and the engine's rewrite of the text go.
  - WS-2c, new: a link's text is kept once, by the link, and the reports read it there.
    `LinkTexts::copied` and `dialled_text` go.
- **S6. Rows proven by their handle.**
  - A row handle is checked once, where it is made. Reads through it are infallible, so the
    `Option`, `Result` and checked-index code inlined at every access goes. That code is
    20.6 KB of library code today (`option`, `result`, `slice::index`, `num`).
  - An image built without threads takes the lock family whose words are plain cells, not
    atomics (5.3 KB of `core::sync::atomic` inlined today).
  - This is the one structure measured before it is committed (section 6).

What disappears whole is listed in section 2: the engine's session layer, the row view, the seam
and its orders, the cells over the region, the per-kind hand-out copies, the second dispatcher, and
the text readers and copies. The core's per-kind planes become the relation.

## 4. Steps and their estimates

Each step deletes what it names, whole. Owners are the lanes of `win-sessions.md` section 3; a
step that crosses several lanes names each lane's part.

| step | deletes (whole) | replaced by | jobs | owner | estimate, image | estimate, place |
|---|---|---|---|---|---:|---:|
| **OL-1 the dyn seams out** (WS-F; folded into RXD-F1 and OL-3) | the five seams crossed through a vtable (`FaceSets`, `OtherSets`, `SendTo`, `LegAfterTake`, `MemberReplies`) go with the face table read with no vtable (RXD-F1, `docs/size/steps/row-view-by-job.md`; OL-2d withdrawn) and the ops (OL-3) that call them; a step that first writes concrete calls OL-2d then deletes is not taken | - | all | ws-conn | 0 apart | - |
| **OL-2a one relation: declare** (WS-R) | the declarations' per-kind bodies (`declare::*`, `*::in_place`) | S1: one index, one declare and undeclare | DECL, FILTER | L3-1 | 500 to 1,500 | - |
| **OL-2b one relation: match and deliver** | the core's hand-out copies (`slot_observer`, `row_callback`) and the second dispatcher | S1: one dispatcher, one hand-out | REMOTE, DELIVER | perf-rx | 8,000 to 11,000 | - |
| **OL-2c one relation: gets** | `query_rows`, `reply_hold` | S1: a get a row | part of QUERY | sz-get | 1,500 to 3,000 | - |
| **OL-2d one relation: the engine's row view** (withdrawn 2026-12-18 by the coordinating session; the rows after it follow OL-2a) | `registry`, `reach`, `hold`, `column`, `ledger`, `filter_scope` (DELIVER's `pinned` and `deliveries` give 0; read by job, no body to delete: `docs/size/steps/row-view-by-job.md`) | S1: the relation the one index | CONN, DECL | rx-deliver | 0 | - |
| **OL-3 the op once** | the engine's half of each op (`put_on_faces`, `decide_put`, `get_on`, `retire_gets_by`, `hand_reply`, `run_peer_queryable`, `assemble`, `lend_session`, `Session::close`, `Session::look`, `session_turn`, `declare_row`, `declare_entity`) | S3: one method each | PUT, QUERY, OPEN, READ, DECL | perf-tx (PUT), sz-get / edge-doors (QUERY), session-open (OPEN), readturn (READ), L3-1 (DECL) | 18,000 to 26,000 | - |
| **OL-4 fields, not cells** | `runtime_cell` accessors, `coop::region`, `open::region`, `placed`, `table_growth`, `StatePlaces` lookups | S2 | all | session-open (open), rx-deliver-1218 (cells; was ws-conn) | 4,000 to 6,000 | - |
| **OL-5 rows proven by their handle** | per-access `Option` / `Result` / checked-index code; atomics of a threadless image | S6 | all | rx-deliver-1218 (measure first; was ws-conn) | 3,000 to 6,000 | - |
| **OL-6 transport in the transport** | (moves) the core's transport modules and the group's session | S4 | READ, PUT, GROUP | readturn, perf-tx, l3-group | - | 15,000 to 18,700 |
| **OL-7 text once** | WS-2a, WS-2b, WS-2c (`LinkTexts::copied`, `dialled_text`) | S5 | TEXT | ws-text-scout | 2,500 to 4,000 | 2,600 to 3,200 |
| landed or under way | WS-1 (CONN), WS-3 (SCOUT), WS-4 (ADV) | | | ws-conn, ws-text-scout, unowned | 3,600 to 5,700 | - |
| **sum** | | | | | **46,100 to 70,200** | **17,600 to 21,900** |

The low ends sum to 63,700, and the high ends (92,100) fall short of the gap.

**OL-1 read again (2026-12-16).** The first estimate (9,000 to 12,000) counted the bodies of the
seam's traits as the seam's cost. Read by symbol, they are `<SessionState<..> as LinkPlan>::open_ports`
and the like: the engine's own work, which an inherent method would compile to as well. Deleting
a trait that one type implements deletes no byte. What the seam alone costs is the dispatch of
the five traits crossed through a vtable. The trait bodies stay counted in their jobs (OPEN, CONN,
QUERY, GROUP, DECL), whose rows OL-2 and OL-3 are. REPLAY (`Replays`) is already under its bound
and gives nothing. So the step table's low end no longer covers the gap; the cross-check by job
below still does, because it never counted the seam apart.

The register (`deploy/size_register.toml`) holds each part as a step of its owner. OL-1
folds WS-F, OL-2a to OL-2d fold WS-R, and OL-7 is folded into WS-2. OL-3 is split by job:

- OL-3a PUT, perf-tx, 6,000 to 9,000
- OL-3b READ, readturn, 5,000 to 7,000
- OL-3c QUERY, sz-get, 3,000 to 5,000
- OL-3d OPEN, session-open, 2,500 to 3,500
- OL-3e DECL, L3-1, 500 to 1,500

OL-4 is split into OL-4a (open, session-open) and OL-4b (cells, ws-conn; rx-deliver-1218 since
2026-12-18 by the coordinating session's decision), 2,000 to 3,000 each.
OL-6 is split into OL-6a (readturn), OL-6b (perf-tx) and OL-6c (l3-group). OL-6b is 0: the
send state is already one (`transport_tx::BatchTx` is `send_place::SendPlace`), so there is no
second copy on the session's side to delete, and a move of code as it stands only moves bytes
between areas. OL-6c is read in `docs/size/steps/group-one-face.md` section 0.6: the ledger's
rules moved 5,255 B at `a73668e755`, three more rules move the last 787, and what stays in the
area are lines of shared modules inside the group's bodies, which OL-8c's steps delete.

**OL-6a read again (2026-12-18): its completion proof.** Read on the explain reports of
`45543c07c9` (the three cases' JSON of 2026-12-18), whose moved modules main still holds as read
(one line of `link_step` changed since). A byte is placed by the owner of its innermost frame, so
the bytes below are each module's own frames, wherever they are inlined; the library code inlined
under them moves with them and is read by the step's build. OL-6a deletes no body and changes no
code: it is a place, and every image (nostd, pdef, api, ship) stays at 0.

What the `_tp` row of section 2 holds, read by module doc and by zenoh-pico's file of the same work:

- **Moves (OL-6a).** The face table and the link a face's row holds (`face_table`, `row_link`);
  a face's read and the walk of a datagram's units (`face_read` with `face_read::walk`,
  `unit_walk`) and the unit judged by its link's step (`link_step`); a face's fragments
  rejoined (`face_rejoin`); a peer's receive row (`peer_rx`); the link's due word, the
  session's timers and the lease verdict (`due_word`, `session_timers`, `lease`); the duties
  of the link's and the members' machines (`duty_outbox`); the close's reason
  (`close_reason`); a link's facts placed at its session (`link_facts`). zenoh-pico counts each
  in `src/transport` (table below). None of them names a module of the session's tables: their
  `crate::` uses are value types (`session_zid`, `qos`, `policy`, `reliability`,
  `parse_error`, `judged`, `extfragment`, `transport_refusal`, `face::EndNames`) and
  `runtime_cell`.
- **Stays, OL-6b's (perf-tx).** The send side: `send_place`, `tx_ring`, `send_gate`,
  `transmitted`.
- **Stays, not transport.** `byte_run` is a payload's byte string (zenoh-pico's `_z_bytes_t`, in
  its collections). `face_plane`, `face` and `face_listener_rows` are the faces as the
  program's watchers and reports read them (CONN; zenoh-pico's `src/api/connectivity.c`).
  `periodic_jobs` are the session's tickers (zenoh-pico's advanced publisher's and subscriber's
  tasks, in `src/api`). `face_row` is the session half of a face's row, by its own module doc.
- **Moved before.** The engine's read of each face's link, its faces and its keep-alives
  (`engine::direct`, `faces_added`, `standing`, `lease_task`, ...) at `0a76673413`, and
  the group's session at `a73668e755`, both 2026-12-15.
- **Deleted, not moved.** The engine's read turn (`Session::look`, `session_turn`,
  `walk_dues`, `Timing`) is session work in `wz_capi_coop::engine` that l3-W1 and RD-1
  delete; a place step does not carry it.

The moved code against zenoh-pico's same job (bytes api / client / peer; a zenoh-pico body's
copy inlined in `include/zenoh-pico/transport/transport.h` is counted with it):

| job | wz owners moved | wz api | client | peer | zenoh-pico bodies (`src/transport`) | pico api | client | peer |
|---|---|---:|---:|---:|---|---:|---:|---:|
| J1 the face table | `face_table`, `row_link` | 1,416 | 812 | 1,178 | `peer.c`: `_z_transport_peer_unicast_add` 856 / 297 / 297 and its header copy 67 / 25 / 25, `_z_transport_peer_unicast_copy` 100, `_z_transport_peer_unicast_clear` 61, `_z_transport_peer_common_copy` 194 / 95 / 95, `_z_transport_peer_common_clear` 37 / 34 / 34, the sizes and compares 12; `_z_transport_get_peers_count` and its header copy 126 / 52 / 52 | 1,453 | 676 | 676 |
| J2 the read and its units | `face_read` (with `walk`), `unit_walk`, `link_step` | 1,704 | 733 | 799 | `unicast/read.c`: `_zp_unicast_read_task_fn` 1,210 / 168 / 1,139 and its header copy 159 / 18 / 73, `_z_unicast_process_messages` 279, `_zp_unicast_read` 206 (+12), `_z_unicast_client_read` 225; `unicast/rx.c`: `_z_unicast_recv_t_msg` 270 (+15), `_z_unicast_handle_transport_message` 191, `_z_unicast_handle_frame` 276; `common/rx.c`: `_z_link_recv_t_msg` with its stream and datagram forms 431; `common/read.c`: `_z_read` 49 / 30 / 30 | 3,296 | 2,121 | 3,147 |
| J3 a face's fragments | `face_rejoin` | 1,133 | 672 | 682 | `unicast/rx.c`: `_z_unicast_handle_fragment_inner` 772 | 772 | 772 | 772 |
| J4 the link's life | `due_word`, `session_timers`, `lease`, `peer_rx`, `duty_outbox`, `close_reason` | 1,817 | 750 | 975 | `unicast/lease.c` (lease task, failed result, keep-alive task and send, expiry) 903 / 467 / 705 and the lease task's header copy 192 / 21 / 108; `common/lease.c` 59 / 28 / 28; `utils.c` (sequence numbers, a peer's channel gates) 426; `_z_unicast_send_close` 65, `_z_send_close` 60; api only: `multicast/lease.c` 1,080, whose members' dues `due_word` and `peer_rx` hold too | 2,785 | 1,067 | 1,392 |
| J5 a link placed in its session | `link_facts` | 225 | 216 | 243 | `unicast/transport.c`: `_z_unicast_transport_create` 571 / 424 / 424 | 571 | 424 | 424 |
| **sum** | 13 modules | **6,295** | **3,183** | **3,877** | | **8,877** | **5,060** | **6,411** |

zenoh-pico's socket wait (`_z_unicast_wait_iter_*`, 89 B) is the driver's in wz
(`wz_runtime_coop`) and is not counted against J2.

Section 6 accepts a move where the moved code stays at or under zenoh-pico's same transport job.
It does in every job and case but three cells:

- J1 client, 812 against 676 (+136), and J1 peer, 1,178 against 676 (+502): the face table's own
  bodies (`take_row`, `assemble`, `next_held`: peer 120, 131 and 94 of its frames) hold
  more than zenoh-pico's peer list. The face table is transport work wherever it is counted;
  left in sessions it would be read against a session job of zenoh-pico that holds no peer list
  at all. So it moves, and its excess is a transport cell no step owns yet, sent to the
  coordinating session as such.
- J3 api, 1,133 against 772 (+361): about 82 B of it are the group members' fragments
  (`step_group`, `meet_join_seated`, `serve`), which zenoh-pico rejoins inside
  `_z_multicast_handle_transport_message` (2,580 + 331, OL-6c's job). The rest is the same
  excess as J1, owned the same way.

Over the five jobs the moved code is 0.71, 0.63 and 0.60 of zenoh-pico's same jobs.

**Targets per case** (explain's area bytes of `45543c07c9`, owner frames only; the build adds the
library code inlined under them to both sides of each move):

| case | sessions now | sessions after | transport now | transport after | images |
|---|---:|---:|---:|---:|---|
| pico-api-coop-nostd | 152,441 | 146,146 | 82,462 | 88,757 | 0 |
| pico-client-coop-nostd | 52,381 | 49,198 | 25,504 | 28,687 | 0 |
| pico-peer-coop | 63,445 | 59,568 | 40,931 | 44,808 | 0 |

The first reading of OL-6a (9,000 to 11,000) counted the send side, the payload's byte string,
the connectivity plane and the tickers with the read; its moved bytes are 3,183 (client) to 6,295
(api).

**What it takes from where.** No wz body is deleted. What goes is the place of the 13 owners in
`sessions` (the crate's rule `wz_session_core`); each gets an owner rule in `transport` of
`deploy/size_ledger.json`, and the ledger's `transition` names each with `sessions`, the
area it held. The `rebased` record is written from one build of that tip read on both
boundaries (the coordinating session's measurement), as `a73668e755` and `7509c126aa` did.
One step, OL-6a step 1 of 1.

**Its boundary with the lanes that touch the same lines.** OL-6a edits no source file.
l3-readturn (PW-3, WP-1: the pass, its wait, `PumpRows`, `Session::walk`) and unit-receive
(RD-1 and l3-W1: `session_turn` at `crates/wz-capi-coop/src/engine/direct.rs` @
`fn session_turn(`, `walk_dues`, `Timing` at `crates/wz-capi-coop/src/engine.rs` @
`trait Timing<`, `DueInputs`, the look) edit engine bodies; the
moved modules' frames inlined in those bodies (`due_word` and `session_timers` in
`row_turn`, `walk_dues`, `look`, `session_turn`; `face_read` in `pump` and
`hold_face`) read in transport once OL-6a lands, so a later step's delta of them is read there.
perf-tx keeps the send side (OL-6b).

**Each job to its bound (OL-8, 2026-12-16).** The steps above name bodies and fall short of the
gap. Read by job (section 1), the area reaches the gap only when every job over its bound lands
at about its bound: at 1.13 times zenoh-pico's same job, the over-bound jobs give back 100,029,
which covers the 99,819 over with the under-bound jobs (REPLAY, LIVE, TASKS) as they are.
Why 1.13: those three are 5,182 B under zenoh-pico's same jobs (6,021 against 6,709, 2,345 against
6,154, 1,876 against 2,561), so the over-bound jobs may keep 13% over pico's 40,027 (5,203 B) and
the area still lands at pico's bytes; a job kept higher than that is paid by another job below it. Each OL-8
row is what its job still owes past the steps above (covered, their low ends), owned by the job's
lane. OL-4b and OL-5 cut across the jobs and are counted inside them, not added.

| row | job | wz | zenoh-pico | owed at 1.13 | covered | OL-8 budget | owner |
|---|---|---:|---:|---:|---:|---:|---|
| OL-8a | DECL | 24,342 | 5,283 | 18,372 | 3,500 | 14,872 to 16,087 | l3-decl |
| OL-8b | READ | 19,368 | 1,782 | 17,354 | 14,000 | 3,354 to 3,764 | readturn |
| OL-8c | GROUP | 15,873 | 83 | 15,779 | 6,000 | 9,779 to 9,798 | l3-group |
| OL-8d | PUT | 15,276 | 593 | 14,606 | 6,000 | 8,606 to 8,742 | perf-tx |
| OL-8e | QUERY | 25,011 | 13,467 | 9,793 | 4,500 | 5,293 to 8,391 | sz-get |
| OL-8f | CONN | 5,535 | 848 | 4,577 | 4,000 | 577 to 772 | rx-deliver-1218 (was ws-conn-1216) |
| OL-8g | TEXT | 3,991 | 0 | 3,991 | 2,500 | 1,491 to 1,491 | ws-text-scout |
| OL-8h | ADV | 4,076 | 1,947 | 1,876 | 1,000 | 876 to 1,324 | preset-api-b |
| OL-8i | SCOUT | 4,212 | 2,597 | 1,277 | 1,200 | 77 to 675 | preset-scout |
| OL-8j | REST | 1,912 | 136 | 1,758 | 0 | 0: withdrawn, its bodies other families' work (`sessions-rest-map.md` 7) | rx-deliver-1218 (was ws-conn-1216) |
| | OPEN, REMOTE, DELIVER | | | | | 0 (covered) | |
| **sum** | | | | **100,029** | **55,200** | **46,683 to 52,834** | |

The OL-8 rows are budgets, not design. A row counts in the design's sum once its owner names the
bodies it deletes and the zenoh-pico body each is measured against. Until then the design's low
end stays 63,700; with every budget met it is 101,883, at or over the gap of 99,819, a margin of
2,064.

**Cross-check by job.** Under S0 to S3 each over-bound job is one body over one table. By section 1
it lands between 0.9 and 1.3 times zenoh-pico's same job. The over-bound jobs' bounds sum to
36,800. The jobs already under their bound hold 13,656. So the area after the steps is
36,800 × (0.9 to 1.3) + 13,656 = **46,800 to 61,500 B**: it removes 93,800 to 108,500 of the
99,819 over. Of that, the places (OL-6, OL-7) are 24,600 to 30,900, and they move to the transport
and driver areas. The rest, about 63,000 to 78,000, leaves the image.

The two readings agree within the step table's ranges. **The structure covers the gap: the area
lands at 46.8 to 61.5 KB against the target of 50.3 KB.** The step pieces of `win-sessions.md`
section 5 reached 57.9 to 84.4 KB, and only with WS-R unestimated.

The client case: the same steps, read on its owners (engine 19.7 KB, seam 2.5 KB, tables 13.3 KB,
cells 0.9 KB, inlined library code 14.4 KB). Its over-bound jobs are DECL, PUT, READ, OPEN, REMOTE
and REST (section 6 of `win-sessions.md`), all of them in OL-1 to OL-3. Estimate: from 49,480 to
26,000 to 31,000 B, against zenoh-pico's 27,004.

## 5. Order, and what each step keeps

1. **OL-2d after OL-2a, on HB-2's coop face rows** (withdrawn 2026-12-18: no body to delete, `docs/size/steps/row-view-by-job.md`). OL-1 is folded into it and into OL-3 (owner
   decision 2026-12-16): the seams go with the row view and the ops that call them, so no step
   writes code a later step deletes. OL-3a, OL-3b, OL-3d, OL-4b and OL-5 follow OL-2d.
2. **OL-2 next, on L3-1's declaration body.** One relation needs one declare. The told sets and
   the key arena, which already are one table each, are its pattern.
3. **OL-3 by job, in the lanes that own the job.** PUT, QUERY, OPEN and READ each delete their
   engine half once the relation is there.
4. **OL-4 with the open (session-open).**
5. **OL-5 last, measured.**
6. **OL-6 and OL-7 run beside the others.** They are places and readers, and touch no session
   body.

**Performance.**

- Every API call crosses two layers less: no seam and no engine row view. No order value is
  built.
- A received message is matched by one dispatcher, not two.
- OL-5 removes a branch per row access.
- Nothing adds a lock, an atomic or a syscall. OL-5 removes atomics from the threadless image.

**Held by.** Every engine, core and door test as it stands. These steps change structure, not
behaviour. A behaviour that moves names its test in the step that moves it.

## 6. What is not known yet

- **OL-5 read by frame (2026-12-16).** The frames record of `pico-api-coop-nostd` (pin
  `6a881c21dad1`), each byte given to its innermost inlined frame, in bodies of the session's
  crates:
  - atomics 7,373 B. Of them, 5,057 are loads and stores, which are the same one move as a
    plain field on the measured target, so a threadless form saves nothing there. The
    read-modify-writes are about 1,800 (`compare_exchange`, `fetch_add`, `fetch_sub`,
    `try_update`), and only those can shrink. The C API may still be called from several
    threads, so even those stay where a door reaches them.
  - `Option` 26,811, `Result` 9,013, slice index 2,600. The checks a handle proves away are
    the lookups and their not-found arms (`get`, `get_mut`, `as_ref`, `is_some`, `filter`,
    `ok_or`: about 10,100), not `?` (`branch` 9,146), which carries real errors.
  - OL-5's estimate is therefore 3,000 to 6,000: half or less of the lookup checks, and at most
    700 of the atomics.
  - Re-read 2026-12-18 by what those bytes do (`docs/size/steps/cells-and-checks.md`): the api
    image threads by its contract, so its atomics stay, and a lookup's check is a compare and a
    branch of a line whose other bytes are the work; OL-5 is api 500 to 1,500, OL-4b 300 to 700.
- **OL-2's split between the lanes** was decided with L3-1's owner (the four rows OL-2a to
  OL-2d above). OL-2a goes first. OL-2d follows OL-1.
- **The peer case** (61,314 against 29,888) is read by module only. Its JSON is needed to split the
  engine module by job.
- **OL-6 moves bytes to the transport area.** That area has its own bound against zenoh-pico. The
  move is accepted only where the moved code stays at or under pico's transport job.

## 7. Overlaps and owners

| body | owning lane |
|---|---|
| declarations (`SessionTables::declare`, `declare_row`, `registry::admit_to`) | L3-1 |
| the read's turn, `face_table`, `face_read` | readturn |
| the group, `multicast_*`, `group_step` | l3-group |
| put (`put_on_faces`, `send_place`) | perf-tx |
| gets and replies (`get_on`, `get_legs`, `reply_hold`) | sz-get, edge-doors |
| open and close (`assemble`, `lend_session`, region) | session-open |
| remote declarations and delivery (`DirectSink`, `dispatch_declare_record`, `pin_walk`) | perf-rx |
| text and scout (`endpoint`, `group_locator`, `scout_port`, `LinkTexts::copied`) | ws-text-scout (WS-2a, WS-2b, WS-2c, WS-3) |
| advanced (`advanced_subscriber::host`) | unowned (WS-4) |
| the seam traits, cells, the face plane | ws-conn |
