# Windows I/O structure: the data path that wins every Windows cell

Status: design, 2026-11-30, on `def2719abe`. Nothing here was built, run or measured by this
lane. Every figure is either read from the code (marked **R**), a property of the platform that the
tree does not hold and a trace confirms (**P**), a reading an earlier lane made on pc3-win (**E**,
with the note it is in), or a cell to measure (**M**, with the method of section 6). It extends
`docs/c-abi-migration/win-perf.md` (the steps S1 to S6 and R1 to R4, the price of a Winsock call),
`docs/c-abi-migration/windows-round-trip-tail.md` (the tail, the send left out of the session's lock),
`docs/size/win-budget/ir-multicast.md` section 7.12 (the group's own datagrams and the send under the
lock) and `docs/size/win-budget/ir-receive.md` (the instructions of a receive on Linux); it changes
none of them. The resident set rows are `win-perf.md`'s R1 to R4 and are not repeated here.

W5's host half is written (2026-12-07, `crates/wz-runtime-posix/src/windows/posted.rs`): the port
is made once a session, each socket a wait names is associated once and keeps one operation
standing (the receive into its link's buffer, a listener's `AcceptEx`, a receive of no bytes that
peeks for a reader that reads in the call), the wake is a packet, and `SocketEvent`,
`WSAEventSelect` and the event wake are gone. A completion's key stays ready until the socket's
next read finds its operation standing, as a poll's readiness is level. W9 is retired on Windows:
the group's joined socket reads through the receive posted into the half's buffer and never waits
in its `recvfrom`. Not yet: the generation check of 4.1 (a stale completion is dropped by its key
leaving the port's held set as the socket closes), W8 (room is a look), and the seat's own
program calls (4.6, W11). None of it was run on Windows by
the lane that wrote it; the commands of section 6.4 judge it.

## 1. The structure in one paragraph

One I/O completion port per session's read task. Every socket the read task reads (a dialled or
accepted stream, a `udp/` link, a group's joined socket, a listener) is associated with it once,
with completion on success skipped; each has one overlapped receive posted into the receive buffer
its face row owns, so a datagram or a stream's bytes are written where the session reads them by
the time the read task learns of them. The read task's one wait is a dequeue of many completions
in one call; the session's wake is a packet posted to the port; a receive posted while input is
queued completes in the call that posts it and is stepped at once, so no wait is taken while input
is ready. A put is decided under one take of the session and written on the putting thread through
its face's or its group's own send place; a group's own datagram, looped back by the host, is
recognised by its source in the completion and posted again with nothing of the session taken.
Locks keep their primitive (`RawLock`, already `WaitOnAddress`); what goes is every reason two
threads meet on one lock per message. Timers keep the host's resolution: no wait on the data path is
ended by a timeout.

## 2. What one message costs today, cell by cell

### 2.1 Counting in kernel entries, not Winsock calls

A Winsock call is one or two entries into the kernel, and the two libraries differ in which calls
they make, so the counts below are of kernel entries (**P**: the layering of Winsock's provider over
the AFD driver; M1 of section 6 counts the NT services by process and confirms each line):

| call | entries | where it waits |
|---|---:|---|
| `recv`, `recvfrom` of a socket with input queued, or non-blocking | 1 (the AFD request) | never |
| `recv`, `recvfrom` of a blocking socket with nothing queued | 2 (the AFD request, then the wait for it) | in the second |
| `select`, `WSAPoll` that must wait | 2 (the AFD poll request, then the wait) | in the second |
| `send`, `WSASend`, `sendto` with room | 1 | never |
| `WSAWaitForMultipleEvents` | 1 | in it |
| `WSAResetEvent`, `WSASetEvent` | 1 | never |
| `GetQueuedCompletionStatusEx` | 1 | in it |
| an overlapped `WSARecv` or `WSARecvFrom` | 1 (completes in place, or pends) | never |
| `PostQueuedCompletionStatus` | 1 | never |
| `WaitOnAddress` that sleeps, `WakeByAddressSingle` of a sleeper | 1 each | in the first |
| `QueryPerformanceCounter` | 0 (read in user mode) | never |

`win-perf.md` section 2 prices a Winsock call at 1.0 to 1.6 us on pc3-win, derived from the
multicast rows alone; that price is the unit of every estimate here, and M1 with B0 replaces it.
On x86 the process runs under the 32-bit layer of a 64-bit Windows, and every kernel entry crosses
that layer as well (**P**; its price is **M**, section 6.6), so each entry removed is worth more there.

### 2.2 What each side does, from the code

wz, the cooperative engine of the preset package (`threads`, `listen`, `group` with the host's
value locks, so the cfg `wz_face_places`: `crates/wz-capi-coop/build.rs`), on `def2719abe`:

- **The wait (R).** The read task's wait is one `WSAWaitForMultipleEvents` over the event objects
  its sockets set under `WSAEventSelect` and the session's wake event
  (`crates/wz-runtime-posix/src/windows/mod.rs` @ `fn wait_on_events<'s>(`, from a8229949c5 and
  f6aca7eedf: neither measured yet). The event is manual-reset, so each read resets it first
  (`SocketEvent::before_read`, one `WSAResetEvent`), so that the event is set again by Winsock
  exactly while input is left.
- **A stream's read (R).** One non-blocking `recv` into the link's buffer after the part of a batch
  (`crates/wz-runtime-coop/src/stream_link.rs`, the receive's `Front::Partial` arm); after a batch is
  lent, the receive does not read the stream again (`input_held`), so no read that finds nothing
  follows a short read (the S3 of `win-perf.md` is so already in the code).
- **A group's read (R).** Where the group is the read's one input, its receive waits in one
  `recvfrom` bounded by `SO_RCVTIMEO` (S2, `read_awaited`). In the preset it never is: with `threads` and
  `query` the read waits on the session's wake beside its links (`Core::wake`, set by a get asked
  from another thread), so it waits on two or more inputs and steps the group with `GROUP_READS_PER_MOVE` (16), whose reads go on until a receive
  finds nothing (`docs/size/win-budget/ir-multicast.md` section 7.12). Each receive resets the socket's event first.
  A datagram the member's own send socket sent is dropped in the receive half
  (`HostGroupReceive::receive`, `sent_by_own`), inside the group's step, under the session's lock:
  Windows has no kernel filter for it (`MulticastSocket::drop_sent_by` is Linux's).
- **The session's lock (R).** The read task takes it in each pass (`link_wait` where it gathers, and
  `quiet_pass`), once a record it hands out, and in `group_turn` twice around a group's step; a put
  takes it once to decide (`live_to_publish`), then a stream's leg is sent with the face's send
  place held and nothing of the session (`send_leg_alone`, the win-p99 change), while a group's leg
  is sent under the take that decided it (`put_on_groups` inside `put_on_faces`).
- **The lock (R).** `RawLock` (`crates/wz-host-sync/src/lib.rs`): one exchange when free, 100 spins,
  then `WaitOnAddress`; a release that finds it contended wakes one sleeper.
- **Copies (R).** A received batch is written by the kernel into the link's receive buffer and lent
  to the callback where it lies; a payload the callback keeps is shared by a count (rx-share P2,
  `CountedByteCells`, `crates/wz-session-core/src/byte_cells.rs`). A put is encoded once into the link's transmit slot and the
  kernel copies it out. zenoh-pico makes the same three: the kernel into its `zbuf`, the encode
  into its `wbuf`, the kernel out (its payload is an arc slice of the receive buffer,
  `vendor/zenoh-pico/src/protocol/codec.c` @ `_z_arc_slice_wrap_slice_rc`).

zenoh-pico 1.10.2 on Windows, from the vendored source:

- **tcp peer (R).** One executor thread runs the read task under the executor's mutex for the
  whole spin (`vendor/zenoh-pico/src/runtime/background_executor.c` @
  `_z_executor_status_t res = _z_executor_spin(&be->_executor);`); a peer's read task waits in
  `select` over its peers (`vendor/zenoh-pico/src/system/windows/network.c` @
  `int result = select(0, &read_fds, NULL, NULL, &timeout);`) and reads each ready peer with one
  `recv` of a blocking socket (`vendor/zenoh-pico/src/link/transport/tcp/tcp_windows.c` @
  `int rb = recv(sock._sock._fd, (char *)ptr, (int)len, 0);`).
- **A group (R).** The read task is one blocking `recvfrom` bounded by `SO_RCVTIMEO`; a datagram
  whose source is its own sender's is passed over by the next `recvfrom` of the same loop, with no
  lock (`vendor/zenoh-pico/src/link/transport/udp/udp_multicast_windows.c` @
  `rb = recvfrom(sock._sock._fd, (char *)ptr, (int)len, 0, (SOCKADDR *)&raddr, (int *)&replen);`).
- **A put (R).** Under the transport's transmit mutex alone
  (`vendor/zenoh-pico/src/transport/common/tx.c` @
  `ret = _z_transport_tx_mutex_lock(ztc, cong_ctrl == Z_CONGESTION_CONTROL_BLOCK);`), an
  `SRWLOCK` (`vendor/zenoh-pico/src/system/windows/system.c` @ `AcquireSRWLockExclusive(m);`), one
  blocking `send` or `sendto` on the caller's thread; the read task takes no lock a put holds.
- **Leases (R).** The lease, keep-alive and join tasks run on the same executor at their period
  (`vendor/zenoh-pico/src/transport/unicast/lease.c` @
  `_z_fut_fn_result_t _zp_unicast_keep_alive_task_fn(void *ztu_arg, _z_executor_t *executor) {`,
  `vendor/zenoh-pico/src/transport/multicast/lease.c` @
  `_z_fut_fn_result_t _zp_multicast_keep_alive_task_fn(void *ztm_arg, _z_executor_t *executor) {`):
  nothing a message.

### 2.3 The cells

Entries are per message in steady state with one message a wake (the round-trip cells and the
throughput cells with batching off at the multicast cells' rate); a throughput cell whose wake
finds k messages divides the read's entries by k on both sides. Sizes 8, 64 and 1024 B change no
count (every one fits one batch and one datagram); they change the copies' length only. "Locks"
counts takes of a lock another thread may hold; "transfers" those that park and are woken. An E
figure is the last reading (`win-perf.md` section 1, run `windows-20261127T074002`, package
41988298bc, and `windows-round-trip-tail.md` section 3 at 99c88e8372); the int DLL has none (B0 of section 6).

| cell | side | zenoh-pico (entries, waits) | wz today (entries, waits, transfers) | read / measure |
|---|---|---|---|---|
| tcp rtt 8/64/1024 | pong, a round trip | `select` 2, `recv` 1, `send` 1 = **4**, 1 wait, 0 transfers | wait 1, reset 1, `recv` 1, `WSASend` 1 = **4**, 1 wait; session takes 3 to 4 (pass, record, put's decide), none contended in the cell | R; M1 counts; M2 confirms no transfer |
| tcp rtt | ping, a round trip | main: `send` 1; read task: `select` 2, `recv` 1 = **4** | main: `WSASend` 1 (after an uncontended take); read task: wait 1, reset 1, `recv` 1 = **4** | R; M1 |
| tcp rtt | latency p50, p99 | | p50 1.017 to 1.038, LOSS rows at 41988298bc (E, with batching); p99 equal on a quiet host (E, win-p99 section 2) | B0 on the int DLL |
| tcp pong CPU | a round trip | 30.8 to 33.4 us (E, win-p99 section 3) | 34.3 to 34.9 us (E), user time +26% (the earlier reading) | the user half is the engine's, not the I/O's: M2 attributes it |
| tcp thr off | sub, a wake of k | `select` 2, `recv` 1 = 3/k | wait 1, reset 1, `recv` 1 = 3/k | R; M1 |
| tcp thr off | pub, a put | `send` 1 (waits inside when full: 2) | `WSASend` 1; when full `WSAEWOULDBLOCK`, `WSAPoll` 2, `WSASend` 1 = 4 | R; how often full is M1 (step W8) |
| tcp thr on | both | as off, k messages a batch | as off | R |
| udp rtt, thr | W only | no row: arm P has no `udp/` listener (`perf_matrix.py` `NOT_APPLICABLE`) | per datagram: wait 1, reset 1, `recvfrom` 1, reset 1, `recvfrom` answering `WSAEWOULDBLOCK` 1 = **5** | R; M1; judged against W's own multicast datagram path, as no P row exists |
| multicast thr off | sub, a datagram | blocking `recvfrom` = **2** (1 if queued), 0 locks | wait 1, reset 1, `recvfrom` 1, reset 1, `recvfrom` would-block 1 = **5**; session takes 3 (group_turn twice, the record) | R; E counted 4 before the event wait (ir-multicast 7.12: two receives, a poll, a wait); M1 on the int DLL |
| multicast thr off | pub, a put | `sendto` 1 + its read task's own datagram 2 = **3**; no lock shared | `sendto` 1 under the session's lock + own datagram 5 + **one transfer a put** (the read task parks on the lock the put holds, the put's release wakes it: 2 entries, 2 context switches) = **8** | E: 26,811 parks and wakes for 26,811 puts (ir-multicast 7.12); M1, M2 on the int DLL |
| multicast thr on | both | as off, k a datagram | as off | R |
| multicast rtt | pong, a round trip | ping `recvfrom` 2, `sendto` 1, own answer `recvfrom` 1 (queued) = **4** | ping 5, `sendto` 1, own answer 5 = **11**, and a transfer where the read meets the answer's send under the lock | R; M1, M2 |
| multicast rtt | latency p50, p99 | 264.8 to 266.3 us p50 | 263.7 to 267.8 us p50: TIE (E, win-p99 section 3) | the adapter's send (about 180 us) dominates; B0 |
| x86, every cell | | the same calls | the same calls | every entry through the 32-bit layer (P); no reading exists: B0 x86 (section 6.6) |

What the table says:

1. **tcp is level in entries (4 against 4).** The tcp losses are the pong's and the subscriber's
   user time and the extra kernel time of the event model's reset and wait (M1 attributes them); a
   structure that takes one entry from each wake and one from each round trip is needed to win
   rather than tie, and the user half is the engine's (step W7 and `docs/size/win-budget/ir-receive.md`).
2. **The group is where wz pays most: 5 entries a datagram against 2, and 8 a put against 3**, with
   one lock transfer a put. Three causes: the event model's reset before each read; the group's step
   reading until a receive finds nothing; the own datagram reaching the session's lock.
3. **The group's send under the session's lock** is what makes the own datagram's wake a transfer.

## 3. The options weighed

| option | what it would give at the cells' rates | what it costs | verdict |
|---|---|---|---|
| `WSARecvMsg` / `WSASendMsg` batching | Windows has no call that reads or writes several datagrams; `WSARecvMsg` reads one, with control data. The kernel's UDP segmentation and coalescing (`UDP_SEND_MSG_SIZE`, `UDP_RECV_MAX_COALESCED_SIZE`; the vendored `third-party/quinn-udp/src/windows.rs` uses them) merge datagrams of one flow, which the cells do not have: one datagram a put at about 5,000 a second (P), on the adapter of the default route for the group | a second receive call form; whether a group and the loopback coalesce at all is **M** | not taken. Reopened only if M1 shows more than one `sendto` a flush (udp or multicast thr with batching on) |
| Registered I/O with completion queues, for UDP and the group | amortises at high datagram rates: many receives posted by one call, completions dequeued in user mode. At one datagram a wake the read still needs the notify (`RIONotify`), the wait, and the receive posted again: 2 to 3 entries, not fewer than a blocking `recvfrom` | buffers registered and locked for the session's life (working-set rows, already LOSS on tcp), a separate API family for the streams, a completion queue sized in advance | not taken: it pays at rates the cells do not reach and costs the rows that already lose |
| IOCP | one multiplexed wait whose completion carries the data: per message that waits, the dequeue 1 and the receive posted again 1 = **2**; per message already queued when posted, **1**; a dequeue takes every ready socket at once; the wake is a packet, not an event | the receive buffer must stay where it is while a receive is posted, and a late completion must be told from a live one: the face row's ownership of its link and its generation (U3 TL1) give both; the program's transport links are not sockets | **chosen** (section 4) |
| readiness notifications on the port (`ProcessSocketNotifications`, a socket registered once and its readiness queued as a packet) | the same entries as IOCP a message (the dequeue 1, a non-blocking receive into the row's buffer 1 = **2**), with no receive posted into the row's buffer, so no buffer is the kernel's between calls | Windows 10 build 20348 and later only: every older supported Windows keeps today's event wait beside it, two wait paths to keep and test for good; and it is readiness emulated on a port whose own model is completion | **weighed and rejected** (2026-12-01): one mechanism every supported Windows has, data completing into the link's own buffer, is taken over two paths chosen by the build |
| non-blocking reads drained until `WSAEWOULDBLOCK` | is what the group's step does today: the read that answers would-block is a whole entry spent at one datagram a wake, the fifth of the table | none to add | rejected as a rule; replaced by the read-while-ready of IOCP, where the call that finds nothing is the receive posted for the next datagram, an entry the design needs anyway |
| SRWLock or `WaitOnAddress` in place of the lock a put hands off | the lock already is a `WaitOnAddress` lock (`RawLock`): free, one exchange, as an `SRWLOCK`; contended, a sleep and a wake, as an `SRWLOCK`'s keyed wait. The transfer is two threads needing the session's lock for one datagram, which no primitive removes | a primitive change in a crate every host shares | not taken; the need goes instead: the own datagram dropped with no lock (W1), the group's send in its own send place (W3) |
| timer resolution and waitable timers | no wait of the data path ends by its timeout: a message wakes the read; deadlines (leases, keep-alives, the group's tick) are milliseconds to seconds | raising the process's timer resolution costs the whole process's power and changes nothing a cell reads; Windows applies a resolution request per process (P, **M**: the run records the effective resolution) | no change. The library raises no resolution; a deadline that ever needs to be finer than the host's tick waits on a high-resolution waitable timer through an alertable dequeue. The runner records each run's resolution (W0a) |

### 3.1 Why IOCP and not one blocking receive a socket

zenoh-pico's group read is one blocking `recvfrom`, 2 entries when it waits, because its read task
has one input. wz's read task in the preset has several (the dialled and accepted faces, the
listener, each group, the wake, the program's links): a blocking receive serves one of them, and
S2's lone-group path already takes it where the group is the only input. For several inputs the
textbook Windows answer is the completion port: per message that waits it costs what a blocking
receive costs (2), it costs one entry for a message already queued, as a non-blocking read does, and
its wait covers every input with no set to build or reset. The event model (`WSAEventSelect`) and the
poll model (`WSAPoll`, `select`) each add an entry a message over it: the event's reset, or the
poll before the read.

## 4. The structure

### 4.1 The read

- **One port a read task.** `CreateIoCompletionPort` once at the open; each socket the read task
  reads is associated with it with the row's place as the key, and
  `SetFileCompletionNotificationModes(FILE_SKIP_COMPLETION_PORT_ON_SUCCESS |
  FILE_SKIP_SET_EVENT_ON_HANDLE)` where every provider of the socket's protocol is an installable
  file system provider (`XP1_IFS_HANDLES`; otherwise the skip is not set and a completion in place
  is read from the port as any other).
- **One receive posted a socket, into the row's buffer.** A stream posts `WSARecv` of the room after
  the part of a batch it holds (`held..len`), a datagram link and a group `WSARecvFrom` of the whole
  buffer with room for the source. The `OVERLAPPED` lies in the socket's slot (below), and the
  completion key is the slot's address with its 8-bit generation in the low bits the slot's
  256-byte alignment leaves, so the key fits the 32-bit word of x86.
- **The slots: kept at the open, never given back.** The open keeps, through its links' waits
  (`LinkWaits::hold_links`), one slot for each handle its links may hold at once (its links, its
  listeners, two a group), as one run of the process's slot arena; a session that closes leaves
  its run vacant and the next open takes the vacant run of the fewest slots that fit, as the
  engine's row table keeps its rows. A run is made of pages of its own (`wz_host_sync::pages`),
  which start on a page and so on the slot's 256-byte alignment: the process's heap is never asked
  for an alignment past its own, which its allocator would honour at every call it is built into.
  A socket the port holds takes a free slot of its session's run and gives it back when it goes;
  holding, posting, dequeuing and letting go take nothing of the heap, and a socket past the kept
  slots is refused and waited on by a look, never given a slot of the heap.
- **A slot is given again only once nothing of it is owed.** Each packet that will name a slot
  (a posted operation that will complete to a port, a mark the port posts for it) is counted on
  the slot before it is posted, and paid as it is dequeued, as its post fails, or as a completion
  in place is read with no packet queued. A slot whose socket went returns to its run's free list
  only when that count is 0, so a late completion of a closed socket, a cancel that did not
  complete in time included, is always dequeued before the slot holds another socket; the slot's
  life stays owing until then. This is the invariant that keeps the kernel from writing into a
  slot a new socket holds. The generation, moved each time the slot is taken, is the second guard:
  a packet whose key's generation is not the slot's breaks the invariant, is asserted against in a
  debug build and dropped. It is not the guard itself, as 8 bits wrap after 256 reuses
  (`posted.rs`, test `a_slot_is_given_to_no_other_socket_while_a_packet_of_its_socket_is_owed`).
- **The wait is one dequeue.** `GetQueuedCompletionStatusEx` of up to `WAIT_SET_SOCKETS` entries,
  timed by the earliest due time of the rows (W7). Each entry names a slot, its byte count and its
  status: a stream's bytes extend its part (`held += n`, zero bytes the peer's end), a datagram's is
  the stash the datagram link already keeps for a receive that waited (`UdpDriver::wait_for_datagram`,
  `stash`), a group's datagram the group's kept datagram.
- **Read while ready.** After a row's records are handed out (so an answer the callback sent, whose
  own datagram the host loops back, is already queued), the row posts its receive again. With
  completion on success skipped, a post that completes in place queues no packet: its bytes are
  the link's held input (a stream's part, a datagram's stash), which the pass already reads before
  it waits (`faces_hold_input`, the transport's `holds_input`), up to the row's bound
  (`GROUP_READS_PER_MOVE` for a group, the face's for a stream); only a post that pends ends the
  row's turn. No wait is taken while input is queued and no read is made that finds nothing beyond
  the post the next message needs.
- **The own datagram.** A group's completion whose source is the member's own send socket
  (`sent_by_own`) is posted again in the completion's handling, with nothing of the session taken
  and nothing stepped.
- **The wake.** `PostQueuedCompletionStatus` with a key no row has, one while one is queued; the
  program's transport links (`WaitOn::AppLink`) post it when the program says a link has input or
  room (`JoinedWaits` in `crates/wz-runtime-coop/src/either_links.rs`: the port's wake is the
  waker beside the transport's links), so a dequeue that names them is not bounded at a
  millisecond. A session over the program's transport alone makes no port: it parks on the
  transport's own waits, which the program's calls end.
- **Truncation, close and errors.** A datagram longer than the buffer completes with
  `WSAEMSGSIZE` and the buffer's length, read as the receive reads it now. A socket closed with a
  receive posted completes it as aborted; the row's link is dropped only once that completion is
  dequeued or the generation has moved, so the kernel never writes a buffer a new link holds. The
  status in the `OVERLAPPED` of a socket associated with a port may be written only as its packet
  is dequeued, so a socket's drop dequeues the port, or waits for the thread that does, rather than
  look at that status alone.
  `SIO_UDP_CONNRESET` stays off on every datagram socket.
- **The receive pool.** A posted receive holds one buffer of the session's pool from post to
  completion. The pool holds one a socket the read task reads, plus the spares a kept payload uses
  (`CountedByteCells`): a payload shared by count keeps its buffer, and the row posts into another.

### 4.2 The send

- **A stream (R, unchanged).** `WSASend` of the non-blocking socket on the putting thread, the face's
  send place held, nothing of the session (`send_leg_alone`). A socket associated with the port still
  takes calls with no `OVERLAPPED` as before: they post nothing to it.
- **A stream with no room (W8).** What Winsock takes now is written in the call, as above; the rest
  is left standing as an overlapped `WSASend` from where it lies in the record of the link's ring
  (`StreamSocket::write_posted`, the `posted-writes` seam, the pair of `posted-reads`), in the
  socket's slot beside its receive (`tx_op`), owed its packet as a receive is. Its completion is a
  packet on the session's port that readies the socket's room (`ROOM`) until its write reads it, so
  a wait for room ends at it, with no `WSAPoll` and no look rounded to the host's tick. The record
  stays the ring's first, its bytes where they lie, until the write is taken
  (`TxRegion::write_first_posted`); a link that ends ends the write first, cancelled and waited
  for as the socket's drop ends it, and the socket is dropped before the ring. Only a link that
  ended cancels its send: one standing outlives the thread that posted it (an operation on a
  handle associated with a port is not ended with its thread), and a cancel ends the send alone,
  not the connection (the far end reads what went and nothing more). A send that does not end
  within `SETTLE_MS` of its cancel leaves the socket's sends refused and its receive standing: the
  two operations are stuck apart. The drop takes the socket out of every wait and the index before
  it closes the handle, whose value the system gives the next socket it opens. A socket whose send
  stands is not moved between ports (4.5). No second buffer, and no write that blocks. A wait for room on
  a socket no send of which stands (the rest of a unit of the framing's own) still looks.
  Decision changed: the session's wait is that port, so the send completes to it, not to an event
  with its low bit set that the putting thread waits on.
- **A group.** Its datagram is written on the putting thread through the group's own send place
  (W3, by U1 and U3), never under the session's lock. Until W3 it is written under the lock, and
  W1 alone removes the transfer, since the read task no longer takes the lock for the datagram the
  put looped back.
- **A publish never crosses threads.** A put takes the session once to decide (uncontended where the
  read task takes it only for records and dues, W1 and W7), sends on its own thread, and nothing it
  does readies the read task but the socket's own delivery of a datagram the host loops back, which
  the read task drops in its completion. zenoh-pico's put is the same.

### 4.3 Locks and timers

- **Locks.** `RawLock` stays. After W1, W3 and W7 the session's lock is taken by the read task once a
  record it hands out and by a put once to decide: no path takes it once a datagram or once a wake.
- **Timers.** The dequeue ends at the rows' earliest due time on the port's own timer of high
  resolution (`CREATE_WAITABLE_TIMER_HIGH_RESOLUTION`), which the I/O manager queues a packet to
  the port for when it rings (`NtCreateWaitCompletionPacket`, `NtAssociateWaitCompletionPacket`,
  `NtCancelWaitCompletionPacket`, imported from `ntdll` by name, which every Windows since 8 exports;
  no lookup at run time, whose resolver the package refuses). The system's own wait ends
  at a tick of its timer, 15.625 ms where no process asks for less, so a due of a millisecond or
  under (a look, a batch's limit) would wait a tick; the timer rings within about half a
  millisecond of its due. The timer is armed again only for a due more than that from the one it is
  armed for, so a reader woken by input arms nothing for the same due. The wait reads its time on
  the performance counter, as the rows' due times are read; a dequeue that ends before that time
  is followed by one for what is left. No process-wide timer resolution is asked for
  (`timeBeginPeriod`).
- **The Windows this needs.** Windows 10 version 1803 or later (Windows Server 2019 or later): the
  first to make a timer of high resolution. A system without the timer makes no port, and the session's open is refused with the system's code (`LinksRefused::NoWait`,
  `Z_ERR_SYSTEM_GENERIC` at the pico ABI, `Z_ENETWORK` at the zenoh-c ABI); no wait falls back to
  the system's tick.

### 4.4 Per message after the structure (estimates, R for the calls, M for the time)

| cell | zenoh-pico | wz after W1 to W8 | entries a message, wz against P |
|---|---:|---:|---|
| tcp pong, a round trip | 4 | dequeue 1, post 1 (pends), `WSASend` 1 = **3** | -1 |
| tcp ping, a round trip | 4 | `WSASend` 1; dequeue 1, post 1 = **3** | -1 |
| tcp thr sub, a wake of k | 3/k | dequeue 1, post 1, and 1 for each post that completes in place = 2/k and fewer | -1/k |
| tcp thr pub, a put that finds no room | 2 | overlapped `WSASend` 1, wait 1 = **2** | 0, from +2 |
| udp, a datagram (W only) | none | dequeue 1, post 1 = **2** | from 5 |
| multicast thr sub, a datagram | 2 | dequeue 1, post 1 = **2** | 0, from +3 |
| multicast thr pub, a put | 3 | `sendto` 1, own datagram: dequeue 1, post 1 = **3**, no transfer | 0, from +5 and a transfer |
| multicast pong, a round trip | 4 | dequeue 1, `sendto` 1, post in place with the own answer 1, post 1 = **4** | 0, from +7 |

The group's cells come to zenoh-pico's entries and lose the lock transfer; they then win only by
what the engine's work a datagram wins (`docs/size/win-budget/ir-multicast.md`: W 4,808 against P 3,532 Ir on Linux, the
work that has to fall for the group's CPU rows, which this document does not design). The stream
cells come to one entry fewer than zenoh-pico's a round trip.

### 4.5 The read team's owners: a port a thread (W10)

Where a read task is a team (`read-team`, the zenoh-c and Rust API presets), its threads past the
first own faces (`crates/wz-capi-coop/src/engine/owners.rs`): each waits on its own faces alone, in
a readiness set registered once (`LinkWaits::ready_set`, `ReadySet`), and turns each face its wait
found ready with nothing of the session held, so a message costs one wait and one read. The team's
first thread sits in the reader's seat and serves what no thread owns: the listeners, the faces
whose links are not up yet (the handshake), the groups, the faces given back and the session's own
entry and timers. That split is upstream's: a link's handshake runs on the acceptor runtime
(`io/zenoh-transport/src/unicast/manager.rs` @ `.spawn_with_rt(zenoh_runtime::ZRuntime::Acceptor, async move {`)
and its receive task, which runs the callbacks, on the receive runtime's workers
(`io/zenoh-transport/src/unicast/universal/link.rs` @ `.spawn_with_rt(zenoh_runtime::ZRuntime::RX, task);`),
so a link is accepted and brought up while every worker is inside a callback. With owners the same
holds: the seat runs no callback of a face an owner can hold, so a connection is accepted and its
handshake made while every owner is blocked in one; the new face goes to the owner holding the fewest
(`Owners::least_held`) and is read once that owner returns, as upstream's new receive task waits
for a free worker.

Windows has no readiness set today: `WindowsWaits::ready_set` answers none, because a socket's
completions go to the one port it is associated with and the session's port is the seat's. The
team then falls back to reads that lead and follow on the seat (`READ_TEAM - 1` threads beside
it, `CoopEngine::start_reader`), where a pass that claims a face whose callback blocks keeps the
faces it claimed with it, a handshake among them. Restoring the claim rule of that form is another
lane's; this section gives Windows the owners form itself.

What a set over a completion port must do, and the options:

| option | per owned message | a link while every owner blocks | verdict |
|---|---|---|---|
| (a) one port a session, every thread of the team dequeuing it, each completion routed to its key's owner | one dequeue, and a second wake whenever the thread the system woke (the last to wait) is not the owner: the seat or another owner puts the key ready and wakes the owner | yes: the seat dequeues what the owners do not | not taken: the hop the owners form exists to remove comes back on most messages; it is tokio's one I/O driver, which the Linux form already beats |
| (b) a socket associated at its placement with the port of the owner it will go to | one dequeue | **no**: the handshake's completions land on a port only a blocked owner dequeues | rejected |
| (c) the seat dequeues the session's port and posts each owned completion to its owner's port | two wakes, always | yes | rejected |
| (d) a port an owner, a socket moved between ports as it is given and given back, nothing standing on it at the move | **one dequeue**, the data already in the row's buffer | yes: a socket stays on the seat's port until its link is up | **chosen** |

(d) is `epoll_ctl`'s move between two sets on Linux, done by the I/O manager: `NtSetInformationFile`
with `FileReplaceCompletionInformation` and a `FILE_COMPLETION_INFORMATION` naming the new port and
key (`windows-sys` `Wdk_Storage_FileSystem`, ntdll). Win32 wraps no form of it. Which systems take
it, and what one does with an operation standing at the move, are not read from a document here: the design moves a socket only with nothing standing on it, and W10a's
tests read the call's behaviour on pc3-win before anything relies on it.

- **The set.** `WindowsWaits::ready_set` makes a set over a port of the process's owners
  (`posted::OWNERS`, each port made the first time a set takes its place and kept for the process's
  life), after a probe once a process that moves a fresh datagram socket between two ports: a
  system that refuses it gets no set, and the team keeps today's form. The pool keeps an owner's
  set for the process's life and gives it faces of any session (`engine/owners.rs`), so one set
  holds sockets of many sessions' ports, each moved from its own session's port and back to it.
  `LinkWaits::makes_ready_sets` tells true exactly there, without taking a place. A session that
  holds the program's transport makes no set (`JoinedWaits`): its program's links are no socket an
  owner's port could hold, so its faces stay with the seat. `ReadySet::wake` posts the set's wake packet; `ReadySet::wait` is the port's
  dequeue (`Port::wait_for`), answering the keys of the held sockets the dequeue or a read left
  ready, so readiness stays level as on the session's port.
- **The move.** `ReadySet::hold` is called as a face is given (`CoopEngine::give_owner`) and as an
  owner takes a stuck owner's face (`OwnerPool::take_stuck`), with no read of the link beside it. The socket's standing
  operation is settled on the port it leaves: cancelled, and waited for as a drop waits
  (`Cell::settle`, dequeuing that port); a receive that completed first keeps its bytes as the
  completed receive the next read takes, and its packet's landing is carried to the new port. The
  association is then replaced (key: the socket, as on the session's port), the socket's port
  switched (`Cell::port`, once-set today, becomes a lock's), and the socket marked on the new port,
  so the owner's first wait answers it and its first read posts the next receive there.
  `ReadySet::let_go` is the same move back to the socket's session's port, made only from the set's
  own port: the pool takes a stuck owner's face by holding it in the taker's set before the stuck
  one's lets go of it, so a let-go that finds the socket on another owner's port leaves it there. A
  lock of the socket's cell keeps two moves of one socket apart.
  The system refuses the replace while an operation of the socket stands (`STATUS_UNSUCCESSFUL`,
  read on pc3-win) and moves it once the send completed, and a send of a live link is never
  cancelled (4.2). So a let-go that finds a send standing starts a return (`begin_return`): the
  socket stays on the owner's port, held by no set, its receive ended as a move ends it, and posts
  nothing until the send ended, its reads and writes made in the call and its session's waits
  looking at it as at a socket no port holds, so what the far end sends meanwhile is read. The
  first look of its session after the send ended (its wait's, every look, or its read's) takes the
  send's packet from the owner's port and moves the socket home (`finish_return`), whether the
  link writes again or not; an owner's port that goes drains its packets with their landings, so
  the look still finds the send ended.
  A replace the system refuses answers `false`, and the face stays with the seat, as a set that
  refused a link leaves it today.
- **Room.** A held link that asks for room (`hold(.., room: true)`) is answered by the completion of
  its send standing (W8), and bounds the set's wait at a look only where none stands, as the
  session's port bounds such a wait.
- **What it touches.** `crates/wz-runtime-posix/src/windows/posted.rs` (the move, the owners'
  ports), `windows/completion.rs` (the replace), `windows/mod.rs` (`ready_set`,
  `makes_ready_sets`). Nothing of `wz-capi-coop`: a stop takes its faces back from the pool before
  it returns (`CoopEngine::reclaim_owned`), each let go of by its owner's set, which moves its
  socket home. The cfg `wz_owners` is the build's, and a stack that makes sets is what turns the
  owners form on (`CoopEngine::makes_owner_sets`). Behind `wz-runtime-posix`'s feature `owner-ports`,
  which the presets with `read-team` turn on (`wz-zenoh`'s cooperative engine, `wz-capi-c`'s), so
  the zenoh-pico preset's library imports no ntdll call and keeps one port a session.
- **Measured by.** On pc3-win, at the commit before W10b and at W10b, each run five times:
  `cargo test -p wz-capi-coop --features listen,query,queryable,read-team --lib two_peers_puts_heard_a_second -- --ignored --nocapture`
  (puts a second from two peers, the reading the Linux owners form was judged by), and the W10c
  test by name in both builds. Nothing here is claimed before that run.
- **Left after W10.** The program calls the seat's thread still makes, one of which that blocks
  holds up the next accept: 4.6, the row `debt-seat-callbacks-hold-accept`.

### 4.6 The seat makes no program call (W11)

The row `debt-seat-callbacks-hold-accept`. After W10 a connection is accepted while every owner
is blocked in a callback, but not while the seat's own thread is: the seat still makes program
calls, and one that blocks holds up the next accept. Upstream runs no program call on the thread
that accepts. Its listener's accept loop and each link's handshake run on the acceptor runtime
(`io/zenoh-link-commons/src/listener.rs` @ `let handle = zenoh_runtime::ZRuntime::Acceptor.spawn(task);`,
`io/zenoh-transport/src/unicast/manager.rs` @ `.spawn_with_rt(zenoh_runtime::ZRuntime::Acceptor, async move {`).
A link's receive, which makes the callbacks of what it reads, runs on the receive runtime
(`io/zenoh-transport/src/unicast/universal/link.rs` @ `.spawn_with_rt(zenoh_runtime::ZRuntime::RX, task);`).
So does a group's (`io/zenoh-transport/src/multicast/link.rs` @ `let handle = zenoh_runtime::ZRuntime::RX.spawn(async move {`).
A get's deadline and the calls it makes run on the network runtime
(`zenoh/src/api/session.rs` @ `tracing::debug!("Timeout on query {}! Send error and close.", qid);`).
Each runtime is a pool of its own threads
(`commons/zenoh-runtime/src/lib.rs` @ `/// Renamed to acc. Default param: worker_threads = 1.`,
`commons/zenoh-runtime/src/lib.rs` @ `/// Renamed to rx. Default param: worker_threads = 2.`,
`commons/zenoh-runtime/src/lib.rs` @ `/// Renamed to net. Default param: worker_threads = 1.`), so a callback that blocks a receive
worker or the network worker leaves the acceptor's thread free.

What the seat's thread calls today (`crates/wz-capi-coop/src/engine/direct.rs`):

| where | what it calls | while |
|---|---|---|
| `CoopEngine::lead`, a group's row turned where it lies (`group_row_turn`) | the group's deliveries: samples, a member that came or went | seated |
| `CoopEngine::session_turn` (`end_pass`), before `accept_links` | the tokens of a lost link (`hand_lost_tokens`), the gets that ended (`end_gets`: a deadline swept, a link lost), the matching verdicts (`tell_matching`) | seated |
| `CoopEngine::session_turn`, after `accept_links` | the periodic jobs that are due (`run_due_tickers`) | seated |
| `CoopEngine::step_lent` and `serve_stepped` of the faces the pass claimed, made by the same thread once it stood up | what a face no owner holds brings: a link that came up or was lost (`tell_faces`), what its first read after the handshake held, and the session's entry as above | standing, but with the owners form the read task is the seat alone (`CoopEngine::start_reader`: no thread beside it), so no other thread sits until it returns |

Every hand-out to the program goes through one door, `Deliveries::within`
(`engine/deliveries.rs`): a sample, token, verdict or query through `CoopEngine::call_pinned`
(`engine/pinned.rs`), a get's end, a reply, a job and a face change each in their own call of it. Each hand-out is also already made from
marks the session's tables keep, not from a list the producer holds: a get's row is marked ended,
the matching verdict is a word owed, a face change waits in the face plane, a job is due in the
tickers. Any thread that holds no lock can therefore make the hand-out once the producer has let
the lock go, and the first thread to find it owed makes it.

The design:

- **S1, the rule.** The seat's thread makes no program call. What a pass of the seat leaves owed is
  handed out by a thread of the read team that is not in the seat. A test-only count on
  `Deliveries::within` names a call made in the seat (W11a).
- **S2, the owners form.** The pool runs a session's owed hand-outs as a turn of that session
  (`OwnerPool`: an entry of the session, like a face's, that a pass of the seat marks owed and wakes
  an owner for; `PooledSession` turns it). It is a turn like any other: `block_here` marks it, and
  `take_stuck` takes the blocked owner's other faces. One kind of hand-out is made by one thread at
  a time, as now, so a get's end whose callback blocks holds back the next get's end. Upstream's
  network runtime has one worker and does the same.
- **S3, the leading form** (a stack that makes no sets). The read that led the pass hands out what
  the pass left owed once it has stood up and given its claims back. The next read leads meanwhile,
  as it steps the faces it claimed now.
- **S4, a group's row.** With owners, a joined group's row goes to an owner as an up face does, its
  socket held in that owner's set. Without them, it is claimed and turned after the read stands up,
  as a face is. Neither is turned where it lies in the seat.
- **S5, the seat's turn of a face ends at its handshake.** A face that comes up in a turn of the seat
  is given to an owner before anything after the handshake is read, as upstream's handshake ends on
  the acceptor and the link's receive task starts on the receive runtime. Whether a first read
  holds data past the handshake was measured before anything was built, and it held none (4.6.2).
  Without owners the turn goes on.
- **What it leaves to the seat.** The wait, the listeners, the handshakes, the faces no owner can
  hold (a link waiting for a receive buffer, one the router does not read now), the session's own
  bookkeeping and the router's tick: none of them makes a program call.

The options weighed:

| option | a link while the seat's thread would be in a callback | verdict |
|---|---|---|
| (a) a second thread at the seat with the owners form, the two leading and following | yes while one of the two is free; a second callback that blocks stops it again; a wake of two sitters every pass | rejected: a bound of two where upstream gives the acceptor a thread no callback takes |
| (b) a thread of each session's own for its hand-outs | yes | rejected: threads past the pool's width (`MOST_OWNERS`) for every session, and the pool's stuck rule does not see them |
| (c) the seat copies what a face no owner holds reads and an owner hands it out | yes | rejected: a copy and the heap for every such message, where S5 gives the face away before it reads one |
| (d) S1 to S5: the seat makes no call; the pool, or the read that stood up, makes it | **yes, whatever blocks** | **chosen** |

- **What it touches.** `crates/wz-capi-coop/src/engine/direct.rs` (`lead`, `session_turn`,
  `step_lent`, `serve_stepped`, `ownable` and `give_owner` for a group's row), `engine/owners.rs`
  (the session's entry), `engine/deliveries.rs` (the test-only count), `engine.rs`
  (`start_reader` unchanged: the seat alone stays the owners form). Behind `wz_owners` and
  `wz_leaders` alone. A build of one thread (no `threads`) keeps one thread that does all of it, as
  zenoh-pico's build of one thread does.
- **Not claimed.** Nothing here was built or run. The upstream lines are read at the pinned
  version; the wz lines are read on main at the commit that adds this section.

#### 4.6.1 A group's row with an owner (W11d)

Read on main at the commit that adds this part (`crates/wz-capi-coop/src/engine/`):

- **Where the row's entry comes from.** A face's own entry of a wait lies in its row's read slot
  (`LinkRx::input_on`), written where its link is placed. A group's row writes none: its session's
  input is read off the receive half as the join's session is built (`group.rs`,
  `let input = receive.input_wait();`), kept in the group's face (`GroupFace::input`), and the
  seat's wait names it beside the links (`engine.rs`,
  `group_inputs(self.engine.groups.joins())`). W11d reads the row's entry off its pump column
  under the row's slot (`GroupPump::input_on`: the receive half's entry while the slot holds a
  session past its join), so nothing is written for it. The seat's wait, its dues and its look
  for input a group took leave a lent group out, as `WaitedFaces::beside` leaves out a lent
  face's.
- **When a group's row may go.** Its session runs, and its join is not under way
  (`GroupPump::waiting` is `None`). Where a read waited in a group's receive since the inputs were
  last named (`groups_rest_owed`), the seat names the row's input to a wait again as it gives it. With the router, the row is not
  gated: `ownable`'s gated check stays first, for a group's row as for a joined link's, so a gated
  row never goes to an owner. A row with no entry (a stack that gives none, looked at on its tick)
  stays with the seat.
- **The owner's turn.** `own_pass` takes a `RowKind::Group` row (today it gives it back) and turns
  it by `group_row_turn`, its walk at the owner's reading. `awaited_us` is `None`: an owner waits
  on its set and never in a group's receive, so the lone-group receive (W9) stays the seat's. The
  turn's first look runs the group's upkeep under the session's lock on the owner's thread.
  `keeps_owned` keeps the row while its session runs, its entry is the one the set holds and it is
  ownable. An owner's wait reads the row's due as the seat's wait reads a group's
  (`GroupFace::due_us`), not `row_due_us`, which reads a link's word that a group's row does not
  mark established.
- **The way back.** The row goes back to the seat when the owner's look reads its session's end
  (the link closed, the place kept for the next join), the session closed, the row became gated, or
  a join again is pending. The join again stays the seat's, on the group's due. The seat gives the
  row away again once `build_answered_join` built the new session, with the new session's entry.
- **Tests** (W11d, `tests/group.rs` or `tests/listen_host.rs`): a joined group's row goes to an
  owner and a sample on it is handed out on the owner's thread (the seat's count stays 0); a
  session that ends goes back to the seat, is joined again and is given away again (two gives); a
  gated row and a build without owners stay with the seat; the seat's wait names no input of a
  group it lent.
- **Windows** (asked of the pc3-win lane): W10b moves a socket into an owner's port with nothing
  standing on it. A group's receive is posted while it waits (W5), so the move must take a posted
  group receive back or wait for it.

#### 4.6.2 The seat's turn of a face past its handshake (W11e)

S5 is measured before anything is built. On the listening side the peer sends nothing past its
OpenSyn before it reads the OpenAck, so a first read of the seat holds the handshake alone. The
dialling side is the case to read: a test dials a peer that writes a sample right after its
OpenAck and counts the calls the seat makes (W11a). If the count stays 0, S5 is closed as measured
none and nothing is built; otherwise the face's pump stops at the handshake's end and the rest is
read by the owner it is given to.

Measured on Linux (`tests::listen_host::a_redial_whose_peer_puts_at_once_hands_out_nothing_on_the_seat`):
a client of the owners form loses its link eight times and dials again in a turn of its seat, and
each peer it reaches puts in a loop from the moment its face is up. The seat's thread made 0 calls
over the eight redials, the client's face was given to an owner again each time, and the peer's
puts were heard. S5 is closed as measured none; nothing is built. The test stays as the guard that
turns red if a turn of the seat starts handing out what its handshake's read held. Windows has not
been measured.

## 5. Steps

Each step is one commit (W2, W4 and W5 may be two each), builds alone and keeps every test. "Ir"
is the Linux receive's instruction count a message (`docs/size/win-budget/ir-receive.md` subprofile, the multicast arm of
`docs/size/win-budget/ir-multicast.md`): a step whose files Linux compiles must not raise it, and Windows-only files
move it by nothing. Entries are kernel entries a message from section 2.3, at the cells named.

| step | what | files | entries a message | Ir on Linux | owner |
|---|---|---|---|---|---|
| **W0a** | the runner counts: `perf_matrix.ps1 -Mode count` traces one cell an arm with the kernel's system-call events and the AFD provider, and writes each process's NT services and Winsock operations with the cell's `received=`, `sent=`, `answered=` to `counts.jsonl`; `perf_matrix.py windows-counts` divides them a message; every run records the effective timer resolution and the power plan | `scripts/host-bench/windows/perf_matrix.ps1`, `scripts/host-bench/perf_matrix.py` | none (a reading) | none | this lane |
| **W0b** | the x86 leg: `windows-plan` plans an `i686-pc-windows-msvc` package as the platform `windows-x86` with a table of its own, `deploy/pico_perf_ceiling_windows_x86.json` (every row null); the runner builds arm P with CMake's `-A Win32` and the probe with the x86 compiler | `scripts/host-bench/perf_matrix.py` (`PLATFORMS`, `FOREIGN_LIMITS`, `windows_plan`), `scripts/host-bench/windows/perf_matrix.ps1`, the new table | none | none | this lane |
| **W1** | the own datagram before the session: a group row's input the wait found is read once in the row's read slot (`GroupReceive::read_ready`, `HostGroupReceive::read_once`, the R1 and R2 of `docs/size/win-budget/ir-multicast.md` 7.12); an own datagram costs that receive and no take, a member's is stepped alone with no receive past it | `crates/wz-runtime-coop/src/group_transport.rs`, `crates/wz-runtime-posix/src/multicast.rs`, the read pass in `crates/wz-capi-coop/src/engine/direct.rs` | multicast pub: the transfer goes (2 entries and 2 switches a put), own datagram 5 to 2 (no would-block read, no reset past it); sub: 5 to 3 | none a member's datagram (Linux's kernel drops the own ones); the size of its earlier forms, +565 to +1,076 B on the api twin, is paid inside the step | the receive half here; the engine half is U1's pump (5.1) |
| **W2** | the completion port as a host type, unwired: create, associate with the skips (the IFS check), post a wake, dequeue many | `crates/wz-runtime-posix/src/windows/completion.rs` (new), `windows/mod.rs` (the module line) | none yet | none | this lane |
| **W3** | a group's datagram written through the group row's own send place, not under the session's lock | as U4 (b) lays it: each leg written from the operation's plan under its face's own send lock, the session's lock let go | multicast pub: no lock held across `sendto` | U4's | **U4 (b)** (`docs/design/u1-one-session-core.md` section 3.8.1): no code here |
| **W4** | the completion seam: a stack whose sockets complete into the link's buffer says so (`LinkWaits`), and a stream link takes completed bytes as a read of that length, a datagram link and a group a completed datagram as the stash a receive that waited keeps; a completion in place is held input (`input_held`) | `crates/wz-runtime-coop/src/session_drive.rs`, `stream_link.rs`, `udp_link.rs`, `group_transport.rs` | none yet | none: POSIX names no completion, a constant `false` arm | this lane; the seam is the stack's socket types (`StreamSocket`, `DatagramSocket`, `GroupReceive`), which every link core reads |
| **W5** | the Windows host on the port: each socket's receive posted into its row's buffer, the dequeue fed to W4, the wake a packet; `SocketEvent`, `WSAEventSelect` and the event wake go | `crates/wz-runtime-posix/src/windows/mod.rs`, `stream.rs`, `net.rs`, `group.rs`, `links.rs` | tcp wake 3 to 2; datagram and group 5 (3 after W1) to 2; pong round trip 4 to 3 | none (Windows only) | this lane; **on the sweep lane's gate table and U4's seat**: the completion's generation is the link's gate in the per-session `GateTable` (`crates/wz-session-core/src/row_link.rs`), the buffer's place the link's row; the wait the port replaces is the one the reader's seat owns (`ReaderSeat`, `crates/wz-capi-coop/src/engine/seat.rs`), whose interface is agreed with U4 before W5 is written |
| **W6** | read while ready: a row posts its receive again only after its records are handed out, and a post completed in place is held input the pass steps before any wait, up to the row's bound | the read pass (`engine/direct.rs`, or U1's pump) | datagrams, a wake of k: 2k+3 today (wait, a reset and a receive each, a reset and a receive that finds none) to k+1; pong: the own answer taken by the post, 4 not 5 | none: no POSIX post completes in place | **this lane, in U1's pump** (the engine half, `EngineHalf` of `crates/wz-capi-coop/src/engine.rs`, Core cut 2), with U1 |
| **W7** | the pass gathers no wait under the session's lock: the port is the wait set the kernel holds, the dequeue's timeout the rows' earliest due word, read with no lock | the reader's seat (`engine/seat.rs`) and the read pass | none; the read task's session takes a wake 2 to 0 beside the records' | lower (U1's estimate of the one step) | **half done by U4 (a)**: one reader's seat, its buffer of waits owned by the seat and waited on with nothing held; `KeptWaits`, `HandBack` and `pass_on_kept` deleted on every host. Left: the port as the seat's wait set on Windows (W5) and the timeout from the rows' `due_us` (U1) |
| **W8** | a stream's send with no room: the rest left standing overlapped on the session's port, its completion the room a wait ends on | `crates/wz-runtime-posix/src/windows/stream.rs`, `windows/posted.rs`, `windows/mod.rs`; the seam in `crates/wz-runtime-coop/src/stream_link.rs` and `crates/wz-session-core/src/link/records.rs` | tcp pub when full: 4 to 2 | none | this lane. The W0a condition is replaced by the defect: a wait for room ended by a look rounded to the host's tick is a fault of correctness, not a count; the measurement is a check of no regression, one tcp throughput cell, the tip before W8 against W8's |
| **W8b** | not made: a contended send's wake at its slot's release. A send that waits for ring room another sender holds (a promise of room, or a slot lent to a frame that sender builds in its call) looks again every millisecond (`Session::look_for_room`, and the wait of a send passed over in every line); after W8 and the host's timed waits that look is a millisecond on every host, so this is no defect. The form chosen: the ring holds a release waker, woken where room is given back (a promise's end, a frame's publish or refusal), the one place every release passes. Refused: a condition variable beside the room table woken at each send's end, as a send path that misses the wake sleeps to its deadline | `crates/wz-runtime-coop/src/stream_link.rs`, `udp_link.rs`, `crates/wz-capi-coop/src/engine/room_wait.rs` | none | none | this lane, after the DLL's work; measured first: a contended send's latency and the count of its millisecond wakes |
| **W9** | S2's lone-group receive: kept where it is the only input, or retired once S-n reads the dequeue and post (2) equal to the blocking `recvfrom` (2) | `windows/net.rs`, `windows/group.rs`, `crates/wz-runtime-posix/src/multicast.rs` | none | none | this lane, a decision after W5's S-n |
| **W10c** | the proof, on every host that makes sets: a listener whose owners are all blocked in a callback accepts a third peer and brings its link up | `crates/wz-capi-coop/src/tests/listen_host.rs` | none | none (a test) | this lane |
| **W10a** | the move as a host call, unwired: replace a socket's port and key (`CompletionPort::replace`), and the once-a-process probe | `windows/completion.rs`, `crates/wz-runtime-posix/Cargo.toml` (`Wdk_Storage_FileSystem`, the feature `owner-ports`) | none | none (Windows only) | this lane |
| **W10b** | the read team's sets (4.5): a port an owner, a socket moved in with nothing standing and moved back as it leaves; `WindowsWaits::ready_set` answers one | `windows/posted.rs`, `windows/mod.rs`; the presets' `owner-ports` (`crates/wz-zenoh/Cargo.toml`, `crates/wz-capi-c/Cargo.toml`, `crates/wz-capi-coop/Cargo.toml`'s dev edge) | an owned message: one dequeue, no seat in its path | none (Windows only) | this lane |
| **W11a** | the count: `Deliveries::within` counts, in a test build, the calls made on the read task's thread, which is the seat's where the faces go to the pool's owners; the tests of W11 read it (with W11b, its first reader) | `crates/wz-capi-coop/src/engine/deliveries.rs`, `engine/seat.rs` | none | none (test-only) | this lane |
| **W11b** | the owners form's session entry (4.6 S2): the lost tokens, the gets that ended, the matching verdicts and the due jobs a pass of the seat leaves owed are handed out by an owner, in a turn of the session's entry in the pool; `session_turn` marks them owed and wakes an owner | `engine/direct.rs` (`session_turn`, `serve_stepped`), `engine/owners.rs` | none | none: a build without `wz_owners` keeps the calls where they are | this lane |
| **W11c** | the leading form (4.6 S3): the read that led hands out what its pass left owed after it stood up and gave back its claims, the next read leading meanwhile | `engine/direct.rs` (`lead`, `step_lent`) | none | none | this lane |
| **W11d** | a group's row (4.6 S4, 4.6.1): a joined group's row given to an owner as an up face is, its socket held in that owner's set, its entry written where its session is built, and given back to the seat at its session's end | `engine/direct.rs` (`lead`, `own_pass`, `keeps_owned`, `group_look`, `ownable`), `engine.rs` (the seat's wait), `engine/group.rs` | none | none | this lane; **told to the lane that reads `ownable` before it is written**; Windows asked of the pc3-win lane |
| **W11e** | a face that comes up in the seat (4.6 S5, 4.6.2): the dialling side's first read measured first; built only where the seat's count is not 0. Measured 0 over eight redials on Linux, so it is closed with the test alone | `tests/listen_host.rs` | none | none | this lane |

### 5.1 What U1 and U3 change, so nothing is written twice

- **U1, the one session core** (`u1-one-session-core.md`, lane U1's design on its branch): its pump
  (L0, S1) is the read pass W1's engine half, W6 and W7 edit. If S1 has landed, those three are
  written in the pump; if not, W1's engine half is written in `engine/direct.rs` and S1 moves it,
  and W6 and W7 wait for S1. Its group as a face row (`FaceKind::Group`, B2 of
  `docs/c-abi-migration/group-face.md`) with its own send place is W3. Its face row's `due_us`
  column is what W7's dequeue is timed by.
- **U3, the closed link set** (`docs/design/u3-closed-link-set.md`): TL1, the face row owning its
  link by value with a generational handle, is the soundness of W5. A posted receive writes the
  row's buffer after the call returns; the row holds the buffer and the `OVERLAPPED` where they lie
  for the session's life, and the completion's generation is TL1's, so a completion of a link
  dropped meanwhile is dropped by the same rule a stale handle is. W5 lands after TL1b and K4 and
  adds no handle type of its own. C1 (one link core) is where W4's completed-bytes entry goes if it
  has landed. G2 (the group's receive half held by value) is where W1's receive half lives.
- **Not U1's or U3's:** W0a, W0b, W2, W5's Windows host half, W8, W9, and W1's receive half.

### 5.1a What U4, the gate table and U1's engine half change (2026-12-01)

- **U4, one reader and planned legs** (`docs/design/u1-one-session-core.md` section 3.8.1). Its (a)
  is W7's premise: one reader's seat a session, held by the read task for its run, owning the buffer
  of waits, which it waits on with nothing held; `KeptWaits`, `HandBack`, `pass_on_kept` and the
  wait behind a read are deleted. On Windows the port is that wait: one port a seat, the dequeue the
  seat's wait. Its (b) is W3: every leg, a group's datagram among them, written under its face's own
  send lock with the session's lock let go.
- **The gate table** (`GateTable`, `crates/wz-session-core/src/row_link.rs`): a session's links
  are gated by gates that never move and whose generation only moves forward. The completion's
  generation (section 4.1) is the gate's: an `OVERLAPPED` posted for a link carries the link's
  `RowPlace` word, and a completion whose word the gate has left is a receive of a link that is
  gone, dropped by the rule a stale place answers gone. W5 adds no generation of its own.
- **U1's engine half** (`EngineHalf`, Core cut 2): the look's I/O surface, where W6's read while
  ready and W7's timeout from the rows' `due_us` are written.
- **W4's seam is the socket's.** A link core reads its stack through the socket types, so the fact
  that a read completes into the link's buffer is the socket type's constant
  (`COMPLETES_INTO_BUFFER`), read where the link reads its socket, not `LinkWaits`'s, which no
  link sees.

### 5.2 Tests each step adds, and the line that turns each red

- **W0a** (`perf_matrix.py` selftest, Linux): `a_count_record_is_divided_by_the_messages_of_its_side`:
  a subscriber's entries divided by `received=`, a publisher's by `sent=`, a pong's by
  `answered=`; red with the divisor of the other side. `a_run_records_its_timer_resolution`; red
  with the field left out of `record`.
- **W0b** (selftest): the existing expectation "a package of another width ... is refused" becomes
  `an_x86_package_is_planned_as_windows_x86_and_judged_by_its_table` and
  `a_reading_of_one_width_is_refused_against_the_other_widths_table`; red with `windows-x86`
  missing from `PLATFORMS`, or with the gate's platform check reading the table's platform as
  `windows-x64`. `--check-table` holds the new table's population.
- **W1** (`crates/wz-capi-coop`, the group tests, Linux, a host group whose half loops the own
  datagram back as Windows does): `an_own_datagram_found_by_the_wait_takes_no_session`: the
  session's takes (`takes.core`) do not move across a pass whose wait found only an own datagram;
  red with the pass taking the session before it reads the half. `a_members_datagram_found_by_the_wait_is_stepped_with_no_receive_past_it`:
  one receive a member's datagram; red with the step reading on to a receive that finds none.
  (`crates/wz-runtime-posix`) `read_once_drops_an_own_datagram_and_keeps_a_members`; red with the
  `sent_by_own` arm removed.
- **W2** (`windows/completion.rs`, Windows host): `a_posted_wake_ends_one_dequeue_and_no_second`;
  red with the wake posted twice. `a_dequeue_takes_every_packet_ready_in_one_call` (the count of
  dequeues for three packets is 1); red with the dequeue of one entry.
  `a_socket_is_associated_with_completion_in_place_skipped_only_where_its_providers_allow`; red with
  the IFS check dropped.
- **W4** (`wz-runtime-coop`, Linux, a stub stack that names completion):
  `completed_bytes_extend_a_streams_part_as_a_read_of_their_length`; red with `held` not moved.
  `a_completed_datagram_is_the_stash_the_next_receive_lends`; red with the stash left empty.
  `a_posix_stack_names_no_completion`; red with the constant set.
- **W5** (Windows host, `windows/stream.rs`, `net.rs`, `group.rs`):
  `a_receive_posted_with_input_queued_completes_in_place_with_no_dequeue` (the thread's dequeues
  stay 0 for a queued batch); red with the skip mode not set.
  `a_completion_of_a_dropped_links_generation_is_dropped`; red with the generation not compared.
  `a_closed_socket_completes_its_posted_receive_as_aborted_before_the_row_takes_another_link`;
  red with the row dropping its link before the aborted completion.
  `a_datagram_longer_than_the_buffer_completes_truncated_to_it`, `the_end_of_a_stream_completes_with_no_bytes`,
  `a_wake_from_another_thread_ends_the_dequeue_at_once` (the event tests of `mod.rs` rewritten on
  the port); `an_own_group_datagram_is_posted_again_with_no_session_taken`.
- **W6** (the engine, Linux, a stub stack whose post completes in place k times):
  `a_row_whose_post_completes_in_place_is_stepped_again_before_any_wait` (k messages, no wait);
  red with the pass waiting after a completion in place. `a_row_posts_again_after_its_records_are_handed_out`;
  red with the post made before the hand-out.
- **W7** (the engine): `a_steady_pass_takes_the_session_once_a_record_and_never_to_gather`; red with
  the pass gathering its wait under a take.
- **W8** (Windows host): `a_write_larger_than_the_send_buffer_completes_whole_with_no_poll` (the
  thread's writable polls stay 0); red with the write falling back to `poll_writable`.
  `a_wait_for_room_ends_at_the_writes_completion_and_not_at_a_look`; red with the wait looking
  where a write stands. The seam (Linux, a stub stream whose writes stand):
  `a_frame_the_stream_has_no_room_for_stands_where_it_lies_until_it_completes`,
  `a_link_that_ends_while_a_write_stands_ends_it_before_it_drops_the_ring`,
  `a_link_dropped_while_a_write_stands_ends_it_before_its_ring_goes`; the ring
  (`a_record_whose_write_stands_stays_first_where_it_lies`,
  `a_record_whose_write_stands_is_the_readers_next_until_it_is_taken_whole`).

- **W10c** (`crates/wz-capi-coop`, the `read-team` leg, Linux now and Windows after W10b):
  `a_link_comes_up_while_every_owners_callback_is_blocked`: two peers' puts park both owners in the
  subscriber's callback, then a third peer opens and is known to the listener before either
  callback returns; CONTROL: both owners inside the callback when the third dials. Red with the
  seat stepping an established face (a face kept by `ownable` though its link is up), or with
  Windows' `ready_set` answering none, where the third face's handshake waits behind a claim.
- **W10a** (Windows host, `windows/completion.rs`): `a_socket_moved_to_another_port_completes_there_and_not_on_the_first`:
  a datagram socket associated with port A, replaced to B under key k, a receive posted and a
  datagram sent: B's dequeue answers k, A's answers nothing within its bound; red with the replace
  left out. `a_socket_moved_back_completes_on_its_first_port_again`; red with the second replace
  naming B. `the_probe_answers_once_a_process`; red with a second probe call moving a socket.
- **W10b** (Windows host, `windows/posted.rs`, `windows/mod.rs`):
  `a_held_socket_answers_the_sets_wait_and_not_the_sessions`; red with `hold` leaving the socket
  on the session's port. `a_receive_that_completed_before_the_move_keeps_its_bytes` (input queued
  before `hold`; the owner's first read returns it whole); red with the move ending the standing
  receive as `end_standing` does. `a_let_go_socket_answers_the_sessions_wait_again`; red with
  `let_go` leaving the port as it is. `a_sets_wake_ends_its_wait_and_not_the_sessions`; red with the
  wake posted to the session's port.

- **W11** (`crates/wz-capi-coop`, the `read-team` leg; each test on Linux now and on Windows after
  W10b's set, each with the CONTROL that the callback is entered before the dial):
  `a_link_comes_up_while_a_gets_end_blocks` (a get to no queryable, its deadline short, its
  callback blocked on a barrier; a peer dials the listener and is known to it before the callback
  returns): red with `end_gets` called in `session_turn`.
  `a_link_comes_up_while_a_due_job_blocks` (`ticker`): red with `run_due_tickers` called in
  `session_turn`. `a_link_comes_up_while_a_groups_callback_blocks` (`group`): red with
  `group_row_turn` called in `lead`. `a_link_comes_up_while_a_lost_links_tokens_block`
  (`liveliness`): red with `hand_lost_tokens` called in `session_turn`.
  `the_seat_makes_no_program_call` (W11a's count is 0 after a session whose jobs ran; each later
  step adds its kind to the session: a get end, a group's sample, a token lost, a link come up):
  red with any one of those calls moved back into the seat. The pool's own (`engine/owners.rs`):
  `a_call_a_seat_owes_is_made_by_an_owner_on_its_own_thread`,
  `a_call_owed_while_every_owner_is_in_a_turn_is_made_by_another`,
  `an_owe_with_no_owner_to_be_had_is_refused`, `a_stop_takes_back_a_call_no_owner_took`. In the leading form (`not(wz_owners)`):
  `a_link_comes_up_while_the_leader_hands_out_a_gets_end`: red with `lead` handing out before it
  stands up.

## 6. Measuring on pc3-win

The plan, the packages, the runner and the gate are `docs/pico-perf-matrix.md` section 6's;
`<run-args>` is `-Plan <dir>\plan.json -Package <dir>\<zip> -UdpPackage <dir>\<udp zip>
-Probe <dir>\perf_probe.c -Work <dir>\work -ClientCpus <...> -ServerCpus <...>` with the pinning
`-Mode idle-cpus` prints, `<dir>` the work directory on the host.

### 6.1 The host's state, every run

Nothing else measured on the host while a run lasts (no other session's job, no build); the
foreign-use limit of 0.2% (`WINDOWS_FOREIGN_LIMIT`, `windows-round-trip-tail.md` section 2) with a disturbed cell run
again; the interrupt and DPC share recorded (`irq_share`); the power plan and the effective timer
resolution recorded (W0a), and a run whose two arms saw different resolutions run again.

### 6.2 The rule

The matrix's own (`docs/pico-perf-matrix.md` section 5, decision D10 and D1): each row's cost ratio W
over P is the ratio of the medians of each arm's repetitions, with the bootstrap 95% interval of
`scripts/lib/kit_compare.py`; **WIN** when the whole interval is below 1, **LOSS** when it is above,
**TIE** otherwise. A disturbed repetition is none; a repetition wz lost fails the row; fewer than three
of either arm give no verdict. Rows move only by what `perf_matrix.py --gate` prints for a run. W over
the package before (arm B, section 6.4) is read by the same rule and printed, and is a row of no table.

### 6.3 Runs

| run | what | repetitions | decides |
|---|---|---|---|
| B0 | the int DLL's full matrix (`-Mode all`, tcp, udp, multicast, both batchings, both workloads, 8, 64, 1024) | 5 an arm | the baseline, and the cells never read on an int DLL: multicast thr 64 and 1024, tcp rtt and thr |
| B1 | the event wait's effect (a8229949c5 and f6aca7eedf, never measured): the package of the commit before 8d8e6b8f30 against the int DLL and P, interleaved rep by rep as arm B of the int DLL's run (section 6.4), on tcp/off/rtt/8, tcp/off/thr/8, multicast/off/thr/8 and 1024 | 6 an arm | whether the event model moved the pong's CPU and the group's |
| M1 | the counts (W0a): one cell an arm, a few seconds, traced, on tcp/off/rtt/8, tcp/off/thr/8, multicast/off/thr/8, multicast/off/thr/1024, multicast/off/rtt/8, udp/off/rtt/8 | 1 | the entries a message of section 2.3, line by line; the trace slows the cell: it counts, it does not time |
| M2 | where the time goes: a CPU profile with stacks and the context switches with the readying thread (`wpr -start CPU -start GeneralProfile`, or `xperf -on PROC_THREAD+LOADER+PROFILE+CSWITCH+DISPATCHER -stackwalk Profile+CSwitch+ReadyThread`), one cell each of tcp/off/rtt/8 (the pong) and multicast/off/thr/1024 (the publisher), the package's PDB for wz's frames | 1 | the pong's user time by function (the +26%), the read task's lock waits a message (`RawLock::lock_contended` under `WaitOnAddress`), who readied whom |
| M3 | untraced counters beside B0 and each step's A/B: `typeperf` of `\Thread(perf_probe_*)\Context Switches/sec`, `\Process(perf_probe_*)\% Privileged Time` and `% User Time` at 1 s over the cell's window | as the run | context switches a message without a trace's slowing; the kernel and user split (the run's `cpu_sys_s_*`, `cpu_user_s_*` lines give the same from `GetProcessTimes`) |
| S-n | each step that moves Windows (W1, W5, W6, W7, W8): its package against the package before it and P, interleaved rep by rep as arm B of the step's run (section 6.4), on the cells its row names, then M1 on one of them | 6 an arm | the step lands only when its rows fall and the Linux receive's Ir does not grow |
| F | the integration's full matrix after a set of steps lands | 5 an arm | the table's rows (the gate prints them) |

Five repetitions, not the matrix's least of three: with three, a cell is WIN only where every
repetition of wz beats every repetition of P (`pico-perf-matrix.md` section 4), and the tcp rows'
two host modes of `windows-round-trip-tail.md` section 1 spanned whole intervals. A run of three arms (B1, S-n) takes
six: each repetition starts one arm later than the one before, so six put each arm in each place twice
and five leave the places uneven.

### 6.4 The commands

```sh
ssh pc3-win "powershell -NoProfile -ExecutionPolicy Bypass -File <dir>\perf_matrix.ps1 -Mode all -PicoSource <dir>\zenoh-pico.zip <run-args> -Reps 5 > <dir>\b0.log 2>&1"
ssh pc3-win "powershell -NoProfile -ExecutionPolicy Bypass -File <dir>\perf_matrix.ps1 -Mode count <run-args> -Transports multicast -Workloads thr -Batching off -Sizes 8"
python3 scripts/host-bench/perf_matrix.py --gate <run>/perf.json --without-external
python3 scripts/host-bench/perf_matrix.py windows-counts <run>/counts.jsonl
```

The first line is B0 and F, the second M1 (`-Mode count`, W0a, from an elevated shell), a cell a call;
the gate and `windows-counts` read what each left.

B1 and S-n read a package against the one before it in one run: the plan is made with the package
before and its udp build after the plan's name, and the runner is given the two as `-BasePackage` and
`-BaseUdpPackage`, which it measures as arm B with arm P and arm W in every repetition
(`docs/pico-perf-matrix.md` section 6, the package before). `<step-args>` is `<run-args>` with that
plan and `-BasePackage <dir>\<zip before> -BaseUdpPackage <dir>\<udp zip before>`.

```sh
python3 scripts/host-bench/perf_matrix.py windows-plan <zip> <udp zip> <out>/plan.json <zip before> <udp zip before>
ssh pc3-win "powershell -NoProfile -ExecutionPolicy Bypass -File <dir>\perf_matrix.ps1 -Mode all -PicoSource <dir>\zenoh-pico.zip <step-args> -Reps 6 -Transports tcp -Batching off -Workloads rtt -Sizes 8 > <dir>\s.log 2>&1"
python3 scripts/host-bench/perf_matrix.py --gate <run>/perf.json --without-external
```

The gate judges the run's W over P rows against the table as it does any run, and prints each row of W
over B with its interval and verdict under a line that counts them. No table holds those rows and the
exit status is not theirs: a step's rows fall when its W over B lines read WIN on the cells its row
names. `windows-plan` refuses a package before that is not arm W's build of another commit (its target,
standard library, preset, features, engine or statement digest differ), since the two arms would then
differ by more than the step. The same package given as its own package before is the control, whose
lines read the host's spread; it is run once before a set of steps is read.

### 6.5 What each cell's line reads

| cell | figure the gate judges | what decides it here |
|---|---|---|
| tcp rtt | `rtt_p50_us`, `rtt_p99_us`, `pong_cpu_ns_per_rtt` | M1: pong's entries a round trip (3 after W5); M2: pong's user time by function |
| tcp thr | `msgs_per_s`, `cpu_ns_per_msg` (both sides summed) | M1: the subscriber's entries a wake, the publisher's polls a put (W8) |
| udp | W's figures alone, no ratio | M1: entries a datagram equal to the group's (2) |
| multicast thr | `msgs_per_s`, `cpu_ns_per_msg` | M1: the subscriber's entries a datagram (2), the publisher's a put (3); M2: no lock wait a put |
| multicast rtt | `rtt_p50_us`, `rtt_p99_us`, `pong_cpu_ns_per_rtt` | M1: pong's entries a round trip (4) |

### 6.6 The x86 leg

After W0b: the preset package built for `i686-pc-windows-msvc` without `std` (`pico_windows_package.py
--build OUT --preset zenoh-pico --arch x86`) and its udp package, `windows-plan` of them, arm P built
with `-A Win32` from the same switches, and the same runs on pc3-win, where the 32-bit processes run
under the 64-bit system's 32-bit layer. B0 x86 with 5 repetitions an arm against
`deploy/pico_perf_ceiling_windows_x86.json`; M1 x86 once on tcp/off/rtt/8 and multicast/off/thr/8,
which with the same cell on x64 gives the price of an entry on each width (the time a message over
the entries a message, both arms). The steps are not designed apart for x86: the key of a completion
is the row's place, a 32-bit word on x86, and the generation lies in the `OVERLAPPED`. A step's run
takes the x86 package before as arm B the same way, and `windows-plan` refuses one of the other width.

## 7. What this note does not claim

- No count of section 2.3 is a measurement but those marked E; each is the code's or the platform's
  reading, and M1 confirms or corrects it line by line before any step is judged by it.
- The prices (1.0 to 1.6 us an entry) are `win-perf.md`'s derivation from the multicast rows, not a
  reading of an entry; M1 with B0 replaces them.
- Equal entries are not equal time: what decides each row is B0 and each step's S-n, and the group's CPU rows need the
  engine's work a datagram to fall as well (`docs/size/win-budget/ir-multicast.md`), which this design does not touch.
- Whether a host's providers allow the completion-in-place skip, and whether the group's adapter
  coalesces datagrams, are read on pc3-win, not assumed.
