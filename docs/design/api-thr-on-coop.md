# The Rust API preset's throughput on the cooperative engine, by stage (lane apithr-1209)

Status: reading and design, 2026-12-10, on the batch 33 integration tip `7675d0bce5`. Nothing here was
built, run or measured by this lane. Every attribution is marked: **R** read from the code, **L** read
from the run named in section 1, **M** a measurement asked for in section 6. A cause still **M** is a
candidate and says which reading decides it.

## 1. The reading

Run `20261209T172937Z` of the main session (`command-ap-fanout-m1`, the host held alone, 5
repetitions, `scripts/host-bench/ap_matrix.py run --cells 'router/fanout/r1/*,router/thr/r1/8,api/thr/p2p/8,api/thr/r1/8'`).
Arm W is upstream's `z_pub_thr` and `z_sub_thr` built against wz's `zenoh` (`crates/wz-zenoh`, the
cooperative engine, `engine-coop`), arm U the same sources against zenoh 1.10.2 (**L**):

| cell | W msgs/s | U msgs/s | W CPU a message (ns) | U CPU a message (ns) | gate |
|---|---:|---:|---:|---:|---|
| `api/thr/p2p/8` | 0.52 to 0.57 M | 3.84 to 3.94 M | 3,900 to 4,900 | 495 to 509 | LOSS, cost 7.0 and 8.2 |
| `api/thr/r1/8` | 0.45 to 0.49 M | 2.82 to 2.93 M | 4,280 to 4,580 | 556 to 569 | LOSS, cost 6.0 and 7.7 |
| `router/thr/r1/8` | 1.21 to 1.24 M | 2.84 to 2.92 M | 980 to 1,035 | 388 to 400 | LOSS, cost 2.4 and 2.5 |

The API cells' CPU is the two programs' (the publisher's and the subscriber's processes); the router
cell's is the router's alone. The router cell is the fan-out lane's; it is named here because its
programs are upstream's in both arms, so the 7 to 9 times of the API cells is not the router's.

A CPU of 4 us a message at 8 B is the cost of a system call a message on each side, not of a batch: the
zenoh-pico preset's own unbatched stream costs 6.9 us a message on the same kind of host and its
batched one 0.6 us (`docs/design/perf-cells-linux-1209.md` 2.1, **L** of that run).

## 2. The path by stage

| stage | upstream 1.10.2 | wz's `zenoh` on the cooperative engine, POSIX host |
|---|---|---|
| the put on the program's thread | the transport's producer locks the open batch, encodes the message into it and lets it go, then tells the transmit task the batch's length, which wakes it unless it is backing off (`io/zenoh-transport/src/common/pipeline.rs` @ `self.s_out.notify(bytes);`) | `CoopSession::publish` builds the options and copies the payload (`publication.payload.to_bytes()`), then `SessionApi::publish_on_wire_all`: the session's dispatch, the route's write, the send place and the link's ring (the op-cost lane's path) |
| who writes the link | the transmit task, on a worker of the TX runtime, pulls the batch when it can take its lock and backs off while producers still add to it (pipeline.rs @ `if let Ok(mut g) = self.current.try_lock() {`), one write a batch (`io/zenoh-transport/src/unicast/universal/link.rs` @ `link.send_batch(&mut batch, write_priority).await?;`) | the sender itself where no window is open: a stream's messages join the link's window only where the window is paced (`SessionLinkActions::pace_link_window`), and only `Session::pace_batches` paces it, which only the engine's keep-alive thread calls (`run_turns`, `crates/wz-capi-coop/src/engine/lease_task.rs`) |
| the turns beside the read | the TX task sends the keep-alives and writes the batches; a query's timeout runs on a runtime of its own | on POSIX the session is turned by tasks of tokio runtimes (`start_turns`, `crates/wz-zenoh/src/api/session/coop_engine.rs`): `wz_driver_tokio::lease_turns` calls `DrivenSession::lease_turn` and sleeps, nothing else; it neither paces the windows nor watches the gets' deadlines (`Session::watch_lease`) |
| the receive wait | the receive task of each link awaits its socket on the RX runtime's reactor, the socket registered once for the link's life | each wait of `wz_driver_tokio::wait_any` registers every descriptor the turn named with the reactor and deregisters it at the wait's end (`AsyncFd::register_with_interest` a wait) |
| the delivery | the subscriber's callback is handed a sample of the batch's slice | `port_glue::sample_of` makes each sample's key from an owned copy of its text (`KeyExpr::try_from(sample.keyexpr.to_owned())`) and its payload a slice of the received storage behind a new `Arc` |

## 3. The causes, largest first

### A1: on a POSIX host every put of a stream is a write of its own (R; M-A2 under strace: no)

The engine's rule for a link with no writer of its own is the paced window: a sender leaves its message
in the link's open batch unless the link was quiet for `SENDER_QUIET_FLOOR_US` and heard something since
its last write or the batching time limit passed, and the thread the window's wake wakes writes what was
left at the limit (`SessionLinkActions::pace_staged`, `crates/wz-session-core/src/session_actions.rs`;
`TxConduits::paced_may_write`, `crates/wz-session-core/src/transport_tx.rs`). That thread is the
engine's `LeaseTask`, which the Windows build of this crate runs (`start_turns`, `cfg(not(unix))`)
and the POSIX build does not: its turns are the tokio driver's, and the driver's `lease_turns` never
asks `pace_batches`. With no window open the emit writes each frame as it is made, so the publisher
makes one `sendto` a put and the subscriber's reads find a stream of small frames. Both programs' kernel
time a message, and the subscriber's wake-ups, follow from it.

The same gap leaves a get's deadline that falls before the next keep-alive turn to that turn on POSIX: the
driver never gives the session's ledger its waker (`Session::watch_lease`), which the engine's thread does.

M-A2's reading (`apithr-a2`, the base and S1's tip at once on one host, given 1 and 3 cores, so their
rates are not compared; puts are the printed rates over about 5.5 s, within a third):

| arm | base `sendto` | base puts a call | S1 `sendto` | S1 puts a call |
|---|---:|---:|---:|---:|
| W | 26,716 | about 130 | 16,954 | about 100 |
| U | 17,101 | about 300 | 26,762 | about 600 |

Under strace W's publisher does not make a call a put on the base: what a put leaves is written by a
later turn with what followed it, and a traced call is slow enough to let a hundred puts gather. So
the reading does not confirm A1, and it cannot refute it either: how many puts gather when a call costs
what it costs untraced is not read. Its calls hold about 2% of the run's 6 s, far from the 3,500 ns a
message W spends, so where that goes is M-A1's to read, and S1 stays only if M-A3 reads it lower.

### A2: a reactor registration a wait (R, cost M)

Each wait of the driven read and of the read team's owners adds and removes each descriptor with the
reactor: two `epoll_ctl` calls a wait beside the wait itself. Upstream registers a link's socket once.
Its weight is the waits a message, which A1 sets: with a write a put, the subscriber waits often; with a
batch a write, once a batch. Measured after A1's structure (M-A1 on the step's tip).

### A3: the delivery's work a sample (R, cost M)

An owned copy of the key's text, its validation as a key, and an `Arc` for the payload's slice, a sample.
Measured after A1 by the subscriber's share of the profile (M-A1).

### A4: the put's work on the program's thread (R, cost M)

The API's part: the options built a put, the payload copied out of the `ZBytes` (`to_bytes`), the
node's clock read where the role stamps. The engine's part (dispatch, route, place, ring) is the op-cost
lane's, which this lane does not change (section 5).

## 4. The target structure and the steps

### S1: one body of the turns beside the read, on every host (A1)

What the turns beside the read owe is decided once: the keep-alives at the instant the last turn named,
the paced windows the batching time limit after a batch was first owed, a get's deadline when its waker
rings. That decision (`Turns` of `lease_task.rs`, which reads no clock) moves to the driver's port
(`wz-capi-port`, beside `DrivenSession`), and `DrivenSession` names the window's turns beside
`lease_turn`: `pace_batches` (the wake, answered with the limit), `batch_turn`,
`end_paced_batches` and `watch_lease`. The engine's thread and the tokio driver both run that one
body, each on its own clock and its own wait: a condition variable on the thread, a `Notify` and the
runtime's timer in the task. The driver's task closes the windows as it ends or is dropped, and the close
of a session of this crate closes them before its links go, as the engine's thread does when it is
stopped and joined.

Result expected: one write a batch on the publisher, the subscriber's reads a batch each; the batching
time limit (zenoh's, a millisecond) bounds what a stream's last message waits, as upstream's backoff does.
Judged by M-A3; reverted if `api/thr/p2p/8` and `api/thr/r1/8` do not fall in CPU a message.

### S2: a descriptor registered once while the session holds it (A2), if M-A1 on S1's tip shows it

The driver keeps a registration a descriptor across waits, dropped when a turn no longer names it, so a
descriptor is never waited on past the turn that let it go (the contract of `DrivenSession::turn`).

### S3: the delivery without a copy of the key a sample (A3), if M-A1 shows it

The subscriber's key, held as the declaration resolved it, handed to each sample whose key is the
declared one; a key that differs (a wildcard's match) is made once a distinct key.

### S4: the API's part of the put (A4), if M-A1 shows it

The options of a publisher built once at its declaration and a put's payload lent to the engine without
the copy where it is one slice.

## 5. What another lane holds

- The send body (the dispatch, `TxRoute::write`, the send place, the ring) is the op-cost lane's
  (`docs/design/op-cost-declare-get-open.md` section 12 on its branch). S1 changes none of it: it opens the
  window the engine already has, on the host that did not open it.
- The router's fan-out (`router/fanout/*`, `router/thr/*`) is the fan-out lane's.

## 6. Measurements for the main session

From the repository root, through `bx` on the host of section 1; M-A1 and M-A3 hold the machine alone.

- **M-A1, where each arm's CPU goes, by program, library and function** (as M2 of the fan-out lane):
  `bx --command apithr-a1`. The programs are built once (`ap_matrix.py build`, which judges nothing)
  and `api/thr/p2p/8` is run again under `perf record -a`, and the report is sorted by program,
  library and symbol. Decides A2, A3 and A4 by the rows of `z_sub_thr_W` and `z_pub_thr_W` and their threads, against `z_*_U`'s. On the base and
  again on S1's tip.
- **M-A2, the calls a message of each publisher** (decides A1): `bx --command apithr-a2`. For each arm
  the subscriber is started in the background, the publisher runs 6 s under `strace -f -c`, and the
  command prints the call table beside both programs' printed rounds. The subscriber is a background
  child of a shell without job control, which ignores SIGINT, so it is stopped with SIGTERM and
  `timeout -k` bounds it; stopped with SIGINT, it held a run until the build machine ended it.

  A1 holds if W's `sendto` (or `write`) calls are about its puts (the sum of its printed rounds), and U's
  a small fraction of its own. `strace` slows both arms; the ratio of calls to puts is what is read.
- **M-A3, the cells again on each step's tip**: `ap_matrix.py run --cells 'api/thr/p2p/8,api/thr/r1/8'
  --reps 5`, read against section 1.

## 7. What this note does not claim

- No figure here is this lane's; A1 is read from the code, and M-A2 under strace did not confirm it.
- No step is claimed to make a cell WIN: S1 removes a write a put, and what is left (A2 to A4 and the
  op-cost lane's send body) is read by M-A1 on its tip before the next step is chosen.
