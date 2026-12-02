# The multicast round trip on Windows (lane mcast-win-1202)

Status: reading and first step, 2026-12-02, on `012d86a82d` (origin/main, R1 to R6 of
`multicast-rtt.md` in). Scope: the multicast `rtt` cells of the Windows x64 matrix the main session
ran on the release DLL of `6c7c1fb1e1` (3 repetitions, perf.json of 2026-12-01 19:19), where arm W
is behind zenoh-pico by about 2 us in a round trip of about 265 us. Nothing here was measured on
Windows by this lane: the figures are the main session's run, the rest is read from the code.

## 1. Readings

Medians of the three repetitions, microseconds (CPU in nanoseconds a round trip):

| cell | p50 P / W | min P / W | pong CPU P / W |
|---|---|---|---|
| off 8 B | 264.0 / 266.0 | 259.6 / 261.9 | 182,879 / 189,294 |
| off 64 B | 264.8 / 265.4 | 259.8 / 261.7 | 183,001 / 188,822 |
| off 1024 B | 265.6 / 267.4 | 260.4 / 262.6 | 182,707 / 189,428 |
| on 8 B | 265.4 / 267.4 | 261.6 / 263.2 | 187,226 / 186,767 |
| on 64 B | 265.7 / 268.5 | 260.8 / 264.0 | 187,703 / 190,923 |
| on 1024 B | 266.4 / 267.8 | 261.1 / 263.9 | 185,297 / 194,929 |

The gap is in the minimum too, so it is a fixed cost of every round trip and not a tail. The ping
side's CPU is the same in both arms; the pong side's is 3 to 5 percent above, user time and not
system time (`cpu_sys_s_server` 3.1 against 3.1, `cpu_user_s_server` 2.8 against 2.7 at 8 B).

**Arm W is not zenoh-pico's preset on this run.** The record says `wz_preset: null` and
`wz_package.profile: host-peer-ext`: the package carries 59 features, among them `advanced`,
`connectivity`, `time-base`, `remote-declaration-watch`, `interest-future`, `e2e-receiver`,
`e2e-sender`, `switch-doors`, `message-catalog` and `config-policy`, which zenoh-pico's default
build has no counterpart of. The Linux matrix measures the preset (`docs/pico-perf-matrix.md`
section 1), and `docs/pico-perf-matrix.md` section 6 names the package that is the preset on
Windows: `pico_windows_package.py --build OUT --preset zenoh-pico`. A ratio of this run charges wz
for code zenoh-pico leaves out, which is the same order as the gap.

## 2. What each arm does a datagram on Windows

**zenoh-pico.** The group's socket is blocking, its receive bounded once at the open by
`SO_RCVTIMEO` (`Z_CONFIG_SOCKET_TIMEOUT`, 100 ms); the read task's receive is one `recvfrom`
a datagram, and it loops past a datagram of its own in the same call
(`vendor/zenoh-pico/src/link/transport/udp/udp_multicast_windows.c` @
`rb = recvfrom(sock._sock._fd, (char *)ptr, (int)len, 0, (SOCKADDR *)&raddr, (int *)&replen);`).
The pong side per round trip: `recvfrom` (the ping), the callback's `sendto`, `recvfrom` (its own
pong, looped back by the host and dropped), and the next `recvfrom` waits.

**wz, with R1 to R6.** R1 applies on Windows. The group's joined socket is split out to the read
(`HostGroupReceive`, `crates/wz-runtime-posix/src/multicast.rs`), its receive made to wait
(`WindowsUdpSocket::make_receive_wait`, `SO_RCVTIMEO`), so `GroupReceive::awaits_input` holds;
the session's wake on Windows is an event (`EventWake`, `WaitOn::Wake`), which
`group::awaited_alone` leaves out of a wait whose one link input is the group's. The read then waits
in `HostGroupReceive::await_member`: its first receive ends the socket's event association and
turns it to blocking (`WindowsUdpSocket::waits_in_receive`, once), and each datagram after it is one
`recvfrom`, an own datagram dropped in the same loop, as zenoh-pico's is. Per round trip the pong
side makes the same `recvfrom`, `sendto`, `recvfrom` as zenoh-pico, and one call more about every
7 round trips: the receive timeout is armed again (`setsockopt(SO_RCVTIMEO)`) once the time left to
the read's deadline is shorter than the armed timeout by more than a millisecond
(`multicast.rs` @ `fn arms_again`), that is every 2 ms of a read's 100 ms.

**The bound and the timer.** The 100 ms bound (`group::WAKE_LEFT_MOST_MS`, the idle wait of the pico
ABI's session) ends only a wait that receives nothing: a datagram completes a blocking `recvfrom`
when it is queued, with no timer between. The system's timer resolution (the run recorded 1,000 us)
decides how late a receive that times out returns, that is how late a session's due is served while
the read waits, and nothing of a round trip. It also bounds what arming the timeout finer can keep:
an armed timeout ends at a timer interrupt, so a deadline is kept to the resolution whatever the
re-arm does (W2).

So the system calls a datagram are zenoh-pico's. What the gap is made of is not read from the code,
and the run's arm W carries features arm P has not (section 1).

## 3. What reading the path found: a wait over the links on an event out of its socket

On Windows a socket under `WSAEventSelect` cannot block, so the first receive that waits ends the
association (`SocketEvent::let_go`) and turns the socket to blocking. Nothing put it back. The
group's wait entry is named once, at the join (`GroupFace::input`, `receive.input_wait()`), so a
later wait over the session's links named an event its socket no longer sets: unset, the wait
slept to its bound with a datagram queued; set by a datagram that came before the association
ended, and reset only by a read of a socket that is associated (`SocketEvent::before_read`), it
ended every wait at once. A session reaches that wait when the read stops waiting in the group's
receive: a second link (a dial, a listener's connection), a port to ask, or a clock the program
moves (`Core::wake_left_to_groups`). Before R1 no read of the shipped build waited in a group's
receive on Windows, as the wake was always beside the group's input, so R1 made it reachable.
POSIX names a descriptor, which a blocking receive leaves as it is: nothing to put back there.

## 4. Steps

| step | change | expected effect | decided by |
|---|---|---|---|
| **W1** (made) | a read that waited in a group's receive owes the groups' inputs to the next wait over the session's links (`CoopEngine::groups_rest_owed`); the read that makes such a wait pays it first (`CoopEngine::rest_groups_on_their_input`): each group's half names its input again (`GroupReceive::rest_input_wait`, `MulticastSocket::rest_input_wait`), which on Winsock associates the event anew (`SocketEvent::select_again`), sets it at once where a datagram is queued and makes the socket non-blocking; the next receive that waits ends the association again | correctness: a group's datagram ends a wait over several links on Windows again. No change of a round trip, whose reads wait in the receive: the debt is paid only where the kind of wait changes, so a group-only session pays nothing | the tests below |
| W2 | arm the receive timeout again no finer than the host's receive timeout can keep it: on Windows the timer resolution, read at the join (`NtQueryTimerResolution`'s current value, or `GetSystemTimeAdjustment`'s increment), instead of the 1 ms of `RECEIVE_TIMEOUT_SLACK_MS` | one `setsockopt` every timer tick of a read instead of every 2 ms: at 15.6 ms, about 7 times fewer; at 1 ms, none fewer | an ETW count of `setsockopt` a round trip on the pong side; made only if it is more than about one in ten round trips and the preset package still loses |
| W3 | if the preset package still loses: the pong side's user time split by the per-message cost of each feature the package adds, read on Linux with `subprofile` and `opprofile` over a build of that feature list | names which feature's per-message work is the gap | the run of section 5 |

## 5. What the main session runs

1. The Windows matrix on the preset package, which is what the Linux matrix and `reference.json`
   compare: `pico_windows_package.py --build OUT --preset zenoh-pico`, then the same
   `perf_matrix.ps1` run with `-Transports multicast -Workloads rtt`. A gap that goes there is the
   feature set's, and section 1's cells are not the preset's.
2. The Windows tests of `wz-runtime-posix` with `host-multicast`, among them
   `windows::net::tests::a_socket_whose_receive_waited_is_named_to_its_wait_again` (W1, Windows
   only; this lane built it for `x86_64-pc-windows-msvc` and ran it nowhere).
3. For W2, the number of `setsockopt` calls a round trip on the pong side, by ETW or by a counter
   the probe prints.

## 6. Tests

| step | test | red when |
|---|---|---|
| W1 | `wz-runtime-posix` `windows::net::tests::a_socket_whose_receive_waited_is_named_to_its_wait_again` (Windows) | the naming leaves the association ended, or the socket marked blocking |
| W1 | `wz-runtime-coop` `group_transport::tests::a_boxed_receive_half_answers_as_the_half_it_boxes` | a boxed half answers the naming with the provided no-op |
| W1 | `wz-capi-coop` `tests::group::woken::a_wait_over_the_links_after_one_in_a_groups_receive_names_the_groups_input_once` | a wait over the links is made with the input left out, or names it again at every wait |
