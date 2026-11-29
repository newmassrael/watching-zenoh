# The Windows wait: event objects, not a socket poll (win-wait)

Status: design and steps of the lane; nothing here was built, run or measured by it. Main builds and
measures on pc3-win.

## 1. Why

The tcp round-trip cell on Windows reads W's pong thread at about 1.26 times P's CPU with the same
syscall shape (one wait, one `recv`, one `WSASend` a message on each side). The library's own
user time is 1.45 times P's and ws2_32 with mswsock 1.31 times
(`win-1129/xp/tW-tcp-n-rtt-64.prof.txt` against `tP-...`, the pong processes). W's wait is one
`WSAPoll` over three entries (the face's socket, the listening port and the session's wake, a
loopback datagram socket); P's is one `select` over one. Each `WSAPoll` entry costs a provider
lookup in ws2_32 and mswsock and a poll of its endpoint in afd.sys, on every wait, while nothing is
ready on two of them.

## 2. The wait as it is

- `crates/wz-runtime-posix/src/windows/mod.rs`: `poll_on` (one `WSAPoll` over what a set names,
  the wake read empty when found ready), `WindowsWaits::wait` and `wait_ready` over it,
  `wait_room` (`poll_writable` on the socket a link's `room_wait` names), `wake` (`net::self_wake`).
- `crates/wz-runtime-posix/src/windows/net.rs`: `SocketWake` (a loopback datagram socket a waker
  sends a byte to), `self_wake`, `drain_wake`; `WindowsUdpSocket::input_wait` names the socket.
- `crates/wz-runtime-posix/src/windows/stream.rs`: `WindowsTcpSocket` and `WindowsTcpListener`
  name their sockets (`input_wait`, `room_wait`).
- `crates/wz-capi-coop/src/engine.rs`: the session's wake is made at the open
  (`links.waits().wake()`, under `threads` and `query`), the ledger and a moving clock hold its
  waker, and `wake_beside` puts it beside the links in every gathered wait (`Core::idle_wait`).
- Callers of the waits: the gathered and the kept wait of a read
  (`crates/wz-runtime-coop/src/faces.rs`, `waits.wait_ready(on, ms)`), a publish that waits for an
  outbound slot (`CoopEngine`, `self.rooms.waits().wait(&waits, ms)` over the links that owe a write,
  each for input or room), and the rooms of a droppable publish and of a group's pacing
  (`wait_room`, on what `room_wait` names).

## 3. The structure

Every socket of the Windows host that a wait names owns a manual-reset event object associated with
it by `WSAEventSelect`; a link names that event to a wait (`WaitOn::Event`); the session's wake is a
plain manual-reset event its waker sets (`WSASetEvent`); a wait over a set is one
`WSAWaitForMultipleEvents` over the events it names. No wake socket is made, no wait polls a
socket, and a wait for room still asks the socket `room_wait` names, as before.

Readiness stays level, as `WSAPoll`'s was. Winsock records a network event once and records it
again only after its re-enabling call (`recv`, `recvfrom`, `accept`, a send that found no room),
and that call records it again at once while the condition holds (data left behind a partial read, a
second connection queued). So a socket's read resets its event right before its `recv` (or
`accept`): the event is set from then on exactly while input may be queued. A graceful close is
recorded once all data is read, so the read that takes the last bytes leaves the close to signal; an
abortive one is recorded at once. A write that takes less than all is tried again until the stack
says `WSAEWOULDBLOCK`, so a link that owes the rest has its room recorded when it comes.

A datagram socket whose receive was made to wait in its `recvfrom` (a group read alone) must be
blocking, which an associated socket cannot be: that receive lets the association go first, and
the socket's next naming to a wait takes it again (the two are never used at once: a socket
waited on beside other links never waits in its receive).

The wait answers the first event it found set, and the wake is reset by the wait that finds it. An
entry it found not set is not asked again; an entry beside it that is set stays set and ends the next
wait at once, so `wait_ready` answers a subset, which its contract allows.

### 3.1 Why events and not a completion port

A completion port with `PostQueuedCompletionStatus` as the wake waits on completions, not
readiness: each socket would need an overlapped zero-byte receive posted again after every message
(and `AcceptEx` for the port), a heap of `OVERLAPPED` records alive across the waits, and a change of
every read from "read what is queued" to "take what completed", or the undocumented afd poll
(`IOCTL_AFD_POLL`) that wepoll uses. Events keep the read as it is, add one reset a read, need no
record alive across a wait, and wait on at most 64 handles, which is the size of a wait set
(`WAIT_SET_SOCKETS`). The engine's read already says which links to read after a wait, which is
what a completion would carry.

## 4. What the other builds keep

POSIX, Zephyr, lwIP and the program's transport keep their waits; `WaitOn::Event` is a handle they
cannot name, which bounds a wait at a look, as a handle of another stack's does. No MCU build has
`WaitOn` (it is compiled with `alloc` and without `session-slot`).

## 5. Steps

| step | what | test |
|---|---|---|
| W1 | `WaitOn::Event`, named by no stack yet; every other stack reads it as a handle of another's | `wz-runtime-posix` `net.rs` `an_event_is_no_descriptor_and_bounds_a_wait_at_a_look`, `app_link.rs` `a_wait_on_an_event_of_another_stack_is_a_look` |
| W2 | the Windows host's sockets name their events and its waits are one `WSAWaitForMultipleEvents`; the wake is an event | Windows only, `windows/mod.rs`: the item count of a wait, a wake from another thread ending a wait at once, an accept still immediate, data left behind a partial read keeping its socket ready, a close after data ending a wait |
