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
| wait | `poll` over the face's socket, the listener's port and the session's wake (`crates/wz-runtime-posix/src/net.rs` @ `unsafe { libc::poll(polled.as_mut_ptr(), count as libc::nfds_t, timeout) } >= 0;`; the set is the one the read task keeps across its passes, `KeptWaits`, waited on by `CoopEngine::pass_on_kept` @ `let found = self.rooms.waits().wait_ready(&mut kept.set, left_ms);`): 1 syscall, 1 wake, 3 entries | `select` over the peers' sockets (`vendor/zenoh-pico/src/system/unix/network.c` @ `int result = select(max_fd + 1, &read_fds, NULL, NULL, &timeout);`, from `vendor/zenoh-pico/src/transport/unicast/read.c` @ `return _z_socket_wait_readable(&iter, Z_CONFIG_SOCKET_TIMEOUT);`): 1 syscall, 1 wake, 1 entry |
| pass bookkeeping | the session's lock, the clock, the ledger's, the jobs', the ports' and the retractions' dues (`crates/wz-capi-coop/src/engine/direct.rs` @ `KeptPass::Pass(self.quiet_dues(&held.0)`): 1 lock | the executor's own pass (`vendor/zenoh-pico/src/runtime/background_executor.c` @ `_z_executor_status_t res = _z_executor_spin(&be->_executor);`, its mutex held across the spin): 0 locks taken per message |
| slot | a try of the face's read slot (`try_lock(&face.slot)`): 1 lock | the peer mutex, held across the whole read and processing (`vendor/zenoh-pico/src/transport/unicast/read.c` @ `static z_result_t _zp_unicast_process_peer_event(`): 1 lock |
| read | one `recv` with `MSG_DONTWAIT` into the link's buffer (`crates/wz-runtime-posix/src/stream.rs` @ `libc::MSG_DONTWAIT,`, from `StreamLink::receive`), the batch whole in it: 1 syscall; the next front reads `Behind::Part` with no second `recv` | one `recv` into the zbuf (`vendor/zenoh-pico/src/link/transport/tcp/tcp_posix.c` @ `ssize_t rb = recv(sock._fd, ptr, len, 0);`): 1 syscall |
| dispatch | the Push lent where its frame lies, its subscribers pinned under the session's lock and the lock let go (`crates/wz-capi-coop/src/engine/pinned.rs` @ `let push = held.0.session.registry.lend_push(face, record, &mut room);`): 1 lock | the subscriptions the key reaches taken under the session mutex (`vendor/zenoh-pico/src/session/subscription.c` @ `_z_subscription_get_infos`): 1 lock |
| callback | called with no lock held, on the read task's thread | called on the executor thread, the peer mutex held |
| put: decide | the session's lock for the put's decision and leg (`CoopEngine::publish_through` and `decide_put`): 1 lock | the peer mutex again, recursive (`vendor/zenoh-pico/src/transport/common/tx.c` @ `_z_transport_peer_mutex_lock(ztc);`): 1 lock |
| put: send place | the face's send place (`CoopEngine::wait_leg` @ `let mut send = unsafe { face.site.hold_send() }?;`): 1 lock | the transmit mutex (`vendor/zenoh-pico/src/transport/common/tx.c` @ `ret = _z_transport_tx_mutex_lock(ztc, cong_ctrl == Z_CONGESTION_CONTROL_BLOCK);`): 1 lock |
| put: write | one `send` with `MSG_DONTWAIT`, length and batch in it (`crates/wz-runtime-posix/src/stream.rs` @ `unsafe { libc::send(self.fd, bytes.as_ptr().cast(), bytes.len(), SEND_FLAGS) };`, from `StreamDriver::write_whole`): 1 syscall | one `send` (`vendor/zenoh-pico/src/link/transport/tcp/tcp_posix.c` @ `return (size_t)send(sock._fd, ptr, len, MSG_NOSIGNAL);`): 1 syscall |
| after the callback | the run's drain, which takes the session's lock only where a declaration owed the face a settle since its last (`DirectSink::drain_pushes` @ `if let Some(owed) = self.engine.settle_owed_since(*self.records.settled) {`, R2): 0 locks in the steady state; the pump's facts told, the face's due noted, a delivery entered (`CoopEngine::deliver`), which takes no lock while nothing is owed | the zbuf reset, the peer mutex let go |
| back to the wait | the faces' facts and due words read, the next `poll` on the kept set | the executor's next spin, the next `select` |

Totals per message on pong: wz 3 syscalls, 1 wake, 0 context switches, 5 locks (three of them the
session's: the pass's dues, the dispatch, the put's decision) and a delivery entered;
zenoh-pico 3 syscalls, 1 wake, 0 context switches, 4 locks (two of them the one recursive mutex).

### 2.2 Ping: the put, then the answer reaches the spinning main thread

| hop | wz | zenoh-pico |
|---|---|---|
| put on the main thread | the session's lock (decision), the face's send place, one `send`: 2 locks, 1 syscall | the peer mutex, the transmit mutex, one `send`: 2 locks, 1 syscall |
| read task wait | as pong's wait: 1 `poll` (3 entries), 1 wake | 1 `select` (1 entry), 1 wake |
| read and dispatch | as pong's: 1 `recv`, 3 locks (pass, slot, dispatch) | 1 `recv`, 2 locks (peer, session) |
| callback | an atomic store; the main thread's spin sees it | the same |
| after the callback | no lock (R2); the facts, the delivery | the zbuf reset, the peer mutex let go |
| the next put | the main thread takes the session's lock at once | the main thread takes the peer mutex at once |

The main thread's next put starts while the read task finishes the message that ended the spin. In
zenoh-pico it meets the peer mutex, which the read task lets go of a few stores after the callback
returns. In wz, since R2, the read task takes no lock after the callback returns; the put meets the
session's lock only where it falls on the take of the read task's next pass for the session's dues,
made after that pass's wait returns. A put that finds the lock held waits on the futex and the read
task's let go wakes it: 2 syscalls and a context switch on the main thread's core, paid only on the
round trips where the two meet. R3 (section 7) removes that take, and with it the last window.

## 3. What the reading finds

The same in both:
- One wait, one read and one write per message on each side; no timer re-armed per message (wz's read
  task keeps its wait set across its passes, `KeptWaits`; zenoh-pico's `select` takes its timeout
  constant). Pinned by `crates/wz-capi-coop/src/tests/listen_host.rs`
  `a_round_trip_costs_each_side_one_wait_one_read_and_one_write` (section 5).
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
- D2, the session's lock taken per message: wz takes it twice on the read side (the pass's dues, the
  dispatch; the run's drain no longer, R2) and once more in a put; zenoh-pico takes its session mutex
  once (the subscriptions) beside the peer mutex it holds across the read.
- D3, the handoff on the ping side: the next pass's take for the session's dues is where the main
  thread's next put can meet the read task (section 2.2).
- D4, per-message bookkeeping in the pass: the clock, the ledger's `owes` and counts, `jobs_due_at`,
  `ports_to_ask` and `retracting` are read under the lock after every wait (`CoopEngine::quiet_dues`),
  where zenoh-pico's lease and keep-alive are tasks of the executor read at their own times. The
  face's own lease and keep-alive are already a word of its row read with nothing held
  (`DirectFace::wait_due_us`); the session's own dues are not.

What the reading does not find: an extra syscall per message, a timer armed per message, or a second
thread handed the message or the write.

## 4. The structure

The textbook path, which section 3.0 of `api-twin-budget.md` (the owner's ruling) places at L2 and L3:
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

Each step is one compiling commit with a deterministic test naming the line that turns it red. Each
code step reports the bytes of `pico-client-coop-nostd` and `pico-api-coop-nostd` and the Ir it
moves; no case may grow, and a code step that does not shrink a case or the round trip is reverted.

| step | what | its test | state |
|---|---|---|---|
| R1 | the answer a callback puts leaves within the read that handed it the sample | `crates/wz-capi-coop/src/tests/direct_receive.rs` `the_answer_to_a_sample_leaves_within_the_read_that_handed_it` | landed (d5be685d84) |
| R2 | the run's drain takes the session's lock only where a declaration owed the face a settle since its last (a reply a callback makes leaves in its own call, so a run of Pushes stages nothing for the face's peer) | `direct_receive.rs` `a_run_of_pushes_that_owes_nothing_settles_no_face`, `a_declaration_owes_the_next_run_of_pushes_one_settle` | landed (8fc251cbe2) |
| C1 | each side's work for one steady round trip counted and pinned: per side and message one wait (on the kept set), one wake, one read, one write, one try of the face's read slot, no whole turn, no wait run to its bound, three takes of the session's lock, none after the callback returns | `crates/wz-capi-coop/src/tests/listen.rs` `a_round_trip_costs_each_side_one_wait_one_read_and_one_write` (in the world since 2026-12-21) | landed (d1565db446) |
| R3 | the pass reads the session's own due with no take of the lock: a word every hold of the lock writes as it lets go (`SessionDue`); takes per side and message 3 to 2 | `listen_host.rs` `each_hold_leaves_the_sessions_next_due_for_the_read_task`, and C1's `ONE_TRIP.takes` 2 | landed by the driver lane (1fe1099c8c, e825338f80) |
| R4 | the kept set names the session's wake only while a waker can fire | none yet | withdrawn as first written (section 7.2); waits for the perfstat reading |
| R5 | one reading of the session's own due for both passes: `quiet_dues` reads `Core::quiet_due_ms`, rounded up to the millisecond | the tests named in section 7.3 | landed by the driver lane (1f44305f3d), merged here in 810c3795ac |

R2 and R3 take D2, D3 and D4; D1's wake entry waits for a measurement (section 7.2). The port stays in the wait set: a connection that
comes while the read task waits is taken at once, where zenoh-pico's accept waits for its read task's
`select` to end (up to `Z_CONFIG_SOCKET_TIMEOUT`), and wz keeps that behaviour.

C1's counts are the engine's own (`Takes`): a wait is a `poll` (`Takes::polls`), a read is a unit
the pump took, one batch and so one `recv` in the test (`Takes::pump_reads`), a write is a face's
send place a put held for its leg, one `send` (`Takes::place_tries`), a lock take is a take of the
session's lock (`Takes::core`). The syscalls themselves, the futex waits and the context switches
are the host's to count: `PICO_CMP_RTT_TOOL=perfstat` of `scripts/pico-compare.sh rtt` (5a8f624a02).

## 6. What needs a measurement first

- The attribution of the 9 us on pong and the 4 to 5 us beyond it on ping to D1 to D4 is a reading, not
  a measurement. `perf stat -e context-switches,syscalls:sys_enter_futex` over each side of one cell,
  and a `perf record` of pong's read task, say how much of each is the kernel's wait (D1), the futex
  (D3) and the user-space pass (D2, D4); R2 to R4 are taken in the order that reading gives.
- That the pass on the kept set is the pass the cell runs in: C1 shows it for a listener and a client
  face; the cell's faces are peers', whose interest and gossip traffic could turn a face whole
  (`KeptPass::Gather`). A pong built with the test counters would say it; until then section 2.1 is
  the kept pass's count, and a whole turn adds the look at the face's life and one take of the lock.

## 7. Change requests to the driver lane

The driver lane owns the read and wait bodies of `crates/wz-capi-coop/src/engine/direct.rs`; these
are the changes this lane needs there.

### 7.1 R3

Landed by the driver lane as 1fe1099c8c (with e825338f80): `SessionDue` in `engine/direct.rs`,
written by every hold as it lets go and read by `CoopEngine::quiet_now_us`; C1 pins two takes.

### 7.2 R4: the session's wake in the kept set (withdrawn as first written)

`KeptWaits::capture` copies every entry of the gathered wait, the session's wake among them
(`Core::idle_wait` @ `let (most, beside) = wake_beside(most, moves, self.wake.as_ref());`). The
wake fires when a get asked from another thread lowers the ledger's due (`Ledger::owe_leg_due`) and
at a program's clock word. In a build with `threads` another thread can ask a get at any time, so a
kept set without the wake would leave that get's deadline to the wait's bound: R4 as section 5 first
wrote it does not hold. What is left of D1 is the wake's one entry per wait (the port's stays, see
section 5). No request is made until the perfstat reading says the entry's share of the wait.

### 7.3 R5: one reading of the session's own due for both passes

After R3 the session's own dues are read twice over, in two bodies: `Core::quiet_due_ms` (for the
word every hold leaves, `engine.rs`) and `CoopEngine::quiet_dues` (for the pass that gathered its
wait under the lock, `engine/direct.rs`), each with its own list of what the session owes. That is
the old path left beside the new. Request (patch `rtt-coder/r5-one-due-reading.patch` in the
coordinator's scratchpad, checked to apply on d7e44a7436):
- `quiet_dues` reads `core.quiet_due_ms()` and the clock once: owed where the due is
  `DUE_READ_ANEW` or the reading's milliseconds reach it; its own reads of the ledger, the counts,
  the jobs, the ports, the retractions and the moved clock go. The cell word's check stays.
- `Core::quiet_due_ms` rounds the due up to the millisecond (`due_us + 999` before `ms_at`). With
  the floor it rounds to now, a pass on the kept set finds the session owing up to a millisecond
  before `Ledger::owes` does by its microseconds, and the whole turn it asks for serves nothing;
  rounded up, the look comes under a millisecond after the due, as a gathered wait's bound
  (`Core::wait_until`, rounded up) already makes it.
- Effect: `pico-api-coop-nostd` loses `quiet_dues`'s second list (`pico-client-coop-nostd` has
  neither body: no `threads`); no change to a message's path. Tests that turn red on a wrong
  reading: `listen_host.rs` `each_hold_leaves_the_sessions_next_due_for_the_read_task`,
  `a_faces_keep_alive_runs_no_bookkeeping`, `a_run_of_answered_gets_turns_its_face_once_a_deadline_not_once_a_get`
  and C1 (a pass that finds the session owing turns a face whole: `turns: 0`).

## 8. The path after R2 and R3, read again

Per message on each side the read task now makes, in order: one `poll` on its kept set, a load of
the session's due word and a reading of the clock (vDSO, no syscall), one try of the face's read
slot, one `recv`, one take of the session's lock for the dispatch, the callback with nothing held,
and, where the callback puts, one take for the put's decision, the face's send place and one
`send`. After the callback it takes no lock until its next wait. zenoh-pico's read task makes the
same syscalls (`select`, `recv`, `send`) and two takes of its session's mutexes. C1 pins this.

What the reading no longer finds:
- A handoff between threads on either side. On the asking side the program's next put takes the
  session's lock and the face's send place; the read task holds neither once its callback ran (its
  dispatch's take ends before the callback), and the read slot it holds is no put's. So the futex
  wait and wake of section 2.2 has no window left: D3 is closed.
- A wake on the reply path. A put wakes nobody (no `wake_by_ref` on the publish path; the session's
  wake is written only by `Ledger::owe_leg_due` and a program's clock word), and the reply is read by
  the asking side's read task in the one wake its `poll` makes, as zenoh-pico's is in its `select`.
  C1's `wakes: 1` and `kept: 1` would turn red on a second wake or a look.

What is left between the two, and how it is to be found:
- D1: two more `poll` entries on the listening side (the port and the session's wake), one more
  on the dialling side (the wake). Both are kept for behaviour (section 5, section 7.2).
- The user-space work of the hops, which the counts above do not tell apart from zenoh-pico's. R3
  moved one take of the lock into a write of the due word at every release
  (`Core::quiet_due_us` through `SessionDue::due_of`), two writes a message on the answering side:
  the receive's and the put's Ir have to be read again against the ratchet before anything else is
  built on it.
- The order of the next steps is taken from three readings main runs: the rtt cell at this tip,
  `PICO_CMP_RTT_TOOL=perfstat` per side (syscalls, futex, context switches: expected equal to
  zenoh-pico's but for `poll`'s entries), and a `perf record` of the answering side's read task with
  the hops of this section as the frames to attribute.
