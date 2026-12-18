# A message's fixed cost on a stream: the put and the receive by stage against zenoh-pico

Status: reading and design, 2026-12-15, on `ab4326af10`. Nothing here was built, run or
measured by this lane. Every attribution is marked: **R** read from the code, **E** an estimate counted from
the code (not a measurement), **L** a figure an earlier run read (the note it is in). The measurements that
decide each design are section 5's; the main session runs them.

The question: what a put of 8 bytes costs from the program's call to the socket's write, and what a received
one costs from the socket's read to the program's callback, on the build the release ships for a host (the
pico C ABI on the cooperative engine, `os-host`, the multi-threaded arm, the capabilities of
`configs/profiles/host-peer-ext-admin.conf`: `face-send-places`, `rest-puts`, `window-joins`,
`push-runs`, `rx-key-plans`, `concurrent-reads`, `reader-never-waits`), against zenoh-pico 1.10.2
(`vendor/zenoh-pico`) built at its CMake defaults; and which structure takes the fixed part a message
pays on the throughput cells (`tcp/*/thr/{8,64,1024}`, `msgs_per_s` and `cpu_ns_per_msg`).

## 1. The put, by stage

The probe's loop is `z_bytes_clone` of one payload and `z_publisher_put` with no options
(`scripts/host-bench/perf_probe.c`, the pub role). One link, one subscriber, the write filter active.

| stage | zenoh-pico | wz | copies | locks and atomics a put (P; W) | allocations (P; W) |
|---|---|---|---|---|---|
| payload | `z_bytes_clone` copies the slice vector and takes a count (`vendor/zenoh-pico/src/collections/bytes.c` @ `return _z_arc_slice_svec_copy(&dst->_slices, &src->_slices, true);`), dropped after the send | the clone reads on where the bytes lie (`docs/design/one-message-paths.md`, P1) | 0; 0 | 2 RMW (count in, out); 0 | 1 + 1 free; 0 |
| session and filter | `vendor/zenoh-pico/src/api/api.c` @ `_z_session_rc_t sess_rc = _z_session_weak_upgrade_if_open(&pub->_zn);`, the filter's flag | the life's word and `write_unlinked` (`PlainPublisher::publish_stated`, `crates/wz-capi-pico/src/pubsub.rs`), the prepared put's slot read with nothing of the session taken (`Session::put_prepared`, `crates/wz-capi-coop/src/engine/push/put.rs`) | 0; 0 | 2 RMW (weak upgrade, drop, **E**); loads | 0; 0 |
| the send's hold | the transmit mutex (`vendor/zenoh-pico/src/transport/common/tx.c` @ `ret = _z_transport_tx_mutex_lock(ztc, cong_ctrl == Z_CONGESTION_CONTROL_BLOCK);`) | the face's send place tried (`Session::on_one_face`, `crates/wz-capi-coop/src/engine/direct.rs`), the conduit tried (`TxRoute::one_step`, `crates/wz-session-core/src/transport_tx.rs`), the link's driver held and its ring reserved and published (`TxRoute::send_on_ring`) | - | 1 lock pair; 3 to 4 lock pairs and the sender flag's two relaxed stores (**E**) | 0; 0 |
| frame and encode | `vendor/zenoh-pico/src/transport/common/tx.c` @ `static z_result_t _z_transport_tx_send_n_msg_inner(`: the frame header and the message encoded into the transport's one buffer | the frame written from the publisher's head into the ring's record in one walk (`SessionLinkActions::push_in_one_step`, `crates/wz-session-core/src/session_actions.rs`) | 1 (payload into the buffer); 1 (payload into the record) | - | 0; 0 |
| the write | `vendor/zenoh-pico/src/transport/common/tx.c` @ `static z_result_t _z_transport_tx_flush_buffer(`, then `vendor/zenoh-pico/src/link/link.c` @ `z_result_t _z_link_send_wbuf(`: one `send` | the ring's first record written by one `send` with the link's transmit hold (`StreamFlow::write_owed`, `crates/wz-runtime-coop/src/stream_link.rs`; `PosixTcpSocket::write`, `crates/wz-runtime-posix/src/stream.rs`) | 0; 0 | - | 0; 0 |
| thread | the caller's | the caller's; no other thread is woken by a put (**R**) | | | |

What closes a frame. Batching off: each put is a frame and a `send` of its own on both sides. Batching on
(`zp_batch_start`): the put is appended to the open frame (zenoh-pico under its transmit mutex; wz with
`window-joins` under the face's place and the conduit, `Session::joined_window`), and the frame leaves
when the next message does not fit (`vendor/zenoh-pico/src/transport/common/tx.c` @
`static z_result_t _z_transport_tx_batch_overflow(`; wz's send place
alike), at a flush, at the window's stop or for an express message. Neither sends on a timer. Both open at
a batch of 2,048 bytes (`vendor/zenoh-pico/cmake/feature_config.cmake` @ `set(BATCH_UNICAST_SIZE 2048`);
wz's transmit ring holds one batch a link (`LINK_TX_SLOTS`, `crates/wz-capi-coop/src/arena.rs`), as
zenoh-pico keeps one write buffer a transport.

Instructions a put (**L**, `docs/design/one-message-paths.md`, P6, the release library's profile, both sides
built by the pinned compiler, main `b7a12b4b06`, 2026-12-18): an unbatched put 1,987 against zenoh-pico's
2,227, a put of a window of 16 1,655 against 1,640 (`docs/size/steps/s3-6-put-lane.md` 8.1). The user part
of a put is no longer where wz loses to zenoh-pico.

## 2. The receive, by stage

| stage | zenoh-pico | wz | syscalls | copies | locks and atomics | allocations |
|---|---|---|---|---|---|---|
| wait | one `select` over the peers (`vendor/zenoh-pico/src/transport/unicast/read.c` @ `return _z_socket_wait_readable(&iter, Z_CONFIG_SOCKET_TIMEOUT);`) | the reader's seat (`concurrent-reads`: Leader/Followers, `docs/design/receive-one-reader.md` 8.4), one `poll` on the faces' wait set | 1 a wake; 1 a wake | | P the peers' mutex a wake; W the seat and the face's read slot a wake (**R**) | 0; 0 |
| read | one `recv` into the transport's buffer of one batch (`vendor/zenoh-pico/src/transport/unicast/transport.c` @ `ztu->_common._zbuf = _z_zbuf_make(zbuf_size);`); a frame cut by the end of the read copied into a buffer of its own (`vendor/zenoh-pico/src/transport/unicast/read.c` @ `peer->flow_buff = _z_zbuf_make(peer->flow_curr_size);`) | one `recv` with `MSG_DONTWAIT` into the link's buffer of one batch (`StreamFlow::receive`), each whole frame lent where it lies; a cut frame moved to the front before the next read | 1 a wake; 1 a wake | P the cut frame; W the cut frame's move | | P 1 + 1 free a cut frame; W 0 |
| frame | `vendor/zenoh-pico/src/transport/unicast/rx.c` @ `z_result_t _z_unicast_handle_transport_message(`, the frame's SN | the frame's walk (`walk_lent_repeats`, `crates/wz-session-core/src/driver_loop.rs`) | | | | |
| key and subscribers | the key from the wire expression, the session's mutex, the subscriptions intersected and gathered into a counted vector (`vendor/zenoh-pico/src/session/subscription.c` @ `static z_result_t _z_subscription_get_infos(`) | a Push that repeats one of the four the read keeps is known by its bytes before the payload; no key read, no row matched, no lock (`push-runs`, `crates/wz-capi-coop/src/engine/push/repeats.rs`); a miss resolves through the key's plan (`rx-key-plans`) | | 0; 0 | P 1 mutex pair and the vector's counts; W loads a Push (closed, rows' moves, owed let-goes), and a call begun and ended on the row a run | P the vector and the key's text where an alias names it (**R**); W 0 |
| callback | the sample built on the stack, the callback | the sample viewed where it lies (`Session::hand_subscriber`) | | 0; 0 | | 0; 0 |

A run (`Session::hand_stretch`) covers the Pushes of one frame: the call on the row is begun once a run and
ended at the frame's end (the module's header in `repeats.rs`). Batching off, a frame holds one put, so a
run is one message and the call is begun and ended for each.

## 3. Where the fixed cost a message lies

The last per-side split of the two arms on Linux (**L**, `docs/design/perf-cells-linux-1209.md` 2.1,
zenoh-pico's figures, ns a message):

| cell | publisher user | publisher kernel | subscriber user | subscriber kernel |
|---|---:|---:|---:|---:|
| tcp off thr 8 | 772 | 2,610 | 1,098 | 1,938 |
| tcp on thr 8 | 214 | 2 | 246 | 9 |

1. **Batching off, 8 and 64 bytes: the system calls.** Each put is one `send`, and a subscriber that reads
   faster than the puts come wakes for each frame: one `poll` and one `recv` a message (0.99 reads a
   message, **L** 1209 2.1). The kernel's part is 4.5 of the 6.4 us a message costs both sides; the
   publisher's `send` carries the subscriber's wake. Both libraries pay this the same: one frame a put and
   one wake a frame. No change of the user path moves the throughput past the `send`'s 2.6 us.
2. **Batching on, 8 and 64 bytes: the user path, then the hold and the run.** A 2,048 byte batch holds about
   140 eight-byte puts, so the `send` is about 18 ns a put. What is left is the put's appending and the
   receive's walk. wz's put takes the face's place and the conduit (two lock pairs, **E**) where zenoh-pico
   takes its mutex once.
3. **1,024 bytes, either batching: one frame a message.** A 2,048 byte batch holds one 1,024 byte put and
   not two, so batching on writes a frame a put as batching off does: one `send` a message, and on the
   subscriber one `recv` for one or two messages. The size of the batch, not the path, is the cost.

So the fixed part a message pays is the system calls of a frame wherever a frame carries one message
(batching off, and every 1,024 byte cell), and the holds of the put where a frame carries many.

## 4. The designs

Each keeps what reaches the peer byte for byte, adds no wait to a message the program did not put inside a
window, and takes its memory at the open.

### T1. Frames of one window written by one send

**What.** The link's ring holds more than one batch (`LINK_TX_SLOTS` > 1). Inside the program's batch
window a full frame is published to the ring and not written; the ring writes what it owes in one `send`
of its contiguous span (two, across its wrap, or one `sendmsg` of two parts) when the window is flushed or
stopped, when an express message is sent, or when the ring has no room for the next frame. Outside a window
nothing changes: a frame is written as it is published. zenoh-pico sends each full batch at its overflow
(`vendor/zenoh-pico/src/transport/common/tx.c` @ `static z_result_t _z_transport_tx_batch_overflow(`); the window is the program's statement that the
messages in it may leave at its flush, which this keeps.

**Cells.** `tcp/on/thr/1024` (one `send` a message to one a ring's span: with 32 batches of 2,048 bytes,
one a 31 messages), `tcp/on/thr/64` (one a 30 to one a 960), `tcp/on/thr/8` (18 ns a put to under 1).
**Estimate (E).** `tcp/on/thr/1024` publisher from about 3 us a message to about 0.6 us; its throughput then
bounded by the receive (T2). `tcp/on/thr/64` about 85 ns a put off a put of about 450. The resident set grows
by the ring's pages the window touches (64 KiB a link at 32 batches): the ring's length is a limit of the
build's (a new limit beside `LINK_TX_SLOTS`), one where the pico preset is built, so the MCU images do not move.

### T2. A receive of several batches

**What.** The link's receive buffer holds several batches, and a `recv` reads what the stream holds up to
its end; the frames in it are lent where they lie, as one batch's are now. zenoh-pico reads one batch's
length at most. **Cells.** the subscriber's side of `tcp/*/thr/1024` (one `recv` for one or two messages to
one for 60) and of every cell whose subscriber falls behind. **Estimate (E).** about 0.5 to 1 us a message
off the subscriber at 1,024 bytes. A pooled buffer (a build that listens) keeps the bound of a unit it reads
the rest of (`StreamFlow::room_end`).

### T3. A batch kept open while its link is backed up

The design of `docs/design/backed-up-batch.md`, not built: outside a window, a put on a link whose ring owes
the stream joins the open frame, which leaves with the next write the stream takes. **Cells.** `tcp/off/thr/*`
only where the subscriber is the slower side; where the publisher is (section 3.1), the stream is never
backed up and nothing joins. **Estimate.** none until a reading shows which side is slower.

### T4. One hold a put

**What.** In the form of each face's own place, the face's place is the only sender of its conduit and its
ring's producer: the conduit's try and the ring's hold taken under it are a second and third take of what
the place already holds alone. The conduit's state and the ring's producer side become the place's own
columns, written under the place. **Cells.** `cpu_ns_per_msg` of `tcp/on/thr/{8,64}` and every unbatched
put. **Estimate (E).** two lock pairs a put, 30 to 50 ns.

### T5. A run over the frames of one read

**What.** A run's call stays begun past the frame's end while the next frame of the same read starts with a
Push it repeats; it ends where it ends now otherwise (the rows' moves, a let-go owed, a record that is not
such a Push, the read's end). **Cells.** the subscriber's side of `tcp/off/thr/*`, where a frame holds one
message. **Estimate (E).** the call's begin and end a message, two read-modify-writes and their loads, 20 to
40 ns.

### T0. A frame the link keeps open without a window (a policy)

At batching off a frame is one put and one `send`, and a subscriber faster than its publisher wakes once a
frame: none of T1 to T5 moves that. Fewer system calls a message there need a frame of more than one put
the program did not open a window for. The form that adds no wait to any put is T3, which joins only while
the stream is backed up. The form that does is a session policy (`tx-link-batch`, a name to fix with the
policy's row): outside a window a put joins the frame its conduit keeps open, and the frame leaves when the
next message does not fit, at a flush or a window's stop, for an express message, before a Control frame,
and when the session's timer for it comes, a bound the policy states (at most a millisecond), whichever is
first. The timer is a row of the session's timers (`TransportTimers`), read by the read task as the lease
is. zenoh-pico sends each put outside a window at once, so the policy's default is off by the rule that a
session behaves as zenoh-pico's until the program states otherwise; whether a profile the release ships
states it is the owner's.

**Cells.** `tcp/off/thr/{8,64}`: one `send` a put to one a frame (about 140 eight-byte puts at 2,048 bytes),
and with T1 one a ring's span; the subscriber's wakes with them. **Estimate (E).** the publisher's 2.6 us of
kernel time a put to about 20 ns, so `tcp/off/thr/8` reads as `tcp/on/thr/8` does (about 3 million
messages a second on the last reading of that cell, **L** 1209). The round trip cells are not moved where the
policy is off; where it is on, a put that waits for an answer leaves at the timer at the latest, so a
round trip of a program that opens no window pays up to the bound on each leg.

## 5. Measurements that decide each

From the repository root through `bx`; each design's step against its base on one host, the trees
alternated.

- **M0, the calls a message.** `PICO_CMP_BATCH=1 scripts/pico-compare.sh profile 1024 200000` and the same
  at 8 and 64, then without `PICO_CMP_BATCH`: `send` and `recv` a message on each side, P and W. Decides
  section 3's reading of 1,024 bytes and of batching off; T1 and T2 are read by it.
- **M1, which side is slower at batching off.** `scripts/pico-compare.sh tids 8`: each side's threads and
  CPU. Decides whether T3 has a cell.
- **M2, the instructions a put and a receive.** `bx --command pico-opcount` (put, batched and not) and
  `scripts/pico-compare.sh subprofile 8`, each step's tip against its base: T4 and T5, refused when not
  lower.
- **M3, the cells.** `PICO_CMP_PERF_TRANSPORTS=tcp PICO_CMP_PERF_WORKLOADS=thr,rtt scripts/pico-compare.sh
  perf 3 8,64,1024`: `msgs_per_s`, `cpu_ns_per_msg` and `cpu_ns_per_msg_sub` of each step, and the round
  trip and resident set rows held where they were.

## 6. Tests, each red before its change

- T1: inside a window, the frames past the first are written by one `send` at the flush (a stream stand-in
  counting its writes: two full frames and a part, one write); CONTROL outside a window each frame is a
  write of its own; an express message writes what the ring owes before it; a ring with no room for the next
  frame writes what it owes.
- T2: a stream holding three batches is read by one `recv` and lends the three; a frame cut by the buffer's
  end is moved to the front and read on.
- T4: a put to one face in the form of each face's place takes one hold (the engine's take counters).
- T5: two frames of one read, each one repeated Push, are handed in one run (one call begun); CONTROL a
  record between them that is no Push ends it.
- T0: with the policy on, puts outside a window leave as one frame when it fills, and one lone put leaves at
  the timer and not before; CONTROL with it off each put is a frame; an express put leaves at once; a build
  without the policy's code refuses it by name.

## 7. What this note does not claim

No figure here is a run of this lane's. The estimates are counted from the code; the per-side split of
section 3 is zenoh-pico's from one earlier run on one host.
