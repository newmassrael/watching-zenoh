# TX-sys: the sending thread's kernel calls, against the reference's and zenoh-pico's

Status: step 0, design and the reading it asks for, 2026-12-22. Kind: structural replacement
`TX-sys`, step 0 (this note; no code, no step chosen before its reading). Lane: `rx-1222`.
Register row: `deploy/size-steps/register/TX-sys.toml`.

The receive replacement (`rx-path.md`, step 2's reading in 4.2a) left the receiver ahead of its
publisher natively: every run receives what was put, a receive takes one batch and finds the socket
empty after it, and the receiver's remaining `poll` waits for the next batch. Throughput and the
cycles a message of that cell are the publisher's. This note names what the sending thread asks
of the kernel a message, how that compares with the reference build and with zenoh-pico, and what
is to be measured before any step is chosen.

Figures: R is read off the code, M a measuring lane's reading, E an estimate. Lines of wz are of
`ae6ad47a7b0`; zenoh-pico is cited by an anchor in its file at the pinned version (1.10.2).

## 1. The boundary with the put path's lane

The user-space path of a put, from the program's put to the call of the link's socket, is the
`LC` lane's (`docs/design/put-link-choice.md`, rows `LC-1` to `LC-5`, family `publish-tx`):
its instructions a put, `TxRoute::push`, `TxRoute::write`, the send place and the ring. This note
does not measure or change them. Its cell is what lies at and under that call:

| this note's (TX-sys) | the `LC` lane's |
|---|---|
| the kernel entries of the sending thread a message: `send`, `sendmsg`, `poll` for room, `futex`, a wake's `write`; their results (bytes taken, `EAGAIN`) | the Ir a put of every body above the socket call, the clock read in user space (vDSO) included |
| the bytes a send hands the kernel, and so the sends a message | how a message is encoded into the frame (the codec's) |
| the sleeps and wakes of the sending thread, and the kernel cycles a message | the conduit's lock and its try (`LC-5`) |
| the link's write and its wait for room: `StreamFlow::write_whole`, `wait_room`, `PosixTcpSocket::write`, `write_gather`, `wait_writable` | `SendPlace::written` and `send_batch`, which decide when a frame leaves |

Where a step of this note needs a frame to leave at another moment (`SendPlace::written`), it asks
the `LC` lane for it and does not edit `send_place.rs` or `transport_tx.rs` itself.

## 2. zenoh-pico's send, line by line

| # | line | what it costs a batch (R) |
|---|---|---|
| Q1 | `vendor/zenoh-pico/src/transport/common/tx.c` @ `static z_result_t _z_transport_tx_flush_or_incr_batch(` | inside a batch (`zp_batch_start`) a message is counted, not sent |
| Q2 | `vendor/zenoh-pico/src/transport/common/tx.c` @ `return _z_transport_tx_batch_overflow(ztc, n_msg, reliability, sn, prev_wpos, peers);` | a message the batch has no room for sends the batch first: one send a full batch |
| Q3 | `vendor/zenoh-pico/src/link/link.c` @ `z_result_t _z_link_send_wbuf(` | the batch written whole, a write again for what a write left |
| Q4 | `vendor/zenoh-pico/src/link/transport/tcp/tcp_posix.c` @ `return (size_t)send(sock._fd, ptr, len, MSG_NOSIGNAL);` | one `send` |
| Q5 | `vendor/zenoh-pico/src/link/transport/tcp/tcp_posix.c` @ `(setsockopt(sock->_fd, SOL_SOCKET, SO_RCVTIMEO,` | a client's socket blocks: its receive is bounded, its send is not, so a full socket is waited for inside the one `send` |
| Q6 | `vendor/zenoh-pico/src/transport/manager.c` @ `_Z_SET_IF_OK(ret, _z_socket_set_blocking(_z_link_get_socket(zl), false));` | a peer's socket is non-blocking: a send the socket has no room for fails the write (Q3), no wait |

So a client of zenoh-pico makes one kernel entry a full batch and sleeps in it when the socket is
full; nothing else of its sending thread enters the kernel a message.

## 3. wz's send, body by body

| # | body | where | what a frame costs (R) |
|---|---|---|---|
| S1 | `SendPlace::written` | `crates/wz-session-core/src/send_place.rs` @ `fn written<I: Io + ?Sized>(` | inside a window (`zp_batch_start`) the frame stays open, as Q1; a message past it sends the frame (`LC`'s) |
| S2 | `StreamFlow::hand_over`, `write_frame` | `crates/wz-runtime-coop/src/stream_link.rs`, `stream_link/in_call.rs` | the frame published in the ring and written whole in the call |
| S3 | `StreamFlow::write_whole` | `crates/wz-runtime-coop/src/stream_link/in_call.rs` @ `fn write_whole(` | one `write` of the rest; a write that took less than all of it waits for room and writes again |
| S4 | `PosixTcpSocket::write` | `crates/wz-runtime-posix/src/stream.rs` @ `unsafe { libc::send(self.fd, bytes.as_ptr().cast(), bytes.len(), SEND_FLAGS) };` | one `send` on a descriptor that never blocks (`O_NONBLOCK`): `EAGAIN` is nothing taken |
| S5 | `StreamFlow::wait_room`, `wait_writable`, `poll_writable` | `in_call.rs` @ `fn wait_room(&self, left_us: &mut u64) -> (bool, u64) {`, `crates/wz-runtime-posix/src/net.rs` @ `pub(crate) fn poll_writable(fd: c_int, timeout_us: u64) -> bool {` | two clock reads and one `poll(POLLOUT)` before the next `send` |
| S6 | `StreamFlow::write_owed`, `write_gather` | `stream.rs` @ `let sent = unsafe { libc::sendmsg(self.fd, &message, SEND_FLAGS) };` | frames published behind one being written leave together, one `sendmsg` of up to 64 parts |

So where the socket has room wz makes one `send` a frame, as zenoh-pico's client does. Where it
has none, wz makes a `send` that takes part of the frame or nothing, a `poll`, and a `send` again,
each a kernel entry, where zenoh-pico's client sleeps inside its one `send`. The reference's
sending thread was not read (section 5).

## 4. Hypotheses: where the sending thread's kernel time goes

| # | hypothesis | what it predicts | how it is read |
|---|---|---|---|
| T1 | the bytes a send hands the kernel: a frame shorter than the reference's batch means more sends a message | `send` a message above the reference's by the ratio of their batch fills | the returned sizes of the sending thread's `send`/`sendmsg` (`strace -e trace=network`), sends a message |
| T2 | the wait for room: with the socket full, wz pays `send` (`EAGAIN` or part), `poll`, `send`, where a blocking send sleeps once | `poll` and short `send` a message on wz's sending thread alone, rising as the receiver lags | the results of each `send` (all, part, `EAGAIN`) and the `poll` between, in order, natively and with the receiver slowed |
| T3 | wakes made by the sending thread a put or a frame (a session wake's `write`, a `futex` of a lock another thread holds) | `write` or `futex` a message on the sending thread above 0 | `strace -c -f` per thread, `futex` and `write` counts a message |
| T4 | on loopback the sender's `send` carries the receiver's TCP input and wakes the receiver where it sleeps: the sender's kernel cycles follow the receiver's waits | kernel cycles a send higher where the receiver waits in `poll` once a batch (natively, 4.2a) than where it does not | kernel cycles a send of the sending thread (`perf stat --per-thread`) beside the receiver's `poll` a receive, in the same runs |
| T5 | the reference hands its batches to a thread of its own, so its putting thread enters the kernel less, and another thread more | the reference's kernel entries split over threads; the sum is what compares | `strace -c -f` and `perf stat --per-thread` of every thread of both publishers |

T1 and T3 are counts; T2 needs a run where the receiver lags, which the native run (4.2a) rarely
gives; T4 is the loopback's, and a run between two hosts tells it apart from the send itself.

## 5. What to measure (for the measuring lane)

The shape of `rx-path.md` section 1 (one subscriber listening on TCP over loopback, one publisher,
reliable and blocking, a batch of 2,048 B, 8 B and 64 B, the publisher inside one batch window as
the gate's `perf_pub` is), wz at the landed RX step 2 and the reference build, on the publisher:

1. `strace -c -f` of the publisher, per thread: `sendto`/`send`, `sendmsg`, `poll`, `futex`,
   `write`, `read`, `epoll_wait`, `clock_nanosleep`, each a message (T1, T3, T5).
2. `strace -e trace=network,poll,futex,write` of the sending thread, in order: the bytes each send
   was handed and took, `EAGAIN`, and what follows each short send (T1, T2).
3. Natively, the `LD_PRELOAD` shim of the receive's reading on the publisher's `send`,
   `sendmsg` and `poll`: calls, bytes, results (all, part, `EAGAIN`) a message, three runs (T1, T2).
4. `perf stat --per-thread` of the publisher, three runs: user and kernel cycles and instructions
   a message, voluntary context switches a message (T2, T4, T5).
5. The same as 3 and 4 with the receiver slowed (its thread on a busy core, or `nice 19`), so the
   socket fills: the room wait's share (T2).
6. `nstat -az` deltas over a run: `TcpOutSegs` a message (segments a send; T1, T4).

Each figure is read for wz and the reference in the same runs, both sizes. A step is chosen from
that reading alone: none is named here.

## 6. Steps the reading may call for (E)

- T2: a send that may wait waits inside the kernel: the descriptor blocking with a send timeout of
  the link's write wait (`SO_SNDTIMEO`), the receive keeping `MSG_DONTWAIT`, a send that may not
  wait passing `MSG_DONTWAIT`. It would delete `wait_room`'s `poll` and its two clock reads on
  hosts that have `MSG_DONTWAIT` for a send; Darwin has none (`stream.rs`'s module note), so the
  wait there stays, which is the old path beside the new on one host: judged with that.
- T1: a frame filled to the batch the reference fills, asked of `LC`.
- T3: a wake left out of the put's path, where one is found.

## 7. Bytes and RAM

No step is chosen, so none is estimated per image; the row's estimate is the range of the steps
of section 6. No step may add RAM: a send's wait lives on the sending thread's stack now, and a
socket option adds none.

## 8. The reading (d9, both publishers peers)

With the receiver keeping up, both sending threads make one `sendto` a batch (wz 2,036 B, the
reference 2,037 B), no short send, no `EAGAIN` and no `sendmsg`; kernel time a message is level and
the difference is user space (8 B: 737 against 384 user cycles a message, read again without the
two core types' scaling), which is `LC`'s (section 1).

With the receiver slowed (its CPU shared with a busy loop at `nice 19`) the two part:

- wz: after a short send the sending thread asks again (`EAGAIN`) and waits in `poll` for
  `POLLOUT` a millisecond, which ends with nothing ready almost always (64 B: 9,760 of 9,931); it
  then sends again. At the start of a run of short sends (1.4 % of them) its let go also wakes the
  read task (`write` of the session's `eventfd`), which reads the wake, finds no input, sends the
  same rest (`EAGAIN`) and waits on the socket for input or room (`poll` of two entries, 100 ms):
  two threads own one rest.
- the reference: no wait at all; `sendto` again on each `EAGAIN` (3,947 sends a thousand
  messages at 8 B against wz's 13).

Throughput there is the receiver's (wz: put equals received), so this case is read on what the
sending threads do, not on rates.

### 8.1 Why the millisecond's `poll` ends with nothing ready

A stream socket is `POLLOUT` once the free part of its send buffer is at least half of what it
queues (`include/net/sock.h`: `__sk_stream_is_writeable` is `sk_stream_wspace(sk) >=
sk_stream_min_wspace(sk)`, the free space `sk_sndbuf - sk_wmem_queued` against
`sk_wmem_queued >> 1`), that is once it queues at most two thirds of the buffer. A send takes
bytes whenever anything is free (`__sk_stream_memory_free`: `sk_wmem_queued < sk_sndbuf`), so the
send that came up short left the buffer full, and `POLLOUT` waits until the peer has acknowledged
a third of it. The slowed receiver drains about 3.4 KB a millisecond at 8 B (0.24 M messages a
second, 145 to a batch of 2,036 B), while a third of the buffer is 5.4 KB at its first size
(`tcp_wmem`'s 16 KiB on the measuring host) and grows with it (to 4 MiB there):
the millisecond ends first, and the send after it takes what the acknowledgements freed meanwhile,
`EAGAIN` while they freed none. `tcp_notsent_lowat` is unset there (`4294967295`), so the
not-sent bound of `tcp_stream_memory_free` plays no part.

## 9. Step 1: the rest has one owner

The rest of a frame a short send left is written by the thread that left it while that thread
waits for the link's room, and by the read task only once no such send waits:

- a send that waits for its links' room with nothing held (`Session::passes_until_room`) keeps
  the write of each face its passes find without room (`KeptWrites`, `SiteFacts::keep_write`)
  and lets it go as a pass finds the face room or its wait ends, however it ends;
- while a send keeps a link's write, a write left owed wakes no reader (`tell_parts`), and the
  read's waits and steps read the link as owing nothing (`SiteFacts::owed_to_read`: `look_of`,
  the seat's entries, the owners' sets, `step_owed`);
- the last send to let go of it, with the link still owing, wakes the reader under a hold of the
  place (`FaceSite::hand_over_write`), from which the read waits for the link's room as before.

What stays: the first pass of a send that finds no room lets go before the send keeps, so a run
of short sends that begins on a link owing nothing still wakes the read once; the read then finds
the write kept and goes back to its wait for input. A step the read makes for input writes what
the link owes as it did, under a try of the send half that a send holding it passes. The send's
look stays a millisecond where other threads send (`ROOM_LOOK_MS`, for the droppable sends that
would take the room), and section 8.1 is why it ends empty: that wait is the next step's.

Built only where a send waits for room with nothing held beside a read task and a link may be
left owing (`wz_keeps_writes`: `threads`, a link that keeps its rest, not the one-lock form);
every other build counts no send and reads `owed_to_read` as `owes_write`. RAM: one byte a face
in `SiteFacts`, wherever a link may keep its rest (`wz_link_owes`): in the room the struct's
alignment leaves beside the listening facts (`dialled`, `joins`, `crossing`) in a build that
listens, a word a face in one that keeps a rest and does not listen. Of the measured images the
peers listen and the client keeps no rest, so none grows.

Tests: `faces::tests::a_write_kept_by_a_waiting_send_goes_to_the_reader_as_the_last_lets_go`
(`wz-runtime-coop`), `tests::congestion::stalled_link::
a_blocking_publish_keeps_its_links_write_from_the_read_while_it_waits` (`wz-capi-coop`, a peer
that reads nothing).
