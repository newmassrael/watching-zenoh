# The Windows cells wz loses to zenoh-pico, by cause (lane perf-1209)

Status: reading and design, 2026-12-09, on `origin/main` `a6db769dd5`. Nothing here was built, run or
measured by this lane. The figures of section 1 are those of one run made by the main session; the verdicts
were worked out from its `perf.json` by the gate's rule (`perf_matrix.py` `readings`, `verdict_of`; with three
repetitions a side the bootstrap's 2.5 and 97.5 percent ends are the ratio of the extremes), not by running the
gate. Every attribution is marked: **R** read from the code, **E** a reading an earlier lane made (the note it
is in), **M** a cell to measure (section 5). A structure whose cause is still **M** is a candidate, and says
what reading decides it. It extends `docs/win-budget/win-io-structure.md` (W0a to W11e),
`docs/c-abi-migration/win-perf.md` (S1 to S6), `docs/win-budget/ir-send-query.md` and
`docs/batch-tx-cost.md`; it changes none of them.

## 1. The reading

Run `windows-20261208T005522` on pc3-win (Windows x64, kernel 10.0.26300, timer 1.0 ms, power plan balanced),
3 repetitions, client side on CPUs 2 to 5, server side on 6 to 9. Arm W the zenoh-pico preset package
`wz-capi-pico-0.1.0-zenoh-pico-preset-windows-x64-nostd-92e555aca2` (plan made at `5b33b9ef64`; features
`lease-expiry-close, link-udp, liveliness, liveliness-get, multi-thread, multicast-transport, os-host, peer,
query, queryable, scout, tables-on-use`, so `threads` without `read-team`), arm P zenoh-pico `6a881c21dad1`
built by MSVC 19.44 as the same build. 180 cells measured, none lost, none disturbed.

| set | rows | WIN | TIE | LOSS |
|---|---:|---:|---:|---:|
| rtt and throughput figures | 60 | 4 | 29 | 27 |
| `rss_kib` | 24 | 24 (0.942 to 0.948 tcp, 0.780 to 0.788 multicast) | 0 | 0 |

The committed table (`deploy/pico_perf_ceiling_windows.json`, written from the run of `99c88e8372`) reads
8 locked, 50 ratchet and 2 reference-lost of the 60; on this run three of its locked cells read LOSS
(`tcp/on/thr/8` both figures, `tcp/off/thr/1024/msgs_per_s`) and one TIE (`tcp/off/thr/64/msgs_per_s`), and `tcp/on/thr/64`, whose reference
lost every repetition there, is measured. Must-win counts a TIE as not won, so the work is the 56 rows that are
not WIN. Each row (W and P the medians; a cost ratio, below 1 W ahead):

| row | W | P | cost ratio [interval] | verdict | cause |
|---|---:|---:|---|---|---|
| `tcp/off/rtt/8/rtt_p50_us` | 37.4 | 35.9 | 1.042 [1.039, 1.081] | LOSS | C2 |
| `tcp/off/rtt/8/rtt_p99_us` | 46.9 | 48.2 | 0.973 [0.916, 1.907] | TIE | C2 |
| `tcp/off/rtt/8/pong_cpu_ns_per_rtt` | 26625 | 26754 | 0.995 [0.985, 1.210] | TIE | C2 |
| `tcp/off/thr/8/msgs_per_s` | 68896 | 69815 | 1.013 [1.010, 1.020] | LOSS | C1 |
| `tcp/off/thr/8/cpu_ns_per_msg` | 20745 | 21412 | 0.969 [0.936, 1.051] | TIE | C1 |
| `tcp/off/rtt/64/rtt_p50_us` | 37.5 | 36.2 | 1.036 [1.030, 1.047] | LOSS | C2 |
| `tcp/off/rtt/64/rtt_p99_us` | 47.8 | 46.9 | 1.019 [0.966, 1.072] | TIE | C2 |
| `tcp/off/rtt/64/pong_cpu_ns_per_rtt` | 27292 | 24814 | 1.100 [1.067, 1.112] | LOSS | C2 |
| `tcp/off/thr/64/msgs_per_s` | 68152 | 69460 | 1.019 [0.995, 1.026] | TIE | C1 |
| `tcp/off/thr/64/cpu_ns_per_msg` | 21266 | 21204 | 1.003 [0.965, 1.024] | TIE | C1 |
| `tcp/off/rtt/1024/rtt_p50_us` | 38.1 | 36.6 | 1.041 [1.030, 1.060] | LOSS | C2 |
| `tcp/off/rtt/1024/rtt_p99_us` | 48.3 | 49.2 | 0.982 [0.927, 1.046] | TIE | C2 |
| `tcp/off/rtt/1024/pong_cpu_ns_per_rtt` | 27931 | 27103 | 1.031 [1.002, 1.144] | LOSS | C2 |
| `tcp/off/thr/1024/msgs_per_s` | 67787 | 68802 | 1.015 [1.005, 1.024] | LOSS | C1 |
| `tcp/off/thr/1024/cpu_ns_per_msg` | 21472 | 21394 | 1.004 [0.997, 1.059] | TIE | C1 |
| `tcp/on/rtt/8/rtt_p50_us` | 38.8 | 36.5 | 1.063 [1.038, 1.066] | LOSS | C2 |
| `tcp/on/rtt/8/rtt_p99_us` | 48.7 | 47.2 | 1.032 [0.921, 1.049] | TIE | C2 |
| `tcp/on/rtt/8/pong_cpu_ns_per_rtt` | 27476 | 27114 | 1.013 [0.958, 1.058] | TIE | C2 |
| `tcp/on/thr/8/msgs_per_s` | 2.531e6 | 3.409e6 | 1.347 [1.343, 1.364] | LOSS | C1 |
| `tcp/on/thr/8/cpu_ns_per_msg` | 701.7 | 562.2 | 1.248 [1.217, 1.280] | LOSS | C1 |
| `tcp/on/rtt/64/rtt_p50_us` | 38.9 | 36.6 | 1.063 [1.057, 1.077] | LOSS | C2 |
| `tcp/on/rtt/64/rtt_p99_us` | 50.6 | 48.5 | 1.043 [0.982, 1.070] | TIE | C2 |
| `tcp/on/rtt/64/pong_cpu_ns_per_rtt` | 27565 | 24900 | 1.107 [1.013, 1.196] | LOSS | C2 |
| `tcp/on/thr/64/msgs_per_s` | 1.218e6 | 1.403e6 | 1.152 [1.128, 1.161] | LOSS | C1 |
| `tcp/on/thr/64/cpu_ns_per_msg` | 1333 | 1201 | 1.110 [1.101, 1.126] | LOSS | C1 |
| `tcp/on/rtt/1024/rtt_p50_us` | 38.8 | 37.1 | 1.046 [1.040, 1.054] | LOSS | C2 |
| `tcp/on/rtt/1024/rtt_p99_us` | 48.2 | 47.6 | 1.013 [0.992, 1.036] | TIE | C2 |
| `tcp/on/rtt/1024/pong_cpu_ns_per_rtt` | 27639 | 26001 | 1.063 [1.006, 1.127] | LOSS | C2 |
| `tcp/on/thr/1024/msgs_per_s` | 68175 | 68912 | 1.011 [1.006, 1.016] | LOSS | C1 |
| `tcp/on/thr/1024/cpu_ns_per_msg` | 21771 | 21600 | 1.008 [0.979, 1.060] | TIE | C1 |
| `multicast/off/rtt/8/rtt_p50_us` | 180.9 | 177.2 | 1.021 [1.013, 1.025] | LOSS | C3 |
| `multicast/off/rtt/8/rtt_p99_us` | 223.5 | 222.8 | 1.003 [0.964, 1.198] | TIE | C3 |
| `multicast/off/rtt/8/pong_cpu_ns_per_rtt` | 1.302e5 | 1.244e5 | 1.046 [0.992, 1.073] | TIE | C3 |
| `multicast/off/thr/8/msgs_per_s` | 8127 | 8149 | 1.003 [0.994, 1.033] | TIE | C3 |
| `multicast/off/thr/8/cpu_ns_per_msg` | 1.302e5 | 1.280e5 | 1.017 [0.972, 1.045] | TIE | C3 |
| `multicast/off/rtt/64/rtt_p50_us` | 181.5 | 178.5 | 1.017 [1.008, 1.028] | LOSS | C3 |
| `multicast/off/rtt/64/rtt_p99_us` | 225.0 | 224.0 | 1.004 [0.955, 1.108] | TIE | C3 |
| `multicast/off/rtt/64/pong_cpu_ns_per_rtt` | 1.278e5 | 1.342e5 | 0.953 [0.931, 1.005] | TIE | C3 |
| `multicast/off/thr/64/msgs_per_s` | 7998 | 8061 | 1.008 [0.988, 1.014] | TIE | C3 |
| `multicast/off/thr/64/cpu_ns_per_msg` | 1.302e5 | 1.279e5 | 1.019 [0.981, 1.053] | TIE | C3 |
| `multicast/off/rtt/1024/rtt_p50_us` | 182.4 | 178.3 | 1.023 [1.017, 1.025] | LOSS | C3 |
| `multicast/off/rtt/1024/rtt_p99_us` | 227.8 | 218.9 | 1.041 [1.015, 1.053] | LOSS | C3 |
| `multicast/off/rtt/1024/pong_cpu_ns_per_rtt` | 1.270e5 | 1.283e5 | 0.990 [0.962, 1.009] | TIE | C3 |
| `multicast/off/thr/1024/msgs_per_s` | 7570 | 7581 | 1.001 [0.807, 1.153] | TIE | C3 |
| `multicast/off/thr/1024/cpu_ns_per_msg` | 1.324e5 | 1.277e5 | 1.036 [0.993, 1.042] | TIE | C3 |
| `multicast/on/rtt/8/rtt_p50_us` | 182.1 | 178.3 | 1.021 [1.018, 1.023] | LOSS | C3 |
| `multicast/on/rtt/8/rtt_p99_us` | 225.5 | 217.4 | 1.037 [1.007, 1.054] | LOSS | C3 |
| `multicast/on/rtt/8/pong_cpu_ns_per_rtt` | 1.364e5 | 1.303e5 | 1.047 [1.011, 1.057] | LOSS | C3 |
| `multicast/on/thr/8/msgs_per_s` | 5.183e5 | 3.704e5 | 0.715 [0.688, 0.741] | WIN | - |
| `multicast/on/thr/8/cpu_ns_per_msg` | 2107 | 2871 | 0.734 [0.715, 0.766] | WIN | - |
| `multicast/on/rtt/64/rtt_p50_us` | 182.7 | 177.8 | 1.028 [1.020, 1.034] | LOSS | C3 |
| `multicast/on/rtt/64/rtt_p99_us` | 225.0 | 226.7 | 0.993 [0.972, 1.012] | TIE | C3 |
| `multicast/on/rtt/64/pong_cpu_ns_per_rtt` | 1.383e5 | 1.325e5 | 1.043 [0.989, 1.099] | TIE | C3 |
| `multicast/on/thr/64/msgs_per_s` | 1.672e5 | 1.184e5 | 0.708 [0.695, 0.742] | WIN | - |
| `multicast/on/thr/64/cpu_ns_per_msg` | 6128 | 8614 | 0.711 [0.684, 0.728] | WIN | - |
| `multicast/on/rtt/1024/rtt_p50_us` | 182.5 | 178.3 | 1.024 [1.018, 1.025] | LOSS | C3 |
| `multicast/on/rtt/1024/rtt_p99_us` | 231.1 | 222.4 | 1.039 [0.976, 1.104] | TIE | C3 |
| `multicast/on/rtt/1024/pong_cpu_ns_per_rtt` | 1.272e5 | 1.309e5 | 0.971 [0.964, 1.081] | TIE | C3 |
| `multicast/on/thr/1024/msgs_per_s` | 7637 | 7538 | 0.987 [0.804, 1.120] | TIE | C3 |
| `multicast/on/thr/1024/cpu_ns_per_msg` | 1.333e5 | 1.301e5 | 1.025 [1.019, 1.051] | LOSS | C3 |

The `multicast/*/thr` rows marked C3 carry C1 too: their publisher's user time a datagram is W's 1.3 to 1.9
times P's (section 2.1). `-` is a row W wins.

## 2. The causes

The run's `cpu_user_s_*` and `cpu_sys_s_*` lines (`GetProcessTimes` of each program) split each side's CPU
into user and kernel time. Per message below is a side's seconds over its rate, both arms' programs living for the same
warm-up and window (3 s and 5 s).

### 2.1 C1: the publisher's work a put, in user mode

| cell | publisher's CPU a message (W, P) | its user time a message, W over P | its kernel time a message, W over P |
|---|---|---:|---:|
| tcp on thr 8 | 395, 293 ns | 1.41 | 1.19 |
| tcp on thr 64 | 813, 712 ns | 1.41 | 1.02 |
| tcp off thr 8, 64, 1024 | 14.49, 14.30 us; 14.67, 14.35; 14.72, 14.53 | 1.30, 1.27, 1.23 | 0.99, 1.00, 0.99 |
| tcp on thr 1024 | 14.61, 14.50 us | 1.46 | 0.97 |
| multicast off thr 8, 64, 1024 | 121.7, 120.9 us; 121.7, 121.3; 121.9, 121.8 | 1.94, 1.51, 1.30 | 0.98, 0.98, 1.01 |

With batching on and small payloads the publisher's thread is the bottleneck of both arms (each spends about
one CPU second a second) and W's put costs about 100 ns more, nearly all of it user time: that is the whole
LOSS of `tcp/on/thr/8` and `/64`. Where one put is one send (batching off, or 1024 B), the send's kernel time
is level and the 0.2 to 0.4 us of user time W adds a put is the 1.1 to 1.5 percent of `msgs_per_s`.

**Where (R).** zenoh-pico's put: a weak count upgraded and dropped, the write filter's flag, the transmit
mutex, the encode into the transport's buffer (`batch-tx-cost.md` section 1). wz's put on this build
(`wz_face_places`): `publisher_write` (`crates/wz-capi-pico/src/pubsub.rs`), `put_on_links` (the filter's
word, `way_of`), `put_on_faces` (one take of the session's lock, `decide_put`, the filter's row and its
plan), then each face's leg under its send place (`send_leg_alone`) into the open frame of the link
(`crates/wz-capi-coop/src/engine.rs`). Linux counted an unbatched put at 2,195 Ir against 2,376 (0.92,
`ir-send-query.md` section 1, **E**); no Linux count of a batched put exists, and where a put leaves no send
behind it the fixed part of wz's put is what remains. **M**: which of these parts carries the 100 ns
(L-M1 and W-M2 of section 5).

### 2.2 C2: a stream's round trip

| cell | `rtt_min_us` W, P | ping's kernel time, W over P | pong's CPU a round trip, W over P |
|---|---|---:|---:|
| tcp off rtt 8, 64, 1024 | 31.8, 29.4; 34.3, 27.8; 34.8, 27.9 | 1.20, 1.23, 1.18 | 0.995, 1.100, 1.031 |
| tcp on rtt 8, 64, 1024 | 32.3, 31.3; 32.3, 28.3; 33.4, 31.4 | 1.03, 1.01, 0.83 | 1.013, 1.107, 1.063 |

The receive alone does not lose: the tcp subscriber's CPU a message is 0.88 to 1.00 of P's in every
throughput cell. What loses is a round trip's fixed cost (the minimum 1.0 to 7.0 us over P's, the median 1.3
to 2.3 us) and the ping's kernel time. **Where (R).** Since `402547adc8` (W5, on main from `1e2335e479`) the
seat waits in a dequeue of the session's completion port and keeps one overlapped receive standing on the
stream (`crates/wz-runtime-posix/src/windows/posted.rs`); a message is the dequeue, the read of what
completed, the receive posted again, and the answer's `WSASend`. zenoh-pico's read task waits in `select` and
reads with a blocking `recv`. On the ping the program's thread puts (C1's body) while the seat, which handed it
the reply, finishes its pass. Two candidates, **M** to tell: (a) an idle seat's wake through a posted receive
costs more of the kernel than a readiness wait and a read (the receive's request is made a message, and
answers through the port); (b) the ping's put meets the seat at the end of its pass on a lock (`RawLock`'s
spin, then `WaitOnAddress`). W-M1 counts the entries and switches a round trip; W-M2's ready-thread events
say who woke the ping's thread and after what wait; W-B0 says whether `1e2335e479` moved these rows.

### 2.3 C3: a group's datagram

| cell | subscriber's CPU a datagram, W, P | W over P |
|---|---|---:|
| multicast off thr 8, 64, 1024 | 8,268, 7,313 ns; 8,525, 6,576; 9,406, 7,811 | 1.13, 1.30, 1.20 |
| multicast on thr 1024 | 10,210, 7,035 ns | 1.45 |

| cell | `rtt_min_us` W, P | `rtt_p50_us` W, P |
|---|---|---|
| multicast off rtt 8, 64, 1024 | 170.1, 166.8; 174.1, 167.6; 175.4, 171.7 | 180.9, 177.2; 181.5, 178.5; 182.4, 178.3 |
| multicast on rtt 8, 64, 1024 | 172.2, 169.9; 174.8, 171.7; 174.2, 171.6 | 182.1, 178.3; 182.7, 177.8; 182.5, 178.3 |

Linux counts W's engine work a group datagram below P's (3,372 Ir against 3,527, the inventory's
`debt-pico-multicast-round-trip-and-receive-cost`, **E**), so what Windows adds is not the engine's walk.
**Where (R).** The joined socket keeps a receive posted into its half's buffer (W5; W9 retired on Windows,
`win-io-structure.md` status); each datagram, a member's or the group's own looped back, is a dequeue and a
receive posted again; an own datagram is dropped before the session (`HostGroupReceive::read_once`,
`crates/wz-runtime-posix/src/multicast.rs`), and a put is written under the group row's send place with the
session's lock not taken (`group_leg`, `crates/wz-capi-coop/src/engine/direct.rs`). zenoh-pico reads with one
blocking `recvfrom` a datagram, its own passed over in the same loop, no lock. The excess is 1 to 3 us a
datagram on the subscriber and 2.3 to 6.5 us on the round trip's minimum (two hops), the shape of C2 (a):
**M**, W-M1 and W-M2 on `multicast/off/thr/8` and `multicast/off/rtt/8`, W-B0 for `1e2335e479`.

## 3. The structures

### 3.1 C1: a publisher's put is a write its declaration prepared

**What.** What a put of a declared publisher decides (its filter's answer, the faces and groups it reaches,
the Push head for each face's key form, the QoS it rides with) is a value the publisher's entity row keeps,
written by the declaration and by every change of the tables that moves it, under the session's lock, with a
word the change moves (the epoch `Declarations::publish_verdicts` already forgets plans by). A put reads the
word once (an Acquire load); while it stands, the put holds each reached face's send place in turn and writes
the kept head, the payload's length and the payload into that face's open frame through the concrete frame
writer, with no take of the session's lock and no look-up of the filter's row. A word that moved sends the put
the present way, which writes the value again. A put is then what zenoh-pico's is: one lock a face and an
encode, less zenoh-pico's two counted operations on the session.

**Why there.** It is the one part of a put zenoh-pico does not have (2.1): the session's take, the row's look-up
and the plan's check each put, between the door and the face's place. The rest (the send place, the frame
append) is the same work on both sides.

**Expected (estimate).** The batched put's user time to P's or under: `tcp/on/thr/8` and `/64` from 1.35 and
1.15 to at most 1.0 on `msgs_per_s`; the unbatched rows' 0.2 to 0.4 us a put, 1.1 to 1.5 percent of their
throughput, to 0 or below. C2 (b) goes with it, the ping's put taking nothing the seat holds after a delivery.

**Size (estimate).** The kept value is some 24 to 48 bytes a publisher's row; the put's path loses the general
decide-and-plan step for a plain put whose word stands, and gains the word's check: about level text,
**M** on the size ledger's `pico-api-coop-nostd` case. Decided by L-M1 and W-M2 first: if the 100 ns is in
the frame append and not before it, the structure is the append's (`text.md` X1) and not this.

**Lanes it touches.** D3-8d (`docs/design/d3-one-call-path.md`) moves the port's put methods; this sits below
that seam, in the engine, and is written after D3-8d or with its owner. `ir-send-query.md` S2 and S3 and
`text.md` X1 state parts of it; what of them landed is read in the code before the first commit.

**As built.** The value lives beside the filters' verdict words, not in the entity row: `PreparedPuts`
(`crates/wz-session-core/src/filter_verdicts.rs`), one slot a write filter row, its words written under a
sequence count (a seqlock) by the take that finds the row's plan standing (`Session::put_on_faces`, its
`LegKey::Planned` arm), and every slot forgotten by each hold that writes the verdicts
(`Declarations::publish_verdicts`), which is every hold that moved what a plan, a verdict, a row's way or
its node stands on. No epoch word of its own: the slot's count and the row handle it keeps are what a put
checks. A bare put (`Session::put_prepared`) reads the slot with nothing taken and sends to the faces the
keeping take marked up (`DirectFace::up_at_take`), each under its own send place, as that take's legs are
sent. Only where each face's leg is sent apart (`wz_face_places`); a session that joins a group, a put by
options and a put that brings its own facts go by the take as before. After a hold that moved anything, the
first two bare puts take the session (the one that plans, the one that prepares); the puts after them take
nothing. Size: 48 bytes a filter row on a 64-bit host, in `wz_face_places` builds alone. It names no `L`,
`C` or `Abi` and adds no column to a row, so it crosses neither the control plane's boundary
(`control-plane-one-body.md` 3.5 to 3.7) nor T-ROWS; the plane's `publish_verdicts` gains one call. Its
effect on the cells is not measured yet.

### 3.2 C2 and C3: a seat's wake on Windows

The one structure is chosen by what W-M1, W-M2 and W-B0 say; neither is written before.

- **If the posted receive's request a wake is the cost (C2 (a), C3).** A socket the seat waits on alone
  (the session's one stream, or its one group, beside the session's wake) is waited on in its receive, as
  zenoh-pico's read task does: one request that waits inside, no port packet and no request posted again; the
  session's wake reaches that receive (a datagram to the joined socket's own port for a group; for a
  stream, the waker cancels the seat's waiting receive, `CancelSynchronousIo`, which the receive reads as a
  wake). A seat with more than one input
  keeps the port. This is S2 and W9's form restored for a lone input with a wake that the port gave and the
  readiness waits before it lacked. Expected: the round trip's minimum and the subscriber's CPU a datagram to
  P's, since the calls become P's.
- **If the ping's lock is the cost (C2 (b)).** 3.1 carries it.
- **If neither, and the dequeue and post are cheaper than P's calls by count but not by time.** Registered
  I/O (RIO, the receive's buffers registered once at the open and its completions read from a queue in user
  memory) is the platform's structure for a receive with no request built a datagram; it is weighed against
  the readings, not assumed.

**Size.** The lone-input wait reuses S2's receive arms (`windows/net.rs`, `windows/group.rs`); RIO is a new
host type of the Windows stack only. Neither moves a Linux build.

## 4. What is not a cause here

- The resident set: every `rss_kib` row is WIN on this run.
- The clock: one `QueryPerformanceCounter` a reading, the frequency read once (`monotonic_ns`,
  `crates/wz-host-sync/src/windows.rs`), win-perf S4's form.
- The owners' pool (`read-team`): not built in the zenoh-pico preset.

## 5. Measurements for the main session

`<run-args>` and `<dir>` are `docs/pico-perf-matrix.md` section 6's, with the plan of the package of
section 1 or of the newest preset package of main.

- **W-M1, the entries a message** (elevated shell; W0a), one call a cell: `tcp on thr 8`, `tcp off thr 8`,
  `tcp off rtt 8`, `multicast off rtt 8`, `multicast off thr 8`:
  `powershell -NoProfile -ExecutionPolicy Bypass -File <dir>\perf_matrix.ps1 -Mode count <run-args> -Transports tcp -Workloads thr -Batching on -Sizes 8 -WindowS 2`,
  then `python3 scripts/host-bench/perf_matrix.py windows-counts <run>/counts.jsonl`.
- **W-M2, where the time goes** (win-io-structure M2): `xperf -on PROC_THREAD+LOADER+PROFILE+CSWITCH+DISPATCHER
  -stackwalk Profile+CSwitch+ReadyThread`, one repetition of the cell by `-Mode run <run-args> -Reps 1`, `xperf -d
  <dir>\m2.etl`, read with the package's PDB for wz's frames: `tcp on thr 8` (the publisher: user time by
  function), `tcp off rtt 8` (the ping: what readied its main thread and after which wait; the pong's kernel
  time by module), `multicast off thr 8` (the subscriber: kernel time by module a datagram).
- **W-B0, what W5 moved**: arm B the zenoh-pico preset package of `58c9f0b919`, arm W that of `1e2335e479`
  (main's first-parent pair around W5's arrival, 71 commits, W5 the one change to the Windows wait),
  `windows-plan` with the two and their udp packages, 6 repetitions, `-Transports tcp,multicast -Workloads rtt
  -Batching off -Sizes 8` then `-Workloads thr`.
- **L-M0, the Linux table**: no Linux reading since 2026-12-01 and every row of `deploy/pico_perf_ceiling.json`
  is null. `PERF_SMAPS=1 scripts/pico-compare.sh perf 3` on a host held alone, then `perf_matrix.py --gate`.
- **L-M1, a batched put's instructions**: the traced cells of `scripts/pico-compare.sh run-text`
  (`perf_matrix.py run --trace-text`) keep each probe's callgrind profile; `callgrind_annotate --inclusive=yes`
  of the publisher of `tcp/on/thr/8` in each arm, divided by its puts, and of the ping of `tcp/off/rtt/8`.
  The run-text list that mode writes is not committed from this reading.

## 6. What this note does not claim

No row is said to move until its run reads it. The causes of 2.2 and 2.3 are candidates until W-M1, W-M2
and W-B0 are read. The x86 width has no reading and is not treated.
