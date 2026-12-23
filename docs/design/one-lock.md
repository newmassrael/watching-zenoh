# One lock: one raw lock, one session monitor, values with one holder

Status: reference, 2026-12-21.

Design D6, built but for step D6.4, the side tables under the session's monitor, which was closed with
no code on 2026-12-13, and O5 of `one-owner-per-value.md` with it: section 13 reads each step in main's
code, and each side lock's reader outside the monitor. The sections before 13 are the design as it was fixed before code. Figures marked [measured] are read
from the size ledger's explain files (the 12-02 ruler, loaded bytes, owner lines) of the case named;
figures marked [estimate] are this note's, read from the bodies they name, and are what the finished
replacement is measured against, not results.

## 1. Readings

- Base A: main `7e1cd6bf3e`, cases `pico-api-coop-nostd` (api) and `pico-client-coop-nostd`
  (client), the system job of `deploy/size_ledger.json` (`jobs.wz`, the row whose rule begins
  `wz_host_sync|^wz_platform(::|$)|plane_lock`), every earlier job's rule taken out first as
  the ledger does.
- Base B: lane D7's tip `754b260462` (branch codec-size-1201, `docs/design/d7-one-body-helpers.md`),
  not on main: the lock's take and release in one body each (`54e94102f2`, `404cac7846`),
  one guard for the called take (`4853beb16f`), the session's lock in one body
  (`ce8cb6bc53`, `de3e25d85d`, `5831fd37c9`). D6 is written to land after D7; its
  targets are read against B and, where D7 has not landed, against A.
- zenoh-pico 1.10.2 (`vendor/zenoh-pico`), its reference library's `nm -S` and its system job's
  rule (`src/system/|utils/sleep|utils/pointers|collections/atomic|platform`).

The system job [measured]:

| case | zenoh-pico | wz at A | wz at B |
|---|---:|---:|---:|
| api | 4,403 | 25,630 | 18,574 |
| client | 3,008 | 5,202 | not read |

## 2. zenoh-pico's locks, read to the line

zenoh-pico has one lock type, the host's, and calls it. On unix every lock and condition body is
one call of pthread's:

| body | source | bytes [measured] |
|---|---|---:|
| `_z_mutex_init` | `src/system/unix/system.c` @ `_Z_CHECK_SYS_ERR(pthread_mutex_init(m, NULL));` | 27 |
| `_z_mutex_lock`, `_unlock`, `_try_lock`, `_drop` | `system.c` @ `_Z_CHECK_SYS_ERR(pthread_mutex_lock(m));` and its neighbours | 25 each |
| `_z_mutex_rec_init` | `system.c` @ `pthread_mutexattr_settype(&attr, PTHREAD_MUTEX_RECURSIVE)` | 132 |
| `_z_condvar_init` | `system.c` @ `pthread_condattr_setclock(&attr, CLOCK_MONOTONIC);` | 101 |
| `_z_condvar_wait` / `_wait_until` | `system.c` @ `_Z_CHECK_SYS_ERR(pthread_cond_wait(cv, m));` | 25 / 37 |
| the API's `z_mutex_*` shells / `z_mutex_take` | `src/system/common/platform.c` @ `z_result_t z_mutex_lock(z_loaned_mutex_t *m) { return _z_mutex_lock(m); }` | 9 each / 39 |

Its system job is `system.c` 2,655, `platform.c` 313, `utils/pointers.h` 596,
`utils/sleep.h` 503, `collections/atomic.h` 208, `atomic.c` 110, `pointers.c` 18 = 4,403
[measured]. The take at a call site is a call through the PLT and a test of its result, charged to
the caller (`include/zenoh-pico/session/utils.h` @
`static inline z_result_t _z_session_mutex_lock(_z_session_t *zn) { return _z_mutex_lock(&zn->_mutex_inner); }`).

The lock objects, each a `pthread_mutex_t` (`include/zenoh-pico/system/platform/unix.h` @
`typedef pthread_mutex_t _z_mutex_t;`):

| zenoh-pico object | source | what it keeps | its wz counterpart after D6 |
|---|---|---|---|
| the session's `_mutex_inner` | `include/zenoh-pico/net/session.h` @ `_z_mutex_t _mutex_inner;` | the session's tables | the session monitor (4.2) |
| the session's `_mutex_transport` (recursive) | `session.h` @ `_z_mutex_rec_t _mutex_transport;` | the transport's life | the session monitor: no recursive lock in wz |
| a transport's `_mutex_peer` (recursive) | `include/zenoh-pico/transport/transport.h` @ `_z_mutex_rec_t _mutex_peer;` | the peer list | the session monitor (the face table) |
| a transport's `_mutex_tx` | `transport.h` @ `_z_mutex_t _mutex_tx;` | the write buffer, taken or tried (`_z_transport_tx_mutex_lock(..., bool block)`) | a face's send lock (kept, the owner's ruling of 2026-12-01: one per face) |
| `_mutex_admin_space` | `session.h` @ `_z_mutex_t _mutex_admin_space;` | the admin queryable | `wz-capi-pico/src/admin_space.rs` @ `running: Mutex<Option<Running>>,` (kept) |
| `_mutex_last_timestamp` | `session.h` @ `_z_mutex_t _mutex_last_timestamp;` | the last stamp | `wz-capi-pico/src/last_timestamp.rs` @ `struct LastTimestamp(Lock<u64>);` (kept) |
| the background executor's `_mutex` and `_condvar` | `src/runtime/background_executor.c` @ `_z_mutex_t _mutex;` | the read and lease tasks, run with it held (`_z_executor_spin(&be->_executor)` inside it), a caller suspending them by a count and the lock | the reader's seat as a field of the session monitor (4.2) |
| the channels' locks (`fifo_mt`, `ring_mt`) | `src/collections/fifo_mt.c` @ `_z_condvar_wait(&f->_cv_not_empty, &f->_mutex)` | a program's channel | `wz-capi-pico/src/handlers.rs` (kept: the program's object) |
| an undeclare's sync group | `src/collections/sync_group.c` @ `_z_condvar_wait(&state->counter_condvar, &state->counter_mutex)` | calls in flight on a row | lane D1's D1.6 (not D6) |
| a cancellation token's lock | `include/zenoh-pico/session/cancellation.h` @ `_z_mutex_t _mutex;` | the token's handlers | `wz-capi-port/src/cancellation.rs` @ `inner: Mutex<Inner>,` (kept: the program's object) |

Two facts of this table set the design. zenoh-pico has no lock of a value's own: every value of a
transport is under the session's lock, the peer lock or the transmit lock. And it has no fairness
layer: a session's waiters are pthread's.

## 3. wz's locks today

wz's lock is `wz-host-sync`'s `RawLock` (`crates/wz-host-sync/src/lib.rs` @ `pub struct RawLock {`), a
three-state futex word (Drepper, "Futexes Are Tricky", 2011), and its `RawCondvar` (`@ pub struct RawCondvar {`, the same file),
one word of epoch and waiter bit, both const and movable. The decision not to replace them with
`pthread_mutex_t` stands (`docs/design/edge-parity.md` @ `The host's lock is not moved onto`):
a lock and a condition are one movable word of their owner's, which statics and no-heap places
need. D6 keeps that word and deletes what has grown around it:

| layer | where | what it adds over zenoh-pico |
|---|---|---|
| a fairness layer over the session's lock | `crates/wz-capi-coop/src/engine.rs` @ `struct SessionTurns {`, `struct InTurns<S> {`, `fn take_in_turn(&self)` | two atomic counters, a `Mutex<u32>`, a `Condvar` and a timed look every `TURN_LOOK_MS` (10 ms), so the read task cannot take the session's lock again ahead of a program's call |
| a lock of each value of a link | `crates/wz-runtime-coop/src/sync.rs` (`ManyThreads`, chosen by `crates/wz-capi-coop/src/form.rs` @ `type SessionLock = wz_runtime_coop::sync::ManyThreads;` under `wz_value_locks`) | `HostMutex<T>` per value (`crates/wz-runtime-coop/src/cs.rs` @ `pub struct HostMutex<T> {`), its out-of-line hold, and the process's reentrant section (`process_section`, `ReentrantRawLock`) through `host-lock-sys` |
| atomic cells of those values | `crates/wz-session-core/src/runtime_cell.rs` (`FlagCell`, `WordCell`, `CountCell` for atomics), `portable_atomic` | read-modify-writes on values a lock already keeps to one thread |
| a second lock type for one thread | `crates/wz-capi-coop/src/form/one_thread_lock.rs` @ `pub(crate) struct OneThreadLock<T> {` | a flag beside `wz-host-sync`'s own one-thread form of `RawLock` (`one-thread`, edge-parity Y3) |
| a lock of the reader's seat | U1's `ReaderSeat` (orw-s3-1130): a `Mutex<bool>`, a `Condvar` and a bound | a lock that guards one bit the session's lock could hold |
| side tables of the session with locks of their own | `engine.rs` @ `handed: Mutex<HandedTable>,`, `reader: Mutex<Option<ReadTask>>,`, `handed: Mutex<u64>,` with `back: os::Condvar,`, `rooms: Mutex<RoomTable>,`; `crates/wz-ext-pubsub/src/advanced_cache/memory.rs` @ `table: Mutex<Option<CacheTable>>,`; `crates/wz-session-core/src/held_tick.rs` @ `state: Mutex<HeldState<J>>,`; `crates/wz-session-core/src/ext_listeners.rs` @ `book: Mutex<Book>,`; `crates/wz-capi-coop/src/engine/told.rs` @ `gathering: Mutex<RowGathering>,`; `crates/wz-capi-port/src/face_record.rs` @ `state: Mutex<Record>,` | a take and a release each, and a condition each where a call waits |

By owner, the system job's lock rows [measured]:

| owner | A: bytes (bodies) | B: bytes (bodies) | what the lines are |
|---|---:|---:|---|
| `wz_host_sync` | 8,270 (82) | 1,757 (48) | at A the take and release inlined at each site; at B their called bodies, `lock_contended` 109, `wait_until` 122, the thread start 234 |
| `wz_host_sync::in_place` | 3,680 (99) | 4,521 (110) | the typed guard's lines at each site: `deliver`'s closure 216, `pump` 191, `drive_link` 148, `take_in_turn` 75, `wait_for_let_go` 77, ... |
| `wz_runtime_coop::cs` | 1,900 (41) | 1,851 (40) | `HostMutex`'s hold of a link's values: `read_control_in_place` 307, `drive_link` 200, `send_init_ack_with_cookie` 115, `write_lent` 85, ... |
| `wz_session_core::runtime_cell` | 2,028 (92) | 1,922 (90) | the atomic cells' operations |
| `portable_atomic` (both rows) | 1,386 | 1,336 | the atomics under the cells and counts |
| `wz_session_core::plane_lock` | 137 | 146 | `Queued`'s pending flag, left as it is |
| `core::sync`, `alloc::sync` | 337 | 114 | `Arc`'s count (D8's) |
| **lock rows** | **17,738** | **11,647** | |

The rest of the job is not a lock's: the allocator's glue (`wz_capi_pico::os::no_std_host` 4,085 /
3,269, edge-parity Y1 and D8), the host's waits and thread (`wz_host_sync::unix` 971 / 931), the C
API's platform doors at parity with `system.c` (`os::unix` 887, `platform` 470, `sync` 321) and
the clock (`time`, `wz_runtime_posix`, `timer`, about 900).

The client case (one thread, A) [measured]: `no_std_host` 1,200, `wz_host_sync` 795, `os::unix` 545,
`runtime_cell` 524, `platform` 470, `portable_atomic` 387, `in_place` 324, `unix` 265, `time` 217,
`wz_runtime_posix` 207; `OneThreadLock`'s lines are charged to `wz_capi_coop::form`, outside the job.

## 4. The structure

Sources:

1. **The monitor** (Hoare, "Monitors", CACM 1974; Lampson and Redell, "Experience with Processes and
   Monitors in Mesa", CACM 1980). One lock keeps the session's state; a thread that must wait for a
   state waits on a condition of that lock, which lets the lock go while it waits and takes it again
   before it returns (Mesa semantics: the waiter tests its predicate again). Inside the lock a thread
   only tries; it never blocks on another lock or on I/O (U1's discipline, `docs/design/u1-one-session-core.md` 3.8 (b)).
2. **The raw lock and the typed shell** (Rust's `lock_api`: `RawMutex` beside `Mutex<R, T>`; the
   standard library's `sys::sync` futex mutex). One non-generic body takes and releases a word;
   a thin generic shell types the value and its guard.
3. **Hand-off on a contended release** (the fair unlock of `parking_lot`'s `RawMutex::unlock_fair`;
   Linux's futex queue wakes its waiters in order within a priority). A release that finds waiters
   gives the lock to one of them instead of freeing it, so the releaser cannot take it back ahead
   of them. That is the whole of the session's fairness; no layer sits over the lock.
4. **One holder per value; the lock set** (Savage, Burrows, Nelson, Sobalvarro, Anderson, "Eraser",
   TOCS 1997; data-oriented ownership as in lane D1's `docs/design/receive-one-reader.md` 3, item 3).
   Each value of a link is kept by exactly one of the three holders the engine already has: the
   session's lock, the face's send lock, the reader's seat. A value two holders write is written
   holding both, in the rank order, and read under either. No value carries a lock or an atomic of
   its own.

### 4.1 One raw lock and one condition

One raw lock trait, `wz_host_sync::RawMutex` in `lock_api`'s shape (`lock`, `try_lock`, `unlock`,
`const INIT`), has two bodies: `RawLock`, a futex word on unix and the address wait on Windows, and
`Flag`, the lock of a build of one thread (Y3). `HostLock` names the body a build takes: `RawLock` on
a host, `Flag` with `one-thread` or on a target with no host. `RawLock`'s word gains the hand-off: bit 0 held, bit 1 handed,
bit 2 awaited (set only beside handed), the bits above a count of the threads asleep on it; and the
lock gains a second word, `taken`, the count of handed words taken while a thread awaited them.

- Take, in line: a compare-exchange of 0 to held. Out of line (`lock_contended`): a bounded spin on
  that exchange, then take a free word, or count itself in a held one and sleep on the word; on
  each wake, take a handed word (clear handed and awaited, count itself out), else sleep again.
- A thread that finds the word handed neither takes it nor counts itself in: it reads `taken`,
  marks the word awaited and sleeps on `taken`; the take of a marked word moves `taken` and wakes
  every thread on it, which then read the word again. A thread counted into a handed word slept on
  a value that came back once the hand-over was taken and the lock handed again, after a release
  whose one wake found it not yet asleep, and every thread could end asleep with the lock handed to
  none (Miri's held-by-threads run found it); one asleep on the word uncounted could take the wake
  the release meant for a counted sleeper. The mark's exchange is what orders the read of `taken`
  before the take that moves it.
- Release, in line: a compare-exchange of held to 0. Out of line, when that fails because the count
  is not zero: set handed and wake one sleeper. A handed word is taken only by a thread that returns
  from a sleep, so a thread that has just released, or one still spinning, cannot take it.
- Invariant: a count above zero means the word is held or handed, so a release never strands a
  handed word with no sleeper to take it; a counted thread sleeps only on a held value, and an
  awaiting one only on `taken`. A try takes only a free word.
- `RawCondvar` is unchanged: its wait releases through the same release, so a woken waiter's
  re-take is fair too.

The uncontended take and release are the same instructions as today's. The one typed shell is
`wz_host_sync::in_place::Mutex<T, R: RawMutex = HostLock>`; `Condvar` waits over `HostLock`.

- `Flag` behaves as `OneThreadLock` does today: a take is a load and a store in one out-of-line
  body (a call at each site, as a host lock's take is), a take on the
  thread that holds it fails a debug build at once (and in a release build waits on itself, as a
  host lock's does), a debug build takes it with an exchange so a second thread that enters beside
  the first fails, and a release build calls nothing.
- `wz-host-sync` builds on a target with no host from `core` alone: the trait, `Flag` and
  `in_place::Mutex` with its guards. `std`, `alloc` and the host's calls stay under
  `cfg(any(unix, windows))`. Its features and their defaults are unchanged.
- `OneThreadLock` goes: the coop library's `OneThread` form is `in_place::Mutex<T, Flag>`, so the
  form takes the flag in every build, an image's included, without the `one-thread` feature (which
  still makes `HostLock` the flag for `wz-capi-pico`'s `single-thread`). `wz-capi-coop` depends on
  `wz-host-sync` in every build.

#### 4.1.1 The kernel's mutex as the third body (D6.5, after D6.5a)

The multi-threaded Zephyr image's lock is the kernel's mutex, reached through `wz_platform::os`'s
own typed form (`use kernel as system;`), not through `RawMutex`. This step makes it a third body
of the trait, `KernelLock`, so that `in_place::Mutex<T, KernelLock>` is the image's typed lock and
`wz_platform` keeps no lock form of its own.

Read (Zephyr at the CI's `ZEPHYR_REF`, `daad7c59b8e`, the commit of the tree read; zenoh-pico
1.10.2, `vendor/zenoh-pico`):

- A `k_mutex` cannot be made in a `const` context: its wait queue points at itself
  (`include/zephyr/kernel_structs.h` @ `#define Z_WAIT_Q_INIT(wait_q) { SYS_DLIST_STATIC_INIT(&(wait_q)->waitq) }`,
  `include/zephyr/kernel.h` @ `.wait_q = Z_WAIT_Q_INIT(&(obj).wait_q), \`). It is made only where
  it stays (`kernel/mutex.c` @ `z_waitq_init(&mutex->wait_q);`), and moved after it is broken.
- A `k_mutex` raises its holder to the priority of its highest waiter (`kernel/mutex.c` @
  `static bool adjust_owner_prio(struct k_mutex *mutex, int32_t new_prio)`, @
  `new_prio = new_prio_for_inheritance(`): the one standard bound on a priority inversion.
- The preset's lock on Zephyr is the same kernel mutex: zenoh-pico takes a POSIX mutex
  (`include/zenoh-pico/system/platform/zephyr.h` @ `typedef pthread_mutex_t _z_mutex_t;`,
  `src/system/zephyr/system.c` @ `z_result_t _z_mutex_lock(_z_mutex_t *m) { _Z_CHECK_SYS_ERR(pthread_mutex_lock(m)); }`),
  which Zephyr makes of a `k_mutex` of a static pool
  (`subsys/portability/posix/options/mutex.c` @ `static struct k_mutex posix_mutex_pool[CONFIG_MAX_PTHREAD_MUTEX_COUNT];`,
  @ `ret = k_mutex_lock(m, timeout);`).
- The image's functions are a `k_mutex` each (`deploy/zephyr-common/wz_os_zephyr.c` @
  `(void)k_mutex_init(place);`, @ `(void)k_mutex_lock(mutex, K_FOREVER);`).

The structure:

- `RawMutex` gives up `const INIT` to a sub-trait, `ConstRawMutex`: a lock made in a `const`
  context, which may move while no thread holds it. `RawMutex` gains `init_at`, which makes a lock
  no thread holds where it stays. `Flag` and `RawLock` are both. `in_place::Mutex`'s makes by
  value (`new`, `into_inner`, `Default`) take a `ConstRawMutex`; its makes in place (`init_at`,
  `init_lock_at`) take any raw lock and make it through `RawMutex::init_at`.
- `KernelLock` (`wz_platform::os`, the arm of an image) is the place of the image's mutex
  (`wz_os_mutex_*`, a `k_mutex` on Zephyr). It has no make by value outside that module: a
  mutex over it is made in place (`mutex_in`, `mutex_place_in`) or in a `static` at its first
  reach (`StaticMutex`), and is not moved after, the contract `mutex_in` already states. The arm's
  `Mutex<T>` and its guards are `in_place`'s over `KernelLock`; the arm's own `Mutex` goes. The
  condition variable stays the kernel's and waits on the raw lock of the guard it is handed.
- `HostLock` stays the flag on an image. The typed forms' default lock is made by value (a face's
  place, `Mutex::new`), which a kernel's mutex cannot be; and on an image a face's place is reached
  by one holder at a time: the runtime's one task in the `Shared` kind, and the session's lock in
  the threads form, whose kind there is `Confined<UnderCoreLock>`. The flag marks the borrow.
- After D6.5b the threads form of an image is the one-lock form (`Confined<UnderCoreLock>`, no
  round, no face locks): an MCU is mostly one core, so a face's lock of its own buys little there,
  and a `k_mutex` a face is RAM. If face locks are measured to win on an SMP Zephyr, a face's lock
  is a `KernelLock` made in its place (`init_at`), not a word over a shared pool (10).
- `wz-host-sync` builds on a target with no atomic exchange (`thumbv6m`): the flag's debug check
  of a second thread takes the target's exchange where it has one.

Accepted when (read before the code):

| axis | holds when |
|---|---|
| inheritance | the image's session lock is `KernelLock`, whose take is `wz_os_mutex_lock`, a `k_mutex_lock` |
| no move | no `KernelLock` is made by value outside the image's arm of `wz_platform::os`; `in_place::Mutex`'s makes by value need `ConstRawMutex`, which `KernelLock` is not; a mutex made is not moved (`mutex_in`'s contract) |
| image | `cargo check` of `wz-platform` without `std` on `thumbv7em-none-eabi` and `thumbv6m-none-eabi`, and of `wz-capi-pico` with the Zephyr image's features (`deploy/zephyr-capi-pico/rust/Cargo.toml`, `multi-thread` on) on `thumbv7em-none-eabi` |
| size | the release build of that `wz-capi-pico`: the text of the lock's paths at or under its parent's |
| host | the host's types are unchanged (`HostLock` is `RawLock`, or the flag with `one-thread`); every test of `wz-host-sync`, `wz-platform` (both arms, the image's over `image_stand_in`), `wz-runtime-coop` and `wz-capi-coop` in their forms |

### 4.2 The session monitor

`CoreLock` becomes the monitor: the raw lock, one condition, and the state beside them, in the shape
lane PO lays out (`StateCell<Confined<Core>>` beside its lock, po-d5-1202 `861aee8d74`):

```
CoreLock { lock: RawLock, changed: RawCondvar, state: StateCell<Confined<Core>> }
   take          -> lock.lock()              (fair by 4.1's hand-off; no turns)
   wait for P    -> while !P(state) { changed.wait(lock) }     (lets the lock go while it sleeps)
   tell          -> changed.notify_all()     (by the hold that made P true, before its release)
```

- **Fairness.** `SessionTurns`, `InTurns`, `take_in_turn`, `take_in_one_body`'s turn and the
  10 ms look go. The read task that releases the lock with a program's call waiting hands it to that
  call (4.1), which is what the turns bought.
- **Which lock is the monitor's.** `wz_platform::os::monitor`: on a host `in_place::Mutex` over
  `HostLock` and `in_place::Condvar`, with `std` or without, since the host's typed lock
  (`os::Mutex`) is `std`'s on Linux, Android, the BSDs and Windows and a `std` release lets the
  lock go to whichever thread takes it first; on an image the kernel's (`KernelLock`), whose
  release hands the mutex to its highest waiter. Every other lock keeps `os::Mutex`.
- **The reader's seat** is one field of the state, `seated: bool`: a reader sits by taking the
  monitor, finding the field clear and setting it, and lets the monitor go; a read that finds it set
  answers at once (4.2.1); the reader that stands up clears it. The seat's own `Mutex<bool>` and
  `Condvar` go, and with them its rank.
- **Waits on the session's state** become waits on `changed`: a call waiting for a let-go
  (`wait_for_let_go`, `engine.rs` @ `back: os::Condvar,`), a held tick's release
  (`held_tick.rs` @ `let_go: Condvar,`), a listener's place
  (`ext_listeners.rs` @ `vacated: Condvar,`), the read task's stop. Each keeps its predicate;
  what it loses is a lock and a condition of its own.
- **Side tables of the session** (the table in section 3's last row) become fields of the state, under
  the monitor, where every access is from a call that holds or can hold the session's lock; where a
  table is reached by a callback with the lock let go (two-phase delivery, D1 3 item 5), it is read
  in phase one and its result carried, not locked again. Where the state lies in the block is PO's;
  D6 deletes the locks.

### 4.2.1 A second reader in zenoh-pico 1.10.2, and the seat's rule

The preset's contract, read from the source (the coordinator's ruling: build zenoh-pico's behaviour,
drop whichever of U1's bounded wait and D1's answer at once differs from it, and put anything
stronger behind a switch OFF by default):

- **The multi-threaded arm has no second reader.** `zp_read` is declared and defined only without
  threads (`include/zenoh-pico/api/primitives.h` @ `#if Z_FEATURE_MULTI_THREAD == 0 || defined(SPHINX_DOCS)`;
  `src/api/api.c` @ `z_result_t zp_read(const z_loaned_session_t *zs, const zp_read_options_t *options) {`,
  in the `#else` of `#if Z_FEATURE_MULTI_THREAD == 1`). The one reader is the background executor's
  read task, run with the executor's lock held (`src/runtime/background_executor.c` @
  `_z_executor_status_t res = _z_executor_spin(&be->_executor);`); a call that needs the executor
  counts itself in and takes that lock, with no bound (`@ _z_atomic_size_fetch_add(&be->_waiters, 1, _z_memory_order_acq_rel);`),
  and the same call from the executor's own thread answers at once
  (`@ return _Z_ERR_INVALID;  // suspend cannot be called from executor thread`). wz's C ABI already
  follows the arm split (`crates/wz-capi-pico/src/session.rs` @ `#[cfg(not(feature = "multi-thread"))]`
  on `zp_read`).
- **The single-threaded arm has no lock on the read.** The session's lock is nothing
  (`include/zenoh-pico/session/utils.h` @ `static inline void _z_session_mutex_unlock(_z_session_t *zn) { _ZP_UNUSED(zn); }`),
  and `_zp_unicast_read` walks the transport's one buffer with none
  (`src/transport/unicast/read.c` @ `zbuf = _z_zbuf_view(&ztu->_common._zbuf, to_read);`). A second
  thread is outside the arm's contract, and a `zp_read` from inside a callback walks the buffer the
  outer read is walking: zenoh-pico defines no answer for it.

So zenoh-pico differs from both U1 and D1: it has no second reader to answer, in either arm. The
seat's rule in the preset is the one that adds nothing to it:

- The seat is the monitor's `seated` field and nothing else: no condition is waited on for it, no
  bound is kept, and no rank is held.
- A read that finds the seat taken reads nothing and answers at once. In the preset it arises only
  where zenoh-pico's own behaviour is undefined (a `zp_read` from inside a callback, single-threaded)
  or where wz adds a call zenoh-pico does not have (`zext_session_step` beside the read task); the
  answer at once is the cheapest defined answer and waits on nothing, so it cannot deadlock a
  callback on its own reader.
- U1's bounded wait (`most_ms`) is not built in the preset. Reads from several threads that wait
  for or share the reader are D1's `concurrent-reads` switch (OFF in the pico preset), not D6's.

Ranks after D6: the face's send lock, then the session's (U1's order, its seat and read-slot ranks
gone with their locks). The rank check stays a debug assertion.

### 4.3 Values with one holder each

Each value a link's session is lent (`LockKind`'s `Mutex`, `Flag`, `Word`, `Count`,
`LinkCount`, `SharedCount`, `Halves`, `Local`) is `Confined` to one holder, named by its type:

| holder | its values | taken by |
|---|---|---|
| `UnderCoreLock` (exists, `form.rs` @ `unsafe impl ConfinedOwner for UnderCoreLock {}`) | a face's life and row, the timers, the executor's and the drive's tables (`timer.rs`, `executor.rs`, `session_drive.rs`' `Mutex<Cell<..>>` and `Mutex<RefCell<..>>`) | the session monitor |
| `UnderSendPlace` (new) | a link's transmit half: the write buffer, the send sequence numbers, the sent mark | the face's send lock (`FacePlace`, a real `in_place::Mutex` in the threads form, not `K::Mutex`) |
| `UnderSeat` (new) | a link's receive half: the stream framing, the receive sequence numbers, reassembly, the heard mark (D1's receive columns) | the seat (4.2) |

A value two holders write (a link's generation: the session moves it, the next writer reads it) is
written holding the send lock then the session's, and read under either (source 4's lock set). Its cells
are `Cell`s: `runtime_cell`'s atomic impls and the `portable_atomic` they pull leave the C ABI's
image. `ManyThreads`, `HostMutex`, `cs::host_std` and `cs::host_sys`, the `host-lock` and
`host-lock-sys` features, `wz_value_locks` and `WZ_COOP_VALUE_LOCKS` go; the TLS stack's lock
(`wz-tls-mbedtls`'s `host-lock`) becomes an `in_place::Mutex` of its own, as the program's objects'
are. The form of several threads with no value locks that exists only for their absence (`wz_round`)
loses its reason; whether D6 deletes it is question Q1 (section 11).

#### 4.3.1 D6.5a: what each lock keeps today, and the order

Read before D6.5a (file @ needle):

| what | where | held by today, in the threads form with value locks |
|---|---|---|
| each value lent to a link's session: the kernel's (`SessionCore`: facts, ext chains, auth, held answers, declaration cache) and the link's (`LinkState`, `LinkTx`: lease, priority range, shm slots, batch conduits) | `wz-session-core/src/session_actions.rs` @ `pub struct SessionCore<R: SessionRuntime, T: TimeSource> {`, @ `pub struct LinkState<R: SessionRuntime> {`; `transport_tx.rs` @ `conduits: [R::Mutex<BatchTx>; TX_CONDUITS],` | a `HostMutex` each (`wz-runtime-coop/src/sync.rs` @ `pub enum ManyThreads {}`), because three holders reach them: the reader's seat (the pump's step, `wz-capi-coop/src/engine/direct.rs` @ `// Such a read reaches a face's values with no session's lock held`), a face's send place alone (a publish's leg, @ `Alone {`) and the session's lock (dispatch, operations) |
| a link's flags, words and counts (`R::Flag`, `R::Word`, `R::Count`: due times, stamps, the senders' flags) | the same files | atomics, read with no lock; they stay atomics |
| a face's send place | `direct.rs` @ `type DirectLock = SessionLock;` | `FacePlace`'s `K::Mutex`, so a `HostMutex` |
| the runtime's own cells: timers, gates, held gates, the drive's tables, the runtime's start | `timer.rs`, `gates.rs` @ `head: crate::cs::Mutex<RefCell<Option<ChunkPtr<W>>>>,`, `held_gates.rs`, `session_drive.rs`, `runtime_impl.rs` @ `let first = crate::cs::with(|cs| {` | the process's section (`cs::host_std`, `cs::host_sys`) |
| the task table | `executor.rs` @ `crate::cs::with_unless(self.confined.load(Ordering::Relaxed), f)` | the session's lock (`engine.rs` @ `runtime.confine_tasks::<UnderCoreLock>()`), checked at run time |
| the session's entropy source | `session_runtime.rs` @ `type SourceCell<S> = CellRc<crate::cs::HostMutex<S>, crate::link_cells::Atomic>;` | a `HostMutex` |
| the TLS library's lock, a TLS stream's lock | `wz-tls-mbedtls/src/lock.rs` @ `static LIBRARY: HostMutex<()> = HostMutex::new(());`, `stream.rs` @ `lock: wz_runtime_coop::cs::HostMutex<T>,` | `HostMutex` (that crate's `host-lock`) |
| a program's wait on an app link | `app_link.rs` @ `use wait_parked as wait;` | `wz-host-sync`'s lock and condition, chosen by `host-lock` |
| the debug build's marks of held locks | `sync.rs` @ `rank: Option<HoldRank>,` | `std`'s thread-locals, chosen by `host-lock` without `host-lock-sys` |

What the reading changes in 4.3: the kernel's values are reached by all three holders, so no one
of `UnderSendPlace`, `UnderSeat` or `UnderCoreLock` is the holder of a whole half. Which holder
each value has is not in its type (one `R::Mutex` family lends them all), and is not known from
the source without walking every path to some 150 takes. It is measured first, then typed.

The order, each step building in every form and carrying its tests:

| step | change | tests (red when) |
|---|---|---|
| a1 | a face's place over a raw lock its kind names (`LockKind::PlaceLock: RawMutex`, the owner's for `Confined`): `Flag` for an owner of one thread, `HostLock` for the threads form; the place's `LentMark` goes, its work done by the flag's try | the place's tests restated over the flag (`a_try_inside_a_confined_faces_own_lend_finds_it_held`, `a_try_inside_a_confined_faces_hold_finds_it_held_until_it_drops`: red when the try of a held flag is answered); `a_face_place_waits_as_the_lock_its_kind_names` (red when a place's lock is not its kind's); `the_flag_never_waits_for_another_thread` |
| a2 | the lockset check (Eraser's, Savage et al. 1997) of an `OwnerHeld` in a debug build with `std`: each hold of the seat, a read slot, a send place and the session's lock marks the lock's address on its thread (`RankHeld`), each take of a value narrows the value's set of locks to those held at every take since a second thread first took it, and a take that narrows it to none fails; a runtime `std` feature names the thread-locals in place of `host-lock` | `a_value_taken_under_two_locks_with_none_in_common_fails`; `a_value_of_one_thread_needs_no_lock`; `a_value_always_taken_under_one_lock_passes`; `a_value_a_second_thread_takes_with_no_lock_fails`; `a_value_made_with_no_lock_is_kept_by_the_lock_it_is_shared_under`; the round form's suites (`WZ_COOP_VALUE_LOCKS=off`), whose values are `Confined` across threads, run under the check |
| a3 | the threads form's `SessionLock` `Confined<UnderFaceLocks>` (its place the host's lock, its flags, words and counts atomics: `Holders`, chosen by the owner), whose contract is the check's discipline; the capi-coop suites run under the check, and each value it fails is moved under one holder, into an atomic, or, for the one value whose meaning is its own lock, a transmit conduit, behind that lock (`OwnLock`, below); the holder of each value is written in a table here; `ManyThreads` goes | `each_form_lends_a_links_values_under_its_own_lock_kind` restated (red when a form's kind, place lock or `OwnLock` is another); `a_conduit_another_thread_holds_is_not_taken_by_a_try` (red when the threads' `OwnLock` is `OwnerHeld`, whose try always runs: the dropping send would no longer drop behind another send); `one_tasks_value_of_its_own_lock_is_held_as_the_owner_holds_the_rest` (red when one task's `OwnLock` gains a lock or a cell); `a_value_of_its_own_lock_is_no_value_of_the_lockset_check`; `a_transmit_conduit_keeps_a_lock_of_its_own` and the `compile_fail` example of `OwnLocked`; `a_leg_is_written_while_the_reader_reads_the_same_link` (two threads, one link, under the model checker; for Miri, `a_leg_and_the_reader_write_one_conduit` in `held_by_threads_interpreted`) |
| a4 | the runtime's own cells under the engine's lock on a host, chosen at build and not at run time, so a host library links no section; the entropy source under the session's lock; the fuzz targets and the host test binaries take `critical-section`'s `std` section | the cells' tests unchanged; a host library's symbols carry no `_critical_section_1_0_`; `a_section_is_entered_while_another_thread_is_inside_one` (red when a `single-context` section takes the host's); `an_entropy_handle_counted_across_threads_draws_under_the_sessions_lock`; `an_entropy_source_of_threads_has_no_lock_of_its_own` (red when the threads' source keeps a lock of its own) |
| a5 | the TLS locks and the app link's wait over `wz-host-sync` directly, by the host target and not by a feature of the runtime: the TLS library's lock and a stream's an `in_place::Mutex` under the TLS crate's own `host-lock`, which names no feature of the runtime; the app link's wait parked on `wz-host-sync`'s `Mutex` and `Condvar` and its deadline on `monotonic_ns` on a POSIX or Windows target (`any(unix, windows)`), and turned on an image | that crate's lock tests unchanged; the app link's wait tests run on a host build without `host-lock` |
| a6 | `HostMutex`, `cs::host_std`, `cs::host_sys`, `host-lock`, `host-lock-sys`, `wz_value_locks` and the `host-lock` units of `scripts/lib/verify_plan.py` deleted: a section is `critical-section`'s or none (`single-context`); the profile's lock (`sync::Mutex`, the `Shared` kind's and a count across threads' `Local`) and `HeldByThreads` are the host's `in_place::Mutex` by the target (`any(unix, windows)`, whose `wz-host-sync` is a dependency of the target's), as a5's wait is; the threads form's face's locks are read off the target and `wz_round`; the debug marks are kept wherever the runtime has `std` | builds of every form; `a_wait_inside_one_value_does_not_stop_another_value_or_the_section`, `a_held_value_is_tried_without_waiting`, `a_value_is_let_go_when_its_closure_unwinds` (the `Shared` kind on a host, red when its lock is the process's section or a try waits); `the_round_is_kept_by_exactly_the_builds_that_queue_into_it` restated over the target |
| a7 | each value typed by its holder: `R::Mutex` split into three families in `wz-session-core` (the seat's, the send place's, the session lock's) beside the conduit's own lock (`R::OwnLock`, a3), a3's table the input; deferred, not dropped | accepted when every value lent to a link's session names its holder in its type, and the lockset check of a2 never finds an empty set over the capi-coop suites |

The lockset check is a verification device of the debug tests, not the contract: what states that
each value has one holder is a3's table, and, after a7, each value's type. A release build carries
no check.

The marks the check reads live on `std`'s thread-locals. `wz-runtime-coop` has no feature of that
meaning but `host-lock`, which a6 deletes (its features read 2026-12-03: none named `std`,
`threads` or `host-sys`), so a2 adds `std`, and `wz-capi-coop`'s `std` names it.

#### 4.3.2 a3: the holder of each value, measured

Measured on the capi-coop library suites under the check (a debug build with `std`): the default
features (393 tests), `group` (442), `listen` (441), `listen,group` (475), the round form
(`WZ_COOP_VALUE_LOCKS=off`, 394) and the one-thread form (343). `WZ_LOCKSET=report` runs a suite
past the first failure: each value's take is then made one at a time, and each type that fails is
written once, with its stack and the ranks its thread held.

| value | holder in the threads form | what the measurement showed |
|---|---|---|
| a transmit conduit (`BatchTx`: `wz-session-core/src/transport_tx.rs` @ `conduits: [HeldConduit<R>; TX_CONDUITS],`) | the face's send place, inside the check, in every form whose faces have places: a send takes it (after the session's send lock where the faces share one), a close its holder carries out holds it, and the read's own sends take it (`EventSink::sends`); before LC-7 7c-6 step 3b a build with `reader-never-waits` gave it a lock of its own (`tx-conduit-lock`), outside the check | the one value the check failed before a3: the read's own send (`judge_keepalive` -> `flush_open_batch` -> `drain_conduits`, holding the seat and the face's read slot) and a publish's leg (holding the face's send place) reach it with no lock in common, and the two writes were seen at once. Its lock is its meaning: zenoh locks each priority's stage, and a dropping send gives up on a conduit another send holds (`TxConduits::sending`) |
| every other value lent to a link's session (`R::Mutex`: the kernel's and the link's, `OwnerHeld`) | one of: the seat and the face's read slot (the read's own step), the face's send place (a publish's leg), the session's lock (dispatch, operations), the same at every take | no empty set in any suite above |
| a link's flags, words and counts (`R::Flag`, `R::Word`, `R::Count`) | atomics (`HeldByThreads`) | read with no lock, as before |
| a face's send place | the host's lock (`UnderFaceLocks`'s `PlaceLock`) | a1 |

The values that keep a lock of their own are listed in one place, the sealed trait `OwnLocked`
(`wz-session-core/src/link.rs` @ `pub trait OwnLocked: own_locked::Listed + Send + 'static {}`):
no other value takes a lock of its own by naming the family. Where one lock keeps every value
(the one-thread form, the round, the one link a read steps itself) `OwnLock` is the value as the
owner holds the rest (`OwnerHeld`), so those forms pay no byte and no step for it.

The table states that a common lock exists for each value over what the suites reach; it does not
yet name, value by value, which of the three it is. That is a7's work, which types each value by
its holder and so turns this measurement into the compiler's.

#### 4.3.2a The holder of each value, read from the source

The measurement above reached only the suites' features: `transport-stats` was not among them,
and its partition of the registry was found reached with no lock in common by the bridge's
16-feature suite. So each value `R::Mutex` lends in `wz-session-core` is read here from its
takers, not from a run. The paths of the threads form, and the locks each holds:

| path | where | locks held |
|---|---|---|
| the read's step | the pump (`wz-session-core/src/drive.rs`, `engine/direct.rs` @ `// Such a read reaches a face's values with no session's lock held`) | the seat, the face's read slot |
| the life's look | `engine/direct.rs` @ `fn life_turn(` | the seat, the read slot, the session's lock |
| the open, the close | the dial's row, its slot held by the open | the seat, the read slot, the session's lock |
| a publish's leg | `engine.rs` @ `fn send_leg_alone(` (`Held::Alone`) | the face's send place |
| an operation | `engine/direct.rs` @ `fn hold_faces` (`Held::Every`) | the session's lock, the send places it holds |
| the deciding take | `engine.rs` @ `fn put_on_faces` (`Held::Deciding`) | the session's lock |

Every send of a network message (`dispatch_network_message_in`) is made under the face's send
place: a leg, an operation's hold, a replay's leg; neither `drive.rs` nor `direct.rs` sends one
outside them. The read's step writes controls (a keep-alive, a handshake's answer) without it.

| value (`R::Mutex` field) | takers | paths | holder |
|---|---|---|---|
| a transmit conduit (`BatchTx`) | a send; the read's flush | a leg, an operation, the read's step | the face's send place |
| `TransportMetrics` (`transport_tx.rs` @ `metrics:`) | `record_on_link` (a send, `drive.rs` `note_rx_transport_message`, `account_bytes_in_place`); `stats_metrics`, a link's open and close | a leg, the read's step, an operation | a lock of its own |
| `SessionFacts` (`session_actions.rs` @ `facts:`) | the handshake's `admit_*`, `peer_session_zid` in the read's tell of its facts, `negotiated_batch_mtu` in the read's decompression (`drive.rs`); `key_wire_on_link`, `named_by_shared_key` (a leg's `named_on_link`, `shared-key-ids`); `append_own_mapping`, `send_declare_keyexpr`, `send_reply_parts`, `send_response_final` | the read's step, a leg, an operation | a lock of its own |
| a transport's queue shape (`transport_tx.rs` @ `lanes:`) | `settle_tx_limits` where the link is established; `lane_bytes` before a fragment chain | the read's step or the life's look, a leg | a lock of its own |
| `held_answer` | `write_control`'s Init and Open arms, `hold_if_answer`; `replay_held_answer`; `enter_established`, `reset_for_reopen` | the read's step, the life's look, the open | the read slot |
| the four ext chains | the handshake's `stage_*`, `encode_*_with_role`, `write_control`'s Init and Open arms, `advertised_patch` | the read's step, the life's look, the open | the read slot |
| `auth` | `draw_auth_challenges`, `stage_auth_send`, `install_negotiated`, `negotiated_extensions`; `with_auth` (`drive.rs`) | the read's step, the life's look, the open | the read slot |
| `declared_reliability`, `priority_range` | `apply_negotiated_qos_to_link`; `select_link` under `transport-multilink`, which no build of `wz-capi-coop` has | the read's step | the read slot |
| `link_lease` (`link-admission`) | `install_placed_link_admission` at the placement; `decide_admitted`; `link_admission_node` in the read's tell and the look's `read_node` | the open or the look, the read's step | the read slot |
| `transport_deletion_taken` | `peer_deleted_transport`, `check_out_of_band`; the pump's `owes_out_of_band` (`direct.rs`); `reset_for_reopen` | the read's step, the life's look | the read slot |
| `declaration_cache`, `declaration_sync` (`session_actions.rs` @ `declaration_cache:`) | `record_and_send`, `retract_and_send`, `note_interest_sent` (a declaration told to a face, written by whichever thread holds its send place); `send_owed_retractions` (the keep-alives' turn, `drive.rs` `check_keepalive_deadline`); `replay_one`, `replay_turn`; `note_declare_finals_in`; `reset_for_reopen` | a leg, an operation, the keep-alives' turn beside the read, the read's step, the life's look | a lock of its own |
| `node_ids` | `alloc_next_token_id`, `alloc_next_entity_id`, `alloc_next_interest_id` (`share_node_ids` has no caller) | an operation | the session's lock |
| `egress_reply_gate` | `reply_egress_verdict`, `send_declare`, `send_declare_from_parts` (`set_egress_reply_gate` has no caller in the build) | a send | the face's send place |
| `block_first_handoff` | `schedule_block_first` (`install_block_first_handoff` has no caller in the build) | a send | the face's send place |
| `fragment_credit` | `take_fragment_credit` in a chain (the host's budget calls have no caller in the build) | a send | the face's send place |
| `deferred_sends` (`deferral`, `queue`, `order`) | taken only once a deferral is installed (`engaged`, an atomic), which no build of `wz-capi-coop` does | none | none taken |
| `shm_auth` (`session_actions.rs` @ `pub shm_auth:`), `shm_tx` (`transport_tx.rs` @ `pub(crate) shm_tx:`) | the handshake's `shm_*` steps; `shm_admits` and `shm_tx_over` of a send of a buffer of shared memory (a put's or a get's leg, a reply) | the read's step, a leg alone, an operation (`transport-shm`) | a lock of its own |
| `shm_rx` | the handshake's `shm_*` steps, `acknowledge_shm_slice` | the read's step | the read slot |
| `LinkBook` (`link_admission.rs` @ `book:`) | the node's admission | every face's handshake | not a session's value: `LinkRegistry<CoopRuntime<C>>`, the `Shared` kind's lock |
| `deferred_fire`'s `jobs`, `batches`, `state` | the tokio runtime's fire queue | none in `wz-capi-coop` | none taken |

A value whose takers hold no lock in common keeps a lock of its own, listed in `OwnLocked`: the
`SessionFacts`, the queue shape, `TransportMetrics`, the shared-memory handoff and
authenticator of a build with `transport-shm`, and the declarations kept for a reopen and the
interests awaiting their finals of a build with `session-reconnect`. Each other value's takers share
the lock in its last column. Where a build gains a taker (a host that installs a block-first
hand-off, a deferral or a fragment budget, a `wz-capi-coop` with `shm` or
`transport-multilink`), its row is read again before the build lands. a7 makes the last column
the value's type.

#### 4.3.3 a4: who reaches the runtime's cells, measured

Measured on the same capi-coop suites (the default features, `listen,group`, the round form with
`listen,group` and the one-thread form), each section a cell of the runtime takes written once by
its site and by the ranks its thread held (a report device of the measurement, not committed):

| reach | where | what it shows |
|---|---|---|
| the engine's runtime, a session of tasks (the round form) | executor passes and claims, gates, held gates, timers | every take holds the session's lock, or is made by the opening frame before the `Core` is behind its lock or by the engine's drop after it |
| the engine's runtime, a session whose read steps its faces (the threads form) | none past the open | that runtime holds no task and no timer: its read thread reaches no cell of it |
| a test's stand-in peers | their own runtimes | each on one thread (`Rc`), or on the router thread that owns it |
| the session's entropy source | `place_link_session`, `begin_handshake`; the open's `session_zid`; an acceptor's InitAck cookie nonce, drawn inside the link's step (`session_actions.rs` @ `a.draw_cookie_nonce(&mut self.entropy)`) | every draw but two holds the session's lock: the open's, made before the session is behind it, and the cookie nonce, which the threads form draws under the face's read slot alone, kept from any other draw only by the one reader's seat |

So the contract the executor's run-time flag stated for its task table (the removed
`CoopRuntime::confine_tasks`) holds for every cell of the runtime, and a host library states it at
build: `wz-capi-coop`'s `std` and `host-sys` select the runtime's `single-context`, whose sections
take no lock of the process. The feature keeps its one meaning, widened from an image's loop to a
host engine's lock: each runtime's cells are reached by one context at a time. Where the build has
`host-lock` too, the sections still take none; `host-lock` stays for the values the runtime lends
until a6.

The entropy source is held as the lock kind holds the values it lends (`LockKind::hold_entropy`):
one task's `RefCell` (the round, the one-thread and the direct forms, unchanged), and in the
threads form an `OwnerHeld` under the session's lock, whose draws the lockset check reads, in
place of a `HostMutex` of its own. That holds while one reader steps the faces: the cookie
nonce's draw in a link's step holds the read slot and the seat, not the session's lock. Where
reads lead and follow each other (`wz_leaders`, the receive lane's `concurrent-reads`), two
threads step two faces at once, and a source with state of its own takes a lock of its own
(`SessionEntropy::try_drawn_beside`, an `in_place::Mutex`), while one drawn through a shared
reference (`EntropyHolding::SHARED`) takes none; the one-lock form makes every draw, the
link step's among them, under the session's lock, so its source stays the session lock kind's.

#### 4.3.4 D6.5b: the round's deletion and the one-lock form of threads

Read before D6.5b (file @ needle):

- The round is kept exactly where `threads` has no face locks (`crates/wz-capi-coop/build.rs` @
  `let round = threads && !face_locks;`): an image (no host lock, or no 64-bit atomics, as
  `thumbv7em` has none) and a host built with `WZ_COOP_VALUE_LOCKS=off`. The Zephyr image of
  `wz-capi-pico` with `multi-thread` is such a build, and takes faces past the dial role's in no
  build (`deploy/zephyr-capi-pico/rust/Cargo.toml`: no `peer`, no `group`).
- The direct read steps a link's pump with no lock of the session's (`engine/direct.rs` @
  `/// Step the pump with nothing of the session held`), and a send of the dial role's face holds
  the face's place before the session's lock (`engine/direct.rs` @ `fn hold_dial(`). Both are
  sound only where the place and the read slot are locks of their own: under one lock the place is
  a flag (`UnderCoreLock::PlaceLock`), whose take by a second thread fails a debug build
  (`a_take_on_a_second_thread_while_held_fails_a_debug_build`).
- A group's step in the threads form already has the one-lock shape: it holds the session's lock and
  lets it go only while a record it read is handed out (`engine/direct.rs` @
  `// A group's session is of one thread's types`, `DirectSink::let_go`, `DirectSink::hold_again`).
- zenoh-pico's multi-threaded arm reads with its executor's lock held, and a call that needs the
  executor waits for that lock (4.2.1).

The forms after D6.5b, as `build.rs` states them:

| form | builds | a link's values (`SessionLock`) | a send's place | the read's step of a link |
|---|---|---|---|---|
| one thread | no `threads` | `Confined<UnderCoreLock>`, one task's | with `listen` or `group` and no `face-send-places`, the session's lock for every face (`wz_one_send_place`); else each face's place (`wz_face_places`), or the dial role's alone | nothing of the session held: no other thread |
| face locks | `threads` on a POSIX or Windows target with 8- and 64-bit atomics | `Confined<UnderFaceLocks>` | each face's place, the host's lock (`wz_face_places`); an operation's sends planned under the session's lock and written after it (`wz_plans`) | the read slot held, the session's lock not |
| one lock (new, `wz_one_lock`) | `threads` anywhere else: an image, or a host with `WZ_COOP_VALUE_LOCKS=off` | `Confined<UnderCoreLock>` | the session's lock for every face, the dial role's included: an operation runs under that lock, and each send lends its face's link by a try of the face's place (the flag), which no other thread holds while this one holds the session: every take of a place, the read's too, is made with the key a hold of that lock hands out (`engine/direct/row_site.rs` @ `struct PlaceKey`) | the session's lock held for the step and the life's look, let go of only while a record is handed out (`DirectSink`, as a group's step) and while the read waits for input |

So the one-lock form is the one-thread form's sends and the threads form's read task, each step of a
link made under the session's lock, as zenoh-pico's read task reads under its executor's lock. No
plan, no face's lock and no round. Face locks on an image stay what 4.1.1 says: a `KernelLock` each,
made in place, if they are measured to win on an SMP image.

What goes:

- the cfg `wz_round` and every item only it keeps: `crate::round` (`RoundGate`, the round's room),
  `admission_gate`, `calls`' round half, the links as tasks of one set (`run_tasks`, `poll_links`,
  `poll_face`, `give_face`, `carry_out`, `RoundIo`, `start_wire`, `open_wire`, `dial_endpoint`,
  `begin_handshake`, `move_links`, `links_settle`, `accept_links`' round arm), the round's
  dispatch (`FaceDispatch`, `Gated`, `LinkGates`, the handed queue and its tables in `arena.rs`),
  the round's group arm (`poll_groups`, `batch_groups`, `join_group`, `first_group_step`, the
  group's `RoundReceive` and `SessionPace`), the round's column (`RoundStaged`, `TiedShown`), the
  round's arms of `decl_watch`, `registry` and `seat`, and the tests that read only the round
  (`tests::round`, `tests::runtime_tables` and the round's cases in `arena`, `column`,
  `congestion`, `direct_receive`, `group`, `admission_heap`, `decl_watch`, `query`).
- What the direct form uses stays, the group's `GroupHold` and `AwaitedGroup` among it: those are
  U1's S2, which is built once, over the direct form alone.
- Each `not(wz_round)` that reads "the direct form" is dropped; each that reads "the face locks" (the
  threads form's `LinkCount`, `UnderFaceLocks`, the build script's `wz_face_places` and `wz_plans`)
  becomes `not(wz_one_lock)`. The receive lane's `wz_leaders` (`concurrent-reads`, set where the
  build keeps no round) is such a cfg: it is set where the build is not of the one-lock form, whose
  steps of the faces each hold the session's lock and so wait for one another as one reader's do.

`WZ_COOP_VALUE_LOCKS=off` stays, with its meaning narrowed to the one-lock form on a host: it is the
one host build of the form an image is built in, and its suites run there under the lockset check (a2),
which is what shows every value a link is lent is taken under the session's lock in that form. Q1
had it deleted with the round; it is kept for that leg alone.

The legs that change (the main session's files):

| file @ row | today | after D6.5b |
|---|---|---|
| `scripts/lib/nondefault-tests-gate.sh` @ `"wz-capi-coop\|hook\|@env:WZ_COOP_VALUE_LOCKS=off,app-transport,group,listen,liveliness,local-subscriber,query,queryable\|tests::round::"` | the round's tests before a push | the one-lock form's tests (`tests::one_lock::`) |
| the same file @ `"wz-capi-coop\|lane\|@env:WZ_COOP_VALUE_LOCKS=off,app-transport,group,listen,liveliness,local-subscriber,query,queryable\|"` | the whole suite in the round's form | the whole suite in the one-lock form; its comment loses the round |
| the same file @ `"wz-capi-coop\|lane\|@env:WZ_COOP_VALUE_LOCKS=off,listen,tables-on-use\|tests::arena::"` | the tables on use in the round's form | the same tables in the one-lock form (the held publishes' table is the round's and goes) |
| the same file, the comment above `tests::group::watched::each_members_departure_is_told_once` | names the round's copy of a test | loses the round |
| `scripts/lib/verify_plan.py` @ `Unit("lane-arena-round"` | the arena's tests under Miri in the round's form | renamed `lane-arena-one-lock`, same filter and environment |
| `scripts/lib/c1bnl_leg_weights.tsv` @ `wz-capi-coop:tests::round:::d4d9e385` | the round's tests' weight | goes; `tests::one_lock::` is measured anew |

Accepted when (read before the code):

| axis | holds when |
|---|---|
| no round | `rg 'wz_round' crates` finds nothing; `crates/wz-capi-coop/src/round.rs` and `admission_gate.rs` are gone; `crates/wz-session-core/src/round.rs` keeps the query plane's calls (`RoundCalls`, `PlaneCalls`), the declaration watch's event and `RowReleases` alone, and `rg -w 'RoundCall|SampleCall|TokenCall|ReplyCall' crates`, `rg release_drained crates` and `rg 'fn drained\(&self\) -> bool' crates` find nothing: `rg -w 'struct Round' crates/wz-session-core/src`, `rg 'struct RoundRows' crates/wz-session-core/src` and `rg 'unsafe fn arrive' crates/wz-session-core/src/query_plane.rs` find nothing |
| forms | `cargo check` of `wz-capi-coop` in each form: the defaults; `threads`; `threads` with `WZ_COOP_VALUE_LOCKS=off`; `threads,listen,group` with `WZ_COOP_VALUE_LOCKS=off`; and `wz-capi-pico` with the Zephyr image's features, `multi-thread` on and off, on `thumbv7em-none-eabi` |
| one lock | `each_form_lends_a_links_values_under_its_own_lock_kind` restated: the threads form with `WZ_COOP_VALUE_LOCKS=off` is `Confined<UnderCoreLock>`, its place the flag, its `LinkCount` one task's (red, at build, when the one-lock form names the face locks); `a_links_step_in_the_one_lock_form_waits_for_the_session`: with the session's lock held by the test, the read task takes no unit of the link's input that arrived (`Takes::pump_reads` unchanged), and takes it once the lock is let go of (red when the step is made without the session's lock); `a_callback_in_the_one_lock_form_finds_the_session_free`: a subscriber's callback, called on the read task, puts on its own session and the put is sent (red when the callback is called with the lock held: the put never returns) |
| behaviour | every suite of `wz-capi-coop` in the defaults, `threads` and the one-lock form, with the legs above; in the one-lock form under the lockset check of a debug build with `std`, with no value found with no lock in common |
| size | the Zephyr image of `wz-capi-pico` with `multi-thread` (release, `thumbv7em-none-eabi`): its text at or under its parent's (the round's tables and tasks go) |

### 4.4 Locks that stay

| lock | why | zenoh-pico's |
|---|---|---|
| the session monitor | the session's state | `_mutex_inner`, `_mutex_transport`, `_mutex_peer` |
| a face's send lock, one per face | the owner's ruling of 2026-12-01: no send behind another face's congestion | `_mutex_tx` |
| a program's object: a channel, a cancellation token, a kept query, a replay cache | the object outlives the session's call and is the program's | `fifo_mt`, `ring_mt`, the token's |
| a process's static: the scout window, the process pool, the callback threads | the process's, not a session's | the C library's own |
| the last stamp, the admin space | as zenoh-pico keeps them apart from the session's lock | `_mutex_last_timestamp`, `_mutex_admin_space` |

Each of them is `in_place::Mutex` over `RawLock`, and `in_place::Condvar` where a call waits.

## 5. What D6 deletes

| body or item | where | A bytes [measured] | B bytes [measured] | after D6 |
|---|---|---:|---:|---|
| `HostMutex`'s holds (`cs` owner) | `wz-runtime-coop/src/cs.rs` | 1,900 | 1,851 | 0 |
| the atomic cells (`runtime_cell` owner) | `wz-session-core/src/runtime_cell.rs` | 2,028 | 1,922 | the `Cell` impls' loads and stores, about 300 [estimate] |
| `portable_atomic` | (dependency) | 1,386 | 1,336 | about 250 [estimate]: `Arc`'s and the program objects' |
| `ReentrantRawLock`, `process_section` | `wz-host-sync/src/lib.rs` | inside `wz_host_sync` | inside `wz_host_sync` 1,757 | `wz_host_sync` about 1,100 [estimate], the hand-off adding about 100 |
| `SessionTurns`, `InTurns`, `take_in_turn` | `wz-capi-coop/src/engine.rs` | inside `in_place` and `wz_capi_coop::engine` | `take_in_turn` 75 in `in_place` | 0 |
| `OneThreadLock` | `wz-capi-coop/src/form/one_thread_lock.rs` | outside the job (client) | | 0: the form is `in_place::Mutex<T, Flag>` |
| the seat's lock (after U1) | U1's `ReaderSeat` | not on main | not on main | a field |
| the side tables' locks and conditions | section 3's last row | inside `in_place` | inside `in_place` 4,521 | `in_place` about 1,500 [estimate] |

## 6. Targets

The system job, api [estimate]:

| row | A | B | after D6 on B | with Y1 too |
|---|---:|---:|---:|---:|
| lock rows (section 3) | 17,738 | 11,647 | about 3,300 | about 3,300 |
| allocator's glue | 4,085 | 3,269 | 3,269 | about 400 (Y1) |
| waits, platform doors, clock | about 3,800 | about 3,660 | about 3,660 | about 3,660 |
| **system job** | **25,630** | **18,574** | **about 10,200** | **about 7,400** |

The brief's figure, about 5 KB, is edge-parity 7.4's "system and lock" (4,050 / 6,320) and needs, beside
D6, Y1 (the allocator), D1.5 (the read's holds: the sites `in_place` still counts) and TD4 (the
doors' sites). D6 is accepted on its own rows (section 7), not on that figure. The api's total moves by
about the same as its job, less the calls D7 already made.

The client [estimate]: `runtime_cell` and `portable_atomic` (911 at A) to about 200, `OneThreadLock`'s
lines (outside the job) to 0, the job to about 4,500 from 5,202.

Receive Ir: fewer read-modify-writes a message (each lent value's `HostMutex` hold and each atomic
cell become plain accesses under a lock the reader already holds), the same takes. Expected down;
no figure is claimed before it is read.

## 7. Acceptance criteria

Read by the coordinator on the finished replacement, against its parent:

| axis | holds when |
|---|---|
| api size | the system job's lock rows (section 3's list of owners) at or under 3,300; the job at or under 10,200 on a base with D7; on a base without D7, the rows `cs`, `runtime_cell` and `portable_atomic` together at or under 550 and the job at least 4,500 under its parent; the case's total at least 6,000 under its parent on a base with D7 |
| client size | the job at or under its parent less 500; the case's total at or under its parent |
| receive Ir | `scripts/pico-compare.sh subprofile 8` and `subprofile 4000`, over TCP and with `PICO_CMP_TRANSPORT=multicast`: each net figure a message at or under its parent's in the same run |
| no old path | `nm -S -C` of both cases has no symbol matching `SessionTurns|InTurns|take_in_turn|ManyThreads|HostMutex|cs::host_(std|sys)|ReentrantRawLock|process_section|OneThreadLock|ReaderSeat`; the sources have no `host-lock-sys`, `host-lock`, `wz_value_locks` or `wz_round`; `WZ_COOP_VALUE_LOCKS` names the one-lock form's host leg alone (4.3.4) |
| behaviour | every test of the crates D6 touches, in every form; the tests of section 8, each red when the line it names is changed |

## 8. Steps

Each step is one commit or a short series, builds in every form (`threads` and not, `std` and
`host-sys`, `one-thread`), deletes what it replaces in the same series, and adds the tests named.

| step | change | deletes | tests (red when) |
|---|---|---|---|
| D6.1 | the hand-off in `RawLock` (4.1) | nothing yet | `a_contended_release_hands_the_lock_to_its_sleeper`: a holder, a sleeper counted on the word, the release, the releaser's try refused until the sleeper has taken it (red when the out-of-line release frees the word); `an_uncontended_release_frees_the_word`: a try after a release with no sleeper takes it (red when the release hands off with a zero count); `a_holder_that_takes_again_at_once_waits_behind_its_sleeper`: a holder releases and takes again at once with a sleeper counted, and the sleeper holds the lock first (red when the release frees the word); `a_sleeper_counts_itself_on_the_lock_and_its_release_wakes_it` restating the contended test on the count; `a_thread_that_finds_the_lock_handed_awaits_its_take_uncounted`: a word handed to a sleeper, a thread that comes marks it awaited without counting itself, and the take wakes it (red when a thread counts itself into a handed word); `a_take_of_a_handed_word_nobody_awaits_wakes_nobody`; Miri on the module and `held-by-threads` |
| D6.2 | the session monitor: `CoreLock` over `RawLock` and `RawCondvar`, after PO's state cell | `SessionTurns`, `InTurns`, `take_in_turn`, `TURN_LOOK_MS` | `a_take_as_one_call_waits_its_turn_as_a_take_in_line_does` restated: a program's call waiting while the read task releases and takes again in a loop is handed the lock at the next release (red when 4.1's release frees the word); `a_wait_on_the_session_lets_the_lock_go`: a waiter on `changed` and a second thread that takes the monitor meanwhile (red when the wait keeps the lock) |
| D6.3 | the seat and the session's waits on the monitor (4.2, 4.2.1), after U1 lands its seat | the seat's `Mutex<bool>`, `Condvar` and bound (`most_ms`); the waits' own locks and conditions (`back`, `let_go`, `vacated`, the read task's stop) | `a_read_beside_the_seated_reader_answers_at_once`: the read task seated, a second read returns without reading and without waiting (red when the read waits on the monitor for the seat); `a_let_go_is_told_to_a_waiting_call` (red when the hold that lets go does not tell `changed`) |
| D6.4 | the side tables under the monitor (4.2), with PO's placement | their locks | the tables' existing tests, unchanged |
| D6.5 | values with one holder (4.3): `UnderSendPlace`, `UnderSeat`, `FacePlace` over `in_place::Mutex`, `Cell` cells | `ManyThreads`, `HostMutex`, `cs::host_*`, `host-lock`, `host-lock-sys`, `wz_value_locks`, `WZ_COOP_VALUE_LOCKS`, the `host-lock` units of `scripts/lib/verify_plan.py` | `each_form_lends_a_links_values_under_its_own_lock_kind` restated: every form's `SessionLock` is `Confined` (red, at build, by `ManyThreads`); `a_leg_is_written_while_the_reader_reads_the_same_link` under Miri, two threads, one link: no race (red when a transmit value is placed under the seat) |
| D6.5b | the round's deletion and the one-lock form of threads (4.3.4) | `wz_round` and every item it keeps alone, `tests::round`, the round's legs (4.3.4's table) | 4.3.4's acceptance: `each_form_lends_a_links_values_under_its_own_lock_kind` restated over the one-lock form; `a_links_step_in_the_one_lock_form_waits_for_the_session`; `a_callback_in_the_one_lock_form_finds_the_session_free`; the one-lock form's suites under the lockset check |
| D6.6 | one raw lock trait and one typed shell (4.1): `RawMutex`, `Flag`, `HostLock`, `in_place::Mutex<T, R>`; `wz-host-sync` on a target with no host; the coop `OneThread` form over `Flag` | `OneThreadLock` and its module; `RawLock`'s one-thread branches | `OneThreadLock`'s tests moved onto `in_place::Mutex<T, Flag>` in `wz-host-sync/src/raw.rs` (`a_take_while_held_fails_a_debug_build`: red when a take does not look at the flag first; `a_take_on_a_second_thread_while_held_fails_a_debug_build`: red when the take waits instead; `a_lock_over_the_flag_made_in_place_holds_its_value_until_the_guard_drops`); `the_hosts_lock_of_a_build_of_one_thread_is_the_flag` (red, at build, when `HostLock` is the word) |

Order: D6.1, D6.2, D6.6, D6.5, then D6.3 and D6.4 as U1 and PO land. Each step is read by the
coordinator before the next is reported.

Miri units for `scripts/lib/verify_plan.py` (D6.1 and D6.5 add them):

```
Unit("raw-lock", "wz-host-sync", "args", (), lanes=MIRI, filters=(<the hand-off tests by name>)),
Unit("one-holder", "wz-capi-coop", "args", ("--features", "threads"), lanes=MIRI, filters=("tests::lane::",)),
```

D6.5 (after U1) deletes `lane-arena-round` and gives `lane-arena` the threads form it covered:

```
Unit("lane-arena", "wz-capi-coop", "args", (), lanes=MIRI, filters=("tests::lane::", "tests::arena::")),
Unit("lane-arena", "wz-capi-coop", "args", ("--features", "threads"), lanes=MIRI, filters=("tests::arena::",)),
```

## 9. Boundaries with other lanes

| lane | owns | D6's side |
|---|---|---|
| D7 (codec-size-1201) | the take and release in one body; the session's lock in one body | D6 lands after it and keeps its bodies; the hand-off goes into D7's out-of-line release |
| U1 (orw-s3-1130) | the seat, plans and legs, K3b (the faces' atomics), the coop round form | D6.3 turns the seat into a field after U1 lands; D6 does not move plans or legs |
| D1 (receive-one-reader) | the reader's columns, `FaceDue`, the read slots, `Deliveries`' queues, the undeclare's join (D1.6) | D6.5's `UnderSeat` is D1's receive columns typed; D6 touches no read path body |
| PO (po-d5-1202) | where the session's state and side tables lie (`StateCell`) | D6.2 and D6.4 build on PO's cell and delete the locks |
| D4, D9 | the declarations' replay and the entity relation, under the session's lock | unchanged; their holds are the monitor's |
| D8 (d8-panic-sites) | `NodeClock` and `FdWake` in the session block, `Arc`'s releases | the reader's wake stays `FdWake`; `alloc::sync` and `Arc`'s atomics are D8's |
| Y1 | the allocator's glue | not D6 |
| TD4 | the doors' takes as calls | the doors' sites keep their counts; D6 changes what they take |
| mem-provider-1203 | the session arena's memory | none |

## 10. Rejected

- **`pthread_mutex_t` as the lock** (zenoh-pico's form): not const, not movable, 40 bytes, a call
  through the PLT a take; edge-parity 7.4 ruled it out.
- **A fairness layer over the lock** (today's turns): a second lock and condition and a timed look
  to give what the lock's release gives by handing off.
- **Eventual fairness** (`parking_lot`'s hand-off only after a waiter has waited 0.5 ms): a clock read
  on the contended path for a gain the session's lock does not need; the hand-off is taken on every
  contended release.
- **One lock for the whole session including the sends**: the owner's ruling of 2026-12-01.
- **`RawLock`'s word over the kernel** (a static pool of `k_mutex` and `k_condvar` pairs chosen by
  the word's address, as `wz-host-sync`'s POSIX hosts without a futex sleep): `const` and movable,
  but no priority inheritance, and locks with nothing in common wait on each other's kernel object.
  No measured gain is set against the real-time bound it gives up (coordinator, 2026-12-03).

## 11. The coordinator's rulings (2026-12-03)

- Q1: D6.5 deletes `wz_round`, `WZ_COOP_VALUE_LOCKS` and the `lane-arena-round` unit, after U1
  lands, with `lane-arena` covering its tests (section 8).
- Q2: the seat follows zenoh-pico's behaviour, read in 4.2.1, which differs from both U1 and D1;
  the preset answers at once and waits on nothing.
- D6.6: option (b), one `RawMutex` trait with `in_place::Mutex<T, R>` its only typed shell; `Flag`
  behaves as `OneThreadLock`; `wz-host-sync` with no host is `core` only; feature names and defaults
  unchanged; the Zephyr kernel mutex as a third body is the next step (4.1.1), not this one.
- The kernel's mutex (4.1.1): the third body of `RawMutex` made in place (`KernelLock`), with
  priority inheritance; `HostLock` stays the flag on an image; after D6.5b an image's threads form
  is the one-lock form, and face locks on an SMP image are a `KernelLock` each, made in place.
- D6.3 before D6.2: the seat's mark is a field of the session's state under its lock now
  (`EngineHalf::seat`), a read answers at once, and the two readers that must read (the open, the
  read task) wait on a condition paired with today's session lock (`InTurns::changed`); the stop
  tells the task's wait. D6.2 later changes the lock's body under it. The seat's Miri units
  (`seat::`) read the overlap of a stand-up and a wait.
- D6.5 in three steps: values with one holder (D6.5a), the Zephyr kernel mutex as the third body of
  `RawMutex` and the image's `HostLock`, then the round's deletion (D6.5b). D6.4 waits for PO.
- D6.5b before U1's S2: the round is a form decided to go, so its group arm goes with it and S2 is
  built once, over the direct form; what the direct form uses (`GroupHold`, `AwaitedGroup`) stays
  for S2. The legs 4.3.4 names are the main session's to change.

## 12. What this note does not claim

No byte or instruction figure marked [estimate] has been measured. Whether every test of
`wz-host-sync` runs under Miri (its thread start, its clock) is not checked here; the Miri unit's
filter is fixed in D6.1's commit to the tests Miri runs. The Windows and kernel forms of
`RawLock` take the hand-off the same way. Zephyr's kernel lock keeps its own hand-off (a
`k_mutex`'s release gives it to its highest waiter); D6 changes how it is reached, not its body.

## 13. What is left, read on main `66025eb6bf` (lane sz-dleft-1210, 2026-12-10)

Read by the source at that commit, not by a build. Gone from the source, so in: `SessionTurns`,
`InTurns`, `TURN_LOOK_MS` (D6.2's deletes), `ManyThreads`, `HostMutex`, `wz_value_locks` (D6.5a),
`wz_round` (D6.5b), `OneThreadLock` (D6.6); the kernel's mutex is `RawMutex`'s third body
(`KernelLock`, 4.1.1); the seat is a mark of the session's state under its lock, waited for on the
condition paired with it (`crates/wz-capi-coop/src/engine/seat.rs`, D6.3).

Left: D6.4, the side tables under the monitor. The session's planes each lie in a place of their own,
reached by a handle apart from the session's lock (`PlacedRef`: the link rooms, the query plane, the
face plane, the declaration watches; `engine.rs`), where 4.2 holds them under the session's one
monitor. Which of them keeps a lock of its own is read at D6-L1's start, plane by plane.

**Why the cells stand.** The platform cells (sessions 1,054 B and transport 699 against 158 and 0)
and the driver's tasks cell (1,058 against 5) hold the lock and wait bodies of those places and the
conversions of the waits' time units, which zenoh-pico does in one mutex and its clock in
milliseconds. The units are step irb-R1's (`docs/size/readings/inlined-runtime-bytes.md` 6), which
this lane holds too; the locks are D6.4's.

| step | change | deletes | test, red when | estimate (api) |
|---|---|---|---|---|
| D6-L1 | D6.4: each plane's place read under the session's monitor, the plane's own lock gone where every reader of the plane holds the monitor | the planes' own locks and their take and release bodies | the planes' existing tests, unchanged; a test that a plane read beside a hold of the session takes no lock of its own (red when the plane's lock is kept: a counting lock reads a take) | 200 to 800 |

**D6-L1 is closed with no code (2026-12-13), with O5 of `one-owner-per-value.md`.** Each side lock was read
for a reader outside the session's lock, in main's code at `245e758318`, and each has one by
design:

| lock | the reader outside the session's lock |
|---|---|
| `LinkRooms::rooms` | a send that waits for room, made with nothing held (`room_wait.rs` @ `fn look_for_room`), and a put that found the session held |
| `Session::handed` (the one-lock form) | a put that found the session held, which is why the table is there |
| `OwedAnswers::held` | the send of an owed answer, made under the face's send place (`owed.rs` @ `fn send_first_at`) |
| `KeptRequests::kept` | the walk's look before it reads on, and a lent Request let go of after its dispatch (`parked.rs` @ `impl Drop for LentRequest`) |
| `DeclWatches::table`, `Cell::slot` | the hand-out of a watch's call, which runs the program's code with no lock held |
| `PathTask::held` | the task's own thread, which waits on the condition paired with it |
| `Deliveries::others`, `deferred`, the let-go's gate | a thread inside a callback, with nothing of the session held |
| the planes (`CoopLocks`) | the deliveries between a record and its callback (`plane_lock.rs`) |

A lock put under the monitor would have its reader take the session's lock where it takes its own
now, which is as many bytes and a longer hold. The bytes were small to begin with: in the images of
`6e81be7263` the lock's bodies are one each and the session needs them all the same (api: `lock` 18,
`unlock` 18, `hand_over` 21, `lock_contended` 194, the two calls of the futex 62; client: `lock` 15,
`lock_held` 20), so a side lock gone gives back its call sites alone. The images of the api and the
client link no `HandedTable`, `DeclWatches` or `PathTask` body. About 35 takes are left in the api
image, at 20 to 30 B each [estimate]: 700 to 1,050 B at the most, had every one had no such reader,
against 0 found.

For O5 the same reading holds: the words it would turn into plain cells (`pending`, `owing`,
`count`, `lined`) are those a reader asks with no lock before it takes one, so a thread beside the
session reads each; with no thread they are cells already.

Order: after irb-R1 (the waits' units), so the bodies D6-L1 reads are the ones R1 leaves; each
plane is read for a reader outside the monitor before its lock goes, and kept where one is found.

## 14. Entering and leaving the session, and the four large bodies (2026-12-14)

Read by line in the `pico-api-coop-nostd` image main built on 2026-12-13, every inline frame of it
laid over the bytes, and for the client in `pico-client-coop-nostd`; nothing was built for this
reading. A figure is a body's bytes with what was inlined in it.

### 14.1 The four bodies, job by job

`Session::look` 9,083 B, `SessionState::look` 7,329, `session_turn` 6,161 and `pump` 4,693 are
one body each and hold 27,266 B. In the client the two looks are 1,258 and 1,979 and `pump` 319.

| job | where | wz | zenoh-pico's functions for it | zenoh-pico |
|---|---|---:|---|---:|
| a link taken off a port | `accept_links` in `session_turn` | 3,184 | `_zp_unicast_accept_task_fn`, `_z_tcp_accept`, `_z_transport_peer_unicast_add`, the socket's endpoints and its blocking mode | 2,736 |
| the periodic jobs | `run_due_tickers` in `session_turn` | 1,792 | the periodic query's handler and its start | 1,301 |
| the reader's wait and its turn of the rows | `pump`, the rest of `session_turn` | 5,878 | the read task, its wait, the read and the executor's spin, next, spawn and cancel | 6,241 |
| a link that comes up | `bring_up` in `SessionState::look` | 3,377 | the declarations pushed and replayed, the Interest's answer, the connectivity events' make | 3,265 |
| a link lost or let go | `lose`, `take_out`, `let_go`, `departure` in `SessionState::look` | 1,421 | the failed results, the peer's disconnect and clears | 1,869 |
| the dial and the handshake's end | `dial`, `give_up_dial`, the two `handshake` arms | 1,309 | the reopen task, the pending peers' task and its adds | 2,182 |
| the group's arms of the look | `group_first` to `group_last`, `life_input` in `Session::look` | 4,414 | the multicast lease, keep-alive, JOIN, open, read and their processing | 2,814 |
| the life's own step and what it is told | the rest of both looks | 5,891 | the lease and the keep-alive tasks | 1,227 |
| **sum** | | **27,266** | | **21,635** |

Both columns count what the compiler put inside those functions and no function they call; each side
calls others, so a row compares the size of a job's own body and not the whole job. Six rows stand within
two fifths of zenoh-pico's or under it. Two do not: the group's arms (1,600 B over) and the life's own
step (4,664 B over), which holds what zenoh-pico's lease task does not do, the life read, told and
carried out by duties (`LinkDuties`), and the reading of what the look came to.

**The 5,891 B of the life's own step, by what they are for** (`Session::look` without the group's
arms 4,669, the rest of `SessionState::look` 1,222):

| part | B | whose |
|---|---:|---|
| a link judged by the node it reached, and the face that stands by (`read_node`, `settled_without_link`, the dial's checks) | 794 | an ability zenoh-pico has not |
| the link and the dial read without waiting (`read_face` without the node, the rest of `look_input`) | 696 | the reader that never waits; zenoh-pico blocks in its handshake and its reopen |
| the life told and its answer carried out (`tell`, `carry`'s own lines) | 716 | the lease task's work |
| the life's timers and wakes (`after_look`, `arm_life`) | 237 | the lease task's work |
| the replay's due turn (`carry_look`) | 398 | the declarations' replay, which zenoh-pico's row above counts |
| what a face's end says to its watchers (`end_closed_facts` and what it reads) | 367 | the events zenoh-pico's row above counts |
| a refusal kept, at three places, and read at the end | 318 | LR-2 |
| the look's own lines, the let-go's glue, the same finds and walks again (`retracting`, `end_with_links`) | 2,040 | LR-1, LR-2 |
| not told apart | 325 | |

Of the 4,664 B over zenoh-pico's 1,227, 1,490 are the first two rows: no copy, and they stay here while
the reader never waits. 765 are work zenoh-pico does in functions the rows above count. The other 2,409 are the
same work in more bytes, and these steps'.

### 14.2 What repeats

1. **Among the four bodies.** Entering, finding, holding and leaving are 4,516 B of the 27,266 (the
   look 1,832, the state's look 887, `session_turn` 1,100, `pump` 697). Five sixths of the
   four bodies is their own work, so one entry and one exit do not make them small.
2. **A row found again.** `Session::look` finds a row or a handle 19 times (567 B, 510 of them
   after the first) and `SessionState::look` 16 times (464 B, 385 after the first), each time by
   its place, where the hold that found it first still stands. Over the image 299 finds in 133 bodies
   are 10,402 B, 3,379 of them after the first of their body.
3. **The same code inlined in two bodies or twice in one.** `take_next_due` 465 and 453 in
   `run_due_tickers`; `dues` 408 and 358 in `link_wait`; `own_batch_advertisement` six times
   (1,204 B, 168 of them in the state's look); a link's buffers claimed 353 and 299;
   `retracting` 144, 125 and 123; `hold_face` 142, 130 and 126; `end_with_links` 95 and 84.
4. **Facts moved by value.** A link that comes up has its facts built as one value (`up_facts`), its names
   moved out of it and the rest copied into the face's place (`HeldFacts::bring_up`, 433 B of
   moves, `names_into` 75), then the row found again to write what it is told by.

### 14.3 The target of entering and leaving

The session's code that finds a face, holds it for a call and keeps a handle's count is 10,594 B, and
the lock, slot-map and bounded-vector lines inside the same bodies 12,240 B or more: 22,834 B.

**What stands already.** The take of the session is one body out of line (`Session::live`), and so is
what a hold that moved something does as it lets go (`let_go_moved`) and the plain hold's drop (231
B). What is in line at each site is small: a let-go 21 B on average (175 sites, 3,719 B), a take 16
(54 sites, 838 B), an unlock 11. A call with its arguments is 12 to 20 B, so taking these out of
line again gives back little, and one more wrapper around them nothing.

**The ceiling.** Every copy beyond the first of the same instance (one type, one function) of a take, a
let-go, a find, a handle's step, a lock's word or a cell, made a call, the sites a message passes
left in line:

| | a call counted 12 B | a call counted 20 B |
|---|---:|---:|
| api | 10,032 | 5,600 |
| of it in the four bodies | 1,869 | 1,495 |
| client | 974 | not counted |

The finds are the larger part (3,869 and 2,471), then the handles (2,618 and 1,405) and the let-goes (1,245
and 505). Estimates of one body in place of several came to a fifth of their figure when they were
2,000 B or more (`docs/size/steps/step-choice.md` 2), so this is taken one function at a time, each
read in the image before the next.

**The target.** The 22,834 B at or under 17,200 (the ceiling at 20 B a call), with the receive's
instructions a message not above their parent's. It is reached by the end this note and
`docs/design/one-message-paths.md` already have, and no new structure:

- one hold an operation: the row is found once under it and lent on as a borrow, not its place handed on
  to be found again;
- the finds, the handle's steps and the let-go of a hold with more than the lock in it are one body
  each, called by a site no message passes;
- the sites a message passes (the walk of a batch, the hand-out, the put's legs, the steady pass of
  `pump`) keep theirs in line. There the saving is the hold not taken: a run of one stream's
  messages takes the session once (`one-message-paths.md` R2).

### 14.4 The target of the four bodies, and the steps

| body | before | target | after LR-1 to LR-5 | by |
|---|---:|---:|---:|---|
| `Session::look` | 9,083 | 8,100 | 8,139 | LR-1, LR-2 |
| `SessionState::look` | 7,329 | 6,000 | 5,813 | LR-1 to LR-4 |
| `session_turn` | 6,161 | 5,000 | 5,089 | LR-1, LR-5 |
| `pump` | 4,693 | 4,500 | 4,523 | LR-1 |
| **sum** | **27,266** | **23,600** | **23,564** | |

Against the main these steps were measured over, which already held one body of LR-4 and of a link's
claim, the four lost 3,359 B (of 26,923) and the api image 5,144 of flash, its RAM unmoved: what went
out of line is in the image once, and is counted there. `link_wait`, which `pump` calls, lost 433 of it. The target of
section 14.3 is not claimed: the whole image lost less than the 5,634 B entering and leaving were to
give, and no reading by line of this image says how much of it was theirs.

With the group's arms at zenoh-pico's 2,814, which is the group's lane's
(`docs/size/steps/group-face-kind.md` 7), the sum is 22,000 against zenoh-pico's 21,635.

| step | change | deletes | holds when | estimate (api) |
|---|---|---|---|---:|
| LR-1 | the finds, a handle's step and the let-go of a hold out of line at the sites no message passes, one function a commit, largest first: the let-go's glue, `live_to_send`, the once-taken rows' `get`, the slot map's `next`, `retracting`, `hold_face`, `end_with_links` | the copies in line | the function has one body in the image and no receive or publish figure rises | 1,100 to 5,600 |
| LR-2 | the row the two looks stand on found once under their hold and lent to the life's duties, the look's reading after the life taken from what the duties answer | the finds after the first in both looks, `Placed`'s second reading of the place | a counted find a look (red when a duty finds its row by its place) | 400 to 900 |
| LR-3 | a link's facts written where the face keeps them, under the hold that brings it up | `UpFacts` as a value returned, `names_into`, `HeldFacts::bring_up`'s copy | the facts' tests unchanged; a link brought up twice at one place keeps nothing of the first (red when a field is left) | 300 to 700 |
| LR-4 | `own_batch_advertisement` one body | five copies | the Init's and the mtu's tests unchanged | 400 to 800 |
| LR-5 | the due jobs taken at one place of their loop, the wait's dues read once in a wait, a link's buffers claimed by one body | the second `take_next_due`, the second `dues`, the second claim | a job that stops another still finds it not started; the wait's tests unchanged | 500 to 1,000 |

LR-1 and LR-2 count some of the same finds, so their estimates do not add. One measurement judged
the five, so they land as LR-1, with the others carried in it.

| step | what stands | what was left |
|---|---|---|
| LR-1 | one body each for a hold's let-go (the session's with the send lock, a group's row's with its place), `live_to_send`, `hold_face`, `retracting`, `end_with_links` and a kept wait taken out; a row's kind read as one bit | the once-taken rows' `get` where a walk reads every row, the members' chain step, the face plane's hold and the walk of the placed faces |
| LR-2 | a refusal kept by one body, why a link ended read once in a look, and one place reached where a link comes up and one where it is lost | the row lent to the life's duties: a duty takes the whole state to change, so a row borrowed from that state cannot be held across it. Each find left is a call to the table's one body and a look at what it gave |
| LR-3 | the facts built in the face's place, `names_into` gone; what a link said beyond its row is written there by the same hold | nothing |
| LR-4 | one body, by another lane's change (`refactor(session-core): Keep one body of the batch a session advertises`) | nothing |
| LR-5 | one take of a due job in its loop and one read of the dues in a wait; the claim of a link's buffers is one body by another lane's change (`refactor(runtime-coop): Claim a link's buffers through one body`) | nothing |

What was left is LR-6. Read in the image of 14.1 with a call counted 20 B, its ceiling is 1,270 B
(`get` 477, the members' chain step 287, the face plane's hold 263, `placed` 240); its low figure is a
fifth of that, what estimates of this kind came to (`docs/size/steps/step-choice.md` 2). The ceiling of
14.3 also counted the unlock (524), the slot map's `next` (410) and the row pool's (255), and each of those is
one body out of line already: what stands at their sites is the call and its arguments. So no more
bodies taken out of line reach 17,200; what is left of entering and leaving is the holds themselves, which
`one-message-paths.md` R2 takes once a run and not once a message.

The steps touch no
declaration's, send's or group's own body: what the same reading found there (`planned_told`'s entry
in nine bodies, 1,221 B; a token told three times in `call_pinned`, 310 B beyond one; the told
sets' walks, 833 B beyond one of each; the group's duties three times in one body, 294 B) is their lanes'.
