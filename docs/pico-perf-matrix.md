# The zenoh-pico C ABI performance matrix

Status: reference, 2026-12-17.

How to run the matrix and how to read it. `scripts/pico-compare.sh perf` measures the pico C ABI on a host: round-trip latency, throughput,
CPU and peak memory, for each transport a pico program opens and with batching off and on, against
zenoh-pico built as the same build and, when the environment names one, against an external library of
the pico API. It writes one machine-readable file per run and judges it by the gate of section 5. This
page says what a run does, how to start one, how to read what it leaves and how the gate holds it. It
holds no figure: a figure enters the repository only from a run that was made, with the run's record
beside it.

## 1. What is measured

**One program, two or three libraries.** `scripts/host-bench/perf_probe.c` uses only the zenoh-pico C
API and is compiled from the same source for each arm:

| arm | library | headers | carries |
|---|---|---|---|
| P | zenoh-pico at the submodule's pin, built as the same build (below) | that build's own (`include` of the export with the `config.h` its CMake generated) | tcp, multicast |
| W | `wz-capi-pico` for zenoh-pico's preset (`configs/zenoh-pico_defconfig`, below) on the engine of the run, in the library's one form (without `std`), built as the size gate builds that form (below) | arm P's headers, the pinned pico's, with the `config.h` of its own feature list (`wz_config.pico_config_header`) in place of P's | tcp, multicast |
| W (program transport) | the same build with `app-transport` | the same, for that feature list | the program transport |
| W (udp) | the same build with `udp-listen` | the same, for that feature list | udp |
| X | an external library of the pico API, named by the environment (below); measured only when named | its own, with its own `config.h` | tcp, udp, multicast |

The program-transport cell and the udp cells are measured on builds of their own because a capability that
is off adds nothing to a build, so the preset's build is the one the other transports are measured on; wz
measures what it carries beyond the preset on the preset with that capability alone.

**A library of the single-threaded arm.** The same program is built against a library of zenoh-pico's
single-threaded arm (`Z_FEATURE_MULTI_THREAD 0`: the single-threaded Windows library, and
zenoh-pico built in that arm as its arm P, which `windows-plan` derives from the package's features). Such a
library starts no task of its own, so the program steps its session with `zp_spin_once`, as zenoh-pico's
single-threaded examples do, and every callback runs inside that call: each wait of a role steps the session
where the multi-threaded build sleeps, ping steps it while it waits for its answer, and pub, which reads
nothing, steps it once a second of its loop to read its peer's keep-alives (`perf_probe.c`, `step_session`,
`idle_ms`, `pub_step`). The roles print the same lines, so a reading of that arm is read as any other.

**The preset.** Arm W carries the capabilities zenoh-pico's own default build has, no more:
`configs/zenoh-pico_defconfig`, generated from the declaration's `upstream_on` and `upstream_off`
(`deploy/wz-config.toml`), resolved as the parity matrix resolves its arm W
(`wz_config.preset_named_features` over `wz_config.pico_bench_configuration`), on the engine of the run.
The crate's default features are the Kconfig defaults, which turn on planes pico's default build has
not (advanced, connectivity, the config policy, the conformance digest, the device requirements, the
unstable API); a ratio read from them charges wz for code pico leaves out. `reference.json` records
the original as `wz_preset`.

**The engine.** Arm W is built on the engine the library for a host is built on, which its profile
`configs/profiles/host-peer-ext-admin.conf` chooses on the global axis `engine`, unless `PICO_CMP_ENGINE`
(`tokio` or `coop`) names the other to compare them. `wz_config.py --bench-engine` is the one place a
bench learns it, and `--bench-cargo-args` and `--bench-config-h` give the build and its header on it: on
the tokio engine the crate's default build, on the cooperative one that build with what selects the
tokio engine left out (`wz_config.coop_features`); a capability asked that the cooperative engine does
not run is refused by name. `reference --engine` records it (`wz_engine` in `reference.json`), the run
carries it into `perf.json` (`record.engine`) and prints it, and the gate refuses a run against a
table filled from the other engine. The other host modes of `scripts/pico-compare.sh` (`rtt`, `thr`,
`nodrop`, `profile`, `tids`, `batch`) build on the same answer and print it with their readings, and
their wz library is zenoh-pico's preset too (`wz_config.py --bench-cargo-args`, `bench_cargo_args`,
`preset_named_features`), each program of it compiled against that build's own `config.h`
(`--bench-config-h`, `target/pico-compare/include-W`).

**The build.** Both arms are zenoh-pico's preset in wz (configs/zenoh-pico_defconfig,
`wz_config.PICO_BENCH_ORIGINAL`; docs/size/win-budget/rss.md section 2.2), not the crate's default features,
which carry planes zenoh-pico's own build has not. `reference` records it (`wz_preset` in
`reference.json`), the run carries it into `perf.json` (`record.preset`; a reading that names none was
made of the crate's default features), and the gate refuses a run against a table filled from another
build (`preset`), as it refuses another engine. A Windows package is planned as the preset only when its
manifest says it is (`preset`, the package `pico_windows_package.py --build OUT --preset zenoh-pico` makes)
and its features and conformance digest are the preset's, which `windows-plan` holds it to (`wz_preset`); a
package of a registered profile is planned as none, with `wz_beyond_preset` and `wz_short_of_preset`.

**The standard library.** Arm W is the library's one form: without `std` (`os-host`,
docs/c-abi-engine-and-memory.md phase P4), the one form
`pico_windows_package.RELEASE_STDLIBS` names, unless `PICO_CMP_STDLIB` (`std` or `nostd`) names the
other to compare them; `perf_matrix.py bench-stdlib` is where a run learns it, and a list of more than
one form makes a run name the one it measures. Its feature list is the cooperative engine's on the
host, `os-host` (`wz_config.preset_named_features`; the Windows package is made by the same engine rule); a capability that turns `std` on is refused by name, and
so is the form without `std` on the tokio engine. `reference --stdlib` records it (`wz_stdlib` in
`reference.json`), the run carries it into `perf.json` (`record.stdlib`; a reading that names none was
made before the field, of a library with `std`), and the gate refuses a run against a table filled from
the other form, as it refuses the other engine.

**Arm W, built as the size gate builds its form.** `perf_matrix.py wz-arm` builds arm W by the plan of the
size gate's case of the same form (`capability_cost_gate.case_build`, `SHAPE_CASES`): without `std` the
case `pico-client-coop-nostd` (profile `capi-nostd`: panics abort, fat LTO; the configuration files that
drop the unwind tables, pack the relative relocations and discard the prebuilt standard crates' unwind
tables at the link; GNU ld through `cc`), with it `pico-client-coop`, on the tokio engine `pico-default`,
each with the bench's feature list in the place of the case's and under the gate's build rule. The library
timed is then built as the library whose size the gate measures. Its headers are arm P's export, the
pinned pico's own, with the `config.h` of its own feature list in place of P's.

**The same build.** Arm P is the build `scripts/lib/capability_cost_gate.py` measures the size of:
every `Z_FEATURE_*` switch the declaration (`deploy/wz-config.toml`) answers is set from that answer
for arm W's features, the preset's (`wz_config.pico_reference`), the rest keep pico's defaults,
Release, shared. `perf_matrix.py reference` asks the gate's own builder for it, so the library timed
here and the library whose size the gate prints are one build, built under the gate's build rule
(`build_env`: no path of the host and the commit's time in its bytes) and found again by the same
key (pin, compiler, switches, and the rule's C flags and epoch). It is linked and compiled as the gate
builds the reference of arm W's form (`capability_cost_gate.reference_build` of the linker arguments arm
W's build is given): by GNU ld and with packed relocations as arm W is, and, for the library without
`std`, its C compiled without unwind tables (`-fno-asynchronous-unwind-tables -fno-unwind-tables`) and
linked with the script that discards what the C runtime's own objects still bring, so neither side of a
ratio carries tables the other does not. `reference.json` records the linker arguments and the C flags
(`reference_link_args`, `reference_cflags`) beside arm W's profile, configuration and linker arguments
(`wz_build`). A switch pico built otherwise than asked is listed in the run's record.

**Arm X, an external library of the pico API.** A library this repository does not hold, such as a
deployment's own build of a library of the pico API, is measured by the same program when the
environment names it, in the way the application-plane oracle lane takes a deployment's party
(`docs/design/app-plane-oracle.md`): the repository holds the mechanism only, and the library, its name, its
paths and its figures stay outside it.

| variable | what it names |
|---|---|
| `WZ_PERF_EXTERNAL_LIB` | the shared library |
| `WZ_PERF_EXTERNAL_INCLUDE` | its include directory: `zenoh-pico.h` and its own `zenoh-pico/config.h` |
| `WZ_PERF_EXTERNAL_CC_ARGS` | optional words added to the probe's compile and link (a library it needs, a define) |
| `WZ_PERF_EXTERNAL_NAME` | optional; a label written in the run's local result file only |
| `WZ_PERF_EXTERNAL_TABLE` | the table of W over X the gate judges by, a file outside the repository (section 5) |

The probe is compiled against those headers and linked against the library where it lies, with its
directory as the run path. The run's record holds the label and the SHA-256 of the library and of its
`config.h`, so a result says which build it timed. With the two first variables unset, or a probe that
did not build against the library (`build-probe-X.log` says why), arm X is NOT-MEASURED with that
reason: the run measures P and W, and the gate prints that arm X was not measured. It never passes in
its place. A variable that names no file, or headers without their `config.h`, is refused before
anything is built. Arm X is asked for udp as wz is: a library that accepts streams only loses those
cells, and the gate records that (section 5).

**The transports**, each in peer mode, on the loopback interface:

| transport | server side | client side |
|---|---|---|
| tcp | listens on `tcp/127.0.0.1:<port>` | connects to it |
| udp | listens on `udp/127.0.0.1:<port>` | connects to it |
| multicast | joins `udp/224.0.0.224:<port>#iface=lo` | joins the same group |
| program | listens on a `tcp/` locator over the program's own transport | dials it over the same |

The program transport is the wz door through which a program gives a session its own network stack
(`zext_transport_*`, declared in `crates/wz-capi-port/include/zext.h`). In the probe it is an
AF_UNIX stream in the abstract namespace, one reading thread per link, and a send that never blocks
(it answers would-block and reports the link writable when the socket has room again). zenoh-pico has
no such door, so arm P's program cells are recorded as not applicable, with that reason, and arm X's
alike.

A pico peer listening on a `udp/` unicast locator binds the socket, but its accept task takes streams
only, so a peer dialling it never completes its handshake: the dialling session's open fails with
-120, the handshake's receive timeout. Arm P's udp cells are therefore recorded as not applicable,
with that reason, as its program cells are. The accept task of a listening pico peer:

`vendor/zenoh-pico/src/transport/unicast/accept.c` @ `_z_tcp_accept(`

zenoh-pico's preset has no `udp/` listener either (`wz-capi-pico`'s `udp-listen`,
`CONFIG_WZ_CAP_UDP_LISTEN=n` in `configs/zenoh-pico_defconfig`), as pico's peer has none, and a build without
it refuses a `udp/` endpoint to listen on: the server side's open fails with -102. Arm W's udp cells therefore
run on a build of their own, the preset with `udp-listen` (`perf_probe_Wudp`, `wz-arm --arm Wudp --features
udp-listen`), as its program cells run on the preset with `app-transport`. The record states that build's
features (`wz_udp_features`), and a record whose udp build has no listener records arm W's udp cells as not
applicable with that reason (`perf_matrix.py` `not_applicable`) rather than losing them. The refusal:

`crates/wz-capi-coop/src/tests.rs` @ `fn a_build_without_the_udp_listener_refuses_a_udp_endpoint_to_listen_on(`

**The workloads**, at each payload size (default 8, 64 and 1024 bytes, each below pico's default
unicast batch of 2048 bytes, so no message is fragmented):

`vendor/zenoh-pico/cmake/feature_config.cmake` @ `set(BATCH_UNICAST_SIZE 2048`


- **rtt.** `pong` answers every sample of `perf/ping` with the same payload on `perf/pong`. `ping`
  puts the payload with a sequence number in its first eight bytes and spins until the answer that
  carries the number arrives, as upstream's `z_ping` waits; a round trip not answered within the
  timeout (default 100 ms) is lost. 20,000 round trips are counted after a 3 s warm-up. A run that
  loses more than a tenth of them stops early and says so.
- **thr.** `pub` puts the payload as fast as the session takes it (congestion control block);
  `sub` counts the samples and payload bytes it is handed. From its first sample `sub` waits the
  warm-up, then reads its count and its CPU at the start and at the end of a 5 s window. `pub` puts
  for the warm-up, the window and 3 s more, and both print the monotonic times of their spans. Then
  `pub` puts an end marker on `perf/end`, three times 50 ms apart, carrying its count of puts that
  answered success, prints its result and keeps its session until it is stopped; `sub` prints how many
  samples it had been handed when the first marker reached it. The runner gives `sub` up to 20 s
  (`DRAIN_S`) after `pub`'s result to hand on its backlog and say so, 2 s on udp and multicast, then
  stops both. On a stream, which carries the marker after every put before it, the two counts are
  equal when every put that answered success was sent: on tcp and the program transport a cell whose
  marker never came, or whose counts differ, is lost (`delivery`), since a put under congestion
  control block on a reliable stream is delivered or refused; on udp and multicast the difference is
  the figure `undelivered`.
- **thr of a reference that loses on a stream.** Throughput is read as RFC 2544 reads it, the highest
  offered rate delivered whole. A run that lost nothing is that rate: a library that holds a put back
  while its link is full offers no more than it delivers. A run of the reference (arm P, or X) that
  lost puts it answered success for on a reliable stream is not that rate, so the cell is read again
  with `pub -r RATE`, which offers RATE puts a second in slots of one millisecond (a slot's puts one
  batch window with batching on) and sleeps between them, so its CPU is the library's. The first rate
  is just under what the lost run delivered a second (or offered, when its subscriber was handed
  nothing), a rate that loses is halved until one stands, and the runs between are bisected to 5
  percent (`nodrop.py`'s resolution), at most 8 runs; a rate stands when its run delivered every put
  and offered the rate (no put failed, at most 102 percent of the loop, at least 98 percent of the
  rate's puts), judged, as its figures are, only while the pinned CPUs were quiet. The cell's figures
  are those of the highest rate that stood, and its record keeps the search (`no_drop`: the rate, what
  the lost run offered and delivered, why it was lost, one line per run). Arm W losing such a put
  stays a lost repetition, which fails its rows. A reference with no rate down to 1/64 of what it
  delivered stays lost, with the search's lines.

**Before the first counted put.** The client side (`ping`, `pub`) declares its publisher one second
after its open, as upstream's `z_pub_thr` does, then waits for a peer, and on tcp, udp and the
program transport until its publisher matches the server side's subscriber
(`z_publisher_get_matching_status`, `perf_probe -M`). The reason is the reference: a zenoh-pico
publisher sends a put only while its write filter knows of a subscriber, and returns success for a
put it did not send, so a loop that starts before the subscriber's declaration arrives counts puts
that went nowhere. The put path that skips the send:

`vendor/zenoh-pico/src/api/api.c` @ `!_z_write_filter_active(&pub->_filter)`

A group of the pico preset carries no declarations and sends every put, so on multicast the client
waits for the peer's JOIN only. Both arms run the same arguments.

**Batching.** With batching off every put leaves as the session sends it. With batching on, `pub`
puts in cycles of one millisecond: each cycle opens a batch window (`zp_batch_start`) and closes it
at its end (`zp_batch_stop`, which sends what the window holds), and a batch that fills inside a cycle
leaves when it fills. `pub` reports the windows it opened as `batch_cycles`. `ping` and `pong` open
and close one window around each put, the close flushing it. A round trip with batching on is
therefore the cost of the window on the path, not a delay waiting for a batch to fill.

The rule is the one both libraries' transmit paths state: a full batch is sent when the next message
does not fit, and a window's remainder when the window is flushed or closed. In zenoh-pico:

`vendor/zenoh-pico/src/transport/common/tx.c` @ `_z_transport_tx_batch_overflow(`

wz's batch window states the same (an overflow drains it, as an express put does). Upstream's
`z_pub_thr` holds one window for its whole loop instead. A run of an earlier version of this probe
that did the same left the reference's subscriber with nothing in its window while the publisher
went on putting, although by its code a full batch should have left; why is not known, and the
cycle does not explain it. The cycle is the shape `scripts/host-bench/paced_pub.c` (`-b`) measured
both libraries in, and it is the same for both arms. A held window remains a question for the
reference, to be answered by a run that holds one, not a figure of this matrix.

## 2. The figures

| figure | workload | what it is | better |
|---|---|---|---|
| `rtt_p50_us`, `rtt_p90_us`, `rtt_p99_us` | rtt | percentiles of the counted round trips, by nearest rank, microseconds | lower |
| `rtt_mean_us`, `rtt_min_us`, `rtt_max_us` | rtt | mean and extremes of the same | lower |
| `round_trips`, `lost` | rtt | round trips counted, and those not answered in the timeout | higher, lower |
| `ping_cpu_ns_per_rtt` | rtt | ping's process CPU from its first put to its last answer, per round trip (warm-up included in both) | lower |
| `pong_cpu_ns_per_rtt` | rtt | pong's process CPU from the first ping to the stop ping sends, per answer | lower |
| `msgs_per_s`, `bytes_per_s` | thr | samples and payload bytes delivered in the window, per second | higher |
| `offered_msgs_per_s`, `put_failed` | thr | the rate pub's puts returned, and the puts that failed | higher, lower |
| `undelivered` | thr | puts that answered success and had not reached sub by pub's end marker; on a stream any is a lost cell instead | lower |
| `cpu_ns_per_msg_pub` | thr | pub's process CPU over its loop, per put | lower |
| `cpu_ns_per_msg_sub` | thr | sub's process CPU over the window, per sample delivered | lower |
| `cpu_ns_per_msg` | thr | the two above, summed: the CPU a delivered message cost both sides | lower |
| `cpu_user_s_*`, `cpu_sys_s_*` | both | each process's whole user and system CPU (`getrusage` of the reaped child), client and server | lower |
| `rss_kib_client`, `rss_kib_server`, `rss_kib` | both | each process's peak resident set, as the program prints it as its last line (VmHWM of `/proc/self/status`), and their sum; the maxrss of the reaped child is not read, since Linux keeps the resident set a process had before its exec as a floor of it, and a child of the runner is a copy of the runner until that exec | lower |
| `vsz_peak_kib_*`, `commit_peak_kib_*` | both | each process's peak of its address space, as it prints it on the same last line: VmPeak on Linux, the peak of its private commit (`PeakPagefileUsage`) on Windows; client, server and their sum, kept only where both sides printed it. Read, not held by any row of a table | lower |
| `vsz_kib_open`, `commit_kib_open` | reserve | what the listener holds of the host once its session is open: its address space (VmSize; on Windows the regions `VirtualQuery` finds reserved or committed) and what the host charges against its commit limit (VmData; on Windows `PrivateUsage`) | lower |
| `vsz_kib`, `commit_kib` | reserve | the same, once the listener lists the cell's links | lower |
| `resident_kib_open`, `resident_kib` | reserve | the listener's resident set at both moments (VmRSS; the working set on Windows): what of a reservation the links touched | lower |
| `library_threads_open`, `library_threads` | reserve | the listener's threads less its main thread and the probe's own (Threads of `/proc/self/status`), on Linux | lower |
| `smaps_<part>_kib`, `smaps_rollup_*` | both, with `PERF_SMAPS=1` | the resident KiB of each part of the two processes (`SMAPS_CLASSES`: the arm's library, libc, the loader, `libgcc_s`, other libraries, the program, the brk heap, the main stack, the anonymous mappings, the kernel's, the rest) and of their `/proc/self/smaps_rollup`, read by each program once its role has run and before its close, so below the peak; each side's mappings are kept in `perf.json` (`smaps_client`, `smaps_server`). Absent from a run that did not ask (docs/size/win-budget/rss.md, cell R0) | lower |
| `reserve_map_client`, `reserve_map_server` | both, with `PERF_RESERVE_MAP=1` | no figure, a reading: what each side's reservation is made of, resident or not (section 3) | |

The process CPU of a figure per round trip or per message is read by the process itself
(`CLOCK_PROCESS_CPUTIME_ID`, all its threads) at the edges of its own span, so time a process spent
waiting before or after the workload is not in it. `ping`'s figure includes its own spin and is the
client's cost, not the library's alone; `pong`'s and the throughput figures are callback- and
loop-driven and carry no spin of the probe's.

## 3. Running it

Every mode that builds is built with the pinned host C compiler (docs/design/pinned-host-cc.md),
which `pico-compare.sh` takes from `scripts/lib/pinned_cc.py` before anything is built; a host
without it is NOT-MEASURED, but for `opcount-pair`, whose two arms are built and counted in one run
by one compiler, the host's own where the pinned one is absent. Readings made before the pin were made with each host's own `cc` and
are read again under the pinned one before a new reading is judged against them.

On a build host, through `bx`, as the other modes of `pico-compare.sh` are run; pc2 is the host with
`perf` enabled, should a run want a profile next to it:

```sh
bx --host pc2 -- bash scripts/pico-compare.sh perf 3 8,64,1024
```

With `PERF_RESERVE_MAP=1` each program also says what its reservation is made of, resident or not: each mapping
`VmData` counts, with its resident part, before the open, at the open and once its role has run, and, of a wz build
with the capability, the parts its library states (`zext_config_get_plan`, `zext_session_get_memory_row`,
`zext_object_pool_get_kind`). On a transport of links the server listens and the client dials, so the two sides
are a listening session beside a dialling one. `perf.json` keeps each reading in its cell, and `report.txt` ends
with the first measured one of each arm on each transport, the mappings of one size together:

```sh
PERF_RESERVE_MAP=1 PICO_CMP_PERF_WORKLOADS=thr PICO_CMP_PERF_TRANSPORTS=tcp bash scripts/pico-compare.sh perf 1 64
```

The two arguments are the repetitions (default 3) and the payload sizes (default `8,64,1024`). The
mode builds everything it runs: the reference (cached by the cost gate's key under the artifact root),
`wz-capi-pico` twice as the size gate builds its form, and the probe three times into `target/pico-compare/perf/bin`. With
`PICO_CMP_NO_BUILD=1` it runs the programs already there, and only when they were built from this tree: a build
writes the digest of the tree it was made from (its commit's tree, its uncommitted changes to tracked files and its
submodules' commits) beside what it built, and a run with `PICO_CMP_NO_BUILD=1` whose tree reads as another digest,
or that finds none (a build of an older script, or one that did not finish), is refused (exit 2) before it measures
anything. The engine and the standard library the build records do not say whose code it is: a slot that built one
branch and is then handed another would otherwise measure the first. The other modes that read an earlier build
(`rtt`, `thr`, `nodrop`, `subprofile`, `opprofile`, `batch`, `fanin`) hold it to the same digest.

**A measured lane.** Every run reads its pinned CPUs idle for `QUIET_S` seconds before its first cell and records
the busiest one's share and the most any one spent in interrupts (`host_quiet`, from `/proc/stat`). Given the word
`sequential` in place of the repetitions (`perf sequential 8,64,1024`, `perf-pair BASE HEAD sequential`), the run
is the one a gated lane stands on, as on Windows (section 6): `perf_matrix.py run --sequential` measures nothing on
a host whose busiest pinned CPU was over the foreign-use limit, runs the cells repetition by repetition, each until
its sequential test stops it (`run_sequential`, up to the rule's most), runs a cell the host disturbed again within
its repetition, and records the rule; its gate is `--measured-lane`, which leaves out the rows of a cell the test
left undecided. The board `pico-linux` (section 7) runs its pair so.

| variable | default | what it sets |
|---|---|---|
| `PICO_CMP_PERF_TRANSPORTS` | `tcp,udp,multicast,program` | the transports |
| `PICO_CMP_PERF_BATCHING` | `off,on` | batching off, on, or both |
| `PICO_CMP_PERF_WORKLOADS` | `rtt,thr` | the workloads; `reserve` adds the reserve cells (section 3.2) |
| `PICO_CMP_PERF_LINKS` | `1,10,limit` | the links a reserve cell holds: counts, and `limit` for the most each arm but P listens for (`run --links`) |
| `PICO_CMP_PERF_CELLS` | unset | only these cells, `<transport>/<off\|on>/<workload>/<size>` comma separated (`run --cells`) |
| `PICO_CMP_PERF_ONLY_DEBTS` | unset | only the cells an earlier run's `perf.json` (a path on the host that runs) did not win (`run --only-debts`) |
| `PICO_CMP_CLIENT_CPUS` | from the topology | the CPUs ping and pub are pinned to |
| `PICO_CMP_SERVER_CPUS` | from the topology | the CPUs pong and sub are pinned to |
| `PICO_CMP_PINGS` | `20000` | the round trips counted per rtt cell |
| `PICO_CMP_PERF_WARMUP_MS` | `3000` | the warm-up of a cell, before its counted part (section 4, where a cell's time goes) |
| `PICO_CMP_PERF_WINDOW_S` | `5` | a throughput cell's window |
| `PICO_CMP_STDLIB` | the library's one form | arm W's standard library, `std` or `nostd` (section 1) |
| `WZ_PERF_EXTERNAL_*` | unset | arm X and its table (section 1, section 5) |

A side whose variable is unset is chosen from the host's topology before anything is built, by the one
rule of every measurement (`scripts/host-bench/cpu_layout.py`, plan `pair`,
docs/design/measurement-cpu-layout.md): two whole physical cores a side, every thread of a core on one
side, the core of CPU 0 left to the system and the runner, cores of more threads first (a hybrid CPU's
performance cores); one core a side on a host with too few for two, two CPUs a side at the least, and a
host with too few is refused with the reason. A side given by hand is checked: online, one the run may
use, off the core of CPU 0, and sharing no CPU and no physical core with the other side. The run prints
the layout (`pico-compare: pinning ...`) and every record carries it (`layout`); `perf_matrix.py lengths`
refuses two runs whose layouts do not compare.

The measurements are declared in `bx.toml` as runs that hold their machine alone (bx RFC
0072): `bx --command pico-perf`, `bx --command pico-perf-tcp` (`PICO_CMP_PERF_TRANSPORTS=tcp`),
`bx --command pico-subprofile`, `bx --command pico-opprofile` (the instructions of one put, get,
declaration and open, `pico-compare.sh opprofile`) and the parity matrix of each family,
`bx --command pico-parity-pico`, `pico-parity-c` and `pico-parity-rust`, with `--host <alias>` to
choose the machine. bx waits until every other run there has ended and admits none after it until it
ends. A measurement started through ad hoc words (`bx -- bash scripts/pico-compare.sh ...`) is not held
alone and shares its machine with whatever runs there: the parity run of 2026-11-25 went that way and
lost most of its timed workloads to CPUs 10 to 42 percent used by something else.

**Picking idle CPUs on a shared host such as pc2.** Other jobs run there, and a cell whose pinned CPUs
were busy is run again and finally lost ("the pinned CPUs were used by something else in 6 runs").
Ask the host which CPUs are busy now, right before the run:

```sh
bx --host pc2 -- python3 scripts/host-bench/cpu_layout.py idle 10 pair
```

It samples `/proc/stat` for 10 seconds, prints each CPU's busy share core by core, and the layout the
rule derives. When a CPU of that layout was busy, it ends with the layout the same rule derives past the
busy cores, as `client=<...> server=<...>`; a run given those CPUs reads a layout of its own, which
compares only with runs of the same layout. Put them in the two variables in front of the run in the
same `bx` call:

```sh
bx --host pc2 -- env PICO_CMP_CLIENT_CPUS=<...> PICO_CMP_SERVER_CPUS=<...> bash scripts/pico-compare.sh perf 3
```

What was idle for ten seconds may not stay idle for the run; the run's own check of every cell is
what decides, and `foreign_share` in each measured cell says what it saw. When many cells are still
lost that way, run at a quieter time, or narrow the run so it ends sooner. On a hybrid CPU the busy
share does not tell a performance core from an efficiency core; both arms run on the same CPUs, so
the comparison stays fair, but the absolute figures belong to the cores named in the record.

A full run is every transport, both batching settings, both workloads and three sizes, for both arms,
three times: 288 cells, of which the 72 of arm P on udp and the program transport are not applicable; arm X
adds as many again, its program cells not applicable. Narrow it with the variables above when a question
needs fewer; the gate then reports the rows the run did not measure (section 5).

**Measuring cells again.** The four axes narrow a run only to a product of them, so the losing cells of a run
are reached by naming them. `PICO_CMP_PERF_CELLS=tcp/on/thr/64,multicast/on/rtt/64` runs exactly those cells,
each with both arms and the repetitions asked; a cell outside the axes the run is given (a size the second
argument leaves out) is refused (exit 64), since a caller who names a cell asks for it.
`PICO_CMP_PERF_ONLY_DEBTS=<run>/perf.json` runs the cells of that earlier run that are not WIN, the meaning of
`verify-once --only-red` for the matrix: each cell one of whose held rows, of W over P and of W over X when that
run measured arm X, read as TIE or LOSS or had no ratio (a repetition wz lost, too few repetitions, a reference
that lost every one), as `debt_cells` of `perf_matrix.py` reads them with the gate's own reading. The axes narrow
those debts (`PICO_CMP_PERF_TRANSPORTS=tcp` re-measures the tcp ones) and the run prints those they left out;
a run that owes nothing measures nothing and exits 0. The two cannot be given together. Either run records what
it was asked for (`selection` in its `perf.json`), and its gate counts the rows of the cells it left out in one
line, not measured, so it exits 3 when every cell it measured held (section 5). The selftest of the reader
and of the gate runs anywhere and builds nothing:

```sh
python3 scripts/host-bench/perf_matrix.py --selftest
```

### 3.1 Instruction counts on any machine

The cells of `opprofile` (what one put, get, declaration or open costs) are counts of instructions, and a
count is not a time: callgrind counts what the program executed, valgrind runs the program's threads one at a
time, and it gives the program a CPUID of its own, one of a few fixed tables chosen by the host's flags. So the
count does not need the measurement machine, and the lanes that wait on one do not wait for it: `bx --command
pico-opcount` (`pico-compare.sh opcount`) runs the same build and the same runs on any machine, held by
nothing but its tools (`needs`: valgrind, callgrind_annotate, cmake, cc), and never takes the measurement
machine from a timed run. The timed measurements, the matrix, the parity and the latency, stay held alone.

What a neighbour can still move is the clock the runs are paced by. Each run spreads its operations over the
same seconds, so that what the session does by the clock (its keep-alives, its lease) is the same in the two
runs whose difference is the cell; an operation that starts a slot or more late stretches its run and breaks
that. `opprofile` reports such a run and keeps its figure, `opcount` runs it again and takes no late run
(NOT-MEASURED after `PICO_CMP_OPPROF_TRIES`). The windows, the get's relay and the declarations are judged by
events already, and so is how far the session's own read task came: an open is closed once that task waits, and
the declarations `declare-recv` is told reach it in one write while it does (`pico-compare.sh`, THE READER AT
REST). What is left to the clock is the time before each run's instant, which a busy machine lengthens and the
session's clock work fills; that is what the tolerance below leaves room for.

With `PICO_CMP_TRANSPORT=multicast` the pair joins a group, and the operations are the put, the get and
`declare-recv`: what a member pays for one query it answers and for one declaration it is told with its
undeclaration. Of a get on a group only the queryable is counted, as the relay that makes the querier's answer one
event is a TCP one (`pico-compare.sh`, A GROUP'S RECORDS).

A count depends on the tree and on the instrument, which each run's `record.txt` names: the C library (its string
functions are chosen by the CPUID the program sees), valgrind and the CPUID class it gives (`valgrind_cpuid`),
the compilers, the kernel and each counted binary's SHA-256. The test that the machine does not matter is two runs
of one tree on two machines, each cell within tolerance:

```sh
bx --command pico-opcount --host <a>
bx --command pico-opcount --host <b>
python3 -I scripts/host-bench/opcount_agree.py target/pico-compare/opcount-last/<a> target/pico-compare/opcount-last/<b>
```

Each run leaves its record, `per-op.tsv`, `waits.tsv` (section 3.3) and report under
`target/pico-compare/opcount-last/<host>/`, which bx brings back (`artifacts`), each machine's beside the others'. The whole run directory, its callgrind files and tables, comes back
too, under `target/pico-compare/last/opprofile/<host>/` (section 7). `opcount_agree.py` refuses two runs whose settings
differ (tree, operations, counts, transport, threads, the get's link; exit 2), prints the instrument of each with
what differs, every cell side by side and W over P in each run, and exits 0 when every cell agrees, 1 when one
does not or only one run has it. Two figures agree within 0.1% of the larger or 0.5 Ir, whichever is more. The
basis: three runs on pc5, held alone, on 2026-12-10, with zenoh-pico's arm the same in each, moved the open by at
most 11.3 in 49,932 Ir (0.023%), the get's queryable by 0.6 and the get by 0.4, and the put and the declarations
not at all; the floor keeps the paced loop's 165 Ir from being judged at a sixth of an instruction. A cell is
read against W/P < 1.0, which a tenth of a percent decides for no cell. Where two machines differ past it, the
instrument they differ in is the first place to look; until two machines agree, the cells of one lane compare
on one machine. The selftest builds nothing:

```sh
python3 scripts/host-bench/opcount_agree.py --selftest
```

### 3.2 What a listener reserves

The reserve cells are asked by name (`PICO_CMP_PERF_WORKLOADS=reserve`) and run on tcp and the program
transport with batching off. A cell's size is the links its listener holds: the probe's `listen` role opens a
peer that listens, prints what the process holds of the host at its open, and prints it again once it lists that
many peers; the runner starts as many `dial` processes on the client side, each one session that dials the
listener and holds its link. The points are those of `PICO_CMP_PERF_LINKS`, `limit` read from each arm's
build (`perf_probe limit`: `ZEXT_LIMIT_MAX_FACES` of a wz build's `config.h`, `Z_LISTEN_MAX_CONNECTION_NB` of
zenoh-pico's) and recorded under `reserve` in `perf.json`; a wz arm's `config.h` is rendered under the limits its
library was built under, its ABI's own preset, so it states the limit the session holds. A point past an arm's
limit is not applicable to that arm (its cell says the limit), so W over P and X over P are read only at the points
both arms hold.

The figures are the library's. Over the program transport the probe runs a thread of its own to accept and one
to read each link; the listen line names those threads and their stacks (`harness_*`), and the address-space and
commit figures are taken less them, so what grows with a link is what the library gave it. A listener's link
buffers that its arena lays at the open show in the open's figures and in `resident_kib` as the links touch them.
No clock gives these figures, so a reserve cell is not run again on a busy host: its first run stands and its
share of the pinned CPUs is recorded.

They are not gated: no row of a table holds a reserve figure, and the summary and `report.txt` carry each arm's
medians, W over P, and, in a run with arm X, W over X and X over P. Arm X built from a package
(`PICO_CMP_PACKAGE_PROFILE`) whose profile turns `app-transport` on gets a probe over the program transport as
well (`perf_probe_Xapp`), so its program cells run:

```sh
PICO_CMP_PACKAGE_PROFILE=host-peer-ext-admin PICO_CMP_PERF_WORKLOADS=reserve PICO_CMP_PERF_BATCHING=off \
    PICO_CMP_PERF_TRANSPORTS=tcp,program bash scripts/pico-compare.sh perf 3
```

The Windows runner reads `commit_peak_kib` on its usage line and runs no reserve cell: its probe has no program
transport, and its plan lists the message workloads alone.

### 3.3 The counts are a ratchet

`deploy/opcount_ratchet.json` holds each count of section 3.1 of wz's (the put, the get and the queryable that
answers it, the four declarations, the open and the paced loop), its waits taken out, to the least it was read at, with
the commit of that reading and its instrument, and one wait beside them. zenoh-pico's figures are not in it: the gap
to them is a goal (section 7), and a goal says nothing when a figure that was already short of it grows. `scripts/lib/opcount_ratchet.py` reads a run against it:

```sh
bx --command pico-opcount          # leaves the run in target/pico-compare/opcount-last/<host>/
python3 scripts/lib/opcount_ratchet.py --judge <run>  # 0 held, 1 a cell rose, 3 a cell could not be judged
python3 scripts/lib/opcount_ratchet.py --write <run>  # a first row, or with --raise a higher one
```

A row goes down with no person. A lane of main that reads a cell below its row keeps a receipt: the figure, the commit,
the instrument and the row it was read below. `scripts/land.sh` carries the receipts of main's runs in the commit of a
round, the landing's filing writes them as rows of `deploy/opcount-ratchet/lowered.json` (`[actions.opcount-file]` of
`bx.toml`, `scripts/lib/opcount_lowered.py`), and from then on a figure is held to the lower one. Nothing else writes
that file. A receipt of a run made by hand takes the same road:

```sh
python3 scripts/lib/opcount_ratchet.py --judge <run> --receipt <file>
python3 scripts/lib/opcount_lowered.py --pend --base origin/main <file>   # names the file to commit
```

A cell above its row past the tolerance of section 3.1 is red. One inside it leaves the row where it was, so a drift
of several landings is held against the figure it began at. A row goes up only by a person's
commit, `--write --raise CELL --reason WHY --owner ID`, the owner an open debt of the store's inventory or a step of
`deploy/size-steps/register`, and `--check` refuses a change whose table holds a higher figure than the one it began
from without that. A raise is a new row, so it ends the lowered one, and a receipt read below the old row does not undo
it.

A figure holds only beside one of the same instrument (valgrind, its CPUID, the C library, the compilers, the probes,
`pico-compare.sh` and the run's settings), and a run of this tree alone under another is not judged. The pair is:

```sh
bash scripts/pico-compare.sh opcount-pair <commit> get     # arm B, the library of <commit>, and W, this tree's
bash scripts/opcount-ratchet.sh get                        # the pairs the rows of a lane need, read and judged
```

`opcount-pair` checks the commit out, builds its library as that tree builds its profile, and reads both libraries in
one run under the same programs with the instrument at hand; zenoh-pico is not run. With
`PICO_CMP_PACKAGE_PROFILE` or `PICO_CMP_PACKAGE_PROFILE_FILE` both arms are the first link of that profile's package,
each made by its own tree's scripts; of a library of one thread the pair reads `put`, `put-batched`, `step` and
`put-step`, the operations `op_probe` does without a task that reads the link.

A program that steps its session pays for each turn, so a pair of a package also reads `step`, one turn of a session
with nothing to read, and `put-step`, a put and the turn after it (`op_probe.c`, THE STEP). With
`PICO_CMP_TRANSPORT=program` its links go over a transport the bench programs supply
(`scripts/host-bench/program_transport.h`), where a put hands its bytes to a call of the program's and not to a socket
of the library's; the operations there are `put,put-step,step,none`, and where named `pair-put,pair-steps`: a put of a
publisher that waits for room and the two turns after it, each counted alone, between two sessions of one process on
one thread, over a stream and a time the program keeps in memory (`scripts/host-bench/node_pair.h`), both opened under
the session profile `PICO_CMP_OPPROF_SESSION_PROFILE` names, where it names one. A library of threads sends on the program's
thread and works on its own: `PICO_CMP_SEPARATE_THREADS=1` gives the line by thread beside the sum.

Each cell is then judged against
what that run read of its row's commit. `opcount-ratchet.sh` is one lane: `get`, `send` (the put and the paced loop) or
`declare` (the declarations and the open). A row written from a pair of another instrument says what that instrument
read at the commit of the row before it (`reread`), so the higher number of another machine is no raise and a raise
hidden behind one is found.

**The waits are taken out.** A session's read task waits for its link at most `Z_CONFIG_SOCKET_TIMEOUT` (100 ms) at a
time, so how often it waited is how long its process lived and how the host scheduled it. `40868c0eee` and
`33a29f80fb` have one library source, and a pair of them on a shared host on 2026-12-13 read the get 10.1 Ir apart, two
thirds of the tolerance: one arm's 200-get run had waited 300 times and the other's 274. So the figure held is the
instructions of an operation outside the wait, which `scripts/lib/opcount_waits.py` reads from the same callgrind
files (`waits.tsv`), and what is taken out is kept beside it: `none/wait`, the instructions of one wait, is a cell like
the others, and each row's `waits`, how many an operation made, is read and judged by nothing. The functions the
figure is made of, by their own instructions, are left beside it (`functions.tsv`), an open is cut in its call, its close and what the read
task did beside them (`parts.tsv`), and what is judged after a landing
prints the largest moves of a cell that rose. Read again so, the
files of that pair and of a third run of the same source on another machine are

| cell | line, B and W, and the other machine | outside the waits | apart |
|---|---|---|---|
| `get/op` | 15,127.2 15,137.3 15,134.1 | 14,840.6 14,843.8 14,841.4 | 3.2 (0.02%) |
| `get/peer` | 13,737.6 13,741.3 13,740.5 | 13,398.0 13,397.6 13,397.1 | 0.8 (0.006%) |

What is left of the get is the turn the read task makes after a wait that found nothing, some 200 instructions, which
callgrind counts in one function with the turns that found a message, so no count of calls tells it apart. The runs are
paced to have as many of them instead: 200 gets in 20 s is one every 100 ms, as long as the wait, so a wait ended by its
time or by the answer as the host had it. The smaller count is 400 for that. A run whose waits are a fixed number was
weighed and is not what is done: the read task is the library's own thread and waits by the clock, its keep-alives too,
and the profile's library takes neither time from a program (`config-document` is not in its preset), so the library
counted would have been another than the one built.

Of the cells other than the get no pair of one source has been read, so the tolerance is not shown to be wider than
the noise of a shared host there. `declare-recv` has 64 operations between its counts, where 370 instructions more in
one run are the whole of it.

The three are Layers Irg, Irs and Ird of `scripts/run-ci.sh`. They gate no landing: the change run of
`nightly.yml` (job `pico-opcount`) asks them at each commit of main whose key moved, and keeps the runs and the
receipts.

## 4. Reading a run

A run is left in `target/pico-compare/perf-runs/host-<UTC time>/` under the artifact root:

- `perf.json`: the result, schema `wz-pico-perf/1`;
- `report.txt`: the summary as text, one block per transport, batching, workload and size;
- `cells.jsonl`: one line per cell, written as each ends, so a run that was stopped is still read;
- `r<rep>-<arm>-<transport>-<b|n>-<workload>-<size>.<role>.out`: what each program printed (`b` with
  batching, `n` without).

`perf.json` holds:

| key | what |
|---|---|
| `schema` | `wz-pico-perf/1` |
| `record` | the tree and whether it had changes, host, kernel, CPU model, thread count, compilers, pinning, sizes, repetitions, round trips, warm-up, window, timeout, the foreign-use limit, start and end time, `builds`: the reference's pin, toolchain, switches, linker arguments and C flags and any switch pico built otherwise, the wz features of both wz builds, arm W's engine (`wz_engine`), standard library (`wz_stdlib`) and the size case it was built as (`wz_build`), `engine` and `stdlib` read from them, and `external`: arm X's `status` (`built` with its label, paths and digests, or `not-measured` with `why`) |
| `metrics` | each figure and which way it is better (`lower` or `higher`) |
| `cells` | every cell: `arm`, `transport`, `batching`, `workload`, `size`, `rep`, `status`, and `figures` and `foreign_share` when measured or `why` when not, and `timing` when it ran (below) |
| `summary` | per transport, batching, workload and size: for each arm the measured and lost repetitions and the median of each figure, `w_over_p`, W's median over P's for each figure both arms have, and `w_over_x` alike when the run has arm X |

**Where a cell's time goes.** Each cell that ran carries `timing`: its whole wall-clock seconds (`wall_s`) and,
for each run of it (a disturbed host's runs again, a reference's runs at a paced rate), the seconds between the
steps the runner takes, named by the step that ended each (`ready_s`, the server side listed; `client_s`, the
ping ended or the publisher said its result; `mark_s`, the subscriber said its mark; `teardown_s`, both sides
stopped), beside what the programs said they spent (`probe_measured_s`, the measured round trips;
`probe_putting_s` and `probe_window_s`, the publisher's putting and the subscriber's window), all on
`CLOCK_MONOTONIC`. `perf_matrix.py phases perf.json` sums them by transport, workload and batching: the server's
start, the client's open and close, the warm-up, the measured part, a publisher's tail past the window, the wait
for the mark, the stop, the runs after the first and the waits between them. It is the table a change of a
cell's length is read from; the length itself (`--warmup-ms`, `--window-s`, `--pings`; `PICO_CMP_PERF_WARMUP_MS`,
`PICO_CMP_PERF_WINDOW_S` and `PICO_CMP_PINGS` through `scripts/pico-compare.sh perf`) changes only on a reading
of the same cells at both lengths that moves no verdict of the gate: `perf_matrix.py lengths LONG SHORT` reads two
such runs, refuses a pair that differs in anything but the length, prints each row's verdict and interval at both
and the interval's width over its point, and exits 1 when the shorter length moved a verdict.

**Status.** `measured`: the cell gave its figures while its CPUs were free. `lost`: it did not, and
`why` says what its programs printed (a transport the arm could not open, no peer in ten seconds, a
throughput window that did not lie inside the publisher's loop, nothing delivered). A lost cell is not
retried: what an arm cannot do it cannot do again. `not-applicable`: the arm has no such transport.

**A throughput cell that delivered nothing** says which side stopped. The publisher reports when it was
first seen to match no subscriber (looked at every 100 ms) and the peers it listed at its end; the
subscriber reports when its count last grew (looked at every 10 ms) and its peers at its end. A
publisher that lost its match or its peer put into nothing, since a zenoh-pico put with no subscriber or
no peer returns success and sends nothing; its put count then runs far past what the link can carry. A
publisher that still matched at its end, beside a subscriber whose count stopped growing, points at the
receiving side. The send path that sends to the peer list only when it is not empty:

`vendor/zenoh-pico/src/transport/common/tx.c` @ `!_z_transport_peer_unicast_slist_is_empty(zn->_tp._transport._unicast._peers)`

**Arm P's throughput on tcp, read from its source.** A run on a build host lost every throughput cell of
arm P on tcp with batching on, and some with it off, with put counts no tcp loopback carries in the time,
while arm P on multicast and arm W on tcp delivered. A zenoh-pico peer gives its stream sockets no
blocking: a peer that dials makes its link's socket non-blocking once the handshake is done, and a
listening peer each socket it accepts:

`vendor/zenoh-pico/src/transport/manager.c` @ `_Z_SET_IF_OK(ret, _z_socket_set_blocking(_z_link_get_socket(zl), false));`

`vendor/zenoh-pico/src/transport/unicast/accept.c` @ `if (_z_socket_set_blocking(&con_socket, false) != _Z_RES_OK) {`

A batch for the peer list is written with one `send` per peer whose result is not looked at, and the put
answers success whatever it was; congestion control block takes the transmit lock and holds nothing else
back:

`vendor/zenoh-pico/src/transport/common/tx.c` @ `_z_link_send_wbuf(ztc->_link, &ztc->_wbuf, &curr_peer->_socket);`

Once the subscriber reads slower than the publisher puts and the socket's send buffer is full, a `send`
writes nothing (the batch is lost and the stream stays whole) or a part of the batch, which the link calls
a failure and does not finish:

`vendor/zenoh-pico/src/link/link.c` @ `if (link_is_streamed && wb != n) {`

A batch cut short leaves the stream inside a message, and what the subscriber reads after it is not what
the publisher wrote: the subscriber drops the peer when it cannot decode it, or waits for a length that
never comes, and the publisher's later puts go to no one. A batch of 2 KiB is far likelier to be cut than
one small message, which is why batching on lost every repetition and off only some, and a group, whose
datagrams are dropped whole, delivered. That is the reference's own transmit path, not the probe's; the
end marker (section 1, thr) makes it a reading: a run of arm P on tcp says how many of its puts answered
success and never arrived, or that its marker never came, and is no rate: a rate credited with puts that
went nowhere is not one. Arm W is held to the same rule: a put it answered success for and did not deliver
on a stream is a repetition wz lost, which fails its rows.

On Windows the send that would block writes nothing, so the batch goes whole and the stream stays
aligned: the reference's subscriber counts to the end of the loop and the run loses a few percent of what
was put. The runs of 2026-11-27 on the Windows host lost every repetition of arm P on tcp at 64 B with
batching on, 194,800 to 1,476,251 of 11.3 to 12.9 million puts, while the subscriber was handed about
1.1 million a second, as many as arm W delivered whole. What is lost is what the publisher put past what
the subscriber reads: a publisher held to a rate the subscriber keeps up with loses nothing. So such a
cell is read at the highest paced rate the reference delivers whole (section 1, thr of a reference that
loses on a stream), which is RFC 2544's throughput and what arm W's own run already is; the lost run is
kept beside it. Only a reference that delivers no paced rate whole down to the search's floor stays a
lost cell (`reference_lost` in the gate's table).

**Validity.** A cell counts only when the CPUs it was pinned to were used by nothing else while it
ran: their busy time (`/proc/stat`) less the CPU of the two processes, over the CPU seconds the cell
had, at most 10 percent (`nodrop.py`'s rule). A disturbed cell is run again, up to six times, and
`foreign_share` records what the accepted run had. A cell disturbed in all six is run once more after
the last repetition (`second_pass` in its record), because a shared host is busy in stretches: in the
run above, nearly every cell of the first repetition was disturbed, far past the limit, and those of
the second were not, which is the host's other runs coming and going, not the first repetition's start,
warm-up or ports. `bx` reserves cores for a run and admits others beside it, while the matrix pins eight
CPUs, so a run on a host other runs share meets them on its pinned CPUs; run it where nothing else is
admitted while it lasts.

**Ratios.** `w_over_p` divides medians. For a figure whose better direction is `lower`, a ratio below
1 is wz ahead; for `higher`, above 1. A ratio of medians is a reading of one run on one host; it is not a
verdict. The verdict is the gate's (section 5): the parity matrix's bootstrap interval
(`scripts/lib/kit_compare.py`) over the run's repetitions. Three repetitions are the least it reads, and
with three the interval is wide: a cell is WIN only when every repetition of wz beats every repetition of
the reference, near enough. More repetitions narrow it.

**What a run is not.** One host, the loopback interface, peer mode, one publisher and one
subscriber. The multicast group is on `lo`; a group on a real interface is not measured here. A
program-transport figure is wz with the probe's stream under it, so it holds the probe's own reading
thread and copies. `ping` copies its payload into a new buffer for each round trip, in both arms
alike. The peak RSS of a process covers its whole life, open and close included. Nothing here is an
MCU's: the same rules held on an emulated MCU, per instruction, are docs/mcu-speed-matrix.md.

## 5. The gate

Every run of `scripts/pico-compare.sh perf` ends by judging itself:

```sh
python3 scripts/host-bench/perf_matrix.py --gate <run>/perf.json --table deploy/pico_perf_ceiling.json
```

and the mode exits with the gate's status. The rule is decision D10 of `docs/upstream-parity.md`: a
ratchet, a lock and a debt loop over every cell, of W over P always and of W over X when the run
measured arm X.

**What a row is.** A row is one figure of one cell: transport, batching, workload, size and figure, keyed
`<transport>/<off|on>/<workload>/<size>/<figure>` (`tcp/off/rtt/8/rtt_p50_us`). The figures held are
`rtt_p50_us`, `rtt_p99_us`, `pong_cpu_ns_per_rtt` and `rss_kib` of a round-trip cell, and
`msgs_per_s`, `cpu_ns_per_msg`, `cpu_ns_per_msg_sub` and `rss_kib` of a throughput cell.
`ping_cpu_ns_per_rtt` is not held, since it holds the probe's own spin while it waits and is the round
trip again. The two sides of `cpu_ns_per_msg` are held as their sum, and the receiving side alone
beside it: in the sum a sender ahead of the reference can hide a receive that costs several times the
reference's.

**What a row reads.** The COST RATIO of the figure: wz's over the reference's for a figure better when
lower, the reference's over wz's for one better when higher (a rate), so that below 1 is wz ahead in
every row. It is the ratio of the medians of each arm's measured repetitions, with the bootstrap 95%
interval of `scripts/lib/kit_compare.py`, and its verdict is D1's: WIN when the whole interval is below 1,
LOSS when it is above, TIE otherwise. A repetition the host disturbed is no repetition. Any other lost
repetition of wz fails the cell's rows: what wz could not do once is a defect, not noise. Fewer than three
measured repetitions of either arm give no interval, and the row is not measured. A reference that lost
every repetition leaves the cell without a ratio.

**The table.** A JSON object: `schema` `wz-pico-perf-ceiling/2`, `pair` (`W/P` or `W/X`), `engine` (the
engine arm W was built on when the rows were filled; required of the W over P table, and a run of
another engine is refused against it), `stdlib` (the standard library arm W was built with, `std` or
`nostd`; required of the W over P table alike, and a run of the other form is refused against it), `preset`
(the build arm W was compared as, `zenoh-pico`; required of the W over P table alike, and a run of another
build is refused against it), `debt` (the debt the rows `record` writes are filed under when they are no lock;
required of the W over P table), `tolerance`, and `rows`, one per row key, each `{"held": H, "debt": D}`. D is
the open debt of the store's inventory a filled row that is no lock is filed under (decision D5;
`scripts/lib/perf_landings.py --check` holds the id to an open debt), null for a lock and a row not filled; a
table of W over X lives outside the repository and may leave it null. H is of four shapes:

| row | holds |
|---|---|
| `{"locked": true}` | the cell is WIN, and only a WIN passes; no tolerance |
| `{"ratio_at_most": R}` | the ratchet: the upper end of the interval may not exceed R times one plus `tolerance` |
| `{"reference_lost": "<why>"}` | the reference lost every repetition when the row was written; passes while it still does |
| `null` | not filled: a failure, whose sentence prints the row this run sets |

A cell the run has and the table has no row for fails: the population cannot grow without a row. A key
written twice, a row of another shape, a filled row of W over P that is no lock and names no debt, or a
tolerance outside `[0, 1)` is refused. A row `record` writes keeps the debt it was filed under, or is filed
under the table's `debt`, and a lock is filed under none.

**What the gate prints.** Every row that did not simply pass, with its sentence; the rows to write, each
replacing the row of its key: a null or missing row filled from the reading (a WIN locked at once, any
other ratio a ratchet at the upper end of its interval rounded up to three decimals), the lock of a
ratcheted row that read a WIN, and the tighter value of a ratchet whose reading came in under it; and the
cells that are not WIN, the largest upper end first: the debts, in the order D10 pays them. Before them it
prints the run's readings of W over P as one line, `perf-gate reading: ` and a JSON document (each row's
reading, the build arm W was, the platform, and the commit, host and start of the run), which the run's log
keeps wherever the run was made. A table moves only by `perf_matrix.py record` of that line (below).

**Exit status.**

| exit | meaning |
|---|---|
| 0 | every row of every pair asked was judged and held |
| 1 | a row failed: worse than its ratchet, a locked cell not WIN, a missing or null row, a repetition wz lost, a reference that measures a cell its row says it lost, or arm X measured with no table of it |
| 2 | an input was refused: the result or a table unreadable or malformed, or a table of W over X inside the repository |
| 3 | nothing failed, but something asked was not measured: a row the run did not measure (a narrowed run, or one of a selection of cells, whose rows outside it are counted in one line), too few repetitions, or arm X |

**W over P.** The table is committed: `deploy/pico_perf_ceiling.json`. Its rows are exactly the rows of
the default matrix (every transport arm P has, both batchings, both workloads, sizes 8, 64 and 1024), which
Layer C0hb holds (`perf_matrix.py --check-table`) with the gate's selftest, on every hosted run and, as a presubmit
lane, before any branch that moves it lands. Its rows
are null until `record` writes them from the log of a run on a quiet host (below).

**One table per platform.** A run on Windows is judged against a table of its own, never this one (section 6):
the reading and the table each state their platform, and the gate refuses a pair that differ. Both committed
tables are of the library's one form (`stdlib` `nostd`): a run of the library with `std`
(`PICO_CMP_STDLIB=std`) compares the two forms and is judged against a table of its own, outside these.

**W over X.** The table holds the external library's figures, so it lives outside the repository: the gate
reads it from `--external-table` or `WZ_PERF_EXTERNAL_TABLE`, and refuses one inside this checkout or the
main checkout of a worktree. A run that measured arm X is judged against it; with no table named, or the
file not there yet, the gate fails and prints the whole table the run writes, to be kept where the
variable points. A run that did not measure arm X prints `W/X: NOT-MEASURED` and why; it exits 3 unless
`--without-external` says the question is W over P alone. `pico-compare.sh perf` passes that flag when
`WZ_PERF_EXTERNAL_LIB` is unset, so the repository's runs, which have no external library, are judged on
W over P and still print that arm X was not measured; with the variable set, an arm X that did not build
exits 3.

**Filling the table.** On a quiet host, all transports, both batchings, both workloads, the default sizes,
at least three repetitions:

```sh
bx --host <quiet host> -- env PICO_CMP_CLIENT_CPUS=<...> PICO_CMP_SERVER_CPUS=<...> \
    bash scripts/pico-compare.sh perf 3
```

The gate fails on the null rows and prints its reading line. Then, in the tree to commit from:

```sh
python3 scripts/host-bench/perf_matrix.py record <the run's log>
```

writes the rows that run sets into the committed table of its platform (`--table` names another): a null row
filled from its reading, a WIN locked, a ratchet read under tightened, a cell the reference lost and now
measures given its ratio; no row is loosened, and a row the run failed is left as it was (exit 1). The table
names the run that wrote it (`filled`: its commit, start, host and how many rows). A reading of another
platform, engine, standard library or build than the table's, of a tree with changes, or a log that holds no
reading line or two of them, is refused (exit 2), and so is a reading whose verdict its interval does not give.
Commit the table as `record` wrote it; nothing in it is typed by hand. A run on Windows is recorded the same way
from the log of its gate (section 6). With
`WZ_PERF_EXTERNAL_LIB`, `WZ_PERF_EXTERNAL_INCLUDE` and `WZ_PERF_EXTERNAL_TABLE` set as well, the same run
prints the W over X table to keep outside the repository.

**Where it runs.** Each run of the matrix judges itself, and Layer C0hb holds the gate's selftest and the
committed table's population on every hosted run and before a branch that moves them lands. The matrix itself is not a layer of
`scripts/run-ci.sh`: every layer there is run by the hosted workflow (`scripts/lib/unwired_lane_lint.py`),
and a hosted runner can neither pin two sides of four CPUs that share no core nor keep them free of other
work, which section 4's validity check requires. The host that runs it is one nothing else is admitted to
while it lasts.

## 6. On Windows

The library a Windows program links is the Windows package of the pico C ABI
(`scripts/lib/pico_windows_package.py`, its zip), so the matrix is also run on a Windows
host against that package. The runner there is `scripts/host-bench/windows/perf_matrix.ps1` (Windows
PowerShell 5.1 and the MSVC toolchain; it needs no Python of its own). The plan of a run and its gate are
`perf_matrix.py`'s, made where Python is: in a checkout of the package's commit, as below by hand, or on the
Windows machine that built the packages, which is told the tree by `WZ_BUILD_SOURCE`.

**A run of one commit, by bx.** `bx --command pico-perf-windows-x64` (and `-x86`) is that whole run on a Windows
measurement machine alone (`pico_upstream_windows_run.py --run-perf`): the commit's preset package and its udp
build made there, the plan made of them, the two sides pinned on the cores the runner reads idle (`-Mode
idle-cpus`), the matrix run as a measured lane (`-Sequential`), and `--gate --measured-lane` over it, whose
status is the run's. The run directory comes back under `build/pico-perf-windows-<width>/work/runs`, which is
what the boards of section 7 read. The caller states the tree, as for every Windows command:

```sh
WZ_BUILD_SOURCE="$(python3 scripts/lib/pico_windows_package.py --source --clean)" \
    bx --timeout 8h --artifact build/pico-perf-windows-x64/work/runs --command pico-perf-windows-x64
```

**What is the same.** The program (`perf_probe.c`, whose Windows branches are under `_WIN32` and leave the
Linux build as it was), the cells and their order, the alternation of the arms, the figures, the repetitions,
warm-up, window, round trips and timeout, the validity rule and its second pass, the reading's shape
(`wz-pico-perf/1`) and the gate's rule. The plan carries the figures, the reasons a cell is not applicable and
the rules of a cell from `perf_matrix.py` itself, so the runner states none of its own, the search of a
reference that loses on a stream among them (`no_drop`: the arms, the offered and overrun shares, the
resolution, the floor and the most runs) and the sequential rule of a measured lane (`sequential`). The plan is
of schema `wz-pico-perf-windows-plan/9` and the runner reads no other, so a plan and the runner it is handed
are of one tree. A paced publisher sleeps on a
high-resolution waitable timer; a host without one refuses `-r`.

**A measured lane.** A run a gated lane stands on is run with `-Sequential` and judged with
`perf_matrix.py --gate RESULT --measured-lane`. Before its first cell the runner reads its pinned CPUs idle
for the plan's `quiet_s` seconds and records the busiest share (`host_quiet`); a host whose busiest CPU is over
the foreign-use limit a cell is held to is not quiet, and the run measures nothing on it. The repetitions of a
cell are then not a number chosen beforehand: from the third on, a cell stops once, for every figure it holds,
two of Wald's tests on the pairs of arm W and arm P in one repetition (`scripts/lib/sequential_rates.py`, arm W
the costlier and arm P the costlier) have each reached a verdict, and a cell neither decides runs to the
rule's most repetitions and has no rows. The gate holds the run to the rule: it refuses a run that does not
say its host was quiet, that ran by another rule, or in which a cell ran past the repetition the rule stops it
at or stopped before it. The bootstrap interval still gives a row's verdict; the tests decide only when the
sampling may stop.

**What differs, and why.**

| | Linux | Windows |
|---|---|---|
| arm W | `wz-capi-pico` built by the run in the library's one form, as the size gate builds that form (section 1); its udp cells on the same build with `udp-listen` (`Wudp`) | the package's DLL as built, without `std`; its features are its manifest's, its engine its build statement's and its standard library its manifest's `stdlib`, which `windows-plan` holds its features to; its udp cells on the udp package, the same build with `udp-listen` (`--with udp-listen`), which `windows-plan` holds to the package (`windows_udp_plan`) |
| arm P | pico as the same build as the bench's build, linked and compiled by the size gate's rule for arm W's form | pico as the same build as the package: its switches derived from the package's features by the same rule (`windows-plan`), built by CMake's Visual Studio generator for the package's width (`-A x64`, or `-A Win32` for x86), Release, shared, without examples and tests; the Windows library without `std` keeps its unwind tables (`crates/.cargo/capi-nostd.toml`), so no flag of the Linux rule for that form is added |
| what pico was built as | `reference.json` | `record.builds`: the switches asked, any pico built otherwise, and the CMake cache entries of pico's own options and of the build's type, generator and flags (`reference_cache`) |
| build rule | `build_normalization.py` | none: its words are GCC's |
| probe | `cc -std=gnu11 -O2` | `cl /std:c11 /experimental:c11atomics /O2 /MD` |
| pinning | `taskset` | started suspended, `SetProcessAffinityMask`, resumed |
| clocks | `CLOCK_MONOTONIC`, `CLOCK_PROCESS_CPUTIME_ID` | `QueryPerformanceCounter`, `GetProcessTimes` |
| stopping a side | `SIGTERM` | the named event `Local\perf_probe_stop_<pid>` the program waits on |
| a process's CPU and peak memory | `getrusage` of the reaped child; the peak resident set (VmHWM) the program prints as its last line | `GetProcessTimes` of the ended process; the peak working set the program prints as its last line |
| validity | `/proc/stat`: user, nice, system, steal | per-CPU times (`NtQuerySystemInformation`): kernel less idle, interrupts and DPCs, plus user |
| transports | tcp, udp, multicast on `lo`, the program transport | tcp, udp, multicast on the adapter of the default route; the program transport is not built (its stream in the probe is an AF_UNIX socket in Linux's abstract namespace) and `record.not_measured` says so |
| arm X | when the environment names it | not run |
| a throughput cell's end | `pub` keeps its session until `SIGTERM`; the runner waits for `sub`'s end-marker line (`DRAIN_S`, `MARK_WAIT_S`) | the same, until the stop event, with the waits and the reliable streams the plan states (`drain_s`, `mark_wait_s`, `stream_transports`) |

**Multicast.** The loopback adapter of Windows carries no group, so the group is joined on the adapter of the
default route, named by its GUID (`#iface={...}`, the form both libraries read on Windows); `-GroupInterface`
names another. Before the matrix each arm makes a short round trip on the group. When neither forms it, the host
does not carry a group to its own members there (its adapter, or a firewall that drops the datagrams): multicast
is left out of the run, `record.not_measured.multicast` says why with what each arm printed, and the gate
prints that reason beside the rows it reports not measured. The runner reads and changes no firewall rule.

**The table.** `deploy/pico_perf_ceiling_windows.json`: the rows of the default matrix, as the Linux table,
with `platform` `windows-x64`, the engine `coop`, `stdlib` `nostd` and `preset` `zenoh-pico`, every row null until a run fills it. A reading states
the platform it was made on (`record.platform`; a reading that states none is Linux's, as every one before the
field was) and a table the platform its rows were filled on (`platform`, Linux when absent). The gate judges a
reading only against a table of its own platform and refuses any other (exit 2); without `--table` it reads the
committed table of the reading's platform. Layer C0hb holds the population of every committed table.

**The x86 width.** A package built for `i686-pc-windows-msvc` (`pico_windows_package.py --build OUT --preset
zenoh-pico --arch x86`, and its udp package with `--with udp-listen --arch x86`) is planned as the platform
`windows-x86`: `windows-plan` reads the width off the manifest's target and states the CMake platform arm P is
built for (`Win32`) and the compiler's environment (`vcvars` `x86`), and the runner builds both arms and the
probes as 32-bit programs, which run under the 64-bit system's 32-bit layer, on the first 32 CPUs. Its rows are
`deploy/pico_perf_ceiling_windows_x86.json`, every row null until a run fills it; a reading of one width is
refused against the other width's table, since every kernel entry of a 32-bit program also crosses that layer
(docs/size/win-budget/win-io-structure.md section 6.6).

**A run.** On Linux, in a checkout of the commit the package was built from: `windows-plan` derives arm P's
switches from this tree's declaration, feature table and pinned pico, and refuses a package whose commit differs
from the tree in any of them. Each package's DLL is laid out by the plan of its own build, as arm W is on Linux
(docs/design/rss-parity.md section 7.7): `--build` is given it (`--plan`), and a run on the fleet takes the two that
`bx --command pico-windows-plans` made of the same tree. Arm W is zenoh-pico's preset, as on Linux, so the package is the
`package-windows-preset` artifact of that commit's Platform run (`pico_windows_package.py --build OUT --preset
zenoh-pico --arch x64`: x64, the single library without `std`, the library's one form,
`docs/c-abi-engine-and-memory.md` E7, of configs/zenoh-pico_defconfig alone). Its manifest states `preset`
`zenoh-pico`, and `windows-plan` refuses it unless its features and its build statement's digest are the
preset's, so a plan of it says `wz_preset` `zenoh-pico` and the run's rows are judged against the table. The
profile package (`package-windows`, the profile `host-peer-ext-admin`) runs the same matrix, but its plan states no
preset, the runner says so, and the gate judges no row of it against this table. The preset package runs none of
the examples in its test (they call wz's own doors, which the preset is built without).
Arm W's udp cells run on a second package of the same commit, the preset with `udp-listen`
(`package-windows-preset-udp`, `pico_windows_package.py --build OUT --preset zenoh-pico --with udp-listen --arch
x64`), because the preset has no `udp/` listener (section 1); `windows-plan` takes it beside the preset's package
and refuses it unless it is that build with the listener alone, and the runner builds `perf_probe_Wudp` against it
in a directory of its own (`bin\udp`), beside its own DLL. The profile package has the listener, so it is its own
udp package.

```sh
out=target/perf-win; mkdir -p "$out"
gh run download <platform run id> -n pico-windows-preset-zenoh-pico-x64 -D "$out"
gh run download <platform run id> -n pico-windows-preset-zenoh-pico-with-udp-listen-x64 -D "$out"
zip="$(ls "$out"/wz-capi-pico-*-zenoh-pico-preset-windows-x64-*.zip)"
udp_zip="$(ls "$out"/wz-capi-pico-*-zenoh-pico-preset-with-udp-listen-windows-x64-*.zip)"
python3 scripts/host-bench/perf_matrix.py windows-plan "$zip" "$udp_zip" "$out/plan.json"
git -C vendor/zenoh-pico archive --format=zip --prefix=zenoh-pico/ -o "$PWD/$out/zenoh-pico.zip" HEAD
ssh pc3-win "if not exist C:\wzperf mkdir C:\wzperf"
scp "$out/plan.json" "$out/zenoh-pico.zip" "$zip" "$udp_zip" scripts/host-bench/perf_probe.c \
    scripts/host-bench/windows/perf_matrix.ps1 pc3-win:C:/wzperf/
```

On the Windows host, over ssh (its shell is `cmd`): the idle CPUs first, then the build and the run with the
pinning it printed. `-Mode build` and `-Mode run` do the two halves apart.

```sh
ssh pc3-win "powershell -NoProfile -ExecutionPolicy Bypass -File C:\wzperf\perf_matrix.ps1 -Mode idle-cpus"
ssh pc3-win "powershell -NoProfile -ExecutionPolicy Bypass -File C:\wzperf\perf_matrix.ps1 -Mode all -Plan C:\wzperf\plan.json -PicoSource C:\wzperf\zenoh-pico.zip -Package C:\wzperf\<the zip's name> -UdpPackage C:\wzperf\<the udp zip's name> -Probe C:\wzperf\perf_probe.c -Work C:\wzperf\work -ClientCpus <...> -ServerCpus <...> > C:\wzperf\run.log 2>&1"
```

The run is left in `C:\wzperf\work\runs\windows-<UTC time>` with the files of section 4 (`perf.json`,
`report.txt`, `cells.jsonl`, each program's output, and `preflight-*` for the group's round trips); the build's
logs and `reference.json` are in `C:\wzperf\work`. Fetch the run and judge it:

```sh
ssh pc3-win "dir /b C:\wzperf\work\runs"
scp -r pc3-win:C:/wzperf/work/runs/<run> pc3-win:C:/wzperf/run.log "$out/"
python3 scripts/host-bench/perf_matrix.py --gate "$out/<run>/perf.json" --without-external
```

**The package before (arm B).** A change is read against the package it follows, not against the table: the
table's rows are W over P, and two runs of two packages on two days differ by the host as much as by the change.
So `windows-plan` takes two more packages, the one before the package measured and its udp build, and the run
measures it as a third arm, B, in the same repetitions. `windows-plan` holds it to arm W's build
(`windows_base_plan`): the same target, standard library, preset or profile and features, and the same engine and
digest in its build statement, so the commit's code alone moves between the two arms and arm P, built from arm W's
features, is the reference of both; a package that differs in any of them is refused, and so is a udp package before
that is not the package before with the listener alone. Its commit is another by design, so the tree's derivation
inputs are held to arm W's package only: the plan is made in a checkout of arm W's commit. The runner takes the
two zips as `-BasePackage` and `-BaseUdpPackage`, each held to the plan's digest, compiles the same
`perf_probe.c` against the headers of each (`perf_probe_B`, `perf_probe_Budp`) and keeps each beside its own DLL
(`bin\base`, `bin\base\udp`), since the DLLs have arm W's names. Each repetition starts one arm later than the
one before (P W B, W B P, B P W), so over three repetitions each arm runs in each place once; with two arms that
is the alternation of section 4.

The reading carries arm B's cells, `record.base_package` (the zip's name, digest and commit) and, in its summary
and `report.txt`, B's medians and W over B beside W over P. `--gate` judges W over P as it does any run, and
then prints every row of W over B, udp's among them, read by the same rule (the cost ratio, its interval, WIN, TIE
or LOSS) under a line that counts them (`base_report`). That is a report: no table holds a row of W over B, and
the gate's exit status is the judged pairs' alone. The package measured given again as the package before is the
control: its rows read the host's own spread, and a step's rows are read beside it.

```sh
python3 scripts/host-bench/perf_matrix.py windows-plan "$zip" "$udp_zip" "$out/plan.json" "$base_zip" "$base_udp_zip"
scp "$out/plan.json" "$base_zip" "$base_udp_zip" pc3-win:C:/wzperf/
ssh pc3-win "powershell -NoProfile -ExecutionPolicy Bypass -File C:\wzperf\perf_matrix.ps1 -Mode all -Plan C:\wzperf\plan.json -PicoSource C:\wzperf\zenoh-pico.zip -Package C:\wzperf\<the zip's name> -UdpPackage C:\wzperf\<the udp zip's name> -BasePackage C:\wzperf\<the zip before's name> -BaseUdpPackage C:\wzperf\<the udp zip before's name> -Probe C:\wzperf\perf_probe.c -Work C:\wzperf\work -ClientCpus <...> -ServerCpus <...> -Reps 6 -Transports tcp -Batching off -Workloads rtt -Sizes 8 > C:\wzperf\run.log 2>&1"
python3 scripts/host-bench/perf_matrix.py --gate "$out/<run>/perf.json" --without-external
```

**The host's timer and the counts.** Every run records the host's timer resolution as it starts
(`record.timer_resolution_us`, with the finest and the coarsest, read with `NtQueryTimerResolution`) and its
power plan (`record.power_plan`), and each measured cell the resolution read while its two programs ran
(`timer_resolution_us` of the cell). The gate refuses a reading on Windows that states neither, and one whose
cells of a row read two resolutions (docs/size/win-budget/win-io-structure.md section 6.1). `-Mode count` traces one
cell an arm of the selection with xperf from an elevated shell (the kernel's system-call and thread events and the
Winsock AFD provider) and writes each program's system calls by service, its AFD operations and the messages of
its side to `counts.jsonl`; `perf_matrix.py windows-counts` divides them a message (that document's W0a and
M1). The trace slows the cell, so a count times nothing.

```sh
ssh pc3-win "powershell -NoProfile -ExecutionPolicy Bypass -File C:\wzperf\perf_matrix.ps1 -Mode count -Plan C:\wzperf\plan.json -Work C:\wzperf\work -ClientCpus <...> -ServerCpus <...> -Transports multicast -Workloads thr -Batching off -Sizes 8 -WindowS 2"
scp pc3-win:C:/wzperf/work/runs/<run>/counts.jsonl "$out/"
python3 scripts/host-bench/perf_matrix.py windows-counts "$out/counts.jsonl"
```

A full run is 3 repetitions of tcp, udp and multicast, both batchings, both workloads and three sizes: 216 cells,
of which the 36 of arm P on udp are not applicable, about 180 measured, at some 8 s a round-trip cell and 14 s a
throughput cell, so about 35 minutes with the build, more when cells are disturbed. Filling the table is as in
section 5, with `deploy/pico_perf_ceiling_windows.json` in place of the Linux table.

## 7. Every landing, read after it landed

The matrix, the counts and the other measurements of this page say where one tree stands. Which landing moved
a figure is read after the landings: `scripts/lib/perf_landings.py` reads main's
newest landing against the last reading, board by board, and writes what a landing made worse under its name in
`deploy/perf_landings.json`. It holds no landing and refuses none.

**A board** is one measurement (`BOARDS` in the module; `perf_landings.py --boards` lists them): its bx command,
what its run leaves, and the files that are its instrument. `pico-ir`, the counts of section 3.1, is judged after each
landing by itself (below); `pico-linux` measures each landing beside main before it in one run (arm B, the build
before, from the check set `perf-pair`), the step read as W over B, in a measured lane's run (section 3) whose
undecided cells have no rows.
`mcu` reads the MCU speed matrix (docs/mcu-speed-matrix.md) by its gate's readings, and `ap` the whole AP
superiority matrix by its gate's; `rust-stock` reads the fan-in of large samples as wz's cost over upstream's
zenoh in one run; `c` the parity run of the
zenoh-c family (docs/upstream-parity.md section 5b), each build of the zenoh-c ABI that stands in zenoh-c's place
as its cost over upstream zenoh-c, its fan-in cells of 8 B among them. No board reads the engine swaps
(deploy/engine_swap_perf.json): the builds of each have moved, and its cells not won still name an owner,
which `--check` holds (`OWNED_TABLES`).
`pico-windows-x64` and `pico-windows-x86` read the run of section 6's command of their width, W over P of a
measured lane's cells, from the perf.json it brought back. A run that measured arm X (only where the environment
names one; the Windows runner does not run it) also has W over X as rows of their own, each named by the digest
of the library it measured and by no name of it, so a row is compared only with a run against the same library;
their target, W over X below 1, is the table of W over X outside the repository.

**The counts, after each landing.** bx runs the check set `postsubmit-counts` of `bx.toml` once a landing is on main, so
none waits for it. `perf_landings.py --count-plan` asks for nothing where the library is made from the same files as at the
last landing that passed; else for one pair (`pico-compare.sh opcount-pair`), the library of that landing beside main's,
both built and counted in one run, its trials side by side (`PICO_CMP_OPPROF_TRIALS`). A cell that rose past the
tolerance of section 3.1 is red, with the landing it came in by, found by halving the ones between, and it stays red until
the figure is back or its row of `deploy/opcount_ratchet.json` is raised with a reason and an owner. Beside the cells
the unit says how many lines the library is written in at both landings.

**What is worse.** A count is worse past the tolerance of section 3.1, and only counts of one instrument (the
tools `record.txt` names) are compared. A cost ratio is worse only when its interval lies wholly above the
earlier reading's: the reference of the same run is the control, and intervals that meet are no difference,
never a run again. A repetition wz lost is worse than any figure. Where the newest landing is worse, the
landings between are halved until each worsening is one landing's; one that no half can be given to is written
with `since`, unnamed. A landing that changes a board's instrument begins it anew.

**Goals.** Every figure a measurement read is a row of a board with its baseline, its target and, while it
falls short, the id of the recorded item that pays the gap (`deploy/perf_goals.json`): an open debt of the
store's inventory or a step of `deploy/size-steps/register`. A board judged by a table of its own (the
ceilings of section 5, the MCU, AP and engine swap tables) names that table, whose rows carry their owners: a
held row its `debt`, an engine swap's cell the debt its `loses` mark is filed under. `perf_landings.py
--check` refuses a goal or a row short of its target (a table's: of a WIN; a tie is none) with no owner, or
with one neither register has.

**What is owed** is a stack over the best a figure was read at: a worse landing puts the part both readings prove
on it, a reading proven better takes off the top, whichever landing it is, and a row a person accepted keeps its
part out with the reason.

**What a run leaves** comes back with it: each mode of `pico-compare.sh` copies its run directory to
`target/pico-compare/last/<mode>/<host>/` as it ends, the commands of `bx.toml` name that place as their
`artifacts` (bx RFC 0008, 4.7), and every reading is kept with its log and those files under
`$WZ_PERF_RECEIPTS/<tree>/<board>.files/` on the machine that asked, so a function's instructions are read there
after the build machine's slot is gone. A run made by hand is kept the same way:

```sh
bx --command mcu-speed               # prints its full log's path
python3 scripts/lib/perf_landings.py --keep mcu <commit> <full log>
```

**Running it.** `perf_landings.py` says what it would write; `--write` writes the register for a session to commit.
A commit is measured in a worktree of
its own (`bx-wt new perf-base`, or `$WZ_PERF_BASE_WT`), and the sampled boards on `$WZ_PERF_HOST` (the Windows
boards on `$WZ_PERF_WINDOWS_HOST`) with `$BX_HOST_REASON`; with neither, bx places a run on any measurement
machine of its platform. A Windows board's run is told the tree by `WZ_BUILD_SOURCE`, as above.
