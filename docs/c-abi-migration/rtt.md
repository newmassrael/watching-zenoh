# The round trip: from a message on the socket to the callback, and from a put to the socket (rtt)

## 0. Summary

The host performance matrix's round-trip cell (pinned CPUs, tcp, ping and pong, 8 to 1024 B,
`scripts/host-bench/perf_probe.c` over the pico C ABI) reads wz behind zenoh-pico in latency and in
CPU while the per-operation instruction counts of open, put and receive read wz below it:

| figure | wz | zenoh-pico |
|---|---:|---:|
| rtt p50 | 33 to 39 us | 23 to 25 us |
| rtt p99 | 57 to 71 us | 34 to 42 us |
| ping CPU per round trip | 45 to 49 us | 30 to 33 us |
| pong CPU per round trip | 23 to 25 us | 14 to 15 us |

Ping spins on an atomic while it waits (`round_trip` in the probe), so its CPU is the round trip itself
plus what its read task spends: wz's read task spends about 10 to 12 us a round trip beside the spin,
zenoh-pico's about 7 to 8. Pong spends nothing outside its read task (its main thread sleeps in 5 ms steps), so its
figure is the read task's whole cost of one message in and one message out: about 9 us more in wz.

This document reads the path hop by hop in both libraries (section 2), states what the reading finds
the same and what it finds different (section 3), the structure that the path should have (section 4)
and the steps that build it, each a compiling commit with a deterministic test (section 5). Every count
here is read from the code, not measured: section 6 says which of them a measurement has to confirm
before a step that rests on it is taken.

## 1. The build the cell reads

The probe runs in peer mode, one side listening and the other dialling one tcp link. Arm W of the matrix
is wz-capi-pico for zenoh-pico's preset on the cooperative engine: `threads` (the read task),
`listen`, the group and the query planes, a host lock (`os-host`). In that build
`crates/wz-capi-coop/build.rs` sets no `wz_round` (the build has value locks) and sets
`wz_face_places` (threads and listen), so every read is the read that hands each record out as it is
read (`crates/wz-capi-coop/src/engine/direct.rs`), and each face's send place is a lock of its own
taken before the session's lock.

Of the two size cases a step reports, `pico-client-coop-nostd` is the single-threaded client (no
`threads`, no `listen`): nothing below that is compiled under `threads` or `listen` is linked into
it. `pico-api-coop-nostd` is the Windows release's twin (threads, listen, group): the read task's code is
linked into it.

## 2. The path, hop by hop

Counts are per message in the steady state: the link is up, the session owes no bookkeeping, nothing
is due. A syscall is a kernel entry; a wake is a thread made runnable by the kernel; a lock is an
uncontended take of a mutex (no syscall), a contended one being a futex wait and a futex wake.

### 2.1 Pong: a ping arrives, the callback puts the answer

| hop | wz (read task, quiet read) | zenoh-pico (executor thread, read task) |
|---|---|---|
| wait | `poll` over the face's socket, the listener's port and the session's wake (`crates/wz-runtime-posix/src/net.rs` @ `unsafe { libc::poll(polled.as_mut_ptr(), count as libc::nfds_t, timeout) } >= 0;`; the set is `LinkSupervisor::run_waits`, kept for the run): 1 syscall, 1 wake, 3 entries | `select` over the peers' sockets (`vendor/zenoh-pico/src/system/unix/network.c` @ `int result = select(max_fd + 1, &read_fds, NULL, NULL, &timeout);`, from `vendor/zenoh-pico/src/transport/unicast/read.c` @ `return _z_socket_wait_readable(&iter, Z_CONFIG_SOCKET_TIMEOUT);`): 1 syscall, 1 wake, 1 entry |
| pass bookkeeping | the session's lock, the clock, the ledger's, the jobs', the ports' and the groups' dues, the bookkeeping's next due (`CoopEngine::read_quiet` @ `let Some(held) = self.live() else {`): 1 lock | the executor's own pass (`vendor/zenoh-pico/src/runtime/background_executor.c` @ `_z_executor_status_t res = _z_executor_spin(&be->_executor);`, its mutex held across the spin): 0 locks taken per message |
| slot | a try of the face's read slot (`try_lock(&face.slot)`): 1 lock | the peer mutex, held across the whole read and processing (`vendor/zenoh-pico/src/transport/unicast/read.c` @ `static z_result_t _zp_unicast_process_peer_event(`): 1 lock |
| read | one `recv` with `MSG_DONTWAIT` into the link's buffer (`crates/wz-runtime-posix/src/stream.rs` @ `libc::MSG_DONTWAIT,`, from `StreamLink::receive`), the batch whole in it: 1 syscall; the next front reads `Behind::Part` with no second `recv` | one `recv` into the zbuf (`vendor/zenoh-pico/src/link/transport/tcp/tcp_posix.c` @ `ssize_t rb = recv(sock._fd, ptr, len, 0);`): 1 syscall |
| dispatch | the Push lent where its frame lies, its subscribers pinned under the session's lock and the lock let go (`crates/wz-capi-coop/src/engine/pinned.rs` @ `let push = held.0.session.registry.lend_push(face, record, &mut room);`): 1 lock | the subscriptions the key reaches taken under the session mutex (`vendor/zenoh-pico/src/session/subscription.c` @ `_z_subscription_get_infos`): 1 lock |
| callback | called with no lock held, on the read task's thread | called on the executor thread, the peer mutex held |
| put: decide | the session's lock for the put's decision and leg (`CoopEngine::publish_through` and `decide_put`): 1 lock | the peer mutex again, recursive (`vendor/zenoh-pico/src/transport/common/tx.c` @ `_z_transport_peer_mutex_lock(ztc);`): 1 lock |
| put: send place | the face's send place (`CoopEngine::wait_leg` @ `let mut send = unsafe { face.site.hold_send() }?;`): 1 lock | the transmit mutex (`vendor/zenoh-pico/src/transport/common/tx.c` @ `ret = _z_transport_tx_mutex_lock(ztc, cong_ctrl == Z_CONGESTION_CONTROL_BLOCK);`): 1 lock |
| put: write | one `send` with `MSG_DONTWAIT`, length and batch in it (`crates/wz-runtime-posix/src/stream.rs` @ `unsafe { libc::send(self.fd, bytes.as_ptr().cast(), bytes.len(), SEND_FLAGS) };`, from `StreamDriver::write_whole`): 1 syscall | one `send` (`vendor/zenoh-pico/src/link/transport/tcp/tcp_posix.c` @ `return (size_t)send(sock._fd, ptr, len, MSG_NOSIGNAL);`): 1 syscall |
| after the callback | the run's drain under the session's lock (`DirectSink::drain_pushes` @ `let Some(mut held) = self.engine.live() else {`, `Registry::settle`): 1 lock; the pump's facts told, the face's due noted, a delivery entered (`CoopEngine::deliver`) | the zbuf reset, the peer mutex let go |
| back to the wait | the faces' facts read, the next `poll` | the executor's next spin, the next `select` |

Totals per message on pong: wz 3 syscalls, 1 wake, 0 context switches, 6 locks (four of them the
session's) and a delivery entered;
zenoh-pico 3 syscalls, 1 wake, 0 context switches, 4 locks (two of them the one recursive mutex).

### 2.2 Ping: the put, then the answer reaches the spinning main thread

| hop | wz | zenoh-pico |
|---|---|---|
| put on the main thread | the session's lock (decision), the face's send place, one `send`: 2 locks, 1 syscall | the peer mutex, the transmit mutex, one `send`: 2 locks, 1 syscall |
| read task wait | as pong's wait: 1 `poll` (3 entries), 1 wake | 1 `select` (1 entry), 1 wake |
| read and dispatch | as pong's: 1 `recv`, 3 locks (pass, slot, dispatch) | 1 `recv`, 2 locks (peer, session) |
| callback | an atomic store; the main thread's spin sees it | the same |
| after the callback | the drain under the session's lock, the facts, the delivery | the zbuf reset, the peer mutex let go |
| the next put | the main thread takes the session's lock at once | the main thread takes the peer mutex at once |

The main thread's next put starts while the read task finishes the message that ended the spin. In
zenoh-pico it meets the peer mutex, which the read task lets go of a few stores after the callback
returns. In wz it meets the session's lock in the read task's drain (taken after the callback returns)
and the read task's next pass; a put that finds the lock held waits on the futex and the read task's let
go wakes it: 2 syscalls and a context switch on the main thread's core, paid only on the round trips
where the two meet. That is the one hop of the path where the reading finds a handoff between threads
that zenoh-pico has a shorter window for, and it falls on the side whose extra CPU (about 4 to 5 us more
than pong's difference) and whose tail (p99 57 to 71 us against 34 to 42) are the largest.

## 3. What the reading finds

The same in both:
- One wait, one read and one write per message on each side; no timer re-armed per message (wz's quiet
  read keeps its wait set and its deadline for the run, `run_waits`; zenoh-pico's `select` takes its
  timeout constant).
- The callback runs on the thread that read the message, in the wake that read it, with no lock of the
  session held in wz (`pinned.rs`) and the peer mutex held in zenoh-pico.
- A put from the callback writes the socket in the put's call: wz holds the face's send place and
  writes (`StreamDriver::send` without `tx-stream-owed`), as zenoh-pico writes under its transmit
  mutex. No thread is handed the write.
- The read task blocks in the kernel's wait with nothing of the session held.

Different:
- D1, the wait set: wz polls three entries (the face's socket, the listener's port, the session's wake),
  zenoh-pico selects one (its listener is read by its accept task, between the read task's waits). Each
  entry is a wait-queue add and remove in the kernel for every wait, on both sides of the round trip.
- D2, the session's lock taken per message: wz takes it three times on the read side (the pass's
  bookkeeping, the dispatch, the run's drain) and once more in a put; zenoh-pico takes its session mutex
  once (the subscriptions) beside the peer mutex it holds across the read.
- D3, the handoff on the ping side: the drain and the next pass are where the main thread's next put
  meets the read task (section 2.2).
- D4, per-message bookkeeping in the quiet pass: the clock, the ledger's `owes`, `jobs_due_at`,
  `ports_to_ask`, the groups' `in_run` and `next_due_us` are read under the lock after every wait,
  where zenoh-pico's lease and keep-alive are tasks of the executor read at their own times.

What the reading does not find: an extra syscall per message, a timer armed per message, or a second
thread handed the message or the write.

## 4. The structure

The textbook path, which section 3.0 of `twin-budget.md` (the owner's ruling) places at L2 and L3:
- A message reaches its callback in the same wake that read it, from one walk, with one take of the
  session's lock for the dispatch, and the dispatch's take is the only one a message costs the read.
- A put, from the callback or from the program, takes one lock for its decision and the face's send
  place for its write, and writes the socket in its own call when the face's send place is free; no
  handoff, no queue between the put and the socket.
- The read task blocks on the sockets it reads with no timer churn, its wait set the faces' links alone
  while nothing else can become ready; what it owes at its own time (the lease, the keep-alive, the
  bookkeeping, a get's deadline) is one deadline it reads without the session's lock, published by
  whoever moves it.
- What runs after a callback returns is nothing that takes the session's lock unless the callback
  staged something for the face's peer; so the next put of another thread meets no lock the read holds.

## 5. The steps

Each step is one compiling commit with a deterministic test (the simulated world of
`crates/wz-capi-coop/src/tests/sim.rs`, no sleeps: orderings by the world's turns and the session's
clock) naming the line that turns it red. Each code step reports the bytes of `pico-client-coop-nostd`
and `pico-api-coop-nostd` and the Ir it moves; no case may grow, and a code step that does not shrink a
case or the round trip is reverted.

| step | what | its test | expected bytes | expected effect |
|---|---|---|---|---|
| R1 | the textbook property pinned: the answer a callback puts leaves within the read that handed it the sample, with no second read | `crates/wz-capi-coop/src/tests/direct_receive.rs` `the_answer_to_a_sample_leaves_within_the_read_that_handed_it` | none (a test) | none; it guards R2 to R4 |
| R2 | the run's drain only where a callback staged something for the face's peer: a mark the registry sets where it stages a reply for a face, read by `DirectSink::drain_pushes` before it takes the lock | a lent Push whose callback stages nothing costs the read one take of the session's lock fewer than one whose callback answers a held query; turned red by a drain that takes the lock unmarked | read-side `drain_pushes` body shrinks by the settle's call where unmarked; both cases to be read | one lock take less per message on both sides; the ping side's handoff window shortened to the read task's next pass |
| R3 | the quiet pass reads the session's next due without the lock: one word the ledger, the jobs and the ports publish when they move, so a wait that found only a face's link steps the face with no take before the step | a quiet pass after a wait that found one face's link takes the session's lock only in the dispatch; turned red by a pass that takes it to read the dues | the pass's bookkeeping block in `read_quiet` replaced by one load; `pico-client-coop-nostd` unchanged (no `threads`) | one lock take less per message on both sides, D3's second window closed |
| R4 | the wait set of a quiet run names the session's wake only while a waker can fire (a get in flight, a clock the program moves) | a run with no get in flight waits on the face's link and the port alone; turned red by a wake named while nothing can wake it | a branch in `read_quiet`; to be read, reverted if it grows | one wait-queue entry less per wait on each side |

R2 and R3 take D2 and D3; R4 takes part of D1. The port stays in the wait set: a connection that comes
while a quiet read waits is taken at once, where zenoh-pico's accept waits for its read task's
`select` to end (up to `Z_CONFIG_SOCKET_TIMEOUT`), and wz keeps that behaviour.

## 6. What needs a measurement first

- The attribution of the 9 us on pong and the 4 to 5 us beyond it on ping to D1 to D4 is a reading, not
  a measurement. `perf stat -e context-switches,syscalls:sys_enter_futex` over each side of one cell,
  and a `perf record` of pong's read task, say how much of each is the kernel's wait (D1), the futex
  (D3) and the user-space pass (D2, D4); R2 to R4 are taken in the order that reading gives.
- That the quiet read is the read the cell runs in: `crates/wz-capi-coop/src/tests/listen_host.rs` shows a listener's read task
  enters it over client faces; the cell's faces are peers', whose interest and gossip traffic could end
  the run (`QuietEnd`). A pong built with the test counters would say it; until then section 2.1 is the
  quiet read's count, and a whole read adds the look at the face's life and one take of the lock.
