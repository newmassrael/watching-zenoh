# The MCU speed matrix

Status: reference, 2026-12-11.

How to run the matrix and how to read it. Layer Qzk holds the kit images under zenoh-pico's on size, cell by cell: text, flash, static RAM, the stack
objects and the storage block, each a WIN or a failure (docs/upstream-parity.md D8). Nothing held their
speed. This page is the matrix that does: the same program on the same emulated MCU, once over zenoh-pico
and once over wz, measured per message and held row by row by the rules of the host matrix
(docs/pico-perf-matrix.md, decision D10 of docs/upstream-parity.md). It holds no figure: a figure enters the
repository only as a row the gate printed for a run, with the run beside it.

## 1. What is measured

**One program, two libraries.** deploy/zephyr-mcu-speed/src/main.c uses only the zenoh-pico C API and is
built in two arms:

| arm | library | how the image is built |
|---|---|---|
| P | zenoh-pico at the submodule's pin | the Zephyr module its tree is (vendor/zenoh-pico/zephyr) |
| W | wz's pico C ABI without std, on the cooperative engine over Zephyr's sockets | the staticlib of deploy/zephyr-capi-pico/rust without its board's MAC, the program compiled against zenoh-pico's own headers |

The feature switches of both arms come from one list in deploy/zephyr-mcu-speed/CMakeLists.txt: arm P
states them as the module's Kconfig symbols, written from the list into a fragment of its build, and arm W
as the header's switches. They are the planes of the pico C ABI image (deploy/zephyr-capi-pico) with
publication, subscription and matching on, so the program compiles to the same header in both arms.
Each arm is built in pico's two threading arms: `st`, where the program steps the
session (`zp_spin_once()`), and `mt`, where the session's read and lease tasks run beside it
(`Z_FEATURE_MULTI_THREAD`). Four images in all, on one board, one kernel configuration (prj.conf) and one
network stack.

**The board and the emulator.** The images are built for `mps2/an385` and run on QEMU's
mps2-an385 machine (Cortex-M3), the board the Zephyr lanes already boot with Zephyr's own Ethernet driver
and sockets (Layer Qza). QEMU runs with `-icount shift=0,align=off,sleep=on`:

- **Instructions are counted, not timed.** Under -icount the guest's clock advances 2^shift nanoseconds per
  instruction it executes, so the cycles the kernel's counter shows while a thread runs are a count of the
  instructions that thread ran. The image counts the cycles the core was awake (below), so the busy
  cycles of a span are the instructions the guest ran in it, the network stack's threads, the library's
  tasks, the program's and every interrupt's. That figure is the emulator's and does not move with the
  host's load: the same work gives the same count.
- **Why shift 0.** At one instruction a nanosecond the emulated core is faster than QEMU emulates it, so a
  busy guest's clock runs behind the host's and no lease the guest holds runs out early; and the busy
  nanoseconds are the instructions themselves.
- **Why the guest sleeps in real time.** The host peer answers in real time. With `sleep=off` an idle guest
  jumps to its next deadline at once, while a datagram from the host is still on its way: its receive
  timeouts and its leases would fire where a board's would not. With `sleep=on` an idle guest waits as long as
  the host takes.
- **Why not native_sim.** Zephyr's native simulator runs the image as a host process: its instructions are
  the host's, its cycle counter is the host's clock, and its network is the host's through a TAP device. It
  measures the host, not an MCU.
- **Why not the kit.** The kit lane's board is real silicon with a cycle counter, and a lab day measures it
  (`scripts/kit-lane.sh compare` already does for the GET turnaround). The matrix is meant to hold every push, so it
  runs where a hosted runner can run it; the kit stays the witness of what the emulator cannot see (below).

So an instruction count is exact and repeatable, and a time is the guest's own work at one instruction a
nanosecond plus the real time the host side took: the same router, the same probe and the same emulated
network for both arms.

**The busy cycles are the cycles the core was awake.** Zephyr's runtime statistics count the cycles of
every thread but the idle thread, and bill an interrupt to the thread it interrupted: an interrupt over
the idle thread is left out. On this board the receive interrupt copies each frame out of the card a word
at a time (about 280 calls of `net_pkt_write` for a frame of 1,024 bytes), so a library that waits idle
for a frame was not billed that copy and one that did not wait idle was, the same work counted for one arm
and not the other. The image counts instead the cycles the core was awake: the kernel's tracing
(`CONFIG_TRACING_USER`) calls the program where the idle thread is about to wait for an interrupt, with
interrupts held off until the wait, and at the start of every interrupt, the first of which ends the wait;
the span's cycles less those slept are every instruction any thread or interrupt ran in it. Every figure
read off the busy cycles (`instr_per_put`, `instr_per_sample`, `sub_msgs_per_busy_s`, `instr_per_rtt`,
`rtt_p50_instr`) is read so; the threads' count is on the result line beside it (`thread_cycles`), read,
not held. The hooks cost both arms the same few instructions an interrupt and an idle wait.

The control of that count, fixed before its first run: the same commit is run twice at three
repetitions of every workload, and the count is adopted only when, for each held figure read off it, arm
P's six repetitions of every cell lie within 5% (the largest at most 1.05 times the smallest). A figure
that misses it stays read and not held, its rows unfilled, until the cause is placed.

The two runs of the control (2026-12-11) kept every such figure: arm P's six repetitions lie within 1.2%
in every cell (the widest 1.011, the multi-threaded hold cell's samples) and within 0.6% in every cell a
row holds, so the count is adopted and every row of the table is the second run's reading. Arm W's
round trip at 1,024 bytes, which the threads' count spread over 17% between repetitions, lies within
0.2%. The stack rows the same run rewrote are filed under the thread that costs them most: in the
single-threaded arm the main thread through the open, 1,100 to 1,250 bytes over zenoh-pico's, and in
the multi-threaded arm the read task, 1,900 to 2,350 bytes over zenoh-pico's, beside a main thread
1,300 to 1,700 bytes over.

**A round trip is held by its instructions.** A round trip's time runs from the ping's put to the pong seen,
and between the two the guest is idle while the host's network, router and probe answer, so its clock follows
the host's real time there. On a host shared with other work that time is the host's scheduling: two runs
of one commit read the single-threaded 8-byte p99 at 494 to 3,030 us for wz and 209 to 1,950 us for
zenoh-pico, while the instructions per round trip of the same cells moved by under 1% for zenoh-pico.
So the image reads, for each counted round trip, the cycles the core was awake between the same two
points, and the gate holds their median (`rtt_p50_instr`); the 99th percentile and
the microseconds are read and not held. What can still move them:

1. Work a timer starts that falls inside a round trip: a keep-alive, a lease's check. Its time is the
   guest's clock, which the host's idle time moves, so which round trips it lands in is the host's. At 500
   counted round trips the 99th percentile is the 495th, so it holds while at most five round trips carry
   such work.
2. Work whose amount follows when a datagram arrives: a read task that wakes on a tick of its own, a wait
   that polls instead of blocking, a retry. In the single-threaded arm the program steps the session
   (`zp_spin_once()`) while it waits; a library whose step polls without blocking counts its waiting as
   busy. That is the library's own cost and stays in its figure; it is to be made independent of the
   arrival time in the library, not taken out of the figure.

The control, fixed before the first run: the same commit is run twice at three repetitions, and the
figure is adopted only when, in every rtt cell of both threading arms, arm P's six repetitions of
`rtt_p50_instr` and of `rtt_p99_instr` lie within 5% (the largest at most 1.05 times the smallest).
zenoh-pico does not change between the runs, so a wider spread of arm P is the instrument following the
host, and its rows stay unfilled until that is mended. Arm W's spread is not the control: a spread of
wz's is a cost of the second kind, and its own debt.

The first run of the control (2026-12-11, three repetitions) kept arm P's medians within 0.3% in every
cell and broke it at the 99th percentile in the single-threaded arm: 31,840 to 78,600 instructions at
1,024 bytes and 17,360 to 21,760 at 8, the work of the first kind falling in more than five round trips of
one repetition and in fewer of another. So the 99th percentile is read, not held, until that work is
placed. The second run kept the medians within the same 5% (the widest 1.005, at 8 bytes in the
single-threaded arm), so the median is held.

**The network.** Each cell boots an image under QEMU's user network (`-nic user,model=lan9118`). The image
is a client of a zenohd router on the host, reached at 10.0.2.2 over UDP; the host probe
(scripts/host-bench/perf_probe.c, built against zenoh-pico on the host) is a peer of the same router over
TCP. Both arms meet the same router and the same probe.

**The cell.** One arm, threading arm, workload and payload size in one repetition, and one boot. The cell is
the image's command line (QEMU's semihosting arguments, read by the image with `SEMIHOST_GET_CMDLINE`), so one
image runs every cell of its arm. The protocol is the host matrix's (perf/ping, perf/pong, perf/stop,
perf/thr, a sequence number in the first eight bytes):

- **put.** The probe subscribes. The image declares its publisher and waits until it matches the probe's
  subscriber (below), then puts 2,000 samples as fast as the session takes them, congestion control BLOCK. The busy
  instructions are counted over the loop and the 200 ms after it, in which the network stack sends what
  the loop left it.
- **sub.** The image subscribes; once it says READY a host publisher of the same zenoh-pico build
  (scripts/host-bench/paced_pub.c) offers 1,000 samples a second, held to 128,000 bytes of the guest's link
  a second (a sample's payload plus 64 bytes of zenoh, UDP, IPv4 and Ethernet headers): 1,000 samples at 8
  and 64 bytes, 117 at 1,024. From the image's first sample it waits
  500 ms, then counts over a 2,000 ms window. The offer is paced: a publisher that puts as fast as its
  session takes them floods QEMU's user network, which drops what the guest cannot take (the emulator says
  "Slirp: Failed to send packet"), the guest's session starves, the router ends it, and neither arm is
  delivered anything. So the receiving side's throughput is read as the core's capacity, the samples a
  second of its busy time, and not as what a flooded link happened to deliver.
- **Why bytes a second, and not one count.** A run that offered 1,000 samples of 1,024 bytes stopped the
  emulated card for both arms: QEMU could not hand the guest thousands of frames, each guest stack took
  under twenty datagrams, and neither was delivered anything. The card (QEMU's LAN9118 model) takes a frame
  only into the receive FIFO the guest drains, so the limit is the emulated card's and not the backend's:
  a tap backend or a longer queue in front of the card would hold frames longer, not let the guest take
  them faster, and a tap would ask a bridge and privileges of every runner besides. So the offer is the
  rate both arms are carried at, 1,000 samples of 64 bytes, kept in bytes across sizes
  (`--offer-bytes`): the 8- and 64-byte cells are offered what the committed table was read at, and the
  1,024-byte cells a load the card carries. The rate each cell was offered follows from the record's
  `offer_rate` and `offer_bytes`.
- **rtt.** The probe answers perf/ping on perf/pong. The image times 500 round trips after 50, each waited
  for up to 200 ms; in the multi-threaded arm the program sleeps on a semaphore the answer gives, in the
  single-threaded arm it steps the session until the answer comes. A run that loses more than a tenth of
  its round trips is lost.
- **frag-rel and frag-be.** The sub cell at 3,072 bytes, past the 2,048-byte batch both libraries
  advertise, so the router sends each sample in fragments and both rejoin it; the pacer publishes
  reliable in one and best effort in the other (`paced_pub -u`, the unstable API of the host's
  zenoh-pico build). Their heap is the reason they exist: zenoh-pico takes a defragmentation buffer of
  a reliability when that reliability's first fragment comes, and wz reserves its chain buffers when the
  session opens, so the cells that send no fragment compare wz's reservation against a zenoh-pico that
  never took its buffers; these compare the two under the same reassembly. A datagram of the batch is
  past the Ethernet MTU, so the image's stack reassembles IPv4 fragments (`CONFIG_NET_IPV4_FRAGMENT`,
  prj.conf, both arms). `--sizes` does not apply to them.
- **hold.** The frag-rel cell run by a program that first holds, and keeps over the whole cell, every
  payload block the preset holds for a program at once (128 payloads of 48 bytes, 8 of 1,024 and 4 of
  4,096, each the most its block holds past its head) and a config besides the open's
  (`run_hold` of src/main.c; a build assertion ties the counts to arm W's `CONFIG_WZ_LIMIT_HELD_*`).
  Arm W reserves room for what its build says a program holds, whatever the program does, and zenoh-pico
  takes from its heap what the program holds, so this cell reads the two libraries' RAM under the same
  promise. Arm W runs it on an image of its own, of the pico preset's held values
  (`arm_w_preset.conf`, `W-<threads>-preset.elf`); no other cell's program holds them. The
  image's command line says so in the sub workload's last argument (1). No sample is kept: a kept
  sample's payload takes a block of the same pools, all held already. `--sizes` does not apply.

A publisher waits for its match before the first counted put because zenoh-pico's put returns success
and sends nothing while its write filter knows of no subscriber, so a loop started before the probe's
declaration arrived would count puts that went nowhere. The put path that skips the send:

`vendor/zenoh-pico/src/api/api.c` @ `!_z_write_filter_active(&pub->_filter)`

After its workload every image reports every thread's stack high-water mark (Zephyr paints the stacks,
`CONFIG_INIT_STACKS`) and the kernel heap's peak, which both libraries allocate from. Default sizes 8, 64 and
1,024 bytes.

## 2. The figures

| figure | workload | what it is | better | held |
|---|---|---|---|---|
| `instr_per_put` | put | busy instructions over the loop and its tail, per put that returned success | lower | yes |
| `put_msgs_per_s` | put | puts that returned success per second of the guest's clock over the loop | higher | yes |
| `delivered_share` | put | what the probe was handed before the image's end marker, over the puts | higher | no |
| `put_failed` | put | puts that returned an error | lower | no |
| `instr_per_sample` | sub | busy instructions over the window, per sample delivered in it | lower | yes |
| `sub_msgs_per_busy_s` | sub | samples delivered in the window per second of busy time: the most the core could take if receiving were all it did | higher | yes |
| `sub_msgs_per_s`, `sub_bytes_per_s` | sub | samples and payload bytes delivered per second of the window, which is at most the offered rate | higher | no |
| `rtt_p50_instr` | rtt | the median, by nearest rank, of the busy instructions of each counted round trip: what the core ran, awake, from the ping's put to the pong seen | lower | yes |
| `rtt_p90_instr`, `rtt_p99_instr` | rtt | the same at the 90th and 99th percentiles | lower | no |
| `rtt_p50_us`, `rtt_p90_us`, `rtt_p99_us`, `rtt_mean_us`, `rtt_min_us`, `rtt_max_us` | rtt | percentiles of the counted round trips, by nearest rank, microseconds of the guest's clock, the host side's real time with them | lower | no |
| `instr_per_rtt` | rtt | busy instructions over the counted round trips, per round trip attempted | lower | yes |
| `stack_bytes` | every | the sum of every thread's stack high-water mark after the workload | lower | yes |
| `heap_peak_bytes` | every | the kernel heap's peak over the boot | lower | no |
| `ram_bytes` | every | the image's static RAM (every RAM section but Zephyr's `noinit`) plus `heap_peak_bytes` | lower | hold only |
| `ram_bytes` of the image | the image row | the largest `ram_bytes` of a repetition that ran every cell of the run on that threading arm but hold | lower | yes |

The stacks are summed because the two arms run different threads: pico's multi-threaded arm runs a read
task and a lease task beside the program, and wz's runs its read task, so one thread's mark compared with
another's says nothing; the network stack's threads are in both sums alike. The share the probe got of a
put loop is read and not held: a datagram QEMU's user network drops is the network's, and both arms send
into the same one. Read it beside `put_msgs_per_s` before calling a rate a gain. After its loop the image
puts an end marker on perf/end carrying its count, three times 50 ms apart, and the probe says how many
samples it had been handed when the first one came; the marker follows the puts on their one path, so that
count is every put the path delivered, however long the router took. A probe no marker reached leaves the
share unknown, never a count read at the moment the run stopped it.

The RAM a library needs is held, not its heap. Where a reservation lies, the kernel's heap or the image's
own static storage, is the build's choice, and a heap-free open moves every reservation from the one to the
other: held, the heap would read that move as a gain of every byte it moved while the RAM stays the same
(docs/size/steps/mcu-heap-over-pico.md 3.3). So a cell's `ram_bytes` adds the image's static RAM, read from
its ELF at the run (the record's `static_ram_bytes`); `noinit` stays out, since it holds the kernel
heap's pool, the threads' stacks and the network's buffers, configured alike in both arms, whose use the
heap and stack figures read. One image runs every cell, so the RAM it needs is its worst cell's: the row
held is the image's, `<machine>/<threads>/image/worst/ram_bytes`. A cell's own heap and RAM compare the
reservations one library makes at its open with what the other took for that cell alone, so they are
read and not held, but in the hold cell, whose program holds what its image of arm W reserves for.

The values a program holds apart from its session (`CONFIG_WZ_LIMIT_HELD_*`: payloads, samples, replies,
configs, ...) are in arm W's image a number the build states and a pool it reserves, and in zenoh-pico a
heap block each while one is held. So the two images are of the same program only where arm W states what
that program holds: arm_w.conf states one config and one payload, which is all src/main.c holds at once in
every cell but hold. The pico preset states more (a hundred and forty payloads, five samples, ...), the
held-values contract it states, and that reservation is read too and hidden nowhere: the hold cell runs
the image of it against a zenoh-pico whose program holds as much, and every run and every judgement of one
says each image's RAM beside the rows, the preset's among them, compared with nothing
(`image W-st-preset: static RAM ... B`).

## 3. Running it

On a machine with the Zephyr toolchain (the one the Qz lanes use), QEMU, cmake, a C compiler and a zenohd,
through `bx`, on a host chosen at that moment that has them:

```sh
bx --command mcu-speed
bx --artifact target/mcu-speed/runs -- bash scripts/mcu-speed.sh --board mps2/an385 --qemu-machine mps2-an385 --reps 3
```

The declared command (`[commands.mcu-speed]` of bx.toml) is the default matrix, and it brings the run's
directory back from the machine it ran on (its `artifacts`); a run through ad hoc words asks for it with
`--artifact`. Without it the cells' files stay in the machine's slot until the next run takes it, and a
lost cell can then be read only by the lines the run printed.

| argument or variable | default | what it sets |
|---|---|---|
| `--board` | mps2/an385 | the board, one of `BOARDS` in scripts/host-bench/mcu_speed.py |
| `--qemu-machine` | the board's | refused unless it is the board's own machine |
| `--reps` | 3 | repetitions, the least the gate reads |
| `--sizes` | 8,64,1024 | payload sizes, 8 to 1,024 bytes |
| `--no-build` | builds | run the images and probe already under target/mcu-speed; an image whose recorded source (`images/<name>.source`, written when it was built) is not the checkout's is refused by the paths that differ, so a run never reads another commit's image as this one's |
| after `--` | | more options of `mcu_speed.py run` (`--threads`, `--workloads`, `--puts`, `--window-ms`, `--offer-rate`, `--offer-bytes`, `--round-trips`, `--router-log`, ...) |
| `WZ_ZEPHYR_VENV`, `WZ_ZEPHYR_BASE` | under ~/zephyrproject | the Zephyr workspace |
| `WZ_ZENOHD_BIN` | the oracle under the artifact root | the router |

The script builds everything it runs under target/mcu-speed of the artifact root: the host probe (zenoh-pico
from a copy of the submodule, so the submodule is only read), then the images, the four and arm W's two of the preset's held values (`west build -p always`);
it runs the cells and ends with the gate, whose exit is its own. The selftest of the reader and the gate
runs anywhere and builds nothing:

```sh
python3 scripts/host-bench/mcu_speed.py --selftest
```

**How long.** Not measured yet; the first run says. By the parts: the host probe about a minute; each arm P
image a minute or two; the first arm W image the longest, its staticlib built with LTO for the core, and the
second a rebuild of the crate whose feature moved. A run of the default matrix is 2 arms x 2 threading arms
x (3 workloads x 3 sizes + 2 fragmenting workloads) x 3 repetitions = 132 boots: a put or round-trip cell a few seconds, a throughput
cell longer, since its window is 2 s of the guest's clock and a guest kept busy by the probe runs slower
than that in real time.

## 4. Reading a run

A run is left in target/mcu-speed/runs/<UTC time>/ under the artifact root, and target/mcu-speed/last-run
names it:

- mcu-speed.json: the result, schema `wz-mcu-speed/1`;
- report.txt: each arm's medians per threading arm, workload and size, and W over P;
- cells.jsonl: one line per cell, written as each ends;
- r<rep>-<arm>-<threads>-<workload>-<size>.console and .probe: what the image and the probe (or the pacer)
  printed; .qemu-stderr, the emulator's complaints; .pcap, the emulator's dump of the guest's link, both
  ways, each frame cut to its first 128 bytes (QEMU's `filter-dump` on the guest's user network);
- zenohd.log: the router's output, at the filter `--router-log` names: by default errors and the debug
  lines of its unicast links, which say when it ended a session whose lease ran out.

mcu-speed.json holds `record` (the platform the gate checks: board, QEMU machine and core, the -icount shift;
the tree, QEMU's and zenohd's versions, the parameters, each image's static RAM), `metrics` (each figure and which way it is better),
`cells` (each with `status`, and `figures` or `why`) and `summary`.

**Status.** `measured`: the image printed its result and memory lines. `lost`: it did not, and `why` says what
it or the run saw (the image's FAIL line and its reason, no READY in 60 s, no DONE in 300 s, nothing
delivered). `invalid`: QEMU's stderr says it could not hand the guest's card a frame ("Failed to send
packet"), whatever the image printed; the cell measured the emulator and not the stacks, so it counts for
neither arm, and `why` says how many frames and what the guest's stack took and dropped. Such an attempt
is thrown away and the repetition run again (its files under `-a2`, `-a3`, ...), while the cell, an
arm, threading arm, workload and size over all its repetitions, has spare attempts left:
`INVALID_RETRIES` of scripts/host-bench/mcu_speed.py, three, which the matrix's runs need (one attempt in
132 was not carried) and which bounds a host that cannot carry the cell. Every repetition records its
`attempts` and, in `invalid_attempts`, why each thrown-away one was not carried; a repetition still not
carried when the spare attempts are spent stays `invalid`. A `lost` repetition is a result and is not
run again. There is no disturbed cell as on the host: no other work shares the emulated core.

**The layers.** Every cell, measured or not, carries `layers` in cells.jsonl, and the run prints them under
the cell's line (`mcu-speed:   layers ...`): each layer of the samples' path with its own count, in the order
a sample crosses them, so a loss is the first layer whose count falls short of the one before it.

| layer | what counts it |
|---|---|
| `puts`, `samples`, `round_trips` | the image: puts that returned success; every sample its subscriber was handed over the boot (the sub result line's `total`); round trips answered |
| `guest_udp_sent`, `guest_ipv4_sent` | the guest stack's counters of what it sent (the NET line) |
| `wire_out_datagrams` | the dump: UDP datagrams the card sent to the router's port |
| `router_dropped` | the kernel's count of datagrams the router's UDP sockets turned away with a full receive buffer over the cell (the last column of their rows of /proc/<pid>/net/udp) |
| `probe_received`, `probe_total` | what the host probe's subscriber was handed before the image's end marker; and in all, until the run stopped it |
| `pacer_sent` | what the host's publisher put until the run stopped it (`paced_pub -x`) |
| `router_lease_expired` | sessions the router ended because a lease ran out over the cell (its log) |
| `slirp_dropped` | datagrams the kernel turned away at the emulator's own UDP sockets, the user network's side of the router's datagrams to the guest |
| `wire_in_ipv4`, `wire_in_datagrams`, `wire_in_split` | the dump: IPv4 frames to the guest; the router's UDP datagrams, each once, and how many of them came in IPv4 fragments |
| `wire_in_frames`, `wire_in_fragments`, `wire_in_fragments_last`, `wire_in_keepalives`, `wire_in_other` | the dump: what each of those batches begins with, a zenoh frame, a fragment (and whether it ends its chain), a keep-alive or anything else |
| `card_refused` | frames the emulator could not hand the card (its stderr) |
| `guest_link_lost` | IPv4 frames the card took (`wire_in_ipv4` less `card_refused`) that the guest's stack never counted (less `guest_ipv4_recv` and `guest_l2_dropped`); the stack counts a datagram it reassembled once more at IPv4, so each split datagram (`wire_in_split`) is one more expected, and a lost fragment counts itself and the reassembly it broke |
| `guest_l2_dropped` | frames the guest stack's Ethernet layer discarded (the NET line's `processing_error`) |
| `guest_ipv4_recv`, `guest_ipv4_drop`, `guest_udp_recv`, `guest_udp_drop` | the guest stack's counters of what it took and dropped |

The dump sits between the emulator's user network and the card, so it holds the frames the card refused
too: frames on the wire less `card_refused` is what the card took, and what the card took less
`guest_ipv4_recv` and `guest_l2_dropped`, `guest_link_lost`, is what the guest's Ethernet driver dropped
before its stack saw it (it drops a frame it cannot read into a buffer and counts nothing; section 8). A receiving workload's image waits 300 ms after its result or
failure before it reads its stack's counters, and the run stops the publisher on that line, so the
stack's counters and the publisher's count cover the same samples. An unread layer is `?`.

**Where a figure goes.** A run with `-- --trace exec` has QEMU log every block each cell ran
(`<stem>.qemu-trace`), and `python3 scripts/host-bench/mcu_profile.py read` gives the window's
instructions per operation by owner (zenoh-pico, the kernel, the network stack, each wz crate, ...) and by
function; `compare` sets arm W's beside arm P's. A run with `-- --trace alloc` logs the registers at
each entry of the kernel heap's doors, and `mcu_profile.py allocs` gives each allocation with the
program's step it was made in, the place it was asked from and its bytes. Logging slows the guest
against the host's real time, so the gate refuses a traced run: it is read, never held. The pacer keeps
the host's time, so a traced run is offered 20 samples a second unless it states a rate, and a traced
cell whose guest's network refused a frame (its NET line's `processing_error`) is invalid and
refused by the reader: its window would hold the stack's work over frames that never reached the
session. The tool's
header says what each figure is and is not.

**The image's lines.** `MCU-SPEED BOOT` (arm, threading arm), `MCU-SPEED STAGE stage=open` after the open and
`MCU-SPEED STAGE stage=declared` once the workload's entities are declared (the main thread's stack
high-water mark, every thread's summed, and the kernel heap's bytes held and peak so far: read, not held),
`MCU-SPEED READY`, one `MCU-SPEED SPAN at=begin` line per thread with its cycles since boot just before the
measured span and one `MCU-SPEED SPAN at=end` just after it (the difference is which thread ran the span's
busy instructions: read from the console, not held), one `MCU-SPEED RESULT` line of
cycles (the counter's rate is on it), one `MCU-SPEED STACK` line per thread, `MCU-SPEED MEMORY`, then
`MCU-SPEED DONE`, or `MCU-SPEED FAIL why=<reason>`. Nothing is printed while a span is measured. The host turns
cycles into instructions and microseconds with the counter's rate and the -icount shift the run recorded.

## 5. The gate

```sh
python3 scripts/host-bench/mcu_speed.py --gate <run>/mcu-speed.json --table deploy/pico_perf_ceiling_mcu.json
```

A run that recorded no static RAM (one made before the gate held the RAM) is judged with
`--images <dir>`, the directory of the images it ran; images that differ from a run's record are refused.

Every rule is the host matrix's (docs/pico-perf-matrix.md section 5), from the same code
(`perf_matrix.py`'s reading, judge and printing):

- **A row** is one held figure of one cell, keyed `<machine>/<threads>/<workload>/<size>/<figure>`
  (`mps2-an385/st/rtt/64/instr_per_rtt`), or the RAM of one image, keyed
  `<machine>/<threads>/image/worst/ram_bytes`. It reads the COST RATIO, wz's over zenoh-pico's for a figure better
  lower and the reverse for one better higher, so below 1 is wz ahead in every row: the ratio of the medians
  with its bootstrap 95% interval over at least three repetitions of each arm, WIN when the whole interval
  is below 1, LOSS when above, TIE otherwise. An instruction count repeats, so its interval is narrow and
  its verdict clean; a time carries the host side's real time and its interval is as wide as that varied.
- **Any lost repetition of wz fails its rows.** A reference that lost every repetition leaves its rows with
  no ratio, and a row that says so passes while it still does, but only beside three measured repetitions
  of wz: a wz the emulator did not carry leaves the row NOT-MEASURED, whatever the reference did. An invalid repetition is neither arm's: a
  row left with fewer than three measured repetitions of either arm, which takes a cell whose spare attempts
  ran out, is NOT-MEASURED, and the reason names the repetitions the emulator did not carry.
- **The table**, deploy/pico_perf_ceiling_mcu.json: schema `wz-pico-perf-ceiling-mcu/1`, pair W/P, the
  `platform` its rows are read on, a tolerance, and one row per held figure of the default matrix, each
  `{"held": ..., "debt": ...}`: `held` is `{"locked": true}`, `{"ratio_at_most": R}`,
  `{"reference_lost": "..."}` or null, and `debt` the register item a row that is not a WIN is filed under
  (decision D5, `debt-mcu-speed-behind-pico` until a row is split off), which such a row may not leave out. A
  run on another platform is
  refused against it: an instruction count of one core or shift is not another's. Layer C0hb holds the table's
  shape and population (`--check-table`) with the gate's selftest on every hosted run.
- **What it prints:** every row that did not simply pass, the rows to write (a null row filled from the
  reading, a WIN locked, a ratchet tightened), and the rows that are not WIN, largest upper end first: the
  debts, in the order D10 pays them.
- **Exit:** 0 every row held, 1 a row failed (worse than its ratchet, a lock not WIN, a null or missing
  row, a repetition wz lost), 2 an input refused, 3 nothing failed but a row was not measured.

**Filling the table.** A null row fails, so no lane runs the matrix until the table is filled (section 6).
Run the matrix with the defaults and paste the rows the gate prints in the table's shape (each with its
debt) into the table, run the gate again over the same result to see it pass, and commit the table with
the run's record. The twelve rows of the fragmenting cells are the reading of the run of 2026-12-09 on
images built with `--zephyr-queue apply` (section 8), every repetition of all four cells measured for
both libraries: ratchets at that run's upper end, every one a debt. Only such images measure them. The
two image rows are null until the first run the gate reads with the images' static RAM, and the two hold
rows until the first run of the hold workload.
The committed rows are the reading of the run of 2026-11-22: 70 rows, 5 of them WIN, the
rest ratchets at that run's upper end, every one a debt. The eight rows of the 1,024-byte receiving cells
are from a later run at the byte-held offer (117 samples a second), since 1,000 a second stopped the
emulated card: all eight ratchets and debts. Its single-threaded arm kept two measured repetitions of each
library (one of each was invalid), so those four rows hold the largest ratio the two allow, which is
what the bootstrap's upper end is for so few repetitions; the gate reads them NOT-MEASURED until a run
gives three.

## 6. Where it runs

By hand, through `bx` (section 3), until the table is filled from a first good run; Layer C0hb holds the
gate's selftest and the table's population on every hosted run meanwhile. What a run builds is held on
every hosted run already: Layer Qzp builds arm W's two images with `scripts/mcu-speed.sh --images-only
--arms W` (the stack gate of arm W included) and boots the single-threaded one under QEMU against a
zenohd until its `MCU-SPEED READY workload=sub` line, so a change that breaks the pico C ABI's image
fails a hosted run and not the next run of the matrix. Once the table is filled the
matrix can become a hosted lane, unlike the host matrix: what it holds tightest are instruction counts and
memory, which a neighbour on the runner does not move. The job that would carry it is the one that already
provisions the Zephyr toolchain, QEMU and a zenohd for Layer Qza; the lane would ask cmake and a C compiler
besides, and add a row of deploy/zephyr-boards.json for the image, which the board table's gate holds to a
lane that boots its machine.

## 7. What a run is not

- **Not a cycle count.** QEMU models no pipeline, cache, wait state or bus: an instruction is one tick,
  whatever it is. A library that runs fewer instructions wins here; one that runs more but cheaper ones
  (fewer loads from flash, fewer cache misses) would win on silicon and not here. The kit is the witness of
  that, and the lab's compare runs read it.
- **Not the kit's core.** The board is a Cortex-M3 at the emulator's one instruction a nanosecond; the kit is
  a Cortex-M7 at 350 MHz with caches. A ratio is the comparable figure, an absolute is the emulator's.
- **Not a lossless network.** QEMU's user network and the router are the path, and a datagram dropped there
  is lost to both arms alike; the share the probe got says how much. A frame the emulated card refused
  makes the cell invalid (section 4) rather than a loss of either arm.
- **One client, one router, one probe,** UDP unicast, no batching window, payloads under the batch but
  for the two fragmenting cells.

## 8. Where a cell loses samples

Read off the layers of a run of the default matrix at 8 and 3,072 bytes, three repetitions, on one quiet
host, next to the two paired runs before the layers existed, whose put share moved between 0.34 and 1.0 on
the same code while their instruction counts agreed to the fourth digit.

**The put share: when the run read the count.** The instructions per put of those runs were the same, so
the guest sent the same puts; what moved was after the card. The run read the probe's count when it
stopped the probe, half a second after the image said DONE, and the router forwards in real time on the
host the cell shares with QEMU: a router behind the guest by more than that left the rest uncounted.
With the layers, every put cell delivered every put (`puts` = `probe_received`, `router_dropped` and
`slirp_dropped` 0), so nothing on the path dropped them. The count is now read at the image's end marker
(section 2), which no stop of the probe can cut short, and a probe no marker reached leaves the share
unknown.

**The fragmenting cells: the guest's driver drops every full-size frame.** A 3,072-byte sample reaches the
guest as two zenoh fragments, the first in a batch of 2,048 bytes, a datagram the user network sends in two
IPv4 fragments of 1,514 and 610 bytes on the wire, the second a datagram of 1,110 bytes. Every cell, both
arms, both threading arms: the card refused nothing, the guest's IPv4 layer counted two frames per sample
and its bytes received are 610 + 1,110 per sample, so the frame of 1,514 bytes never reached it
(`guest_link_lost` = twice `wire_in_split`, the frame and the reassembly it broke); the first zenoh
fragment is never reassembled and no sample is.
The cause is Zephyr's driver of the card at the pinned revision (drivers/ethernet/eth_smsc911x.c,
`smsc_recv_pkt`): the length the card reports counts the frame check sequence, and the driver asks for a
buffer of that length rounded up to a whole word less the sequence, 1,516 bytes for a 1,514-byte frame;
the allocator caps a packet of no family at the interface's MTU and the Ethernet header, 1,514 bytes
(subsys/net/ip/net_pkt.c, `pkt_buffer_length`), so the driver's last write of the frame fails and it
discards the frame without a count. Any frame of 1,513 or 1,514 bytes is lost so, on the emulator as on a
board with this card, and the first IPv4 fragment of every datagram past the MTU is one. Upstream's main does not have a fix
(read at 584f5160ebfc); patch 0001 of deploy/zephyr-patches reads the frame into a packet of its own
length and the sequence past it. The tree is a choice of the run, `scripts/mcu-speed.sh --zephyr-queue
none|apply`: `none` builds on the provisioned pin, which loses every fragmenting sample, every run;
`apply`, a run's default, builds on the pin with the queue, a tree of its own beside the provisioned one,
which stays the pin for every other lane. The run records which, as `zephyr`, with the queue's digest.
A run of the matrix and Layer Qzp's build of arm W's images (`--images-only`, whose default stays
`none`) so build from different trees.

**The fragmenting cells with the driver fixed: the stack delivered the pieces out of order.** With
patches 0001 and 0002, every split datagram reached the guest's UDP layer (`guest_udp_recv` =
`wire_in_datagrams`, `guest_ipv4_recv` = `wire_in_ipv4` + `wire_in_split`, nothing dropped), yet the
cells took one to ten samples of the hundreds sent, both arms, both threading arms. The user network
hands the guest a sample's three frames at once (the 610-byte fragment and the 1,110-byte datagram after
it arrive in the same microsecond in every dump), so the card's driver queues all three for the stack's
RX thread before it reassembles the first datagram; the stack then feeds the reassembled datagram back
with `net_recv_data()` (subsys/net/ip/ipv4_fragment.c, `reassemble_packet`), which appends it to the
RX queue (subsys/net/ip/net_core.c, `net_queue_rx`), behind the 1,110-byte datagram. The library reads
the sample's last zenoh fragment before its first and drops both; a sample arrives only when the
datagrams happened to come apart in time. Upstream's main does the same (read at db08068f2e68). Patch
0003 queues a reassembled datagram at the head of its traffic class's RX queue, the place of the
fragment that completed it.

**The fragmenting cells with the three patches.** One run of the default matrix at three repetitions,
the pin with the queue of three patches:

| cell (3,072 B) | P measured | W measured | samples a second, both arms | W/P instructions per sample |
|---|---|---|---|---|
| st frag-rel | 3 of 3 | 3 of 3 | about 42 | 1.13 |
| st frag-be | 2 of 3 | 3 of 3 | about 42 | 1.13 |
| mt frag-rel | 3 of 3 | 3 of 3 | about 42 | 1.19 |
| mt frag-be | 3 of 3 | 3 of 3 | about 42 | 1.14 |

Every datagram on the wire reached the guest's UDP layer (`guest_udp_recv` = `wire_in_datagrams`,
`guest_link_lost` 0), and each measured repetition counted all but 0 to 4 of the samples the pacer sent
over the cell. The one repetition not measured is the emulator's: its network could not hand the
guest's card two frames (`card_refused` 2), and the guest dropped nothing; it is no repetition of either
arm, and its rows are not judged on two. On the pin without the queue the same cells lose every sample,
every run.

**The receiving cells: a burst the guest's Ethernet layer never recovered from.** One cell of the
twenty-four lost its window: the guest's IPv4 layer took 78 frames of 3,351 and its Ethernet layer
discarded the rest (`guest_l2_dropped` 3,267). Its publisher had fallen 123 slots behind on the host and
put what it owed at once, so the guest was handed a burst at the start of the window; no other receiving
cell shows a discard. Two defects make that burst permanent. The driver drops a frame it cannot take a
packet for (the receive pool runs out in the burst) by the card's fast-forward of its receive FIFO,
`smsc_discard_pkt`, which the datasheet allows only over four or more DWORDs; and QEMU's model of the card
(hw/net/lan9118.c, the `RX_FFWD` write of `RX_DP_CTRL`) advances the FIFO's head by the frame but never
lowers its count of used words nor clears the frame's remaining size, so after the first fast-forward
every later frame is read from the wrong word. The Ethernet layer then finds no type it knows in what it
reads and drops it (`processing_error`), to the end of the cell. Patch 0002 discards a frame by reading
its words out, which the card does in any size, so no fast-forward is issued; the model's defect stays
QEMU's (a report is drafted in docs/zephyr-upstream-drafts.md) and no longer has a caller. What remains
real time is the publisher's offered load: a host that runs it late still hands the guest a burst, which
the guest now drops in part, counted, and recovers from.

**What the layers leave.** In the receiving cells the frames on the wire are fewer than the samples, since
the router batches samples into one frame; the samples are compared with the publisher's count. The router
says it ended a session whose lease ran out in nearly every cell: an image ends without closing its
session, so the router ends it when its lease runs out, in the cell after.
