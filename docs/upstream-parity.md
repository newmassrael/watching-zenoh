# Upstream parity: the wz presets of zenoh, zenoh-c and zenoh-pico, measured against them

Status: in progress, 2026-12-21.

How each wz preset is held to the original it corresponds to: the model, the decisions, the steps, where
a preset departs from its original by decision, and the limits of an original measured on wz.

## 1. The question

The owner's instruction of 2026-10-26: wz has a preset that corresponds exactly to each of
zenoh, zenoh-c and zenoh-pico, and with that preset wz is better than the original in
performance, in size and in every other measure. The MCU comes first.

Two things are asked, and the second rests on the first. A preset is "exactly
corresponding" only if it carries what the original's own default build carries, no more
and no less, so that a difference in a measurement is the implementation's and not the
feature set's. "Better in every measure" is a claim about measurements. It is made cell by
cell, against an original built by this repository in the same mode on the same host, and a
cell without a same-condition measurement makes no claim.

## 2. What exists (2026-10-26)

- **The host presets.** `configs/zenoh_defconfig`, `configs/zenoh-c_defconfig` and
  `configs/zenoh-pico_defconfig` are generated from `deploy/wz-config.toml`
  (`wz_config.py --emit defconfig:<original>`). Layer C0's `--check-presets` holds each to
  its original's values (23, 23 and 18 capabilities). `wz_config.py --original-features
  <original>` turns each into the cargo arguments of the ABI it is built through.
- **No MCU preset.** The build configuration lists
  `configs/zenoh-pico-mcu_defconfig` among the upstream defconfigs and leaves it waiting. The
  MCU images are wz's own nodes (`deploy/zephyr-admin-node`, the client on the heap profile
  and on the fixed-memory profile), not the pico C API. The pico C ABI on an MCU (C12 below:
  one `no_std` ABI definition bound to a host driver and to an MCU driver) has not started.
  The cooperative engine the pico ABI runs on is a host engine (`docs/capi-pico-on-coop-engine.md` D3).
- **Size, host.** `scripts/lib/capability_cost_gate.py` builds each C ABI case, holds it to
  a text budget, and builds zenoh-pico as the same build (`wz_config.pico_reference`) to
  print the ratio. It prints the ratio and does not grade it (it grades it since 2026-11-21,
  D9). It has no zenoh-c reference and does not build `--original-features` lines.
- **Size, MCU.** `deploy/resource_budget.json` holds the fixed client's static chain and
  stack peak. `deploy/session_slot_bytes.json` holds the session slot. Neither has a
  reference.
- **Performance.** No gate. `scripts/pico-compare.sh` builds the upstream pico examples
  against pico and against `libwz_capi_pico` on a host and prints round trip and
  throughput, by hand. Its `perf` mode runs one probe program against `libwz_capi_pico`
  and against zenoh-pico built as the same build, per transport (tcp, udp, multicast, a
  transport the program supplies) and with batching off and on, and writes the result as
  a file (`docs/pico-perf-matrix.md`), which the gate of D9 judges. On the MCU, `scripts/kit-lane.sh` runs wz images on the T2G kit and
  holds each to its own row. The pico image (`deploy/zephyr-pico-compare`) is not in the
  lane. The alternating-boot and wire-turnaround method of the 2026-10-21 to 10-23
  comparisons on the T2G kit was run with scripts that live on the bench host and not in
  this repository.
- **The figures we have** (each at its own date, none current):

| cell | wz | original | source |
|---|---|---|---|
| host `.so` text, pico client, tokio engine | 1,833,173 | 4.5 times pico | capability_cost_gate, hosted, 10-26 |
| host `.so` text, pico client, cooperative engine | 905,204 | 2.2 times pico | the same |
| host send, 8 B, pico ABI | 5.1-5.5 M msg/s on 2+ cores | pico 8.0 M | bench host, 10-19 |
| host receive, pico ABI | not measured | pico to pico breaks at full rate | the same |
| MCU text, fixed client vs tuned pico | 157,088 | 164,396 | kit comparison, 10-22, different feature sets |
| MCU answer turnaround | fixed 0.203 ms, heap 0.210 ms | pico 0.213 ms | kit comparison, 12 boots each |
| MCU GET (wz node asking) | 76.0 us | pico 80.4, zenoh 99.9, zenoh-c 96.3 | kit comparison, 10-23, wz node asking, ranges overlap |
| host no-drop rate, pico ABI, puts batched per 1 ms slot, 8 / 64 / 1024 B | at least 5.12 M / 4.64 M / 570 k msg/s | pico 4.80 M / 4.16 M / 355 k | `pico-compare.sh nodrop`, pc3, TCP loopback peer, median of 2, 2026-11-02, with `write_bound` and the lane of 8; 2026-10-31 read at least 5.12 M / 4.48 M / 160 k against pico 4.48 M / 4.00 M / 310 k |
| host no-drop rate, pico ABI, puts one by one, 8 / 64 / 1024 B | 4.96 M / 4.32 M / 310 k msg/s | pico 370 k / 380 k / 360 k | the same, with `write_bound` only; 1 KiB was 190 k before it, and 560 k with the lane of 8 (below) |
| host no-drop rate, zenoh-c ABI (`wz-capi-c`), puts one by one, 64 B / 1024 B | at least 5.12 M / 3.52 M msg/s | zenoh-c 1.10.2 4.00 M and 4.32 M (two runs) / 2.24 M | `pico-compare.sh nodrop-c`, pc3 idle, TCP loopback peer, default pinning, median of 3, 2026-11-02 and 2026-11-03; the three readings of 1 KiB are 3.52 M each, from the first run |
| the same, 8 B | at least 5.12 M | zenoh-c 4.16 M and 4.80 M (two runs; one of three readings valid in the second) | wz to wz, three readings of at least 5.12 M after the close change (below); before it each was stopped by a loss at the end, not by the rate |

**The zenoh-c family** (`pico-compare.sh nodrop-c`) runs the same publisher and subscriber sources
(`scripts/host-bench/bench_api.h` is the one place where the two C APIs differ) against the zenoh-c
release and against `wz-capi-c`. In the pairs, P is zenoh-c and W is wz, so PW is the zenoh-c
publisher with the wz subscriber. The medians of three at 64 B, first run then second, are PP
4.00 M and 4.32 M, PW 4.00 M and 4.16 M, WP 4.96 M and at least 5.12 M, and WW at least 5.12 M
twice ("at least": the search doubles from 20 k, nothing was lost at 5.12 M, and the next step,
10.24 M, is past its cap of 8 M, so no higher rate was tried). The second run, after the close change below,
also read 8 B: PP 4.80 M (one reading of three valid), PW 4.48 M, WP and WW at least 5.12 M. At
1 KiB, from the first run, PP 2.24 M, PW 2.24 M, WP 3.12 M and WW 3.52 M. A zenoh-c pair differs by
about 8 percent between the two runs at 64 B, which is the host's, not the library's. The caveats
stand: one host, loopback, and the default pinning gives each process one SMT pair, which is two
CPUs for a zenoh-c that runs several threads. A pinning with four CPUs a side read PP 4.00 M at
64 B, the same as with two, and PW 3.68 M; its other cells were rejected by the trial's check of
foreign CPU use, so 1 KiB at that pinning is not measured. Runs on a busy host (other builds on the same
CPUs) were rejected by that check and are not used.

**A loss that is not the rate, found and fixed.** At 8 B a wz publisher that closed right after
its last put lost the last 400 to 1100 puts in some runs (a zenoh-c subscriber lost the same ones,
and a zenoh-c publisher into a wz subscriber lost none, so the loss is on the sending side). It
had two causes, found by changing one thing at a time, 20 runs each at 400 k/s. First, `z_drop` of
a publisher sends the undeclare of its key (Control priority) and the writer's lanes served
Control before Data, so the undeclare reached the peer before the queued puts and the peer, which
had unregistered the alias, dropped them; the barrier in the lanes (ledger round 4142) now holds a
Control frame behind the frames queued before it. Second, a session that closed while its data
plane held an open frame dropped the frame: the writer puts it on the wire when it falls idle,
through a hook that holds the session weakly, and the close let go of the session first. Closing
the session without dropping the publisher lost puts in 13 of 20 runs wz to wz and 15 of 20 wz to
zenoh-c; the close now hands the open frame to the writer first (ledger round 4148), and both
paths, and the publisher dropped first, lose none in 20 runs. An earlier version of this
paragraph said a close left to the session loses nothing; that was a reading of timing on the
tree before, and is withdrawn. The 8 B cells with wz in them above are from after both changes.

**The no-drop rate** (`scripts/host-bench/`, RFC 2544): the publisher OFFERS a stated rate and the
subscriber counts what it is delivered; a rate stands when every message arrived and the rate was
really offered, and the search doubles it and bisects to 5 percent. It replaces the free-running
upstream examples for the throughput cell, because the control of those (pico on both sides) read "no
samples". A trial is valid only when the pinned CPUs were used by nothing else (the share of their busy
time that is not the two processes', at most 10 percent): on the shared bench host pc2 (load 15 to 30)
every trial was disturbed and the same search read values tens of times apart; on pc3 the three
repetitions agree within 5 percent. The 8 B figure of wz is a lower bound (the search stops at its
cap). The round trip of the same ABI against pico reads a tie at 10 to 11 microseconds. Read again
after the lane of the pico ABI went to 8 batches (`scripts/pico-compare.sh rtt 3`, 8 B, 20,000 round
trips, ping on CPUs 6,7 and pong on 8,9, one session on the bench host): pico 20.0, 20.0 and 20.0
microseconds and wz 15.0, 15.0 and 15.0 (medians), so the deeper lane did not lengthen a round trip
and wz was not the slower of the pair. Both values are twice the earlier session's, which the host
accounts for (another session held a lock on it): the order of the pair is the reading, not the
figure.

**A cell wz still loses, by less: 1 KiB puts.** One by one, wz read 190 k against pico's 360 k; after
the change below it reads 310 k (wz to wz and wz to pico) against 360 k, the same writer pipeline.
The reading, in the order it was made (pc3, 1 KiB at 150,000 a second):

- The `futex` count that `strace` showed (298,725 calls against pico's 14) was in good part
  `strace`'s own doing. Counted inside the library, the writer was parked for 2.4 percent of the
  frames that landed, and the role was held by it for 98 percent of them.
- The writer thread spent 91 percent of its CPU in the kernel (`/proc/<pid>/task/*/stat`): the
  cost is the `sendto`, once per frame. It wrote exactly one frame per write, 1,037 bytes on
  average, because the write was bounded by the link's batch (2,048 bytes for a pico peer) and two
  frames are 2,074.
- The batch bounds one frame; a stream carries frames back to back, so how many leave in one
  `write` is invisible to the peer. A write is now bounded by the batch, or by four frames of the
  first one's size up to 64 KiB, whichever is more (`write_bound`): small frames are bounded as they
  were. At 250,000 a second the writer then carried 3.8 frames a write and kept up.

Not the lever: a frame written by the thread that put it whenever the writer's role is free. It
changed nothing (190 k), and the counters say why: 98.2 percent of the attempts found the role held,
14,032 of 1,200,000 wrote. A sender that waited for the role would not be safe (the writer can be
waiting on the socket for the runtime thread the sender may be).

Two things that move the figure and are not the library: the default pinning gives a process one SMT
pair, and wz's sender and writer are two busy threads on it where pico is one; with two physical
cores the unchanged writer read 290 k. And the 64 B figure read 4.48 M in one session and 4.32 M in
the next, with and without this change (the unmodified queue read 4.32 M too), so a difference of one
step of the search (5 percent) between two sessions is the host's. What is left of the gap, 310 k
against 360 k, had no reading at the time of this change (read below, under the depth of the lane).

Sizes between 64 B and 2 KiB, puts one by one, median of three on pc3, default pinning (msg/s;
pico to pico / wz to wz / wz to pico / pico to wz):

| size | pico to pico | wz to wz | wz to pico | pico to wz |
|---|---|---|---|---|
| 128 B | 370 k | 2.64 M | 2.64 M | 390 k |
| 256 B | 370 k | 1.52 M | 1.52 M | 400 k |
| 512 B | 360 k | 680 k | 660 k | 340 k |
| 2048 B | 185 k | 125 k | 125 k | 185 k |

Up to 512 B wz is ahead, because one write carries many frames where pico sends one per put. At
2048 B (a put past the 2,048 B batch, so a chain of two fragments) it was behind by a third under the
default pinning, and the cause is the placement and not the number of writes: pico makes two `sendto`
calls a put (20,004 for 10,000 puts), wz about one (the two fragments leave in one write), and wz's
sender and writer threads (42 and 86 percent busy at 120,000 a second, the writer 82 percent in the
kernel) share one SMT pair. With the publisher given two physical cores (CPUs 6,7,8,9):

| size | pico to pico | wz to wz | wz to pico | pico to wz |
|---|---|---|---|---|
| 1024 B | 360 k | 320 k | 300 k | 360 k |
| 2048 B | 180 k | 220 k | 160 k | 190 k |

so wz to wz passes pico at 2048 B (the three repetitions read 220 k, 175 k and 220 k, a spread of
more than one search step), while wz to pico stays 11 percent behind and 1 KiB stays 11 to 17
percent behind: the placement does not explain those two cells. The next paragraph reads them.

**The depth of the lane, not the write, bounded those two cells.** Sampling the stacks of the
publisher at 1 KiB and 290,000 a second (150 samples under a debugger), the putting thread was in
`wait_for_room` in 126 and the writer thread in `epoll_wait` in 148: the pico lane held two batches
(4,096 bytes), so four 1 KiB frames filled it and the sender and the writer then waited for each
other after every four frames. What binds them is single buffering, read below under the table: the
lane counts the batch the writer is writing as occupied until the writer asks for the next one, so
while it writes four frames the sender has no room. The lane's depth
is now the limit `PICO_TX_QUEUE_SIZE` (`WZ_LIMIT_PICO_TX_QUEUE_SIZE`, default 8, in upstream's
`1..=16` for a queue size); `TxQueueConf::default()` keeps upstream's 2, and only the pico C ABI
on the tokio engine reads it (the lwip and MCU paths do not). Measured on the publisher pinned to
two physical cores, 1 KiB, wz to wz / wz to pico (msg/s):

| lane size | wz to wz | wz to pico |
|---|---|---|
| 2 | 320 k | 300 k |
| 4 | 540 k | 520 k |
| 8 | 560 k | 960 k |
| 16 | 560 k | 920 k |

pico to pico read 350 k to 360 k. Eight is the knee; wz to wz stops at 560 k because the wz
subscriber is the next bottleneck (its drive thread reads 401 ticks of 400 at 540,000 a second).

Why the knee is there, tried by three temporary changes of the queue at 1 KiB on the same pinning
(two repetitions each, not landed):

| change | lane size | wz to wz | wz to pico |
|---|---|---|---|
| a sender is woken only when the lane is at most half full | 2 | 315 k | 300 k |
| the lane counts only the frames still queued, not the batch being written | 2 | 560 k | 590 k |
| the same, with the lane at its default | 8 | 570 k | 940 k |

The wake rule is not the cause (the first row equals the unchanged size 2). The cause is single
buffering: a lane of two batches holds one batch of the writer's and nothing else while it writes, so
production and writing do not overlap, and counting only the queued frames, which lets the sender fill
the lane while the writer writes, gives wz to wz 560 k at size 2, what size 8 gives. What the second
row lacks against size 8 (590 k against 960 k to pico) is room to queue ahead of the writer, so the
depth stays a measured gain of its own. The accounting of the third row adds nothing to size 8, and
it moves the memory bound of a lane to what is queued plus the batch being written; it was therefore
not applied. With the limit at its default, at the default pinning (median of three, pc3, msg/s):

| size | pico to pico | wz to wz | wz to pico | pico to wz |
|---|---|---|---|---|
| 8 B | 370 k | 5.12 M | 4.80 M | 400 k |
| 64 B | 380 k | 4.48 M | 4.32 M | 400 k |
| 1024 B | 360 k | 560 k | 920 k | 360 k |
| 2048 B | 180 k | 230 k | 480 k | 190 k |

The small sizes did not move (8 B and 64 B read as before within one search step), and 1 KiB and
2048 B are ahead of pico from wz's side, so the 11 to 17 percent gap above is closed under this
setting. What this does not say: the figure is the throughput of one host over loopback, with no
latency reading beyond the 8 B round trip above; wz runs two threads where pico runs one; a lane
now holds up to eight batches of heap while frames are queued; and pico to wz reads a tie with pico
to pico (360 k at 1 KiB, 190 k at 2048 B), because pico's publisher is what bounds it.

**CPU, corrected.** An earlier version of this section said wz spent about 27 percent more CPU than
pico at the same rate and about five times its user time. Both came from a run where the publisher
program (`paced_pub`) spins between slots: when the library is faster than the offered rate the spin
is charged to the process, and the one wz reading was also taken with a lane of two. With the spin
replaced by a sleep (`paced_pub -w`, 1 KiB at 290,000 a second, 4 s window, CPU of `/proc/<pid>/task`
threads, two repetitions, lane at 8), the publisher side reads 340 and 348 ticks of 400 for pico's one
thread and 231 and 236 for wz's two threads together (the sender 102 and 104, the writer 129 and
132): wz spends about a third less CPU for the same rate, mostly in the kernel, because it writes
many frames in one call. The split between user and kernel time is not stated, since tick
accounting put the writer's user time at 40 in one repetition and 0 in the other. Pico's own run
slipped 1,647 and 1,971 slots of 1 ms at that rate (it is at its limit there), wz's 9 and 0; one
host, one size, pinned to CPUs 6,7,8,9.

- **Host to host, the same build's text differs.** The same pico-client build read
  1,794,606 bytes on the development host, 1,827,441 on the bench host and 1,833,173 on
  hosted CI on the same day. A size figure names the host it was read on.

## 3. The model

A cell of the parity matrix is (original, target, storage, workload, metric).

- **original**: zenoh, zenoh-c, zenoh-pico.
- **target**: `host-linux` and, for zenoh-pico, `mcu-zephyr` (the T2G kit, CYT4BF M7).
- **storage**: `heap` and `fixed`. The originals have only the heap. wz must win with both,
  because the heap preset is the like-for-like and the fixed preset is what wz adds.
- **workload**: what both programs do, the same bytes on the wire: answer a GET (W1), ask a
  GET (W2), publish at the highest rate (W3), receive at the highest rate (W4), ping-pong
  (W5).
- **metric**:
  - size: text, read-only data, data, bss, flash total, static RAM, and the smallest kernel
    heap pool the image runs its workload in;
  - memory at run time: heap peak, stack peak summed over the application's threads, and the
    stack each image reserves;
  - time: the wire turnaround (the gap between the datagram in and the datagram out, read by
    the host at the wire), round trip, messages per second delivered;
  - CPU: CPU time per message (on the MCU, the idle thread's share under a fixed load).

The reference is always built by this repository from the pinned source, with its switches
derived from the declaration and never chosen by hand:

- On the host, `wz_config.pico_reference` already derives zenoh-pico's switches from a
  wz build's features. zenoh-c and zenoh are built at the pinned version with their
  default features, which is what their defconfigs reproduce.
- On the MCU, the same derivation drives the pico image's switches: the pico image of a
  cell is built with the switches `pico_reference` gives for the wz image's capabilities,
  so pico carries what wz carries.

## 4. Decisions

- **D1. The verdict of a cell is WIN, TIE or LOSS, and only WIN counts as better.** Size is
  deterministic for one build on one host: WIN when wz is smaller. Time and CPU are
  distributions: each image is measured over alternating boots (A B B A ...), each boot
  gives one median, and the verdict is a bootstrap 95% interval of the ratio of the medians
  of the boot medians. WIN when the whole interval is below 1, LOSS when it is above 1, TIE
  otherwise. A TIE is not a claim. The interval and the number of boots are printed with
  the verdict.
- **D2. The measurement is the repository's, not the bench host's.** The alternating-boot
  method, the wire capture and the turnaround reading move into the kit lane
  (`scripts/kit-lane.sh compare`) and a verdict module under `scripts/lib`. A figure that
  only a bench host's script can produce is not a figure of this matrix.
- **D3. The pico image is a lane image with derived switches.** `deploy/zephyr-pico-compare`
  takes its switches from the declaration for the capabilities of the wz image it is
  compared with. Its kernel configuration is pico's own needs (the POSIX layer, its read and
  lease tasks): what pico needs from the kernel is part of pico's cost and is not
  subtracted.
- **D4. The same program, once it can be.** Until the pico C ABI runs on the MCU (C12), the
  MCU cells compare two programs written for one workload, with the same keys, bodies and
  encoding on the wire. When C12 lands, the cells are measured with pico's own example
  programs linked once against pico and once against wz, as the host comparison does, and
  the two-program figures are kept beside them, not replaced silently.
- **D5. A LOSS is a debt.** Each LOSS cell is an item paid in its own round, largest ratio
  first, with the cell measured again in that round. The loop runs until no cell is a LOSS
  or a TIE.
- **D6. The committed matrix.** The verdicts live in a committed file (`deploy/upstream_parity.json`),
  one row per cell with its figures, the boots, the host, the date and the tree. A change
  that moves a cell moves its row in the same commit. Hosted CI grades the host size cells.
  The MCU and the host time cells are lab rows: a person or the loop runs the lane, and the
  row records when. A run's rows hold every image of the run against its reference, the
  reference's other arm included, so not every row is a cell of wz: the rows of
  `zephyr-pico-queryable` against `zephyr-pico-queryable-st` (run 20261031T063515) are
  zenoh-pico's multi-threaded arm against its single-threaded arm, which is how the stronger
  arm was chosen as the reference. Their gaps are pico's own, not debts of D5: the
  multi-threaded arm's static task stacks and its read task,
  `vendor/zenoh-pico/src/system/zephyr/system.c` @ `K_THREAD_STACK_ARRAY_DEFINE(thread_stack_area, Z_THREADS_NUM, Z_PTHREAD_STACK_SIZE_DEFAULT);`.
  wz's pico C ABI under the same program is `zephyr-wz-pico-queryable` and `-st` (section
  5a), which no run of the matrix holds yet.

- **D7. Every capability is a switch, from Kconfig down to the generated state machine (owner,
  2026-10-26: "kconfig와 sce code gen으로 기능을 껐다 켰다 자유롭게 조작할 수 있어야 해").**
  A preset is only as exact as the switches under it: a capability that cannot be turned off
  is carried by every preset, and a capability that can be turned off only in Rust but not in
  the state machine that drives it leaves its states, transitions and host actions in a build
  that does not have it. One chain, one declaration:
  1. `deploy/wz-config.toml` declares the capability once: its Kconfig symbol, the cargo
     features it turns on, the original's switch it maps to (`[[upstream_switch]]`), and the
     SCE feature name the state machines gate on.
  2. Kconfig (a defconfig, a registered profile, a user preset, `menuconfig`) gives `.config`;
     `wz_config.py` turns it into cargo features on the host and `wz_axes.cmake` does so in a
     Zephyr image. This exists for the capabilities and the image axes.
  3. Rust code is gated by `#[cfg(feature = ...)]`. This exists.
  4. **The SCXML sources gate their elements** (`<state>`, `<transition>`, an `<sce:action>`,
     an event) on a feature, and SCE emits each gated item under the matching
     `#[cfg(feature = ...)]`: the enum variant, the transition arm, the host action's trait
     method. One committed emit serves every configuration; turning a capability off removes
     its states, transitions and actions from the build and from the trait a host implements.
     This exists since 2026-10-27 for one machine and two elements: the unicast session's
     accept path carries `sce:requires="session-unicast-accept"` on a state and a transition
     (`sources/session/session_fsm_unicast.scxml`, commit d809de495), and the committed emit
     holds the gated variants. Every other machine is still included or not as a whole
     (`crates/wz-session-core/src/lib.rs`, `#[cfg(feature = "session-unicast")]` around the
     `include!`), so K2 has started and is not done (`docs/feature_inventory.md` section 8 is
     the old sketch). SCE took it (its ADR 0057, accepted): an attribute `sce:requires`
     whose predicate is a name, `all(..)` or `any(..)` (no `not`: a build is a union of
     features, which only adds), on states, transitions, executable content, entry and exit,
     invocations, static data and imports; an event's variant and a host action's method
     gated by the `any(..)` of their users; every one of the 2^N worlds checked to be a valid
     machine; the Rust emit `cfg`-gated with `compile_error!` guards for the requires edges and
     a cargo `[features]` fragment beside it. The features are declared in a feature-model
     document of their own that every machine imports (ADR 0057 approved on 2026-10-26). The
     emitted `cfg` is read by the crate that compiles the generated module, so the names a
     machine may gate on are that crate's cargo features: wz GENERATES each crate's model from
     its own `Cargo.toml [features]` (`scripts/lib/sce_feature_model.py`, `sources/features/`),
     and the gate is that the committed model is the generated one. `deploy/wz-config.toml`
     stays the source above it: a capability turns on crate features (step 2 of this chain), and
     those are the names the machines gate on.
  5. The C drop-in headers carry the original's own switch macros (`Z_FEATURE_*` for pico)
     generated from the same `.config` (C12's header generation).
  6. Gates: every feature an SCXML source names is declared (a C0 check), the emit compiles
     under every registered profile and under each capability turned off alone, and a build
     with a capability off links none of its symbols (the ABSENCE and PRESENCE of
     `capability_cost_gate.py`, extended to the MCU images).

- **D8. The build cells of the MCU matrix are a ceiling every landing holds (owner, 2026-11-21:
  "no std no heap 에서 pico 대비 우월했던걸 잃고 있어, 잃지 않도록 개선해").** Run
  20261031T063515 read the fixed client and the heap client as WIN against single-threaded
  zenoh-pico in every cell, by 1,224 and 1,292 bytes of text and 1,320 and 1,388 of flash. Every
  gate after it held an image to its OWN committed row: the fixed client's text row of
  `deploy/text_budget.json` moved from 142,528 bytes (2026-10-31) to 149,548 (2026-11-03) and to
  155,796 (2026-11-18), each move with its reason, against the 144,844 the matrix reads for the
  reference. Nothing compared the image with zenoh-pico, so the text and flash cells went from WIN
  to LOSS with no gate red. The rule:
  1. **The ceiling is judged in the same run as the image.** Layer Qzk (`scripts/run-ci.sh`, on
     hosted CI in the Zephyr job) takes the pairs of the matrix's latest run whose image is one of
     the images it builds, builds the image and its reference as compare builds in that run (the
     reference from this tree's `vendor/zenoh-pico`, the way `scripts/kit-lane.sh build` builds
     it), and `scripts/lib/pico_ceiling_gate.py` judges every cell the build alone decides:
     text, flash (text + data), static RAM (data + bss: the kernel heap pool and every stack are
     in it), the stack objects (each thread's and the interrupt stack, found in the debug
     information by their type, Zephyr's `struct z_thread_stack_element`), and for an image with a
     kernel heap pool its storage block (stated by the build as `wz_storage_block_bytes`) under
     the reference's heap peak in the matrix's run. A committed figure of the reference is not
     used for a cell a build decides: a toolchain, a Zephyr tree or a path that differs moves the
     reference too, and a cell is a comparison only when both sides moved alike. The lane can be
     run one ceiling group at a time (`WZ_QZK_PART`, `scripts/kit-lane.sh parts`): a group is a
     reference with every image the matrix pairs with it, so a reference is never built apart
     from an image it holds, and an image with no pair is a part of its own. The lane refuses a
     cut that leaves an image out or puts one in two parts, runs every part when no part is
     named (hosted CI runs it so), and the fleet's planner gives each part a unit of its own
     (`scripts/lib/runci_plan.py`), so that no one machine is held for the whole lane.
  2. **Only WIN passes (D1).** A TIE or a LOSS fails the layer and names the cell, both figures
     and the difference. The gate has no exception and no allow list.
  3. **An image's own budget moves only under the ceiling.** `deploy/text_budget.json` and
     `deploy/resource_budget.json` still record a measured change of an image, with its reason, in
     the same commit. A move that takes a cell past zenoh-pico's is refused by the ceiling however
     the row moved; it is answered by taking the bytes back, or by the owner's decision written
     here, never by a budget.
  4. **Both sides are compare builds** (`BUILD_VARIANT=compare`, `CONFIG_WZ_MEMORY_REPORT`), as the
     matrix's size cells were read: the memory report's thread and code are in both images alike,
     and the cells the gate reads are the cells a compare run on the kit reads. A pair with one
     side built otherwise is refused.
  5. **The matrix stays the record of what only a boot measures** (stack used, heap peak,
     turnaround). The gate's cells are read on every run of Layer Qzk and are not committed.
  6. **The WIN was taken back (2026-11-21).** The ceiling first read the fixed client as a LOSS
     (text 1,764 bytes over the reference after the second round of work on it). Four rounds of
     commits took the bytes back, and the first run of Layer Qzk on their tree reads every cell
     WIN: text 144,820 against 147,912 (3,092 under), flash 3,188 under, static RAM 9,333 under
     for the fixed client and 6,341 for the heap client, stack objects 3,456 under, and the heap
     client's storage block 7,712 against the reference's heap peak of 9,280. The image's own
     rows moved with it in the same commit (`deploy/text_budget.json`: the fixed client 155,796
     to 143,720, the commits and the symbols in its `measured`). No boot of the matrix was run
     again: its boot cells (stack used, heap peak, turnaround) are those of run 20261031T063515,
     and the caveat of that run in `deploy/upstream_parity.json` says so.

- **D9. The host libraries of the pico ABI are held under zenoh-pico in ratchet form (owner,
  2026-11-21: wz is to be smaller and faster than zenoh-pico, held by gates as a ratchet and a
  debt loop).** D8 holds the MCU kit's build cells at WIN only, and they read WIN. The host
  libraries (the pico C ABI cdylib, built as the Linux `.so` and the Windows DLL) read far
  from it: Layer C1cs reads the cooperative pico client at about 2.5 times zenoh-pico built as the
  same build, and the tokio cases higher. A WIN-only rule would hold every one of them red until
  the debt is paid, and a red that stays red holds nothing. Until then each case is held where it
  stands and may only move toward pico. The rule:
  1. **The ratio, read in the same run.** `scripts/lib/capability_cost_gate.py` (Layer C1cs)
     already builds, for every pico case, zenoh-pico from this tree's `vendor/zenoh-pico` with
     the switches `wz_config.pico_reference` derives from the case's features, on the host that
     builds wz. It now grades wz text over pico text. The ratio and not the bytes is held because
     both libraries are built on one host in one run: what the host moves alike on both sides (the
     linker, the libc, the section layout) cancels, and one tree's ratio is comparable across
     hosts within the gate's tolerance, where its bytes are not (section 2 records one pico-client
     build reading 1,794,606 to 1,833,173 bytes on three hosts in one day). The reference is
     built with the host's C compiler, so each row records the toolchain it was read with, and a
     failure on another toolchain names both.
  2. **The committed table.** `deploy/pico_host_ceiling.json` has one row per pico case, and
     every row is a pico case of the gate: a case added without a row, or a row left for a case
     that is gone, fails, so the population cannot grow outside the ceiling. A row is locked,
     `"verdict": "win"`, or a ratchet, `"ratio_at_most"` with the reading it was set from (date,
     both texts, the pico pin, the toolchain) and the open-debt item the case is registered under.
     `ratio_at_most` is that reading's ratio rounded up to four places, and the gate refuses any
     other value, so a ratchet moves only with a stated reading.
  3. **Locked is D1.** A locked case reads WIN (wz text smaller) or fails; a TIE fails as a LOSS
     does. No budget or row move clears it: the bytes are taken back, or the owner decides here,
     as in D8.
  4. **The ratchet only moves down.** A reading over `ratio_at_most` by more than the tolerance
     fails. The tolerance is 2.5 percent of the ratchet, the measured spread between hosts: one tree
     read wz's cooperative client 1.77 percent apart on two hosts on 2026-11-21 while zenoh-pico
     read alike, so the ratio does not cancel what a host does to wz's own build. It narrows when
     every host builds in the image the tree declares. A failure names both toolchains; a row is
     filled from the hosts that grade it. The tolerance is no spread between compilers: a compiler
     builds zenoh-pico, the denominator (MSVC 19.44 to 19.52 moved it 2.1 percent on x64), and the
     Windows runner moves its own. So on the Windows lane a reading is compared with a reading of the
     same compiler alone. Both sides of a reading state the version their compiler states, and two
     that differ, or a side that states none, are refused. A row states the commit of wz its reading
     measured, and beside it a reading by each other compiler the case has been read with. By a
     compiler the row has no reading of, the recorded commit is built in the same run too: what it
     reads now against what it read is the compiler's part, printed and held by nothing, and what the
     tip reads over it is the library's, which is what the ratchet holds. Without that build the case
     is a finding and not a size. CMake stays pinned (`pico_windows_package.py` `CMAKE_VERSION`). A
     reading under the
     ratchet by more than the tolerance passes and prints the tighter row, which the round commits:
     every gain is kept. A ratchet case that reads WIN fails until its row is locked (the gate
     prints the locked row), so a case that reaches WIN is held there from that commit on.
  5. **The debt loop (D5).** Every case held to WIN (rule 10) that is not locked is an open-debt
     item, paid largest ratio first, each paid in its own round with the ratio read again in that
     round and the row tightened by the reading. A row without a registered item fails. The loop
     ends when every row held to WIN is locked. What the host libraries carry that zenoh-pico does not, plane by plane, and the
     order the planes are paid in: `docs/size/readings/host-size-debt.md`.
  6. **The byte budget stays.** A case's text budget in the gate still holds its own size, with
     its reason, as before. The ceiling adds the reference to it; it does not replace it.
  7. **Unfilled rows do not land.** A row whose `ratio_at_most` is null fails `--check` with the
     row this run reads. It is a case with no reading by any compiler; one read by another compiler
     than the run's is not unfilled (rule 4). `--measure` prints the rows of every pico case it builds, to paste, and
     so does `--check` after its findings.
  8. **The Windows package's DLL has its rows too.** `pico-release-windows-x64` and
     `pico-release-windows-x86` hold the DLL of the Windows package (`--stdlib nostd`,
     the single library, profile `host-peer-ext-admin`) under zenoh-pico built as the same build on the
     Windows runner, in the Platform workflow's package job, the job that builds the package: the
     table and the rule of a row are the ones above (`scripts/lib/pico_host_ceiling.py`, which
     both lanes import), and Layer C1cs holds the Windows rows to their shape and population on
     every tree. The reading is `scripts/lib/pico_windows_package.py`'s, in three steps so that a
     Windows host with no Python can build the reference by hand (the header of
     `scripts/host-bench/windows/size_ceiling.ps1` gives that run): `--size-plan` derives the
     reference from the package's own manifest, its switches by `wz_config.pico_reference` as on
     Linux, and refuses a package of another form or one built from a commit whose derivation
     inputs differ from the tree; the PowerShell script builds zenoh-pico with MSVC, CMake's Visual
     Studio generator for the width's platform, linked by the pinned Rust toolchain's `lld-link`
     (the script's `-Linker`), pico's own Release build (its CMake compiles any
     other build type with `/Od`), shared, linked with `/OPT:REF /OPT:ICF` as rustc links every
     optimized DLL; `--size-judge` reads both DLLs. What is the same as on Linux: the ratio, the
     tolerance, the rows, the derivation of the switches, a switch pico built otherwise than asked
     printed. What differs, and why: the text is read from each DLL's own section table
     (`pe_sizes`: every section loaded read-only, so the unwind data, the import, export and debug
     directories, and not the base relocations, which a loaded image drops; on Linux the dynamic
     relocations are in `size`'s text, which is why the Linux cases pack them); the linker is
     the Rust toolchain's `lld-link` on both sides, since the package's DLL is linked without Visual
     Studio (`crates/.cargo/capi-nostd.toml`): the reading states the reference's linker, which the
     judge refuses unless it is LLD, and each DLL's optional header must record one linker version,
     where Linux holds both to GNU ld; and no unwind data is discarded, since on x64 it is the ABI's
     own and the system's exception dispatch reads it, so the judge asks that both DLLs hold it or
     neither does, where Linux discards it on both sides. The package's DLL is measured as built,
     with the debug directory its `/DEBUG` link writes, about a hundred bytes the reference has no
     counterpart of and which count against wz. Until a reading fills them, both rows are unfilled
     and the job's ceiling step fails with the row to paste; the rows then move only down. They
     hold that DLL so that it does not grow, and no more (rule 10): it carries wz's own
     doors, which zenoh-pico has no switch of, so its ratio is no verdict of like against like and
     no debt.
  9. **The like-for-like verdict of the package's DLL, and its doors apart.** That DLL is
     `host-peer-ext-admin`: zenoh-pico's features with the peer role, the advanced plane, the unstable
     API and connectivity, whose switches the reference turns on with them, and wz's own doors
     (`zext_*`), which zenoh-pico has no switch of. A door's bytes therefore count on wz's side
     alone, and rule 8's row is that DLL whole, held so that it does not grow, and no
     verdict of like against like. The verdict is `pico-api-windows-x64` and
     `pico-api-windows-x86`: that DLL's twin (`configs/profiles/host-peer-admin.conf`), the
     zenoh-pico preset with the four switches of zenoh-pico's that profile turns on and none of
     wz's own doors or behaviours (owner's delegated ruling of 2026-11-28, D-API-1 form (a),
     `docs/c-abi-migration/api-size.md` section 4.1), built as that DLL is (without `std`, the
     `capi-nostd` profile and configuration, the same link), against the same reading's
     zenoh-pico. Each door is held apart by a row of that library and the door alone,
     `pico-api-windows-<width>-with-<door>`, as Layer C1cs pairs a capability with the build
     without it; the judge prints the door's bytes over the library without it, and zenoh-pico's
     are none; each door is held to a size budget of its own (rule 10), not to WIN. Each of wz's
     own behaviours of every session that the profile keeps and the zenoh-pico defconfig turns
     off (`RELEASE_BEHAVIOURS`) is held apart the same way, by
     `pico-api-windows-<width>-with-<behaviour>`, a ratchet (rule 10).
     `pico_windows_package.py --size-features` builds and grades them in one run, and the Platform
     workflow does the same in jobs of their own, since one job does not hold them all:
     `pico-size-libraries` builds them in parts (`--size-libraries`), `pico-size-recorded` the
     recorded commits' that rule 4 asks for (`--size-recorded`), and `pico-size-join` grades them
     from the texts (`--size-join`), refused unless the parts are of one compiler and hold every
     library between them, each once. Each part builds the same reference itself, and fails a library
     whose derived zenoh-pico is not that reference (a door that turns a switch of zenoh-pico's on would need a
     reference of its own), and fails when `host-peer-ext-admin`'s features are not `host-peer-admin`'s and
     exactly the doors and behaviours that have rows (`RELEASE_DOORS`, `RELEASE_BEHAVIOURS`), so
     a feature added to the profile has its rows from the commit that adds it. The library with `std` is no package form (the
     package holds the one library without it, and `--release` refuses a set with `std`), so no
     row reads it: its sizes are printed by the package job and gate nothing. The rows start
     unfilled, as rule 7 says, and are filled from the hosted run that first reads them.
  10. **What a row is held to (owner, 2026-11-28).** The win target is zenoh-pico's own preset
     feature bundle (`configs/zenoh-pico_defconfig`), compared like for like on Linux and on
     Windows: `pico-api-windows-x64` and `pico-api-windows-x86` (rule 9), `pico-api-coop-nostd`,
     and the client and peer cases of Layer C1cs; the performance cells are judged on the same
     basis (D10, whose arm W is that preset). This is the owner's delegated ruling of 2026-11-27
     carried to the rows: the package's profiles keep wz's own behaviours on, the same work is
     compared on the zenoh-pico preset, and what each of wz's own features costs is read apart, in
     the size ledger's per-feature cost table (`scripts/lib/size_ledger_gate.py --per-feature`). A
     library that does work zenoh-pico does not is therefore no case of the win target. Each row is
     held to one of three targets, which the lane that grades it declares and the row states
     (`target`); a row that states another than its lane declares fails, so no case leaves the
     win target by an edit of its row (`scripts/lib/pico_host_ceiling.py`):
     - **win** (no `target` key): every case of Layer C1cs but `pico-peer-all` and the extensions
       told apart from it (rule 12), the crate's
       default (`pico-default`, zenoh-pico's own default build) among them, and the
       like-for-like library of each width. Rules 2 to 5: locked at WIN, or a ratchet under the
       open-debt item of the case.
     - **ratchet** (`pico-release-windows-x64`, `pico-release-windows-x86`, `pico-peer-all`, and
       `pico-api-windows-<width>-with-<behaviour>`): the package's DLL whole (rule 8), the Linux
       library with every extension on (`host-peer-all`), which is no zenoh-pico
       bundle, so that holding it to WIN would contradict the target's own definition, and each of
       wz's own behaviours over the like-for-like library (rule 9), which does work zenoh-pico does
       not; such a row's reading states no `door_bytes`, and the judge prints what it adds. No win target and no debt: the row
       only refuses growth. A reading over `ratio_at_most` by more than the tolerance fails; a
       reading under it by more passes and prints the tighter row to commit; a reading that is a
       WIN passes and is not locked.
     - **budget** (`pico-api-windows-<width>-with-<door>`, the 34 single-door rows of rule 9): one
       door over the like-for-like library; and `pico-peer-all-with-<extension>` of Layer C1cs, an
       extension told apart from the control (rule 12), over the case it is over. No win target: every extension door, at both widths,
       is held to a size budget of its own, the bytes of text it adds over
       `pico-api-windows-<width>` read in the same run (`door_bytes`), proposed with the reasons of
       what its work reasonably costs and approved by the owner. The row states it (`budget`, null
       while none is approved). Until what the door adds is within its budget, the row is a ratchet
       at its reading that refuses growth, as a `ratchet` row, and prints the distance to the
       budget: a row that failed from its first reading could not see growth. A reading within the
       budget fails until the row is locked at it (`"verdict": "budget"`, the reading that reached
       it beside), as a case that reaches WIN is locked (rule 4); a locked door fails when it adds
       more than its budget, whatever its ratio, and when the run did not read the library without
       it. Approved by the owner on 2026-11-28, from `docs/c-abi-migration/arch-win-ext.md` section
       7, in bytes at x64 and x86: app-transport 24,000 and 23,000, config-policy 12,000 and 11,000,
       config-document 22,000 and 20,000, device-requires 4,000 and 4,000, shared-key-ids 11,000
       and 10,000, time-base 5,000 and 5,000, remote-declaration-watch 7,000 and 7,000,
       e2e-supervision 8,000 and 8,000. Approved by the owner on 2026-12-01 for switch-doors, the
       doors that limit an entity to a set of links, which the profile keeps whatever they cost: the
       bytes read on the owner's Windows host with the measurement's spread beside them, 9,086 and
       11,357 (8,864 and 11,080 read on 2026-12-01, two builds of x64 reading the same bytes, plus
       the gate's own 2.5% tolerance between hosts). The other eight doors (conformance-digest, e2e-receiver,
       e2e-sender, e2e-sender-demux, instance-key, message-catalog, message-payload, replay-cache)
       get budgets proposed the same way; until each is approved its rows state none. A budget
       moves only by the owner's ruling: after the first body-by-body reading of the doors (M0 of
       that section) the lane may correct a budget once, with that evidence, and never by
       loosening the reasoning it was proposed with.

     The size ledger's area rules follow the same principle, the same work in the area zenoh-pico
     counts it in (owner's delegated ruling, 2026-11-28; items SS-8b, SS-9 and DS-8): the admission
     of extensions (`ext_admit`) moves to codec, the link life family (`link_life` and its kin) to
     transport, the program's handlers to language support, and `os::*` and the platform to driver. A case's
     total does not move; the area rows these rules touch are read again once, in the commit that
     moves the rules, and that re-reading is this ruling, not a ratchet loosened.
  11. **A lock is held by the compiler that judges it (the coordinator under the owner's
     delegation of 2026-12-05, ruled 2026-12-07).** A locked row, at WIN or at a door's budget,
     holds bytes, and the C compiler moves them: rows locked from readings of one MSVC version on
     the owner's Windows host were judged by another version on the hosted job and read a few
     bytes apart. So the compiler is part of what a lock states: the first part of its reading's
     `toolchain`, the compiler's own version line, which both lanes write first. A locked row
     graded by a reading of another compiler fails, naming both, and prints the row that reading
     sets (locked again at WIN, or at the same budget); a row is locked only from a reading of the
     compiler that judges it, the hosted run's. A lock that the other compiler's reading does not
     hold (a LOSS or a TIE, a door over its budget) fails as it would, naming both compilers, and
     prints no row: no row move clears a lock (rules 3 and 10). A ratchet is not refused for its
     compiler, since its tolerance is the spread between hosts (rule 4). This holds the Linux rows,
     whose compiler the tree builds. On the Windows lane one run builds both sides, so a lock is judged
     on that run's sides by whatever compiler built them (the coordinator under the owner's delegation,
     ruled 2026-12-24): a case locked at WIN reads WIN or fails, and a door within its budget passes. A
     door over its budget whose recorded commit, built by the same compiler in the same run, is over it
     too is over it by the compiler: it is reported with both figures, refused any growth over that
     commit, and its budget goes to the owner. One whose recorded commit is within the budget fails.
  12. **The control's extensions told apart (the coordinator under the owner's delegation, ruled
     2026-12-17).** `host-peer-all` is the superset every library a repository builds subsets, so an
     extension of the pico ABI joins it when it lands, `link-dtls` and `link-tls-psk` the first that
     zenoh-pico has no switch of at all. Layer C1cs's `pico-peer-all` is the ratchet against
     zenoh-pico built as the same build (rule 10), and an extension zenoh-pico lacks counts on wz's
     side alone: with it inside, the row measures the extension's growth as the control's and
     refuses the extension, or, moved to let it in, stops refusing the control's own growth by as
     many bytes. So the two are read apart, as rule 9 reads the profile's doors apart:
     - The control is built without the extensions told apart (`PEER_ALL_APART` of
       `scripts/lib/capability_cost_gate.py`, its `features_off`), so its row compares the same
       work on both sides and keeps refusing the control's growth, and it forbids each extension's
       link, which a symbol of the extension's own names.
     - Each extension is a case of its own, `pico-peer-all-with-<extension>`, a door (`budget`,
       rule 10) over the control with the extensions before it in that list, so one that rides on
       another (`link-dtls` implies `link-tls-psk` and runs on the TLS 1.2 of
       `link-tls-psk-legacy-suite`) is read over the ones it rides on and each row
       holds its own bytes alone: what it adds over the case it is over, read in the same run
       (`door_bytes`; a run that builds a door builds that case too). It requires its link's symbol,
       which is the control's absence check's presence. An extension left on that implies one told
       apart would build it into the control, so a case whose features imply one it turns off is
       refused before it is built.
     - Each starts unfilled, with no text budget and no row, and is filled from its first reading;
       until the owner approves a budget for it, its row is a ratchet at that reading.
     The extensions the control's reading of 2026-12-08 already holds stay in it: taking one apart
     is a commit that adds its case and re-reads the control's row lower by its bytes, never a row
     loosened.
- **D10. The host performance matrix of the pico ABI is a ratchet and a debt loop (owner,
  2026-11-21).** wz is to be faster than zenoh-pico and than a deployment's own build of a
  library of the pico API, and gates hold it, not a reading taken now and then. The matrix is
  `scripts/pico-compare.sh perf` (`docs/pico-perf-matrix.md`); the gate is
  `scripts/host-bench/perf_matrix.py --gate`, run at the end of every run of it.
  1. **A row is one figure of one cell, read by D1.** The cost ratio (wz's figure over the
     reference's when lower is better, the reference's over wz's when higher is better, so
     below 1 is wz ahead in every row), with its bootstrap 95% interval over the run's
     repetitions, three at the least of each arm.
  2. **The ratchet.** A row that is not WIN holds the upper end of the interval it was written
     from (`ratio_at_most`); a later run fails when its upper end exceeds that by more than
     the table's stated tolerance. A reading under it is written as the new value, so the row
     only tightens.
  3. **The lock.** A row that reads WIN is locked (`locked`), and a locked row fails anything
     but WIN, with no tolerance.
  4. **The debt loop.** Every row that is not WIN is a debt in the sense of D5, paid largest
     ratio first; the gate prints them in that order after every run. A repetition wz lost on
     its own fails its rows; a cell the reference lost every repetition of is a row that says
     so, and fails once the reference measures it again.
  5. **The population.** A cell with no row fails, and a null row fails with the row the run
     writes, so no cell joins the matrix unjudged. The committed table's rows are exactly the
     default matrix's, held in Layer C0hb with the gate's selftest.
  6. **Two pairs, one mechanism.** W over P is committed (`deploy/pico_perf_ceiling.json`). W
     over X, the external library, is measured when the environment names that library, and
     judged against a table the environment names outside the repository, because its figures
     are the deployment's: the repository holds the mechanism and no name, path or figure of
     the deployment. A run without it is NOT-MEASURED for W over X, never a pass of it.
  7. **Where it runs.** On a quiet host, by the run itself. It is not a hosted lane: a hosted
     runner cannot pin the matrix's two sides on cores of their own, and a ratchet read on a
     noisy runner would fail on its neighbours rather than on wz.
- **D11. Completeness is a scoreboard of four criteria, each held by a ratchet (owner,
  2026-11-21).** wz's architecture is to be more complete than zenoh-pico's and than a
  deployment's own pico-compatible build. The criteria: (a) upstream's own tests (zenoh-pico's
  API tests in Layer Z, zenoh-c's tests in Layer C1cc) pass on wz at least as many programs as on
  the original library; (b) a deployment's feature catalogue, a document kept outside this
  repository, is accepted whole as switches of `deploy/wz-config.toml` that are off by
  default; (c) the inventory's PARTIAL atoms and the logic census's unplaced crates and files are
  zero; (d) the structural contracts (layer direction, the hourglass C ABI, no allocation in
  operation, lock order) each have a gate a lane runs. `scripts/lib/completeness_gate.py`
  reads every figure from the gate or the lane that computes it, in Layer C0, and holds it to its
  row of `deploy/completeness_ratchet.json`: a figure may not get worse, a shortfall names its
  debt, and a criterion met is locked. Criterion (b) is measured only where the catalogue is
  given (`WZ_FEATURE_CATALOGUE`), and its figure stays with the document. What each figure is and
  how it is read: `docs/completeness-scoreboard.md`.
- **The engine and the memory of the C ABI presets (owner, 2026-11-21)** are decided in
  `docs/c-abi-engine-and-memory.md`: one cooperative engine, no heap after open, host libraries
  without `std`. Its phases P1 to P5 are the path by which the cooperative rows of D9 and the
  cells of D10 reach WIN, and its no-heap gate extends criterion (d) of D11 to the host libraries.
- **D12. No heap after open, held per operation family by a ratchet (owner, 2026-11-21).** The
  pico C ABI runs on the cooperative engine with no heap after a session opens: every byte a
  session needs is reserved at open from the configured limits, and nothing is allocated after.
  The engine and its pools are the decision record `docs/c-abi-engine-and-memory.md`; this is how
  the migration to it is held. Layer C1nh builds the package profile's library
  (`configs/profiles/host-peer-ext-admin.conf`, resolved as the packager resolves it) and runs `crates/wz-capi-pico/tests/no_heap_after_open.rs`: two sessions open
  over the program's own transport, and each operation family (a publisher declared and
  undeclared, a small put and one near the batch limit, the subscriber's receiving of each, a get
  and the queryable's reply, a key expression declared, a liveliness token and a liveliness get,
  end-to-end protection and judging, the replay cache's put, a config handed a document) is
  counted in several independent windows, each a warm-up and then a fixed number of rounds with the
  allocator counting, and its reading is the window that allocated least, with the most beside it.
  A family counted over the sessions' threads reads, besides what the operation allocates, what
  the threads' interleaving adds (how many turns the receiving thread takes in a round, the work
  one round's messages leave for the next), and one window of such a family varied on one commit
  by more than any tolerance holds. The interleaving only adds allocations to a window and never
  takes away the ones the operation makes (each window waits before it closes, so what its rounds
  started is counted in it), so the least window is the operation's own cost and is what a row
  grades; a row locked at 0 claims no allocation at all and grades the most window.
  `scripts/lib/no_heap_ratchet_gate.py` holds each family's least allocations a round to its row of
  `deploy/no_heap_ratchet.json`: a rise above the row and its tolerance fails, a fall prints the
  tighter row to commit, a family that reads 0 in every window is locked and fails when any window
  allocates after, a family of the table the reading lacks or one the table lacks fails, and a row
  not filled yet is NOT-MEASURED, which fails the lane too. A row above 0 is an open debt in the sense of D5 and
  names its store entry. The target is every row locked at 0.
- **D13. The AP presets are held against upstream zenoh in every aspect, as a ratchet and a debt loop
  (owner, 2026-11-21).** After the C ABI presets move to one cooperative engine with no heap after open,
  the application-processor presets are to beat upstream zenoh too: the router preset against zenohd,
  and the Rust API preset (`wz-zenoh`) against upstream's Rust API, in performance, size and memory, and
  completeness. "Every aspect" is a list of rows a gate judges, not a claim:
  `scripts/host-bench/ap_matrix.py`, its table `deploy/ap_superiority.json` and its page
  `docs/ap-superiority-matrix.md`.
  1. **Two pairs, each on one host in one run.** The router pair: `wz-ap-demo --config` against
     `zenohd -c` on one configuration document, with upstream's example programs built against upstream
     zenoh around both. The API pair: upstream's example programs of the pinned tree built against
     `wz-zenoh` and against upstream zenoh from one generated package, with zenohd as the router of both.
     Each pair changes one side and holds the other at upstream's, so a difference has one owner. The
     upstream tree is the one `upstream_root()` resolves at `UPSTREAM_VERSION`, and zenohd must answer
     that version; a run without them is NOT-MEASURED.
  2. **The cells.** Throughput at 8 B, 1 KiB and 64 KiB peer to peer and through one router; round-trip
     p50 and p99 likewise; fan-out to 1, 16 and 128 subscribers; two routers in a row; the router on 1, 2,
     4 and 8 cores; a thousand keys at mixed rates; query round trip and rate; liveliness churn; session
     open; resident set idle and under load; heap peak; the stripped size of the router and of the
     smallest client program; CPU per message. Completeness: upstream's tests and example scenarios on
     `wz-zenoh` (the tables of Z8), zenohd's configuration keys the wz reader does not honour, and
     zenohd's storage manager and REST plugin configurations.
  3. **D10's reading and ratchet, imported.** A row of time, CPU or memory is D10's cost ratio with its
     bootstrap interval over at least three repetitions, D1's verdict, and `perf_matrix.py`'s judge: a
     null row is NOT-MEASURED until a run measures it and then fails with the row to write, a WIN locks, a
     ratchet only tightens, a repetition wz lost fails. A size is exact. A completeness row is a shortfall
     held toward 0, and its figure is read from the tree, so Layer C0hb holds a filled one on every run.
  4. **Every cell starts null, and every row that is not locked names its debt** (D5): an id of the
     store's inventory, or `debt-TBD` until one is filed, which a filled row may not keep. A cell with no
     harness yet (the thousand keys, queries, churn, the plugins) is NOT-MEASURED in every run and listed
     as a debt; it is never a pass, so a full run exits 3 until each has its harness.
  5. **Where it runs.** The measuring run on a quiet host chosen at that moment (`bx --explain-choice`),
     never on a hosted runner, for D10's reason; the selftest and the table in Layer C0hb.

## 5. Steps

MCU first, by the owner's choice.

1. **M1. The lane compares.** `kit-lane.sh` gains the pico image and the wz heap client as
   compare images (they have no stack gate row) and a `compare <image>... --boots N`
   command: alternating order, a wire capture per boot, the turnaround and the console's
   stack and heap lines per boot. A verdict module reads a compare run and prints each
   cell's verdict by D1.
2. **M2. The pico image's switches derived.** `zephyr-pico-compare` builds pico with the
   switches `pico_reference` gives for the wz image it is compared with (D3), and the
   build fails if pico's generated header disagrees with what was asked.
3. **M3. The first MCU matrix.** W1 on the three images (pico, wz heap, wz fixed), all
   size and memory metrics, committed as rows.
4. **M4. W2 to W5 on the MCU.** The workloads the native nodes do not have yet are added to
   both programs.
5. **M5. C12: the pico C ABI on the MCU**, on the heap and the fixed profile, as a new
   engine behind `wz-capi-port`'s `SessionEngine` and a `no_std` definition crate that
   `wz-capi-pico` depends on. The MCU cells are then measured with pico's own programs (D4).
6. **H1. The host matrix.** The same for the three host presets: size against zenoh-pico,
   zenoh-c and zenoh built the same way, time with `pico-compare.sh` and its zenoh-c and
   zenoh counterparts brought into the same verdict module (section 5b).
7. **K. The switch chain (D7).** K1: the SCE element gate (asked of the SCE repository: the
   attribute, its emit as `#[cfg]` in the Rust backend, and its conformance tests). K2: the
   SCXML sources annotated where a capability owns states or transitions (the unicast
   session's accept path first: a client build carries it today), each annotation's feature
   declared in `deploy/wz-config.toml`. K3: the gates of D7.6. K2 waits on K1; K3's ABSENCE
   check on the MCU images can start now.
8. **L. The loop.** Each LOSS or TIE cell, largest ratio first (D5).

## 5a. C12 on the MCU: one engine, host seams behind a seam

Counted on 2026-10-26: the cooperative engine (`wz-capi-coop`) uses `std` at 23 sites against
2,574 lines of session logic that already stand on `no_std` crates (`wz-session-core`,
`wz-runtime-coop`, `wz-session-mcu`), and its link (`IpStack`) is handed in by the ABI. A second
engine for the MCU would copy that logic. So the pico C ABI on the MCU runs on the same engine
(agreed with the engine's author the same day):

- **E1. The engine builds without `std`.** What remains of `std` goes behind two seams: the os
  seam (thread identity, spawn and sleep for pico's multi-threaded arm, the thread-local delivery
  set, a monotonic millisecond clock), whose host backend is `std` and whose Zephyr backend is
  the kernel (`k_current_get`, `k_thread_create`, `k_sleep`, `k_uptime_get`); and the lock
  (`wz-capi-port`'s `sync::Lock` or the runtime's critical section). `std` stays the default
  feature, and the change that moves them changes no behaviour.
- **E2. The link is the image's.** On a host the ABI hands the engine `wz-runtime-posix`'s
  sockets; on the MCU, Zephyr's sockets or lwIP through `wz-session-lwip`, in the same place.
  Scouting's multicast sockets are the host's (`wz-host-net`) and stay a host feature until the
  MCU has its own.
- **E3. Heap and fixed are the storage policy's, not the engine's.** The policy is already in
  `wz-session-mcu`.
- **What must survive the move** (the engine author's list): the session lock is held across a
  step, so the lock decides who may step from where, and the rule that callbacks run outside it
  (decision D8 of `docs/capi-pico-on-coop-engine.md`) must hold on both backends; the tickers and
  the timed waits need the clock and the sleep of the os seam; `Arc<dyn SessionEngine>` and the
  atomics need a target with compare-and-swap (the kit's thumbv7em has it, thumbv6m does not);
  the closed-session answers and the `live()` guard stay in the engine and only the lock moves;
  the `pico-client-coop*` cases of `capability_cost_gate.py` are run at the commit, since a
  generic lock is to cost no text.
- **The pico ABI's own host layer** gains `src/os/zephyr.rs`, modelled on zenoh-pico's
  `system/zephyr/system.c`, beside `unix.rs` and `windows.rs` (the types the C program
  stack-allocates are the ones pico's Zephyr header gives them).
- **Written, not yet built** (2026-11-14): `wz-capi-pico`'s `os-zephyr` (no `std`; the Zephyr host
  layer and its C seam `deploy/zephyr-common/wz_pico_os_zephyr.c`; the engine's links, clock and
  random source from `src/coop_host.rs`, Zephyr's sockets as `wz_runtime_zephyr::ZephyrIpLinks`);
  the crate's LP64 layout pins hold on a 64-bit target only, and a 32-bit image compiles
  `crates/wz-capi-pico/csrc/pico_layout_pins.c` against pico's header; the image
  `deploy/zephyr-capi-pico`, the comparison image's program linked to wz in pico's place, run by the
  kit lane as `zephyr-wz-pico-queryable` and `-st`. Then: a heap datagram link reads into the batch
  it advertises (`IpLinks::with_rx_capacity`); Zephyr's sockets give the engine a readiness
  (`poll`, the descriptor held open by every wait, as Zephyr cannot duplicate one), so the read
  task waits outside the session's lock; and `scout-mcu` scouts over one datagram socket of the
  stack, as zenoh-pico does on Zephyr, so the image's empty locator scouts as upstream's example
  does. Both pico images carry scouting, as pico's default build does, and the kit lane's selftest
  refuses a switch on in one and off in the other. Open: an IPv6 scouting group. zenoh-pico on
  Zephyr opens one (`udp_zephyr.c` resolves the locator with `PF_UNSPEC` and opens the socket of
  the family it gets), and wz's datagram seam names an IPv4 address in every signature
  (`DatagramSocket::bind` and `send_to` take `[u8; 4]`), so it waits on the step that takes the
  peer address out of the datagram signatures, part of bringing stream links to the MCU.

## 5b. H1 on the host: upstream's examples, two arms, alternating boots

Step H1 measures the three host presets with the method of D1 and the rows of D6. It extends the two
instruments that exist and adds none: `scripts/pico-compare.sh` is the host comparison (the kit lane,
`scripts/kit-lane.sh`, needs the kit, its debugger and its lock, and nothing of it applies on a host),
and `scripts/lib/kit_compare.py` is the verdict. `pico-compare.sh parity <family>` builds the two arms
and runs `scripts/host-bench/parity.py`, which leaves a run of the kit lane's shape (a `manifest.tsv` of
alternating rounds, one directory per boot) with a `host.json` in each boot where a kit boot has its
capture and console; `kit_compare.py --format rows` reads it like a kit run.

**The arms.** One source per program, compiled or built once per arm on the same host in the same
run. Arm P, the original, is built here from the pinned source with its own default switches; arm W
is the wz preset of that original (`wz_config.py --original-features <original>`, which resolves
`configs/<original>_defconfig` alone). Every build that stands in the original's place is held to it:
the zenoh-c preset opens a router, as zenoh-c's default build does, and the build of a client or a
peer asks for none, so the zenoh-c family has a third arm, C, the preset with
`configs/profiles/host-c-peer.conf` (no router node) merged onto it. With three arms each round starts
one arm later, so each holds each place as often. The zenoh-c family also runs the fan-in cells of the
engine pair (`--fan-in` 1:0, 4:0 and 4:1), so those cells are read against upstream zenoh-c too.

| family | arm P (original) | arm W (wz) | programs | size cells read |
|---|---|---|---|---|
| `pico` | vendor/zenoh-pico at its pin, upstream's default cmake build (`zenoh-pico-build-default`, no switch passed), shared library | `wz-capi-pico` for `zenoh-pico_defconfig` in the package's form (`perf_matrix.py bench-stdlib`; without `std`: `os-posix` in the place of `engine-coop`, profile `capi-nostd`) unless `PICO_CMP_STDLIB` names the other, built as the size gate builds that form (`perf_matrix.py preset-arm`) | `examples/unix/c11/*.c` of the pin, against the default arm's headers | the shared library |
| `c` | zenoh-c at the pin of `scripts/zenoh-c-oracle.pin`, built from its source (`install-zenoh-c-arm.sh nounstable`: Release, no unstable API, no shared memory, upstream's pinned toolchain) | `wz-capi-c` for `zenoh-c_defconfig`; arm C for it with `host-c-peer.conf` | `examples/*.c` of that source, against the original's headers | the shared library |
| `rust` | upstream's `examples` package of the pinned tree over upstream's `zenoh` from the registry | the same package with the family in `[patch.crates-io]` and `zenoh` given the preset's features | `examples/examples/*.rs` of the pin | `z_put` |

The Rust package is generated (`z8_upstream_suite.py examples --arm stock|wz`, beside Z8's test
package): the eight sources, `src/lib.rs` and the build script byte for byte, one manifest for both arms
but for the patch and the engine's features, upstream's `[profile.release]` (fat LTO, one codegen unit,
`panic = "abort"`) and upstream's `Cargo.lock` as the starting lock of both, so the third-party crates
the arms share are at the versions upstream released with. `zenoh-ext` is left out of both: none of the
eight programs calls it. The programs are `z_put`, `z_sub`, `z_get`, `z_queryable`, `z_pub_thr`,
`z_sub_thr`, `z_ping` and `z_pong` in every family.

**A boot** is one image running each workload once, every program started afresh, peer mode over TCP
loopback with the client side (`z_ping`, `z_pub_thr`, `z_put`, `z_get`) and the server side pinned by the
one rule of `scripts/host-bench/cpu_layout.py` (plan `pair`: two physical cores a side where the host
has them, since zenoh-c and zenoh run several threads a process; boots before the layout record ran on
CPUs 4-7 and 8-11 unless told others), every boot recording its layout; zenoh-c's and zenoh's sessions are given `--no-multicast-scouting`, so a session meets only
the other side.

**The cells**, each a figure per boot except size:

| metric | what one boot gives | better |
|---|---|---|
| `text` | `size` of the arm's file | lower |
| `file_bytes` | bytes of the file stripped (`strip --strip-unneeded`) | lower |
| `rtt_us` | median of 20,000 round trips of 8 B (`z_ping` / `z_pong`, after a 3 s warm-up); a C family's timed in nanoseconds by `scripts/host-bench/rtt_clock.c` preloaded into `z_ping`, the nearest-rank median | lower |
| `throughput_nodrop_<n>B` | the no-drop rate (RFC 2544, `scripts/host-bench/nodrop.py`'s search: the highest rate OFFERED at which every message is delivered, doubled from 20,000 a second and bisected to 5 percent, trials of 3 s), of `paced_pub` and `count_sub` built against the arm as the examples are, n = 8 and 1024; the C families only | higher |
| `cpu_ns_per_msg_nodrop_<n>B` | the CPU of both processes (their reaped resource use) in a trial at that rate with the publisher sleeping between its slots (`paced_pub -w`), per message put | lower |
| `rss_kib_<workload>` | peak resident set of the workload's two processes, summed: the maxrss each program's launcher (`scripts/host-bench/fork_rss.c`) reads of the program it forked, since the maxrss of a child the Python runner reaps itself is at least the runner's own resident set, which Linux keeps across the child's exec | lower |
| `heap_peak_<workload>` | peak of the bytes held through the C allocator by each process, summed (`heap_peak.so` preloaded, in runs of their own so no time figure carries its cost) | lower |

The free-running pair of upstream's throughput examples (`z_pub_thr` floods, `z_sub_thr` reports every
100 ms; its median over a 10 s window after 3 s, the CPU over that window and the RSS of the pair) is run
in every boot as a DIAGNOSTIC: printed and kept in the boot's `diagnostic`, never a cell, because a rate
read under a flood is not a rate at which nothing was lost, and a reference may not survive the flood
(below). The workloads with a memory cell are `rtt`, `pubsub` (`z_sub` and one `z_put`, which
must be delivered) and `query` (`z_queryable` and one `z_get`, which must be answered); the heap is
read for `pubsub`, `query` and `thr` at the largest size. Every figure of a pair is the sum of its two
processes because both arms run both sides: a cost moved from one side to the other is the same cost.

**The verdict** is D1's. Size is one figure per build: WIN when smaller. Every other cell is a
distribution over boots, the memory cells included (on a host they move with timing): the ratio of the
median of the image's boot figures to the reference's, and a 95 percent bootstrap interval of that ratio
(10,000 resamples, each image's boots resampled with replacement on its own, seeded, the 2.5th and
97.5th percentiles). For a metric better when lower, WIN when the whole interval is below 1 and LOSS
when above; for a throughput, the reverse. A TIE claims nothing. A row says which way its metric is
better (`better`).

**The host and the boots.** pc3: nobody else uses it (the owner, 2026-10-31), where pc2 is shared at a
load of 15 to 30 and a time figure there is the host's. 24 boots of each image, alternating by round as
the kit lane does: the kit read a boot spread of about 6 percent and put the interval of twelve against
twelve at about 3 percent a side, and the host's spread is not known before the first run, so the first
run uses the kit's number and the next is set from its intervals. A timed workload counts only when its
pinned CPUs were used by nothing else (`nodrop.py`'s rule, at most 10 percent foreign) and is run again
up to six times; a functional one that did not deliver, up to three. A workload a boot lost is left out
of that boot's figures and counted in the report. A throughput window short of the subscriber's reports
is lost with the publisher's reports beside them where the publisher prints its rate (zenoh-pico's
`z_pub_thr` does), so a pair whose subscriber stopped receiving while its publisher went on putting is
told from a busy host. The pico reference does that under the flood: in the 12-boot run of 2026-11-25
its subscriber reported for 0.4 s at 8 B and then nothing, in every boot, while its publisher went on
at the rate of puts that reach no link; at 1 KiB it held for seconds and then did the same in 7 of 12
boots. That is the reference failing the flood, and why the throughput cell is the no-drop rate. The
candidate cause, read in the source and to be confirmed by a run of the reference built with
`ZENOH_LOG=ERROR` (which then prints `Dropping peer due to processing error`): the peer's stream reader
keeps the state of a length prefix split between two reads after the message it framed is handled
(`vendor/zenoh-pico/src/transport/unicast/read.c` @ `peer->flow_curr_size += (uint16_t)(_z_zbuf_read(&ztu->_common._zbuf) << 8);`,
which leaves `_Z_FLOW_STATE_PENDING_SIZE` set), so the next read adds a new prefix's low byte as a high
byte and loses the frames; a read splits a prefix only when the subscriber is behind and reads fill its
buffer, which the flood makes certain at 8 B and occasional at 1 KiB. A size figure names its host (section 2).

**What a run is not.** One host, loopback, peer mode; the C families measure the library under
upstream's programs, the Rust family the whole program. Arm W of the Rust family carries what the
family's crates select beside the preset (cargo unifies features; it cannot take away what `wz-zenoh`
asks of the engine), and the record says so. zenoh-c is built with its own pinned compiler, the rest
with the repository's. The heap shim counts the allocator's usable size of each block, not what was
asked, in both arms alike, and does not see memory a library maps itself, which the RSS cell does.

**Rows.** A run directory holds `verdict.txt` (the report), `rows.json` (`--format rows`) and
`record.txt` (host, CPU, kernel, compilers, the tree, the cargo arguments of arm W and, for zenoh-c,
the drop-in arguments derived from the original's header beside the preset's). The committed run entry
of `deploy/upstream_parity.json` takes `rows` from `rows.json` unchanged and its `target`, `method`,
`tree` and `caveats` from `record.txt`.

## 6. Open

- The zenoh (Rust) cells are measured by section 5b with upstream's examples over the family
  (`api-compat-rust`); whether the eight programs build and run over it is the first thing a run
  of that family says.
- Whether the MCU preset's defconfig (`configs/zenoh-pico-mcu_defconfig`) is generated
  from the declaration like the host ones, or is the pico image's derived switches written
  out, is decided in M2.
- Host-to-host size differences (section 2): which host's figure a size cell is graded on.
  Hosted CI's is the one a budget follows today.
- `pico_reference` is calibrated to the pico ABI: it sets publication and subscription on
  (`always`) because every `wz-capi-pico` build has them. The MCU's native client node answers
  queries and neither publishes nor subscribes, so a pico image derived that way would carry
  planes the wz image does not, and the comparison would lean towards wz. Until C12, the MCU
  derivation (M2) takes the planes the wz image actually links, read from the image's own
  declaration, and the pico image is built with exactly those. Single-threaded and
  multi-threaded pico are both measured and the stronger one is the reference.
- A `udp/` unicast endpoint's `#iface=` is a key of the zenoh-pico preset's contract that wz does
  not carry yet. zenoh-pico reads it with the link's other keys and places the link's socket on
  that interface when it opens the link
  (`vendor/zenoh-pico/src/link/unicast/udp.c` @
  `const char *iface = _z_str_intmap_get(&self->_endpoint._config, UDP_CONFIG_IFACE_KEY);`,
  `vendor/zenoh-pico/src/link/transport/udp/udp_posix.c` @
  `_Z_SET_IF_OK(ret, _z_udp_posix_configure_interface(*sock, endpoint, iface));`), and answers
  `_Z_ERR_TRANSPORT_OPEN_FAILED` only where that fails. The engine refuses every such endpoint
  (`crates/wz-runtime-coop/src/locator_text.rs` @
  `if read.words.get(LinkKey::Iface).is_some() {`), and `z_open` answers it with the same code
  for an interface that exists. It is a required feature of the preset: an image that leaves it
  off stays at 0 bytes, and the test that pays it opens a `udp/` link on a named interface and
  reads that the link's datagrams leave by it.

## 7. Where a preset departs from its original by decision

A preset follows its original's behaviour, and a difference is a debt (section 4, D5) unless it
is decided here, with the rule that decides it and the test that holds it. A row here is not a
cell of the matrix: it is behaviour, not a figure, and it stays until the rule that justifies it
stops holding.

| preset | behaviour | the original | wz | rule | held by |
|---|---|---|---|---|---|
| pico, on a host with a heap | how many members a group holds | no cap: the member list grows while the allocator gives (`vendor/zenoh-pico/src/transport/multicast/rx.c` @ `ztm->_peers = _z_transport_peer_multicast_slist_push_empty(ztm->_peers);`) | the rows of the group face's table, `GROUP_FACE_ROWS` (32) in `crates/wz-runtime-tokio/src/multicast_glue.rs`; the Join of a member past them is refused and counted | a group grows only to a cap a configuration states | `a_face_with_no_stated_cap_holds_its_rows_where_pico_would_grow` (`multicast_glue.rs`), `the_pico_group_states_no_member_cap` (`crates/wz-capi-pico/src/session.rs`) |
| pico, on a 32-bit host | the sequence-number ring of a session that negotiates the 64-bit resolution (wire code `0x03`) | the ring follows the host's word: `_z_zint_t` is a `size_t` (`vendor/zenoh-pico/include/zenoh-pico/protocol/core.h` @ `typedef size_t _z_zint_t;`) and the 64-bit mask is cast to it (`vendor/zenoh-pico/src/transport/utils.c` @ `ret = (_z_zint_t)(U64_MAX >> 1);`), so a 32-bit build runs a ring of 2^32 where a 64-bit build runs one of 2^63; upstream zenoh refuses the width in its configuration (`commons/zenoh-config/src/lib.rs` @ `fn sequence_number_resolution_validator(b: &Bits) -> bool {`) | the ring of 2^63 on every host, the width the wire code states (`mask_from_res` in `crates/wz-session-core/src/sn.rs`) | the ring is the wire code's and not the host word's; the difference is pico's, recorded and not followed, and it arises only between two peers that both state `0x03`, which pico does not by default (`Z_SN_RESOLUTION 0x02`) | `mask_mapping_mirrors_pico` (`crates/wz-session-core/src/sn.rs`) |
| pico | a key not in canon form, at a door that makes a key | the view constructor refuses it with `Z_EINVAL` (`vendor/zenoh-pico/src/api/api.c` @ `if (_z_keyexpr_is_canon(name, len) != Z_KEYEXPR_CANON_SUCCESS) {`); the owned constructor copies it unjudged (`vendor/zenoh-pico/src/api/api.c` @ `return _z_declared_keyexpr_from_substr(&key->_val, name, len);`), the concatenation keeps a result not in canon form, and a declaration, a put, a get and a reply send whatever text the key holds | refused with `Z_EINVAL` where the key is made: the checked views, the owned constructors and the concatenation; a declaration, a put, a delete and a get send the text a key holds, neither judged nor rewritten, so an unchecked view's is its maker's to answer for, as pico's is; a text that needs rewriting goes through an `_autocanonize` door or the join, which rewrite it as pico's do | a key is made of text only when the text is in canon form, as upstream zenoh makes one (`commons/zenoh-keyexpr/src/key_expr/borrowed.rs` @ `fn try_from(value: &'a str) -> Result<Self, Self::Error> {`), its concatenation included (`zenoh/src/api/key_expr.rs` @ `key_expr: OwnedKeyExpr::try_from(format!("{self}{s}"))?,`) | `the_owned_constructors_refuse_a_text_not_in_canon_form`, `a_concatenation_is_taken_only_as_it_is` (`crates/wz-capi-pico/src/keyexpr.rs`); `a_key_not_in_canon_form_is_declared_and_lent_as_given` (`crates/wz-capi-pico/src/querier.rs`); `crates/wz-capi-pico/tests/it/files/noncanon_keys_refused.rs` |
| pico | an element pushed into a ring channel of no places | neither kept nor released: the forced push pulls nothing from the empty ring, its second push is refused, and the free function is not called (`vendor/zenoh-pico/src/collections/ring.c` @ `void *ret = _z_ring_push_force(r, e);`) | released through the free function at the push, nothing kept (`push` in `crates/wz-capi-pico/src/handlers.rs`) | an element handed to a collection is kept or released by it, never neither (owner, 2026-11-25) | `a_ring_collection_of_no_places_releases_each_push` (`crates/wz-capi-pico/src/handlers.rs`) |
| pico, the cooperative engine's group with `multicast-declarations` | how many keyexprs one member of a group holds declared | no cap: each member's resources are a list of that peer on the heap (`vendor/zenoh-pico/src/session/resource.c` @ `*resources = _z_resource_slist_push_empty(*resources);`) | `MAX_MEMBER_KEYEXPRS`: every id the wire names on a host, 16 on a target without a system; the members share the rows of the group's face, one peer's `MAX_PEER_KEYEXPR_ALIASES`, and no fewer than 16 for each of `MAX_GROUP_MEMBERS` members where the session's `multicast-declarations` policy is on; a declaration of a new id past them is refused and counted in `alias_refusals`, and a key named by it is dropped | every pool is finite at the open (decision Q3 of `docs/c-abi-engine-and-memory.md`); a limit of what the peer writes keeps its default, one peer's `MAX_PEER_KEYEXPR_ALIASES`, and has no lower preset (`docs/c-abi-no-heap-pools.md` section 9.1) | `a_members_keyexprs_are_counted_by_its_tag` (`crates/wz-session-core/src/multicast_member_scope.rs`), `a_members_keyexpr_binds_under_its_tag_and_one_past_its_bound_is_counted` (`crates/wz-session-core/src/pubsub.rs`) |
| pico | a serial locator's `exclusive` key, on a host tty | no such key: the tty is opened and set with no lock, so a second opener shares it (`vendor/zenoh-pico/src/link/transport/serial/tty_posix.c` @ `static z_result_t _z_posix_tty_open_impl(`) | the key is read as upstream reads it, `true` when the locator states none: an exclusive `flock` and `TIOCEXCL` on the tty, so a second opener of either kind is refused; `exclusive=false` takes a shared `flock` and `TIOCNXCL`, and sharers admit one another (`PosixSerialLine::claim` in `crates/wz-runtime-posix/src/serial.rs`) | a key a locator states is applied with its original's meaning and default (`io/zenoh-links/zenoh-link-serial/src/lib.rs` @ `const DEFAULT_EXCLUSIVE: bool = true;`); pico has no key, so a pico locator, which states none, takes upstream's default | `an_exclusive_line_refuses_a_second_opener_and_shared_lines_do_not` (`crates/wz-runtime-posix/src/serial.rs`) |
| pico | a serial locator's `tout` key: how long a dial waits after the peer's RESET before it writes INIT again | no such key: a fixed 250 ms (`vendor/zenoh-pico/src/link/transport/upper/serial_protocol.c` @ `#define SERIAL_CONNECT_THROTTLE_TIME_MS 250`) | the key is read as upstream reads it, in microseconds, 50 ms when the locator states none; the dial does not write INIT again before that much time has passed on the opener's clock, and does not wait in its poll (`SerialDriver::dial_step` in `crates/wz-runtime-coop/src/serial_link/links.rs`) | a key a locator states is applied with its original's meaning and default (`io/zenoh-links/zenoh-link-serial/src/lib.rs` @ `const DEFAULT_TIMEOUT: u64 = 50_000;`); pico has no key, so a pico locator, which states none, takes upstream's default | `a_reset_holds_the_next_init_back_for_the_locators_tout` (`crates/wz-runtime-coop/src/serial_link/links.rs`) |
| zenoh, zenoh-c, pico | a serial locator's `release_on_close` key, on a listener | pico has no such key and no serial listener that takes a second peer; upstream's listener opens its port for each peer when the key is `true` (`io/zenoh-links/zenoh-link-serial/src/unicast.rs` @ `if release_on_close {`) and, when it is `false`, never opens it: the listener's link is made with no port (`io/zenoh-links/zenoh-link-serial/src/unicast.rs` @ `UnsafeCell::new(None),`) and only that branch sets one, so every accept fails | `true` (the default): the line is opened by the accept that waits for a peer and let go when the link over it ends, so the next peer's accept opens it again; `false`: the line is opened once and kept between links, the next peer taken on it (`SerialListener` in `crates/wz-runtime-coop/src/serial_link/links.rs`) | a key is applied with the meaning its original states for it, here the close of upstream's link (`io/zenoh-links/zenoh-link-serial/src/unicast.rs` @ `if self.release_on_close {`); where the original cannot honour the meaning, wz honours it and does not copy the failure | `a_listener_that_releases_its_line_opens_it_for_each_link`, `a_listener_that_keeps_its_line_takes_the_next_peer_on_it` (`crates/wz-runtime-coop/src/serial_link/links.rs`) |
| pico | what a serial listen does when the peer's INIT arrives | the listen opens the device and returns before the handshake, so it answers nothing (`vendor/zenoh-pico/src/link/transport/upper/serial_protocol.c` @ `static z_result_t _z_serial_open_impl(_z_serial_socket_t *sock, const _z_endpoint_t *endpoint, bool connect) {`, which connects only when it dials) | the listener answers the INIT with INIT\|ACK and hands the link over then; the INIT is found behind bytes the line held before it, since a dialling peer writes it once (`SerialDriver::accept_step` in `crates/wz-runtime-coop/src/serial_link/links.rs`) | the serial handshake is the protocol's: a listener answers it, as upstream's does (`io/zenoh-links/zenoh-link-serial/src/unicast.rs` @ `while link.get_port_mut()?.accept().await.is_err() {`), so a pico or zenoh dial reaches a wz listener (main session, 2026-11-25) | `a_listener_that_releases_its_line_opens_it_for_each_link` (`crates/wz-runtime-coop/src/serial_link/links.rs`) |
| zenoh, zenoh-c | a Ping frame a peer sends on a `ws/` link | the link ends (`io/zenoh-links/zenoh-link-ws/src/unicast.rs` @ `Message::Ping(_) => bail!(`) | answered with a Pong, and the link goes on (`WsFraming` in `crates/wz-runtime-coop/src/ws_link.rs`) | RFC 6455 section 5.5.2: an endpoint that receives a Ping sends a Pong; a link that ends on a frame the protocol tells it to answer is a defect of the original, not a contract | `a_fragmented_message_is_one_batch_and_a_ping_is_answered` (`crates/wz-runtime-coop/src/ws_link/tests.rs`) |
| pico | what a `ws/` link carries on a host | plain TCP: no opening handshake and no framing (`vendor/zenoh-pico/src/link/transport/upper/ws_stream.c` @ `return _z_tcp_open(&sock->_sock, sock->_rep, tout);`) | the RFC 6455 opening handshake, then each batch one BINARY message, as zenoh's link writes it (`crates/wz-runtime-coop/src/ws_link.rs`, `crates/wz-runtime-coop/src/ws_link/links.rs`) | a `ws/` link speaks WebSocket, so it reaches zenoh's and a browser's; pico's host form reaches only another pico | `a_dial_and_a_listener_upgrade_a_loopback_connection` (`crates/wz-runtime-posix/src/ws.rs`) |
| zenoh, zenoh-c | how long a `ws/` listener waits for an opening request | no limit: the accept waits for it (`io/zenoh-links/zenoh-link-ws/src/unicast.rs` @ `let stream = match accept_async(MaybeTlsStream::Plain(stream)).await {`) | 10 s, zenoh-pico's connect timeout; a connection whose request has not ended by then is closed unanswered, on both profiles (`OPEN_WAIT_US` in `crates/wz-runtime-coop/src/ws_link/handshake.rs`) | a peer that connects and says nothing holds no buffer of a link for good | `a_listener_lets_go_of_a_bad_or_silent_connection` (`crates/wz-runtime-coop/src/ws_link/links/tests.rs`), `a_handshake_not_done_in_time_is_let_go_with_its_row_and_buffers` (`crates/wz-runtime-coop/src/ws_link/slot/tests.rs`) |
| zenoh, zenoh-c | how many opening requests a `ws/` listener answers at once | one: the accept waits for each in turn, and the next connection waits queued on the port (`io/zenoh-links/zenoh-link-ws/src/unicast.rs` @ `let stream = match accept_async(MaybeTlsStream::Plain(stream)).await {`) | as many as the session's `accept_pending`, each in a row the listener reserves when it opens; while every row holds one the port is not asked for another, so the next connection waits queued on it as upstream's does (`WsListener` in `crates/wz-runtime-coop/src/ws_link/links.rs`); on the slot profile as many as the rows of the acceptor's table, a constant of the image, held the same way (`WsAcceptor` in `crates/wz-runtime-coop/src/ws_link/slot.rs`) | an opening handshake is an inbound link under way, which upstream bounds by `accept_pending` (`commons/zenoh-config/src/lib.rs` @ `/// Number of links that may stay pending during accept phase (default: 100).`) | `a_listener_leaves_a_connection_queued_while_its_table_is_full` (`crates/wz-runtime-coop/src/ws_link/links/tests.rs`), `a_full_handshake_table_leaves_the_next_connection_queued_on_the_port` (`crates/wz-runtime-coop/src/ws_link/slot/tests.rs`, `crates/wz-session-lwip/tests/session_ws_slot.rs`) |
| zenoh, zenoh-c | the mode a unixpipe link's FIFOs are made with when its locator states no `file_mask` | `0o777`, so any account of the host can open the FIFOs of another's link and write frames into its session (`io/zenoh-links/zenoh-link-unixpipe/src/unix/mod.rs` @ `pub const FILE_ACCESS_MASK_DEFAULT: u32 = 0o777;`) | `0o600`, owner only, on both engines (`DEFAULT_FILE_MASK` in `crates/wz-runtime-tokio/src/unixpipe_pipeline.rs`, `UNIXPIPE_DEFAULT_FILE_MASK` in `crates/wz-runtime-coop/src/unixpipe_link.rs`); a locator that states `file_mask` gets that mode, so upstream's is `file_mask=511` | a link is open by default only to the account that made it, and a wider reach is one its locator states | `a_link_makes_its_fifos_owner_only_unless_its_locator_states_a_mode` (`crates/wz-runtime-coop/src/unixpipe_link.rs`) |
| zenoh, zenoh-c | how long a unixpipe listener waits for the dialer of an invitation to confirm it | without end: the listener answers one invitation at a time and reads the next only once the dialer has confirmed the last (`io/zenoh-links/zenoh-link-unixpipe/src/unix/unicast.rs` @ `Invitation::expect(suffix, &mut dedicated_uplink).await?;`), so a dialer that invites and stops holds every later dial off | 10 s: the listener answers one invitation at a time, as upstream's, and lets go of one not confirmed by then, its pair with it, and reads the next, on both engines (`HANDSHAKE_TIMEOUT` in `crates/wz-runtime-tokio/src/unixpipe_pipeline.rs`, `HANDSHAKE_TIMEOUT_US` in `crates/wz-runtime-coop/src/unixpipe_link.rs`) | a peer that stops halfway through opening a link holds a listener no longer than the accept timeout upstream gives a link of every other kind (`commons/zenoh-config/src/defaults.rs` @ `accept_timeout: 10_000,`) | `a_listener_passes_over_junk_and_drops_an_unconfirmed_invitation` (`crates/wz-runtime-coop/src/unixpipe_link.rs`) |
| zenoh, zenoh-c | how a unixpipe link opens the FIFO of its pair it reads, on Linux | read and write (`io/zenoh-links/zenoh-link-unixpipe/src/unix/unicast.rs` @ `fn open_unique_pipe_for_read(path: &str) -> ZResult<File> {`), so the end is a writer of its own FIFO and never reads the end of the stream: a peer that is gone is found only by the lease | read only, on both engines (`open_read_end` in `crates/wz-runtime-tokio/src/unixpipe_pipeline.rs`, `PosixFifoOpen::reader` in `crates/wz-runtime-posix/src/unixpipe.rs`), so the end reads the end of the stream once its peer's writer has closed, and the link ends then; the tokio engine opens it as upstream does on another Unix | a link ends when its peer's end is gone, as a stream link ends when its peer closes | `a_read_end_reads_its_peer_and_the_end_of_the_stream` (`crates/wz-runtime-posix/src/unixpipe.rs`) |
| zenoh, zenoh-c | a group endpoint's metadata (`?prio=`, `?rel=`, any other key) | read by no part of the multicast open: the transport carries the span into the endpoint it rebuilds and reads none of it (`io/zenoh-transport/src/multicast/manager.rs` @ `pub async fn open_transport_multicast(`), and the group link answers best effort whatever `rel` says (`io/zenoh-links/zenoh-link-udp/src/multicast.rs` @ `fn is_reliable(&self) -> bool {`), so `?rel=1` or `?prio=1-3` on a group is accepted and not kept | refused unless it states only `rel=0`, by the one reader of a group endpoint (`parse_group_locator` in `crates/wz-session-core/src/group_locator.rs`) | an endpoint that asks for what a group's link does not do is not joined as if it had not asked | `metadata_a_group_does_not_keep_is_refused` (`crates/wz-session-core/src/group_locator.rs`) |
| zenoh, zenoh-c | how long a group endpoint may be | no cap: an endpoint is a string the allocator grows (`commons/zenoh-protocol/src/core/endpoint.rs` @ `pub(super) inner: String,`) | refused past `MAX_GROUP_ENDPOINT_LEN` (96 bytes by default, a limit of the configuration) by the one reader of a group endpoint, on every engine, the tokio one included (`parse_group_locator` in `crates/wz-session-core/src/group_locator.rs`), which reads the endpoint into fields of fixed size | every row a session holds is finite and its size is stated by the configuration, which can raise it | `an_endpoint_past_the_bound_is_refused_by_it` (`crates/wz-session-core/src/group_locator.rs`), `a_udp_group_is_read_as_every_engine_reads_it` (`crates/wz-capi-core/src/drive.rs`) |
| pico | how long a `reth/` endpoint may be | no cap: the endpoint is read into strings and a map of its config the allocator grows (`vendor/zenoh-pico/src/link/endpoint.c` @ `z_result_t _z_endpoint_from_string(_z_endpoint_t *ep, const _z_string_t *str) {`, `vendor/zenoh-pico/src/transport/raweth/link.c` @ `z_result_t _z_raweth_config_from_strn(_z_str_intmap_t *strint, const char *s, size_t n) {`) | refused past `MAX_RAWETH_ENDPOINT_LEN` (160 bytes by default, a limit of the configuration) by the one reader of a group endpoint on both engines (`parse_reth_locator` in `crates/wz-session-core/src/raweth_link.rs`), which holds the interface, the mapping and the whitelist in rows sized from that bound: no value that fits the endpoint is cut, and none is held on the heap | every row a session holds is finite and its size is stated by the configuration, which can raise it | `an_endpoint_past_the_bound_is_refused_by_it`, `the_longest_rows_the_bound_lets_in_fit` (`crates/wz-session-core/src/raweth_link.rs`), `a_reth_endpoint_is_a_raw_ethernet_group_read_to_its_own_bound` (`crates/wz-session-core/src/group_locator.rs`) |
| pico | a `reth/` endpoint's metadata (`?rel=`, `?prio=`, any other key) | read by no part of the raweth open, which reads only the four keys of its config (`vendor/zenoh-pico/src/transport/raweth/link.c` @ `#define RAWETH_CONFIG_MAPPING_BUILD`) | the rule of a UDP group's: only `rel=0`, the best effort a group carries, is kept, and any other value or key refuses the endpoint before the group is joined (`kept_metadata` in `crates/wz-session-core/src/group_locator.rs`) | an endpoint that asks for what a group does not do is never joined as if it had not asked | `a_reth_endpoint_is_a_raw_ethernet_group_read_to_its_own_bound` (`crates/wz-session-core/src/group_locator.rs`) |
| pico | an Init, a JOIN or a Hello whose two role bits are `0b11`, which name no role | read: the bits become a value none of the three roles has (`vendor/zenoh-pico/src/protocol/codec/transport.c` @ `return 1 << (b & 0x03);`), and the message is taken | refused by every participant, in every preset, as zenoh's decoders refuse it (`commons/zenoh-codec/src/transport/init.rs` @ `_ => return Err(DidntRead),`, `commons/zenoh-codec/src/transport/join.rs` @ `_ => return Err(DidntRead),` and `commons/zenoh-codec/src/scouting/hello.rs` @ `_ => return Err(DidntRead),`): an Init ends the attempt, and a scout takes no such Hello; an observer reads each (`WhatAmI::from_wire` in `crates/wz-codecs/src/whatami.rs`, `refuse_undefined_role` in `crates/wz-session-core/src/inbound.rs`) | every node a session or a scout names has a role the protocol defines, and no default is read into bits that state none | `an_init_of_no_role_is_refused_by_a_participant_and_read_by_an_observer` (`crates/wz-session-core/src/inbound.rs`), `a_hello_of_no_role_is_refused_by_a_participant_and_read_by_an_observer` (`crates/wz-session-core/src/scouting_message.rs`), `a_hello_of_no_role_is_not_a_scouted_hello` (`crates/wz-session-core/src/scouting_host/tests.rs`), `a_message_of_no_role_is_read_by_pico_and_refused_by_wz` (`crates/wz-integration-tests/tests/it/files/pico_transport_decode_differential.rs`) |
| pico | a stream link's send whose stream takes only part of a frame | the send writes under the transport's transmit lock, which a blocking send waits for (`vendor/zenoh-pico/src/transport/common/tx.c` @ `ret = _z_transport_tx_mutex_lock(ztc, cong_ctrl == Z_CONGESTION_CONTROL_BLOCK);`), and writes the batch in the call that made it (`vendor/zenoh-pico/src/transport/common/tx.c` @ `_Z_RETURN_IF_ERR(_z_link_send_wbuf(ztc->_link, &ztc->_wbuf, NULL));`), where a stream's write that took less than the whole is a failure (`vendor/zenoh-pico/src/link/link.c` @ `if (link_is_streamed && wb != n) {`) | the core's default writes the frame whole in the call that sends it, waiting for the stream's room within `wait_before_close`; a frame the stream took a part of by then was sent, its rest standing first in the ring for the link's next send, its KeepAlive or its close to write on, and one it took no byte of is let go; the link is kept either way, as its lease alone judges its time (`crates/wz-runtime-coop/src/stream_link/in_call.rs`). In a build with `reader-never-waits` the stream takes what it can now, the rest is owed in the frame's slot and written by a later step, and a question of room answers from the slots left (`crates/wz-runtime-coop/src/stream_link/rest.rs`) | the default is the original's write with a bound on it. A build that asks for it has no send wait inside a write while it holds the session or a face (main session, 2026-12-04): one slow stream would hold every link of a one-thread engine. Its tests run in a build that keeps the rest | `a_send_to_a_stream_with_no_room_is_owed_and_written_by_the_next_step`, `a_frame_taken_half_is_finished_by_the_next_step_before_any_new_frame`, `a_slow_stream_keeps_its_slot_and_the_other_links_go_on`, `a_question_of_room_never_waits_for_the_stream` (`crates/wz-runtime-coop/src/stream_link.rs`) |
| pico, peer | a batch the stream to a peer takes only in part, or refuses (`EAGAIN`) | the sockets to peers are non-blocking (`vendor/zenoh-pico/src/transport/manager.c` @ `_z_socket_set_blocking(_z_link_get_socket(zl), false)`, `vendor/zenoh-pico/src/transport/unicast/accept.c` @ `if (_z_socket_set_blocking(&con_socket, false) != _Z_RES_OK) {`), the link write turns a write the stream took in part or refused into a failure (`vendor/zenoh-pico/src/link/link.c` @ `if (link_is_streamed && wb != n) {`), and the send to the peers drops that failure, a batch's (`vendor/zenoh-pico/src/transport/common/tx.c` @ `static z_result_t _z_transport_tx_flush_buffer(`) and a fragment's (`vendor/zenoh-pico/src/transport/common/tx.c` @ `static z_result_t _z_transport_tx_send_fragment_inner(`) alike: the rest of the batch is never written and the next batch follows the torn one on the stream, the put is answered as sent, a blocking put waits for nothing, and the peer reads a length from the middle of a batch and ends the session; a batch refused whole is lost with no word | the rest of a frame the stream took in part is written before any other frame, so the peer reads every batch whole: by the core's default in the call that sends the frame, which waits for the room within `wait_before_close` and leaves what is left then to the link's next write, and in a build with `reader-never-waits` by a later step, the rest owed in the frame's slot, where a blocking put that finds the link's room held by that rest waits for the room. A droppable put is written whole behind it or dropped whole once its own wait is spent (`StreamFlow::hand_over` and `StreamFlow::write_owed` in `crates/wz-runtime-coop/src/stream_link.rs`, `Session::passes_until_room` in `crates/wz-capi-coop/src/engine/room_wait.rs`); reading from a peer that wrote a batch in part, it ends that peer's link alone and tells its departure with a cause, the other links of the session going on | a stream link carries every batch whole behind its length and a put answered as sent is sent; the original's loss of the batch's bounds is a defect, recorded and not followed | `a_frame_the_stream_takes_in_part_is_finished_before_the_next_and_heard_whole`, `a_chain_whose_fragment_the_stream_takes_in_part_is_rejoined_whole`, `a_windows_batch_the_stream_takes_in_part_is_finished_before_the_next_batch`, `a_keep_alive_the_stream_takes_in_part_is_finished_before_the_put_behind_it`, `a_close_finishes_the_frame_the_stream_took_in_part`, with `listen` `a_cut_stream_to_one_peer_tears_no_frame_on_it_and_holds_no_put_from_the_other`, and of the reading side, with `listen` and `connectivity`, `a_batch_a_peer_wrote_in_part_ends_that_peers_link_alone` and `a_stream_that_ends_inside_a_batch_hands_none_of_it_on` (`crates/wz-capi-coop/src/tests/short_writes.rs`) |
| pico, client | what a failed `zp_batch_flush` or `zp_batch_stop` leaves of its batch | the count of the batch is cleared only behind a write that did not fail (`vendor/zenoh-pico/src/transport/common/tx.c` @ `ztc->_batch_count = 0;`), so a failed flush, whose window stays open, leaves the batch in its buffer: later puts go in behind it and the next flush writes it all again from its start, even behind a part the stream took. A failed stop has closed the window before it writes (`vendor/zenoh-pico/src/transport/transport.c` @ `ztc->_batch_state = _Z_BATCHING_IDLE;`), so the next message clears the buffer and the batch is lost with no word, while a flush made before one sends it again (`vendor/zenoh-pico/src/transport/common/tx.c` @ `if (ztc->_batch_count > 0) {`). Each answers the failure, whichever becomes of the batch | the answer tells what became of it: what the link still holds as the wait of a message that may not be dropped ends is answered `Z_OK`, leaves once the peer reads again and is counted lost if the link or the session ends first; not 0 is of a batch given up, which never leaves and is counted lost once (`Session::batch_step` in `crates/wz-capi-coop/src/engine.rs`) | a program told that its batch failed sends it again, and its peer would hear it twice | `a_clients_flush_whose_peer_reads_nothing_answers_sent_what_leaves_later`, `a_flush_after_a_refused_droppable_put_waits_as_the_window_it_left_would`, with `listen` and `send-wait` `a_late_window_that_never_leaves_is_counted_lost_once` (`crates/wz-capi-coop/src/tests/short_writes.rs`) |
| pico | a send that finds a link with no room, on a session with more than one link | a blocking send waits for the transport's transmit lock (`vendor/zenoh-pico/src/transport/common/tx.c` @ `ret = _z_transport_tx_mutex_lock(ztc, cong_ctrl == Z_CONGESTION_CONTROL_BLOCK);`) and, holding it, writes the batch to each peer's socket in turn in the call that made it (`vendor/zenoh-pico/src/transport/common/tx.c` @ `static z_result_t _z_transport_tx_flush_buffer(_z_transport_common_t *ztc, _z_transport_peer_unicast_slist_t *peers) {`), so one peer whose socket is full holds the send to every other | the core's default waits as the original does, under the session's send lock and one link after another, each wait within `wait_before_close` and none with the session's lock held, so each link's read goes on (`docs/design/reader-stops-for-room.md`, section 7). In a build with `reader-never-waits`, a send asks each link once for room without waiting (`PushDeadline::probe` in `crates/wz-session-core/src/tx_deadline.rs`), and one that found none waits for that link with nothing of the session held and sends again with its wait spent (`crates/wz-capi-coop/src/engine.rs`) | a build that asks for it has no send wait for one link while it holds the session or another link: one slow peer would hold every link of the session. The core's default is the original's behaviour with a bound on the wait (coordinator, 2026-12-14) | `a_probes_blocking_chain_waits_as_a_blocking_message_past_its_first_fragment`, `a_spent_deadline_asks_without_a_wait_and_is_no_probe` (`crates/wz-session-core/src/tx_deadline.rs`), `a_probe_behind_a_holder_is_not_taken_and_asks_the_link_nothing` (`crates/wz-session-core/src/session_actions/bundle_tests.rs`), `a_blocking_publish_waits_for_a_slot_a_slow_link_holds_and_a_droppable_one_does_not` (`crates/wz-capi-coop/src/tests/tx_pool.rs`) |
| zenoh, zenoh-c, pico | what a group link reads when another group of the host is joined on its port | every datagram its socket is handed: the receiver binds its family's wildcard on the group's port (`io/zenoh-links/zenoh-link-udp/src/multicast.rs` @ `let bind_mcast_addr = match mcast_addr.ip() {`; `vendor/zenoh-pico/src/link/transport/udp/udp_multicast_posix.c` @ `inet_pton(address.sin_family, "0.0.0.0", &address.sin_addr);`) and its read passes over only its own datagrams (`io/zenoh-links/zenoh-link-udp/src/multicast.rs` @ `if self.unicast_addr == addr {`; `vendor/zenoh-pico/src/link/transport/udp/udp_multicast_posix.c` @ `rb = recvfrom(sock._fd, ptr, len, 0, (struct sockaddr *)&raddr, &replen);`), so on a host that hands a wildcard socket every group joined on the port (Linux by default) a link reads another group's members as its own | each group link reads every datagram with the address it was sent to and keeps those sent to its group or a `#join=` group alone, on its interface where it names one; any other is dropped and counted by the link (`Destinations::keeps` in `crates/wz-dgram-dest/src/lib.rs`, read by both engines' group links); on Linux and Android the link has a socket for each of its groups, bound to that group, and asks the kernel for its own groups' datagrams alone (`IP_MULTICAST_ALL` 0), so a unicast listener on the port keeps its own. So a session joins two groups on one port on both engines; where the links tell the two apart by nothing (a host that neither hands each socket its own groups nor tells destinations, a program's transport that states none, or one group with no two interfaces named) the open refuses them before either is joined | a group link carries its own group's traffic, whichever other group the host joined on the same port; a link handed another group's members is a defect of the original, fixed here and not followed (owner, 2026-12-01) | `a_link_keeps_its_own_groups_datagrams_alone` (`crates/wz-dgram-dest/src/lib.rs`); `two_group_links_on_one_port_read_their_own_groups_alone`, `a_link_drops_the_datagrams_of_a_group_its_socket_also_joined` with its CONTROL `a_link_unjudged_reads_a_group_its_socket_also_joined` (`crates/wz-runtime-posix/src/multicast.rs`, and the same pair in `crates/wz-runtime-tokio/src/lib.rs`); `a_session_in_two_groups_on_one_port_reads_each_groups_datagrams_alone` (`crates/wz-capi-coop/src/tests/host_group.rs`); `two_groups_on_one_port_are_refused_only_where_the_links_cannot_tell_them_apart`, `two_groups_on_one_port_over_the_programs_transport_are_refused` (`crates/wz-capi-core/src/drive.rs`) |
| pico, a peer | whether the interest of a publisher's or a querier's write filter is retracted when the entity is undeclared | not by a peer: `_z_remove_interest` writes the `Interest(Final)` for a client or a group alone (`vendor/zenoh-pico/src/net/primitives.c` @ `// Build the declare message to send on the wire (only needed in client mode or multicast transport)`), so a router a peer asked keeps the interest until the session closes | retracted with `Interest(Final)` in every mode, one retraction for each Interest asked (`undeclare_write_filter` in `crates/wz-session-core/src/session_tables.rs`) | an interest goes when the entity that asked it goes, as zenoh's session retracts it in every mode (`src/api/session.rs` @ `mode: InterestMode::Final,`) | `wz_router_hears_a_pico_peer_the_same_on_wz_and_on_the_real_pico` (`crates/wz-integration-tests/tests/it/files/pico_keyexpr_declaration_twice_and_diff.rs`), which counts the retractions on both arms |
| pico | which declarations open a publisher's or a querier's write filter | the declarations the session already holds are replayed to a new filter whatever their kind (`vendor/zenoh-pico/src/session/interest.c` @ `void _z_interest_replay_declare(_z_session_t *zn, _z_session_interest_t *interest) {`), and the filter takes a subscriber's and a queryable's in one arm (`vendor/zenoh-pico/src/net/filtering.c` @ `case _Z_INTEREST_MSG_TYPE_DECL_QUERYABLE: {`), though it is made for one kind (`vendor/zenoh-pico/src/net/filtering.c` @ `"write filter must target exactly one entity type");`): a peer's querier is opened by a subscriber whose key meets its own, and a client's by one on its key exactly, a client's interest being aggregate (`vendor/zenoh-pico/src/session/interest.c` @ `? _z_keyexpr_equals(&interest->_key, &res->_key)`) | a filter is opened by the kind it counts alone: a publisher's by subscribers, a querier's by queryables (`write_filter_row_open` in `crates/wz-session-core/src/session_tables.rs`) | a filter answers whether what its entity sends reaches anything, as zenoh's matching status counts queryables for a querier (`src/api/querier.rs` @ `MatchingStatusType::Queryables(self.target == QueryTarget::AllComplete),`) | `wz_router_hears_a_pico_peer_the_same_on_wz_and_on_the_real_pico` (`crates/wz-integration-tests/tests/it/files/pico_keyexpr_declaration_twice_and_diff.rs`), which pins the Query pico sends and wz does not to a router that ended its answer |
| pico, where the build states `aggregate-filter-match` at `intersects` | which declarations open a write filter that asked its peers for an aggregated answer, as a client's does | a declaration on the filter's own key alone (`vendor/zenoh-pico/src/session/interest.c` @ `? _z_keyexpr_equals(&_Z_RC_IN_VAL(intr)->_key, key)`), which is `equals`, the value a session of the pico ABI opens at; zenoh asks its peers for no aggregated answer of a publisher (`zenoh/src/api/session.rs` @ `options: InterestOptions::KEYEXPRS + InterestOptions::SUBSCRIBERS,`), and its presets open at `intersects` | `intersects` counts a declaration whose key meets the filter's, as every filter that asked for no aggregated answer is read; `equals` counts one on the filter's key alone of a peer that ended its answer to the filter's own Interest, and of any other counts as `intersects` does (the next row; `Peers::aggregating` in `crates/wz-capi-coop/src/engine/registry.rs`) | `intersects` opens a filter whose peer answers under a wider key than the filter's, which `equals` leaves shut. Its cost: a declaration a router sends a client for another of its interests, on a key that meets the filter's, opens the filter though nothing on the filter's key answered, and the answer cannot be told from it, as a router's later declaration carries no interest id (`zenoh/src/net/routing/hat/broker/pubsub.rs` @ `if !i.options.aggregate() {`); a build that will not pay it keeps `equals` | `an_aggregated_filter_is_opened_by_a_declaration_on_its_own_key_alone_under_equals` (`crates/wz-capi-coop/src/tests/plain_put.rs`), `a_filter_that_asked_for_an_aggregated_answer_reads_the_peers_answer_for_one` (`crates/wz-session-core/src/session_tables/tests.rs`) |
| pico, at `aggregate-filter-match` `equals`, the value its sessions open at | which declarations of a peer that answers no Interest open a write filter that asked for an aggregated answer, as a client's publisher dialling a pico peer asks | every declaration is compared by equality with the filter's key, whoever sent it (`vendor/zenoh-pico/src/session/interest.c` @ `? _z_keyexpr_equals(&_Z_RC_IN_VAL(intr)->_key, key)`), and one a peer pushes under the initial interest is not told from an answer (`vendor/zenoh-pico/src/session/interest.c` @ `ignore 0 id, since it is the one initially used`). A pico peer answers no Interest and pushes its subscriber as it holds it, so a client's publisher on a key a wider subscriber of that peer matches stays shut, and each write is answered `Z_OK` and sent nowhere. Measured on Windows between zenoh-pico's own client and peer (the stability gate's upstream control, `--dialer-modes client`): the declared publisher's samples never arrived, `z_put`'s did | an answer and a push are told apart by the filter: once a peer ended its answer to the filter's own Interest, its declarations are compared by equality for that filter; until then, and for ever where it answers none, what it declared was aggregated for no filter or for another, and counts where its key meets the filter's (`PeerDeclarations::declares_asked` in `crates/wz-session-core/src/session_tables.rs`). A put a filter holds back is counted, with a note at the first and at each doubling (`count_held_back` in `crates/wz-capi-coop/src/engine.rs`) | a write is not dropped in silence while a subscriber that matches it is declared; the difference is pico's, recorded and not followed | `the_end_of_one_filters_answer_leaves_the_others_open` and `a_peer_that_answers_no_interest_opens_an_aggregated_filter_by_a_wider_key_under_equals` and `a_put_its_write_filter_holds_back_is_counted` (`crates/wz-capi-coop/src/tests/plain_put.rs`), `a_clients_publisher_reaches_the_peer_it_dials` (`crates/wz-capi-pico/tests/client_publisher_reaches_a_peer.rs`) |
| zenoh, zenoh-c, pico | what stops while a link the session's reader answers a query on has no room for the answer | the reader: zenoh's read of a link hands each message to the session in its own call (`io/zenoh-transport/src/unicast/universal/rx.rs` @ `callback.handle_message(msg)`), whose reply, a blocking message, waits in the link's pipeline for room up to `wait_before_close` (`io/zenoh-transport/src/common/pipeline.rs` @ `(self.status.waits.wait_before_close, None)`); zenoh-pico's read hands the query to its queryables in its own call (`vendor/zenoh-pico/src/session/rx.c` @ `return _z_trigger_queryables(transport, &req->_body._query,`) and the reply waits for the transmit lock (`vendor/zenoh-pico/src/transport/common/tx.c` @ `ret = _z_transport_tx_mutex_lock(ztc, cong_ctrl == Z_CONGESTION_CONTROL_BLOCK);`), the read of every link of the session waiting with it | the read of that one link: it stops before the record after the one that left it owing, goes on from there once what it owes left, and the link is waited on for room alone meanwhile; the reader is never blocked and reads the session's other links. A reply a callback makes there is held whole in a fixed store (the bytes of one reply of `MAX_REPLY_PAYLOAD_BYTES` shared by at most eight replies, no heap), the query's Final after it; a stop past the blocking wait (`wait_before_close`, never past the lease) is settled by the session's expiry policy, the Final waiting on after it for as long as the link lives, behind an error where the answer was cut (`DirectSink::owes_room` and `CoopEngine::send_answers_owed` in `crates/wz-capi-coop/src/engine/direct.rs`, `OwedAnswers` in `crates/wz-capi-coop/src/engine/owed.rs`) | the stopping unit is the link, not the thread: an answer the session owes is never dropped or refused in silence, and one peer that reads slowly holds no other peer's read | `a_frame_of_queries_read_while_the_link_has_no_room_is_answered_whole`, `a_reply_past_the_replies_held_for_a_link_with_no_room_is_refused_and_counted`, `what_a_link_owes_past_its_wait_for_room_is_settled_by_the_expiry_policy` (`crates/wz-capi-coop/src/tests/queryable.rs`) |
| pico | what answers a query the session has no room to hold | nothing: a query it cannot build is refused before any queryable is asked, and no Final is sent (`vendor/zenoh-pico/src/session/queryable.c` @ `z_result_t ret = _Z_RC_IS_NULL(&query) ? _Z_ERR_SYSTEM_OUT_OF_MEMORY : _Z_RES_OK;`), so its requester waits out its own timeout | an Err that says why (`query past the limits`), where a queryable of the session's would have been asked, and then its Final: no callback runs for it, it is counted as refused and told in the log with the limit it was past (`ReplyParts::refusal` in `crates/wz-session-core/src/reply_stage.rs`, `Session::hand_query` in `crates/wz-capi-coop/src/engine/queries.rs`). A session of a host keeps up to 1,024 queries unanswered, one of a target with no host 8 (`MAX_PENDING_FINALS`). Where the link has no room, both wait in its face's place (no heap), the read of that link stopping behind them | a query the session took is ended by its Final whatever its answer was, as zenoh ends each query it took (`zenoh/src/api/queryable.rs` @ `self.primitives.send_response_final(&mut ResponseFinal {`); a Final alone would tell the asker that nothing answers its key, which is not so | `a_query_past_the_rows_ends_with_a_final_without_a_callback`, `twelve_queries_kept_past_their_callbacks_are_each_answered` (`crates/wz-capi-coop/src/tests/queryable.rs`) |
| pico | a reliable BLOCK sample of a declared publisher to a subscriber whose session does not answer the publisher's Interest | dropped: the publisher's write waits on its write filter, which only an answered Interest opens (`vendor/zenoh-pico/src/api/api.c` @ `// Check if write filter is active before writing`), and the upstream control run of the defect lost it | sent: the sample reaches every subscriber known when it was put before the next settle, whether or not its session answered the Interest | wz's API promise is `PicoApiService` and DELIVERED (`docs/formal/WzApiService.tla`, `DeliveredBySettle`); a run of zenoh-pico is read against `PicoApiService` alone and a run of wz against `docs/formal/WzApi.tla`, and section 8 of `docs/formal/README.md` records the same fact (coordinator, 2026-12-08) | `docs/formal/api-trace/traces/refuse_settle_with_sample_owed.jsonl`, refused at its settle, and `accept_delivered_by_settle.jsonl` (`scripts/lib/api_trace_check.py --selftest`) |
| zenoh, zenoh-c | what the id a node numbers its next entity by is once every `u32` has been handed out | the counter wraps: it starts at 1, 0 being the routing core's (`zenoh/src/net/runtime/mod.rs` @ `next_id: AtomicU32::new(1), // 0 is reserved for routing core`), and each id is a `fetch_add` of it (`zenoh/src/net/runtime/mod.rs` @ `self.next_id.fetch_add(1, Ordering::SeqCst)`), so past `u32::MAX` it hands out 0 and then the ids a live declaration may still hold | refused: the node's one count stands one past `u32::MAX` and every declaration after the last id is refused with no id taken, a session's subscriber and queryable tables numbering from that count or from one of their own refused alike (`NodeIds` and `OwnEntityIds` in `crates/wz-session-core/src/entity_ids.rs`, `next_u32_id` in `crates/wz-session-core/src/wire_id.rs`) | a declaration is retracted by its id, so an id handed out twice would retract a live entity; refusing the declaration that would take one is what keeps every id held by one entity (main session, 2026-12-08) | `a_node_hands_out_its_last_id_and_then_nothing`, `an_own_count_hands_out_from_one_to_its_last_id_and_then_nothing` (`crates/wz-session-core/src/entity_ids.rs`), `the_node_hands_out_its_last_entity_id_and_then_refuses` (`crates/wz-capi-core/src/drive/router_node/engine.rs`) |
| zenoh, zenoh-c | how long a session's close waits for its links to write what they hold | each transport's close waits for the one before it (`io/zenoh-transport/src/unicast/manager.rs` @ `let _ = tu.close(close::reason::GENERIC).await;`), and each of a transport's links for the one before (`io/zenoh-transport/src/unicast/universal/transport.rs` @ `let _ = l.close().await;`), so the waits of the links add up | every established peer is told first, its Close behind what its link holds, and the links then write side by side, the close waiting for its slowest link alone (`LinkSupervisor::end_faces` in `crates/wz-runtime-coop/src/faces.rs`) | a close is bounded by one link's wait, whatever the number of links it ends (main session, 2026-12-08) | `an_end_drains_its_links_side_by_side_and_waits_for_the_slowest_alone` (`crates/wz-runtime-coop/src/faces.rs`) |
| zenoh, zenoh-c | how long a link's close waits for a peer that reads slowly | each batch of the drain is written within the keep-alive interval, the session's lease over its keep-alives (`io/zenoh-transport/src/unicast/universal/link.rs` @ `keep_alive_tracker.timeout(),`, `io/zenoh-transport/src/unicast/universal/transport.rs` @ `let keep_alive = self.manager.config.unicast.lease`), so a batch the peer takes too slowly to finish within it ends the drain | ten seconds from the close's first turn, `LINK_CLOSE_LINGER_US`, whatever the stream takes, and sooner at the peer's end or once it said and took nothing for the lease it advertised (`StreamFlow::close_turn` in `crates/wz-runtime-coop/src/stream_link.rs`); a link that ends on the thread that reads the session's others is given the keep-alive interval again at each take, within that time (`StreamFlow::close`) | a peer that stopped for less than the lease it said is alive, and an interval that ends sooner loses what its puts were accepted for; the one bound keeps a peer that takes a few bytes at a time from holding the close (main session, 2026-12-29) | `a_close_whose_stream_keeps_taking_is_given_its_wait_again_at_each_take`, `an_ended_link_whose_stream_takes_nothing_ends_after_its_close_wait` (`crates/wz-runtime-coop/src/stream_link.rs`) |
| zenoh, zenoh-c | what a `quic/` link's close does to its connection | closes it at once (`io/zenoh-link-commons/src/quic/unicast.rs` @ `self.conn.close(quinn::VarInt::from_u32(0), &[0]);`), which drops whatever the peer has not acknowledged | ends the sending half alone, as every stream link's close does: each stream this end writes is finished, so the peer reads every byte written before it and then the stream's end, and the link is let go of, which closes the connection, once the peer has acknowledged every byte or the close's wait ran out (`StreamSocket::shutdown` and `StreamSocket::delivered` for `QuicConnection` in `crates/wz-link-quic/src/wire.rs`, `StreamFlow::close_turn` in `crates/wz-runtime-coop/src/stream_link.rs`) | a link's close ends its sending half and no more (`StreamSocket::shutdown` in `crates/wz-runtime-coop/src/stream_link.rs`), so what it wrote before its Close reaches the peer on every kind of stream (main session, 2026-12-08) | `a_shutdown_is_read_after_every_byte_written_before_it`, `an_end_let_go_once_delivered_is_read_whole_then_closed_at_once` (`crates/wz-link-quic/src/wire/tests.rs`), `a_close_written_whole_owes_until_its_peer_has_every_byte` (`crates/wz-runtime-coop/src/stream_link.rs`) |
| zenoh, zenoh-c, pico | a locator longer than `MAX_LOCATOR_LEN` (270 bytes by default), stated by a program or advertised by a peer | taken at any length: an endpoint is an owned string (`commons/zenoh-protocol/src/core/endpoint.rs` @ `pub(super) inner: String,`), and pico copies its address onto the heap (`vendor/zenoh-pico/src/link/endpoint.c` @ `return _z_string_copy_substring(address, str, start_offset, addr_len);`) | refused where a program states it, by a refusal that says to raise `CONFIG_WZ_LIMIT_MAX_LOCATOR_LEN` (`AnyLocatorError::TooLong` of `parse_any_locator` in `crates/wz-session-core/src/locator.rs`, `Refusal::TextTooLong` in `crates/wz-session-core/src/transport_refusal.rs`); one a peer advertises past it is skipped and counted | a link's snapshot holds its two ends in place, so the bound sizes it; the default holds the longest host name RFC 1035 allows after the longest scheme, port and metadata, and a deployment that needs a longer one raises the limit (main session, 2026-12-10) | `parse_any_refuses_a_locator_past_max_locator_len` (`crates/wz-session-core/src/locator.rs`), `a_snapshot_holds_its_fields_in_place_and_nothing_besides` (`crates/wz-session-core/src/face.rs`) |
| zenoh, zenoh-c | a TLS or QUIC peer whose certificate's common name is longer than `LINK_COMMON_NAME_BYTES` (256 bytes by default) | taken at any length: the name is read into an owned string (`io/zenoh-links/zenoh-link-tls/src/unicast.rs` @ `fn get_client_cert_common_name(tls_conn: &rustls::CommonState) -> ZResult<TlsAuthId> {`) | the link is refused at the end of its handshake, on both engines, and an access rule naming such a name matches no link (`link_common_name` in `crates/wz-session-core/src/credential_identity.rs`) | a link holds its peer's name in place; the default holds the longest name RFC 5280 lets a certificate carry (ub-common-name, 64 characters) at four bytes a character, so a conforming certificate is never refused for it (main session, 2026-12-10) | `a_stream_whose_peers_common_name_is_past_the_bound_is_refused_at_its_handshakes_end` (`crates/wz-runtime-coop/src/tls_stream.rs`), `judge_tries_no_common_name_a_link_cannot_carry` (`crates/wz-access-control/src/lib.rs`) |
| zenoh, zenoh-c | an open whose `transport/unicast/max_links` is past `MAX_FACE_LINKS` (8 by default, with the multilink extension) | taken: a transport keeps its links in a vector of the heap, as many as the key states (`io/zenoh-transport/src/unicast/manager.rs` @ `multilink: Arc::new(MultiLink::make(prng, config.max_links > 1)?),`) | the open is refused, by the key's name, and the C ABI answers `Z_EINVAL` (`OpenRefusal::LinksPastBuild` in `crates/wz-open-plan/src/open_plan.rs`); the one judgement, `admit_max_links` in `crates/wz-open-plan/src/face_links.rs`, refuses the open plan's count and `wz-ap-demo --max-links` alike | a face holds its links in place, so the bound sizes every face's snapshot; a deployment that needs more raises the limit (main session, 2026-12-10) | `a_count_past_the_links_a_face_holds_is_refused` (`crates/wz-open-plan/src/face_links.rs`), `a_document_past_the_links_a_face_holds_is_refused` (`crates/wz-capi-coop/src/open_plan.rs`), `max_links_past_the_links_a_face_holds_is_refused` (`crates/wz-ap-demo/src/args.rs`) |
| pico | an OpenSyn whose cookie is not the one the InitAck of its accept carried | taken: the InitAck carries an empty cookie (`vendor/zenoh-pico/src/transport/unicast/transport.c` @ `_z_t_msg_make_init_ack(mode, *local_zid, cookie)`), and the OpenSyn's lease and initial sequence number are read and its cookie is not (`vendor/zenoh-pico/src/transport/unicast/transport.c` @ `param->_initial_sn_rx = tmsg._body._open._initial_sn;`) | refused: the InitAck carries eight bytes drawn for the link, and an OpenSyn that does not echo them opens nothing (`SessionLinkActions::hold_accept` in `crates/wz-session-core/src/session_actions.rs`); a session that states the policy `handshake-cookie` `unchecked` takes it, as the original. A listener whose entropy source gives none opens no session | judged a defect of zenoh-pico's (`z_open 0 scene-foreign-cookie` in `deploy/capi-pico-differential/cells.toml`): its own header states that the cookie is the InitAck's, and unread it lets a node that saw no InitAck finish another's accept. zenoh's acceptor compares it too, sealed (`io/zenoh-transport/src/unicast/establishment/accept.rs` @ `if input.cookie_nonce != cookie.nonce {`); wz holds the accept as zenoh-pico does, so it compares drawn bytes and links no codec | `another_cookie_opens_a_session_on_zenoh_pico_alone_on_wz_and_on_the_original` (`crates/wz-integration-tests/tests/it/files/handshake_cookie_twice_and_diff.rs`), `under_drawn_only_the_bytes_the_init_ack_carried_open_the_accept` (`crates/wz-session-core/tests/it/files/handshake/handshake_cookie_fixed.rs`), `a_drawn_cookie_opens_the_accept_that_echoes_it_alone` (`crates/wz-session-core/src/session_actions/bundle_tests.rs`) |
| pico | what a session's close says on the links it holds | nothing: the close writes no Close on any transport (`vendor/zenoh-pico/src/session/utils.c` @ `z_result_t _z_session_close(_z_session_t *zn) {`), its one unicast Close being a lease's expiry on its own link (`vendor/zenoh-pico/src/transport/unicast/lease.c` @ `_z_unicast_transport_close(ztu, _Z_CLOSE_EXPIRED);`) | a Close on every link, behind what the link holds (`TxQueueConf::pico_of_snapshot` in `crates/wz-session-core/src/session_init_params.rs`); a session that states the policy `close-tells-peers` off says nothing, as the original. A link whose stream took part of a frame, in a build whose links hold one record, ends with no Close unless the build has the capability `close-tells-peers` | judged a defect of zenoh-pico's (`z_close 0 scene-told-peer` in `deploy/capi-pico-differential/cells.toml`): told nothing, a peer over a datagram link holds the session until its lease runs out; told, each peer ends the session at once, as zenoh's does (`io/zenoh-transport/src/unicast/universal/transport.rs` @ `let msg: TransportMessage = Close {`) | `a_close_is_told_to_the_peer_by_wz_alone` (`crates/wz-integration-tests/tests/system/files/pico_close_told_twice_and_diff.rs`), `a_close_tells_the_peer_of_each_link_as_its_queue_says`, `a_pico_peers_close_tells_every_link_it_holds_unless_stated_off`, `a_pico_peer_holds_a_silent_peers_session_until_its_lease` (`crates/wz-capi-coop/src/tests/close_tells.rs`), `a_session_that_states_nothing_tells_each_link_its_close` (`crates/wz-capi-pico/tests/it/files/close_tells_peers.rs`) |
| zenoh, zenoh-c, pico | a Close of an earlier session that the network brings late to a later one of the same two addresses, over `udp/` | it ends the later session: a Close is its header and its reason and names no session (`io/zenoh-transport/src/unicast/universal/rx.rs` @ `TransportBody::Close(Close { reason, session }) => {`; `vendor/zenoh-pico/src/transport/unicast/rx.c` @ `case _Z_MID_T_CLOSE: {`) | the same by default. The addresses are the same only where the dialled endpoint pins its port (`#bind=`), as each dial takes another otherwise. A session with the policy `datagram-close-tag` on says on each InitSyn a tag it drew, and passes over a Close, and a message of a handshake, of another one once its peer says it back; a listener whose `handshake-cookie` is `fixed` or `unchecked` says none back, as its cookie does not tell whose OpenSyn opens the link (`crates/wz-session-core/src/link_tag.rs`, `docs/formal/link-tag`) | a difference on the wire is a named policy, off by default; a peer that does not know the extension reads past it, and both ends then read a Close as with the policy off | `a_late_close_ends_no_later_session_of_the_address`, `a_dialled_session_ends_by_the_close_of_its_own_tag_alone`, `an_end_that_knows_no_tag_is_heard_as_before` (`crates/wz-capi-coop/src/tests/handshake_faults/link_tag.rs`) |
| pico | a query whose key names an id its asker never declared | left with no answer: the key is read before any queryable is run or any Final sent (`vendor/zenoh-pico/src/session/queryable.c` @ `_Z_CLEAN_RETURN_IF_ERR(_z_session_queryable_get_infos(zn, &qle_infos, q_key, peer), _z_wireexpr_clear(q_key);`), so the asker waits out its own timeout | ended at once with its Final and no reply, `empty-final` of the `query-unanswerable-final` policy (`QueryPeer::owes_unresolved_final` in `crates/wz-session-core/src/query.rs`); an Err comes before that Final where the asker may have declared the id and this node lost it (`PeerSpaceView::may_miss_an_id` in `crates/wz-session-core/src/wireexpr_resolve.rs`, and a link that may lose a declaration) | judged a defect of zenoh-pico's (`z_open 0 scene-query-on-an-undeclared-id` in `deploy/capi-pico-differential/cells.toml`): the node knows no answer will come and does not say so, and zenoh sends the Final (`zenoh/src/net/routing/dispatcher/queries.rs` @ `Route query with unknown scope`) | `a_query_on_an_undeclared_id_is_left_unanswered_by_zenoh_pico_alone_on_wz_and_on_the_original` (`crates/wz-integration-tests/tests/it/files/handshake_cookie_twice_and_diff.rs`), `an_unresolvable_query_is_owed_an_empty_final_only_when_the_session_answers_it` (`crates/wz-session-core/src/query.rs`), `a_query_on_an_id_outside_the_dictionary_ends_at_once` (`crates/wz-capi-coop/src/tests/shared_key_ids.rs`) |
| pico | a value on a key its peer named by a number, the message that said the key of the number lost by the link, over `udp/` | dropped, and the session is ended over it (`vendor/zenoh-pico/src/session/subscription.c` @ `_Z_RETURN_IF_ERR(_z_get_keyexpr_from_wireexpr(zn, &out->ke, wireexpr, peer, true));`) | dropped, and the peer is asked for the key of the number, a few times where it does not say it (`Reask` in `crates/wz-session-core/src/reask.rs`): what comes by the number after the answer is heard. A build without the capability `lost-declarations-asked` asks nothing, and keeps the link | judged a defect of zenoh-pico's (`z_declare_subscriber 0 scene-a-key-number-never-said` in `deploy/capi-pico-differential/cells.toml`): the numbers are the protocol's own (`commons/zenoh-protocol/src/core/wire_expr.rs` @ `The mapping is automatic,`), so a program that names its keys whole loses every value of one for a datagram. zenoh drops such a value too, and asks nothing (`zenoh/src/net/routing/dispatcher/pubsub.rs` @ `Route data with unknown scope`) | `a_key_whose_number_was_lost_is_asked_for_by_wz_alone` (`crates/wz-integration-tests/tests/system/files/pico_unsaid_number_twice_and_diff.rs`) |
| pico | a message whose first fragment follows a gap, the last fragment of the message before it lost | dropped with the message under way: the fragment's sequence number is judged before its markers (`vendor/zenoh-pico/src/transport/unicast/rx.c` @ `if (!consecutive && _z_wbuf_len(dbuf) > 0) {`), so one lost fragment takes two messages | handed on: the message under way is dropped and the marked fragment starts the next (`RejoinPair::fragment` in `crates/wz-session-core/src/face_rejoin.rs`). A session that states the policy `fragment-first-after-gap` as `drop`, in a build with the capability `zenoh-session-rules`, does as the original | judged a defect of zenoh-pico's (`z_declare_subscriber 0 scene-first-fragment-after-a-gap` in `deploy/capi-pico-differential/cells.toml`): the message came whole, and zenoh hands it on (`io/zenoh-transport/src/unicast/universal/rx.rs` @ `if ext_first.is_some() {`) | `a_first_after_a_gap_is_lost_on_zenoh_pico_alone_on_wz_and_on_the_original` (`crates/wz-integration-tests/tests/it/files/fragment_rx_twice_and_diff.rs`), `a_fault_on_any_fragment_of_a_message_takes_no_more_than_the_rules_say` (`crates/wz-capi-coop/src/tests/face_rejoin.rs`), `a_start_marker_past_a_gap_drops_or_restarts_as_the_policy_says` (`crates/wz-session-core/src/face_rejoin.rs`) |
| pico | a Frame or a Fragment whose number is behind its channel's last, amid the fragments of a message | dropped with the message under way, whose buffer is cleared (`vendor/zenoh-pico/src/transport/unicast/rx.c` @ `static z_result_t _z_unicast_handle_frame(_z_transport_unicast_t *ztu, uint8_t header, _z_t_msg_frame_t *msg,`), so one doubled fragment takes a message whose every fragment came | dropped alone: the message under way is as it was, and the fragment that follows in order goes on rejoining it (`fragment_in_face` in `crates/wz-session-core/src/drive.rs`, `ingest_multicast_fragment_in_place` in `crates/wz-session-core/src/multicast_dispatch.rs`) | judged a defect of zenoh-pico's (`z_declare_subscriber 0 scene-stale-head-amid-fragments` in `deploy/capi-pico-differential/cells.toml`): the message came whole, and zenoh hands it on (`io/zenoh-transport/src/unicast/universal/rx.rs` @ `if !self.verify_sn("Fragment", sn, &mut guard)? {`) | `a_stale_frame_amid_fragments_ends_the_message_on_zenoh_pico_alone_on_wz_and_on_the_original` (`crates/wz-integration-tests/tests/it/files/fragment_rx_twice_and_diff.rs`), `a_stale_head_leaves_the_message_under_way_on_its_channel` (`crates/wz-session-core/src/session_actions/bundle_tests.rs`), `a_stale_fragment_leaves_its_channels_chain` (`crates/wz-session-core/src/multicast_dispatch.rs`) |
| pico | a fragment that is not its message's first, whose number follows a Frame its channel took after the fragment before it | joined to the message under way: it is judged against the last number of its channel, a Frame's included (`vendor/zenoh-pico/src/transport/unicast/rx.c` @ `consecutive = _z_sn_consecutive(ztu->_common._sn_res, peer->_sn_rx_reliable, msg->_sn);`), so a message that was given up is handed on with another's end | dropped with the message under way: it is judged against the fragment before it, by the number its channel's gate read before its own (`PeerRejoin::fragment` in `crates/wz-session-core/src/face_rejoin.rs`) | judged a defect of zenoh-pico's (`z_declare_subscriber 0 scene-fragment-across-a-frame` in `deploy/capi-pico-differential/cells.toml`): a sender numbers a message's fragments one after the other, so the two parts are of two messages, and zenoh joins none (`io/zenoh-transport/src/common/defragmentation.rs` @ `if sn != self.sn.get() {`) | `a_message_is_joined_across_a_frame_on_zenoh_pico_alone_on_wz_and_on_the_original` (`crates/wz-integration-tests/tests/it/files/fragment_rx_twice_and_diff.rs`), `a_frame_between_two_fragments_ends_a_links_message` (`crates/wz-session-core/src/session_actions/bundle_tests.rs`), `a_members_frame_between_two_fragments_ends_its_message` (`crates/wz-session-core/src/multicast_dispatch.rs`) |
| pico | a message with an extension of the reserved encoding, `0b11` | taken: the entry is read as one with no body (`vendor/zenoh-pico/src/protocol/codec/ext.c` @ `z_result_t _z_msg_ext_unknown_body_decode(_z_msg_ext_body_t *body, uint8_t enc, _z_zbuf_t *zbf) {`), and the bytes behind it as the rest of the message, so what a program is handed may be the entry's own body | refused, in every build and whether the entry is marked mandatory or not (`judge_header` in `crates/wz-session-core/src/ext_admit.rs`, `admission_set` in `crates/wz-session-core/src/ext_admit/chain.rs`) | judged a defect of zenoh-pico's (`z_declare_subscriber 0 scene-reserved-extension` in `deploy/capi-pico-differential/cells.toml`): nothing says where such an entry ends, so nothing behind it can be read, and zenoh refuses the message (`commons/zenoh-codec/src/common/extension.rs` @ `let body = match self.header & iext::ENC_MASK {`) | `an_extension_of_the_reserved_encoding_is_read_past_on_zenoh_pico_alone_on_wz_and_on_the_original` (`crates/wz-integration-tests/tests/it/files/fragment_rx_twice_and_diff.rs`), `the_reserved_encoding_is_refused_whatever_the_mandatory_bit_says` (`crates/wz-session-core/src/ext_admit.rs`) |
| pico | a get that asked for the latest reply of each key, ended by its deadline while it holds one | ended with what it held let go of unread: its pending query is dropped whole (`vendor/zenoh-pico/src/session/query.c` @ `zn->_pending_queries = _z_pending_query_slist_drop_all_filter(zn->_pending_queries, _z_pending_query_timeout, NULL);`) | handed what it held, then told of its deadline and ended, as the next row says (`take_get` in `crates/wz-session-core/src/session_tables/get_end.rs`) | judged a defect of zenoh-pico's (`z_get 0 scene-deadline-holding-a-reply` in `deploy/capi-pico-differential/cells.toml`): a reply that came is lost with no word, and zenoh hands it before its timeout (`zenoh/src/api/session.rs` @ `Timeout on query {}! Send error and close.`) | `reply_consolidation_delivers_identically_on_wz_and_libzenohpico` (`crates/wz-integration-tests/tests/it/files/pico_reply_consolidation_twice_and_diff.rs`), `a_latest_get_its_deadline_ends_hands_what_it_held_and_then_ends` (`crates/wz-capi-pico/src/query.rs`) |
| pico | a get or a liveliness get that ends before every peer it was asked of ended its answer: its deadline passed, a link it was asked on ended or a peer closed it, a link of several had no room for the request, or its session's links were still to be opened as it was made | ended by the drop of its closure alone, as one answered whole is (`vendor/zenoh-pico/src/session/query.c` @ `_Z_INFO("Dropping query because of timeout");`); a query whose link ended waits out its deadline first | told once by an error reply, after what it held and before the drop: `Timeout` at its deadline, `Link lost` where a link's end left it short, `Link full` where others were asked and one was not, its link not taking the request, `Reply lost` where a reply that came while the closure ran for another had no room to be kept and came by no link whose read could stop before it (of the session's own queryables or tokens, of a member of a group, or passed on by a router: a link that brings one is read no further till there is room, `docs/design/reader-stops-for-room.md`, section 8), or where a reply was longer than the longest message the session rejoins, or named its key by an id the session holds no key of, or came of a node of a group the session had not heard join (`tell_unmet_answers` in `crates/wz-session-core/src/multicast_rx.rs`), `the answer was cut short` where a datagram link or a group lost a message of a node that still owed the end of its answer, as the node's next one shows (`refuse_frame` in `crates/wz-session-core/src/drive.rs`), or a group's message in fragments found no buffer free (`MemberChains::hand` in `crates/wz-session-core/src/multicast_dispatch.rs`; nothing says what it carried, so the replies may be all there are), `Not linked yet` where an open that returned before its links left them still to be opened as the get was made and nobody answered it, a queryable or a token of the session itself neither (`link-activation`; past the session's first dials, and in a session its program drives whose open began its dial, only where the get had no link or group to ask and an endpoint that never answered is still dialled), one of them where more than one came: the deadline's where it ended the get, else the first, `Not linked yet` giving way to each other (`TakenGet::cut_reply` in `crates/wz-session-core/src/session_tables/get_end.rs`). A get its program ended itself, by its token, its querier or `z_close`, is told nothing more, and a close after a get's end changes nothing of it; a get its call refuses is told by the call's code alone; a peer's get whose link ends while the call waits for its room is taken, `Z_OK`, and told so too. A session that states the policy `get-tells-cut-short` off ends each as the original | judged a defect of zenoh-pico's (`z_get 0 scene-ended-before-every-final` in `deploy/capi-pico-differential/cells.toml`): the program reads a part of the answer as the whole of it, and zenoh says the deadline by the same reply (`zenoh/src/api/session.rs` @ `Timeout on query {}! Send error and close.`) | `reply_consolidation_delivers_identically_on_wz_and_libzenohpico` (`crates/wz-integration-tests/tests/it/files/pico_reply_consolidation_twice_and_diff.rs`), `a_get_ends_with_its_link`, `a_get_that_loses_one_of_its_links_ends_with_the_peers_left_to_it`, `a_close_inside_an_ended_gets_callback_leaves_the_others_their_own_end`, `a_get_its_program_ends_is_handed_no_error` (`crates/wz-capi-coop/src/tests/get.rs`), `a_call_whose_peer_leaves_in_its_wait_returns_then_and_says_nothing_was_sent` (`crates/wz-capi-coop/src/tests/lost_in_a_wait.rs`), `a_reply_on_a_key_the_session_cannot_read_is_told_to_its_get`, `a_reply_a_datagram_link_lost_is_told_to_its_get` (`crates/wz-capi-coop/src/tests/dropped.rs`), `a_reply_a_group_lost_is_told_to_its_get`, `a_get_is_told_of_the_losses_of_the_members_that_owe_it_alone` (`crates/wz-capi-coop/src/tests/group_start.rs`), `a_token_on_a_key_the_session_cannot_read_is_told_to_its_snapshot`, `a_token_a_datagram_link_lost_is_told_to_its_snapshot` (`crates/wz-capi-coop/src/tests/snapshot.rs`), `a_get_that_left_out_a_peer_whose_link_is_full_is_told_so_once`, `a_get_no_peer_was_asked_is_told_by_its_call_alone` (`crates/wz-capi-coop/src/tests/unasked.rs`), `a_get_before_the_links_are_up_asks_nobody`, `a_get_is_told_of_the_links_ahead_only_while_one_is`, `a_get_with_no_link_is_told_while_a_dial_never_up_is_tried_again`, `a_get_asked_of_a_link_is_told_of_no_dial_never_up`, `a_driven_sessions_get_is_told_while_its_dial_was_never_up` (`crates/wz-capi-coop/src/tests/returning_open.rs`), `a_querier_get_before_the_steps_opened_the_links_is_told_as_a_get_is` (`crates/wz-capi-pico/src/send_failure_world.rs`) |
| pico | how long a quiet peer whose lease is not the session's own is held | a link the session dialled for the smaller of the two leases (`vendor/zenoh-pico/src/transport/unicast/transport.c` @ `param->_lease = (oam._body._open._lease < Z_TRANSPORT_LEASE) ? oam._body._open._lease : Z_TRANSPORT_LEASE;`), a link it accepted for its own (`vendor/zenoh-pico/src/transport/unicast/transport.c` @ `param->_lease = Z_TRANSPORT_LEASE;`), a group member for at most its own | each for the lease the peer said, longer or shorter, and the session's own keepalives are paced by the smaller of the two (`SessionLinkActions::adopted_lease_ms` and `paced_lease_of` in `crates/wz-session-core/src/session_actions.rs`, `MulticastDispatcher::sweep_one` in `crates/wz-session-core/src/multicast_dispatch.rs`) | judged a defect of zenoh-pico's (`z_open 0 scene-dialled-lease` and `z_open 0 scene-accepted-lease` in `deploy/capi-pico-differential/cells.toml`): a peer paces what it sends by the lease it said, so one of a longer lease is let go though it speaks in time, and zenoh holds each link for its peer's (`io/zenoh-transport/src/unicast/establishment/open.rs` @ `other_lease: open_ack.lease,`) | `a_quiet_peer_is_held_by_a_lease_it_did_not_say_on_zenoh_pico_alone_on_wz_and_on_the_original` (`crates/wz-integration-tests/tests/it/files/link_lease_twice_and_diff.rs`), `a_dialled_link_holds_its_peer_for_the_lease_it_said` (`crates/wz-session-core/src/session_actions/bundle_tests.rs`), `a_member_is_held_for_the_lease_its_join_said` (`crates/wz-session-core/src/multicast_dispatch.rs`) |
| pico | when a peer that has gone quiet is let go, its lease known | at the first turn of the lease task that finds nothing read since the one before, turns a lease apart from the open (`vendor/zenoh-pico/src/transport/unicast/lease.c` @ `return !peer->common._received;`): up to two leases after its last word | a lease after its last word, and the step that waits for it wakes then (`lease_deadlines` in `crates/wz-session-core/src/drive.rs`) | judged a defect of zenoh-pico's (`z_open 0 scene-dead-peer` in `deploy/capi-pico-differential/cells.toml`): the lease a peer says is how long it may be quiet, and a dead one is told up to twice as late. wz stamps each receipt under either answer, so to know the instant costs the receive path nothing, and zenoh lets go then (`io/zenoh-transport/src/unicast/universal/link.rs` @ `bail!("{link}: expired after {} milliseconds", lease_tracker.timeout().as_millis());`) | `a_dead_peer_is_found_late_on_zenoh_pico_alone_on_wz_and_on_the_original` (`crates/wz-integration-tests/tests/it/files/link_lease_twice_and_diff.rs`), `a_quiet_link_is_lost_a_lease_after_its_last_message_wherever_it_fell` (`crates/wz-session-core/src/session_actions/bundle_tests.rs`), `a_silent_peer_is_held_through_half_its_lease_and_lost_within_one` (`crates/wz-capi-coop/src/tests/row_timers.rs`) |
| pico | a reply whose Reply carries an extension that is not mandatory | refused as a malformed message, which ends the reading of its link: its reader of a Reply's chain refuses every entry and reads no mandatory bit (`vendor/zenoh-pico/src/protocol/codec/message.c` @ `z_result_t _z_reply_decode_extension(_z_msg_ext_t *extension, void *ctx) {`) | handed on: the extension is read past and only a mandatory one is refused (`judge_header` in `crates/wz-session-core/src/ext_admit.rs`). | judged a defect of zenoh-pico's (`z_get 0 scene-reply-with-an-extension` in `deploy/capi-pico-differential/cells.toml`): the mandatory bit is there to say which extensions a reader may pass, and zenoh passes this one (`commons/zenoh-codec/src/common/extension.rs` @ `if u.is_mandatory() {`) | `a_reply_carrying_an_extension_is_refused_by_zenoh_pico_alone_on_wz_and_on_the_original` (`crates/wz-integration-tests/tests/system/files/reply_ext_chain_twice_and_diff.rs`), `a_replys_chain_is_read_as_every_other_bodys` (`crates/wz-session-core/src/ext_admit.rs`) |
| pico, built with `Z_FEATURE_LOCAL_SUBSCRIBER` or `Z_FEATURE_LOCAL_QUERYABLE` | a subscriber or a queryable declared for the session alone by a client whose link was lost, on a key that begins with a wildcard or that the session declared whole | taken: such an entity sends nothing, so its declaration fails no send (`vendor/zenoh-pico/src/net/primitives.c` @ `if (_z_locality_allows_remote(allowed_origin)) {`); pico's default form builds neither switch (`vendor/zenoh-pico/cmake/feature_config.cmake` @ `set(Z_FEATURE_LOCAL_SUBSCRIBER 0 CACHE STRING "Toggle local subscriptions")`) | refused, as every declaration of such a client is (`Told` and `declaration_prologue` in `crates/wz-capi-pico/src/session.rs`) | the pico preset follows pico's default form; a package feature that turns the local form on brings this case into the same table and judgement (`ruled_declaration`), with pico's answer for it (main session, 2026-12-17) | `a_declaration_after_the_link_is_lost_answers_as_pico_rules` (`crates/wz-capi-pico/src/send_failure_world.rs`) |
| zenoh, zenoh-c | a port unreachable that the peer's host answers a datagram of a dialled `udp/` link with | the link ends: the dial connects its socket (`io/zenoh-links/zenoh-link-udp/src/unicast.rs` @ `socket.connect(dst_addr).await.map_err(|e| {`), so the kernel reports the refusal as the error of its next read (`io/zenoh-links/zenoh-link-udp/src/unicast.rs` @ `async fn read(&self, buffer: &mut [u8]) -> ZResult<usize> {`), and the link's read task ends on it (`io/zenoh-transport/src/unicast/universal/link.rs` @ `let batch = batch?;`) | the dial connects its socket too, on Linux and Android, and the refusal is a lost datagram: the receive that meets it reads nothing and the send that meets it, which took nothing, is made again once, so the link goes on and its lease decides (`PosixUdpSocket::receive`, `PosixUdpSocket::send_to` in `crates/wz-runtime-posix/src/net.rs`) | one port unreachable answers one datagram, not the link: a peer that restarts on its port is heard again within the lease, as an unconnected socket, which hears no such report, and every zenoh-pico link hear it (coordinator, 2026-12-18) | `a_dialled_socket_hears_its_peer_alone_and_reads_a_refusal_as_a_lost_datagram` (`crates/wz-runtime-posix/src/net.rs`) |
| pico | a number a config states for a scout that its option cannot hold (`Z_CONFIG_SCOUTING_WHAT_KEY` past a byte, `Z_CONFIG_SCOUTING_TIMEOUT_KEY` past a `u32`) | cast to the option's width, so it scouts by another number (`vendor/zenoh-pico/src/api/api.c` @ `timeout = (uint32_t)strtoul(opt_as_str, NULL, 10);`) | read as stating none, so the default stands (`ScoutConfig::read` in `crates/wz-capi-pico/src/scout.rs`) | a number that cannot be held is not taken as another one the program never stated (main session, 2026-12-23) | `a_scout_mask_is_its_number_when_it_fits_a_byte`, `a_scout_budget_is_read_at_the_width_of_picos_options` (`crates/wz-capi-pico/src/scout.rs`) |
| zenoh | who is given a session's shared-memory provider while it is being made | one asker: the making sends one word (`io/zenoh-transport/src/common/shm/interop.rs` @ `let (sender, receiver) = flume::bounded(1);`), so of two who wait one is given none, and once a waiter has taken the word every later ask answers `Initializing` for good, a put's promotion among them (`io/zenoh-transport/src/common/shm/interop.rs` @ `Err(_) => ProviderInitState::Initializing(join_handle.clone()),`) | each who waits is given the provider, and the next ask finds it `Ready`; a making that ended with none is `Error` to both (`Making` in `crates/wz-zenoh/src/api/shm.rs`) | a defect of the original is not followed (owner, 2026-12-24): what an ask answers is what the making left, not what a waiter took | `each_who_waits_is_given_the_provider_and_the_next_ask_finds_it`, `a_making_let_go_is_an_error_to_its_waiter_and_to_the_next_ask` (`crates/wz-zenoh/src/api/shm.rs`) |
| zenoh, zenoh-c | what crosses into a region of peers for a peer that is given a second gateway | lost or carried twice while one of the two gateways has not read what the peer told the other: each gateway works out by what it knows of the peer's links whether it is the one to carry (`zenoh/src/net/routing/dispatcher/tables.rs` @ `let primary = gwys.iter().max().unwrap();`), nothing orders what two links carry, and a peer hands on whatever comes | the older gateway is told of the new one once that has answered behind the peer's declarations, so none is lost (`Handover` in `crates/wz-router-core/src/gateway_handover.rs`), and a publication that comes again by another link is dropped by its timestamp, or by its source with its payload (`HeardAgain` in `crates/wz-router-core/src/heard_again.rs`). One that carries neither comes twice as upstream's does | a defect of the original is not followed (owner, 2026-12-24): at least one copy sent and a receiver that knows the second is what hears each message once over two ways (coordinator, 2026-12-26) | `a_put_is_not_lost_while_the_newer_gateway_reads_late`, `a_put_between_the_older_gateways_reading_and_the_newer_ones_is_not_lost`, `a_put_of_a_neighbour_is_known_by_what_it_says_of_itself` (`crates/wz-capi-coop/src/tests/router_role.rs`) |
| zenoh, zenoh-c | a get a link of which ends before the peer asked over it ended its answer | ended as one answered whole is: the close of the face ends the query by its final alone (`zenoh/src/net/routing/dispatcher/queries.rs` @ `pub(crate) fn finalize_pending_queries(`), so its program reads a part of the answer as the whole of it | told once by an error reply `Link lost`, after the replies that came and before the end, of the form of the `Timeout` both tell a deadline by: a text encoded as `zenoh/string`, of no key (`link_lost_reply` in `crates/wz-session-core/src/reply_sink.rs`). A get answered whole is told nothing, though its link ends right behind the answer. A session that states the policy `get-tells-cut-short` off ends each as the original | the principle is the owner's (2026-12-24): a defect of the original is not followed. That a get cut short in silence is such a defect of zenoh's is the judgment of the owner's delegate (2026-12-28), not of the owner | `a_get_in_flight_ends_at_a_close_as_upstreams_does` (`conformance/differential-coop/tests/zenoh_edges.rs`), `a_get_ends_with_its_link`, `a_get_answered_whole_is_told_nothing_of_the_close_behind_its_answer` (`crates/wz-capi-coop/src/tests/get.rs`) |
| zenoh, zenoh-c, pico | what an advanced subscriber hands on of a numbered publisher whose history two gets bring, the one of every publisher's and the publisher's own, when the first of them ends between two answers of the other | the later answers alone: a first sample waits only while a get of every publisher's is out (`zenoh-ext/src/advanced_subscriber.rs` @ `if state.last_delivered.is_none() && states.global_pending_queries != 0 {`, `vendor/zenoh-pico/src/api/advanced_subscriber.c` @ `if (!state->_has_last_delivered && states->_global_pending_queries != 0) {`), so the next one goes on as the publisher's first, and the older ones held before it are dropped with no miss told | the whole history in order: a first sample waits for its publisher's own get too, as both originals' timestamped publishers wait, and one there is no room to hold goes on at once when it comes before all that waits (`State::admit` in `crates/wz-ext-pubsub/src/advanced_subscriber/state.rs`) | a defect of the original is not followed (owner, 2026-12-24): a sample a subscriber was brought is handed on or told as missed | `two_gets_of_one_history_hand_it_on_whole_in_every_order`, `a_first_sample_a_full_hold_back_has_no_room_for_goes_on_before_what_waits` |

The rule, and why it is the pico preset's alone. A group admits a member on an unauthenticated
Join, keyed by the source address of the datagram, and a single host on the segment can send
Joins from as many source addresses as it likes. Each member is a row of the table, a kilobyte
and more with its state machine, its sequence numbers and its declaration tables, so a table that
grew to whatever it heard is a table any host on the link can grow until the process is out of
memory. zenoh bounds the same table by `transport/multicast/max_sessions`, 1000 unless the
configuration states another, and a wz group of the zenoh and zenoh-c presets is held to that
number and grows to it. pico has no such key, so its preset states no cap, and the bound is the
table's own rows. The other per-member tables wz keeps on a group are bounded for the same reason
(`MAX_ALIASES_PER_PEER` and `MAX_SUBS_PER_PEER` in `crates/wz-session-core/src/multicast_dispatch.rs`).

What the row costs, stated: a pico group past 32 members is a group whose 33rd member is not heard
by a wz host, where a pico host would hear it. An MCU image is not in the row: its table is the
one the image declares, as pico's is bounded by the heap the image gives it, and pico on the same
image would refuse the member it had no memory for.

Why the key row does not follow pico (owner, 2026-11-25 and 2026-12-19). pico judges a key's text
at one door, its view constructor, and at no other: the same text that view refuses is taken by the
owned constructor, kept by the concatenation and put on the wire by every door that names a key.
That is an inconsistency of pico's, not a contract a program can rely on, and upstream zenoh, the
original of the zenoh and zenoh-c presets, refuses the text wherever a key is made of one. The pico
preset takes upstream's rule at every door that makes a key, with the code pico's own view answers,
and judges no key after: what a door sends is what the key holds. An unchecked view is the one way
to hold another text, and its maker answers for it, as the caller of zenoh's
`keyexpr::from_str_unchecked` does. The concatenation also refuses a `*` meeting a `*` at the seam,
as pico's and upstream's both do (`vendor/zenoh-pico/src/session/keyexpr.c` @
`if (left_data[left_len - 1] == '*' && len > 0 && right[0] == '*') {`).

What the row costs, stated: a pico program that builds an owned key or a concatenation of a text
not in canon form gets `Z_EINVAL` where pico went on, and no key is made; the program asks an
`_autocanonize` door for the canon form instead.

Why the serial row follows upstream (main session, 2026-11-25). A locator key that is read and
not applied is a silent drop of what its writer asked for, so every key of upstream's serial link
is applied with upstream's meaning. Only `exclusive` belongs to the line; `tout` (the wait
before an INIT is sent again after the peer's RESET) and `release_on_close` (whether the port is
let go when the link closes) belong to the link, and are the rows after it: the cooperative
engine's serial link applies both.

What the row costs, stated: a pico program on a host that opens a tty another process already
holds through a wz serial link is refused where pico would share the line, and two pico-preset
nodes cannot open one tty unless their locators say `exclusive=false`. A pico-preset dial that meets a
RESET writes its INIT again after 50 ms where pico waits 250 ms, unless its locator states
`tout`. A wz listener whose locator says `release_on_close=false` takes peers one after another
on one open line, where upstream's takes none. A pico program that listens on a serial line gets
a link only once a peer's INIT is answered, where pico's listen returned at once with the device
open.

Why the WebSocket rows follow the protocol (main session, 2026-11-25). A `ws/` link is the
WebSocket of RFC 6455 on every preset, so a wz node reaches zenoh's link, a browser's and its own
alike; where an original answers a frame the protocol defines by ending the link, or speaks no
WebSocket at all, wz speaks the protocol. The listener's two bounds, the time a request may take
and the requests answered at once, are the bounds of an inbound link under way, as a session holds
every such link to them.

What the rows cost, stated: a zenoh peer that sends a Ping keeps its link to a wz node, where a
zenoh node would end it. A pico program on a host whose `ws/` peer is another pico host reaches
it only if that peer speaks WebSocket. A client that connects to a wz `ws/` listener and sends no
request is closed after 10 s, where zenoh's waits for good, and a burst of clients is answered
`accept_pending` at a time where zenoh's answers one.

Why the unixpipe rows depart. A FIFO pair in a shared directory is the
link itself: whoever can open it writes frames into the session. Upstream's default lets every
account of the host do that, so a wz link is its owner's alone unless its locator asks for more,
and the permissive mode stays one `file_mask` away. A listener that waits without end for a
confirmation is one any account of the host stops with eight bytes, so the wait is bounded by the
accept timeout upstream already applies to a link of every other kind. A read end that is a writer
of its own FIFO cannot see its peer leave; read only, it sees the end of the stream at once, where
upstream finds the peer gone only when the lease runs out.

What the rows cost, stated: a program of another account than the listener's cannot open a wz
unixpipe link whose locator states no `file_mask`, where it could open upstream's. A dialer that
takes longer than 10 s to confirm its invitation is let go, where upstream's listener would wait
for it. A peer that closes its write end ends the link at once, not when the lease runs out.

Why the group metadata row departs (main session, 2026-11-25). Upstream's multicast open reads no
key of an endpoint's metadata: a priority range or a reliable link asked of a group is accepted and
then not given, which is a silent drop of what the endpoint's writer asked for. wz keeps the one
value that states what a group's link does, best effort, and refuses every other.

What the row costs, stated: a group endpoint that carries `?prio=` or `?rel=1`, joined by
upstream, is refused by wz until the metadata is taken off.

What the length row costs, stated: a group endpoint longer than `MAX_GROUP_ENDPOINT_LEN`, joined
by upstream, is refused by wz until the configuration states a larger limit. Its fields are sized
from that limit, so an interface name or a list of `join` groups that fits the endpoint fits them.

Why the write filter rows depart (main session, 2026-12-07). Both are pico's filter keeping what
its entity no longer needs or never counted. A retraction pico leaves unsent keeps the router's
interest, and what the router holds for it, until the session closes; zenoh retracts it in every
mode. A replay that ignores the kind opens a querier's filter on a subscriber, whose node answers
no query, though the interest asked for queryables alone and pico's own assertion states that a
filter is of one kind.

What the rows cost, stated: a router a wz pico-preset peer asked sees one `Interest(Final)` for
each of its entities' interests, where a pico peer sends none. A pico querier whose key meets a
subscriber and no queryable reports matching through `z_querier_get_matching_status`
(`vendor/zenoh-pico/src/api/api.c` @ `matching_status->matching = !_z_write_filter_active(&querier->_filter);`)
and sends its Query, where a wz one reports no match and sends nothing; the get answers `Z_OK`
with no reply either way.

Where the two originals disagree on the wire, each preset writes and reads its own original's
form, chosen in one place (`WireDialect` in `crates/wz-session-core/src/wire_dialect.rs`, set by
the ABI's open): no row above, since no preset departs from its original. A Query's consolidation
byte is not among them: every preset writes and reads it as the protocol numbers it, `Auto` 0 and
`None`, `Monotonic`, `Latest` 1 to 3 (`commons/zenoh-codec/src/zenoh/query.rs` @
`ConsolidationMode::Latest => 3,`). zenoh-pico writes its API enum as it is, `NONE` 0 to
`LATEST` 2, and leaves the field out for `AUTO` (`vendor/zenoh-pico/src/protocol/codec/message.c`
@ `_Z_RETURN_IF_ERR(_z_uint8_encode(wbf, msg->_consolidation));`,
`vendor/zenoh-pico/include/zenoh-pico/api/constants.h` @
`Z_CONSOLIDATION_MODE_LATEST = 2,`), so zenoh reads `Latest` asked by it as `Monotonic`: a defect
the pico preset does not follow, judged by the cell `z_get 0 scene-consolidation-byte` of
`deploy/capi-pico-differential/cells.toml`. A stock zenoh-pico loses nothing by it, since it reads
the byte of a Query it receives nowhere. The query Final's QoS extension (pico writes none), the liveliness
Interest a peer sends on each new link (a pico peer sends none), the Close a session's close
writes on its links (pico writes none) and the initial `DeclareFinal` over a peer's first
transport (pico pushes nothing to it) follow the same dialect.

| pico | a key of an endpoint's or a scouting locator's config that its link does not read | the read ends at that key, keeping what came before it, so every key written after it is dropped unread and unsaid (`vendor/zenoh-pico/src/protocol/config.c` @ `if (found == false) {`): a `tls/` endpoint whose `verify_name_on_connect`, `root_ca_certificate` or `enable_mtls` stands after it, or is misspelt, opens with that check left out | the keys after it are read. The open of an endpoint whose link is encrypted (`tls/`, `dtls/`, `quic/`) is refused with `_Z_ERR_CONFIG_LOCATOR_INVALID`, the key named in the log; on any other link the key is passed over, as zenoh's links pass one over, and named in the log (`admits_keys` in `crates/wz-session-core/src/endpoint.rs`). Metadata is read with no key, as zenoh-pico reads it | a check of the peer the program asked for and nobody makes is worse than a link that does not open | `a_sealed_text_that_states_a_key_nothing_reads_refuses_the_open` (`crates/wz-capi-coop/src/open_source.rs`), the cell `z_open 0 scene-sealed-unread-key` of `deploy/capi-pico-differential/cells.toml` |
| every preset with `router`, in a build that lends its tables at the open (`limits-lent-at-open`) | how many queries a node waits for the ends of | no cap: each face keeps its forwarded queries in a map that grows (`zenoh/src/net/routing/dispatcher/face.rs` @ `pub(crate) pending_queries: HashMap<RequestId, (Arc<Query>, CancellationToken)>,`) | `MAX_PENDING_FINALS` for each face the session may have, the dialled one among them, and `MAX_PENDING_QUERIES` for its own gets, in one pool of branches (`most_pending_branches` in `crates/wz-router-core/src/router_forward.rs`). A query whose branches do not all find a row is sent to none of its queryables: its asker is answered at once with an Err that says why (`too many queries waited for`) and the end of it, so a get reads that it was refused and does not wait out its timeout, and the node counts it (`refused_queries`) and logs the first and each doubling | every pool is finite at the open (decision Q3 of `docs/c-abi-engine-and-memory.md`), and a query sent to some of its queryables would answer with part of the replies and an end that says they are all; a build whose tables grow has no cap, as upstream | `a_query_past_the_nodes_limits_is_ended_at_once_and_counted`, `a_router_of_the_default_limits_routes_every_query` (`crates/wz-router-core/src/router_forward.rs`) |
| every preset with `router` | a query for a queryable whose link has a query out under each request id its ends agreed on: 255 on a link of 8-bit ids | the id counts past the size the link agreed on (`zenoh/src/net/routing/dispatcher/queries.rs` @ `outface_mut.next_qid = outface_mut.next_qid.wrapping_add(1);`) | the query is not sent there: its asker is answered with an Err that says why (`too many queries waited for`) before its end, the node counts it (`refused_queries`), and every other queryable is asked; an id is given again once its query ended | an id past the size is not one the peer said it reads, and an end alone would say that the replies are all there are | `a_query_a_link_has_no_id_for_is_told_so_and_counted` (`crates/wz-router-core/src/router_forward.rs`) |

Why the same-port row departs (owner, 2026-12-01). A group link's receiver binds the wildcard of
its family on the group's port, in the originals and in wz, since not every host binds a
multicast address (Windows binds none). Linux then hands that socket the datagrams of every group
any socket of the host joined on the port, so two groups on one port, in one process or in two,
each read the other's members, Joins included, as their own. Measured on wz (2026-12-01, the
CONTROL of `two_group_links_on_one_port_read_their_own_groups_alone`): on Linux both links read
the other group's datagram; on Windows 11 neither did, Winsock handing a socket only the groups it
joined. A link of one socket joined to two groups, which every host honours, crosses on both. The
originals refuse nothing and filter nothing, so the crossing is a defect of theirs; wz reads each
datagram's destination and keeps its own group's, the one fix that holds on every host, where the
Linux option alone holds on Linux alone. Design: `docs/design/pico-session-groups.md` section 4.

What the row costs, stated: a datagram another group sent to the port is dropped where an original
would hand it to the link, which no program of a single group can tell. A host whose sockets tell
no destination, and a program's transport, which hands a link none, cannot carry two groups on one
port: the open refuses them where an original would join both and cross them.

Why the reader stops one link and not itself (main session, 2026-12-08). A reader that waits for
room on one link waits for the slowest peer of the session, and every other link's read waits
with it; a reader that does not wait and drops what found no room leaves a reply unsent or a
Final in its row, and the next Requests of that link find the rows taken and are refused with no
answer. Measured: the cooperative engine's reader, held to two Finals, refused four of a frame of
six queries read while the link had no room (`a_frame_of_queries_read_while_the_link_has_no_room_is_answered_whole`,
red before the change), and zenoh-pico's `z_client_test` on the Windows DLL counted too few
replies and aborted. So what the reader owes a link is kept, fixed in size, the read of that link
alone stops at the record that left it owing, and the link is waited on for room; the wait has
the bound a blocking message has everywhere else, past which the session's expiry policy settles
it as it settles a blocking publish (`tx_queue.expiry_keeps_session`).

What the rows cost, stated: a reply past those the session holds for a link with no room waits in
its callback as zenoh-pico's does, for as long as the peer acknowledges more of what it is sent within each wait, and is
refused (`_Z_ERR_TRANSPORT_TX_FAILED` at the pico door) once it acknowledged nothing for
`wait_before_close`, where zenoh-pico's has no bound. It is refused at once where no other thread is
left to read the session's other links: one thread with two links or more, or every reading thread
in such a wait. To answer more there the program keeps the query and replies outside the callback. A Request
refused for want of a row is answered with a Final where zenoh-pico answers nothing, so its
requester ends the query at once rather than at its timeout.

Why the close rows depart (main session, 2026-12-08). A session's close tells each established
peer with a Close behind everything its link holds, and then waits for the links to write it, as
upstream's transmit task drains its pipeline onto the link before the link goes
(`io/zenoh-transport/src/unicast/universal/link.rs` @
`// Drain the transmission pipeline and write remaining bytes on the wire`). Upstream bounds that
drain by its keep-alive interval, and so does wz; the bound is on time with nothing taken rather
than on a batch's write, since a wz link has no whole-batch write to bound. Upstream waits for its
transports and their links one after another; a wz close tells them all first and waits for them
together, so a peer that reads nothing holds the close one interval however many peers there are.
A QUIC link's close ends its streams and not its connection, as a TCP link's ends its sending half
and not its socket, so the bytes before the Close reach the peer on both. Where TCP's stack goes on
sending after the socket is let go of, a QUIC connection runs in the link, and quinn's close does
not deliver what the peer has not acknowledged, so the link is let go of only once the peer has
acknowledged every byte, within the same wait. Let go of sooner, the connection does not even
close: while what the peer has not acknowledged fills the congestion window, quinn holds the
close's own packet behind it (`poll_transmit` counts the stream data still queued as what the
packet elicits), and the peer is left to its idle timeout.

What the rows cost, stated: a close over several links is shorter than upstream's where more than
one of them waits, and a close of a link whose peer reads slowly but steadily lasts until the peer
has read everything, where upstream's may give up on a batch. A QUIC peer of a wz node reads the
end of each stream before it learns the connection is gone, where a peer of zenoh's learns of the
close at once. What stays the same as upstream: a QUIC link whose peer acknowledges
nothing for the whole of its close's wait is let go of with what it holds unacknowledged, and while
that fills the congestion window the connection's close is held behind it, so that peer learns the
link is gone only at its idle timeout. Upstream's close is the same quinn close made at once, and
meets the same hold whenever its window is full as it closes (`poll_transmit` reads alike in
quinn-proto 0.11.14 through 0.11.19); quinn offers no close that goes out ahead of the window.

## 8. Limits of an original, measured on wz

A limit an original's users meet, each measured on wz with the original as the control: the
original's run first, so that a red of the control says the harness cannot carry the measurement
and only a control that holds makes wz's result a statement about wz. A row says what was measured
and what holds it, not that it is green; the run that holds it is the lane named.

| limit | the original | wz | held by |
|---|---|---|---|
| the unicast batch size is fixed when the library is built | zenoh-pico's `BATCH_UNICAST_SIZE` (2048) is a CMake cache value written into its `config.h`: each size is a build of the library of its own | `PICO_UNICAST_BATCH_BYTES` in the `zext/limits` of a session's configuration document, read at open (`zext_config_apply_document`, the `config-document` capability), or from a profile the build declares that a session names at its open (`zenoh-pico-make` of the host release, `configs/session-profiles/zenoh-pico-make.toml`, `docs/design/limit-layers.md`): sessions of one process run on different sizes, every batch on the wire stays within its session's size and a burst fills batches to it, and a size past the build's ceiling (65535, the two bytes the InitSyn carries it in) is refused by name | `crates/wz-capi-pico/tests/it/files/batch_size_per_session.rs` (512, 8192 and the build's 2048 in one process, read off the wire through a relay; the `config-document` leg of the non-default test table); `scripts/pico-compare.sh batch` (the same burst through the same relay on both, zenoh-pico built once per size against one wz build) |
| a blocking ask for a session's shared-memory provider leaves the provider its transport uses unmade | zenoh-c 1.10.2's `z_obtain_shm_provider` with `blocking` set waits on the receiver of the provider's build (zenoh-c's `src/session.rs` @ `waiter.recv_async()`), a channel of one message (`io/zenoh-transport/src/common/shm/interop.rs` @ `let (sender, receiver) = flume::bounded(1);`). The ask takes that message, and the transport's lazy provider, which reads the same channel without blocking, finds it empty for good (`io/zenoh-transport/src/common/shm/interop.rs` @ `Err(_) => ProviderInitState::Initializing(join_handle.clone()),`): it stays initializing and every message above the threshold goes plain for the life of the session | the build's outcome is one state under a mutex and a condition variable, so a blocking ask and the transport read the same state and both see it ready | `crates/wz-capi-c/src/shm.rs` @ `fn a_blocking_ask_leaves_the_provider_ready_for_the_transport` (C1cc); the promotion differential's sender asks without blocking, the form under which libzenohc's own transport promotes, and ends when the state is not ready (`crates/wz-integration-tests/tests/it/files/zenoh_c_shm_session_keys_twice_and_diff.rs` @ `static z_shm_provider_state await_provider`) |


## 9. Two blocking debts read again on a tree

Two debts the store holds as blocking were read again on 2026-12-08 on the tree whose
fixes their reasons name. A run here says what was run, on which tree, and what it showed; it
does not pay a debt, whose paid condition is its store reason's, and it changes no store entry.

The tree is 663de46851, an ancestor of main 8503b41286. Between the two, `crates/wz-capi-pico`
gains two mode constants and nothing else (`config.rs`, `config_members.rs`), while the
cooperative engine of `crates/wz-capi-coop` changes (`engine/owners.rs`, `engine/direct.rs`,
`engine/deliveries.rs`, `engine/group.rs`), so the runs below are statements about 663de46851,
not about 8503b41286. Each command ran through `bx --`, one crate a command; `ran=` is the count
of tests that ran, read from cargo's result line.

### 9.1 `debt-pico-connect-keeps-one-endpoint`

The original keeps every connect endpoint a program inserts
(`vendor/zenoh-pico/src/protocol/config.c` @ `res = _z_str_intmap_insert_push(ps, key, _z_str_clone(value));`),
and a peer opens a transport over the first that answers
(`vendor/zenoh-pico/src/net/session.c` @ `z_result_t _z_open_locators_peer(_z_session_rc_t *zn, _z_string_t *listen_locator,`)
and adds the others behind it
(`vendor/zenoh-pico/src/net/session.c` @ `z_result_t ret = _z_add_peers(&_Z_RC_IN_VAL(zn)->_tp, zid, &pending_peers, config, connect_exit_on_failure);`).

| command | rc | ran= |
|---|---|---|
| `cargo test --manifest-path crates/Cargo.toml -p wz-capi-pico --lib connect` | 0 | 9 |
| `cargo test --manifest-path crates/Cargo.toml -p wz-capi-coop --features listen --lib dial_set` | 0 | 9 |

What they showed: a connect key inserted more than once keeps every endpoint, in the config and
in its clone (`every_endpoint_inserted_to_connect_to_is_kept_the_last_first`,
`a_clone_holds_every_endpoint_to_connect_to` in `crates/wz-capi-pico/src/config.rs`); the open
reads every one (`every_connect_locator_is_read_the_last_inserted_first` in
`crates/wz-capi-pico/src/session.rs`); and a peer of the cooperative engine opens with a face to
each endpoint it dials and adds the others once its first link is up
(`a_peer_opens_with_a_face_up_to_each_endpoint_it_dials`,
`a_session_stepped_from_its_first_dial_adds_the_others_once_its_link_is_up` in
`crates/wz-capi-coop/src/tests/dial_set.rs`). The defect the debt was opened for, one endpoint
kept of several, did not appear.

Left, as the store reason states it: scenario S4 of `docs/link-policy-effects.md` measured on the
package's library, whose table still holds the run of 2026-12-01.

### 9.2 `debt-pico-stability-put-refused-out-of-memory`

| command | rc | ran= |
|---|---|---|
| `env WZ_STABILITY_SEED=1765170000 WZ_LOCK_ORDER=panic cargo test --manifest-path crates/Cargo.toml -p wz-capi-pico --features app-transport --test stability calls_on_every_thread -- --ignored --nocapture --test-threads=1 a_refusal_is_explained sessions_opened_and_closed` | 0 | 4 |
| `cargo test --manifest-path crates/Cargo.toml -p wz-capi-pico --no-default-features --features os-host,app-transport,peer,query,queryable,multi-thread --test allocation_faults allocation -- --ignored --nocapture --test-threads=1 the_left_behind_reading` | 0 | 9 |

What they showed, under seed 1765170000, four workers for 20 s a leg:

- The stream leg (`calls_on_every_thread_over_a_stream_that_blocks_splits_and_cuts_neither_stall_nor_leak`,
  the test the debt names): 66,204 puts, 11,855 refused, none with -78. The refusals are -100 for a
  dropped link (11,667) or a closing one (68) and -103 for a closing one (120).
- The datagram leg: 60,947 puts, 7,982 refused, none with -78 (-100 dropped 7,932, closing 4;
  -103 closing 46).
- -78 is still answered, to gets only, each counted under the cause `Full`: 3 of the stream
  leg's 10,846 gets and 7,105 of the datagram leg's 10,227. The debt names puts; whether these
  gets are a debt of their own is not decided by this run.
- The sequence leg held 38 allocations after each of its 40 pairs, and the allocation-fault leg
  passed its nine tests.

The defect the debt was opened for, puts refused with -78 by `z_bytes_copy_from_buf`, did not
appear. Left, as the store reason states it: a run of Layer S on main under its seed that reaches
every leg. The link legs (`pico_link_qos_on_wz_capi` of `crates/wz-integration-tests`) and the
leak checker's leg under valgrind were not run here, and nothing here ran on 8503b41286.
