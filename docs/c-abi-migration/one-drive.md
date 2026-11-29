# The driver area: one cooperative drive, read against zenoh-pico's (driver-1129)

Lane `driver-1129` (from `int-1128n` at `1a462b7ffa`). Nothing in this document was built or
measured by this lane: every byte figure is a reading named in section 1, "est." marks an estimate
with its basis beside it.

## 1. Readings

| reading | what it gives |
|---|---|
| main's per-feature reading of 11-29 (`pico-api-coop-nostd` over `pico-client-coop-nostd`) | the driver area of the twin 83,755 B against zenoh-pico's 26,087 (3.2x); the client's 21,948 against 16,049; each step's driver increment (multicast-transport +17,843, peer +12,869, multi-thread +4,768, advanced +4,531, connectivity +3,924, scout +3,469) |
| main's `size_ledger_gate.py --explain` of both cases on `int-1128m` `cd4e64b41a` (schema 6, zenoh-pico `6a881c21dad1`) | every body by symbol, area, owner and source line; the driver area of the twin by owner (section 3) |
| main's whole-body sizes of 11-29 (the twin's and the client's symbol tables of the later tree) | the read's bodies as they stand after the 11-28 trims (`run_body` 6,008, `link_wait` 3,948, `face_turn` 4,161 in the twin; `face_turn` 3,328, `wait_on_faces` 1,146 in the client) |
| `twin-budget.md` section 3.0 (branch `twin-budget-1128`) | the ruling this lane builds to |
| `twin-driver.md`, `twin-sessions.md`, `group-rows.md`, `capi-c-engine.md`, `advanced-as-kind.md`, `entity-machine.md` (each on its lane branch) | what the neighbouring lanes own (section 6) |

## 2. zenoh-pico's drive, read by line

zenoh-pico at the pin runs every periodic and blocking job of a session as a future of ONE executor,
the job table: the read, the lease, the keep-alive, the accept, the JOIN beacon, the reopen and the
advanced subscriber's periodic query.

- **The job table.** `vendor/zenoh-pico/src/runtime/executor.c @ _z_executor_status_t _z_executor_spin(`
  (557 B, with 772 B of the deque and priority queue templates inlined) takes the next ready future,
  or the earliest timed one from a priority queue, and calls its one function pointer;
  `_z_executor_get_next_fut` 438, `_z_executor_spawn` 188. A future answers `continue`,
  `wake_up_after(ms)`, `suspend` or `ready`: a timer is a future that answers a wake.
  `src/runtime/background_executor.c` (3,160 B) is the same table run on a thread of its own.
- **The read.** `vendor/zenoh-pico/src/transport/unicast/read.c @ _z_fut_fn_result_t _zp_unicast_read_task_fn(`
  (1,460 B of transport, 132 of driver): a client reads its one socket
  (`_z_unicast_client_read`, the stream's two-byte length read in place, `case Z_LINK_CAP_FLOW_STREAM:`)
  and hands the batch to `_z_unicast_process_messages` (332); a peer waits on every peer's socket at
  once (`_z_unicast_wait_peer_event` → `_z_socket_wait_readable(&iter, Z_CONFIG_SOCKET_TIMEOUT)`, an
  iterator over the peer list, no copy of it), then `_zp_unicast_process_peer_event` reads every
  peer marked pending, under the peer mutex, a whole batch and what follows it, and drops a closed
  peer. The read looks at no lease and no deadline.
- **The lease and the keep-alive.** `vendor/zenoh-pico/src/transport/unicast/lease.c @ _z_fut_fn_result_t _zp_unicast_lease_task_fn(`
  (546 + 177 B): every lease period, a client checks its peer's `_received` word and closes on a
  silent one (`_zp_unicast_failed_result`, 419); a peer extracts every expired peer. 
  `_zp_unicast_keep_alive_task_fn` (339 + 162 B): every lease over the factor, a KeepAlive where
  nothing was transmitted. Multicast's are the same shape: `src/transport/multicast/lease.c`
  (lease 561 + 101, JOIN 276 + 98, keep-alive 269 + 96), `src/transport/multicast/read.c` (618).
- **The accept.** `_zp_unicast_accept_task_fn` (204 B): a future of the same table.
- **The platform.** `vendor/zenoh-pico/src/system/unix/system.c` (2,655 B, 52 bodies): each mutex,
  condition variable, task, sleep and clock call is one out-of-line function over pthread or libc
  (`_z_mutex_rec_init` 132, `_z_condvar_init` 101, `z_sleep_ms` 105); a call site carries a call.
  `vendor/zenoh-pico/src/system/unix/network.c @ z_result_t _z_socket_wait_readable(` (396 B): one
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
   the groups' part of the quiet run): the group lane's R2 (`group-rows.md` 5).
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
`capi-c-engine.md` 4.4 step 4 moves the TCP and UDP faces from the first to the second). The
periodic job table `Tickers` (`crates/wz-capi-coop/src/engine/ticker.rs`) has one user left, the
advanced publisher's block and subscriber host (the advanced lane's).

## 4. The target structure

Per `twin-budget.md` 3.0 (L0, and the concurrency rule):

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
| D1 the allocator one body | the alignment test and both branches at each of the 210 (63) sites, for a call | -2,900 to -3,700 (about 15 to 18 B of the 23 a site) | -550 to -750 | none: no allocation after the open in the shipped form; the open's few allocations a call each |
| D2 the read task's host lock one body off the hot path | the take and release copied where only a declaration, a close or a start takes the lock | after a line reading of the 200 bodies by caller; none is taken before it | | none by construction |
| D3 one turn (behind R2) | `read_quiet`'s step and hand-out (the pass steps a quiet face without a look) | -300 to -600 | 0 | held: the pass is the quiet run's |

Targets fixed before the measure: the finished replacement shrinks both cases (`pico-client-coop-nostd`
below 21,948 B of driver, `pico-api-coop-nostd` below 83,755) and moves no receive Ir up. This lane's
steps reach about 18,700 to 19,000 (client) and 80,000 (twin) of driver; zenoh-pico's 16,049 and
26,087 lie beyond them, in the group's link and stage (about 17,000 in the twin, the group lane's
R2 to R4 and this lane's D4 after them), the lock words (D2), and the link stack's form (about 19,000
against zenoh-pico's 3,900: the stream and the datagram drivers, their storage and cells, step D5,
`docs/win-budget/text.md` R1, which no lane carries now).

## 6. Seams

- The group lane (`twin-sessions-1128`): the group's turn, wait and stage (R2 to R4). D3 waits for R2.
- The one-receive-walk lane (`capi-c-engine-1128`): the record view and the walk; its E7 step 4
  (`FacePump` driving faces) is in `wz-runtime-tokio`, which neither measured case links.
- The entity machine lane (`client-transport-1128`) and the advanced lane (`twin-advanced-1128`):
  no shared file with D1.

## 7. Steps as built

| step | commit | what | test | expected |
|---|---|---|---|---|
| D1 | (this branch, after this document) | `CHeap`'s and `ProcessHeap`'s `alloc`, `alloc_zeroed`, `dealloc` and `realloc` out of line (`#[inline(never)]`): one body each, called from every site | `os::no_std_host::tests`: the blocks' alignment, a zeroed block, a grown block keeping its bytes (as before); the size gate's per-area reading is the line that turns red on the attribute removed | twin driver -2,900 to -3,700, client -550 to -750 |

## 8. Verification (the main session's)

- `cargo test -p wz-capi-pico --features os-host --lib os::no_std_host`
- the size gate on both cases: the driver area of each below the figure of section 5 and no other
  area up; `scripts/pico-compare.sh subprofile` (the receive) and `opprofile` (the open) not up.
