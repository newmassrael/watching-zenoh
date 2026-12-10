# The Linux cells wz loses to zenoh-pico, by cause (lane perf-1209)

Status: reading and design, 2026-12-09, on `origin/main` `a6db769dd5`. Nothing here was built, run or measured
by this lane. The figures of section 1 are those of one run the main session made (L-M0 of
`docs/design/perf-cells-win-1209.md` section 5); the verdicts are the gate's own lines in that run's log. The
per-side figures of section 2 are the same log's (the gate prints each figure of a cell, each side's user and
kernel seconds and peak resident set among them); what this note divides them into is arithmetic on those lines,
not a run. Every attribution is marked: **R** read from the code, **L** read from that run's figures, **E** a
reading an earlier lane made (the note it is in), **M** a cell to measure (section 6). A structure whose cause is
still **M** is a candidate, and says what reading decides it. It is the Linux companion of
`docs/design/perf-cells-win-1209.md` (C1 to C3 there) and extends `docs/design/rss-parity.md`; it changes
neither.

## 1. The reading

Run `host-20261208T231519-25` on the Linux host held for it, 3 repetitions, client side on CPUs 1 and 5, server side
on 2 and 6 (one whole core a side). Arm W the zenoh-pico preset of `libwz_capi_pico` on the cooperative engine
without `std` (features `os-host, link-udp, scout, peer, multicast-transport, query, queryable, liveliness,
liveliness-get, multi-thread, lease-expiry-close, tables-on-use`, built as the size gate's `pico-client-coop-nostd`),
arm P zenoh-pico `6a881c21dad1` as the same build. 210 cells measured, 6 lost (the reference, in
`tcp/off/thr/1024` and `tcp/on/thr/1024`), 72 not applicable.

| set | rows | WIN | TIE | LOSS | reference lost |
|---|---:|---:|---:|---:|---:|
| tcp and multicast, gated rows | 84 | 13 | 15 | 50 | 6 |

The 13 won are every multicast throughput figure (W ahead 0.30 to 0.86 of P's cost) and one multicast round
trip's pong CPU. Must-win counts a TIE as not won, so the work is the 65 rows that are not WIN. Each row (W and
P the medians; a cost ratio, below 1 W ahead; the cause is section 2's):

| row | W | P | cost ratio [interval] | verdict | cause |
|---|---:|---:|---|---|---|
| `tcp/off/rtt/8/rtt_p50_us` | 23.08 | 21.7 | 1.064 [0.988, 1.096] | TIE | C2 |
| `tcp/off/rtt/8/rtt_p99_us` | 29.02 | 26.82 | 1.082 [1.029, 1.143] | LOSS | C2 |
| `tcp/off/rtt/8/pong_cpu_ns_per_rtt` | 1.278e+04 | 1.116e+04 | 1.145 [1.037, 1.196] | LOSS | C2 |
| `tcp/off/rtt/8/rss_kib` | 5196 | 4868 | 1.067 [1.041, 1.070] | LOSS | C4 |
| `tcp/off/thr/8/msgs_per_s` | 2.694e+05 | 2.944e+05 | 1.093 [1.028, 1.170] | LOSS | C1 |
| `tcp/off/thr/8/cpu_ns_per_msg` | 6883 | 6418 | 1.072 [0.995, 1.145] | TIE | C1 |
| `tcp/off/thr/8/rss_kib` | 5108 | 4824 | 1.059 [1.058, 1.059] | LOSS | C4 |
| `tcp/off/rtt/64/rtt_p50_us` | 23.36 | 21.65 | 1.079 [1.021, 1.087] | LOSS | C2 |
| `tcp/off/rtt/64/rtt_p99_us` | 28.64 | 27.36 | 1.047 [1.004, 1.094] | LOSS | C2 |
| `tcp/off/rtt/64/pong_cpu_ns_per_rtt` | 1.213e+04 | 1.134e+04 | 1.070 [1.039, 1.198] | LOSS | C2 |
| `tcp/off/rtt/64/rss_kib` | 5256 | 4864 | 1.081 [1.015, 1.081] | LOSS | C4 |
| `tcp/off/thr/64/msgs_per_s` | 2.692e+05 | 3.004e+05 | 1.116 [1.090, 1.321] | LOSS | C1 |
| `tcp/off/thr/64/cpu_ns_per_msg` | 6850 | 6359 | 1.077 [1.071, 1.237] | LOSS | C1 |
| `tcp/off/thr/64/rss_kib` | 5112 | 4820 | 1.061 [1.059, 1.061] | LOSS | C4 |
| `tcp/off/rtt/1024/rtt_p50_us` | 22.45 | 22.12 | 1.015 [0.976, 1.096] | TIE | C2 |
| `tcp/off/rtt/1024/rtt_p99_us` | 29.16 | 28.27 | 1.031 [0.978, 1.197] | TIE | C2 |
| `tcp/off/rtt/1024/pong_cpu_ns_per_rtt` | 1.206e+04 | 1.175e+04 | 1.026 [0.966, 1.187] | TIE | C2 |
| `tcp/off/rtt/1024/rss_kib` | 5188 | 4868 | 1.066 [1.066, 1.067] | LOSS | C4 |
| `tcp/on/rtt/8/rtt_p50_us` | 23.68 | 21.85 | 1.084 [1.031, 1.126] | LOSS | C2 |
| `tcp/on/rtt/8/rtt_p99_us` | 29.02 | 28.22 | 1.028 [0.985, 1.220] | TIE | C2 |
| `tcp/on/rtt/8/pong_cpu_ns_per_rtt` | 1.228e+04 | 1.083e+04 | 1.134 [1.023, 1.186] | LOSS | C2 |
| `tcp/on/rtt/8/rss_kib` | 5192 | 4864 | 1.067 [1.053, 1.080] | LOSS | C4 |
| `tcp/on/thr/8/msgs_per_s` | 3.048e+06 | 3.931e+06 | 1.290 [1.252, 1.319] | LOSS | C1, C1k |
| `tcp/on/thr/8/cpu_ns_per_msg` | 632.9 | 470.6 | 1.345 [1.212, 1.369] | LOSS | C1, C1k |
| `tcp/on/thr/8/rss_kib` | 5112 | 4828 | 1.059 [1.058, 1.061] | LOSS | C4 |
| `tcp/on/rtt/64/rtt_p50_us` | 23.96 | 22.08 | 1.085 [0.808, 1.189] | TIE | C2 |
| `tcp/on/rtt/64/rtt_p99_us` | 28.79 | 27.28 | 1.055 [0.772, 1.189] | TIE | C2 |
| `tcp/on/rtt/64/pong_cpu_ns_per_rtt` | 1.235e+04 | 1.123e+04 | 1.100 [0.983, 1.309] | TIE | C2 |
| `tcp/on/rtt/64/rss_kib` | 5196 | 4868 | 1.067 [1.032, 1.086] | LOSS | C4 |
| `tcp/on/thr/64/msgs_per_s` | 2.233e+06 | 3.159e+06 | 1.414 [1.251, 2.773] | LOSS | C1, C1k |
| `tcp/on/thr/64/cpu_ns_per_msg` | 847.1 | 578.5 | 1.464 [1.243, 3.482] | LOSS | C1, C1k |
| `tcp/on/thr/64/rss_kib` | 5108 | 4824 | 1.059 [1.058, 1.061] | LOSS | C4 |
| `tcp/on/rtt/1024/rtt_p50_us` | 24.32 | 22.71 | 1.071 [1.069, 1.132] | LOSS | C2 |
| `tcp/on/rtt/1024/rtt_p99_us` | 30.48 | 28.44 | 1.072 [1.045, 1.128] | LOSS | C2 |
| `tcp/on/rtt/1024/pong_cpu_ns_per_rtt` | 1.288e+04 | 1.168e+04 | 1.103 [1.027, 1.223] | LOSS | C2 |
| `tcp/on/rtt/1024/rss_kib` | 5112 | 4864 | 1.051 [1.043, 1.081] | LOSS | C4 |
| `multicast/off/rtt/8/rtt_p50_us` | 18.01 | 16.4 | 1.098 [1.055, 1.127] | LOSS | C3 |
| `multicast/off/rtt/8/rtt_p99_us` | 23.98 | 22.02 | 1.089 [1.074, 1.104] | LOSS | C3 |
| `multicast/off/rtt/8/pong_cpu_ns_per_rtt` | 8877 | 9687 | 0.916 [0.837, 1.128] | TIE | C3 |
| `multicast/off/rtt/8/rss_kib` | 5220 | 4864 | 1.073 [1.047, 1.073] | LOSS | C4 |
| `multicast/off/thr/8/rss_kib` | 5112 | 4824 | 1.060 [1.058, 1.060] | LOSS | C4 |
| `multicast/off/rtt/64/rtt_p50_us` | 17.77 | 16 | 1.110 [1.048, 1.172] | LOSS | C3 |
| `multicast/off/rtt/64/rtt_p99_us` | 23.07 | 21.49 | 1.074 [0.146, 1.164] | TIE | C3 |
| `multicast/off/rtt/64/pong_cpu_ns_per_rtt` | 9138 | 9049 | 1.010 [0.952, 1.071] | TIE | C3 |
| `multicast/off/rtt/64/rss_kib` | 5216 | 4860 | 1.073 [1.062, 1.077] | LOSS | C4 |
| `multicast/off/thr/64/rss_kib` | 5116 | 4824 | 1.061 [1.060, 1.061] | LOSS | C4 |
| `multicast/off/rtt/1024/rtt_p50_us` | 18.15 | 17.04 | 1.065 [1.048, 1.105] | LOSS | C3 |
| `multicast/off/rtt/1024/rtt_p99_us` | 23.54 | 22.47 | 1.048 [1.015, 1.108] | LOSS | C3 |
| `multicast/off/rtt/1024/rss_kib` | 5076 | 4864 | 1.044 [1.031, 1.074] | LOSS | C4 |
| `multicast/off/thr/1024/rss_kib` | 5108 | 4820 | 1.060 [1.057, 1.061] | LOSS | C4 |
| `multicast/on/rtt/8/rtt_p50_us` | 18.42 | 16.21 | 1.137 [1.081, 1.179] | LOSS | C3 |
| `multicast/on/rtt/8/rtt_p99_us` | 24.23 | 21.54 | 1.125 [1.095, 1.157] | LOSS | C3 |
| `multicast/on/rtt/8/pong_cpu_ns_per_rtt` | 8976 | 8872 | 1.012 [0.917, 1.079] | TIE | C3 |
| `multicast/on/rtt/8/rss_kib` | 5076 | 4864 | 1.044 [1.042, 1.056] | LOSS | C4 |
| `multicast/on/thr/8/rss_kib` | 5108 | 4824 | 1.059 [1.058, 1.061] | LOSS | C4 |
| `multicast/on/rtt/64/rtt_p50_us` | 19.04 | 16.77 | 1.135 [1.101, 1.161] | LOSS | C3 |
| `multicast/on/rtt/64/rtt_p99_us` | 25.85 | 22.11 | 1.169 [1.096, 1.441] | LOSS | C3 |
| `multicast/on/rtt/64/pong_cpu_ns_per_rtt` | 9819 | 9520 | 1.031 [0.990, 1.172] | TIE | C3 |
| `multicast/on/rtt/64/rss_kib` | 5080 | 4856 | 1.046 [1.045, 1.060] | LOSS | C4 |
| `multicast/on/thr/64/rss_kib` | 5116 | 4820 | 1.061 [1.061, 1.061] | LOSS | C4 |
| `multicast/on/rtt/1024/rtt_p50_us` | 19.01 | 17.22 | 1.104 [1.093, 1.143] | LOSS | C3 |
| `multicast/on/rtt/1024/rtt_p99_us` | 27.4 | 22.49 | 1.218 [1.059, 1.272] | LOSS | C3 |
| `multicast/on/rtt/1024/pong_cpu_ns_per_rtt` | 9656 | 9551 | 1.011 [0.914, 1.057] | TIE | C3 |
| `multicast/on/rtt/1024/rss_kib` | 5160 | 4856 | 1.063 [1.044, 1.070] | LOSS | C4 |
| `multicast/on/thr/1024/rss_kib` | 5112 | 4816 | 1.061 [1.061, 1.063] | LOSS | C4 |

By cause: C4 (the resident set) 22 rows, C2 (a stream's round trip) 18, C3 (a group's round trip) 17, C1 (a
put's user time) 8, four of them with C1k (a batched put's kernel time).

## 2. The causes

### 2.1 C1: the publisher's work a put, in user mode

Each side's CPU a message, split by the side's user and kernel seconds in the proportion the run measured them
(ns; P, W; **L**):

| cell | publisher's CPU a message | its user part | its kernel part | subscriber's user part | subscriber's kernel part |
|---|---|---|---|---|---|
| tcp off thr 8 | 3382, 3742 | 772, 1079 (+306) | 2610, 2663 (+54) | 1098, 1161 | 1938, 1980 |
| tcp off thr 64 | 3344, 3715 | 743, 1073 (+330) | 2601, 2642 (+41) | 1023, 1113 | 1939, 2023 |
| tcp on thr 8 | 216, 327 | 214, 306 (+93) | 2, 21 (+18) | 246, 277 | 9, 27 |
| tcp on thr 64 | 262, 446 | 212, 333 (+121) | 50, 113 (+63) | 267, 324 | 49, 78 |
| multicast off thr 8 | 10290, 3049 | 1863, 810 (+-1053) | 8427, 2239 (+-6188) | 1290, 1031 | 1922, 1208 |
| multicast on thr 8 | 417, 294 | 315, 265 (+-51) | 102, 29 (+-73) | 236, 274 | 23, 13 |
| multicast on thr 64 | 936, 387 | 554, 282 (+-272) | 382, 105 (+-277) | 294, 303 | 95, 50 |

Where one put is one send (batching off), the send's kernel time is level (2,610 against 2,663 ns at 8 B) and W's
put costs 306 to 330 ns more of user time, 1.40 and 1.44 times P's: that is the whole LOSS of `tcp/off/thr/8` and `/64`
(`msgs_per_s` 1.09 and 1.12). With batching on the publisher is the bottleneck of both arms and W's put costs
93 to 121 ns more of user time (1.43 and 1.57 times P's). The same shape as the Windows cells (C1 there: 1.41
times P's user time a batched put, 1.23 to 1.30 unbatched). The multicast throughput cells, where W wins, put
through a group, which C1's structure leaves on the take (section 3.1).

**Where (R, E).** wz's put on the compared build, which is zenoh-pico's preset (`configs/zenoh-pico_defconfig`:
`peer`, so `listen`, and `multi-thread`, so `threads`, without `face-send-places`), is the send-lock form
(`wz_send_lock`, `crates/wz-capi-coop/build.rs`): it takes the session's send lock, then the session's lock,
decides the put, looks up the filter's row and its plan, lets the session go and sends each face's leg under
the send lock (`Session::fan_out_unheld`, `Session::fan_out_after_take`);
zenoh-pico's is a counted reference, the filter's flag, the transmit mutex and the encode
(`docs/batch-tx-cost.md` section 1). **M**: whether C1's structure, built on the landing candidate
(`perf-1209-land`), removes the 306 ns and the 93 to 121 ns (M4 of section 6).

**The put by stage, counted (E).** `pico-compare.sh opprofile` at a65c97f3d8 (8 B over tcp, one send a put;
the run `opprofile-runs/host-20261209T140137-2745300` of its tree, `per-op.tsv` and `put-*-{2000,12000}`):
instructions a put, the 12,000-put run less the 2,000-put one over 10,000, each function's own (self) count
summed by the stage it belongs to, the calls of each stage read from the calling tree of the same runs.

| stage | P | W | W less P | W's functions (P's) |
|---|---:|---:|---:|---|
| the door | 655 | 306 | -349 | `publisher_write`, the payload's read and drop (`_z_publisher_put_impl`, the payload's copy, `malloc` and `free`) |
| the decision | 138 | 1,288 | +1,150 | `put_on_links` 313, `fan_out_unheld` 419 of its own, `decide_put` 120, `behind` 90 with the face's lock, the hold's drop that writes the verdicts again (the session's weak count, the filter's flag) |
| the message to its link | 52 | 456 | +404 | `send_as` 148, `dispatch_network_message_in` 189, `TxRoute::write` 119 (`_z_send_n_msg`) |
| frame and encode | 763 | 876 | +113 | `push_within` 224, `frame_room` and the room's lease, `write_wire`, the numbers (the `_z_wbuf` writes, the encoders) |
| the hand-over to the socket | 372 | 1,005 | +633 | `send_batch`, `offer_lent`, `emit_on_link`, `tx_slot_send`, `hand_over`, `write_owed` (`first_mark` three times, `begin_take`, `end_take`), `publish_marked`, the ring's holds (the transmit mutex, `_z_transport_tx_send_n_msg`, the buffer's reset) |
| the send call | 407: 167, and 240 of calls through the library's table and the link's write | 130 | -277 | `send` (`send`, `_z_link_send_wbuf`, `_z_tcp_write`) |
| the probe | 152 | 152 | 0 | |
| not placed | 0 | 14 | +14 | |
| **a put** | **2,539** | **4,229** | **+1,690** | net of the paced loop: 2,375 and 4,065, 1.71 |

The decision is two thirds of the difference: a bare put takes the session, decides, and walks the faces,
each under its place, with a hold whose drop writes the filters' verdicts again, where P reads a flag. It is what
C1's structure (3.1) removes; how much of it a prepared put still pays is M4's count (the same opprofile on the
lane's tip). The rest, 1,037, is the path from the session's message to the socket: three layers that hand one
message on (`send_as`, `dispatch_network_message_in`, `TxRoute::write`) and a transmit ring a writer leases a
slot of, marks and then takes again to write (`tx_ring.rs`), where P holds one mutex across the encode and the
send. With batching on, the hand-over is paid once a batch and the decision and the three layers every put:
the batched put's 93 to 121 ns are the decision and the layers. The encode is level (+113 of 876).

The subscriber's side is level in instructions: `subprofile` of 64 B at the same tree
(`subprofile-runs/host-20261209T141635-2745304`) counts 4,032 (P) and 4,063 (W) a message received, net, 1.01,
and as many reads and waits a message (0.988 and 0.991 reads, 0.978 and 0.981 waits). Its time cells
(latency, the resident set) are not read from it.

### 2.2 C1k: the batched put's kernel time

With batching on, W's publisher spends 18 (8 B) and 63 (64 B) ns more of kernel time a put, 10 and 2.3 times P's,
and its subscriber 18 and 29 ns more, 3.0 and 1.6 times. P's figures are those of a 2,048 byte batch sent when
full (`vendor/zenoh-pico/src/transport/common/tx.c` @ `_z_transport_tx_batch_overflow(`, **R**); both arms
negotiate the same batch size (`BATCH_UNICAST_SIZE`, **R**). The W publisher's process also spends more than one
CPU's worth of time where P's spends one (user and kernel 11.0 s against 9.5 s at 8 B, **L**): a second thread
of W's is busy beside the one that puts.

Two readings fit and the run cannot tell them apart: W sends a batch before it is full (more sends a put, and
more receives a message on the other side), or W's sends find the stream full more often and pay for it in
calls P does not make. The code favours the second (section 4.1, **R**): W writes a full batch from the thread
that filled it, but through a non-blocking send, and when the stream is full both the waiting sender and the
link's reader wait for its room and write what the link owes; P blocks in one send. **M**: the calls of each kind
a batched put costs, their failures and the thread that makes them (M2: `PICO_CMP_BATCH=1
scripts/pico-compare.sh profile` and `tids`).

M2 refutes both (**L**, tree 43a41d1ddc, `strace -f -c` of the publisher, 3 s):

| put | P `sendto` | W `sendto` | errors | P wait calls | W wait calls | late slots P, W |
|---|---:|---:|---:|---:|---:|---|
| 8 B at 2,000,000/s | 42,005 | 42,004 | 0, 0 | 31 `pselect6` | 36 `poll` | 89, 2,992 |
| 64 B at 1,000,000/s | 105,005 | 105,004 | 0, 0 | 38 `pselect6` | 44 `poll` | 2,975, 2,997 |

Both arms send one full batch a call (6,000,000 puts in 42,004 calls, 143 eight-byte messages a 2,048 byte
batch), so W does not send early; no `sendto` failed and W's waits are some ten a second, its reader's idle
cadence, so the stream was never full and no second writer woke. `tids` (8 B, 2 s) puts every W `sendto` on
the putting thread (28,004) and none on the reader, which made 27 `poll` calls in the run. What the calls do
not show is where the publisher's extra kernel time a put goes: W makes no call P does not, as many of them,
none failing. On loopback the sender's `sendto` carries the receiver's delivery to its socket and its wake-up,
so a subscriber that sleeps more often between batches is charged to the publisher; that is a reading, **M**:
the subscriber's calls and wake-ups a batched message (M7). W's late slots (2,992 of 3,000 against 89 at 8 B)
are C1's user time: the publisher cannot keep the pace.

### 2.3 C2: a stream's round trip

| cell | rtt p50 (us, P, W) | rtt min | pong CPU a round trip (ns) | pong's user s | pong's kernel s | ping's CPU a round trip |
|---|---|---|---|---|---|---|
| tcp off rtt 8 | 21.70, 23.08 | 21.16, 22.49 | 11,160, 12,780 | 1.144 | 1.021 | 1.030 |
| tcp off rtt 64 | 21.65, 23.36 | 21.14, 22.80 | 11,340, 12,130 | 1.097 | 0.979 | 1.048 |
| tcp off rtt 1024 | 22.12, 22.45 | 21.59, 21.82 | 11,750, 12,060 | 1.082 | 0.989 | 1.002 |
| tcp on rtt 8 | 21.85, 23.68 | 21.43, 23.23 | 10,830, 12,280 | 1.173 | 0.993 | 1.055 |
| tcp on rtt 1024 | 22.71, 24.32 | 22.16, 23.82 | 11,680, 12,880 | 1.148 | 0.989 | 1.049 |

(The ratios of the last four columns are W over P, **L**.) The round trip is 1.3 to 1.8 us longer in every
percentile including the least (at 1024 B unbatched 0.2 to 0.9 us, a TIE but for its resident set), the pong spends 0.3 to 1.6 us more CPU on it, all of it user time (its kernel
time is level or lower), and the ping's main thread, which spins on the answer, spends what the round trip
lasts. A round trip is the pong's read, its delivery to the callback and the callback's put: its user time is
the path. One put a round trip is C1's (0.3 us on the unbatched path, 2.1); the rest, up to 1.3 us, is the read
and the delivery. Unlike Windows (C2 there, a wake of the seat), nothing here points at a wait: the kernel times
are level. **M**: the instructions a round trip on each side (M3, `PICO_CMP_RTT_TOOL=perfstat`, whose events
include `instructions`), and the C1 arm's round trip (M4): what of the 1.3 to 1.8 us C1 takes, and what is
left to the receive.

### 2.4 C3: a group's round trip

| cell | rtt min (us, P, W) | rtt p50 | rtt p99 | ping's kernel s | pong's CPU a round trip |
|---|---|---|---|---|---|
| multicast off rtt 8 | 13.47, 17.48 | 16.40, 18.01 | 22.02, 23.98 | 0.652 | 0.916 |
| multicast off rtt 64 | 12.82, 17.28 | 16.00, 17.77 | 21.49, 23.07 | 0.618 | 1.010 |
| multicast off rtt 1024 | 14.93, 17.64 | 17.04, 18.15 | 22.47, 23.54 | 0.663 | 0.910 |
| multicast on rtt 8 | 13.58, 17.91 | 16.21, 18.42 | 21.54, 24.23 | 0.621 | 1.012 |
| multicast on rtt 1024 | 15.01, 18.41 | 17.22, 19.01 | 22.49, 27.40 | 0.635 | 1.011 |

(**L**.) Here W spends less CPU than P on both sides (the ping's kernel time 0.62 to 0.66 of P's, the pong's
CPU level or below) and the round trip is longer, most at its least: 2.7 to 4.5 us at the minimum, 1.1 to 2.2 at
the median. Less work and more time is a wait: P's ping process spends more time in the kernel and answers sooner, which
is the shape of a thread that is awake when the datagram lands against one that is woken by it. Both arms
wait for a group's datagram in the receive itself (section 4.2, **R**), so the difference is not the form of the
wait but what each thread does between two datagrams. **M**: the calls a round trip on each side and the thread
of each, and how long the reply's wake took (M6).

### 2.5 C4: the resident set

`rss_kib` is the sum of a cell's two processes' peaks. Each side (KiB; P, W; **L**):

| cell | client | W - P | server | W - P |
|---|---|---:|---|---:|
| `tcp/off/rtt/8` | 2448, 2712 | +264 | 2416, 2484 | +68 |
| `tcp/off/rtt/64` | 2448, 2776 | +328 | 2416, 2480 | +64 |
| `tcp/off/rtt/1024` | 2448, 2712 | +264 | 2420, 2480 | +60 |
| `tcp/off/thr/8` | 2408, 2584 | +176 | 2416, 2524 | +108 |
| `tcp/off/thr/64` | 2408, 2588 | +180 | 2412, 2524 | +112 |
| `tcp/on/rtt/8` | 2448, 2712 | +264 | 2420, 2480 | +60 |
| `tcp/on/rtt/64` | 2448, 2712 | +264 | 2412, 2484 | +72 |
| `tcp/on/rtt/1024` | 2448, 2636 | +188 | 2416, 2476 | +60 |
| `tcp/on/thr/8` | 2412, 2584 | +172 | 2416, 2528 | +112 |
| `tcp/on/thr/64` | 2408, 2584 | +176 | 2416, 2524 | +108 |
| `multicast/off/rtt/8` | 2448, 2708 | +260 | 2416, 2512 | +96 |
| `multicast/off/rtt/64` | 2448, 2708 | +260 | 2412, 2512 | +100 |
| `multicast/off/rtt/1024` | 2448, 2568 | +120 | 2412, 2508 | +96 |
| `multicast/off/thr/8` | 2412, 2556 | +144 | 2412, 2556 | +144 |
| `multicast/off/thr/64` | 2412, 2560 | +148 | 2412, 2556 | +144 |
| `multicast/off/thr/1024` | 2408, 2556 | +148 | 2412, 2552 | +140 |
| `multicast/on/rtt/8` | 2448, 2584 | +136 | 2416, 2512 | +96 |
| `multicast/on/rtt/64` | 2448, 2568 | +120 | 2408, 2512 | +104 |
| `multicast/on/rtt/1024` | 2448, 2648 | +200 | 2408, 2508 | +100 |
| `multicast/on/thr/8` | 2408, 2552 | +144 | 2416, 2556 | +140 |
| `multicast/on/thr/64` | 2408, 2560 | +152 | 2412, 2556 | +144 |
| `multicast/on/thr/1024` | 2404, 2560 | +156 | 2412, 2552 | +140 |

P's figure is the same in every cell of a role (2,448 ping, 2,408 to 2,412 publisher, 2,408 to 2,420 server
sides): its resident set does not move with the cell. W's has a part that does not move either (server +60 to
+112 on tcp, +96 to +144 on multicast; publisher +144 to +180) and a part that does: the ping's +120 to +328,
the largest of every side, whose value changes between cells of one transport. So the gap is not only static:
the ping adds pages of its own path, by cell.

What the static part is made of was last read on 2026-12-01 (`rss-parity.md` section 1, **E**: the main thread's
stack +116, anonymous +100 to +148 of which the session arena, the library +124, the C library 0 to -56, a
process). The stack's cause (the face table's rows held inline) was removed since (`rss-parity.md` sections 3
and 4, R1 and R2, landed, **R**), and section 6 there names why the library's laid-out text did not hold. So of
the three the coordinator asked to tell apart, the binary's text is the one earlier readings name largest, the
arena the second, the thread stacks the least (the read thread +4); this run carries no page map to confirm it.

The laid-out text was not this build's either. The run-text list was last made from a trace at e65db65617 and
was not changed by the 290 commits from the base to 43a41d1ddc; at 43a41d1ddc only 147 of its 291 lines name a
function of arm W's library (`perf_matrix.py run-text-check` in M1's log, **L**), so about half the code the
run executes lies outside `.text.run`, spread over the text the list was made to keep out of the resident set.
The base's own check line is not read here. Every `rss_kib` row of W is read off that layout: C4's static part
is to be read again under a list made from the measured build, and a perf run now refuses to measure on a stale
list.
**M**: M1 (`PERF_SMAPS=1`, its `smaps_*` figures by part and side, and `perf_matrix.py resident-text` of each
arm's library): each side's resident set by part, and which part the ping's moving pages are.

## 3. The structures

### 3.1 C1: a publisher's put is a write its declaration prepared

The structure of `perf-cells-win-1209.md` section 3.1 (`PreparedPuts`,
`crates/wz-session-core/src/filter_verdicts.rs`; a bare put reads the slot with nothing of the session taken and
sends to the faces the keeping take reached). It is platform-free: it removes the session's take, the row's
look-up and the plan's check from each put of a declared publisher whose word stands. A put through a group goes
by the take as before; the multicast throughput cells, which W wins, are not its cells.

**As first built, it missed the compared build.** It was built where each face's leg is sent apart
(`wz_face_places`). The compared build is the send-lock form (2.1), which compiles none of it: the opprofile of
the lane's tip counted 4,065.8 instructions a put against the base's 4,065.4, and no call of `put_prepared` in
its tree. The measurement looked at the right put; the build carried no part of the structure.

**In the send-lock form.** One structure for both forms of the send places, the form's difference in one narrow
step (`Session::send_prepared`):

1. The slot, its keeping and its forgetting are the same code in both forms (the cfg `wz_prepared_puts`, either
   form). A bare put whose slot stands builds its leg from the slot (`Session::put_prepared`, one body).
2. The send step of the face places' form is `Session::legs_unheld`, unchanged. The send step of the send-lock
   form takes the session's send lock alone (tried, for a put that may be dropped: one that finds it held goes by
   the take, which drops it as before), as zenoh-pico's put takes its transmit lock alone
   (`vendor/zenoh-pico/src/net/primitives.c` @ `_z_session_mutex_unlock(zn);`, then `_z_send_n_msg`), and
   sends each face of the slot's set the leg under it as the take's first pass does
   (`Session::legs_after_take`). A face with no room is not waited for under the lock: the passes after the
   first are the take's own (`Session::put_leg`, from its second pass, `Session::until_room` handed the first
   pass's outcome), which take the session and name the key afresh.
3. The take that finds the plan standing keeps the slot under the session's lock, with the faces it reads up
   (`Session::put_leg`, its first pass).

**Why a put that holds the send lock alone may read the slot.** No lock order moves: the send-lock form already
takes the send lock before the session's lock, and the prepared put takes the first of the two. In this form a
link is placed on a face only under the send lock and a hold of the session (`Session::look`, where a placing is owed, and
`Session::take_link`), whose letting go forgets every slot before the send lock is let go of
(`CoreGuard::letting_go`, `Declarations::publish_verdicts`): a put that holds the send lock reads a set whose
faces hold the links its take read, or a face whose link went since, which `legs_after_take` passes by. An
operation that sends (a declaration, an undeclaration) holds the send lock across its hold, so a prepared put is
wholly before or wholly after it. A close ends the links under the session's lock alone, beside whatever a send
that holds the send lock writes: as beside the take's own legs, which it sends with the session let go of
(`Session::fan_out_after_take`), and a prepared put tells a closed session to the take. A hold that takes the session alone (a peer's declaration read)
moves what a slot stands on only as that hold lets go; a put that read the slot before is a put of a take begun
before that hold, as in the face places' form. The publisher's own undeclaration cannot run across its own put
(the program's contract, as a take's read of the row's key relies on).

**Expected (estimate).** The decision's 1,150 instructions a put (2.1) to about the slot's read and the send
lock's take and release; the three layers and the hand-over (1,037) unchanged, which are the send path's
(`opcost-1209`). **Decided by** the opprofile of the step against the base, 4,065.4 a put net: not lower, and
the structure goes back, both forms with it.

### 3.2 C1k: one writer of a full stream, waiting in its send

The design, its steps, its estimate and the readings that would refute it are section 4.1.

### 3.3 C2: the round trip's receive and delivery

**What, a candidate.** After C1, what remains of C2 is the pong's read and the delivery to its callback, in user
time. The structure that removes a fixed per-message cost on that path is the one the put gets in 3.1, on the
receive side: what a delivery to a declared subscriber decides (its row, its callback, the key's match) kept by
the declaration and read with nothing taken while the tables stand, so a read of one Push is the decode and the
call. It is written only when M3 shows the instructions a round trip on the pong's side above P's once M4 has
taken C1's part, and in which functions (a callgrind profile of the pong, L-M1 of the Windows note, names them).

### 3.4 C3: what a group's reader does between two datagrams

The structure this note first named here, a reader that waits in the group's receive and not in a readiness
wait before it, is already the engine's (section 4.2). The candidates that remain, and the readings that choose
between them, are section 4.2.

### 3.5 C4: the library's text, the arena, the ping's pages

**What.** The structures already named, in the order M1 will rank them: the library's run text laid out by
path, not by name (`rss-parity.md` section 6.3, its own steps), the session arena's rows written when first
taken (`docs/c-abi-migration/base-rss.md` L3), and for the ping's moving part, whatever M1 shows it to be (a
stack the ping's role reaches deeper than the others, or arena pages written by its round trips). **Decided by**
M1. The ratios are 1.04 to 1.08: the fixed part is some 230 to 290 KiB a cell, and no one of these structures
alone is estimated to close it (`rss-parity.md` section 4 left about +124 KiB of text and +60 to +110 of arena a
process).

### 3.6 C1r: the lines of the table of rooms, read with nothing held where no send stands in one

**The reading.** The bare put's instructions in user mode (opprofile `put,none`, the W role, callgrind, the
12,000-put run less the 2,000-put run) by tree, pico's 2,525 to 2,540 throughout:

| tree | wz a put | step |
|---|---:|---:|
| e359527c85 | 2,455 | |
| c4425cc42d^ | 2,843 | +388 (send path) |
| 462226885a | 3,260 | +413 (send path) |
| c5a37feb16 | 3,812 | +440 (send path, the ring) |
| aa81433ed8 | 3,841 | +29 |
| a4e6855fb4 | 4,150 | +309 (engine) |
| a65c97f3d8 | 4,065 | -85 |
| C1 (3.1) | 3,618 | -447 |

The three send-path steps are the send path's (`opcost-1209`). The engine's step, aa81433ed8 to a4e6855fb4,
is the functions `put_on_faces` (+93), its pass closures (+172, one old closure -70) and `LinkRooms::behind`
(45 to 90). Of the ten commits between the two, those that touch a put's pass are four: the first sends a
droppable put through the wait of a send with nothing held (`until_room`, its `SendWait`, a sender named for
each put, a kept chain read before and after each face's send, and the pass's ask for room, so its first pass
asks `passes_over` on each face as well as `BehindWaiters::drops`); the next two give that wait its
no-progress window; the fourth tells it a leg taken from a link that is down. C1 took the closures and
`put_on_faces` off the bare put; `LinkRooms::behind` it did not: 90 a put at C1's tip, the table's lock taken
twice for each face, by the drop's ask and by the pass's, to answer that no send waits there.

**What.** A put that finds no send standing in any face's line reads one word and answers "behind none",
taking no lock. The table of rooms keeps, beside its lock, whether any send stands in a face's line, written
under the lock by every change of the lines (a send's join, its leaving, a face's going, the session's end) and
read without it. Where it reads no send, every `behind` answer is false (a send in a line counts in the line
of each face it joined, so a send that asks for its own line reads one), and so is the set of faces waited on
that an operation of the one-lock form stands behind. Where it reads one, the table is read under its lock as
before. zenoh-pico's batched put takes its transmit lock alone and no table beside it
(`vendor/zenoh-pico/src/transport/common/tx.c` @ `_z_transport_tx_flush_or_incr_batch`). The word is a hint, as
every answer of the table is: a read that misses a send's join just made is ordered before that join, which the
lock would have allowed as well.

**Steps.** One: a test that counts the table's reads, red where a send in no line reads the table though no
send waits. Two: the word, its writers and its readers.

**Expected (estimate).** `LinkRooms::behind` from 90 a put to about 10, and the lock's take and release twice a
face fewer. **Decided by** the opprofile of the step's tip against C1's tip, 3,618.1 a put: not lower, and the
step goes back.

### 3.7 The two publishers' lost puts: a datagram socket's drops, judged over a stream

The prepared puts' arrival tests (`tests::send_lock::prepared`) stalled short under load: of 3,000 puts,
2,551, 2,934, 2,403 reached the router stand-in. Every put was answered sent, a put after the stall added
exactly one, the stand-in rejected no number and parsed every frame, and the numbers missing on its reliable
channel were as many as the puts lost. The stand-in's end is `udp/127.0.0.1`; the session's frames left by
the link's out-of-turn send (`TxRegion::send_now`), none published, aborted or discarded. The loopback
socket's row of `/proc/net/udp` counted the loss whole: 449 drops for 2,551 heard, 66 for 2,934. Alone the
test passed in 0.13 s; under load the stand-in's reader was starved and its socket's receive buffer filled.
The control (`f421b090ca`, before the prepared puts) lost the same way. No write of the session overwrote
a ring's record or a batch: the loss is the host's, on a link that loses what its receiver has no room for.

The reliable channel retransmits nothing, as upstream's does not
(`io/zenoh-transport/src/common/seq_num.rs` @ `once reliability is implemented`): its receiver takes any
number ahead of the last (@ `if (gap != 0) && ((gap & !(self.mask >> 1)) == 0) {`), and zenoh-pico's
ensures only rising numbers (`vendor/zenoh-pico/src/transport/unicast/rx.c` @
`monotonic SNs are ensured`). Upstream states the UDP link unreliable
(`io/zenoh-links/zenoh-link-udp/src/lib.rs` @ `const IS_RELIABLE: bool = false;`) and still sends a
reliable message over it where it has no other link (`io/zenoh-transport/src/unicast/universal/tx.rs` @
`match_.full.or(match_.partial).or(match_.any)`); wz's link kind states the same (`LinkKind::Udp`), and
its receiver admits a gap unless `reliable-gap-reconnect` says to end the link.

So a test that judges whether the session loses nothing runs over a link that loses nothing: the two
arrival tests dial a peer listening on TCP loopback and count what its subscriber hears. The UDP side has a
test of its own (`tests::udp_loss`): with the stand-in held, a burst larger than the host's default receive
buffer is answered sent, what was heard and what the socket dropped add up to what was sent, the numbers
missing equal the drops, and a put after the loss arrives on the same link.

## 4. The designs of C1k and C3

Both are bound by the owner's rulings of 2026-12-01 (each face its own send lock, not one send lock for the
session; one reader for a link) and by the no-heap contract: nothing below takes memory past what the open lays
out, and every new value is a word in a row the arena already holds.

### 4.1 C1k: one writer of a full stream, waiting in its send

**The path today (R).**

1. A put appends its message to the open frame of the face's send place; a frame that has no room for it is
   closed and handed to the link (`crates/wz-session-core/src/send_place.rs` 1-35, zenoh-pico's
   `_z_transport_tx_batch_overflow` in `vendor/zenoh-pico/src/transport/common/tx.c` @ `static z_result_t _z_transport_tx_batch_overflow(`).
2. The stream link publishes the batch to its transmit ring and writes what the ring owes at once, on the
   putting thread (`StreamLink::hand_over`, `crates/wz-runtime-coop/src/stream_link.rs` 2737-2780, through
   `write_owed` 2488-2560 under the link's transmit hold, `TxHold` 1723). No other thread is handed the
   batch: the hand-off reading of 2.2 is not what the code does while the stream has room.
3. The write is one `send` on a non-blocking descriptor (`crates/wz-runtime-posix/src/stream.rs` 511-523). A
   full stream takes part of a batch or none (`EAGAIN`, read as nothing taken); the rest stays in the ring, "the
   ring's one tail, written first by the next step that finds the stream room" (`write_owed`'s comment).
4. Two threads then wait for that room. The sender that found no room for its next batch waits with nothing
   held for the first link that owes its stack (`Session::look_for_room`,
   `crates/wz-capi-coop/src/engine/room_wait.rs` 469-484, `wait_room` on the stream's `POLLOUT`) and then has
   every link write what it owes. The link's reader, gathering its wait, asks the same link's room as well as its
   input wherever the link owes a write (`LinkWait::input_or_room` for `WireLook::OwesWrite`,
   `crates/wz-runtime-coop/src/faces.rs` 4689-4693, and `owing_waits` 4582-4597), and its step writes what is
   owed too. One `POLLOUT` edge wakes both; each takes the transmit hold in turn and the second finds less or
   nothing to write.

zenoh-pico's sender blocks in one `send` under its transmit mutex until the stream took the whole batch, and
fails the transport on a short write (`vendor/zenoh-pico/src/link/link.c` @ `if (link_is_streamed && wb != n) {`). So where the stream is full,
P makes one call a batch on one thread; W makes a short or refused `send`, a `poll` on the sender, a `poll`
return on the reader, and a second `send` from one of them, and wakes a second thread. That fits each figure
of 2.2: kernel time a put 10 and 2.3 times P's, and the publisher's process above one CPU.

**The target.** A full stream has one writer, the sender that owes it, and that writer waits in its send:

- **Room has one waiter.** While a sender waits for a link's room, the link's reader waits for that link's input
  alone and its step leaves the owed tail to the sender. A word in the link's row (`room_awaited`, set by
  `look_for_room` before its wait and cleared after the write that follows it) is what the reader's gather
  reads to choose `LinkWait::input` over `input_or_room`. The reader still writes what is owed where no sender
  waits (a window that closed with a tail and no further put), so nothing is left unwritten. One reader per
  link and each face's own send place both stand: the reader reads, and the sender writes under its face's
  place, as now.
- **The waiting write is one blocking send.** On a POSIX host the stream's descriptor is made blocking once the
  link is up, with `SO_SNDTIMEO` bounding a send at the wait's own bound (`SendWait`'s deadline,
  `room_wait.rs` 25-60). Every call that must not wait passes `MSG_DONTWAIT`: the reader's receive, the
  write of a send that may not wait, the write of a reply made on the reader's thread. Only the sender that
  owes the stream and waits for it sends without the flag. This is the mirror of what a group's receive does
  already (`make_receive_wait`, `crates/wz-runtime-posix/src/net/multicast.rs` 284: a blocking socket with
  `SO_RCVTIMEO`, the receive that must not wait passing `MSG_DONTWAIT`). The reader must never block on a
  write: a peer that writes to us while we write to it would then stall both ends, the stall zenoh-pico's
  single blocking thread can reach and wz's rule that nothing waits under the session's lock forbids.
- Windows has no per-call `MSG_DONTWAIT` for Winsock; it keeps today's form and is outside this step.

**Steps.**

1. M2 (read, 2.2): the calls a batched put costs, by kind, their failures and their thread.
2. Dropped, by what M2 decided below. Room has one waiter (`wz-runtime-coop` `faces.rs`, `wz-capi-coop` `room_wait.rs`). Tests: a link that owes a
   write gathers `input_or_room` with no sender waiting and `input` with one; a tail left with no sender is
   written by the reader's next step; a sender's wait that ends writes the tail.
3. Dropped, by the same. The waiting write is one blocking send (`wz-runtime-posix` `stream.rs`, the stream's descriptor at link up).
   Tests: a send that waits returns once the peer read, with the whole batch taken; a send that must not wait
   on a full stream returns nothing at once; the reader's receive never waits on a blocking descriptor; a send
   past its bound returns the part taken.
4. Read `tcp/on/thr/8` and `/64` again (M4's cells), with C1.

**Estimate.** The batched put's kernel time to P's (from 21 and 113 ns to about 2 and 50), the subscriber's
extra 18 and 29 ns with it if they come from the shorter writes, and the publisher's process at one CPU. With
C1's user time (2.1), W's put at 8 and 64 B lands at P's cost (about 215 and 262 ns against 216 and 262): a TIE,
not a WIN. A WIN needs what P does not do; that is not this design.

**What refutes it.**

- Before step 2, M2: W's publisher makes about P's `sendto` calls a put, `strace -c` counts no `sendto`
  errors, and its second thread (`tids`) makes no `sendto` or `poll`. Then the stream is not full and C1k is
  not this; the kernel time is the subscriber's receive, read next by `subprofile` (`PICO_CMP_BATCH` there
  too).
- After step 2: the reader's thread still writes during a sender's wait, or the publisher stays above one CPU.
- After step 3: the publisher makes more than one `sendto` a batch while the stream is full, or the kernel
  time a put stays above P's by more than a tenth.

**What M2 decided (L).** The first test held: the same `sendto` calls a put, none failing, and the reader's
thread made no `sendto` and 27 `poll` calls in 2.6 s, its idle cadence, not one a batch. The stream was not
full in the measured cells, so C1k is not the cause of 2.2's kernel time and the estimate above does not
apply. Steps 2 and 3 are dropped: with the stream never full, neither one waiter of a link's room nor a blocking
send changes a call the cells make, so neither has a gain to read, and step 2 would add a count to each link's
row and a second wake of the reader for it. What step 2 was for besides, two threads woken by one `POLLOUT` to
write one link, costs a wake where a stream does fill (a slow peer, a link slower than the puts) and writes
nothing wrong; both steps are read again by a cell that fills the stream, not taken for the structure alone. The
kernel time goes to the subscriber's side next (M7).

### 4.2 C3: what a group's reader does between two datagrams

**The path today (R).** W already waits for a group's datagram in the receive itself, as zenoh-pico's read task
does:

- A session whose transport is its group waits in the group's receive, its bound read off the session's dues:
  "the reactor with one handle" (`Session::link_wait`, `crates/wz-capi-coop/src/engine/direct.rs` 10390-10400;
  `Timing::group_receive_ms`, `crates/wz-capi-coop/src/engine.rs` 12098-12141). The session's wake is left out
  of that wait, bounded at `WAKE_LEFT_MOST_MS` (100 ms, zenoh-pico's socket timeout;
  `crates/wz-capi-coop/src/engine/group.rs` 4577, `wake_left_to_groups` engine.rs 12079).
- The read then takes one datagram a step (`read_awaited`, group.rs 4548-4570): `await_input` blocks in one
  `recvfrom` bounded by `SO_RCVTIMEO` (`HostGroupReceive::await_member`,
  `crates/wz-runtime-posix/src/multicast.rs` 1522-1573), and the step reads what it kept.
- A datagram the group's own sender sent is dropped inside that loop and the receive waits again
  (multicast.rs 1550-1556).

zenoh-pico's multicast read task blocks in `recvfrom` under `SO_RCVTIMEO` of 100 ms
(`vendor/zenoh-pico/src/link/transport/udp/udp_multicast_posix.c` @ `SOL_SOCKET, SO_RCVTIMEO` and its `recvfrom`) and decodes and handles every
datagram it reads, its own among them (`vendor/zenoh-pico/src/transport/multicast/read.c` @ `static z_result_t _zp_multicast_process_messages(`), its task
called again at once by the executor (81-100, `Z_RUNTIME_IDLE_READ_TASK_SLEEP` 0).

So the form of the wait is the same, and 2.4's figures (W spends less, waits longer) point at what each thread
does between two datagrams. Each side's reader sees two datagrams a round trip: its own, which the host loops
back to the group, and the other side's. W drops its own before any decode and sleeps again, so the
reply, a few microseconds later, wakes a thread that is asleep. P decodes and handles its own through the whole
path, so its thread is more often still running, or just back in the receive, when the reply lands.

**Hypotheses, in the order M6 tests them.**

- **H1: the wait in the receive is not engaged in the measured cell.** Refuted if the ping's reader makes only
  `recvfrom` calls a round trip (about two) and no `poll` or `ppoll`. If it holds, the fix is the condition that
  failed (the wake kept beside the input, or the half not marked as one that waits), read by the engine's own
  counters in a test of the pico ABI's group open.
- **H2: the reply wakes a reader that its own datagram left asleep.** Refuted if the reply's wake (the latency of
  the reader's wake-up, `perf sched timehist -w` on the cell) does not account for most of the 2.7 to 4.5 us at
  the minimum, or if P's reader is asleep as often as W's when its reply lands.
- **H3: the path from the receive to the callback, and the group's put, cost more user time.** Refuted, as 2.4
  already suggests, if each side's instructions a round trip (callgrind of the cell, as L-M1) are W's at or below
  P's.

**The target, by hypothesis.**

- **For H2, the own datagram never reaches the reader.** A classic BPF filter on the joined socket
  (`SO_ATTACH_FILTER`) drops every datagram whose source is the group's own sender (its address and the port
  `GroupSockets::sender_port`, `crates/wz-runtime-posix/src/group.rs` 246, both known before the first
  receive), in the kernel: no wake, no `recvfrom`, for a send of one's own. A program of under ten instructions in
  a static array, no heap; Linux only (`cfg(target_os = "linux")`), every other host keeping today's drop in the
  receive. This lowers each side's CPU a round trip; it shortens the round trip only if the own datagram's wake
  is what puts the reader to sleep at the wrong moment, which M6 shows.
- **For H2, if the wake itself is the latency, a bounded spin before the block.** After a datagram its step
  handled, the reader receives with `MSG_DONTWAIT` for at most a bound before it blocks, so a reply that lands
  within the bound finds it running. The bound is a value of the session's policy (`deploy/Kconfig`, off by
  default as a switch zenoh-pico does not have), sized from the measured half round trip. It spends CPU for
  latency, the trade P makes by its longer path; it is taken only if M6 shows the reply's wake-up is most of
  the difference and the bounded spin wins the cell on both figures.
- **For H3, a group's put prepared as a face's is** (C1 for groups, `perf-cells-win-1209.md` 3.1 names the
  group's put as going by the take), written only if H3 holds.

**Steps.** M6 first (H1, H2), the callgrind count second (H3); then the one structure its hypothesis held for,
with a test for its rule (the filter drops the own sender's datagram and keeps a member's sent from another
port of the same host; the spin stops at its bound; the prepared group put is sent only while its word stands),
and `multicast/*/rtt/*` read again.

**Estimate.** Only H2 is estimated: if the reply's wake-up is the 2.7 to 4.5 us at the minimum, the spin removes
it and leaves the median within P's; the filter alone moves CPU and not the round trip.

## 5. What is not a cause here

- **The batch size.** Both arms send and expect 2,048 byte batches (`BATCH_UNICAST_SIZE`, the preset's), **R**.
- **The host.** Both sides were pinned to whole cores of their own, and the foreign share of a cell's CPUs was at
  most 3.41 percent, 0.00 in most cells; the one cell the host disturbed was measured again, **L**.
- **The multicast throughput.** W wins every figure (0.30 to 0.86 of P's cost), **L**; only its resident set
  rows are debts.
- **`tcp/off/thr/1024` and `tcp/on/thr/1024`.** The reference lost its repetitions there; those six rows are no
  verdict on W and are not counted above.
- **The value locks.** A one-lock build (`WZ_COOP_VALUE_LOCKS=off`) is not measured: the face locks are kept face
  by face by an earlier ruling, so it is not a structure this note may choose.

## 6. Measurements for the main session

From the repository root, through `bx` on the host of section 1, `D` that host's `target/pico-compare` and
`L` the run of section 1's `perf.json`; the tree the lane's tip unless it says otherwise.

- **M0, the run-text list of the measured build**: `bash scripts/pico-compare.sh run-text` on the tree to be
  measured, its `crates/wz-capi-pico/link/run-text.ld` committed as the run wrote it. A perf run refuses a stale
  list since the run-text gate, so M1's rss rows, M4, M5 and M6 follow it; M1 at 43a41d1ddc held 147 of 291
  lines (2.5).
- **M1, where a cell's time goes, the resident set by part**: `PERF_SMAPS=1 PICO_CMP_PERF_TRANSPORTS=tcp,multicast
  scripts/pico-compare.sh perf 3 8,64,1024`, then `perf_matrix.py phases` of its `perf.json` and
  `perf_matrix.py resident-text` of it with `$D/perf/lib-W/libwz_capi_pico.so W` and
  `$D/perf/lib-P/libzenohpico.so P`. Decides C4; its tcp cells are M4's base. Its first run named
  `PICO_CMP_PERF_ONLY_DEBTS=$L`, a file the measuring tree does not hold, and was refused; it runs again
  without it. Its rss rows count only under M0's list.
- **M2, the calls of a batched put** (read, 2.2): `PICO_CMP_BATCH=1 scripts/pico-compare.sh profile 8 2000000`,
  the same at 64 B and 1,000,000, and `PICO_CMP_BATCH=1 scripts/pico-compare.sh tids 8 2000000`.
- **M3, a stream's round trip a side**: the measuring host refuses trace events (`perf stat` of
  `syscalls:sys_enter_*`: "can't access trace events"), so the counters are the ones a process may count of
  itself: `PICO_CMP_RTT_TOOL=perfstat
  PICO_CMP_RTT_EVENTS=context-switches,cpu-migrations,page-faults,instructions,cycles scripts/pico-compare.sh
  rtt`, and the calls of each kind by `PICO_CMP_RTT_TOOL=strace scripts/pico-compare.sh rtt` (`strace -f -c`,
  rows of calls a round trip, no latency). Decides what of C2 is the receive: the calls and context switches a
  round trip of each side, P's and W's.
- **M4, C1 on Linux**: on `perf-1209-land`, `PICO_CMP_PERF_TRANSPORTS=tcp PICO_CMP_PERF_WORKLOADS=rtt,thr
  scripts/pico-compare.sh perf 3 8,64` (that tree selects by axes), each W over P against M1's same cells.
- **M5, the cells' length**: M1 again with `PICO_CMP_PERF_WINDOW_S=2 PICO_CMP_PERF_WARMUP_MS=1000`, then
  `perf_matrix.py lengths` of M1 and M5: whether the rows of 1.02 to 1.05 hold at a shorter length.
- **M6, a group's round trip a side**: with trace events refused (`perf trace`, `perf sched`), each thread of
  the ping and the pong of `multicast/off/rtt/8` is read from `/proc` while the cell runs, by a sampler on the
  core the pinning leaves to the system:

  ```
  PICO_CMP_NO_BUILD=1 PICO_CMP_PINGS=400000 PICO_CMP_PERF_CELLS=multicast/off/rtt/8 \
      bash scripts/pico-compare.sh perf 1 8 >"$O/run.txt" 2>&1 &
  r=$!
  taskset -c 0 bash -c 'while kill -0 '"$r"' 2>/dev/null; do
    for p in $(pgrep -f perf_probe_); do read -r -d "" a <"/proc/$p/cmdline"
      for t in /proc/$p/task/*; do read -r c <"$t/comm"; read -r s <"$t/schedstat"; read -r w <"$t/wchan"
        echo "$EPOCHREALTIME ${a##*/} ${t##*/} $c $s $w"; done; done; sleep 0.01; done' >"$O/sched.txt"
  wait "$r"
  ```

  (`$O` a directory of the run's; the cell's own verdict is not read.) Each line is a time, the program
  (`perf_probe_P` or `perf_probe_W`), the thread, its name, its `schedstat` (time run, time waited runnable,
  times run, all since it started) and the kernel function it sleeps in. A thread's last line less its first,
  over the round trips of that span (its length over the cell's median round trip in `run.txt`), is what a
  round trip costs it: how often it is woken and how long a wake-up waits to run (H2). Where each reader sleeps,
  counted over its lines, is H1: in the receive (`__skb_wait_for_more_packets`, `__skb_recv_udp`) or in a
  `poll` (`do_poll`, `do_sys_poll`). Decides H1 and H2 of 4.2.
- **M7, a batched message at the subscriber**: `PICO_CMP_BATCH=1 PICO_CMP_SUBPROF_BASE=200000
  PICO_CMP_SUBPROF_CALLGRIND_RATE=20000 scripts/pico-compare.sh subprofile 8 1200000 200000` (the subprofile
  batching of the run-text gate's branch): the calls, context switches and instructions a message costs the
  subscriber when its batches arrive full, P's and W's. Its `strace` and `perf stat` rows are read; its
  callgrind rows run at a rate whose batches are not full and are not. Decides where 2.2's kernel time goes.

## 7. What this note does not claim

- No figure here is a run of this lane's; section 1's are one run of three repetitions, and section 2's splits
  of CPU into user and kernel parts take each side's whole-run seconds, which include its open and close.
- No structure of section 3 is measured, and none is claimed to make a cell WIN. C1's is built (on
  `perf-1209-land`) and measured on neither platform yet.
- C2's receive and C3 are candidates until M3 and M6 read them, and the kernel time of 2.2 until M7 does; the
  reading of 2.4 is two hypotheses the run fits, not a cause found, and M2 refuted both of 2.2's.
