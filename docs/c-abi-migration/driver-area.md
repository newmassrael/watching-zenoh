# The driver area: one cooperative drive against zenoh-pico's

Status: reference, 2026-12-22.

Why wz's driver area costs more than zenoh-pico's, read by line on both sides (sections 1 to 3), the
one drive it was built toward (sections 4 and 15) and the steps as built: the allocator's one body
(sections 7 and 13), the link held behind its facts (11), the read's one turn, one wait set and one
face table (16 to 23). Section 24 says where the lane ended; what the driver area still costs past
zenoh-pico is other lanes' (the group's link and drive, the hand-out's lock takes, the link stack's
two drivers). Every byte figure is a reading named in section 1; "est." marks an estimate with its
basis beside it. `docs/design/one-drive.md` is a later, separate lane of the read.

## 1. Readings

| reading | what it gives |
|---|---|
| main's per-feature reading of 11-29 (`pico-api-coop-nostd` over `pico-client-coop-nostd`) | the driver area of the twin 83,755 B against zenoh-pico's 26,087 (3.2x); the client's 21,948 against 16,049; each step's driver increment (multicast-transport +17,843, peer +12,869, multi-thread +4,768, advanced +4,531, connectivity +3,924, scout +3,469) |
| main's `size_ledger_gate.py --explain` of both cases on `int-1128m` `cd4e64b41a` (schema 6, zenoh-pico `6a881c21dad1`) | every body by symbol, area, owner and source line; the driver area of the twin by owner (section 3) |
| main's whole-body sizes of 11-29 (the twin's and the client's symbol tables of the later tree) | the read's bodies as they stand after the 11-28 trims (`run_body` 6,008, `link_wait` 3,948, `face_turn` 4,161 in the twin; `face_turn` 3,328, `wait_on_faces` 1,146 in the client) |
| `api-twin-budget.md` section 3.0 | the ruling this lane builds to |
| `peer-multi-thread-bodies.md`, `group-as-face.md`, `capi-c-engine.md`, `advanced-as-kind.md`, `entity-machine.md` | what the neighbouring lanes own (section 6) |

## 2. zenoh-pico's drive, read by line

zenoh-pico at the pin runs every periodic and blocking job of a session as a future of ONE executor,
the job table: the read, the lease, the keep-alive, the accept, the JOIN beacon, the reopen and the
advanced subscriber's periodic query.

- **The job table.** `vendor/zenoh-pico/src/runtime/executor.c` @ `_z_executor_status_t _z_executor_spin(`
  (557 B, with 772 B of the deque and priority queue templates inlined) takes the next ready future,
  or the earliest timed one from a priority queue, and calls its one function pointer;
  `_z_executor_get_next_fut` 438, `_z_executor_spawn` 188. A future answers `continue`,
  `wake_up_after(ms)`, `suspend` or `ready`: a timer is a future that answers a wake.
  `src/runtime/background_executor.c` (3,160 B) is the same table run on a thread of its own.
- **The read.** `vendor/zenoh-pico/src/transport/unicast/read.c` @ `_z_fut_fn_result_t _zp_unicast_read_task_fn(`
  (1,460 B of transport, 132 of driver): a client reads its one socket
  (`_z_unicast_client_read`, the stream's two-byte length read in place, `case Z_LINK_CAP_FLOW_STREAM:`)
  and hands the batch to `_z_unicast_process_messages` (332); a peer waits on every peer's socket at
  once (`_z_unicast_wait_peer_event` → `_z_socket_wait_readable(&iter, Z_CONFIG_SOCKET_TIMEOUT)`, an
  iterator over the peer list, no copy of it), then `_zp_unicast_process_peer_event` reads every
  peer marked pending, under the peer mutex, a whole batch and what follows it, and drops a closed
  peer. The read looks at no lease and no deadline.
- **The lease and the keep-alive.** `vendor/zenoh-pico/src/transport/unicast/lease.c` @ `_z_fut_fn_result_t _zp_unicast_lease_task_fn(`
  (546 + 177 B): every lease period, a client checks its peer's `_received` word and closes on a
  silent one (`_zp_unicast_failed_result`, 419); a peer extracts every expired peer. 
  `_zp_unicast_keep_alive_task_fn` (339 + 162 B): every lease over the factor, a KeepAlive where
  nothing was transmitted. Multicast's are the same shape: `src/transport/multicast/lease.c`
  (lease 561 + 101, JOIN 276 + 98, keep-alive 269 + 96), `src/transport/multicast/read.c` (618).
- **The accept.** `_zp_unicast_accept_task_fn` (204 B): a future of the same table.
- **The platform.** `vendor/zenoh-pico/src/system/unix/system.c` @ `_Z_CHECK_SYS_ERR(pthread_mutex_init(m, NULL));` (2,655 B, 52 bodies): each mutex,
  condition variable, task, sleep and clock call is one out-of-line function over pthread or libc
  (`_z_mutex_rec_init` 132, `_z_condvar_init` 101, `z_sleep_ms` 105); a call site carries a call.
  `vendor/zenoh-pico/src/system/unix/network.c` @ `z_result_t _z_socket_wait_readable(` (396 B): one
  `select` over the iterator's sockets. The heap is `z_malloc`, one function.

So zenoh-pico's drive is one job table, one wait over the peer list, one read body per transport
kind, timers as futures that wake after a period, and a platform layer of single functions:
driver area 26,087 B, the read and lease tasks about 4,300 B more in its transport area.

## 3. wz's drive, by job

Whole bodies (every area) of the twin and the client; `dr` is the body's driver-area part where it
is the larger story. The twin's driver area by owner (1128m): `wz_runtime_coop::faces` 13,180,
`wz_host_sync` 11,076 (with `::in_place` 3,570 and `::unix` 865), `wz_runtime_posix::multicast`
8,279, `wz_capi_pico::os::no_std_host` 4,939 (210 bodies), `wz_runtime_posix::net` 4,778,
`wz_runtime_coop::transport::state` 4,013, `wz_session_mcu::group_drive::stage` 3,865,
`wz_runtime_posix::interfaces` 3,151, the link stack (`link_storage`, `kept`, `byte_cells`,
`stream_link`, `cs`, `ip_stack`, `link_cells`, `udp_link`, `session_drive`, `ip_link`) about 19,000.

| job | twin | client | zenoh-pico |
|---|---|---|---|
| the read's pass | `run_body` 6,008 (the read task's: the walk and the quiet run, `read_quiet`), `zext_session_step` 1,935 | `read_direct` 591 | the read task 1,592 |
| the look at a face (life, pump service, replay) | `face_turn` 4,161, `drive_link` 8,862 (dr 2,104), `step_pump` 1,604 | `face_turn` 3,328, `drive_link` 1,268 | lease and keep-alive tasks 1,224 |
| the wait | `link_wait` 3,948, `IdleWait::wait` 363, `PosixWaits::wait_ready` 265 | `wait_on_faces` 1,146, `IdleWait::wait` 393 | `_z_socket_wait_readable` 396 |
| the open | `open_links` 5,929, `place_link_session` 2,891, `begin_initiator` 2,253 | 1,033, 2,133, 2,218 | `_z_open_link` 356, `_z_tcp_open` 390 |
| the accept | `accept_links` 3,078 | none | the accept task 204, `_z_tcp_accept` 329 |
| the group's own drive | `GroupRun::step` 12,255, `poll_groups` 4,552, `step_group_row` 1,618, `read_awaited` 671, `step_groups_in_run` 544 | none | the multicast read and lease tasks |
| the read task's host | `start_reader` 583, `stop_reader` 285 | none | `_z_task_init` and its joins |
| the platform's allocator | `no_std_host` 4,939 in 210 bodies | 985 in 63 bodies | `z_malloc`, one function |
| the platform's locks | `wz_host_sync` 15,511 in about 200 bodies | 2,089 | `system.c` 2,655 |

### 3.1 What is copied, and what is not

1. **A platform call copied at each of its sites.** `CHeap`'s `GlobalAlloc` methods
   (`crates/wz-capi-pico/src/os/no_std_host.rs @ unsafe impl GlobalAlloc for CHeap {`) carry no
   inline attribute, so under the image's LTO the alignment test and both branches (`malloc` and
   `posix_memalign`, `free`, `realloc` with its fallback copy) are laid into every allocation
   and release site: 4,939 B over 210 bodies in the twin, 985 over 63 in the client, about 23 B a
   site. zenoh-pico calls `z_malloc`. The structure of section 3.0 (L0: the platform is a closed set
   of calls) holds the allocator as one body called from each site. The lock words are the same
   question (`RawLock::lock` is in line by choice, for the receive's and the put's instructions,
   `base-driver.md` 2): they stay in line until a lock is off those paths by structure (the
   concurrency rule of 3.0, which moves state out of the shared lock).
2. **Two read loops in a threaded build that takes faces.** `read_faces` and `read_quiet`
   (`crates/wz-capi-coop/src/engine/direct.rs @ fn read_quiet(&self) {`) each wait, step a face's
   pump and hand out its records. They are not two engines: the quiet run is zenoh-pico's read task
   (a wait over the faces' sockets with nothing held, a step of each ready face, no look), and the
   whole read is zenoh-pico's lease and keep-alive tasks folded into the read (a look at each face's
   life and pump when due). One body for both is the target (section 4), but what it removes is the
   duplicated step and hand-out, about 300 to 600 B est. (the step, `tell_facts`, `note_due` and
   the hand-out written twice), not a second engine; it is step D3 below, behind the group lane's R2,
   which rewrites the group parts of both loops.
3. **The group's own turn** (`step_group_row`, `GroupRun::step`, `read_awaited`, `poll_groups`,
   the groups' part of the quiet run): the group lane's R2 (`group-face.md`).
4. **Two tables a face** (`DirectFace`, the read slot's side, and the engine's `Face` record, the
   session's side): kept apart by lock domain, which the concurrency rule of 3.0 asks for (a face's
   receive steps its pump under its own slot, not under the session's lock). Not a duplicate.
5. **A second drive form, `wz_round`** (the faces as tasks of one set over the executor,
   `crates/wz-capi-coop/build.rs @ let round = threads && !value_locks;`): linked into neither
   measured case (both have host locks and 64-bit atomics); it is the form of a threaded image
   without them (an MCU), so it is not deleted here. A later step can make that image the direct
   form over a critical section and delete the round, with its own lane.

Not in either measured case, so not this lane's bytes: `drive_core` and `FacePump`
(`crates/wz-runtime-tokio/src/session_glue.rs @ async fn drive_core<`, the zenoh-c family's;
the zenoh-c family's faces now run on the cooperative engine, `docs/design/tokio-engine-exit.md` T3). The
periodic job table `Tickers` (`crates/wz-capi-coop/src/engine/ticker.rs`) has one user left, the
advanced publisher's block and subscriber host (the advanced lane's).

## 4. The target structure

**Amended by D1** (`docs/design/receive-one-reader.md`, section 4.5). The one turn's look per due
face below is replaced by the life on events: a face is looked at where its life's entry of the
session's timers comes or an event of its own asks, and the read waits on one bound of those
timers, not on dues gathered from the rows a pass.

Per `api-twin-budget.md` 3.0 (L0, and the concurrency rule):

- **The platform is a set of calls.** The allocator, the clock, the sleep and the socket wait are
  each one body; a site carries a call. A lock is one body wherever the receive, the put and the get
  do not take it.
- **One turn.** A read is one pass over the face table in its order: one wait with nothing held on
  the session's one wait set; one take of the session's lock reads the clock and whether the session
  owes its bookkeeping (the ledger, the jobs, a port, a retraction); each face whose input is ready is
  stepped under its own slot; a face is looked at (its life, its pump's service, its replay) only
  where its due came or a fact of its own asks. The read task loops the same pass. The wait set is
  kept across passes and rebuilt only by a look that moved a face's wait.
- **One job table.** Each face's due is a column of its row (`DirectFace::due_us`); the session's
  dues (the ledger's, the jobs') are read in the pass's one take of the lock.
- **Links as rows.** A face is a row of the face table (both sides by one place); a group is a face
  row (the group lane's R1, R2).

## 5. What the replacement deletes, and the targets

| step | what goes | twin (est.) | client (est.) | receive Ir |
|---|---|---:|---:|---|
| D1 the allocator one body | the alignment test and both branches at each of the 210 (63) sites, for a call | -2,900 to -3,700 (about 15 to 18 B of the 23 a site) | -550 to -750 | none: no allocation after the open in the package form; the open's few allocations a call each |
| D2 the read task's host lock one body off the hot path | the take and release copied where only a declaration, a close or a start takes the lock | after a line reading of the 200 bodies by caller; none is taken before it | | none by construction |
| D3 one turn (behind R2) | `read_quiet`'s step and hand-out (the pass steps a quiet face without a look) | -300 to -600 | 0 | held: the pass is the quiet run's |

Targets fixed before the measure: the finished replacement shrinks both cases (`pico-client-coop-nostd`
below 21,948 B of driver, `pico-api-coop-nostd` below 83,755) and moves no receive Ir up. This lane's
steps reach about 18,700 to 19,000 (client) and 80,000 (twin) of driver; zenoh-pico's 16,049 and
26,087 lie beyond them, in the group's link and stage (about 17,000 in the twin, the group lane's
R2 to R4 and this lane's D4 after them), the lock words (D2), and the link stack's form (about 19,000
against zenoh-pico's 3,900: the stream and the datagram drivers, their storage and cells, step D5,
`docs/size/win-budget/text.md` R1, which no lane carries now).

## 6. Seams

- The group lane (`twin-sessions-1128`): the group's turn, wait and stage (R2 to R4). D3 waits for R2.
- The one-receive-walk lane (`capi-c-engine-1128`): the record view and the walk; its E7 step 4
  (`FacePump` driving faces) is in `wz-runtime-tokio`, which neither measured case links.
- The entity machine lane (`client-transport-1128`) and the advanced lane (`twin-advanced-1128`):
  no shared file with D1.

## 7. Steps as built

| step | commit | what | test | expected |
|---|---|---|---|---|
| D1 | landed, then reworked (section 13) | `CHeap`'s and `ProcessHeap`'s `alloc`, `alloc_zeroed`, `dealloc` and `realloc` out of line (`#[inline(never)]`): one body each, called from every site | `os::no_std_host::tests`: the blocks' alignment, a zeroed block, a grown block keeping its bytes (as before); the size gate's per-area reading is the line that turns red on the attribute removed | twin driver -2,900 to -3,700, client -550 to -750 |

## 8. Verification

- `cargo test -p wz-capi-pico --features os-host --lib os::no_std_host`
- the size gate on both cases: the driver area of each below the figure of section 5 and no other
  area up; `scripts/pico-compare.sh subprofile` (the receive) and `opprofile` (the open) not up.

## 9. D2 read by caller: the lock bodies

The twin's `wz_host_sync` lines (11,076 B over 89 bodies, with `::in_place` 3,570 over 83 and the
critical section `wz_runtime_coop::cs` 2,003) are the in-line take and release of one lock type:
the engine's form lock is the same `wz_platform::os::Mutex` (`crates/wz-capi-coop/src/form.rs @
type Lock<T> = Mutex<T>;`) as every door's, and `RawLock::lock` is `try_lock` in line with the wait
out of line (`crates/wz-host-sync/src/lib.rs @ pub fn lock(&self) {`), about 35 B a take and release.
The largest bodies are the receive's own (`deliver::{closure#0}` 853, `drive_link` 537,
`run_body` 382, `step_group_row` 292, `zext_session_step` 264): one take per queue of the hand-out.
The rest are off the receive (`fire_adv_miss` 383, `Connectivity::declare` 303,
`CancellationToken::cancel` 241, `start_reader` 304, `open_links` 310).

- No structure of the driver area replaces this. A lock out of line costs a call at every take,
  and the receive takes several a message, so making the type's take one body raises receive Ir,
  which no step may. The called form already exists for sites off the receive
  (`Mutex::lock_called`, `RawLock::lock_called`); moving sites to it one by one is a trim, and
  section 3.0's rule 3 holds trims until the bodies' structure is final.
- The structural remedy is fewer takes: the concurrency rule of 3.0 (shared state holds data
  only, what changes per call is the call's context) cuts the hand-out's takes to one a pass. That
  is the sessions area's (the hand-out, `engine.rs @ fn hand_out_entered(&self) -> bool {`), not
  this lane's. D2 is closed here with no code.

## 10. The link stack read body by body

Whole bodies with their driver-area part, leading owner in the link stack, 1128m:

| body | client | twin | zenoh-pico's same work |
|---|---:|---:|---|
| `IpLinks::begin_initiator` (the dial: bind or connect, the driver placed in its cell) | 2,152 | 2,230 | `_z_open_link` 356, `_z_tcp_open` 390, `_z_udp_unicast_open` 643 |
| `dial::begin`, `dial_step`, `LinkPlace::tcp` | 1,529 | 1,685 | in the above |
| `StreamDriver` (`recv_with` 895, `tx_slot_send` 505, `tx_slot_acquire` 146, the rest) | 1,725 | 2,650 | `tcp_posix.c` 1,562 with its open, listen and accept |
| `UdpDriver` (`recv_with` 348, `admit` 267, `tx_slot_send` 211, `tx_slot_acquire` 127) | 775 | 1,335 | `udp_posix.c` 1,497 |
| `IpLink`, the sum's forwarding entries (23 in the client) | 740 | 2,023 | none: `_z_link_t`'s function pointers |
| `LinkSession` (`service_due`, `init_in`) | 663 | 718 | the read and lease tasks (transport area) |
| the locator text (`read_dial_host`, `is_host_name`, `Text`, `ipv6_groups`, `socket_addr_v4`) | 789 | 1,509 | `endpoint.c` 3,154, the address files 693 |
| the copying receive (`copied_receive`, its closure and shim) | 294 | 257 | none |
| the listener (`IpListener` 726, `PosixTcpListener` 429, `poll_on` 350) | none | 1,505 | `_z_tcp_listen` 484, `_z_tcp_accept` 329 |
| `PosixUdpSocket` (`receive`, `open`, the group's `drop_sent_by`, interface options) | 273 | 1,679 | in `udp_posix.c`, `udp_multicast_posix.c` 3,188 |

By leading owner the client's link stack is about 12,500 B of driver against zenoh-pico's link
layer at 11,600 (the endpoint text included), and the twin's about 15,000 outside the group's
sockets against about 12,600. Section 5's figure of about 19,000 against 3,900 set the whole twin
stack beside zenoh-pico's two socket files alone, and was wrong: the link stack is not where the
driver area's excess lies. That excess is the group's link and drive (the group lane's), the lock
takes (section 9), the engine's read and supervisor (`wz_runtime_coop::faces` 13,180 and
`transport::state` 4,013 in the twin) and the heap's sites (D1).

What the stack duplicates, and its one-row form:

- **Two drivers and their sum.** `StreamDriver` and `UdpDriver` each hold the receive buffer,
  the send slots (`TxLender`), the kept-datagram flags and their trait entries, and `IpLink`
  forwards each entry to the variant (`crates/wz-runtime-coop/src/ip_link.rs @ macro_rules!
  on_variant`). The one-row form is one driver whose socket is the closed set (`udp`, `tcp`,
  `tls`) and whose receive branches on whether it is streamed, as zenoh-pico's read does
  (`vendor/zenoh-pico/src/transport/unicast/read.c` @ `case Z_LINK_CAP_FLOW_STREAM:`). What it takes
  out: the sum's forwarders (about 500 of the client's 740), the second copy of the shared entries
  (about 300), and one of the two placements in the dial (about 400): about 1,200 B in the client
  and 2,000 in the twin (est.). The stream half keeps what a stream alone does (a batch cut across
  reads, the owed write, the send hold), so the shared part is the smaller part of each driver.
- **The copying receive.** The build reads in place (`rx-in-place`) and nothing steps
  `try_recv` (`crates/wz-runtime-coop/src/session_drive.rs @ fn take_input<`), yet each face's
  `Wire` keeps its link behind `dyn SessionDatagramLink` (`crates/wz-runtime-coop/src/faces.rs @
  link: CellRc<dyn SessionDatagramLink, N>,`), whose table names `try_recv` and with it
  `copied_receive`, which itself reads the driver behind the same table. The face reading the
  stack's link by its own type takes them out (about 400 to 700 B a case est.); it changes the
  type of `Wire` in the engine's direct form, whose holders are generic over the sink type alone
  (`Held`, `HeldFaces`, `FaceTx` in `crates/wz-capi-coop/src/engine/direct.rs`), so the link's
  type has to be named from the sink's (one associated type on `DynSink`).

Order, by bytes against risk: the copying receive first (L1), then the one driver (L2) over the
closed set of the IP stack, with `StreamDriver` and `UdpDriver` kept for the stacks that are not
the IP stack (lwIP, the serial and WebSocket links) until each is read.

## 11. L1 as built: a face keeps its link behind the table of its facts

The type change: `wz_runtime_coop::faces::Wire`'s link is `CellRc<dyn LinkFacts, N>` (it was
`CellRc<dyn SessionDatagramLink, N>`), and `Wire::new` takes the link as the type the stack's
links are read as (`L: ?Sized + DynLink`), turned into its facts there (`DynLink::into_facts`).
`LinkFacts` (`crates/wz-runtime-coop/src/session_drive.rs @ pub trait LinkFacts {`) is the five
facts a face reads of its link with no step of it (input held, a write owed, the same with the send
half free, a buffer waited for, the owed write made now); it is a supertrait of
`SessionDatagramLink`, answered for every link by one blanket implementation, so a link behind
`dyn SessionDatagramLink` becomes its facts by the upcast and a link of a closed set by its own
type. `TransportState::make_wire` and `place_wire` hand the wire the gated link as it is, with no
`DynLink::into_dyn`.

What it takes out where the stack's set is closed (the IP stack's `ClosedSet`, both measured
cases): the one `dyn SessionDatagramLink` table the build made of `IpLink`, and with it the
entries only that table reached, the copying receive (`IpLink::try_recv`, each driver's
`try_recv`, `link_storage::copied_receive`, its closure and the closure's call shim) and the
forwarders no step calls. The session's side of the copying receive is the one-receive-walk lane's
(its S5); this step is the link side alone, in `wz-runtime-coop`, and changes no type the engine
names (`wz-capi-coop`'s `Wire<C, D>` alias keeps its parameters).

| step | commit | test (line that turns it red) | expected |
|---|---|---|---|
| L1 | (this commit) | `faces::tests::a_wire_reads_its_links_facts_as_its_own_type_or_behind_the_table`: red on a `DynLink::into_facts` of a sized link that reads anything but that link (the provided answers: nothing held, nothing owed) | client and twin each -400 to -700 B est., most of it driver; receive Ir unmoved (the step reads the link as before; the face's facts are one table entry each, as before) |

## 12. L2 read again: one driver for stream and datagram does not pay

Section 10 priced one driver at about 1,200 B in the client from the sum's forwarders and the
shared entries. Read against the two drivers' fields, the shared part is the smaller one:
`StreamDriver` keeps a receive half (`RxHalf`: the bytes held, spent and behind a batch cut across
reads) and a send half behind a hold (`TxHalf`, with the owed write), where `UdpDriver` keeps one
buffer, a stash and a kept length, and its `TxLender` bare
(`crates/wz-runtime-coop/src/stream_link.rs @ pub struct StreamDriver<`,
`crates/wz-runtime-coop/src/udp_link.rs @ pub struct UdpDriver<`). Of the sum's 23 forwarders in
the client (740 B), the ones L1 leaves are almost all of entries whose bodies differ by kind
(`send_blocking`, `recv_with`, `tx_slot_send`, `tx_slot_acquire`, `lost`, `owes_write`,
`input_wait`, `room_wait`, `keep`): in one driver each keeps the same two-way branch inside it,
so the saving is the few entries that answer alike (`link_mtu`, `link_rx_capacity`,
`keeps_input`, `tx_slot_abort`), about 100 to 200 B. Against that the stacks that are not the IP
stack (lwIP, serial, WebSocket, the pipe) keep the two drivers, so the source would hold three.

The ruling's L0 (one closed set of concrete link types, stream and datagram apart there alone)
is met by the IP stack's closed set once no table reaches its links (L1) and the group's socket is
a link of the set (the group lane's MC4). L2 is not taken; the lane's next steps are D3 and the
read and supervisor as one turn (sections 4 and 6).

## 13. D1 measured, and reworked

Main measured `2bea5d1ea6`: `pico-api-coop-nostd` 611,850 (-792), `pico-client-coop-nostd`
178,667 (+169). The client's 63 sites carried little beside the C library's call (985 B, about 16 a
site: a layout known at build folds the test away), so four bodies out of line cost it more than
its sites gave back. The rework (`23248f4144`) keeps every method in line and puts only what
`malloc` does not promise out of line, one cold body each: an over-aligned block
(`aligned_alloc`, zeroed or not; `take_aligned` on Windows) and a resize that must move to keep
its alignment (`moved`). A site whose layout is known keeps what it had; a site whose layout is
not (a growing vector) carries one call in place of the aligned branch. Expected: no case grows;
the twin's figure lies between the base and D1's -792. The tests are the module's own
(`os::no_std_host::tests`), the over-aligned and resized layouts among them.

## 14. The supervisor and the face table, read body by body

The twin's `wz_runtime_coop::faces` lines (13,180 B over 69 bodies) and `transport::state` lines
(4,013 over 14), 1128m, by the job of the body they lie in (whole-body figures are the twin's;
section 3 has them):

| job | faces / state lines (twin) | client | zenoh-pico's same job |
|---|---|---|---|
| the wait: gather the links', ports' and wakes' waits, wait, tell each link what it found | `link_wait` 1,249 / 607, `run_body` (the quiet run's `run_waits`) 596, `waited` 253, `wait_for_slots` (`owing_waits`) 300, `IdleWait::wait` 363 | `wait_on_faces` 454 / 68, `IdleWait::wait` 62, `waited` 55 | `_z_socket_wait_readable` 396 over an iterator of the peer list, no buffer |
| the accept: ask each port, place the connection | `accept_links` 1,298 / 77 | none | the accept task 204, `_z_tcp_accept` 329 |
| the life's effects carried (dial, put a link, end it) | `drive_link` 1,134 / 24, `end_dial` 207, `drop_face` 185, `end_links` 391 / 187 | `drive_link` 104, `end_dial` 54, `end_links` 196, `put_dial` 84 | `_z_open_link`, the reopen task 123 |
| the face's turn and its link's placing | `face_turn` 698, `place_link_session` 474 / 444, `DirectSlot` 743, `open_links` 241 / 534 | 159, 246 / 422, 196, 0 / 43 | the read task's own lines |
| link admission (the node held by another face) | `read_node` 436, `node_is_held` 425 | none | none: wz-only (section 2.4 of `api-twin-budget.md`) |
| the send's hold of a face's place | `send_leg_alone` 289, `tell_in_one_lap` 341, `announce_on` 252, `SiteSend` | `SiteSend` 132, `pay_held` 78 | the transmit mutex |
| the group's | `join_group` (state) 1,129 | none | the group lane's |
| the rest, bodies under 185 B | about 4,000 / 300 | about 700 | |

Read against each other, the supervisor's methods each do one job; what is held twice is not a
method but two things the structure keeps:

1. **Two tables of the faces.** The supervisor's rows (`LinkSupervisor::faces`, the engine's
   `Face` record: id, link, life, replay, facts) under the session's lock, and the engine's read
   rows (`DirectFaces`: the read slot, the send place, the end flags, the due, the rest and quiet
   marks) beside it, both by the same place. Every turn walks both: the read walks `DirectFaces`
   and each look takes the session's lock to reach the same place in the supervisor's rows
   (`life_turn`, `drive_link`, `place_link_session`). Section 3.0's form is one table, each row
   holding the face's columns under the lock each is written under (the slot's, the session's);
   the session's state then holds the session's data and not a second index of the faces.
2. **Three gatherings of one wait set.** `idle_wait` (a read), `run_waits` (the quiet run) and
   `owing_waits` (a publish waiting for room) each walk the faces and build a set of their own,
   the first into a buffer reserved at the open and lent to one read at a time
   (`IdleWait::Behind` while another read holds it). zenoh-pico waits over an iterator of its peer
   list. The form is one set, a column of the face table kept as the faces' links change, which
   each of the three reads (the quiet run's `LoneWaits` is that set where it is kept now).

Both are written in `wz-capi-coop/src/engine/direct.rs` and `engine.rs` as much as in
`wz-runtime-coop`: every face is reached through the read rows of `direct.rs` and every wait is
made and handed back there (`link_wait`, `wait_on_faces`, `read_quiet`, `waited` at five sites).
The group lane's R2 and R3 are rewriting those bodies now (`twin-sessions-1128` `63468284d5` to
`9255f9d818`), so the table and the wait set are written once R3 lands there, with D3, as one
step: the read's turn over one table and one wait set. Estimates, est.: the two tables one, about
2,000 to 3,500 B in the twin (one walk and one place lookup a turn, the second index and its
bookkeeping gone) and 300 to 600 in the client; the one wait set about 800 to 1,500 in the twin and
100 to 250 in the client.

## 15. The read's one turn, one wait set and one table: the design to build

Merged `twin-sessions-1128` at `9255f9d818` (R2 and R3: a group is a row of the face table and is
turned in the walk of the rows). From here this lane owns `read_faces`, `read_quiet`, `link_wait`,
`wait_on_faces`, `waited` and the wait-set code of `engine/direct.rs` and `engine.rs`.

What the read is now (threads with listen or group): a whole read (`read_faces`: gather the waits
under the session's lock, wait, then for every face a look under the session's lock and a step of
its pump) followed, for the read task, by a quiet run (`read_quiet`: a second wait set gathered
once, `LinkSupervisor::run_waits`, kept across passes; each pass one take of the session's lock for
the clock and what the session owes; each ready face's pump stepped with no look; sixteen reasons
to end the run, `QuietEnd`). Two loops, two wait sets, two ways to decide a face needs nothing.

The one turn (T1 with T2, one step, since either alone raises the read task's Ir):

- **T2, the wait set a column of the face table.** `LinkSupervisor` keeps the set it gathered,
  stamped with the table's `moves` and `generation` and with each entry's look; `idle_wait` answers
  the kept set while neither stamp moved and every face's look is the one it was gathered at, and
  gathers again otherwise. `run_waits` and `LoneWaits` go; `owing_waits` reads the same column
  (the entries whose look is `OwesWrite`).
- **T1, one turn.** Each pass: the wait on the set (nothing held); one take of the session's lock
  that hands the wait back, reads the clock and asks the session's own owes (ledger, jobs, ports,
  retraction, the wake) once; then each face in the table's order: a face whose last look found it
  quiet, before its quiet deadline, whose facts still say so and whose pump is not due, has its
  pump stepped with no look; any other face is turned whole (`face_turn`). The first face takes the
  look the session's owes ask for. `read_quiet`, `QuietEnd`, `quiet_until`'s second form of the
  owes, the read task's second loop and the `Takes` counters of the run go; the read task's loop is
  `ReaderBody::run`'s own.
- **T3, one table.** `DirectFace` takes the supervisor's row as a column under the session's lock
  (the engine's `FacePlaces` store lends its rows from `DirectFaces`), so a turn reaches a face's
  record through the row it holds and not by its place in a second table.

Tests that move with T1 and T2: the quiet run's tests in `tests/listen.rs` and
`tests/listen_host.rs` (each of section 8.14.6 of `docs/c-abi-architecture.md`'s rows: a write left
owed, a connection arriving, a close from another thread, a get asked during the run, an attach, a
callback's read) restated on the one turn: each asserts the same outcome through the turn's own
counters (a face stepped with no look, a whole turn taken) instead of `QuietEnd`.

Expected: the twin `run_body` 6,008 to about 2,500 (the quiet run's 3,500 gone, its pass folded into
the walk), `link_wait` and `waited` with `run_waits` about -600; the client unchanged (no quiet run,
one face). Receive Ir: the read task's steady pass is the quiet run's (one wait, one lock take, a
step), so it must not rise; the whole read of a program's step unchanged.

## 16. T1 as built: the read's one turn

`read_quiet` is gone, with `LinkSupervisor::run_waits` and `LoneWaits` (`wz-runtime-coop`),
`GroupFace::in_run`, `RunFacts` and `run_entry` (`engine/group.rs`), and `QuietEnd` with its
notes (`engine.rs`). The read task's read is the walk alone, looped by `ReaderBody::run`. In it,
after the read's one wait, one take of the session's lock serves every face a look found quiet
(`CoopEngine::quiet_pass`: the wait handed back, what it found ready kept, the clock read, the
session asked whether it owes a look of its own), and each such face has its pump stepped with no
look (`CoopEngine::quiet_step`) while its facts, its Router and its pump say it may; every other face
is turned whole as before. A step with no look that moved a count the bookkeeping follows is looked
at by the next read with a wait of no time (`Core::idle_wait`). The face's wait entry is kept in its
read slot as the link is placed (`DirectSlot::input_on`), so a pass steps only the faces its wait
found ready.

The tests of the quiet run are restated on the turn: the test hooks keep their names
(`quiet_waits_begun`, `quiet_waits_ended`, `quiet_wait_bound_ms`, `quiet_ends_ready`,
`quiet_ends_at_deadline`) for the read task's waits whose faces were all found quiet;
`a_declaration_a_step_with_no_look_reads_is_looked_at_by_the_next_read_with_no_wait` replaces the
test of a run entered owing its bookkeeping, and the two get tests read the get to its deadline by
the read task's reads (`the_reads_end_the_get_by_its_deadline`). `docs/c-abi-architecture.md`
section 8.14 still describes the run.

Expected: the twin `run_body` falls by most of the run (est. -2,500 to -3,500 B), `group.rs` -300 or
so; the client unchanged (the turn's quiet parts are built with `threads` and `listen` or `group`
only). The read task's steady receive: one wait, one take of the lock, a step, as the run's pass was,
plus the gathering of the wait under the lock that the run kept across passes.

## 17. T2 as built: the read task keeps its wait set

The one turn of section 16 gathered the read's wait under the session's lock at every pass, which
the quiet run had kept across its passes. The read task keeps it again, as a value of its read and
not as a second drive: `CoopEngine::read_faces` loops `read_pass` while its pass was steady, and
`KeptWaits` holds a copy of the entries the last gathered wait named (while they fit in
`QUIET_RUN`), the entries of the faces the pass stepped with no look, and whether it turned
anything whole. The next pass waits on the copy with nothing of the session held
(`CoopEngine::pass_on_kept`) and takes the session's lock once for the clock and the session's own
dues (`quiet_dues`, shared with `quiet_pass`). `wait_or_await_group` is gone: the group's await
is the gathered wait's, in `read_pass`.

A pass gathers its wait whole where anything says the set no longer serves it: a face not quiet, a
fact owing a write or a buffer, a link not established or ended, a group's row, a face come or gone
since the last pass (the count of the faces against the entries kept), a pass that turned a face
whole, a stop of the read task or a close. A wait on the set that found an entry no face of the pass
owns (a port, the session's wake) ends it too, and the gathered wait is then a look, since the wake
the kept wait took is not there to find. The wait on the set is bounded by the faces' quiet
deadlines and dues, counted from the last pass's reading, and by the read's own bound. A program's
read is one pass, as zenoh-pico's `zp_read` is.

Test: `a_quiet_faces_batches_are_waited_for_on_the_kept_set` (`tests/listen_host.rs`), 40 puts,
each its own batch, waited for on the kept set at least once every two puts (`Takes::kept_waits`).

Expected: the read task's steady receive is the run's again (one wait on the kept set, one take of
the lock, a step); the twin grows by `pass_on_kept` and `KeptWaits` (est. +600 to +900 B) on the
section 16 fall; the client unchanged.

## 18. The row owns the link's due word

The lease and keep-alive due of a link is one word (transport lane, `LinkState`'s due, lazily
re-armed: a receipt stores its stamp and writes nothing to it). The face table outlives each link
it holds, so the row owns the word and lends it to the link at its making
(`wz_session_core::due_word`: `DueLend`, `HalvesMaking::lend_due`; the cooperative transport's
`PumpPlace::due`, handed on by `TransportState::place_actions`). A read's wait reads the rows'
words with nothing of a link held (`DirectFace::wait_due_us`, in `faces_due_us` and the kept set's
bound), each only while its link is established, so what a link let go of left there ends no
wait. Every form lends it: the row's word is the session lock kind's (`RowWord`). An atomic one (the
value locks' form) is read with nothing held; a cell (the confined form, whose links' values are
reached under the session's lock alone, `UnderCoreLock`) is read only under that lock: by the
gathered wait (`link_wait`) and by the pass's one take (`quiet_dues`, which turns the faces
whole once a word came), never by the wait on the kept set, which is bounded by the faces' noted
dues there. A group's row lends the same column to its group's timers (the
group lane). Test: `tests::listen::an_established_faces_row_holds_its_links_due`.

T3a (`1aa7e0b989`): the face table's places may lie in rows another table keeps
(`LentRows`); the records' move into the read's rows (T3b) follows.

The lend ends with the link (`wz_session_core::due_word::end_lend`): each lend marks the word's
high bits, every write of a link is a compare that holds only under its own lend's mark, and the
row's slot takes the word back as it lets the link go (`DirectSlot::drop_pump`), so a link let
go of, whatever still holds its halves (the session's record of it, a close sent later), writes
its old row's word no more. Tests: `due_word::tests::a_link_let_go_writes_its_rows_word_no_more`,
`tests::listen::a_rows_due_word_holds_no_due_once_its_link_is_let_go`.

## 19. T3b as built: the face table's records lie in the read's rows

Where the read steps each face itself (`listen` or `group`, every table policy), the session's record of each face (its link, life,
replay and facts, with the row of its dial) is a column of that face's row (`DirectFace::record`,
under the session's lock), and the face table's places are those columns (`RowPlaces` over
`wz_runtime_coop::faces::LentRows`): the faces are one table, and the table's places reserved on
the heap at the open (`ReservedRows`) are gone in that build. A record goes with its row: the
read's rows are dropped before the session's state (`CoopEngine`'s `direct` before `core`), and
the table over them drops nothing. Where the tables take their memory on use, each row is made at its
place's first face before the place takes it (`CoopEngine::make_row`, asked by `Core::take_face`
for a connection taken off a port, by `attach_face` and by `Core::join_groups` for a group's
row), and the face table reaches the rows through the table of their allocations
(`OnceRows::reach`): the same one table. Test:
`tests::listen::each_faces_record_lies_in_its_row`.

The form whose links are tasks (`wz_round`) was already one table: it has no read rows
(`engine::direct` is not built; each link's session runs as a task of the round), so the session's
record of each face is the only row the face has. What it still held apart was its reservation on
the heap at the open; section 20 lends it from the arena.

D3 (section 5: the pass steps a quiet face with no look, `read_quiet`'s step and hand-out gone) is
T1 (section 16, `29ab6261d4`): the read's one turn is built.

## 20. The round form's face table is lent from the arena

`ReservedRows` and its heap `Vec` are gone (`wz-runtime-coop`): every build's face table that takes
faces beside the dial role's is `LentRows`, over the read's rows where the read steps each face
itself (`RowPlaces`, section 19) and over rows the table owns where the links are tasks of the
session (`OwnRows`, `crates/wz-runtime-coop/src/faces.rs` @ `pub struct OwnRows<F, D, P: Storage> {`).
`OwnRows` is a `BoundedVec<UnsafeCell<TablePlace>, MAX, P>` of the session's storage policy, a free
place made in each row at the open (`OwnRows::free_in`) and never grown; its drop drops each face a
place still holds, with its dial, where the `LentRows` over it drops nothing. The open lends it from
the session's arena, a row for each place the registry lends the faces' tables at
(`ArenaPlan::lay_face_places`, part `face places`, `CoopEngine::FACE_PLACE_BYTES`), or counts it
of the allocator where the tables take their memory on use (`OwnTable::counted`), taking its rows
at the table's making; a lend of fewer rows refuses the open, as any lend past the plan does
(`engine.rs` @ `wz_runtime_coop::faces::OwnRows::free_in(rows, places).ok_or(refused)?`).
The walk is `LentRows`'s: a face put at a far place lengthens it, a face taken out cuts it back,
where `ReservedRows` pushed and truncated its `Vec`.

Tests: `faces::tests::a_table_of_its_own_rows_makes_each_place_free_and_drops_its_faces` (a lend of
two rows refuses three places; a face in row 0 and row 2 dropped with the rows),
`faces::tests::a_table_of_many_faces_walks_its_places_up_to_the_last_face_held` (restated on
`LentRows::walk`), every supervisor test of `faces.rs` over `OwnRows` of the allocator, and
`tests::arena::the_round_forms_face_table_is_lent_a_row_for_each_place` (the plan's row, its count
and bytes; built only where the links are tasks).

Expected: the client unchanged (`OneRow`); the build whose read steps each face itself unchanged
(`RowPlaces`, `ReservedRows` was not built there); the round form loses `ReservedRows`'s bodies
and its `Vec` growth path for `LentRows`'s, which every other build that takes faces links already.

## 21. The session's own due is one word, as a row's is

A pass of the read task on its kept set took the session's lock once for the clock and the
session's own dues (`CoopEngine::quiet_dues`), the one take a message cost each side that
zenoh-pico's read task does not make. The session now keeps its due as a face row keeps its link's:
one word of the session lock kind (`RowWord`), in the links' milliseconds, in the one form of a
due (`wz_session_core::due_word`: `DUE_READ_ANEW` at once, `NO_DUE` never, read by `wait_due_ms`),
beside the lock (`direct::SessionDue`, the second field of `CoreLock`). Every hold writes it as it
lets go (`CoreGuard`'s drop, `Core::quiet_due_ms`, through `due_word::hold_own`, the writer of a word
its holder lends to no link); the pass reads it and the session's clock with nothing held
(`CoopEngine::quiet_now_us`). A word only some holds wrote would be stale after the others, so every
hold writes it. The confined form's cell word is read under the lock as before.

Tests: `tests::listen_host::a_round_trip_costs_each_side_one_wait_one_read_and_one_write` (cherry-picked
from the rtt lane, `ONE_TRIP.takes` 3 to 2), `tests::listen_host::each_hold_leaves_the_sessions_next_due_for_the_read_task`,
`due_word::tests::an_owned_due_word_reads_as_a_lent_one`.

## 22. The wait chain and the open, read body by body (em11)

Figures of the em11 images (`pico-api-coop-nostd` 534,564 B, driver area 69,423 B over 642
bodies; `pico-client-coop-nostd` 166,591 B, driver 21,035 B over 373), by the body each line lies
in.

**The wait.** The api image's `link_wait` is 1,869 B: its own lines, `Core::idle_wait` (the
session's dues: the gets', the replays', the jobs', the read's faces', the groups'),
`TransportState::idle_wait` (the groups' entries, 611 B with the session's) and
`LinkSupervisor::idle_wait` (1,258 B: each face's life wake and its link's entry, the ports', the
wake beside them) inlined into it. These are three layers of one gather, each read once, not three
gathers: since T3b the supervisor's walk of the faces is a walk of the read's rows (the face table's
places are the rows' record columns), so the gather walks the one table once, under the one take
the read makes for it. What zenoh-pico's read does instead is no gather at all: it waits on its one
peer socket set, built at each read from the peer list
(`vendor/zenoh-pico/src/transport/unicast/read.c` @
`return _z_socket_wait_readable(&iter, Z_CONFIG_SOCKET_TIMEOUT);`). The client's wait
(`wait_on_faces` 454 + 68 B, `IdleWait::wait` 289 B) is the same gather over one face.

The one thing held twice is the read task's kept set (`KeptWaits::set`, at most `QUIET_RUN`
entries): a copy of the supervisor's buffer, kept by the read because the buffer is the session's,
handed back under its lock after each wait (`LinkSupervisor::waited`). Folding the copy into the
buffer means the read task holds the session's buffer across its steady passes and hands it back
when it gathers again or ends its read; a program's read on another thread meanwhile waits behind
it (`IdleWait::Behind`), where today it gathers a wait of its own on the same entries. That trades
a copy of at most eight entries and its capture for a change in what a second reader does; it is
not taken without the owner of the read semantics deciding it.

**The open.** `open_links` (506 + 343 + 333 + 241 + 146 B over five owners in the api image) is the
dial and the ports' and groups' opening inlined into the open, and its handshake loop is the read's
own bodies (`pump_turn`, `drive_link`, `turn_replay`, `pay_site`, `link_wait`) glued by
`open_turn` and `open_wait`: the open steps the pump before it looks and makes no wait after the
step that established its link, which `tests::open_turn` pins. No body of it is a second copy of a
read's body.

So neither is a structural duplicate left in this lane; the lane's remaining driver bodies each do
one job (section 14), and what they cost past zenoh-pico's is what wz does past it (several faces,
ports, groups, the session's dues in one wait).

## 23. One wait set: the read task leads, a second read waits behind it

The read task holds the session's buffer of waits across its steady passes (`KeptWaits::set`, the
buffer itself and no copy): a wait keeps its buffer whole and names the entries it found
(`IdleWait::Input`'s `found`, `IdleWait::found`), so a pass waits on the same buffer again. The
buffer goes back to the session where the pass gathers anew (`LinkSupervisor::give_back`, under the
take that gathers), at a face's whole turn (`CoopEngine::hand_back_wait`), or at the end of a pass
that is not steady. A read on another thread that finds the buffer held is a follower: counted in
under the lock (`HandBack::enter`), it waits on `HandBack` and is woken by the next hand-back or by
the end of the leader's next pass, which made its read, and returns reading nothing itself. The
leader's end of a steady pass wakes followers with one atomic load where none waits. A pass on the
kept set reads the session's own due before it waits (section 21's word, rounded down): owed now, it
ends the read (`KeptPass::End`): the buffer goes back, and the next read's whole turn serves
the look with no wait, so what the session owes is served by a read of its own and not inside the
run that found it owed; else the due bounds its wait as the faces' dues do. A stop of the read task
wakes it through the session's wake, so its run ends at once and a read behind it is handed the
buffer, not left to its bound.

Tests: `tests::listen_host::a_program_read_behind_the_read_task_is_served_by_its_next_pass`,
`tests::listen_host::a_read_behind_the_read_task_leads_once_the_task_stops`,
`faces::tests::a_wait_keeps_its_buffer_whole_for_the_next_wait_on_it`.

## 24. The lane at its end

Section 14's two held-twice structures are one each: one face table (sections 19 and 20, every
build's places lent) and one wait set (sections 16, 17 and 23; the publish's `owing_waits` stays a
set of its own, in the publishing thread's frame, since several publishes wait at once). D1 is one
body, D2 is closed with no code (section 9), D3 is T1, L1 is built and L2 is not taken (section 12).
What the driver area still costs past zenoh-pico lies outside this lane: the group's link and drive
(the group lane's), the hand-out's lock takes (the sessions area's, section 9), and the link stack's
two drivers (section 10, no lane). The verdict is the main session's: both nostd cases below their
section 5 figures and no receive Ir up.
