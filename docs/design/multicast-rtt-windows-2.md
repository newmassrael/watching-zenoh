# The multicast round trip on Windows, second reading (lane mcast-win2-1202)

Status: 2026-12-02, on `9f72e5e627` (origin/main, W1 of `multicast-rtt-windows.md` in). The main
session's run of the preset package (zenoh-pico's own default build in wz, with `udp-listen`,
`windows-20261202T032932`, 3 repetitions) put the earlier reading's guess, that the feature set of
`host-peer-ext` made the gap, out: the preset loses by as much.

## 1. Readings

Medians of the three repetitions, microseconds:

| cell | p50 P / W | min P / W |
|---|---|---|
| off 8 B | 264.4 / 265.6 | 259.5 / 259.3 |
| off 64 B | 264.9 / 265.4 | 260.7 / 260.9 |
| off 1024 B | 266.7 / 266.8 | 258.3 / 261.0 |
| on 8 B | 264.5 / 267.1 | 258.6 / 262.5 |
| on 64 B | 265.4 / 266.9 | 259.6 / 262.5 |
| on 1024 B | 265.9 / 267.5 | 259.5 / 262.0 |

The pong side's CPU is a tie in every cell. With batching off the minimum is a tie (off 1024 B
aside); with batching on it is 2.5 to 3.9 us above in every cell, so the fixed cost of a round trip
is in what a batched round trip does and an unbatched one does not: the batch doors, which ping and
pong each call around every put (`perf_probe.c` @ `if (o->batching) batch_start(session);`), on
the path of the round trip, before the put and before the send the stop makes.

## 2. What a batch door did on a session whose one transport is a group

Each of `zp_batch_start` and `zp_batch_stop` (`wz-capi-pico` `session.rs` `batch_door`) took
the session's lock twice before it touched the group: `SessionEngine::has_transport` through
`CoopEngine::live`, to learn what a session that joined a group holds from its open to its close,
and `CoopEngine::batch_all` through `live` again, to read which faces are up where no face is
(`reaches_rows` was true for any session that joins a group). Each release of the lock writes the
session's due word (`CoreGuard`'s drop, `Core::left_due_ms`). So a batched round trip paid eight
takes and releases of the session's lock more than an unbatched one, four on each side, each side's
stop's two right before its `sendto`. zenoh-pico's start sets its transport's batching state and
its stop sends what the batch holds, nothing of its session's state taken for either
(`vendor/zenoh-pico/src/api/api.c` @ `return _z_transport_start_batching(&session->_tp);` and
`return _z_send_n_batch(session, Z_CONGESTION_CONTROL_BLOCK);`).

**B1 (made).** `has_transport` answers a session that joined a group from `joins_groups` and the
closed word, with no take; `batch_all` takes the session only where a face is up
(`self.direct.any_awake()`), the groups' rows being stepped under their own places
(`batch_group_rows`), as before. A batched put on a group-only session now takes the session once,
for the put, as an unbatched one does. Expected: the batching-on cells' fixed cost, about 2.5 to 3.9
us of a round trip at their minimum, back toward the unbatched cells' tie. Test:
`tests::group::woken::a_batch_window_around_a_put_on_the_group_takes_the_session_for_the_put_alone`
(red when either door takes the session).

## 3. W2: the receive timeout armed again

`HostGroupReceive::await_member` arms `SO_RCVTIMEO` again when the time left to the read's
deadline is shorter than the armed timeout by more than a millisecond (`multicast.rs` @
`fn arms_again`), about every 7 round trips on each side at 265 us a round trip.

**Not on the path of a round trip.** Each re-arm is made at the start of a receive that is to wait:
on the pong side after the callback's `sendto` (the pong has left) and after its own pong is
dropped; on the ping side after its own ping is dropped, about 130 us before the pong arrives, and
after the pong was handed out. No re-arm is made between a datagram's arrival and its callback, or
between a put and its `sendto`. It costs CPU, which the preset run reads as a tie on both sides.

**The two designs, and why neither is made.**

- *Re-arm at the timer's grain.* A receive timeout on Windows ends at a timer interrupt, so arming it
  finer than the system's timer resolution keeps no deadline finer. The resolution the run recorded
  is 1 ms (the finest 0.5 ms), the grain the present slack already is: no re-arm fewer on this host.
  At the default 15.6 ms a process that raised no resolution would re-arm about 8 times fewer. The
  current resolution has no documented reader (`NtQueryTimerResolution` is ntdll's own; the
  increment `GetSystemTimeAdjustmentPrecise` answers is the clock's, not the timer's), so the grain
  would be read off a call the platform does not promise.
- *Arm once and judge the due apart.* Armed once at the pass's bound and never lowered, a receive
  that starts later in the pass waits up to that bound past the deadline, so a session's due (a
  JOIN, a lease, a get's deadline) is served up to 100 ms late, as zenoh-pico's are behind its
  socket timeout. wz keeps its dues to a tick; that is a change of what the session promises, not of
  its cost, and is the owner's to decide.

Made only if an ETW count shows the re-arms above about one in ten round trips on a host whose
resolution is coarser than the slack, and then in the first form, the grain read at the join.

## 4. The wake itself

Per datagram both arms block in one `recvfrom` bounded by `SO_RCVTIMEO` on a thread made by
`CreateThread` at the default priority (`vendor/zenoh-pico/src/system/windows/system.c` @
`*task = CreateThread(NULL, 0, (LPTHREAD_START_ROUTINE)fun, arg, 0, NULL);`,
`crates/wz-capi-pico/src/os/windows.rs`, `crates/wz-host-sync/src/windows.rs`); neither raises its
thread's priority or the timer's resolution. zenoh-pico's read task polls no socket first
(`vendor/zenoh-pico/src/transport/multicast/read.c` @ `_zp_multicast_process_messages`). Between the
receive's return and the callback wz takes its session's lock once (the group's step) and reads the
clock once (`AwaitedReads::now_us`), with no system call; zenoh-pico takes its receive, peer and
subscription locks. What is left of a wake is the kernel's, the same call on the same kind of socket
in both arms; nothing past B1 is read in the code as a cost on that path.

## 5. What the main session runs

The Windows matrix on the preset package, `-Transports multicast -Workloads rtt`: the batching-on
cells' minimum and p50 (B1). The Linux matrix's multicast `rtt` rows with batching on take the same
doors and are read the same way.

## 6. Reading after B1

The preset package built at B1 (`845704a7e1`, zenoh-pico's preset with `udp-listen`, x64,
`windows-20261202T045449`, 3 repetitions, `-Transports multicast -Workloads rtt`), medians in
microseconds:

| cell | p50 P / W | min P / W |
|---|---|---|
| off 8 B | 264.7 / 264.6 | 260 / 260.5 |
| off 64 B | 264.4 / 264.4 | 258.3 / 260.5 |
| off 1024 B | 265.8 / 266.6 | 260.2 / 260.9 |
| on 8 B | 265.1 / 266.4 | 259.4 / 261.7 |
| on 64 B | 264.8 / 266.4 | 259.6 / 262.2 |
| on 1024 B | 266.2 / 268.2 | 259.7 / 264.7 |

The p50 reads LOSS in one row where the reading of section 1 read four: on 1024 B, 1.008
[1.006, 1.018]. The other five rows tie, and p99 wins in off 8 B and on 64 B. But the minimum with
batching on is still 2.3 to 5.0 us above zenoh-pico's, as before B1 (2.5 to 3.9). So B1 took out
two lock takes per door, and on Linux 138 Ir per put (2,526 to 2,388, callgrind multicast), but it
did not take out the fixed cost of a batched round trip. What a batched round trip does that an
unbatched one does not, beyond the lock takes, is still on that path on Windows.

**Next step.** Count the system calls and context switches of one batched round trip in each arm
on Windows (an ETW trace of system calls and context switches of a batching-on cell), and read
what wz's `zp_batch_stop` calls between the stop and its `sendto` against zenoh-pico's
`_z_send_n_batch`. Linux reads no multicast rtt LOSS with batching on, so the cause is in the
Windows path, not in the engine's work per message.
