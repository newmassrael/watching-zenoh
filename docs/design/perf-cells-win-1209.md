# The Windows cells wz loses to zenoh-pico, by cause (lane perf-1209)

Status: reading and design, 2026-12-09, on `origin/main` `a6db769dd5`. Nothing here was built, run or
measured by this lane. The figures of section 1 are those of one run made by the main session; the verdicts
were worked out from its `perf.json` by the gate's rule (`perf_matrix.py` `readings`, `verdict_of`; with three
repetitions a side the bootstrap's 2.5 and 97.5 percent ends are the ratio of the extremes), not by running the
gate. Every attribution is marked: **R** read from the code, **E** a reading an earlier lane made (the note it
is in), **M** a cell to measure (section 5). A structure whose cause is still **M** is a candidate, and says
what reading decides it. It extends `docs/size/win-budget/win-io-structure.md` (W0a to W11e),
`docs/c-abi-migration/win-perf.md` (S1 to S6), `docs/size/win-budget/ir-send-query.md` and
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
keeping take reached, each under its own send place, as that take's legs are sent. Those faces are the take's
own set (`Session::faces_reached`, a `FaceSlots` of the session's places with the mark it was read at), which
the slot keeps as words beside the head (`FaceSlots::to_words`, read back by `FaceSlots::of_words`): a face
whose link was placed after that mark is no face of the set (`FaceSlots::names`), as for the take's own legs,
and a link placed or gone moves the links' count a plan stands on, so its hold forgets every slot. Only where each face's leg is sent apart (`wz_face_places`); a session that joins a group, a put by
options and a put that brings its own facts go by the take as before. After a hold that moved anything, the
first two bare puts take the session (the one that plans, the one that prepares); the puts after them take
nothing. Size: 64 bytes a filter row on a 64-bit host where a set of faces is one word, in `wz_face_places`
builds alone. It names no `L`,
`C` or `Abi` and adds no column to a row, so it crosses neither the control plane's boundary
(`control-plane-one-body.md` 3.5 to 3.7) nor T-ROWS; the plane's `publish_verdicts` gains one call. Its
effect on the cells is not measured yet.

### 3.2 C2 and C3: a seat's wake on Windows

The one structure is chosen by what W-M1, W-M2 and W-B0 say; neither is written before.

- **If the posted receive's request a wake is the cost (C2 (a), C3).** A socket the seat waits on alone
  (the session's one stream, or its one group, beside the session's wake) is waited on in its receive, as
  zenoh-pico's read task does: one request that waits inside, no port packet and no request posted again; the
  session's wake reaches that receive (the seat's own event, set beside the packet: 3.3). A seat with more
  than one input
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

### 3.3 C2 (a) and C3: the receive posted again a wake, against a lone receive and RIO

Read from the code at `21811c6dc2` (W5 as main has it since `1e2335e479`); nothing here was run. Marks as
`win-io-structure.md`'s: **R** read from the code, **P** a property of the platform a trace confirms, **M** to
measure.

**W5's path a message (R).** The seat's wait is `WindowsWaits::waited`
(`crates/wz-runtime-posix/src/windows/mod.rs`) into `Port::wait_for` (`windows/posted.rs`): the port's state
lock, then, with no other thread dequeuing, one
`CompletionPort::dequeue` (`windows/completion.rs`, `GetQueuedCompletionStatusEx` of up to `DEQUEUED` entries,
the one entry that waits), the lock again, `mark_taken` (the slot READY; LANDED where a completion in place is
not skipped) and `turn.notify_all`. The pass reads through `Posted::read`: the slot forgotten, the standing
receive found done (a volatile read of its `OVERLAPPED` status where the skip is set), its count taken by
`WSAGetOverlappedResult` with no wait (**P**: answered from the `OVERLAPPED`, no entry), the bytes already in
the link's buffer. Once the batch is handed out the next read posts again (`Slot::post_read`, `WSARecv` or
`WSARecvFrom` into the same buffer, 1 entry): it pends and the read answers `Ok(None)`, or it completes in
place with input already queued and queues no packet. The answer is the putting thread's `WSASend`
(`send_leg_alone`) or the group row's `sendto`. The session's wake (`post_wake`, one
`PostQueuedCompletionStatus` while none is queued) is on no message's path in these cells: the engine wakes
the seat for a face left to a follower, a group made due by a refused send, a get's due and a stop
(`engine/direct.rs` `leaves_to_follower`, `mark_group_due`, `engine/ledger.rs` `owe_leg_due`). So the
receive posted again a wake is W5's whole cost a message that waits: the dequeue 1 and the post 1.

**The forms, a message (entries by `win-io-structure.md` 2.1).**

| form | stream, a message that waits | group, a datagram that waits | input already queued | what stands in the kernel between messages | the wake |
|---|---:|---:|---:|---|---|
| W5 (R) | dequeue 1, post 1 = **2** | dequeue 1, post 1 = **2** | the post completes in place: 1 | a receive holding the link's buffer, its completion a packet to the port | a packet |
| L, a lone input waits in its receive | post 1 with an event of its own (its low bit set, so no packet), wait 1 on that event and the wake's = **2** | the same, or S2's blocking `recvfrom` = **2** | 1 | the same receive and buffer; its completion sets the event | the event set and the packet posted both (2, on the waker, off the message path), so neither wait misses it |
| Z, a receive of no bytes stands and the read is made in the call (R: `Posted::read_in_call`, ARM) | dequeue 1, `recv` 1, post of no bytes 1 = **3** | with `MSG_PEEK`, the same = **3** | 2 | a request with no buffer | a packet |
| R, registered I/O | the completion queue's notice dequeued 1, `RIONotify` 1, `RIOReceive` 1 = **3**; the completions read in user memory | **3** | the notice takes every queued completion | a request from a buffer registered once at the open (**P**: no buffer locked a request) | a packet on the same port |
| zenoh-pico (R, 2.2 of `win-io-structure.md`) | `select` 2, `recv` 1 = **3** | blocking `recvfrom` = **2** | 1 | tcp: a poll request, no buffer; group: a receive holding its buffer | none in these cells |

By count W5 is already at or below zenoh-pico in every cell (2 against 3 a stream's message, 2 against 2 a
datagram; `win-io-structure.md` 4.4 said so). A loss with these counts is the price of an entry or the
read's user time, not their number, and none of L, Z and R makes fewer entries than W5: **W-M1 cannot choose
between them**. It is the control that the counts are W5's design (below); the choice is W-M2's and the arms'.

**The hypotheses, and the cell that isolates each.**

- **H1, entries past the design.** A dequeue that finds nothing, a completion in place not skipped (a second
  dequeue), a wake packet a message, a lock or condition sleep (`NtWaitForAlertByThreadId`) a message. W-M1's
  services a message say it; the fix is in W5, no new form.
- **H2, the standing receive.** A request with the buffer held for the device, built a message and completed
  into that buffer, against zenoh-pico's poll with no buffer and a receive of input already queued. zenoh-pico's
  group read keeps a receive with its buffer standing too, so H2 is a W-against-P difference on tcp alone.
  Cured by Z (in the tree) or R; L keeps the same request and does not cure it.
- **H3, the port.** The packet queued at completion, the thread readied from the port's wait, the dequeue, and
  W5's own state lock, `mark_taken` and notify around it, against an event set and a wait on it. Cured by L
  where the seat has one input; R and Z keep the port.
- **H4, neither.** The read pass's user time (the engine's turn of the batch). None of L, Z, R touches it.

On `multicast/off/thr/8`'s subscriber both arms keep a receive with its buffer standing, so W against P there
is H3 and H4 alone. On `tcp/off/rtt/8` it is H2, H3 and H4 together; the group's reading of H3 taken from it
leaves H2.

**Which seats L serves (R).** A tcp cell's server side (pong, subscriber) waits on its accepted stream and its
listener, whose `AcceptEx` stands on the port (`Posted::accept`), beside the wake: two inputs, so L does not
apply there and the port stays. The client side (ping, publisher) waits on its one stream and the wake, and a
group member on its joined socket and the wake: L applies. Whether the preset's scouting group is a second
input of a group member's seat (`begin_answering`) is **M**: the wait's set size, read once in a debug build.

**L's limits (P).** A stream's lone wait is not a blocking `recv` bounded by `SO_RCVTIMEO`: Winsock leaves a
stream whose receive timed out in an indeterminate state, so its bound is the event wait's timeout. The wake
is not a datagram to the group's port: the joined socket shares that port with the host's other members
(`windows/group.rs` module doc), and a datagram sent to it may be delivered to another member's socket. The
wake is the seat's event, set by the waker beside the packet it posts now. A seat whose set grows past one
input goes back to the port's wait; the socket stays associated, and a receive posted with the event's low bit
set queues nothing to it.

**The verdict each reading gives.**

| reading | then |
|---|---|
| W-M1: W's services a message above the table's W5 row | H1: the entry named is removed from W5; L, Z, R wait |
| W-M2 on `multicast/off/thr/8`'s subscriber: kernel samples a datagram above P's in the port's dequeue and completion | H3: L, for the client side and group members; the server side keeps the port |
| W-M2 on `tcp/off/rtt/8`: kernel samples a round trip above P's in the receive's request and completion, the group level | H2: the arm Z first (one constant, below); R only where Z's third entry leaves the excess |
| W-M2: the excess in user samples (`posted.rs` frames, or the engine's pass) | H4: neither form; the frames named are the work |
| W-B0: `1e2335e479` did not move the rows against `58c9f0b919` | the excess predates W5 (the event model had it too): H2 and H3 are not W5's, H4 first |

**Per cell.** "M1" is W5's count a message by the table (W against P) and the services it reads; "M2" what the
trace reads; "arm" the build that measures a cure directly.

| cell (rows) | side | M1, W5 against P | M2 | arm |
|---|---|---|---|---|
| `tcp/off/rtt/8`, `/64`, `/1024` (`rtt_p50_us`, `pong_cpu_ns_per_rtt`) | pong, ping | a round trip 3 (`NtRemoveIoCompletionEx` 1, `NtDeviceIoControlFile` 2) against 4 (`NtDeviceIoControlFile` 3, `NtWaitForSingleObject` 1) | each side's seat thread: kernel samples a round trip by the request's build and completion, the port, the scheduler; ReadyThread: what readied the seat and from which wait | Z on both sides; L on the ping alone |
| `tcp/on/rtt/*` (the same rows) | ping | as above; the ping's kernel time is 1.03 of P's here against 1.20 off, so equal W counts off and on put the move on P's side | as above | as above |
| `multicast/off/thr/8`, `/64`, `/1024`, `multicast/on/thr/1024` (`cpu_ns_per_msg`) | subscriber | a datagram 2 (`NtRemoveIoCompletionEx` 1, `NtDeviceIoControlFile` 1) against 2 (`NtDeviceIoControlFile` 1, `NtWaitForSingleObject` 1) | the cell that isolates H3: the port's dequeue and completion against P's event wait | L |
| `multicast/*/rtt/*` (`rtt_p50_us`, `/off/1024` and `/on/8` `rtt_p99_us`, `/on/8` `pong_cpu_ns_per_rtt`) | pong, ping | a round trip 4 (the dequeue 1; `sendto`, the post that takes the own answer in place, the post that pends: `NtDeviceIoControlFile` 3) against 4; a second `NtRemoveIoCompletionEx` a round trip means the own answer was not taken in place (H1) | as the subscriber's, on both sides | L |

**W-M0, read from the run of section 1 (no new run).** Each side's user and kernel seconds
(`cpu_user_s_*`, `cpu_sys_s_*`: `GetProcessTimes` of the ended program) over its own messages, the median of
the 3 repetitions, W over P; the server side is the pong and the subscriber. Windows charges those times in
whole clock ticks (the figures are multiples of 1/64 s), so a side's figure is good to about 1 percent over the
2 to 3 s of a round-trip side and 2 to 3 percent over the 0.5 to 1 s of a subscriber. The ping's user time is
mostly its main thread's spin on the answer (`perf_probe.c`, as upstream's `z_ping` waits) and is not read.

| cell | pong kernel | pong user | ping kernel |
|---|---:|---:|---:|
| `tcp/off/rtt/8`, `/64`, `/1024` | 1.00, 1.09, 1.04 | 1.13, 1.01, 0.95 | 1.20, 1.23, 1.18 |
| `tcp/on/rtt/8`, `/64`, `/1024` | 1.00, 1.24, 1.06 | 1.03, 0.95, 1.02 | 1.02, 1.01, 0.83 |
| `multicast/off/rtt/8`, `/64`, `/1024` | 0.92, 0.98, 0.95 | 1.08, 1.01, 1.14 | 1.09, 1.22, 1.44 |
| `multicast/on/rtt/8`, `/64`, `/1024` | 1.06, 1.08, 0.94 | 0.99, 1.01, 0.81 | 1.13, 1.41, 0.93 |

| cell | subscriber kernel | subscriber user |
|---|---:|---:|
| `multicast/off/thr/8`, `/64`, `/1024` | 1.00, 1.11, 1.38 | 0.87, 1.21, 0.72 |
| `multicast/on/thr/1024` | 1.10 | 1.39 |

What it says:

1. **The tcp round trip's kernel excess is the ping's, with batching off.** The ping's kernel time is 1.18 to
   1.23 of P's and the pong's 1.00 to 1.09, though both seats make the same receive a round trip (the dequeue
   and the post). With batching on, which changes no receive, the ping's is level (1.01 to 1.02 at 8 and 64 B):
   W's ping falls from 121 to 96 us of kernel time a round trip (the process's life over its round trips) where
   P's falls from 101 to 94. What the ping does and the pong does not is put from the program's thread while
   its seat finishes the pass (the pong answers in its seat): C2 (b), which C1 carries, or the put's send with
   batching off. So H2 and H3 are not where the tcp rows are lost on this reading; the Z arm is expected to
   move none of them and is run as the control that says so, beside the C1 arm. W-M1's services a round trip
   of the ping, off against on (a lock's sleep and wake, `NtWaitForAlertByThreadId` and
   `NtAlertThreadByThreadId`), say which of the two.
2. **The group's round trip has the same shape:** the ping's kernel time 1.09 to 1.44 (0.93 at `on/1024`),
   the pong's 0.92 to 1.08.
3. **The subscriber's split has no direction** across the sizes at the tick's grain (kernel 1.00 to 1.38, user
   0.72 to 1.39): W-M0 does not tell H3 from H4 for the group; W-M2 does.

**The group's put, from the put to the socket (R), against zenoh-pico's.** Read at `33c7c5fa6e` for the
zenoh-pico preset on Windows (`multi-thread`, so each face's send place is its own, `wz_face_places`; no group
beside unicast links, so the session's transport is its one group), batching off; zenoh-pico's at the pinned
vendor tree. "Entries" are kernel entries a message on the putting thread.

| step | wz | entries | zenoh-pico | entries |
|---|---|---:|---|---:|
| the put | `Session::put_on_faces` (`crates/wz-capi-coop/src/engine.rs`): a session whose transport is its group has no face awake, so C1's `put_prepared` is not asked | 0 | `_z_write` (`src/net/primitives.c`) | 0 |
| the decision | `live_to_publish` takes the session's lock (`RawLock`, `crates/wz-host-sync/src/lib.rs`); `decide_put` reads the filter's row, its way and verdict, `row_key` names the key, `groups_reached` the groups; the lock let go | 0 free; 2 held (`WaitOnAddress` here, `WakeByAddressSingle` in the holder's release, the same process) | `_z_declared_keyexpr_alias_to_wire` (`src/session/keyexpr.c`) reads the declaration with no lock | 0 |
| the transmit lock | `put_on_group_rows` -> `group_leg` holds the group row's send place (`engine/direct.rs`) | 0 free | `_z_transport_tx_mutex_lock` (`src/transport/common/tx.c`) | 0 free |
| the frame | `GroupTx::publish` -> `multicast_tx_publication` into the place's batch; `push_encoded` reads `lead()`, a flag once the first JOIN left (`crates/wz-session-mcu/src/group_drive/stage.rs`) | 0 | `_z_transport_tx_send_n_msg_inner` | 0 |
| the address | `WindowsUdpSocket::send_to` (`windows/net.rs`) writes the group into a `SOCKADDR_STORAGE` on the stack (`RawAddr::of`) each send | 0 | `_z_send_udp_multicast` passes the endpoint resolved at the open (`udp_multicast_windows.c`) | 0 |
| the send | `sendto` on the non-blocking send socket (`HostGroupTransport::try_send_to_group`, `crates/wz-runtime-posix/src/multicast.rs`) | 1 | `sendto` on the blocking send socket | 1 |
| room | a wait on the socket (`room_wait`) only after `WSAEWOULDBLOCK` | 0 | the blocking `sendto` waits in the call | 0 |
| the wake | `group_sent` makes the row due and wakes the seat only where the driver holds a frame its socket refused (`engine/direct.rs`) | 0 | none | 0 |
| socket options | hop limit, interface, loopback and traffic class set once at the join (`multicast.rs` `sent_from`) | 0 | `IP_MULTICAST_IF` set once at the open | 0 |

What it says:

1. **The send itself costs W what it costs P:** one `sendto` a message, no option set again, no address
   resolved in the kernel, no event registered, no wake. The send path holds no other share.
2. **The one difference is the take of the session's lock**, which zenoh-pico's put does not make. It costs
   nothing while the lock is free, and a sleep and a wake while the seat holds it. The ping meets it: its seat
   hands the answer out and wakes the ping's thread, then takes the session again in the same pass (each record
   is dispatched under the lock, and `Session::group_look`, the look after the step, takes `self.lock()`),
   while the ping's put takes it from the program's thread. The pong answers inside its seat's callback, with
   no other thread on the lock, which fits its kernel time at P's (0.92 to 1.08) beside the ping's (1.09 to
   1.44). It is the share 2.1 and 3.1 name for the stream (C2 (b)), the same shape as W-M0's point 1.
3. **C1 does not remove it here.** `put_prepared` answers `None` for a session that joins a group and is
   asked only where a face is awake, and a group session's bare put is never planned (`decide_put`,
   `groups_left`), so no prepared put exists. The C1 arm is expected to leave every `multicast` row where it
   is; a row that moves under C1 alone says the share is elsewhere.
4. **The own datagram is not the ping's loss.** Each side's group socket hands it its own datagram (the
   loopback is on for both, or the other process on the host reads nothing). W drops it at the link by its send
   socket's address (`HostGroupReceive::receive`); P's link compares against the wildcard address
   `getsockname` gave its send socket, never equal, so its transport decodes and drops it in user time. Both
   side receives it alike in W and P, and the pong, which receives one too, is not lost.

**The arm, C1g** (`perf-1209-g`, `941c7b3160` on `33c7c5fa6e`): a take that sends a filter's bare put to
every group keeps the key, the declaration the groups are told it by and the facts (`PreparedPuts::keep_group`,
one word more a slot), and the bare puts after it go to the group rows with nothing of the session taken
(`Session::put_prepared_group`); every hold that moves what it stands on forgets it, as C1's, and a link set
stated on a filter now forgets both forms. It moves only a session whose puts go to its groups alone, so the
three packages (main, C1, C1g) part the shares: C1 against main the stream's, C1g against C1 the group's.
Expected: the ping's kernel time on `multicast/*/rtt/*` to P's (estimate); `multicast/*/thr/*`'s publisher's
user time down by the take. W-M1 on `multicast off rtt 8` reads the ping's `NtWaitForAlertByThreadId` and
`NtAlertThreadByThreadId` a round trip, above zero on main and C1 and zero on C1g; W-M2's ReadyThread reads a
second readying of the ping's thread a round trip, by the seat, from `RawLock::lock_contended`. It is a
change of the engine, not a measurement build: it lands only on that reading.

**Size.** L: a mode of the same slot in `windows/posted.rs` (the event, the post with its low bit) and of
`WindowsWaits::waited` (one socket and the wake), the wake's event in `Port::post_wake`; Windows only, no
Linux build moves. Z: for streams, `COMPLETES_INTO_BUFFER` of `windows/stream.rs` to `false`, which routes the
read to `try_read` and `Posted::read_in_call` as a reader that reads in the call; one constant, an arm for
the measurement before it is a choice. R: a host type of its own (`RIOCreateCompletionQueue` with the port as
its notice, `RIORegisterBuffer` of the receive pool once at the open, sockets made with
`WSA_FLAG_REGISTERED_IO`, the listener's accepted sockets too), the registered pool a row of the working set
the `rss_kib` rows now win; written only on H2 with Z short.

## 4. What is not a cause here

- The resident set: every `rss_kib` row is WIN on this run.
- The clock: one `QueryPerformanceCounter` a reading, the frequency read once (`monotonic_ns`,
  `crates/wz-host-sync/src/windows.rs`), win-perf S4's form.
- The owners' pool (`read-team`): not built in the zenoh-pico preset.

## 5. Measurements for the main session

`<run-args>` and `<dir>` are `docs/pico-perf-matrix.md` section 6's, with the plan of the package of
section 1 or of the newest preset package of main.

- **W-M0, the split a message, from the run of section 1**: read in 3.3, no new run.
- **W-M1, the entries a message** (elevated shell; W0a), one call a cell: `tcp on thr 8`, `tcp off thr 8`,
  `tcp off rtt 8`, `tcp on rtt 8`, `multicast off rtt 8`, `multicast off thr 8`, `multicast on thr 1024` (3.3
  for what each line decides):
  `powershell -NoProfile -ExecutionPolicy Bypass -File <dir>\perf_matrix.ps1 -Mode count <run-args> -Transports tcp -Workloads thr -Batching on -Sizes 8 -WindowS 2`,
  then `python3 scripts/host-bench/perf_matrix.py windows-counts <run>/counts.jsonl`.
- **W-M2, where the time goes** (win-io-structure M2): `xperf -on PROC_THREAD+LOADER+PROFILE+CSWITCH+DISPATCHER
  -stackwalk Profile+CSwitch+ReadyThread`, one repetition of the cell by `-Mode run <run-args> -Reps 1`, `xperf -d
  <dir>\m2.etl`, read with the package's PDB for wz's frames: `tcp on thr 8` (the publisher: user time by
  function), `tcp off rtt 8` (the ping: what readied its main thread and after which wait; the pong's kernel
  time by module), `multicast off thr 8` (the subscriber: kernel time by module a datagram); for 3.3, each
  side's seat thread of `tcp off rtt 8` and `multicast off rtt 8` as well, its kernel samples by function and
  the ReadyThread of each wake.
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
