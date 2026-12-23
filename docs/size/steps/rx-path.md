# RX: the wait of a received message's read, against the reference's and zenoh-pico's

Status: 2026-12-23, step 1 on main (4.1), step 2 built (4.2) and read (4.2a), step 3 a design held
on that reading (4.3). Kind: structural replacement `RX`, of 3 steps. Lane: `rx-1222`. Register
rows: `deploy/size-steps/register/RX.toml`, `RX-2.toml`, `RX-3.toml`.

The receive cell of the multi-threaded pico C library was read on the measuring lane's reading of
2026-12-22: callgrind of the receiving thread with every inline chain resolved, the machine's own
counters, `strace -c` and `perf record` beside it. In user space wz spends fewer instructions a
message than the reference build. What it loses is kernel time, and the one difference the
reading names there is the wait: wz waits in `poll` once every two receives, the reference in
`epoll_wait` once every 32. This note reads the two waits line by line, names the structure that
takes the wait off the path of a link that keeps sending, the bodies it deletes, and the hypotheses
the rest of the kernel's share is to be verified by.

Figures: R is read off the code, M the measuring lane's reading, E an estimate. Lines of wz are of
`4d18f105836`; zenoh-pico is cited by an anchor in its file at the pinned version (1.10.2).

## 1. What was measured

| | |
|---|---|
| library | the multi-threaded pico C library of the release package's profile, core `48e09d74af`, its features those of `host-peer-ext-admin` (with `push-runs` and `concurrent-reads`), on Linux x86-64 |
| reference | the package's reference build (multi-threaded, batching on, `-O3`) |
| shape | one subscriber listening on TCP over loopback, one publisher, reliable and blocking, a batch of 2,048 B; payload 8 B (145.0 Pushes a frame) and 64 B (29.0 a frame) |

### 1.1 Per message (M)

| | wz 8 B | reference 8 B | wz 64 B | reference 64 B |
|---|---:|---:|---:|---:|
| callgrind Ir, the receiving thread | 150.2 | 568.1 | 223.1 | 595.6 |
| of it: socket read and wait | 5.3 | 2.1 | 26.2 | 10.2 |
| of it: batch taken apart | 3.6 | 2.9 | 18.0 | 14.3 |
| of it: the drive (pump, row turn) | 4.7 | 0 | 23.6 | 0 |
| instructions, user (counters) | 467.9 | 1,544.3 | 797.3 | 1,344.3 |
| instructions, kernel | 242.9 | 241.1 | 1,406.0 | 591.9 |
| cycles, user | 323.4 | 686.9 | 594.4 | 626.0 |
| cycles, kernel | 196.9 | 212.4 | **1,340.0** | **550.4** |
| L1i misses | 5.50 | 8.34 | 31.41 | 15.32 |
| `recvfrom` (strace) | 0.0069 | 0.0069 | 0.0353 | 0.0345 |
| `poll` | 0.0038 | 0 | **0.0176** | 0 |
| `epoll_wait` | 0 | 0.0002 | 0 | **0.0011** |
| `epoll_ctl`, `read` | 0 | 0.0001, 0.0001 | 0 | 0.0005, 0.0005 |

Both sides receive once a frame. `perf record` of the receiving thread at 64 B shows on wz's side
alone the wait's kernel path (`do_sys_poll` 1.2 %, `sock_poll` 1.3 %, `tcp_poll` 1.3 %, with
`fdget` and `fput`), and on both the ACK the receiver sends through the host's netfilter
(`nft_do_chain` 4.0 % on wz's side).

### 1.2 What the reading says

- The loss is the wait's, not the instructions'. Per message wz's user space wins at both sizes;
  the 64 B cycles of the receiving thread are 1.64 times the reference's, and the difference is the
  kernel's (1,340 against 550), user space level (594 against 626).
- wz goes back to its wait after every frame. A receive whose next frame is already queued saves the
  `poll`, one whose next frame is not yet queued pays it: at 64 B half the frames pay it. The
  reference reads its socket on before it waits and waits once in 32 receives.
- The frame's own layers (read, batch, drive) are 67.8 Ir a message at 64 B, 1,966 a frame, against
  the reference's 24.5 and 711: the pass that brings each frame (section 3) is paid once a frame.
- The image the size verdict calls `ship` is the Windows DLL of `host-peer-admin`. Its wait is the
  session's completion port, not `poll` (section 3.3); this reading is of Linux. What the step
  changes is the path between two receives, which both platforms share.

## 2. zenoh-pico's read and its wait, line by line

A peer's read task, one turn (`vendor/zenoh-pico/src/transport/unicast/read.c` @ `_z_fut_fn_result_t _zp_unicast_read_task_fn(void *ztu_arg, _z_executor_t *executor) {`).

| # | line | what it costs a turn (R) |
|---|---|---|
| P0 | `vendor/zenoh-pico/src/transport/unicast/read.c` @ `if (ztu->_common._state == _Z_TRANSPORT_STATE_CLOSED) {` | two loads: the transport's state and the session's mode |
| P1 | `vendor/zenoh-pico/src/transport/unicast/read.c` @ `bool has_peers = !_z_transport_peer_unicast_slist_is_empty(ztu->_peers);` | one load |
| P2 | `vendor/zenoh-pico/src/transport/unicast/read.c` @ `z_result_t read_res = _z_unicast_wait_peer_event(ztu);` | the iterator of the peers built on the stack, then the wait below |
| P2a | `vendor/zenoh-pico/src/system/unix/network.c` @ `FD_ZERO(&read_fds);` | the set cleared: 128 B written |
| P2b | `vendor/zenoh-pico/src/system/unix/network.c` @ `_z_socket_wait_iter_set_ready(iter, false);` | every peer walked, its mark cleared, its socket put in the set (`FD_SET`), the largest descriptor kept |
| P2c | `vendor/zenoh-pico/src/system/unix/network.c` @ `int result = select(max_fd + 1, &read_fds, NULL, NULL, &timeout);` | one `select`: the kernel walks the set, polls each socket and, when none is ready, sleeps |
| P2d | `vendor/zenoh-pico/src/system/unix/network.c` @ `bool is_ready = FD_ISSET(sock->_fd, &read_fds);` | every peer walked again, its mark set (`peer->_pending = ready;`) |
| P3 | `vendor/zenoh-pico/src/transport/unicast/read.c` @ `_z_transport_peer_mutex_lock(&ztu->_common);` | the transport's peer mutex for the walk of the peers |
| P4 | `vendor/zenoh-pico/src/transport/unicast/read.c` @ `if (curr_peer->_pending) {` | each marked peer read once: `_z_unicast_peer_read`, one `recv` into the transport's buffer, the stream's length read |
| P5 | `vendor/zenoh-pico/src/transport/unicast/read.c` @ `if (_z_unicast_process_messages(ztu, curr_peer, to_read) != _Z_RES_OK) {` | the batch handled; then `_z_unicast_handle_remaining_data` and `} while (message_to_process);`: every whole batch that receive left, with no wait and no receive between |
| P6 | `vendor/zenoh-pico/src/transport/unicast/read.c` @ `_z_zbuf_reset(&ztu->_common._zbuf);` | the buffer reset, the mutex let go |
| P7 | `vendor/zenoh-pico/src/transport/unicast/read.c` @ `return _z_fut_fn_result_continue();` | the turn ends; the executor runs the task again at once, and the next turn waits (P2) |

zenoh-pico's own read waits once a receive: every turn is one `select` and one `recv` a marked
peer, and it reads the socket on only for what one receive already brought (P5). On this cell
zenoh-pico is therefore not the bar; the reference build is, and it is structure (a) of section
4: a socket read on until it would block before the next wait (`epoll_wait` once in 32
receives, `epoll_ctl` only as links come and go).

## 3. wz's read and its wait, body by body

The read thread loops `Session::pump` (`crates/wz-capi-coop/src/engine/direct.rs` @ `fn pump(`).
Ir is the measured form's, 64 B, self, a message (M), and a frame (x 29.0).

### 3.1 The wait (once a pass)

| # | body | where | what | Ir a message | a frame | reference / zenoh-pico |
|---|---|---|---|---:|---:|---|
| W1 | `Session::pump` | direct.rs @ `fn pump(` | the loop of a wait and a turn, the seat held | 8.05 | 233 | the executor's turn / P0, P7 |
| W2 | `Session::pump_wait`, `Session::seat_wait` | direct.rs @ `fn seat_wait(` | the clock read; every face's due word read (`due_word::wait_value`), its entry kept beside the faces (`keep_beside_faces`, `put_face_entries`, `crates/wz-runtime-coop/src/faces/wait.rs`), the earliest due (`earliest_us`) | 13.77 (15.0 with calls) | 399 (435) | none / P2a, P2b |
| W3 | `wait_rows`, `AppWaits::wait_ready`, `PosixWaits::wait_ready` | `crates/wz-runtime-coop/src/faces/wait.rs` @ `pub fn wait_rows(`, `crates/wz-runtime-posix/src/net.rs` @ `fn wait_ready(&self, on: &mut [LinkWait], timeout_us: u64) -> usize {` | the look of no time first; then the wait over the entries | 1.76 (5.7) | 51 (165) | P2 |
| W4 | `poll_on`, `poll` | net.rs @ `fn poll_on<'s>(` | a `pollfd` written for each entry on the stack, one `poll`, the wakes found ready drained | 2.95 (3.9) | 86 (113) | P2c |
| W5 | `front_the_ready`, `mark_found`, `pass_reading` | `crates/wz-runtime-posix/src/lib.rs` @ `pub(crate) fn front_the_ready(`, direct.rs | the entries found ready moved to the front, the faces found put in the pass's set | in W3 | | P2d |

### 3.2 The turn that takes a frame (once a pass)

| # | body | where | Ir a message | a frame | reference / zenoh-pico |
|---|---|---|---:|---:|---|
| T1 | `turn_rows`, `walk_rows`, `row_turn` (`step_due`, `step_owed`, `walk`, the look's test), `tell_facts`, `arm_pump` | direct.rs @ `fn row_turn(` | 11.38 | 330 | P3, P4's walk of the peers |
| T2 | `walk_read`, `FaceRead::walk_beside`, `through_rx`, `walk_rx`, `run_rx` | `crates/wz-session-core/src/face_read/walk.rs` @ `fn run_rx<` | 4.14 + 5.3 | 120 + 154 | P4 |
| T3 | `PumpRx::take_held`, `take_input_now`, `take_or_lose`, `take_input` and its `OnUnit` | `crates/wz-runtime-coop/src/session_drive.rs` @ `fn take_input<` | 6.72 | 195 | P4 |
| T4 | `StreamFlow::receive` (`front_of`, `read_room`, the stream's `try_read`, `recv`) | `crates/wz-runtime-coop/src/stream_link.rs` @ `fn receive(&self, mut f: OnUnit<'_>) -> bool {` | 8.09 + 2.2 | 235 + 64 | P4's `recv`, P5 |
| T5 | `InputTurn::datagram` to `walk_records_in_place`, and `DirectSink::walk_lent`'s part a frame | `crates/wz-session-core/src/drive.rs`, direct.rs @ `fn walk_lent(` | 5.35 + 12.6 (E: the slope of its self over the two sizes) | 155 + 365 | P5 |
| | **read, batch and drive, the frame's layers of section 1.1** | | **67.8** | **1,966** | reference **711** |

Why a pass takes one frame of a link that keeps sending (R, at `4d18f105836`):

- The receive's own loop over batches (`Asked::ReadOn`) goes on only where the sink runs on, and
  the engine's sink does not after a unit that called the program
  (`crates/wz-capi-coop/src/engine/direct.rs` @ `!core::mem::take(&mut self.loud) && self.reads_on()`):
  a frame of samples is a take of its own, and whether a second follows is the walk's run's.
- The run went on past a unit only while the link's buffer held a whole one
  (`FaceRx::holds_whole_unit`), by a rule written for fairness: a stream whose read filled its
  buffer holds the part of a batch whose rest is in the stack, and the walk ended there rather
  than read one peer's stream for as long as that peer sends.
- That input is held all the same (`StreamFlow::input_held`: a part behind a read that filled the
  buffer), so the next pass does not wait for it: it pays the pass (W1, W2, T1 to T3) and not the
  `poll`. The `poll` is paid after a read that took all the stack held, half the frames at 64 B.

### 3.3 The waits a host already registers once

- Linux and macOS: a kernel set registered once (`crates/wz-runtime-posix/src/net/ready.rs`,
  `epoll` and `kqueue`, level-triggered) exists for the read team's owners (`wz_owners`,
  `concurrent-reads`), not for the seat: the seat's wait is W2 to W5 in every form.
- Windows (the `ship` image): `WindowsWaits::wait_ready`
  (`crates/wz-runtime-posix/src/windows/mod.rs` @ `fn wait_ready(`) dequeues the session's completion
  port, which holds each socket's posted read (`posted-reads`); a socket is registered with the port
  once. There the wait is no `poll`, but it is still one wait and one pass a frame.

## 4. The structure, and the cells

The two textbook forms of a wait that costs nothing on a link that keeps sending:

- (a) a ready socket is read until it would block, and only then is the reader's set waited on;
- (b) the set is registered with the kernel once (edge-triggered `epoll`), so a wait names no
  socket anew.

(b) without (a) still waits once a frame, cheaper; (a) takes the wait itself off a busy link's path
on every platform, the completion port's included, and leaves (b) the waits of a quiet link. RX is
(a) first, and (b) only where step 1's reading still shows the wait.

### 4.1 RX step 1: a walk's run reads on while its link holds input, to a bound

The run of a walk goes on while the link holds input (`FaceRx::takes_on`, provided as
`holds_input`), up to `RUN_UNITS` (32) units a walk: a stream whose read filled its buffer is read
on from its stack in the same walk, with no pass and no wait between two of its frames. The
answer the run asks is the one a wait already asks (`holds_input`), so the link's second answer
(`holds_whole_unit`) goes from every link.

- Fairness, as `holds_whole_unit` was written for: a run takes at most 32 units, then the next
  face's turn follows; what it leaves is held input, which the next pass takes with no wait. A
  group's step keeps its own bound (`StepWalk::holds_whole_unit`, the step's reads).
- A datagram link answers as before: its held input is the datagram it holds, whole.
- No clock between two receives of a walk (`receive-step.md` D1): a due that comes meanwhile is the
  next walk's, which the link's due word makes owed at once; a buffer is read in microseconds
  against a lease of seconds.
- A buffer a sample still shares (`wz_links_lent`) is read only in room no sample holds; the
  compaction rule (`Front::Partial`) is unchanged.
- On the completion port, a posted read that completed is held input
  (`StreamFlow::input_held`), so the run takes it in the same walk; one still standing ends the
  run, and the port's wait follows. Checked by the Windows tests of the read and the close.

Deletes: `SessionDatagramLink::holds_whole_unit` and its forwards (the three of the references and
boxes, `LinkBody`, `OwnedLink`, the newtype of the session drive), `StreamFlow::holds_whole_unit`, and
the two receives' answers (`PumpRx` and the engine's `LinkRx` as `FaceRx`); `FaceRx::holds_whole_unit`
becomes `FaceRx::takes_on`. `read_on` and `Asked::ReadOn` stay: a sink that calls nothing of the
program (declarations, keep-alives) still reads on inside one receive.

Target: the pass between two frames of a run gone where the read filled the buffer, W1, W2 and T1
to T3 once a run of up to 32 frames in place of once a frame (at most 1,467 Ir a frame of the
filled half at 64 B, E). The `poll` after a read that took all the stack held is not this step's:
it stays (E: 0.0176 a message), and section 4.1b reads it.

### 4.1a The run's bound: where 32 comes from, and the longest wait it makes

Where it comes from. `RUN_UNITS` = 32 is neither a count read off a build nor a proven bound. It is
the ratio the measuring lane read on the reference build at 64 B, one wait in about 31 receives
(`recvfrom` 0.0345 against `epoll_wait` 0.0011 a message, section 1.1), taken as the order a run
must reach for a link that keeps sending to pay one wait for that many frames. It is a parameter
of step 1 judged on step 1's reading: where runs reach it and the wait is still paid, or a face's
latency grows, it moves. It is not made a build option, since nothing but this run reads it.

The longest wait it makes (R; E where marked):

- In units. A walk's run takes at most 32 units of one face (`run_rx`), the units already in the
  link's buffer included; before step 1 a run took every whole unit the buffer held, which a
  buffer of small batches made more than 32. A pass walks each face once, so a face waits at most
  32 units of each face walked before it in that pass.
- In bytes. A stream's unit is one batch, at most 65,535 B behind its length
  (`STREAM_RX_CAPACITY`, 65,537 B), so a run reads at most 32 x 65,535 = 2,097,120 B of one peer
  before the pass goes on; before step 1, at most one buffer, 65,537 B.
- In time, without the program. The decode and hand of a message is 223 Ir at 64 B (section 1.1):
  a full batch of 64 B messages, about 1,000 of them, is about 223,000 Ir, and a run of 32 such
  batches about 7.1 million Ir, about 2.4 ms at 3 GHz (E). With the program, the time its callbacks
  take adds to that unbounded by wz, as zenoh-pico runs the callbacks of what one receive brought
  before it reads again.
- Against the lease. Nothing is served between two units of a run (no clock is read), and a due
  that comes in a run is the next walk's, which the link's due makes owed at once: a lease is
  judged, and a keep-alive leaves, at most one run late. The pico interface's lease is 10,000 ms
  (`PICO_LEASE_MS`) and zenoh-pico sends its keep-alive at a third of it, 3,333 ms
  (`vendor/zenoh-pico/cmake/feature_config.cmake` @
  `set(Z_TRANSPORT_LEASE_EXPIRE_FACTOR 3 CACHE STRING "Default session lease expire factor.")`):
  a run of about 2.4 ms (E) is under 0.1 % of that interval. A program whose callbacks hold a run for a keep-alive's
  interval holds the read as long under zenoh-pico too.

Not this step's: the multi-threaded engine of `wz-runtime-tokio` (`PushedRx` in
`crates/wz-runtime-tokio/src/session_glue.rs`) implements `FaceRx` and takes the provided
`takes_on`; that engine was retired, and what is left of it is named here and not read.

### 4.1b RX step 1b, on step 1's reading: one read before the wait (not taken, 4.1c)

A run that ends at a read that took all the stack held tries the stack once more before the pass
ends, the textbook's read until it would block: where the sender wrote meanwhile the `poll` goes,
where it did not the try costs one `recvfrom` that finds nothing (`EAGAIN`). Which is cheaper is
H1 and H2 of section 5 at the sender's rate: taken only where step 1's reading shows the `poll`
still paid with the stack holding a frame by the time the run ends.

### 4.1c Step 1's reading

d9's reading of `1215a563088` against `4d18f105836`: the receiving thread's Ir a message
150.2 -> 147.3 at 8 B and 223.4 -> 205.1 at 64 B, the pass's bodies (`seat_wait`, `row_turn`,
`pump`, `walk_read`) about half; `recvfrom` and `poll` a message unchanged, kernel cycles and
throughput within noise. Bytes against `6bbdaf8370e`: nostd 0, pdef -16, api -16, ship -48, RAM 0.

The `poll` is not where section 3.2 put it. `strace` of the receiver at 64 B reads
`recvfrom(2048) = 2048`, `recvfrom(2024) = 2024`, `poll` = ready, over and over: 99.9 % of the
receives before a `poll` filled their room, 0.03 % found nothing. The pooled buffer (4,072 B) is
filled by two reads ending on a batch's end; its batches are handed over, the buffer spent to its
end goes back to its pool (`held` = 0), and with it the one mark that said the read filled the
buffer (`Behind::Part` with `held == len`): the link answers no input, and the pass waits, on a
socket that still holds the next frames. The reference reads 64 receives before it waits. So step
1b (a read before the wait) is not taken: the read it would add is the one the wait already finds
ready.

### 4.2 RX step 2: a link that read its room full reads again before it waits

A socket's readiness is read off its last read, as an edge-triggered wait is consumed: a read that
filled the room it was given leaves the stack's `more` raised, a read short of its room or one
that found nothing lowers it, and only a link whose `more` is down is waited on. The mark is the
one the link had (`StreamFlow::input_held`'s part behind a filled read), kept where it was lost:
`Behind`'s `Part` and `Whole` carry `more`, one byte as before, set by the receive's read
(`n == asked`) and carried across receives that read nothing, so a buffer handed back to its pool
keeps what its last read said. The comparison `held == len` goes; no field and no state is added.
With step 1, the walk's run takes the next frames of such a link at once, up to `RUN_UNITS`.

On the completion port (the `ship` image) the rule is the same and needs no code of its own,
in either of its two reads (`StreamFlow::read_room`). A link over a pooled buffer (the listener's
links) reads in the call (`try_read`): a read that filled the buffer raises `more` and the run's
next receive reads again with no dequeue of the port; one that finds nothing lowers it, and the
wait is the port's. A link over a buffer of its own posts its read (`posted::read`): a read that
completes in the call filling its room (`Posting::InPlace`) raises `more`, and the run's next
receive posts the next one at once, taken in the same walk where it completes in the call; one
that stands (`Posting::Pending`) lowers `more`, and the port's dequeue, that host's `poll`,
waits for its completion. Both are pinned on any host by the test stream that completes posted
reads (`stream_link::tests::a_posted_read_that_filled_its_room_holds_input_until_one_stands`,
`a_pooled_posted_link_that_read_its_buffer_full_holds_input`).

Target: `poll` a message at 64 B from 0.0176 toward one in many receives (the reference: one in
64 at its 2 KiB reads); each wait `poll` saved is a pass and a kernel entry. Risk: a stack that
holds exactly the room a read filled costs one read that finds nothing (`EAGAIN`) before the wait,
at most one a wait.

### 4.2a Step 2's reading

d9's reading of `bd94d430850` against `eb3ab692ba4`: where the receiver lags (callgrind, `strace`)
the `poll` all but goes, one in 1,226 receives at 64 B against the reference's one in 64, and the
receiving thread's Ir a message is 147.4 -> 141.6 at 8 B and 205.9 -> 176.5 at 64 B. Natively the
receiver is ahead of its publisher: a receive takes one batch (2,036 B) and finds the socket empty
after it, so `poll`/`recvfrom` stays 0.9 to 1.0 on both tips; that `poll` waits for the next
batch and is no step of this note's. The read that finds nothing after a filled one (`EAGAIN`) is
0.1 to 0.8 % of the receives, at most 4.6 cycles a message by an upper bound of its cost read off
native counts a hybrid CPU's scaling inflated, so a bound still. Received
equals put on every run: throughput and the cycles a message are the publisher's to set
(`tx-sys.md`).

### 4.3 RX step 3, on step 2's reading: the seat waits on the kernel's set

Held, on step 2's reading (4.2a): natively the `poll` left waits for a batch not yet sent, which
no set saves. The design below stands for a reading of many links that still waits often.

The cell is the wait a pass makes where a pass still waits: W2's entries put for every face, W4's
`pollfd` written for each and the `poll` that walks them, W5's walk of what it found (section
3.1: 13.77 + 1.76 + 2.95 Ir a message at 64 B before step 1, a frame 399 + 51 + 86). Each is paid
again every wait and grows with the faces, as zenoh-pico's peer mode pays P2a to P2d every turn
(`FD_ZERO`, an `FD_SET` and an `FD_ISSET` a peer, `select` walking the set); its client mode
waits on nothing and blocks in its `recv`. The reference registers a socket once and waits on
`epoll_wait`, which answers the ready alone. Not a step until step 2 is measured: where step 2
leaves a wait once in many receives, what step 3 saves is that share of a few hundred Ir a wait.

**The structure.** On a host whose kernel makes a set (`LinkWaits::makes_ready_sets`: Linux,
Android and macOS, `crates/wz-runtime-posix/src/net/ready.rs`), the seat holds the session's
sockets in one set made at the open, as the read team's owners hold theirs
(`crates/wz-capi-coop/src/engine/owners.rs` @ `if !set.hold(on, base.wrapping_add(self.at), false) {`):

- a face's socket is held as its link is attached (`ReadySet::hold`, the face's row its key) and
  let go as the link goes (`ReadySet::let_go`); a port's and a group's sockets as theirs are;
- what a face is waited on for is changed only where it changes (input; input or room; room alone
  for a read stopped for room; nothing for a face that waits for a buffer), one `epoll_ctl` a
  change, as `direct.rs` @ `if owes != owned.room && set.hold(` does for an owner's;
- the wait is `ReadySet::wait`: the keys found ready are the rows the pass turns, with no entry
  put and no walk of the faces; a face that holds input already waits for nothing, as now
  (`FaceEntry::Holds`); the due words and the earliest due stay (W2's timers), and so does the
  look for what the set cannot hold (a program's link, `WaitOn::AppLink`), bounded as now;
- the session's wake is the set's own (`ready.rs`'s `SetWake`, held in the set as it is made):
  one descriptor, not put beside the rows each wait (`wait_bound`'s `beside`).

Level-triggered, as `ready.rs` is: the seat and the owners wait through one body. Step 2's rule
reads readiness off the last read and would let an edge-triggered set stand, but a second
registration body for the seat alone is the second body this replacement removes; not taken.
Windows is this structure already (`WindowsWaits::wait_ready`, a dequeue of the session's port).

**Allocation and RAM.** The set is made at the open (`epoll_create1` and the wake's
`epoll_ctl`) and allocates nothing after it. The seat holds it by value, the host's type as
`LinkWaits::Wake` is (an associated type), not the owners' `Box<dyn ReadySet>` under `alloc`,
so a form with no allocator has it. RAM: the set's descriptor in the session (4 B, in the wake's
row where it fits), against the wait rows the open reserves a face (`WaitRows::reserved`, one
`LinkWait` a face), which a host with a set reserves for its non-socket entries alone. The stack
of a wait: the set's events (`EVENTS` = 32, 12 B each on x86_64 Linux: 384 B) in place of `WaitSet`'s
64 `pollfd` (512 B).

**Deletes**, on hosts that make a set, in the step that moves the last of their callers: `poll_on`
and its `WaitSet`/`NO_FDS`, `PosixWaits::wait_ready`'s walk (`front_the_ready` stays for Windows),
the seat's `put_face_entries` for faces whose socket is held, and `wait_bound`'s wake put each
wait. Their callers are the seat's pass, the open's wait (`wait_rows` is the open's too) and the
ports' and groups' waits: a step that moves some and leaves `poll_on` beside the set for the rest
is the old path left beside the new, which this replacement does not land as finished. Hosts
without a set keep `poll_on` as their one wait.

**Risks.** A face that waits for a buffer and stays held for its input is answered by every wait of
a level-triggered set: a spin; its interest goes to nothing until the buffer comes back
(`Session::buffer_back`), one `epoll_ctl` each way. A descriptor closed and its number taken by
a new socket before `let_go` is answered under the old row's key: the let-go is made before the
close, which the step reads off the owners' let-go (`owners.rs` @ `set.let_go(on);`) before it
copies it. `epoll_ctl` a face's change costs about one
`poll` entry's walk in the kernel; a face that flips between input and room every pass would pay
it every pass (read from `strace -c` at the step).

**Target**: the wait's Ir a message at 64 B, W2 to W5 less the due words, to the `epoll_wait` and
the keys found; `poll` 0, `epoll_ctl` a message about 0 on a steady link. Bytes, judged at the
replacement's end against step 2's tip.

### 4.4 Not this note's

The read of a Push in the `ship` form (no `push-runs`: `hand_lent_push_held`, `lend_push`,
`SessionTables::pin`, `call_pinned`, `rx-per-message.md` W8 to W15) was not on the measured path
and is not a cell here; the measuring lane reads that form apart.

## 5. Hypotheses to verify: the rest of the kernel's 1,340

The kernel's share at 64 B was not divided: the host gives no tracefs, so no `syscalls:*` event
counts the calls outside strace. Each hypothesis names its reading, none of which needs tracefs.

| # | hypothesis | what it predicts | how it is read |
|---|---|---|---|
| H1 | the `poll` call itself (`do_sys_poll`, `sock_poll`, `tcp_poll`, `fdget`/`fput`) | its share falls with the waits a message, about 0.0176 to under 0.0011 | `perf record` of the receiving thread before and after step 1: the share of the `poll` path's symbols |
| H2 | the reader asleep and woken once a wait: a wait that finds nothing queued sleeps, and the sender's next write wakes it (`psi_group_change`, the scheduler's switch) | voluntary context switches a message fall with the waits | `perf stat -e context-switches,cpu-migrations` per thread (software events), or the thread's `voluntary_ctxt_switches` in `/proc` before and after a run |
| H3 | the ACKs: a reader that drains the socket at once leaves the window open, so the stack sends a window update or a quick ACK more often, each through the host's netfilter (`nft_do_chain`) | segments sent by the receiver a message above the reference's; falls when the reader drains in larger takes | `nstat -az` deltas over a run: `TcpOutSegs`, `TcpExtDelayedACKs`, `TcpExtTCPPureAcks`, `TcpExtTCPHPAcks`, a message |
| H4 | the size of a receive: wz asks the room to its buffer's end, the reference its window; a smaller take costs a call and a copy setup more a byte | bytes a `recvfrom` | `strace -e trace=recvfrom -o` of a short run, the returned sizes; equal counts a message (1.1) already say level |
| H5 | the instruction cache: the pass around a frame runs through more bodies than a message does (L1i misses 31.4 against 15.3 at 64 B) | L1i misses a message fall with the passes a frame | `perf stat -e L1-icache-load-misses:u` per thread before and after step 1 |

H1, H2 and H5 move with step 1; H3 and H4 are the host's stack and the receive's size, which step 1
does not change, and are measured before and after it so that what is left is named.

## 6. Bytes

Step 1 folds two loops into the receive's and deletes a method of every receive the walk reads; it
adds a read of the socket to the receive's loop where every form already reads for a partial
batch. E: -200 to +150 B an image. Each step is measured on the four images (nostd, pdef, api,
ship) by the coordinating session and its figure written in the register row; at the replacement's
end every image is at or under its base and no RAM is added (no field, no buffer).

## 7. Before code

- The owners of the bodies step 1 touches are asked first: `run_rx` is `receive-step.md`'s (lane
  `decl`), the stream's receive `stream-read.md`'s, the pass PC-4's (`pass-cost.md` 3.4).
- The reading of step 1 is the same shape as section 1 at 8 B and 64 B, with `strace -c`, the
  counters of H2 and H5 and the `nstat` deltas of H3, before and after.

## 8. Risks

- A walk that reads on holds the seat for one buffer more on a busy link: a face behind it waits for
  one buffer's work, the bound a larger single receive has.
- A sender that writes a batch at a time slower than the reader drains still leaves the reader
  waiting once a batch: (a) saves the wait only while something is queued. That case is H2's: the
  wait is then idle time, not lost work.
- The release form's repeat (`push-runs`) judges a frame's Pushes per frame: a walk of many frames
  keeps its stretch per frame, as now.
