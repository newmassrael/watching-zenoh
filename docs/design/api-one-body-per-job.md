# The API twin at zenoh-pico's bytes: one body per job, a ceiling per job, a reading per landing

Status: design, 2026-12-06, on `origin/main` `0efe6839fb`. Size lane, for the case
`pico-api-coop-nostd` (the twin). Nothing here was built by this note. Every byte figure is one of
three things:

- the main session's `size_ledger_gate.py --explain pico-api-coop-nostd` run of `0efe6839fb` (bx,
  2026-12-06; "reading O");
- the C1cs run of `ecad8ad83b` (2026-12-05; "reading A"), whose inline-copies table O does not print;
- a design note's figure, cited where it lies.

A figure no reading holds is named an estimate.

## 0. Why this note

Reading O: wz 617,380 B of function bytes against zenoh-pico 302,040 B built as the same build
(2.04x, the picolibc allocator counted on zenoh-pico's side). That is +315,340 B over zenoh-pico,
and +337,093 B over the 280,287 B bar of 2026-11-30.

The twin grew while steps that were priced as savings landed:

| reading | tree | wz B |
|---|---|---:|
| 2026-11-30 | `def2719abe` | 582,686 |
| 2026-12-04 | `2ce0c67a4d` | 605,535 |
| 2026-12-05 | `ecad8ad83b` | 630,729 |
| 2026-12-06 | `0efe6839fb` | 617,380 |

The steps that landed in that interval include U1 S1/S2/K2/K3, U4 whole, U5-1/3/5, U6-4/5, L3P H1/H2,
and U2 D1/G1/W1. Their remaining sibling steps (U1 to U6, T) price -62 to -101 KB. Adding them to
reading O leaves 516 to 555 KB, 1.71x to 1.84x (estimate).

What this note adds:

- (1) a ceiling for each job, zenoh-pico's bytes for it, with the body list each ceiling is read against;
- (2) the target structure, checked against zenoh-pico's source;
- (3) the steps that reach each ceiling, including the residues of system, tasks and multicast that no
  lane owns;
- (4) where those steps overlap the U and T steps;
- (5) the rule that reads the twin at every landing.

## 1. The ceilings

The ledger's jobs (`deploy/size_ledger.json` `jobs`) are the unit. A job's ceiling is zenoh-pico's
bytes for that job in reading O. The wz column is reading O.

| job | wz B | zenoh-pico B = ceiling | over | zenoh-pico's bodies (reading O, its files by area) |
|---|---:|---:|---:|---|
| session | 198,294 | 55,865 | +142,429 | `src/net/primitives.c` 6,413, `src/session/interest.c` 5,545, `session/weak_session.h` 5,071, `src/net/session.c` 4,641, `session/session.h` 3,275, `session/utils.h` 3,219, `src/net/liveliness.c` 3,064, `src/session/scout.c` 2,361, `query.c` 2,013, `src/net/filtering.c` 1,785, `subscription.c` 1,776, `liveliness.c` 1,507, `sample.c` 1,432, `queryable.c` 1,416 |
| multicast | 47,562 | 10,601 | +36,961 | `src/transport/multicast/rx.c` 3,189, `lease.c` 1,296, `transport.c` 1,192, `read.c` 618; `src/link/transport/udp/udp_multicast_posix.c` 3,188, `src/link/multicast/udp.c` 891 |
| codec | 61,596 | 36,890 | +24,706 | `src/protocol/codec/message.c` 6,843, `codec/network.c` 5,343, `definitions/network.c` 3,992, `codec/transport.c` 3,599, `definitions/transport.c` 2,961, `codec.c` 2,722, `codec/declarations.c` 2,713 |
| advanced | 50,840 | 29,361 | +21,479 | `src/api/advanced_subscriber.c` 15,357, `advanced_publisher.c` 4,785, `advanced_subscriber.h` 2,965, `src/collections/advanced_cache.c` 2,576 |
| doors | 60,985 | 39,510 | +21,475 | `src/api/api.c` 24,026, `admin_space.c` 13,091 (in part), `serialization.c` 4,886, `encoding.c` 1,386 |
| links | 25,851 | 6,712 | +19,139 | `src/link/endpoint.c` 3,154, `tcp_posix.c` 1,562, `udp_posix.c` 1,497, `src/link/link.c` 1,468, `unicast/udp.c` 789, `unicast/tcp.c` 771 |
| system | 22,541 | 4,399 | +18,142 | `src/system/unix/system.c` 2,655 (its lock is one call into pthread, outside the image) |
| tasks | 25,828 | 10,531 | +15,297 | `src/runtime/background_executor.c` 3,160, `runtime/executor.h` 2,537, `executor.c` 1,073; `src/transport/unicast/read.c` 2,223, `unicast/lease.c` 1,089 |
| text | 18,286 | 10,041 | +8,245 | `src/link/endpoint.c` (part), `src/protocol/config.c` 1,641, `src/utils/json_encoder.c` 5,181 (admin space) |
| unicast | 22,610 | 17,681 | +4,929 | `src/transport/common/tx.c` 3,512, `unicast/transport.c` 2,471, `manager.c` 2,228, `peer.c` 1,938, `unicast/rx.c` 1,820 |
| heap | 5,197 | 1,521 | +3,676 | picolibc `malloc.c` 654, `realloc.c` 393, `free.c` 235 |
| scouting | 6,739 | 3,197 | +3,542 | `src/session/scout.c` (part), the scout doors |
| collections | 51,654 | 50,960 | +694 | `collections/slice.h` 6,049, `intmap.h` 3,309, `src/protocol/iobuf.c` 3,195, `bytes.c` 3,125, `list.c` 2,525 |
| machines, other | 1,494 | 0 | +1,494 | none (SCE's compiled machines and one unclassified owner) |
| keyexpr | 10,214 | 14,439 | -4,225 | `session/keyexpr_match_template.h` 7,968, `src/session/keyexpr.c` 4,071 |
| connectivity | 7,689 | 10,332 | -2,643 | `src/api/connectivity.c` 5,584 and `api.c`'s link and transport values |
| **total** | **617,380** | **302,040** | **+315,340** | |

How the ceilings are used:

- The slack in keyexpr and connectivity (6,868 B) pays for machines and other. No other job has
  slack, so each job must meet its own ceiling.
- Inside the session job, the clusters `l3-parity.md` section 1 measured are the sub-ceilings. Each
  is zenoh-pico's body list for that cluster:
  - the record hand: 1,819;
  - the delivery pass: 8,310;
  - entity declare and undeclare: 9,483;
  - the put's routing: 758.
  
  For the jobs `api-jobs-parity.md` section 1 split by name: open and close 10,804; query and reply
  23,635 (spread over session, codec and doors).
- These sub-ceilings are whole-body readings. The ledger's job is line-owned. The two differ by a few
  percent (`edge-parity-2.md` section 0 measured 0.8 % to 5.3 %). The ledger's job figure is the one
  graded.
- The doors ceiling holds zenoh-pico's `admin_space.c` because the twin carries its admin space
  (`bc20fead8b`, 2026-12-03), as zenoh-pico's preset does. The 280,287 B bar was read before that.
  The bar to grade against is reading O's zenoh-pico column, 302,040 B, until the owner rules on the
  rebase his ruling of 2026-12-02 (step 7) asks for.

## 2. The target structure, checked against zenoh-pico

The working reading was "one session, one body per job, the engine's type parameters erased at the
link boundary". Read against zenoh-pico's source, the first and third parts hold. The second does not
hold as written, and the third needs two more boundaries beside the link. The structure this note
plans for:

**T1. One session value holds every table.** `_z_session_t`
(`vendor/zenoh-pico/include/zenoh-pico/net/session.h` @ `typedef struct _z_session_t {`) holds every
local and remote entity list and the pending queries. Its transport is a field (`_z_transport_t _tp;`). Nothing
re-holds a face, an entity or a get above it.

wz today has a second holder between the doors and the session core: `wz_capi_coop`, 124,957 B in
reading O (12 % of it in areas other than sessions). Its bodies are the job bodies:

- `CoopEngine::declare_row`, `undeclare_row`, `put_on_faces`, `get_on`, the delivery closure,
  `SessionDrive::close`, `drive_link`, `open_links`;
- 1 to 10 in the twin's body table of 2026-12-04 (`api-jobs-parity.md` section 2 named this cause on
  2026-11-30).

**T2. At most one body per (job, kind). No body per holder. Each body is small because it calls the
shared steps out of line.**

zenoh-pico does not write one body per job: it writes one per job and kind.

- Registration: `_z_register_subscriber` (`src/net/primitives.c:210`) and `_z_register_queryable`
  (`:320`), each about 680 B (`l3-parity.md` section 1).
- Triggering: `_z_trigger_subscriptions_impl` (`src/session/subscription.c:266`) and
  `_z_trigger_queryables` (`src/session/queryable.c:232`).

They are small because every shared step is a call:

- the lock: `_z_session_mutex_lock`, `include/zenoh-pico/session/utils.h:45`, which calls
  `_z_mutex_lock`, `src/system/unix/system.c:136`, which calls `pthread_mutex_lock`;
- the list's push: `_z_slist_push`, `src/collections/list.c:297`;
- the send: `_z_send_declare`, `src/net/primitives.c:52`, and `_z_send_n_msg`,
  `src/transport/common/tx.c:486`.

`_z_register_subscription` (`subscription.c:164-200`) is the whole job: a lock, a push, a clone, an
unlock.

So the measure is not "one body per job". It is "no job body inlines the lock, a collection's walk or
a send". A kind is data (`KindFacts`, U2's facts tables) only where the table is smaller than the
per-kind bodies it replaces, and that is judged per family by reading.

Today wz's inline copies are the opposite of this (reading A):

- 5,081 functions in 20,955 copies;
- the slot map's `place`, `columns`, `lend_ref`, `at`, `next_from`, `next_in`, `get` and `lend`:
  24,304 B in about 80 bodies;
- the lock (`wz_host_sync` `lock`, `unlock`, `in_place::lock`, `in_place::drop`, `with_called`,
  `wz_platform::sync::with`): 16,821 B in about 150 bodies.

**T3. The transport is a closed set over one common part.** zenoh-pico's transport is a tagged union
(`include/zenoh-pico/transport/transport.h:251-263`):

- every kind holds `_z_transport_common_t` (`:166-193`: link, buffers, sequence numbers, lease,
  locks, state);
- unicast's peers are `_peers` (`:230`), multicast's are `_peers` (`:243`): one face table per kind
  in the same shape;
- the received network message reaches the session through one `_z_handle_network_message`
  (`src/session/rx.c:177`), whatever the transport.

wz's multicast group is a second table with its own step, open and turn:

| body | bytes | reading |
|---|---:|---|
| `GroupStep`'s closure | 12,294 | 2026-12-01 |
| `TransportState::open_group` | 10,587 | 2026-12-01 |
| `Core::join_group` | 7,438 | 2026-12-01 |
| `CoopEngine::group_turn` | 6,493 | 2026-12-01 |
| `wz_capi_coop::engine::group` | 15,406 | O |

This is the owner's TR6 ruling ("one transport chart", 2026-12-03) read at the code's level.

**T4. Type parameters are erased at three boundaries: link, platform and collection.**

- **Link:** `_z_link_t` carries its own functions (`include/zenoh-pico/link/link.h:117-156`;
  `_open_f` `:144`, `_write_f` `:147`, `_read_f` `:149`). No session or transport type depends on
  the link's type.
- **Platform:** one `system.c` per platform, chosen at link time. Nothing is generic over a clock or
  a mutex.
- **Collection:** one untyped body per operation over the element's size and its copy and drop
  functions (`list.c:297`). The macros above it are one-line inline wrappers
  (`include/zenoh-pico/collections/list.h:132-145`).

zenoh-pico also instantiates per type where an instance is small or hot. Reading O, zenoh-pico's own
bytes:

- `session/keyexpr_match_template.h` 7,968 B;
- `collections/internal/hashmap_template_internal.h` 2,460 B;
- `collections/intmap.h` 3,309 B.

So erasure is the rule for anything carrying logic, not for a cast.

wz's engine is `CoopEngine<IpLinks<PosixUdpSocket, PosixTcpDial, NoDial, HostGroups<..>, OnLent<OneFace>,
WaitedByOwner, ClosedSet<GroupLinkDriver<..>>>, PosixClock>`, but it is instantiated once. A reading of
the client library's symbols (the main session, 2026-12-06) found:

- every one of its 57 `CoopEngine` symbols is of one set of type arguments;
- the copies beyond one instance of a generic come to 3.1 KB.

So the erasure of T4 is the structure's (a face row's L0 column holding the link, the engine and the
session not generic over it, as zenoh-pico's) and moves about 0 B in a build of one link set. The size
lever is T2's: what each body inlines, not how many times it is instantiated.

**T5. One executor runs the tasks.** zenoh-pico's `_z_executor_spin` (`src/runtime/executor.c:104`) runs
the read task of each transport and the lease and the reopen tasks:

- `_zp_unicast_read_task_fn`, `src/transport/unicast/read.c:379`;
- `_zp_multicast_read_task_fn`, `src/transport/multicast/read.c:81`.

wz's tasks job holds `wz_runtime_coop::faces` (12,734 B, reading O) beside the session core's
`drive` and `driver_loop` and the transport's state.

So the ultimate structure as this note plans it is:

- one session;
- one transport common under a closed tag;
- at most one small non-generic body per (job, kind), each calling the lock, the collections and the
  send out of line;
- links, platform and collections erased at their boundaries;
- one executor.

The working reading's "engine type parameters erased at the link boundary" is kept and widened. Its
"one body per job" is replaced by T2's rule.

## 3. Steps

Each step deletes the bodies it replaces in its own commit or branch, keeps every test, and is read
by section 5's rule. "Est." is this note's estimate unless a note is cited. A step marked
"unowned" has no lane today.

### 3.1 S-A: the job bodies in the session core (T1, T2)

| step | change | deletes | est. B (twin) | waits on | lane |
|---|---|---|---:|---|---|
| A1 | one declare and one undeclare in the core, the kind as `KindFacts` | `CoopEngine::declare_row`, `undeclare_row`, `SessionEngine::declare_entity`, `undeclare_retracted` per kind | -13,614 to -15,564 (`l3-parity.md` 8) | U1 S2 (closed), entity-machine E1 | L3P E1, E2 |
| A2 | the record hand and the delivery pass: one owed list handed out once | `CoopEngine::deliver`'s closure, `hand_lent`, `DirectSink`'s record and event bodies, `call_queryables`'s closures | -31,449 to -35,439 (`l3-parity.md` 8; H1 and H2 built, to be read again at O) | U1 S1g (closed) | L3P D1, D2, D3a, D3b |
| A3 | the put decided once, one leg per face row | `put_on_faces`, `decide_put`, `put_on_links`, `decide_alone` | -4,600 to -5,400 (`l3-parity.md` 8) | U1 K4 | L3P P2 |
| A4 | the get one row with its legs, one reply admit | `get_on`, `get_door`'s session half, the four holders of a get | -13,500 to -21,500 (`u456-advanced-group-kinds.md` 4, U6-1 to U6-3b, U6-2b) | U1 K2, U2 A1 | open, 2026-12-14: U6-1 to U6-5, U6-2b and U6-3b are done (`u456-advanced-group-kinds.md` 4.1) and zenoh-pico's bytes are not reached. At `88889e5ef4` `hold_leg` is gone, the row is begun once and the groups are counted where they are written (`docs/size/steps/get-one-life.md` 9): a get's issue in the API image is `get_on` 7,991, the walk of faces it shares with a put 410 and the door's `get_family` 3,570 and `session_source` 614, against zenoh-pico's 5,011 for the same job; `get_on` is 2,580 B over its own target of 5,600 in the DLL image |
| A5 | the open a const region plan; the close a Close per face under the one lock | `lend_session`, `assemble`, `Registry::init_at`, `engine::plan`, `SessionDrive::close` | -13,000 to -19,000 (U1 R1 -10,000 to -14,000, S3c -3,000 to -5,000) | U1 K3 | U1 R1, S3 |
| A6 | the tell and the replay over the face rows: one walk tells a face or a group what the tables hold | `wz_capi_coop::engine::replay` 7,228, `told` 3,557, `registry` 3,671, `faces_added`, `pinned` (reading O) | -10,000 to -14,000 | A1, S-D D1 | open, 2026-12-14: every face is told by the one `tell_owed` (4,576 B), and `told_of` and `Told::delta` are 0 B (read at `31b7dd7981`), but zenoh-pico's bytes are not reached: at `aa274fe69f` the session job's bodies that tell, filter and answer Interests are 17,670 B against zenoh-pico's 11,668 for the same job, 6,002 B left; the group's own tell that is left is 376 B, about what its arm in the faces' walk would cost |
| A7 | `CoopEngine`, `Core`, `CoreLock` and the port's `SessionEngine` as types; the advanced host bound to the core | the type layer, D3-8 | -5,000 to -8,000 (U1 S3a/b -3,000 to -5,000, P2 -2,000 to -3,000) | A1 to A6 | U1 S3, P2 |

Sum: -91,000 to -119,000 on 198,294. The session job then reads 79,000 to 107,000 against 55,865.

The slot map's and the lock's in-line copies are not in this job: their lines are owned by
`slot_map`, `bounded` and `wz_host_sync`, which are the collections and system jobs. What A leaves is
the job bodies' own size, to be cut per cluster against section 1's sub-ceilings.

### 3.2 S-B: the table core (T2) and the link set (T4)

| step | change | deletes | est. B | waits on | lane |
|---|---|---|---:|---|---|
| B1 | the table core: a changing operation lends its row and runs in one call (`u1-table-core.md` 3's T1 to T4 as far as they are not already one untyped body) | the typed halves inlined at every caller | -800 to -1,800 (the main session's reading of 2026-12-06; `u1-table-core.md`'s -6,500 to -11,500 counted copies that are one instance) | none | U1 table core |
| B2 | withdrawn: the slot map's `place`, `columns`, `lend_ref` and `at` one body each | none | 0: an out-of-line `place` costs what its call costs, as the slot map's step 3 showed when it read +233 B and +1,313 B and was refused | | none |
| B3 | the engine and the session not generic over the link set, the socket, the dial, the group driver or the clock: the face row's L0 column holds a closed-enum link matched in one out-of-line body (or a table of functions) | none in a build of one link set: the engine is instantiated once (T4) | about 0 (the main session's reading of 2026-12-06: 57 `CoopEngine` symbols of one argument set, 3.1 KB of copies over one instance) | U3 TL1, A7 | structure, not size; U3 |

### 3.3 S-C: the lock once, out of line (T2; the system job)

| step | change | deletes | est. B | waits on | lane |
|---|---|---|---:|---|---|
| C1 | `wz_host_sync`'s lock and unlock one out-of-line body each; a door and a job take the session's lock once, at entry | 284 + 271 + 271 copies of lock, unlock and the guard's drop, 16,821 B with `with` and `with_called` (reading A) | 0 to -2,700 (section 3.7: the takes are calls already; -8,000 to -12,000 was reading A's) | none; read Ir on the perf matrix first (`base-driver.md` 2 keeps 2,586 B of in-line lock at the doors for Ir) | O1 (`o1-one-owner.md`, the owner's ruling of 2026-12-07: one owner, not the lock once) |
| C2 | `runtime_cell` (3,680 B in sessions, reading O) one word form per build, not a cell per concurrency inlined at each read | its copies | -1,500 to -2,500 | C1 | O1 (`o1-one-owner.md` O4) |
| C3 | the counting rule: zenoh-pico's lock is `pthread_mutex_lock` in the C library, outside the image, as its allocator was before `size-boundary-and-job-ratchets.md` 2 | none | 0 B; moves 2,000 to 4,000 B of the system job's ceiling if the owner counts it as he counted the allocator | owner | owner's ruling |

#### 3.3.1 The system job read by line (2026-12-14)

Read on main `bfa2e5beed` from the explain of `pico-api-coop-nostd` (the job table, the owners'
tables and `--lines` of the bodies that hold the most of the job); nothing was built for it. The
job is 14,917 B against zenoh-pico's 4,399. O1's steps are folded in this preset and O5 and D6-L1
were closed with no code (`o1-one-owner.md` 10.1, `d6-one-lock.md` 13), so no step stood for
what is left.

| owner | B | bodies | what its bytes are, by line |
|---|---:|---:|---|
| `wz_host_sync` | 5,086 | 148 | the call of a take and of a release at each site: `crates/wz-host-sync/src/lib.rs` @ `RawLock::lock(self);` and @ `unsafe { RawLock::unlock(self) }` (the `RawMutex` impl's in-line wrappers, which the call's bytes are given to), 367 of the 399 B of this owner in the bodies read |
| `wz_session_core::runtime_cell` | 3,251 | 112 | the reads and writes of a flag or a word at each site: `crates/wz-session-core/src/runtime_cell.rs` @ `AtomicBool::load(self, order)`, `AtomicBool::store(self, value, order);`, `AtomicU64::load(self, order)` and `AtomicU64::store(self, value, order);`, 600 of 600 B in the bodies read |
| `wz_cdylib_runtime` | 2,093 | 81 | the panic report (`reported_at` 373, `PanicReport::number` 191, `text` 129, `put` 85), the C heap's shims (246) and their calls |
| `wz_capi_pico::os::unix` | 956 | 25 | the C API's platform doors, the work of zenoh-pico's `src/system/unix/system.c` |
| `wz_host_sync::unix` | 770 | 33 | the host's waits, clocks, sleeps and pages |
| `portable_atomic` | 516 | 34 | `Arc`'s and the program objects' counts |
| `wz_host_sync::in_place` | 301 | 35 | the guards' shells |
| `wz_runtime_posix` | 299 | 5 | the clock |
| the rest | 1,645 | | `alloc::sync` 127, `wz_platform::os::thread_set` 156, `wz_capi_pico::platform`, `::sync`, `wz_runtime_coop::time`, `plane_lock` |

**The first two rows are where a byte is counted, not code zenoh-pico lacks.** zenoh-pico takes its
session's lock by a call at each site too, written in an inline function of
`include/zenoh-pico/session/utils.h` (@ `static inline z_result_t _z_session_mutex_lock(_z_session_t *zn) { return _z_mutex_lock(&zn->_mutex_inner); }`),
so the call's bytes are given to that header and counted in its session job (`session/|net/`), and
`_z_mutex_lock` itself is one call into pthread (`src/system/unix/system.c:136`, C3). wz writes the
same call in `wz_host_sync`'s wrapper and the ledger counts it in the system job. A field zenoh-pico
reads under its lock is a plain read in its caller's job; wz's `runtime_cell` read is the same
`mov` on x86-64 for a `Relaxed` or `Acquire` load and a `Relaxed` or `Release` store, given to
`runtime_cell.rs`. So 8,337 B of the job (5,086 + 3,251) are the calls and accesses of code
that lies in other jobs, and the job's ceiling compares the two libraries' counting rules there.

What shrinks those bytes is not in this job: the number of holds (a take and a release a hold:
`docs/design/one-message-paths.md` R2, one take a run of one stream's messages; `d6-one-lock.md`
14.4's LR-6), and the number of cells a thread reads outside the session's lock, which
`d6-one-lock.md` 13 found each has a reader for.

| step | change | deletes | est. B (image) | waits on |
|---|---|---|---:|---|
| SY-1 | the counting rule: a take's or a release's call and a cell's access counted in the job of the code it is inlined into, on both sides by one rule (the `sites` of the ledger's `jobs`: `wz_host_sync`'s wrappers and guards, `runtime_cell`; zenoh-pico's `session/utils.h` and `collections/atomic.h`); the system job keeps the lock's, the cell's and the host's own bodies left out of line | none | 0 (moves 7,143 B out of the api system job and 753 B out of the client's, the table below) | none: a counting rule, not C3 |
| SY-2 | the holds of the session's operations fewer | holds | counted where SY-1 places it | `one-message-paths.md` R2, LR-6 |
| SY-3 | the panic report and the C heap's shims | none: the report is the no_std library's contract, and its form as parts was measured larger and withdrawn (`docs/size/steps/panic-report-parts.md` 6) | 0 | none |

SY-1 as built (`jobs.sites` of `deploy/size_ledger.json`, `site_caller` in
`scripts/lib/size_ledger_gate.py`), read on main `bfa2e5beed` before and after the rule. Every job
moved on both sides sums to 0: bytes moved, none removed. Each case's ceilings and the API case's job
targets (zenoh-pico's bytes) moved by exactly these bytes; the doors families' targets are the edge
design's and do not move.

| api job | wz before | wz after | moved | zenoh-pico before | after | moved |
|---|---:|---:|---:|---:|---:|---:|
| session | 169,856 | 173,497 | +3,641 | 54,881 | 54,007 | -874 |
| tasks | 9,908 | 10,132 | +224 | 10,533 | 10,703 | +170 |
| unicast | 29,723 | 30,950 | +1,227 | 17,681 | 17,681 | 0 |
| multicast | 29,930 | 30,227 | +297 | 10,601 | 10,626 | +25 |
| links | 19,710 | 20,622 | +912 | 6,712 | 6,712 | 0 |
| doors | 51,983 | 52,377 | +394 | 39,510 | 40,033 | +523 |
| doors/payload | 9,424 | 9,618 | +194 | 5,463 | 5,463 | 0 |
| doors/keyexpr | 4,623 | 4,623 | 0 | 2,207 | 2,305 | +98 |
| doors/ownership | 506 | 526 | +20 | 747 | 747 | 0 |
| doors/session | 7,353 | 7,387 | +34 | 3,634 | 3,674 | +40 |
| doors/advanced | 4,874 | 4,919 | +45 | 16,668 | 17,020 | +352 |
| doors/other | 5,986 | 6,087 | +101 | 540 | 573 | +33 |
| advanced | 38,822 | 39,005 | +183 | 29,361 | 29,361 | 0 |
| connectivity | 7,401 | 7,532 | +131 | 10,332 | 10,696 | +364 |
| system | 14,917 | 7,774 | -7,143 | 4,399 | 4,191 | -208 |
| heap | 4,913 | 5,047 | +134 | 1,521 | 1,521 | 0 |

| client job | wz before | wz after | moved | zenoh-pico before | after | moved |
|---|---:|---:|---:|---:|---:|---:|
| session | 52,711 | 52,926 | +215 | 27,282 | 27,325 | +43 |
| tasks | 5,856 | 5,873 | +17 | 4,104 | 4,104 | 0 |
| unicast | 14,944 | 15,292 | +348 | 12,082 | 12,082 | 0 |
| links | 12,627 | 12,753 | +126 | 6,559 | 6,559 | 0 |
| doors | 26,934 | 26,934 | 0 | 18,508 | 18,524 | +16 |
| doors/keyexpr | 4,502 | 4,502 | 0 | 2,046 | 2,062 | +16 |
| system | 4,497 | 3,744 | -753 | 3,008 | 2,949 | -59 |
| heap | 2,759 | 2,806 | +47 | 1,521 | 1,521 | 0 |

The system job after the rule is 7,774 B on the API image against zenoh-pico's 4,191 (SY-2, SY-3
and C3 are what is left of it). The heap job's +134 is the cells' own accesses inside the heap's
bodies; the 385 B it reads over its ceiling are growth of the heap's code since 2026-12-08, not
this rule.

No code step of this job's own owners is estimated to shrink the image: after SY-1 what stays over
zenoh-pico's 4,399 (2,181 B) is the panic report (778), the C heap's shims (246), the
read task's thread set (156) and the host's waits and clocks beside zenoh-pico's `system.c`.

### 3.4 S-D: the group a face kind over one transport common (T3; the multicast job)

| step | change | deletes | est. B | waits on | lane |
|---|---|---|---:|---|---|
| D1 | U5-4: the group's open an arm of the open from a plan | `open_group`, `fill_unspecified` (its share), the group's own interface walk | -3,000 to -5,500 (`u456` 4) | U3 TL3, group-face G5 | U5 |
| D2 | U5-6: the group's step the walk every face row is stepped by | `GroupStep`, `GroupPlace::step`, `MulticastDispatcher::session_duties` | -5,500 to -8,500 (`u456` 4) | U1 S1 (closed), G6 | U5 |
| D3 | U5-7: the group's machines on the table engine | the table-engine instances | -200 to -400 | SCE ADR 0168 stage 1, TR6 | U5 |
| D4 | the transport common: one value of sequence numbers, lease, buffers and batching for a link and for a group, a closed tag over it; the group's transmit (`group_send`, `multicast_tx`) the link's transmit with the group's addressing | the group's own transmit and lease, `engine::group`'s placement (`Core::join_group`) | -12,000 to -18,000 | D1, D2 (D4 does not wait on TR6, `d4a-one-send-place.md` 1) | the D4 lane: D4a to D4d in `d4a-one-send-place.md` 1 |
| D5 | the group's members the transport's peers (zenoh-pico `transport.h:243`), their reassembly the peer's | `multicast_dispatch`'s member table, `multicast_member_scope`, `multicast_peer_lost`, the departed rows and `HeldIds` (MP11) | -4,000 to -6,000 | D4 | **unowned** |

Sum: -24,700 to -38,400 on 47,562, which brings the job to 9,200 to 22,900 against 10,601.

The job read 40,122 B at `8e0b3c7fac` (2026-12-07, the main session's explain). Its largest bodies by
the job's lines: `TransportState::open_group` 5,128 (7,422 whole, 4,087 of it the POSIX link's lay),
`GroupStep::read_one`'s walk 4,134 (7,490 whole), `Core::join_group` 2,281, `step_group` 2,076,
`settle` 1,575, `build_answered_join` 1,478, `group_look` 1,412.

MP11 (`multicast-parity.md`) is done inside D5 (owner, 2026-12-07): a member is a peer of the
group's transport, and its subscriber, queryable, token and keyexpr declarations are held in the
session's rows of remote declarations, as a unicast peer's are. D5 deletes the departed rows and
`HeldIds`. A departed member's retraction is each observer's walk of those rows by the member's
sender tag (the cooperative engine's registry and the tokio engine's glue), kind by kind in id
order, with the member's bound a count per kind; that walk is one body of D5 and is counted in its
estimate, not set against MP11 alone. Order: D4a, D4c, D4d, then D5.

### 3.5 S-E: the tasks job (T5)

| step | change | deletes | est. B | waits on | lane |
|---|---|---|---:|---|---|
| E1 | the supervisor's link, dial and backoff a column of the face row; `LinkSupervisor` gone | `wz_runtime_coop::faces` 12,734 (reading O) less the column's reads | 0 to -6,000 (section 3.7: `faces.rs` owns 7,773 B by line; R2) | A5, S-D D4 | **unowned** (U1 S1g left the supervisor its link and dial, `u1-one-session-core.md:1126-1132`) |
| E2 | one executor loop: the read, the lease and the reopen as tasks of one spin | `driver_loop`'s and `session_drive`'s own loops, `transport::state`'s turn | -3,000 to -5,000 | E1 | closed, 2026-12-13: the cooperative engine links no loop of `driver_loop` or `session_drive` (`run_session` 0 B, read at `31b7dd7981`); what is left of an executor is 89 B of empty rows |

Read 2026-12-07 at `8e0b3c7fac`, body by body (`drive`, `transport::state`, `driver_loop`, `session_drive`, `faces`): no two bodies of the tasks job do one job. `TransportState::open_group`'s 1,392 B are `state.rs` lines inlined into the group's open, a multicast job's work the line rule files under tasks.

### 3.6 S-F, S-G and the edge jobs

| step | job | change | est. B | lane |
|---|---|---|---:|---|
| F1 | codec | one chain walk over one visitor type (`walk_chain_with` 2 instances, 1,025 B, reading O) | -1,000 to -3,000 | SCE (size-closure-ledger 2) |
| F2 | codec | codec-scale S1 to S3, W3 to W6 | to 32,000 to 45,000 for the area (closure.md 3) | codec-scale, SCE |
| F3 | codec | read where 12-05's +8,000 came from (the jump between `mlis-1204` and `int-batch-1204` coincides with the SCE pin `47a3e50b32b`) before F2 is priced again | 0 | this note's bisection (5.3) |
| G1 | text, collections | `core::fmt` out of the twin: a panic without its message, text written by the core's writers | -6,000 to -8,000 (the panic handler's message read kept every panic's `fmt::Arguments`, `f64fee8057`; reading O: `core::fmt` 1,345, `fmt::num` 1,012, `str` 1,803, `memchr` 554, `unicode::printable` 395, `escape` 336) | open, 2026-12-14: `core::fmt`, `fmt::num`, `memchr` and `unicode` are 0 B in the twin (read at `31b7dd7981`), but zenoh-pico's bytes are not reached: at `aa274fe69f` the text job is 16,665 B against zenoh-pico's 10,041, 6,624 B left; five `fmt::Write` impls of the core's own writers are left, 140 B |
| L | links, text | U3 -10,200 to -13,500 (`u3-closed-link-set.md` 8.4); edge-parity-2 LK1 to LK3 to 5,258 to 6,658 | U3, edge-parity-2 |
| V | doors | U2 (-28,300 to -38,400 whole, D1, G1 and W1 in part landed); edge-parity-2 DR1 to DR4, DK1, DS1 to 20,374 to 25,415 | U2, edge-parity-2 |
| W | advanced | edge-parity-2 AV1 to AV3 to 21,519 to 28,737 | edge-parity-2 |
| X | scouting | edge-parity-2 SW1, SW2 to 2,042 to 2,897 | edge-parity-2 |
| H | heap | the no-heap cells counted (the owner's ruling of 2026-12-02, 5): `heap-native.md` N steps | heap-native |
| U | unicast | `base-transport.md` 3; TR6 with D4 | base-transport |

### 3.7 S-H: the session bodies no earlier step named (assigned 2026-12-06)

A reading of the twin's line table (t1al-1205's debug image, 617,212 B against the ledger's 617,380)
split the session job's 191,911 B into 29,321 B in A6's modules, 97,943 B that a step of this note
or of the U1, U6, E1 and D3 notes names, and 64,647 B that no step names. These steps take the
last share, with the two forms of one store that section 5.3's reading left (R1, R2). Every range
here is an estimate from the line table, not a reading.

| step | change | deletes | est. B | lane |
|---|---|---|---:|---|
| SP1 | the send plan keeps a class mask per entry (own, declaration, Final): `tells_own` a bit test, `entries_from` mask arithmetic | the scans of the plan's entries per leg | -600 to -900 | the plan's lane (sp-1206) |
| SP2 | one writer per leg in `write_plan`'s one loop (try or wait) | `write_leg_now`, `write_leg_waiting`, `write_pass`, `any_at_turn` | -400 to -800 | sp-1206 |
| SP3 | a Final refused during the walk marked in place and put back by one pass | the side list of `MAX_PENDING_FINALS` and its overflow branch | -300 to -500 | sp-1206 |
| H3 | a get's end handed out by the get row in one body (U6-4) | `hand_ended_gets`'s closure, `fan_ended`, `retire_gets_by` (of 7,735 B) | -3,000 to -4,500 | the same lane, after SP |
| H5 | the matching listener one more kind in A1's one declare and undeclare (`h5-matching-listener-row.md`) | `undeclare_listener`, `publish_verdicts`, `unwatch` (of 4,462 B) | -2,000 to -2,700 | the same lane |
| H6 | `remove_row` and `walk_column` in A1's list | (of 2,601 B) | about -1,000 | the same lane |
| H7 | `z_open`, the engine's drop and its zid in A5 and A7 | (of 3,972 B) | -1,500 to -2,500 | U1 |
| R1 | `wz_session_core::face` and `face_table` one store (`d8-rust-residue.md` D8.3) | `face`'s own place walk (6,503 B beside 3,714 B at position 145) | -1,500 to -3,500 | the plan's lane, after H6 |
| K1x | the three holders of a declared key one table with an id column; one resolve body | `resolve_parts`' two copies, `read_declare`'s and `admit_key`'s own walks (of 8,146 B) | -3,500 to -5,000 | K1 |
| E2x | one read turn: the session's own work (expiring gets, matching, dialling, accepting, tickers) due rows of the tasks job; the pump of each mode gone | `session_turn`, `pump`, `group_read`, `serve_session`, `walk` (of 17,077 B) | -6,000 to -10,000 | E2 (with E1) |

H3, read so far. Its first step made a token's cancellation of one get the walk's one-get form
(`GetsEnder::One`, `5100c12850`): the twin -333 B, `pico-default` -308 B. Its second step, the
answered and timed-out walk folded into the same walk (`GetsEnder::Ended`), is held: in
`d5205196f8`'s twin `hand_ended_gets`' closure is 2,342 B, and the parts only an ended get has stay
in either form (its held reply's copy 475 B, the timeout's reply and its call 258 B, the walk's room
119 B, the call begun for a held reply 115 B), while the two walks would share only the loop and
the row's drop, read under different holds (an ended get under `unreleased`, a cancellation under
`live_or_unreleased`). The estimate is about -100 B and could read above 0. The two begins of an
ended get's call made one (`c81377dc4c`, withdrawn) read the twin +33 B and `pico-default` +20 B:
the one begin's result is carried past the held reply's branch, where each of the two stood in the
branch that makes its call. The rest of the row's range is U6-4's get row.

H7, closed (2026-12-06). `z_open` was 7,006 B on the twin (`guarded` with `open_on_coop` inlined
6,510 B of it), read by line on `peerit-1206`'s debug image. Three steps landed, each measured:
the connect list read in one walk where four walks were inlined (`stated_dials` counts what it
writes, `Counted::and` adds the scout's; `2d220623f6`: nostd -930, `pico-default` -473, twin
-990), the scout's answers judged out of line (`36772e0432`: -287, twin -91: still unrolled for
the array's 8 rows) and then over rows of data length (`bounded::rows_of_mut`, `19a4a093a0`:
-260, twin -288). Together: nostd -930, `pico-default` -1,020, twin -1,369, short of the row's
-1,500 to -2,500. What is left in `z_open` is one diet each, none a body to delete, read by line on
the image before the three steps:

| residue | B |
|---|---:|
| the engine's config and the open's input written field by field (`CoopConfig`, `OpenInput`) | about 1,000 |
| the open's refusals and `open_assembled_until` | about 250 |
| the host's links and their receive capacity (`coop_host::links`, `with_rx_capacity`) | 251 |
| the storage over the host's links (`PRESET_OPEN.over_host`) | 224 |
| the transport's endpoint kept as a string for the admin space (`admin-space`) | about 155 |
| the joined group's `Vec` and its one entry (`multicast-transport`) | about 150 |

The engine's drop and its zid, the row's other two names, were not read apart from the open.

Two readings move earlier rows. C1: every lock take and release is already a call (289 takes, 332
releases), and merging the repeated takes saves at most about 2,700 B (`docs/size/readings/twin-areas.md`
6.5); its -8,000 to -12,000 was the in-line copies of reading A, which a later landing already made
calls. E1: `faces.rs` owns 7,773 B by line, and deleting `LinkSupervisor` moves about 0; R2 (the pump's
face rows beside the face table's place, 15,607 B at O) is what E1 can still take, judged by E2's
design.

C1, a fold read and withdrawn: a droppable send that reads a count of the blocking sends' waits
before the rooms lock (`rw2-1206`, abandoned) read the twin +217, +185 and +167 B over three forms
against `pico-default`'s -94, -793 and -604 B: the twin has one droppable-send site, so the count's
writes and its check are bytes added with no copy to fold.

SCE's part of the codec job is asked separately (the table walk out of line, `walk_chain_with` one
instance, which is F1, and the split of the generated bytes into tables and code); section 3.8 keeps
the codec row at F2's area range, of which those are steps.

### 3.8 What the steps leave, by job (estimate)

The "after" column takes each step at its range, with section 3.7's steps and readings; B2 is
withdrawn and B3 moves about 0 B in this build (T4).

| job | O | after | ceiling | left |
|---|---:|---:|---:|---:|
| session | 198,294 | 47,600 to 87,200 (S-A, S-H: SP1 to SP3, H3 to H7, R1, K1x, E2x) | 55,865 | -8,300 to +31,300 |
| multicast | 47,562 | 9,200 to 22,900 (S-D) | 10,601 | -1,400 to +12,300 |
| tasks | 25,828 | 14,800 to 22,800 (E1 as R2, E2) | 10,531 | +4,300 to +12,300 |
| system | 22,541 | 17,300 to 21,000 (C1 as read, C2) | 4,399 (more with C3) | +12,900 to +16,600 |
| links, text | 44,137 | 10,000 to 18,000 (U3, LK1 to LK3, G1) | 16,753 | -6,800 to +1,200 |
| codec | 61,596 | 32,000 to 45,000 (F1, F2) | 36,890 | -4,900 to +8,100 |
| doors, advanced, scouting | 118,564 | 53,000 to 66,000 (edge-parity-2's targets, read before the admin space, plus its 8,400 B) | 72,068 | -19,000 to -6,000 |
| collections, unicast, heap, keyexpr, connectivity, machines, other | 98,858 | 97,000 to 98,100 (B1: the slot map's and the lent sequences' owners are the collections job's) | 94,933 | +2,100 to +3,200 |
| **total** | **617,380** | **280,900 to 381,000** | **302,040** | **-21,100 to +79,000** |

The sum is 0.93x to 1.26x zenoh-pico. The favourable end is 21,100 B under zenoh-pico; the plan of
the previous version stopped 1,000 B above it. What moved it is section 3.7: S-H's steps take
19,800 to 31,400 B from the session job, G1's reading 3,000 B more from the text job, and the
readings of C1 and E1 give 12,300 to 14,000 B of the earlier plan back. 1.0x needs about 79 % of the span between the two ends, measured from the
unfavourable end: on its own, no one step decides it, and the session job's steps (S-A with S-H)
carry 39,600 B of the span.

At the unfavourable end, what is left lies in the session job (+31,300), the system job (+16,600:
the lock's takes are calls, so what remains is its in-line atomics and the counting rule C3), the
tasks and the multicast jobs (+12,300 each).
The ranges are this note's and the cited notes' estimates; none is a reading.

## 4. Overlap with the U and T steps

| this note | U and T steps it is | what this note adds |
|---|---|---|
| A1, A2, A3 | L3P E1/E2, D1 to D3b, P2; U1 S1 and S2 are their prerequisites, closed | the ceilings 9,483 / 10,129 / 758 as each step's acceptance |
| A4 | U6-1 to U6-3b, U6-2b; U2 G1's session half | none |
| A5, A7 | U1 R1, S3, P2 (= U4-12) | S3 judged by bytes, not by types: `CoopEngine`'s bodies gone, not its name |
| A6, C1, C2, D5, E1, E2, G1 | none | new steps; E2 is closed (section 3), each other one needs a lane |
| D4 | `d4a-one-send-place.md` D4a to D4d | its step list and owner |
| B3 | `u3-closed-link-set.md` TL1 | a structure step with about 0 B; it is not a reason to take a lane for size |
| B1 | `u1-table-core.md` T1 to T4 | none |
| D1, D2, D3 | U5-4, U5-6, U5-7 | none |
| L, V, W, X | U2, U3, U4 (done), edge-parity-2 | none |
| T0 to T9 | `tokio-engine-exit.md` | 0 B on the twin: its case forbids `TOKIO_ENGINE` (`scripts/lib/capability_cost_gate.py:1511`), and section 3.1 of that note states 0 for `pico-default` at every step. The twin's risk is T4's capabilities reaching the cooperative engine behind a feature the twin does not forbid; section 5's rule catches it at the landing that brings it |

## 5. The reading at every landing

### 5.1 The rule

1. A landing that changes any crate the twin links is read on `pico-api-coop-nostd` by
   `size_ledger_gate.py --explain` at its merge-base and at its tip, on the same host class.
   - The total and every job may not exceed the merge-base's.
   - A job may grow only where the commit names the job it moved the bytes from and the two net to 0
     or less (a move of owner, class (m) of `docs/size/readings/size-closure-ledger.md`).
2. A structural step lands finished: the new body and the deletion of the old in one branch, read at
   the branch tip by rule 1. Growth on the way is allowed on the branch, not on main
   (`feedback_structural_replacement_over_diets` in the main session's records).
3. Each step of section 3 records its reading at its SHA beside its estimate. A step reading above
   its estimate's high end pays the excess inside the step before the next step lands.
4. The job ceilings of `deploy/size_ledger.json` move down to each reading (the gate prints them).
   A C1cs FAIL on main stops the next landing batch until it is paid.
5. A change of the twin's profile that moves both sides (as `bc20fead8b`'s admin space did) is
   recorded as a profile move with both sides' bytes. It is never netted against a step.

### 5.2 Why

From 2026-11-30 to 2026-12-05 the twin's C1cs read FAIL on sessions and on 13 jobs while landings
continued (reading A's log), and steps priced as savings netted +48 KB. Rule 1 started 2026-12-06 for
the total (the main session's landing criterion). This note extends it to every job.

### 5.3 Open: where +34.7 KB came from

The interval `def2719abe` to `0efe6839fb` is being read on the first-parent chain: seven points first,
then the intervals over 3 KB bisected. Each result is recorded here with the commit range it names, so
that each growth is classed as:

- (a) a structural step that a later step takes back;
- (b) accidental, fixed at its owner;
- (m) a move between jobs.

Readings (bytes as section 1 counts them; positions count back from `0efe6839fb` on its first-parent
chain; the module rows are the explain's largest 30 modules of each area, so a module renamed reads as
a pair):

| position, commit | total | change |
|---|---:|---:|
| 525 `def2719abe` | 582,686 | |
| 450 `7a514058da` | 568,575 | -14,111 |
| 375 `1d89a8e9cf` | 597,995 | +29,420 |
| 300 `8542e61baa` | 598,346 | +351 |
| 250 `9d43228b47` | 585,450 | -12,896 |
| 200 `33769dde3a` | 605,535 | +20,085 |
| 145 `fac5e66f2f` | 624,623 | +19,088 |
| 130 `5250a0aefa`, 143 | 624,623 | 0 |
| 95 `f9506de29b` | 629,676 | +5,053 |
| 59 `ecad8ad83b` | 630,729 | +1,053 |
| 30 `7b80cb8818` | 624,679 | -6,050 |
| 0 `0efe6839fb` | 617,380 | -7,299 |

Positions 300 to 200 lie on the receive lane (`d1-receive-1202`), 173 to 181 on the region lane and
145 to 172 on `int-batch-1204`: a lane's point lacks the main work it merges later, and several of
its mid-lane commits do not build the twin (165, 178, 179, 394, 412, 431). The intervals read:

- 450 to 375, +29,420, (a): the u4-1201 lane's face table and the advanced subscriber's machine as a
  column of its row (`006a5e9458`, positions 394 to 420). `face_table` +11,130 (new),
  `engine::group` +6,077, `advanced_subscriber::state` +4,009, `engine` +3,454,
  `engine::registry` +2,847, `slot_map` +2,061; `multicast_dispatch` -6,224, `lodge` -2,457,
  `face_plane` -2,296. 375 to 300 took back `face_table` -5,811 and added `engine` +3,714,
  `engine::direct` +2,113.
- 300 to 200, +7,189 net, (m) and (b): the receive lane's own steps (`engine::plan` +3,429,
  `35dd3ffc5d`; `once_rows` +2,672, `64663b2bfd`; `multicast_dispatch` +4,440;
  `link_region` +3,052, `bcff4ea1ba`), then main's work arriving at its merges (doors +26,423:
  `admin_space` +8,365, `capi_pico::session` +3,795, `advanced_subscriber::state` +3,443,
  `pico_time_range` +2,473). The admin space is the contract's: `bc20fead8b` made the twin's
  profile `host-peer-admin` (the owner's delegated ruling of 2026-12-03), and zenoh-pico's reference
  moved with it, 281,808 to 302,040 (its `src/api/admin_space.c` 13,091 B against wz's 6,169 B).
- 200 to 145, +19,088: codec +9,786 at the SCE pointer move `9a7fdf3507` (`1121462803` to
  `b0b4161823`; `sce_forge_runtime::table::layout` +4,027, new), and the session's
  `slot_map` +6,587, `session_tables` +3,775, `group_send` +3,153 (`bfb7399099`, new),
  `face_rejoin` +2,268 (`c968e89ef0`, new); `reassembly_dispatch` -3,909. At the interval's
  merges (192 `92e15f8f70` 610,451; 184 `32c836d01b` 621,664; 182 `39bb5296b9` 623,063;
  160 `9640988222` 624,999; 152 and 149 625,842; 173 does not build):
  - 200 to 192, +4,916: `engine::direct` +1,636, `row_callback` +1,514, `engine::deliveries` +1,494.
  - 192 to 184, +11,213, (a): the merge at 184 brings the D5 view lane's tables, each lent its rows by
    one view (`002c82aa54`, `76c4638e75`, `db2eb46481`, `110b6feac9`): `slot_map` +5,848,
    `session_tables` +3,214, `multicast_rx` +1,828.
  - 184 to 182, +1,399, (m): `face_rejoin` +2,273 and `endpoint` +1,645 against
    `reassembly_dispatch` -3,908 and `capi_pico::endpoint` -1,731.
  - 182 to 160, +1,936: codec +9,919 (the SCE pointer move at 178 and `table::layout` +4,027) and
    `group_send` +3,153, against driver -3,493, doors -2,759 and transport -1,804.
  - 160 to 145, -376.
- 145 to 95, +5,053: `session_actions` +2,271, `transport_tx` +1,676, `stream_link` +1,440,
  `engine` +2,609; `face` -2,858, `admin_space` -2,237.
- 95 to 0, -12,296: `engine` -5,202, `multicast_dispatch` -3,075, `session_tables` -3,025,
  `slot_map` -3,008, doors -5,092.

What the design takes from it:

- The two largest growths were table steps that added their new form before removing the old one
  (u4-1201's columns; the D5 view lane's tables lent by one view). Section 5.1's rule would have
  stopped both at
  their landing; a table step lands with the bodies it replaces removed.
- F3's codec jump is the SCE pointer move at `9a7fdf3507`; the table layout runtime it brought is a
  new body family in the twin and is SCE's to price.
- The admin space entered both sides by the twin's contract; against one reference, wz's own net
  growth since 11-30 is about 26 KB of the 34.7 KB.

## 6. What this note does not claim

- That the twin reaches 1.0x: section 3.8's ranges are estimates, from line tables and the cited
  notes, and only their favourable end is under it.
- That the cited notes' ranges hold: `l3-parity.md`'s were read at 167,726 B of session job, before
  the +30,568 B since.
- Any reading of `.text`, `.rodata`, `.data` or `.bss` separately, or of the stripped file's
  allocated sections (the owner's shared-library ruler of 2026-12-02): reading O is function bytes.
