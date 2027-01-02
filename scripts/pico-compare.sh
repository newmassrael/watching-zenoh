#!/usr/bin/env bash
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#
# Same-condition comparison of the wz zenoh-pico C ABI library with zenoh-pico itself, on THIS host.
#
#   scripts/pico-compare.sh rtt [reps]        round trip of the upstream z_ping / z_pong examples; with
#                                             PICO_CMP_RTT_TOOL=perfstat or strace, what one round trip costs each
#                                             side instead, each process under that counter, the two libraries side by
#                                             side (rtt_tool below). Left under target/pico-compare/rtt-runs/host-<time>/
#   scripts/pico-compare.sh thr [reps] [sizes...]
#                                             delivered messages per second of the upstream z_pub_thr / z_sub_thr
#                                             examples, send side and receive side, per payload size; with
#                                             PICO_CMP_THR_TOOL=perfstat or strace, what one delivered message costs
#                                             the publisher putting back to back instead, by system call and event,
#                                             the two libraries side by side (thr_tool below). Left under
#                                             target/pico-compare/thr-runs/host-<time>/
#   scripts/pico-compare.sh nodrop [reps] [sizes]
#                                             the highest rate OFFERED at which nothing is lost (RFC 2544), with
#                                             scripts/host-bench's paced publisher and counting subscriber, which
#                                             are built against each library from the same source: the control
#                                             (pico on both sides) has a number where `thr` has none
#   scripts/pico-compare.sh nodrop-c [reps] [sizes]
#                                             the same search for the zenoh-c family: the benches built against the
#                                             pinned zenoh-c release (variant P) and against wz-capi-c (variant W),
#                                             which is provisioned and built under target/ by the mode itself
#   scripts/pico-compare.sh subprofile [size] [count] [rate]
#                                             where the SUBSCRIBER's time goes, for each library: scripts/host-bench's
#                                             count_sub, fed by its paced_pub, run under `strace -f -c` (the system
#                                             calls of each kind one received message costs), `perf stat` (its
#                                             instructions, cycles, switches, migrations, cache and branch misses),
#                                             `perf record` (the top functions, self and with children) and
#                                             valgrind's callgrind (the exact instructions, in all and by function),
#                                             each counter at two counts over the same seconds so that start and end
#                                             cancel, callgrind's in a window of the connected time beside an idle
#                                             run (subprofile below). Left under
#                                             target/pico-compare/subprofile-runs/host-<time>/ (report.txt,
#                                             record.txt, per-message.tsv, each run's tables and the tools' files); exit
#                                             0 when every leg of both arms was measured, 2 when one was not. The wz
#                                             arm is the library of the default build (see THE WZ ARM OF THE INSTRUCTION
#                                             COUNTS below), PICO_CMP_STDLIB=std naming the other form
#   scripts/pico-compare.sh subprofile-calls <run> [top]
#                                             the calls a received message and a read of the link cost, by function,
#                                             read off the callgrind files an earlier subprofile run left in <run>;
#                                             runs nothing (subprofile_calls below)
#   scripts/pico-compare.sh subprofile-c [size] [count] [rate]
#                                             subprofile's legs for the zenoh-c family: count_sub and paced_pub built
#                                             against zenoh-c's default build and against wz-capi-c for its preset,
#                                             the two libraries `parity c` builds (subprofile-c below)
#   scripts/pico-compare.sh opprofile [ops] [size]
#                                             what ONE OPERATION costs in instructions, for each library, under
#                                             callgrind at two counts so that start and end cancel: put, get with the
#                                             queryable that answers it (counted in a window of the connected time,
#                                             beside an idle run), declare and undeclare of a subscriber, a
#                                             publisher and a queryable, open and close, and the paced loop alone
#                                             (scripts/host-bench/op_probe.c; opprofile below). The wz arm as
#                                             subprofile's. Left under target/pico-compare/opprofile-runs/host-<time>/
#   scripts/pico-compare.sh opcount [ops] [size]
#                                             opprofile's counts on a machine shared with other work: the same runs,
#                                             with a run whose count ended past its time tried again and never
#                                             taken (THE COUNT ON ANY MACHINE, opprofile below); the run's record,
#                                             per-op.tsv, waits.tsv, functions.tsv, parts.tsv and report also left under
#                                             target/pico-compare/opcount-last/<host>/, which
#                                             scripts/host-bench/opcount_agree.py reads two of
#   scripts/pico-compare.sh opcount-pair <commit> [ops] [size]
#                                             opcount over two wz libraries and no zenoh-pico: B, the library of
#                                             <commit>, beside W, this tree's, under the same probes in one run (THE
#                                             PAIR OF COUNTS, opprofile below)
#   scripts/pico-compare.sh selftest          the helpers the modes lean on (selftest below), on no build and no pinning
#   scripts/pico-compare.sh parity <pico|c|rust> [boots] [sizes]
#                                             the host side of the parity matrix (docs/upstream-parity.md section 5b):
#                                             upstream's own example programs (z_put z_sub z_get z_queryable z_pub_thr
#                                             z_sub_thr z_ping z_pong) built from one source against the original, which
#                                             this mode builds from its pinned source with its default switches, and
#                                             against the wz preset configs/<original>_defconfig (for zenoh-c also
#                                             against that preset without its router node, arm C,
#                                             configs/profiles/host-c-peer.conf); run in boots that take turns
#                                             (default 24 of each) by scripts/host-bench/parity.py, and judged
#                                             cell by cell by scripts/lib/kit_compare.py, whose `--format rows` output
#                                             is what deploy/upstream_parity.json holds. The run is left under
#                                             target/pico-compare/parity-runs/host-<family>-<time>/ (its verdict.txt,
#                                             rows.json and record.txt beside the boots), and copied to
#                                             target/pico-compare/last/parity-<family>/<host>/ for a board to read
#   scripts/pico-compare.sh fanin [rounds] [publishers] [size] [hz] [seconds] [block|drop] [pairs]
#                                             several publishers of large samples to one subscriber (defaults 4
#                                             rounds of each arm, 3 publishers of 4,000,000 bytes at 20 Hz for 10 s,
#                                             congestion control block): one program (conformance/host-bench/
#                                             wz_fanin.rs) built over upstream's zenoh (arm P) and with the family
#                                             patched in (W), as `parity
#                                             rust` builds upstream's examples, for the arms [pairs] names, run by
#                                             scripts/host-bench/fanin.py in rounds that alternate the arms over TCP
#                                             loopback; a round is a DEFECT of its arm when a sample arrives corrupt,
#                                             duplicated, reordered or foreign, or, under block, does not arrive.
#                                             Left under target/pico-compare/fanin-runs/host-<time>/ (report.txt,
#                                             rounds.jsonl, record.txt); exit 0 clean, 1 a defect, 2 not run
#   scripts/pico-compare.sh perf [reps] [sizes]
#                                             the performance matrix of the pico ABI (docs/pico-perf-matrix.md):
#                                             round trip p50/p90/p99, throughput in messages and bytes a second,
#                                             CPU and peak RSS, per transport (tcp, udp, multicast, a transport
#                                             the program supplies) and with batching off and on, of one program
#                                             (scripts/host-bench/perf_probe.c) built against wz-capi-pico and
#                                             against zenoh-pico built as the same build (the capability cost
#                                             gate's reference); run by scripts/host-bench/perf_matrix.py, left
#                                             under target/pico-compare/perf-runs/host-<time>/ (perf.json,
#                                             report.txt, cells.jsonl), and judged by its gate against
#                                             deploy/pico_perf_ceiling.json. With WZ_PERF_EXTERNAL_LIB and
#                                             WZ_PERF_EXTERNAL_INCLUDE set, a third arm: the same program
#                                             against that external library of the pico API, judged against
#                                             the table WZ_PERF_EXTERNAL_TABLE names outside the repository.
#                                             wz-capi-pico is built in the package form, without
#                                             `std` unless PICO_CMP_STDLIB=std names the other, as the size
#                                             gate builds that form (perf_matrix.py wz-arm). reps is a count, or
#                                             the word sequential: a measured lane's run (perf_matrix.py run
#                                             --sequential), judged by its gate with --measured-lane
#   scripts/pico-compare.sh perf-arms SRC DIR
#                                             perf's arms P, W, Wapp and Wudp of the commit whose tree is at SRC,
#                                             built into DIR (reference.json, lib-*, include-*, bin/) by that tree's
#                                             own perf_matrix.py in a copy of it, on this tree's engine and standard
#                                             library, their probes this tree's perf_probe.c: made once outside the
#                                             machine that measures them (bx.toml [actions.perf-head-arms]); beside
#                                             them, in DIR/own, the same arms linked by a trace of their own
#                                             (perf_src_own), and DIR/run-text.json naming the layout it had
#   scripts/pico-compare.sh perf-base-arms SRC DIR
#                                             the same build of the commit before, its arm W's three builds named B,
#                                             Bapp and Budp, and DIR/base.json, its reference.json with the commit
#                                             (bx.toml [actions.perf-base-arms])
#   scripts/pico-compare.sh perf-pair BASE HEAD [reps] [sizes]
#                                             the matrix over the arms perf-arms left in HEAD and arm B
#                                             perf-base-arms left in BASE, in one run on one machine, each
#                                             repetition starting one arm later (perf_matrix.py run --base-record),
#                                             then the gate, which reports W over B: what the change from the commit
#                                             before costs, read in one admission of the measuring machine
#                                             (bx.toml [checks.perf-pair]); reps as perf's. Both sides are read by the
#                                             plans of their own builds, and a pair a side of which has none is refused,
#                                             naming the side and why (perf_matrix.py pair_layout). Left under
#                                             target/pico-compare/perf-pair-runs/host-<time>/ and last/perf-pair/<host>/
#   scripts/pico-compare.sh package-plan --first-link LIB --include DIR --out LIST [--store DIR]
#                                             the plan a C library of wz's is linked by on this host
#                                             (docs/design/rss-parity.md section 7.6), one body with arm X's of `perf`
#                                             (package_plan): the probe built against the first link LIB over DIR, the
#                                             headers of that link's own build (zenoh-pico.h and its
#                                             zenoh-pico/config.h, which the build that made LIB has;
#                                             scripts/lib/wz_package.py --first-link builds LIB, this does not), one
#                                             short traced run of it and the plan of that trace (perf_matrix.py
#                                             lay-out-external), kept by its key (run_text.plan_key of LIB's bytes and
#                                             the trace's words) in the --store DIR, else PICO_CMP_RUN_TEXT_STORE, else
#                                             run-text-plans beside LIST, so a first link traced before is not traced
#                                             again; the plan written to LIST and named by the last line. Every path is
#                                             absolute. LIB is an ELF this host runs, as its trace runs here. The
#                                             zenoh-pico reference whose record the traced run reads is built once for
#                                             this tree under target/pico-compare/package-plan/. Exit 0 the plan
#                                             written, 2 refused and why: a word it does not take (a profile or a
#                                             platform among them), a first link this host does not run, headers without
#                                             their config.h, a trace or a plan not had
#   scripts/pico-compare.sh text-faults
#                                             the functions whose native run faulted a page of arm W's code in outside
#                                             the code its run-text list laid out, which the callgrind trace runs too
#                                             slowly to take: the arms built and laid out as `perf` builds them, every
#                                             cell of arm W run once at its own pace with each probe under perf's record
#                                             of its page faults (perf_matrix.py run --fault-trace), read by
#                                             scripts/lib/text_faults.py report. Left under
#                                             target/pico-compare/perf-runs/faults-<time>/ (run/, profiles/); exit 0
#                                             when none lies outside, 1 when one does, 2 refused, 3 none read
#   scripts/pico-compare.sh heap-count [sizes]
#                                             the heap blocks each side of a cell obtained per message, arms P and W:
#                                             the arms built as `perf` builds them, every cell run once with the
#                                             heap shim (scripts/host-bench/heap_peak.c) preloaded into each probe
#                                             (perf_matrix.py run --heap-shim), each cell's figures printed as it
#                                             ends; with PICO_CMP_HEAP_SITES=1 the shim writes where each block
#                                             came from too, and the heap each role held as it ended is printed by
#                                             site (perf_matrix.py heap-sites), and with PICO_CMP_HEAP_WHOLE=<bytes>
#                                             each block of that size by every frame; a run with sites builds the
#                                             arms with frame pointers in target/pico-compare/perf-sites/, the
#                                             chain the shim names a block's callers by. Left under
#                                             target/pico-compare/perf-runs/heap-<time>/ (run/); the exit is
#                                             perf_matrix.py run's, or heap-sites' where the run's was 0
#   scripts/pico-compare.sh batch [sizes] [count]
#                                             the unicast batch size on the wire: zenoh-pico built once per size
#                                             (BATCH_UNICAST_SIZE, default sizes 512,2048,8192) against one
#                                             wz-capi-pico build with `config-document` whose sessions are handed
#                                             each size by their configuration document (`zext/limits`); one program
#                                             (scripts/host-bench/batch_probe.c) puts [count] (1200) samples in a
#                                             batching window through a relay that reads each batch's length off the
#                                             stream; run by scripts/host-bench/batch_control.py, left under
#                                             target/pico-compare/batch-runs/host-<time>/ (batch.json, report.txt),
#                                             exit 0 when every batch of every cell stayed within its size and
#                                             reached it, 1 when one did not, 2 when a cell was not measured
#
# Both sides of every pair are built from the SAME example source: once against the vendored zenoh-pico
# library and once against `libwz_capi_pico`, in place of it. A number printed here is therefore the
# library's, with the example, the host, the pinning and the transport held equal. Peer mode over TCP
# loopback.
#
# Run it on a build host through `bx --host <host> -- bash scripts/pico-compare.sh ...`: the libraries are
# built in that tree, and what the script prints is read from bx's log. The pinning is chosen from the
# host's topology unless it is stated (pin_sides below): two whole physical cores a side, every thread of a
# core on one side, the core of CPU 0 left to the system, and one core a side on a host with too few; a host
# with fewer than that is refused before anything is built. A process is never pinned to one thread of an SMT
# core: a process pinned to a single CPU measured a 2 ms scheduler tick in BOTH libraries.
#
# Environment: PICO_CMP_RTT_TOOL, PICO_CMP_RTT_EVENTS, PICO_CMP_RTT_BASE and PICO_CMP_RTT_PINGS (`rtt`, rtt_tool
# below), PICO_CMP_THR_TOOL, PICO_CMP_THR_EVENTS, PICO_CMP_THR_BASE, PICO_CMP_THR_COUNT, PICO_CMP_THR_BLOCK and
# PICO_CMP_THR_SLACK_S (`thr`, thr_tool below), PICO_CMP_PING_CPUS / PICO_CMP_PONG_CPUS (`rtt`) and
# PICO_CMP_PUB_CPUS / PICO_CMP_SUB_CPUS
# (`thr`, `nodrop`, `nodrop-c`, `profile`, `tids`, `subprofile`, `opprofile`), each unset one from the topology,
# PICO_CMP_WZ_ENV (extra `VAR=value` words put in front of every wz process,
# for example WZ_CAPI_RX_BUSY_POLL_US=10), PICO_CMP_NO_BUILD=1 (use the libraries already built), PICO_CMP_ENGINE
# (`coop`, the pico ABI's one engine, which is also the engine when unset). `rtt`, `thr`, `nodrop`, `profile`,
# `tids`, `perf` and `batch` build the wz library on that engine and print it with their readings;
# `parity` builds each original's preset and `nodrop-c` the zenoh-c family, which have one engine each.
# PICO_CMP_STDLIB (`std` or `nostd`, `perf` only): the standard library the wz library is built
# with, to compare the two; unset, the one package form (perf_matrix.py bench-stdlib).
# PICO_CMP_PACKAGE_PROFILE or PICO_CMP_PACKAGE_PROFILE_FILE (`perf`, perf_package_arm below): arm X is the pico
# library of a package of wz's built by that registered profile (configs/profiles/<id>.conf), or by that file of a
# profile kept outside this tree (a path, a relative one from this tree's root; scripts/lib/profile_input.py, which
# says how a run on another machine is given it), and laid out by a trace of its own run, in place of an
# external library (WZ_PERF_EXTERNAL_LIB, which is then refused); PICO_CMP_PACKAGE_PLATFORM its platform. In
# `subprofile`, `opprofile` and `opcount` the same package is their wz arm (THE PACKAGE ARM, below).
# PICO_CMP_RUN_TEXT (`perf` only, perf_layout below): `own`, or unset, the one layout the matrix's wz arms are linked
# by, the plan of a trace of each arm's own build; `committed`, which asked for the committed list, is refused, as no
# Linux build is linked by it. PICO_CMP_RUN_TEXT_STORE (`perf`, `perf-arms`, `perf-base-arms`, and `package-plan` without
# --store): the directory the plans are kept in by their key.
# PICO_CMP_LEVEL (`speed` or `size`, every mode whose wz library perf_matrix.py builds, by wz-arm or preset-arm:
# `perf`, `parity`, `subprofile`, `opprofile`, `opcount` among them): the level the wz library is built
# at, zenoh-pico staying at its own, to read what a level costs the cells before an image moves to it
# (perf_matrix.py LEVEL_ENV, scripts/lib/capi_library_build.py IMAGES); unset, the level of the image the library
# stands for. Its readings are never a ceiling's row.
# `parity`, `perf` and `package-plan` pin the client side of a pair (z_ping, z_pub_thr, z_put, z_get) to
# PICO_CMP_CLIENT_CPUS and the server side to PICO_CMP_SERVER_CPUS (unset, from the topology: two whole cores a
# side where the host has them, because zenoh-c and zenoh run several threads a process and one SMT pair would
# bind them where it binds pico's one; `package-plan`, which times nothing, both on every CPU of a host with no whole
# core a side); PICO_CMP_PINGS (default 20000), PICO_CMP_WARMUP_S (3) and
# PICO_CMP_WINDOW_S (10) set the round trips and the window of the free-running throughput pair (a diagnostic of
# `parity`, not a cell), and PICO_CMP_NODROP_TRIAL_S (3) the seconds of a trial of parity's no-drop search.
# PICO_CMP_TRANSPORT (`subprofile`, `opprofile`, `opcount`): tcp, the default, or multicast, the transport the pair
# measured runs on (the transport of subprofile and opprofile, below; A GROUP'S RECORDS, the operations of the
# latter there); program, of `opcount-pair` with a package's profile alone, a transport the program supplies
# (THE PROGRAM'S TRANSPORT there). PICO_CMP_WZ_TURN_ON (`subprofile`, `opprofile`): capabilities, comma-separated, the default
# wz arm is built with turned on over its preset (perf_matrix.py preset-arm --turn-on), to read what a build-chosen
# capability saves, or to count an operation the preset has not (adv-put); both arms of `opcount-pair` are built
# with them; refused beside the package arm, whose profile states its own. PICO_CMP_WZ_LIMITS (`rtt`, `thr`,
# `nodrop`, `profile`, `tids`, `subprofile`, `opprofile`, `opcount`, `perf`, `heap-count`, `parity pico`):
# limits, ID=value comma-separated, every wz arm of the pico library the run builds holds over its preset (THE LIMITS
# A RUN STATES, below); refused by every other mode and beside the package arm of `subprofile`, `opprofile` and
# `opcount`; in `perf` a package's arm X holds its profile's own. PICO_CMP_SEPARATE_THREADS=1
# (`opprofile`): the op role's callgrind keeps each thread apart, and its line is read by thread too (THE THREADS, below).
# PICO_CMP_KEYS=N (`subprofile`): the publisher puts on N keys in turn (paced_pub -K: thr/0 to thr/N-1, each its
# own publisher and so its own declared id) and the subscriber takes thr/*, so every message names another key than
# the one before it: the worst shape for a receive that keeps the keys it saw (zenoh-pico keeps Z_RX_CACHE_SIZE,
# 10, of them), which 16 keys reads. Unset or 1, the one key thr.
# PICO_CMP_OPPROF_INCLUSIVE=N (`opprofile`, `opcount`): beside the top functions by their own instructions, the
# top N by the instructions of their calls too (callgrind_annotate --inclusive=yes), which names the body a cost
# is spent under; unset or 0, none.
# PICO_CMP_OPPROF_LINES=N (`opprofile`, `opcount`, `opcount-pair`): after an operation's functions, the N source lines
# with the most of its instructions outside its waits, under the functions they were compiled in
# (scripts/lib/opcount_waits.py --lines), for each arm of wz's own whose run is one file; unset or 0, none.
# PICO_CMP_OPPROF_TOP=N (`opprofile`, `opcount`, `opcount-pair`): how many functions each such table lists by
# their own instructions; unset, 20. One above the functions a run enters lists them all, so that two tables
# add up to the difference of their cells.
# PICO_CMP_OPPROF_TRIALS=N (`opcount`, `opcount-pair`): how many of its trials run at once (THE COUNT ON ANY MACHINE,
# below); unset, one.
# PICO_CMP_STEPS and PICO_CMP_FAN_IN (`parity`): the steps a boot runs and its fan-in steps (parity.py --steps, and
# one --fan-in N:W[:S] per comma-separated item); unset, every step and, for `parity c`, the fan-ins 1:0,4:0,4:1.
#
# What it does NOT show: anything about an MCU, and the cost in CPU of a lower round trip: read the
# per-process CPU separately before claiming a latency win.

set -u

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$root" || exit 2

# THE C COMPILER every arm, probe and reference here is built with: the release the tree pins
# (scripts/lib/pinned_cc.py), first on PATH and named by CC and CXX, so each `cc` below, cmake and
# cargo's link use it, and a reading states the same compiler on every machine. A machine without it
# is NOT-MEASURED, never measured with its own cc. Readings and baselines made before the pin were
# made with the machine's cc and are read again under it. The modes that build nothing do not ask.
# A pair of counts is read by whatever instrument the machine has (THE PAIR OF COUNTS below): both its arms are built
# and counted here with one compiler, no figure of it stands beside another machine's, and record.txt names the
# compiler (cc=). So it takes the pinned one where there is one and this machine's where there is none. So does
# package-plan, which reads no figure: its plan is the order a library built elsewhere runs its own functions in, and
# the compiler here builds the program that calls them. A machine the pin is not laid on (a hosted runner, which makes
# the plans of the Windows packages) has a plan of it all the same.
case "${1:-}" in
    ''|selftest|subprofile-calls|run-text) ;;
    opcount-pair | package-plan)
        if pinned_cc="$(python3 -I "$root/scripts/lib/pinned_cc.py" --exports)"; then
            eval "$pinned_cc"
        else
            echo "pico-compare: what $1 builds is built with this machine's C compiler, $(cc --version | sed -n 1p)"
        fi
        ;;
    *)
        pinned_cc="$(python3 -I "$root/scripts/lib/pinned_cc.py" --exports)" \
            || { echo "pico-compare: NOT-MEASURED, not the pinned C compiler (pinned_cc.py said why above)"; exit 2; }
        eval "$pinned_cc"
        ;;
esac

wz_env="${PICO_CMP_WZ_ENV:-}"

# THE LIMITS A RUN STATES over the preset of the wz library it builds: PICO_CMP_WZ_LIMITS, ID=value words separated
# by commas (LINK_TX_BATCHES=8,LINK_RX_BATCHES=8), each a limit the declaration names, within its range, read by
# the one reader (perf_matrix.py wz-limits) into wz_limits, the NAME=value words a build reads. Every wz arm the run
# builds holds them over its preset, and the config.h its programs are built over states them (limits_header_refusal,
# which refuses one that does not); the run's head names them, and a build of the run records them, so a run with
# PICO_CMP_NO_BUILD=1 reads only a build of the same limits. A WZ_LIMIT_* or WZ_POLICY_* of the environment is refused:
# some arms are built in the environment and others in their preset's alone, so such a value would be measured by one
# mode and silently not by another. The modes whose wz builds do not take the door refuse it (wz_limits_refusal).
wz_limits=()
wz_limits_said=""
for p in $(compgen -e); do
    case "$p" in
        WZ_LIMIT_* | WZ_POLICY_*)
            echo "pico-compare: NOT-MEASURED, $p is set in the environment; state a limit with PICO_CMP_WZ_LIMITS"
            exit 2
            ;;
    esac
done
if [ -n "${PICO_CMP_WZ_LIMITS:-}" ]; then
    wz_limits_said="$(python3 -I "$root/scripts/host-bench/perf_matrix.py" wz-limits)" \
        || { echo "pico-compare: NOT-MEASURED, PICO_CMP_WZ_LIMITS='$PICO_CMP_WZ_LIMITS' was refused (said why above)"; exit 2; }
    read -r -a wz_limits <<<"$wz_limits_said"
fi
# wz_limits_refusal <mode> [family]: why the mode does not take PICO_CMP_WZ_LIMITS, or nothing: its wz builds are
# made where the door does not reach (another ABI's library, or the arms of a tree other than this one).
wz_limits_refusal() {
    [ ${#wz_limits[@]} -gt 0 ] || return 0
    case "$1" in
        rtt | thr | nodrop | profile | tids | subprofile | opprofile | opcount | perf | heap-count) return 0 ;;
        parity) [ "${2:-}" != pico ] || return 0 ;;
    esac
    echo "PICO_CMP_WZ_LIMITS states limits of the pico library's wz arms, which \`${1:-}${2:+ $2}\` does not build"
}
# limits_header_refusal <config.h>: why the config.h a wz arm's programs are built over does not state each limit the
# run states at its value, or nothing (wz_config.py with_wz_limits writes the value of every limit of the build it
# renders): a header that states another value is the header of a build that held the preset's.
limits_header_refusal() {
    local word id
    for word in ${wz_limits[@]+"${wz_limits[@]}"}; do
        id="${word%%=*}"
        id="${id#WZ_LIMIT_}"
        grep -Eq "^#define ZEXT_LIMIT_${id} ${word#*=}( |\$)" "$1" 2>/dev/null \
            || { echo "$1 does not state ZEXT_LIMIT_$id ${word#*=}, which PICO_CMP_WZ_LIMITS states"; return 0; }
    done
}
# built_limits_refusal <file> <what>: why the build <what> PICO_CMP_NO_BUILD=1 reads, its limits recorded in <file>,
# is not a build of the limits this run states, or nothing.
built_limits_refusal() {
    local built
    built="$(cat "$1" 2>/dev/null)" || { echo "$2 records no limits it was built under ($1)"; return 0; }
    [ "$built" = "$wz_limits_said" ] \
        || echo "PICO_CMP_WZ_LIMITS states '$wz_limits_said', and $2 was built under '$built'"
}
why="$(wz_limits_refusal "${1:-}" "${2:-}")"
[ -z "$why" ] || { echo "pico-compare: NOT-MEASURED, $why"; exit 2; }
[ ${#wz_limits[@]} -eq 0 ] \
    || echo "pico-compare: wz limits stated over the preset (PICO_CMP_WZ_LIMITS): $wz_limits_said"

# THE CPUS EACH SIDE OF A PAIR RUNS ON, by the one rule of scripts/host-bench/cpu_layout.py (plan pair). A variable
# that names them is held to them once checked (online, runnable, off the system's core, no CPU or physical core
# shared with the other side); an unset one takes its side from this host's topology. A host the plan does not fit
# is refused here, before anything is built or run, and the layout is printed and carried into each record.txt
# (`layout=`, the record as JSON), so a reading states the CPUs it ran on.
client_cpus=""
server_cpus=""
layout_json=""
# share_cpus <why>: both sides on every CPU this may run on. A count is of instructions, so two sides on the same CPUs read
# what two on their own do; what they lose is time, which opcount judges by itself (THE COUNT ON ANY MACHINE).
share_cpus() {
    client_cpus="$(sed -n 's/^Cpus_allowed_list:[[:space:]]*//p' /proc/self/status)"
    server_cpus="$client_cpus"
    layout_json="none, both sides on every CPU: $1"
    echo "pico-compare: $1; opcount runs both sides on $client_cpus"
}
pin_sides() {
    local client_role="$1" client_var="$2" server_role="$3" server_var="$4" out how harness own=0
    [ "$OPPROF_ANY_MACHINE" = 1 ] && [ -z "${!client_var:-}${!server_var:-}" ] || own=1
    if [ "$own" = 0 ] && [ "$opprof_trials" -gt 1 ]; then
        share_cpus "$opprof_trials trials at once"
        return 0
    fi
    if ! out="$(python3 -I "$root/scripts/host-bench/cpu_layout.py" pair "$client_role:$client_var=${!client_var:-}" \
        "$server_role:$server_var=${!server_var:-}")"; then
        if [ "$own" = 0 ]; then
            share_cpus "no core for each side on this host"
            return 0
        fi
        echo "pico-compare: NOT-MEASURED, no layout on this host (cpu_layout.py said why above)"
        exit 2
    fi
    { read -r client_cpus server_cpus harness; read -r how; read -r layout_json; } <<<"$out"
    echo "pico-compare: pinning $client_var=$client_cpus $server_var=$server_cpus, harness $harness ($how)"
}

# opcount is opprofile read off a machine that other work shares (THE COUNT ON ANY MACHINE, opprofile below): the
# same build, the same runs and the same reading, so every step below takes it as opprofile.
OPPROF_ANY_MACHINE=0
# The arms opprofile runs, the reference first, and the commit arm B is of (THE PAIR OF COUNTS): none but in a pair.
OPPROF_ARMS=(P W)
OPPROF_BASE=""
if [ "${1:-}" = opcount ]; then
    OPPROF_ANY_MACHINE=1
    set -- opprofile "${@:2}"
elif [ "${1:-}" = opcount-pair ]; then
    OPPROF_ANY_MACHINE=1
    OPPROF_ARMS=(B W)
    OPPROF_BASE="$(git rev-parse --verify --quiet "${2:-}^{commit}" || echo "${2:-}")"
    if ! [[ "$OPPROF_BASE" =~ ^[0-9a-f]{40}$ ]]; then
        echo "pico-compare: NOT-MEASURED, opcount-pair pairs this tree with a commit, and '${2:-}' names none"
        exit 2
    fi
    # A setting that makes arm W alone another library pairs two things; PICO_CMP_WZ_TURN_ON and the package's profile
    # are arm B's too (opcount_base_build).
    for pair_setting in PICO_CMP_LEVEL PICO_CMP_STDLIB PICO_CMP_NO_BUILD; do
        if [ -n "${!pair_setting:-}" ] && [ "${!pair_setting}" != 0 ]; then
            echo "pico-compare: NOT-MEASURED, $pair_setting does not go with opcount-pair, whose two arms are built alike and now"
            exit 2
        fi
    done
    set -- opprofile "${@:3}"
fi
ping_cpus=""
pong_cpus=""
pub_cpus=""
sub_cpus=""
# The trials of a count run at once: a run on a machine held alone reads one after another.
OPPROF_TOP="${PICO_CMP_OPPROF_TOP:-20}"
case "$OPPROF_TOP" in
    '' | 0* | *[!0-9]*)
        echo "pico-compare: NOT-MEASURED, PICO_CMP_OPPROF_TOP=$OPPROF_TOP is no number of functions to list"
        exit 2
        ;;
esac
opprof_trials="${PICO_CMP_OPPROF_TRIALS:-1}"
if ! [[ "$opprof_trials" =~ ^[1-9][0-9]*$ ]] || { [ "$OPPROF_ANY_MACHINE" = 0 ] && [ "$opprof_trials" != 1 ]; }; then
    echo "pico-compare: NOT-MEASURED, PICO_CMP_OPPROF_TRIALS=$opprof_trials is no number of trials of opcount or opcount-pair"
    exit 2
fi
case "${1:-}" in
    rtt)
        pin_sides ping PICO_CMP_PING_CPUS pong PICO_CMP_PONG_CPUS
        ping_cpus="$client_cpus"
        pong_cpus="$server_cpus"
        ;;
    thr | nodrop | nodrop-c | profile | tids | subprofile | subprofile-c | opprofile)
        pin_sides pub PICO_CMP_PUB_CPUS sub PICO_CMP_SUB_CPUS
        pub_cpus="$client_cpus"
        sub_cpus="$server_cpus"
        ;;
    parity | perf | perf-pair | text-faults | heap-count)
        pin_sides client PICO_CMP_CLIENT_CPUS server PICO_CMP_SERVER_CPUS
        ;;
    # The traced run places its own sides, together where this host has no cores apart (perf_matrix.py sides_cpus).
    package-plan)
        client_cpus="${PICO_CMP_CLIENT_CPUS:-}"
        server_cpus="${PICO_CMP_SERVER_CPUS:-}"
        ;;
esac

# Products of this checkout, under the artifact root (scripts/lib/artifact-root.sh).
# shellcheck source=scripts/lib/artifact-root.sh
source "$root/scripts/lib/artifact-root.sh"
wz_artifact_root_init "$root" || exit 2
# shellcheck source=scripts/lib/zext-include.sh
source "$root/scripts/lib/zext-include.sh"
zext_include="$(zext_include_of "$root")" || exit 2

examples="$root/vendor/zenoh-pico/examples/unix/c11"
pico_lib="$WZ_ARTIFACTS/target/zenoh-pico-build/lib"
# The wz library of every mode is built in the package profile (Cargo.toml `ship`: fat LTO, one
# codegen unit), so a comparison with the original reads the packaged library and every arm one profile.
wz_profile=ship
wz_lib="$WZ_ARTIFACTS/target/$wz_profile"
# The pico C library is a crate of its own, wz-capi-pico-lib (wz-capi-pico is the ABI's rlib). It has no `std`
# (docs/size/win-budget/std-heap.md, S1) and is built as that library is packaged: the `capi-nostd` profile and its
# configuration, for the host's own target, in a directory of its own. pico_form sets the words and the directory
# of that build.
wz_pico_args=()
wz_pico_lib=""
pico_form() {
    local triple
    triple="$(rustc -vV | sed -n 's/^host: //p')"
    [ -n "$triple" ] || { echo "pico-compare: NOT-MEASURED, rustc named no host target"; exit 2; }
    wz_pico_args=(--profile capi-nostd --config .cargo/capi-nostd.toml --target "$triple")
    wz_pico_lib="$WZ_ARTIFACTS/target/$triple/capi-nostd"
}
out="$WZ_ARTIFACTS/target/pico-compare"
mkdir -p "$out/bin"

# THE BUILD LOCK. Every mode builds into paths that runs of this tree share ($out, the pico and zenoh-c builds under
# target/, the crates' target) and then reads what it built for as long as it measures, so two runs side by side
# would each write a library, a program or a log the other reads. One lock file orders them: a build holds it
# exclusive, and a run holds it shared from the end of its builds to its own end (the processes it starts inherit
# it), so no build writes a path while a run reads it, and runs that read the same build go side by side. A build
# of the libraries and the bench programs is made once for a tree (bench_build, its stamp the tree's commit, its
# uncommitted changes and the settings that choose a build); a mode that builds its own arms into a fresh directory
# (parity, perf, batch, fanin, subprofile-c) builds under the lock every time (bench_build_locked). What
# a run writes goes to a run directory of its own (bench_run_dir).
BUILD_LOCK_FD=""
# bench_lock <-x|-s>: the build lock taken exclusive or shared, waiting for it; converting a held lock is flock(2)'s
# (the old lock let go, then the new one taken), so two runs that both want to build do not wait on each other.
bench_lock() {
    [ -n "$BUILD_LOCK_FD" ] || exec {BUILD_LOCK_FD}>>"$out/.build.lock"
    flock "$1" "$BUILD_LOCK_FD"
}

# bench_tree_digest: what the tree a build is made from holds: its commit's tree, its uncommitted changes to tracked
# files and its submodules' commits.
bench_tree_digest() {
    # A tree git cannot read has no digest to keep: no build of it matches another, nor itself later.
    git -C "$root" rev-parse HEAD >/dev/null 2>&1 || { echo "unread-$$-$(date +%s%N)"; return 0; }
    {
        git -C "$root" rev-parse 'HEAD^{tree}'
        git -C "$root" diff HEAD
        git -C "$root" submodule status 2>/dev/null
    } | sha256sum | cut -d' ' -f1
}

# bench_tree_stamp: what a build is made of: the tree (bench_tree_digest) and the settings that choose a build.
bench_tree_stamp() {
    {
        bench_tree_digest
        echo "engine=${PICO_CMP_ENGINE:-} stdlib=${PICO_CMP_STDLIB:-} external=${WZ_PERF_EXTERNAL_LIB:-}"
        echo "level=${PICO_CMP_LEVEL:-} turned_on=${PICO_CMP_WZ_TURN_ON:-} first_link=${PICO_CMP_FIRST_LINK:-0}"
        echo "limits=${PICO_CMP_WZ_LIMITS:-}"
        echo "package=${PICO_CMP_PACKAGE_PROFILE:-} platform=${PICO_CMP_PACKAGE_PLATFORM:-}"
        # A profile kept outside the tree is in no digest of it: its content chooses the build too.
        echo "package_file=${PICO_CMP_PACKAGE_PROFILE_FILE:-}"
        [ -z "${PICO_CMP_PACKAGE_PROFILE_FILE:-}" ] || sha256sum 2>/dev/null <"$PICO_CMP_PACKAGE_PROFILE_FILE"
    } | sha256sum | cut -d' ' -f1
}

# stamp_tree <file>: the digest of the tree a build was made from, written to <file> once the build has ended, which a
# run with PICO_CMP_NO_BUILD=1 holds against this tree's (stamped_tree). A build removes its file first, so one that
# did not finish leaves none.
stamp_tree() {
    bench_tree_digest >"$1"
}

# stamped_tree <file> <what>: a build PICO_CMP_NO_BUILD=1 reads (<what>, its digest in <file>) refused, the run exiting
# 2, when it was made from another tree than this one or records none (made before the digest was kept, or a build
# that did not finish): the engine and the standard library it records do not say whose code it is.
stamped_tree() {
    local built now
    built="$(cat "$1" 2>/dev/null)"
    now="$(bench_tree_digest)"
    if [ -z "$built" ]; then
        echo "pico-compare: NOT-MEASURED, PICO_CMP_NO_BUILD=1 reads $2, which records no tree it was made from ($1); build it again"
        exit 2
    fi
    if [ "$built" != "$now" ]; then
        echo "pico-compare: NOT-MEASURED, PICO_CMP_NO_BUILD=1 reads $2, made from another tree (digest ${built:0:12}, this tree ${now:0:12}); build it again"
        exit 2
    fi
}

# bench_build <set> <command...>: the build <set> made once for this tree: when its stamp ($out/.built-<set>) is not
# this tree's, the command runs under the lock held exclusive (the stamp looked at again there, as another run may
# have built it meanwhile) and the stamp is written after it; the lock is then held shared. A build that fails exits
# and leaves no stamp. The command runs in this shell, so what it sets is the run's.
bench_build() {
    local set="$1" stamp
    shift
    stamp="$(bench_tree_stamp)"
    bench_lock -s
    [ "$(cat "$out/.built-$set" 2>/dev/null)" != "$stamp" ] || return 0
    bench_lock -x
    if [ "$(cat "$out/.built-$set" 2>/dev/null)" != "$stamp" ]; then
        rm -f "$out/.built-$set"
        "$@"
        echo "$stamp" >"$out/.built-$set"
    fi
    bench_lock -s
}

# bench_build_locked <command...>: a build the command makes afresh every time, under the lock held exclusive; the
# lock is then held shared.
bench_build_locked() {
    bench_lock -x
    "$@"
    bench_lock -s
}

# bench_run_dir <mode>: a run directory of its own, named by the time and this script's process, so two runs that
# start in the same second do not share one; not made here (the readers that take it make it).
bench_run_dir() {
    echo "$out/$1-runs/host-$(date -u +%Y%m%dT%H%M%S)-$$"
}

# bench_keep_last <mode> <run>: when this script ends, however it ends, the files of the run are copied to
# target/pico-compare/last/<mode>/<host>/, emptied first. A run on a build machine leaves its directory in a slot the
# next run takes, so a bx command names that place as its artifact (bx RFC 0008, 4.7) and gets the whole run back,
# its callgrind files and tables too: the time-stamped directory cannot be named before the run, and naming the
# directory of every run would bring back every earlier run the slot still holds.
bench_last_mode="" bench_last_run=""
bench_keep_last() {
    bench_last_mode="$1"
    bench_last_run="$2"
    trap bench_copy_last EXIT
}

bench_copy_last() {
    local last
    [ -n "$bench_last_run" ] && [ -d "$bench_last_run" ] || return 0
    last="$out/last/$bench_last_mode/$(hostname)"
    rm -rf "$last"
    mkdir -p "$last"
    cp -R "$bench_last_run/." "$last/"
    echo "pico-compare: the run's files are also in $last"
}

# bench_log_errors <log>: the first errors <log> holds, each with the lines that follow it, else its last lines. A run
# through bx leaves its logs in the build host's account, where the person reading bx's own log may not reach them, so
# a build that failed says its cause beside the line that names the log.
bench_log_errors() {
    grep -m 5 -A 12 -E '^error' "$1" 2>/dev/null || tail -n 5 "$1" 2>/dev/null
}

# THE TREE AS IT LANDS. A lane declares a change of a C ABI's numbers in a pending record (docs/abi/pending/) and
# commits the files generated from the register as the register states them; the tree that verifies the lane numbers
# its records with `abi_register.py generate` before it builds anything (docs/design/abi-revision-at-landing.md,
# section 6.1). Built as committed, a lane whose record retires a capability is not what lands: the generated table
# still lists the capability live, and a build that turns capability-query on refuses its cfg as a feature the crate
# no longer declares. So every build here is of the tree as that verification numbers it, by the same step.
# abi_derive <tree> [command...]: <tree>'s own abi_register.py numbers <tree>'s pending records in place, the command,
# when given, run first (the build lock taken exclusive, for a tree other runs build from). Nothing runs and nothing
# changes when the tree holds no pending record, or no register (a tree from before it). What it writes is left
# uncommitted. A refusal is said, and returns 1.
abi_derive() {
    local tree="$1" pending said
    shift
    [ -f "$tree/scripts/lib/abi_register.py" ] || return 0
    pending="$(python3 -I -B "$tree/scripts/lib/abi_register.py" --pending 2>&1)" \
        || { echo "pico-compare: the pending ABI records of $tree were not listed: $pending"; return 1; }
    [ -n "$pending" ] || return 0
    pending=${pending//$'\n'/, }
    [ "$#" = 0 ] || "$@"
    said="$(python3 -I -B "$tree/scripts/lib/abi_register.py" generate 2>&1)" \
        || { echo "pico-compare: the pending ABI records of $tree ($pending) were not numbered: $said"; return 1; }
    echo "pico-compare: $tree is built as it lands: its pending ABI records ($pending) numbered, uncommitted ($said)"
}

# Every run reads the shared builds under the lock held shared from here, a run that builds nothing too; a build
# below converts it. The tree is made the one that lands first, under the lock held exclusive, as its builds read what
# that writes.
if [ "${1:-}" != selftest ]; then
    abi_derive "$root" bench_lock -x \
        || { echo "pico-compare: NOT-MEASURED, this tree is not built as it lands (said why above)"; exit 2; }
    bench_lock -s
fi

# The engine the wz library is built on: one answer for every build of it below (`wz_config.py --bench-engine`,
# which reads the package's profile unless PICO_CMP_ENGINE names one), whose cargo words come from the same tool
# (`--bench-cargo-args`), so no mode names an engine of its own. A build leaves the engine in a stamp beside what it
# built; a run with PICO_CMP_NO_BUILD=1 reads the stamp and refuses a PICO_CMP_ENGINE that names another.
wz_engine=""
resolve_wz_engine() {
    # Whatever engine is named, the cargo words name zenoh-pico's preset, which kconfiglib resolves.
    bash scripts/provision-kconfiglib.sh >"$out/build-kconfiglib.log" 2>&1 \
        || { echo "pico-compare: NOT-MEASURED, kconfiglib did not install (see $out/build-kconfiglib.log)"; exit 2; }
    wz_engine="$(python3 -I scripts/lib/wz_config.py --bench-engine ${PICO_CMP_ENGINE:+"$PICO_CMP_ENGINE"})" \
        || { echo "pico-compare: NOT-MEASURED, the engine of the wz library did not resolve"; exit 2; }
    pico_form
}

# wz_cargo_args <features>: the cargo words of the wz library on $wz_engine with <features> (a comma list, empty for
# none) over zenoh-pico's preset (configs/zenoh-pico_defconfig, wz_config.preset_named_features), the build every
# bench of the pico library compares with zenoh-pico.
wz_cargo_args() {
    python3 -I scripts/lib/wz_config.py --bench-cargo-args "$wz_engine" ${1:+"$1"}
}

# stamped_engine <engine>: the engine a build of the library found recorded, held against PICO_CMP_ENGINE.
stamped_engine() {
    wz_engine="${1:-unknown}"
    if [ -n "${PICO_CMP_ENGINE:-}" ] && [ "$PICO_CMP_ENGINE" != "$wz_engine" ]; then
        echo "pico-compare: PICO_CMP_ENGINE=$PICO_CMP_ENGINE, and the library PICO_CMP_NO_BUILD=1 finds is built on the $wz_engine engine" >&2
        exit 2
    fi
    pico_form
}

# build_libraries: the pico library and the wz library on the bench's engine, with the wz library's config.h.
build_libraries() {
    local why
    resolve_wz_engine
    bash scripts/build-zenoh-pico-cli.sh >"$out/build-pico.log" 2>&1 \
        || { echo "pico-compare: NOT-MEASURED, the pico library did not build (see $out/build-pico.log)"; exit 2; }
    wz_args="$(wz_cargo_args "")" \
        || { echo "pico-compare: NOT-MEASURED, no cargo words for the $wz_engine engine"; exit 2; }
    rm -f "$out/wz-engine" "$out/wz-tree" "$out/wz-limits"
    # shellcheck disable=SC2086 # the cargo words are words on purpose
    (cd crates && env ${wz_limits[@]+"${wz_limits[@]}"} cargo build "${wz_pico_args[@]}" -p wz-capi-pico-lib $wz_args) \
        >"$out/build-wz.log" 2>&1 \
        || { echo "pico-compare: NOT-MEASURED, the wz library did not build (see $out/build-wz.log)"; exit 2; }
    rm -rf "$out/include-W"
    mkdir -p "$out/include-W/zenoh-pico"
    env ${wz_limits[@]+"${wz_limits[@]}"} python3 -I scripts/lib/wz_config.py --bench-config-h "$wz_engine" \
        >"$out/include-W/zenoh-pico/config.h" \
        || { echo "pico-compare: NOT-MEASURED, the config.h of the wz library did not render"; exit 2; }
    why="$(limits_header_refusal "$out/include-W/zenoh-pico/config.h")"
    [ -z "$why" ] || { echo "pico-compare: NOT-MEASURED, $why"; exit 2; }
    printf '%s\n' "$wz_limits_said" >"$out/wz-limits"
    echo "$wz_engine" >"$out/wz-engine"
    stamp_tree "$out/wz-tree"
}

# The modes that run the pico family's examples and benches against build_libraries' libraries name themselves
# here and in the build of those programs below; every other mode builds its own arms or none.
if [ "${PICO_CMP_NO_BUILD:-0}" != 1 ]; then
    case "${1:-}" in
        rtt | thr | nodrop | profile | tids) bench_build libraries build_libraries ;;
    esac
fi
# A program of the wz arm finds the config.h of the library it links before the pico build's: against another
# config.h it allocates the option structs of another build.
wz_include=()
case "${1:-}" in
    rtt | thr | nodrop | profile | tids)
        if [ "${PICO_CMP_NO_BUILD:-0}" = 1 ]; then
            stamped_tree "$out/wz-tree" "the libraries under $out"
            why="$(built_limits_refusal "$out/wz-limits" "the wz library under $out")"
            [ -z "$why" ] || { echo "pico-compare: NOT-MEASURED, $why"; exit 2; }
        fi
        [ -n "$wz_engine" ] || stamped_engine "$(cat "$out/wz-engine" 2>/dev/null)"
        [ -f "$out/include-W/zenoh-pico/config.h" ] \
            || { echo "pico-compare: NOT-MEASURED, no config.h of the wz library under $out/include-W (build it first)"
                 exit 2; }
        wz_include=(-I"$out/include-W")
        ;;
esac

# THE WZ ARM OF THE INSTRUCTION COUNTS (subprofile, opprofile), unless THE PACKAGE ARM below names another, is the
# library of the default build: wz-capi-pico-lib for
# configs/zenoh-pico_defconfig under the limits and policies it sets, in the package form (no_std, no heap after
# the open) unless PICO_CMP_STDLIB names the other, built as the size gate builds that case: the same build as arm
# W of `parity pico` (perf_matrix.py preset-arm). A count read off another form says nothing of the package form.
# PICO_CMP_ENGINE does not apply: the defconfig states the engine. With PICO_CMP_NO_BUILD=1 the library of an
# earlier build is read, and its record names its form. With PICO_CMP_FIRST_LINK=1 it is that library's first link
# (perf_matrix.py preset-arm --first-link): the same code, with no run-text list laying it out in `.text.run`, where
# valgrind reads no line of it; its profile reads every function by its lines and counts the same instructions. It
# is built in a directory of its own, so a run without the variable never reads it; refused beside THE PACKAGE ARM.
# PICO_CMP_WZ_TURN_ON goes with it: the capabilities chosen are compiled in, the link's layout is left to the linker,
# and the record names both.
shipped_first="${PICO_CMP_FIRST_LINK:-0}"
case "$shipped_first" in
    0) shipped_dir="$out/shipped" ;;
    1) shipped_dir="$out/shipped-first" ;;
    *) echo "pico-compare: NOT-MEASURED, PICO_CMP_FIRST_LINK=$shipped_first is neither 0 nor 1"; exit 2 ;;
esac
# Empty but for those two modes: the others read the library pico_form names once the engine is resolved.
wz_bench_lib=""
# build_shipped: the pico library and the default wz arm.
build_shipped() {
    local shipped_stdlib first_link=()
    [ "$shipped_first" = 0 ] || first_link=(--first-link)
    bash scripts/provision-kconfiglib.sh >"$out/build-kconfiglib.log" 2>&1 \
        || { echo "pico-compare: NOT-MEASURED, kconfiglib did not install (see $out/build-kconfiglib.log)"; exit 2; }
    bash scripts/build-zenoh-pico-cli.sh >"$out/build-pico.log" 2>&1 \
        || { echo "pico-compare: NOT-MEASURED, the pico library did not build (see $out/build-pico.log)"; exit 2; }
    rm -rf "$shipped_dir"
    mkdir -p "$shipped_dir"
    shipped_stdlib="$(python3 -I "$root/scripts/host-bench/perf_matrix.py" bench-stdlib ${PICO_CMP_STDLIB:+"$PICO_CMP_STDLIB"})" \
        || { echo "pico-compare: NOT-MEASURED, the standard library of the wz arm did not resolve"; exit 2; }
    python3 -I "$root/scripts/host-bench/perf_matrix.py" preset-arm --out "$shipped_dir" --original zenoh-pico \
        --stdlib "$shipped_stdlib" ${PICO_CMP_WZ_TURN_ON:+--turn-on "$PICO_CMP_WZ_TURN_ON"} \
        ${first_link[@]+"${first_link[@]}"} >"$shipped_dir/build.txt" \
        || { cat "$shipped_dir/build.txt"; grep -m 5 -A 12 -E '^error' "$shipped_dir/build-wz.log"
             echo "pico-compare: NOT-MEASURED, the default wz arm did not build (see $shipped_dir/build-wz.log)"; exit 2; }
    printf '%s\n' "${PICO_CMP_WZ_TURN_ON:-}" >"$shipped_dir/turned-on"
    printf '%s\n' "$wz_limits_said" >"$shipped_dir/limits"
    stamp_tree "$shipped_dir/tree-digest"
}
# shipped_turn_on_refusal <dir>: why the default arm under <dir>, which PICO_CMP_NO_BUILD=1 reads, is not the build
# PICO_CMP_WZ_TURN_ON asks for, or nothing.
shipped_turn_on_refusal() {
    local built
    built="$(cat "$1/turned-on" 2>/dev/null)" \
        || { echo "the default wz arm under $1 records no capability it turned on"; return; }
    [ "$built" = "${PICO_CMP_WZ_TURN_ON:-}" ] \
        || echo "PICO_CMP_WZ_TURN_ON='${PICO_CMP_WZ_TURN_ON:-}', and the default wz arm under $1 was built with '$built' turned on"
}

# THE PACKAGE ARM. With PICO_CMP_PACKAGE_PROFILE or PICO_CMP_PACKAGE_PROFILE_FILE, the wz arm of subprofile and
# opprofile is instead the pico library of a package of wz's (scripts/lib/wz_package.py) built by that registered
# profile, or by that profile file, for PICO_CMP_PACKAGE_PLATFORM (linux-x86_64-glibc when unset): the library `perf` measures as arm X, so a cost that arm's cells show is read
# down to the functions it is spent in. Its programs are built over the config.h of that profile's build
# (perf_matrix.py package-include), as arm X's probe is: they allocate the structs the package's library writes.
# The library measured is the package's first link (wz_package.py --first-link), the same compilation with the
# symbols the packaged file has not, so its functions are read by name; it is not laid out by a list, and an
# instruction count does not read the layout. PICO_CMP_STDLIB, PICO_CMP_LEVEL and PICO_CMP_WZ_TURN_ON, which name a
# form of the default arm, are refused beside it, and so is PICO_CMP_FIRST_LINK, whose link this arm always reads;
# the profile states its own. The default arm is read by a run without the variable.
package_dir=""
# package_read: the profile the two variables name, read by scripts/lib/profile_input.py as wz_package.py and
# perf_matrix.py package-include, which are given it, read it: the option and the value that name it in
# package_named (empty when neither variable is set), its name in package_profile, and what a record of the run says
# of it in package_said, a file with the digest of its bytes. One that is refused leaves why in package_why.
package_read() {
    package_named=() package_profile="" package_said="" package_why=""
    if [ -n "${PICO_CMP_PACKAGE_PROFILE:-}" ] && [ -n "${PICO_CMP_PACKAGE_PROFILE_FILE:-}" ]; then
        package_why="PICO_CMP_PACKAGE_PROFILE and PICO_CMP_PACKAGE_PROFILE_FILE each name the package's profile; name one"
        return 0
    elif [ -n "${PICO_CMP_PACKAGE_PROFILE:-}" ]; then
        package_named=(--profile "$PICO_CMP_PACKAGE_PROFILE")
    elif [ -n "${PICO_CMP_PACKAGE_PROFILE_FILE:-}" ]; then
        package_named=(--profile-file "$PICO_CMP_PACKAGE_PROFILE_FILE")
    else
        return 0
    fi
    if package_said="$(python3 "$root/scripts/lib/profile_input.py" --said "${package_named[@]}" 2>&1)"; then
        package_profile="${package_said%% *}"
    else
        package_why="${package_said#profile-input: REFUSED -- }"
        package_said=""
    fi
}
package_read
# package_arm_refusal <profile>: why a package of <profile> cannot be the wz arm of this run, or nothing.
package_arm_refusal() {
    if [ -n "${PICO_CMP_STDLIB:-}" ] || [ -n "${PICO_CMP_LEVEL:-}" ] || [ -n "${PICO_CMP_WZ_TURN_ON:-}" ] \
        || [ -n "${PICO_CMP_WZ_LIMITS:-}" ]; then
        echo "PICO_CMP_STDLIB, PICO_CMP_LEVEL, PICO_CMP_WZ_TURN_ON and PICO_CMP_WZ_LIMITS name a form of the default arm, and the profile $1 states its own"
    elif [ "$shipped_first" = 1 ]; then
        echo "PICO_CMP_FIRST_LINK names a link of the default arm, not of the profile $1's package"
    fi
}
# package_arm_said: what the package arm of this run is, the line its build leaves in build.txt.
package_arm_said() {
    echo "first link of the package of the profile $package_said for ${PICO_CMP_PACKAGE_PLATFORM:-linux-x86_64-glibc} (scripts/lib/wz_package.py)"
}
# build_package_arm: the pico library and the package arm in $package_dir: the package in package/, its first link
# in first/, the headers its programs are built over in include-X, what it is in build.txt.
build_package_arm() {
    local platform="${PICO_CMP_PACKAGE_PLATFORM:-linux-x86_64-glibc}"
    bash scripts/provision-kconfiglib.sh >"$out/build-kconfiglib.log" 2>&1 \
        || { echo "pico-compare: NOT-MEASURED, kconfiglib did not install (see $out/build-kconfiglib.log)"; exit 2; }
    bash scripts/build-zenoh-pico-cli.sh >"$out/build-pico.log" 2>&1 \
        || { echo "pico-compare: NOT-MEASURED, the pico library did not build (see $out/build-pico.log)"; exit 2; }
    rm -rf "$package_dir"
    mkdir -p "$package_dir"
    # pico's headers as perf_matrix.py's reference lays them out, which package-include reads: the source tree's,
    # with the config.h its build generated on top.
    { cp -R "$root/vendor/zenoh-pico/include" "$package_dir/include-P" \
        && cp -R "$WZ_ARTIFACTS/target/zenoh-pico-build/zenohpico/include/." "$package_dir/include-P/"; } \
        || { echo "pico-compare: NOT-MEASURED, pico's headers did not copy to $package_dir/include-P"; exit 2; }
    python3 -I "$root/scripts/host-bench/perf_matrix.py" package-include --out "$package_dir" \
        "${package_named[@]}" >"$package_dir/package-include.log" 2>&1 \
        || { cat "$package_dir/package-include.log"
             echo "pico-compare: NOT-MEASURED, the headers of the profile $package_profile were not had"; exit 2; }
    python3 "$root/scripts/lib/wz_package.py" --platform "$platform" --artifact capi-pico "${package_named[@]}" \
        --first-link "$package_dir/first" --out "$package_dir/package" >"$package_dir/build-package.log" 2>&1 \
        || { bench_log_errors "$package_dir/build-package.log"
             echo "pico-compare: NOT-MEASURED, the profile $package_profile's package did not build (see $package_dir/build-package.log)"; exit 2; }
    package_arm_said >"$package_dir/build.txt"
    stamp_tree "$package_dir/tree-digest"
}
case "${1:-}" in
    subprofile | opprofile)
        if [ "${#package_named[@]}" -gt 0 ] || [ -n "$package_why" ]; then
            [ -n "$package_why" ] || package_why="$(package_arm_refusal "$package_profile")"
            [ -z "$package_why" ] || { echo "pico-compare: NOT-MEASURED, $package_why"; exit 2; }
            package_dir="$out/package-$package_profile"
            if [ "${PICO_CMP_NO_BUILD:-0}" = 1 ]; then
                stamped_tree "$package_dir/tree-digest" "the package arm under $package_dir"
                # The tree's digest holds no profile kept outside it.
                [ "$(cat "$package_dir/build.txt" 2>/dev/null)" = "$(package_arm_said)" ] \
                    || { echo "pico-compare: NOT-MEASURED, the package arm under $package_dir is the $(cat "$package_dir/build.txt" 2>/dev/null), not the $(package_arm_said)"; exit 2; }
            else
                bench_build "package-$package_profile" build_package_arm
            fi
            [ -f "$package_dir/first/libwz_capi_pico.so" ] && [ -f "$package_dir/build.txt" ] \
                && [ -f "$package_dir/include-X/zenoh-pico/config.h" ] \
                || { echo "pico-compare: NOT-MEASURED, no package arm under $package_dir (PICO_CMP_NO_BUILD=1 reads an earlier build)"; exit 2; }
            wz_bench_lib="$package_dir/first"
            wz_include=(-I"$package_dir/include-X")
            wz_engine="$(tr '\n' ' ' <"$package_dir/build.txt")"
        else
            if [ "${PICO_CMP_NO_BUILD:-0}" = 1 ]; then
                stamped_tree "$shipped_dir/tree-digest" "the default wz arm under $shipped_dir"
                turn_on_why="$(shipped_turn_on_refusal "$shipped_dir")"
                [ -z "$turn_on_why" ] || { echo "pico-compare: NOT-MEASURED, $turn_on_why"; exit 2; }
                why="$(built_limits_refusal "$shipped_dir/limits" "the default wz arm under $shipped_dir")"
                [ -z "$why" ] || { echo "pico-compare: NOT-MEASURED, $why"; exit 2; }
            else
                bench_build "${shipped_dir##*/}" build_shipped
            fi
            [ -f "$shipped_dir/lib-W/libwz_capi_pico.so" ] && [ -f "$shipped_dir/build.txt" ] \
                || { echo "pico-compare: NOT-MEASURED, no default wz arm under $shipped_dir (PICO_CMP_NO_BUILD=1 reads an earlier build)"; exit 2; }
            wz_bench_lib="$shipped_dir/lib-W"
            wz_engine="$(tr '\n' ' ' <"$shipped_dir/build.txt")"
        fi
        ;;
esac

pico_include=(
    -I"$WZ_ARTIFACTS/target/zenoh-pico-build/zenohpico/include"
    -I"$root/vendor/zenoh-pico/include"
    -I"$WZ_ARTIFACTS/target/mbedtls/include"
)

# build_example <example> <P|W>
build_example() {
    local example="$1" variant="$2" lib name
    local own=()
    if [ "$variant" = P ]; then
        lib="$pico_lib"
        name=zenohpico
    else
        lib="$wz_pico_lib"
        name=wz_capi_pico
        own=(${wz_include[@]+"${wz_include[@]}"})
    fi
    cc -O2 "$examples/$example.c" -DZENOH_LINUX ${own[@]+"${own[@]}"} "${pico_include[@]}" \
        -o "$out/bin/${example}_$variant" \
        -L"$lib" "-l$name" "-Wl,-rpath,$lib" -lpthread 2>"$out/build-${example}_$variant.log" \
        || { echo "pico-compare: NOT-MEASURED, $example against $variant did not build"; exit 2; }
}

# opcount_over_zext: whether the wz arms' programs are built over zext.h, wz's own functions beside the drop-in ones:
# those of opcount-pair with a package's profile, whose two arms are both wz's and whose config.h states which of the
# functions each has. Each arm's zext.h is its own tree's. zext_defines are the words such a build is made with, the
# program's transport among them where the run is over it.
zext_defines=()
opcount_over_zext() {
    [ -n "$OPPROF_BASE" ] && [ -n "${package_profile:-}" ] || return 1
    zext_defines=(-DBENCH_ZEXT)
    [ "${PICO_CMP_TRANSPORT:-tcp}" != program ] || zext_defines+=(-DBENCH_PROGRAM_TRANSPORT)
}

# build_bench <name> <P|W>: one of scripts/host-bench's programs (not an upstream example), against the library
# of the variant, with the same flags as the examples.
build_bench() {
    local name="$1" variant="$2" lib libname
    local own=()
    if [ "$variant" = P ]; then
        lib="$pico_lib"
        libname=zenohpico
    elif [ "$variant" = B ]; then
        lib="$opcount_base_dir/lib-B"
        libname=wz_capi_pico
        [ ! -d "$opcount_base_dir/include-B" ] || own=(-I"$opcount_base_dir/include-B")
        ! opcount_over_zext || own+=(${zext_defines[@]+"${zext_defines[@]}"} -I"$opcount_base_dir/include-zext")
    else
        lib="${wz_bench_lib:-$wz_pico_lib}"
        libname=wz_capi_pico
        own=(${wz_include[@]+"${wz_include[@]}"})
        ! opcount_over_zext || own+=(${zext_defines[@]+"${zext_defines[@]}"} -I"$root/crates/wz-capi-port/include")
    fi
    cc -O2 "$root/scripts/host-bench/$name.c" -DZENOH_LINUX ${own[@]+"${own[@]}"} "${pico_include[@]}" \
        -o "$out/bin/${name}_$variant" \
        -L"$lib" "-l$libname" "-Wl,-rpath,$lib" -lpthread 2>"$out/build-${name}_$variant.log" \
        || { echo "pico-compare: NOT-MEASURED, $name against $variant did not build (see $out/build-${name}_$variant.log)"; exit 2; }
}

# build_programs <builder> <program...>: each program built by <builder> (build_bench or build_example) for both arms.
build_programs() {
    local builder="$1" program variant
    shift
    for program in "$@"; do
        for variant in P W; do
            "$builder" "$program" "$variant"
        done
    done
}

# THE BASE ARM OF A PAIR OF COUNTS (opcount-pair). Arm B is the library of the commit $OPPROF_BASE, built in a checkout
# of that commit by its own perf_matrix.py preset-arm, the build arm W is of this tree, on this machine and with its
# toolchain; its programs are this tree's, so the library alone differs between the two. They are compiled over the
# zenoh-pico headers arm W's are, unless the commit pins another zenoh-pico: then over its own, the ones of its
# reference build, since a program over another tree's headers allocates the structs of another library.
# PICO_CMP_WZ_TURN_ON turns its capabilities on in this arm as in W. With a package's profile (THE PACKAGE ARM) it is
# the first link of that profile's package instead, made by the commit's own wz_package.py over its own headers, so a
# registered profile is read as each tree registers it, and its zext.h is kept beside it in include-zext. It is kept
# under opcount-base/<commit>/ by what it is made of (opcount_base_key), so the runs of one job build it once.
opcount_base_dir=""
if [ -n "$OPPROF_BASE" ]; then
    opcount_base_dir="$out/opcount-base/$OPPROF_BASE"
    # shellcheck source=scripts/lib/base-checkout.sh
    source "$root/scripts/lib/base-checkout.sh"
fi

# opcount_base_key <standard library>: what arm B is made of besides its commit.
opcount_base_key() {
    echo "headers zext; stdlib $1; turned on ${PICO_CMP_WZ_TURN_ON:-nothing}; package ${package_said:-none}${package_said:+ for ${PICO_CMP_PACKAGE_PLATFORM:-linux-x86_64-glibc}}; $(rustc -V 2>/dev/null); $(cc --version 2>/dev/null | sed -n 1p); zenoh-pico $(git rev-parse HEAD:vendor/zenoh-pico 2>/dev/null)"
}

# link_debug_whole <dir>: every library this host's cargo links from here on keeps its debug sections as they are. The
# linker driver cargo names for the host, or cc, is run by one kept in <dir>, which says so last, where a driver reads
# the last word. A machine may name a driver that compresses them (a build machine's wrapper), and a commit's own
# packaging reads the frames of its library out of one: what it does not read compressed, no later tree can teach it.
# The code and every loaded byte are the same either way.
link_debug_whole() {
    local triple variable
    triple="$(rustc -vV 2>/dev/null | sed -n 's/^host: //p')"
    [ -n "$triple" ] || return 1
    variable="CARGO_TARGET_$(tr 'a-z-' 'A-Z_' <<<"$triple")_LINKER"
    printf '#!/bin/sh\nexec %q "$@" -Wl,--compress-debug-sections=none\n' "${!variable:-cc}" >"$1/link-debug-whole" \
        && chmod +x "$1/link-debug-whole" \
        && export "$variable=$1/link-debug-whole"
}

# build_base_arm: arm B in $opcount_base_dir, and the pair's programs against it.
build_base_arm() {
    local stdlib key program
    stdlib="$(python3 -I "$root/scripts/host-bench/perf_matrix.py" bench-stdlib)" \
        || { echo "pico-compare: NOT-MEASURED, the standard library of arm B did not resolve"; exit 2; }
    key="$(opcount_base_key "$stdlib")"
    if [ "$(cat "$opcount_base_dir/key" 2>/dev/null)" != "$key" ]; then
        rm -rf "$opcount_base_dir"
        mkdir -p "$opcount_base_dir"
        opcount_base_build "$opcount_base_dir" "$stdlib" || exit 2
        printf '%s\n' "$key" >"$opcount_base_dir/key"
    fi
    for program in op_probe count_sub; do
        build_bench "$program" B
    done
}

# opcount_base_build <dir> <standard library>: the library of $OPPROF_BASE in <dir>/lib-B and its build line in
# <dir>/build.txt, the checkout it was built in gone when this ends. The body is a subshell in braces, so that the trap is its own.
opcount_base_build() {
    (
        dir="$1" headers=""
        work="$(mktemp -d "${TMPDIR:-/tmp}/opcount-base.XXXXXX")" \
            || { echo "pico-compare: NOT-MEASURED, no directory for the checkout of $OPPROF_BASE"; exit 2; }
        trap 'base_checkout_remove "$root" "$work/tree"; rm -rf -- "$work"' EXIT
        base_checkout "$root" "$OPPROF_BASE" "$work/tree" \
            || { echo "pico-compare: NOT-MEASURED, the tree of $OPPROF_BASE was not had (base-checkout said why above)"; exit 2; }
        link_debug_whole "$work" \
            || { echo "pico-compare: NOT-MEASURED, no linker driver for the library of $OPPROF_BASE"; exit 2; }
        cd "$work/tree" || exit 2
        # Its products stay in it, not in this tree's mirror under an artifact root.
        unset WZ_ARTIFACT_ROOT
        if ! diff -rq vendor/zenoh-pico/include "$root/vendor/zenoh-pico/include" >/dev/null; then
            mkdir -p "$work/reference"
            resolve_wz_engine
            python3 -I scripts/host-bench/perf_matrix.py reference --out "$work/reference" --engine "$wz_engine" \
                --stdlib "$2" >"$dir/build-reference.log" 2>&1 \
                || { echo "pico-compare: NOT-MEASURED, the zenoh-pico headers of $OPPROF_BASE were not had (see $dir/build-reference.log)"; exit 2; }
            headers="$work/reference/include-P"
        fi
        if [ -n "$package_dir" ]; then
            cp -R "${headers:-$package_dir/include-P}" "$dir/include-P" || exit 2
            python3 -I scripts/host-bench/perf_matrix.py package-include --out "$dir" "${package_named[@]}" \
                >"$dir/package-include.log" 2>&1 \
                || { cat "$dir/package-include.log"
                     echo "pico-compare: NOT-MEASURED, the headers of the profile $package_profile at $OPPROF_BASE were not had"; exit 2; }
            python3 scripts/lib/wz_package.py --platform "${PICO_CMP_PACKAGE_PLATFORM:-linux-x86_64-glibc}" \
                --artifact capi-pico "${package_named[@]}" --first-link "$dir/lib-B" --out "$work/package" \
                >"$dir/build-package.log" 2>&1 \
                || { bench_log_errors "$dir/build-package.log"
                     echo "pico-compare: NOT-MEASURED, the profile $package_profile's package at $OPPROF_BASE did not build (see $dir/build-package.log)"; exit 2; }
            mv "$dir/include-X" "$dir/include-B" || exit 2
            cp -R crates/wz-capi-port/include "$dir/include-zext" || exit 2
            package_arm_said >"$dir/build.txt"
        else
            python3 -I scripts/host-bench/perf_matrix.py preset-arm --out "$dir" --original zenoh-pico --stdlib "$2" \
                ${PICO_CMP_WZ_TURN_ON:+--turn-on "$PICO_CMP_WZ_TURN_ON"} >"$dir/build.txt" \
                || { cat "$dir/build.txt"; grep -m 5 -A 12 -E '^error' "$dir/build-wz.log"
                     echo "pico-compare: NOT-MEASURED, the library of $OPPROF_BASE did not build (see $dir/build-wz.log)"; exit 2; }
            mv "$dir/lib-W" "$dir/lib-B" || exit 2
            [ -z "$headers" ] || mv "$headers" "$dir/include-B" || exit 2
        fi
    )
}

# build_get_relay: the get's link of opprofile, which uses no zenoh library.
build_get_relay() {
    cc -std=gnu11 -O2 "$root/scripts/host-bench/get_relay.c" -o "$out/bin/get_relay" 2>"$out/build-get_relay.log" \
        || { echo "pico-compare: NOT-MEASURED, get_relay did not build (see $out/build-get_relay.log)"; exit 2; }
}

# build_zenoh_c_family: the zenoh-c counterpart of the pico family, for `nodrop-c`. Variant P is the zenoh-c
# release (its headers and libzenohc.so at the pinned version), variant W the wz library that stands in for it
# (wz-capi-c built for the features of that release's zenoh_configure.h, the way Layer C1cc builds it). The
# release is install-zenoh-c.sh's, the `zenoh-c` fixture unless the caller names its own: the published
# archive's arm, which Layer C1cc already reads there, and a second install of one arm elsewhere is what
# scripts/lib/zenoh_c_oracle_arms.py refuses. The benches are the same source (scripts/host-bench, BENCH_ZENOHC)
# built against each, into $out/bin-c under the names the search program looks for.
build_zenoh_c_family() {
    local prefix="${WZ_ZENOH_C_PREFIX:-$WZ_ARTIFACTS/target/zenoh-c}"
    local wz_c_lib="$wz_lib" args bench variant lib libname
    mkdir -p "$out/bin-c"
    bash scripts/install-zenoh-c.sh >"$out/build-zenoh-c.log" 2>&1 \
        || { echo "pico-compare: NOT-MEASURED, the zenoh-c release did not install (see $out/build-zenoh-c.log)"; exit 2; }
    bash scripts/provision-kconfiglib.sh >"$out/build-kconfiglib.log" 2>&1 \
        || { echo "pico-compare: NOT-MEASURED, kconfiglib did not install (see $out/build-kconfiglib.log)"; exit 2; }
    args="$(python3 -I scripts/lib/wz_config.py --drop-in-features c "$prefix/include/zenoh_configure.h")" \
        || { echo "pico-compare: NOT-MEASURED, no drop-in features for $prefix/include/zenoh_configure.h"; exit 2; }
    # shellcheck disable=SC2086 # the cargo arguments are words on purpose
    (cd crates && cargo build --profile "$wz_profile" -p wz-capi-c $args) >"$out/build-wz-c.log" 2>&1 \
        || { echo "pico-compare: NOT-MEASURED, wz-capi-c did not build (see $out/build-wz-c.log)"; exit 2; }
    for bench in paced_pub count_sub; do
        for variant in P W; do
            if [ "$variant" = P ]; then
                lib="$prefix/lib"
                libname=zenohc
            else
                lib="$wz_c_lib"
                libname=wz_capi_c
            fi
            cc -O2 -DBENCH_ZENOHC "$root/scripts/host-bench/$bench.c" -I"$prefix/include" -o "$out/bin-c/${bench}_$variant" \
                -L"$lib" "-l$libname" "-Wl,-rpath,$lib" -lpthread 2>"$out/build-${bench}_c_$variant.log" \
                || { echo "pico-compare: NOT-MEASURED, $bench against $variant (zenoh-c family) did not build (see $out/build-${bench}_c_$variant.log)"; exit 2; }
        done
    done
}

case "${1:-}" in
    parity | perf | batch | fanin | subprofile-c)
        # each builds its own arms (parity, perf, batch, fanin and subprofile-c below)
        ;;
    nodrop-c)
        bench_build zenoh-c build_zenoh_c_family
        ;;
    opprofile)
        bench_build programs-opprofile build_programs build_bench op_probe count_sub
        [ -z "$OPPROF_BASE" ] || bench_build_locked build_base_arm
        # The get's link (opprofile_trial), the same program for both arms: it uses no zenoh library.
        bench_build get-relay build_get_relay
        ;;
    nodrop|profile|tids|subprofile)
        # Per mode: subprofile links the default arm, the others the bench's library.
        bench_build "programs-${1:-}" build_programs build_bench paced_pub count_sub
        ;;
    rtt | thr)
        bench_build programs-examples build_programs build_example z_ping z_pong z_pub_thr z_sub_thr
        # thr under a counter (thr_tool) runs profile's programs, against the same library.
        if [ "${1:-}" = thr ] && [ -n "${PICO_CMP_THR_TOOL:-}" ]; then
            bench_build programs-profile build_programs build_bench paced_pub count_sub
        fi
        ;;
    *)
        # selftest builds nothing (its helpers are read on no build), and a mode not named above is refused below.
        ;;
esac

# compose <variant> <cpus> <command...>: the pinned command line, in CMD, with the wz environment
# words in front of a wz process. A line `"${CMD[@]}" &` is then the process itself, which `kill`
# reaches; a function that ran it would leave a subshell in between.
CMD=()
compose() {
    local variant="$1" cpus="$2" words=()
    shift 2
    CMD=()
    if [ "$variant" != P ] && [ -n "$wz_env" ]; then
        read -r -a words <<<"$wz_env"
        CMD+=(env "${words[@]}")
    fi
    CMD+=(taskset -c "$cpus" "$@")
}

# bench_port [range file]: a TCP port for the listener of one run on loopback. Not one of the kernel's ephemeral
# ports (the range the file states, /proc/sys/net/ipv4/ip_local_port_range unless one is given), from which the
# host hands the local end of every connection it makes, other runs' on this host among them: a listener given
# one of those finds it taken now and then, its session does not open, and the session that dials it then does
# not open either. From 20000 up to the range when a thousand ports lie there, else above the range; and not a
# port a socket of this host holds now (ss), when ss is on PATH.
bench_port() {
    local file="${1:-/proc/sys/net/ipv4/ip_local_port_range}" low=32768 high=60999 first last port held=" "
    if read -r first last 2>/dev/null <"$file" && [[ "$first" =~ ^[0-9]+$ ]] && [[ "$last" =~ ^[0-9]+$ ]]; then
        low="$first"
        high="$last"
    fi
    if [ $((low - 20000)) -ge 1000 ]; then
        first=20000
        last=$((low - 1))
    elif [ $((65535 - high)) -ge 1000 ]; then
        first=$((high + 1))
        last=65535
    else
        first=20000
        last=65535
    fi
    if command -v ss >/dev/null 2>&1; then
        held=" $(ss -Htan 2>/dev/null | awk '{ n = split($4, a, ":"); printf "%s ", a[n] }')"
    fi
    for _ in $(seq 1 50); do
        port=$((first + (RANDOM * 32768 + RANDOM) % (last - first + 1)))
        case "$held" in
            *" $port "*) ;;
            *) break ;;
        esac
    done
    echo "$port"
}

# peer_alive <pid>: whether the process runs still. A child that ended and that the shell has not waited for is a
# zombie, which kill -0 still finds.
peer_alive() {
    local state
    state="$(sed -n 's/^.*) \([A-Za-z]\) .*$/\1/p' "/proc/$1/stat" 2>/dev/null)"
    [ -n "$state" ] && [ "$state" != Z ] && [ "$state" != X ]
}

# median <file> <skip>: the median of the numbers in a file, leaving out the first <skip>.
median() {
    python3 -I - "$1" "$2" <<'PY'
import statistics, sys
values = []
for word in open(sys.argv[1]).read().split():
    try:
        values.append(float(word))
    except ValueError:
        pass
values = values[int(sys.argv[2]):]
print(f"{statistics.median(values):.1f} n={len(values)}" if values else "no samples")
PY
}

rtt() {
    local reps="${1:-3}" variant rep port dir
    if [ -n "${PICO_CMP_RTT_TOOL:-}" ]; then
        rtt_tool "$PICO_CMP_RTT_TOOL"
        return
    fi
    echo "round trip, 8 B, 20000 round trips; ping on $ping_cpus, pong on $pong_cpus; wz env: ${wz_env:-none}; wz engine: $wz_engine"
    for variant in P W; do
        for rep in $(seq 1 "$reps"); do
            port="$(bench_port)"
            dir="$(mktemp -d)"
            compose "$variant" "$pong_cpus" timeout 60 "$out/bin/z_pong_$variant" -m peer -l "tcp/127.0.0.1:$port"
            "${CMD[@]}" >"$dir/pong" 2>&1 &
            local pong=$!
            if ! bench_listening "$pong" "$port" 30; then
                echo "  rtt $variant rep$rep: NOT-MEASURED, $BENCH_WHY; z_pong said: $(tail -n 2 "$dir/pong" | tr '\n' '|')"
                bench_stop "$pong"
                rm -rf "$dir"
                continue
            fi
            compose "$variant" "$ping_cpus" timeout 50 "$out/bin/z_ping_$variant" -m peer -e "tcp/127.0.0.1:$port" -s 8 -n 20000 -w 500
            "${CMD[@]}" >"$dir/ping" 2>&1
            kill "$pong" 2>/dev/null
            wait "$pong" 2>/dev/null
            echo "  rtt $variant rep$rep: median(us) $(median "$dir/ping" 0)"
            rm -rf "$dir"
        done
    done
}

# ── rtt under a counter: what one round trip costs each side ─────────────────────────────────────────────────────
#
# PICO_CMP_RTT_TOOL=perfstat|strace rtt: the z_ping and z_pong of each library that `rtt` runs, each process under
# the tool: `perf stat -x ,` over rtt_events (PICO_CMP_RTT_EVENTS names others) or `strace -f -c`. A counter charges
# a run's start and end (the load, the open, the declarations, the close) to whatever the run counted, so each
# library runs twice, PICO_CMP_RTT_BASE (2000) and PICO_CMP_RTT_PINGS (20000) round trips, with no warm-up (-w 0) so
# that a run's round trips are its count: what the larger run counted past the smaller, over the round trips it made
# past them, is what one round trip costs that side, and what the two share cancels (subprofile_table, as subprofile
# reads its runs). Each side is a table of its own, the two libraries side by side in it: ping's process, whose main
# thread puts and spins on the answer while its read task reads it, and pong's, whose read task reads the ping and
# whose callback puts the answer. Each counter counts its whole process with timeout(1), which bounds it, and the
# tool's own fork of it, the same in both runs. strace slows both sides, so the round trips it prints are no latency;
# its rows are calls. [reps] does not apply. Left under target/pico-compare/rtt-runs/host-<time>/ (report.txt,
# record.txt, each run's output and tables); exit 0 when both libraries' four processes were counted, 2 when one was
# not. The syscalls a wait takes differ by C library and architecture (select may enter as pselect6, and an arm64
# kernel has neither poll nor select), so the default events (tool_events, which thr_tool counts too) name each; a
# host that lacks one refuses the list. A send is a sendto of one buffer or a sendmsg of several, and a library may
# write a socket instead, so each is named.
tool_events="context-switches,syscalls:sys_enter_futex,syscalls:sys_enter_poll,syscalls:sys_enter_ppoll,syscalls:sys_enter_select,syscalls:sys_enter_pselect6,syscalls:sys_enter_sendto,syscalls:sys_enter_sendmsg,syscalls:sys_enter_write,syscalls:sys_enter_writev,syscalls:sys_enter_recvfrom,raw_syscalls:sys_enter,instructions"
rtt_events="${PICO_CMP_RTT_EVENTS:-$tool_events}"

# rtt_tool_end <pid>: ends a process the tool of <pid> runs (its child, timeout(1), which hands the signal to the
# program it bounds) and waits for the tool, which writes its table once its child has ended. The tool is not the
# one signalled: perf stat ended by a signal writes no table.
rtt_tool_end() {
    pkill -TERM -P "$1" 2>/dev/null
    wait "$1" 2>/dev/null
}

# rtt_tool_trial <tool> <variant> <pings> <stem>: one z_pong and one z_ping of <variant>, each under <tool>, making
# <pings> round trips with no warm-up; the pong is ended once the ping has ended. Leaves <stem>.pong and <stem>.ping
# (each program's output) and the tables <stem>.pong.<tool> and <stem>.ping.<tool>; fails, why added to <stem>.ping,
# when the pong did not listen.
rtt_tool_trial() {
    local tool="$1" variant="$2" pings="$3" stem="$4" port pong
    port="$(bench_port)"
    subprofile_words "$tool" "$stem.pong" "$rtt_events"
    # 600 s: a bound for timeout(1) only, past what the larger run takes under strace.
    compose "$variant" "$pong_cpus" "${SUBPROF_WORDS[@]}" timeout 600 "$out/bin/z_pong_$variant" -m peer \
        -l "tcp/127.0.0.1:$port"
    "${CMD[@]}" >"$stem.pong" 2>&1 &
    pong=$!
    if ! bench_listening "$pong" "$port" 60; then
        rtt_tool_end "$pong"
        echo "pico-compare: the run did not start, $BENCH_WHY; z_pong said: $(tail -n 2 "$stem.pong" | tr '\n' '|')" \
            >>"$stem.ping"
        return 1
    fi
    subprofile_words "$tool" "$stem.ping" "$rtt_events"
    compose "$variant" "$ping_cpus" "${SUBPROF_WORDS[@]}" timeout 600 "$out/bin/z_ping_$variant" -m peer \
        -e "tcp/127.0.0.1:$port" -s 8 -n "$pings" -w 0
    "${CMD[@]}" >>"$stem.ping" 2>&1
    rtt_tool_end "$pong"
}

# tool_rows <tool> <lower table> <upper table> <units> <what>: subprofile_table's rows of the upper run past the
# lower over the <units> (round trips, messages) between them, on standard output; fails, why on standard error
# with <what> (the side and library read), when a run left no table, counted nothing or made no unit past the other.
tool_rows() {
    local tool="$1" lower="$2" upper="$3" units="$4" what="$5" table rows
    for table in "$lower" "$upper"; do
        if [ ! -s "$table" ]; then
            echo "  $what: NOT-MEASURED, $tool left no table $table" >&2
            return 2
        fi
    done
    if ! [ "$units" -gt 0 ] 2>/dev/null; then
        echo "  $what: NOT-MEASURED, the larger run made $units past the smaller, nothing to divide by" >&2
        return 2
    fi
    rows="$(subprofile_table "$tool" "$lower" "$upper" "$units")"
    if [ -z "$rows" ]; then
        echo "  $what: NOT-MEASURED, $tool counted nothing in $lower and $upper" >&2
        return 2
    fi
    echo "$rows"
}

# rtt_tool_rows <tool> <side> <variant> <base> <count> <run>: tool_rows of one side of one library, the larger run past
# the smaller over the round trips between them; fails when a ping did not make its round trips.
rtt_tool_rows() {
    local tool="$1" side="$2" variant="$3" base="$4" count="$5" run="$6" n made
    for n in "$base" "$count"; do
        made="$(grep -c -E '^[0-9]+$' "$run/$variant-$n.ping" 2>/dev/null)"
        if [ "${made:-0}" != "$n" ]; then
            echo "  $side $variant: NOT-MEASURED, the ping of n=$n printed ${made:-0} round trips; it said: $(tail -n 2 "$run/$variant-$n.ping" 2>/dev/null | tr '\n' '|')" >&2
            return 2
        fi
    done
    tool_rows "$tool" "$run/$variant-$base.$side.$tool" "$run/$variant-$count.$side.$tool" $((count - base)) \
        "$side $variant"
}

# tool_join <P rows> <W rows> <unit>: two files of subprofile_table's rows ("<per unit> <name>") joined by name, one
# line a name under a head naming <unit>: P's figure, W's and W past P. P's order first, then the names W alone has;
# a name a side lacks is 0 there.
tool_join() {
    awk -v unit="$3" 'FILENAME == ARGV[1] { if (!($2 in p)) order[++n] = $2; p[$2] = $1; next }
        { if (!($2 in p) && !($2 in w)) order[++n] = $2; w[$2] = $1 }
        END {
            printf "    %-32s %14s %14s %14s\n", unit, "P", "W", "W-P"
            for (i = 1; i <= n; i++) {
                k = order[i]
                printf "    %-32s %14.3f %14.3f %14.3f\n", k, p[k] + 0, w[k] + 0, w[k] - p[k]
            }
        }' "$1" "$2"
}

# tool_refusal <variable> <tool> <base variable> <base> <count variable> <count>: why a run under a counter named by
# <variable> cannot be made, or nothing: a tool that is not perfstat or strace, a run length that is no whole number,
# or a larger run that is not larger.
tool_refusal() {
    case "$2" in
        strace | perfstat) ;;
        *) echo "$1=$2 is not perfstat or strace"; return 0 ;;
    esac
    [[ "$4" =~ ^[0-9]+$ ]] || { echo "$3=$4 is not a whole number"; return 0; }
    [[ "$6" =~ ^[0-9]+$ ]] || { echo "$5=$6 is not a whole number"; return 0; }
    [ "$6" -gt "$4" ] || echo "$5 $6 is not above $3 $4"
}

# tool_record <tool> <events>: the lines a run under a counter records first: the tree, the host and the tools.
tool_record() {
    echo "tree=$(git rev-parse HEAD)"
    echo "host=$(hostname)"
    echo "kernel=$(uname -r)"
    echo "cpu=$(sed -n 's/^model name[[:space:]]*: //p' /proc/cpuinfo | head -1)"
    echo "perf_event_paranoid=$(cat /proc/sys/kernel/perf_event_paranoid 2>/dev/null)"
    echo "perf=$(perf --version 2>/dev/null)"
    echo "strace=$(strace -V 2>/dev/null | head -1)"
    echo "tool=$1 events=$2"
    echo "wz_limits=${wz_limits_said:-none}"
}

# tool_usable <tool> <run> <events>: whether this host runs <tool> over <events>; says why not into the run's report,
# and fails.
tool_usable() {
    local why
    if ! subprofile_has "$1" || ! command -v pkill >/dev/null 2>&1; then
        echo "  $1: NOT-MEASURED, the program it runs or pkill is not on PATH" | tee -a "$2/report.txt"
        return 1
    fi
    if ! why="$(subprofile_refusal "$1" "$2/probe-$1" "$3")"; then
        echo "  $1: NOT-MEASURED, this host refused it: $why" | tee -a "$2/report.txt"
        return 1
    fi
}

rtt_tool() {
    local tool="$1" base="${PICO_CMP_RTT_BASE:-2000}" count="${PICO_CMP_RTT_PINGS:-20000}" run variant side n
    local why status=0 measured
    why="$(tool_refusal PICO_CMP_RTT_TOOL "$tool" PICO_CMP_RTT_BASE "$base" PICO_CMP_RTT_PINGS "$count")"
    [ -z "$why" ] || { echo "pico-compare: NOT-MEASURED, $why"; exit 2; }
    run="$(bench_run_dir rtt)"
    bench_keep_last rtt "$run"
    mkdir -p "$run"
    {
        tool_record "$tool" "$rtt_events"
        echo "size=8 base=$base count=$count warmup_ms=0 transport=tcp mode=peer"
        echo "ping_cpus=$ping_cpus pong_cpus=$pong_cpus wz_env=${wz_env:-none} wz_engine=$wz_engine"
        echo "layout=$layout_json"
    } >"$run/record.txt"
    echo "round trip under $tool, 8 B, n=$base and n=$count round trips, no warm-up; ping on $ping_cpus, pong on $pong_cpus; wz env: ${wz_env:-none}; wz engine: $wz_engine" \
        | tee -a "$run/report.txt"
    tool_usable "$tool" "$run" "$rtt_events" || return 2
    for variant in P W; do
        for n in "$base" "$count"; do
            rtt_tool_trial "$tool" "$variant" "$n" "$run/$variant-$n" || status=2
            echo "  $variant n=$n: median(us) under $tool $(median "$run/$variant-$n.ping" 0)" | tee -a "$run/report.txt"
        done
    done
    for side in ping pong; do
        measured=0
        for variant in P W; do
            if rtt_tool_rows "$tool" "$side" "$variant" "$base" "$count" "$run" >"$run/$side-$variant.rows" \
                2>>"$run/report.txt"; then
                measured=$((measured + 1))
            else
                status=2
                tail -n 1 "$run/report.txt"
            fi
        done
        echo "  $side: per round trip (n=$count past n=$base, over $((count - base)) round trips):" | tee -a "$run/report.txt"
        if [ "$measured" = 2 ]; then
            tool_join "$run/$side-P.rows" "$run/$side-W.rows" "per round trip" | tee -a "$run/report.txt"
        else
            for variant in P W; do
                [ -s "$run/$side-$variant.rows" ] || continue
                echo "    $variant alone:" | tee -a "$run/report.txt"
                tee -a "$run/report.txt" <"$run/$side-$variant.rows"
            done
        fi
    done
    echo "pico-compare: rtt run $run (report.txt, record.txt, each run's output and tables)"
    return "$status"
}

# one_thr <direction> <publisher variant> <subscriber variant> <size> <rep>
one_thr() {
    local direction="$1" pv="$2" sv="$3" size="$4" rep="$5" port dir
    port="$(bench_port)"
    dir="$(mktemp -d)"
    compose "$sv" "$sub_cpus" stdbuf -oL timeout 17 "$out/bin/z_sub_thr_$sv" -m peer -l "tcp/127.0.0.1:$port"
    "${CMD[@]}" >"$dir/sub" 2>&1 &
    local sub=$!
    if ! bench_listening "$sub" "$port" 30; then
        echo "  $direction pub=$pv sub=$sv size=$size rep$rep: NOT-MEASURED, $BENCH_WHY; z_sub_thr said: $(tail -n 2 "$dir/sub" | tr '\n' '|')"
        bench_stop "$sub"
        rm -rf "$dir"
        return 0
    fi
    compose "$pv" "$pub_cpus" timeout 12 "$out/bin/z_pub_thr_$pv" -m peer -e "tcp/127.0.0.1:$port" -s "$size"
    "${CMD[@]}" >"$dir/pub" 2>&1
    wait "$sub" 2>/dev/null
    local result lines
    result="$(median "$dir/sub" 3)"
    echo "  $direction pub=$pv sub=$sv size=$size rep$rep: msg/s $result"
    # A run that delivered few measurement lines did not run at full rate, or did not run: say what
    # each side printed last, because a number taken from three lines is not a rate to compare.
    lines="${result##*n=}"
    if [ "$result" = "no samples" ] || [ "${lines:-0}" -lt 20 ]; then
        echo "    publisher said: $(tail -n 2 "$dir/pub" | tr '\n' '|')"
        echo "    subscriber said: $(tail -n 2 "$dir/sub" | tr '\n' '|')"
    fi
    rm -rf "$dir"
}

thr() {
    local reps="${1:-2}" size rep
    if [ -n "${PICO_CMP_THR_TOOL:-}" ]; then
        thr_tool "$PICO_CMP_THR_TOOL" "${@:2}"
        return
    fi
    shift
    local sizes="${*:-8 64 1024 8192}"
    echo "delivered msg/s counted by the subscriber; publisher on $pub_cpus, subscriber on $sub_cpus; wz env: ${wz_env:-none}; wz engine: $wz_engine"
    for size in $sizes; do
        for rep in $(seq 1 "$reps"); do
            one_thr TX P W "$size" "$rep"
            one_thr TX W W "$size" "$rep"
            one_thr RX W P "$size" "$rep"
            one_thr RX W W "$size" "$rep"
            # the control: pico on both sides, which says whether a pico side that collapses does so
            # against any peer or only against wz
            one_thr CONTROL P P "$size" "$rep"
        done
    done
}

# ── thr under a counter: what one delivered message costs the publisher ──────────────────────────────────────────
#
# PICO_CMP_THR_TOOL=perfstat|strace thr [reps] [sizes...]: the publisher of each library putting as fast as it can,
# under the tool as rtt_tool runs its sides (tool_events, PICO_CMP_THR_EVENTS names others), to count_sub of the same
# library, which is not counted. The publisher is paced_pub given its whole count in one second's slots, which no
# library puts in a second, so every slot is late and its puts run back to back, as z_pub_thr's do; it drops what the
# link cannot take (Z_CONGESTION_CONTROL_DROP, z_pub_thr's) unless PICO_CMP_THR_BLOCK=1, and batches its slots with
# PICO_CMP_BATCH=1 (thr's cells `on`). A counter charges the run's start and end to whatever the run counted, so each
# library runs twice, PICO_CMP_THR_BASE (100000) and PICO_CMP_THR_COUNT (1000000) messages: what the larger run counted
# past the smaller, over the messages its subscriber received past the smaller's (the count a thr reading is of), is
# what one delivered message costs the publisher (subprofile_table, tool_join). Each run is subprofile_trial's, the
# tool on the publisher's side. [sizes] default 8 64 1024; [reps] does not apply. Left under
# target/pico-compare/thr-runs/host-<time>/ (report.txt, record.txt, each run's output and tables); exit 0 when both
# libraries were counted at every size, 2 when one was not.
thr_events="${PICO_CMP_THR_EVENTS:-$tool_events}"

thr_tool() {
    local tool="$1" base="${PICO_CMP_THR_BASE:-100000}" count="${PICO_CMP_THR_COUNT:-1000000}" run variant size n
    local why status=0 measured stem lo hi recv_lo recv_hi units sizes congestion_args=(-d) congestion=drop batched=no said
    shift
    sizes="${*:-8 64 1024}"
    why="$(tool_refusal PICO_CMP_THR_TOOL "$tool" PICO_CMP_THR_BASE "$base" PICO_CMP_THR_COUNT "$count")"
    [ -z "$why" ] || { echo "pico-compare: NOT-MEASURED, $why"; exit 2; }
    if [ "${PICO_CMP_THR_BLOCK:-0}" = 1 ]; then
        congestion_args=()
        congestion=block
    fi
    [ "${PICO_CMP_BATCH:-0}" != 1 ] || batched=yes
    bench_transport_ok || exit 2
    run="$(bench_run_dir thr)"
    bench_keep_last thr "$run"
    mkdir -p "$run"
    said="publisher under $tool, congestion $congestion, batched $batched, n=$base and n=$count messages put back to back, sizes $sizes"
    {
        tool_record "$tool" "$thr_events"
        echo "sizes=$sizes base=$base count=$count congestion=$congestion batched=$batched transport=$bench_transport mode=peer"
        echo "pub_cpus=$pub_cpus sub_cpus=$sub_cpus wz_env=${wz_env:-none} wz_engine=$wz_engine"
        echo "layout=$layout_json"
    } >"$run/record.txt"
    echo "$said; publisher on $pub_cpus, subscriber on $sub_cpus; wz env: ${wz_env:-none}; wz engine: $wz_engine" \
        | tee -a "$run/report.txt"
    tool_usable "$tool" "$run" "$thr_events" || return 2
    for size in $sizes; do
        [[ "$size" =~ ^[0-9]+$ ]] || { echo "pico-compare: NOT-MEASURED, size $size is not a whole number"; exit 2; }
        measured=0
        for variant in P W; do
            for n in "$base" "$count"; do
                stem="$run/$variant-$size-$n"
                subprofile_trial "$tool" "$variant" "$n" 1 "$size" "${PICO_CMP_THR_SLACK_S:-5}" "$stem" pub \
                    "$thr_events" ${congestion_args[@]+"${congestion_args[@]}"}
                echo "  $variant size=$size n=$n: $(tail -n 1 "$stem.pub" 2>/dev/null); $(tail -n 1 "$stem.sub" 2>/dev/null)" \
                    | tee -a "$run/report.txt"
            done
            lo="$run/$variant-$size-$base"
            hi="$run/$variant-$size-$count"
            recv_lo="$(subprofile_number "$lo.sub" received)"
            recv_hi="$(subprofile_number "$hi.sub" received)"
            units=$((${recv_hi:-0} - ${recv_lo:-0}))
            if tool_rows "$tool" "$lo.pub.$tool" "$hi.pub.$tool" "$units" "pub $variant size=$size" \
                >"$run/$size-$variant.rows" 2>>"$run/report.txt"; then
                measured=$((measured + 1))
                echo "  $variant size=$size: $units messages delivered past the smaller run" | tee -a "$run/report.txt"
            else
                status=2
                tail -n 1 "$run/report.txt"
            fi
        done
        echo "  size=$size: per delivered message, the publisher (n=$count past n=$base):" | tee -a "$run/report.txt"
        if [ "$measured" = 2 ]; then
            tool_join "$run/$size-P.rows" "$run/$size-W.rows" "per delivered message" | tee -a "$run/report.txt"
        else
            for variant in P W; do
                [ -s "$run/$size-$variant.rows" ] || continue
                echo "    $variant alone:" | tee -a "$run/report.txt"
                tee -a "$run/report.txt" <"$run/$size-$variant.rows"
            done
        fi
    done
    echo "pico-compare: thr run $run (report.txt, record.txt, each run's output and tables)"
    return "$status"
}

# nodrop [reps] [sizes]: the highest rate OFFERED at which nothing is lost (RFC 2544), for the four pairs of
# libraries and the control; scripts/host-bench/nodrop.py states the trial and the search.
nodrop() {
    local reps="${1:-3}" sizes="${2:-8,64,1024}"
    local batch=()
    [ "${PICO_CMP_BATCH:-0}" = 1 ] && batch=(--batch)
    echo "wz engine: $wz_engine"
    python3 -I "$root/scripts/host-bench/nodrop.py" --bin-dir "$out/bin" --reps "$reps" --sizes "$sizes" \
        --pub-cpus "$pub_cpus" --sub-cpus "$sub_cpus" --wz-env "$wz_env" "${batch[@]}"
}

# profile [size] [rate]: the system calls of the PUBLISHER of scripts/host-bench/paced_pub.c for 3 seconds at
# a stated rate, counted by `strace -f -c`, for each library. strace slows the process, so no rate is read
# from it: what it says is how many calls of each kind one put costs (the sent count is the divisor). With
# PICO_CMP_BATCH=1 the publisher batches (paced_pub -b: one window a 1 ms slot, a full batch leaving inside
# it), so the calls a put costs are those of a batched put: a batch's send and each hand-off between threads.
profile() {
    local size="${1:-1024}" rate="${2:-50000}" variant port dir sub sub_gate batch=()
    [ "${PICO_CMP_BATCH:-0}" = 1 ] && batch=(-b)
    echo "system calls of the publisher, $size B at $rate msg/s for 3 s${batch:+, batching}; publisher on $pub_cpus, subscriber on $sub_cpus; wz engine: $wz_engine"
    for variant in P W; do
        port="$(bench_port)"
        dir="$(mktemp -d)"
        compose "$variant" "$sub_cpus" timeout 60 "$out/bin/count_sub_$variant" -m peer -l "tcp/127.0.0.1:$port"
        if ! bench_launch_ready count_sub "$dir/sub" 10; then
            echo "  profile sub=$variant: NOT-MEASURED, $BENCH_WHY; it said: $(bench_said "$dir/sub")"
            bench_stop "$BENCH_PID"
            bench_gate_close "$BENCH_GATE_FD" "$dir/sub.gate"
            rm -rf "$dir"
            continue
        fi
        sub="$BENCH_PID"
        sub_gate="$BENCH_GATE_FD"
        compose "$variant" "$pub_cpus" strace -f -c -o "$dir/strace" "$out/bin/paced_pub_$variant" -m peer \
            -e "tcp/127.0.0.1:$port" -s "$size" -r "$rate" -t 3 ${PICO_CMP_DROP:+-d} "${batch[@]}"
        "${CMD[@]}" >"$dir/pub" 2>&1
        # The publisher has ended: the subscriber's end line lets it count what reached it and leave.
        printf 'end\n' >&"$sub_gate"
        wait "$sub" 2>/dev/null
        bench_gate_close "$sub_gate" "$dir/sub.gate"
        echo "  profile pub=$variant: $(tail -n 1 "$dir/pub")"
        echo "  profile sub=$variant: $(tail -n 1 "$dir/sub")"
        echo "  calls by kind (publisher, all its threads):"
        sed -n 1,14p "$dir/strace" | sed 's/^/    /'
        rm -rf "$dir"
    done
}

# tids [size] [rate]: the calls that send, receive, wait and wake of the publisher for 2 seconds, counted
# per THREAD (`strace -f -o`, then the thread ids of its own lines): which thread sends, and which threads
# hand work to each other. The first thread listed is the one that runs `main`. PICO_CMP_BATCH=1 batches the
# puts, as profile does.
tids() {
    local size="${1:-1024}" rate="${2:-5000}" variant port dir sub sub_gate batch=()
    [ "${PICO_CMP_BATCH:-0}" = 1 ] && batch=(-b)
    echo "calls per thread of the publisher, $size B at $rate msg/s for 2 s${batch:+, batching}; wz engine: $wz_engine"
    for variant in P W; do
        port="$(bench_port)"
        dir="$(mktemp -d)"
        compose "$variant" "$sub_cpus" timeout 60 "$out/bin/count_sub_$variant" -m peer -l "tcp/127.0.0.1:$port"
        if ! bench_launch_ready count_sub "$dir/sub" 10; then
            echo "  tids pub=$variant: NOT-MEASURED, $BENCH_WHY; it said: $(bench_said "$dir/sub")"
            bench_stop "$BENCH_PID"
            bench_gate_close "$BENCH_GATE_FD" "$dir/sub.gate"
            rm -rf "$dir"
            continue
        fi
        sub="$BENCH_PID"
        sub_gate="$BENCH_GATE_FD"
        compose "$variant" "$pub_cpus" strace -f -e trace=sendto,sendmsg,write,writev,futex,epoll_wait,pselect6,poll,ppoll,recvfrom,recvmsg,read -o "$dir/strace" \
            "$out/bin/paced_pub_$variant" -m peer -e "tcp/127.0.0.1:$port" -s "$size" -r "$rate" -t 2 ${PICO_CMP_DROP:+-d} \
            "${batch[@]}"
        "${CMD[@]}" >"$dir/pub" 2>&1
        # The publisher has ended: the subscriber's end line lets it count what reached it and leave.
        printf 'end\n' >&"$sub_gate"
        wait "$sub" 2>/dev/null
        bench_gate_close "$sub_gate" "$dir/sub.gate"
        echo "  tids pub=$variant: $(tail -n 1 "$dir/pub")"
        echo "  main thread: $(sed -n 1p "$dir/strace" | cut -d' ' -f1)"
        echo "  calls (count, thread id, call):"
        awk '{ split($2, a, "("); c[$1 " " a[1]]++ } END { for (k in c) print c[k], k }' "$dir/strace" | sort -rn | sed -n 1,14p | sed 's/^/    /'
        rm -rf "$dir"
    done
}

# ── the transport of subprofile and opprofile ──────────────────────────────────────────────────────────────
#
# PICO_CMP_TRANSPORT (subprofile, opprofile): tcp, the default, where the receiving side listens on
# tcp/127.0.0.1:<port> and the sending side connects to it, or multicast, where both listen on the group
# udp/224.0.0.224:<port>#iface=lo as the multicast cells of the performance matrix do (perf_matrix.py
# endpoint_args), so the counts are of the group's send and receive paths (docs/size/win-budget/ir-multicast.md).
# The window and the idle run are the same on either.
#
# THE PROGRAM'S TRANSPORT (PICO_CMP_TRANSPORT=program). A wz session may run over links the program supplies
# (zext_transport_*), and what a put pays there is not what it pays on a socket of the library's: the bytes go to a
# call of the program's. The two sides name tcp/ locators and each gives its session the bench programs' own transport
# (scripts/host-bench/program_transport.h, an AF_UNIX stream), whose instructions are in the count of both arms alike.
# zenoh-pico has no such transport, so the pair is wz's two libraries: opcount-pair, with a package's profile that
# has app-transport.
bench_transport="${PICO_CMP_TRANSPORT:-tcp}"

# bench_transport_ok: whether PICO_CMP_TRANSPORT names a transport these modes run; says why not, and fails.
bench_transport_ok() {
    case "$bench_transport" in
        tcp | multicast) return 0 ;;
        program)
            opcount_over_zext && return 0
            echo "pico-compare: NOT-MEASURED, PICO_CMP_TRANSPORT=program is wz's own (zext_transport_*): opcount-pair with a package's profile runs it, and nothing else does"
            return 1
            ;;
    esac
    echo "pico-compare: NOT-MEASURED, PICO_CMP_TRANSPORT=$bench_transport is not tcp, multicast or program"
    return 1
}

# bench_ends <port>: the endpoint words of the receiving side, in LISTEN_END, and of the sending side, in
# SEND_END, on <port> of the transport PICO_CMP_TRANSPORT names.
LISTEN_END=()
SEND_END=()
bench_ends() {
    if [ "$bench_transport" = multicast ]; then
        LISTEN_END=(-l "udp/224.0.0.224:$1#iface=lo")
        SEND_END=(-l "udp/224.0.0.224:$1#iface=lo")
    else
        LISTEN_END=(-l "tcp/127.0.0.1:$1")
        SEND_END=(-e "tcp/127.0.0.1:$1")
        if [ "$bench_transport" = program ]; then
            LISTEN_END+=(-T "wz-bench-$$-$1")
            SEND_END+=(-T "wz-bench-$$-$1")
        fi
    fi
}

# ── subprofile: where the subscriber's time goes ─────────────────────────────────────────────────────────────
#
# subprofile [size] [count] [rate]: count_sub of each library, fed [size] (8) byte messages by paced_pub of the
# same library, under four tools in turn: `strace -f -c`, `perf stat`, `perf record` and valgrind's callgrind. A
# counter charges a run's start and end (the library's load, the session's open and close, the timers of the time
# it listens) to whatever count it received, and strace and callgrind slow the subscriber too far for a rate to be
# read from them. So each arm runs twice under each counter, fed PICO_CMP_SUBPROF_BASE (2000) and [count] (12000)
# messages: what the second run counts past the first, over the messages it received past the first, is what one
# message costs, and what the two share cancels. They share it only when the two runs are the same in all but the
# count, so both put their messages over the SAME seconds, the ones [count] takes at [rate] (10000) a second, the
# smaller count at the rate that puts it in them: a publisher connected for longer in one run than in the other
# leaves the subscriber's timers and idle loop a different time with a peer and without one. callgrind runs the
# subscriber some fifty times slower, so its [rate] is PICO_CMP_SUBPROF_CALLGRIND_RATE (1000), and its subscriber
# counts only a window (scripts/host-bench/bench_window.h): from PICO_CMP_SUBPROF_GUARD_MS (1000) before the first
# put to that past the drain below, which the publisher, connected until after it, puts its run inside, so that
# the time before the publisher connects and after it leaves, where zenoh-pico's executor polls its timers in a
# loop, is in neither count; the other tools count the whole process, whose time without a peer is now as long in
# both runs, so it cancels on average and not run by run. callgrind also runs a third time with no message in the same window (the idle run), and
# "net" is the larger run past that one over its messages: the cost of a message at [rate] with nothing of the
# window's own in it, beside the difference of the two counts, which reads the cost between the two rates.
# `perf record` samples, and is read as shares of the larger run alone. The other tools' publisher waits 2 s for
# the subscriber to listen; callgrind's run starts on readiness instead (subprofile_window_trial): the subscriber
# and the publisher each say they are ready, and only then is the window's instant taken and handed to both, so a
# slow start under valgrind delays the run and cannot leave the publisher late for its instant. Every subscriber
# listens PICO_CMP_SUBPROF_SLACK_S (10) past the last put, to drain what it is behind. The libraries keep no frame
# pointers (the `ship` profile, cmake Release), so `perf record` unwinds by their unwind tables
# (PICO_CMP_SUBPROF_CALLGRAPH, default dwarf; fp for a build that keeps them). With PICO_CMP_BATCH=1 the publisher
# batches (paced_pub -b, as profile's does), so what a message costs is that of one received in a full batch.

SUBPROF_EVENTS=instructions,cycles,context-switches,cpu-migrations,cache-misses,branch-misses

# The words of PICO_CMP_KEYS (above) for the publisher and the subscriber of a subprofile run: none for one key.
SUBPROF_KEYS="${PICO_CMP_KEYS:-1}"
case "$SUBPROF_KEYS" in
    '' | *[!0-9]*)
        echo "pico-compare: PICO_CMP_KEYS is a count of keys, not $SUBPROF_KEYS" >&2
        exit 2
        ;;
esac
KEYS_PUB=()
KEYS_SUB=()
if [ "$SUBPROF_KEYS" -gt 1 ]; then
    KEYS_PUB=(-K "$SUBPROF_KEYS")
    KEYS_SUB=(-k 'thr/*')
fi

# monotonic_ns: CLOCK_MONOTONIC now, in nanoseconds: the clock of the instants the benches take with -a.
monotonic_ns() {
    python3 -I -c 'import time; print(time.clock_gettime_ns(time.CLOCK_MONOTONIC))'
}

# THE START ON READINESS (scripts/host-bench/bench_window.h). A start instant fixed before the processes of a run
# are started is a guess of how long they take to get ready, which a slow host outruns (a process under valgrind on
# busy CPUs). A bench run with -a - instead gets ready, says so ("<program>: ready to start ..."), and reads its
# start instant from its standard input; a receiver that counts a window then keeps its session until a second
# line there. The helpers below start such a process (bench_launch_ready), hand it its instant and its end through
# its gate (bench_gate), and stop what an attempt leaves running (bench_stop): subprofile_window_trial and
# opprofile_trial are each a run of them, and neither fixes an instant before every process it starts is ready.
# No mode starts a sender by a lead of time either: count_sub says the same line once its listener is bound and its
# subscriber declared, with or without -a -, so profile, tids and subprofile's whole-process tools start paced_pub
# on it (bench_launch_ready) and nodrop.py on the same line; upstream's z_pong and z_sub_thr say nothing, so rtt and
# thr start the dialer once the kernel lists the listener (bench_listening). What follows the dial (the declarations
# reaching the publisher) is the publisher's own wait: paced_pub's matching status or a group member heard, and in
# upstream's z_ping its own pause. On a group the receiver's side of it is count_sub's second line, a member heard
# (bench_heard), and the sender's span starts only once both came: subprofile's whole-process runs write paced_pub
# the line `now` then. count_sub ends in every mode on a line the script writes once its sender has ended, and
# once the sender's session left it, never by a time.

# bench_gate <fifo>: a FIFO at <fifo> for the standard input of a process that reads its start instant there, held
# open for reading and writing on a descriptor of this shell whose number is left in BENCH_GATE_FD (empty when the
# FIFO could not be made). Held both ways, the open waits for no reader and a line written waits for none, and a
# line written after its reader ended stays in the pipe instead of a SIGPIPE ending the script. The processes this
# shell starts inherit the descriptor, so a reader never sees its input end while the gate is held: an end is a
# line.
BENCH_GATE_FD=""
bench_gate() {
    BENCH_GATE_FD=""
    rm -f "$1"
    mkfifo "$1" 2>/dev/null || return 1
    exec {BENCH_GATE_FD}<>"$1"
}

# bench_gate_close <fd> [fifo]: closes a descriptor bench_gate opened and removes its FIFO; an empty fd is skipped.
bench_gate_close() {
    local fd="$1"
    [ -z "${2:-}" ] || rm -f "$2"
    [ -n "$fd" ] || return 0
    exec {fd}>&-
}

# bench_line <pid> <file> <seconds> <pattern>: waits for the process <pid> to write on <file> a line that matches the
# grep pattern, looking a tenth of a second apart: 0 once it did, 1 when it ended first, 2 when it did not in
# <seconds>. The looks are the script's and no count includes them; the bound only ends an attempt that would
# otherwise wait for ever, and starts nothing.
bench_line() {
    local pid="$1" file="$2" looks=$(($3 * 10)) pattern="$4"
    for _ in $(seq 1 "$looks"); do
        grep -q -- "$pattern" "$file" 2>/dev/null && return 0
        if ! peer_alive "$pid"; then
            grep -q -- "$pattern" "$file" 2>/dev/null && return 0
            return 1
        fi
        sleep 0.1
    done
    return 2
}

# bench_ready <pid> <file> <seconds>: bench_line for the line of bench_window.h, "<program>: ready to start".
bench_ready() {
    bench_line "$1" "$2" "$3" '^[a-z_]*: ready to start'
}

# bench_heard <what> <pid> <file> <seconds>: on a group (PICO_CMP_TRANSPORT=multicast), waits for the receiver <pid>
# to say on <file> that it heard a member of the group, the sender (count_sub, bench_window.h): a group takes a
# member's frames only from a member whose JOIN it heard
# (`vendor/zenoh-pico/src/transport/multicast/rx.c` @ `Dropping _Z_FRAME from unknown peer`), so the sender's own
# readiness, a member heard by the sender, says nothing of the receiver's. 0 at once over tcp, where the receiver
# accepted the sender's connection before the sender's declarations could reach it; 1 otherwise, why in BENCH_WHY.
bench_heard() {
    local what="$1" pid="$2" file="$3" seconds="$4"
    BENCH_WHY=""
    [ "$bench_transport" = multicast ] || return 0
    bench_line "$pid" "$file" "$seconds" '^[a-z_]*: heard a member of the group'
    case "$?" in
        0) return 0 ;;
        1) BENCH_WHY="$what ended before it heard a member of the group" ;;
        *) BENCH_WHY="$what heard no member of the group in $seconds s" ;;
    esac
    return 1
}

# bench_port_listening <:PORT in hex> [table...]: whether a TCP socket of this host listens on the port, by the
# kernel's tables (/proc/net/tcp and /proc/net/tcp6 unless tables are given): a row in state 0A (LISTEN) whose local
# address ends in the port, as the tables write it (":4E20" for 20000).
bench_port_listening() {
    local want="$1" tables=() table
    shift
    [ "$#" -gt 0 ] || set -- /proc/net/tcp /proc/net/tcp6
    for table in "$@"; do
        [ -r "$table" ] && tables+=("$table")
    done
    [ "${#tables[@]}" -gt 0 ] || return 1
    awk -v want="$want" '$4 == "0A" && substr($2, length($2) - length(want) + 1) == want { found = 1 } END { exit !found }' \
        "${tables[@]}"
}

# bench_listening <pid> <port> <seconds>: waits for the process <pid>, a program that says nothing of its readiness
# (upstream's z_pong and z_sub_thr), to listen on TCP <port>, the fact count_sub's ready line states, read off the
# kernel's tables (bench_port_listening) a tenth of a second apart: 0 once a socket listens there, 1 when the process
# ended first, 2 when none listened in <seconds>; why in BENCH_WHY. A dial before the listener is bound fails, and
# no lead of time stands for it.
bench_listening() {
    local pid="$1" port="$2" seconds="$3" hex
    hex="$(printf ':%04X' "$port")"
    BENCH_WHY=""
    for _ in $(seq 1 $((seconds * 10))); do
        bench_port_listening "$hex" && return 0
        if ! peer_alive "$pid"; then
            bench_port_listening "$hex" && return 0
            BENCH_WHY="the listener on port $port ended before it listened"
            return 1
        fi
        sleep 0.1
    done
    BENCH_WHY="nothing listened on port $port in $seconds s"
    return 2
}

# bench_launch_ready <what> <file> <seconds>: the command in CMD (compose) started in the background, its standard
# input a gate at <file>.gate (bench_gate) and its output in <file>, and awaited until it says it is ready
# (bench_ready); its pid in BENCH_PID and its gate's descriptor in BENCH_GATE_FD, each empty when there is none.
# 0 once it is ready; 1 otherwise, with why in BENCH_WHY, <what> naming the process.
BENCH_PID=""
BENCH_WHY=""
bench_launch_ready() {
    local what="$1" file="$2" seconds="$3"
    BENCH_PID=""
    BENCH_WHY=""
    if ! bench_gate "$file.gate"; then
        BENCH_WHY="no FIFO could be made at $file.gate"
        return 1
    fi
    "${CMD[@]}" <"$file.gate" >"$file" 2>&1 &
    BENCH_PID=$!
    bench_ready "$BENCH_PID" "$file" "$seconds"
    case "$?" in
        0) return 0 ;;
        1) BENCH_WHY="$what ended before it was ready" ;;
        *) BENCH_WHY="$what was not ready in $seconds s" ;;
    esac
    return 1
}

# bench_stop <pid...>: each process named that still runs stopped by SIGTERM (a bench then says where it stood) and
# waited for; an empty pid is skipped.
bench_stop() {
    local pid
    for pid in "$@"; do
        [ -n "$pid" ] || continue
        peer_alive "$pid" && kill -TERM "$pid" 2>/dev/null
        wait "$pid" 2>/dev/null
    done
}

# bench_settled <pid> <looks>: waits, up to <looks> looks a tenth of a second apart, for a process that is to end
# on its own; returns whether it did.
bench_settled() {
    local pid="$1" looks="$2"
    [ -n "$pid" ] || return 0
    for _ in $(seq 1 "$looks"); do
        peer_alive "$pid" || return 0
        sleep 0.1
    done
    return 1
}

# bench_said <file>: the last line a program of a run wrote itself, not valgrind's (whose lines begin "==").
bench_said() {
    grep -v '^==' "$1" 2>/dev/null | tail -n 1
}

# callgrind_window <stem>: the part file callgrind wrote when the window of the process of <stem> closed
# (--dump-before, bench_window.h), the one file <stem>.callgrind.<part>; fails when there is not exactly one.
callgrind_window() {
    local files=() glob
    glob="$(shopt -p nullglob)"
    shopt -s nullglob
    files=("$1".callgrind.[0-9]*)
    eval "$glob"
    [ "${#files[@]}" -eq 1 ] || return 1
    echo "${files[0]}"
}

# callgrind_calls <callgrind file> <function>: how many times the run called the function of that exact name, the
# calls of every caller summed: the `calls=` lines under each `cfn=` that names it, where callgrind writes a name
# once with its number and the number alone after that.
callgrind_calls() {
    python3 -I - "$1" "$2" <<'PY'
import re
import sys

names, total, into = {}, 0, False
line_of_fn = re.compile(r"^(c?fn)=(?:\((\d+)\)(?: (.*))?|(.*))$")
with open(sys.argv[1], encoding="utf-8", errors="replace") as lines:
    for line in lines:
        line = line.rstrip("\n")
        found = line_of_fn.match(line)
        if found:
            kind, number, given, plain = found.groups()
            if number is not None and given is not None:
                names[number] = given
            name = names.get(number) if number is not None else plain
            into = kind == "cfn" and name == sys.argv[2]
        elif into and line.startswith("calls="):
            total += int(line[len("calls="):].split()[0])
print(total)
PY
}

# callgrind_entries <callgrind file> <regex>: how many times code outside the functions whose names match <regex>
# entered one of them: the calls of every edge into a matching function from a function that does not match, so a
# libc wrapper that calls its own internal name is counted once. Read as the reads or waits a window made, it is the
# same on both arms, which name their own loops differently.
callgrind_entries() {
    python3 -I - "$1" "$2" <<'PY'
import re
import sys

wanted = re.compile(sys.argv[2])
names, total, current, into = {}, 0, "", False
line_of_fn = re.compile(r"^(c?fn)=(?:\((\d+)\)(?: (.*))?|(.*))$")
with open(sys.argv[1], encoding="utf-8", errors="replace") as lines:
    for line in lines:
        line = line.rstrip("\n")
        found = line_of_fn.match(line)
        if found:
            kind, number, given, plain = found.groups()
            if number is not None and given is not None:
                names[number] = given
            name = names.get(number) if number is not None else plain
            if kind == "fn":
                current, into = name or "", False
            else:
                into = bool(name) and wanted.fullmatch(name) is not None and wanted.fullmatch(current) is None
        elif into and line.startswith("calls="):
            total += int(line[len("calls="):].split()[0])
print(total)
PY
}

# callgrind_call_table <idle file> <hi file> <messages> <reads> <top>: the functions called most often a received
# message, each function's calls from every caller in the larger run's window past the idle run's, over the
# <messages> the larger run received past it, and over the <reads> of its link it made past it (callgrind_entries
# of SUBPROF_READS): how many turns, looks, locks and hands one message and one read cost. Calls are exact where a
# function has a body of its own; one the compiler inlined has none and is not listed.
callgrind_call_table() {
    python3 -I - "$@" <<'PY'
import re
import sys

line_of_fn = re.compile(r"^(c?fn)=(?:\((\d+)\)(?: (.*))?|(.*))$")


def calls(path):
    names, into, totals = {}, None, {}
    with open(path, encoding="utf-8", errors="replace") as lines:
        for line in lines:
            line = line.rstrip("\n")
            found = line_of_fn.match(line)
            if found:
                kind, number, given, plain = found.groups()
                if number is not None and given is not None:
                    names[number] = given
                name = names.get(number) if number is not None else plain
                into = name if kind == "cfn" else None
            elif into and line.startswith("calls="):
                totals[into] = totals.get(into, 0) + int(line[len("calls="):].split()[0])
    return totals


idle, hi = calls(sys.argv[1]), calls(sys.argv[2])
messages, reads, top = int(sys.argv[3]), int(sys.argv[4]), int(sys.argv[5])
rows = [((hi.get(name, 0) - idle.get(name, 0)), name) for name in set(hi) | set(idle)]
rows = sorted((row for row in rows if row[0] > 0), key=lambda row: (-row[0], row[1]))
print(f"    {'a message':>12} {'a read':>12}  function")
for made, name in rows[:top]:
    a_read = f"{made / reads:>12.2f}" if reads > 0 else f"{'-':>12}"
    print(f"    {made / messages:>12.3f} {a_read}  {name}")
PY
}

# What a turn of a receive loop is made of, the same on both arms: the reads it makes of its link and the waits it
# makes for one. Ir per received message is a figure of the code only while these per message agree between the
# two runs read against each other: a run whose messages arrived more of them a read spends fewer turns a message,
# and its Ir per message falls with no change of code (2026-12-02: one tree read W 3,911 and 3,718 Ir a message
# in two runs, its loop turns a message 0.98 and 0.91).
SUBPROF_READS='(__libc_)?(recv|recvfrom|recvmsg|recvmmsg|read)'
SUBPROF_WAITS='(__libc_|__)?(poll|ppoll|epoll_wait|epoll_pwait|select|pselect6?)'

# The benches subprofile runs and the family they are of: the pico family's built for subprofile above, the
# zenoh-c family's by subprofile-c's build.
subprofile_bin="$out/bin"
if [ -n "$package_profile" ]; then
    subprofile_family="pico: P zenoh-pico, W the package of the profile $package_said"
else
    subprofile_family="pico: P zenoh-pico, W the wz library of the default build"
fi

# subprofile_pace <count> <seconds>: the rate paced_pub is given to put <count> messages over <seconds>.
subprofile_pace() {
    awk -v c="$1" -v s="$2" 'BEGIN { printf "%.6f", c / s }'
}

# subprofile_trial <tool> <variant> <count> <seconds> <size> <slack> <stem>: one run of the subscriber of <variant>
# under <tool> (strace, perfstat or perfrecord), and of the publisher putting <count> messages over <seconds>, each
# step on the fact before it, each bounded by PICO_CMP_SUBPROF_READY_S:
#   * the subscriber says it is ready (its listener bound and its subscriber declared), then the publisher is
#     started and says it is ready once its own matching status, or on a group a member heard, says the subscriber
#     is known (bench_launch_ready, both);
#   * on a group the subscriber says it heard the publisher (bench_heard);
#   * the publisher is written `now` and puts; these tools count the whole process, so no instant is shared;
#   * once the publisher has ended the subscriber is written its end line, and leaves once the publisher's session
#     has left it.
# A step that fails ends the run, and why is added to <stem>.pub. Leaves <stem>.sub, <stem>.pub and the tool's files.
# [side] is the process under the tool: sub (the default), its files under <stem>, or pub (thr_tool), its files under
# <stem>.pub; perf stat counts [events] (subprofile_words), and [pub words...] are the publisher's own besides.
subprofile_trial() {
    local tool="$1" variant="$2" count="$3" seconds="$4" size="$5" slack="$6" stem="$7" side="${8:-sub}" events="${9:-}"
    local ready="${PICO_CMP_SUBPROF_READY_S:-60}" life sub sub_gate pub="" pub_gate="" why="" batch=()
    local sub_tool=() pub_tool=() pub_words=("${@:10}")
    [ "${PICO_CMP_BATCH:-0}" = 1 ] && batch=(-b)
    if [ "$side" = pub ]; then
        subprofile_words "$tool" "$stem.pub" "$events"
        pub_tool=("${SUBPROF_WORDS[@]}")
    else
        subprofile_words "$tool" "$stem" "$events"
        sub_tool=("${SUBPROF_WORDS[@]}")
    fi
    bench_ends "$(bench_port)"
    rm -f "$stem.sub" "$stem.pub"
    # What a process of the run may live at most, the readiness bounds and count_sub's leave bound included: a bound
    # for timeout(1) only.
    life=$((3 * ready + seconds + slack + 120))
    compose "$variant" "$sub_cpus" timeout "$life" ${sub_tool[@]+"${sub_tool[@]}"} "$subprofile_bin/count_sub_$variant" \
        -m peer "${LISTEN_END[@]}" "${KEYS_SUB[@]}"
    bench_launch_ready "the subscriber on ${LISTEN_END[1]}" "$stem.sub" "$ready" || why="$BENCH_WHY"
    sub="$BENCH_PID"
    sub_gate="$BENCH_GATE_FD"
    if [ -z "$why" ]; then
        compose "$variant" "$pub_cpus" timeout "$life" ${pub_tool[@]+"${pub_tool[@]}"} "$subprofile_bin/paced_pub_$variant" \
            -m peer "${SEND_END[@]}" -s "$size" -r "$(subprofile_pace "$count" "$seconds")" -t "$seconds" -a - \
            -M "$ready" "${batch[@]}" "${KEYS_PUB[@]}" ${pub_words[@]+"${pub_words[@]}"}
        bench_launch_ready paced_pub "$stem.pub" "$ready" || why="$BENCH_WHY"
        pub="$BENCH_PID"
        pub_gate="$BENCH_GATE_FD"
    fi
    [ -n "$why" ] || bench_heard "the subscriber on ${LISTEN_END[1]}" "$sub" "$stem.sub" "$ready" || why="$BENCH_WHY"
    if [ -z "$why" ]; then
        printf 'now\n' >&"$pub_gate"
        wait "$pub" 2>/dev/null
        # The publisher has ended: the subscriber's end line lets it count what reached it and leave.
        printf 'end\n' >&"$sub_gate"
        wait "$sub" 2>/dev/null
    else
        bench_stop "$pub" "$sub"
        echo "pico-compare: the run did not start, $why; paced_pub said: $(bench_said "$stem.pub"); count_sub said: $(bench_said "$stem.sub")" \
            >>"$stem.pub"
    fi
    bench_gate_close "$sub_gate" "$stem.sub.gate"
    bench_gate_close "$pub_gate" "$stem.pub.gate"
}

# subprofile_window_trial <variant> <count> <seconds> <size> <slack> <guard> <stem>: callgrind's run of the subscriber
# of <variant>, counting the window of bench_window.h, and of the publisher putting <count> messages over <seconds>,
# started on readiness (bench_launch_ready), not by an instant fixed before either ran:
#   * count_sub, under callgrind, listens on a port of bench_port and says it is ready once its subscriber is
#     declared; then paced_pub says it is ready once its publisher's matching status says the subscriber's
#     declaration has reached it, or on a group once a member was heard (bench_wait_matching, bounded by
#     PICO_CMP_SUBPROF_READY_S as the readiness is), and on a group the subscriber says it heard the publisher
#     (bench_heard);
#   * then the start instant, the first put, is taken <guard> ms plus PICO_CMP_SUBPROF_START_MS (2000) from that
#     and written to both, so the window, which opens <guard> ms before it, opens after both were ready and the
#     publisher's session was open more than the guard before it (window_lead_ok);
#   * the window closes <slack> s and <guard> ms past the end of <seconds>; the publisher stays connected twice the
#     guard past that, and the subscriber keeps its session until a second line on its input, written once the
#     publisher has ended.
# A process that ends, or does not say it is ready in PICO_CMP_SUBPROF_READY_S (60) seconds, ends the attempt with
# what each said, a line of the report, and the run starts again on another port, up to PICO_CMP_SUBPROF_TRIES (3)
# times; after the last it adds why to <stem>.pub and returns 3. Leaves <stem>.sub, <stem>.pub,
# <stem>.callgrind.<part> (the window) and <stem>.callgrind (what followed it).
subprofile_window_trial() {
    local variant="$1" count="$2" seconds="$3" size="$4" slack="$5" guard="$6" stem="$7"
    local ready="${PICO_CMP_SUBPROF_READY_S:-60}" start_ms="${PICO_CMP_SUBPROF_START_MS:-2000}"
    local tries="${PICO_CMP_SUBPROF_TRIES:-3}" try sub pub sub_gate pub_gate start life why batch=()
    [ "${PICO_CMP_BATCH:-0}" = 1 ] && batch=(-b)
    # What a process of the run may live at most, the readiness bounds included: a bound for timeout(1) only.
    life=$((2 * ready + seconds + slack + (start_ms + 3 * guard) / 1000 + 120))
    for try in $(seq 1 "$tries"); do
        bench_ends "$(bench_port)"
        rm -f "$stem".callgrind* "$stem.sub" "$stem.pub"
        why=""
        pub=""
        pub_gate=""
        subprofile_words callgrind "$stem"
        compose "$variant" "$sub_cpus" timeout "$life" "${SUBPROF_WORDS[@]}" "--zero-before=bench_window_open*" \
            "--dump-before=bench_window_close*" "$subprofile_bin/count_sub_$variant" -m peer \
            "${LISTEN_END[@]}" -a - -t $((seconds + slack)) -g "$guard" "${KEYS_SUB[@]}"
        bench_launch_ready "the subscriber on ${LISTEN_END[1]}" "$stem.sub" "$ready" || why="$BENCH_WHY"
        sub="$BENCH_PID"
        sub_gate="$BENCH_GATE_FD"
        if [ -z "$why" ]; then
            compose "$variant" "$pub_cpus" timeout "$life" "$subprofile_bin/paced_pub_$variant" -m peer \
                "${SEND_END[@]}" -s "$size" -r "$(subprofile_pace "$count" "$seconds")" -t "$seconds" -a - -M "$ready" \
                -g $((slack * 1000 + 2 * guard)) "${batch[@]}" "${KEYS_PUB[@]}"
            bench_launch_ready paced_pub "$stem.pub" "$ready" || why="$BENCH_WHY"
            pub="$BENCH_PID"
            pub_gate="$BENCH_GATE_FD"
        fi
        [ -n "$why" ] || bench_heard "the subscriber on ${LISTEN_END[1]}" "$sub" "$stem.sub" "$ready" || why="$BENCH_WHY"
        if [ -z "$why" ]; then
            start=$(($(monotonic_ns) + (guard + start_ms) * 1000000))
            printf '%s\n' "$start" >&"$sub_gate"
            printf '%s\n' "$start" >&"$pub_gate"
            wait "$pub" 2>/dev/null
            # The publisher has ended, past the window; the subscriber's second line lets it leave.
            printf 'end\n' >&"$sub_gate"
            wait "$sub" 2>/dev/null
            bench_gate_close "$sub_gate" "$stem.sub.gate"
            bench_gate_close "$pub_gate" "$stem.pub.gate"
            return 0
        fi
        bench_stop "$pub" "$sub"
        bench_gate_close "$sub_gate" "$stem.sub.gate"
        bench_gate_close "$pub_gate" "$stem.pub.gate"
        echo "  callgrind sub=$variant n=$count: $why (try $try of $tries); paced_pub said: $(bench_said "$stem.pub"); count_sub said: $(bench_said "$stem.sub")" \
            | tee -a "${stem%/*}/report.txt"
    done
    echo "pico-compare: paced_pub not run, $why in $tries tries (see ${stem##*/}.sub and the report)" >>"$stem.pub"
    return 3
}

# subprofile_number <file> <word>: the number a program printed after `<word>=` on its last line that has one.
subprofile_number() {
    sed -n "s/.*$2=\([0-9][0-9]*\).*/\1/p" "$1" 2>/dev/null | tail -n 1
}

# subprofile_ir <callgrind file>: the instructions a run executed in all, from the file's own total.
subprofile_ir() {
    sed -n 's/^\(summary\|totals\): *\([0-9][0-9]*\).*/\2/p' "$1" 2>/dev/null | tail -n 1
}

# subprofile_table <strace|perfstat|annotate> <lower> <upper> <messages> [top]: the rows of two runs' tables, each
# system call kind's count (strace -c), each event's count (perf stat -x) or each function's instructions
# (callgrind_annotate) in the upper run past the lower one, over the <messages> the upper run received past the
# lower; the largest first, the first [top] of them. A table with no row prints nothing.
subprofile_table() {
    python3 -I - "$@" <<'PY'
import re
import sys

kind, lower, upper, messages = sys.argv[1], sys.argv[2], sys.argv[3], int(sys.argv[4])
top = int(sys.argv[5]) if len(sys.argv) > 5 else 0
# callgrind_annotate's row: the count, a share when it prints one, then the function.
ROW = re.compile(r"^\s*([\d,]+)\s+(?:\(\s*[\d.]+%\)\s+)?(\S.*?)\s*$")
# A hybrid CPU's counters come one row per core type (`cpu_core/cycles/`), and a restricted one carries `:u`.
PMU = re.compile(r"^cpu_\w+/(.*)/$")
# Only a trailing modifier is cut: a tracepoint's name keeps its subsystem (`syscalls:sys_enter_futex`).
MODIFIER = re.compile(r":[ukhGHpPSDIW]+$")


def strace_rows(path):
    rows = {}
    for line in open(path, errors="replace"):
        words = line.split()
        # "% time  seconds  usecs/call  calls  [errors]  syscall": the calls are the fourth word either way.
        if len(words) < 5 or words[0].startswith(("%", "-")) or words[-1] == "total":
            continue
        try:
            rows[words[-1]] = int(words[3])
        except ValueError:
            pass
    return rows


def perfstat_rows(path):
    rows = {}
    for line in open(path, errors="replace"):
        fields = line.strip().split(",")
        if len(fields) < 3 or line.startswith("#"):
            continue
        try:
            value = int(float(fields[0]))
        except ValueError:
            # "<not counted>" or "<not supported>": a core type the process did not run on, or no such counter.
            continue
        event = MODIFIER.sub("", PMU.sub(r"\1", fields[2]))
        rows[event] = rows.get(event, 0) + value
    return rows


def annotate_rows(path):
    rows = {}
    for line in open(path, errors="replace"):
        match = ROW.match(line)
        if match and match.group(2) != "PROGRAM TOTALS":
            name = match.group(2)
            rows[name] = rows.get(name, 0) + int(match.group(1).replace(",", ""))
    return rows


read = {"strace": strace_rows, "perfstat": perfstat_rows}.get(kind, annotate_rows)
low, high = read(lower), read(upper)
rows = sorted(((high.get(k, 0) - low.get(k, 0), k) for k in set(low) | set(high)), reverse=True)
for extra, name in rows[:top] if top else rows:
    print(f"    {extra / messages:14.3f}  {name}")
PY
}

# subprofile_words <tool> <stem> [events]: the words in front of the subscriber of a run under <tool>, in
# SUBPROF_WORDS, its files under <stem>; perf stat counts [events], SUBPROF_EVENTS unless they are given. The window
# run of callgrind adds its window's options (subprofile_window_trial).
SUBPROF_WORDS=()
subprofile_words() {
    case "$1" in
        strace) SUBPROF_WORDS=(strace -f -c -o "$2.strace") ;;
        perfstat) SUBPROF_WORDS=(perf stat -x "," -o "$2.perfstat" -e "${3:-$SUBPROF_EVENTS}" --) ;;
        perfrecord)
            SUBPROF_WORDS=(perf record -g --call-graph "${PICO_CMP_SUBPROF_CALLGRAPH:-dwarf}" -o "$2.perf.data" --)
            ;;
        *)
            SUBPROF_WORDS=(valgrind --tool=callgrind "--callgrind-out-file=$2.callgrind")
            if subprofile_separate; then
                SUBPROF_WORDS+=(--separate-threads=yes)
            fi
            ;;
    esac
}

# subprofile_separate: whether the subscriber's runs under callgrind keep each thread apart, and the arm is judged
# by its receiving threads (subprofile_arm_threads): always for the zenoh-c family (subprofile-c), whose arms run
# several threads a process that take turns at the receive, and on request (PICO_CMP_SEPARATE_THREADS=1).
subprofile_separate() {
    [ "${subprofile_by_thread:-0}" = 1 ] || [ "${PICO_CMP_SEPARATE_THREADS:-0}" = 1 ]
}

# subprofile_window_ir <stem>: the instructions the window of a run kept apart by thread executed in all, its
# threads' totals (<stem>.callgrind.<part>-<T>) summed; nothing where a file left no total or there is none.
subprofile_window_ir() {
    local files=() glob file ir sum=0
    glob="$(shopt -p nullglob)"
    shopt -s nullglob
    files=("$1".callgrind.[0-9]*-[0-9]*)
    eval "$glob"
    [ "${#files[@]}" -gt 0 ] || return 0
    for file in "${files[@]}"; do
        ir="$(subprofile_ir "$file")"
        [ -n "$ir" ] || return 0
        sum=$((sum + ir))
    done
    echo "$sum"
}

# subprofile_arm_threads <variant> <idle> <lo> <hi> <base> <count> <messages> <run>: subprofile_arm's callgrind
# lines where the runs kept each thread apart: every thread's line with the idle run's net, then the verdict, the
# receiving threads' instructions per received message (op_stages.py received: the threads that called count_sub's
# callback, PICO_CMP_SUBPROF_CALLBACK, in the window), which goes to <run>/per-message.tsv with every thread's.
# Another thread's work (a runtime's timers, the program's own thread) is then not charged to the receive.
subprofile_arm_threads() {
    local variant="$1" idle="$2" lo="$3" hi="$4" base="$5" count="$6" messages="$7" run="$8"
    local ir_0 ir_lo ir_hi recv_0 recv_hi net rc=0
    ir_0="$(subprofile_window_ir "$idle")"
    ir_lo="$(subprofile_window_ir "$lo")"
    ir_hi="$(subprofile_window_ir "$hi")"
    recv_0="$(subprofile_number "$idle.sub" in_window)"
    recv_hi="$(subprofile_number "$hi.sub" in_window)"
    if [ -z "$ir_0" ] || [ -z "$ir_lo" ] || [ -z "$ir_hi" ] || [ -z "$recv_0" ] || [ "$recv_hi" -le "$recv_0" ]; then
        echo "  callgrind sub=$variant: NOT-MEASURED, a window left no thread's total or the idle run no count (see $idle.sub, $lo.sub and $hi.sub)"
        return 2
    fi
    net="$(awk -v a="$ir_0" -v b="$ir_hi" -v m="$((recv_hi - recv_0))" 'BEGIN { printf "%.1f", (b - a) / m }')"
    echo "  callgrind sub=$variant: every thread, Ir in the window n=0 $ir_0 (received $recv_0), n=$base $ir_lo, n=$count $ir_hi; net $net (n=$count past the idle run, over $((recv_hi - recv_0)))"
    python3 -I "$root/scripts/host-bench/op_stages.py" received --lo "$lo" --hi "$hi" --messages "$messages" \
        --callback "${PICO_CMP_SUBPROF_CALLBACK:-on_sample*}" --arm "$variant" --tsv "$run/per-message.tsv" 2>&1 || rc=$?
    if [ "$rc" != 0 ]; then
        echo "  callgrind sub=$variant: NOT-MEASURED, op_stages.py received exit $rc (2: refused)"
        return 2
    fi
}

# subprofile_refusal <tool> <stem> [events]: <tool>'s words (subprofile_words) run on true(1): says nothing and answers 0
# when it ran, else says the first two lines the tool said and answers 1. A host can keep a tool on PATH and refuse
# it (perf above the perf_event_paranoid it allows, strace where ptrace is denied), which is that tool's leg not
# measured, read before any run, and not a subscriber that ends before it was ready.
subprofile_refusal() {
    subprofile_words "$1" "$2" "${3:-}"
    "${SUBPROF_WORDS[@]}" true >"$2.probe" 2>&1 && return 0
    awk 'NF { printf "%s%s", (n++ ? " " : ""), $0; if (n == 2) exit }' "$2.probe"
    return 1
}

# subprofile_has <tool>: whether the programs the leg runs are on PATH.
subprofile_has() {
    case "$1" in
        strace) command -v strace >/dev/null 2>&1 ;;
        perfstat | perfrecord) command -v perf >/dev/null 2>&1 ;;
        *) command -v valgrind >/dev/null 2>&1 && command -v callgrind_annotate >/dev/null 2>&1 ;;
    esac
}

# subprofile_records <stem> <variant> <listing>: the top 25 rows of `perf report` of one run, without children or
# with them, its whole listing left beside the data.
subprofile_records() {
    local stem="$1" variant="$2" listing="$3"
    perf report -i "$stem.perf.data" --stdio "--$listing" --sort dso,symbol -g none --percent-limit 0 \
        >"$stem.$listing.txt" 2>&1
    echo "  perf record sub=$variant: top 25 by share of samples, --$listing:"
    grep -E '^ +[0-9]+\.[0-9]+%' "$stem.$listing.txt" | head -n 25 | sed 's/^/  /'
}

# window_lead_ok <sender output> <guard ms> <what>: whether the sender's session was open (open_lead_ms=) longer
# before the start instant than the receiver's window opens before it, so that the window holds no time without
# a peer; says why not, and fails, when it was not.
window_lead_ok() {
    local lead
    lead="$(subprofile_number "$1" open_lead_ms)"
    [ -n "$lead" ] && [ "$lead" -gt "$2" ] && return 0
    echo "  $3: NOT-MEASURED, in ${1##*/} the sender's session was open ${lead:-?} ms before the start instant, not more than the window's guard of $2 ms"
    return 1
}

# subprofile_arm <tool> <variant> <base> <count> <guard> <run>: the lines of one arm under one tool, from its runs;
# returns 2 when the arm was not measured. Under callgrind the counts are those of the subscriber's window, the
# idle run's included, and the arm's two figures go to <run>/per-message.tsv.
subprofile_arm() {
    local tool="$1" variant="$2" base="$3" count="$4" guard="$5" run="$6"
    local lo="$run/$tool-$variant-$base" hi="$run/$tool-$variant-$count" idle="$run/$tool-$variant-0"
    local sent_lo sent_hi recv_0 recv_lo recv_hi messages ir_0 ir_lo ir_hi cg_0 cg_lo cg_hi per net listing rows
    local word=received stem
    # Under callgrind the divisor is what the subscriber received inside the window its instructions are of.
    [ "$tool" = callgrind ] && word=in_window
    sent_hi="$(subprofile_number "$hi.pub" sent)"
    recv_hi="$(subprofile_number "$hi.sub" "$word")"
    if [ "$tool" = perfrecord ]; then
        echo "  perf record sub=$variant: n=$count sent=${sent_hi:-?} received=${recv_hi:-?}"
        if [ ! -s "$hi.perf.data" ]; then
            echo "  perf record sub=$variant: NOT-MEASURED, perf left no samples (perf_event_paranoid=$(cat /proc/sys/kernel/perf_event_paranoid 2>/dev/null); see $hi.sub)"
            return 2
        fi
        subprofile_records "$hi" "$variant" no-children
        subprofile_records "$hi" "$variant" children
        return 0
    fi
    sent_lo="$(subprofile_number "$lo.pub" sent)"
    recv_lo="$(subprofile_number "$lo.sub" "$word")"
    echo "  $tool sub=$variant: n=$base sent=${sent_lo:-?} $word=${recv_lo:-?}; n=$count sent=${sent_hi:-?} $word=${recv_hi:-?}"
    if [ -z "$recv_lo" ] || [ -z "$recv_hi" ] || [ "$recv_hi" -le "$recv_lo" ]; then
        echo "  $tool sub=$variant: NOT-MEASURED, the larger run did not receive more than the smaller one"
        echo "    publisher said: $(tail -n 2 "$hi.pub" 2>/dev/null | tr '\n' '|')"
        echo "    subscriber said: $(tail -n 2 "$hi.sub" 2>/dev/null | tr '\n' '|')"
        return 2
    fi
    messages=$((recv_hi - recv_lo))
    # A message put and never received is not in the divisor; saying so keeps a short drain from passing unseen.
    if [ "$recv_lo" != "${sent_lo:-}" ] || [ "$recv_hi" != "${sent_hi:-}" ]; then
        echo "  $tool sub=$variant: $word is not sent; the costs below are over the messages received"
    fi
    case "$tool" in
        strace | perfstat)
            if [ ! -s "$lo.$tool" ] || [ ! -s "$hi.$tool" ]; then
                echo "  $tool sub=$variant: NOT-MEASURED, $tool left no table (see $lo.sub and $hi.sub)"
                return 2
            fi
            rows="$(subprofile_table "$tool" "$lo.$tool" "$hi.$tool" "$messages")"
            if [ -z "$rows" ]; then
                echo "  $tool sub=$variant: NOT-MEASURED, $tool counted nothing (see $lo.$tool and $hi.$tool)"
                return 2
            fi
            echo "  $tool sub=$variant: per received message (n=$count past n=$base, over $messages messages):"
            echo "$rows"
            return 0
            ;;
    esac
    for stem in "$idle" "$lo" "$hi"; do
        window_lead_ok "$stem.pub" "$guard" "callgrind sub=$variant" || return 2
    done
    if subprofile_separate; then
        subprofile_arm_threads "$variant" "$idle" "$lo" "$hi" "$base" "$count" "$messages" "$run"
        return
    fi
    if ! cg_0="$(callgrind_window "$idle")" || ! cg_lo="$(callgrind_window "$lo")" \
        || ! cg_hi="$(callgrind_window "$hi")"; then
        echo "  callgrind sub=$variant: NOT-MEASURED, a subscriber left no window dump (see $idle.sub, $lo.sub and $hi.sub)"
        return 2
    fi
    ir_0="$(subprofile_ir "$cg_0")"
    ir_lo="$(subprofile_ir "$cg_lo")"
    ir_hi="$(subprofile_ir "$cg_hi")"
    recv_0="$(subprofile_number "$idle.sub" in_window)"
    if [ -z "$ir_0" ] || [ -z "$ir_lo" ] || [ -z "$ir_hi" ] || [ -z "$recv_0" ] || [ "$recv_hi" -le "$recv_0" ]; then
        echo "  callgrind sub=$variant: NOT-MEASURED, a window left no total or the idle run no count (see $idle.sub, $lo.sub and $hi.sub)"
        return 2
    fi
    per="$(awk -v a="$ir_lo" -v b="$ir_hi" -v m="$messages" 'BEGIN { printf "%.1f", (b - a) / m }')"
    net="$(awk -v a="$ir_0" -v b="$ir_hi" -v m="$((recv_hi - recv_0))" 'BEGIN { printf "%.1f", (b - a) / m }')"
    echo "  callgrind sub=$variant: Ir in the window n=0 $ir_0 (received $recv_0), n=$base $ir_lo, n=$count $ir_hi; per received message $per (n=$count past n=$base, over $messages messages); net $net (n=$count past the idle run, over $((recv_hi - recv_0)))"
    printf '%s\t%s\t%s\n' "$variant" "$per" "$net" >>"$run/per-message.tsv"
    local reads_0 reads_hi waits_0 waits_hi reads waits
    reads_0="$(callgrind_entries "$cg_0" "$SUBPROF_READS")"
    reads_hi="$(callgrind_entries "$cg_hi" "$SUBPROF_READS")"
    waits_0="$(callgrind_entries "$cg_0" "$SUBPROF_WAITS")"
    waits_hi="$(callgrind_entries "$cg_hi" "$SUBPROF_WAITS")"
    reads="$(awk -v a="$reads_0" -v b="$reads_hi" -v m="$((recv_hi - recv_0))" 'BEGIN { printf "%.3f", (b - a) / m }')"
    waits="$(awk -v a="$waits_0" -v b="$waits_hi" -v m="$((recv_hi - recv_0))" 'BEGIN { printf "%.3f", (b - a) / m }')"
    echo "  callgrind sub=$variant: reads $reads and waits $waits a received message (n=$count past the idle run)"
    printf '%s\t%s\t%s\n' "$variant" "$reads" "$waits" >>"$run/per-message-io.tsv"
    echo "  callgrind sub=$variant: top ${PICO_CMP_SUBPROF_CALLS:-40} functions by calls a received message and a read (n=$count past the idle run):"
    callgrind_call_table "$cg_0" "$cg_hi" $((recv_hi - recv_0)) $((reads_hi - reads_0)) "${PICO_CMP_SUBPROF_CALLS:-40}"
    for listing in no yes; do
        callgrind_annotate --threshold=100 --inclusive="$listing" "$cg_0" >"$idle.inclusive-$listing.txt" 2>&1
        callgrind_annotate --threshold=100 --inclusive="$listing" "$cg_lo" >"$lo.inclusive-$listing.txt" 2>&1
        callgrind_annotate --threshold=100 --inclusive="$listing" "$cg_hi" >"$hi.inclusive-$listing.txt" 2>&1
        echo "  callgrind sub=$variant: top 25 functions by Ir per received message, inclusive=$listing:"
        subprofile_table annotate "$lo.inclusive-$listing.txt" "$hi.inclusive-$listing.txt" "$messages" 25
    done
    echo "  callgrind sub=$variant: top 25 functions by Ir per received message net of the idle run, inclusive=no:"
    subprofile_table annotate "$idle.inclusive-no.txt" "$hi.inclusive-no.txt" $((recv_hi - recv_0)) 25
}

# subprofile_summary <per-message.tsv> [first] [second]: callgrind's two figures of each arm, P and W and W over P,
# named first and second (per and net; receiving and process where the arms were judged by thread).
subprofile_summary() {
    python3 -I - "$@" <<'PY'
import sys

first = sys.argv[2] if len(sys.argv) > 3 else "per"
second = sys.argv[3] if len(sys.argv) > 3 else "net"
rows = {}
for line in open(sys.argv[1], encoding="utf-8"):
    arm, per, net = line.rstrip("\n").split("\t")
    rows[arm] = (float(per), float(net))


def show(arm, i):
    return f"{rows[arm][i]:>12.1f}" if arm in rows else f"{'-':>12}"


def ratio(i):
    return f"{rows['W'][i] / rows['P'][i]:>7.2f}" if "P" in rows and "W" in rows and rows["P"][i] else f"{'-':>7}"


if first == "receiving":
    print("  summary, callgrind Ir per received message (receiving: the threads that called the callback; "
          "process: every thread), the larger run past the smaller:")
else:
    print("  summary, callgrind Ir per received message (net: the larger run past the idle run of the same window):")
print(f"    {'':<10} {'P':>12} {'W':>12} {'W/P':>7}")
print(f"    {first:<10} {show('P', 0)} {show('W', 0)} {ratio(0)}")
print(f"    {second:<10} {show('P', 1)} {show('W', 1)} {ratio(1)}")
PY
}

# subprofile_io_summary <per-message-io.tsv>: the reads and waits a received message of each arm, beside the Ir
# summary: two runs' Ir per message are read against each other only where these agree (SUBPROF_READS).
subprofile_io_summary() {
    python3 -I - "$1" <<'PY'
import sys

rows = {}
for line in open(sys.argv[1], encoding="utf-8"):
    arm, reads, waits = line.rstrip("\n").split("\t")
    rows[arm] = (float(reads), float(waits))
print("  summary, the receive loop a received message (Ir per message compares code only where these agree):")
print(f"    {'':<10} {'P':>12} {'W':>12}")
for i, what in enumerate(("reads", "waits")):
    cells = "".join(f" {rows[a][i]:>12.3f}" if a in rows else f" {'-':>12}" for a in ("P", "W"))
    print(f"    {what:<10}{cells}")
PY
}

subprofile() {
    local size="${1:-8}" count="${2:-12000}" rate="${3:-10000}" base="${PICO_CMP_SUBPROF_BASE:-2000}"
    local cg_rate="${PICO_CMP_SUBPROF_CALLGRIND_RATE:-1000}"
    local slack="${PICO_CMP_SUBPROF_SLACK_S:-10}" guard="${PICO_CMP_SUBPROF_GUARD_MS:-1000}"
    local run tool variant n trial_rate seconds why status=0 counts=()
    for n in "$size" "$count" "$rate" "$base" "$cg_rate" "$slack" "$guard" "${PICO_CMP_SUBPROF_READY_S:-60}" \
        "${PICO_CMP_SUBPROF_START_MS:-2000}" "${PICO_CMP_SUBPROF_TRIES:-3}" "${PICO_CMP_SUBPROF_CALLS:-40}"; do
        [[ "$n" =~ ^[0-9]+$ ]] || { echo "pico-compare: NOT-MEASURED, $n is not a whole number"; exit 2; }
    done
    [ "$rate" -gt 0 ] && [ "$cg_rate" -gt 0 ] && [ "$count" -gt "$base" ] \
        || { echo "pico-compare: NOT-MEASURED, a rate is 0 or [count] $count is not above PICO_CMP_SUBPROF_BASE $base"; exit 2; }
    [ "${PICO_CMP_SUBPROF_TRIES:-3}" -ge 1 ] \
        || { echo "pico-compare: NOT-MEASURED, PICO_CMP_SUBPROF_TRIES is 0, and a run needs one try"; exit 2; }
    bench_transport_ok || exit 2
    run="$(bench_run_dir subprofile)"
    bench_keep_last subprofile "$run"
    mkdir -p "$run"
    : >"$run/per-message.tsv"
    : >"$run/per-message-io.tsv"
    {
        echo "tree=$(git rev-parse HEAD)"
        echo "host=$(hostname)"
        echo "kernel=$(uname -r)"
        echo "cpu=$(sed -n 's/^model name[[:space:]]*: //p' /proc/cpuinfo | head -1)"
        echo "perf_event_paranoid=$(cat /proc/sys/kernel/perf_event_paranoid 2>/dev/null)"
        echo "perf=$(perf --version 2>/dev/null)"
        echo "valgrind=$(valgrind --version 2>/dev/null)"
        echo "strace=$(strace -V 2>/dev/null | head -1)"
        echo "family=$subprofile_family"
        echo "size=$size base=$base count=$count rate=$rate callgrind_rate=$cg_rate slack_s=$slack guard_ms=$guard"
        echo "ready_s=${PICO_CMP_SUBPROF_READY_S:-60} start_ms=${PICO_CMP_SUBPROF_START_MS:-2000} start=on readiness (count_sub's ready line; under callgrind -a -)"
        echo "transport=$bench_transport batching=${PICO_CMP_BATCH:-0} keys=$SUBPROF_KEYS"
        echo "callgraph=${PICO_CMP_SUBPROF_CALLGRAPH:-dwarf} events=$SUBPROF_EVENTS"
        echo "separate_threads=$(subprofile_separate && echo 1 || echo 0) callback=${PICO_CMP_SUBPROF_CALLBACK:-on_sample*}"
        echo "sub_cpus=$sub_cpus pub_cpus=$pub_cpus wz_env=${wz_env:-none} wz_engine=$wz_engine"
        echo "layout=$layout_json"
    } >"$run/record.txt"
    echo "subscriber profile over $bench_transport, $size B, n=$base and n=$count over the seconds n=$count takes at $rate msg/s (callgrind $cg_rate, in a window with an idle run); subscriber on $sub_cpus, publisher on $pub_cpus; wz env: ${wz_env:-none}; wz engine: $wz_engine" \
        | tee -a "$run/report.txt"
    for tool in strace perfstat perfrecord callgrind; do
        if ! subprofile_has "$tool"; then
            echo "  $tool: NOT-MEASURED, the program it runs is not on PATH" | tee -a "$run/report.txt"
            status=2
            continue
        fi
        if ! why="$(subprofile_refusal "$tool" "$run/probe-$tool")"; then
            echo "  $tool: NOT-MEASURED, this host refused it: $why" | tee -a "$run/report.txt"
            status=2
            continue
        fi
        trial_rate="$rate"
        [ "$tool" = callgrind ] && trial_rate="$cg_rate"
        counts=("$base" "$count")
        [ "$tool" = perfrecord ] && counts=("$count")
        [ "$tool" = callgrind ] && counts=(0 "$base" "$count")
        # One span of puts for every count of a tool (paced_pub takes whole seconds).
        seconds=$(((count + trial_rate - 1) / trial_rate))
        for variant in P W; do
            for n in "${counts[@]}"; do
                if [ "$tool" = callgrind ]; then
                    subprofile_window_trial "$variant" "$n" "$seconds" "$size" "$slack" "$guard" "$run/$tool-$variant-$n"
                else
                    subprofile_trial "$tool" "$variant" "$n" "$seconds" "$size" "$slack" "$run/$tool-$variant-$n"
                fi
            done
            subprofile_arm "$tool" "$variant" "$base" "$count" "$guard" "$run" >"$run/arm.txt" || status=2
            tee -a "$run/report.txt" <"$run/arm.txt"
            rm -f "$run/arm.txt"
        done
    done
    if [ -s "$run/per-message.tsv" ]; then
        if subprofile_separate; then
            subprofile_summary "$run/per-message.tsv" receiving process | tee -a "$run/report.txt"
        else
            subprofile_summary "$run/per-message.tsv" | tee -a "$run/report.txt"
            if [ -s "$run/per-message-io.tsv" ]; then
                subprofile_io_summary "$run/per-message-io.tsv" | tee -a "$run/report.txt"
            fi
        fi
    fi
    echo "pico-compare: subprofile run $run (report.txt, record.txt, per-message.tsv, the tables and tool files of each run)"
    return "$status"
}

# ── subprofile-calls: the calls a received message costs, read off an earlier subprofile run ─────────────────
#
# subprofile-calls <run> [top]: callgrind_call_table of each arm of an earlier run of subprofile, <run> its directory
# (the one subprofile printed, or target/pico-compare/last/subprofile/<host>), [top] the functions listed (40): from
# the window dumps its callgrind leg left of its larger count and of its idle run, the messages its subscriber
# received in each window and the reads it made. So a run already made is read by call counts without running
# callgrind again. A run whose callgrind leg kept the threads apart (record.txt separate_threads=1) is refused.
subprofile_calls() {
    local run="${1:-}" top="${2:-40}" count variant idle hi cg_0 cg_hi recv_0 recv_hi reads_0 reads_hi status=0
    if [ -z "$run" ] || [ ! -f "$run/record.txt" ]; then
        echo "pico-compare: NOT-MEASURED, '$run' holds no subprofile run (no record.txt)"
        exit 2
    fi
    [[ "$top" =~ ^[0-9]+$ ]] || { echo "pico-compare: NOT-MEASURED, $top is not a whole number"; exit 2; }
    count="$(sed -n 's/^size=.* count=\([0-9][0-9]*\) .*/\1/p' "$run/record.txt" | head -n 1)"
    [ -n "$count" ] || { echo "pico-compare: NOT-MEASURED, $run/record.txt names no count"; exit 2; }
    if grep -q '^separate_threads=1' "$run/record.txt"; then
        echo "pico-compare: NOT-MEASURED, $run kept the threads apart; its calls are read by thread (op_stages.py received)"
        exit 2
    fi
    echo "calls a received message and a read of the link, of the run $run (n=$count past the idle run):"
    for variant in P W; do
        idle="$run/callgrind-$variant-0"
        hi="$run/callgrind-$variant-$count"
        if ! cg_0="$(callgrind_window "$idle")" || ! cg_hi="$(callgrind_window "$hi")"; then
            echo "  callgrind sub=$variant: NOT-MEASURED, no window dump of n=0 and n=$count (see $idle.sub and $hi.sub)"
            status=2
            continue
        fi
        recv_0="$(subprofile_number "$idle.sub" in_window)"
        recv_hi="$(subprofile_number "$hi.sub" in_window)"
        if [ -z "$recv_0" ] || [ -z "$recv_hi" ] || [ "$recv_hi" -le "$recv_0" ]; then
            echo "  callgrind sub=$variant: NOT-MEASURED, the larger run received no more in its window than the idle run"
            status=2
            continue
        fi
        reads_0="$(callgrind_entries "$cg_0" "$SUBPROF_READS")"
        reads_hi="$(callgrind_entries "$cg_hi" "$SUBPROF_READS")"
        echo "  callgrind sub=$variant: received $((recv_hi - recv_0)) and read $((reads_hi - reads_0)) times past the idle run"
        callgrind_call_table "$cg_0" "$cg_hi" $((recv_hi - recv_0)) $((reads_hi - reads_0)) "$top"
    done
    return "$status"
}

# ── subprofile-c: the instructions a received message costs, for the zenoh-c family ─────────────────────────
#
# subprofile-c [size] [count] [rate]: subprofile's legs and reading, run on the zenoh-c family: count_sub and
# paced_pub (scripts/host-bench, BENCH_ZENOHC) against the original, zenoh-c's default build from its pinned source,
# and against wz-capi-c for configs/zenoh-c_defconfig in the arm of the original's headers, both built by
# parity_build_c_pair as `parity c` builds its first two arms.
# So the zenoh-c preset's Ir per received message (docs/size/win-budget/std-heap.md 3.2) is read of the same two
# libraries whose text, heap peak and resident set `parity c` reads. PICO_CMP_STDLIB and PICO_CMP_ENGINE do not
# apply: the preset states its library. Its callgrind runs keep each thread apart (--separate-threads=yes) and the
# verdict is the receiving threads' instructions per received message, those that called count_sub's callback
# (subprofile_arm_threads); every thread's figure is printed beside it. Read the same tree three times to see it
# repeat. Left under target/pico-compare/subprofile-runs/host-<time>/ with its
# record naming the family.
# subprofile_c_build <dir>: the zenoh-c family's arms built afresh into <dir>, as `parity c` builds them.
subprofile_c_build() {
    local dir="$1"
    rm -rf "$dir"
    mkdir -p "$dir/bin" "$dir/lib-P" "$dir/lib-W"
    bash scripts/provision-kconfiglib.sh >"$dir/build-kconfiglib.log" 2>&1 \
        || parity_fail "kconfiglib did not install (see $dir/build-kconfiglib.log)"
    parity_build_c_pair "$dir"
}

subprofile_c() {
    local dir="$out/subprofile-c"
    bench_build_locked subprofile_c_build "$dir"
    subprofile_bin="$dir/bin"
    subprofile_family="c: P $PARITY_REFERENCE, W $PARITY_IMAGE"
    wz_engine="wz-capi-c for its preset"
    # Judged by the receiving threads: both arms run several threads a process (zenoh-c's runtime, wz-capi-c's
    # face threads), whose other work the whole process's figure charges to the receive.
    subprofile_by_thread=1
    subprofile "$@"
}

# ── opprofile: what one operation costs, in instructions ───────────────────────────────────────────────────
#
# opprofile [ops] [size]: scripts/host-bench/op_probe.c of each library does one operation [count] times spread
# over PICO_CMP_OPPROF_SECONDS (20) under valgrind's callgrind, and again [base] times over the same seconds, so the
# library's load, the session's open and close and what it does by the clock cancel (subprofile's two counts):
# what the larger run executed past the smaller one, over the operations it did past the smaller, is what one
# operation costs. The operations (op_probe.c states each): put (the publisher's), get (the querier's wait for the
# final notification included) with the queryable that answers it counted in the same runs, declare-sub,
# declare-pub and declare-qbl (each with its undeclare), declare-recv (a declaration the session is told, with its
# undeclaration; THE DECLARATIONS below), open (a session opened and closed) and none, the paced loop alone, whose
# cost every other paced operation carries and which the summary takes off the op role ("net"; declare-recv runs no
# loop, so its net is its line). The peer of every operation but get is count_sub of the same library, listening and
# not counted. [ops] is a comma list (all of them), [size] the payload of a put and of a reply (8). The counts:
# PICO_CMP_OPPROF_BASE and PICO_CMP_OPPROF_COUNT (2000 and 12000), PICO_CMP_OPPROF_GET_BASE and _GET_COUNT (400 and
# 1200; THE WAITS below), PICO_CMP_OPPROF_OPEN_BASE and _OPEN_COUNT (20 and 120), PICO_CMP_OPPROF_DECL_BASE and
# _DECL_COUNT (16 and 80). put-batched (op_probe.c), the put in the session's batch window of PICO_CMP_OPPROF_WINDOW
# (16) puts, is measured only where [ops] names it (OPPROF_NAMED_OPS), its counts whole windows. A span is the same
# for every operation but open, spread over PICO_CMP_OPPROF_OPEN_SECONDS (180, or PICO_CMP_OPPROF_SECONDS where that
# is given): zenoh-pico opens and closes a session in one second, so [count] of them end in no shorter span. Each
# run's span begins at one instant every counted
# process is given (-a -, scripts/host-bench/bench_window.h) once each has said it is ready, an event and not a

# time: the instant is written to their standard input then, so a slow start of a process under valgrind delays
# the run and cannot make it miss its instant (opprofile_trial). The peer is ready once its entity is declared,
# and the operation once its session knows the peer's entity, by the matching status of a querier or a publisher;
# PICO_CMP_OPPROF_READY_S (60) bounds each wait for a readiness, PICO_CMP_OPPROF_START_MS (2000) is how far past
# the operation's readiness its instant lies besides the guard. The peer listens on a port of bench_port, outside the
# host's ephemeral range, the get's relay on one the system gives it; an attempt whose process ended or was not
# ready is started again on another port, each attempt a line of the report with what each process said.
#
# THE QUERYABLE'S COUNT IS A WINDOW. Its session lasts as long as the run's readiness took, which no two runs
# share, and the same time would not be enough either: before the querier connects and after it leaves it has no
# peer, and zenoh-pico's executor then polls its timers in a loop
# whose instructions follow how fast the host turned it, tens of millions a run and a different number in each,
# which the subtraction would charge to the queries (bench_window.h says where). So the queryable counts only from
# PICO_CMP_OPPROF_GUARD_MS (1000) before the instant to as long past the end of the span, inside the time the
# querier, which stays connected twice that past the span, is connected; and it runs a third time with no query in
# the same window (the idle run, count 0), so that its line has a net figure as the op role has one: the larger run
# past the idle one over its queries, beside the difference of the two counts. Beside them the line counts the
# executor's turns and link reads in each window (opprofile_turns): while the querier is connected the read task
# waits in the socket, so a turn a query is the library's own and a turn count far past the reads is a poll
# that the window did not keep out. The op role counts its whole
# process, which is connected from its start to its end. Both arms are built as subprofile's are (the wz arm in the
# package form). Left under target/pico-compare/opprofile-runs/host-<time>/ (report.txt, record.txt,
# per-op.tsv, each run's files); exit 0 when every operation of both arms was measured, 2 when one was not.
#
# THE GET'S LINK IS A RELAY (scripts/host-bench/get_relay.c, opprofile_relay). Each library's queryable sends a
# get's Response and its ResponseFinal in two sends, and whether the querier's read task reads them in one turn or
# two is how the host scheduled the two processes: two runs of one tree read the querier's get at 1.08 and 1.20 of
# zenoh-pico, the difference all in the read task's wait and turn. So the querier connects to the relay, which
# connects to the queryable and holds what the queryable sends while a get is outstanding, until that get's
# ResponseFinal is among it, and writes it to the querier in one send: each get is one readable event, on both arms,
# by the protocol and not by the clock. The report gives the relay's counts of each run (a get run where it did not
# hold every answer to one write is NOT-MEASURED) and the querier's socket reads per get (1 through the relay), the
# turns the line was made of, apart from its instructions. The queryable's sends and its count are unchanged.
#
# THE READER AT REST. How often the op role's own read task turned was the host's too: an open's session was closed
# before that task's first turn or after it, and a burst of declarations was read in the pieces the peer's sends made
# of it. So over tcp both are bounded by events (op_probe.c): an open reads each answer of its handshake past one look
# and one wait, there early or not (THE ANSWERS OF A HANDSHAKE), and closes its session once the read task came to its
# first wait; declare-recv's peer is behind the relay, which holds the burst until it is whole and writes it in one
# send when op_probe asks, its read task at rest. What is counted of the two is a window (bench_window.h,
# opprofile_window): the opens, and from the ask to the read task's rest past the last declaration.
#
# THE DECLARATIONS. What a session does with a declaration it is told is a cost apart from the operations that
# make one, and it was mixed into the open: a peer that declared a subscriber told each opened session of it, and
# whether the session read that before it closed was how the host scheduled the two processes, so the open's line
# moved by thousands of instructions between runs of one tree. The two are measured apart, each with the other held
# out. The open's peer declares nothing (count_sub -N 0), so its line is the open alone. declare-recv's peer
# (count_sub -N 0 -D COUNT) declares COUNT subscribers at the run's instant, each undeclared at once (so no table
# holds more than one), and then one on KEY/done, which the operation's publisher on that key waits for: the session
# has then read the whole burst, on one link in order (op_probe.c); its line is one declaration and its
# undeclaration. Both record the declarations each run received, by the calls of the functions the arm reads one
# with (opprofile_declare_fns), and a run whose count is not the cell's is NOT-MEASURED: none in either run of the
# open, two for each declare-recv operation past the smaller run (op_stages.py declares). Left as declares.tsv and in
# report.txt.
#
# A GROUP'S RECORDS (PICO_CMP_TRANSPORT=multicast). A member of a group is sent records other than a Push by two
# operations, get and declare-recv, and each is counted where it is received.
#   * get: the queryable's line alone (opprofile_queryable_alone), one query taken, answered and ended, the members'
#     JOIN of the window cancelled by the two counts as every clocked work is. The querier runs under no valgrind.
#   * declare-recv: as over tcp, but the peer spreads its declarations over the run's seconds, so each is a datagram
#     a member has the time to read, and ends them with a put (count_sub.c); neither library sends a key expression's
#     declaration to a group at its default, so every Declare carries its key whole and the line holds that key read.
# A group promises no delivery: a declaration lost is a count that is not two for each operation, which THE
# DECLARATIONS refuses, and the queries a window took are the count its line is over.
#
# THE STAGES. An operation that has rows in scripts/host-bench/op_stages.tsv (the get) has its op role's line cut
# into stages beside it (opprofile_stages), from the same two callgrind files of each arm: every function's own
# instructions go to the stage its row names, a shared body's to the stages of its callers, so the stages of an arm
# add up to its line. Left as stages-<op>.tsv and in report.txt.
#
# THE THREADS. With PICO_CMP_SEPARATE_THREADS=1 the op role runs under callgrind's --separate-threads=yes, which
# leaves a file a thread, <stem>.callgrind-<T>, numbered by valgrind's slot for it: a thread started after another
# ended may take its slot, and the slot's file then holds both (the read task of each open of a run, one after
# another). The op role's line is then the sum of its threads' totals, the same figure as one file's, and beside
# it the line by thread (op_stages.py threads): each thread's instructions per operation, the larger run past the
# smaller, the calls per operation of the turn of the arm's read task in it (opprofile_thread_turn) and what the
# thread started in; then each thread's top functions, and the stages of each thread and of all of them as one
# where the operation has stages. Left as threads-<op>-<arm>.tsv and in report.txt.
#
# THE WAITS. A session's read task waits for its link at most Z_CONFIG_SOCKET_TIMEOUT (100 ms) at a time, so a run
# holds some 260 waits that found nothing, and how many is the life of the process and the host's scheduling. For a
# wz arm whose run is one file, scripts/lib/opcount_waits.py reads each cell's two files again with every wait taken
# out: what an operation executes outside them, the waits of an operation and what one wait executes, left as
# waits.tsv, which scripts/lib/opcount_ratchet.py judges, and the first by function as functions.tsv.
# It moves no line above. The turn the read task makes after
# a wait that found nothing stays in both figures, so the runs of a cell are paced to have as many of them: a get
# every 100 ms raced the wait's own end, and 200 gets in 20 s waited 274 times in one run and 300 in another of the
# same library. The smaller count of the get is 400 for that, a get every 50 ms, so that no wait of its span ends by
# its time.
#
# THE PARTS OF AN OPEN. An open's line holds the call, the close, and what the session's read task did beside them, so
# a close that costs more moved the figure of the open. Beside the line each arm's is cut in the three
# (opprofile_parts): the call and the close are what the program's thread executed inside the one function of
# op_probe.c each is, read from the same two callgrind files, and `beside` is the rest, the read task and the loop. The
# parts add up to the line. Left as parts.tsv and in report.txt.
#
# THE COUNT ON ANY MACHINE (opcount). callgrind counts the instructions a program executed and not the time they
# took: valgrind runs the program's threads one at a time and gives it a CPUID of its own, one of a few fixed tables
# chosen by flags of the host (valgrind_cpuid in record.txt), so a neighbour on the machine moves no count by being
# there. What a neighbour can move is the clock the runs are paced by. An operation that starts a slot or more late
# (late=) is a fact of the run and no fault of its count: the operations after it catch up, and the run still
# takes the seconds both runs take, so what the session does by the clock (its keep-alives, its lease) cancels as
# before; a late operation moves when that work falls between the operations, not how much of it there is, and it
# comes on either library alike, valgrind's slowdown being the same on both. What breaks the cancelling is a count
# that ends past those seconds (op_probe's overrun_us=): opprofile, on a machine held alone where that is rare,
# says so and keeps the figure; opcount runs that trial again, up to PICO_CMP_OPPROF_TRIES, and a run that ended
# past its time in every try is NOT-MEASURED. So its trials may run side by side (PICO_CMP_OPPROF_TRIALS, both sides of
# each on every CPU): a trial is some 25 seconds of which the program works for little, and those of an open 185. The
# windows, the relay and the declarations are judged as above, by events. What is left to the clock is the time
# before each run's instant, which a busy host lengthens and the session's clock work fills; its share of a cell is
# what the tolerance of scripts/host-bench/opcount_agree.py is for, which reads two runs of one tree, on two
# machines, against each other cell by cell. record.txt names the instrument a count depends on besides the tree:
# the C library, valgrind, the CPUID class, the compilers and each counted binary's SHA-256. opcount leaves the
# run's record.txt, per-op.tsv, waits.tsv, functions.tsv, parts.tsv and report.txt under target/pico-compare/opcount-last/<host>/,
# emptied at its start, which `bx --command pico-opcount` brings back beside the other machines' runs.
#
# THE PAIR OF COUNTS (opcount-pair). A count says what a change cost only beside one read with the same instrument, and
# the instrument moves: valgrind, the compilers, the C library, the probes, this script. So opcount-pair reads the
# library of an earlier commit (arm B, THE BASE ARM OF A PAIR OF COUNTS above) and this tree's (W) in one run with the
# instrument at hand, the two under the same programs, and the difference is the libraries'. zenoh-pico is not run.
# What a figure of B's is read by is arm W's: its functions are looked for by the names this tree gives them, and a
# commit that named one otherwise is NOT-MEASURED for the cell that counts it. record.txt names the arms (arms=), the
# commit (base=) and B's build (wz_base=); scripts/lib/opcount_ratchet.py judges the run.

OPPROF_OPS=put,get,declare-sub,declare-pub,declare-qbl,declare-recv,open,none

# The operations opprofile measures only where [ops] names them, so that the default run, which the perf
# matrix's rows are read from, keeps its operations: a put in the batch window (op_probe.c put-batched) and the put
# of an advanced publisher with its cache on (adv-put), which a wz arm has where PICO_CMP_WZ_TURN_ON=advanced is set.
OPPROF_NAMED_OPS=put-batched,adv-put

# The operations opprofile measures over the program's transport (THE PROGRAM'S TRANSPORT): what a program that
# steps its session pays for one it sends, the put alone and with the turn after it apart, and the loop both nets are
# taken from.
OPPROF_PROGRAM_OPS=put,put-step,step,none

# The operations over the program's transport measured only where [ops] names them: the put in the batch window, and
# a put and the two turns after it between two sessions of one process on one thread (scripts/host-bench/node_pair.h),
# each counted inside its own function alone (opprofile_collects), so that nothing of the second session is in it.
OPPROF_PROGRAM_NAMED_OPS=put-batched,pair-put,pair-steps

# The turns of a session with nothing to read (op_probe.c, THE STEP), over tcp where [ops] names them and the programs
# are built over zext.h (opcount_over_zext).
OPPROF_STEP_OPS=put-step,step

# The operations opprofile measures over multicast (PICO_CMP_TRANSPORT; A GROUP'S RECORDS): the put the multicast
# cells of the performance matrix carry, the records other than a Push a member is sent (a query, a declaration), and
# the paced loop the put's net is taken from; [ops] unset there means these.
OPPROF_GROUP_OPS=put,get,declare-recv,none

# opprofile_ops: the operations measured over the transport of the run.
opprofile_ops() {
    case "$bench_transport" in
        multicast) echo "$OPPROF_GROUP_OPS" ;;
        program) echo "$OPPROF_PROGRAM_OPS" ;;
        *) echo "$OPPROF_OPS" ;;
    esac
}

# opprofile_measured: every operation [ops] may name over the transport of the run: those, and over TCP the ones
# measured only where named.
opprofile_measured() {
    case "$bench_transport" in
        multicast) opprofile_ops ;;
        program) echo "$(opprofile_ops),$OPPROF_PROGRAM_NAMED_OPS" ;;
        *)
            if opcount_over_zext; then
                echo "$(opprofile_ops),$OPPROF_NAMED_OPS,$OPPROF_STEP_OPS"
            else
                echo "$(opprofile_ops),$OPPROF_NAMED_OPS"
            fi
            ;;
    esac
}

# opprofile_takes <op>: whether <op> is one of them.
opprofile_takes() {
    case ",$(opprofile_measured)," in
        *",$1,"*) return 0 ;;
    esac
    return 1
}

# opprofile_collects <op>: the function of op_probe.c inside which alone <op> is counted; nothing for one counted over
# its whole run.
opprofile_collects() {
    case "$1" in
        pair-put) echo "np_puts*" ;;
        pair-steps) echo "np_steps*" ;;
    esac
}

# opprofile_queryable_alone <op>: whether <op> is a get over a group, whose queryable alone is counted: the relay that
# makes a get's answer one readable event is a TCP one, and without it the querier's line is the host's scheduling
# (THE GET'S LINK IS A RELAY), so its querier runs under no callgrind and has no line.
opprofile_queryable_alone() {
    [ "$1" = get ] && [ "$bench_transport" = multicast ]
}

# opprofile_relayed <op>: whether get_relay lies between <op>'s two processes: over tcp, for the two whose line would
# otherwise hold how the host split what the peer sends (THE GET'S LINK IS A RELAY, THE READER AT REST).
opprofile_relayed() {
    [ "$bench_transport" = tcp ] && { [ "$1" = get ] || [ "$1" = declare-recv ]; }
}

# opprofile_get_link: what lies between a get's querier and its queryable, as record.txt says it.
opprofile_get_link() {
    if opprofile_queryable_alone get; then
        echo "none (a group; the queryable alone is counted)"
    else
        echo "get_relay (scripts/host-bench/get_relay.c: each get's answer one write to the querier; its port the system's)"
    fi
}

# opprofile_read_task: the read task of zenoh-pico's sessions on the transport the run is over.
opprofile_read_task() {
    if [ "$bench_transport" = multicast ]; then
        echo _zp_multicast_read_task_fn
    else
        echo _zp_unicast_read_task_fn
    fi
}

# opprofile_cpuid [cpuinfo]: the class of the CPUID valgrind gives the programs it runs on this host, which VEX
# chooses from the host's flags (avx2, avx, sse4_2 with cx16, sse3 with cx16, or none of them: the baseline), and
# the bits of the host it passes through with the avx2 class (f16c, rdrand, rdseed); read from /proc/cpuinfo.
opprofile_cpuid() {
    local flags class=baseline f extra=""
    flags=" $(sed -n '/^flags[[:space:]]*:/{s/^flags[[:space:]]*:[[:space:]]*//p;q}' "${1:-/proc/cpuinfo}") "
    case "$flags" in
        *" avx2 "*) class=avx2 ;;
        *" avx "*) class=avx ;;
        *" sse4_2 "*" cx16 "* | *" cx16 "*" sse4_2 "*) class=sse42 ;;
        *" pni "*" cx16 "* | *" cx16 "*" pni "*) class=sse3 ;;
    esac
    if [ "$class" = avx2 ]; then
        for f in f16c rdrand rdseed; do
            case "$flags" in *" $f "*) extra="$extra+$f" ;; esac
        done
    fi
    echo "$class$extra"
}

# opprofile_count_only: whether the run is opcount's (THE COUNT ON ANY MACHINE).
opprofile_count_only() {
    [ "$OPPROF_ANY_MACHINE" = 1 ]
}

# opprofile_separate: whether the op role's runs keep each thread apart (PICO_CMP_SEPARATE_THREADS=1).
opprofile_separate() {
    [ "${PICO_CMP_SEPARATE_THREADS:-0}" = 1 ]
}

# opprofile_files <stem>: the op role's callgrind files of one run into OPPROF_FILES: <stem>.callgrind, or each
# thread's <stem>.callgrind-<T> where the run kept the threads apart; none where it left no thread's file.
OPPROF_FILES=()
opprofile_files() {
    local glob
    if opprofile_separate; then
        glob="$(shopt -p nullglob)"
        shopt -s nullglob
        OPPROF_FILES=("$1".callgrind-[0-9]*)
        eval "$glob"
    else
        OPPROF_FILES=("$1.callgrind")
    fi
}

# opprofile_ir <stem>: the instructions the op role's run executed in all, its threads' totals summed where the
# run kept them apart; nothing where a file left no total or the run left no file.
opprofile_ir() {
    local file ir sum=0
    opprofile_files "$1"
    [ "${#OPPROF_FILES[@]}" -gt 0 ] || return 0
    for file in "${OPPROF_FILES[@]}"; do
        ir="$(subprofile_ir "$file")"
        [ -n "$ir" ] || return 0
        sum=$((sum + ir))
    done
    echo "$sum"
}

# opprofile_calls <stem> <function>: callgrind_calls over the op role's files of one run, summed.
opprofile_calls() {
    local file n sum=0
    opprofile_files "$1"
    [ "${#OPPROF_FILES[@]}" -gt 0 ] || return 0
    for file in "${OPPROF_FILES[@]}"; do
        n="$(callgrind_calls "$file" "$2")"
        [ -n "$n" ] || return 0
        sum=$((sum + n))
    done
    echo "$sum"
}

# opprofile_thread_turn <variant>: the shell pattern over callgrind's names of the function the arm's read task
# calls once a turn, which the line by thread counts in each thread: zenoh-pico's read task (opprofile_read_task),
# which its executor calls once a spin; a face's turn of wz's read (`face_turn`, out of line), which a read of the
# dial role's one face makes once. PICO_CMP_OPPROF_THREAD_TURN_<P|W> names another.
opprofile_thread_turn() {
    case "$1" in
        P) echo "${PICO_CMP_OPPROF_THREAD_TURN_P:-$(opprofile_read_task)}" ;;
        *) echo "${PICO_CMP_OPPROF_THREAD_TURN_W:-*engine::Session<*>::face_turn}" ;;
    esac
}

# opprofile_declare_fns <variant>: the counter of the declarations one arm's session received (THE DECLARATIONS),
# as op_stages.py declares takes it: --add and --less, each with the shell pattern over callgrind's names of a
# function whose calls are added or taken off. zenoh-pico's are the handlers its read hands a subscriber, queryable
# or token declaration and their undeclarations to, each in another file than its caller, so no inlining folds them
# away; wz's are the one bind of a peer's row and the one end of it, whatever kind it is of, which no Final reaches.
# Its sources keep both out of line, and op_stages.py --selftest holds them to it: what hands a Declare on to them is
# written into its caller, and a counter that named it counted nothing (2026-12-26).
# PICO_CMP_OPPROF_DECLARES_ADD_<P|W> and _LESS_<P|W> name others, each a list of patterns split by |.
opprofile_declare_fns() {
    local add less pattern list=()
    case "$1" in
        P) add="${PICO_CMP_OPPROF_DECLARES_ADD_P:-_z_interest_process_declares|_z_interest_process_undeclares}"
           less="${PICO_CMP_OPPROF_DECLARES_LESS_P:-}" ;;
        *) add="${PICO_CMP_OPPROF_DECLARES_ADD_W:-*::RemoteDeclPeer<*>>::bind|*::RemoteDeclTable<*>>::apply_undeclared*}"
           less="${PICO_CMP_OPPROF_DECLARES_LESS_W:-}" ;;
    esac
    IFS='|' read -r -a list <<<"$add"
    for pattern in ${list[@]+"${list[@]}"}; do
        [ -n "$pattern" ] && printf '%s\n%s\n' --add "$pattern"
    done
    list=()
    [ -z "$less" ] || IFS='|' read -r -a list <<<"$less"
    for pattern in ${list[@]+"${list[@]}"}; do
        [ -n "$pattern" ] && printf '%s\n%s\n' --less "$pattern"
    done
    return 0
}

# opprofile_declares <op> <variant> <base> <count> <run>: the declarations the op role's two runs of one arm
# received, judged against the ones the cell made (THE DECLARATIONS): none in either run of the open, whose peer
# declares nothing, and two for each declare-recv operation past the smaller run, a subscriber and its
# undeclaration. Appends to <run>/declares.tsv; returns 2 when they are not the cell's or the read was refused,
# and the cell is not measured.
opprofile_declares() {
    local op="$1" variant="$2" base="$3" count="$4" run="$5" rc=0 counter=() expect=(--per-op 0 --fixed 0)
    local thread=()
    [ "$op" = declare-recv ] && expect=(--per-op 2)
    opprofile_separate && thread=(--thread all)
    mapfile -t counter < <(opprofile_declare_fns "$variant")
    python3 -I "$root/scripts/host-bench/op_stages.py" declares --run "$run" --op "$op" --arm "$variant" \
        --base "$base" --count "$count" "${expect[@]}" ${counter[@]+"${counter[@]}"} ${thread[@]+"${thread[@]}"} \
        --tsv "$run/declares.tsv" 2>&1 || rc=$?
    case "$rc" in
        0) return 0 ;;
        1) echo "  op=$op arm=$variant: NOT-MEASURED, its runs did not receive the declarations the cell made" ;;
        *) echo "  op=$op arm=$variant: NOT-MEASURED, op_stages.py declares exit $rc (2: refused)" ;;
    esac
    return 2
}

# opprofile_counts <op>: the smaller and the larger count of <op>.
opprofile_counts() {
    case "$1" in
        get) echo "${PICO_CMP_OPPROF_GET_BASE:-400} ${PICO_CMP_OPPROF_GET_COUNT:-1200}" ;;
        open) echo "${PICO_CMP_OPPROF_OPEN_BASE:-20} ${PICO_CMP_OPPROF_OPEN_COUNT:-120}" ;;
        declare-recv) echo "${PICO_CMP_OPPROF_DECL_BASE:-16} ${PICO_CMP_OPPROF_DECL_COUNT:-80}" ;;
        *) echo "${PICO_CMP_OPPROF_BASE:-2000} ${PICO_CMP_OPPROF_COUNT:-12000}" ;;
    esac
}

# opprofile_seconds <op>: the seconds a run of <op> spreads its operations over.
opprofile_seconds() {
    case "$1" in
        open) echo "${PICO_CMP_OPPROF_OPEN_SECONDS:-${PICO_CMP_OPPROF_SECONDS:-180}}" ;;
        *) echo "${PICO_CMP_OPPROF_SECONDS:-20}" ;;
    esac
}

# opprofile_trial <op> <variant> <count> <size> <seconds> <guard> <stem>: one run of op_probe doing <op> <count>
# times under callgrind, and of its peer: the queryable of the same library, under callgrind too and counting the
# window around the span, for get; count_sub, not counted, for the others. The run starts on readiness
# (bench_launch_ready), not by a time set in advance that a slow host can outrun:
#   * the peer listens on a port of bench_port and says it is ready once its entity is declared (the queryable,
#     or count_sub's subscriber; for open and declare-recv it declares none, and for declare-recv its key
#     expression, THE DECLARATIONS above); for get over tcp the relay then listens on a port the system gives it
#     (opprofile_relay);
#   * op_probe, connected to the relay for get over tcp, to the peer otherwise, says it is ready once its session
#     knows the peer's entity: a get's querier, a put's publisher or, for the others but open and declare-recv, a
#     publisher declared for the purpose finds it by its matching status (op_probe.c); declare-recv once its
#     publisher on KEY/done waits with nothing matched; on a group a get and declare-recv find the peer by its JOIN
#     heard instead, and the peer says it heard op_probe's session (bench_heard);
#   * then the start instant is taken <guard> ms plus PICO_CMP_OPPROF_START_MS (2000) from then and written to
#     both processes' standard input (bench_gate), so that the peer's window, which opens <guard> ms before the
#     instant, opens after every process was ready.
# The peer keeps its session until a second line on its standard input, written once op_probe has ended, and the
# operation's session stays open 2 x <guard> ms past the span, past the window. A process that ends, or does not
# say it is ready in PICO_CMP_OPPROF_READY_S (60) seconds (op_probe 30 more, for its open and its wait for the
# peer), ends the attempt with what each process said, each attempt a line of the report, and the trial starts
# again on another port, up to PICO_CMP_OPPROF_TRIES (3) times; after the last it adds to <stem>.op why it did not
# run, and returns 3. Leaves <stem>.op, <stem>.callgrind (of open and declare-recv the window, opprofile_window; none of
# a get over a group, opprofile_queryable_alone), <stem>.peer, for get and declare-recv over tcp <stem>.relay and, for
# get, the queryable's <stem>.peer.callgrind.<part> (the window) and
# <stem>.peer.callgrind (what followed it).
opprofile_trial() {
    local op="$1" variant="$2" count="$3" size="$4" seconds="$5" guard="$6" stem="$7"
    local ready="${PICO_CMP_OPPROF_READY_S:-60}" start_ms="${PICO_CMP_OPPROF_START_MS:-2000}"
    local tries="${PICO_CMP_OPPROF_TRIES:-3}" try port peer probe start life why said peer_gate probe_gate overrun collects
    local send_end=() counted=() peer_args=() op_args=() relay_args=() relay_op=()
    if ! opprofile_queryable_alone "$op"; then
        counted=(valgrind --tool=callgrind "--callgrind-out-file=$stem.callgrind")
        opprofile_separate && counted+=(--separate-threads=yes)
        opprofile_windowed "$op" \
            && counted+=("--zero-before=bench_window_open*" "--dump-before=bench_window_close*")
        collects="$(opprofile_collects "$op")"
        [ -z "$collects" ] || counted+=("--toggle-collect=$collects")
    fi
    case "$op" in
        open) peer_args=(-N 0) ;;
        # Of the pair's ops the peer is in op_probe itself, and count_sub holds the gate alone.
        pair-put | pair-steps) peer_args=(-N 0) ;;
        declare-recv) peer_args=(-N 0 -D "$count") ;;
        put-batched) op_args=(-b "${PICO_CMP_OPPROF_WINDOW:-16}") ;;
    esac
    # What a process of the run may live at most, the readiness bounds included: a bound for timeout(1) only.
    life=$((2 * ready + seconds + (start_ms + 3 * guard) / 1000 + 150))
    for try in $(seq 1 "$tries"); do
        port="$(bench_port)"
        bench_ends "$port"
        rm -f "$stem".peer.callgrind* "$stem.relay" "$stem.op" "$stem.callgrind" "$stem".callgrind[-.][0-9]*
        why=""
        probe=""
        probe_gate=""
        OPPROF_RELAY_PID=""
        if [ "$op" = get ]; then
            compose "$variant" "$sub_cpus" timeout "$life" valgrind --tool=callgrind \
                "--callgrind-out-file=$stem.peer.callgrind" "--zero-before=bench_window_open*" \
                "--dump-before=bench_window_close*" "$out/bin/op_probe_$variant" -o queryable -m peer \
                "${LISTEN_END[@]}" -s "$size" -a - -t "$seconds" -g "$guard"
            bench_launch_ready "the queryable on ${LISTEN_END[1]}" "$stem.peer" "$ready" || why="$BENCH_WHY"
        else
            # count_sub is not counted; its window around the span is two stores.
            compose "$variant" "$sub_cpus" timeout "$life" "$out/bin/count_sub_$variant" -m peer "${LISTEN_END[@]}" \
                ${peer_args[@]+"${peer_args[@]}"} -a - -t "$seconds" -g "$guard"
            bench_launch_ready "the peer on ${LISTEN_END[1]}" "$stem.peer" "$ready" || why="$BENCH_WHY"
        fi
        peer="$BENCH_PID"
        peer_gate="$BENCH_GATE_FD"
        send_end=("${SEND_END[@]}")
        relay_op=()
        if [ -z "$why" ] && opprofile_relayed "$op"; then
            relay_args=()
            [ "$op" = get ] || relay_args=(-u /done)
            if opprofile_relay "$port" "$life" "$stem" ${relay_args[@]+"${relay_args[@]}"}; then
                send_end=(-e "tcp/127.0.0.1:$OPPROF_RELAY_PORT")
                [ "$op" = get ] || relay_op=(-u "$OPPROF_RELAY_PORT")
            else
                why="the relay did not listen"
            fi
        fi
        if [ -z "$why" ]; then
            compose "$variant" "$pub_cpus" timeout "$life" ${counted[@]+"${counted[@]}"} \
                "$out/bin/op_probe_$variant" -o "$op" -m peer "${send_end[@]}" -n "$count" -t "$seconds" -a - \
                -r "$ready" -g $((2 * guard)) -s "$size" \
                ${op_args[@]+"${op_args[@]}"} ${relay_op[@]+"${relay_op[@]}"}
            bench_launch_ready op_probe "$stem.op" $((ready + 30)) || why="$BENCH_WHY"
            probe="$BENCH_PID"
            probe_gate="$BENCH_GATE_FD"
        fi
        [ -n "$why" ] || bench_heard "the peer on ${LISTEN_END[1]}" "$peer" "$stem.peer" "$ready" || why="$BENCH_WHY"
        if [ -z "$why" ]; then
            start=$(($(monotonic_ns) + (guard + start_ms) * 1000000))
            printf '%s\n' "$start" >&"$peer_gate"
            printf '%s\n' "$start" >&"$probe_gate"
            wait "$probe" 2>/dev/null
            # The querier has ended: the relay ends with its link, on the side that closes first after the
            # querier's Close (ended=querier-closed or queryable-closed).
            [ -z "$OPPROF_RELAY_PID" ] || bench_settled "$OPPROF_RELAY_PID" 50
            # The peer's window has closed; its second line lets it leave.
            printf 'end\n' >&"$peer_gate"
            wait "$peer" 2>/dev/null
            # A relay still up is stopped.
            bench_stop "$OPPROF_RELAY_PID"
            bench_gate_close "$peer_gate" "$stem.peer.gate"
            bench_gate_close "$probe_gate" "$stem.op.gate"
            overrun="$(subprofile_number "$stem.op" overrun_us)"
            if opprofile_count_only && [ "${overrun:-0}" != 0 ] && [ "$try" -lt "$tries" ]; then
                echo "  op=$op arm=$variant n=$count: the count ended $overrun us past its time (try $try of $tries), run again" \
                    | tee -a "${stem%/*}/report.txt"
                continue
            fi
            opprofile_windowed "$op" && opprofile_window "$stem"
            return 0
        fi
        bench_stop "$probe" "$OPPROF_RELAY_PID" "$peer"
        bench_gate_close "$peer_gate" "$stem.peer.gate"
        bench_gate_close "$probe_gate" "$stem.op.gate"
        said="op_probe said: $(bench_said "$stem.op"); its peer said: $(bench_said "$stem.peer")"
        [ -z "$OPPROF_RELAY_PID" ] || said="$said; the relay said: $(bench_said "$stem.relay")"
        echo "  op=$op arm=$variant n=$count: $why (try $try of $tries); $said" | tee -a "${stem%/*}/report.txt"
    done
    echo "pico-compare: op_probe not run, $why in $tries tries (see ${stem##*/}.peer and the report)" >>"$stem.op"
    return 3
}

# opprofile_windowed <op>: whether what is counted of <op>'s op role is a window (THE READER AT REST).
opprofile_windowed() {
    [ "$1" = open ] || { [ "$1" = declare-recv ] && opprofile_relayed "$1"; }
}

# opprofile_window <stem>: the op role's window put where its readers look for the run: <stem>.callgrind.<part>, or the
# threads' <stem>.callgrind.<part>-<T>, in place of <stem>.callgrind or <stem>.callgrind-<T>, which hold what the process
# did after it. A run that left no window, or two, has no file of it, so it is not measured.
opprofile_window() {
    local stem="$1" glob part named number files=()
    glob="$(shopt -p nullglob)"
    shopt -s nullglob
    files=("$stem".callgrind.[0-9]*)
    eval "$glob"
    rm -f "$stem.callgrind" "$stem".callgrind-[0-9]*
    for part in ${files[@]+"${files[@]}"}; do
        named="${part#"$stem".callgrind.}"
        [ "${named%%-*}" = "${number:=${named%%-*}}" ] || { rm -f "$stem".callgrind*; return 0; }
        mv -f "$part" "$stem.callgrind${named#"$number"}"
    done
}

# opprofile_trials <jobs> <size> <guard> <run> <trial>...: each trial, "<op> <variant> <count>", in the order given, <jobs>
# of them at once at most. One that did not run says so in its own files, which opprofile_arm reads.
opprofile_trials() {
    local jobs="$1" size="$2" guard="$3" run="$4" trial op variant n running=0 words=()
    shift 4
    for trial in "$@"; do
        read -r op variant n <<<"$trial"
        words=("$op" "$variant" "$n" "$size" "$(opprofile_seconds "$op")" "$guard" "$run/$op-$variant-$n")
        if [ "$jobs" = 1 ]; then
            opprofile_trial "${words[@]}"
            continue
        fi
        if [ "$running" -ge "$jobs" ]; then
            wait -n
            running=$((running - 1))
        fi
        opprofile_trial "${words[@]}" &
        running=$((running + 1))
    done
    wait
}

# opprofile_relay <queryable port> <life seconds> <stem> [<get_relay's own options>]: get_relay between the querier and the queryable on
# <queryable port>, listening on a port the system gives it, its output in <stem>.relay; its pid and port in
# OPPROF_RELAY_PID and OPPROF_RELAY_PORT, the port read off its "get_relay listening port=" line once that line is
# whole, so that no port is chosen before it is held and none can be another run's. The relay holds what the
# queryable sends while a get is outstanding and writes it to the querier in one send once the get's
# ResponseFinal is among it (scripts/host-bench/get_relay.c), so each get reaches the querier as one readable
# event on both arms, however the two processes were scheduled. Fails when the relay ended, or did not say it
# listens within PICO_CMP_OPPROF_RELAY_TRIES (50) looks a tenth of a second apart: a wait for the relay to start,
# which no count includes.
OPPROF_RELAY_PID=""
OPPROF_RELAY_PORT=""
opprofile_relay() {
    local port="$1" life="$2" stem="$3"
    shift 3
    taskset -c "$sub_cpus" timeout "$life" "$out/bin/get_relay" -l 0 -c "$port" "$@" >"$stem.relay" 2>&1 &
    OPPROF_RELAY_PID=$!
    OPPROF_RELAY_PORT=""
    for _ in $(seq 1 "${PICO_CMP_OPPROF_RELAY_TRIES:-50}"); do
        # A line is whole once the file ends in its newline, which $(...) strips.
        if [ -s "$stem.relay" ] && [ -z "$(tail -c 1 "$stem.relay")" ]; then
            OPPROF_RELAY_PORT="$(sed -n 's/^get_relay listening port=\([0-9][0-9]*\)$/\1/p' "$stem.relay" | head -n 1)"
            [ -n "$OPPROF_RELAY_PORT" ] && return 0
        fi
        peer_alive "$OPPROF_RELAY_PID" || break
        sleep 0.1
    done
    return 1
}
# opprofile_tables <ops> <lo stem> <hi stem> <lo file> <hi file>: callgrind_annotate of two counted files, left
# beside their stems, and the top $OPPROF_TOP functions by Ir per operation, self, of the upper past the lower; with
# PICO_CMP_OPPROF_INCLUSIVE=N, the top N by Ir per operation inclusive after them.
opprofile_tables() {
    local ops="$1" lo="$2" hi="$3" lo_file="$4" hi_file="$5" listing inclusive="${PICO_CMP_OPPROF_INCLUSIVE:-0}"
    for listing in no yes; do
        callgrind_annotate --threshold=100 --inclusive="$listing" "$lo_file" >"$lo.inclusive-$listing.txt" 2>&1
        callgrind_annotate --threshold=100 --inclusive="$listing" "$hi_file" >"$hi.inclusive-$listing.txt" 2>&1
    done
    subprofile_table annotate "$lo.inclusive-no.txt" "$hi.inclusive-no.txt" "$ops" "$OPPROF_TOP"
    case "$inclusive" in
        '' | 0 | *[!0-9]*) return 0 ;;
    esac
    echo "    top $inclusive functions by Ir per operation, inclusive=yes:"
    subprofile_table annotate "$lo.inclusive-yes.txt" "$hi.inclusive-yes.txt" "$ops" "$inclusive"
}

# opprofile_role <op> <variant> <lo stem> <hi stem> <ops> <base> <count> <run>: the line of the operation's process
# of one arm (op_probe doing <op>), its per-operation instructions appended to <run>/per-op.tsv, and its top
# functions, by thread where the runs kept the threads apart (opprofile_threads); returns 2 when it was not
# measured.
opprofile_role() {
    local op="$1" variant="$2" lo="$3" hi="$4" ops="$5" base="$6" count="$7" run="$8"
    local ir_lo ir_hi per
    ir_lo="$(opprofile_ir "$lo")"
    ir_hi="$(opprofile_ir "$hi")"
    if [ -z "$ir_lo" ] || [ -z "$ir_hi" ]; then
        echo "  op=$op arm=$variant role=op: NOT-MEASURED, callgrind left no total (see $lo and $hi)"
        return 2
    fi
    per="$(awk -v a="$ir_lo" -v b="$ir_hi" -v m="$ops" 'BEGIN { printf "%.1f", (b - a) / m }')"
    echo "  op=$op arm=$variant role=op: Ir n=$base $ir_lo, n=$count $ir_hi; per operation $per (over $ops)"
    printf '%s\t%s\t%s\t%s\t%s\n' "$op" "$variant" op "$per" - >>"$run/per-op.tsv"
    if opprofile_separate; then
        opprofile_threads "$op" "$variant" "$lo" "$hi" "$ops" "$base" "$count" "$run"
        return 0
    fi
    opprofile_waits "$op" "$variant" op "$ops" "$lo.callgrind" "$hi.callgrind" "$run"
    [ "$op" != open ] || opprofile_parts "$op" "$variant" "$ops" "$lo.callgrind" "$hi.callgrind" "$run"
    echo "  op=$op arm=$variant role=op: top $OPPROF_TOP functions by Ir per operation, self (inclusive=no):"
    opprofile_tables "$ops" "$lo" "$hi" "$lo.callgrind" "$hi.callgrind"
    opprofile_lines "$op" "$variant" "$ops" "$lo.callgrind" "$hi.callgrind"
    return 0
}

# opprofile_lines <op> <variant> <ops> <lo file> <hi file>: the source lines an operation of a wz arm executes most of
# (PICO_CMP_OPPROF_LINES=N), nothing where none are asked for. A reading aid beside the line: a read the reader refuses
# is said and changes no exit status.
opprofile_lines() {
    local op="$1" variant="$2" ops="$3" lo="$4" hi="$5" most="${PICO_CMP_OPPROF_LINES:-0}"
    [ "$variant" != P ] || return 0
    case "$most" in
        '' | 0 | *[!0-9]*) return 0 ;;
    esac
    python3 -I "$root/scripts/lib/opcount_waits.py" --lo "$lo" --hi "$hi" --ops "$ops" --op "$op" --arm "$variant" \
        --lines "$most" 2>&1 || echo "  op=$op arm=$variant role=op: its lines were not read"
}

# opprofile_waits <op> <variant> <role> <ops> <lo file> <hi file> <run>: the cell of a wz arm with its waits taken out
# (THE WAITS above), appended to <run>/waits.tsv, and by function to <run>/functions.tsv;
# nothing for zenoh-pico's, whose executor waits in functions of its
# own. A read the reader refuses is said and changes no exit status: the line stands, and the ratchet, which judges
# this figure, has none of the cell to judge.
opprofile_waits() {
    local op="$1" variant="$2" role="$3" ops="$4" lo="$5" hi="$6" run="$7"
    [ "$variant" != P ] || return 0
    python3 -I "$root/scripts/lib/opcount_waits.py" --lo "$lo" --hi "$hi" --ops "$ops" --op "$op" --arm "$variant" \
        --role "$role" --tsv "$run/waits.tsv" --functions "$run/functions.tsv" 2>&1 \
        || echo "  op=$op arm=$variant role=$role: its waits were not read, so it has no row in waits.tsv"
}

# opprofile_parts <op> <variant> <ops> <lo file> <hi file> <run>: the op role's line of one arm, any of them, by part
# (THE PARTS OF AN OPEN above), appended to <run>/parts.tsv. A reading aid beside the line, which is the parts' sum: a
# read the reader refuses is said and changes no exit status.
opprofile_parts() {
    local op="$1" variant="$2" ops="$3" lo="$4" hi="$5" run="$6"
    python3 -I "$root/scripts/lib/opcount_waits.py" --lo "$lo" --hi "$hi" --ops "$ops" --op "$op" --arm "$variant" \
        --parts "$run/parts.tsv" 2>&1 \
        || echo "  op=$op arm=$variant role=op: its parts were not read, so it has no row in parts.tsv"
}

# opprofile_threads <op> <variant> <lo stem> <hi stem> <ops> <base> <count> <run>: the op role's line of one arm by
# thread (THE THREADS above), from the files of its two runs under --separate-threads=yes, into report.txt and
# <run>/threads-<op>-<variant>.tsv; then the top functions of each thread both runs had. A reading aid beside the
# line, which is the threads' sum: a read op_stages.py refuses is reported and changes no exit status.
opprofile_threads() {
    local op="$1" variant="$2" lo="$3" hi="$4" ops="$5" base="$6" count="$7" run="$8" file thread rc=0
    python3 -I "$root/scripts/host-bench/op_stages.py" threads --run "$run" --op "$op" --arm "$variant" \
        --base "$base" --count "$count" --turn "$(opprofile_thread_turn "$variant")" \
        --tsv "$run/threads-$op-$variant.tsv" 2>&1 || rc=$?
    [ "$rc" = 0 ] || echo "  op=$op arm=$variant role=op: op_stages.py threads exit $rc (2: refused)"
    opprofile_files "$hi"
    for file in "${OPPROF_FILES[@]}"; do
        thread="${file##*.callgrind-}"
        [ -e "$lo.callgrind-$thread" ] || continue
        echo "  op=$op arm=$variant role=op thread=$thread: top $OPPROF_TOP functions by Ir per operation, self (inclusive=no):"
        opprofile_tables "$ops" "$lo.thread-$thread" "$hi.thread-$thread" "$lo.callgrind-$thread" "$hi.callgrind-$thread"
    done
}

# opprofile_executor_fn <turn|read> <variant>: the function each turn of the arm's executor calls once, and the task
# a turn runs when its link has bytes: zenoh-pico's background executor calls _z_executor_spin once a turn and its
# read task (opprofile_read_task) from it; wz's cooperative executor makes one pass over its task table a turn, and
# no read function is named for it unless PICO_CMP_OPPROF_READ_W names one. PICO_CMP_OPPROF_TURN_<P|W> and
# PICO_CMP_OPPROF_READ_P name others.
opprofile_executor_fn() {
    case "$1-$2" in
        turn-P) echo "${PICO_CMP_OPPROF_TURN_P:-_z_executor_spin}" ;;
        read-P) echo "${PICO_CMP_OPPROF_READ_P:-$(opprofile_read_task)}" ;;
        turn-*) echo "${PICO_CMP_OPPROF_TURN_W:-<wz_runtime_coop::executor::ExecutorState>::run_among}" ;;
        *) echo "${PICO_CMP_OPPROF_READ_W:-}" ;;
    esac
}

# opprofile_turns <variant> <idle file> <lo file> <hi file> <in idle> <in hi> <base> <count>: the lines of the
# queryable's executor turns and link reads in each window, and each per query, the larger run past the idle run
# over the queries it answered past it. A turn per read is a turn of work; turns well past the reads are an
# executor that polled the clock in the window (bench_window.h), which counts as the host turned it.
opprofile_turns() {
    local variant="$1" cg_0="$2" cg_lo="$3" cg_hi="$4" in_0="$5" in_hi="$6" base="$7" count="$8"
    local what fn n_0 n_lo n_hi
    for what in turn read; do
        fn="$(opprofile_executor_fn "$what" "$variant")"
        [ -n "$fn" ] || continue
        n_0="$(callgrind_calls "$cg_0" "$fn")"
        n_lo="$(callgrind_calls "$cg_lo" "$fn")"
        n_hi="$(callgrind_calls "$cg_hi" "$fn")"
        if [ -z "$n_0" ] || [ -z "$n_lo" ] || [ -z "$n_hi" ] || [ "$n_hi" = 0 ]; then
            echo "  op=get arm=$variant role=peer: no call of $fn in the window (PICO_CMP_OPPROF_${what^^}_$variant names the $what function)"
            continue
        fi
        echo "  op=get arm=$variant role=peer: $what calls ($fn) in the window n=0 $n_0, n=$base $n_lo, n=$count $n_hi; per query $(awk -v a="$n_0" -v b="$n_hi" -v m="$((in_hi - in_0))" 'BEGIN { printf "%.2f", (b - a) / m }') (n=$count past the idle run)"
    done
}

# opprofile_peer <variant> <idle stem> <lo stem> <hi stem> <base> <count> <guard> <run>: the queryable's line of one
# arm, from the windows of its three runs: per query the larger run past the smaller over the queries it answered
# past them, and net the larger past the idle run over its own; both appended to <run>/per-op.tsv, with the top
# functions of each; returns 2 when it was not measured.
opprofile_peer() {
    local variant="$1" idle="$2" lo="$3" hi="$4" base="$5" count="$6" guard="$7" run="$8"
    local stem cg_0 cg_lo cg_hi ir_0 ir_lo ir_hi in_0 in_lo in_hi per net listing
    for stem in "$idle" "$lo" "$hi"; do
        window_lead_ok "$stem.op" "$guard" "op=get arm=$variant role=peer" || return 2
        if [ "$(subprofile_number "$stem.peer" in_window)" != "$(subprofile_number "$stem.peer" answered)" ]; then
            echo "  op=get arm=$variant role=peer: ${stem##*/} answered a query outside its window; the costs below are over the queries inside it"
        fi
    done
    if ! cg_0="$(callgrind_window "$idle.peer")" || ! cg_lo="$(callgrind_window "$lo.peer")" \
        || ! cg_hi="$(callgrind_window "$hi.peer")"; then
        echo "  op=get arm=$variant role=peer: NOT-MEASURED, a queryable left no window dump (see $idle.peer, $lo.peer and $hi.peer)"
        return 2
    fi
    ir_0="$(subprofile_ir "$cg_0")"
    ir_lo="$(subprofile_ir "$cg_lo")"
    ir_hi="$(subprofile_ir "$cg_hi")"
    in_0="$(subprofile_number "$idle.peer" in_window)"
    in_lo="$(subprofile_number "$lo.peer" in_window)"
    in_hi="$(subprofile_number "$hi.peer" in_window)"
    if [ -z "$ir_0" ] || [ -z "$ir_lo" ] || [ -z "$ir_hi" ] || [ -z "$in_0" ] || [ -z "$in_lo" ] || [ -z "$in_hi" ] \
        || [ "$in_hi" -le "$in_lo" ] || [ "$in_lo" -le "$in_0" ]; then
        echo "  op=get arm=$variant role=peer: NOT-MEASURED, a window left no total, or the queryable did not answer more in each larger run (in the window: n=0 ${in_0:-?}, n=$base ${in_lo:-?}, n=$count ${in_hi:-?})"
        return 2
    fi
    per="$(awk -v a="$ir_lo" -v b="$ir_hi" -v m="$((in_hi - in_lo))" 'BEGIN { printf "%.1f", (b - a) / m }')"
    net="$(awk -v a="$ir_0" -v b="$ir_hi" -v m="$((in_hi - in_0))" 'BEGIN { printf "%.1f", (b - a) / m }')"
    echo "  op=get arm=$variant role=peer: Ir in the window n=0 $ir_0, n=$base $ir_lo, n=$count $ir_hi; per query $per (over $((in_hi - in_lo))); net $net (n=$count past the idle run, over $((in_hi - in_0)))"
    printf '%s\t%s\t%s\t%s\t%s\n' get "$variant" peer "$per" "$net" >>"$run/per-op.tsv"
    opprofile_waits get "$variant" peer "$((in_hi - in_lo))" "$cg_lo" "$cg_hi" "$run"
    opprofile_turns "$variant" "$cg_0" "$cg_lo" "$cg_hi" "$in_0" "$in_hi" "$base" "$count"
    echo "  op=get arm=$variant role=peer: top $OPPROF_TOP functions by Ir per query, self (inclusive=no):"
    opprofile_tables "$((in_hi - in_lo))" "$lo.peer" "$hi.peer" "$cg_lo" "$cg_hi"
    for listing in no yes; do
        callgrind_annotate --threshold=100 --inclusive="$listing" "$cg_0" >"$idle.peer.inclusive-$listing.txt" 2>&1
    done
    echo "  op=get arm=$variant role=peer: top $OPPROF_TOP functions by Ir per query net of the idle run, self (inclusive=no):"
    subprofile_table annotate "$idle.peer.inclusive-no.txt" "$hi.peer.inclusive-no.txt" "$((in_hi - in_0))" "$OPPROF_TOP"
    return 0
}

# opprofile_relay_ok <op> <variant> <stem> <n> <done>: the relay's line of one run, and whether it held every answer to
# one write, a get's or, of declare-recv, the one burst: a Request seen for each get done, as many released runs as Requests, none written early
# because it outgrew the relay's room and no Request left untracked. A run where that does not hold read a get's
# answer as the host scheduled it, and is not measured.
opprofile_relay_ok() {
    local op="$1" variant="$2" stem="$3" n="$4" done="$5" requests releases overflows untracked
    requests="$(subprofile_number "$stem.relay" requests)"
    releases="$(subprofile_number "$stem.relay" releases)"
    overflows="$(subprofile_number "$stem.relay" overflows)"
    untracked="$(subprofile_number "$stem.relay" untracked)"
    echo "  op=$op arm=$variant n=$n: $(grep '^get_relay requests=' "$stem.relay" 2>/dev/null | tail -n 1)"
    if [ -z "$requests" ] || [ "$requests" -lt "$done" ] || [ "$releases" != "$requests" ] \
        || [ "${overflows:-1}" != 0 ] || [ "${untracked:-1}" != 0 ]; then
        echo "  op=$op arm=$variant: NOT-MEASURED, the relay of n=$n released ${releases:-?} answers in one write for ${requests:-?} asked of it and $done made (see ${stem##*/}.relay)"
        return 1
    fi
    return 0
}

# opprofile_reads <variant> <lo stem> <hi stem> <base> <count> <ops>: the querier's socket reads (recv) in each run,
# and per get, the larger run past the smaller over the gets it did past it. Through the relay a get's answer is one
# readable event, so the figure is 1 on both arms; it is the count of the read task's turns a get costs, reported
# apart from the instructions so that a line is read against the turns it was made of.
opprofile_reads() {
    local variant="$1" lo="$2" hi="$3" base="$4" count="$5" ops="$6" n_lo n_hi
    n_lo="$(opprofile_calls "$lo" recv)"
    n_hi="$(opprofile_calls "$hi" recv)"
    { [ -n "$n_lo" ] && [ -n "$n_hi" ]; } || return 0
    echo "  op=get arm=$variant role=op: socket reads (recv) n=$base $n_lo, n=$count $n_hi; per get $(awk -v a="$n_lo" -v b="$n_hi" -v m="$ops" 'BEGIN { printf "%.3f", (b - a) / m }')"
}

# opprofile_arm <op> <variant> <base> <count> <guard> <run>: the lines of one operation of one arm; returns 2 when
# it was not measured.
opprofile_arm() {
    local op="$1" variant="$2" base="$3" count="$4" guard="$5" run="$6"
    local lo="$run/$op-$variant-$base" hi="$run/$op-$variant-$count"
    local done_lo done_hi late_lo late_hi over_lo over_hi status=0
    done_lo="$(subprofile_number "$lo.op" "done")"
    done_hi="$(subprofile_number "$hi.op" "done")"
    echo "  op=$op arm=$variant: n=$base: $(bench_said "$lo.op"); n=$count: $(bench_said "$hi.op")"
    if [ -z "$done_lo" ] || [ -z "$done_hi" ] || [ "$done_hi" -le "$done_lo" ]; then
        echo "  op=$op arm=$variant: NOT-MEASURED, the larger run did not do more operations than the smaller one"
        echo "    op_probe said: $(bench_said "$hi.op")"
        echo "    its peer said: $(bench_said "$hi.peer")"
        return 2
    fi
    late_lo="$(subprofile_number "$lo.op" late)"
    late_hi="$(subprofile_number "$hi.op" late)"
    over_lo="$(subprofile_number "$lo.op" overrun_us)"
    over_hi="$(subprofile_number "$hi.op" overrun_us)"
    # A count that ended past the seconds both runs were to take stretched its run, and what the session does by
    # the clock no longer cancels: the figure stands, the line says it carries that; opcount's runs were tried
    # again until none ended past its time, and a pair still past it is not its count (THE COUNT ON ANY MACHINE).
    # A late operation is said beside the figure and judges nothing: the run caught up within its time.
    if [ "${over_lo:-0}" != 0 ] || [ "${over_hi:-0}" != 0 ]; then
        if opprofile_count_only; then
            echo "  op=$op arm=$variant: NOT-MEASURED, the count ended past its time in every try (n=$base ${over_lo:-?} us, n=$count ${over_hi:-?} us)"
            return 2
        fi
        echo "  op=$op arm=$variant: the count ended past its time (n=$base ${over_lo:-?} us, n=$count ${over_hi:-?} us); the runs' times differ by that"
    elif [ "${late_lo:-0}" != 0 ] || [ "${late_hi:-0}" != 0 ]; then
        echo "  op=$op arm=$variant: operations started late and caught up within the time (n=$base ${late_lo:-?}, n=$count ${late_hi:-?})"
    fi
    if [ "$op" = get ] && { [ "$(subprofile_number "$lo.op" replies)" != "$done_lo" ] \
        || [ "$(subprofile_number "$hi.op" replies)" != "$done_hi" ]; }; then
        echo "  op=$op arm=$variant: a get finished without its reply; the costs below are over the gets done"
    fi
    if opprofile_relayed "$op"; then
        # Of declare-recv the relay is asked one thing, the whole burst.
        opprofile_relay_ok "$op" "$variant" "$lo" "$base" "$([ "$op" = get ] && echo "$done_lo" || echo 1)" || return 2
        opprofile_relay_ok "$op" "$variant" "$hi" "$count" "$([ "$op" = get ] && echo "$done_hi" || echo 1)" || return 2
    fi
    if [ "$op" = open ] || [ "$op" = declare-recv ]; then
        opprofile_declares "$op" "$variant" "$base" "$count" "$run" || return 2
    fi
    if opprofile_queryable_alone "$op"; then
        opprofile_peer "$variant" "$run/get-$variant-0" "$lo" "$hi" "$base" "$count" "$guard" "$run" || status=2
        return "$status"
    fi
    opprofile_role "$op" "$variant" "$lo" "$hi" $((done_hi - done_lo)) "$base" "$count" "$run" || status=2
    if [ "$op" = get ]; then
        opprofile_reads "$variant" "$lo" "$hi" "$base" "$count" $((done_hi - done_lo))
        opprofile_peer "$variant" "$run/get-$variant-0" "$lo" "$hi" "$base" "$count" "$guard" "$run" || status=2
    fi
    return "$status"
}

# opprofile_stages <op> <base> <count> <run>: the op role's line of each arm cut into the stages of
# scripts/host-bench/op_stages.tsv, read from the same callgrind files (op_stages.py), into report.txt and
# <run>/stages-<op>.tsv. An operation with no row in the table has no stages. A stage is a reading aid beside the
# line and not its verdict (docs/size/win-budget/ir-send-query.md D5), so a read the reader refuses, or leaves with
# functions no row names, is reported and changes no exit status.
opprofile_stages() {
    local op="$1" base="$2" count="$3" run="$4" table="$root/scripts/host-bench/op_stages.tsv" rc thread
    local threads=("") file tsv
    grep -q "^$op"$'\t' "$table" || return 0
    # Where the runs kept the threads apart: every thread as one, the line's stages, then each thread W's larger
    # run had.
    if opprofile_separate; then
        threads=(all)
        opprofile_files "$run/$op-W-$count"
        for file in "${OPPROF_FILES[@]}"; do
            threads+=("${file##*.callgrind-}")
        done
    fi
    for thread in "${threads[@]}"; do
        rc=0
        # Every thread as one is the line's stages, under the name a run of one file gives them.
        tsv="$run/stages-$op.tsv"
        case "$thread" in
            "" | all) ;;
            *) tsv="$run/stages-$op-thread-$thread.tsv" ;;
        esac
        python3 -I "$root/scripts/host-bench/op_stages.py" read --run "$run" --op "$op" --base "$base" --count "$count" \
            --arms "${OPPROF_ARMS[0]},${OPPROF_ARMS[1]}" --thread "$thread" --tsv "$tsv" >"$run/stages.txt" 2>&1 || rc=$?
        [ "$rc" = 0 ] || echo "  op=$op stages${thread:+ thread=$thread}: op_stages.py exit $rc (1: functions no row of $table names, listed above; 2: refused)" >>"$run/stages.txt"
        tee -a "$run/report.txt" <"$run/stages.txt"
        rm -f "$run/stages.txt"
    done
}

# opprofile_peer_stages <base> <count> <run>: the line of the queryable a get asks, per query it answered in its window,
# cut into the stages of the rules of get-peer in scripts/host-bench/op_stages.tsv (op_stages.py read --role peer),
# into report.txt and <run>/stages-get-peer.tsv; read from the windows opprofile_trial left of both arms, as
# opprofile_peer reads its line from them. A reading aid as the op role's stages are: it changes no exit status.
opprofile_peer_stages() {
    local base="$1" count="$2" run="$3" table="$root/scripts/host-bench/op_stages.tsv" rc=0
    grep -q "^get-peer"$'\t' "$table" || return 0
    python3 -I "$root/scripts/host-bench/op_stages.py" read --run "$run" --op get --role peer --base "$base" \
        --count "$count" --arms "${OPPROF_ARMS[0]},${OPPROF_ARMS[1]}" --tsv "$run/stages-get-peer.tsv" \
        >"$run/stages.txt" 2>&1 || rc=$?
    [ "$rc" = 0 ] || echo "  op=get-peer stages: op_stages.py exit $rc (1: functions no row of $table names, listed above; 2: refused)" >>"$run/stages.txt"
    tee -a "$run/report.txt" <"$run/stages.txt"
    rm -f "$run/stages.txt"
}

# opprofile_summary <per-op.tsv>: each operation's instructions for P (B in a pair) and W, W over it, and net: for the op role
# its figure less the paced loop's (op=none, of the same arm), or the figure itself for an operation that runs no
# loop (declare-recv), for the peer role the larger run past the idle run.
opprofile_summary() {
    python3 -I - "$1" "${OPPROF_ARMS[0]}" <<'PY'
import sys

rows = {}
A = sys.argv[2]
for line in open(sys.argv[1], encoding="utf-8"):
    op, arm, role, per, net = line.rstrip("\n").split("\t")
    rows[(op, role, arm)] = (float(per), None if net == "-" else float(net))
loop = {arm: rows[("none", "op", arm)][0] if ("none", "op", arm) in rows else None for arm in (A, "W")}
# The operations op_probe does without the paced loop, so nothing of the loop's is in their figure.
UNPACED = {"declare-recv"}


def show(value, width):
    return f"{value:>{width}.1f}" if value is not None else f"{'-':>{width}}"


def ratio(a, b, width):
    return f"{b / a:>{width}.2f}" if a and b is not None else f"{'-':>{width}}"


print("  summary, Ir per operation (net: the op role less the paced loop, op=none, of the same arm, declare-recv")
print("  running none; the peer role the larger run past the idle run of the same window):")
print(f"    {'operation':<16} {'role':<5} {A:>12} {'W':>12} {'W/' + A:>7} {A + ' net':>12} {'W net':>12} {'W/' + A + ' net':>8}")
for op, role in sorted({(op, role) for op, role, _ in rows}):
    if op == "none":
        continue
    per, net = {}, {}
    for arm in (A, "W"):
        value, over_idle = rows.get((op, role, arm), (None, None))
        per[arm] = value
        if role == "op" and op in UNPACED:
            net[arm] = value
        elif role == "op":
            net[arm] = value - loop[arm] if value is not None and loop[arm] is not None else None
        else:
            net[arm] = over_idle
    print(f"    {op:<16} {role:<5} {show(per[A], 12)} {show(per['W'], 12)} {ratio(per[A], per['W'], 7)} "
          f"{show(net[A], 12)} {show(net['W'], 12)} {ratio(net[A], net['W'], 8)}")
PY
}

opprofile() {
    local ops size="${2:-8}" seconds open_seconds
    local guard="${PICO_CMP_OPPROF_GUARD_MS:-1000}" window="${PICO_CMP_OPPROF_WINDOW:-16}"
    local run op variant n base count status=0 list=() trials=() bin last
    seconds="$(opprofile_seconds put)"
    open_seconds="$(opprofile_seconds open)"
    for n in "$size" "$seconds" "$open_seconds" "$guard" "$window" "${PICO_CMP_OPPROF_TRIES:-3}" \
        "${PICO_CMP_OPPROF_READY_S:-60}" "${PICO_CMP_OPPROF_START_MS:-2000}"; do
        [[ "$n" =~ ^[0-9]+$ ]] || { echo "pico-compare: NOT-MEASURED, $n is not a whole number"; exit 2; }
    done
    [ "${PICO_CMP_OPPROF_TRIES:-3}" -ge 1 ] \
        || { echo "pico-compare: NOT-MEASURED, PICO_CMP_OPPROF_TRIES is 0, and a run needs one try"; exit 2; }
    if ! subprofile_has callgrind; then
        echo "pico-compare: NOT-MEASURED, valgrind or callgrind_annotate is not on PATH"
        exit 2
    fi
    bench_transport_ok || exit 2
    ops="${1:-$(opprofile_ops)}"
    IFS=, read -r -a list <<<"$ops"
    for op in "${list[@]}"; do
        if ! opprofile_takes "$op"; then
            echo "pico-compare: NOT-MEASURED, $op is not an operation measured over $bench_transport ($(opprofile_measured))"
            exit 2
        fi
        read -r base count <<<"$(opprofile_counts "$op")"
        [[ "$base" =~ ^[0-9]+$ ]] && [[ "$count" =~ ^[0-9]+$ ]] && [ "$count" -gt "$base" ] \
            || { echo "pico-compare: NOT-MEASURED, the counts of $op ($base, $count) are not two whole numbers, the second larger"; exit 2; }
        # Whole windows in both runs, so that what the larger run does past the smaller is whole windows too.
        if [ "$op" = put-batched ] \
            && { [ "$window" -eq 0 ] || [ $((base % window)) -ne 0 ] || [ $((count % window)) -ne 0 ]; }; then
            echo "pico-compare: NOT-MEASURED, the counts of put-batched ($base, $count) are not whole windows of PICO_CMP_OPPROF_WINDOW ($window) puts"
            exit 2
        fi
        if [ "$op" = get ] && [ "$base" -eq 0 ]; then
            echo "pico-compare: NOT-MEASURED, PICO_CMP_OPPROF_GET_BASE is 0, the count of the idle run"
            exit 2
        fi
    done
    run="$(bench_run_dir opprofile)"
    bench_keep_last opprofile "$run"
    mkdir -p "$run"
    : >"$run/per-op.tsv"
    : >"$run/waits.tsv"
    : >"$run/functions.tsv"
    : >"$run/parts.tsv"
    last="$WZ_ARTIFACTS/target/pico-compare/opcount-last/$(hostname)"
    if opprofile_count_only; then
        rm -rf "$last"
        mkdir -p "$last"
    fi
    {
        echo "tree=$(git rev-parse HEAD)"
        echo "host=$(hostname)"
        echo "kernel=$(uname -r)"
        echo "cpu=$(sed -n 's/^model name[[:space:]]*: //p' /proc/cpuinfo | head -1)"
        echo "valgrind=$(valgrind --version 2>/dev/null)"
        echo "valgrind_cpuid=$(opprofile_cpuid)"
        echo "glibc=$(getconf GNU_LIBC_VERSION 2>/dev/null)"
        echo "cc=$(cc --version 2>/dev/null | sed -n 1p)"
        echo "rustc=$(rustc -V 2>/dev/null)"
        if opprofile_count_only; then
            echo "machine=any (opcount: a run whose count ended past its time tried again)"
            echo "trials_at_once=$opprof_trials"
        else
            echo "machine=held alone (opprofile)"
        fi
        echo "arms=${OPPROF_ARMS[*]}"
        if [ -n "$OPPROF_BASE" ]; then
            echo "base=$OPPROF_BASE"
            echo "wz_base=$(tr '\n' ' ' <"$opcount_base_dir/build.txt")"
            echo "sha256 op_probe_B=$(sha256sum "$out/bin/op_probe_B" 2>/dev/null | cut -d ' ' -f 1)"
            echo "sha256 lib-B/libwz_capi_pico.so=$(sha256sum "$opcount_base_dir/lib-B/libwz_capi_pico.so" 2>/dev/null | cut -d ' ' -f 1)"
        fi
        for bin in "$out/bin/op_probe_P" "$out/bin/op_probe_W" "$pico_lib/libzenohpico.so" \
            "$wz_bench_lib/libwz_capi_pico.so"; do
            echo "sha256 ${bin##*/}=$(sha256sum "$bin" 2>/dev/null | cut -d ' ' -f 1)"
        done
        echo "ops=$ops size=$size seconds=$seconds guard_ms=$guard window=$window"
        echo "ready_s=${PICO_CMP_OPPROF_READY_S:-60} start_ms=${PICO_CMP_OPPROF_START_MS:-2000} start=on readiness (op_probe -a -)"
        echo "transport=$bench_transport"
        echo "separate_threads=${PICO_CMP_SEPARATE_THREADS:-0}"
        echo "get_link=$(opprofile_get_link)"
        for op in "${list[@]}"; do
            echo "counts $op=$(opprofile_counts "$op")"
            [ "$op" != open ] || echo "seconds open=$open_seconds"
        done
        echo "declares_P=$(opprofile_declare_fns P | paste -sd ' ') declares_W=$(opprofile_declare_fns W | paste -sd ' ')"
        echo "op_cpus=$pub_cpus peer_cpus=$sub_cpus wz_env=${wz_env:-none}"
        echo "layout=$layout_json"
        echo "pico_lib=$pico_lib"
        echo "wz=$wz_engine"
    } >"$run/record.txt"
    echo "instructions per operation over $bench_transport, $size B, ops $ops over $seconds s a run, an open's over $open_seconds; operation on $pub_cpus, peer on $sub_cpus; wz env: ${wz_env:-none}; wz arm: $wz_engine" \
        | tee -a "$run/report.txt"
    # An open's span is the longest, so its trials go first: last, they would run on alone.
    for op in "${list[@]}"; do
        read -r base count <<<"$(opprofile_counts "$op")"
        for variant in "${OPPROF_ARMS[@]}"; do
            # The queryable's idle run: the same window with no query in it.
            [ "$op" != get ] || trials+=("$op $variant 0")
            for n in "$base" "$count"; do
                if [ "$op" = open ]; then
                    trials=("$op $variant $n" ${trials[@]+"${trials[@]}"})
                else
                    trials+=("$op $variant $n")
                fi
            done
        done
    done
    opprofile_trials "$opprof_trials" "$size" "$guard" "$run" "${trials[@]}"
    for op in "${list[@]}"; do
        read -r base count <<<"$(opprofile_counts "$op")"
        for variant in "${OPPROF_ARMS[@]}"; do
            opprofile_arm "$op" "$variant" "$base" "$count" "$guard" "$run" >"$run/arm.txt" || status=2
            tee -a "$run/report.txt" <"$run/arm.txt"
            rm -f "$run/arm.txt"
        done
        # The stages are the op role's, which a get over a group has none of; a get's peer has its own.
        opprofile_queryable_alone "$op" || opprofile_stages "$op" "$base" "$count" "$run"
        if [ "$op" = get ]; then
            opprofile_peer_stages "$base" "$count" "$run"
        fi
    done
    opprofile_summary "$run/per-op.tsv" | tee -a "$run/report.txt"
    echo "pico-compare: opprofile run $run (report.txt, record.txt, per-op.tsv, waits.tsv, functions.tsv, parts.tsv, each run's files)"
    if opprofile_count_only; then
        cp "$run/record.txt" "$run/per-op.tsv" "$run/waits.tsv" "$run/functions.tsv" "$run/parts.tsv" "$run/report.txt" "$last/"
        echo "pico-compare: opcount: record.txt, per-op.tsv, waits.tsv, functions.tsv, parts.tsv and report.txt also in $last"
    fi
    return "$status"
}

# nodrop-c [reps] [sizes]: `nodrop` for the zenoh-c family, with the same benches, trial and search. In the pair
# letters P is the zenoh-c release and W is the wz library standing in for it (wz-capi-c), not zenoh-pico.
nodrop_c() {
    local reps="${1:-3}" sizes="${2:-8,64,1024}"
    local batch=()
    [ "${PICO_CMP_BATCH:-0}" = 1 ] && batch=(--batch)
    echo "zenoh-c family: P is the zenoh-c release, W is wz-capi-c"
    python3 -I "$root/scripts/host-bench/nodrop.py" --bin-dir "$out/bin-c" --reps "$reps" --sizes "$sizes" \
        --pub-cpus "$pub_cpus" --sub-cpus "$sub_cpus" --wz-env "$wz_env" "${batch[@]}"
}

# ── parity: the host side of the parity matrix (docs/upstream-parity.md section 5b) ──────────────────────
#
# Each family builds its two arms into $out/parity/<family>: bin/<program>_P against the original and
# bin/<program>_W against the wz preset, from ONE source per program, and lib-P / lib-W hold the libraries the
# programs run against (copies: a later build of the same crate under target/ does not change what a run
# measured). A builder sets PARITY_REFERENCE and PARITY_IMAGE (the run's image keys), PARITY_SIZE_P and
# PARITY_SIZE_W (the file each arm's size cells read) and PARITY_NOTES (lines for the run's record.txt), and a family
# that holds more than one wz build to its original PARITY_ARM_ARGS, parity.py's --arm and --size-binary of each arm
# beyond P and W (bin/<program>_<arm> against lib-<arm>).

PARITY_PROGRAMS=(z_put z_sub z_get z_queryable z_pub_thr z_sub_thr z_ping z_pong)
PARITY_ARM_ARGS=()
# The paced pair of the throughput cell (parity.py's no-drop search), scripts/host-bench's C sources, built for the
# C families against each arm's library as the examples are; the Rust family has none.
PARITY_BENCHES=(paced_pub count_sub work_sub)

parity_fail() {
    echo "pico-compare: NOT-MEASURED, $*"
    exit 2
}

# parity_fail_log <log> <message>: parity_fail, with the first errors of <log> printed before it (bench_log_errors).
parity_fail_log() {
    bench_log_errors "$1"
    shift
    parity_fail "$@"
}

# parity_preset_build <original> [preset...]: the wz build of an original's preset, configs/<original>_defconfig alone,
# or with the presets named merged onto it, as the one resolver gives every build (`wz_config.py --resolve-build
# <abi> [preset...]`): the cargo arguments on its first line, then the WZ_LIMIT_<NAME>=<n> and
# WZ_POLICY_<NAME>=<value> lines the build runs under, without which it would hold every build constant at its host
# default and not at the value the defconfig sets. Each helper runs in a command substitution, so a refusal goes to
# stderr and the caller exits.
parity_preset_build() {
    local abi original="$1"
    shift
    case "$original" in
        zenoh-pico) abi=pico ;;
        zenoh-c) abi=c ;;
        *) echo "pico-compare: no ABI builds the original $original" >&2; return 2 ;;
    esac
    python3 -I scripts/lib/wz_config.py --resolve-build "$abi" "$@" \
        || { echo "pico-compare: NOT-MEASURED, configs/${original}_defconfig${*:+ with $*} did not resolve (wz_config.py --resolve-build $abi${*:+ $*})" >&2; return 2; }
}

# The cargo arguments of that build.
parity_preset_args() {
    local build
    build="$(parity_preset_build "$@")" || return 2
    printf '%s\n' "${build%%$'\n'*}"
}

# The limits and policies of that build, one a line; none when it sets none.
parity_preset_env() {
    local build
    build="$(parity_preset_build "$@")" || return 2
    [[ "$build" != *$'\n'* ]] || printf '%s\n' "${build#*$'\n'}"
}

# The limits and policies of the family's zenoh built at its default features under zenoh's preset, one a line: the
# preset's limits, and each policy as that build's session core carries it (`wz_config.py --resolve-stand-in-env`).
# The preset's own environment (parity_preset_env) states the value of every capability the core ABI's build carries,
# which a build without that capability's code refuses at compile time.
parity_stand_in_env() {
    local feats
    feats="$(python3 -I scripts/lib/z8_upstream_suite.py examples-features)" \
        || { echo "pico-compare: NOT-MEASURED, the features of the family's zenoh were not read" >&2; return 2; }
    python3 -I scripts/lib/wz_config.py --resolve-stand-in-env core wz-zenoh "$feats" \
        || { echo "pico-compare: NOT-MEASURED, configs/zenoh_defconfig did not resolve for the family's zenoh (wz_config.py --resolve-stand-in-env core wz-zenoh $feats)" >&2; return 2; }
}

# zenoh-pico: the original is upstream's DEFAULT build (no switch passed; build-zenoh-pico-cli.sh configures that arm
# as `zenoh-pico-build-default`, and this builds its shared library), wz is wz-capi-pico built for
# configs/zenoh-pico_defconfig, under the limits and policies it sets, in the pico C ABI's package form, or
# the one PICO_CMP_STDLIB names (perf_matrix.py bench-stdlib), as the size gate builds that form (perf_matrix.py
# preset-arm, which applies what parity_preset_env gives the other families): a C library has no
# unwinder and no symbolizer of its own, and the library with `std` carries both. The programs are compiled
# against the default arm's headers.
parity_build_pico() {
    local dir="$1" default="$WZ_ARTIFACTS/target/zenoh-pico-build-default" stdlib built lib_p example variant name
    bash scripts/build-zenoh-pico-cli.sh >"$dir/build-pico.log" 2>&1 \
        || parity_fail "the pico arms did not configure (see $dir/build-pico.log)"
    cmake --build "$default" --target zenohpico_shared -j"$(nproc)" >>"$dir/build-pico.log" 2>&1 \
        || parity_fail "pico's default arm did not build (see $dir/build-pico.log)"
    lib_p="$(find "$default" -name 'libzenohpico.so' -print -quit)"
    [ -n "$lib_p" ] || parity_fail "no libzenohpico.so under $default"
    stdlib="$(python3 -I "$root/scripts/host-bench/perf_matrix.py" bench-stdlib ${PICO_CMP_STDLIB:+"$PICO_CMP_STDLIB"})" \
        || parity_fail "the standard library of the wz preset did not resolve (bench-stdlib said why above)"
    built="$(python3 -I "$root/scripts/host-bench/perf_matrix.py" preset-arm --out "$dir" --original zenoh-pico \
        --stdlib "$stdlib")" \
        || parity_fail_log "$dir/build-wz.log" "wz-capi-pico-lib was not built for the preset: $built"
    cp -a "$(dirname "$lib_p")"/libzenohpico.so* "$dir/lib-P/" || parity_fail "the pico library did not copy"
    for example in "${PARITY_PROGRAMS[@]}"; do
        for variant in P W; do
            name=zenohpico
            [ "$variant" = W ] && name=wz_capi_pico
            cc -std=gnu11 -O2 "$root/vendor/zenoh-pico/examples/unix/c11/$example.c" -DZENOH_LINUX \
                -I"$default/zenohpico/include" -I"$root/vendor/zenoh-pico/include" -o "$dir/bin/${example}_$variant" \
                -L"$dir/lib-$variant" "-l$name" "-Wl,-rpath,$dir/lib-$variant" -lpthread \
                2>"$dir/build-${example}_$variant.log" \
                || parity_fail "$example against $variant did not build (see $dir/build-${example}_$variant.log)"
        done
    done
    for example in "${PARITY_BENCHES[@]}"; do
        for variant in P W; do
            name=zenohpico
            [ "$variant" = W ] && name=wz_capi_pico
            cc -std=gnu11 -O2 "$root/scripts/host-bench/$example.c" -DZENOH_LINUX \
                -I"$default/zenohpico/include" -I"$root/vendor/zenoh-pico/include" -o "$dir/bin/${example}_$variant" \
                -L"$dir/lib-$variant" "-l$name" "-Wl,-rpath,$dir/lib-$variant" -lpthread \
                2>"$dir/build-${example}_$variant.log" \
                || parity_fail "$example against $variant did not build (see $dir/build-${example}_$variant.log)"
        done
    done
    PARITY_REFERENCE="zenoh-pico-$(git -C "$root/vendor/zenoh-pico" rev-parse --short=12 HEAD)"
    PARITY_IMAGE="wz-zenoh-pico_defconfig"
    PARITY_SIZE_P="$(readlink -f "$dir/lib-P/libzenohpico.so")"
    PARITY_SIZE_W="$dir/lib-W/libwz_capi_pico.so"
    PARITY_NOTES="original=zenoh-pico default build (cmake, no switch), $(grep -c '^#define Z_FEATURE_[A-Z_]* 1' "$default/zenohpico/include/zenoh-pico/config.h") switches on in its config.h
$built"
}

# zenoh-c: the original is upstream's default build from the pinned source (install-zenoh-c-arm.sh nounstable: cmake
# Release, ZENOHC_BUILD_WITH_UNSTABLE_API and ZENOHC_BUILD_WITH_SHARED_MEMORY at their default FALSE, upstream's
# own pinned toolchain), wz is wz-capi-c built for configs/zenoh-c_defconfig in the layout arm of the original's
# headers (parity_c_cargo_words). The programs are upstream's examples of the pinned source, compiled against the
# original's headers.
#
# parity_c_cargo_words <preset words> <zenoh_configure.h>: the cargo words of wz-capi-c for programs compiled against
# that header: the preset's (parity_preset_args zenoh-c), the arm the header's layout switches select and the
# capabilities its switches carry (the unstable arm's advanced doors), by wz_config.py --drop-in-features c, the
# rule Layer C1cc builds its oracle's library by. The defconfig states capabilities, and an arm is none: without
# it the library is the unstable arm, whose option structs are larger than the ones a program of the default
# header allocates, so z_publisher_options_default writes past the program's struct. Refuses, saying why, a header absent or one the rule cannot read.
parity_c_cargo_words() {
    local arm
    [ -f "$2" ] || { echo "no $2 to read the programs' layout arm from"; return 1; }
    arm="$(python3 -I scripts/lib/wz_config.py --drop-in-features c "$2" 2>&1)" \
        || { echo "the layout arm of $2 did not derive: $arm"; return 1; }
    printf '%s\n' "$1${arm:+ $arm}"
}

# parity_zenoh_c_original <dir> <prefix> <ref>: zenoh-c's source at <ref> and its default arm installed under
# <prefix>, whose headers and examples every build of the zenoh-c family compiles its programs from.
parity_zenoh_c_original() {
    local dir="$1" prefix="$2" ref="$3"
    if [ ! -f "$ref/examples/z_ping.c" ]; then
        bash scripts/install-zenoh-c.sh >"$dir/build-zenoh-c-source.log" 2>&1 \
            || parity_fail "the zenoh-c source did not install (see $dir/build-zenoh-c-source.log)"
    fi
    WZ_ZENOH_C_REF="$ref" bash scripts/install-zenoh-c-arm.sh nounstable "$prefix" >"$dir/build-zenoh-c.log" 2>&1 \
        || parity_fail "zenoh-c's default arm did not build (see $dir/build-zenoh-c.log)"
}

# parity_build_rtt_clock <dir> <prefix>: the shim that times z_ping's round trips in nanoseconds
# (scripts/host-bench/rtt_clock.c), built against the zenoh-c headers under <prefix> whose clock doors it stands in
# front of, into <dir>/bin for parity.py --rtt-clock-shim.
parity_build_rtt_clock() {
    cc -O2 -shared -fPIC -I"$2/include" -o "$1/bin/rtt_clock.so" "$root/scripts/host-bench/rtt_clock.c" \
        2>"$1/build-rtt-clock.log" \
        || parity_fail "the round trip's clock shim did not build (see $1/build-rtt-clock.log)"
}

# parity_build_c_wz <dir> <arm> <header> [preset...]: arm <arm> of the zenoh-c family, wz-capi-c built as the one
# resolver gives the build of configs/zenoh-c_defconfig with the presets named merged onto it (none: the defconfig
# alone), under its limits and policies, in the layout arm of <header> (parity_c_cargo_words), its library copied to
# <dir>/lib-<arm>, and its cargo words and environment added to PARITY_NOTES (arm W's unsuffixed, as a run's record
# has named them).
parity_build_c_wz() {
    local dir="$1" arm="$2" header="$3" args env_lines tag=""
    local -a build_env=()
    shift 3
    [ "$arm" = W ] || tag="_$arm"
    args="$(parity_preset_args zenoh-c "$@")" || exit 2
    args="$(parity_c_cargo_words "$args" "$header")" || parity_fail "$args"
    env_lines="$(parity_preset_env zenoh-c "$@")" || exit 2
    [ -z "$env_lines" ] || mapfile -t build_env <<<"$env_lines"
    # shellcheck disable=SC2086 # the cargo arguments are words on purpose
    (cd crates && env "${build_env[@]}" cargo build --profile "$wz_profile" -p wz-capi-c $args) >"$dir/build-wz-$arm.log" 2>&1 \
        || parity_fail_log "$dir/build-wz-$arm.log" "wz-capi-c for arm $arm did not build (see $dir/build-wz-$arm.log)"
    mkdir -p "$dir/lib-$arm"
    cp "$wz_lib/libwz_capi_c.so" "$dir/lib-$arm/" || parity_fail "the wz library of arm $arm did not copy"
    PARITY_NOTES+="
wz_cargo_args$tag=-p wz-capi-c $args
wz_build_env$tag=${build_env[*]}"
}

# parity_build_c_programs <dir> <ref> <prefix> <arm>...: upstream's examples of <ref> and the C benches, each built
# once against each arm's library in <dir>/lib-<arm> (zenoh-c's for P, wz-capi-c's for every other arm).
parity_build_c_programs() {
    local dir="$1" ref="$2" prefix="$3" example variant name
    shift 3
    for variant in "$@"; do
        name=wz_capi_c
        [ "$variant" = P ] && name=zenohc
        for example in "${PARITY_PROGRAMS[@]}"; do
            cc -std=gnu11 -O2 "$ref/examples/$example.c" -I"$ref/examples" -I"$prefix/include" \
                -o "$dir/bin/${example}_$variant" -L"$dir/lib-$variant" "-l$name" "-Wl,-rpath,$dir/lib-$variant" -lpthread \
                2>"$dir/build-${example}_$variant.log" \
                || parity_fail "$example against $variant did not build (see $dir/build-${example}_$variant.log)"
        done
        for example in "${PARITY_BENCHES[@]}"; do
            cc -std=gnu11 -O2 -DBENCH_ZENOHC "$root/scripts/host-bench/$example.c" -I"$prefix/include" \
                -o "$dir/bin/${example}_$variant" -L"$dir/lib-$variant" "-l$name" "-Wl,-rpath,$dir/lib-$variant" -lpthread \
                2>"$dir/build-${example}_$variant.log" \
                || parity_fail "$example against $variant did not build (see $dir/build-${example}_$variant.log)"
        done
    done
}

# parity_build_c_pair <dir>: arm P, zenoh-c's default arm from its pinned source, and arm W, the zenoh-c preset, with
# the programs built against each; what subprofile-c reads, and the first two arms of `parity c`.
parity_build_c_pair() {
    local dir="$1" prefix="$WZ_ARTIFACTS/target/zenoh-c-nounstable" ref="${WZ_ZENOH_C_REF:-$WZ_ARTIFACTS/target/zenoh-c-ref}"
    parity_zenoh_c_original "$dir" "$prefix" "$ref"
    parity_build_rtt_clock "$dir" "$prefix"
    PARITY_NOTES="original=zenoh-c nounstable arm built from $ref ($(sed -n 's/^ *channel *= *"\([^"]*\)".*/\1/p' "$ref/rust-toolchain.toml" | head -1) toolchain)"
    parity_build_c_wz "$dir" W "$prefix/include/zenoh_configure.h"
    cp -a "$prefix/lib"/libzenohc.so* "$dir/lib-P/" || parity_fail "the zenoh-c library did not copy"
    parity_build_c_programs "$dir" "$ref" "$prefix" P W
    PARITY_REFERENCE="zenoh-c-$(sed -n 's/^ZENOH_C_VERSION=//p' scripts/zenoh-c-oracle.pin)"
    PARITY_IMAGE="wz-zenoh-c_defconfig"
    PARITY_SIZE_P="$(readlink -f "$dir/lib-P/libzenohc.so")"
    PARITY_SIZE_W="$dir/lib-W/libwz_capi_c.so"
}

# The zenoh-c family: each build of the zenoh-c ABI that stands in zenoh-c's place, against upstream zenoh-c. Arm W is
# the preset, configs/zenoh-c_defconfig, which opens a router as zenoh-c's default build does; arm C is the same preset
# without the router node (PARITY_C_PEER_PROFILE), the build a client or a peer carries.
PARITY_C_PEER_PROFILE=configs/profiles/host-c-peer.conf
parity_build_c() {
    local dir="$1" prefix="$WZ_ARTIFACTS/target/zenoh-c-nounstable" ref="${WZ_ZENOH_C_REF:-$WZ_ARTIFACTS/target/zenoh-c-ref}"
    parity_build_c_pair "$dir"
    parity_build_c_wz "$dir" C "$prefix/include/zenoh_configure.h" "$PARITY_C_PEER_PROFILE"
    parity_build_c_programs "$dir" "$ref" "$prefix" C
    PARITY_ARM_ARGS=(--arm "C=wz-host-c-peer" --size-binary "C=$dir/lib-C/libwz_capi_c.so")
    PARITY_NOTES+="
image_C=wz-host-c-peer, the preset with $PARITY_C_PEER_PROFILE merged onto it"
}

# zenoh: upstream's examples package of the pinned tree, generated twice (z8_upstream_suite.py examples): `stock`
# over upstream's zenoh from the registry, `wz` with the family patched in on its default features.
# One manifest but for that, upstream's release profile, one starting lock (upstream's, raised to the
# repository's Cargo.lock wherever that locks a crate: z8_upstream_suite.py start_lock), the repository's
# compiler.
# parity_build_rust <dir> [program...]: the programs built for arms P and W (parity_build_rust_arm), PARITY_PROGRAMS
# when none is named.
parity_build_rust() {
    local dir="$1" env_lines feats arm wanted=() build_env=()
    shift
    wanted=("$@")
    [ "${#wanted[@]}" -gt 0 ] || wanted=("${PARITY_PROGRAMS[@]}")
    # Read here for the record of the build; each arm reads what it is built with itself.
    feats="$(python3 -I scripts/lib/z8_upstream_suite.py examples-features)" || exit 2
    env_lines="$(parity_stand_in_env)" || exit 2
    [ -z "$env_lines" ] || mapfile -t build_env <<<"$env_lines"
    for arm in P W; do
        parity_build_rust_arm "$dir" "$arm" "${wanted[@]}"
    done
    PARITY_REFERENCE="zenoh-$(sed -n 's/^UPSTREAM_VERSION = "\([^"]*\)".*/\1/p' scripts/lib/upstream_feature_census.py)"
    PARITY_IMAGE="wz-zenoh_defconfig"
    PARITY_SIZE_P="$dir/bin/z_put_P"
    PARITY_SIZE_W="$dir/bin/z_put_W"
    PARITY_NOTES="original=upstream's examples package over zenoh from the registry; size cells read z_put
wz_cargo_args=zenoh features $feats, unified with what the family's crates select
wz_build_env=${build_env[*]}"
}

# parity_build_rust_arm <dir> <arm> <program...>: one arm of the examples package built and its programs copied to
# <dir>/bin/<program>_<arm>. P is `stock`, upstream's zenoh; W is `wz`, the family patched in on its default features,
# built under the preset's limits and the policies that build carries (parity_stand_in_env).
parity_build_rust_arm() {
    local dir="$1" variant="$2" env_lines name pkg example programs=() build_env=()
    shift 2
    case "$variant" in
        P) name=stock; env_lines="" ;;
        W) name=wz; env_lines="$(parity_stand_in_env)" || exit 2 ;;
        *) parity_fail "no examples arm $variant (P or W)" ;;
    esac
    [ -z "$env_lines" ] || mapfile -t build_env <<<"$env_lines"
    for example in "$@"; do
        programs+=(--example "$example")
    done
    pkg="$(python3 -I scripts/lib/z8_upstream_suite.py examples --arm "$name" 2>"$dir/generate-$name.log")" \
        || parity_fail "the $name examples package was not generated (see $dir/generate-$name.log)"
    # The package's directory is the last line printed (a first clone of the tree may print before it).
    pkg="${pkg##*$'\n'}"
    [ -f "$pkg/Cargo.toml" ] || parity_fail "the $name examples package is not at '$pkg'"
    # lane-digest: builds zenoh in pkg -- the wz arm patches the family in, all of it in zenoh's graph; P builds none
    (cd "$pkg" && env "${build_env[@]}" cargo build --release --target-dir "$pkg/target" "${programs[@]}") \
        >"$dir/build-rust-$name.log" 2>&1 \
        || parity_fail_log "$dir/build-rust-$name.log" "the $name examples did not build (see $dir/build-rust-$name.log)"
    for example in "$@"; do
        cp "$pkg/target/release/examples/$example" "$dir/bin/${example}_$variant" \
            || parity_fail "$example of the $name arm did not copy"
    done
}

# parity_build_arms <dir> <family>: the family's arms built afresh into <dir>, with the heap shim and the launcher.
parity_build_arms() {
    local dir="$1" family="$2"
    rm -rf "$dir"
    mkdir -p "$dir/bin" "$dir/lib-P" "$dir/lib-W"
    PARITY_ARM_ARGS=()
    bash scripts/provision-kconfiglib.sh >"$dir/build-kconfiglib.log" 2>&1 \
        || parity_fail "kconfiglib did not install (see $dir/build-kconfiglib.log)"
    cc -O2 -shared -fPIC -o "$dir/bin/heap_peak.so" "$root/scripts/host-bench/heap_peak.c" 2>"$dir/build-heap-shim.log" \
        || parity_fail "the heap shim did not build (see $dir/build-heap-shim.log)"
    cc -O2 -o "$dir/bin/fork_rss" "$root/scripts/host-bench/fork_rss.c" 2>"$dir/build-fork-rss.log" \
        || parity_fail "the launcher that reads a peak resident set did not build (see $dir/build-fork-rss.log)"
    "parity_build_${family//-/_}" "$dir"
}

# parity <family> [boots] [sizes].
parity() {
    local family="${1:-}" boots="${2:-24}" sizes="${3:-8,1024}" dir tag run rc runner steps fan spec
    local -a fan_args=() specs=() clock_args=()
    case "$family" in
        pico | rust)
            runner="$family"
            steps="${PICO_CMP_STEPS:-}"
            fan="${PICO_CMP_FAN_IN:-}"
            ;;
        c)
            # The fan-in cells, so each build of the family is held to zenoh-c on them.
            runner=c
            steps="${PICO_CMP_STEPS:-}"
            fan="${PICO_CMP_FAN_IN:-1:0,4:0,4:1}"
            ;;
        *) echo "usage: $0 parity <pico|c|rust> [boots] [sizes]" >&2; exit 2 ;;
    esac
    IFS=, read -ra specs <<<"$fan"
    for spec in "${specs[@]}"; do
        fan_args+=(--fan-in "$spec")
    done
    dir="$out/parity/$family"
    bench_build_locked parity_build_arms "$dir" "$family"
    # The C families' round trips are read in nanoseconds by the shim their build made beside the programs.
    if [ "$runner" = c ]; then
        clock_args=(--rtt-clock-shim "$dir/bin/rtt_clock.so")
    fi
    tag="host-$family-$(date -u +%Y%m%dT%H%M%S)-$$"
    run="$out/parity-runs/$tag"
    bench_keep_last "parity-$family" "$run"
    python3 -I "$root/scripts/host-bench/parity.py" --family "$runner" --bin-dir "$dir/bin" --run "$run" \
        --boots "$boots" --sizes "$sizes" --image "$PARITY_IMAGE" --reference "$PARITY_REFERENCE" \
        --client-cpus "$client_cpus" --server-cpus "$server_cpus" \
        --pings "${PICO_CMP_PINGS:-20000}" --warmup-s "${PICO_CMP_WARMUP_S:-3}" --window-s "${PICO_CMP_WINDOW_S:-10}" \
        --nodrop-trial-s "${PICO_CMP_NODROP_TRIAL_S:-3}" \
        --heap-shim "$dir/bin/heap_peak.so" --rss-wrapper "$dir/bin/fork_rss" \
        --size-binary "P=$PARITY_SIZE_P" --size-binary "W=$PARITY_SIZE_W" --steps "$steps" "${fan_args[@]}" \
        "${clock_args[@]}" "${PARITY_ARM_ARGS[@]}"
    rc=$?
    [ -d "$run" ] || parity_fail "the boots did not start (parity.py exit $rc)"
    {
        echo "run=$tag"
        echo "family=$family"
        echo "tree=$(git rev-parse HEAD)"
        echo "host=$(hostname)"
        echo "kernel=$(uname -r)"
        echo "cpu=$(sed -n 's/^model name[[:space:]]*: //p' /proc/cpuinfo | head -1)"
        echo "threads=$(nproc)"
        echo "cc=$(cc --version | head -1)"
        echo "rustc=$(cd crates && rustc -V)"
        echo "boots=$boots of each image, taking turns; sizes=$sizes"
        echo "steps=${steps:-all} fan_in=${fan:-none}"
        echo "client_cpus=$client_cpus server_cpus=$server_cpus"
        echo "layout=$layout_json"
        echo "reference=$PARITY_REFERENCE image=$PARITY_IMAGE"
        echo "$PARITY_NOTES"
        echo "parity_exit=$rc"
    } >"$run/record.txt"
    python3 -I "$root/scripts/lib/kit_compare.py" --run "$run" --ref "$PARITY_REFERENCE" >"$run/verdict.txt" 2>&1 \
        || { cat "$run/verdict.txt"; parity_fail "the run $run could not be read"; }
    python3 -I "$root/scripts/lib/kit_compare.py" --run "$run" --ref "$PARITY_REFERENCE" --format rows >"$run/rows.json" \
        || parity_fail "the rows of $run could not be written"
    cat "$run/record.txt" "$run/verdict.txt"
    local outputs="verdict.txt, rows.json, record.txt"
    echo "pico-compare: parity run $run ($outputs)"
    return "$rc"
}

# ── perf: the performance matrix of the pico ABI (docs/pico-perf-matrix.md) ──────────────────────────────
#
# One program, scripts/host-bench/perf_probe.c, built three times into $out/perf/bin: perf_probe_P against
# zenoh-pico built as the same build as wz-capi-pico for zenoh-pico's preset (configs/zenoh-pico_defconfig, the
# capabilities pico's own default build has; wz_config.preset_features) on the engine and with the standard
# library resolved above (the capability cost gate's reference, which perf_matrix.py reference builds or finds,
# by the gate's rule for that form), perf_probe_W against that wz-capi-pico build, perf_probe_Wapp against it
# with the `app-transport` capability, the one arm that carries the program transport cell, and perf_probe_Wudp
# against it with the `udp-listen` capability, the one arm W's udp cells run on (the preset has no udp/
# listener, as zenoh-pico's peer has none); the wz builds are made as the size gate makes the case of their form
# (perf_matrix.py wz-arm). Each arm's library is copied
# beside it (lib-<arm>), so a later build of the same crate does not change what a run measured. Both wz probes
# are built with PERF_WZ_ARM and zext.h, so their sessions state the counts the roles hold (perf_probe.c).
# PICO_CMP_NO_BUILD=1 runs the programs already there.

perf_fail() {
    echo "pico-compare: NOT-MEASURED, $*"
    exit 2
}

# perf_fail_log <log> <message>: perf_fail, with the first errors of <log> printed before it (bench_log_errors).
perf_fail_log() {
    bench_log_errors "$1"
    shift
    perf_fail "$@"
}

# perf_external_arm <dir>: arm X, the same program against a library of the pico API this repository does not
# hold, named by the environment (docs/pico-perf-matrix.md section 1): WZ_PERF_EXTERNAL_LIB the shared library,
# WZ_PERF_EXTERNAL_INCLUDE its headers with its own zenoh-pico/config.h, WZ_PERF_EXTERNAL_CC_ARGS optional words
# added to the probe's compile and link, WZ_PERF_EXTERNAL_NAME an optional label. The library is linked where it
# lies, with its directory as the run path, because its own name may differ from the name it is loaded by. Unset,
# or a probe that did not build against it, writes a record that says why, and the arm is NOT-MEASURED: the
# matrix runs P and W, and the gate says so. The record (perf_matrix.py external-record) carries the label and the
# digests of the library and its config.h into the run's local result file only.
perf_external_arm() {
    local dir="$1" lib="${WZ_PERF_EXTERNAL_LIB:-}" inc="${WZ_PERF_EXTERNAL_INCLUDE:-}" why="" lib_dir program=0
    local cc_args=()
    rm -f "$dir/bin/perf_probe_X" "$dir/bin/perf_probe_Xapp" "$dir/external.json"
    if [ -z "$lib" ] || [ -z "$inc" ]; then
        why="WZ_PERF_EXTERNAL_LIB and WZ_PERF_EXTERNAL_INCLUDE are not both set; docs/pico-perf-matrix.md says what they name"
    elif [ ! -f "$lib" ]; then
        echo "pico-compare: WZ_PERF_EXTERNAL_LIB=$lib is not a file" >&2
        exit 2
    elif [ ! -f "$inc/zenoh-pico.h" ] || [ ! -f "$inc/zenoh-pico/config.h" ]; then
        echo "pico-compare: WZ_PERF_EXTERNAL_INCLUDE=$inc holds no zenoh-pico.h beside its zenoh-pico/config.h" >&2
        exit 2
    else
        if [ -n "${WZ_PERF_EXTERNAL_CC_ARGS:-}" ]; then
            read -r -a cc_args <<< "$WZ_PERF_EXTERNAL_CC_ARGS"
        fi
        lib_dir="$(cd "$(dirname "$lib")" && pwd)"
        if ! cc -std=gnu11 -O2 "$root/scripts/host-bench/perf_probe.c" -DZENOH_LINUX -I"$inc" \
            -o "$dir/bin/perf_probe_X" "$lib" "-Wl,-rpath,$lib_dir" -lpthread ${cc_args[@]+"${cc_args[@]}"} \
            2>"$dir/build-probe-X.log"; then
            rm -f "$dir/bin/perf_probe_X"
            why="perf_probe did not build against the external library (see $dir/build-probe-X.log)"
        elif [ "${WZ_PERF_EXTERNAL_PROGRAM_ASKED:-0}" = 1 ]; then
            # A package of wz's built from this tree, with the program's transport: its probe over that transport,
            # against the tree's zext headers, as arm W's (Wapp).
            cc -std=gnu11 -O2 "$root/scripts/host-bench/perf_probe.c" -DZENOH_LINUX -DPERF_WZ_ARM \
                -DPERF_PROGRAM_TRANSPORT -I"$inc" -I"$zext_include" \
                -o "$dir/bin/perf_probe_Xapp" "$lib" "-Wl,-rpath,$lib_dir" \
                -lpthread ${cc_args[@]+"${cc_args[@]}"} 2>"$dir/build-probe-Xapp.log" \
                || perf_fail "arm X's probe over the program's transport did not build (see $dir/build-probe-Xapp.log)"
            program=1
        fi
    fi
    if [ -n "$why" ]; then
        echo "pico-compare: arm X NOT-MEASURED, $why"
        python3 -I "$root/scripts/host-bench/perf_matrix.py" external-record "$dir/external.json" "$why" \
            || perf_fail "the record of arm X could not be written"
    else
        WZ_PERF_EXTERNAL_PROGRAM="$program" python3 -I "$root/scripts/host-bench/perf_matrix.py" external-record \
            "$dir/external.json" || perf_fail "the record of arm X could not be written"
        echo "pico-compare: arm X built against the external library"
    fi
}

# perf_wz_arm <dir> <arm> <features>: wz-capi-pico-lib built as pico_form says for zenoh-pico's preset and <features> (a comma
# list, empty for none), its library copied to <dir>/lib-<arm> and the pico headers of its own arm to
# <dir>/include-<arm>: the headers its zenoh-pico-sys build installs, with the config.h of the same feature list
# (wz_config.py --pico-config-h) in place of the vendored default one, as scripts/pico-c-program.sh compiles a
# program. Against the vendored header a program allocates the option structs of another arm.
perf_wz_arm() {
    local dir="$1" arm="$2" features="$3" report inc args why
    args="$(wz_cargo_args "$features")" \
        || perf_fail "arm $arm has no build on the $wz_engine engine (wz_config.py --bench-cargo-args $wz_engine '$features')"
    report="$dir/build-wz-$arm.json"
    # shellcheck disable=SC2086 # the cargo words are words on purpose
    (cd crates && env ${wz_limits[@]+"${wz_limits[@]}"} cargo build "${wz_pico_args[@]}" \
        --message-format=json-render-diagnostics -p zenoh-pico-sys -p wz-capi-pico-lib $args) >"$report" \
        2>"$dir/build-wz-$arm.log" \
        || perf_fail_log "$dir/build-wz-$arm.log" "wz-capi-pico-lib for arm $arm did not build (see $dir/build-wz-$arm.log)"
    inc="$(python3 -I "$root/scripts/host-bench/perf_matrix.py" pico-sys-include "$report")" \
        || perf_fail "the build of arm $arm named no single pico header arm"
    rm -rf "$dir/include-$arm" "$dir/lib-$arm"
    mkdir -p "$dir/include-$arm" "$dir/lib-$arm"
    cp -R "$inc"/. "$dir/include-$arm"/ || perf_fail "the pico headers of arm $arm did not copy"
    env ${wz_limits[@]+"${wz_limits[@]}"} python3 -I scripts/lib/wz_config.py --bench-config-h "$wz_engine" \
        ${features:+"$features"} >"$dir/include-$arm/zenoh-pico/config.h" \
        || perf_fail "the config.h of arm $arm did not render (wz_config.py --bench-config-h $wz_engine '$features')"
    why="$(limits_header_refusal "$dir/include-$arm/zenoh-pico/config.h")"
    [ -z "$why" ] || perf_fail "$why"
    cp "$wz_pico_lib/libwz_capi_pico.so" "$dir/lib-$arm/" || perf_fail "the library of arm $arm did not copy"
}

# recorded_engine <reference.json>: the engine arm W was built on, as the record of its build states it.
recorded_engine() {
    python3 -I -c 'import json, sys; print(json.load(open(sys.argv[1], encoding="utf-8")).get("wz_engine", "unknown"))' \
        "$1" 2>/dev/null || echo unknown
}

# recorded_stdlib <reference.json>: the standard library arm W was built with, as the record of its build states it.
recorded_stdlib() {
    python3 -I -c 'import json, sys; print(json.load(open(sys.argv[1], encoding="utf-8")).get("wz_stdlib", "unknown"))' \
        "$1" 2>/dev/null || echo unknown
}

# The standard library the perf matrix builds the wz library with, as the engine above: PICO_CMP_STDLIB when it names
# one, else the package form. With PICO_CMP_NO_BUILD=1 it is the one the build found records, and a
# PICO_CMP_STDLIB that names another is refused.
wz_stdlib=""
resolve_wz_stdlib() {
    wz_stdlib="$(python3 -I "$root/scripts/host-bench/perf_matrix.py" bench-stdlib ${PICO_CMP_STDLIB:+"$PICO_CMP_STDLIB"})" \
        || perf_fail "the standard library of the wz library did not resolve"
}

stamped_stdlib() {
    wz_stdlib="${1:-unknown}"
    if [ -n "${PICO_CMP_STDLIB:-}" ] && [ "$PICO_CMP_STDLIB" != "$wz_stdlib" ]; then
        echo "pico-compare: PICO_CMP_STDLIB=$PICO_CMP_STDLIB, and the library PICO_CMP_NO_BUILD=1 finds is built $wz_stdlib" >&2
        exit 2
    fi
}

# perf_matrix_wz_arm <dir> <arm> <features>: arm <arm> of the perf matrix, wz-capi-pico on $wz_engine with $wz_stdlib
# and <features> (a comma list, empty for none) over zenoh-pico's preset, built as the size gate builds the case
# of that form, its library in <dir>/lib-<arm> and its headers in <dir>/include-<arm> (perf_matrix.py wz-arm, which
# prints why when it builds nothing).
perf_matrix_wz_arm() {
    local dir="$1" arm="$2" features="$3" why
    shift 3
    python3 -I "$root/scripts/host-bench/perf_matrix.py" wz-arm --out "$dir" --arm "$arm" --engine "$wz_engine" \
        --stdlib "$wz_stdlib" ${features:+--features "$features"} "$@" \
        || perf_fail "arm $arm was not built (perf_matrix.py wz-arm said why above)"
    why="$(limits_header_refusal "$dir/include-$arm/zenoh-pico/config.h")"
    [ -z "$why" ] || perf_fail "arm $arm: $why"
}

# perf_frame_pointers: 1 while the arms and their probes are built with frame pointers in every frame (perf_build), the
# build of a run that names the heap's blocks by site (perf_heap_count), apart from the ones timed and sized.
perf_frame_pointers=0

# perf_probe_build <dir> <arm> <library name> [compiler words...]: the probe against arm <arm>, which finds its library
# beside itself (`$ORIGIN/../lib-<arm>`), so a build made in one place runs where bx lays it (a product, bx RFC 0105).
# With perf_frame_pointers=1 its frames keep their frame pointers too, so the chain reaches the library's first frame.
perf_probe_build() {
    local dir="$1" arm="$2" name="$3"
    local -a kept=()
    shift 3
    if [ "$perf_frame_pointers" = 1 ]; then
        kept=(-fno-omit-frame-pointer)
    fi
    cc -std=gnu11 -O2 ${kept[@]+"${kept[@]}"} "$root/scripts/host-bench/perf_probe.c" -DZENOH_LINUX \
        -I"$dir/include-$arm" "$@" \
        -o "$dir/bin/perf_probe_$arm" -L"$dir/lib-$arm" "-l$name" "-Wl,-rpath,\$ORIGIN/../lib-$arm" -lpthread \
        2>"$dir/build-probe-$arm.log" \
        || perf_fail "perf_probe against arm $arm did not build (see $dir/build-probe-$arm.log)"
}

# perf_wz_probes <dir> <arm> <include>: the probes of a wz arm's three builds (<arm>, <arm>app over the program
# transport, <arm>udp), each built against wz (-DPERF_WZ_ARM) with the zext headers at <include>, those of the tree
# the arm was built from. perf_matrix.py's selftest holds every call and this body to that.
perf_wz_probes() {
    local dir="$1" as="$2" include="$3"
    perf_probe_build "$dir" "$as" wz_capi_pico -DPERF_WZ_ARM -I"$include"
    perf_probe_build "$dir" "${as}app" wz_capi_pico -DPERF_WZ_ARM -DPERF_PROGRAM_TRANSPORT -I"$include"
    perf_probe_build "$dir" "${as}udp" wz_capi_pico -DPERF_WZ_ARM -I"$include"
}

# perf_build <dir>: the arms of the perf matrix built into <dir> (reference.json, lib-<arm>, include-<arm>, bin/),
# or with PICO_CMP_NO_BUILD=1 the ones an earlier build left there, an engine or a standard library other than its
# record's refused; then the line that names the engine and the standard library arm W was built with. With
# perf_frame_pointers=1 every arm and probe keeps its frame pointers (reference and wz-arm --frame-pointers), which
# reference.json says.
perf_build() {
    local dir="$1"
    local -a kept=()
    if [ "$perf_frame_pointers" = 1 ]; then
        kept=(--frame-pointers)
    fi
    if [ "${PICO_CMP_NO_BUILD:-0}" != 1 ]; then
        rm -rf "${dir:?}/bin" "$dir/tree-digest"
        mkdir -p "$dir/bin"
        bash scripts/provision-kconfiglib.sh >"$dir/build-kconfiglib.log" 2>&1 \
            || perf_fail "kconfiglib did not install (see $dir/build-kconfiglib.log)"
        resolve_wz_engine
        resolve_wz_stdlib
        python3 -I "$root/scripts/host-bench/perf_matrix.py" reference --out "$dir" --engine "$wz_engine" \
            --stdlib "$wz_stdlib" ${kept[@]+"${kept[@]}"} >"$dir/build-reference.log" 2>&1 \
            || perf_fail "the zenoh-pico reference did not build (see $dir/build-reference.log)"
        cat "$dir/build-reference.log"
        perf_layout
        echo own >"$dir/run-text-mode"
        perf_matrix_wz_arm "$dir" W "" --first-link ${kept[@]+"${kept[@]}"}
        perf_matrix_wz_arm "$dir" Wapp "$(perf_arm_features Wapp)" --first-link ${kept[@]+"${kept[@]}"}
        perf_matrix_wz_arm "$dir" Wudp "$(perf_arm_features Wudp)" --first-link ${kept[@]+"${kept[@]}"}
        perf_probe_build "$dir" P zenohpico
        perf_wz_probes "$dir" W "$zext_include"
        perf_external_arm "$dir"
        stamp_tree "$dir/tree-digest"
    else
        stamped_tree "$dir/tree-digest" "the arms under $dir"
        stamped_engine "$(recorded_engine "$dir/reference.json")"
        stamped_stdlib "$(recorded_stdlib "$dir/reference.json")"
        stamped_layout "$dir/run-text-mode"
    fi
    echo "pico-compare: arm W on the $(recorded_engine "$dir/reference.json") engine, $(recorded_stdlib "$dir/reference.json")"
}

# perf_src_arms <src> <dir> <W|B>: the arms of the commit whose tree is at <src>, built into <dir> as perf builds them.
# <src> is read only (bx lays a source so), so the build runs in a copy of it, by that tree's own perf_matrix.py
# (reference, wz-arm) on this tree's engine and standard library (perf_matrix.py base_refusal holds arm B to them).
# The probes are this tree's perf_probe.c against each arm's headers, so in a pair the library alone differs. As W
# (bx.toml [actions.perf-head-arms]): arms P, W, Wapp and Wudp, and reference.json. As B ([actions.perf-base-arms]):
# arm W's three builds named B, Bapp and Budp, and base.json, the reference.json of that build with its commit
# ($BX_SOURCE_BASE_COMMIT, else the tree's HEAD).
perf_src_arms() {
    local src="${1:-}" as="${3:-}" dir work stage commit pair from to features tree_include
    [ -d "$src/crates" ] && [ -f "$src/scripts/host-bench/perf_matrix.py" ] \
        || perf_fail "perf-arms: $src holds no tree of this repository"
    case "$as" in
        W) commit="${BX_SOURCE_HEAD_COMMIT:-}" ;;
        B) commit="${BX_SOURCE_BASE_COMMIT:-}" ;;
        *) perf_fail "perf-arms: build the arms as W or B, not '$as'" ;;
    esac
    [ -n "${2:-}" ] || perf_fail "perf-arms names no directory"
    mkdir -p "$2" || perf_fail "$2 cannot be made"
    dir="$(cd "$2" && pwd)"
    src="$(cd "$src" && pwd)"
    commit="${commit:-$(git -C "$src" rev-parse HEAD 2>/dev/null)}"
    [ -n "$commit" ] || perf_fail "perf-arms: the commit of $src is not known (BX_SOURCE_<NAME>_COMMIT, or its HEAD)"
    bench_lock -x
    rm -rf "${dir:?}"/*
    mkdir -p "$dir/bin"
    bash scripts/provision-kconfiglib.sh >"$dir/build-kconfiglib.log" 2>&1 \
        || perf_fail "kconfiglib did not install (see $dir/build-kconfiglib.log)"
    resolve_wz_engine
    resolve_wz_stdlib
    work="$(mktemp -d "${TMPDIR:-/tmp}/perf-arms.XXXXXX")" || perf_fail "no directory for the copy of $src"
    stage="$work/arms"
    { mkdir -p "$work/tree" && cp -R "$src/." "$work/tree/" 2>"$dir/copy.log"; } \
        || perf_fail "the tree at $src did not copy (see $dir/copy.log)"
    chmod -R u+w "$work/tree" || perf_fail "the copy of $src cannot be written"
    abi_derive "$work/tree" || perf_fail "the copy of $src is not built as it lands (said why above)"
    (cd "$work/tree" && python3 -I scripts/host-bench/perf_matrix.py reference --out "$stage" --engine "$wz_engine" \
        --stdlib "$wz_stdlib") >"$dir/build-reference.log" 2>&1 \
        || perf_fail "the reference of $commit did not build (see $dir/build-reference.log)"
    for pair in "W:${as}" "Wapp:${as}app" "Wudp:${as}udp"; do
        from="${pair%%:*}"
        to="${pair##*:}"
        case "$from" in
            Wapp) features=app-transport ;;
            Wudp) features=udp-listen ;;
            *) features="" ;;
        esac
        (cd "$work/tree" && python3 -I scripts/host-bench/perf_matrix.py wz-arm --out "$stage" --arm "$from" \
            --engine "$wz_engine" --stdlib "$wz_stdlib" ${features:+--features "$features"}) \
            >"$dir/build-wz-$to.log" 2>&1 \
            || perf_fail_log "$dir/build-wz-$to.log" "arm $to of $commit did not build (see $dir/build-wz-$to.log)"
        rm -rf "$dir/lib-$to" "$dir/include-$to"
        { mv "$stage/lib-$from" "$dir/lib-$to" && mv "$stage/include-$from" "$dir/include-$to"; } \
            || perf_fail "arm $to did not move into $dir"
    done
    tree_include="$(zext_include_of "$work/tree")" || perf_fail "the tree of $commit has no one zext.h"
    perf_wz_probes "$dir" "$as" "$tree_include"
    # Before arm P's headers leave the stage: a wz-arm build there copies them.
    perf_src_own "$work/tree" "$stage" "$dir" "$as"
    if [ "$as" = W ]; then
        rm -rf "$dir/lib-P" "$dir/include-P"
        { mv "$stage/lib-P" "$dir/lib-P" && mv "$stage/include-P" "$dir/include-P"; } \
            || perf_fail "arm P did not move into $dir"
        perf_probe_build "$dir" P zenohpico
    fi
    python3 -I -c 'import json, sys
record = json.load(open(sys.argv[1], encoding="utf-8"))
record["commit"] = sys.argv[2]
json.dump(record, open(sys.argv[3], "w", encoding="utf-8"), indent=1, sort_keys=True)' \
        "$stage/reference.json" "$commit" "$dir/$([ "$as" = W ] && echo reference || echo base).json" \
        || perf_fail "the record of $commit was not written"
    rm -rf "$work"
    bench_lock -s
    echo "pico-compare: arms $as of $commit on the $wz_engine engine, $wz_stdlib, in $dir"
}

# perf_src_own <tree> <stage> <dir> <W|B>: the arms perf_src_arms built from <tree> (its copy of the source) linked
# again by a trace of their own, by this tree's tools on that tree's compilation: each arm's first link built by
# <tree>'s wz-arm --first-link in <stage>, traced and planned by this tree's lay-out over probes of this tree's
# perf_probe.c, and linked again by <tree>'s wz-arm --run-text. The laid-out libraries go to <dir>/own/lib-<arm>
# beside the ones perf_src_arms built, with copies of <dir>'s probes in <dir>/own/bin, which find them by their $ORIGIN, and
# what laid them out to <dir>/run-text.json. A tree whose wz-arm links no first link, or a host without the tracer,
# has no plan of its own build, which <dir>/run-text.json says, and why: perf_pair then refuses the pair with it.
perf_src_own() {
    local tree="$1" stage="$2" dir="$3" as="$4" pair from to features tree_include
    rm -rf "${dir:?}/own" "$dir/run-text.json"
    if ! grep -q -e '"--first-link"' "$tree/scripts/host-bench/perf_matrix.py" \
        || ! grep -q -e '"--run-text"' "$tree/scripts/host-bench/perf_matrix.py"; then
        perf_layout_said "$dir" "its tree's wz-arm links no first link"
        return 0
    fi
    if ! command -v valgrind >/dev/null 2>&1; then
        perf_layout_said "$dir" "this host has no valgrind, the trace's tool"
        return 0
    fi
    mkdir -p "$stage/bin" "$dir/own/bin"
    for from in W Wapp Wudp; do
        features="$(perf_arm_features "$from")"
        (cd "$tree" && python3 -I scripts/host-bench/perf_matrix.py wz-arm --out "$stage" --arm "$from" \
            --engine "$wz_engine" --stdlib "$wz_stdlib" ${features:+--features "$features"} --first-link) \
            >"$dir/build-first-$from.log" 2>&1 \
            || perf_fail_log "$dir/build-first-$from.log" "the first link of arm $from did not build (see $dir/build-first-$from.log)"
    done
    tree_include="$(zext_include_of "$tree")" || perf_fail "the tree of the first links has no one zext.h"
    perf_wz_probes "$stage" W "$tree_include"
    python3 -I "$root/scripts/host-bench/perf_matrix.py" lay-out --out "$stage" \
        --store "${PICO_CMP_RUN_TEXT_STORE:-$out/run-text-plans}" --client-cpus "$client_cpus" \
        --server-cpus "$server_cpus" \
        || perf_fail "the arms' own run-text lists were not had (perf_matrix.py lay-out said why above)"
    for pair in "W:${as}" "Wapp:${as}app" "Wudp:${as}udp"; do
        from="${pair%%:*}"
        to="${pair##*:}"
        features="$(perf_arm_features "$from")"
        (cd "$tree" && python3 -I scripts/host-bench/perf_matrix.py wz-arm --out "$stage" --arm "$from" \
            --engine "$wz_engine" --stdlib "$wz_stdlib" ${features:+--features "$features"} \
            --run-text "$stage/run-text-$from.ld") >"$dir/build-laid-$to.log" 2>&1 \
            || perf_fail "arm $to was not linked by its own list (see $dir/build-laid-$to.log)"
        mkdir -p "$dir/own/lib-$to"
        { cp "$stage/lib-$from/libwz_capi_pico.so" "$dir/own/lib-$to/" && cp "$stage/run-text-$from.ld" "$dir/own/" \
            && cp "$dir/bin/perf_probe_$to" "$dir/own/bin/"; } \
            || perf_fail "the laid-out arm $to did not copy into $dir/own"
    done
    cp "$stage/run-text.json" "$dir/run-text.json" || perf_fail "the record of the own layout did not copy"
}

# perf_layout_said <dir> <why>: the record of arms that have no plan of their own build, and why.
perf_layout_said() {
    printf '{"layout": "none", "why": "%s"}\n' "$2" >"$1/run-text.json" \
        || perf_fail "the record of the layout of $1 was not written"
}

# perf_lane_words <reps>: what the run and the gate of a matrix are told of its repetitions, into the arrays
# perf_reps_args and perf_lane_args: a count (`--reps N`), or `sequential`, a measured lane's run (`--sequential`: the
# pinned CPUs read quiet first, each cell to where its sequential test stops it), whose gate is `--measured-lane`.
perf_lane_words() {
    perf_lane_args=()
    case "$1" in
        sequential)
            perf_reps_args=(--sequential)
            perf_lane_args=(--measured-lane)
            ;;
        '' | *[!0-9]*) perf_fail "the repetitions are a count or the word sequential, not '$1'" ;;
        *) perf_reps_args=(--reps "$1") ;;
    esac
}

# perf_pair <base> <head> [reps] [sizes]: the matrix over the arms perf_arms left in <head> and arm B perf_base_arms
# left in <base>, in one run, then the gate (its exit), which reports W over B (perf_matrix.py base_report).
perf_pair() {
    local base="${1:-}" head="${2:-}" reps="${3:-3}" sizes="${4:-8,64,1024}" bin run rc layout
    local perf_reps_args perf_lane_args
    perf_lane_words "$reps"
    [ -f "$base/base.json" ] || perf_fail "perf-pair: $base holds no build of the commit before (perf-base-arms)"
    [ -f "$head/reference.json" ] && [ -d "$head/bin" ] || perf_fail "perf-pair: $head holds no build of the arms (perf-arms)"
    base="$(cd "$base" && pwd)"
    head="$(cd "$head" && pwd)"
    bin="$out/perf-pair/bin"
    rm -rf "${bin:?}"
    mkdir -p "$bin"
    # Both sides by the plans of their own builds, or no pair: a side laid out otherwise would read the layout's gain
    # as the step's.
    layout="$(python3 -I "$root/scripts/host-bench/perf_matrix.py" pair-layout "$head/run-text.json" \
        "$base/run-text.json" "$out/perf-pair/run-text.json")" \
        || perf_fail "perf-pair: the two sides are not both laid out by the plans of their own builds (perf_matrix.py pair-layout said why above)"
    [ "$layout" = own ] \
        || perf_fail "perf-pair: perf_matrix.py pair-layout named the layout '$layout', and a pair is read by its sides' own plans alone"
    ln -s "$head/bin/perf_probe_P" "$head"/own/bin/perf_probe_* "$base"/own/bin/perf_probe_B* "$bin"/ \
        || perf_fail "perf-pair: the probes did not link into $bin"
    run="$(bench_run_dir perf-pair)"
    bench_keep_last perf-pair "$run"
    python3 -I "$root/scripts/host-bench/perf_matrix.py" run --bin-dir "$bin" --run "$run" "${perf_reps_args[@]}" \
        --sizes "$sizes" --transports "${PICO_CMP_PERF_TRANSPORTS:-tcp,udp,multicast,program}" \
        --batching "${PICO_CMP_PERF_BATCHING:-off,on}" --workloads "${PICO_CMP_PERF_WORKLOADS:-rtt,thr}" \
        --links "${PICO_CMP_PERF_LINKS:-1,10,limit}" \
        --client-cpus "$client_cpus" --server-cpus "$server_cpus" --pings "${PICO_CMP_PINGS:-20000}" \
        --reference-record "$head/reference.json" --base-record "$base/base.json" \
        --run-text-record "$out/perf-pair/run-text.json"
    rc=$?
    if [ -f "$run/report.txt" ]; then
        cat "$run/report.txt"
    fi
    [ "$rc" -eq 0 ] || return "$rc"
    python3 -I "$root/scripts/host-bench/perf_matrix.py" --gate "$run/perf.json" \
        --table "$root/deploy/pico_perf_ceiling.json" --without-external ${perf_lane_args[@]+"${perf_lane_args[@]}"}
}

# The layout the matrix's wz arms are linked by: the plan of a trace of each arm's own build, which is how the package
# build links its library (docs/design/rss-parity.md section 7, L4-2). PICO_CMP_RUN_TEXT=committed asked for the
# committed list instead, which no Linux build is linked by, and is refused with what is missing. A build leaves its
# layout beside what it built (run-text-mode), and a run with PICO_CMP_NO_BUILD=1 refuses arms laid out otherwise.
perf_layout() {
    case "${PICO_CMP_RUN_TEXT:-own}" in
        own) ;;
        committed) perf_fail "PICO_CMP_RUN_TEXT=committed is refused: no Linux build is linked by the committed list, and each wz arm is linked by the plan of a trace of its own build (leave PICO_CMP_RUN_TEXT unset)" ;;
        *) perf_fail "PICO_CMP_RUN_TEXT=$PICO_CMP_RUN_TEXT is not own, the one layout the wz arms are linked by" ;;
    esac
}

# stamped_layout <file>: perf_layout, then the layout a build PICO_CMP_NO_BUILD=1 reads records in <file> held to it.
stamped_layout() {
    local built
    perf_layout
    built="$(cat "$1" 2>/dev/null || echo unknown)"
    [ "$built" = own ] \
        || perf_fail "the arms PICO_CMP_NO_BUILD=1 finds were laid out by the $built layout, not by the plans of their own builds; build them again without PICO_CMP_NO_BUILD"
}

# perf_build_laid <dir>: perf_build, then each wz arm linked again by the plan of its own trace (perf_matrix.py lay-out,
# which traces only a first link no plan of it is kept for, then wz-arm --run-text, which puts the second link in place
# only where it holds the first link's functions at their sizes), and arm X of a package's profile (perf_package_arm).
# The probes are not built again: the second link exports what the first did, and they load the library from its
# directory.
perf_build_laid() {
    local dir="$1" arm
    [ -z "$package_why" ] || perf_fail "$package_why"
    if [ -n "$package_profile" ] && [ -n "${WZ_PERF_EXTERNAL_LIB:-}" ]; then
        perf_fail "the package of the profile $package_profile and WZ_PERF_EXTERNAL_LIB each name arm X; name one"
    fi
    perf_build "$dir"
    if [ "${PICO_CMP_NO_BUILD:-0}" = 1 ]; then
        [ "$(cat "$dir/package-profile" 2>/dev/null)" = "$package_said" ] \
            || perf_fail "arm X is asked of the package profile '$package_said', and the arms PICO_CMP_NO_BUILD=1 finds were built with arm X of the package profile '$(cat "$dir/package-profile" 2>/dev/null)'"
        return 0
    fi
    echo "$package_said" >"$dir/package-profile"
    # Until every arm is laid out, what lib-<arm> holds is a first link no run may take for this tree's build.
    rm -f "$dir/tree-digest"
    python3 -I "$root/scripts/host-bench/perf_matrix.py" lay-out --out "$dir" \
        --store "${PICO_CMP_RUN_TEXT_STORE:-$out/run-text-plans}" --client-cpus "$client_cpus" \
        --server-cpus "$server_cpus" \
        || perf_fail "the wz arms' own run-text lists were not had (perf_matrix.py lay-out said why above)"
    for arm in W Wapp Wudp; do
        perf_matrix_wz_arm "$dir" "$arm" "$(perf_arm_features "$arm")" --run-text "$dir/run-text-$arm.ld"
    done
    if [ -n "$package_profile" ]; then
        perf_package_arm "$dir"
    fi
    stamp_tree "$dir/tree-digest"
}

# package_plan <work> <first> <include> <planned> <store>: the plan by which the first link <first> of a C library of
# wz's is linked again: arm X's probe built against <first> over the headers of that link's own build in <include>
# (perf_external_arm: zenoh-pico.h and its build's zenoh-pico/config.h, which the build that made <first> has), and the
# plan of one short traced run of it (perf_matrix.py lay-out-external), kept in <store> by its key (run_text.plan_key of
# <first>'s bytes and the trace's words, the config.h among them) and copied to <planned>. <work> holds the zenoh-pico
# reference's record (reference.json) the traced run reads and takes what the steps write. It is the one body of that
# chain: `package-plan` (perf_package_plan) and `perf`'s arm X (perf_package_arm) both run it. A step refused ends
# the run, exit 2, with why.
package_plan() {
    local work="$1" first="$2" include="$3" planned="$4" store="$5"
    rm -f "$work/run-text-X.ld" "$work/run-text-X.json"
    # The trace runs tcp, udp and multicast (perf_matrix.py EXTERNAL_LAID_TRANSPORTS): no probe over the program's
    # transport is asked of it.
    WZ_PERF_EXTERNAL_LIB="$first" WZ_PERF_EXTERNAL_INCLUDE="$include" WZ_PERF_EXTERNAL_NAME="first link" \
        WZ_PERF_EXTERNAL_PROGRAM_ASKED=0 perf_external_arm "$work"
    [ -f "$work/bin/perf_probe_X" ] \
        || perf_fail "the probe did not build against the first link $first (see $work/build-probe-X.log)"
    python3 -I "$root/scripts/host-bench/perf_matrix.py" lay-out-external --out "$work" --store "$store" \
        --client-cpus "$client_cpus" --server-cpus "$server_cpus" \
        || perf_fail "the plan of the first link $first was not had (perf_matrix.py lay-out-external said why above)"
    [ "$planned" -ef "$work/run-text-X.ld" ] || cp "$work/run-text-X.ld" "$planned" \
        || perf_fail "the plan of the first link $first did not copy to $planned"
}

# package_plan_args <word...>: the words of `package-plan` (its usage line above) read into plan_first, plan_include,
# plan_list and plan_store (empty when not named), or why they do not stand in plan_why: each option once and with a
# value, every one but --store named, and each path absolute, as this script runs from the tree's root and not from
# its caller's directory. A profile, a platform or a capability is no word of it: the headers of the first link's own
# build state what that build is.
package_plan_args() {
    local option
    local -A seen=()
    plan_first="" plan_include="" plan_list="" plan_store="" plan_why=""
    while [ "$#" -gt 0 ]; do
        option="$1"
        case "$option" in
            --first-link | --include | --out | --store) ;;
            *) plan_why="'$option' is no word of package-plan (package-plan --first-link LIB --include DIR --out LIST [--store DIR])"; return 0 ;;
        esac
        if [ "$#" -lt 2 ] || [ -z "$2" ]; then
            plan_why="$option names nothing"
            return 0
        fi
        if [ -n "${seen[$option]:-}" ]; then
            plan_why="$option is named twice"
            return 0
        fi
        seen[$option]=1
        case "$option" in
            --first-link) plan_first="$2" ;;
            --include) plan_include="$2" ;;
            --out) plan_list="$2" ;;
            --store) plan_store="$2" ;;
        esac
        case "$2" in
            /*) ;;
            *) plan_why="$option $2 is no absolute path (package-plan runs from the tree's root)"; return 0 ;;
        esac
        shift 2
    done
    for option in --first-link --include --out; do
        if [ -z "${seen[$option]:-}" ]; then
            plan_why="no $option is named (package-plan --first-link LIB --include DIR --out LIST [--store DIR])"
            return 0
        fi
    done
}

# package_plan_input_refusal <first> <include>: why the first link <first> and the headers <include> of its build cannot
# be traced here, or nothing: <first> a file, an ELF of this host's class, byte order and machine (those of the
# interpreter that reads it), as the trace runs it here; <include> zenoh-pico.h beside the zenoh-pico/config.h of that
# build, which the probe is compiled over, so it allocates the structs the library writes.
package_plan_input_refusal() {
    if [ ! -f "$1" ]; then
        echo "the first link $1 is no file (scripts/lib/wz_package.py --first-link builds it)"
    elif [ ! -f "$2/zenoh-pico/config.h" ] || [ ! -f "$2/zenoh-pico.h" ]; then
        echo "$2 holds no zenoh-pico.h beside a zenoh-pico/config.h: --include names the headers of the first link's own build"
    else
        python3 -I -c 'import os, sys
def head(path):
    with open(path, "rb") as stream:
        data = stream.read(20)
    if len(data) < 20 or data[:4] != b"\x7fELF":
        return None
    return data[4], data[5], int.from_bytes(data[18:20], "little" if data[5] == 1 else "big")
try:
    lib, host = head(sys.argv[1]), head(os.path.realpath(sys.executable))
except OSError as why:
    print(f"the first link {sys.argv[1]} does not read: {why}")
    sys.exit(0)
if lib is None:
    print(f"the first link {sys.argv[1]} is no ELF")
elif lib != host:
    print(f"the first link {sys.argv[1]} is an ELF of class {lib[0]}, byte order {lib[1]} and machine {lib[2]}, and "
          f"this host runs class {host[0]}, byte order {host[1]} and machine {host[2]}: its trace runs here")' "$1"
    fi
}

# package_program_asked <include>: 1 when the build whose headers <include> holds carries the program's transport (its
# zenoh-pico/config.h defines ZEXT_FEATURE_APP_TRANSPORT to 1, as wz_config.py states every capability of a build), 0
# when it defines it to 0; nothing, exit 1, when the header does not define it once, which tells neither.
package_program_asked() {
    local said
    said="$(sed -n 's/^[[:space:]]*#[[:space:]]*define[[:space:]]\{1,\}ZEXT_FEATURE_APP_TRANSPORT[[:space:]]\{1,\}\([01]\)[[:space:]]*$/\1/p' \
        "$1/zenoh-pico/config.h" 2>/dev/null)"
    case "$said" in
        0 | 1) echo "$said" ;;
        *) return 1 ;;
    esac
}

# package_plan_reference: the zenoh-pico reference whose record (reference.json) the traced run of package-plan reads,
# built in target/pico-compare/package-plan/reference as `perf` builds it, on the engine and with the standard library
# resolved for this tree (bench_build makes it once a tree).
package_plan_reference() {
    local dir="$out/package-plan/reference"
    resolve_wz_engine
    resolve_wz_stdlib
    rm -rf "$dir"
    mkdir -p "$dir" || perf_fail "$dir cannot be made"
    python3 -I "$root/scripts/host-bench/perf_matrix.py" reference --out "$dir" --engine "$wz_engine" \
        --stdlib "$wz_stdlib" >"$dir/build-reference.log" 2>&1 \
        || perf_fail_log "$dir/build-reference.log" "the zenoh-pico reference did not build (see $dir/build-reference.log)"
}

# perf_package_plan <word...>: `package-plan`, package_plan over the words package_plan_args reads, on this host, in a
# directory of this run's own beside the reference package_plan_reference built, the plans kept in --store, else in
# PICO_CMP_RUN_TEXT_STORE, else in run-text-plans beside the list. The last line names the plan written.
perf_package_plan() {
    local work why store
    package_plan_args "$@"
    [ -z "$plan_why" ] || perf_fail "package-plan: $plan_why"
    why="$(package_plan_input_refusal "$plan_first" "$plan_include")"
    [ -z "$why" ] || perf_fail "package-plan: $why"
    mkdir -p "$(dirname "$plan_list")" || perf_fail "package-plan: the directory of $plan_list cannot be made"
    store="${plan_store:-${PICO_CMP_RUN_TEXT_STORE:-$(dirname "$plan_list")/run-text-plans}}"
    bench_build package-plan-reference package_plan_reference
    work="$out/package-plan/run-$$"
    rm -rf "$work"
    mkdir -p "$work/bin" || perf_fail "package-plan: $work cannot be made"
    cp "$out/package-plan/reference/reference.json" "$work/" \
        || perf_fail "package-plan: the reference's record did not copy into $work"
    package_plan "$work" "$plan_first" "$plan_include" "$plan_list" "$store"
    rm -rf "$work"
    echo "pico-compare: the plan of the first link $plan_first: $plan_list"
}

# perf_package_arm <dir>: arm X, the pico library of a package of wz's (scripts/lib/wz_package.py) built by
# the profile package_read read for PICO_CMP_PACKAGE_PLATFORM (linux-x86_64-glibc when unset) and laid out by a
# plan of its own run, as a package's library is: the package's first link (--first-link, kept with its symbols
# in <dir>/first-X), the headers of that profile's build (perf_matrix.py package-include, <dir>/include-X), its plan
# over them (package_plan, the body of `package-plan`), then the package built again and linked by
# that plan (--run-text), which packages the first link where the plan does not lay the second out and says which it
# packaged, and why, in <dir>/package-X-layout.json. Arm X is then that package's library, its probe built
# against it again. Its cells stand beside P's and W's in the run; no table of the repository judges arm X (the
# gate's W/X rows are WZ_PERF_EXTERNAL_TABLE's).
perf_package_arm() {
    local dir="$1" profile="$package_profile" platform="${PICO_CMP_PACKAGE_PLATFORM:-linux-x86_64-glibc}" first laid why
    local asked
    first="$dir/first-X"
    laid="$dir/package-X"
    rm -rf "$first" "$dir/package-X-first" "$laid" "$dir/package-X-layout.json" "$dir/run-text-X.ld" \
        "$dir/run-text-X.json"
    python3 "$root/scripts/lib/wz_package.py" --platform "$platform" --artifact capi-pico "${package_named[@]}" \
        --first-link "$first" --out "$dir/package-X-first" >"$dir/build-package-X-first.log" 2>&1 \
        || perf_fail_log "$dir/build-package-X-first.log" \
            "the first link of the profile $profile's package did not build (see $dir/build-package-X-first.log)"
    python3 -I "$root/scripts/host-bench/perf_matrix.py" package-include --out "$dir" "${package_named[@]}" \
        || perf_fail "arm X's headers of the profile $profile were not had (perf_matrix.py package-include said why above)"
    why="$(package_plan_input_refusal "$first/libwz_capi_pico.so" "$dir/include-X")"
    [ -z "$why" ] || perf_fail "$why"
    package_plan "$dir" "$first/libwz_capi_pico.so" "$dir/include-X" "$dir/run-text-X.ld" \
        "${PICO_CMP_RUN_TEXT_STORE:-$out/run-text-plans}"
    python3 "$root/scripts/lib/wz_package.py" --platform "$platform" --artifact capi-pico "${package_named[@]}" \
        --run-text "$dir/run-text-X.ld" --run-text-record "$dir/package-X-layout.json" --out "$laid" \
        >"$dir/build-package-X.log" 2>&1 \
        || perf_fail_log "$dir/build-package-X.log" \
            "the profile $profile's package linked by its list did not build (see $dir/build-package-X.log)"
    # The package carries the program's transport where its build turns app-transport on, and the reserve cells read
    # a listener over it: arm X is then given its probe over that transport too, as its headers say.
    asked="$(package_program_asked "$dir/include-X")" \
        || perf_fail "$dir/include-X/zenoh-pico/config.h does not define ZEXT_FEATURE_APP_TRANSPORT to 0 or 1 once, so whether arm X's probe runs over the program's transport is not read"
    export WZ_PERF_EXTERNAL_PROGRAM_ASKED="$asked"
    export WZ_PERF_EXTERNAL_LIB="$laid/lib/libwz_capi_pico.so" WZ_PERF_EXTERNAL_INCLUDE="$dir/include-X" \
        WZ_PERF_EXTERNAL_NAME="package-$profile"
    perf_external_arm "$dir"
    [ -f "$dir/bin/perf_probe_X" ] \
        || perf_fail "arm X's probe did not build against the package (see $dir/build-probe-X.log)"
    echo "pico-compare: arm X is the package of the profile $package_said; what it packaged:"
    cat "$dir/package-X-layout.json"
}

# perf_arm_features <arm>: the capabilities perf_build builds wz arm <arm> with over zenoh-pico's preset.
perf_arm_features() {
    case "$1" in
        Wapp) echo app-transport ;;
        Wudp) echo udp-listen ;;
        *) echo "" ;;
    esac
}

# run_text_verdict <exit>: what an exit of perf_matrix.py run-text-check says of the run-text list against arm W's
# build: held (0), stale (1: a list made from the trace of an older build, which places less of this one), refused
# (2: an input was refused, and nothing tells whether it holds) or unlaid (3: a build the list does not lay out,
# as one with the standard library, or an empty list).
run_text_verdict() {
    case "$1" in
        0) echo held ;;
        1) echo stale ;;
        3) echo unlaid ;;
        *) echo refused ;;
    esac
}

# perf_matrix [reps] [sizes]: build the arms (unless PICO_CMP_NO_BUILD=1), run the matrix and judge the run. The
# cells can be narrowed with PICO_CMP_PERF_TRANSPORTS, PICO_CMP_PERF_BATCHING and PICO_CMP_PERF_WORKLOADS (comma
# lists of perf_matrix.py's words; `reserve` adds the reserve cells, at the links PICO_CMP_PERF_LINKS names, run
# --links), to the cells PICO_CMP_PERF_CELLS names (tcp/on/thr/64,...; run --cells) or to
# the cells an earlier run's perf.json PICO_CMP_PERF_ONLY_DEBTS names did not win (run --only-debts, which ends
# without a run, exit 0, when none is owed), and a cell's length set with PICO_CMP_PERF_WARMUP_MS and
# PICO_CMP_PERF_WINDOW_S (perf_matrix.py's own when unset; changed only on a `perf_matrix.py lengths` reading that
# moves no verdict); the pinning is parity's (pin_sides above). The exit is the gate's (docs/pico-perf-matrix.md section 5): 0 every row held, 1 a row failed, 2 an input refused,
# 3 nothing failed but a row, or arm X when the environment names it, was not measured; a run that did not
# finish exits as before, 2 when it measured nothing.
perf_matrix() {
    local reps="${1:-3}" sizes="${2:-8,64,1024}" dir="$out/perf" run rc
    local external_args=() gate_args=() held=0 arm list perf_reps_args perf_lane_args layout_args
    perf_lane_words "$reps"
    bench_build_locked perf_build_laid "$dir"
    # Every cell's rss, and the resident text of a PERF_SMAPS=1 run, read the wz arms' text as the plan laid it out:
    # a plan made from the trace of another build leaves this one's run spread over the text, so it is not measured.
    for arm in W Wapp Wudp; do
        list="$dir/run-text-$arm.ld"
        held=0
        python3 -I "$root/scripts/host-bench/perf_matrix.py" run-text-check "$dir/lib-$arm/libwz_capi_pico.so" \
            "$list" || held=$?
        case "$(run_text_verdict "$held")" in
            stale) perf_fail "arm $arm is laid out by a plan of another build ($list); build the arms again (without PICO_CMP_NO_BUILD), which lays each out by a trace of its own build" ;;
            refused) perf_fail "whether the plan $list lays out arm $arm's build was not read (perf_matrix.py run-text-check said why)" ;;
        esac
    done
    layout_args=(--run-text-record "$dir/run-text.json")
    if [ -f "$dir/external.json" ]; then
        external_args=(--external-record "$dir/external.json")
    fi
    run="$(bench_run_dir perf)"
    bench_keep_last perf "$run"
    python3 -I "$root/scripts/host-bench/perf_matrix.py" run --bin-dir "$dir/bin" --run "$run" "${perf_reps_args[@]}" \
        --sizes "$sizes" --transports "${PICO_CMP_PERF_TRANSPORTS:-tcp,udp,multicast,program}" \
        --batching "${PICO_CMP_PERF_BATCHING:-off,on}" --workloads "${PICO_CMP_PERF_WORKLOADS:-rtt,thr}" \
        --links "${PICO_CMP_PERF_LINKS:-1,10,limit}" \
        --client-cpus "$client_cpus" --server-cpus "$server_cpus" \
        --pings "${PICO_CMP_PINGS:-20000}" ${PICO_CMP_PERF_WARMUP_MS:+--warmup-ms "$PICO_CMP_PERF_WARMUP_MS"} \
        ${PICO_CMP_PERF_WINDOW_S:+--window-s "$PICO_CMP_PERF_WINDOW_S"} --reference-record "$dir/reference.json" \
        ${PICO_CMP_PERF_CELLS:+--cells "$PICO_CMP_PERF_CELLS"} \
        ${PICO_CMP_PERF_ONLY_DEBTS:+--only-debts "$PICO_CMP_PERF_ONLY_DEBTS"} ${external_args[@]+"${external_args[@]}"} \
        ${layout_args[@]+"${layout_args[@]}"}
    rc=$?
    if [ -f "$run/report.txt" ]; then
        cat "$run/report.txt"
    fi
    if [ "$rc" -ne 0 ]; then
        return "$rc"
    fi
    # A run asked for the debts of one that owes none measures nothing and leaves no result to judge.
    [ -f "$run/perf.json" ] || return 0
    # The question of a run is W over P, and W over X too when the environment names the external library: with
    # the library unset the gate still prints that arm X was not measured, and does not count it.
    if [ -z "${WZ_PERF_EXTERNAL_LIB:-}" ]; then
        gate_args=(--without-external)
    fi
    python3 -I "$root/scripts/host-bench/perf_matrix.py" --gate "$run/perf.json" \
        --table "$root/deploy/pico_perf_ceiling.json" ${gate_args[@]+"${gate_args[@]}"} \
        ${perf_lane_args[@]+"${perf_lane_args[@]}"}
}

# perf_text_faults: the functions whose native run faulted a page of a wz arm's code in outside the code its run-text
# list laid out (docs/size/win-budget/rss.md section 5.4): a path a probe takes only at its own pace (a wait that
# ends at its bound, a send that meets a full stream, a peer already gone), which the callgrind trace of `run-text`
# and of the own layout runs too slowly to take. The arms are built and laid out as `perf` builds them
# (perf_build_laid); every cell of arm W runs once, at the measured run's pace and length, with each probe under
# perf's record of its page faults (perf_matrix.py run --fault-trace: nothing judges the figures); then each library's
# faults are read from the profiles of the cells that loaded it (scripts/lib/text_faults.py report): lib-W of tcp and
# multicast, lib-Wudp of udp, lib-Wapp of program. PICO_CMP_FAULT_ADD=1, which appended them to the committed list, is
# refused: no Linux build is linked by it, and a plan is made again by the trace of each arm's own build. The exit is 2
# when an input was refused, else 1 when a function outside a library's run faulted, else 0 when a profile named a
# library's code, else 3.
perf_text_faults() {
    local dir="$out/perf" trace pair transport profile held verdict=3 profiles
    [ "${PICO_CMP_FAULT_ADD:-0}" = 0 ] \
        || perf_fail "PICO_CMP_FAULT_ADD=1 is refused: it widened the committed list, which no Linux build is linked by; each wz arm is linked by the plan of a trace of its own build"
    bench_build_locked perf_build_laid "$dir"
    trace="$out/perf-runs/faults-$(date -u +%Y%m%dT%H%M%S)-$$"
    python3 -I "$root/scripts/host-bench/perf_matrix.py" run --bin-dir "$dir/bin" --run "$trace/run" --reps 1 \
        --sizes "${PICO_CMP_FAULT_SIZES:-8,64,1024}" --transports tcp,udp,multicast,program --batching off,on \
        --workloads rtt,thr --client-cpus "$client_cpus" --server-cpus "$server_cpus" \
        --pings "${PICO_CMP_PINGS:-20000}" --reference-record "$dir/reference.json" --arms W \
        --fault-trace "$trace/profiles" \
        || perf_fail "the run under the fault record was refused (perf_matrix.py run said why above)"
    for pair in "W:tcp multicast" "Wudp:udp" "Wapp:program"; do
        profiles=()
        for transport in ${pair#*:}; do
            for profile in "$trace/profiles"/r*-W-"$transport"-*; do
                [ -e "$profile" ] && profiles+=("$profile")
            done
        done
        if [ "${#profiles[@]}" -eq 0 ]; then
            echo "pico-compare: no fault profile of the cells of lib-${pair%%:*} under $trace/profiles"
            continue
        fi
        echo "pico-compare: lib-${pair%%:*} (${pair#*:})"
        held=0
        python3 -I "$root/scripts/lib/text_faults.py" report "$dir/lib-${pair%%:*}/libwz_capi_pico.so" \
            "${profiles[@]}" || held=$?
        case "$held" in
            0) if [ "$verdict" -eq 3 ]; then verdict=0; fi ;;
            1) if [ "$verdict" -ne 2 ]; then verdict=1; fi ;;
            3) ;;
            *) verdict=2 ;;
        esac
    done
    return "$verdict"
}

# perf_heap_count [sizes]: the heap blocks each side of a cell obtained per message of its role's window, for every
# cell of arms P and W. Each probe runs with the heap shim preloaded (perf_matrix.py run --heap-shim), which counts
# the blocks of the C library's allocator, the one both libraries allocate through, so the two arms are counted by
# the same code; the shim's cost is in the timed figures, so nothing judges them. The cells can be narrowed with
# PICO_CMP_PERF_TRANSPORTS, PICO_CMP_PERF_BATCHING and PICO_CMP_PERF_WORKLOADS, as `perf` narrows them. With
# PICO_CMP_HEAP_SITES=1 the shim writes where each block came from (run --heap-sites), and the heap each role held as
# it ended is then printed by the function that obtained it (perf_matrix.py heap-sites); PICO_CMP_HEAP_WHOLE=<bytes>
# names each block of that size by every frame as well (heap-sites --whole). The shim names a block's callers by the
# chain of frame pointers (heap_peak.c), so a run with sites builds the arms and their probes with them, as perf
# builds them otherwise and not laid out, in a directory of their own (perf-sites), apart from the ones timed and
# sized, and the shim with them too.
perf_heap_count() {
    local sizes="${1:-8,64,1024}" dir="$out/perf" counted rc=0 sites_rc=0
    local -a sites_args=() whole_args=()
    if [ "${PICO_CMP_HEAP_SITES:-0}" = 1 ]; then
        sites_args=(--heap-sites)
        dir="$out/perf-sites"
        perf_frame_pointers=1
    fi
    if [ -n "${PICO_CMP_HEAP_WHOLE:-}" ]; then
        whole_args=(--whole "$PICO_CMP_HEAP_WHOLE")
    fi
    if [ "$perf_frame_pointers" = 1 ]; then
        bench_build_locked perf_build "$dir"
    else
        bench_build_locked perf_build_laid "$dir"
    fi
    counted="$out/perf-runs/heap-$(date -u +%Y%m%dT%H%M%S)-$$"
    mkdir -p "$counted"
    cc -O2 -fno-omit-frame-pointer -shared -fPIC -o "$counted/heap_peak.so" "$root/scripts/host-bench/heap_peak.c" \
        2>"$counted/build-heap-shim.log" \
        || perf_fail "the heap shim did not build (see $counted/build-heap-shim.log)"
    python3 -I "$root/scripts/host-bench/perf_matrix.py" run --bin-dir "$dir/bin" --run "$counted/run" --reps 1 \
        --sizes "$sizes" --transports "${PICO_CMP_PERF_TRANSPORTS:-tcp,udp,multicast,program}" \
        --batching "${PICO_CMP_PERF_BATCHING:-off,on}" --workloads "${PICO_CMP_PERF_WORKLOADS:-rtt,thr}" \
        --links "${PICO_CMP_PERF_LINKS:-1,10,limit}" \
        --client-cpus "$client_cpus" --server-cpus "$server_cpus" --pings "${PICO_CMP_PINGS:-20000}" \
        --reference-record "$dir/reference.json" --arms P,W --heap-shim "$counted/heap_peak.so" \
        ${sites_args[@]+"${sites_args[@]}"} || rc=$?
    if [ "${#sites_args[@]}" -gt 0 ]; then
        python3 -I "$root/scripts/host-bench/perf_matrix.py" heap-sites "$counted/run" "$dir" \
            ${whole_args[@]+"${whole_args[@]}"} || sites_rc=$?
        if [ "$rc" -eq 0 ]; then
            rc="$sites_rc"
        fi
    fi
    return "$rc"
}

# batch_probe_build <dir> <arm> <library name> [compiler words...]: the batch probe against an arm's library and
# headers, as perf_probe_build builds the performance probe.
batch_probe_build() {
    local dir="$1" arm="$2" name="$3"
    shift 3
    cc -std=gnu11 -O2 "$root/scripts/host-bench/batch_probe.c" -DZENOH_LINUX -I"$dir/include-$arm" "$@" \
        -o "$dir/bin/batch_probe_$arm" -L"$dir/lib-$arm" "-l$name" "-Wl,-rpath,$dir/lib-$arm" -lpthread \
        2>"$dir/build-probe-$arm.log" \
        || perf_fail "batch_probe against arm $arm did not build (see $dir/build-probe-$arm.log)"
}

# batch_control [sizes] [count]: build the arms (unless PICO_CMP_NO_BUILD=1) and run the batch size cells. Arm P is
# zenoh-pico built as the same build once per size, arm W one wz-capi-pico build with the document door, which each
# session of the run is handed its size through. The exit is batch_control.py's.
batch_control() {
    local sizes="${1:-512,2048,8192}" count="${2:-1200}" dir="$out/batch" run size
    local list=()
    IFS=, read -r -a list <<<"$sizes"
    if [ "${PICO_CMP_NO_BUILD:-0}" != 1 ]; then
        bench_build_locked batch_build_arms
    else
        stamped_tree "$dir/tree-digest" "the arms under $dir"
        stamped_engine "$(recorded_engine "$dir/reference.json")"
    fi
    run="$(bench_run_dir batch)"
    bench_keep_last batch "$run"
    python3 -I "$root/scripts/host-bench/batch_control.py" run --bin-dir "$dir/bin" --lib-dir "$dir" --run "$run" \
        --sizes "$sizes" --count "$count"
}

# batch_build_arms: batch_control's arms built afresh under its dir; it reads batch_control's dir, sizes and list.
batch_build_arms() {
    local size
    rm -rf "${dir:?}/bin" "$dir/tree-digest"
    mkdir -p "$dir/bin"
    bash scripts/provision-kconfiglib.sh >"$dir/build-kconfiglib.log" 2>&1 \
        || perf_fail "kconfiglib did not install (see $dir/build-kconfiglib.log)"
    resolve_wz_engine
    python3 -I "$root/scripts/host-bench/batch_control.py" reference --out "$dir" --engine "$wz_engine" \
        --sizes "$sizes" >"$dir/build-reference.log" 2>&1 \
        || perf_fail "the zenoh-pico builds did not finish (see $dir/build-reference.log)"
    cat "$dir/build-reference.log"
    perf_wz_arm "$dir" W config-document
    for size in "${list[@]}"; do
        batch_probe_build "$dir" "P$size" zenohpico
    done
    batch_probe_build "$dir" W wz_capi_pico -DBATCH_PROBE_DOCUMENT -I"$zext_include"
    stamp_tree "$dir/tree-digest"
}

# ── fanin: several publishers of large samples to one subscriber ──────────────────────────────────────────────
#
# fanin [rounds] [publishers] [size] [hz] [seconds] [block|drop] [pairs]: wz_fanin built for each arm the pairs name
# (parity_build_rust_arm: P upstream's zenoh, W the family), then scripts/host-bench/fanin.py over TCP loopback on
# this host. With PICO_CMP_NO_BUILD=1 the programs a previous fanin built are run again.
fanin_build() {
    local dir="$1" arm
    shift
    rm -rf "$dir"
    mkdir -p "$dir/bin"
    bash scripts/provision-kconfiglib.sh >"$dir/build-kconfiglib.log" 2>&1 \
        || parity_fail "kconfiglib did not install (see $dir/build-kconfiglib.log)"
    for arm in "$@"; do
        parity_build_rust_arm "$dir" "$arm" wz_fanin
    done
    stamp_tree "$dir/tree-digest"
}

# fanin_arms <pairs>: the arms the comma-separated pairs name, in the order P W.
fanin_arms() {
    local arm
    for arm in P W; do
        [[ "$1" != *"$arm"* ]] || printf '%s\n' "$arm"
    done
}

fanin() {
    local rounds="${1:-4}" pubs="${2:-3}" size="${3:-4000000}" hz="${4:-20}" seconds="${5:-10}" cc="${6:-block}"
    local pairs="${7:-PP,WW}"
    local dir="$out/fanin" run rc arm arms=()
    mapfile -t arms < <(fanin_arms "$pairs")
    if [ "${PICO_CMP_NO_BUILD:-0}" = 1 ]; then
        stamped_tree "$dir/tree-digest" "the programs under $dir"
        for arm in "${arms[@]}"; do
            [ -x "$dir/bin/wz_fanin_$arm" ] \
                || parity_fail "PICO_CMP_NO_BUILD=1 and no wz_fanin_$arm of an earlier fanin under $dir/bin"
        done
        PARITY_REFERENCE="(not rebuilt)" PARITY_IMAGE="(not rebuilt)" PARITY_NOTES="programs of an earlier fanin build"
    else
        bench_build_locked fanin_build "$dir" "${arms[@]}"
        PARITY_REFERENCE="zenoh-$(sed -n 's/^UPSTREAM_VERSION = "\([^"]*\)".*/\1/p' scripts/lib/upstream_feature_census.py)"
        PARITY_IMAGE="wz-zenoh_defconfig"
        PARITY_NOTES="arms=${arms[*]}: P upstream's zenoh, W the family"
    fi
    run="$(bench_run_dir fanin)"
    bench_keep_last fanin "$run"
    python3 -I "$root/scripts/host-bench/fanin.py" --bin-dir "$dir/bin" --run "$run" --rounds "$rounds" \
        --publishers "$pubs" --size "$size" --hz "$hz" --seconds "$seconds" --cc "$cc" --pairs "$pairs"
    rc=$?
    [ -d "$run" ] || parity_fail "the rounds did not start (fanin.py exit $rc)"
    {
        echo "run=${run##*/}"
        echo "family=fanin"
        echo "tree=$(git rev-parse HEAD)"
        echo "host=$(hostname)"
        echo "kernel=$(uname -r)"
        echo "cpu=$(sed -n 's/^model name[[:space:]]*: //p' /proc/cpuinfo | head -1)"
        echo "threads=$(nproc)"
        echo "rustc=$(cd crates && rustc -V)"
        echo "rounds=$rounds of each pair, alternating; pairs=$pairs publishers=$pubs size=$size hz=$hz seconds=$seconds cc=$cc"
        echo "reference=$PARITY_REFERENCE image=$PARITY_IMAGE"
        echo "$PARITY_NOTES"
        echo "fanin_exit=$rc"
    } >"$run/record.txt"
    echo "pico-compare: fanin run $run (report.txt, rounds.jsonl, record.txt)"
    return "$rc"
}

# selftest: the helpers the runs lean on, read on this host with no library built and no CPU pinned; one line
# each, and exit 0 when every one holds, 1 when one does not.
selftest_failed=0
selftest_check() {
    if [ "$2" = "$3" ]; then
        echo "  ok   $1"
    else
        echo "  FAIL $1: $2, not $3"
        selftest_failed=1
    fi
}
# selftest_abi_rows <tree> <block>: the names a block of <tree>'s generated capability table lists, the live ones
# (capabilities) or the retired ones (retired_capabilities).
selftest_abi_rows() {
    sed -n "/^$2! {/,/^}/s/^ *[0-9][0-9]* \"\\(.*\\)\"$/\\1/p" "$1/crates/wz-capi-pico/src/capabilities_generated.rs"
}
# selftest_abi_sum <tree>: one digest of every file <tree> holds outside its scripts.
selftest_abi_sum() {
    (cd "$1" && find crates deploy docs -type f -print0 | sort -z | xargs -0 sha256sum) | sha256sum | cut -d' ' -f1
}
# selftest_abi_lay <tree>: this tree's register, catalogs, generated files and abi_register.py in <tree>, no pending
# record among them.
selftest_abi_lay() {
    local path
    rm -rf "$1"
    mkdir -p "$1/scripts" "$1/docs/abi/pending"
    cp -R "$root/scripts/lib" "$1/scripts/lib" || return 1
    for path in deploy/wz-config.toml docs/abi/capi-pico/register.toml docs/abi/capi-c/register.toml \
        crates/wz-capi-c/include/wz_capi_c.h crates/wz-capi-c/include/wz_capi_c_revision.h \
        crates/wz-capi-c/src/revision_generated.rs "${zext_include#"$root"/}/zext/revision.h" \
        crates/wz-capi-pico/src/revision_generated.rs crates/wz-capi-pico/src/capabilities_generated.rs; do
        mkdir -p "$1/${path%/*}" && cp "$root/$path" "$1/$path" || return 1
    done
}
# selftest_abi_derive <dir>: abi_derive on a copy of this tree's ABI register in <dir>, with a pending record that
# retires the first capability the generated table lists live, as a lane that retires one commits it.
selftest_abi_derive() {
    local tree="$1/abi-tree" cap held before
    selftest_abi_lay "$tree" || { selftest_check "abi_derive: the copy of the register is laid" no yes; return; }
    cap="$(selftest_abi_rows "$tree" capabilities | head -n 1)"
    printf '%s\n' "summary = '''" "Every build holds what $cap chose; the capability is retired." "'''" \
        'change = "break"' "reason = '''" "The capability chooses nothing." "'''" 'approved_by = "the owner"' \
        "retires = [\"$cap\"]" >"$tree/docs/abi/pending/retire-one.toml"
    # The red of a lane built as committed: the table still lists the capability live, and a build that turns
    # capability-query on refuses its cfg once the crate no longer declares the feature.
    selftest_check "abi_derive: as committed, the table a build compiles lists live the capability a pending record retires" \
        "$(selftest_abi_rows "$tree" capabilities | grep -cxF -- "$cap")/$(selftest_abi_rows "$tree" retired_capabilities | grep -cxF -- "$cap")" \
        "1/0"
    held="$(abi_derive "$tree"; echo "rc=$?")"
    selftest_check "abi_derive: the record numbered as a verification numbers it, the table lists it retired, not live" \
        "$(selftest_abi_rows "$tree" capabilities | grep -cxF -- "$cap")/$(selftest_abi_rows "$tree" retired_capabilities | grep -cxF -- "$cap")/$(grep -c "its pending ABI records (retire-one) numbered" <<<"$held")/$(tail -n 1 <<<"$held")" \
        "0/1/1/rc=0"
    before="$(selftest_abi_sum "$tree")"
    held="$(abi_derive "$tree"; echo "rc=$?")"
    selftest_check "abi_derive: a tree numbered once is numbered again to the same files" \
        "$(selftest_abi_sum "$tree")/$(tail -n 1 <<<"$held")" "$before/rc=0"
    selftest_abi_lay "$tree"
    before="$(selftest_abi_sum "$tree")"
    selftest_check "abi_derive: a tree with no pending record is left as it is, and nothing is said" \
        "$(abi_derive "$tree"; echo "rc=$?")/$(selftest_abi_sum "$tree")" "rc=0/$before"
    printf '%s\n' "summary = '''" "A capability nobody numbered is retired." "'''" 'change = "break"' "reason = '''" \
        "It was never there." "'''" 'approved_by = "the owner"' 'retires = ["no-such-capability"]' \
        >"$tree/docs/abi/pending/retire-none.toml"
    before="$(selftest_abi_sum "$tree")"
    held="$(abi_derive "$tree"; echo "rc=$?")"
    case "$held" in
        *"(retire-none) were not numbered: "*"retires no-such-capability, which the register never numbered"*"rc=1") held=refused ;;
    esac
    selftest_check "abi_derive: a record the register refuses is said, returns 1 and changes no file" \
        "$held/$(selftest_abi_sum "$tree")" "refused/$before"
    mkdir -p "$1/no-register"
    selftest_check "abi_derive: a tree from before the register is left as it is" \
        "$(abi_derive "$1/no-register"; echo "rc=$?")" "rc=0"
    rm -rf "$tree" "$1/no-register"
}
# What opprofile does with an operation by the transport the run is over (A GROUP'S RECORDS), bench_transport left as
# the last read set it.
selftest_group_ops() {
    local op held
    bench_transport=multicast
    for op in put get declare-recv none; do
        if opprofile_takes "$op"; then held=taken; else held=refused; fi
        selftest_check "opprofile_takes: over a group $op is measured" "$held" taken
    done
    for op in open declare-sub declare-pub declare-qbl put-batched adv-put; do
        if opprofile_takes "$op"; then held=taken; else held=refused; fi
        selftest_check "opprofile_takes: over a group $op is refused" "$held" refused
    done
    if opprofile_queryable_alone get; then held=alone; else held=both; fi
    selftest_check "opprofile_queryable_alone: over a group a get's queryable is counted alone" "$held" alone
    if opprofile_queryable_alone declare-recv; then held=alone; else held=both; fi
    selftest_check "opprofile_queryable_alone: over a group a received declaration is the op role's" "$held" both
    selftest_check "opprofile_get_link: over a group no relay lies in a get's link" "$(opprofile_get_link)" \
        "none (a group; the queryable alone is counted)"
    held="$(unset PICO_CMP_OPPROF_READ_P PICO_CMP_OPPROF_THREAD_TURN_P
        echo "$(opprofile_executor_fn read P)/$(opprofile_thread_turn P)")"
    selftest_check "opprofile_read_task: over a group zenoh-pico's read is its multicast task" "$held" \
        _zp_multicast_read_task_fn/_zp_multicast_read_task_fn
    bench_transport=tcp
    for op in open declare-sub get put-batched adv-put; do
        if opprofile_takes "$op"; then held=taken; else held=refused; fi
        selftest_check "opprofile_takes: over tcp $op is measured" "$held" taken
    done
    selftest_check "opprofile_seconds: an open has a span of its own, any other operation the run's" \
        "$(unset PICO_CMP_OPPROF_SECONDS PICO_CMP_OPPROF_OPEN_SECONDS
            echo "$(opprofile_seconds open)/$(opprofile_seconds put)")" 180/20
    selftest_check "opprofile_seconds: a span given for every operation is the open's too" \
        "$(unset PICO_CMP_OPPROF_OPEN_SECONDS
            PICO_CMP_OPPROF_SECONDS=40
            echo "$(opprofile_seconds open)/$(opprofile_seconds put)")" 40/40
    selftest_check "opprofile_seconds: an open's own span is the open's alone" \
        "$(PICO_CMP_OPPROF_SECONDS=40
            PICO_CMP_OPPROF_OPEN_SECONDS=240
            echo "$(opprofile_seconds open)/$(opprofile_seconds put)")" 240/40
    if opprofile_takes ping; then held=taken; else held=refused; fi
    selftest_check "opprofile_takes: an operation op_probe has not is refused" "$held" refused
    if (OPPROF_BASE="" package_profile=""; opprofile_takes step); then held=taken; else held=refused; fi
    selftest_check "opprofile_takes: a step is refused where the programs are not built over zext.h" "$held" refused
    if (OPPROF_BASE=c package_profile=p; opprofile_takes step); then held=taken; else held=refused; fi
    selftest_check "opprofile_takes: over tcp a pair of a package measures a step" "$held" taken
    held="$(OPPROF_BASE=c package_profile=p PICO_CMP_TRANSPORT=tcp
        opcount_over_zext && echo "${zext_defines[*]}"
        PICO_CMP_TRANSPORT=program
        opcount_over_zext && echo "${zext_defines[*]}")"
    selftest_check "opcount_over_zext: only a run over the program's transport builds it in" "$held" \
        "$(printf '%s\n' -DBENCH_ZEXT "-DBENCH_ZEXT -DBENCH_PROGRAM_TRANSPORT")"
    bench_transport=program
    for op in put put-step step none put-batched pair-put pair-steps; do
        if opprofile_takes "$op"; then held=taken; else held=refused; fi
        selftest_check "opprofile_takes: over the program's transport $op is measured" "$held" taken
    done
    selftest_check "opprofile_collects: each half of the pair's operation is counted in its own function" \
        "$(opprofile_collects pair-put)/$(opprofile_collects pair-steps)/$(opprofile_collects put)" "np_puts*/np_steps*/"
    for op in get open declare-recv adv-put; do
        if opprofile_takes "$op"; then held=taken; else held=refused; fi
        selftest_check "opprofile_takes: over the program's transport $op is refused" "$held" refused
    done
    held="$(bench_ends 7; echo "${LISTEN_END[*]}/${SEND_END[*]}")"
    selftest_check "bench_ends: over the program's transport both ends name one stream" "$held" \
        "-l tcp/127.0.0.1:7 -T wz-bench-$$-7/-e tcp/127.0.0.1:7 -T wz-bench-$$-7"
    if (OPPROF_BASE="" package_profile=p; bench_transport_ok >/dev/null); then held=run; else held=refused; fi
    selftest_check "bench_transport_ok: the program's transport is refused outside a pair" "$held" refused
    if (OPPROF_BASE=c package_profile=p; bench_transport_ok >/dev/null); then held=run; else held=refused; fi
    selftest_check "bench_transport_ok: the program's transport is a package pair's" "$held" run
    bench_transport=tcp
    if opprofile_queryable_alone get; then held=alone; else held=both; fi
    selftest_check "opprofile_queryable_alone: over tcp a get's two roles are counted" "$held" both
    held="$(unset PICO_CMP_OPPROF_READ_P PICO_CMP_OPPROF_THREAD_TURN_P
        echo "$(opprofile_executor_fn read P)/$(opprofile_thread_turn P)")"
    selftest_check "opprofile_read_task: over tcp zenoh-pico's read is its unicast task" "$held" \
        _zp_unicast_read_task_fn/_zp_unicast_read_task_fn
}
# What opprofile does for arm B of a pair (THE PAIR OF COUNTS): arm W's names, and the summary over it.
selftest_pair_arm() {
    local tsv="$1" what
    for what in executor_fn:turn thread_turn declare_fns; do
        case "$what" in
            executor_fn:turn) selftest_check "opprofile_executor_fn: arm B turns as arm W" \
                "$(opprofile_executor_fn turn B)" "$(opprofile_executor_fn turn W)" ;;
            *) selftest_check "opprofile_$what: arm B is read by arm W's names" "$("opprofile_$what" B)" "$("opprofile_$what" W)" ;;
        esac
    done
    printf 'put\tB\top\t1100.0\t-\nput\tW\top\t1650.0\t-\nnone\tB\top\t100.0\t-\nnone\tW\top\t150.0\t-\n' >"$tsv"
    selftest_check "opprofile_summary: a pair reads W over B" \
        "$(OPPROF_ARMS=(B W); opprofile_summary "$tsv" | awk '$1 == "put" { print $3, $4, $5, $6, $7, $8 }')" \
        "1100.0 1650.0 1.50 1000.0 1500.0 1.50"
}
selftest() {
    local dir port held p q
    selftest_failed=0
    dir="$(mktemp -d)"
    printf '32768\t60999\n' >"$dir/range"
    held=yes
    for _ in $(seq 1 200); do
        port="$(bench_port "$dir/range")"
        if [ "$port" -lt 20000 ] || [ "$port" -gt 32767 ]; then
            held="no, $port"
        fi
    done
    selftest_check "bench_port takes a port from 20000 below an ephemeral range of 32768-60999" "$held" yes
    printf '10000\t40000\n' >"$dir/range"
    held=yes
    for _ in $(seq 1 200); do
        port="$(bench_port "$dir/range")"
        if [ "$port" -le 40000 ] || [ "$port" -gt 65535 ]; then
            held="no, $port"
        fi
    done
    selftest_check "bench_port takes a port above an ephemeral range of 10000-40000" "$held" yes
    sh -c 'exit 1' &
    p=$!
    sleep 1
    if peer_alive "$p"; then held=alive; else held=gone; fi
    wait "$p" 2>/dev/null
    selftest_check "peer_alive: a peer that exited, not yet waited for, is gone" "$held" gone
    sleep 30 &
    p=$!
    if peer_alive "$p"; then held=alive; else held=gone; fi
    kill "$p" 2>/dev/null
    wait "$p" 2>/dev/null
    selftest_check "peer_alive: a peer that runs is alive" "$held" alive
    mkdir -p "$dir/link"
    printf 'int held(int a) { return a; }\n' >"$dir/link/held.c"
    printf '#!/bin/sh\nexec cc -Wl,--compress-debug-sections=zlib "$@"\n' >"$dir/link/packs"
    chmod +x "$dir/link/packs"
    p="CARGO_TARGET_$(rustc -vV | sed -n 's/^host: //p' | tr 'a-z-' 'A-Z_')_LINKER"
    held="$(
        "$dir/link/packs" -g -shared -fPIC -o "$dir/link/packed.so" "$dir/link/held.c"
        for q in "$dir/link/packs" ""; do
            export "$p=$q"
            link_debug_whole "$dir/link" && "${!p}" -g -shared -fPIC -o "$dir/link/whole.so" "$dir/link/held.c" || echo failed
            for n in packed whole; do
                readelf -SW "$dir/link/$n.so" | sed -n 's/.* \.debug_info .* 00 *\(C\{0,1\}\)  *0 .*/'"$n"'\1/p'
            done
        done | tr '\n' ' '
    )"
    selftest_check "link_debug_whole: a driver that compresses debug sections leaves them whole, and none named is cc" \
        "$held" "packedC whole packedC whole "
    printf '%s\n' 'fn=(1) main' 'cfn=(2) _z_executor_spin' 'calls=3 0' '0 30' 'fn=(3) other' 'cfn=(2)' 'calls=4 0' \
        '0 40' 'cfn=(4) _z_executor_spin_once' 'calls=100 0' '0 1' 'fn=(2)' '0 5' >"$dir/calls.callgrind"
    selftest_check "callgrind_calls sums the calls of one name, given once and then by its number" \
        "$(callgrind_calls "$dir/calls.callgrind" _z_executor_spin)" 7
    printf '%s\n' 'fn=(1) loop' 'cfn=(2) recvfrom' 'calls=5 0' '0 50' 'fn=(2)' 'cfn=(3) __libc_recvfrom' 'calls=5 0' \
        '0 40' 'fn=(1)' 'cfn=(4) poll' 'calls=2 0' '0 20' >"$dir/entries.callgrind"
    selftest_check "callgrind_entries counts an entry into the reads once, not again through the wrapper's own name" \
        "$(callgrind_entries "$dir/entries.callgrind" "$SUBPROF_READS")/$(callgrind_entries "$dir/entries.callgrind" "$SUBPROF_WAITS")" 5/2
    printf '%s\n' 'events: Ir' 'summary: 30' 'fn=(1) main' '0 27' 'cfn=(2) recv' 'calls=2 0' '0 3' 'fn=(2)' '0 3' \
        >"$dir/threads.callgrind-01"
    printf '%s\n' 'events: Ir' 'summary: 12' 'fn=(1) start_thread' '0 11' 'cfn=(2) recv' 'calls=1 0' '0 1' 'fn=(2)' \
        '0 1' >"$dir/threads.callgrind-02"
    held="$(PICO_CMP_SEPARATE_THREADS=1 opprofile_ir "$dir/threads")/$(PICO_CMP_SEPARATE_THREADS=0 opprofile_ir "$dir/threads")"
    selftest_check "opprofile_ir: the totals of a run's threads kept apart are summed, a run of one file is read alone" \
        "$held" "42/"
    held="$(for n in tcp multicast; do
        for op in get declare-recv open put; do
            bench_transport="$n" opprofile_relayed "$op" && printf 'relayed '
            bench_transport="$n" opprofile_windowed "$op" && printf 'windowed '
            printf '%s/' "$op"
        done
    done)"
    selftest_check "opprofile_relayed and opprofile_windowed: what a transport's operations are read through" "$held" \
        "relayed get/relayed windowed declare-recv/windowed open/put/get/declare-recv/windowed open/put/"
    mkdir -p "$dir/window"
    for n in one threads two; do
        printf 'after\n' >"$dir/window/$n.callgrind"
        printf 'after\n' >"$dir/window/$n.callgrind-01"
    done
    printf 'window\n' >"$dir/window/one.callgrind.1"
    printf 'first\n' >"$dir/window/threads.callgrind.1-01"
    printf 'second\n' >"$dir/window/threads.callgrind.1-02"
    printf 'window\n' >"$dir/window/two.callgrind.1"
    printf 'window\n' >"$dir/window/two.callgrind.2"
    : >"$dir/window/none.callgrind"
    for n in one threads two none; do opprofile_window "$dir/window/$n"; done
    held="$(cd "$dir/window" && grep -H . ./* | tr '\n' ' ')"
    selftest_check "opprofile_window: a run's file is its window, thread by thread, and a run of none or two has no file" \
        "$held" "./one.callgrind:window ./threads.callgrind-01:first ./threads.callgrind-02:second "
    selftest_check "opprofile_calls: a function's calls are summed over a run's threads kept apart" \
        "$(PICO_CMP_SEPARATE_THREADS=1 opprofile_calls "$dir/threads" recv)" 3
    for n in 10 14; do
        printf '%s\n' 'events: Ir' "summary: $((100 * n + 30))" 'fn=(1) pump' "0 $((90 * n + 10))" \
            'cfn=(2) wz_runtime_posix::net::poll_on' "calls=$((n / 2)) 0" "0 $((10 * n + 20))" 'fn=(2)' \
            "0 $((10 * n + 20))" >"$dir/waits-$n.callgrind"
    done
    held="$(opprofile_waits get W op 2 "$dir/waits-10.callgrind" "$dir/waits-14.callgrind" "$dir")"
    selftest_check "opprofile_waits: an operation outside its waits, its waits and one of them" \
        "$(tr '\t' ' ' <"$dir/waits.tsv")" "get W op 180.0 1.000 22.86"
    selftest_check "opprofile_waits: the functions the operation is made of outside them" \
        "$(tr '\t' ' ' <"$dir/functions.tsv")" "get W op 180.000 pump"
    held="$(PICO_CMP_OPPROF_LINES=5 opprofile_lines get W 2 "$dir/waits-10.callgrind" "$dir/waits-14.callgrind")"
    selftest_check "opprofile_lines: an operation's source lines, a wait's in none" \
        "$(tr -s ' ' <<<"$held" | tail -n 2 | tr '\n' '/')" " 180.000 pump/ 180.000 ???:0/"
    held="$(opprofile_lines get W 2 "$dir/waits-10.callgrind" "$dir/waits-14.callgrind")"
    selftest_check "opprofile_lines: none are printed unasked" "$held" ""
    held="$(opprofile_waits get P op 2 "$dir/waits-10.callgrind" "$dir/waits-14.callgrind" "$dir")"
    selftest_check "opprofile_waits: zenoh-pico's arm has none" "$held/$(wc -l <"$dir/waits.tsv")" "/1"
    held="$(opprofile_waits get W op 2 "$dir/calls.callgrind" "$dir/waits-14.callgrind" "$dir" | tail -n 1)"
    selftest_check "opprofile_waits: a run that does not read is said and leaves no row" \
        "$held/$(wc -l <"$dir/waits.tsv")" "  op=get arm=W role=op: its waits were not read, so it has no row in waits.tsv/1"
    for n in 2 4; do
        printf '%s\n' 'events: Ir' "summary: $((100 * n))" 'fn=(1) op_open' "0 $((5 * n))" 'cfn=(2) opens_session' \
            "calls=$n 0" "0 $((60 * n))" 'cfn=(3) closes_session' "calls=$n 0" "0 $((25 * n))" 'fn=(2)' "0 $((60 * n))" \
            'fn=(3)' "0 $((25 * n))" 'fn=(4) read_task' "0 $((10 * n))" >"$dir/parts-$n.callgrind"
    done
    held="$(opprofile_parts open P 2 "$dir/parts-2.callgrind" "$dir/parts-4.callgrind" "$dir")"
    selftest_check "opprofile_parts: an open's call, its close and what lies beside them, of any arm" \
        "$(tr '\t\n' ' /' <"$dir/parts.tsv")" "open P call 60.0/open P close 25.0/open P beside 15.0/"
    held="$(opprofile_parts open W 2 "$dir/waits-10.callgrind" "$dir/waits-14.callgrind" "$dir" | tail -n 1)"
    selftest_check "opprofile_parts: a run that entered no part of it is said and leaves no row" \
        "$held/$(wc -l <"$dir/parts.tsv")" "  op=open arm=W role=op: its parts were not read, so it has no row in parts.tsv/3"
    printf '%s\n' 'op_probe: ready' 'op_probe op=get done=3' '==7== I   refs:      12' >"$dir/said"
    selftest_check "bench_said reads a program's own last line past valgrind's" \
        "$(bench_said "$dir/said")" "op_probe op=get done=3"
    sh -c 'echo "op_probe: ready to start 1 ms after the start of the program"; exec sleep 30' >"$dir/ready" &
    p=$!
    bench_ready "$p" "$dir/ready" 10
    held=$?
    kill "$p" 2>/dev/null
    wait "$p" 2>/dev/null
    selftest_check "bench_ready: a process that says it is ready is ready" "$held" 0
    sh -c 'echo "op_probe: unable to open the session (-3)"' >"$dir/gone" &
    p=$!
    bench_ready "$p" "$dir/gone" 10
    held=$?
    wait "$p" 2>/dev/null
    selftest_check "bench_ready: a process that ends unready is gone" "$held" 1
    sleep 30 >"$dir/slow" &
    p=$!
    bench_ready "$p" "$dir/slow" 1
    held=$?
    kill "$p" 2>/dev/null
    wait "$p" 2>/dev/null
    selftest_check "bench_ready: a process unready past its bound is not ready" "$held" 2
    q="$bench_transport"
    bench_transport=tcp
    sh -c 'echo "count_sub: ready to start 3 ms after the start of the program"; exec sleep 30' >"$dir/unheard" &
    p=$!
    bench_heard count_sub "$p" "$dir/unheard" 1
    held="$? $BENCH_WHY"
    kill "$p" 2>/dev/null
    wait "$p" 2>/dev/null
    selftest_check "bench_heard: over tcp the receiver's acceptance is the fact, no line is awaited" "$held" "0 "
    bench_transport=multicast
    sh -c 'echo "count_sub: ready to start 3 ms after the start of the program"
echo "count_sub: heard a member of the group 9 ms after the start of the program"; exec sleep 30' >"$dir/heard" &
    p=$!
    bench_heard count_sub "$p" "$dir/heard" 10
    held=$?
    kill "$p" 2>/dev/null
    wait "$p" 2>/dev/null
    selftest_check "bench_heard: on a group a receiver that heard a member has heard the sender" "$held" 0
    sh -c 'echo "count_sub: ready to start 3 ms after the start of the program"' >"$dir/deaf" &
    p=$!
    bench_heard count_sub "$p" "$dir/deaf" 10
    held="$? $BENCH_WHY"
    wait "$p" 2>/dev/null
    selftest_check "bench_heard: on a group a ready line is not a member heard" "$held" \
        "1 count_sub ended before it heard a member of the group"
    selftest_group_ops
    selftest_pair_arm "$dir/pair.tsv"
    bench_transport="$q"
    selftest_check "bench_tree_digest: the same tree reads as the same digest" "$(bench_tree_digest)" \
        "$(bench_tree_digest)"
    held=""
    for p in PICO_CMP_ENGINE PICO_CMP_STDLIB PICO_CMP_LEVEL PICO_CMP_WZ_TURN_ON PICO_CMP_WZ_LIMITS PICO_CMP_FIRST_LINK \
        PICO_CMP_PACKAGE_PROFILE PICO_CMP_PACKAGE_PROFILE_FILE PICO_CMP_PACKAGE_PLATFORM WZ_PERF_EXTERNAL_LIB; do
        [ "$(unset "$p"; bench_tree_stamp)" != "$(export "$p=other"; bench_tree_stamp)" ] || held="$held $p"
    done
    selftest_check "bench_tree_stamp: each setting that chooses a build names another build of one tree" "$held" ""
    bench_tree_digest >"$dir/tree-digest"
    (stamped_tree "$dir/tree-digest" "a build of this tree" >/dev/null)
    selftest_check "stamped_tree: a build made from this tree is read" "$?" 0
    echo 0123456789ab >"$dir/tree-digest"
    (stamped_tree "$dir/tree-digest" "a build of another tree" >/dev/null)
    selftest_check "stamped_tree: a build made from another tree is refused" "$?" 2
    rm -f "$dir/tree-digest"
    (stamped_tree "$dir/tree-digest" "a build that records no tree" >/dev/null)
    selftest_check "stamped_tree: a build that records no tree is refused" "$?" 2
    q="$out"
    out="$dir/locked"
    mkdir -p "$out"
    selftest_build() {
        echo start >>"$out/builds"
        sleep 0.5
        echo end >>"$out/builds"
    }
    (BUILD_LOCK_FD="" && bench_build selftest selftest_build) &
    p=$!
    (BUILD_LOCK_FD="" && bench_build selftest selftest_build) &
    wait "$p" "$!" 2>/dev/null
    held="$(tr '\n' ' ' <"$out/builds")"
    selftest_check "bench_build: two builders of one set under one lock build once" "$held" "start end "
    rm -f "$out/builds"
    (BUILD_LOCK_FD="" && bench_lock -s && echo read >>"$out/builds" && sleep 0.5 && echo 'done' >>"$out/builds") &
    p=$!
    for _ in $(seq 1 50); do
        grep -q read "$out/builds" 2>/dev/null && break
        sleep 0.1
    done
    (BUILD_LOCK_FD="" && bench_build_locked selftest_build) &
    wait "$p" "$!" 2>/dev/null
    held="$(tr '\n' ' ' <"$out/builds")"
    selftest_check "bench_build_locked: a build waits for a run that reads under the lock" "$held" "read done start end "
    out="$q"
    held=no
    if bench_gate "$dir/gate"; then
        p="$BENCH_GATE_FD"
        sh -c 'read -r start; read -r end; echo "$start $end"' <"$dir/gate" >"$dir/gated" &
        printf '%s\n' 42 >&"$p"
        printf 'end\n' >&"$p"
        wait "$!" 2>/dev/null
        held="$(cat "$dir/gated")"
        bench_gate_close "$p"
    fi
    selftest_check "bench_gate hands a reader its start line and its end line" "$held" "42 end"
    held=no
    if bench_gate "$dir/gate"; then
        p="$BENCH_GATE_FD"
        sh -c 'exit 0' <"$dir/gate" &
        wait "$!" 2>/dev/null
        printf '%s\n' 42 >&"$p" && held=yes
        bench_gate_close "$p"
    fi
    selftest_check "bench_gate takes a line after its reader ended" "$held" yes
    held=no
    if bench_gate "$dir/gate"; then
        p="$BENCH_GATE_FD"
        sh -c 'cat >/dev/null' <"$dir/gate" &
        q=$!
        printf '%s\n' 42 end >&"$p"
        sleep 0.3
        peer_alive "$q" && held=yes
        kill "$q" 2>/dev/null
        wait "$q" 2>/dev/null
        bench_gate_close "$p"
    fi
    selftest_check "bench_gate gives its reader no end of input while held, so an end is a line" "$held" yes
    # shellcheck disable=SC2016 # the child shell expands $a and $b, not this one
    CMD=(sh -c 'echo "probe: ready to start 0 ms after the start of the program"; read -r a; read -r b; echo "a=$a b=$b"')
    held=no
    if bench_launch_ready probe "$dir/launched" 10; then
        p="$BENCH_GATE_FD"
        q="$BENCH_PID"
        printf '%s\n' 42 end >&"$p"
        wait "$q" 2>/dev/null
        held="$(bench_said "$dir/launched")"
        bench_gate_close "$p" "$dir/launched.gate"
        [ ! -e "$dir/launched.gate" ] || held="$held, its FIFO left"
    fi
    selftest_check "bench_launch_ready starts CMD on its gate, ready, then its instant and end" "$held" "a=42 b=end"
    CMD=(sh -c 'echo "probe: ready 802 ms after the start instant"')
    bench_launch_ready probe "$dir/late" 10
    held="$? $BENCH_WHY"
    wait "$BENCH_PID" 2>/dev/null
    bench_gate_close "$BENCH_GATE_FD" "$dir/late.gate"
    selftest_check "bench_launch_ready: a start missed is not a ready line" "$held" "1 probe ended before it was ready"
    printf '%s\n' '  sl  local_address rem_address   st tx_queue rx_queue' \
        '   0: 0100007F:4E20 00000000:0000 0A 00000000:00000000' '   1: 0100007F:4E21 0100007F:9C40 01 00000000:00000000' \
        >"$dir/tcp"
    held=""
    bench_port_listening :4E20 "$dir/tcp" && held="$held 20000"
    bench_port_listening :4E21 "$dir/tcp" && held="$held 20001"
    bench_port_listening :4E22 "$dir/tcp" && held="$held 20002"
    selftest_check "bench_port_listening: a LISTEN row is a listener, a connection on the port is not" "$held" " 20000"
    port="$(bench_port)"
    python3 -I -c 'import socket, sys, time
s = socket.socket()
s.bind(("127.0.0.1", int(sys.argv[1])))
s.listen()
time.sleep(30)' "$port" &
    p=$!
    bench_listening "$p" "$port" 10
    held=$?
    kill "$p" 2>/dev/null
    wait "$p" 2>/dev/null
    selftest_check "bench_listening: a process that listens on its port is listening" "$held" 0
    sh -c 'exit 0' &
    p=$!
    bench_listening "$p" "$(bench_port)" 10
    held="$? ${BENCH_WHY%% on port*}"
    wait "$p" 2>/dev/null
    selftest_check "bench_listening: a process that ends unbound is gone" "$held" "1 the listener"
    mkdir -p "$dir/bin"
    printf '%s\n' '#!/bin/sh' 'echo "Error:"' 'echo' 'echo "Access to performance monitoring is limited."' \
        'echo "Consider tweaking /proc/sys/kernel/perf_event_paranoid"' 'exit 255' >"$dir/bin/perf"
    printf '%s\n' '#!/bin/sh' 'exit 0' >"$dir/bin/valgrind"
    chmod +x "$dir/bin/perf" "$dir/bin/valgrind"
    held="$(PATH="$dir/bin:$PATH" subprofile_refusal perfstat "$dir/probe-perfstat"; echo " rc=$?")"
    selftest_check "subprofile_refusal: a tool the host refuses says why, in its own first two lines" "$held" \
        "Error: Access to performance monitoring is limited. rc=1"
    held="$(PATH="$dir/bin:$PATH" subprofile_refusal callgrind "$dir/probe-callgrind"; echo "rc=$?")"
    selftest_check "subprofile_refusal: a tool that runs is no refusal" "$held" "rc=0"
    printf '%s\n' '#define Z_FEATURE_TRANSPORT_TCP' >"$dir/zenoh_configure.h"
    selftest_check "parity_c_cargo_words: a header without the unstable API adds its arm to the preset's words" \
        "$(parity_c_cargo_words "--no-default-features --features peer" "$dir/zenoh_configure.h")" \
        "--no-default-features --features peer --features wz-capi-c/zenoh-c-no-unstable-api"
    printf '%s\n' '#define Z_FEATURE_UNSTABLE_API' >"$dir/zenoh_configure.h"
    selftest_check "parity_c_cargo_words: a header of the unstable arm adds no arm, only the advanced doors it carries" \
        "$(parity_c_cargo_words "--no-default-features --features peer" "$dir/zenoh_configure.h")" \
        "--no-default-features --features peer --features wz-capi-c/advanced"
    held="$(parity_c_cargo_words "--no-default-features" "$dir/absent.h")"
    held="$held rc=$?"
    selftest_check "parity_c_cargo_words: a header absent is refused" "$held" \
        "no $dir/absent.h to read the programs' layout arm from rc=1"
    printf '%s\n' '1000,,syscalls:sys_enter_futex,1000,100.00,,' '100,,syscalls:sys_enter_sendto,1000,100.00,,' \
        '5000,,instructions:u,1000,100.00,,' '<not counted>,,syscalls:sys_enter_poll,0,0.00,,' >"$dir/lo.perfstat"
    printf '%s\n' '3000,,syscalls:sys_enter_futex,1000,100.00,,' '1100,,syscalls:sys_enter_sendto,1000,100.00,,' \
        '25000,,instructions:u,1000,100.00,,' '<not counted>,,syscalls:sys_enter_poll,0,0.00,,' >"$dir/hi.perfstat"
    selftest_check "subprofile_table perfstat: a tracepoint keeps its name, a modifier is cut, an uncounted row is none" \
        "$(subprofile_table perfstat "$dir/lo.perfstat" "$dir/hi.perfstat" 10 | awk '{ printf "%s %s ", $1, $2 }')" \
        "2000.000 instructions 200.000 syscalls:sys_enter_futex 100.000 syscalls:sys_enter_sendto "
    printf '%s\n' '      200.000  syscalls:sys_enter_futex' '        1.000  a' >"$dir/P.rows"
    printf '%s\n' '      300.000  syscalls:sys_enter_futex' '        2.000  b' >"$dir/W.rows"
    selftest_check "tool_join: one line a name, P's then W's then W past P, a name a side lacks is 0 there" \
        "$(tool_join "$dir/P.rows" "$dir/W.rows" "per round trip" | awk 'NR > 1 { printf "%s %s %s %s ", $1, $2, $3, $4 }')" \
        "syscalls:sys_enter_futex 200.000 300.000 100.000 a 1.000 0.000 -1.000 b 0.000 2.000 2.000 "
    : >"$dir/none.rows"
    selftest_check "tool_join: a side with no rows is 0 in every line, not the other side's rows" \
        "$(tool_join "$dir/none.rows" "$dir/W.rows" "per round trip" | awk 'NR > 1 { printf "%s %s %s %s ", $1, $2, $3, $4 }')" \
        "syscalls:sys_enter_futex 0.000 300.000 300.000 b 0.000 2.000 2.000 "
    selftest_check "tool_join: the head names the unit the rows are per" \
        "$(tool_join "$dir/P.rows" "$dir/W.rows" "per delivered message" | awk 'NR == 1 { print $1, $2, $3 }')" \
        "per delivered message"
    selftest_check "tool_rows: the upper table past the lower over the units between them" \
        "$(tool_rows perfstat "$dir/lo.perfstat" "$dir/hi.perfstat" 10 "pub W" | awk '{ printf "%s %s ", $1, $2 }')" \
        "2000.000 instructions 200.000 syscalls:sys_enter_futex 100.000 syscalls:sys_enter_sendto "
    selftest_check "tool_rows: a run with no table, or no unit past the smaller run, is refused" \
        "$(tool_rows perfstat "$dir/lo.perfstat" "$dir/absent.perfstat" 10 "pub W" 2>&1; echo "rc=$?")/$(tool_rows perfstat "$dir/lo.perfstat" "$dir/hi.perfstat" 0 "pub W" 2>&1; echo "rc=$?")" \
        "  pub W: NOT-MEASURED, perfstat left no table $dir/absent.perfstat
rc=2/  pub W: NOT-MEASURED, the larger run made 0 past the smaller, nothing to divide by
rc=2"
    held=""
    for p in "strace 1 2:" "perfstat 0 5:" "perf 1 2:is not perfstat or strace" "strace x 2:is not a whole number" \
        "strace 1 y:is not a whole number" "strace 5 5:is not above" "strace 6 5:is not above"; do
        read -r -a w <<<"${p%%:*}"
        # The expected sentence is taken apart first: bash 5.2 matches no word against a pattern that
        # removes a prefix inside the case pattern itself (*"${p#*:}"* never matched the empty word).
        want="${p#*:}"
        said="$(tool_refusal T "${w[0]}" B "${w[1]}" C "${w[2]}")"
        if [ -z "$want" ]; then
            [ -z "$said" ] || held="$held ${p%%:*}"
        else
            case "$said" in
                *"$want"*) ;;
                *) held="$held ${p%%:*}" ;;
            esac
        fi
    done
    selftest_check "tool_refusal: a tool that is not perfstat or strace, a length that is no whole number, and a larger run that is not larger are refused" \
        "$held" ""
    if command -v pkill >/dev/null 2>&1 && command -v pgrep >/dev/null 2>&1; then
        sh -c 'sleep 30; echo "table written"' >"$dir/tool" &
        p=$!
        for _ in $(seq 1 50); do
            pgrep -P "$p" >/dev/null && break
            sleep 0.1
        done
        rtt_tool_end "$p"
        selftest_check "rtt_tool_end ends the tool's child and leaves the tool to write its table" \
            "$(cat "$dir/tool")" "table written"
    else
        echo "  skip rtt_tool_end: pkill or pgrep is not on PATH"
    fi
    selftest_check "run_text_verdict: a check's exits 0 to 3 read as held, stale, refused and unlaid; another refused" \
        "$(run_text_verdict 0)/$(run_text_verdict 1)/$(run_text_verdict 2)/$(run_text_verdict 3)/$(run_text_verdict 127)" \
        held/stale/refused/unlaid/refused
    selftest_check "perf_arm_features: the capabilities of each wz arm over the preset, as perf_build builds them" \
        "$(perf_arm_features W)/$(perf_arm_features Wapp)/$(perf_arm_features Wudp)" /app-transport/udp-listen
    selftest_check "perf_layout: unset and own stand; committed, which no Linux build is linked by, is refused" \
        "$(unset PICO_CMP_RUN_TEXT; perf_layout; echo held)/$(PICO_CMP_RUN_TEXT=own; perf_layout; echo held)/$(PICO_CMP_RUN_TEXT=committed; perf_layout; echo held)" \
        "held/held/pico-compare: NOT-MEASURED, PICO_CMP_RUN_TEXT=committed is refused: no Linux build is linked by the committed list, and each wz arm is linked by the plan of a trace of its own build (leave PICO_CMP_RUN_TEXT unset)"
    echo own >"$dir/run-text-mode"
    selftest_check "stamped_layout: arms laid out by their own plans are read" \
        "$(unset PICO_CMP_RUN_TEXT; stamped_layout "$dir/run-text-mode"; echo held)" held
    echo committed >"$dir/run-text-mode"
    selftest_check "stamped_layout: arms an earlier build laid out by the committed list are refused" \
        "$(unset PICO_CMP_RUN_TEXT; stamped_layout "$dir/run-text-mode"; echo held)" \
        "pico-compare: NOT-MEASURED, the arms PICO_CMP_NO_BUILD=1 finds were laid out by the committed layout, not by the plans of their own builds; build them again without PICO_CMP_NO_BUILD"
    selftest_check "perf_text_faults: PICO_CMP_FAULT_ADD=1, which widened the committed list, is refused before a build" \
        "$(unset PICO_CMP_RUN_TEXT; PICO_CMP_FAULT_ADD=1; perf_text_faults)" \
        "pico-compare: NOT-MEASURED, PICO_CMP_FAULT_ADD=1 is refused: it widened the committed list, which no Linux build is linked by; each wz arm is linked by the plan of a trace of its own build"
    perf_layout_said "$dir" "its tree's wz-arm links no first link"
    selftest_check "perf_layout_said: a side without a plan of its own build records none and why" \
        "$(cat "$dir/run-text.json")" '{"layout": "none", "why": "its tree'"'"'s wz-arm links no first link"}'
    selftest_check "package_plan_args: the words of package-plan, its store named or not" \
        "$(package_plan_args --first-link /f/lib.so --include /f/include --out /p/plan.ld; echo "$plan_first|$plan_include|$plan_list|$plan_store|$plan_why")/$(package_plan_args --out /p/plan.ld --store /s --include /i --first-link /f/lib.so; echo "$plan_store|$plan_why")" \
        "/f/lib.so|/f/include|/p/plan.ld||//s|"
    selftest_check "package_plan_args: the old form's profile and platform, an option missing, named twice or without a value, and a relative path, are refused" \
        "$(package_plan_args --platform linux-x86_64-glibc --profile host-peer --first-link /f --out /o; echo "$plan_why")/$(package_plan_args --profile-file /c.conf; echo "$plan_why")/$(package_plan_args --first-link /f --out /o; echo "$plan_why")/$(package_plan_args --out /o --out /p; echo "$plan_why")/$(package_plan_args --include; echo "$plan_why")/$(package_plan_args --first-link /f --include i --out /o; echo "$plan_why")" \
        "'--platform' is no word of package-plan (package-plan --first-link LIB --include DIR --out LIST [--store DIR])/'--profile-file' is no word of package-plan (package-plan --first-link LIB --include DIR --out LIST [--store DIR])/no --include is named (package-plan --first-link LIB --include DIR --out LIST [--store DIR])/--out is named twice/--include names nothing/--include i is no absolute path (package-plan runs from the tree's root)"
    selftest_check "package-plan reads its words on a machine the pinned C compiler is not laid on, and says which it takes" \
        "$(HOME="$dir/no-home" bash "$root/scripts/pico-compare.sh" package-plan --first-link 2>/dev/null | sed -n -e '/what package-plan builds is built with/{s/ C compiler, .*/ C compiler/p;}' -e '/NOT-MEASURED/p' | paste -sd'|')" \
        "pico-compare: what package-plan builds is built with this machine's C compiler|pico-compare: NOT-MEASURED, package-plan: --first-link names nothing"
    mkdir -p "$dir/include/zenoh-pico"
    : >"$dir/include/zenoh-pico.h"
    printf '\177ELF\002\001\001\000\000\000\000\000\000\000\000\000\003\000\010\000' >"$dir/foreign.so"
    printf 'not an object\n' >"$dir/plain.so"
    selftest_check "package_plan_input_refusal: headers without the config.h of their build, and no first link, are refused" \
        "$(package_plan_input_refusal "$(command -v bash)" "$dir/include")/$(package_plan_input_refusal "$dir/absent.so" "$dir/include")" \
        "$dir/include holds no zenoh-pico.h beside a zenoh-pico/config.h: --include names the headers of the first link's own build/the first link $dir/absent.so is no file (scripts/lib/wz_package.py --first-link builds it)"
    printf '#define Z_FEATURE_BATCHING 1\n#define ZEXT_FEATURE_APP_TRANSPORT 1\n' >"$dir/include/zenoh-pico/config.h"
    selftest_check "package_plan_input_refusal: a first link this host runs over its build's headers stands; another machine's ELF and no ELF do not" \
        "$(package_plan_input_refusal "$(readlink -f "$(command -v python3)")" "$dir/include")|$(package_plan_input_refusal "$dir/foreign.so" "$dir/include" | cut -d' ' -f1-16)|$(package_plan_input_refusal "$dir/plain.so" "$dir/include")" \
        "|the first link $dir/foreign.so is an ELF of class 2, byte order 1 and machine 8,|the first link $dir/plain.so is no ELF"
    selftest_check "package_program_asked: the build's config.h says whether the program's transport is on, and one that does not say is refused" \
        "$(package_program_asked "$dir/include")/$(sed -i 's/APP_TRANSPORT 1/APP_TRANSPORT 0/' "$dir/include/zenoh-pico/config.h"; package_program_asked "$dir/include")/$(printf '#define Z_FEATURE_BATCHING 1\n' >"$dir/include/zenoh-pico/config.h"; package_program_asked "$dir/include"; echo "exit $?")/$(printf '#define ZEXT_FEATURE_APP_TRANSPORT 1\n#define ZEXT_FEATURE_APP_TRANSPORT 0\n' >"$dir/include/zenoh-pico/config.h"; package_program_asked "$dir/include"; echo "exit $?")" \
        "1/0/exit 1/exit 1"
    printf 'processor\t: 0\nflags\t\t: fpu pni ssse3 cx16 sse4_1 sse4_2 avx f16c rdrand avx2 bmi2\nflags\t\t: fpu\n' \
        >"$dir/cpuinfo"
    selftest_check "opprofile_cpuid: an avx2 host's class, with the bits it passes through, off the first CPU" \
        "$(opprofile_cpuid "$dir/cpuinfo")" avx2+f16c+rdrand
    printf 'flags\t\t: fpu cx16 pni sse4_2\n' >"$dir/cpuinfo"
    selftest_check "opprofile_cpuid: sse4.2 with cx16 and no avx" "$(opprofile_cpuid "$dir/cpuinfo")" sse42
    printf 'flags\t\t: fpu sse2 pni\n' >"$dir/cpuinfo"
    selftest_check "opprofile_cpuid: sse3 without cx16 is the baseline" "$(opprofile_cpuid "$dir/cpuinfo")" baseline
    # A trial counted 1 or 2 waits until two have begun, 5 s at most: one at a time never sees two, and more than the
    # number asked for see three.
    selftest_check "opprofile_trials: every trial runs with its own files, as many at once as asked for" \
        "$(
            opprofile_trial() {
                echo "+ $1 $5 $7" >>"$dir/trials"
                [ "$3" = 3 ] || for _ in $(seq 1 100); do
                    [ "$(grep -c '^+' "$dir/trials")" -lt 2 ] || break
                    sleep 0.05
                done
                echo "-" >>"$dir/trials"
            }
            : >"$dir/trials"
            opprofile_trials 2 8 1000 /r "open B 1" "put W 2" "put W 3"
            awk '/^\+/ { now++; if (now > most) most = now } /^-/ { now-- } END { printf "%d", most }' "$dir/trials"
            grep '^+' "$dir/trials" | sort | tr '\n' ' '
            : >"$dir/trials"
            opprofile_trials 1 8 1000 /s "put B 3" "put W 3"
            tr '\n' ' ' <"$dir/trials"
        )" "2+ open 180 /r/open-B-1 + put 20 /r/put-W-2 + put 20 /r/put-W-3 + put 20 /s/put-B-3 - + put 20 /s/put-W-3 - "
    printf '%s\n' 'fn=(1) loop' 'cfn=(2) turn' 'calls=2 0' '0 5' 'cfn=(4) gone' 'calls=3 0' '0 3' >"$dir/idle.callgrind"
    printf '%s\n' 'fn=(1) loop' 'cfn=(2) turn' 'calls=12 0' '0 50' 'cfn=(3) look' 'calls=20 0' '0 9' 'fn=(2)' \
        'cfn=(3)' 'calls=10 0' '0 1' >"$dir/hi.callgrind"
    selftest_check "callgrind_call_table: each function's calls past the idle run, a message and a read, the most first" \
        "$(callgrind_call_table "$dir/idle.callgrind" "$dir/hi.callgrind" 10 5 5 \
            | awk 'NR > 1 { printf "%s%s %s %s", (NR > 2 ? "/" : ""), $3, $1, $2 }')" \
        "look 3.000 6.00/turn 1.000 2.00"
    selftest_check "callgrind_call_table: a run that made no read of its link has no figure a read" \
        "$(callgrind_call_table "$dir/idle.callgrind" "$dir/hi.callgrind" 10 0 1 | awk 'NR == 2 { print $1, $2, $3 }')" \
        "3.000 - look"
    selftest_check "package_arm_refusal: a registered profile names the package arm" \
        "$(unset PICO_CMP_STDLIB PICO_CMP_LEVEL PICO_CMP_WZ_TURN_ON PICO_CMP_WZ_LIMITS; shipped_first=0; package_arm_refusal host-peer-ext-admin)" ""
    selftest_check "package_read: no variable names no package, and a registered profile is named and said by its id" \
        "$(unset PICO_CMP_PACKAGE_PROFILE PICO_CMP_PACKAGE_PROFILE_FILE; package_read; echo "${#package_named[@]}$package_profile$package_why")/$(unset PICO_CMP_PACKAGE_PROFILE_FILE; PICO_CMP_PACKAGE_PROFILE=host-peer; package_read; echo "${package_named[*]}/$package_profile/$package_said/$package_why")" \
        "0/--profile host-peer/host-peer/host-peer/"
    cp "$root/configs/profiles/host-peer.conf" "$dir/pkg-bench.conf"
    cp "$root/configs/profiles/host-peer.conf" "$dir/host-peer.conf"
    held="$(sha256sum <"$dir/pkg-bench.conf")"
    selftest_check "package_read: a profile file is named by its stem and said with the digest of its bytes" \
        "$(unset PICO_CMP_PACKAGE_PROFILE; PICO_CMP_PACKAGE_PROFILE_FILE="$dir/pkg-bench.conf"; package_read; echo "${package_named[*]}/$package_profile/$package_said/$package_why")" \
        "--profile-file $dir/pkg-bench.conf/pkg-bench/pkg-bench (profile file, sha256 ${held%% *})/"
    held=""
    for p in "PICO_CMP_PACKAGE_PROFILE=no-such-profile:no registered profile" \
        "PICO_CMP_PACKAGE_PROFILE=../host-peer:not the name of a profile" \
        "PICO_CMP_PACKAGE_PROFILE_FILE=$dir/absent.conf:no profile file" \
        "PICO_CMP_PACKAGE_PROFILE_FILE=$dir/host-peer.conf:the name of a registered profile"; do
        case "$(unset PICO_CMP_PACKAGE_PROFILE PICO_CMP_PACKAGE_PROFILE_FILE; export "${p%:*}"; package_read; echo "$package_profile/$package_why")" in
            /*"${p##*:}"*) ;;
            *) held="$held ${p%:*}" ;;
        esac
    done
    selftest_check "package_read: a profile nobody registered, a path as a name, no file and a taken name are refused" \
        "$held" ""
    selftest_check "package_read: both variables name two profiles and are refused" \
        "$(PICO_CMP_PACKAGE_PROFILE=host-peer PICO_CMP_PACKAGE_PROFILE_FILE="$dir/pkg-bench.conf"; package_read; echo "$package_why")" \
        "PICO_CMP_PACKAGE_PROFILE and PICO_CMP_PACKAGE_PROFILE_FILE each name the package's profile; name one"
    held="$(PICO_CMP_PACKAGE_PROFILE_FILE="$dir/pkg-bench.conf"; bench_tree_stamp)"
    echo "# changed" >>"$dir/pkg-bench.conf"
    selftest_check "bench_tree_stamp: a profile file of other content names another build" \
        "$([ "$held" != "$(PICO_CMP_PACKAGE_PROFILE_FILE="$dir/pkg-bench.conf"; bench_tree_stamp)" ] && echo another)" another
    selftest_check "package_arm_refusal: a level of the default arm beside it is refused" \
        "$(unset PICO_CMP_STDLIB PICO_CMP_WZ_TURN_ON PICO_CMP_WZ_LIMITS; PICO_CMP_LEVEL=size package_arm_refusal host-peer-ext-admin)" \
        "PICO_CMP_STDLIB, PICO_CMP_LEVEL, PICO_CMP_WZ_TURN_ON and PICO_CMP_WZ_LIMITS name a form of the default arm, and the profile host-peer-ext-admin states its own"
    selftest_check "package_arm_refusal: a capability turned on in the default arm beside it is refused" \
        "$(unset PICO_CMP_STDLIB PICO_CMP_LEVEL PICO_CMP_WZ_LIMITS; PICO_CMP_WZ_TURN_ON=prepared-group-puts package_arm_refusal host-peer-ext-admin)" \
        "PICO_CMP_STDLIB, PICO_CMP_LEVEL, PICO_CMP_WZ_TURN_ON and PICO_CMP_WZ_LIMITS name a form of the default arm, and the profile host-peer-ext-admin states its own"
    printf 'prepared-group-puts\n' >"$dir/turned-on"
    selftest_check "shipped_turn_on_refusal: an arm built with what is asked stands; another, or none recorded, is refused" \
        "$(PICO_CMP_WZ_TURN_ON=prepared-group-puts shipped_turn_on_refusal "$dir")/$(unset PICO_CMP_WZ_TURN_ON; shipped_turn_on_refusal "$dir")/$(rm -f "$dir/turned-on"; shipped_turn_on_refusal "$dir")" \
        "/PICO_CMP_WZ_TURN_ON='', and the default wz arm under $dir was built with 'prepared-group-puts' turned on/the default wz arm under $dir records no capability it turned on"
    selftest_check "package_arm_refusal: limits stated over the default arm beside it are refused" \
        "$(unset PICO_CMP_STDLIB PICO_CMP_LEVEL PICO_CMP_WZ_TURN_ON; shipped_first=0; PICO_CMP_WZ_LIMITS=LINK_TX_BATCHES=8 package_arm_refusal host-peer-ext-admin)" \
        "PICO_CMP_STDLIB, PICO_CMP_LEVEL, PICO_CMP_WZ_TURN_ON and PICO_CMP_WZ_LIMITS name a form of the default arm, and the profile host-peer-ext-admin states its own"
    # The fault the door closes: a header rendered without the stated value states the preset's, and is refused.
    printf '%s\n' '#define ZEXT_LIMIT_LINK_TX_BATCHES 8' '#define ZEXT_LIMIT_LINK_RX_BATCHES 1' \
        '#define ZEXT_LIMIT_MAX_PEERS 0 /* 0: no bound */' >"$dir/limits.h"
    selftest_check "limits_header_refusal: a header that states each stated limit at its value stands, one that states another is refused, and none stated asks nothing" \
        "$(wz_limits=(WZ_LIMIT_LINK_TX_BATCHES=8 WZ_LIMIT_MAX_PEERS=0); limits_header_refusal "$dir/limits.h")/$(wz_limits=(WZ_LIMIT_LINK_RX_BATCHES=8); limits_header_refusal "$dir/limits.h")/$(wz_limits=(WZ_LIMIT_LINK_TX_BATCHES=80); limits_header_refusal "$dir/limits.h")/$(wz_limits=(); limits_header_refusal "$dir/absent.h")" \
        "/$dir/limits.h does not state ZEXT_LIMIT_LINK_RX_BATCHES 8, which PICO_CMP_WZ_LIMITS states/$dir/limits.h does not state ZEXT_LIMIT_LINK_TX_BATCHES 80, which PICO_CMP_WZ_LIMITS states/"
    printf '%s\n' 'WZ_LIMIT_LINK_TX_BATCHES=8' >"$dir/built-limits"
    selftest_check "built_limits_refusal: a build of the stated limits stands; another, or none recorded, is refused" \
        "$(wz_limits_said=WZ_LIMIT_LINK_TX_BATCHES=8; built_limits_refusal "$dir/built-limits" "the build")/$(wz_limits_said=""; built_limits_refusal "$dir/built-limits" "the build")/$(built_limits_refusal "$dir/absent-limits" "the build")" \
        "/PICO_CMP_WZ_LIMITS states '', and the build was built under 'WZ_LIMIT_LINK_TX_BATCHES=8'/the build records no limits it was built under ($dir/absent-limits)"
    selftest_check "wz_limits_refusal: the modes that build the pico library's wz arms take stated limits, the others refuse them" \
        "$(wz_limits=(WZ_LIMIT_LINK_TX_BATCHES=8); for m in thr perf opcount "parity pico" "parity c" nodrop-c perf-arms; do read -r -a w <<<"$m"; [ -n "$(wz_limits_refusal "${w[@]}")" ] && printf '%s,' "$m"; done)/$(wz_limits=(); wz_limits_refusal nodrop-c)" \
        "parity c,nodrop-c,perf-arms,/"
    selftest_check "package_arm_refusal: the default arm's first link beside it is refused" \
        "$(unset PICO_CMP_STDLIB PICO_CMP_LEVEL PICO_CMP_WZ_TURN_ON PICO_CMP_WZ_LIMITS; shipped_first=1; package_arm_refusal host-peer-ext-admin)" \
        "PICO_CMP_FIRST_LINK names a link of the default arm, not of the profile host-peer-ext-admin's package"
    printf '%s\n' "   Compiling wz-capi-pico v0.0.0" "warning: unused import" \
        "error: unexpected \`cfg\` condition value: \`gone\`" "  --> crates/wz-capi-pico/src/capability.rs:42:1" \
        "wz-package: FAIL -- the build failed" >"$dir/build.log"
    selftest_check "bench_log_errors: a log's first error is printed with the lines that follow it" \
        "$(bench_log_errors "$dir/build.log" | head -n 2 | tr '\n' '|')" \
        "error: unexpected \`cfg\` condition value: \`gone\`|  --> crates/wz-capi-pico/src/capability.rs:42:1|"
    printf '%s\n' one two three four five six "wz-package: REFUSED -- no such profile" >"$dir/refused.log"
    selftest_check "bench_log_errors: a log with no error line has its last lines printed" \
        "$(bench_log_errors "$dir/refused.log" | tr '\n' '|')" "three|four|five|six|wz-package: REFUSED -- no such profile|"
    selftest_abi_derive "$dir"
    rm -rf "$dir"
    if [ "$selftest_failed" = 0 ]; then
        echo "pico-compare: selftest passed"
        return 0
    fi
    echo "pico-compare: selftest FAILED"
    return 1
}

mode="${1:-}"
[ "$#" -gt 0 ] && shift
case "$mode" in
    tids) tids "$@" ;;
    rtt) rtt "$@" ;;
    thr) thr "$@" ;;
    nodrop) nodrop "$@" ;;
    nodrop-c) nodrop_c "$@" ;;
    profile) profile "$@" ;;
    subprofile) subprofile "$@" ;;
    subprofile-calls) subprofile_calls "$@" ;;
    subprofile-c) subprofile_c "$@" ;;
    opprofile) opprofile "$@" ;;
    parity) parity "$@" ;;
    perf) perf_matrix "$@" ;;
    perf-arms) perf_src_arms "${1:-}" "${2:-}" W ;;
    perf-base-arms) perf_src_arms "${1:-}" "${2:-}" B ;;
    perf-pair) perf_pair "$@" ;;
    package-plan) perf_package_plan "$@" ;;
    run-text) perf_fail "run-text is refused: it wrote arm W's list into the committed list, which no Linux build is linked by; \`perf\` lays each wz arm out by the plan of a trace of its own build and leaves it in $out/perf/run-text-<arm>.ld" ;;
    text-faults) perf_text_faults ;;
    heap-count) perf_heap_count "$@" ;;
    batch) batch_control "$@" ;;
    fanin) fanin "$@" ;;
    selftest) selftest ;;
    *)
        echo "usage: $0 rtt [reps] | thr [reps] [sizes...] | nodrop [reps] [sizes,comma,separated] | nodrop-c [reps] [sizes] | profile [size] [rate] | subprofile [size] [count] [rate] | subprofile-calls <run> [top] | subprofile-c [size] [count] [rate] | opprofile [ops,comma,separated] [size] | opcount [ops,comma,separated] [size] | opcount-pair COMMIT [ops,comma,separated] [size] | parity <pico|c|rust> [boots] [sizes] | perf [reps] [sizes,comma,separated] | perf-arms SRC DIR | perf-base-arms SRC DIR | perf-pair BASE HEAD [reps] [sizes] | package-plan --first-link LIB --include DIR --out LIST [--store DIR] | text-faults | heap-count [sizes,comma,separated] | batch [sizes,comma,separated] [count] | fanin [rounds] [publishers] [size] [hz] [seconds] [block|drop] [pairs] | selftest" >&2
        exit 2
        ;;
esac
