#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""The host performance matrix of the pico C ABI (docs/pico-perf-matrix.md): round trip, throughput,
CPU and peak RSS of `perf_probe.c` built against libwz_capi_pico (arm W), against zenoh-pico built
as the same build (arm P) and, when the environment names one, against an external library of the pico
API (arm X), per transport and with batching off and on; and the gate that holds a run's cells to their
committed rows.

`scripts/pico-compare.sh perf` builds the arms and runs this; the subcommands are its steps.

    perf_matrix.py bench-stdlib [STDLIB]
        the standard library arm W is built with: STDLIB (std or nostd, PICO_CMP_STDLIB) when given, to
        compare the two forms, else the one form of the pico C ABI's package
        (`pico_windows_package.RELEASE_STDLIBS`), so a run reads the package form unless told another
    perf_matrix.py reference --out DIR --engine ENGINE --stdlib STDLIB [--frame-pointers]
        zenoh-pico built as the same build as wz-capi-pico for zenoh-pico's preset
        (configs/zenoh-pico_defconfig, `wz_config.preset_features`) on ENGINE (coop, what
        `wz_config.py --bench-engine` resolved) with STDLIB (`bench-stdlib`): the build the capability
        cost gate measures
        (`capability_cost_gate.pico_reference_tree` under the gate's `build_env`, its switches from
        `wz_config.pico_reference`), linked and compiled as the gate builds the reference of arm W's form
        (`capability_cost_gate.reference_build` of the linker arguments of arm W's build, SHAPE_CASES:
        without `std`, C with no unwind tables and the script that discards the rest), its library copied
        to DIR/lib-P, its headers to DIR/include-P, and what both arms are built as (the reference's pin,
        toolchain, switches, linker arguments and C flags, the wz features and arm W's profile and
        configuration) to DIR/reference.json, the engine (`wz_engine`) and the standard library
        (`wz_stdlib`) among it, which the run's record and the gate read. --frame-pointers builds it with
        frame pointers in every frame (FRAME_POINTER_CFLAGS, a C build of its own), which reference.json says
        (`frame_pointers`): the arms of a run that names the heap's blocks by site, and of no other
        (`frame_pointer_refusal`)
    perf_matrix.py wz-arm --out DIR --arm ARM --engine ENGINE --stdlib STDLIB [--features F,...]
                          [--first-link | --run-text LIST] [--frame-pointers]
        arm ARM (W, Wapp with app-transport, or Wudp with udp-listen), wz-capi-pico-lib: zenoh-pico's preset on ENGINE with STDLIB
        and the capabilities F over it (`wz_config.preset_named_features`), built as the size gate builds
        the case of that form
        (SHAPE_CASES, `capability_cost_gate.case_build` in the gate's `build_env`: its profile, its cargo
        configuration files, its linker), its library copied to DIR/lib-ARM and pico's headers to
        DIR/include-ARM: the reference export's (`reference` first), with the config.h of the build's
        feature list (`wz_config.pico_config_header`) in place of the reference's. --first-link keeps that link, which
        no list lays out (the size gate's case of the form; one laid out is refused, `first_link_refusal`), in
        DIR/first-ARM too; --run-text LIST links that compilation again laid
        out by LIST, put in DIR/lib-ARM only where it holds the first link's functions at their sizes
        (`run_text.same`) and LIST lays it out (docs/design/rss-parity.md section 7, L4-2). --frame-pointers
        builds it with frame pointers in every frame (`frame_pointer_env`), in a target directory of its own, and
        is refused unless the reference in DIR was built so, and refused without it where the reference was
        (DIR/reference.json, `frame_pointers`): the two arms of a run are built alike
    perf_matrix.py lay-out --out DIR --store STORE [--client-cpus CPUS] [--server-cpus CPUS]
        each of the arms W, Wudp and Wapp laid out by a list of its own run (LAID_ARMS): the list of its first
        link (DIR/first-ARM) kept in STORE by its key, the library's bytes and what its trace runs
        (`run_text.plan_key`, `trace_words`), and made, where none is kept, from one short traced run of the
        arms' cells over the probes in DIR/bin (TRACE_RUN, `run --trace-text --arms W`); each list copied to
        DIR/run-text-ARM.ld and what laid them out to DIR/run-text.json; exit 2 when a list was not had
    perf_matrix.py lay-out-external --out DIR --store STORE [--client-cpus CPUS] [--server-cpus CPUS]
        arm X's library (DIR/external.json, `external-record`), a first link of a deployment's build, laid out the
        same way: its list kept in STORE by its key, the library's bytes, the trace's run, the probe's source and the
        config.h the probe was built against (`external_trace_words`), made where none is kept from one short traced
        run of arm X's probe over tcp, udp and multicast, copied to DIR/run-text-X.ld and what laid it out to
        DIR/run-text-X.json; the library is linked again by the deployment's build (`wz_package.py --run-text`);
        exit 2 when a list was not had
    perf_matrix.py package-include --out DIR (--profile ID | --profile-file PATH)
        arm X's headers when arm X is a package of wz's built by the registered profile ID or by the profile
        file PATH, read as the package reads them (`profile_input.py`): the reference export's in
        DIR/include-X with the config.h of that profile's build of the pico ABI (`wz_config.build_of`, its limits and policies with it) in place of the reference's
    perf_matrix.py pair-layout HEAD BASE OUT
        the one layout a pair (`scripts/pico-compare.sh perf-pair`) reads both sides by, from the records of the two
        sides' builds (HEAD and BASE, the run-text.json `perf-arms` writes): own when both were laid out by the plans
        of their own builds, the record written to OUT, which `run --run-text-record` takes and refuses when its sides
        differ (`layout_refusal`), and the word printed; exit 2, OUT not written and the sides that lack a plan of
        their own build named with why, when either does (`pair_layout`)
    perf_matrix.py preset-arm --out DIR --original ORIGINAL --stdlib STDLIB [--turn-on CAP[,CAP...]] [--first-link]
        arm W of the parity matrix's pico family (scripts/pico-compare.sh parity pico): wz-capi-pico-lib for
        configs/ORIGINAL_defconfig alone, its features and its limits and policies from the one resolver
        (`wz_config.configuration_of`, `capability_cost_gate.case_limits`), with STDLIB (`bench-stdlib`), built as
        the size gate builds the case of that form, as `wz-arm` builds its own; its library copied to
        DIR/lib-W, its log to DIR/build-wz.log, and two lines naming the build printed for the run's record.
        With --turn-on, each capability CAP turned on over that configuration (`wz_config.with_capabilities`),
        to read the instructions a build-chosen capability saves before a profile carries it
    perf_matrix.py wz-limits
        the limits PICO_CMP_WZ_LIMITS states (ID=value words, comma-separated, each a declared limit within its
        range) as one line of the NAME=value words a build reads, empty for none; exit 2 refused. `wz-arm` and
        `preset-arm` build each arm under its preset with these over it and refuse a build that does not carry
        them: an arm's build takes no limit of the environment it is run in (`capability_cost_gate.limit_env`)
    perf_matrix.py pico-sys-include REPORT
        the include directory of the one zenoh-pico-sys build cargo's JSON REPORT names
    perf_matrix.py resident-text RESULT LIBRARY [ARM]
        the code of LIBRARY (the run's lib-W or lib-P copy) each role of arm ARM (W by default) held
        resident in the run whose perf.json is RESULT, made with PERF_SMAPS=1: the present pages of its
        executable mapping, named by the crate of each text symbol on them and by the planes a perf run
        never calls (docs/size/win-budget/rss.md, R3); for a library a run-text list laid out (its .text.run), the
        pages each role held outside the fault-around windows of that code, named by crate (section 5.4); exit 1
        when a role held any (a function the list does not place ran: the list is stale), 3 when the run printed
        no page map of it
    perf_matrix.py run-text LIBRARY SCRIPT TRACE...
        the functions of LIBRARY (the run's lib-W or lib-P copy) the callgrind profiles TRACE (a run with
        --trace-text) say ran, by the bytes of text they are and the fault-around windows they span laid
        out together, and for SCRIPT (a path; `-` writes nothing) the linker
        script's statement that lays them out together ahead of the rest of the text, what every transport and
        role ran first and then each transport and role's own code, the fewest bytes first, its head kept
        (docs/size/win-budget/rss.md, section 5.4); exit 2 when an input was refused, 3 when no profile names a
        text symbol of LIBRARY. `lay-out` and `lay-out-external` make each arm's plan by the same reading
        (`run_text.make`)
    perf_matrix.py run-text-check LIBRARY SCRIPT
        whether the run-text list SCRIPT, which LIBRARY's link was given, still lays out the build of LIBRARY: the
        lines that name one of its functions, the bytes they place and its .text.run; exit 1 when fewer than
        RUN_TEXT_HELD_SHARE of the lines do (STALE: a plan of another build; `lay-out` makes the arm's own again),
        2 when an input was refused, 3 when the list is empty or LIBRARY was linked without it; without SCRIPT, a
        usage error (64): no list is read by default
    perf_matrix.py run-text-order SCRIPT LISTING OUT
        lld-link's order file (`/ORDER:@OUT`) of the functions the run-text list SCRIPT places, made of the
        names a listing of a Windows link holds (LISTING: the last word of each line, as a list of names, `nm`
        and lld-link's `/lldmap` with `/demangle:no` write one), a name placed when its patterns are a line of
        the list whatever its hash (docs/size/win-budget/rss.md, section 5.4); exit 2 when an input was refused, 3
        when no name of LISTING is one the list places
    perf_matrix.py external-record OUT [WHY]
        the record of arm X written to OUT: with WHY, not measured for that reason; without, built from
        the library and the headers WZ_PERF_EXTERNAL_LIB and WZ_PERF_EXTERNAL_INCLUDE name (its label,
        WZ_PERF_EXTERNAL_NAME, and the digests of both, kept in the run's local result file only)
    perf_matrix.py heap-sites RUN PERF [--whole BYTES]
        the heap each role of the run RUN (made with --heap-sites) held as its role ended, summed by the functions
        of its arm's library (in PERF, the arms' build directory: lib-W, lib-Wudp, lib-Wapp, lib-P) that obtained
        it (`held_sites`, `site_of`): what a session keeps of the heap past its open, by name. With --whole, each
        block of BYTES (as the sum of a one-block site prints it) by every frame, the plumbing among them
        (`whole_sites`): which column or collection it is, where its site names only the caller. PERF's arms
        are refused unless they were built with frame pointers (its reference.json, `frame_pointer_refusal`),
        the chain the shim names a block's callers by.
    perf_matrix.py run --bin-dir DIR --run DIR [--reps 3] [--sizes 8,64,1024] [--transports ...]
                       [--batching off,on] [--workloads rtt,thr[,reserve]] [--links 1,10,limit]
                       [--client-cpus CPUS] [--server-cpus CPUS]
                       [--pings 20000] [--warmup-ms 3000] [--window-s 5] [--timeout-ms 100]
                       [--reference-record FILE] [--external-record FILE] [--base-record FILE]
                       [--trace-text DIR | --fault-trace DIR | --heap-shim FILE [--heap-sites]]
                       [--arms ARM,...] [--run-text-record FILE]
                       [--cells CELL,... | --only-debts RESULT] [--sequential]
        the matrix; DIR (--bin-dir) holds perf_probe_P, perf_probe_W, perf_probe_Wapp and perf_probe_Wudp, and perf_probe_X
        when the external record says arm X was built (and perf_probe_Xapp when it says arm X is a library of wz's
        with the program's transport, `program_transport`, as arm X of a package of wz's is).
        With --base-record FILE (the reference.json of the build
        before, with its `commit`: `scripts/pico-compare.sh perf-base-arms`) it also holds perf_probe_B, perf_probe_Bapp
        and perf_probe_Budp, and arm B runs in every repetition beside P and W (`rotation`), its record under
        `base_package`; a build before on another engine or standard library is refused (`base_refusal`), and the
        gate reports W over B (`base_report`). With --trace-text every probe runs under callgrind
        (TEXT_TRACE_TOOL), its profile written to DIR by cell, role and pid, for `run-text`: the figures of
        such a run are the tracer's, its record says so (`text_trace`) and the gate refuses it; --arms narrows such a
        run to the arms named (`traced_arms`). With --fault-trace every probe runs at its own pace under perf's record
        of its page faults (`text_faults.FAULT_TRACE_TOOL`), its profile written to DIR by cell, role and count, for
        `text_faults.py report` and `add`: the functions whose native run faulted a page of the library's code in
        outside the code its list laid out, which a callgrind trace runs too slowly to take; its record says so
        (`fault_trace`), the gate refuses it as it refuses a traced run, and --arms narrows it too. With
        --heap-shim FILE (scripts/host-bench/heap_peak.c, built as a shared object) every probe runs with it
        preloaded, and each cell carries the heap blocks each side obtained per message of its role's window
        (`heap_figures`), the same count for every arm since it stands in front of the C library's allocator that
        both libraries use; the shim's own cost moves the timed figures, so its record says so (`heap_count`) and the
        gate refuses it as it refuses a traced run. With --heap-sites the shim writes beside each probe's output
        where each of its blocks of 1 KiB or more came from (`probe_env`, HEAP_SITES_FILE), which heap-sites reads,
        by the chain of frame pointers: such a run is refused unless its reference record says the arms were built
        with them (`reference --frame-pointers`), and a run of arms built so is refused without it
        (`frame_pointer_refusal`).
        --run-text-record puts what laid arm W out (`lay-out`'s run-text.json) in the run's record (`run_text`). The cells are the
        product of the four axes unless a selection narrows them: --cells the cells named, each
        <transport>/<off|on>/<workload>/<size> (tcp/on/thr/64), one outside the axes refused (exit 64); --only-debts
        the cells of the earlier run RESULT (a perf.json) that are not WIN (`debt_cells`: a row of W over P, or of
        W over X, read as TIE or LOSS or with no ratio), narrowed by the axes, those left out printed, and nothing
        run (exit 0) when none is owed. The record states the selection (`selection`), and the gate counts the
        rows of the cells it left out as not measured. Before the first cell the pinned CPUs are read idle for
        QUIET_S seconds and the busiest share recorded (`host_quiet`, `read_host_quiet`). --sequential runs the
        matrix as a measured lane does (`--gate --measured-lane`): a host whose busiest pinned CPU was over the
        foreign-use limit is not measured (exit 2), the record states the sequential rule (`sequential`), and the
        repetitions of a cell are those its sequential test takes, up to its most (`run_sequential`; --reps is
        not read), a cell the host disturbed run again within its repetition
    perf_matrix.py --gate RESULT [--table TABLE] [--external-table FILE] [--without-external] [--measured-lane]
        the gate over a run's perf.json: every cell of W over P held to its row of TABLE (by default the
        committed table of the run's platform, PLATFORMS: deploy/pico_perf_ceiling.json for a run on
        Linux, deploy/pico_perf_ceiling_windows.json for one on Windows x64 and
        deploy/pico_perf_ceiling_windows_x86.json for one on Windows x86, and a table of another platform,
        or of rows filled from arm W of another engine or another standard library, is refused), and W
        over X to the rows of the table outside the repository
        (--external-table, by default WZ_PERF_EXTERNAL_TABLE) when the run measured arm X. Exit 0 every
        row held, 1 a row failed, 2 an input refused, 3 nothing failed but a row or arm X was not
        measured (--without-external: a run without arm X is not that). A run on Windows that carries the
        package before (arm B, `windows-plan` with BASE) has every row of W over B printed after the pairs,
        read by the same rule (`base_report`); it is a report, held to no table and moving no exit status.
        --measured-lane judges a run a gated lane stands on (`measured_lane_said`): its record says its host
        was read quiet before the first cell and that it ran by this tree's sequential rule, every cell ran
        exactly to the repetition that rule stops it at, and a cell the rule left undecided has its rows not
        measured; a run that does not hold is refused
    perf_matrix.py --check-table TABLE
        the committed table's shape, and that its rows are the population of the default matrix
    perf_matrix.py record LOG [--table TABLE]
        write into TABLE (by default the committed table of the reading's platform, PLATFORMS) the rows set by
        the one reading line the gate printed in LOG, the log of a run of `scripts/pico-compare.sh perf`
        wherever it was made: a row not filled filled, a WIN locked, a ratchet read under tightened, and no
        row loosened; the table names the run that wrote it (`filled`). A reading of another platform,
        engine, standard library or build than the table's, of a tree with changes, or a log of no reading
        line or of two, is refused. Exit 0 every row held or written, 1 the run failed a row, which is left
        as it was, 2 refused
    perf_matrix.py windows-plan PACKAGE UDP_PACKAGE OUT [BASE BASE_UDP]
        the plan of a run on Windows (scripts/host-bench/windows/perf_matrix.ps1), written to OUT: arm W is
        the library of the Windows package PACKAGE (the zip pico_windows_package.py builds, without `std`
        in the package form unless built otherwise; its manifest's `stdlib` is recorded as the Linux
        reference records its own), verified against its manifest, and arm P zenoh-pico built as the
        same build, its switches derived from the package's features as `reference` derives them from the
        bench's build; arm W is planned as zenoh-pico's preset when the package's manifest says it is
        (`pico_windows_package.py --build OUT --preset zenoh-pico`), and a package that says so and is not
        the preset's build (its features, its conformance digest) is refused; with the figures, the
        reasons a cell is not applicable and the rules of a cell the runner applies, so the runner states
        none of its own. A package built from a commit whose inputs of that derivation differ from this
        tree's is refused. The plan is made in a checkout of the package's commit, or on the Windows machine
        that built the package in a tree with no git, which `WZ_BUILD_SOURCE` states as the packager reads it
        (`pico_windows_package.tree_source`). UDP_PACKAGE is arm W's udp build (`windows_udp_plan`): PACKAGE's build with the udp/
        listener and nothing else (`pico_windows_package.py --build OUT --preset zenoh-pico --with udp-listen`),
        from the same commit, which arm W's udp cells run on, as Wudp runs them on Linux; PACKAGE itself when
        its build has the listener. BASE and BASE_UDP, given together, are the package before and its udp build
        (`windows_base_plan`): PACKAGE's build of another commit and nothing else (the same target, standard
        library, preset or profile, features, engine and digest), which the run measures as arm B in the same
        repetitions, so a step is read against the package it follows on one host in one run; PACKAGE and
        UDP_PACKAGE given again as the two are the control, which reads the host's own spread
    perf_matrix.py windows-counts COUNTS
        the kernel entries a message of each process of a counted run on Windows (COUNTS, the counts.jsonl
        `perf_matrix.ps1 -Mode count` writes: one cell an arm traced with the kernel's system-call events and
        the Winsock AFD provider): each process's system calls, its services and its AFD operations divided by
        the messages of its own side (COUNT_DIVISORS), printed a process a line
        (docs/size/win-budget/win-io-structure.md, W0a); exit 2 when a line is refused
    perf_matrix.py phases RESULT
        where the wall-clock time of the run RESULT (a perf.json) went: each cell's seconds by phase (PHASE_COLUMNS:
        the server side's start, the client side's open and close, the warm-up, the measured part, a publisher's
        tail, the wait for the subscriber's mark, the stop, the runs after the first and the waits between them),
        summed by transport, workload and batching and over the run; exit 2 when the run carries no timing
    perf_matrix.py lengths LONG SHORT
        two runs of the same cells (perf.json) at two lengths, SHORT the shorter in --warmup-ms, --window-s or
        --pings and alike in all else (LENGTH_HELD): each row of W over P with its verdict and interval at both,
        and the rows the shorter length moved; exit 0 none moved, 1 one did, 2 an input refused
    perf_matrix.py --selftest
        the readers and the figures on synthetic input

A CELL is one arm, transport, batching, workload and payload size in one repetition. Its two programs are
started afresh, the server side (pong, sub) pinned to the server role and the client side (ping, pub) to the
client role of the one rule of the CPUs a measurement runs on (scripts/host-bench/cpu_layout.py, plan pair: a
side whose flag names CPUs is held to them once checked, a side whose flag is unset is derived from the host's
topology; `cpu_layout.py idle` reads which CPUs are busy), in peer mode:

  * tcp        the server listens on tcp/127.0.0.1:<port>, the client connects;
  * udp        the same over udp/127.0.0.1:<port>; arms W and X, since a zenoh-pico peer accepts streams
               only and arm P records the cell as not applicable (NOT_APPLICABLE says why); arm W from its
               own build (perf_probe_Wudp), arm W's with the udp/ listener (wz-capi-pico's udp-listen),
               which zenoh-pico's preset leaves off as pico's peer has none, and a build whose record lacks
               the listener records the cell as not applicable (not_applicable); an external library is
               asked, and a cell it cannot open is its lost cell;
  * multicast  both listen on the group udp/224.0.0.224:<port>#iface=lo;
  * program    wz only (perf_probe_Wapp, built with the `app-transport` capability): every link goes
               over a transport the program supplies, an AF_UNIX stream of its own (perf_probe.c, -T);
               the pico API has no such door, so arm P records the cell as not applicable, and arm X too
               unless it is a library of wz's with that transport and its probe (perf_probe_Xapp).

The client side of every cell declares its publisher a second after its open, as upstream's z_pub_thr
does, and on tcp, udp and the program transport puts nothing it counts until that publisher matches the
server side's subscriber (perf_probe.c -M): a zenoh-pico publisher that knows of no subscriber sends
nothing and still counts the put. Both arms run the same arguments. Built against wz, the probe states the
counts its roles hold on their session at once (perf_probe.c, PERF_WZ_ARM), past the few a session of the
pico ABI opens its tables at; the selftest counts the roles' declarations against them.

  * rtt  pong, then ping: --pings round trips of the size after --warmup-ms, each waited for up to
         --timeout-ms. Figures: the percentiles p50, p90 and p99 and the mean and extremes (microseconds),
         the round trips lost, the CPU of each side per round trip over its own active span, and of each
         process its whole CPU (user, system) and its peak RSS.
  * thr  sub, then pub: the publisher puts as fast as the session takes them; the subscriber reads its
         count over a --window-s window that starts --warmup-ms after its first sample. Figures: messages
         and payload bytes a second delivered in the window, the rate the publisher put, the CPU per
         message of each side (the publisher's over its loop per put, the subscriber's over the window per
         message delivered) and their sum, the puts not delivered, and the whole CPU and peak RSS of each
         process. A window that did not lie inside the publisher's loop (both read the one monotonic clock)
         is no rate. After its loop the publisher puts an end marker that carries its count of puts that
         answered success, and keeps its session until it is stopped; the subscriber says how many it had
         been handed when the first marker reached it, and it is given DRAIN_S to hand on its backlog first.
         On a reliable stream (STREAM_TRANSPORTS) a put under congestion control block is delivered or
         refused, so a marker that never came, or a count it was not handed, loses the cell (`delivery`):
         a library that answers success for a put it dropped has its puts' CPU spent on nothing. Throughput
         is read as RFC 2544 reads it, the highest offered rate delivered whole: a run that loses nothing is
         that rate, and a reference (REFERENCE_ARMS) that lost such puts is read again at paced rates
         (perf_probe.c -r) bisected to the highest it delivers whole (`no_drop_rate`), the cell keeping its
         saturating run's loss beside the figures (`no_drop`); wz losing one stays a lost repetition.
  * reserve  asked by --workloads alone, on tcp and the program transport with batching off: a listener
         (perf_probe.c listen), then as many dialling sessions as the cell's size, each a process of its own
         on the client side. Its size is the links the listener is to hold: each point of --links, a count or
         `limit`, the most links the build of each arm but P listens for (`perf_probe limit`: its config.h's
         ZEXT_LIMIT_MAX_FACES, or Z_LISTEN_MAX_CONNECTION_NB for a zenoh-pico; a wz arm's header states the limits
         its library was built under, `built_header_env`), recorded as `reserve`. An arm whose build listens for
         fewer records the cell as not applicable, so W over P is read only where both hold the links. Figures:
         the address space the listener held and what the host charges against its commit limit, at its open
         (vsz_kib_open, commit_kib_open) and with the links up (vsz_kib, commit_kib), each less the stacks of the
         threads the probe's program transport runs (its acceptor and a reader for each link, the harness's and
         not the library's: LISTEN_HARNESS); its resident set at both (resident_kib_open, resident_kib), which
         shows what of a reservation the links touched; the threads of the library at both (library_threads_open,
         library_threads: the process's, less its main thread and the harness's), on Linux; and its peak RSS and
         the peak its host keeps of its address space. No clock gives these, so a reserve cell stands on a busy
         host (UNTIMED_WORKLOADS, `run_stands`), its share recorded, and a measured lane of reserve cells alone
         is not refused for a host that is not quiet.

Every role prints on its usage line the peak of its address space its host keeps: VmPeak on Linux
(vsz_peak_kib) and the peak of the private commit on Windows (commit_peak_kib); a cell carries each side's and
their sum where both sides printed it. Like every figure past GATED, they are read in the summary and its W over
P, and held by no row of a table.

A timed cell is VALID only when the pinned CPUs were used by nothing else while it ran (nodrop.py's rule: their
busy time less the CPU of the two processes, over the CPU seconds the cell had, at most 10 percent); a
disturbed cell is run again, up to six times, and a cell disturbed in all six is run once more after the
last repetition (`second_pass` in its record), since a shared host is busy in stretches. A cell whose
program did not give its figures is LOST with the reason, once: a transport an arm cannot open is a fact of
the arm, and running it again would only say so again. A throughput cell that delivered nothing says which
side stopped (`stall_note`: the publisher's lost match and peers, the subscriber's last growth). The order of the arms alternates by repetition (P W, W P, ...) so a drift of the host over
the run falls on both alike.

The runner pins itself to the harness's core before the first cell, and the record carries the layout
(`layout`, cpu_layout.py's record) beside the flags' CPU lists. `lengths` refuses two runs whose layouts do
not compare (`cpu_layout.comparable`); a run made before the record is read as its recorded flags, marked
LEGACY.

The run directory holds `cells.jsonl` (one line per cell, written as it ends), `perf.json` (the record,
the metrics and which way each is better, every cell, and the summary: per transport, batching, workload
and size, the median of each figure over the measured repetitions of each arm and W over P, and X over P where the
run has arm X), `report.txt`
(the summary as text) and each program's output.

ARM X is a library of the pico API that this repository does not hold: a shared library and its headers
(its own config.h among them), named by WZ_PERF_EXTERNAL_LIB and WZ_PERF_EXTERNAL_INCLUDE, with the
optional WZ_PERF_EXTERNAL_NAME (a label) and WZ_PERF_EXTERNAL_CC_ARGS (words added to the probe's compile
and link). The same perf_probe.c is built against it. Its name, paths and figures stay in the run's local
files; with the variables unset, or a probe that did not build against it, the arm is NOT-MEASURED with
the reason, and it never passes in its place.

THE GATE (--gate) reads a cell of a pair (W over P, W over X) as the COST RATIO of one figure: wz's over
the reference's for a figure better when lower, the reference's over wz's for one better when higher, so
below 1 is wz ahead in every row. The ratio of the medians of the measured repetitions, with its bootstrap
95% interval (kit_compare.bootstrap_ratio), and the verdict of decision D1 of docs/upstream-parity.md:
WIN when the whole interval is below 1, LOSS when above, TIE otherwise. A row of the pair's table is
`{"held": H, "debt": D}`. H is `{"locked": true}` (WIN only), `{"ratio_at_most": R}` (the upper end of
the interval at most R, times one plus the table's tolerance), `{"reference_lost": WHY}` (the reference
lost every repetition, so the cell has no ratio), or null (not filled: a failure that prints the row the
run sets). D is the debt a filled row that is no lock is filed under (decision D5), debt-<id> of the
store's inventory, which scripts/lib/perf_landings.py --check holds to be an open one; a lock and a row not
filled name none. A table of W over P names the debt the rows `record` writes are filed under (`debt`);
one of W over X lives outside the repository and may leave every debt null. A cell with no row
fails: the population cannot grow without one. A WIN on a ratcheted row prints the edit that locks it, a
reading under the ratchet the tighter value, and the cells that are not WIN print as the debts, largest
ratio first (decision D10).
"""

from __future__ import annotations

import argparse
import bisect
import contextlib
import hashlib
import inspect
import io
import json
import math
import os
import pathlib
import random
import re
import shutil
import socket
import statistics
import struct
import subprocess
import sys
import tempfile
import time
import zipfile
from collections.abc import Callable, Mapping
from dataclasses import dataclass

HERE = pathlib.Path(__file__).resolve().parent
ROOT = HERE.parents[1]
sys.path.insert(0, str(HERE))
sys.path.insert(0, str(ROOT / "scripts" / "lib"))

import cpu_layout  # noqa: E402
from nodrop import FOREIGN_LIMIT, MAX_RUNS, RESOLUTION, busy_seconds, cpu_list  # noqa: E402
from parity import BALLAST_MIB, CHILD_MIB, Lost, Process  # noqa: E402
from readiness import await_listed  # noqa: E402
from kit_compare import bootstrap_ratio  # noqa: E402
import profile_input  # noqa: E402  (the one reading of a profile: package-include's)
import run_text  # noqa: E402  (the list a library's code is laid out by: the `run-text` commands)
import symbol_listing  # noqa: E402  (a library's symbols by their names)
import text_faults  # noqa: E402  (the functions a native run faulted in: --fault-trace)
from run_text import (  # noqa: E402
    ELF_PHDR, ELF_PT_LOAD, FAULT_AROUND_BYTES, RUN_TEXT_SECTION, TEXT_TRACE_TOOL, Refused,
    exec_segment, run_section, run_text_body, text_symbols, traced_command,
)
import sequential_rates  # noqa: E402  (Wald's test, which decides how many repetitions a measured lane's cell takes)

SCHEMA = "wz-pico-perf/1"
TRANSPORTS = ("tcp", "udp", "multicast", "program")
WORKLOADS = ("rtt", "thr")
#: What a listening session reserves of the host, at its open and with a number of links up (perf_probe.c listen and
#: dial): a workload of its own, run only when --workloads names it, whose cell's size is the links it holds
#: (`reserve_points`), with batching off, on the transports a peer accepts links on.
RESERVE = "reserve"
RESERVE_TRANSPORTS = ("tcp", "program")
#: Every workload a run may name.
ALL_WORKLOADS = (*WORKLOADS, RESERVE)
#: The workloads whose figures no clock gives, so a busy host does not disturb them (`run_stands`).
UNTIMED_WORKLOADS = (RESERVE,)
#: The links the reserve cells hold unless --links says otherwise: one, ten, and the most the build of each arm but
#: the reference admits (`limit`).
DEFAULT_LINKS = "1,10,limit"
#: The seconds a listener is given to list its links past PEER_WAIT_S, for each one (perf_probe.c LINK_WAIT_MS).
LINK_WAIT_S = 0.1
#: P zenoh-pico as the same build, W wz, X an external library of the pico API (when the environment names one).
ARMS = ("P", "W", "X")
#: The package before the one measured, which a step's run on Windows carries beside arm W (`windows-plan` with
#: BASE and BASE_UDP, the runner's -BasePackage): arm W's build of the commit before, read against arm W as a
#: report (`base_report`). No table holds its rows and the gate's outcome is not moved by them.
BASE_ARM = "B"
BASE_PAIR = "W/B"
#: The arms that are builds of wz-capi-pico, each with a build of its own for the program transport
#: (`perf_probe_<arm>app`) and for udp (`perf_probe_<arm>udp`, its udp/ listener).
WZ_ARMS = ("W", BASE_ARM)
#: Why arm B has no udp cells when the build before has no udp/ listener, as W_UDP_WITHOUT_LISTENER says of arm W.
B_UDP_WITHOUT_LISTENER = ("the build before has no udp/ listener in its udp build (wz-capi-pico's udp-listen), so its "
                          "server side refuses a udp/ endpoint to listen on")
DEFAULT_SIZES = (8, 64, 1024)
#: The seconds the Windows runner (windows/perf_matrix.ps1, the plan's settle_s) gives a server side before the
#: client side starts. A run here starts the client side once the kernel lists the server side's socket
#: (readiness.py, `server_socket`); the Windows runner reads no listener table yet.
WINDOWS_SETTLE_S = 1.5
#: The seconds the publisher goes on putting after the subscriber's window should have ended.
PUB_TAIL_S = 3
#: The seconds a program waits for a peer before it gives up, and again for a match (perf_probe.c).
PEER_WAIT_S = 10
#: The seconds the client side waits after its open before it declares its publisher (perf_probe.c).
PREPARE_S = 1
#: The longest a client side can take before its first counted put.
READY_S = PREPARE_S + 2 * PEER_WAIT_S
GROUP = "224.0.0.224"
#: What a session of the program transport is told to listen on and to dial: the transport carries it,
#: no socket of the system's is opened for it (TEST-NET-1).
PROGRAM_LOCATOR = "tcp/192.0.2.1:7447"
#: The cells an arm has no such transport for, and why. A zenoh-pico peer listening on a udp/ unicast
#: locator binds the socket but its accept task takes streams only, so a peer dialling it never completes
#: its handshake (its open fails with _Z_ERR_TRANSPORT_RX_DURATION_EXPIRED, -120):
#: `vendor/zenoh-pico/src/transport/unicast/accept.c` @ `_z_tcp_accept(`
NOT_APPLICABLE = {
    ("P", "program"): "zenoh-pico has no transport a program supplies (zext_transport_* is wz's own door)",
    ("P", "udp"): "a zenoh-pico peer accepts streams only, so a udp/ listener answers no dialling peer "
                  "(its open fails with -120, the handshake's receive timeout)",
    ("X", "program"): "a library of the pico API has no transport a program supplies (zext_transport_* is "
                      "wz's own door)",
}
#: The wz-capi-pico feature that gives a peer its unicast udp/ listener. zenoh-pico's preset leaves it off
#: (configs/zenoh-pico_defconfig: CONFIG_WZ_CAP_UDP_LISTEN=n), as zenoh-pico's own peer has no such listener,
#: and a build without it refuses a udp/ endpoint to listen on (`IpLinks::open_listener`; the open fails with
#: -102): `crates/wz-capi-coop/src/tests.rs` @
#: `fn a_build_without_the_udp_listener_refuses_a_udp_endpoint_to_listen_on(`
#: So arm W's udp cells run on a build of their own, the preset with the listener (perf_probe_Wudp: `wz-arm
#: --arm Wudp --features udp-listen` on Linux, `pico_windows_package.py --preset zenoh-pico --with udp-listen`
#: on Windows), as the program transport's run on the preset with app-transport (perf_probe_Wapp).
UDP_LISTENER_FEATURE = "udp-listen"
W_UDP_WITHOUT_LISTENER = ("arm W's udp build has no udp/ listener (wz-capi-pico's udp-listen), so its server side "
                          "refuses a udp/ endpoint to listen on (its open fails with -102)")
#: Arm X's udp cells when its record says its build has no udp/ listener (`udp_listener` False, of
#: `external_record`): a library of wz's states each capability in its config.h, and a package whose profile leaves
#: udp-listen off has none.
X_UDP_WITHOUT_LISTENER = ("arm X's build has no udp/ listener (its zenoh-pico/config.h states udp-listen off, as the "
                          "profile it was built by declares), so its server side refuses a udp/ endpoint to listen on")


def not_applicable(w_udp_features, b_udp_features=None, x_program: bool = False,
                   x_udp_listener: bool | None = None) -> dict[tuple[str, str], str]:
    """The cells an arm has no such transport for, and why, for a run whose arm W runs its udp cells on a build
    with `w_udp_features` (the wz-capi-pico features that build turns on, as cargo resolves them; the record's
    `wz_udp_features`): NOT_APPLICABLE, and arm W's udp cells when that build has no udp/ listener
    (UDP_LISTENER_FEATURE). With `b_udp_features`, those of the build before's udp build (arm B), its udp cells
    likewise. With `x_program`, arm X is a library of wz's that carries the program's transport, with a probe over
    it (the record's `program_transport`, EXTERNAL_PROGRAM), so its program cells are run. With `x_udp_listener`
    False, arm X's build states no udp/ listener (the record's `udp_listener`), so its udp cells are not run; None,
    a library that states nothing of it, runs them, as its record cannot say they are absent."""
    absent = dict(NOT_APPLICABLE)
    if x_program:
        del absent[("X", "program")]
    if x_udp_listener is False:
        absent[("X", "udp")] = X_UDP_WITHOUT_LISTENER
    if UDP_LISTENER_FEATURE not in set(w_udp_features):
        absent[("W", "udp")] = W_UDP_WITHOUT_LISTENER
    if b_udp_features is not None and UDP_LISTENER_FEATURE not in set(b_udp_features):
        absent[(BASE_ARM, "udp")] = B_UDP_WITHOUT_LISTENER
    return absent

#: Every figure a cell can carry, and which way it is better. `perf.json` carries this table, so a reader
#: of the file needs nothing else to tell a gain from a loss.
METRICS = {
    "rtt_p50_us": "lower", "rtt_p90_us": "lower", "rtt_p99_us": "lower", "rtt_mean_us": "lower",
    "rtt_min_us": "lower", "rtt_max_us": "lower", "round_trips": "higher", "lost": "lower",
    "ping_cpu_ns_per_rtt": "lower", "pong_cpu_ns_per_rtt": "lower",
    "msgs_per_s": "higher", "bytes_per_s": "higher", "offered_msgs_per_s": "higher", "put_failed": "lower",
    "undelivered": "lower",
    "cpu_ns_per_msg_pub": "lower", "cpu_ns_per_msg_sub": "lower", "cpu_ns_per_msg": "lower",
    "cpu_user_s_client": "lower", "cpu_sys_s_client": "lower", "cpu_user_s_server": "lower",
    "cpu_sys_s_server": "lower", "rss_kib_client": "lower", "rss_kib_server": "lower", "rss_kib": "lower",
    "vsz_peak_kib_client": "lower", "vsz_peak_kib_server": "lower", "vsz_peak_kib": "lower",
    "commit_peak_kib_client": "lower", "commit_peak_kib_server": "lower", "commit_peak_kib": "lower",
    "vsz_kib_open": "lower", "commit_kib_open": "lower", "vsz_kib": "lower", "commit_kib": "lower",
    "resident_kib_open": "lower", "resident_kib": "lower", "library_threads_open": "lower", "library_threads": "lower",
}

#: The heap blocks a cell's sides obtained per message of their roles' windows, when the run preloads the heap shim
#: (--heap-shim): each side's (a round trip's for ping and pong, a put's for pub and a sample's for sub) and the sum.
HEAP_FIGURES = ("heap_blocks_per_msg_client", "heap_blocks_per_msg_server", "heap_blocks_per_msg")
METRICS.update({name: "lower" for name in HEAP_FIGURES})

#: What a mapping of a probe's resident set is counted as (`smaps_class`), when the run asks with PERF_SMAPS=1
#: (perf_probe.c; docs/size/win-budget/rss.md, cell R0): the library of the arm, the C library, the loader, the
#: compiler's runtime, any other library, the program itself, the brk heap, the main thread's stack, every
#: anonymous mapping (the session's arena, the pools' pages, the other threads' stacks, a malloc arena), the
#: kernel's pages and the rest.
SMAPS_CLASSES = ("library", "libc", "loader", "libgcc_s", "other_libraries", "program", "heap", "stack",
                 "anonymous", "kernel", "other")
#: The figures of the rollup each probe prints, summed over a cell's two processes as `smaps_rollup_<key>`.
SMAPS_ROLLUP_KEYS = ("rss_kib", "pss_kib", "anonymous_kib", "private_dirty_kib")
#: The libraries a matrix arm is: wz's pico C library and zenoh-pico.
SMAPS_ARM_LIBRARIES = ("libwz_capi_pico", "libzenohpico")
#: A cell's figures of the resident set by part, each the two processes' sum, which the summary and the report
#: carry with W over P as they carry every figure.
SMAPS_FIGURES = tuple(f"smaps_{c}_kib" for c in SMAPS_CLASSES) + tuple(f"smaps_rollup_{k}" for k in SMAPS_ROLLUP_KEYS)
METRICS.update({name: "lower" for name in SMAPS_FIGURES})

PING_KEYS = ("round_trips", "lost", "aborted", "p50_ns", "p90_ns", "p99_ns", "min_ns", "max_ns", "mean_ns",
             "all_round_trips", "cpu_ns")
PONG_KEYS = ("answered", "cpu_ns", "stopped_by")
PUB_KEYS = ("sent", "failed", "elapsed_ns", "cpu_ns", "start_ns", "end_ns")
SUB_KEYS = ("received", "bytes", "window_ns", "cpu_ns", "start_ns", "end_ns")
SUB_END_KEYS = ("total", "last_growth_ns", "peers")
SUB_MARK_KEYS = ("pub_sent", "received_before_end")
#: The last line of a role that ran (perf_probe.c): the program's own peak resident set.
USAGE_KEYS = ("peak_rss_kib",)
#: The peaks of the address space that line carries beside it, each on the host that keeps it: VmPeak on Linux, the
#: peak of the private commit on Windows.
USAGE_PEAK_KEYS = ("vsz_peak_kib", "commit_peak_kib")
#: The line a listener prints of what it reserves of the host, at its open (links=0) and with its links up, and the
#: one it prints in place of the second when fewer came (perf_probe.c listen).
LISTEN_KEYS = ("links", "vsz_kib", "commit_kib")
LISTEN_SHORT_KEYS = ("reached", "of")
#: What the program's transport of the probe holds itself (its threads and their stacks) beside that line: the
#: harness's, taken off the figures so they are the library's (`reserve_figures`). A probe on a transport of the
#: library's own runs no such thread and prints 0.
LISTEN_HARNESS = (("vsz_kib", "harness_vsz_kib"), ("commit_kib", "harness_commit_kib"))
#: How that line starts. Every role prints it as it ends, so it says nothing of why a role ended.
USAGE_PREFIX = "perf_probe usage "
#: The lines a probe prints of its resident set by mapping, when PERF_SMAPS=1 asks (perf_probe.c).
SMAPS_PREFIX = "perf_probe smaps "
#: The lines a probe prints of what it reserves, by mapping and by the library's parts, when PERF_RESERVE_MAP=1
#: asks (perf_probe.c), and the moments it reads the mappings at, in order.
MAP_PREFIX = "perf_probe map "
MAP_STAGES = ("start", "open", "ran")
#: The line a role prints of the heap blocks its window obtained, under the heap shim (perf_probe.c).
HEAP_KEYS = ("blocks", "messages")
HEAP_PREFIX = "perf_probe heap "
#: The transports whose links are reliable streams: a put under congestion control block is delivered there or
#: refused, so one that answered success and never arrived loses its cell (`delivery`). A zenoh-pico peer, whose
#: stream sockets do not block, leaves a batch it could not write whole to no one and answers success
#: (docs/pico-perf-matrix.md section 4).
STREAM_TRANSPORTS = ("tcp", "program")
#: The seconds the subscriber is given, once the publisher printed its result, to hand on its backlog up to the
#: publisher's end marker: the socket buffers of a loopback stream hold seconds of what a slow reader has not read.
DRAIN_S = 20
#: The same wait on a transport of datagrams, which may lose the marker as it loses any put: the figure is then
#: not given, and the cell is not lost for it.
MARK_WAIT_S = 2
#: The arms that are references. A reference whose saturating run on a reliable stream answered success for puts it
#: never delivered is read at the highest rate it delivers whole (`no_drop_rate`, RFC 2544's throughput); wz losing
#: such a put is a lost repetition, a defect, as before.
REFERENCE_ARMS = ("P", "X")
#: A paced run offered its rate when no put failed, its puts took at most OVERRUN_SHARE of its loop and at least
#: OFFERED_SHARE of the rate times the loop were put (nodrop.py's rule).
OFFERED_SHARE = 0.98
OVERRUN_SHARE = 1.02
#: The search asks nothing below this share of what the saturating run delivered a second, and makes at most
#: SEARCH_MAX_RUNS paced runs, each a whole cell, so a cell ends in bounded time; it bisects to nodrop.py's
#: RESOLUTION.
SEARCH_FLOOR_SHARE = 1 / 64
SEARCH_MAX_RUNS = 8


class Disturbed(Lost):
    """A cell whose pinned CPUs something else used in every run: the host's state at that time, which a
    later pass may not meet."""


class Undelivered(Lost):
    """A run on a reliable stream whose library answered success for puts that never reached the subscriber, or
    whose end marker never came. It carries what the run offered and delivered a second, the bounds of a
    reference's search for the highest rate it delivers whole."""

    def __init__(self, why: str, offered: float = 0.0, delivered: float = 0.0, procs: tuple = ()):
        # The base is named, not reached through super(): the Python selftest layer gate joins a bare
        # `.__init__` to every __init__ of the modules this file imports, a thread pool's among them.
        Lost.__init__(self, why)
        self.offered = offered
        self.delivered = delivered
        self.procs = list(procs)


class NotOffered(Lost):
    """A paced run that did not offer the rate it was asked (`offered_shortfall`): the library could not take it."""

    def __init__(self, why: str, procs: tuple = ()):
        Lost.__init__(self, why)
        self.procs = list(procs)


def stall_note(pub: dict[str, str], sub_end: dict[str, str] | None) -> str:
    """Which side stopped, in a throughput cell that delivered nothing in its window, from the publisher's
    line and the subscriber's last one. A publisher that lost its match, or listed no peer at its end, put
    into nothing: a zenoh-pico put that has no subscriber, or no peer, returns success and sends nothing. A
    publisher that kept both while the subscriber's count stopped growing means the subscriber stopped
    taking what was sent."""
    start = int(pub["start_ns"])
    facts = [f"{pub.get('batch_cycles', '?')} batch window(s)", f"{pub['failed']} put(s) failed"]
    lost_match = int(pub.get("lost_match_ns", "0"))
    if lost_match:
        facts.append(f"the publisher matched no subscriber from {(lost_match - start) / 1e9:.2f} s into its loop")
    facts.append(f"the publisher listed {pub.get('peers_at_end', '?')} peer(s) at its end")
    if sub_end is not None:
        grew = int(sub_end["last_growth_ns"])
        when = f"{(grew - start) / 1e9:.2f} s into the publisher's loop" if grew else "never"
        facts.append(f"the subscriber received {sub_end['total']} in all, its count last grew {when}, and it "
                     f"listed {sub_end['peers']} peer(s) at its end")
    if lost_match or pub.get("peers_at_end") == "0":
        side = "the sending side lost the subscriber, and its puts went nowhere"
    elif pub.get("matched_at_end") == "1" and sub_end is not None:
        side = ("the publisher still matched its subscriber at its end, so what stopped is on the receiving "
                "side or the link between")
    else:
        side = "which side stopped is not told by these lines"
    return f"{side} ({'; '.join(facts)})"


# -- the readers ------------------------------------------------------------------------------------------

def fields(text: str, role: str, keys: tuple[str, ...]) -> dict[str, str] | None:
    """The `key=value` words of the last line `perf_probe <role> ...` in `text` that carries every one of
    `keys`, or None when no line does."""
    found = None
    prefix = f"perf_probe {role} "
    for line in text.splitlines():
        if not line.startswith(prefix):
            continue
        words = dict(w.split("=", 1) for w in line[len(prefix):].split() if "=" in w)
        if all(k in words for k in keys):
            found = words
    return found


def last_words(text: str) -> str:
    """What a program said last, for the reason of a lost cell: its last line before the usage line it ends
    with (USAGE_PREFIX), its resident set by mapping (SMAPS_PREFIX), its reservation (MAP_PREFIX) and its heap
    blocks (HEAP_PREFIX), or that line when it said nothing else."""
    lines = [line for line in text.splitlines() if line.strip()]
    ends = (USAGE_PREFIX, SMAPS_PREFIX, MAP_PREFIX, HEAP_PREFIX)
    said = [line for line in lines if not line.startswith(ends)] or lines
    return said[-1][:160] if said else "nothing"


@dataclass(frozen=True)
class Usage:
    """A reaped process's whole CPU and its peak resident set, None when the program did not say it."""

    user_s: float
    sys_s: float
    rss_kib: int | None
    #: What its resident set was made of (`smaps_of`), when the run asked with PERF_SMAPS=1.
    smaps: dict | None = None
    #: The heap blocks its role's window obtained and the messages it counted there (`heap_of`), under the shim.
    heap: dict | None = None
    #: The peaks of its address space it printed (USAGE_PEAK_KEYS), None for one its host keeps no peak of.
    vsz_peak_kib: int | None = None
    commit_peak_kib: int | None = None
    #: What it reserved was made of (`reserve_map`), when the run asked with PERF_RESERVE_MAP=1.
    reserved: dict | None = None


def peak_rss_kib(text: str) -> int | None:
    """The peak resident set a program printed as its last line (perf_probe.c), or None when it printed
    none (it was killed, or /proc gave it no figure)."""
    found = fields(text, "usage", USAGE_KEYS)
    return None if found is None else int(found["peak_rss_kib"])


def usage_peak(text: str, key: str) -> int | None:
    """The peak of the address space, one of USAGE_PEAK_KEYS, a program printed on its usage line, or None when it
    printed none."""
    found = fields(text, "usage", (key,))
    return None if found is None or not found[key].isdigit() else int(found[key])


def listen_lines(text: str) -> dict[int, dict[str, str]]:
    """What a listener printed of what it reserves (LISTEN_KEYS), by the links it held: 0 for its open."""
    held: dict[int, dict[str, str]] = {}
    prefix = "perf_probe listen "
    for line in text.splitlines():
        if not line.startswith(prefix):
            continue
        words = dict(w.split("=", 1) for w in line[len(prefix):].split() if "=" in w)
        if all(k in words and words[k].isdigit() for k in LISTEN_KEYS):
            held[int(words["links"])] = words
    return held


def said_count(said: Mapping[str, str], key: str, absent: int | None = None) -> int | None:
    """The count a listen line said for `key`, or `absent` where it said none (a host that does not count it, or
    a probe that prints no such word)."""
    word = said.get(key)
    return int(word) if word is not None and word.isdigit() else absent


def reserve_figures(text: str, links: int, server: Usage) -> dict:
    """The figures of a reserve cell from what its listener printed: what the process reserved at the open and with
    `links` links up, less what the harness's own threads hold (LISTEN_HARNESS), its resident set and the threads
    of the library where the host counts them, and its peaks. Raises Lost when it printed no open, or listed fewer
    links."""
    held = listen_lines(text)
    if 0 not in held:
        raise Lost(f"the listener said nothing of its open; it said: {last_words(text)}")
    if links not in held:
        short = fields(text, "listen", LISTEN_SHORT_KEYS)
        raise Lost(f"the listener listed {short['reached']} of {short['of']} link(s)" if short is not None
                   else f"the listener did not list {links} link(s); it said: {last_words(text)}")
    figures: dict = {"rss_kib_server": server.rss_kib}
    for suffix, said in (("_open", held[0]), ("", held[links])):
        # Less the stacks of the harness's own threads, so a figure grows with a link by the library alone.
        for key, harness in LISTEN_HARNESS:
            figures[f"{key}{suffix}"] = int(said[key]) - said_count(said, harness, 0)
        resident = said_count(said, "rss_kib")
        if resident is not None:
            figures[f"resident_kib{suffix}"] = resident
        threads = said_count(said, "threads")
        if threads is not None:
            # The process's threads less its main thread and the harness's: the library's own.
            figures[f"library_threads{suffix}"] = threads - 1 - said_count(said, "harness_threads", 0)
    for key, peak in (("vsz_peak_kib", server.vsz_peak_kib), ("commit_peak_kib", server.commit_peak_kib)):
        if peak is not None:
            figures[f"{key}_server"] = peak
    return figures


def heap_of(text: str) -> dict | None:
    """The heap blocks a role's window obtained and the messages it counted there, as ints, from the line it
    printed under the heap shim (perf_probe.c); None when it printed none."""
    found = fields(text, "heap", HEAP_KEYS)
    return None if found is None else {key: int(found[key]) for key in HEAP_KEYS}


def heap_figures(client: dict | None, server: dict | None) -> dict:
    """A cell's heap blocks per message (HEAP_FIGURES): each side's that printed a window of at least one message,
    and their sum only when both did, so a sum never stands for one process."""
    figures: dict = {}
    for side, heap in (("client", client), ("server", server)):
        if heap is not None and heap["messages"] > 0:
            figures[f"heap_blocks_per_msg_{side}"] = heap["blocks"] / heap["messages"]
    if len(figures) == 2:
        figures["heap_blocks_per_msg"] = figures["heap_blocks_per_msg_client"] + figures["heap_blocks_per_msg_server"]
    return figures


#: The file the heap shim writes the sites of a probe's blocks to beside its output (--heap-sites), and the words
#: of the objects whose code it names them by: the arms' libraries (heap_peak.c, HEAP_SITES_OBJECTS).
SITES_SUFFIX = ".sites"
SITES_OBJECTS = ":".join(SMAPS_ARM_LIBRARIES)
#: How a probe's sites file is named (`probe_env`): its cell's tag (`Matrix.cell`) and its role.
SITES_NAME = re.compile(r"r\d+-(?P<arm>[^-.]+)-(?P<transport>[^-.]+)-[bn]-[^-.]+-\d+(?:-paced\d+)?\.(?P<role>[a-z]+)"
                        + re.escape(SITES_SUFFIX))
#: The frames of a block's site that are the allocator's and the collections' own code, which every block passes
#: through, so the site is named by the frames after them (`site_of`): the standard library's, and wz's own heap
#: and its tables' columns taken on use (`wz_session_core::on_use`, `slot_map`), whose caller is the table.
SITE_PLUMBING = ("alloc::", "__rust_", "__rdl_", "__rg_", "core::ptr::", "hashbrown::", "wz_heap::",
                 "wz_session_core::on_use::", "wz_session_core::slot_map::", "<wz_session_core::slot_map::RawSlots>")
#: The frames of a site's name past its plumbing.
SITE_DEPTH = 3
#: What a build whose blocks are named by site is compiled with besides its own flags: every frame keeps its
#: caller's frame pointer and return address, the chain the heap shim names a block's callers by (heap_peak.c).
#: The C compiler's words, and rustc's, which keep them in the standard library's code each crate compiles too.
FRAME_POINTER_CFLAGS = ("-fno-omit-frame-pointer",)
FRAME_POINTER_RUSTFLAGS = ("-C", "force-frame-pointers=yes")


def frame_pointer_env(env: Mapping[str, str]) -> dict[str, str]:
    """`env` (the gate's, `capability_cost_gate.build_env`) for a build with frame pointers in every frame:
    FRAME_POINTER_RUSTFLAGS after the rustc flags it gives, in the encoded variable cargo reads first
    (`capability_cost_gate.with_rustflags`), and FRAME_POINTER_CFLAGS after the C flags the cc crate and CMake
    read (`build_normalization.C_FLAGS`)."""
    import build_normalization
    import capability_cost_gate as cost

    kept = cost.with_rustflags(env, list(FRAME_POINTER_RUSTFLAGS))
    for name in build_normalization.C_FLAGS:
        kept[name] = " ".join(word for word in (kept.get(name, ""), *FRAME_POINTER_CFLAGS) if word)
    return kept


def frame_pointer_refusal(builds: Mapping[str, object] | None, heap_sites: bool) -> str | None:
    """Why a run, or a reading of one, is refused for how its arms were built, or None. `builds` is the arms'
    record (`reference`'s reference.json; None when the run names none) and `heap_sites` whether the blocks
    are named by site. A site is the chain of frame pointers, which only arms built with them keep
    (`reference` and `wz-arm --frame-pointers`); arms built so are a build for that reading alone, whose code
    is neither the packaged code nor the code timed and sized, so nothing else reads them."""
    kept = bool(builds) and builds.get("frame_pointers") is True
    if heap_sites and not kept:
        return ("the heap's blocks are named by site by the chain of frame pointers, and the arms were not built "
                "with them (`reference` and `wz-arm --frame-pointers`, as `scripts/pico-compare.sh heap-count` "
                "builds a run with sites)")
    if kept and not heap_sites:
        return ("the arms were built with frame pointers, a build for naming the heap's blocks by site alone "
                "(--heap-sites): their code is not the code packaged, timed or sized")
    return None


#: The test of the shim's sites: a block obtained where a call that returned left its words on the stack.
HEAP_SHIM_TEST = HERE / "heap_peak_test.c"


def heap_shim_test(work: pathlib.Path) -> tuple[int, str]:
    """heap_peak_test.c over the heap shim (heap_peak.c), the shim, the test's library and its program built in
    `work` with frame pointers (FRAME_POINTER_CFLAGS), as a run with sites builds the arms, and run under the shim
    writing the sites of its blocks: the test's exit (0 when the block's frames are the calls under way, the
    allocating call innermost; 1 when one is a call that had returned or the innermost is not the allocating
    call; 2 when the shim wrote no site of it) and what it printed. A build that failed is (2, what the
    compiler printed)."""
    shim, library, program = work / "heap_peak.so", work / "libheap_site_test.so", work / "heap_peak_test"
    words = ["cc", "-O2", *FRAME_POINTER_CFLAGS]
    for build in ([*words, "-shared", "-fPIC", "-o", str(shim), str(HERE / "heap_peak.c")],
                  [*words, "-shared", "-fPIC", "-DHEAP_SITE_TEST_LIBRARY", "-o", str(library), str(HEAP_SHIM_TEST)],
                  [*words, "-o", str(program), str(HEAP_SHIM_TEST), f"-L{work}", "-lheap_site_test",
                   f"-Wl,-rpath,{work}"]):
        built = subprocess.run(build, capture_output=True, text=True)
        if built.returncode != 0:
            return 2, built.stdout + built.stderr
    sites = work / "sites"
    env = {**os.environ, "LD_PRELOAD": str(shim), "HEAP_SITES_FILE": str(sites),
           "HEAP_SITES_OBJECTS": "libheap_site_test", "HEAP_SITES_MIN": "1"}
    ran = subprocess.run([str(program), str(sites)], capture_output=True, text=True, env=env)
    return ran.returncode, ran.stdout + ran.stderr


def held_sites(text: str) -> list[tuple[int, list[int]]] | None:
    """The blocks a role held where its probe marked its end (perf_probe.c, `heap_mark`), as (bytes, frames) from
    what the heap shim wrote (heap_peak.c, HEAP_SITES_FILE): each block obtained and not given back before the
    first mark; None when no mark was written (the role did not end, or the run asked for no sites). A line cut short
    by a process stopped as it wrote is not read."""
    live: dict[int, tuple[int, list[int]]] = {}
    for line in text.splitlines():
        words = line.split()
        try:
            if words == ["m"]:
                return list(live.values())
            if words[:1] == ["a"] and len(words) in (3, 4):
                live[int(words[1], 16)] = (int(words[2]), [int(f, 16) for f in words[3].split(",")]
                                           if len(words) == 4 else [])
            elif words[:1] == ["f"] and len(words) == 2:
                live.pop(int(words[1], 16), None)
        except ValueError:
            continue
    return None


def frame_names(frames: list[int], symbols: list[tuple[int, int, str]]) -> list[str]:
    """The functions a block's `frames` (offsets in its object) lie in, by `symbols` (address, size, demangled name,
    sorted by address), innermost first; a frame in no function is left out."""
    starts = [address for address, _, _ in symbols]
    named = []
    for frame in frames:
        at = bisect.bisect_right(starts, frame) - 1
        if at >= 0 and frame < symbols[at][0] + symbols[at][1]:
            named.append(symbols[at][2])
    return named


def site_of(frames: list[int], symbols: list[tuple[int, int, str]]) -> str:
    """What a block's `frames` name (`frame_names`): the first SITE_DEPTH functions past the allocator's plumbing
    (SITE_PLUMBING), innermost first, `<` between; the plumbing itself where no frame lies past it; `unnamed` where
    no frame lies in a function."""
    named = frame_names(frames, symbols)
    owners = [name for name in named if not name.startswith(SITE_PLUMBING) and "CHeap" not in name]
    shown = (owners or named)[:SITE_DEPTH]
    return " < ".join(short_name(name) for name in shown) if shown else "unnamed"


def short_name(name: str) -> str:
    """A demangled name as a site shows it: its path, and a qualified one's (`<T as Trait>::f`), whole; each generic
    argument of its types by the last part of its path, and theirs as `<..>`. The types every instantiation of the
    engine repeats are left out, and a table's kind (`SlotMap<WriteFilter, ..>`) kept."""
    base = 1 if name.startswith("<") else 0
    out: list[str] = []
    depth = 0
    segment = ""
    at = 0
    while at < len(name):
        char = name[at]
        level = depth - base
        if char == ":" and name.startswith("::", at) and level == 1:
            segment = ""
            at += 2
            continue
        if char == "<":
            if level == 1:
                out.append(segment)
                segment = ""
                out.append("<..")
            elif level < 1:
                out.append(char)
            depth += 1
        elif char == ">":
            if level == 1:
                out.append(segment)
                segment = ""
            if level <= 2:
                out.append(char)
            depth -= 1
        elif level <= 0:
            out.append(char)
        elif level == 1:
            if char in ", ":
                out.append(segment + char)
                segment = ""
            else:
                segment += char
        at += 1
    return "".join(out) + segment


def sites_report(blocks: list[tuple[int, list[int]]],
                 symbols: list[tuple[int, int, str]]) -> list[tuple[str, int, int]]:
    """The blocks a role held (`held_sites`) summed by their site (`site_of`), as (site, bytes, blocks), the most
    bytes first."""
    ordered = sorted(symbols)
    by_site: dict[str, list[int]] = {}
    for size, frames in blocks:
        held = by_site.setdefault(site_of(frames, ordered), [0, 0])
        held[0] += size
        held[1] += 1
    return sorted(((site, held[0], held[1]) for site, held in by_site.items()), key=lambda row: (-row[1], row[0]))


def whole_sites(blocks: list[tuple[int, list[int]]], symbols: list[tuple[int, int, str]],
                size: int) -> list[tuple[str, int]]:
    """The blocks of `size` bytes a role held (`held_sites`), each by every function its frames lie in, the
    plumbing that `site_of` leaves out among them, innermost first: (frames, blocks), the most blocks first. What
    names the column or the collection a block is, where the frames past the plumbing name only its caller."""
    ordered = sorted(symbols)
    by_frames: dict[str, int] = {}
    for held, frames in blocks:
        if held == size:
            named = " < ".join(short_name(name) for name in frame_names(frames, ordered)) or "unnamed"
            by_frames[named] = by_frames.get(named, 0) + 1
    return sorted(by_frames.items(), key=lambda row: (-row[1], row[0]))


def smaps_class(name: str) -> str:
    """The part of the resident set (SMAPS_CLASSES) a mapping of the name /proc/self/smaps gives it is."""
    if not name:
        return "anonymous"
    if name == "[heap]":
        return "heap"
    if name == "[stack]":
        return "stack"
    if name in ("[vdso]", "[vvar]", "[vvar_vclock]", "[vsyscall]"):
        return "kernel"
    if name.startswith("["):
        return "other"
    base = name.rsplit("/", 1)[-1]
    if base.startswith(SMAPS_ARM_LIBRARIES):
        return "library"
    if base.startswith("libc.so"):
        return "libc"
    if base.startswith("ld-linux"):
        return "loader"
    if base.startswith("libgcc_s"):
        return "libgcc_s"
    if base.startswith("perf_probe"):
        return "program"
    if ".so" in base:
        return "other_libraries"
    return "other"


def smaps_of(text: str) -> dict | None:
    """What a program printed of its resident set (perf_probe.c, PERF_SMAPS=1): its rollup's figures, the
    resident KiB of each part (SMAPS_CLASSES, every part present, 0 for none) and each mapping as it printed
    it, an executable mapping of a file with the pages of it the process held (`page_map`, a hex digit for
    four pages, lowest first); None when it printed no rollup (the run did not ask, or /proc gave nothing)."""
    rollup = None
    regions = []
    pages: dict[str, dict] = {}
    for line in text.splitlines():
        if line.startswith(SMAPS_PREFIX + "rollup "):
            words = dict(w.split("=", 1) for w in line[len(SMAPS_PREFIX + "rollup "):].split() if "=" in w)
            rollup = {k: int(words[k]) for k in SMAPS_ROLLUP_KEYS if k in words}
        elif line.startswith(SMAPS_PREFIX + "region "):
            head, _, name = line[len(SMAPS_PREFIX + "region "):].partition("name=")
            words = dict(w.split("=", 1) for w in head.split() if "=" in w)
            regions.append({"name": name.strip(), "perms": words.get("perms", ""),
                            "size_kib": int(words.get("size_kib", 0)), "rss_kib": int(words.get("rss_kib", 0)),
                            "private_dirty_kib": int(words.get("private_dirty_kib", 0)),
                            "start": words.get("start", "")})
        elif line.startswith(SMAPS_PREFIX + "pages "):
            words = dict(w.split("=", 1) for w in line[len(SMAPS_PREFIX + "pages "):].split() if "=" in w)
            pages[words.get("start", "")] = {"pages": int(words.get("pages", 0)),
                                             "present_pages": int(words.get("present", 0)),
                                             "page_map": words.get("map", "")}
    if rollup is None:
        return None
    for region in regions:
        region.update(pages.get(region["start"], {}))
    parts = dict.fromkeys(SMAPS_CLASSES, 0)
    for region in regions:
        parts[smaps_class(region["name"])] += region["rss_kib"]
    return {"rollup": rollup, "parts": parts, "regions": regions}


def smaps_figures(client: dict | None, server: dict | None) -> dict:
    """A cell's figures of its resident set by part (SMAPS_FIGURES), each the two processes' sum, and each
    side's reading; none when a side printed none, so a sum never stands for one process."""
    if client is None or server is None:
        return {}
    figures: dict = {f"smaps_{c}_kib": client["parts"][c] + server["parts"][c] for c in SMAPS_CLASSES}
    for key in SMAPS_ROLLUP_KEYS:
        if key in client["rollup"] and key in server["rollup"]:
            figures[f"smaps_rollup_{key}"] = client["rollup"][key] + server["rollup"][key]
    figures["smaps_client"] = client
    figures["smaps_server"] = server
    return figures


def reserve_map(text: str) -> dict | None:
    """What a program printed of what it reserves (perf_probe.c, PERF_RESERVE_MAP=1): its mappings at each stage
    (MAP_STAGES) it reached, and the parts its library states, the most bytes first; None when it printed none."""
    stages: dict[str, list[dict]] = {}
    parts: list[dict] = []
    for line in text.splitlines():
        if not line.startswith(MAP_PREFIX):
            continue
        kind, _, rest = line[len(MAP_PREFIX):].partition(" ")
        head, _, name = rest.partition("name=")
        words = dict(w.split("=", 1) for w in head.split() if "=" in w)
        if kind == "region" and words.get("stage") in MAP_STAGES and "name=" in rest:
            stages.setdefault(words["stage"], []).append(
                {"start": words["start"], "size_kib": int(words["size_kib"]), "rss_kib": int(words["rss_kib"]),
                 "name": name.strip()})
        elif kind == "part" and "name=" in rest:
            parts.append({"of": words["of"], "bytes": int(words["bytes"]), "count": int(words["count"]),
                          "entry": int(words["entry"]), "basis": words["basis"], "name": name.strip()})
    if not stages:
        return None
    return {"stages": stages, "parts": sorted(parts, key=lambda part: -part["bytes"])}


def mapping_growth(before: list[dict], after: list[dict]) -> list[tuple[str, int, int, int]]:
    """What the mappings grew by between two stages: for each size of a part (`smaps_class`) that is new or larger,
    the part, how many there are, the KiB each reserves past what it reserved, and the KiB of them all that are
    resident past what was; the most reserved first. A mapping is its start's, so one the host merged with its
    neighbour reads as that neighbour's growth."""
    was = {region["start"]: region for region in before}
    grown: dict[tuple[str, int], list[int]] = {}
    for region in after:
        old = was.get(region["start"], {"size_kib": 0, "rss_kib": 0})
        size, resident = region["size_kib"] - old["size_kib"], region["rss_kib"] - old["rss_kib"]
        if size or resident:
            row = grown.setdefault((smaps_class(region["name"]), size), [0, 0])
            row[0] += 1
            row[1] += resident
    return sorted(((part, count, size, resident) for (part, size), (count, resident) in grown.items()),
                  key=lambda row: (-row[1] * row[2], row[0], -row[3]))


#: The sides of a cell by what their session does on a transport of links: the server listens, the client dials.
MAP_SIDES = (("server", "listening"), ("client", "dialling"))


def reserve_map_lines(cells: list[dict]) -> list[str]:
    """What each arm's reservation is made of, from the first measured repetition of an arm on a transport that
    asked: each side's mappings as each stage made them, their sums, and the library's parts."""
    out: list[str] = []
    seen: set[tuple] = set()
    for cell in cells:
        key = (cell["transport"], cell["arm"])
        if cell.get("status") != "measured" or key in seen:
            continue
        for side, does in MAP_SIDES:
            reading = cell["figures"].get(f"reserve_map_{side}")
            if not reading:
                continue
            seen.add(key)
            out.append(f"reserved by mapping: {cell['arm']} {cell['transport']} {side} ({does}), "
                       f"{cell['workload']} of {cell['size']} bytes")
            before: list[dict] = []
            for stage in MAP_STAGES:
                regions = reading["stages"].get(stage)
                if regions is None:
                    continue
                out.append(f"  {stage}: {sum(r['size_kib'] for r in regions)} KiB reserved, "
                           f"{sum(r['rss_kib'] for r in regions)} KiB resident")
                for part, count, size, resident in mapping_growth(before, regions):
                    out.append(f"    {part:<16} {count:>3} x {size:>7} KiB reserved {resident:>7} KiB resident")
                before = regions
            for part in reading["parts"]:
                if part["bytes"]:
                    out.append(f"    {part['of']:<8} {part['bytes'] / 1024:>9.1f} KiB = {part['count']} x "
                               f"{part['entry']} B  {part['name']} ({part['basis']})")
    return out


# -- which code of a library a run holds resident (docs/size/win-budget/rss.md, R3) ------------------------------

#: A demangled name with no path is one of the pico ABI's C doors when it carries a door's prefix.
C_DOOR_PREFIXES = ("z_", "ze_", "zp_", "wz_", "_z_")
#: The planes a perf run never calls, by a word their symbols' names carry (rss.md section 2.1); the groups
#: overlap the crates.
UNCALLED_NAME_GROUPS = (("advanced", ("advanced",)), ("liveliness", ("liveliness", "token")),
                        ("scouting", ("scout",)), ("connectivity", ("connectivity",)),
                        ("float formatting", ("flt2dec", "float")), ("digest", ("sha2", "digest")))
#: The page the probe's page map counts in (perf_probe.c, print_pages, on the hosts the matrix runs on).
PAGE_BYTES = 4096


def present_pages(page_map: str, pages: int) -> set[int]:
    """The pages a probe's `page_map` says were present (perf_probe.c, print_pages): a hex digit for four
    pages, the lowest page in the lowest bit of the first digit; none at or past `pages`."""
    out: set[int] = set()
    for at, digit in enumerate(page_map):
        value = int(digit, 16)
        out.update(at * 4 + bit for bit in range(4) if value >> bit & 1 and at * 4 + bit < pages)
    return out


def symbol_crate(name: str) -> str:
    """The crate a demangled text symbol is counted at: the first segment of its path (a generic at the
    crate that defines it, an impl at its type's), `C doors` for an unmangled door, `other` for the rest."""
    path = name.lstrip("<&*")
    if "::" not in path:
        return "C doors" if path.startswith(C_DOOR_PREFIXES) else "other"
    crate = path.split("::", 1)[0]
    return crate if re.fullmatch(r"[A-Za-z_][A-Za-z0-9_]*", crate) else "other"


def resident_text(symbols: list[tuple[int, int, str]], base: int, pages: set[int]) -> dict:
    """For each crate (`crates`) and each group of UNCALLED_NAME_GROUPS (`groups`): the bytes of its text
    symbols (`text`) and the bytes of them on `pages` (`resident`), the present pages of a mapping whose
    first page starts at the address `base`. A resident byte is one a fault brought in, by the run's own
    execution or by fault-around; the page map does not tell the two apart."""
    out: dict = {"crates": {}, "groups": {}}
    for addr, size, name in symbols:
        on = 0
        if size:
            for page in range((addr - base) // PAGE_BYTES, (addr + size - 1 - base) // PAGE_BYTES + 1):
                if page in pages:
                    on += (min(addr + size, base + (page + 1) * PAGE_BYTES)
                           - max(addr, base + page * PAGE_BYTES))
        lower = name.lower()
        rows = [out["crates"].setdefault(symbol_crate(name), {"text": 0, "resident": 0})]
        rows += [out["groups"].setdefault(group, {"text": 0, "resident": 0})
                 for group, words in UNCALLED_NAME_GROUPS if any(word in lower for word in words)]
        for row in rows:
            row["text"] += size
            row["resident"] += on
    return out


def library_regions(doc: dict, arm: str, library: str) -> list[tuple[str, dict]]:
    """Each executable mapping of `library` (its file name) with a page map that a probe of arm `arm` printed in a
    run's result, with the role it was read in, `<transport> <workload> <client|server>`."""
    out: list[tuple[str, dict]] = []
    for cell in doc.get("cells", []):
        if cell.get("arm") != arm:
            continue
        for side in ("client", "server"):
            reading = (cell.get("figures") or {}).get(f"smaps_{side}") or {}
            for region in reading.get("regions", []):
                if pathlib.Path(region.get("name", "")).name == library and region.get("page_map"):
                    out.append((f"{cell.get('transport')} {cell.get('workload')} {side}", region))
    return out


def role_pages(doc: dict, arm: str, library: str) -> dict[str, tuple[set[int], int]]:
    """The present pages of `library`'s executable mapping (its file name) in each role of arm `arm` of a
    run's result, by `<transport> <workload> <client|server>`, the union over that role's cells, with the
    pages of the mapping; a role whose probes printed no page map is absent."""
    out: dict[str, tuple[set[int], int]] = {}
    for key, region in library_regions(doc, arm, library):
        pages, count = out.get(key, (set(), 0))
        pages |= present_pages(region["page_map"], region.get("pages", 0))
        out[key] = (pages, max(count, region.get("pages", 0)))
    return out


def outside_run(pages: set[int], start: int, base: int, run_end: int) -> set[int]:
    """Of the present `pages` of a library's executable mapping, those in no fault-around window that reaches the
    run's laid-out code. The mapping starts at the virtual address `start` with the page of the file's address
    `base`, and what lies from there to `run_end` (the file's address RUN_TEXT_SECTION ends at) is the code
    ahead of `.text`, the PLT among it, and the list's functions. A fault maps pages only inside the window of
    FAULT_AROUND_BYTES of the address space that holds it, so a page present past the window of the run's last
    byte was mapped by a fault past it: code ran there that the list does not place."""
    last = (start + run_end - base - 1) // FAULT_AROUND_BYTES
    return {page for page in pages if (start + page * PAGE_BYTES) // FAULT_AROUND_BYTES > last}


def role_outside_run(doc: dict, arm: str, library: str, base: int, run_end: int) -> dict[str, set[int]]:
    """For each role of `role_pages`, the pages of `library` its processes held outside the windows of the run's
    laid-out code (`outside_run`, each process by the address its own mapping started at, since the windows are
    the address space's and each process maps the library elsewhere), the union over them. A page map with no
    start address is refused (Refused): its windows cannot be told."""
    out: dict[str, set[int]] = {}
    for key, region in library_regions(doc, arm, library):
        try:
            start = int(region.get("start", ""), 16)
        except ValueError:
            raise Refused(f"a page map of {library} in role {key} has no start address") from None
        pages = present_pages(region["page_map"], region.get("pages", 0))
        out.setdefault(key, set()).update(outside_run(pages, start, base, run_end))
    return out


def cmd_resident_text(result: pathlib.Path, library: pathlib.Path, arm: str) -> int:
    """Each role's resident code of `library` in a run made with PERF_SMAPS=1, named by crate and by the planes
    a run never calls (rss.md R3), and for a library whose text a run-text list laid out (`run_section`) the
    pages each role held outside the windows of that code, named by crate (`role_outside_run`, rss.md section
    5.4): exit 0 when it named some and none lay outside, 1 when a role held code outside the laid-out run (a
    function the list does not place ran: the list is stale), 2 when an input was refused, 3 when the run
    printed no page map of that library for arm `arm`."""
    try:
        doc = json.loads(result.read_text(encoding="utf-8"))
        data = library.read_bytes()
        vaddr, _ = exec_segment(data)
        span = run_section(data)
        listing = symbol_listing.defined(library, "-S")
    except (OSError, ValueError, struct.error, subprocess.CalledProcessError, Refused) as why:
        print(f"perf-matrix: resident-text refused: {why}", file=sys.stderr, flush=True)
        return 2
    name = library.resolve().name
    roles = role_pages(doc, arm, name)
    if not roles:
        print(f"perf-matrix: resident-text NOT-MEASURED, {result} holds no page map of {library.name} for arm "
              f"{arm} (a run with PERF_SMAPS=1 prints one)", flush=True)
        return 3
    symbols = text_symbols(listing)
    base = vaddr - vaddr % PAGE_BYTES
    try:
        outside = {} if span is None else role_outside_run(doc, arm, name, base, span[0] + span[1])
    except Refused as why:
        print(f"perf-matrix: resident-text refused: {why}", file=sys.stderr, flush=True)
        return 2
    for role, (pages, mapped) in sorted(roles.items()):
        named = resident_text(symbols, base, pages)
        print(f"resident-text {arm} {role}: {len(pages)} of {mapped} page(s) present", flush=True)
        for kind in ("crates", "groups"):
            for key, row in sorted(named[kind].items(), key=lambda item: (-item[1]["resident"], item[0])):
                print(f"  {kind[:-1]} {key}: {row['resident']} of {row['text']} byte(s) resident", flush=True)
        if span is not None:
            held = outside.get(role, set())
            print(f"  outside the laid-out run: {len(held)} page(s)", flush=True)
            stray = resident_text(symbols, base, held)["crates"]
            for key, row in sorted(stray.items(), key=lambda item: (-item[1]["resident"], item[0])):
                if row["resident"]:
                    print(f"    crate {key}: {row['resident']} byte(s) resident", flush=True)
    if span is None:
        print(f"perf-matrix: resident-text {library.name} has no {RUN_TEXT_SECTION}: its text lies in the "
              "linker's own order", flush=True)
        return 0
    stale = sorted(role for role, held in outside.items() if held)
    if stale:
        print(f"perf-matrix: resident-text STALE, {len(stale)} role(s) held code of {library.name} outside its "
              f"laid-out run ({'; '.join(stale)}): a function the list does not place ran, so the plan is made "
              "again by a trace of the build (`scripts/pico-compare.sh perf`, perf_matrix.py lay-out)", flush=True)
        return 1
    print(f"perf-matrix: resident-text every role held the code of {library.name} inside the windows of its "
          f"laid-out run ({span[1]} byte(s) of {RUN_TEXT_SECTION})", flush=True)
    return 0


def usage_of(proc: Process) -> Usage:
    """The CPU of the reaped child and the peak resident set the program printed. The maxrss of the reaped
    child is not that figure: Linux keeps the resident set a process had before its exec as a floor of it,
    and the child is a copy of this runner until it executes the program."""
    text = proc.text()
    rss, smaps, heap = peak_rss_kib(text), smaps_of(text), heap_of(text)
    vsz, commit = (usage_peak(text, key) for key in USAGE_PEAK_KEYS)
    said = (rss, smaps, heap, vsz, commit, reserve_map(text))
    if proc.rusage is None:
        return Usage(0.0, 0.0, *said)
    return Usage(proc.rusage.ru_utime, proc.rusage.ru_stime, *said)


def process_figures(client: Usage, server: Usage) -> dict:
    both = None if client.rss_kib is None or server.rss_kib is None else client.rss_kib + server.rss_kib
    figures = {"cpu_user_s_client": client.user_s, "cpu_sys_s_client": client.sys_s,
               "cpu_user_s_server": server.user_s, "cpu_sys_s_server": server.sys_s,
               "rss_kib_client": client.rss_kib, "rss_kib_server": server.rss_kib, "rss_kib": both}
    # A peak only where both sides printed it: a host keeps one of the two, and a library before the line none.
    for key, c, s in (("vsz_peak_kib", client.vsz_peak_kib, server.vsz_peak_kib),
                      ("commit_peak_kib", client.commit_peak_kib, server.commit_peak_kib)):
        if c is not None and s is not None:
            figures.update({f"{key}_client": c, f"{key}_server": s, key: c + s})
    figures.update(smaps_figures(client.smaps, server.smaps))
    figures.update(heap_figures(client.heap, server.heap))
    figures.update({f"reserve_map_{side}": usage.reserved for side, usage in (("client", client), ("server", server))
                    if usage.reserved is not None})
    return figures


def rtt_figures(ping: dict[str, str], pong: dict[str, str] | None, client: Usage,
                server: Usage) -> dict[str, float | None]:
    """The figures of a round-trip cell from what ping and pong printed. Raises Lost when no round trip
    was counted. pong's CPU per round trip is None when it was stopped by a signal: its window then holds
    the idle time after the last ping."""
    counted = int(ping["round_trips"])
    if counted == 0:
        raise Lost(f"no round trip came back ({ping['lost']} lost)")
    figures: dict[str, float | None] = {
        "rtt_p50_us": int(ping["p50_ns"]) / 1e3, "rtt_p90_us": int(ping["p90_ns"]) / 1e3,
        "rtt_p99_us": int(ping["p99_ns"]) / 1e3, "rtt_mean_us": int(ping["mean_ns"]) / 1e3,
        "rtt_min_us": int(ping["min_ns"]) / 1e3, "rtt_max_us": int(ping["max_ns"]) / 1e3,
        "round_trips": counted, "lost": int(ping["lost"]),
        "ping_cpu_ns_per_rtt": int(ping["cpu_ns"]) / max(1, int(ping["all_round_trips"])),
        "pong_cpu_ns_per_rtt": None,
    }
    if pong is not None and pong["stopped_by"] == "stop" and int(pong["answered"]) > 0:
        figures["pong_cpu_ns_per_rtt"] = int(pong["cpu_ns"]) / int(pong["answered"])
    figures.update(process_figures(client, server))
    return figures


def thr_figures(pub: dict[str, str], sub: dict[str, str], client: Usage,
                server: Usage) -> dict[str, float | None]:
    """The figures of a throughput cell from what pub and sub printed. Raises Lost when the subscriber's
    window did not lie inside the publisher's loop, or nothing was delivered in it."""
    if not int(pub["start_ns"]) <= int(sub["start_ns"]) <= int(sub["end_ns"]) <= int(pub["end_ns"]):
        raise Lost("the subscriber's window was not inside the publisher's loop "
                   f"(window {sub['start_ns']}..{sub['end_ns']}, loop {pub['start_ns']}..{pub['end_ns']})")
    received, sent = int(sub["received"]), int(pub["sent"])
    if received == 0 or sent == 0:
        raise Lost(f"{sent} put, {received} delivered in the window")
    window_s = int(sub["window_ns"]) / 1e9
    pub_cpu = int(pub["cpu_ns"]) / sent
    sub_cpu = int(sub["cpu_ns"]) / received
    figures: dict[str, float | None] = {
        "msgs_per_s": received / window_s, "bytes_per_s": int(sub["bytes"]) / window_s,
        "offered_msgs_per_s": sent / (int(pub["elapsed_ns"]) / 1e9), "put_failed": int(pub["failed"]),
        "cpu_ns_per_msg_pub": pub_cpu, "cpu_ns_per_msg_sub": sub_cpu, "cpu_ns_per_msg": pub_cpu + sub_cpu,
    }
    figures.update(process_figures(client, server))
    return figures


def delivery(transport: str, put: dict[str, str], mark: dict[str, str] | None) -> int | None:
    """The puts that answered success and had not been handed to the subscriber when the publisher's first end
    marker reached it, or None when no marker did. On a reliable stream (STREAM_TRANSPORTS) a put under congestion
    control block is delivered or refused, so a put that answered success and was not delivered, or a marker that
    never came, loses the cell (Undelivered), and so does more delivered than put (Lost); on a transport of
    datagrams the count is a figure of the cell."""
    sent = int(put["sent"])
    stream = transport in STREAM_TRANSPORTS
    if mark is None:
        if stream:
            raise Undelivered(f"the publisher's end marker ({put.get('end_marks', '?')} put(s) of it answered "
                              f"success) did not reach the subscriber in {DRAIN_S} s, on a reliable stream under "
                              "congestion control block")
        return None
    if int(mark["pub_sent"]) != sent:
        raise Lost(f"the end marker carried {mark['pub_sent']} puts and the publisher said {sent}")
    missing = sent - int(mark["received_before_end"])
    said = (f"{sent} puts answered success and {mark['received_before_end']} reached the subscriber before the "
            "publisher's end marker, on a reliable stream under congestion control block: ")
    if stream and missing > 0:
        raise Undelivered(said + f"{missing} answered success and were never delivered")
    if stream and missing < 0:
        raise Lost(said + f"{-missing} more were delivered than were put")
    return missing


def no_drop_rules() -> dict:
    """The rules of `no_drop_rate` and `offered_shortfall` as a plan states them to the Windows runner, which
    searches as this module does."""
    return {"arms": list(REFERENCE_ARMS), "offered_share": OFFERED_SHARE, "overrun_share": OVERRUN_SHARE,
            "resolution": RESOLUTION, "floor_share": SEARCH_FLOOR_SHARE, "max_runs": SEARCH_MAX_RUNS}


def offered_shortfall(put: dict[str, str], rate: float, seconds: float) -> str | None:
    """Why a paced run did not offer `rate` puts a second over its loop of `seconds`, or None when it did: no put
    failed, the puts took at most OVERRUN_SHARE of the loop, and at least OFFERED_SHARE of the rate times the loop
    were put (nodrop.py's rule). A slot begun late is not a shortfall by itself: the slots after it put what was
    owed."""
    reasons = []
    failed, sent, elapsed = int(put["failed"]), int(put["sent"]), int(put["elapsed_ns"]) / 1e9
    if failed:
        reasons.append(f"{failed} put(s) failed")
    if elapsed > seconds * OVERRUN_SHARE:
        reasons.append(f"the puts took {elapsed:.2f} s of {seconds:g}")
    if sent < OFFERED_SHARE * rate * seconds:
        reasons.append(f"{sent} put of {rate * seconds:.0f} offered")
    return "; ".join(reasons) or None


def no_drop_rate(paced, offered: float, delivered: float) -> tuple[float | None, object, list[str]]:
    """RFC 2544's throughput of a reference whose saturating run, offering `offered` puts a second, delivered
    `delivered` a second and lost some it answered success for: the highest rate at which a paced run delivers
    every put it offered, bisected to RESOLUTION. `paced(rate)` runs the cell at that rate and returns what it
    read; it raises Undelivered or NotOffered when the rate fails, and anything else it raises ends the search.
    The first rate asked is just under what the saturating run delivered (or offered, when its subscriber was handed
    nothing in its window), the likeliest bound; a rate that fails
    is halved until one stands or SEARCH_FLOOR_SHARE of it is passed, and at most SEARCH_MAX_RUNS runs are made.
    Returns the rate, what its run read and one line per run, or None and None when no rate stood."""
    log: list[str] = []
    failing = max(offered, delivered)
    # A run whose subscriber was handed nothing in its window gives no delivered rate; its offered one bounds it.
    base = delivered if delivered > 0 else offered
    floor = base * SEARCH_FLOOR_SHARE
    rate = base * (1 - RESOLUTION)
    best: tuple[float, object] | None = None

    def tried(at: float) -> bool:
        nonlocal best, failing
        try:
            found = paced(at)
        except (Undelivered, NotOffered) as why:
            failing = at
            log.append(f"{at:.0f} a second: {why}")
            return False
        best = (at, found)
        log.append(f"{at:.0f} a second: delivered whole")
        return True

    while best is None:
        if rate < floor or len(log) >= SEARCH_MAX_RUNS:
            return None, None, log
        if not tried(rate):
            rate /= 2
    while failing - best[0] > RESOLUTION * best[0] and len(log) < SEARCH_MAX_RUNS:
        tried((failing + best[0]) / 2)
    return best[0], best[1], log


def endpoint_args(transport: str, port: int, name: str) -> tuple[list[str], list[str]]:
    """The arguments of the server side and of the client side of `transport`. On a transport that carries
    declarations the client side waits until its publisher matches a subscriber (perf_probe.c -M): a
    zenoh-pico publisher sends nothing, and still counts the put, while it knows of no subscriber. A
    group of the pico preset carries no declarations and sends every put, so it has nothing to wait for."""
    if transport == "tcp":
        where = f"tcp/127.0.0.1:{port}"
        return ["-l", where], ["-e", where, "-M"]
    if transport == "udp":
        where = f"udp/127.0.0.1:{port}"
        return ["-l", where], ["-e", where, "-M"]
    if transport == "multicast":
        where = f"udp/{GROUP}:{port}#iface=lo"
        return ["-l", where], ["-l", where]
    if transport == "program":
        return ["-l", PROGRAM_LOCATOR, "-T", name], ["-e", PROGRAM_LOCATOR, "-T", name, "-M"]
    raise ValueError(f"no transport {transport}")


def server_socket(transport: str, port: int, name: str) -> tuple[str, str]:
    """The socket the server side of `transport` binds, as readiness.py lists it: a TCP listener on the port, a UDP
    socket on it (a group's member binds the group's port), or the program transport's listening AF_UNIX stream of
    the abstract `name`. The client side is started once the kernel lists it, not after a lead of time."""
    if transport == "tcp":
        return "tcp", str(port)
    if transport in ("udp", "multicast"):
        return "udp", str(port)
    if transport == "program":
        return "unix", name
    raise ValueError(f"no transport {transport}")


def binary_name(arm: str, transport: str, absent: dict[tuple[str, str], str]) -> str | None:
    """The program a cell runs, or None when the arm has no such transport (`absent`, of `not_applicable`)."""
    if (arm, transport) in absent:
        return None
    if transport == "program":
        return f"perf_probe_{arm}app"
    if transport == "udp" and arm in WZ_ARMS:
        return f"perf_probe_{arm}udp"
    return f"perf_probe_{arm}"


#: The probe's source, and the switch of its builds against wz's library, which state before the open the
#: counts PROBE_LIMITS_MACRO names: a session of the pico ABI opens its tables at fewer.
PROBE_SOURCE = HERE / "perf_probe.c"
WZ_PROBE_SWITCH = "PERF_WZ_ARM"
PROBE_LIMITS_MACRO = "PERF_SESSION_LIMITS"
#: The roles of the probe (`run_<role>` in perf_probe.c).
PROBE_ROLES = ("ping", "pong", "pub", "sub", "listen", "dial")


def probe_session_limits(source: str) -> dict[str, int]:
    """The counts the probe's PROBE_LIMITS_MACRO states, by limit id, as zext.h reads the value of
    ZEXT_CONFIG_LIMITS_KEY (NAME=count items, comma separated). ValueError for a source that defines it
    other than once, or an item that is no NAME=count."""
    found = re.findall(rf'^#define {PROBE_LIMITS_MACRO} "([^"]*)"$', source, re.M)
    if len(found) != 1:
        raise ValueError(f"perf_probe.c defines {PROBE_LIMITS_MACRO} {len(found)} time(s), not once")
    stated: dict[str, int] = {}
    for item in found[0].split(","):
        name, eq, count = item.partition("=")
        if not eq or not name or not count.isdigit():
            raise ValueError(f"{PROBE_LIMITS_MACRO} item `{item}` is no NAME=count")
        stated[name] = int(count)
    return stated


def probe_role_holds(source: str) -> dict[str, dict[str, int]]:
    """What each role's body (`static int run_<role>(` to its closing brace) declares on its session: its
    subscribers (`declare_subscriber(`), its publishers (`declare_publisher(` and `client_publisher(`), and the
    keys they name, one each. ValueError for a role whose body is not found once."""
    holds: dict[str, dict[str, int]] = {}
    for role in PROBE_ROLES:
        bodies = re.findall(rf"^static int run_{role}\(.*?^\}}$", source, re.M | re.S)
        if len(bodies) != 1:
            raise ValueError(f"perf_probe.c has {len(bodies)} body(ies) of run_{role}, not one")
        subscribers = bodies[0].count("declare_subscriber(")
        publishers = bodies[0].count("declare_publisher(") + bodies[0].count("client_publisher(")
        holds[role] = {"MAX_SUBSCRIPTIONS": subscribers, "MAX_PUBLISHERS": publishers,
                       "MAX_DECLARED_KEYEXPRS": subscribers + publishers}
    return holds


def probe_states_limits(source: str) -> bool:
    """Whether the probe, built with WZ_PROBE_SWITCH, hands PROBE_LIMITS_MACRO to its config under
    ZEXT_CONFIG_LIMITS_KEY before it opens its session."""
    stated = re.search(rf"^#ifdef {WZ_PROBE_SWITCH}\n(?:(?!^#endif).)*?zp_config_insert\([^;]*"
                       rf"ZEXT_CONFIG_LIMITS_KEY, {PROBE_LIMITS_MACRO}\)", source, re.M | re.S)
    opened = source.find("z_open(&session")
    return stated is not None and opened != -1 and stated.end() < opened


def probe_builds(script: str, verb: str = "perf_probe_build", where: str = '"$dir"') -> dict[str, str]:
    """The words after each `<verb> <where> <arm>` of scripts/pico-compare.sh (`where` "$dir" by default), by arm as
    the script spells it, its continuation lines joined: `perf_probe_build` (one probe) or `perf_wz_probes` (a wz
    arm's three, their headers' directory after the arm)."""
    joined = script.replace("\\\n", " ")
    builds: dict[str, str] = {}
    for line in joined.splitlines():
        words = line.split()
        if len(words) >= 3 and words[:2] == [verb, where]:
            builds[words[2]] = " ".join(words[3:])
    return builds


def pico_sys_include(lines: list[str]) -> str:
    """The include directory of the one zenoh-pico-sys build script a cargo JSON report names. A report
    with none, or with two (a tree that holds the output of another feature list beside this one), is a
    ValueError: a program compiled against another arm's headers allocates the other arm's structs."""
    found = set()
    for line in lines:
        if not line.startswith("{"):
            continue
        msg = json.loads(line)
        if msg.get("reason") == "build-script-executed" and "zenoh-pico-sys" in msg.get("package_id", ""):
            found.add(os.path.join(msg["out_dir"], "include"))
    if len(found) != 1:
        raise ValueError(f"cargo reported {len(found)} zenoh-pico-sys build(s) for this feature list, not one")
    return found.pop()


def second_pass(cells: list[dict]) -> list[int]:
    """The cells to run once more at the end: those lost because the host was busy, and no other (a cell
    that failed on its own would fail the same way again)."""
    return [i for i, cell in enumerate(cells) if cell["status"] == "lost" and cell.get("disturbed")]


def numbers(figures: dict) -> dict[str, float]:
    return {k: v for k, v in figures.items()
            if isinstance(v, (int, float)) and not isinstance(v, bool)}


def summarize(cells: list[dict]) -> list[dict]:
    """Per transport, batching, workload and size: for each arm the number of measured repetitions, the
    lost ones, and the median of each figure; and W over P of each figure both arms have, W over X when the
    run has arm X, and W over B when it has the package before (BASE_ARM)."""
    groups: dict[tuple, dict[str, dict]] = {}
    for cell in cells:
        key = (cell["transport"], cell["batching"], cell["workload"], cell["size"])
        arm = groups.setdefault(key, {}).setdefault(cell["arm"], {"figures": [], "lost": 0, "status": set(),
                                                                  "foreign": [], "irq": []})
        arm["status"].add(cell["status"])
        if cell["status"] == "measured":
            arm["figures"].append(numbers(cell["figures"]))
            # How much of the pinned CPUs others took while the repetition was read (Windows also records the
            # interrupts' and DPCs' share), so a row says how quiet the host was.
            for share, said in (("foreign", "foreign_share"), ("irq", "irq_share")):
                if isinstance(cell.get(said), (int, float)):
                    arm[share].append(float(cell[said]))
        elif cell["status"] == "lost":
            arm["lost"] += 1
    rows = []
    for key in sorted(groups, key=lambda k: (TRANSPORTS.index(k[0]), k[1], k[2], k[3])):
        arms = {}
        for name, arm in sorted(groups[key].items()):
            figs = arm["figures"]
            names = sorted({n for f in figs for n in f})
            arms[name] = {"measured": len(figs), "lost": arm["lost"],
                          "not_applicable": "not-applicable" in arm["status"],
                          "median": {n: statistics.median([f[n] for f in figs if n in f]) for n in names},
                          "foreign_max": max(arm["foreign"], default=None),
                          "irq_max": max(arm["irq"], default=None)}
        row = {"transport": key[0], "batching": key[1], "workload": key[2], "size": key[3], "arms": arms,
               "w_over_p": median_ratios(arms, "P")}
        if "X" in arms:
            row["w_over_x"] = median_ratios(arms, "X")
            # Arm X may be a package of wz's (`program_transport`), whose own step over the reference is read too.
            row["x_over_p"] = median_ratios(arms, "P", "X")
        if BASE_ARM in arms:
            row["w_over_b"] = median_ratios(arms, BASE_ARM)
        rows.append(row)
    return rows


def median_ratios(arms: dict, ref: str, arm: str = "W") -> dict[str, float]:
    """`arm`'s median over the reference's, for each figure both have."""
    ratio = {}
    if ref in arms and arm in arms:
        for n, w in arms[arm]["median"].items():
            r = arms[ref]["median"].get(n)
            if r:
                ratio[n] = w / r
    return ratio


def report_lines(rows: list[dict]) -> list[str]:
    """The summary as text: one block per row, one line per figure, P and W medians and W over P, X's median
    and W over X when the run has arm X, and B's and W over B when it has the package before (BASE_ARM)."""
    out = []
    for row in rows:
        unit = "link(s)" if row["workload"] == RESERVE else "B"
        out.append(f"{row['transport']} batching={'on' if row['batching'] else 'off'} {row['workload']} "
                   f"{row['size']} {unit}")
        arms = row["arms"]
        for arm in (*ARMS, BASE_ARM):
            if arm in arms:
                a = arms[arm]
                state = "not applicable" if a["not_applicable"] else f"{a['measured']} measured, {a['lost']} lost"
                if a.get("foreign_max") is not None:
                    state += f", foreign share at most {a['foreign_max'] * 100:.2f}%"
                if a.get("irq_max") is not None:
                    state += f", interrupts and DPCs at most {a['irq_max'] * 100:.2f}%"
                out.append(f"  {arm}: {state}")
        names = sorted({n for a in arms.values() for n in a["median"]})
        for n in names:
            p = shown(arms.get("P", {}).get("median", {}).get(n), ".4g")
            w = shown(arms.get("W", {}).get("median", {}).get(n), ".4g")
            r = shown(row["w_over_p"].get(n), ".3f")
            line = f"    {n:<22} P {p:>12}  W {w:>12}  W/P {r:>7}"
            if "w_over_x" in row:
                x = shown(arms.get("X", {}).get("median", {}).get(n), ".4g")
                line += f"  X {x:>12}  W/X {shown(row['w_over_x'].get(n), '.3f'):>7}"
                line += f"  X/P {shown(row.get('x_over_p', {}).get(n), '.3f'):>7}"
            if "w_over_b" in row:
                b = shown(arms.get(BASE_ARM, {}).get("median", {}).get(n), ".4g")
                line += f"  B {b:>12}  W/B {shown(row['w_over_b'].get(n), '.3f'):>7}"
            out.append(f"{line}  ({METRICS.get(n, '?')} is better)")
    return out


def shown(value: float | None, spec: str) -> str:
    return "-" if value is None else format(value, spec)


# -- the runs -----------------------------------------------------------------------------------------------

def await_line(proc: Process, role: str, keys: tuple[str, ...], seconds: float) -> dict[str, str] | None:
    """The line of `role` that carries `keys` once `proc` printed it, waited for up to `seconds`; None when it was
    not printed by then, or the process ended without it."""
    deadline = time.monotonic() + seconds
    while True:
        ended = proc.reap(0)
        found = fields(proc.text(), role, keys)
        if found is not None or ended or time.monotonic() >= deadline:
            return found
        time.sleep(0.05)


def run_stands(foreign: float, traced: bool, times: bool = True) -> bool:
    """Whether a run's result stands, given the share of the pinned CPUs something else used. A timed run
    stands only on quiet CPUs: its figures are what a cell judges. A run under --trace-text stands at once:
    nothing judges its figures (a traced run is refused as a result), and what it is for, the functions each
    process executed, a busy host does not change; running it again would only repeat the trace, each time
    under callgrind, and the run-text pass would outlast its job's time on any shared host. A run that times
    nothing (`times` false: UNTIMED_WORKLOADS, what a process holds of the host's memory) stands at once too:
    what another program does on the CPUs does not change what this one reserves."""
    return traced or not times or foreign <= FOREIGN_LIMIT


def under_tracer(args: argparse.Namespace) -> bool:
    """Whether a run's probes run under a tracer: callgrind (--trace-text), perf's record of their page faults
    (--fault-trace) or the heap shim in front of their allocator (--heap-shim). Nothing judges such a run's timed
    figures (`traced_record`), so it stands at once (`run_stands`), searches no rate (`searches_no_drop`) and may
    be narrowed to some arms (`traced_arms`)."""
    return bool(args.trace_text or args.fault_trace or args.heap_shim)


def side_layout(args: argparse.Namespace, topology: cpu_layout.Topology) -> cpu_layout.Layout:
    """The CPUs of a run's two sides on `topology`: the pair plan's, or those named (cpu_layout.derive). A run that
    traces the probes' text reads which functions run and how often, and no time, so where the plan has no cores apart
    for the sides and none is named both take every CPU (cpu_layout.shared)."""
    given = {"client": args.client_cpus, "server": args.server_cpus}
    try:
        return cpu_layout.derive(topology, "pair", tuple(given), given,
                                 {"client": "--client-cpus", "server": "--server-cpus"})
    except cpu_layout.Refused as why:
        if not args.trace_text or any(given.values()):
            raise
        return cpu_layout.shared(topology, tuple(given), str(why))


def probe_env(args: argparse.Namespace, run: pathlib.Path, tag: str, role: str) -> dict[str, str]:
    """What a probe's environment adds to the runner's: the heap shim preloaded, and the file it counts in beside
    the probe's output, when the run asks (--heap-shim), and with --heap-sites the file it writes the sites of the
    blocks to and the arms' libraries it names them in; nothing otherwise. Each process the preload reaches makes
    that file afresh as it starts (heap_peak.c), so the last, the probe after taskset and stdbuf, keeps it."""
    if not args.heap_shim:
        return {}
    env = {"LD_PRELOAD": args.heap_shim, "HEAP_PEAK_FILE": str(run / f"{tag}.{role}.heap")}
    if args.heap_sites:
        env.update(HEAP_SITES_FILE=str(run / f"{tag}.{role}{SITES_SUFFIX}"), HEAP_SITES_OBJECTS=SITES_OBJECTS)
    return env


def traced_record(record: dict) -> bool:
    """Whether a run's `record` says its probes ran under a tracer (`under_tracer`): a result no gate judges."""
    return bool(record.get("text_trace") or record.get("fault_trace") or record.get("heap_count"))


def traced_unfinished(cells: list[dict], pings: int) -> list[str]:
    """The round-trip cells of a run under --trace-text whose ping did not make its round trips: none came back, or
    more than a tenth of `pings` were given up at their timeout, where perf_probe.c's ping gives up the rest. Such a
    trace counts the ping's spin and not the round trips' code, so the list a library is laid out by is not made of
    it. Each named by its repetition, arm, transport, batching and size."""
    return [f"r{cell['rep']} {cell['arm']} {cell['transport']} batching={'on' if cell['batching'] else 'off'} "
            f"{cell['size']} B"
            for cell in cells
            if cell["workload"] == "rtt" and cell["status"] != "not-applicable"
            and (cell["status"] == "lost" or cell["figures"].get("lost", 0) > pings // 10)]


def searches_no_drop(arm: str, traced: bool) -> bool:
    """Whether a reference's saturating run that lost puts is searched down to its no-drop rate. The search
    is a figure (RFC 2544 throughput); a traced run has no figure to give, and its saturating run already
    executed the code the trace is for, so it ends there as a lost cell with its profile written."""
    return arm in REFERENCE_ARMS and not traced


class Phases:
    """The wall-clock phases of one run of a cell's body (`Matrix.stopwatch`), each named by the step that ended
    it, on CLOCK_MONOTONIC, the clock perf_probe.c reads too; beside them what the run's own programs said they
    spent (`probe`: a round trip's measured round trips, a publisher's putting, a subscriber's window). A run lost
    part way has its last phase hold the rest of it."""

    def __init__(self, paced: float = 0.0, clock=time.monotonic_ns):
        self.clock = clock
        self.paced = paced
        self.marks = [("start", clock())]
        self.said: dict[str, float] = {}

    def mark(self, name: str) -> None:
        """The phase `name` ended now."""
        self.marks.append((name, self.clock()))

    def probe(self, **seconds: float) -> None:
        """What the run's programs said they spent, in seconds."""
        self.said.update(seconds)

    def record(self) -> dict:
        """The run's phases in seconds (`<name>_s`), its whole (`total_s`), what its programs said and its
        offered rate when it was paced."""
        out = {f"{name}_s": (t1 - t0) / 1e9 for (_, t0), (name, t1) in zip(self.marks, self.marks[1:])}
        out["total_s"] = (self.marks[-1][1] - self.marks[0][1]) / 1e9
        out.update({f"probe_{name}": value for name, value in self.said.items()})
        if self.paced:
            out["paced"] = self.paced
        return out


class Matrix:
    def __init__(self, args: argparse.Namespace, run: pathlib.Path, absent: dict[tuple[str, str], str],
                 limits: Mapping[str, int] | None = None):
        self.args = args
        self.run = run
        self.absent = absent
        # The most links each arm's build listens for (`probe_limit`), which a reserve cell past it cannot hold.
        self.limits = dict(limits or {})
        self.cpus = sorted(set(cpu_list(args.client_cpus)) | set(cpu_list(args.server_cpus)))
        self.serial = 0
        self.faulted = 0
        # The runs of the cell being measured, each one's phases (`cell` writes them as its `timing`).
        self.runs: list[Phases] = []

    def stopwatch(self, paced: float = 0.0) -> Phases:
        """The phases of a run of the cell being measured, kept for its `timing`."""
        watch = Phases(paced)
        self.runs.append(watch)
        return watch

    def start(self, binary: str, role: str, argv: list[str], side: str, tag: str) -> Process:
        cpus = self.args.client_cpus if side == "client" else self.args.server_cpus
        program = [str(pathlib.Path(self.args.bin_dir) / binary), role, *argv]
        if self.args.trace_text:
            program = traced_command(program, pathlib.Path(self.args.trace_text) / f"{tag}.{role}")
        elif self.args.fault_trace:
            self.faulted += 1
            program = text_faults.fault_command(program, pathlib.Path(self.args.fault_trace)
                                                / f"{tag}.{role}.{self.faulted}{text_faults.PROFILE_SUFFIX}")
        return Process(program, cpus, self.run / f"{tag}.{role}.out", probe_env(self.args, self.run, tag, role))

    def place(self, transport: str) -> tuple[list[str], list[str], tuple[str, str]]:
        """The server side's and the client side's arguments on a fresh port and name, and the socket the server side
        binds (`server_socket`)."""
        self.serial += 1
        port, name = 20000 + random.randrange(20000), f"wz-perf-{os.getpid()}-{self.serial}"
        server, client = endpoint_args(transport, port, name)
        return server, client, server_socket(transport, port, name)

    @staticmethod
    def await_server(proc: Process, role: str, bound: tuple[str, str]) -> None:
        """Returns once the kernel lists the server side's socket; raises Lost, with what the server said, when it
        ended first or was not bound in readiness.BOUND_S."""
        why = await_listed(lambda: not proc.reap(0), *bound)
        if why is not None:
            raise Lost(f"{role} was not ready: {why}; it said: {last_words(proc.text())}")

    def timed(self, body, quiet_losses: tuple[type, ...] = (), times: bool = True) -> tuple[dict, float]:
        """Run `body` until it gave figures while the pinned CPUs were used by nothing else (up to six
        runs): the figures and the share of those CPUs something else used. A Lost from the body ends the
        cell at once, but for one of `quiet_losses` (each carrying its run's processes as `procs`), which
        stands only when the pinned CPUs were quiet too and is run again as a disturbed run otherwise.
        Under --trace-text, and for a body that times nothing (`times` false), the first run stands whatever
        the share (run_stands says why); the share is still recorded."""
        shares = []
        for _ in range(MAX_RUNS):
            busy0, wall0 = busy_seconds(self.cpus), time.monotonic()
            failed = None
            try:
                figures, procs = body()
            except quiet_losses as why:
                failed, procs = why, why.procs
            wall = time.monotonic() - wall0
            own = sum(p.own_seconds() for p in procs)
            foreign = max(0.0, busy_seconds(self.cpus) - busy0 - own) / (wall * len(self.cpus))
            if run_stands(foreign, under_tracer(self.args), times):
                if failed is not None:
                    raise failed
                return figures, foreign
            shares.append(f"{foreign * 100:.0f}%")
            time.sleep(5)
        raise Disturbed(f"the pinned CPUs were used by something else in {MAX_RUNS} runs ({', '.join(shares)})")

    def rtt(self, binary: str, transport: str, batching: bool, size: int, tag: str) -> tuple[dict, float]:
        args = self.args
        flags = ["-b"] if batching else []
        deadline = (args.warmup_ms / 1e3 + READY_S + args.pings * 1e-3
                    + (args.pings // 10 + 1) * args.timeout_ms / 1e3 + 30)

        def body():
            watch = self.stopwatch()
            server, client, bound = self.place(transport)
            pong = self.start(binary, "pong", ["-m", "peer", *server, *flags], "server", tag)
            ping = None
            try:
                self.await_server(pong, "pong", bound)
                watch.mark("ready")
                ping = self.start(binary, "ping", ["-m", "peer", *client, "-s", str(size), "-n", str(args.pings),
                                                   "-w", str(args.warmup_ms), "-o", str(args.timeout_ms), *flags],
                                  "client", tag)
                done = ping.reap(deadline)
                watch.mark("client")
                ping.stop()
                pong.reap(5.0)
            finally:
                if ping is not None:
                    ping.stop()
                pong.stop()
                watch.mark("teardown")
            if not done:
                raise Lost(f"ping did not finish in {deadline:.0f} s")
            got = fields(ping.text(), "ping", PING_KEYS)
            if got is None:
                raise Lost(f"ping gave no result; it said: {last_words(ping.text())}; pong said: "
                           f"{last_words(pong.text())}")
            watch.probe(measured_s=int(got["round_trips"]) * int(got["mean_ns"]) / 1e9)
            figures = rtt_figures(got, fields(pong.text(), "pong", PONG_KEYS), usage_of(ping), usage_of(pong))
            return figures, [ping, pong]

        return self.timed(body)

    def thr(self, binary: str, transport: str, batching: bool, size: int, tag: str,
            rate: float = 0.0) -> tuple[dict, float]:
        """A throughput cell, the publisher putting as fast as the session takes its puts, or offering `rate` puts a
        second when it is given (perf_probe.c -r)."""
        args = self.args
        flags = ["-b"] if batching else []
        paced = ["-r", f"{rate:.1f}"] if rate else []
        pub_s = math.ceil(args.warmup_ms / 1e3 + args.window_s) + PUB_TAIL_S

        def body():
            watch = self.stopwatch(rate)
            server, client, bound = self.place(transport)
            sub = self.start(binary, "sub", ["-m", "peer", *server, "-w", str(args.warmup_ms),
                                             "-t", str(args.window_s)], "server", tag)
            pub = None
            ended = False
            try:
                self.await_server(sub, "sub", bound)
                watch.mark("ready")
                pub = self.start(binary, "pub", ["-m", "peer", *client, "-s", str(size), "-t", str(pub_s), *paced,
                                                 *flags], "client", tag)
                # The publisher keeps its session after its result, so what it sent is not cut off by its close
                # while the subscriber still reads it; both are stopped once the subscriber said what reached it.
                if await_line(pub, "pub", PUB_KEYS, pub_s + READY_S + 30) is not None:
                    watch.mark("client")
                    await_line(sub, "sub", SUB_MARK_KEYS, DRAIN_S if transport in STREAM_TRANSPORTS else MARK_WAIT_S)
                    watch.mark("mark")
                else:
                    ended = pub.reap(0)
                    watch.mark("client")
            finally:
                if pub is not None:
                    pub.stop()
                sub.stop()
                watch.mark("teardown")
            put = fields(pub.text(), "pub", PUB_KEYS)
            got = fields(sub.text(), "sub", SUB_KEYS)
            if put is None:
                raise Lost(f"pub gave no result; it said: {last_words(pub.text())}" if ended
                           else "pub did not finish in time")
            if got is None:
                raise Lost(f"sub gave no window; it said: {last_words(sub.text())}")
            watch.probe(putting_s=(int(put["end_ns"]) - int(put["start_ns"])) / 1e9,
                        window_s=int(got["window_ns"]) / 1e9)

            def note() -> str:
                return stall_note(put, fields(sub.text(), "sub", SUB_END_KEYS))

            # The loss of puts is read first: a reference that lost some is searched even when its subscriber was
            # handed nothing in its window.
            try:
                missing = delivery(transport, put, fields(sub.text(), "sub", SUB_MARK_KEYS))
            except Undelivered as why:
                elapsed_s, window_s = int(put["elapsed_ns"]) / 1e9, int(got["window_ns"]) / 1e9
                offered = int(put["sent"]) / elapsed_s if elapsed_s > 0 else 0.0
                delivered = int(got["received"]) / window_s if window_s > 0 else 0.0
                raise Undelivered(f"{why}; {note()}", offered, delivered, (pub, sub)) from None
            except Lost as why:
                raise Lost(f"{why}; {note()}") from None
            try:
                figures = thr_figures(put, got, usage_of(pub), usage_of(sub))
            except Lost as why:
                raise Lost(f"{why}; {note()}") from None
            if rate:
                short = offered_shortfall(put, rate, pub_s)
                if short is not None:
                    raise NotOffered(f"{rate:.0f} puts a second were not offered: {short}", (pub, sub))
            if missing is not None:
                figures["undelivered"] = missing
            return figures, [pub, sub]

        # A paced run's verdict on its rate stands only on a quiet host, as its figures do.
        return self.timed(body, (Undelivered, NotOffered) if rate else ())

    def reserve(self, binary: str, transport: str, links: int, tag: str) -> tuple[dict, float]:
        """A reserve cell: a listener (perf_probe listen) and `links` sessions that dial it, each a process of its own,
        read for what the listener reserved of the host at its open and once it listed the links."""
        deadline = READY_S + PEER_WAIT_S + LINK_WAIT_S * links + 30

        def body():
            watch = self.stopwatch()
            server, client, bound = self.place(transport)
            # A dialler waits for its peer and declares nothing, so it waits for no match (-M).
            client = [word for word in client if word != "-M"]
            listener = self.start(binary, "listen", ["-m", "peer", *server, "-k", str(links)], "server", tag)
            dials: list[Process] = []
            try:
                self.await_server(listener, "listen", bound)
                watch.mark("ready")
                for index in range(links):
                    dials.append(self.start(binary, "dial", ["-m", "peer", *client], "client", f"{tag}-d{index}"))
                ends = time.monotonic() + deadline
                while time.monotonic() < ends and not listener.reap(0):
                    text = listener.text()
                    if links in listen_lines(text) or fields(text, "listen", LISTEN_SHORT_KEYS) is not None:
                        break
                    time.sleep(0.05)
                watch.mark("client")
            finally:
                for dial in dials:
                    dial.stop()
                listener.stop()
                watch.mark("teardown")
            return reserve_figures(listener.text(), links, usage_of(listener)), [listener, *dials]

        # What the listener holds of memory, which no clock gives: it stands on a busy host.
        return self.timed(body, times=RESERVE not in UNTIMED_WORKLOADS)

    def thr_whole(self, arm: str, binary: str, transport: str, batching: bool, size: int,
                  tag: str) -> tuple[dict, float, dict]:
        """A throughput cell read as RFC 2544 reads throughput, the highest offered rate delivered whole. A run
        that puts as fast as the session takes its puts is that rate when it lost nothing, as a library that holds
        a put back while its link is full does. A reference that answered success for puts it never delivered on
        a reliable stream is read at the highest paced rate it delivers whole (`no_drop_rate`), and what its
        saturating run lost is kept beside the figures; wz losing such a put stays a lost repetition."""
        try:
            figures, foreign = self.thr(binary, transport, batching, size, tag)
            return figures, foreign, {}
        except Undelivered as lost:
            if not searches_no_drop(arm, under_tracer(self.args)):
                raise

            def paced(rate: float) -> tuple[dict, float]:
                return self.thr(binary, transport, batching, size, f"{tag}-paced{rate:.0f}", rate)

            rate, found, log = no_drop_rate(paced, lost.offered, lost.delivered)
            if found is None:
                raise Lost(f"{lost}; no paced rate down to {SEARCH_FLOOR_SHARE:.4f} of it delivered whole "
                           f"({'; '.join(log)})") from None
            figures, foreign = found
            return figures, foreign, {"no_drop": {"rate": rate, "saturated_offered_msgs_per_s": lost.offered,
                                                  "saturated_msgs_per_s": lost.delivered,
                                                  "saturated_lost": str(lost), "runs": log}}

    def cell(self, arm: str, transport: str, batching: bool, workload: str, size: int, rep: int) -> dict:
        cell = {"arm": arm, "transport": transport, "batching": batching, "workload": workload, "size": size,
                "rep": rep}
        binary = binary_name(arm, transport, self.absent)
        why = cell_not_applicable(arm, transport, workload, size, self.absent, self.limits)
        if binary is None or why is not None:
            cell.update(status="not-applicable", why=why, figures={})
            return cell
        tag = f"r{rep}-{arm}-{transport}-{'b' if batching else 'n'}-{workload}-{size}"
        self.runs = []
        started = time.monotonic_ns()
        try:
            if workload == "rtt":
                figures, foreign = self.rtt(binary, transport, batching, size, tag)
                notes: dict = {}
            elif workload == RESERVE:
                figures, foreign = self.reserve(binary, transport, size, tag)
                notes = {}
            else:
                figures, foreign, notes = self.thr_whole(arm, binary, transport, batching, size, tag)
            cell.update(status="measured", figures=figures, foreign_share=foreign, **notes)
        except Disturbed as why:
            cell.update(status="lost", why=str(why), figures={}, disturbed=True)
        except Lost as why:
            cell.update(status="lost", why=str(why), figures={})
        # Where the cell's wall-clock time went (`phases`): each run's phases, and the cell's whole, which holds
        # as well the waits between the runs a disturbed host makes it run again.
        cell["timing"] = {"wall_s": (time.monotonic_ns() - started) / 1e9,
                          "runs": [watch.record() for watch in self.runs]}
        return cell


def cell_not_applicable(arm: str, transport: str, workload: str, size: int,
                        absent: Mapping[tuple[str, str], str], limits: Mapping[str, int]) -> str | None:
    """Why a cell is run for no arm's build, or None for one it is run: the arm has no program for the transport
    (`absent`), or a reserve cell holds more links than the arm's build listens for (`limits`, 0 for no limit read).
    Decided before any process starts, so a run past an arm's limit costs nothing."""
    if (arm, transport) in absent:
        return absent[(arm, transport)]
    limit = limits.get(arm, 0)
    if workload == RESERVE and 0 < limit < size:
        return f"the arm's build listens for at most {limit} link(s), and the cell holds {size}"
    return None


def first_line(cmd: list[str], cwd: pathlib.Path | None = None) -> str:
    try:
        out = subprocess.run(cmd, capture_output=True, text=True, cwd=cwd, check=True).stdout
    except (OSError, subprocess.CalledProcessError):
        return "unknown"
    return out.splitlines()[0] if out else "unknown"


def run_engine(builds: dict) -> str | None:
    """The engine a run's arm W was built on, as the record of its build states it (`reference --engine`);
    `None` when it states none, or no engine."""
    engine = builds.get("wz_engine")
    return engine if engine in ENGINES else None


def run_stdlib(builds: dict) -> str | None:
    """The standard library a run's arm W was built with, as the record of its build states it (`reference
    --stdlib`); `None` when it states none, or no standard library."""
    stdlib = builds.get("wz_stdlib")
    return stdlib if stdlib in STDLIBS else None


def run_preset(builds: dict) -> str | None:
    """The preset a run's arm W was built as, as the record of its build states it (`reference` writes
    `wz_preset`); `None` when it states none, or no preset of PRESETS: a build of the crate's default features."""
    preset = builds.get("wz_preset")
    return preset if preset in PRESETS else None


def build_said(preset: str | None) -> str:
    """The build a preset names, in a sentence."""
    return f"{preset}'s preset" if preset is not None else "the crate's default features"


def host_record(args: argparse.Namespace) -> dict:
    cpu = "unknown"
    try:
        for line in pathlib.Path("/proc/cpuinfo").read_text(encoding="utf-8", errors="replace").splitlines():
            if line.startswith("model name"):
                cpu = line.split(":", 1)[1].strip()
                break
    except OSError:
        pass
    status = subprocess.run(["git", "-C", str(ROOT), "status", "--porcelain", "--untracked-files=no"],
                            capture_output=True, text=True)
    record = {
        "tree": first_line(["git", "-C", str(ROOT), "rev-parse", "HEAD"]),
        # A tree with changes is not the commit named; None when git could not say.
        "tree_dirty": bool(status.stdout.strip()) if status.returncode == 0 else None,
        "host": socket.gethostname(), "kernel": os.uname().release, "cpu": cpu, "threads": os.cpu_count(),
        "cc": first_line(["cc", "--version"]), "rustc": first_line(["rustc", "-V"], ROOT / "crates"),
        "client_cpus": args.client_cpus, "server_cpus": args.server_cpus, "reps": args.reps,
        "sizes": args.sizes, "pings": args.pings, "warmup_ms": args.warmup_ms, "window_s": args.window_s,
        "timeout_ms": args.timeout_ms, "foreign_limit": FOREIGN_LIMIT, "platform": DEFAULT_PLATFORM,
    }
    if args.reference_record:
        record["builds"] = json.loads(pathlib.Path(args.reference_record).read_text(encoding="utf-8"))
    record["engine"] = run_engine(record.get("builds") or {})
    record["stdlib"] = run_stdlib(record.get("builds") or {})
    record["preset"] = run_preset(record.get("builds") or {})
    if getattr(args, "base_record", None):
        record["base_package"] = json.loads(pathlib.Path(args.base_record).read_text(encoding="utf-8"))
    record["external"] = (json.loads(pathlib.Path(args.external_record).read_text(encoding="utf-8"))
                          if args.external_record else
                          {"status": "not-measured", "why": "the run was given no record of arm X"})
    return record


#: The two words of a cell key's batching, in the order the matrix runs them.
BATCHING_WORDS = ("off", "on")


def cell_key(cell: tuple[str, str, str, int]) -> str:
    """A cell's key, `<transport>/<off|on>/<workload>/<size>`: a row's key (`row_key`) without its figure."""
    return "/".join(str(part) for part in cell)


def cell_order(cell: tuple[str, str, str, int]) -> tuple:
    """The order the matrix runs its cells in: by transport, batching, size, then workload."""
    transport, batching, workload, size = cell
    return TRANSPORTS.index(transport), BATCHING_WORDS.index(batching), size, ALL_WORKLOADS.index(workload)


def parse_cells(words: str) -> list[tuple[str, str, str, int]]:
    """The cells a comma list of cell keys names (`run --cells`), each as (transport, batching, workload, size),
    in the order the matrix runs them and a key named twice once. A key of another shape, a transport, batching
    or workload the matrix has not, a size under 8 bytes (a reserve cell's size is its links, at least one) and a
    list that names no cell are refused (Refused)."""
    named = set()
    for word in (w.strip() for w in words.split(",")):
        if not word:
            continue
        parts = word.split("/")
        if len(parts) != 4:
            raise Refused(f"`{word}` is no cell: a cell is <transport>/<off|on>/<workload>/<size>, as tcp/on/thr/64")
        transport, batching, workload, size = parts
        if transport not in TRANSPORTS:
            raise Refused(f"`{word}`: `{transport}` is no transport of the matrix ({', '.join(TRANSPORTS)})")
        if batching not in BATCHING_WORDS:
            raise Refused(f"`{word}`: batching is `off` or `on`, not `{batching}`")
        if workload not in ALL_WORKLOADS:
            raise Refused(f"`{word}`: `{workload}` is no workload of the matrix ({', '.join(ALL_WORKLOADS)})")
        if workload == RESERVE:
            if not size.isdigit() or int(size) < 1:
                raise Refused(f"`{word}`: a reserve cell's size is the links it holds, at least one")
        elif not size.isdigit() or int(size) < 8:
            raise Refused(f"`{word}`: a size is a payload of at least 8 bytes (the round trip's sequence number)")
        named.add((transport, batching, workload, int(size)))
    if not named:
        raise Refused("the list names no cell")
    return sorted(named, key=cell_order)


def debt_cells(doc: object) -> list[tuple[str, str, str, int]]:
    """The cells of a run's result (its perf.json) that are not WIN, in the order the matrix runs them: each cell
    one of whose held rows the gate's reading (`readings`) of W over P, and of W over X when the run measured
    arm X, does not read as a WIN, a row without a ratio among them (a repetition wz lost, too few repetitions, a
    reference that lost every one), since none of those is a WIN either. A cell the run did not measure, or that
    no pair judges (a transport the reference has not), is none of its debts. A result of another schema, one
    whose probes ran under a tracer and one that holds no cells are refused (Refused)."""
    if not isinstance(doc, dict) or doc.get("schema") != SCHEMA:
        raise Refused(f"the result is not a run of schema {SCHEMA}")
    if traced_record(doc.get("record") or {}):
        raise Refused("the result is a run whose probes ran under a tracer (--trace-text, --fault-trace or "
                      "--heap-shim): its figures are the tracer's, so its verdicts name no debt")
    cells = doc.get("cells")
    if not isinstance(cells, list) or not cells:
        raise Refused("the result holds no cells")
    owed = set()
    for ref in ("P", "X"):
        if not any(cell.get("arm") == ref for cell in cells):
            continue
        for key, reading in readings(cells, ref).items():
            if reading.state == "ratio" and reading.verdict == "WIN":
                continue
            transport, batching, workload, size, _ = key.split("/")
            owed.add((transport, batching, workload, int(size)))
    return sorted(owed, key=cell_order)


def chosen_cells(transports: list[str], batchings: list[str], workloads: list[str], sizes: list[int],
                 selected: list[tuple[str, str, str, int]] | None, by: str,
                 points: list[int] | tuple[int, ...] = ()) -> tuple[list[tuple[str, str, str, int]],
                                                                    list[tuple[str, str, str, int]]]:
    """The cells a run measures, in the order the matrix runs them, and the selected cells the axes left out.
    Without a selection it is the product of the axes: each message workload at each size, and the reserve workload
    at each of `points`, its links, on RESERVE_TRANSPORTS with batching off. A selection (`selected`) narrows that
    product: the cells
    named by `--cells` (`by` "cells") must each lie inside the axes, a cell outside them being refused, since a
    caller who names a cell asks for it; the debts of an earlier run (`by` "only-debts") are narrowed by the
    axes, which is how a caller re-measures the debts of one transport, and those left out are returned."""
    product = []
    for t in transports:
        for b in batchings:
            product += [(t, b, w, s) for s in sizes for w in workloads if w != RESERVE]
            if b == "off" and RESERVE in workloads and t in RESERVE_TRANSPORTS:
                product += [(t, b, RESERVE, n) for n in points]
    if selected is None:
        return product, []
    inside = set(product)
    outside = [cell for cell in selected if cell not in inside]
    if outside and by == "cells":
        raise Refused(f"{', '.join(map(cell_key, outside))} lie(s) outside the axes the run was given "
                      f"(--transports, --batching, --workloads, --sizes)")
    wanted = set(selected)
    return [cell for cell in product if cell in wanted], outside


def reserve_points(words: str, limits: Mapping[str, int]) -> list[int]:
    """The links the reserve cells hold (--links), in order and each once: each count the list names, and for the word
    `limit` the most each arm of `limits` admits (perf_probe limit), an arm whose build states no limit (0) adding
    none. A word that is neither, a count under one, and a list that names no point are refused (Refused)."""
    points = set()
    for word in (w.strip() for w in words.split(",")):
        if not word:
            continue
        if word == "limit":
            points.update(n for n in limits.values() if n > 0)
        elif word.isdigit() and int(word) >= 1:
            points.add(int(word))
        else:
            raise Refused(f"`{word}` is no point of --links: a count of links, at least one, or `limit`")
    if not points:
        raise Refused("--links names no point")
    return sorted(points)


def limit_of(text: str) -> int | None:
    """The most links a probe's library listens for, from what `perf_probe limit` printed; None when it printed
    no such line."""
    found = fields(text, "limit", ("links",))
    return None if found is None or not found["links"].isdigit() else int(found["links"])


def probe_limit(probe: pathlib.Path) -> int:
    """The most links the library `probe` is built against listens for (`perf_probe limit`, which opens nothing).
    Refused when the probe is missing, failed or printed no limit."""
    try:
        done = subprocess.run([str(probe), "limit"], capture_output=True, text=True, timeout=30, check=False)
    except OSError as why:
        raise Refused(f"{probe.name} did not run: {why}") from None
    except subprocess.TimeoutExpired:
        raise Refused(f"{probe.name} limit did not end in 30 s") from None
    found = limit_of(done.stdout)
    if done.returncode != 0 or found is None:
        raise Refused(f"{probe.name} limit gave no limit (exit {done.returncode}): {last_words(done.stdout)}")
    return found


def cmd_run(args: argparse.Namespace) -> int:
    transports = [t for t in args.transports.split(",") if t]
    workloads = [w for w in args.workloads.split(",") if w]
    batchings = [b for b in args.batching.split(",") if b]
    sizes = [int(s) for s in args.sizes.split(",") if s]
    unknown = ([t for t in transports if t not in TRANSPORTS] + [w for w in workloads if w not in ALL_WORKLOADS]
               + [b for b in batchings if b not in BATCHING_WORDS])
    if unknown or not (transports and workloads and batchings and sizes):
        print(f"perf-matrix: unknown or empty selection {unknown}", flush=True)
        return 64
    if min(sizes) < 8:
        print("perf-matrix: a payload is at least 8 bytes (the round trip's sequence number)", flush=True)
        return 64
    if RESERVE in workloads and "off" not in batchings:
        print("perf-matrix: the reserve cells run with batching off, which --batching leaves out", flush=True)
        return 64
    selected, by = None, ""
    if args.cells:
        by = "cells"
        try:
            selected = parse_cells(args.cells)
        except Refused as why:
            print(f"perf-matrix: --cells refused: {why}", flush=True)
            return 64
    elif args.only_debts:
        by = "only-debts"
        try:
            selected = debt_cells(json.loads(pathlib.Path(args.only_debts).read_text(encoding="utf-8")))
        except (OSError, ValueError, KeyError, TypeError, AttributeError, Refused) as why:
            print(f"perf-matrix: NOT-MEASURED, --only-debts {args.only_debts} refused: {why}", flush=True)
            return 2
        if not selected:
            print(f"perf-matrix: {args.only_debts} has no cell that is not WIN; nothing to measure again", flush=True)
            return 0
    try:
        layout = side_layout(args, cpu_layout.read_topology())
    except cpu_layout.Refused as why:
        print(f"perf-matrix: NOT-MEASURED, no layout on this host: {why}", flush=True)
        return 2
    args.client_cpus, args.server_cpus = layout.spec("client"), layout.spec("server")
    record = host_record(args)
    record["layout"] = layout.record()
    if record["engine"] is None or record["stdlib"] is None:
        print("perf-matrix: NOT-MEASURED, the run names no record of the build it measures that states its "
              "engine and its standard library (--reference-record, written by `reference --engine --stdlib`)",
              flush=True)
        return 2
    w_udp_features = (record.get("builds") or {}).get("wz_udp_features")
    if not isinstance(w_udp_features, list):
        print("perf-matrix: NOT-MEASURED, the record of the build the run measures lists no features of arm W's udp "
              "build (`wz_udp_features`, written by `reference`), so whether arm W listens on udp/ is unknown",
              flush=True)
        return 2
    before = record.get("base_package")
    if before is not None:
        why = base_refusal(before, record)
        if why:
            print(f"perf-matrix: NOT-MEASURED, the build before (--base-record) {why}", flush=True)
            return 2
    absent = not_applicable(w_udp_features, before.get("wz_udp_features") if before is not None else None,
                            record["external"].get("program_transport") is True,
                            record["external"].get("udp_listener"))
    try:
        arms = traced_arms(run_arms(record["external"], before is not None),
                           [a for a in args.arms.split(",") if a], under_tracer(args))
    except Refused as why:
        print(f"perf-matrix: {why}", flush=True)
        return 64
    # The reserve cells' links are read from the arms' builds (`limit`), so the cells are chosen once the arms are
    # known; arm P's limit makes its cells past it not applicable (`Matrix.cell`), never a point.
    points: list[int] = []
    if RESERVE in workloads:
        try:
            limits = {arm: probe_limit(pathlib.Path(args.bin_dir) / name) for arm in arms
                      if (name := binary_name(arm, "tcp", absent)) is not None}
            points = reserve_points(args.links, {arm: n for arm, n in limits.items() if arm != "P"})
        except Refused as why:
            print(f"perf-matrix: NOT-MEASURED, the reserve cells' links were not had: {why}", flush=True)
            return 2
        record["reserve"] = {"limits": limits, "points": points}
    try:
        chosen, left_out = chosen_cells(transports, batchings, workloads, sizes, selected, by, points)
    except Refused as why:
        print(f"perf-matrix: --cells refused: {why}", flush=True)
        return 64
    if left_out:
        print(f"perf-matrix: {len(left_out)} debt(s) of {args.only_debts} lie outside the axes and are not measured: "
              f"{', '.join(map(cell_key, left_out))}", flush=True)
    if not chosen:
        print(f"perf-matrix: every debt of {args.only_debts} lies outside the axes; nothing to measure", flush=True)
        return 0
    transports = [t for t in transports if any(cell[0] == t for cell in chosen)]
    if args.run_text_record:
        try:
            record["run_text"] = json.loads(pathlib.Path(args.run_text_record).read_text(encoding="utf-8"))
        except (OSError, ValueError) as why:
            print(f"perf-matrix: NOT-MEASURED, --run-text-record {args.run_text_record} refused: {why}", flush=True)
            return 2
        why = layout_refusal(record["run_text"])
        if why:
            print(f"perf-matrix: NOT-MEASURED, the record of the layout (--run-text-record) {why}", flush=True)
            return 2
    wanted = {binary_name(arm, t, absent) for arm in arms for t in transports} - {None}
    missing = sorted(b for b in wanted if not os.access(pathlib.Path(args.bin_dir) / b, os.X_OK))
    if missing:
        print(f"perf-matrix: NOT-MEASURED, {args.bin_dir} lacks {', '.join(missing)}", flush=True)
        return 2
    if "X" not in arms:
        print(f"perf-matrix: arm X NOT-MEASURED, {record['external'].get('why', 'no reason given')}", flush=True)
    if sum(bool(asked) for asked in (args.trace_text, args.fault_trace, args.heap_shim)) > 1:
        print("perf-matrix: --trace-text, --fault-trace and --heap-shim refused together: a probe runs under one "
              "tracer", flush=True)
        return 64
    if args.trace_text:
        if shutil.which(TEXT_TRACE_TOOL[0]) is None:
            print(f"perf-matrix: NOT-MEASURED, --trace-text runs the probes under {TEXT_TRACE_TOOL[0]}, which this "
                  "host has not", flush=True)
            return 2
        if args.sequential:
            print("perf-matrix: --sequential and --trace-text refused together: a traced run's figures are the "
                  "tracer's, which no measured lane stands on", flush=True)
            return 64
        pathlib.Path(args.trace_text).mkdir(parents=True, exist_ok=True)
        record["text_trace"] = True
    if args.fault_trace:
        if shutil.which(text_faults.FAULT_TRACE_TOOL[0]) is None:
            print(f"perf-matrix: NOT-MEASURED, --fault-trace runs the probes under {text_faults.FAULT_TRACE_TOOL[0]}, "
                  "which this host has not", flush=True)
            return 2
        if args.sequential:
            print("perf-matrix: --sequential and --fault-trace refused together: a probe recorded fault by fault is "
                  "no measured lane's", flush=True)
            return 64
        pathlib.Path(args.fault_trace).mkdir(parents=True, exist_ok=True)
        record["fault_trace"] = True
    if args.heap_shim:
        if not os.path.isfile(args.heap_shim):
            print(f"perf-matrix: NOT-MEASURED, no heap shim at {args.heap_shim}", flush=True)
            return 2
        if args.sequential:
            print("perf-matrix: --sequential and --heap-shim refused together: the shim's cost is in every timed "
                  "figure, which no measured lane stands on", flush=True)
            return 64
        # Absolute: the preload is read by each probe, which starts in no directory of this runner's choosing.
        args.heap_shim = os.path.abspath(args.heap_shim)
        record["heap_count"] = True
        record["heap_sites"] = bool(args.heap_sites)
    elif args.heap_sites:
        print("perf-matrix: --heap-sites without --heap-shim refused: the shim writes the sites", flush=True)
        return 64
    built_refusal = frame_pointer_refusal(record.get("builds"), bool(args.heap_sites))
    if built_refusal is not None:
        print(f"perf-matrix: refused, {built_refusal}", flush=True)
        return 64
    print(f"perf-matrix: layout {layout.said()}", flush=True)
    layout.pin_harness()
    if not under_tracer(args):
        pinned = sorted(set(cpu_list(args.client_cpus)) | set(cpu_list(args.server_cpus)))
        try:
            quiet = read_host_quiet(pinned)
        except (OSError, ValueError, Refused) as why:
            print(f"perf-matrix: NOT-MEASURED, the pinned CPUs were not read idle: {why}", flush=True)
            return 2
        record["host_quiet"] = quiet
        print(f"perf-matrix: host {'quiet' if quiet['quiet'] else 'NOT quiet'}: the pinned CPUs idle for "
              f"{quiet['seconds']:g} s, the busiest {quiet['busy_share_max'] * 100:.3f}% "
              f"(limit {quiet['limit'] * 100:.3f}%)", flush=True)
        if args.sequential and not quiet["quiet"] and any(cell[2] not in UNTIMED_WORKLOADS for cell in chosen):
            print("perf-matrix: NOT-MEASURED, the host is not quiet: a pinned CPU was busy "
                  f"{quiet['busy_share_max'] * 100:.3f}% with nothing of the run on it; a measured lane measures "
                  "nothing on it", flush=True)
            return 2
    reps = args.reps
    if args.sequential:
        record["sequential"] = sequential_rules()
        reps = record["reps"] = record["sequential"]["max_reps"]
    run = pathlib.Path(args.run)
    run.mkdir(parents=True, exist_ok=False)
    record["started"] = time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime())
    if selected is not None:
        # The gate reads it: the rows of the cells left out are not measured, and are counted, not listed.
        record["selection"] = {"by": by, "cells": [cell_key(cell) for cell in chosen]}
        if by == "only-debts":
            record["selection"]["debts_of"] = str(args.only_debts)
    matrix = Matrix(args, run, absent, (record.get("reserve") or {}).get("limits") or {})
    plan = [(rep, transport, batching, size, workload, arm)
            for rep in range(1, reps + 1)
            for transport, batching, workload, size in chosen
            for arm in rotation(arms, rep)]
    if selected is None:
        asked = (f"{', '.join(transports)} x batching {', '.join(batchings)} x {', '.join(workloads)} x "
                 f"{', '.join(map(str, sizes))} B")
    else:
        asked = (f"{len(chosen)} cell(s) ({'the debts of ' + str(args.only_debts) if by == 'only-debts' else '--cells'}"
                 f"): {', '.join(map(cell_key, chosen))}")
    said_reps = f"at most {reps}" if args.sequential else str(reps)
    print(f"perf-matrix: {said_reps} repetition(s) of {asked}, arms {', '.join(arms)}; client side on "
          f"{args.client_cpus}, server side on {args.server_cpus}; arm W on the {record['engine']} engine, "
          f"{record['stdlib']}", flush=True)
    with (run / "cells.jsonl").open("w", encoding="utf-8") as log:

        def run_one(spec: tuple, again: bool) -> dict:
            rep, transport, batching, size, workload, arm = spec
            cell = matrix.cell(arm, transport, batching == "on", workload, size, rep)
            if again:
                cell["second_pass"] = True
            log.write(json.dumps(cell, sort_keys=True) + "\n")
            log.flush()
            shown = cell.get("why") or ", ".join(
                f"{k} {v:.4g}" for k, v in sorted(numbers(cell["figures"]).items())
                if k in ("rtt_p50_us", "rtt_p99_us", "msgs_per_s", "cpu_ns_per_msg", "cpu_ns_per_msg_sub",
                         "vsz_kib_open", "commit_kib_open", "vsz_kib", "commit_kib", "resident_kib",
                         "library_threads", *HEAP_FIGURES))
            print(f"  {'again ' if again else ''}r{rep} {arm} {transport} batching={batching} {workload} {size} B: "
                  f"{cell['status']}: {shown}", flush=True)
            return cell

        if args.sequential:
            cells = run_sequential(plan, run_one, record["sequential"])
        else:
            cells = [run_one(spec, False) for spec in plan]
            # A shared host is busy in stretches: a cell disturbed in every run of its first turn is run once
            # more at the end, when the stretch may be over, and the later result is the cell's.
            deferred = second_pass(cells)
            if deferred:
                print(f"perf-matrix: {len(deferred)} cell(s) were disturbed by the host; one more pass over them",
                      flush=True)
            for index in deferred:
                cells[index] = run_one(plan[index], True)
    record["finished"] = time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime())
    rows = summarize(cells)
    doc = {"schema": SCHEMA, "record": record, "metrics": METRICS, "cells": cells, "summary": rows}
    (run / "perf.json").write_text(json.dumps(doc, indent=1, sort_keys=True) + "\n", encoding="utf-8")
    (run / "report.txt").write_text("\n".join(report_lines(rows) + reserve_map_lines(cells)) + "\n", encoding="utf-8")
    print(f"perf-matrix: {sum(c['status'] == 'measured' for c in cells)} measured, "
          f"{sum(c['status'] == 'lost' for c in cells)} lost, "
          f"{sum(c['status'] == 'not-applicable' for c in cells)} not applicable; {run}/perf.json", flush=True)
    unfinished = traced_unfinished(cells, args.pings) if args.trace_text else []
    if unfinished:
        print(f"perf-matrix: NOT-MEASURED, the traced round trips of {', '.join(unfinished)} were given up at their "
              "timeout: the trace counted the ping's wait, not the round trips' code", flush=True)
        return 2
    return 0


#: The size gate's case whose build arm W is built as, by the engine and the standard library of the run
#: (`capability_cost_gate.CASES`): its profile, its cargo configuration files and so its linker arguments, with
#: the bench's features in the place of the case's (`bench_case`). The library timed here is then built as the
#: library whose size the gate measures, and its reference zenoh-pico by the gate's rule for that build
#: (`capability_cost_gate.reference_build`): without `std`, C with no unwind tables, linked with the script
#: that discards what the C runtime still brings, as the size ratio of that form is read.
SHAPE_CASES = {("coop", "nostd"): "pico-client-coop-nostd"}


def shape_name(engine: str, stdlib: str) -> str:
    """What arm W's form is built as, for a record and a line: its size case."""
    shape = SHAPE_CASES.get((engine, stdlib))
    if shape is None:
        raise Refused(f"no size case builds wz-capi-pico on the {engine} engine with {stdlib}")
    return shape


def bench_stdlib(stated: str, released: tuple[str, ...]) -> str:
    """The standard library a run builds arm W with: `stated` when the caller names one (PICO_CMP_STDLIB), to
    compare the two forms, else the one form of the pico C ABI's package (`released`,
    `pico_windows_package.RELEASE_STDLIBS`, the one declaration of it), so a table filled by default reads the
    package form. A name that is no standard library, and a package of no form or of more than one with none named,
    are refused (Refused)."""
    if stated:
        if stated not in STDLIBS:
            raise Refused(f"`{stated}` is no standard library arm W is built with; one of {', '.join(STDLIBS)}")
        return stated
    if len(released) != 1 or released[0] not in STDLIBS:
        raise Refused(f"the package is built in {', '.join(released) or 'no form'}, so a run names the standard library "
                      f"it measures (PICO_CMP_STDLIB, one of {', '.join(STDLIBS)})")
    return released[0]


#: The level a run builds arm W at in place of the level of the image its form stands for, one of
#: `capi_library_build.LEVELS`. Arm P stays at the level of that image (`cmd_reference`), so the run reads what
#: the level costs wz against the same zenoh-pico, before an image moves to it (`capi_library_build.IMAGES`): a
#: reading, never a row of a ceiling table, which holds the image's level.
LEVEL_ENV = "PICO_CMP_LEVEL"


def bench_level(stated: str) -> str | None:
    """The level a run names (LEVEL_ENV), or None when it names none and arm W is built at its image's level. A
    name that is no level is refused (Refused)."""
    import capability_cost_gate as cost

    if not stated:
        return None
    if stated not in cost.capi_library_build.LEVELS:
        raise Refused(f"`{stated}` is no level arm W is built at; one of "
                      f"{', '.join(cost.capi_library_build.LEVELS)} ({LEVEL_ENV})")
    return stated


def bench_case(arm: str, engine: str, stdlib: str, named: list[str], level: str | None = None):
    """Arm `arm`'s build as a case of the size gate: the case of its form (SHAPE_CASES) with the bench's feature
    list `named` (`wz_config.preset_named_features`, zenoh-pico's preset on the run's engine) in the place of
    the case's, at `level` (the run's, LEVEL_ENV, when None; the form's own when empty). A form no case builds is
    refused (Refused)."""
    import capability_cost_gate as cost

    shape = shape_name(engine, stdlib)
    features = ",".join(named)
    base = {case.id: case for case in cost.CASES}[shape]
    case = cost.Case(f"perf-{arm}", base.package, base.lib, features, 0, profile=base.profile,
                     cargo_configs=base.cargo_configs, image=base.image)
    at = bench_level(os.environ.get(LEVEL_ENV, "") if level is None else level)
    return case if at is None else cost.at_level(case, at)


def built_as(case) -> str:
    """The crate and features cargo builds `case` as (`capability_cost_gate.case_build`): a case names the ABI
    crate and its features, and the build is of the pico C library crate, the features through its dependency."""
    import capability_cost_gate as cost

    return f"-p {cost.artifact_package(case.package)} --features {cost.artifact_features(case.package, case.features)}"


def cmd_reference(out: pathlib.Path, engine: str, stdlib: str, frame_pointers: bool = False) -> int:
    """zenoh-pico built as the same build as wz-capi-pico for zenoh-pico's preset on `engine` with `stdlib`,
    by the size gate's rule for arm W's form, into `out`; with `frame_pointers`, with frame pointers in every
    frame (FRAME_POINTER_CFLAGS), which the reference's key holds, so it is a build of its own."""
    # The gate's builder and resolver, imported here and not at the top: the selftest needs neither.
    import capability_cost_gate as cost
    import wz_config

    table = wz_config.manifest_features(wz_config.MANIFESTS["pico"])
    decl = wz_config.load_decl()
    try:
        kconf = wz_config.pico_bench_configuration()
        features = wz_config.preset_features(engine, [], table, stdlib, decl, kconf)
        program_features = wz_config.preset_features(engine, ["app-transport"], table, stdlib, decl, kconf)
        udp_features = wz_config.preset_features(engine, [UDP_LISTENER_FEATURE], table, stdlib, decl, kconf)
        named = wz_config.preset_named_features(engine, [], table, stdlib, decl, kconf)
        shape = bench_case("W", engine, stdlib, named)
        # Arm P at the level of the image arm W's form stands for, whatever level the run builds arm W at.
        own_level = cost.reference_level(bench_case("W", engine, stdlib, named, level=""))
    except (wz_config.PresetError, KeyError, ValueError, OSError, Refused) as error:
        print(f"perf-matrix: NOT-MEASURED, {error}", flush=True)
        return 2
    asked = wz_config.pico_reference(decl, features)
    # The gate's build rule too: the reference's key holds the rule's C flags and epoch, so the
    # library timed here is the one the gate's size and ratio are read from.
    try:
        env, _ = cost.build_env()
    except ValueError as error:
        print(f"perf-matrix: NOT-MEASURED, the build normalisation refused this host: {error}", flush=True)
        return 2
    # Linked and compiled as the gate builds the reference of arm W's form, from the linker arguments arm W's
    # build is given (`wz-arm` builds it by the same plan).
    try:
        plan = cost.case_build(shape, env)
    except wz_config.PresetError as error:
        print(f"perf-matrix: NOT-MEASURED, the limits of arm W's build did not resolve: {error}", flush=True)
        return 2
    link, cflags = cost.reference_build(plan.link_args)
    if frame_pointers:
        cflags = (*cflags, *FRAME_POINTER_CFLAGS)
    # At the C level of the image's level, as the gate builds the reference of a case at its level.
    work, pin, toolchain = cost.pico_reference_tree(asked, env, link, cflags, c_level=own_level)
    header = work / "build" / "include" / "zenoh-pico" / "config.h"
    refused = cost.refused_switches(asked, header.read_text(encoding="utf-8"))
    lib = out / "lib-P"
    inc = out / "include-P"
    for stale in (lib, inc):
        if stale.exists():
            shutil.rmtree(stale)
    lib.mkdir(parents=True)
    libraries = sorted((work / "build" / "lib").glob("libzenohpico.so*"))
    if not libraries:
        print(f"perf-matrix: NOT-MEASURED, no libzenohpico.so under {work / 'build' / 'lib'}", flush=True)
        return 2
    for path in libraries:
        shutil.copy2(path, lib / path.name, follow_symlinks=False)
    # pico's headers are its source tree's, with the config.h its CMake generated for this build on top.
    shutil.copytree(work / "src" / "include", inc, symlinks=True)
    shutil.copytree(work / "build" / "include", inc, dirs_exist_ok=True)
    record = {"reference_pin": pin, "reference_toolchain": toolchain, "reference_switches": asked,
              "reference_refused": refused, "reference_link_args": list(link), "reference_cflags": list(cflags),
              "wz_features": sorted(features), "wz_program_transport_features": sorted(program_features),
              "wz_udp_features": sorted(udp_features),
              "wz_engine": engine, "wz_stdlib": stdlib, "wz_preset": wz_config.PICO_BENCH_ORIGINAL,
              "frame_pointers": frame_pointers,
              "wz_build": {"size_case": shape_name(engine, stdlib), "profile": shape.profile,
                           "cargo_configs": list(shape.cargo_configs), "link_args": list(plan.link_args)}}
    (out / "reference.json").write_text(json.dumps(record, indent=1, sort_keys=True) + "\n", encoding="utf-8")
    print(f"perf-matrix: reference zenoh-pico {pin[:12]} as the same build ({toolchain}); "
          f"{len(asked)} switches set from the declaration; linked with {list(link)} and compiled with "
          f"{list(cflags)} beyond the rule's, as the size gate builds the reference of "
          f"{shape_name(engine, stdlib)}", flush=True)
    if refused:
        print(f"perf-matrix: pico built {', '.join(refused)} otherwise than asked, so the two builds differ "
              f"there (reference.json says so)", flush=True)
    return 0


def built_header_env(environ: Mapping[str, str], built_limits: tuple[str, ...] | list[str]) -> dict[str, str]:
    """The environment a wz arm's config.h is rendered in: `environ` less every limit and policy it states, and the
    ones the arm's library was built under (`built_limits`, its build's NAME=value words, its ABI's own preset),
    so the header states the values the library holds (ZEXT_LIMIT_MAX_FACES among them, which `probe_limit` reads)
    and not a build of the crate's defaults."""
    import capability_cost_gate as cost

    return cost.limit_env(environ, dict(word.partition("=")[::2] for word in built_limits))


def cmd_wz_arm(out: pathlib.Path, arm: str, engine: str, stdlib: str, asked: list[str], first: bool = False,
               run_text_list: pathlib.Path | None = None, frame_pointers: bool = False) -> int:
    """Arm `arm`, wz-capi-pico-lib: zenoh-pico's preset on `engine` with `stdlib` and the capabilities `asked`,
    built as the size gate builds the case of its form (`bench_case`, `capability_cost_gate.case_build` in the
    gate's `build_env`), its library copied to OUT/lib-ARM and pico's headers to OUT/include-ARM. The headers are
    the reference export's (`reference` writes OUT/include-P first), the pinned pico's own, with the config.h of
    this build's feature list in the place of the reference's: a program compiled against another config.h
    allocates the option structs of another build.

    `first` keeps the arm's link as its first link, kept besides in OUT/first-ARM for its trace and its second link
    (`cmd_lay_out`): the size gate's case of the form lays no run out by a list, and a link a list laid out is refused
    (`first_link_refusal`). `run_text_list` builds its second link,
    laid out by that list, the first's compilation (`capability_cost_gate.case_build`), and puts it in OUT/lib-ARM
    only where it holds the first link's functions at their sizes (`run_text.same`) and the list lays it out
    (`run_text.check`): the headers and the first link stay as the first build left them.

    `frame_pointers` builds it with frame pointers in every frame (`frame_pointer_env`), in a target directory of
    its own beside the case's, so the build the size gate and the timed runs read is not made again; an arm built
    otherwise than the reference in `out` (its reference.json, `frame_pointers`) is refused."""
    import capability_cost_gate as cost
    import wz_config

    table = wz_config.manifest_features(wz_config.MANIFESTS["pico"])
    decl = wz_config.load_decl()
    try:
        kconf = wz_config.pico_bench_configuration()
        named = wz_config.preset_named_features(engine, asked, table, stdlib, decl, kconf)
        case = bench_case(arm, engine, stdlib, named)
        env, _ = cost.build_env()
        target_dir = None
        if frame_pointers:
            env = frame_pointer_env(env)
            target_dir = cost.case_target(case).with_name(f"{case.id}-frame-pointers")
        stated = run_limits()
        plan = cost.case_build(case, env, limits=arm_limits(cost.case_limits(case), stated),
                               run_text_list=run_text_list, target_dir=target_dir)
        refuse_untaken(arm, plan.env, stated)
        header = wz_config.pico_config_header(decl, wz_config.enabled_features(table, named),
                                              built_header_env(os.environ, plan.limits))
    except (wz_config.PresetError, KeyError, ValueError, OSError, Refused) as error:
        print(f"perf-matrix: NOT-MEASURED, arm {arm}: {error}", flush=True)
        return 2
    conflicts = wz_config.pico_header_conflicts(decl, "pico", header)
    if conflicts:
        print(f"perf-matrix: NOT-MEASURED, the config.h of arm {arm} reads back as another build: "
              f"{'; '.join(conflicts)}", flush=True)
        return 2
    reference_include = out / "include-P"
    if not (reference_include / "zenoh-pico" / "config.h").is_file():
        print(f"perf-matrix: NOT-MEASURED, {reference_include} holds no headers of the reference: run "
              "`reference` first", flush=True)
        return 2
    try:
        reference_kept = json.loads((out / "reference.json").read_text(encoding="utf-8")).get("frame_pointers") is True
    except (OSError, ValueError, AttributeError) as why:
        print(f"perf-matrix: NOT-MEASURED, the reference's record in {out} did not read: {why}", flush=True)
        return 2
    if reference_kept != frame_pointers:
        said = {True: "with", False: "without"}
        print(f"perf-matrix: NOT-MEASURED, arm {arm} asked {said[frame_pointers]} frame pointers beside a reference "
              f"built {said[reference_kept]} them (`reference --frame-pointers`): the arms of a run are built alike",
              flush=True)
        return 2
    log = out / f"build-wz-{arm}{'-laid-out' if run_text_list is not None else ''}.log"
    with log.open("w", encoding="utf-8") as stream:
        built = subprocess.run(list(plan.cmd), cwd=cost.CRATES, env=dict(plan.env), stdout=stream,
                               stderr=subprocess.STDOUT)
    if built.returncode != 0:
        print(f"perf-matrix: NOT-MEASURED, arm {arm} ({built_as(case)}) did not build (see {log})", flush=True)
        return 2
    if run_text_list is not None:
        return second_link(out, arm, plan.lib, run_text_list)
    why = first_link_refusal(plan.lib) if first else ""
    if why:
        print(f"perf-matrix: NOT-MEASURED, arm {arm}: {why}", flush=True)
        return 2
    lib = out / f"lib-{arm}"
    inc = out / f"include-{arm}"
    for stale in (lib, inc):
        if stale.exists():
            shutil.rmtree(stale)
    lib.mkdir(parents=True)
    shutil.copy2(plan.lib, lib / plan.lib.name)
    # A first link left by an earlier build is not this build's, which lay-out would trace in its place.
    kept = first_dir(out, arm)
    if kept.exists():
        shutil.rmtree(kept)
    if first:
        kept.mkdir(parents=True)
        shutil.copy2(plan.lib, kept / plan.lib.name)
    shutil.copytree(reference_include, inc, symlinks=True)
    (inc / "zenoh-pico" / "config.h").write_text(header, encoding="utf-8")
    print(f"perf-matrix: arm {arm}: {built_as(case)} on the {engine} engine, {stdlib}, built as the size gate's "
          f"{shape_name(engine, stdlib)} (profile {case.profile}, {list(case.cargo_configs) or 'no'} cargo "
          f"configuration, linker arguments {list(plan.link_args)}), {len(named)} feature(s) named, under "
          f"{len(plan.limits)} limit and policy value(s) of its ABI's own preset"
          f"{f', with {stated_words(stated)} stated over it ({WZ_LIMITS_ENV})' if stated else ''}"
          f"{', its first link' if first else ''}{', with frame pointers' if frame_pointers else ''}", flush=True)
    return 0


def second_link(out: pathlib.Path, arm: str, laid: pathlib.Path, run_text_list: pathlib.Path) -> int:
    """The library `laid`, arm `arm`'s link by `run_text_list`, put in OUT/lib-ARM where it holds the functions of
    the arm's first link (OUT/first-ARM) at their sizes and the list lays it out: exit 0 put, 2 not."""
    first = first_dir(out, arm) / laid.name
    if not first.is_file():
        print(f"perf-matrix: NOT-MEASURED, arm {arm} has no first link at {first} to hold its second to "
              "(`wz-arm --first-link` first)", flush=True)
        return 2
    if run_text.same(first, laid) != 0:
        print(f"perf-matrix: NOT-MEASURED, arm {arm}'s link by {run_text_list} is not its first link's compilation "
              "(run-text same said how above)", flush=True)
        return 2
    if run_text.check(laid, run_text_list) != 0:
        print(f"perf-matrix: NOT-MEASURED, {run_text_list} does not lay out arm {arm}'s link by it (run-text check "
              "said why above)", flush=True)
        return 2
    shutil.copy2(laid, out / f"lib-{arm}" / laid.name)
    print(f"perf-matrix: arm {arm}: its first link laid out by {run_text_list}", flush=True)
    return 0


#: The arms whose libraries a run lays out by a trace of their own (`cmd_lay_out`), each by the transports of the
#: cells its library runs (`binary_name`): arm W's library its tcp and multicast cells, Wudp's its udp cells, Wapp's
#: the program transport's.
LAID_ARMS = {"W": ("tcp", "multicast"), "Wudp": ("udp",), "Wapp": ("program",)}
#: The traced run a list is made from, short: what runs once (the open, the declarations, the close) and what a
#: message runs both run in it, and nothing is timed (`run_stands`).
TRACE_RUN = (("--reps", "1"), ("--sizes", "8,64,1024"), ("--batching", "off,on"), ("--workloads", "rtt,thr"),
             ("--pings", "500"), ("--warmup-ms", "500"), ("--window-s", "2"), ("--timeout-ms", "1000"))


def first_link_refusal(library: pathlib.Path) -> str:
    """Why `library`, a link asked as its arm's first link (`--first-link`), is none, or an empty text: a trace reads a
    first link because no list moved its run into RUN_TEXT_SECTION, of whose code a callgrind profile names no line,
    so a link that holds that section was laid out by a list (the size gate's case of its form naming one), and a plan
    made of its trace would miss what the list moved."""
    try:
        laid = run_section(library.read_bytes())
    except (OSError, Refused) as why:
        return f"its link {library} does not read: {why}"
    if laid is None:
        return ""
    return (f"its link {library} holds {RUN_TEXT_SECTION} ({laid[1]} B), so a list laid it out and it is no first link: "
            "the size gate's case of its form lays its run out by a list")


def first_dir(out: pathlib.Path, arm: str) -> pathlib.Path:
    """Where a run's arm `arm` keeps its first link (`cmd_wz_arm`)."""
    return out / f"first-{arm}"


def laid_list(out: pathlib.Path, arm: str) -> pathlib.Path:
    """The list a run's arm `arm` is laid out by (`cmd_lay_out`), which its link and its check read."""
    return out / f"run-text-{arm}.ld"


#: The tracer a list's trace ran its probes under, a word of the list's key: a trace under another tracer, or under
#: the same one scheduling the probes' threads otherwise, runs other code as many times as it runs the run's.
TRACE_TOOL_WORD = f"tool={' '.join(TEXT_TRACE_TOOL)}"


def trace_words(arm: str, probe: bytes) -> list[str]:
    """What a trace of arm `arm` runs besides its library, as the words of its list's key (`run_text.plan_key`): the
    transports of its cells, the traced run's arguments, the tracer and the probe's source `probe`."""
    return [f"transports={','.join(LAID_ARMS[arm])}", *(f"{flag}={value}" for flag, value in TRACE_RUN),
            TRACE_TOOL_WORD, f"probe={hashlib.sha256(probe).hexdigest()}"]


def arm_traces(profiles: list[pathlib.Path], transports: tuple[str, ...]) -> list[pathlib.Path]:
    """Of a traced run's `profiles` (named as `run_text.TRACE_NAME` reads them), those of cells on `transports`,
    sorted: one library's, where each transport's cells run one arm's library."""
    return sorted(path for path in profiles
                  if (found := run_text.TRACE_NAME.fullmatch(path.name)) is not None
                  and found["transport"] in transports)


@dataclass(frozen=True)
class Laying:
    """A library a run lays out by a list of its own trace: the library (a first link), the transports of the cells that
    run it (`binary_name`), and the words of its list's key besides the library's bytes (`run_text.plan_key`)."""
    library: pathlib.Path
    transports: tuple[str, ...]
    words: tuple[str, ...]


def lay_out_libraries(out: pathlib.Path, store: pathlib.Path, layings: dict[str, Laying], traced_arm: str,
                      run_args: list[str], client_cpus: str, server_cpus: str) -> dict[str, dict] | None:
    """Each library of `layings` laid out by a list of its own trace, its derivation an action addressed by its content:
    the list is kept in STORE under its key (`run_text.plan_key` of the library and its words), so a library traced
    before is linked again by the list kept and not traced again. The libraries whose lists are not kept are traced in
    one run (`run --trace-text --arms TRACED_ARM`, TRACE_RUN and `run_args`, of the probes in OUT/bin), each list made
    of its own cells' profiles (`arm_traces`), and copied to OUT/run-text-ARM.ld (`laid_list`). What laid each out,
    by arm (its key and whether it was traced now), or None, said why, when a list was not had."""
    try:
        keys = {arm: run_text.plan_key(laying.library.read_bytes(), list(laying.words))
                for arm, laying in layings.items()}
        store.mkdir(parents=True, exist_ok=True)
    except OSError as why:
        print(f"perf-matrix: NOT-MEASURED, the first links to lay out were not read: {why}", flush=True)
        return None
    missing = [arm for arm in layings if not (store / f"{keys[arm]}.ld").is_file()]
    if missing:
        trace = out / f"trace-{time.strftime('%Y%m%dT%H%M%S', time.gmtime())}-{os.getpid()}"
        traced = subprocess.run([sys.executable, "-I", str(pathlib.Path(__file__).resolve()), "run",
                                 "--bin-dir", str(out / "bin"), "--run", str(trace / "run"),
                                 "--transports", ",".join(t for arm in missing for t in layings[arm].transports),
                                 *(word for pair in TRACE_RUN for word in pair),
                                 "--client-cpus", client_cpus, "--server-cpus", server_cpus, *run_args,
                                 "--trace-text", str(trace / "profiles"), "--arms", traced_arm])
        if traced.returncode != 0:
            print("perf-matrix: NOT-MEASURED, the traced run of the first links was refused (run said why above)",
                  flush=True)
            return None
        profiles = list((trace / "profiles").iterdir()) if (trace / "profiles").is_dir() else []
        for arm in missing:
            own = arm_traces(profiles, layings[arm].transports)
            made = store / f"{keys[arm]}.ld.{os.getpid()}"
            if not own or run_text.make(layings[arm].library, made, own) != 0:
                made.unlink(missing_ok=True)
                print(f"perf-matrix: NOT-MEASURED, no list was made of arm {arm}'s first link from the "
                      f"{len(own)} profile(s) of its cells under {trace / 'profiles'}", flush=True)
                return None
            os.replace(made, store / f"{keys[arm]}.ld")
    for arm in layings:
        shutil.copy2(store / f"{keys[arm]}.ld", laid_list(out, arm))
        print(f"perf-matrix: arm {arm} is laid out by the list of its own trace {keys[arm][:16]}, "
              f"{'traced now' if arm in missing else 'kept from an earlier trace of the same library'}", flush=True)
    return {arm: {"key": keys[arm], "traced": arm in missing} for arm in layings}


def cmd_lay_out(out: pathlib.Path, store: pathlib.Path, client_cpus: str, server_cpus: str) -> int:
    """Each arm of LAID_ARMS laid out by a list of its own trace (`lay_out_libraries`): its first link (OUT/first-ARM)
    keyed with `trace_words`, the arms whose lists are not kept traced in one run of arm W's probes, each list copied
    to OUT/run-text-ARM.ld, and what laid each out to OUT/run-text.json, which the run's record takes. Exit 0 every
    arm's list there, 2 not."""
    try:
        probe = PROBE_SOURCE.read_bytes()
    except OSError as why:
        print(f"perf-matrix: NOT-MEASURED, the probe's source was not read: {why}", flush=True)
        return 2
    layings = {arm: Laying(first_dir(out, arm) / "libwz_capi_pico.so", LAID_ARMS[arm], tuple(trace_words(arm, probe)))
               for arm in LAID_ARMS}
    arms = lay_out_libraries(out, store, layings, "W", ["--reference-record", str(out / "reference.json")],
                             client_cpus, server_cpus)
    if arms is None:
        print("perf-matrix: the arms' first links are made by `wz-arm --first-link`", flush=True)
        return 2
    said = {"layout": "own", "arms": arms}
    (out / "run-text.json").write_text(json.dumps(said, indent=1, sort_keys=True) + "\n", encoding="utf-8")
    return 0


#: The transports arm X's cells run its one library by (`binary_name`: one probe, `perf_probe_X`, for each); the
#: program transport has no probe of arm X.
EXTERNAL_LAID_TRANSPORTS = ("tcp", "udp", "multicast")


def external_trace_words(record: dict, probe: bytes) -> list[str]:
    """What a trace of arm X runs besides its library, as the words of its list's key (`run_text.plan_key`): its
    transports, the traced run's arguments, the probe's source `probe` and the config.h the probe was compiled against
    (the external record's `config_h_sha256`), which decides which of the library's doors the probe calls, and the
    tracer (`TRACE_TOOL_WORD`)."""
    return [f"transports={','.join(EXTERNAL_LAID_TRANSPORTS)}", *(f"{flag}={value}" for flag, value in TRACE_RUN),
            TRACE_TOOL_WORD, f"probe={hashlib.sha256(probe).hexdigest()}", f"config_h={record['config_h_sha256']}"]


def cmd_lay_out_external(out: pathlib.Path, store: pathlib.Path, client_cpus: str, server_cpus: str) -> int:
    """Arm X, a library built for a deployment (OUT/external.json, `external-record`), laid out by a list of its own
    trace (`lay_out_libraries`): the library the record names is a first link, keyed with `external_trace_words`,
    traced, where no list is kept, by one run of arm X's probe (`run --external-record`), the list copied to
    OUT/run-text-X.ld and what laid it out to OUT/run-text-X.json. The library is not linked again here: its build is
    the deployment's (`scripts/lib/wz_package.py --run-text` for a package of wz's). Exit 0 the list there, 2 not."""
    try:
        record = json.loads((out / "external.json").read_text(encoding="utf-8"))
        probe = PROBE_SOURCE.read_bytes()
    except (OSError, ValueError) as why:
        print(f"perf-matrix: NOT-MEASURED, arm X has no record to lay out (`external-record` first): {why}", flush=True)
        return 2
    if not isinstance(record, dict) or record.get("status") != "built":
        why = record.get("why") if isinstance(record, dict) else record
        print(f"perf-matrix: NOT-MEASURED, arm X was not built: {why}", flush=True)
        return 2
    laying = Laying(pathlib.Path(record["library"]), EXTERNAL_LAID_TRANSPORTS,
                    tuple(external_trace_words(record, probe)))
    arms = lay_out_libraries(out, store, {"X": laying}, "X",
                             ["--reference-record", str(out / "reference.json"),
                              "--external-record", str(out / "external.json")], client_cpus, server_cpus)
    if arms is None:
        return 2
    said = {"layout": "own", "arms": arms}
    (out / "run-text-X.json").write_text(json.dumps(said, indent=1, sort_keys=True) + "\n", encoding="utf-8")
    return 0


def cargo_named_features(cargo_args: list[str]) -> list[str]:
    """The features a build's cargo arguments name (`wz_config.cargo_args_of`), none where they name none."""
    if "--features" not in cargo_args:
        return []
    return [f for f in cargo_args[cargo_args.index("--features") + 1].split(",") if f]


def cmd_package_include(out: pathlib.Path, named: tuple[str, str]) -> int:
    """The headers arm X's probe compiles against when arm X is a package of wz's built by the profile the option
    and value `named` give (`profile_input.given`, as `scripts/lib/wz_package.py` takes it): the reference
    export's (`reference` first) in OUT/include-X, with the config.h of that profile's build of the pico ABI in place of the reference's, rendered from the
    build the package's own resolver names (`wz_config.build_of` of the profile), its limits and policies with
    it, so the probe allocates the structs the package's library writes. Exit 0 written, 2 not."""
    import wz_config

    try:
        profile = profile_input.given(*named)
    except profile_input.Refusal as why:
        print(f"perf-matrix: NOT-MEASURED, {why}", flush=True)
        return 2
    reference_include = out / "include-P"
    if not (reference_include / "zenoh-pico" / "config.h").is_file():
        print(f"perf-matrix: NOT-MEASURED, {reference_include} holds no headers of the reference: run "
              "`reference` first", flush=True)
        return 2
    try:
        decl = wz_config.load_decl()
        table = wz_config.manifest_features(wz_config.MANIFESTS["pico"])
        cargo, env = wz_config.build_of(decl, "pico", [profile.path])
        profile_input.refuse_unshippable(profile, cargo_named_features(cargo), table)
        built_env = {**os.environ, **dict(line.partition("=")[::2] for line in env)}
        header = wz_config.pico_config_header(decl, wz_config.enabled_features(table, cargo_named_features(cargo)),
                                              built_env)
    except (wz_config.PresetError, profile_input.Refusal, KeyError, ValueError, OSError) as error:
        print(f"perf-matrix: NOT-MEASURED, the build of profile {profile.id}: {error}", flush=True)
        return 2
    conflicts = wz_config.pico_header_conflicts(decl, "pico", header)
    if conflicts:
        print(f"perf-matrix: NOT-MEASURED, the config.h of profile {profile.id} reads back as another build: "
              f"{'; '.join(conflicts)}", flush=True)
        return 2
    inc = out / "include-X"
    if inc.exists():
        shutil.rmtree(inc)
    shutil.copytree(reference_include, inc, symlinks=True)
    (inc / "zenoh-pico" / "config.h").write_text(header, encoding="utf-8")
    print(f"perf-matrix: arm X's headers: the build of profile {profile.said}, "
          f"{len(cargo_named_features(cargo))} feature(s) named, {len(env)} limit and policy value(s)", flush=True)
    return 0


#: What a side's record of its layout says when it states none, or none this tree reads: a build before the arms were
#: laid out by their own trace, or a record that is no object.
NO_LAYOUT_SAID = {"layout": "none",
                  "why": "states no plan of its own build (built before the arms were laid out by their own trace)"}


def side_layout(path: pathlib.Path) -> dict:
    """The layout a side of a pair was built with (its run-text.json, `perf_src_own`): `{"layout": "own", ...}`, or
    `{"layout": "none", "why": ...}` for a side without a plan of its own build, its record's why kept (one an earlier
    tree wrote of the committed list among them), NO_LAYOUT_SAID for a record that states none or is no object."""
    try:
        said = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, ValueError):
        return dict(NO_LAYOUT_SAID)
    if not isinstance(said, dict) or said.get("layout") not in ("own", "none", "committed"):
        return dict(NO_LAYOUT_SAID)
    if said["layout"] == "own":
        return said
    why = said.get("why")
    return {"layout": "none", "why": why} if isinstance(why, str) and why else dict(NO_LAYOUT_SAID)


def pair_layout(head: dict, base: dict) -> dict:
    """The one layout a pair reads both sides by: the plans of both sides' own builds. A side without one refuses the
    pair (Refused, each side that lacks it named with why): never one side by its own plan and the other by another
    layout, whose gain would read as the step's (`layout_refusal`), and no list of neither build in their place."""
    sides = {"head": head, "base": base}
    lacking = [side for side in ("base", "head") if sides[side].get("layout") != "own"]
    if lacking:
        raise Refused("the pair has no one layout: " + "; ".join(
            f"its {side} side has no plan of its own build ({sides[side].get('why') or NO_LAYOUT_SAID['why']})"
            for side in lacking))
    return {"layout": "own", "said": "own both", "used": {"head": "own", "base": "own"}, "sides": sides}


def layout_refusal(said: object) -> str:
    """Why a run's record of its layout (`run --run-text-record`) cannot stand, or an empty text: a record of another
    layout than the plans of the arms' own builds, or a pair's record whose two sides were read by different layouts,
    or by another layout than the one it names. A record of one tree's arms (`lay-out`) names no sides and stands."""
    if not isinstance(said, dict):
        return "is no record of a layout"
    if said.get("layout") != "own":
        return f"names the {said.get('layout')} layout, and the arms are read by the plans of their own builds alone"
    used = said.get("used")
    if used is None:
        return ""
    if not isinstance(used, dict) or set(used) != {"head", "base"}:
        return "names no layout of each side"
    if used["head"] != used["base"]:
        return (f"reads the step's side by the {used['head']} layout and the side before by the {used['base']} one, "
                "so the layout's gain would read as the step's")
    if used["head"] != said.get("layout"):
        return f"reads both sides by the {used['head']} layout and names the {said.get('layout')} one"
    return ""


def run_text_check_words(words: list[str]) -> tuple[pathlib.Path, pathlib.Path] | None:
    """The library and the list `run-text-check` reads from its words (LIBRARY SCRIPT), or None, a usage error: no list
    is read by default, as a library's layout is the plan its own build was given."""
    return (pathlib.Path(words[0]), pathlib.Path(words[1])) if len(words) == 2 else None


def cmd_pair_layout(head: pathlib.Path, base: pathlib.Path, out: pathlib.Path) -> int:
    """`pair-layout`: the layout of a pair (`pair_layout` of the sides' records HEAD and BASE) written to OUT and its
    word printed, own. Exit 0; 2, OUT not written and why said, when a side has no plan of its own build, or when OUT
    was not written."""
    try:
        said = pair_layout(side_layout(head), side_layout(base))
    except Refused as why:
        print(f"perf-matrix: NOT-MEASURED, {why}", file=sys.stderr, flush=True)
        return 2
    try:
        out.write_text(json.dumps(said, indent=1, sort_keys=True) + "\n", encoding="utf-8")
    except OSError as why:
        print(f"perf-matrix: the layout of the pair was not written to {out}: {why}", file=sys.stderr, flush=True)
        return 2
    print(f"perf-matrix: the pair is read by one layout, {said['said']}", file=sys.stderr, flush=True)
    print(said["layout"], flush=True)
    return 0


#: The limits a run states over the preset of each wz arm `wz-arm` and `preset-arm` build, `ID=value` words
#: separated by commas (`asked_limits`). Every such build otherwise takes its ABI's preset alone, the limits and
#: policies of the environment it is run in dropped (`capability_cost_gate.limit_env`), so a value a run means its
#: arms to hold is named here and nowhere else.
WZ_LIMITS_ENV = "PICO_CMP_WZ_LIMITS"


def asked_limits(text: str, decl: dict) -> dict[str, str]:
    """The limits `text` states (`WZ_LIMITS_ENV`), as the variables a build reads them by (each limit's
    `kconfig`, `WZ_LIMIT_<ID>`): each word a limit the declaration `decl` names by its id, a whole number
    within the limit's range, each limit named once. Any other word is refused (Refused): a build that holds
    another value than the run states measures another library than the run says."""
    by_id = {lim["id"]: lim for lim in decl["limits"]}
    asked: dict[str, str] = {}
    for word in text.split(",") if text.strip() else []:
        name, sep, value = word.strip().partition("=")
        lim = by_id.get(name)
        if not sep or lim is None:
            raise Refused(f"{WZ_LIMITS_ENV} names {word.strip()!r}, which is no ID=value of a declared limit")
        if not value.isdigit():
            raise Refused(f"{WZ_LIMITS_ENV} states {name}={value!r}, which is no whole number")
        span = lim.get("range")
        if span is not None and not span[0] <= int(value) <= span[-1]:
            raise Refused(f"{WZ_LIMITS_ENV} states {name}={value}, outside its range {span[0]}..{span[-1]}")
        if lim["kconfig"] in asked:
            raise Refused(f"{WZ_LIMITS_ENV} states {name} twice")
        asked[lim["kconfig"]] = str(int(value))
    return asked


def arm_limits(preset: Mapping[str, str], asked: Mapping[str, str]) -> dict[str, str]:
    """The limits and policies a wz arm is built under: its ABI's preset (`capability_cost_gate.case_limits`)
    with the limits the run states over it (`asked_limits`) in place of the preset's values of them."""
    return {**preset, **asked}


def limits_not_taken(env: Mapping[str, str], asked: Mapping[str, str]) -> list[str]:
    """The stated limits a build's environment `env` does not carry at the stated value, as `NAME=value`
    words: a build that would leave each of them at its preset's value."""
    return [f"{name}={value}" for name, value in asked.items() if env.get(name) != value]


def stated_words(asked: Mapping[str, str]) -> str:
    """The limits a run states, as the words a record line names them by."""
    return " ".join(f"{name}={value}" for name, value in asked.items())


def run_limits() -> dict[str, str]:
    """The limits this run states over its wz arms' presets (`asked_limits` of `WZ_LIMITS_ENV`)."""
    import wz_config

    return asked_limits(os.environ.get(WZ_LIMITS_ENV, ""), wz_config.load_decl())


def refuse_untaken(arm: str, env: Mapping[str, str], asked: Mapping[str, str]) -> None:
    """Nothing where the environment `env` arm `arm` is built in carries every limit the run states at its value;
    refused (Refused) otherwise, before anything is built: the library would hold the preset's value."""
    missed = limits_not_taken(env, asked)
    if missed:
        raise Refused(f"the build of arm {arm} does not carry {', '.join(missed)}, which {WZ_LIMITS_ENV} states")


def cmd_wz_limits() -> int:
    """`wz-limits`: the limits the run states (`WZ_LIMITS_ENV`), one line of `NAME=value` words (empty for
    none), which the shell builds its own wz library under and names in each run's head; exit 2 refused."""
    try:
        print(stated_words(run_limits()))
    except (Refused, KeyError, ValueError, OSError) as why:
        print(f"perf-matrix: NOT-MEASURED, {why}", flush=True)
        return 2
    return 0


def turn_on_list(text: str) -> list[str]:
    """The capabilities `--turn-on` names, comma-separated; an empty name or one named twice is refused
    (Refused), as a list the run's record would read otherwise than its build."""
    names = text.split(",") if text else []
    if any(not name for name in names) or len(set(names)) != len(names):
        raise Refused(f"--turn-on {text!r} names an empty capability or one twice")
    return names


def preset_arm_words(shape: str, turn_on: tuple[str, ...], first: bool, stated: str = "") -> str:
    """The end of the preset arm's record line: the size gate's case `shape` it is built as and how it differs from
    that case. The ways are apart (one picks the capabilities compiled, one the link's layout, one the limits held
    over the preset's, `stated`), so an arm may have several, and then the line names each."""
    return (f"(the size gate's {shape}{', its first link, no run laid out' if first else ''})"
            + (f", capabilities turned on over the preset: {','.join(turn_on)}" if turn_on else "")
            + (f", limits stated over the preset: {stated}" if stated else ""))


def cmd_preset_arm(out: pathlib.Path, original: str, stdlib: str, turn_on: tuple[str, ...] = (),
                   first: bool = False) -> int:
    """Arm W of the parity matrix (docs/upstream-parity.md section 5b) for the pico family: wz-capi-pico-lib for
    configs/<original>_defconfig alone, its features from the one resolver's configuration
    (`wz_config.configuration_of`), with `stdlib`, built as the size gate builds the case of that form
    (`bench_case`, `capability_cost_gate.case_build` in the gate's `build_env`), and so under the limits and
    policies of that same configuration (`capability_cost_gate.case_limits`, `wz_config.build_of`), so the
    parity's size and memory cells read the library of the package form unless told another form; its library copied
    to OUT/lib-W and its build's log to OUT/build-wz.log. The two lines it prints are the run record's.
    With `turn_on`, each of those capabilities is turned on over the configuration
    (`wz_config.with_capabilities`), one it cannot turn on refused unbuilt, and the first line names them.

    `first` reads the case's link as its first link: the size gate's case of the form, its functions left where the
    linker puts them in `.text`, with no run-text list moving them to an output section of their own; a link a list
    laid out is refused (`first_link_refusal`).
    A callgrind profile of the laid-out library names no object, file or line in any function the list moves to
    `.text.run`, though the line tables hold them (a run of 2026-12-12: every function the list names read `???`,
    every one it leaves read by its lines); the first link's profile reads them all. Its instructions are the
    laid-out library's: the list moves code and changes none."""
    import capability_cost_gate as cost
    import wz_config

    if wz_config.BASE_ABI.get(original) != "pico":
        print(f"perf-matrix: NOT-MEASURED, `{original}` is no original built through the pico ABI", flush=True)
        return 2
    decl = wz_config.load_decl()
    try:
        kconf = wz_config.with_capabilities(decl, wz_config.configuration_of("pico", []), list(turn_on))
        named = wz_config.resolved_features(decl, "pico", kconf)
        engine = wz_config.statement_engine("pico")
        wz_config.engine_stdlib(engine, stdlib)
        case = bench_case("W", engine, stdlib, named)
        env, _ = cost.build_env()
        asked = run_limits()
        plan = cost.case_build(case, env, limits=arm_limits(cost.case_limits(case), asked))
        refuse_untaken("W", plan.env, asked)
    except (wz_config.PresetError, KeyError, ValueError, OSError, Refused) as error:
        print(f"perf-matrix: NOT-MEASURED, arm W of {original}: {error}", flush=True)
        return 2
    with (out / "build-wz.log").open("w", encoding="utf-8") as stream:
        built = subprocess.run(list(plan.cmd), cwd=cost.CRATES, env=dict(plan.env), stdout=stream,
                               stderr=subprocess.STDOUT)
    if built.returncode != 0:
        print(f"perf-matrix: NOT-MEASURED, arm W of {original} ({built_as(case)}) did not build "
              f"(see {out / 'build-wz.log'})", flush=True)
        return 2
    why = first_link_refusal(plan.lib) if first else ""
    if why:
        print(f"perf-matrix: NOT-MEASURED, arm W of {original}: {why}", flush=True)
        return 2
    lib = out / "lib-W"
    lib.mkdir(parents=True, exist_ok=True)
    shutil.copy2(plan.lib, lib / plan.lib.name)
    print(f"wz_build={built_as(case)}; stdlib {stdlib}, profile {case.profile}, "
          f"cargo configuration {list(case.cargo_configs) or 'none'}, linker arguments {list(plan.link_args)} "
          f"{preset_arm_words(shape_name(engine, stdlib), turn_on, first, stated_words(asked))}", flush=True)
    print(f"wz_build_env={' '.join(plan.limits)}", flush=True)
    return 0


# -- arm X: an external library of the pico API ------------------------------------------------------------

#: The variables that name arm X. The library and its headers are a deployment's; the repository holds only
#: this mechanism, so their name, paths and figures are written to the run's local files and nowhere else.
EXTERNAL_LIB = "WZ_PERF_EXTERNAL_LIB"
EXTERNAL_INCLUDE = "WZ_PERF_EXTERNAL_INCLUDE"
EXTERNAL_NAME = "WZ_PERF_EXTERNAL_NAME"
#: Set to 1 when arm X is a library of wz's with the program's transport (app-transport) and its probe over that
#: transport, perf_probe_Xapp, was built against it (scripts/pico-compare.sh perf_package_arm).
EXTERNAL_PROGRAM = "WZ_PERF_EXTERNAL_PROGRAM"
#: The table of W over X, which holds the deployment's figures and so lives outside the repository.
EXTERNAL_TABLE = "WZ_PERF_EXTERNAL_TABLE"


def sha256_of(path: pathlib.Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as stream:
        for block in iter(lambda: stream.read(1 << 20), b""):
            digest.update(block)
    return digest.hexdigest()


def external_record(env: dict[str, str], why: str) -> dict:
    """The record of arm X: not measured, with `why`, or built from what the environment names, with the
    digests of the library and of its config.h so a run says which build it timed, and whether its build has a
    udp/ listener as its config.h states it (`udp_listener`: the macro of udp-listen at 1 or 0, as a library of
    wz's states every capability of the profile it was built by; None where the header states nothing of it)."""
    import wz_config

    if why:
        return {"status": "not-measured", "why": why}
    lib = pathlib.Path(env[EXTERNAL_LIB]).resolve()
    config = pathlib.Path(env[EXTERNAL_INCLUDE]).resolve() / "zenoh-pico" / "config.h"
    stated = wz_config.wz_feature_states(config.read_text(encoding="utf-8"))
    listener = stated.get(wz_config.wz_feature_macro(UDP_LISTENER_FEATURE))
    return {"status": "built", "name": env.get(EXTERNAL_NAME) or "unnamed", "library": str(lib),
            "library_sha256": sha256_of(lib), "config_h": str(config), "config_h_sha256": sha256_of(config),
            "program_transport": env.get(EXTERNAL_PROGRAM) == "1",
            "udp_listener": None if listener is None else listener == 1}


def base_refusal(before: object, record: dict) -> str:
    """Why the record of the build before (`run --base-record`, the `reference.json` of its build with its `commit`)
    cannot stand as arm B beside this run's arm W, or an empty text: it names no commit, or its arm W was built on
    another engine or with another standard library than this run's, so the step from it would read the form and
    not the commit."""
    if not isinstance(before, dict) or not isinstance(before.get("commit"), str) or not before["commit"]:
        return "names no commit"
    if run_engine(before) != record.get("engine") or run_stdlib(before) != record.get("stdlib"):
        return (f"was built on the {run_engine(before)} engine with {run_stdlib(before)}, and this run's arm W on the "
                f"{record.get('engine')} engine with {record.get('stdlib')}")
    if not isinstance(before.get("wz_udp_features"), list):
        return "lists no features of its udp build (`wz_udp_features`)"
    return ""


def run_arms(external: dict, with_base: bool = False) -> tuple[str, ...]:
    """The arms a run measures: P and W always, X when its record says it was built, and B, the build before, when
    the run was given its record (`run --base-record`)."""
    arms = ARMS if external.get("status") == "built" else ("P", "W")
    return (*arms, BASE_ARM) if with_base else arms


def rotation(arms: tuple[str, ...], rep: int) -> tuple[str, ...]:
    """The order of the arms in repetition `rep` (from 1): each repetition starts one arm later than the one before,
    so over as many repetitions as arms each arm runs in each place once, as the runner on Windows orders them
    (`plan_arms`); with two arms that is their alternation."""
    turn = (rep - 1) % len(arms)
    return (*arms[turn:], *arms[:turn])


def traced_arms(arms: tuple[str, ...], asked: list[str], tracing: bool) -> tuple[str, ...]:
    """The arms a run measures (`run_arms`) narrowed to `asked` (--arms), which a traced run alone narrows: its
    figures are judged by no one, while a run whose figures are judged reads every arm in each cell. An arm the run
    does not build, and a narrowed run that is not traced, are refused (Refused)."""
    if not asked:
        return arms
    if not tracing:
        raise Refused("--arms narrows a run under a tracer alone (--trace-text, --fault-trace or --heap-shim): a "
                      "measured run reads every arm of a cell")
    unknown = [arm for arm in asked if arm not in arms]
    if unknown:
        raise Refused(f"--arms names {', '.join(unknown)}, which this run does not build ({', '.join(arms)})")
    return tuple(arm for arm in arms if arm in asked)


def cmd_external_record(out: pathlib.Path, why: str) -> int:
    try:
        record = external_record(dict(os.environ), why)
    except (KeyError, OSError) as error:
        print(f"perf-matrix: the record of arm X could not be made: {error}", file=sys.stderr)
        return 2
    out.write_text(json.dumps(record, indent=1, sort_keys=True) + "\n", encoding="utf-8")
    return 0


# -- the gate -------------------------------------------------------------------------------------------------

#: The committed tables of W over P: of runs on Linux, and of runs on Windows. A platform's rows are filled
#: from its own runs and judge only those: the two hosts differ in their sockets, scheduler and clocks, so a
#: ratio read on one says nothing of the other.
CEILING = ROOT / "deploy" / "pico_perf_ceiling.json"
CEILING_WINDOWS = ROOT / "deploy" / "pico_perf_ceiling_windows.json"
CEILING_WINDOWS_X86 = ROOT / "deploy" / "pico_perf_ceiling_windows_x86.json"
#: The platforms a run is made on (`record.platform`, a table's `platform`), each with its committed table. A
#: run or a table that names none is Linux's, as every one was before the field.
PLATFORMS = {"linux": CEILING, "windows-x64": CEILING_WINDOWS, "windows-x86": CEILING_WINDOWS_X86}
DEFAULT_PLATFORM = "linux"
#: The most of the pinned CPUs something other than a cell's two processes may take while the cell is read
#: (`foreign_limit` of a run's record), per platform; a cell over it is run again (`max_runs`). Linux's is
#: nodrop's. Windows' is held far lower: on the Windows host a share of 0.2 to 1.1% split each arm's
#: repetitions of a round trip's p99 between about 60 us and 150 to 180 us and let a run of three
#: repetitions set ceilings of 1.5 to 3.0 that no library caused, where the readings of a quiet host share
#: at most WINDOWS_FOREIGN_LIMIT: 94 of 96 cells of two quiet runs shared 0.17% or less, the other two
#: 0.48 and 0.55% (docs/c-abi-migration/windows-round-trip-tail.md section 2).
WINDOWS_FOREIGN_LIMIT = 0.002
FOREIGN_LIMITS = {"linux": FOREIGN_LIMIT, "windows-x64": WINDOWS_FOREIGN_LIMIT, "windows-x86": WINDOWS_FOREIGN_LIMIT}
TABLE_SCHEMA = "wz-pico-perf-ceiling/2"
#: An open debt of the store's inventory, by its id: what a filled row of a table that is no lock is filed under
#: (decision D5), and a table's own `debt`, the one `record` files the rows it writes under.
DEBT_ID = re.compile(r"debt-[a-z0-9][a-z0-9-]*")
#: The engines arm W is built on, as `wz_config.PICO_ENGINES` names them: a run records the one it measured
#: and a table the one its rows were filled from, and the gate refuses a run against another engine's rows.
ENGINES = ("coop",)
#: The standard libraries arm W is built with, as `wz_config.PICO_STDLIBS` names them: a run records the one it
#: measured and a table the one its rows were filled from, and the gate refuses a run against another's rows, as
#: it refuses another engine's.
STDLIBS = ("std", "nostd")
#: The standard library of a reading that names none: every library was built with `std` before the field.
UNSTATED_STDLIB = "std"
#: The builds arm W is compared as, by the original whose preset in wz it is (`wz_config.PICO_BENCH_ORIGINAL`):
#: a run records the one its build states (`reference` writes `wz_preset`) and a table the one its rows were
#: filled from, and the gate refuses a run against another build's rows. A run that states none measured the
#: crate's default features, which carry planes zenoh-pico's own build has not.
PRESETS = ("zenoh-pico",)
PAIR_NAMES = {"P": "W/P", "X": "W/X"}
#: The figures the gate holds, per workload: the round trip at its middle and its tail, the CPU the
#: answering side spent per answer, the delivered rate, the CPU a delivered message cost both sides and the
#: receiving side alone, and the peak resident set. ping's CPU is not held: it holds the probe's own spin while
#: it waits, so it is the round trip again. The receiving side is held beside the sum because the sum lets a
#: sender's lead hide a receive that costs several times the reference's.
GATED = {"rtt": ("rtt_p50_us", "rtt_p99_us", "pong_cpu_ns_per_rtt", "rss_kib"),
         "thr": ("msgs_per_s", "cpu_ns_per_msg", "cpu_ns_per_msg_sub", "rss_kib")}
#: The measured repetitions each arm needs before a cell has an interval.
MIN_REPS = 3
#: The tolerance a new table of W over X is written with; a table states its own.
DEFAULT_TOLERANCE = 0.05
ROW_KINDS = ("locked", "ratio_at_most", "reference_lost")


def row_key(transport: str, batching: bool, workload: str, size: int, metric: str) -> str:
    return f"{transport}/{'on' if batching else 'off'}/{workload}/{size}/{metric}"


def key_order(key: str) -> tuple:
    """The order the matrix runs its cells in, and each workload's held figures in the order GATED names them."""
    transport, batching, workload, size, metric = key.split("/")
    held = GATED.get(workload, ())
    return (TRANSPORTS.index(transport) if transport in TRANSPORTS else len(TRANSPORTS), batching, workload,
            int(size) if size.isdigit() else 0, held.index(metric) if metric in held else len(held), metric)


def population(ref: str, absent: dict[tuple[str, str], str], sizes: tuple[int, ...] = DEFAULT_SIZES) -> list[str]:
    """Every row a full run of the matrix gives the pair of W and `ref`: each transport both arms have
    (`absent`, of `not_applicable`), both batchings, both workloads, each size and each held figure."""
    return [row_key(t, b, w, s, m)
            for t in TRANSPORTS if binary_name("W", t, absent) and binary_name(ref, t, absent)
            for b in (False, True) for w in WORKLOADS for s in sizes for m in GATED[w]]


def ceil3(value: float) -> float:
    """`value` rounded up to three decimals, so the reading a ratchet is written from passes it."""
    return math.ceil(value * 1000 - 1e-9) / 1000


@dataclass(frozen=True)
class Reading:
    """What a run says of one row: `ratio` with the cost ratio, its interval and its verdict, or why it has
    none (`wz-lost`, `reference-lost`, `too-few`)."""

    state: str
    why: str = ""
    point: float = 0.0
    lo: float = 0.0
    hi: float = 0.0
    verdict: str = ""

    def shown(self) -> str:
        return f"{self.verdict}, cost ratio {self.point:.3f} [{self.lo:.3f}, {self.hi:.3f}]"


def cost_ratio(metric: str, wz: list[float], ref: list[float]) -> tuple[float, float, float]:
    """The cost ratio of a figure and its 95% bootstrap interval: wz over the reference when the figure is
    better lower, the reference over wz when better higher, so below 1 is wz ahead either way."""
    return bootstrap_ratio(wz, ref) if METRICS[metric] == "lower" else bootstrap_ratio(ref, wz)


def verdict_of(lo: float, hi: float) -> str:
    return "WIN" if hi < 1.0 else "LOSS" if lo > 1.0 else "TIE"


def readings(cells: list[dict], ref: str, named: str = "the reference") -> dict[str, Reading]:
    """Every row of the pair of W and `ref` that a run's cells have, read. A repetition the host disturbed
    is no repetition; any other lost repetition of wz fails its rows, since what wz could not do once is a
    defect, not noise. A reference that lost every repetition leaves its rows without a ratio. `named` is what
    a row without a ratio calls arm `ref`."""
    groups: dict[tuple, dict[str, dict]] = {}
    for cell in cells:
        key = (cell["transport"], cell["batching"], cell["workload"], cell["size"])
        arm = groups.setdefault(key, {}).setdefault(cell["arm"], {"figures": [], "lost": [], "na": False})
        if cell["status"] == "measured":
            arm["figures"].append(numbers(cell["figures"]))
        elif cell["status"] == "lost" and not cell.get("disturbed"):
            arm["lost"].append(f"r{cell['rep']}: {cell.get('why', 'no reason given')}")
        elif cell["status"] == "not-applicable":
            arm["na"] = True
    out: dict[str, Reading] = {}
    for (transport, batching, workload, size), arms in groups.items():
        wz, other = arms.get("W"), arms.get(ref)
        if wz is None or other is None or wz["na"] or other["na"]:
            continue
        for metric in GATED.get(workload, ()):
            key = row_key(transport, batching, workload, size, metric)
            if wz["lost"]:
                out[key] = Reading("wz-lost", f"wz lost {len(wz['lost'])} repetition(s) ({wz['lost'][0]})")
                continue
            if not other["figures"] and other["lost"]:
                out[key] = Reading("reference-lost", f"{named} lost every repetition ({other['lost'][0]})")
                continue
            ws = [f[metric] for f in wz["figures"] if f.get(metric, 0) > 0]
            rs = [f[metric] for f in other["figures"] if f.get(metric, 0) > 0]
            if len(ws) < MIN_REPS or len(rs) < MIN_REPS:
                out[key] = Reading("too-few", f"{len(ws)} repetition(s) of wz and {len(rs)} of {named} gave "
                                              f"{metric}, and an interval needs {MIN_REPS} of each")
                continue
            point, lo, hi = cost_ratio(metric, ws, rs)
            out[key] = Reading("ratio", point=point, lo=lo, hi=hi, verdict=verdict_of(lo, hi))
    return out


def fill_row(reading: Reading | None) -> dict | None:
    """The row a reading writes: WIN is locked at once, any other ratio is a ratchet at the upper end of its
    interval, a reference that lost the cell says so; a reading with no ratio writes nothing."""
    if reading is None:
        return None
    if reading.state == "ratio":
        return {"locked": True} if reading.verdict == "WIN" else {"ratio_at_most": ceil3(reading.hi)}
    if reading.state == "reference-lost":
        return {"reference_lost": reading.why}
    return None


@dataclass(frozen=True)
class Judged:
    """One row's outcome (PASS, FAIL, NOT-MEASURED), the sentence that says why, and the row to write in
    its place when the gate has one to suggest."""

    key: str
    outcome: str
    sentence: str
    edit: dict | None = None
    reading: Reading | None = None


def judge(found: dict[str, Reading], rows: dict, tolerance: float) -> list[Judged]:
    """Every row of the table and every row the run has, judged."""
    out = []
    for key in sorted(set(found) | set(rows), key=key_order):
        reading = found.get(key)
        fill = fill_row(reading)
        if reading is None:
            out.append(Judged(key, "NOT-MEASURED", "this run did not measure the cell"))
            continue
        if key not in rows:
            out.append(Judged(key, "FAIL", "the run has this cell and the table has no row for it: a row is added "
                                           "with the cell, never left out", fill, reading))
            continue
        row = rows[key]
        if row is None:
            how = ("`perf_matrix.py record` writes it from this run's log" if fill is not None
                   else f"this run cannot fill it ({reading.why})")
            out.append(Judged(key, "FAIL", f"the row is not filled; {how}", fill, reading))
            continue
        if reading.state == "wz-lost":
            out.append(Judged(key, "FAIL", reading.why, None, reading))
        elif reading.state == "too-few":
            out.append(Judged(key, "NOT-MEASURED", reading.why, None, reading))
        elif reading.state == "reference-lost":
            if "reference_lost" in row:
                out.append(Judged(key, "PASS", f"the reference still loses this cell: {reading.why}", None, reading))
            else:
                out.append(Judged(key, "NOT-MEASURED", f"{reading.why}, so the row is not judged", None, reading))
        elif "reference_lost" in row:
            out.append(Judged(key, "FAIL", f"the reference measures this cell now ({reading.shown()}); write the "
                                           f"row from the reading", fill, reading))
        elif row.get("locked"):
            if reading.verdict == "WIN":
                out.append(Judged(key, "PASS", reading.shown(), None, reading))
            else:
                out.append(Judged(key, "FAIL", f"locked to WIN, and this run read {reading.shown()}", None, reading))
        else:
            limit = row["ratio_at_most"]
            if reading.hi > limit * (1 + tolerance):
                out.append(Judged(key, "FAIL", f"{reading.shown()}: the upper end exceeds the ratchet {limit} by more "
                                               f"than the tolerance {tolerance}", None, reading))
            elif reading.verdict == "WIN":
                out.append(Judged(key, "PASS", f"{reading.shown()}: a WIN, so lock the row", {"locked": True},
                                  reading))
            elif ceil3(reading.hi) < limit:
                out.append(Judged(key, "PASS", f"{reading.shown()}: under the ratchet {limit}, so tighten it",
                                  {"ratio_at_most": ceil3(reading.hi)}, reading))
            else:
                out.append(Judged(key, "PASS", f"{reading.shown()}: within the ratchet {limit}", None, reading))
    return out


def debts(judged: list[Judged]) -> list[Judged]:
    """The rows a run read as a ratio that is not a WIN, the largest upper end first: the order they are paid
    in."""
    owed = [j for j in judged if j.reading is not None and j.reading.state == "ratio" and j.reading.verdict != "WIN"]
    return sorted(owed, key=lambda j: -j.reading.hi)


def outcome_of(judged: list[Judged]) -> str:
    outcomes = {j.outcome for j in judged}
    return "FAIL" if "FAIL" in outcomes else "NOT-MEASURED" if "NOT-MEASURED" in outcomes or not judged else "PASS"


def exit_status(outcomes: list[str]) -> int:
    return 1 if "FAIL" in outcomes else 3 if "NOT-MEASURED" in outcomes else 0


def refuse_duplicates(pairs: list[tuple[str, object]]) -> dict:
    seen: dict = {}
    for key, value in pairs:
        if key in seen:
            raise Refused(f"the key {key} is written twice")
        seen[key] = value
    return seen


def row_error(value: object) -> str | None:
    """Why a row of a table is malformed, or None when it is one of the four shapes."""
    if value is None:
        return None
    if not isinstance(value, dict) or len(value) != 1 or next(iter(value)) not in ROW_KINDS:
        return f"a row is null or an object of one of {', '.join(ROW_KINDS)}, not {json.dumps(value)}"
    kind, given = next(iter(value.items()))
    if kind == "locked" and given is not True:
        return "`locked` is true or the row is something else"
    if kind == "ratio_at_most" and (isinstance(given, bool) or not isinstance(given, (int, float)) or given <= 0):
        return "`ratio_at_most` is a positive number"
    if kind == "reference_lost" and (not isinstance(given, str) or not given.strip()):
        return "`reference_lost` says why, in words"
    return None


def entry_error(value: object, owed: bool) -> str | None:
    """Why one row of a table is malformed, or None: `{"held": <a row of the four shapes>, "debt": <a debt id or
    null>}`, a lock or a row not filled with no debt. A filled row that is no lock of a table of W over P
    (`owed`) names its debt."""
    if not isinstance(value, dict) or set(value) != {"held", "debt"}:
        return f'a row is {{"held": ..., "debt": ...}} and nothing else, not {json.dumps(value)}'
    held, debt = value["held"], value["debt"]
    error = row_error(held)
    if error:
        return error
    if debt is not None and not (isinstance(debt, str) and DEBT_ID.fullmatch(debt)):
        return "a row's debt is debt-<id> of the store's inventory, or null"
    if debt is not None and (held is None or held.get("locked") is True):
        return "a lock, or a row not filled, is filed under no debt"
    if owed and held is not None and held.get("locked") is not True and debt is None:
        return "a filled row that is no lock names the debt it is filed under (decision D5)"
    return None


def parse_table(text: str, pair: str) -> tuple[dict, float]:
    """The held rows (each key's `held`) and the tolerance of a table of `pair` (W/P or W/X)."""
    try:
        doc = json.loads(text, object_pairs_hook=refuse_duplicates)
    except ValueError as error:
        raise Refused(f"not JSON: {error}") from None
    if not isinstance(doc, dict) or doc.get("schema") != TABLE_SCHEMA:
        raise Refused(f"the schema is not {TABLE_SCHEMA}")
    if doc.get("pair") != pair:
        raise Refused(f"the table is of the pair {doc.get('pair')}, and this one judges {pair}")
    tolerance = doc.get("tolerance")
    if isinstance(tolerance, bool) or not isinstance(tolerance, (int, float)) or not 0 <= tolerance < 1:
        raise Refused("`tolerance` is a number from 0 up to, not including, 1")
    owed = pair == PAIR_NAMES["P"]
    debt = doc.get("debt")
    if (owed or debt is not None) and not (isinstance(debt, str) and DEBT_ID.fullmatch(debt)):
        raise Refused("`debt` is debt-<id> of the store's inventory, the debt the rows `record` writes are filed "
                      "under when they are no lock; a table of W over P names one")
    rows = doc.get("rows")
    if not isinstance(rows, dict):
        raise Refused("`rows` is an object of row keys")
    for key, value in rows.items():
        parts = key.split("/")
        if len(parts) != 5 or parts[1] not in ("off", "on") or not parts[3].isdigit():
            raise Refused(f"{key} is not <transport>/<off|on>/<workload>/<size>/<figure>")
        error = entry_error(value, owed)
        if error:
            raise Refused(f"{key}: {error}")
    return {key: value["held"] for key, value in rows.items()}, float(tolerance)


def table_engine(text: str) -> str | None:
    """The engine a table says its rows were filled from, `None` when it says none; one that is no
    engine is refused."""
    try:
        doc = json.loads(text)
    except ValueError as error:
        raise Refused(f"not JSON: {error}") from None
    engine = doc.get("engine") if isinstance(doc, dict) else None
    if engine is not None and engine not in ENGINES:
        raise Refused(f"`engine` is one of {', '.join(ENGINES)}, not {engine!r}")
    return engine


def table_stdlib(text: str) -> str | None:
    """The standard library a table says arm W was built with when its rows were filled, `None` when it says
    none; one that is no standard library is refused."""
    try:
        doc = json.loads(text)
    except ValueError as error:
        raise Refused(f"not JSON: {error}") from None
    stdlib = doc.get("stdlib") if isinstance(doc, dict) else None
    if stdlib is not None and stdlib not in STDLIBS:
        raise Refused(f"`stdlib` is one of {', '.join(STDLIBS)}, not {stdlib!r}")
    return stdlib


def table_preset(text: str) -> str | None:
    """The preset a table says arm W was built as when its rows were filled, `None` when it says none; one that
    is no preset of PRESETS is refused."""
    try:
        doc = json.loads(text)
    except ValueError as error:
        raise Refused(f"not JSON: {error}") from None
    preset = doc.get("preset") if isinstance(doc, dict) else None
    if preset is not None and preset not in PRESETS:
        raise Refused(f"`preset` is one of {', '.join(PRESETS)}, not {preset!r}")
    return preset


def preset_named(record: object, what: str) -> str | None:
    """The preset a run's record names, `None` when it names none (arm W built of the crate's default features);
    one that is no preset of PRESETS is refused."""
    preset = record.get("preset") if isinstance(record, dict) else None
    if preset is not None and preset not in PRESETS:
        raise Refused(f"{what} names the preset {preset!r}, and arm W is built as one of {', '.join(PRESETS)}")
    return preset


def stdlib_named(record: object, what: str) -> str:
    """The standard library a run's record names, `std` when it names none (UNSTATED_STDLIB); one that is no
    standard library is refused."""
    stdlib = record.get("stdlib") if isinstance(record, dict) else None
    if stdlib is None:
        return UNSTATED_STDLIB
    if stdlib not in STDLIBS:
        raise Refused(f"{what} names the standard library {stdlib!r}, and arm W is built with one of "
                      f"{', '.join(STDLIBS)}")
    return stdlib


def platform_named(doc: object, what: str) -> str:
    """The platform a run's record or a table names, Linux when it names none; one that is no platform of
    PLATFORMS is refused."""
    platform = doc.get("platform") if isinstance(doc, dict) else None
    if platform is None:
        return DEFAULT_PLATFORM
    if platform not in PLATFORMS:
        raise Refused(f"{what} names the platform {platform!r}, and a run is made on one of {', '.join(PLATFORMS)}")
    return platform


def limit_said(record: object, platform: str, what: str) -> None:
    """Refuse a run whose cells were let share their CPUs more than its platform allows (FOREIGN_LIMITS): its
    rows would be read off a host busier than the rows of a table may be. A record that states no limit was
    run under its platform's, as every Linux run was before the field."""
    limit = FOREIGN_LIMITS[platform]
    said = record.get("foreign_limit", limit) if isinstance(record, dict) else limit
    if isinstance(said, bool) or not isinstance(said, (int, float)) or said > limit:
        raise Refused(f"{what} let a cell's pinned CPUs be shared up to {said!r}, and a run on {platform} is read "
                      f"at a share of at most {limit}: run it again with a plan of this tree")


#: The sequential rule of a run a measured lane judges (`--gate --measured-lane`): the repetitions of a cell are not
#: a number chosen beforehand. After each repetition, from MIN_REPS on, a cell (its transport, batching, workload
#: and size) stops once, for every figure it holds, two of Wald's tests on the pairs of arm W and the reference in
#: one repetition (`sequential_rates.PairTest`) have each reached a verdict: one whose subject is arm W being the
#: costlier of the pair, one whose subject is the reference being; a cell neither decides by
#: SEQUENTIAL_MAX_REPS has no rows. THETA1 0.8: the costlier side of a pair four times as often as the other is
#: what each test is to tell from an even one. The bootstrap interval of `readings` still gives a row's verdict;
#: the tests decide only when the sampling may stop, so no run samples on until its interval says what it hoped.
SEQUENTIAL_THETA1 = 0.8
SEQUENTIAL_MAX_REPS = 30
#: The seconds a measured lane's runner reads its pinned CPUs idle before the first cell (`host_quiet`): the host
#: is quiet when none of them was busier than the foreign-use limit a cell is held to.
QUIET_S = 10.0


def sequential_rules() -> dict:
    """The rule a plan hands the runner and a measured lane's run states in its record (`sequential`)."""
    return {"alpha": sequential_rates.ALPHA, "beta": sequential_rates.BETA, "theta1": SEQUENTIAL_THETA1,
            "min_reps": MIN_REPS, "max_reps": SEQUENTIAL_MAX_REPS, "quiet_s": QUIET_S,
            "held": {workload: list(held) for workload, held in GATED.items()}}


def sequential_stops(cells: list[dict], ref: str = "P", rules: dict | None = None) -> dict[tuple, dict]:
    """For each cell of a run (transport, batching, workload, size): the repetitions it ran (`ran`), the one its
    sequential test lets it stop at (`stop`), and whether the tests decided it (`decided`). A cell where arm W or
    `ref` is not applicable, or that holds no figure, is no pair and stops at the rule's least repetitions."""
    rules = rules or sequential_rules()
    groups: dict[tuple, dict] = {}
    for cell in cells:
        key = (cell["transport"], cell["batching"], cell["workload"], cell["size"])
        group = groups.setdefault(key, {"ran": 0, "pair": True, "W": {}, ref: {}})
        group["ran"] = max(group["ran"], int(cell["rep"]))
        if cell["arm"] in ("W", ref):
            if cell["status"] == "not-applicable":
                group["pair"] = False
            elif cell["status"] == "measured":
                group[cell["arm"]][int(cell["rep"])] = numbers(cell["figures"])
    out: dict[tuple, dict] = {}
    for key, group in groups.items():
        held = rules["held"].get(key[2], [])
        if not group["pair"] or not held:
            out[key] = {"ran": group["ran"], "stop": rules["min_reps"], "decided": True}
            continue
        tests = {metric: (sequential_rates.PairTest(rules["theta1"]), sequential_rates.PairTest(rules["theta1"]))
                 for metric in held}
        stop = None
        for rep in range(1, group["ran"] + 1):
            wz, other = group["W"].get(rep, {}), group[ref].get(rep, {})
            for metric, (costlier, cheaper) in tests.items():
                a, b = wz.get(metric, 0), other.get(metric, 0)
                if a > 0 and b > 0 and a != b:
                    wz_costlier = a > b if METRICS[metric] == "lower" else a < b
                    costlier.add(wz_costlier, not wz_costlier)
                    cheaper.add(not wz_costlier, wz_costlier)
            if rep >= rules["min_reps"] and all(t.verdict() is not None for pair in tests.values() for t in pair):
                stop = rep
                break
        out[key] = {"ran": group["ran"], "stop": stop if stop is not None else rules["max_reps"],
                    "decided": stop is not None}
    return out


def measured_lane_said(record: object, cells: list[dict], platform: str, what: str) -> set[tuple]:
    """Refuse a run a measured lane cannot stand on, and give the cells its sequential test left undecided.
    The run states that its host was read quiet before its first cell (`host_quiet`: QUIET_S seconds or more,
    no pinned CPU busier than its platform's foreign-use limit), and the sequential rule it ran by
    (`sequential`), which is this tree's; every cell ran exactly to where that rule stops it, so none was
    sampled on past its verdict, or left off before one."""
    if not isinstance(record, dict):
        raise Refused(f"{what} has no record")
    quiet = record.get("host_quiet")
    limit = FOREIGN_LIMITS[platform]
    numeric = (lambda v: isinstance(v, (int, float)) and not isinstance(v, bool))
    if not (isinstance(quiet, dict) and numeric(quiet.get("seconds")) and numeric(quiet.get("busy_share_max"))
            and numeric(quiet.get("limit"))):
        raise Refused(f"{what} does not say how quiet its host was before its first cell (host_quiet)")
    if quiet["seconds"] < QUIET_S or quiet["limit"] > limit:
        raise Refused(f"{what} read its host for {quiet['seconds']} s against a share of {quiet['limit']}, and a "
                      f"measured lane reads it for {QUIET_S} s against {limit}")
    if quiet.get("quiet") is not True or quiet["busy_share_max"] > quiet["limit"]:
        raise Refused(f"{what} was run on a host that was not quiet: a pinned CPU was busy "
                      f"{quiet['busy_share_max'] * 100:.2f}% before the first cell, over {quiet['limit'] * 100:.2f}%")
    rules = sequential_rules()
    if record.get("sequential") != rules:
        raise Refused(f"{what} was not run by this tree's sequential rule ({json.dumps(rules, sort_keys=True)})")
    undecided: set[tuple] = set()
    for key, stops in sorted(sequential_stops(cells, "P", rules).items()):
        if stops["ran"] != stops["stop"]:
            raise Refused(f"{what} ran {row_key(key[0], key[1], key[2], key[3], '*')} to repetition {stops['ran']}, "
                          f"and its sequential test stops it at {stops['stop']}")
        if not stops["decided"]:
            undecided.add(key)
    return undecided


def measured_lane_cells(record: object, cells: list[dict], platform: str,
                        what: str) -> tuple[list[dict], list[tuple]]:
    """The cells a verdict on a measured lane's run stands on, and the cells (transport, batching, workload, size)
    it leaves out: the run held to its lane (`measured_lane_said`, Refused), and a cell the sequential test left
    undecided left out, since it has no ratio to stand on. One whose arm W lost a repetition, or whose reference
    lost every one, is kept, since those rows say so with no ratio."""
    kept = list(cells)
    left_out = []
    for key in sorted(measured_lane_said(record, cells, platform, what)):
        of_key = [c for c in kept if (c["transport"], c["batching"], c["workload"], c["size"]) == key]
        if any(c["arm"] == "W" and c["status"] == "lost" and not c.get("disturbed") for c in of_key) \
                or not any(c["arm"] == "P" and c["status"] == "measured" for c in of_key):
            continue
        left_out.append(key)
        kept = [c for c in kept if c not in of_key]
    return kept, left_out


def cpu_ticks(text: str, cpus: list[int]) -> dict[int, tuple[int, int, int]]:
    """Each of `cpus`' clock ticks from the text of /proc/stat: those it ran tasks (user, nice, system, and the time
    a hypervisor took, as a cell's foreign use is counted, nodrop.busy_seconds), those it spent in interrupts and
    soft interrupts, and all of them. A CPU the text has no line of is refused (Refused)."""
    found: dict[int, tuple[int, int, int]] = {}
    for line in text.splitlines():
        fields = line.split()
        if len(fields) < 9 or not fields[0].startswith("cpu") or not fields[0][3:].isdigit():
            continue
        cpu = int(fields[0][3:])
        if cpu in cpus:
            user, nice, system, idle, iowait, irq, softirq, steal = (int(x) for x in fields[1:9])
            found[cpu] = (user + nice + system + steal, irq + softirq,
                          user + nice + system + idle + iowait + irq + softirq + steal)
    missing = sorted(set(cpus) - set(found))
    if missing:
        raise Refused(f"/proc/stat has no line of CPU {', '.join(map(str, missing))}")
    return found


def host_quiet(first: dict[int, tuple[int, int, int]], second: dict[int, tuple[int, int, int]], seconds: float,
               cpus: list[int], limit: float) -> dict:
    """The record of the pinned CPUs read idle between two readings of their ticks (`cpu_ticks`), nothing of the run
    on them: the most any was busy and the most its interrupts took, each over the ticks it had, and whether the host
    is quiet, no CPU busier than `limit`. A CPU that had no tick between the two is read as busy throughout."""
    most = irq = 0.0
    for cpu in cpus:
        whole = second[cpu][2] - first[cpu][2]
        most = max(most, (second[cpu][0] - first[cpu][0]) / whole if whole > 0 else 1.0)
        irq = max(irq, (second[cpu][1] - first[cpu][1]) / whole if whole > 0 else 1.0)
    return {"seconds": seconds, "cpus": ",".join(map(str, cpus)), "busy_share_max": most, "irq_share_max": irq,
            "limit": limit, "quiet": most <= limit}


def read_host_quiet(cpus: list[int], seconds: float = QUIET_S, limit: float = FOREIGN_LIMIT) -> dict:
    """`host_quiet` of `cpus` over `seconds` on this host: /proc/stat read before and after."""
    stat = pathlib.Path("/proc/stat")
    first = cpu_ticks(stat.read_text(encoding="ascii"), cpus)
    time.sleep(seconds)
    return host_quiet(first, cpu_ticks(stat.read_text(encoding="ascii"), cpus), seconds, cpus, limit)


def spec_cell(spec: tuple) -> tuple:
    """The cell (transport, batching, workload, size) of a planned run of `cmd_run` (rep, transport, batching word,
    size, workload, arm), as `sequential_stops` keys it."""
    return spec[1], spec[2] == "on", spec[4], spec[3]


def run_sequential(plan: list[tuple], run_one: Callable[[tuple, bool], dict], rules: dict) -> list[dict]:
    """The cells of a measured lane's run over `plan` (`cmd_run`'s, of rules' most repetitions): repetition by
    repetition, each cell until its sequential test lets it stop (`sequential_stops`), so the run carries the
    repetitions `--gate --measured-lane` holds it to. A cell the host disturbed is run again within its
    repetition, before the cells are read for a verdict."""
    cells: list[dict] = []
    open_cells = {spec_cell(spec) for spec in plan}
    for rep in range(1, rules["max_reps"] + 1):
        turn = [spec for spec in plan if spec[0] == rep and spec_cell(spec) in open_cells]
        if not turn:
            break
        first = len(cells)
        cells.extend(run_one(spec, False) for spec in turn)
        for index in second_pass(cells[first:]):
            cells[first + index] = run_one(turn[index], True)
        if rep >= rules["min_reps"]:
            stops = sequential_stops(cells, "P", rules)
            stopped = {cell for cell in open_cells if stops[cell]["decided"]}
            open_cells -= stopped
            print(f"perf-matrix: repetition {rep}: {len(stopped)} cell(s) stopped, {len(open_cells)} left", flush=True)
    return cells


def resolution_said(record: object, cells: object, platform: str, what: str) -> None:
    """Refuse a run on Windows that does not state the timer resolution and the power plan its host ran at
    (`timer_resolution_us`, `power_plan`, read by the runner as the run starts), or in which the cells of one row
    read more than one resolution (each cell's `timer_resolution_us`, read while its two programs ran): a wait a
    timeout ends lasts to a tick of the host's timer, so a row whose arms ran at two resolutions compares two
    hosts (docs/size/win-budget/win-io-structure.md section 6.1). A run on Linux states neither."""
    if platform == DEFAULT_PLATFORM:
        return
    said = record.get("timer_resolution_us") if isinstance(record, dict) else None
    if isinstance(said, bool) or not isinstance(said, (int, float)) or said <= 0:
        raise Refused(f"{what} does not state the timer resolution its host ran at (`timer_resolution_us`): run it "
                      "again with the runner of this tree")
    power_plan = record.get("power_plan") if isinstance(record, dict) else None
    if not isinstance(power_plan, str) or not power_plan.strip():
        raise Refused(f"{what} does not state the power plan its host ran under (`power_plan`): run it again with "
                      "the runner of this tree")
    seen: dict[tuple, set] = {}
    for cell in cells if isinstance(cells, list) else []:
        if not isinstance(cell, dict) or cell.get("status") != "measured":
            continue
        value = cell.get("timer_resolution_us")
        if value is None:
            continue
        row = (str(cell.get("transport")), bool(cell.get("batching")), str(cell.get("workload")), cell.get("size"))
        seen.setdefault(row, set()).add(value)
    split = [f"{t}/{'on' if b else 'off'}/{w}/{s}" for (t, b, w, s), values in seen.items() if len(values) > 1]
    if split:
        raise Refused(f"{what}: the cells of {', '.join(sorted(split))} read more than one timer resolution, so "
                      "their arms waited on two hosts' timers: run the run again")


def table_platform(text: str) -> str:
    """The platform a table's rows were filled on."""
    try:
        doc = json.loads(text)
    except ValueError as error:
        raise Refused(f"not JSON: {error}") from None
    return platform_named(doc, "the table")


def load_table(path: pathlib.Path, pair: str) -> tuple[dict, float, str | None, str, str | None, str | None]:
    """The rows, the tolerance, the engine, the platform, the standard library and the preset of the table at
    `path`."""
    try:
        text = path.read_text(encoding="utf-8")
    except OSError as error:
        raise Refused(f"{path} cannot be read: {error}") from None
    try:
        rows, tolerance = parse_table(text, pair)
        return (rows, tolerance, table_engine(text), table_platform(text), table_stdlib(text),
                table_preset(text))
    except Refused as why:
        raise Refused(f"{path}: {why}") from None


def inside(path: pathlib.Path, roots: list[pathlib.Path]) -> bool:
    resolved = path.resolve()
    return any(resolved == root or root in resolved.parents for root in roots)


def repository_roots() -> list[pathlib.Path]:
    """This checkout, and the main checkout of its repository when this is a worktree of it: a table of
    the deployment's figures may sit in neither."""
    roots = [ROOT.resolve()]
    common = first_line(["git", "-C", str(ROOT), "rev-parse", "--path-format=absolute", "--git-common-dir"])
    if common != "unknown":
        roots.append(pathlib.Path(common).resolve().parent)
    return roots


def table_document(pair: str, rows: dict, tolerance: float, engine: str, platform: str, stdlib: str,
                   preset: str | None) -> str:
    """A whole table of W over X from its held rows: it lives outside the repository, so no row names a debt."""
    return json.dumps({"schema": TABLE_SCHEMA, "pair": pair, "engine": engine, "platform": platform,
                       "stdlib": stdlib, "preset": preset, "tolerance": tolerance,
                       "rows": {key: {"held": held, "debt": None} for key, held in rows.items()}}, indent=1)


def print_pair(pair: str, table: str, tolerance: float | None, judged: list[Judged],
               selected: set[str] | None = None) -> str:
    """The pair's rows that did not simply pass, the rows to write, the debts, and the pair's outcome. A run
    that measured a selection of cells (`selected`, their cell keys) has the rows of the cells it left out
    counted in one line rather than listed; they stay not measured."""
    outcome = outcome_of(judged)
    counts = {o: sum(j.outcome == o for j in judged) for o in ("PASS", "FAIL", "NOT-MEASURED")}
    print(f"perf-gate {pair}: {len(judged)} row(s), {counts['PASS']} pass, {counts['FAIL']} fail, "
          f"{counts['NOT-MEASURED']} not measured (table {table}, tolerance {tolerance})", flush=True)
    left = set() if selected is None else {
        j.key for j in judged
        if j.outcome == "NOT-MEASURED" and j.reading is None and "/".join(j.key.split("/")[:4]) not in selected}
    for j in judged:
        if (j.outcome != "PASS" or j.edit is not None) and j.key not in left:
            print(f"  {j.outcome} {j.key}: {j.sentence}", flush=True)
    if left:
        cells = {"/".join(key.split("/")[:4]) for key in left}
        print(f"  NOT-MEASURED {len(left)} row(s) of {len(cells)} cell(s) outside the run's selection", flush=True)
    edits = {j.key: j.edit for j in judged if j.edit is not None}
    if edits:
        print(f"perf-gate {pair}: rows this run sets (`perf_matrix.py record` writes them from its log):",
              flush=True)
        for key, value in edits.items():
            print(f"  {json.dumps(key)}: {json.dumps(value)},", flush=True)
    owed = debts(judged)
    if owed:
        print(f"perf-gate {pair}: {len(owed)} cell(s) not WIN, the debts, largest ratio first:", flush=True)
        for j in owed:
            print(f"  {j.key}: {j.reading.shown()}", flush=True)
    print(f"perf-gate {pair}: {outcome}", flush=True)
    return outcome


#: The schema of the line a gate prints of its run's readings of W over P (`reading_document`), which `record`
#: writes into the table the run was judged against.
READING_SCHEMA = "wz-pico-perf-reading/1"
#: What starts that line in a gate's output, and so in the log of the run that printed it.
READING_PREFIX = "perf-gate reading: "
#: The states a reading of a row is in (`Reading.state`).
READING_STATES = ("ratio", "wz-lost", "reference-lost", "too-few")


def reading_document(found: dict[str, Reading], platform: str, engine: str, stdlib: str, preset: str | None,
                     record: object) -> dict:
    """What a run read of W over P, as `record` writes it into a table: each row's reading, what arm W was built
    on, with and as, the platform, and the commit, host and start of the run (`host_record`)."""
    said = record if isinstance(record, dict) else {}
    return {"schema": READING_SCHEMA, "pair": PAIR_NAMES["P"], "platform": platform, "engine": engine,
            "stdlib": stdlib, "preset": preset,
            "run": {name: said.get(name) for name in ("tree", "tree_dirty", "host", "started")},
            "readings": {key: {"state": r.state, "why": r.why, "point": r.point, "lo": r.lo, "hi": r.hi,
                               "verdict": r.verdict}
                         for key, r in sorted(found.items(), key=lambda item: key_order(item[0]))}}


def reading_line(doc: dict) -> str:
    """`doc` as the one line of a gate's output `record` reads back (`reading_of_log`)."""
    return READING_PREFIX + json.dumps(doc, sort_keys=True, separators=(",", ":"))


def reading_of_log(lines: list[str]) -> dict:
    """The reading a gate printed in `lines` (a run's log): exactly one line of it, or the log is refused."""
    said = [line[len(READING_PREFIX):] for line in lines if line.startswith(READING_PREFIX)]
    if len(said) != 1:
        raise Refused(f"the log holds {len(said)} reading line(s) of a gate, and a table is written from one run's")
    try:
        doc = json.loads(said[0])
    except ValueError as error:
        raise Refused(f"the reading line is not JSON: {error}") from None
    if not isinstance(doc, dict) or doc.get("schema") != READING_SCHEMA or doc.get("pair") != PAIR_NAMES["P"]:
        raise Refused(f"the reading line is not a reading of {PAIR_NAMES['P']} of schema {READING_SCHEMA}")
    return doc


def readings_of(doc: dict) -> dict[str, Reading]:
    """The readings of a reading document, each held to what the gate writes: a known state, finite numbers, and
    for a ratio the verdict its interval gives, so no reading claims a WIN its interval does not hold."""
    said = doc.get("readings")
    if not isinstance(said, dict):
        raise Refused("the reading names no readings")
    out: dict[str, Reading] = {}
    for key, value in said.items():
        if not isinstance(value, dict) or value.get("state") not in READING_STATES:
            raise Refused(f"{key}: a reading is in one of the states {', '.join(READING_STATES)}")
        numbers_said = [value.get(name) for name in ("point", "lo", "hi")]
        if not all(isinstance(v, (int, float)) and not isinstance(v, bool) and math.isfinite(v)
                   for v in numbers_said) or not isinstance(value.get("why"), str) \
                or not isinstance(value.get("verdict"), str):
            raise Refused(f"{key}: a reading has a reason, a verdict and three finite numbers")
        point, lo, hi = (float(v) for v in numbers_said)
        reading = Reading(value["state"], value["why"], point, lo, hi, value["verdict"])
        if reading.state == "ratio" and (lo > hi or reading.verdict != verdict_of(lo, hi)):
            raise Refused(f"{key}: the reading says {reading.verdict} of the interval [{lo}, {hi}], which reads "
                          f"{verdict_of(lo, hi)}")
        out[key] = reading
    return out


def tightens(old: dict | None, new: dict) -> bool:
    """Whether writing row `new` over `old` holds the cell at least as tight: a row not filled takes any, a lock
    is replaced by nothing, a ratchet by a lock or a lower ratchet, and a cell the reference lost by the ratio a
    run of it reads now (D10 rules 2 to 4)."""
    if old is None:
        return True
    if "locked" in old:
        return False
    if "locked" in new:
        return True
    if "ratio_at_most" in new:
        return "reference_lost" in old or new["ratio_at_most"] < old["ratio_at_most"]
    return False


def recorded_table(text: str, doc: dict) -> tuple[str, list[str], int]:
    """The table `text` with the rows the reading `doc` sets written (`judge`'s edits: a row not filled filled,
    a WIN locked, a ratchet read under tightened, a cell the reference lost and now measures given its ratio),
    the keys written, and how many of the table's rows the run failed, which are left as they were. A row written
    that is no lock keeps the debt it was filed under, or is filed under the table's `debt`. A reading of
    another platform, engine, standard library or build than the table's, of a tree with changes or one that names
    no commit, or one that would loosen a row, is refused; a cell the table has no row for is not written, since
    the rows are the default matrix's. The table says which run wrote how many rows (`filled`)."""
    rows, tolerance = parse_table(text, PAIR_NAMES["P"])
    held = {"platform": table_platform(text), "engine": table_engine(text), "stdlib": table_stdlib(text),
            "preset": table_preset(text)}
    for what, value in held.items():
        if doc.get(what) != value:
            raise Refused(f"the reading is of the {what} {doc.get(what)}, and the table's rows are of {value}")
    run = doc.get("run") if isinstance(doc.get("run"), dict) else {}
    if run.get("tree_dirty") is not False:
        raise Refused("the reading is of a tree with changes, or of one that did not say: a row is written from the "
                      "reading of a commit")
    tree = run.get("tree")
    if not isinstance(tree, str) or not re.fullmatch(r"[0-9a-f]{40}", tree):
        raise Refused(f"the reading names no commit (tree {tree!r})")
    judged = judge(readings_of(doc), rows, tolerance)
    edits = {j.key: j.edit for j in judged if j.edit is not None and j.key in rows}
    for key, row in edits.items():
        if not tightens(rows[key], row):
            raise Refused(f"{key}: writing {json.dumps(row)} over {json.dumps(rows[key])} loosens the row")
    failed = sum(j.outcome == "FAIL" and j.key in rows and j.key not in edits for j in judged)
    if not edits:
        return text, [], failed
    table = json.loads(text)
    for key, held in edits.items():
        filed = table["rows"][key]["debt"] or table.get("debt")
        table["rows"][key] = {"held": held, "debt": None if held.get("locked") is True else filed}
    table.setdefault("filled", []).append({"tree": tree, "started": run.get("started"), "host": run.get("host"),
                                           "rows": len(edits)})
    return json.dumps(table, indent=2, ensure_ascii=False) + "\n", sorted(edits, key=key_order), failed


def cmd_record(log: pathlib.Path, table: pathlib.Path | None) -> int:
    """Write into `table` (by default the committed table of the reading's platform) the rows the reading line of
    the run whose gate's output `log` holds sets (`recorded_table`). Exit 0 when every row of the table the run
    read was held or written, 1 when the run failed a row, which is left as it was, 2 when the log or the table was
    refused."""
    try:
        doc = reading_of_log(log.read_text(encoding="utf-8", errors="replace").splitlines())
        platform = doc.get("platform")
        if table is None and platform not in PLATFORMS:
            raise Refused(f"the reading is of the platform {platform}, which has no table")
        path = table if table is not None else PLATFORMS[platform]
        text, written, failed = recorded_table(path.read_text(encoding="utf-8"), doc)
        if written:
            path.write_text(text, encoding="utf-8")
    except (OSError, ValueError, Refused) as why:
        print(f"perf-record: refused: {why}", file=sys.stderr, flush=True)
        return 2
    rows = json.loads(text)["rows"]
    print(f"perf-record: {len(written)} row(s) written into {path} from the run of {doc['run'].get('tree')} "
          f"started {doc['run'].get('started')}", flush=True)
    for key in written:
        print(f"  {key}: {json.dumps(rows[key])}", flush=True)
    if failed:
        print(f"perf-record: the run failed {failed} row(s), left as they were; its gate's lines say why", flush=True)
    return 1 if failed else 0


def gate_pair(ref: str, cells: list[dict], table: pathlib.Path | None, roots: list[pathlib.Path],
              engine: str, platform: str, stdlib: str, preset: str | None, selected: set[str] | None = None,
              record: object = None) -> str:
    """Judge the pair of W and `ref`, arm W measured on `engine` with `stdlib` and built as `preset` in a run on
    `platform`. A table of W over X inside the repository is refused; one that is not named, or does not exist
    yet, fails with the whole table to write printed. A table whose rows were filled from another engine, another
    standard library, another build or on another platform is refused, and so is a table of W over P that does not
    say its engine, its standard library or its build."""
    pair = PAIR_NAMES[ref]
    found = readings(cells, ref)
    if ref == "X":
        if table is not None and inside(table, roots):
            raise Refused(f"{table} is inside the repository; the table of W/X holds the external library's "
                          f"figures and lives outside it")
        if table is None or not table.exists():
            where = (f"name a file outside the repository in {EXTERNAL_TABLE}" if table is None
                     else f"{table} does not exist")
            rows = {key: fill_row(found[key]) for key in sorted(found, key=key_order)}
            print(f"perf-gate {pair}: arm X was measured and no table judges it ({where}); the table this run "
                  f"writes, to be kept outside the repository:", flush=True)
            print(table_document(pair, rows, DEFAULT_TOLERANCE, engine, platform, stdlib, preset), flush=True)
            print(f"perf-gate {pair}: FAIL", flush=True)
            return "FAIL"
    if table is None:
        raise Refused(f"no table of {pair} was named")
    rows, tolerance, filled_from, filled_on, filled_with, filled_as = load_table(table, pair)
    if filled_on != platform:
        raise Refused(f"{table} holds rows of runs on {filled_on}, and this run was made on {platform}: judge "
                      f"it against the table of its own platform ({PLATFORMS[platform].relative_to(ROOT)})")
    if filled_from is None and ref == "P":
        raise Refused(f"{table} does not say which engine its rows were filled from (`engine`)")
    if filled_from is not None and filled_from != engine:
        raise Refused(f"{table} holds rows filled from the {filled_from} engine, and this run measured the "
                      f"{engine} engine: judge it against a table of its own engine, or run that engine "
                      f"(PICO_CMP_ENGINE={filled_from})")
    if filled_with is None and ref == "P":
        raise Refused(f"{table} does not say which standard library arm W was built with when its rows were "
                      "filled (`stdlib`)")
    if filled_with is not None and filled_with != stdlib:
        raise Refused(f"{table} holds rows filled from arm W built {filled_with}, and this run measured it built "
                      f"{stdlib}: judge it against a table of its own form, or run that form "
                      f"(PICO_CMP_STDLIB={filled_with})")
    if filled_as is None and ref == "P":
        raise Refused(f"{table} does not say which build arm W was when its rows were filled (`preset`)")
    if filled_as is not None and filled_as != preset:
        raise Refused(f"{table} holds rows filled from arm W built as {build_said(filled_as)}, and this run "
                      f"measured it built as {build_said(preset)}: judge it against a table of its own build, or "
                      f"build arm W as the table's (perf_matrix.py wz-arm)")
    print(f"perf-gate {pair}: arm W on the {engine} engine, {stdlib}, {build_said(preset)}", flush=True)
    # The rows of the table are written from this line alone (`record`), which the run's log keeps wherever the
    # run was made.
    if ref == "P":
        print(reading_line(reading_document(found, platform, engine, stdlib, preset, record)), flush=True)
    return print_pair(pair, str(table), tolerance, judge(found, rows, tolerance), selected)


def base_report(cells: list[dict], record: object) -> list[str]:
    """What a run that carries the package before (BASE_ARM) says of the step from it to arm W: every row the two
    have, read by the rule a judged pair is read by (`readings`: W's cost over B's, its bootstrap interval, and
    WIN, TIE or LOSS), a line a row under a line that counts them. It is a report: no table holds a row of it and
    the gate's outcome is the judged pairs' alone, since what a step may cost is the step's to say
    (docs/size/win-budget/win-io-structure.md section 6.3). A run without arm B says nothing."""
    if not any(cell.get("arm") == BASE_ARM for cell in cells):
        return []
    found = readings(cells, BASE_ARM, "the package before")
    before = record.get("base_package") if isinstance(record, dict) else None
    commit = str(before.get("commit") or "") if isinstance(before, dict) else ""
    counts = {verdict: sum(r.state == "ratio" and r.verdict == verdict for r in found.values())
              for verdict in ("WIN", "TIE", "LOSS")}
    bare = sum(r.state != "ratio" for r in found.values())
    out = [f"perf-gate {BASE_PAIR}: {len(found)} row(s) of arm W over the package before "
           f"({commit[:12] or 'the record names no commit of it'}): {counts['WIN']} win, {counts['TIE']} tie, "
           f"{counts['LOSS']} loss, {bare} without a ratio; a report, which no table judges"]
    for key in sorted(found, key=key_order):
        reading = found[key]
        out.append(f"  {BASE_PAIR} {key}: {reading.shown() if reading.state == 'ratio' else reading.why}")
    return out


def selection_said(record: object) -> set[str] | None:
    """The cell keys a run measured when it was asked for a selection (`run --cells`, `run --only-debts`: its
    record's `selection`), or None for a run of the product of its axes. A selection that is not a list of cell
    keys is refused (Refused)."""
    selection = record.get("selection") if isinstance(record, dict) else None
    if selection is None:
        return None
    keys = selection.get("cells") if isinstance(selection, dict) else None
    if not isinstance(keys, list) or not all(isinstance(key, str) and key.count("/") == 3 for key in keys):
        raise Refused("the record's selection lists no cell keys")
    return set(keys)


def cmd_gate(args: argparse.Namespace) -> int:
    try:
        doc = json.loads(pathlib.Path(args.result).read_text(encoding="utf-8"))
        if doc.get("schema") != SCHEMA:
            raise Refused(f"{args.result} is not a result of schema {SCHEMA}")
        if traced_record(doc.get("record") or {}):
            raise Refused(f"{args.result} is a run whose probes ran under a tracer (--trace-text, --fault-trace or "
                          "--heap-shim): its figures are the tracer's, not the libraries'")
        cells = doc["cells"]
        engine = doc.get("record", {}).get("engine")
        if engine not in ENGINES:
            raise Refused(f"{args.result} does not say which engine arm W was built on")
        platform = platform_named(doc.get("record"), f"the record of {args.result}")
        limit_said(doc.get("record"), platform, args.result)
        resolution_said(doc.get("record"), cells, platform, args.result)
        if args.measured_lane:
            cells, undecided = measured_lane_cells(doc.get("record"), cells, platform, args.result)
            for key in undecided:
                print(f"perf-gate: the sequential test reached no verdict on "
                      f"{row_key(key[0], key[1], key[2], key[3], '*')} in {SEQUENTIAL_MAX_REPS} repetitions; "
                      "its rows are not measured", flush=True)
        stdlib = stdlib_named(doc.get("record"), f"the record of {args.result}")
        preset = preset_named(doc.get("record"), f"the record of {args.result}")
        external = doc.get("record", {}).get("external") or {
            "status": "not-measured", "why": "the run's record says nothing of arm X"}
        # A transport the run left out says why in its record (a group the host's network does not carry);
        # its rows are then not measured, and the reason is printed beside them.
        for transport, why in sorted((doc.get("record", {}).get("not_measured") or {}).items()):
            print(f"perf-gate: the run did not measure {transport}: {why}", flush=True)
        selected = selection_said(doc.get("record"))
        if selected is not None:
            print(f"perf-gate: the run measured {len(selected)} cell(s) it was asked for "
                  f"({doc['record']['selection'].get('by', 'unsaid')}); the rows of the others are not measured",
                  flush=True)
        print(f"perf-gate: the run's layout: {cpu_layout.describe(run_layout(doc.get('record')))}", flush=True)
        table = pathlib.Path(args.table) if args.table else PLATFORMS[platform]
        outcomes = [gate_pair("P", cells, table, [], engine, platform, stdlib, preset, selected,
                              doc.get("record"))]
        if external.get("status") == "built":
            named = args.external_table or os.environ.get(EXTERNAL_TABLE, "")
            outcomes.append(gate_pair("X", cells, pathlib.Path(named) if named else None, repository_roots(),
                                      engine, platform, stdlib, preset, selected))
        elif args.without_external:
            print(f"perf-gate W/X: not asked (--without-external); arm X NOT-MEASURED, {external.get('why')}",
                  flush=True)
        else:
            print(f"perf-gate W/X: NOT-MEASURED, {external.get('why')}", flush=True)
            outcomes.append("NOT-MEASURED")
        for line in base_report(cells, doc.get("record")):
            print(line, flush=True)
    except (OSError, ValueError, KeyError, TypeError, AttributeError, Refused) as why:
        print(f"perf-gate: refused: {why}", file=sys.stderr, flush=True)
        return 2
    return exit_status(outcomes)


def check_table(path: pathlib.Path) -> int:
    """A committed table's shape, and its rows exactly the population of the default matrix of W over P. A table
    is the one its platform's runs are judged by (PLATFORMS), so the table of one platform cannot stand where the
    other's is read."""
    try:
        rows, tolerance, engine, platform, stdlib, preset = load_table(path, PAIR_NAMES["P"])
    except Refused as why:
        print(f"perf-gate table: refused: {why}", file=sys.stderr)
        return 2
    if path.resolve() != PLATFORMS[platform].resolve():
        print(f"  perf-gate table FAIL: {path} holds rows of runs on {platform}, whose table is "
              f"{PLATFORMS[platform].relative_to(ROOT)}", file=sys.stderr)
        return 1
    if engine is None:
        print(f"  perf-gate table FAIL: {path} does not say which engine its rows were filled from (`engine`)",
              file=sys.stderr)
        return 1
    if stdlib is None:
        print(f"  perf-gate table FAIL: {path} does not say which standard library arm W was built with when its "
              "rows were filled (`stdlib`)", file=sys.stderr)
        return 1
    if preset is None:
        print(f"  perf-gate table FAIL: {path} does not say which build arm W was when its rows were filled "
              "(`preset`)", file=sys.stderr)
        return 1
    # Arm P has no udp cell, so whether arm W's build listens on udp/ does not move the pair's rows.
    wanted = set(population("P", NOT_APPLICABLE))
    missing = sorted(wanted - set(rows), key=key_order)
    extra = sorted(set(rows) - wanted, key=key_order)
    for key in missing:
        print(f"  perf-gate table FAIL: no row for {key}, a cell of the default matrix", file=sys.stderr)
    for key in extra:
        print(f"  perf-gate table FAIL: the row {key} is no cell of the default matrix", file=sys.stderr)
    if missing or extra:
        return 1
    filled = sum(value is not None for value in rows.values())
    print(f"  perf-gate table: {len(rows)} row(s), the population of the default matrix; {filled} filled, "
          f"{len(rows) - filled} not yet (tolerance {tolerance}), filled from the {engine} engine, {stdlib}, "
          f"{build_said(preset)}, on {platform}")
    return 0


# -- a run on Windows ----------------------------------------------------------------------------------------

#: What `windows-plan` writes and scripts/host-bench/windows/perf_matrix.ps1 reads.
WINDOWS_PLAN_SCHEMA = "wz-pico-perf-windows-plan/9"
#: The platform of a run on Windows, by the width of the package it measures (pico_windows_package.ARCHES, the
#: width the manifest's `target` names). A 32-bit program runs under the 64-bit system's 32-bit layer, which every
#: kernel entry crosses as well, so each width's rows are filled and judged by its own runs.
WINDOWS_PLATFORMS = {"x64": "windows-x64", "x86": "windows-x86"}
#: Why a transport is not run on Windows at all. The program transport's stream in perf_probe.c is an AF_UNIX
#: socket in Linux's abstract namespace, read with poll and woken through pipe2, none of which Windows has.
WINDOWS_NOT_RUN = {
    "program": "the program transport of perf_probe.c is an AF_UNIX stream in Linux's abstract namespace, "
               "read with poll and woken through pipe2, and is not built on Windows",
}


def windows_plan(manifest: dict, statement: dict, table: dict, decl: dict,
                 preset_of: Callable[[str, str], set[str]], preset_digest: str) -> dict:
    """What a run on Windows measures, from a package's manifest and build statement: arm W is the package's
    library, built for the target its manifest names, whose width is the run's platform (WINDOWS_PLATFORMS) and the
    platform CMake builds arm P for (`pico_windows_package.CMAKE_PLATFORMS`, the compiler's environment
    `vcvars`), with the features its manifest lists on the engine its statement states and with
    the standard library its manifest states (`pico_windows_package.stdlib_of`: every package is the library
    without `std`), and arm P zenoh-pico built as the same build, every switch
    the declaration answers set from those features (`wz_config.pico_reference`), as `reference` derives the
    Linux arm from the bench's build. The plan states the build the package is (`wz_preset`) as its manifest
    states it (`pico_windows_package.manifest_preset`, the package `--build OUT --preset zenoh-pico` makes): a
    package of zenoh-pico's preset is planned as that preset, and one of a registered profile as none, with what it
    has beyond the preset and what it lacks of it, so the gate refuses to judge it against the preset's table. A
    package whose manifest names the preset is held to it: its features are exactly the ones `preset_of(engine,
    stdlib)` names (`wz_config.preset_features`, the one declaration the Linux arms are built from) and its
    statement's digest is `preset_digest`, the preset's own, so its limits and policies are the preset's too.
    `table` is the feature table of wz-capi-pico, `decl` the declaration. A package of no Windows width, one that
    names a feature the crate lacks, one whose statement's engine is not the one its features run, one whose
    manifest states no standard library, or one its features do not build, one whose manifest states neither a
    profile nor a preset, and one that names a preset it is not the build of, are refused."""
    import pico_windows_package as pwp
    import wz_config

    try:
        arch = pwp.arch_of_target(str(manifest.get("target")))
    except pwp.Refusal as why:
        raise Refused(f"the package's manifest: {why}") from None
    features = manifest.get("features")
    if not isinstance(features, list) or not features or not all(isinstance(f, str) for f in features):
        raise Refused("the package's manifest lists no features of the build")
    try:
        enabled = wz_config.enabled_features(table, features)
    except KeyError as error:
        raise Refused(f"the package names a feature this tree's wz-capi-pico does not have: {error}") from None
    engine = statement.get("engine")
    if engine not in ENGINES:
        raise Refused(f"the package's build statement names no engine of the pico ABI ({engine!r})")
    runs_on = wz_config.statement_engine("pico")
    if runs_on != engine:
        raise Refused(f"the package's statement says the {engine} engine, and its features run the {runs_on} one")
    try:
        stdlib = pwp.stdlib_of(manifest)
    except pwp.Refusal as why:
        raise Refused(f"the package's manifest: {why}") from None
    try:
        wz_config.engine_stdlib(engine, stdlib)
    except wz_config.PresetError as why:
        raise Refused(f"the package's manifest says it is built {stdlib}: {why}") from None
    try:
        named = pwp.manifest_preset(manifest)
    except pwp.Refusal as why:
        raise Refused(f"the package's manifest: {why}") from None
    preset = preset_of(engine, stdlib)
    beyond, short = sorted(enabled - preset), sorted(preset - enabled)
    if named is not None:
        if named not in PRESETS:
            raise Refused(f"the package is {named}'s preset, and arm W is compared as {', '.join(PRESETS)}'s")
        if beyond or short:
            raise Refused(f"the package's manifest says it is {named}'s preset, and its features are not the "
                          f"preset's (beyond it: {', '.join(beyond) or 'none'}; short of it: "
                          f"{', '.join(short) or 'none'})")
        if statement.get("digest") != preset_digest:
            raise Refused(f"the package's manifest says it is {named}'s preset, and its build statement "
                          f"({statement.get('digest')}) is not the preset's ({preset_digest}): a limit or a "
                          f"policy differs")
    return {"platform": WINDOWS_PLATFORMS[arch], "wz_arch": arch,
            "reference_cmake_platform": pwp.CMAKE_PLATFORMS[arch], "vcvars": pwp.ARCHES[arch][1],
            "wz_features": sorted(features), "wz_engine": engine, "wz_stdlib": stdlib,
            "wz_preset": named,
            "wz_beyond_preset": beyond, "wz_short_of_preset": short,
            "reference_switches": wz_config.pico_reference(decl, enabled, pwp.ARCHES[arch][0])}


def windows_udp_plan(manifest: dict, statement: dict, udp_manifest: dict, udp_statement: dict, table: dict,
                     whose: str = "arm W") -> dict:
    """What arm W's udp cells run on Windows: the package of `udp_manifest` and `udp_statement`, which is arm W's
    build (`manifest`, `statement`) with the udp/ listener (UDP_LISTENER_FEATURE) and nothing else, as `wz-arm
    --arm Wudp --features udp-listen` builds it on Linux: the same target, standard library and build (the preset
    or the profile its manifest states), the same engine, limits and policies (its statement's engine and
    digest), and as cargo resolves them the features of arm W's build and the listener. Arm W's own package is
    its udp build when its build has the listener. Returns the udp build's features (`wz_udp_features`) and the
    cells the runner records as not applicable (`not_applicable`, by `arm/transport`); any other package is
    refused (Refused). The package before is held to its own udp build by the same rule, `whose` naming it in
    a refusal."""
    import wz_config

    for key in ("target", "stdlib", "preset", "profile"):
        if udp_manifest.get(key) != manifest.get(key):
            raise Refused(f"the udp package's {key} is {udp_manifest.get(key)!r} and {whose}'s "
                          f"{manifest.get(key)!r}: {whose}'s udp cells run on {whose}'s build with the udp/ listener")
    for key in ("engine", "digest"):
        if udp_statement.get(key) != statement.get(key):
            raise Refused(f"the udp package's build statement states {key} {udp_statement.get(key)!r} and {whose}'s "
                          f"{statement.get(key)!r}: {whose}'s udp build has {whose}'s engine, limits and policies")
    named = manifest.get("features") or []
    udp_named = udp_manifest.get("features")
    if not isinstance(udp_named, list) or not all(isinstance(f, str) for f in udp_named):
        raise Refused("the udp package's manifest lists no features of the build")
    try:
        wanted = wz_config.enabled_features(table, [*named, UDP_LISTENER_FEATURE])
        udp_enabled = wz_config.enabled_features(table, udp_named)
    except KeyError as error:
        raise Refused(f"the udp package names a feature this tree's wz-capi-pico does not have: {error}") from None
    if udp_enabled != wanted:
        raise Refused(f"the udp package is not {whose}'s build with the udp/ listener alone (beyond it: "
                      f"{', '.join(sorted(udp_enabled - wanted)) or 'none'}; short of it: "
                      f"{', '.join(sorted(wanted - udp_enabled)) or 'none'})")
    return {"wz_udp_features": sorted(udp_named),
            # The runner reads which cells to record as not applicable from here (Get-NotApplicable).
            "not_applicable": {f"{arm}/{transport}": why
                               for (arm, transport), why in not_applicable(udp_enabled).items()}}


def windows_base_plan(manifest: dict, statement: dict, base_manifest: dict, base_statement: dict,
                      table: dict) -> dict:
    """What arm B is on Windows (BASE_ARM): the package of `base_manifest` and `base_statement`, the one before
    the package measured (`manifest`, `statement`), which a step's run reads arm W against. It is arm W's build
    of another commit and nothing else: the same target, standard library and build (the preset or the profile
    its manifest states), the same engine, limits and policies (its statement's engine and digest) and, as cargo
    resolves them, the same features, so the commit's code alone moves between the two arms and arm P, built from
    arm W's features, is the reference of both. Its commit is another by design, so the tree's derivation inputs
    (`pico_windows_package.DERIVATION_INPUTS`) are not held to it; the package measured itself, given as the one before, is the control, whose
    rows read the host's own spread. Returns the features its manifest lists (`wz_base_features`); any other
    package, and one that names no commit, is refused (Refused)."""
    import wz_config

    if not (base_manifest.get("built_from") or {}).get("commit"):
        raise Refused("the package before names no commit it was built from")
    for key in ("target", "stdlib", "preset", "profile"):
        if base_manifest.get(key) != manifest.get(key):
            raise Refused(f"the package before states {key} {base_manifest.get(key)!r} and arm W's "
                          f"{manifest.get(key)!r}: arm B is arm W's build of another commit")
    for key in ("engine", "digest"):
        if base_statement.get(key) != statement.get(key):
            raise Refused(f"the build statement of the package before states {key} {base_statement.get(key)!r} and "
                          f"arm W's {statement.get(key)!r}: a limit or a policy moved with the commit, so the two "
                          f"arms are not one build")
    named = manifest.get("features") or []
    base_named = base_manifest.get("features")
    if not isinstance(base_named, list) or not base_named or not all(isinstance(f, str) for f in base_named):
        raise Refused("the manifest of the package before lists no features of the build")
    try:
        wanted = wz_config.enabled_features(table, named)
        base_enabled = wz_config.enabled_features(table, base_named)
    except KeyError as error:
        raise Refused(f"the package before names a feature this tree's wz-capi-pico does not have: {error}") from None
    if base_enabled != wanted:
        raise Refused(f"the package before is not arm W's build (beyond it: "
                      f"{', '.join(sorted(base_enabled - wanted)) or 'none'}; short of it: "
                      f"{', '.join(sorted(wanted - base_enabled)) or 'none'})")
    return {"wz_base_features": sorted(base_named)}


def cmd_windows_plan(package: pathlib.Path, udp_package: pathlib.Path, out: pathlib.Path,
                     base: pathlib.Path | None = None, base_udp: pathlib.Path | None = None) -> int:
    """The plan of a run on Windows, from the package zip `package` and arm W's udp build `udp_package`
    (`windows_udp_plan`), written to `out`; with `base` and `base_udp`, the package before and its udp build,
    the plan carries arm B beside the two (`windows_base_plan`). The tree, whether it has changes and the pico it
    pins are the packager's reading of it (`pico_windows_package.tree_source`), so a plan is made alike in a checkout
    and in a tree with no git a Windows machine was sent, which `WZ_BUILD_SOURCE` states; the inputs arm P's switches
    are derived from are held to the package's commit by the packager's own rule (`derivation_drift`)."""
    import pico_windows_package as pwp
    import wz_config

    def opened(archive: pathlib.Path) -> tuple[dict, dict, str]:
        with tempfile.TemporaryDirectory() as scratch:
            top = pwp.extract_zip(archive, pathlib.Path(scratch))
            findings = pwp.verify_findings(top)
            if findings:
                raise Refused(f"{archive.name} does not match its manifest: {'; '.join(findings)}")
            manifest = json.loads((top / pwp.MANIFEST).read_text(encoding="utf-8"))
            return manifest, pwp.package_statement(top, manifest), top.name

    try:
        manifest, statement, name = opened(package)
        udp_manifest, udp_statement, udp_name = opened(udp_package)
        commit = (manifest.get("built_from") or {}).get("commit", "")
        udp_commit = (udp_manifest.get("built_from") or {}).get("commit", "")
        if udp_commit != commit:
            raise Refused(f"the udp package was built from {udp_commit[:12]} and the package from {commit[:12]}: "
                          "arm W's two builds are of one commit")
        source = pwp.tree_source()
        drift = pwp.derivation_drift(commit)
        if drift:
            raise Refused(f"the package was built from {commit[:12]}, and this tree differs from it in "
                          f"{', '.join(drift)}, from which arm P's switches are derived: make the plan in a "
                          f"checkout of that commit")
        table = wz_config.manifest_features(wz_config.MANIFESTS["pico"])
        decl = wz_config.load_decl()
        kconf = wz_config.pico_bench_configuration()

        def preset_of(engine: str, stdlib: str) -> set[str]:
            return wz_config.preset_features(engine, [], table, stdlib, decl, kconf)

        # The digest names the build alone, not where it was read from, so the derivation's words are none.
        preset_digest = wz_config.resolved_statement(decl, "pico", kconf, {"kind": "presets", "inputs": []})["digest"]
        plan = windows_plan(manifest, statement, table, decl, preset_of, preset_digest)
        udp_plan = windows_udp_plan(manifest, statement, udp_manifest, udp_statement, table)
        base_plan: dict = {"wz_base_features": None, "base_package": None, "base_udp_package": None}
        if base is not None and base_udp is not None:
            base_manifest, base_statement, base_name = opened(base)
            base_udp_manifest, base_udp_statement, base_udp_name = opened(base_udp)
            base_commit = (base_manifest.get("built_from") or {}).get("commit", "")
            base_udp_commit = (base_udp_manifest.get("built_from") or {}).get("commit", "")
            if base_udp_commit != base_commit:
                raise Refused(f"the udp package before was built from {base_udp_commit[:12]} and the package before "
                              f"from {base_commit[:12]}: arm B's two builds are of one commit")
            base_plan = windows_base_plan(manifest, statement, base_manifest, base_statement, table)
            windows_udp_plan(base_manifest, base_statement, base_udp_manifest, base_udp_statement, table, "arm B")
            base_plan["base_package"] = {
                "name": base_name, "zip": base.name, "sha256": sha256_of(base), "commit": base_commit,
                "libraries": base_manifest.get("libraries"),
                "statement_digest": base_manifest.get("statement_digest")}
            base_plan["base_udp_package"] = {
                "name": base_udp_name, "zip": base_udp.name, "sha256": sha256_of(base_udp),
                "commit": base_udp_commit, "with": base_udp_manifest.get("with", []),
                "libraries": base_udp_manifest.get("libraries"),
                "statement_digest": base_udp_manifest.get("statement_digest")}
    except (OSError, ValueError, KeyError, zipfile.BadZipFile, pwp.Refusal, Refused, wz_config.PresetError) as why:
        print(f"perf-matrix: windows-plan refused: {why}", file=sys.stderr, flush=True)
        return 2
    doc = {
        "schema": WINDOWS_PLAN_SCHEMA,
        "tree": source.commit,
        "tree_dirty": not source.clean,
        "package": {"name": name, "zip": package.name, "sha256": sha256_of(package), "commit": commit,
                    "profile": manifest.get("profile"), "preset": manifest.get("preset"),
                    "form": manifest.get("form"), "libraries": manifest.get("libraries"),
                    "target": manifest.get("target"), "rustc": (manifest.get("toolchain") or {}).get("rustc"),
                    "statement_digest": manifest.get("statement_digest")},
        "udp_package": {"name": udp_name, "zip": udp_package.name, "sha256": sha256_of(udp_package),
                        "commit": udp_commit, "with": udp_manifest.get("with", []),
                        "libraries": udp_manifest.get("libraries"),
                        "statement_digest": udp_manifest.get("statement_digest")},
        "reference_pin": source.pico,
        **plan,
        **udp_plan,
        **base_plan,
        # What the runner applies and records, stated once here so the two runners cannot drift apart.
        "metrics": METRICS,
        "transports": list(TRANSPORTS), "workloads": list(WORKLOADS),
        "arms": plan_arms(base_plan["base_package"] is not None),
        "not_run": WINDOWS_NOT_RUN,
        "line_keys": {"ping": list(PING_KEYS), "pong": list(PONG_KEYS), "pub": list(PUB_KEYS),
                      "sub": list(SUB_KEYS), "sub_end": list(SUB_END_KEYS), "sub_mark": list(SUB_MARK_KEYS)},
        "stream_transports": list(STREAM_TRANSPORTS), "drain_s": DRAIN_S, "mark_wait_s": MARK_WAIT_S,
        "foreign_limit": FOREIGN_LIMITS[plan["platform"]], "max_runs": MAX_RUNS, "settle_s": WINDOWS_SETTLE_S,
        "pub_tail_s": PUB_TAIL_S, "ready_s": READY_S, "group": GROUP, "schema_of_result": SCHEMA,
        "no_drop": no_drop_rules(), "counts_schema": WINDOWS_COUNTS_SCHEMA,
        "sequential": sequential_rules(),
    }
    out.write_text(json.dumps(doc, indent=1, sort_keys=True) + "\n", encoding="utf-8")
    before = (f", arm B {base_plan['base_package']['name']} ({base_plan['base_package']['commit'][:12]})"
              if base_plan["base_package"] is not None else "")
    print(f"perf-matrix: the plan of a run on {plan['platform']}: arm W {name} on the {plan['wz_engine']} engine, "
          f"{plan['wz_stdlib']}, its udp cells on {udp_name}, arm P "
          f"zenoh-pico {doc['reference_pin'][:12]} with {len(plan['reference_switches'])} switches set{before}; "
          f"{out}", flush=True)
    return 0


def plan_arms(with_base: bool) -> list[str]:
    """The arms a run on Windows measures, in the order of its first repetition: the reference, arm W, and the
    package before when the plan carries one (BASE_ARM). Each repetition starts one arm later than the one
    before, so over as many repetitions as arms each runs in each place once; with two arms that is the
    alternation of a run here (`cmd_run`)."""
    return ["P", "W", *([BASE_ARM] if with_base else [])]


# -- counting a run on Windows ---------------------------------------------------------------------------------

#: What `perf_matrix.ps1 -Mode count` writes, one line a traced process, and `windows-counts` reads.
WINDOWS_COUNTS_SCHEMA = "wz-pico-perf-windows-counts/1"
#: What a counted process's kernel entries are divided by, by its role: the messages of its own side over the life
#: the trace spans, as the runner reads them off the process's own lines (the subscriber's every delivered message,
#: `total` of its end line; the publisher's puts; the pong's answers; the ping's every round trip, the warm-up's
#: too, `all_round_trips`). Divided by the other side's, a count would charge a put's entries to deliveries.
COUNT_DIVISORS = {"sub": "received", "pub": "sent", "pong": "answered", "ping": "round_trips"}
#: The services each counted process's line names, the most entered first.
COUNT_SERVICES_SHOWN = 6


def count_number(line: dict, key: str, what: str) -> int:
    """The count `key` of `line`; one that is no count is refused."""
    value = line.get(key)
    if isinstance(value, bool) or not isinstance(value, int) or value < 0:
        raise Refused(f"{what} states no count {key} ({value!r})")
    return value


def count_rows(lines: list) -> list[dict]:
    """Each process of a counted run (`perf_matrix.ps1 -Mode count`, docs/size/win-budget/win-io-structure.md W0a): its
    kernel entries (the trace's system calls), its AFD operations and each service it entered, divided by the
    messages of its own side (COUNT_DIVISORS); a cell the runner lost is kept with why. A line of another schema, a
    role no divisor names, a figure that is no count, and a side that handled no message are refused."""
    rows = []
    for at, line in enumerate(lines, 1):
        what = f"line {at}"
        if not isinstance(line, dict) or line.get("schema") != WINDOWS_COUNTS_SCHEMA:
            raise Refused(f"{what} is not a count of schema {WINDOWS_COUNTS_SCHEMA}")
        cell = {key: line.get(key) for key in ("arm", "transport", "batching", "workload", "size")}
        if line.get("status") == "lost":
            rows.append({**cell, "status": "lost", "why": str(line.get("why", ""))})
            continue
        role = line.get("role")
        divisor = COUNT_DIVISORS.get(role) if isinstance(role, str) else None
        if divisor is None:
            raise Refused(f"{what} counts a process of the role {role!r}, and a count is divided for one of "
                          f"{', '.join(COUNT_DIVISORS)}")
        messages = count_number(line, divisor, what)
        if messages == 0:
            raise Refused(f"{what}: the {role} handled no message ({divisor}=0), so its entries are of no message")
        entries = count_number(line, "syscalls", what)
        tables = {}
        for name in ("services", "afd"):
            table = line.get(name, {})
            if not isinstance(table, dict):
                raise Refused(f"{what} states no table of {name}")
            tables[name] = {key: count_number(table, key, f"{what}'s {name}") / messages for key in table}
        rows.append({**cell, "status": "counted", "role": role, "messages": messages, "divided_by": divisor,
                     "entries": entries / messages, "afd": sum(tables["afd"].values()),
                     "afd_operations": tables["afd"], "services": tables["services"]})
    return rows


def cmd_windows_counts(path: pathlib.Path) -> int:
    """The kernel entries a message of each process of the counted run at `path`, printed a process a line."""
    try:
        lines = [json.loads(text) for text in path.read_text(encoding="utf-8").splitlines() if text.strip()]
        rows = count_rows(lines)
    except (OSError, ValueError, Refused) as why:
        print(f"perf-matrix: windows-counts refused: {why}", file=sys.stderr, flush=True)
        return 2
    for row in rows:
        cell = (f"{row['arm']} {row['transport']}/{'on' if row['batching'] else 'off'}/{row['workload']}/"
                f"{row['size']}")
        if row["status"] == "lost":
            print(f"  {cell}: lost, {row['why']}")
            continue
        top = sorted(row["services"].items(), key=lambda item: (-item[1], item[0]))[:COUNT_SERVICES_SHOWN]
        print(f"  {cell} {row['role']}: {row['entries']:.2f} kernel entries and {row['afd']:.2f} AFD operations a "
              f"message over {row['messages']} {row['divided_by']}; "
              + ", ".join(f"{name} {share:.2f}" for name, share in top))
    print(f"perf-matrix: {len(rows)} process(es) counted; {path}", flush=True)
    return 0


#: The columns of `phases`, in the order a cell spends them: the server side started until its socket is listed;
#: the client side's own start, session open and close (what of its run its programs did not say they spent);
#: the warm-up and the measured part its programs said (a round trip's measured round trips, a subscriber's
#: window); a publisher's putting past the window (PUB_TAIL_S); the wait for the subscriber's mark; the stop of
#: both sides; the runs after the first (a disturbed host's, a reference's search for its no-drop rate); and what
#: lies between the runs (the wait after a disturbed one, the reads of the pinned CPUs).
PHASE_COLUMNS = ("ready", "open", "warmup", "window", "tail", "mark", "teardown", "again", "between")


def cell_phases(cell: dict, warmup_s: float) -> dict[str, float]:
    """Where one cell's wall-clock seconds went, by PHASE_COLUMNS, read from its `timing` (`Matrix.cell`). The
    first run's client side is split by what its programs said; a run whose programs said nothing has all of its
    client side in `open`. Refused when the cell carries no timing."""
    timing = cell.get("timing")
    if not isinstance(timing, dict) or not isinstance(timing.get("runs"), list) or "wall_s" not in timing:
        raise Refused("a cell carries no timing: the run was made before its runner recorded where a cell's time goes")
    runs = timing["runs"]
    out = dict.fromkeys(PHASE_COLUMNS, 0.0)
    if runs:
        first = runs[0]
        client = first.get("client_s", 0.0)
        out["ready"] = first.get("ready_s", 0.0)
        out["mark"] = first.get("mark_s", 0.0)
        out["teardown"] = first.get("teardown_s", 0.0)
        if "probe_measured_s" in first:
            out["warmup"] = warmup_s
            out["window"] = first["probe_measured_s"]
            out["open"] = max(0.0, client - warmup_s - out["window"])
        elif "probe_putting_s" in first:
            putting = first["probe_putting_s"]
            out["warmup"] = warmup_s
            out["window"] = first.get("probe_window_s", 0.0)
            out["tail"] = max(0.0, putting - warmup_s - out["window"])
            out["open"] = max(0.0, client - putting)
        else:
            out["open"] = client
        out["again"] = sum(run.get("total_s", 0.0) for run in runs[1:])
    out["between"] = max(0.0, timing["wall_s"] - sum(run.get("total_s", 0.0) for run in runs))
    return out


def phase_table(doc: dict) -> dict[str, dict[str, float]]:
    """The seconds of each PHASE_COLUMNS, summed over the cells of each transport, workload and batching of a
    run's perf.json, with `cells` their count and `wall` their whole, and the same over the run (`all`). A cell
    that was not applicable spent nothing and is left out."""
    cells = doc.get("cells") if isinstance(doc, dict) else None
    record = doc.get("record") if isinstance(doc, dict) else None
    if not isinstance(cells, list) or not isinstance(record, dict):
        raise Refused("no run: a perf.json holds its record and its cells")
    warmup_s = record.get("warmup_ms", 0) / 1e3
    table: dict[str, dict[str, float]] = {}
    for cell in cells:
        if cell.get("status") == "not-applicable":
            continue
        group = f"{cell['transport']}/{cell['workload']}/{'on' if cell['batching'] else 'off'}"
        spent = cell_phases(cell, warmup_s)
        for name in (group, "all"):
            row = table.setdefault(name, {"cells": 0, "wall": 0.0, **dict.fromkeys(PHASE_COLUMNS, 0.0)})
            row["cells"] += 1
            row["wall"] += cell["timing"]["wall_s"]
            for column in PHASE_COLUMNS:
                row[column] += spent[column]
    if not table:
        raise Refused("the run holds no cell that ran")
    return table


def cmd_phases(path: pathlib.Path) -> int:
    """Where the wall-clock time of the run at `path` went, printed by transport, workload and batching."""
    try:
        doc = json.loads(path.read_text(encoding="utf-8"))
        table = phase_table(doc)
    except (OSError, ValueError, KeyError, TypeError, Refused) as why:
        print(f"perf-matrix: phases refused: {why}", file=sys.stderr, flush=True)
        return 2
    print(f"{'cells':<22}{'n':>5}{'wall s':>9}" + "".join(f"{c:>10}" for c in PHASE_COLUMNS) + f"{'s a cell':>10}")
    for name in sorted(table, key=lambda n: (n == "all", n)):
        row = table[name]
        print(f"{name:<22}{row['cells']:>5}{row['wall']:>9.0f}" + "".join(f"{row[c]:>10.1f}" for c in PHASE_COLUMNS)
              + f"{row['wall'] / row['cells']:>10.2f}")
    whole = table["all"]
    wall = max(whole["wall"], 1e-9)
    print(f"{'share of the wall':<36}" + "".join(f"{100 * whole[c] / wall:>9.1f}%" for c in PHASE_COLUMNS))
    record = doc["record"]
    span = ""
    try:
        started = time.mktime(time.strptime(record["started"], "%Y-%m-%dT%H:%M:%SZ"))
        finished = time.mktime(time.strptime(record["finished"], "%Y-%m-%dT%H:%M:%SZ"))
        span = f"; the run took {finished - started:.0f} s from its start to its end"
    except (KeyError, TypeError, ValueError):
        pass
    print(f"perf-matrix: {whole['cells']} cell(s), {whole['wall']:.0f} s in them{span}; {path}", flush=True)
    return 0


#: What two runs read against each other by `lengths` may differ in: a cell's length alone. Everything else a
#: verdict could move with is held equal: the tree, the host, the cells and the repetitions, and the CPU layout,
#: which must compare (cpu_layout.comparable).
LENGTH_KEYS = ("warmup_ms", "window_s", "pings")
LENGTH_HELD = ("tree", "tree_dirty", "host", "sizes", "reps", "timeout_ms", "engine", "stdlib", "preset", "platform")
#: The roles of a run's layout and the keys its record states their CPU lists under; and the CPUs a run made before
#: the layout record ran on when it records none: the flags' old fixed defaults.
LAYOUT_FLAGS = {"client": "client_cpus", "server": "server_cpus"}
LEGACY_LAYOUT = {"client": "4-7", "server": "8-11"}


def run_layout(record: object) -> dict:
    """The CPU layout a run's record states (cpu_layout.recorded), Refused when it is of another shape."""
    try:
        return cpu_layout.recorded(record, LAYOUT_FLAGS, LEGACY_LAYOUT)
    except (cpu_layout.Refused, ValueError) as why:
        raise Refused(f"the run's layout: {why}") from None


def length_rows(long_doc: dict, short_doc: dict) -> list[dict]:
    """Each row of W over P either run has, read at both lengths: its state, and where both have a ratio, its
    verdict and its interval at each; `moved` when the shorter run's verdict, or its state, is not the longer
    one's. Refused unless the two runs differ in a cell's length alone (LENGTH_KEYS, LENGTH_HELD) and the
    second is the shorter in at least one of them and longer in none."""
    records = [doc.get("record") if isinstance(doc, dict) else None for doc in (long_doc, short_doc)]
    if not all(isinstance(record, dict) for record in records):
        raise Refused("no run: a perf.json holds its record and its cells")
    long_record, short_record = records
    differ = [key for key in LENGTH_HELD if long_record.get(key) != short_record.get(key)]
    if differ:
        raise Refused(f"the two runs differ in {', '.join(differ)}, not in a cell's length alone")
    placed = cpu_layout.comparable(run_layout(long_record), run_layout(short_record))
    if placed is not None:
        raise Refused(f"the two runs ran on CPU layouts that do not compare: {placed}")
    lengths = [(long_record.get(key), short_record.get(key)) for key in LENGTH_KEYS]
    if not all(isinstance(a, int) and isinstance(b, int) for a, b in lengths) \
            or any(b > a for a, b in lengths) or all(a == b for a, b in lengths):
        said = ", ".join(f"{key} {a} and {b}" for key, (a, b) in zip(LENGTH_KEYS, lengths))
        raise Refused(f"the second run is not the shorter: {said}")
    long_read, short_read = readings(long_doc.get("cells") or [], "P"), readings(short_doc.get("cells") or [], "P")
    rows = []
    for key in sorted(set(long_read) | set(short_read), key=key_order):
        at = [long_read.get(key), short_read.get(key)]
        states = [reading.state if reading is not None else "absent" for reading in at]
        row = {"key": key, "long_state": states[0], "short_state": states[1]}
        if states == ["ratio", "ratio"]:
            row.update(long=(at[0].verdict, at[0].point, at[0].lo, at[0].hi),
                       short=(at[1].verdict, at[1].point, at[1].lo, at[1].hi), moved=at[0].verdict != at[1].verdict)
        else:
            row["moved"] = states[0] != states[1]
        rows.append(row)
    return rows


def cmd_lengths(long_path: pathlib.Path, short_path: pathlib.Path) -> int:
    """The rows of two runs of the same cells at two lengths, each verdict at both, and the rows whose verdict the
    shorter length moved: exit 0 when none moved, 1 when one did, 2 when an input was refused."""
    try:
        rows = length_rows(json.loads(long_path.read_text(encoding="utf-8")),
                           json.loads(short_path.read_text(encoding="utf-8")))
    except (OSError, ValueError, KeyError, TypeError, Refused) as why:
        print(f"perf-matrix: lengths refused: {why}", file=sys.stderr, flush=True)
        return 2
    widths: list[tuple[float, float]] = []
    for row in rows:
        mark = "MOVED " if row["moved"] else ""
        if "long" in row:
            (lv, lp, llo, lhi), (sv, sp, slo, shi) = row["long"], row["short"]
            print(f"  {mark}{row['key']}: long {lv} {lp:.3f} [{llo:.3f}, {lhi:.3f}], "
                  f"short {sv} {sp:.3f} [{slo:.3f}, {shi:.3f}]")
            if lp > 0 and sp > 0:
                widths.append(((lhi - llo) / lp, (shi - slo) / sp))
        else:
            print(f"  {mark}{row['key']}: long {row['long_state']}, short {row['short_state']}")
    moved = sum(row["moved"] for row in rows)
    width = (f"; the interval's width over its point, median {statistics.median(w for w, _ in widths):.3f} long and "
             f"{statistics.median(w for _, w in widths):.3f} short" if widths else "")
    print(f"perf-matrix: {moved} of {len(rows)} row(s) moved by the shorter length{width}", flush=True)
    return 1 if moved else 0


# -- the selftest -------------------------------------------------------------------------------------------

def started_peak_rss() -> tuple[Usage, int, int]:
    """A program started as a cell starts one, by a runner that holds BALLAST_MIB, which holds CHILD_MIB
    and prints its VmHWM as perf_probe.c does: what the runner reads of it, the maxrss of the reaped child
    (the control, which carries the runner's resident set), and the KiB the runner held."""
    ballast = bytes([1]) * (BALLAST_MIB << 20)
    program = (f"held = bytes([1]) * ({CHILD_MIB} << 20)\n"
               "status = open('/proc/self/status').read().splitlines()\n"
               "kib = next(line.split()[1] for line in status if line.startswith('VmHWM:'))\n"
               "print('perf_probe usage peak_rss_kib=' + kib)\n")
    with tempfile.TemporaryDirectory(prefix="perf-matrix-selftest-") as tmp:
        proc = Process([sys.executable, "-I", "-c", program], str(min(os.sched_getaffinity(0))),
                       pathlib.Path(tmp) / "usage.out", {})
        proc.reap(30.0)
        proc.stop()
        usage = usage_of(proc)
    return usage, 0 if proc.rusage is None else int(proc.rusage.ru_maxrss), len(ballast) >> 10


def cmd_selftest() -> int:
    ok = 0
    bad = 0

    def expect(name: str, cond: bool, detail: object = "") -> None:
        nonlocal ok, bad
        if cond:
            ok += 1
        else:
            bad += 1
            print(f"  perf-matrix selftest FAIL: {name}{' ' if detail != '' else ''}{detail}", file=sys.stderr)

    def lost(call) -> bool:
        try:
            call()
        except Lost:
            return True
        return False

    def refused_call(call) -> bool:
        try:
            call()
        except Refused:
            return True
        return False

    ping_text = ("noise\nperf_probe ping round_trips=4 lost=1 aborted=0 p50_ns=20000 p90_ns=30000 p99_ns=90000 "
                 "min_ns=15000 max_ns=90000 mean_ns=40000 all_round_trips=10 cpu_ns=500000\n")
    ping = fields(ping_text, "ping", PING_KEYS)
    expect("a role's line is read word by word", ping is not None and ping["p99_ns"] == "90000")
    expect("a line missing a key is not the role's result",
           fields("perf_probe ping round_trips=4 lost=1\n", "ping", PING_KEYS) is None)
    sub_text = ("perf_probe sub received=500 bytes=32000 window_ns=2000000000 cpu_ns=1000000 start_ns=20 "
                "end_ns=30\nperf_probe sub total=900\n")
    expect("the sub's window line is found before its total line",
           (fields(sub_text, "sub", SUB_KEYS) or {}).get("received") == "500")
    expect("another role's line is not read", fields(sub_text, "pub", PUB_KEYS) is None)

    client, server = Usage(1.0, 0.5, 4000), Usage(0.25, 0.125, 6000)
    pong = {"answered": "20", "cpu_ns": "200000", "stopped_by": "stop"}
    figs = rtt_figures(ping, pong, client, server)
    expect("a round trip's percentiles are microseconds",
           figs["rtt_p50_us"] == 20.0 and figs["rtt_p99_us"] == 90.0 and figs["lost"] == 1)
    expect("each side's CPU is per round trip of its own span",
           figs["ping_cpu_ns_per_rtt"] == 50000.0 and figs["pong_cpu_ns_per_rtt"] == 10000.0)
    expect("a pong stopped by a signal gives no CPU per round trip",
           rtt_figures(ping, dict(pong, stopped_by="signal"), client, server)["pong_cpu_ns_per_rtt"] is None)
    expect("the peak RSS of a cell is the two processes'", figs["rss_kib"] == 10000)
    expect("a program's peak RSS is the last line it printed",
           peak_rss_kib("perf_probe usage peak_rss_kib=1234\n") == 1234
           and peak_rss_kib("perf_probe ping round_trips=4\n") is None)
    heap_text = ("perf_probe pub sent=400 failed=0\nperf_probe heap blocks=1200 messages=400\n"
                 "perf_probe usage peak_rss_kib=3100\n")
    expect("a role's heap blocks are read as numbers, and a role that printed none has none",
           heap_of(heap_text) == {"blocks": 1200, "messages": 400}
           and heap_of("perf_probe pub sent=400 failed=0\n") is None
           and heap_of("perf_probe heap blocks=3\n") is None)
    expect("the heap line is not what a program said last",
           last_words(heap_text) == "perf_probe pub sent=400 failed=0")
    counted = process_figures(Usage(1.0, 0.5, 4000, None, {"blocks": 1200, "messages": 400}),
                              Usage(0.25, 0.125, 6000, None, {"blocks": 50, "messages": 100}))
    expect("each side's heap blocks are per message of its own window, and the cell's their sum",
           counted["heap_blocks_per_msg_client"] == 3.0 and counted["heap_blocks_per_msg_server"] == 0.5
           and counted["heap_blocks_per_msg"] == 3.5)
    one_side = process_figures(Usage(1.0, 0.5, 4000, None, {"blocks": 7, "messages": 0}),
                               Usage(0.25, 0.125, 6000, None, {"blocks": 50, "messages": 100}))
    expect("a side whose window counted no message, or that printed no heap line, leaves the sum out and keeps "
           "the other side's",
           "heap_blocks_per_msg_client" not in one_side and "heap_blocks_per_msg" not in one_side
           and one_side["heap_blocks_per_msg_server"] == 0.5
           and not any(n.startswith("heap_") for n in process_figures(client, server))
           and set(HEAP_FIGURES) <= set(METRICS) and all(METRICS[n] == "lower" for n in HEAP_FIGURES))
    unsaid = process_figures(Usage(1.0, 0.5, None), server)
    expect("a side that printed no peak RSS leaves the cell's sum out and keeps the other side's",
           unsaid["rss_kib"] is None and unsaid["rss_kib_client"] is None and unsaid["rss_kib_server"] == 6000)

    peaks = "perf_probe usage peak_rss_kib=3100 vsz_peak_kib=90000\n"
    expect("a usage line's peak of the address space is read where its host keeps one, and none where not",
           usage_peak(peaks, "vsz_peak_kib") == 90000 and usage_peak(peaks, "commit_peak_kib") is None
           and peak_rss_kib(peaks) == 3100 and usage_peak("perf_probe usage peak_rss_kib=1\n", "vsz_peak_kib") is None)
    both_peaks = process_figures(Usage(1.0, 0.5, 4000, None, None, 70000, None),
                                 Usage(0.25, 0.125, 6000, None, None, 90000, 5000))
    expect("a peak of the address space is each side's and their sum where both printed it, and left out where one "
           "did not",
           both_peaks["vsz_peak_kib"] == 160000 and both_peaks["vsz_peak_kib_server"] == 90000
           and not any(n.startswith("commit_peak") for n in both_peaks)
           and all(METRICS[n] == "lower" for n in ("vsz_peak_kib", "commit_peak_kib", "vsz_kib", "commit_kib",
                                                   "vsz_kib_open", "commit_kib_open")))
    listened = ("perf_probe listen links=0 vsz_kib=20000 commit_kib=8000\n"
                "perf_probe listen links=10 vsz_kib=26000 commit_kib=9500\n"
                "perf_probe usage peak_rss_kib=4000 vsz_peak_kib=26500\n")
    held = reserve_figures(listened, 10, Usage(0.0, 0.0, 4000, None, None, 26500, None))
    expect("a reserve cell reads what its listener reserved at its open and with its links up, and its peaks",
           held == {"vsz_kib_open": 20000, "commit_kib_open": 8000, "vsz_kib": 26000, "commit_kib": 9500,
                    "rss_kib_server": 4000, "vsz_peak_kib_server": 26500}
           and sorted(listen_lines(listened)) == [0, 10], held)
    harnessed = ("perf_probe listen links=0 vsz_kib=33440 commit_kib=28820 rss_kib=5000 harness_threads=1 "
                 "harness_vsz_kib=8196 harness_commit_kib=8192 threads=4\n"
                 "perf_probe listen links=10 vsz_kib=248000 commit_kib=112300 rss_kib=7000 harness_threads=11 "
                 "harness_vsz_kib=90156 harness_commit_kib=90112 threads=14\n")
    netted = reserve_figures(harnessed, 10, Usage(0.0, 0.0, 7000))
    expect("a reserve cell's figures are the library's: less the stacks of the harness's own threads, with the "
           "resident set and the threads neither the main thread nor the harness runs",
           netted == {"vsz_kib_open": 25244, "commit_kib_open": 20628, "vsz_kib": 157844, "commit_kib": 22188,
                      "resident_kib_open": 5000, "resident_kib": 7000, "library_threads_open": 2,
                      "library_threads": 2, "rss_kib_server": 7000}
           and all(METRICS[n] == "lower" for n in netted if n != "rss_kib_server"), netted)
    expect("a figure grows with a link by the library alone, the harness's reader stack taken off",
           netted["commit_kib"] - netted["commit_kib_open"] == (112300 - 90112) - (28820 - 8192))
    expect("a run that times nothing stands on a busy host, a timed one does not",
           run_stands(0.9, False, times=False) and not run_stands(0.9, False)
           and set(UNTIMED_WORKLOADS) == {RESERVE} and not set(UNTIMED_WORKLOADS) & set(WORKLOADS))
    ticks = iter(range(0, 10_000, 100))
    kept_busy = globals()["busy_seconds"]
    globals()["busy_seconds"] = lambda cpus: float(next(ticks))
    try:
        with tempfile.TemporaryDirectory() as scratch:
            busy = Matrix(argparse.Namespace(client_cpus="0", server_cpus="1", trace_text="", fault_trace="",
                                             heap_shim=""), pathlib.Path(scratch), {})
            runs = []

            def held_once():
                runs.append(1)
                time.sleep(0.001)
                return {"vsz_kib": 1}, []

            stood, share = busy.timed(held_once, times=False)
    finally:
        globals()["busy_seconds"] = kept_busy
    expect("a reserve cell is not run again on a busy host: its first run stands and its share is recorded",
           stood == {"vsz_kib": 1} and len(runs) == 1 and share > FOREIGN_LIMIT, (runs, share))
    header_env = built_header_env({"PATH": "/bin", "WZ_LIMIT_MAX_FACES": "1000", "WZ_POLICY_X": "on"},
                                  ("WZ_LIMIT_MAX_FACES=10", "WZ_LIMIT_MAX_ACCEPT_PENDING=1"))
    expect("a wz arm's header is rendered under the limits its library was built under, not the shell's",
           header_env == {"PATH": "/bin", "WZ_LIMIT_MAX_FACES": "10", "WZ_LIMIT_MAX_ACCEPT_PENDING": "1"}, header_env)
    expect("a listener that listed fewer links, or said nothing of its open, loses the cell",
           lost(lambda: reserve_figures("perf_probe listen links=0 vsz_kib=1 commit_kib=1\n"
                                        "perf_probe listen reached=7 of=10\n", 10, Usage(0.0, 0.0, None)))
           and lost(lambda: reserve_figures("perf_probe listen links=10 vsz_kib=1 commit_kib=1\n", 10,
                                            Usage(0.0, 0.0, None)))
           and lost(lambda: reserve_figures("perf_probe listen links=0 vsz_kib=1 commit_kib=1\n", 1,
                                            Usage(0.0, 0.0, None))))
    expect("the reserve cells hold each count --links names and the limit of each arm but the reference, in order "
           "and each once",
           reserve_points("10,1,limit", {"W": 10, "X": 1000}) == [1, 10, 1000]
           and reserve_points("1,limit", {"W": 0}) == [1] and reserve_points("5", {}) == [5])
    expect("a point of --links that is no count of at least one or the word limit, and a list of none, are refused",
           refused_call(lambda: reserve_points("0", {})) and refused_call(lambda: reserve_points("ten", {}))
           and refused_call(lambda: reserve_points("limit", {"W": 0})) and refused_call(lambda: reserve_points("", {})))
    expect("a probe's limit is read from its line, and a probe that printed none has none",
           limit_of("perf_probe limit links=10\n") == 10 and limit_of("perf_probe ping round_trips=1\n") is None)
    reserved, _ = chosen_cells(["tcp", "multicast", "program"], ["off", "on"], ["rtt", "reserve"], [8], None, "",
                               [1, 10])
    expect("the reserve cells are asked by --workloads, on the streams a peer accepts links on, with batching off, "
           "after the message cells of their transport and batching",
           [c for c in reserved if c[2] == RESERVE] == [("tcp", "off", RESERVE, 1), ("tcp", "off", RESERVE, 10),
                                                       ("program", "off", RESERVE, 1),
                                                       ("program", "off", RESERVE, 10)]
           and reserved[:3] == [("tcp", "off", "rtt", 8), ("tcp", "off", RESERVE, 1), ("tcp", "off", RESERVE, 10)]
           and chosen_cells(["tcp"], ["on"], ["reserve"], [8], None, "", [1])[0] == []
           and chosen_cells(["tcp"], ["off"], ["rtt"], [8], None, "", [1])[0] == [("tcp", "off", "rtt", 8)],
           reserved)
    expect("a reserve cell is named by its links, at least one",
           parse_cells("tcp/off/reserve/1") == [("tcp", "off", RESERVE, 1)]
           and refused_call(lambda: parse_cells("tcp/off/reserve/0"))
           and refused_call(lambda: parse_cells("tcp/off/rtt/1")))
    expect("arm X runs the program's transport only when its record says its library carries it",
           ("X", "program") in not_applicable(["udp-listen"])
           and ("X", "program") not in not_applicable(["udp-listen"], None, True)
           and ("P", "program") in not_applicable(["udp-listen"], None, True))
    expect("arm X's udp cells are not applicable where its record says its build has no udp/ listener, and run "
           "where it says it has one or says nothing",
           not_applicable(["udp-listen"], None, False, False)[("X", "udp")] == X_UDP_WITHOUT_LISTENER
           and ("X", "udp") not in not_applicable(["udp-listen"], None, False, True)
           and ("X", "udp") not in not_applicable(["udp-listen"])
           and binary_name("X", "udp", not_applicable(["udp-listen"], None, False, False)) is None
           and binary_name("X", "tcp", not_applicable(["udp-listen"], None, False, False)) == "perf_probe_X")
    absent, limits = not_applicable(["udp-listen"]), {"P": 10}
    past = cell_not_applicable("P", "tcp", RESERVE, 100, absent, limits)
    expect("a reserve cell past the links an arm's build listens for is not applicable to that arm, run for none",
           past is not None and "at most 10 link(s)" in past
           and cell_not_applicable("P", "tcp", RESERVE, 10, absent, limits) is None
           and cell_not_applicable("P", "tcp", "rtt", 100, absent, limits) is None
           and cell_not_applicable("W", "tcp", RESERVE, 100, absent, limits) is None
           and cell_not_applicable("P", "program", RESERVE, 1, absent, limits) == absent[("P", "program")], past)
    smaps_text = ("perf_probe sub received=500\n"
                  "perf_probe smaps rollup rss_kib=3000 pss_kib=1800 anonymous_kib=700 private_dirty_kib=800 "
                  "private_clean_kib=10 shared_clean_kib=2000 shared_dirty_kib=0\n"
                  "perf_probe smaps region start=7f00 perms=r-xp size_kib=1116 rss_kib=1000 pss_kib=500 "
                  "private_dirty_kib=0 anonymous_kib=0 name=/run/lib-W/libwz_capi_pico.so\n"
                  "perf_probe smaps pages start=7f00 pages=6 map=f2 present=5\n"
                  "perf_probe smaps region start=7f40 perms=rw-p size_kib=64 rss_kib=56 pss_kib=56 "
                  "private_dirty_kib=56 anonymous_kib=56 name=/run/lib-W/libwz_capi_pico.so\n"
                  "perf_probe smaps region start=7e00 perms=rw-p size_kib=288 rss_kib=40 pss_kib=40 "
                  "private_dirty_kib=40 anonymous_kib=40 name=\n"
                  "perf_probe smaps region start=5500 perms=rw-p size_kib=132 rss_kib=8 pss_kib=8 "
                  "private_dirty_kib=8 anonymous_kib=8 name=[heap]\n"
                  "perf_probe smaps region start=7f80 perms=r-xp size_kib=140 rss_kib=60 pss_kib=30 "
                  "private_dirty_kib=0 anonymous_kib=0 name=/lib/x86_64-linux-gnu/libgcc_s.so.1\n"
                  "perf_probe usage peak_rss_kib=3100\n")
    read_smaps = smaps_of(smaps_text)
    expect("a program's resident set is read by part, the mappings of one library summed",
           read_smaps is not None and read_smaps["rollup"]["rss_kib"] == 3000
           and read_smaps["parts"]["library"] == 1056 and read_smaps["parts"]["anonymous"] == 40
           and read_smaps["parts"]["heap"] == 8 and read_smaps["parts"]["libgcc_s"] == 60
           and read_smaps["parts"]["libc"] == 0 and len(read_smaps["regions"]) == 5
           and read_smaps["regions"][2]["size_kib"] == 288)
    expect("an executable mapping carries the pages of it the process held, and another mapping none",
           read_smaps is not None and read_smaps["regions"][0]["page_map"] == "f2"
           and read_smaps["regions"][0]["present_pages"] == 5 and read_smaps["regions"][0]["pages"] == 6
           and "page_map" not in read_smaps["regions"][1])
    expect("a mapping is counted as the part its name says",
           [smaps_class(n) for n in ("", "[heap]", "[stack]", "[vdso]", "/usr/lib/libc.so.6",
                                     "/usr/lib/ld-linux-x86-64.so.2", "/x/lib-P/libzenohpico.so",
                                     "/x/bin/perf_probe_W", "/usr/lib/libm.so.6", "[anon:x]")]
           == ["anonymous", "heap", "stack", "kernel", "libc", "loader", "library", "program",
               "other_libraries", "other"])
    # A library of two loaded segments, the second executable at 0x1000 for 0x3000 bytes.
    elf = bytearray(64 + 2 * ELF_PHDR.size)
    elf[:6] = b"\x7fELF\x02\x01"
    struct.pack_into("<Q", elf, 0x20, 64)
    struct.pack_into("<HH", elf, 0x36, ELF_PHDR.size, 2)
    ELF_PHDR.pack_into(elf, 64, ELF_PT_LOAD, 4, 0, 0, 0, 0x800, 0x800, 0x1000)
    ELF_PHDR.pack_into(elf, 64 + ELF_PHDR.size, ELF_PT_LOAD, 5, 0x1000, 0x1000, 0x1000, 0x3000, 0x3000, 0x1000)
    expect("a library's executable segment is its one loaded segment with the execute flag",
           exec_segment(bytes(elf)) == (0x1000, 0x3000))
    two = bytearray(elf)
    ELF_PHDR.pack_into(two, 64, ELF_PT_LOAD, 5, 0, 0, 0, 0x800, 0x800, 0x1000)
    expect("a file that is no ELF, or a library of two executable segments, is refused",
           refused_call(lambda: exec_segment(b"MZ" + bytes(80))) and refused_call(lambda: exec_segment(bytes(two))))
    expect("a page map is read four pages a digit, the lowest page in the lowest bit, none past its pages",
           present_pages("f2", 6) == {0, 1, 2, 3, 5} and present_pages("f2", 5) == {0, 1, 2, 3}
           and present_pages("", 0) == set())
    listing = ("0000000000001000 0000000000000100 T wz_session_core::session::open\n"
               "0000000000004000 D data_only\n"
               "0000000000002ff0 0000000000000020 t wz_capi_pico::advanced::put\n"
               "0000000000003000 0000000000000010 T z_put\n"
               "0000000000003010 0000000000000010 t <wz_codecs::Frame as core::fmt::Debug>::fmt\n"
               "0000000000003020 W weak_without_size\n")
    symbols = text_symbols(listing)
    expect("nm's text symbols with a size are read, a demangled name with its spaces",
           [s[2] for s in symbols] == ["wz_session_core::session::open", "wz_capi_pico::advanced::put", "z_put",
                                       "<wz_codecs::Frame as core::fmt::Debug>::fmt"]
           and symbols[1][:2] == (0x2ff0, 0x20))
    expect("a symbol is counted at its path's first crate, an unmangled door as a door",
           [symbol_crate(s[2]) for s in symbols] == ["wz_session_core", "wz_capi_pico", "C doors", "wz_codecs"]
           and symbol_crate("main") == "other")
    named = resident_text(symbols, 0x1000, {0, 2})
    expect("a symbol's bytes on the present pages are resident, a symbol across a page counted in part",
           named["crates"]["wz_session_core"] == {"text": 0x100, "resident": 0x100}
           and named["crates"]["wz_capi_pico"] == {"text": 0x20, "resident": 0x10}
           and named["crates"]["C doors"] == {"text": 0x10, "resident": 0x10}
           and named["groups"] == {"advanced": {"text": 0x20, "resident": 0x10}})
    expect("no present page leaves nothing resident",
           all(row["resident"] == 0 for row in resident_text(symbols, 0x1000, set())["crates"].values()))
    expect("a page lies outside the laid-out run when its fault-around window in the address space is past the "
           "window of the run's last byte",
           outside_run({0, 13, 28, 29, 40}, 0x53000, 0x1000, 0xF000) == {29, 40}
           and outside_run({0, 13, 15, 16}, 0x50000, 0x1000, 0xF000) == {16}
           and outside_run(set(), 0x50000, 0x1000, 0xF000) == set())
    import capability_cost_gate as cost

    expect("the size gate reads the section run-text writes, and counts the lines it writes",
           cost.RUN_TEXT_SECTION == RUN_TEXT_SECTION
           and cost.run_text_lines(run_text_body([".text.a .text.unlikely.a", ".text.b .text.unlikely.b"])) == 2
           and cost.run_text_lines("/* head */\n" + run_text_body([])) == 0)
    run_doc = {"cells": [
        {"arm": "W", "transport": "tcp", "workload": "thr", "figures": {
            "smaps_client": {"regions": [{"name": "/r/lib-W/libwz_capi_pico.so", "pages": 6, "page_map": "12"},
                                         {"name": "/lib/libc.so.6", "pages": 4, "page_map": "f"}]},
            "smaps_server": {"regions": [{"name": "/r/lib-W/libwz_capi_pico.so", "pages": 6, "page_map": "1"}]}}},
        {"arm": "W", "transport": "tcp", "workload": "thr", "figures": {
            "smaps_client": {"regions": [{"name": "/r/lib-W/libwz_capi_pico.so", "pages": 6, "page_map": "4"}]}}},
        {"arm": "P", "transport": "tcp", "workload": "thr", "figures": {
            "smaps_client": {"regions": [{"name": "/r/lib-P/libzenohpico.so.1", "pages": 2, "page_map": "3"}]}}},
        {"arm": "W", "transport": "udp", "workload": "rtt", "figures": {}}]}
    expect("a role's pages are the union over its cells of the library's own mapping, by arm",
           role_pages(run_doc, "W", "libwz_capi_pico.so") == {"tcp thr client": ({0, 2, 5}, 6),
                                                              "tcp thr server": ({0}, 6)}
           and role_pages(run_doc, "P", "libzenohpico.so.1") == {"tcp thr client": ({0, 1}, 2)}
           and role_pages(run_doc, "X", "libwz_capi_pico.so") == {})
    library = "/r/lib-W/libwz_capi_pico.so"
    laid_doc = {"cells": [{"arm": "W", "transport": "tcp", "workload": "rtt", "figures": {
        "smaps_client": {"regions": [{"name": library, "pages": 48, "page_map": "00001", "start": "50000"}]},
        "smaps_server": {"regions": [{"name": library, "pages": 48, "page_map": "00001", "start": "53000"}]}}}]}
    expect("each process's pages outside the laid-out run are read by where its own mapping started",
           role_outside_run(laid_doc, "W", "libwz_capi_pico.so", 0x1000, 0xF000)
           == {"tcp rtt client": {16}, "tcp rtt server": set()}
           and role_outside_run(laid_doc, "P", "libwz_capi_pico.so", 0x1000, 0xF000) == {})
    expect("a page map with no start address is refused, since its windows cannot be told",
           refused_call(lambda: role_outside_run(run_doc, "W", "libwz_capi_pico.so", 0x1000, 0xF000)))
    expect("a program that printed no rollup has no resident set by part",
           smaps_of("perf_probe usage peak_rss_kib=3100\n") is None)
    by_part = process_figures(Usage(1.0, 0.5, 4000, read_smaps), Usage(0.25, 0.125, 6000, read_smaps))
    expect("a cell's resident set by part is its two processes' sum, beside its peak",
           by_part["smaps_library_kib"] == 2112 and by_part["smaps_rollup_rss_kib"] == 6000
           and by_part["smaps_libc_kib"] == 0 and by_part["rss_kib"] == 10000
           and by_part["smaps_client"] is read_smaps)
    expect("every figure of the resident set by part is a figure the summary knows, and lower is better",
           set(numbers(by_part)) - set(numbers(figs)) == set(SMAPS_FIGURES)
           and all(METRICS[n] == "lower" for n in SMAPS_FIGURES))
    expect("a side that printed no resident set by part leaves every such figure out",
           not any(n.startswith("smaps_") for n in process_figures(Usage(1.0, 0.5, 4000, read_smaps), server)))
    expect("a lost cell's last words are not its resident set by part",
           last_words(smaps_text) == "perf_probe sub received=500")
    mapped = ("perf_probe map region stage=start start=10 size_kib=132 rss_kib=8 name=[heap]\n"
              "perf_probe map region stage=start start=20 size_kib=8 rss_kib=4 name=/r/lib-X/libwz_capi_pico.so\n"
              "perf_probe map part of=plan bytes=5242880 count=1 entry=5242880 basis=- name=the session's block\n"
              "perf_probe sub received=500\n"
              "perf_probe map region stage=open start=10 size_kib=132 rss_kib=12 name=[heap]\n"
              "perf_probe map region stage=open start=20 size_kib=8 rss_kib=4 name=/r/lib-X/libwz_capi_pico.so\n"
              "perf_probe map region stage=open start=30 size_kib=8192 rss_kib=16 name=\n"
              "perf_probe map region stage=open start=40 size_kib=8192 rss_kib=8 name=\n"
              "perf_probe map region stage=open start=50 size_kib=5120 rss_kib=100 name=\n"
              "perf_probe map part of=session bytes=4160000 count=10000 entry=416 basis=MAX_PENDING_QUERIES name=gets\n"
              "perf_probe map region stage=open start=60 siz")
    drawn = reserve_map(mapped)
    expect("a reservation is read by stage and by the library's parts, the most bytes first, a line cut short left out",
           drawn is not None and sorted(drawn["stages"]) == ["open", "start"]
           and [len(drawn["stages"][s]) for s in ("start", "open")] == [2, 5]
           and [p["name"] for p in drawn["parts"]] == ["the session's block", "gets"]
           and drawn["parts"][1]["count"] == 10000 and drawn["parts"][1]["basis"] == "MAX_PENDING_QUERIES", drawn)
    expect("a stage's mappings are read as what grew since the one before: the ones of a size together, the most "
           "reserved first, one that only took pages with no size",
           drawn is not None and mapping_growth(drawn["stages"]["start"], drawn["stages"]["open"])
           == [("anonymous", 2, 8192, 24), ("anonymous", 1, 5120, 100), ("heap", 1, 0, 4)]
           and mapping_growth([], []) == [])
    drawing = process_figures(Usage(1.0, 0.5, 4000), Usage(0.25, 0.125, 6000, reserved=drawn))
    expect("a cell keeps each side's reservation that was asked for, and no word of the one that was not",
           drawing.get("reserve_map_server") is drawn and "reserve_map_client" not in drawing
           and numbers(drawing) == numbers(process_figures(Usage(1.0, 0.5, 4000), Usage(0.25, 0.125, 6000))))
    drawn_cells = [{"arm": "X", "transport": "tcp", "batching": False, "workload": "thr", "size": size, "rep": 1,
                    "status": "measured", "figures": drawing} for size in (8, 64)]
    told = reserve_map_lines(drawn_cells)
    expect("the report says what an arm's reservation is made of once for a transport, and nothing where no run asked",
           [line for line in told if line.startswith("reserved by mapping: ")]
           == ["reserved by mapping: X tcp server (listening), thr of 8 bytes"]
           and any("open: 21644 KiB reserved, 140 KiB resident" in line for line in told)
           and any("10000 x 416 B  gets (MAX_PENDING_QUERIES)" in line for line in told)
           and reserve_map_lines([{**drawn_cells[0], "figures": {}}]) == []
           and reserve_map_lines([{**drawn_cells[0], "status": "lost", "figures": {}}]) == []
           and reserve_map("perf_probe usage peak_rss_kib=3100\n") is None, told)
    expect("what a program said last is read past its reservation", last_words(mapped) == "perf_probe sub received=500")
    started, control, held = started_peak_rss()
    expect("control: the maxrss of a reaped child carries the resident set of the runner that started it",
           control >= held)
    expect("the peak RSS read of a started program is its own, not its runner's",
           started.rss_kib is not None and CHILD_MIB << 10 <= started.rss_kib < held)
    expect("no round trip counted is a lost cell",
           lost(lambda: rtt_figures(dict(ping, round_trips="0"), pong, client, server)))

    pub = {"sent": "1000", "failed": "0", "elapsed_ns": "4000000000", "cpu_ns": "2000000", "start_ns": "10",
           "end_ns": "40"}
    sub = fields(sub_text, "sub", SUB_KEYS)
    tfigs = thr_figures(pub, sub, client, server)
    expect("throughput is what the window delivered over its length",
           tfigs["msgs_per_s"] == 250.0 and tfigs["bytes_per_s"] == 16000.0 and tfigs["offered_msgs_per_s"] == 250.0)
    expect("CPU per message is each side's over its own count, summed",
           tfigs["cpu_ns_per_msg_pub"] == 2000.0 and tfigs["cpu_ns_per_msg_sub"] == 2000.0
           and tfigs["cpu_ns_per_msg"] == 4000.0)
    expect("a window that began before the publisher's loop is no rate",
           lost(lambda: thr_figures(dict(pub, start_ns="25"), sub, client, server)))
    expect("a window that ended after the publisher's loop is no rate",
           lost(lambda: thr_figures(dict(pub, end_ns="29"), sub, client, server)))
    expect("nothing delivered is a lost cell",
           lost(lambda: thr_figures(pub, dict(sub, received="0"), client, server)))
    # Delivery: the publisher's count against what the subscriber had been handed at its end marker.
    whole = {"pub_sent": "1000", "received_before_end": "1000"}
    expect("every put delivered on a reliable stream is no loss, and the figure says none was missed",
           delivery("tcp", pub, whole) == 0 and delivery("program", pub, whole) == 0)
    expect("a put that answered success and was not delivered loses a cell of a reliable stream",
           lost(lambda: delivery("tcp", pub, dict(whole, received_before_end="900")))
           and lost(lambda: delivery("program", pub, dict(whole, received_before_end="900"))))
    expect("more delivered than put loses a cell of a reliable stream too",
           lost(lambda: delivery("tcp", pub, dict(whole, received_before_end="1001"))))
    expect("an end marker that never came loses a cell of a reliable stream, and is no figure on datagrams",
           lost(lambda: delivery("tcp", pub, None)) and delivery("udp", pub, None) is None
           and delivery("multicast", pub, None) is None)
    expect("on datagrams what did not arrive is a figure, not a loss",
           delivery("multicast", pub, dict(whole, received_before_end="900")) == 100
           and delivery("udp", pub, dict(whole, received_before_end="990")) == 10)
    expect("a marker that carries another count than the publisher's is a lost cell on any transport",
           lost(lambda: delivery("multicast", pub, dict(whole, pub_sent="999")))
           and lost(lambda: delivery("tcp", pub, dict(whole, pub_sent="999"))))

    def undelivered(call) -> bool:
        try:
            call()
        except Undelivered:
            return True
        except Lost:
            return False
        return False

    expect("a reliable stream's loss of puts it answered success for is told apart from a count it cannot have",
           undelivered(lambda: delivery("tcp", pub, dict(whole, received_before_end="900")))
           and undelivered(lambda: delivery("tcp", pub, None))
           and not undelivered(lambda: delivery("tcp", pub, dict(whole, received_before_end="1001")))
           and not undelivered(lambda: delivery("tcp", pub, dict(whole, pub_sent="999"))))
    paced_put = {"sent": "9800", "failed": "0", "elapsed_ns": "10000000000"}
    expect("a paced run offered its rate when every put went out on time, near enough",
           offered_shortfall(paced_put, 1000.0, 10) is None
           and offered_shortfall(dict(paced_put, elapsed_ns="10100000000"), 1000.0, 10) is None)
    expect("a paced run that put too few, overran its loop or had a put fail did not offer its rate",
           "9700 put of 10000 offered" in (offered_shortfall(dict(paced_put, sent="9700"), 1000.0, 10) or "")
           and "the puts took 10.30 s of 10" in (offered_shortfall(dict(paced_put, elapsed_ns="10300000000"),
                                                                   1000.0, 10) or "")
           and "1 put(s) failed" in (offered_shortfall(dict(paced_put, failed="1"), 1000.0, 10) or ""))

    def paced_at(loses_above: float, refuses_above: float | None = None):
        asked: list[float] = []

        def paced(rate: float):
            asked.append(rate)
            if refuses_above is not None and rate > refuses_above:
                raise NotOffered("not offered")
            if rate > loses_above:
                raise Undelivered("lost")
            return {"msgs_per_s": rate}, 0.0
        return paced, asked

    paced, asked = paced_at(1_000_000.0)
    rate, found, log = no_drop_rate(paced, 1_150_000.0, 1_100_000.0)
    expect("the search reads the highest rate delivered whole to its resolution, in bounded runs",
           rate is not None and 1_000_000.0 * (1 - RESOLUTION) <= rate <= 1_000_000.0
           and found == ({"msgs_per_s": rate}, 0.0) and len(asked) == len(log) <= SEARCH_MAX_RUNS
           and asked[0] == 1_100_000.0 * (1 - RESOLUTION))
    paced, asked = paced_at(1_000_000.0, 900_000.0)
    rate, found, log = no_drop_rate(paced, 1_150_000.0, 1_100_000.0)
    expect("a rate the library could not offer fails as a lost one does",
           rate is not None and 900_000.0 * (1 - RESOLUTION) <= rate <= 900_000.0
           and any("not offered" in line for line in log))
    paced, asked = paced_at(500_000.0)
    rate, found, log = no_drop_rate(paced, 1_000_000.0, 0.0)
    expect("a run whose subscriber was handed nothing is searched down from what it offered",
           asked[0] == 1_000_000.0 * (1 - RESOLUTION) and rate is not None
           and 500_000.0 * (1 - RESOLUTION) <= rate <= 500_000.0)
    paced, asked = paced_at(1_000.0)
    rate, found, log = no_drop_rate(paced, 1_150_000.0, 1_100_000.0)
    expect("a reference that loses at every rate down to the floor has no rate",
           rate is None and found is None and min(asked) >= 1_100_000.0 * SEARCH_FLOOR_SHARE
           and len(asked) <= SEARCH_MAX_RUNS)

    def busy_host(rate: float):
        raise Disturbed(f"busy at {rate:.0f}")

    def search_disturbed() -> bool:
        try:
            no_drop_rate(busy_host, 2_000.0, 1_000.0)
        except Disturbed:
            return True
        return False

    expect("a disturbed run ends the search, never a failed rate", search_disturbed())
    expect("a timed run stands only on quiet CPUs, a traced run on any",
           run_stands(FOREIGN_LIMIT, False) and not run_stands(FOREIGN_LIMIT * 2 + 0.01, False)
           and run_stands(0.9, True) and run_stands(0.0, True))
    expect("only an untraced reference is searched to its no-drop rate",
           all(searches_no_drop(a, False) for a in REFERENCE_ARMS)
           and not any(searches_no_drop(a, True) for a in REFERENCE_ARMS)
           and not searches_no_drop("W", False))
    expect("a run under any tracer is traced, one under none is measured, and only a record of none is judged",
           all(under_tracer(argparse.Namespace(trace_text=t, fault_trace=f, heap_shim=h)) == bool(t or f or h)
               for t in ("", "d") for f in ("", "d") for h in ("", "s.so"))
           and traced_record({"fault_trace": True}) and traced_record({"text_trace": True})
           and traced_record({"heap_count": True})
           and not traced_record({})
           and not traced_record({"text_trace": False, "fault_trace": False, "heap_count": False}))

    two_cores = cpu_layout.Topology(tuple(cpu_layout.Core(cpus, 0, 0, 0, None, None) for cpus in ((0, 2), (1, 3))),
                                    frozenset(range(4)), "m")

    def sides(trace_text: str, client: str = "", fault_trace: str = "") -> str:
        try:
            layout = side_layout(argparse.Namespace(client_cpus=client, server_cpus="", trace_text=trace_text,
                                                    fault_trace=fault_trace, heap_shim=""), two_cores)
        except cpu_layout.Refused:
            return "refused"
        return f"{layout.spec('client')} {layout.spec('server')}"

    expect("a host of two cores has none apart for each side: a trace of the text runs both on every CPU, and a run "
           "that is timed, one traced otherwise and one whose CPUs are named are refused",
           [sides("d"), sides(""), sides("", fault_trace="d"), sides("d", client="1")]
           == ["0-3 0-3", "refused", "refused", "refused"])

    def traced_cell(workload: str, status: str, lost: int | None, arm: str = "W") -> dict:
        figures = {} if lost is None else {"lost": lost}
        return {"rep": 1, "arm": arm, "transport": "udp", "batching": True, "workload": workload, "size": 8,
                "status": status, "figures": figures}

    expect("a traced round trip cell whose ping gave up its round trips, or brought none back, is named; one that "
           "lost no more than a tenth of its pings, a throughput cell and a cell not applicable are not",
           traced_unfinished([traced_cell("rtt", "measured", 51), traced_cell("rtt", "lost", None, "X"),
                              traced_cell("rtt", "measured", 50), traced_cell("rtt", "measured", 0),
                              traced_cell("thr", "lost", None), traced_cell("rtt", "not-applicable", None)], 500)
           == ["r1 W udp batching=on 8 B", "r1 X udp batching=on 8 B"])
    shimmed = argparse.Namespace(heap_shim="/b/heap_peak.so", heap_sites=False)
    expect("a probe of a run with the heap shim preloads it and counts beside its output, and one without adds "
           "nothing",
           probe_env(shimmed, pathlib.Path("/r"), "r1-W-tcp", "ping")
           == {"LD_PRELOAD": "/b/heap_peak.so", "HEAP_PEAK_FILE": "/r/r1-W-tcp.ping.heap"}
           and probe_env(argparse.Namespace(heap_shim="", heap_sites=False), pathlib.Path("/r"), "r1-W-tcp", "ping")
           == {})
    expect("a probe of a run that asks for the sites writes them beside its output, named in the arms' libraries",
           probe_env(argparse.Namespace(heap_shim="/b/heap_peak.so", heap_sites=True), pathlib.Path("/r"),
                     "r1-W-tcp-n-rtt-8", "ping")
           == {"LD_PRELOAD": "/b/heap_peak.so", "HEAP_PEAK_FILE": "/r/r1-W-tcp-n-rtt-8.ping.heap",
               "HEAP_SITES_FILE": "/r/r1-W-tcp-n-rtt-8.ping.sites",
               "HEAP_SITES_OBJECTS": "libwz_capi_pico:libzenohpico"}
           and SITES_NAME.fullmatch("r1-W-tcp-n-rtt-8.ping.sites")["transport"] == "tcp"
           and SITES_NAME.fullmatch("r2-P-multicast-b-thr-64-paced100.sub.sites")["arm"] == "P"
           and SITES_NAME.fullmatch("r1-W-tcp-n-rtt-8.ping.heap") is None)
    with tempfile.TemporaryDirectory(prefix="perf-matrix-heap-shim-") as shim_work:
        shim_exit, shim_said = heap_shim_test(pathlib.Path(shim_work))
    expect("the heap shim names a block by the calls under way, the allocating call innermost, and never by a "
           "call that returned before it (heap_peak_test.c)", shim_exit == 0, shim_said)
    expect("a run that names blocks by site reads arms built with frame pointers and no others, and arms built so "
           "are read by that run alone",
           frame_pointer_refusal({"frame_pointers": True}, True) is None
           and frame_pointer_refusal({"frame_pointers": False}, False) is None
           and frame_pointer_refusal({}, False) is None and frame_pointer_refusal(None, False) is None
           and frame_pointer_refusal({"frame_pointers": False}, True) is not None
           and frame_pointer_refusal({}, True) is not None and frame_pointer_refusal(None, True) is not None
           and frame_pointer_refusal({"frame_pointers": "yes"}, True) is not None
           and frame_pointer_refusal({"frame_pointers": True}, False) is not None)
    kept_env = frame_pointer_env({"CARGO_ENCODED_RUSTFLAGS": "-C\x1fopt-level=s", "CFLAGS": "-ffile-prefix-map=/a=/b"})
    expect("a build with frame pointers asks rustc and the C compiler for them after the flags it was given",
           kept_env["CARGO_ENCODED_RUSTFLAGS"].split("\x1f") == ["-C", "opt-level=s", *FRAME_POINTER_RUSTFLAGS]
           and kept_env["CFLAGS"].split() == ["-ffile-prefix-map=/a=/b", *FRAME_POINTER_CFLAGS]
           and kept_env["CXXFLAGS"].split() == list(FRAME_POINTER_CFLAGS),
           kept_env)
    compare_text = (ROOT / "scripts" / "pico-compare.sh").read_text(encoding="utf-8")
    heap_count = compare_text[compare_text.index("perf_heap_count() {"):]
    heap_count = heap_count[:heap_count.index("\n}\n")]
    expect("a heap-count run with sites builds the arms with frame pointers in a directory of their own, not laid "
           "out, and the shim with them",
           'dir="$out/perf-sites"' in heap_count and "perf_frame_pointers=1" in heap_count
           and 'bench_build_locked perf_build "$dir"' in heap_count
           and "cc -O2 -fno-omit-frame-pointer -shared -fPIC" in heap_count
           and "kept=(--frame-pointers)" in compare_text and "kept=(-fno-omit-frame-pointer)" in compare_text,
           heap_count)
    sites_text = ("a 1000 4096 40,210,300\n"
                  "a 2000 2048 40,300\n"
                  "a 3000 1024 \n"
                  "f 2000\n"
                  "a 4000 8192 40,210,300\n"
                  "a 50\n"
                  "m\n"
                  "a 5000 9999 40\n")
    held = held_sites(sites_text)
    expect("the blocks a role held at its mark are those obtained and not given back before it, a cut line unread",
           held is not None
           and sorted(held) == [(1024, []), (4096, [0x40, 0x210, 0x300]), (8192, [0x40, 0x210, 0x300])]
           and held_sites("a 1000 4096 40\n") is None)
    site_symbols = [(0x30, 0x20, "<wz_cdylib_runtime::c_heap::CHeap as core::alloc::global::GlobalAlloc>::alloc"),
                    (0x200, 0x20, "wz_session_core::table::Rows::open"), (0x2f0, 0x20, "z_open")]
    expect("a site is named past the allocator's own frames, innermost first, and a frame in no function is left out",
           site_of([0x40, 0x210, 0x300], site_symbols) == "wz_session_core::table::Rows::open < z_open"
           and site_of([0x40], site_symbols).endswith("::alloc") and site_of([0x500], site_symbols) == "unnamed"
           and site_of([], site_symbols) == "unnamed")
    expect("a site's name keeps its path and its types' kinds, and leaves out what each instantiation repeats",
           short_name("<wz::SessionTables<a::CoopRows<b::Pico>, c::OnUse>>::declare")
           == "<wz::SessionTables<CoopRows<..>, OnUse>>::declare"
           and short_name("wz::lend_session::<a::IpLinks<b::X, c::Y>>") == "wz::lend_session::<IpLinks<..>>"
           and short_name("<a::SlotMap<k::WriteFilter, r::Row<x::OnUse>> as t::Table>::insert")
           == "<a::SlotMap<WriteFilter, Row<..>> as t::Table>::insert"
           and short_name("z_open") == "z_open" and short_name("wz::f<a::B") == "wz::f<B")
    expect("the blocks a role held are summed by site, the most bytes first",
           sites_report(held or [], list(reversed(site_symbols)))
           == [("wz_session_core::table::Rows::open < z_open", 12288, 2), ("unnamed", 1024, 1)])
    expect("the blocks of one size are named by every frame, the allocator's among them, and none of another size",
           whole_sites(held or [], list(reversed(site_symbols)), 4096)
           == [("<wz_cdylib_runtime::c_heap::CHeap as core::alloc::global::GlobalAlloc>::alloc"
                " < wz_session_core::table::Rows::open < z_open", 1)]
           and whole_sites(held or [], site_symbols, 1024) == [("unnamed", 1)]
           and whole_sites(held or [], site_symbols, 2048) == []
           and frame_names([0x40, 0x500, 0x2f0], site_symbols)
           == [site_symbols[0][2], "z_open"])
    expect("the reliable streams are transports of the matrix, and the drain outlasts the datagrams' wait",
           set(STREAM_TRANSPORTS) <= set(TRANSPORTS) and "multicast" not in STREAM_TRANSPORTS
           and "udp" not in STREAM_TRANSPORTS and DRAIN_S > MARK_WAIT_S > 0)
    expect("the subscriber's end-marker line is told apart from its window line and its last line",
           fields("perf_probe sub end pub_sent=5 received_before_end=5\n", "sub", SUB_KEYS) is None
           and fields("perf_probe sub end pub_sent=5 received_before_end=5\n", "sub", SUB_END_KEYS) is None
           and (fields("perf_probe sub end pub_sent=5 received_before_end=4\n", "sub", SUB_MARK_KEYS) or {})
           .get("received_before_end") == "4"
           and fields(sub_text, "sub", SUB_MARK_KEYS) is None)
    expect("every figure a cell carries says which way is better",
           set(numbers(figs)) | set(numbers(tfigs)) <= set(METRICS)
           and set(METRICS.values()) == {"lower", "higher"})

    expect("tcp and udp listen on one side and dial from the other",
           endpoint_args("tcp", 7447, "n") == (["-l", "tcp/127.0.0.1:7447"], ["-e", "tcp/127.0.0.1:7447", "-M"])
           and endpoint_args("udp", 7447, "n")[1] == ["-e", "udp/127.0.0.1:7447", "-M"])
    expect("both members of a group listen on it, and the client waits for no match there",
           endpoint_args("multicast", 7447, "n")[0] == endpoint_args("multicast", 7447, "n")[1]
           == ["-l", f"udp/{GROUP}:7447#iface=lo"])
    expect("the program transport names its stream on both sides",
           endpoint_args("program", 7447, "n") == (["-l", PROGRAM_LOCATOR, "-T", "n"],
                                                   ["-e", PROGRAM_LOCATOR, "-T", "n", "-M"]))
    expect("on every transport that carries declarations the client side alone waits for a match",
           all("-M" in endpoint_args(t, 1, "n")[1] and "-M" not in endpoint_args(t, 1, "n")[0]
               for t in ("tcp", "udp", "program")))
    expect("an unknown transport is refused", lost_value(lambda: endpoint_args("serial", 1, "n")))
    # A record whose udp build has no udp/ listener, and one whose udp build has it, as `reference` writes it.
    preset_absent = not_applicable(["os-host", "peer"])
    listening_absent = not_applicable(["os-host", "peer", UDP_LISTENER_FEATURE])
    expect("arm P has no program transport and arm W runs it from its own build",
           binary_name("P", "program", preset_absent) is None
           and binary_name("W", "program", preset_absent) == "perf_probe_Wapp"
           and binary_name("P", "tcp", preset_absent) == "perf_probe_P"
           and binary_name("W", "multicast", preset_absent) == "perf_probe_W")
    expect("arm P has no udp cell; arm W runs udp from its own build with the udp/ listener, and records a udp "
           "build without one as not applicable, saying why",
           binary_name("P", "udp", listening_absent) is None
           and binary_name("W", "udp", listening_absent) == "perf_probe_Wudp"
           and binary_name("W", "udp", preset_absent) is None
           and preset_absent[("W", "udp")] == W_UDP_WITHOUT_LISTENER
           and set(preset_absent) - set(listening_absent) == {("W", "udp")}
           and listening_absent == NOT_APPLICABLE)
    expect("every arm and transport has a program or a reason it has none",
           all(binary_name(a, t, absent) is not None or (a, t) in absent
               for absent in (preset_absent, listening_absent) for a in ARMS for t in TRANSPORTS))

    expect("a lost cell is named by what a program said before its usage line, the usage line when it said "
           "nothing else",
           last_words("perf_probe ping: unable to declare the stop publisher\nperf_probe usage peak_rss_kib=3296\n")
           == "perf_probe ping: unable to declare the stop publisher"
           and last_words("perf_probe usage peak_rss_kib=3296\n") == "perf_probe usage peak_rss_kib=3296"
           and last_words("\n") == "nothing")
    probe = PROBE_SOURCE.read_text(encoding="utf-8")
    stated = probe_session_limits(probe)
    holds = probe_role_holds(probe)
    expect("CONTROL: the roles' declarations are counted, and two of them hold more than one entity of a kind",
           set(holds) == set(PROBE_ROLES) and holds["pong"]["MAX_SUBSCRIPTIONS"] == 2
           and holds["ping"]["MAX_PUBLISHERS"] == 2 and holds["pong"]["MAX_DECLARED_KEYEXPRS"] == 3)
    expect("the probe states, against wz, at least what each role declares on its session at once",
           all(stated.get(limit, 0) >= count for role in holds.values() for limit, count in role.items()))
    expect("the probe hands those counts to its config before it opens, in its build against wz alone",
           probe_states_limits(probe)
           and not probe_states_limits(probe.replace(f"#ifdef {WZ_PROBE_SWITCH}\n    if (zp_config_insert",
                                                     "    if (zp_config_insert")))
    expect("a statement that is no NAME=count, or none, is refused",
           lost_value(lambda: probe_session_limits(f'#define {PROBE_LIMITS_MACRO} "MAX_PUBLISHERS"\n'))
           and lost_value(lambda: probe_session_limits("")))
    compare_script = (ROOT / "scripts" / "pico-compare.sh").read_text(encoding="utf-8")
    builds = probe_builds(compare_script)
    wz_probes = probe_builds(compare_script, "perf_wz_probes")
    expect("every wz probe is built with the switch and zext.h, and the reference's without the switch",
           set(builds) == {"P", '"$as"', '"${as}app"', '"${as}udp"'}
           and all(f"-D{WZ_PROBE_SWITCH}" in builds[arm] and '-I"$include"' in builds[arm]
                   for arm in ('"$as"', '"${as}app"', '"${as}udp"'))
           and f"-D{WZ_PROBE_SWITCH}" not in builds["P"]
           and wz_probes == {"W": '"$zext_include"', '"$as"': '"$tree_include"'}
           and probe_builds(compare_script, "perf_wz_probes", '"$stage"')
           == {"W": '"$tree_include"'},
           (builds, wz_probes))
    windows = (HERE / "windows" / "perf_matrix.ps1").read_text(encoding="utf-8").splitlines()
    windows_arms = {arm: [line for line in windows if f"@{{ Arm = '{arm}';" in line] for arm in ("P", "W", "Wudp")}
    expect("the Windows matrix builds arm W's probes (its udp build's too) with the switch and the reference's "
           "without it",
           all(len(found) == 1 for found in windows_arms.values())
           and all(f"/D{WZ_PROBE_SWITCH}" in windows_arms[arm][0] for arm in ("W", "Wudp"))
           and f"/D{WZ_PROBE_SWITCH}" not in windows_arms["P"][0]
           and any("$cl + $arm.Defines" in line for line in windows))
    windows_base = {arm: [line for line in windows if f"@{{ Arm = '{arm}';" in line] for arm in ("B", "Budp")}
    expect("the Windows matrix builds the probes of the package before with the switch, each in a directory of "
           "its own, holds what it built to the plan's digest and runs the arms the plan names",
           all(len(found) == 1 and f"/D{WZ_PROBE_SWITCH}" in found[0] for found in windows_base.values())
           and "$script:BaseBinDir" in windows_base["B"][0] and "$script:BaseUdpBinDir" in windows_base["Budp"][0]
           and any("$arms = @($script:PlanDoc.arms)" in line for line in windows)
           and any("$built -ne $script:PlanDoc.base_package.sha256" in line for line in windows)
           and any("$script:PlanDoc.base_package 'the package before'" in line for line in windows)
           and any("$script:PlanDoc.base_udp_package 'the udp package before'" in line for line in windows))

    expect("the Windows runner reads the plan this module writes and every rule of its search",
           any(f"'{WINDOWS_PLAN_SCHEMA}'" in line for line in windows)
           and all(any(f"$rules.{rule}" in line or f".no_drop.{rule}" in line for line in windows)
                   for rule in no_drop_rules()))
    expect("the Windows runner reads its host quiet and its sequential rule from the plan, and records both",
           all(any(f"$rules.{rule}" in line or f".sequential.{rule}" in line for line in windows)
               for rule in sequential_rules())
           and any("host_quiet = $hostQuiet" in line for line in windows)
           and any("$record['sequential'] = $script:PlanDoc.sequential" in line for line in windows))
    expect("the probe offers a rate when it is asked and says it on its publisher's line",
           "o.rate = strtod(optarg, NULL);" in probe and "rate=%.1f" in probe and "late_slots=%llu" in probe)

    built = json.dumps({"reason": "build-script-executed", "package_id": "path+file:///x#zenoh-pico-sys@1.0",
                        "out_dir": "/o/one"})
    other = json.dumps({"reason": "build-script-executed", "package_id": "path+file:///x#zenoh-pico-sys@1.0",
                        "out_dir": "/o/two"})
    unrelated = json.dumps({"reason": "build-script-executed", "package_id": "path+file:///x#wz-capi-pico@1.0",
                            "out_dir": "/o/three"})
    expect("the one pico header arm a build names is its include directory",
           pico_sys_include(["Compiling", built, unrelated, built]) == os.path.join("/o/one", "include"))
    expect("no pico header arm, or two, is refused",
           lost_value(lambda: pico_sys_include([unrelated]))
           and lost_value(lambda: pico_sys_include([built, other])))

    def cell(arm, status, rep, value):
        return {"arm": arm, "transport": "tcp", "batching": False, "workload": "thr", "size": 8, "rep": rep,
                "status": status, "figures": {"msgs_per_s": value} if status == "measured" else {}}

    rows = summarize([cell("P", "measured", 1, 100.0), cell("P", "measured", 2, 300.0),
                      cell("P", "measured", 3, 200.0), cell("W", "measured", 1, 400.0),
                      cell("W", "lost", 2, 0.0)])
    expect("a row holds each arm's median over its measured repetitions and its lost ones",
           len(rows) == 1 and rows[0]["arms"]["P"]["median"]["msgs_per_s"] == 200.0
           and rows[0]["arms"]["W"]["measured"] == 1 and rows[0]["arms"]["W"]["lost"] == 1)
    expect("W over P is the ratio of the medians", rows[0]["w_over_p"]["msgs_per_s"] == 2.0)
    only_w = summarize([cell("W", "measured", 1, 5.0),
                        {"arm": "P", "transport": "program", "batching": False, "workload": "thr", "size": 8,
                         "rep": 1, "status": "not-applicable", "figures": {}}])
    expect("a row with one arm measured has no ratio, and a cell not applicable says so",
           all(r["w_over_p"] == {} for r in only_w)
           and any(r["arms"].get("P", {}).get("not_applicable") for r in only_w))
    expect("the report names every figure of a row", any("msgs_per_s" in line for line in report_lines(rows)))

    stalled_pub = {"sent": "9", "failed": "0", "start_ns": "1000000000", "batch_cycles": "5",
                   "lost_match_ns": "3500000000", "matched_at_end": "0", "peers_at_end": "0"}
    sub_end = {"total": "40", "last_growth_ns": "3400000000", "peers": "0"}
    note = stall_note(stalled_pub, sub_end)
    expect("a publisher that lost its match put into nothing, and the note says when",
           note.startswith("the sending side lost the subscriber") and "from 2.50 s into its loop" in note
           and "last grew 2.40 s into" in note)
    kept = dict(stalled_pub, lost_match_ns="0", matched_at_end="1", peers_at_end="1")
    expect("a publisher that kept its subscriber points at the receiving side",
           stall_note(kept, sub_end).startswith("the publisher still matched its subscriber"))
    expect("without the subscriber's last line the note does not guess",
           stall_note(kept, None).startswith("which side stopped is not told"))
    expect("only a cell the host disturbed is run again",
           second_pass([{"status": "lost", "disturbed": True}, {"status": "lost"}, {"status": "measured"},
                        {"status": "not-applicable"}]) == [0])
    # The reference is the cost gate's own build, called by name from `cmd_reference`: a merge that
    # took the gate's file from one side dropped `pico_reference_tree` once, and every run after it
    # ended NOT-MEASURED with no static check saying why (2026-11-21, merge 32aae4911).
    # The build is asked for under the gate's rule, so a builder that no longer takes the rule's
    # environment would build a library the gate never measured.
    import capability_cost_gate as cost
    expect("the cost gate still builds the reference this matrix links, under its build rule",
           all(callable(getattr(cost, name, None))
               for name in ("pico_reference_tree", "refused_switches", "build_env"))
           and "env" in inspect.signature(cost.pico_reference_tree).parameters)
    # Arm W is built by the plan of the size case of its form, and the reference by the gate's rule for it.
    expect("the cost gate still plans a case's build and the reference of its linker arguments",
           all(callable(getattr(cost, name, None)) for name in ("case_build", "reference_build"))
           and {"link", "cflags"} <= set(inspect.signature(cost.pico_reference_tree).parameters))
    cases = {case.id: case for case in cost.CASES}
    expect("each form of arm W is built as a size case of the pico ABI of that form",
           all(SHAPE_CASES[key] in cases and cases[SHAPE_CASES[key]].package == "wz-capi-pico"
               for key in SHAPE_CASES)
           and cases[SHAPE_CASES[("coop", "nostd")]].profile
           == cost.capi_library_build.profile_of(cases[SHAPE_CASES[("coop", "nostd")]].image)
           and cost.NOSTD_CONFIG in cases[SHAPE_CASES[("coop", "nostd")]].cargo_configs
           and cost.DISCARD_UNWIND_CONFIG in cases[SHAPE_CASES[("coop", "nostd")]].cargo_configs
           and set(SHAPE_CASES) == {("coop", "nostd")})
    bare = bench_case("W", "coop", "nostd", ["os-host", "link-udp"], level="")
    expect("arm W's case is its form's case with the bench's features",
           bare.features == "os-host,link-udp" and bare.profile == cases["pico-client-coop-nostd"].profile
           and bare.cargo_configs == cases["pico-client-coop-nostd"].cargo_configs and bare.id == "perf-W"
           and shape_name("coop", "nostd") == "pico-client-coop-nostd")
    import elf_facts

    with tempfile.TemporaryDirectory() as scratch:
        unlaid_lib, laid_lib, absent_lib = (pathlib.Path(scratch) / name
                                            for name in ("unlaid.so", "laid.so", "absent.so"))
        text_part = (".text", elf_facts.SHT_PROGBITS, b"\x90" * 16, None)
        unlaid_lib.write_bytes(elf_facts.build_elf([text_part]))
        laid_lib.write_bytes(elf_facts.build_elf([text_part, (RUN_TEXT_SECTION, elf_facts.SHT_PROGBITS, b"\x90" * 8,
                                                              None)]))
        expect("an arm's first link is a link no list laid out: one that holds the section a list lays a run out in, "
               "or one that does not read, is refused, and the preset arm asks for none unless told",
               first_link_refusal(unlaid_lib) == "" and RUN_TEXT_SECTION in first_link_refusal(laid_lib)
               and "(8 B)" in first_link_refusal(laid_lib) and first_link_refusal(absent_lib) != ""
               and inspect.signature(cmd_preset_arm).parameters["first"].default is False
               and inspect.signature(cmd_wz_arm).parameters["first"].default is False)
    expect("the preset arm's record names its first link and the capabilities turned on, both when it has both",
           preset_arm_words("S", (), False) == "(the size gate's S)"
           and preset_arm_words("S", (), True) == "(the size gate's S, its first link, no run laid out)"
           and preset_arm_words("S", ("a", "b"), True)
           == "(the size gate's S, its first link, no run laid out), capabilities turned on over the preset: a,b")
    levels = cost.capi_library_build.LEVELS
    moved_to = next(name for name, level in levels.items() if level.profile != bare.profile)
    moved = bench_case("W", "coop", "nostd", ["os-host", "link-udp"], level=moved_to)
    expect("a run that names a level builds arm W at it, in a directory of its own; one that names no level "
           "builds the form's, and a name that is no level is refused",
           moved.profile == levels[moved_to].profile and moved.cargo_configs == bare.cargo_configs
           and moved.features == bare.features and moved.image == bare.image
           and cost.case_target(moved) != cost.case_target(bare)
           and bench_level("") is None and bench_level(moved_to) == moved_to
           and refused_call(lambda: bench_level("fast")))
    expect("a form no size case builds is refused, the engine the pico ABI no longer has among them",
           refused_call(lambda: bench_case("W", "tokio", "std", []))
           and refused_call(lambda: bench_case("W", "tokio", "nostd", []))
           and refused_call(lambda: bench_case("W", "coop", "std", [])))
    with contextlib.redirect_stdout(io.StringIO()) as said:
        not_pico = cmd_preset_arm(pathlib.Path("."), "zenoh-c", "nostd")
    expect("the parity's preset arm is built for an original of the pico ABI only, and refuses another unbuilt",
           not_pico == 2 and "no original built through the pico ABI" in said.getvalue())
    expect("--turn-on names each capability once, in its order; none is no list, and an empty or twice-named one "
           "is refused",
           turn_on_list("a,b") == ["a", "b"] and turn_on_list("") == []
           and refused_call(lambda: turn_on_list("a,,b")) and refused_call(lambda: turn_on_list("a,a"))
           and refused_call(lambda: turn_on_list(",")))
    # A packaging rule of the selftest's own: reading a real one runs cargo metadata.
    ship = cost.ShipRule(cost.SHIP_ARGS_DIR / "selftest.args", ())
    bare_plan = cost.case_build(bare, {}, "x86_64-unknown-linux-gnu",
                                {"unix", 'target_os="linux"', 'target_env="gnu"', 'target_family="unix"'},
                                limits={}, ship=ship)
    expect("arm W is built as the pico C library crate, the bench's features through the ABI",
           bare_plan.cmd[4:6] == ("-p", "wz-capi-pico-lib")
           and bare_plan.cmd[-1] == "abi/os-host,abi/link-udp"
           and bare_plan.lib.name == "libwz_capi_pico.so"
           and built_as(bare) == "-p wz-capi-pico-lib --features abi/os-host,abi/link-udp")
    nostd_reference = cost.reference_build(bare_plan.link_args)
    expect("the reference of arm W without std is compiled without unwind tables and linked as arm W is",
           set(cost.capi_library_build.no_unwind_cflags()) <= set(nostd_reference[1])
           and cost.PACKED_RELOCS_LINK in nostd_reference[0] and cost.GNU_LD in nostd_reference[0])
    # -- the standard library ---------------------------------------------------------------------------
    expect("a run builds the standard library it is told, else the one form of the package",
           bench_stdlib("std", ("nostd",)) == "std" and bench_stdlib("", ("nostd",)) == "nostd"
           and bench_stdlib("", ("std",)) == "std")
    expect("a name that is no standard library, or a package of two forms with none named, is refused",
           refused_call(lambda: bench_stdlib("alloc", ("nostd",)))
           and refused_call(lambda: bench_stdlib("", ("std", "nostd")))
           and refused_call(lambda: bench_stdlib("", ())))
    expect("a run's standard library is the one its build's record states, and nothing else",
           run_stdlib({"wz_stdlib": "nostd"}) == "nostd" and run_stdlib({}) is None
           and run_stdlib({"wz_stdlib": "alloc"}) is None)
    expect("a reading that names no standard library is of a library with std; one that names another is refused",
           stdlib_named({}, "r") == "std" and stdlib_named({"stdlib": "nostd"}, "r") == "nostd"
           and refused_call(lambda: stdlib_named({"stdlib": "alloc"}, "r")))
    import pico_windows_package as pwp
    import wz_config
    expect("the build a run names is the preset a bench against zenoh-pico builds",
           PRESETS == (wz_config.PICO_BENCH_ORIGINAL,))
    expect("the standard libraries a run names are the ones a bench builds, and a package states one of them",
           STDLIBS == wz_config.PICO_STDLIBS and set(pwp.STDLIBS) <= set(STDLIBS)
           and set(pwp.RELEASE_STDLIBS) <= set(pwp.STDLIBS))
    limit_decl = {"limits": [{"id": "A", "kconfig": "WZ_LIMIT_A", "range": [1, 64]},
                             {"id": "B", "kconfig": "WZ_LIMIT_B"}]}
    expect("PICO_CMP_WZ_LIMITS states each declared limit once, by its id, as the variable its build reads; none "
           "is no limit",
           asked_limits("A=8, B=3", limit_decl) == {"WZ_LIMIT_A": "8", "WZ_LIMIT_B": "3"}
           and asked_limits("", limit_decl) == {} and asked_limits(" ", limit_decl) == {})
    expect("PICO_CMP_WZ_LIMITS refuses a word that is no ID=value of a declared limit, a value outside the limit's "
           "range or no whole number, a limit named twice and an empty word",
           all(refused_call(lambda text=text: asked_limits(text, limit_decl))
               for text in ("A", "C=1", "WZ_LIMIT_A=8", "A=0", "A=65", "A=x", "A=-1", "A=1,A=2", "A=8,", ",")))
    expect("the batch counts of a link's rings and buffers are limits a run may state",
           asked_limits("LINK_TX_BATCHES=8,LINK_RX_BATCHES=8", wz_config.load_decl())
           == {"WZ_LIMIT_LINK_TX_BATCHES": "8", "WZ_LIMIT_LINK_RX_BATCHES": "8"})
    # The fault this door closes: a value in the shell's environment never reached an arm's build, whose
    # environment takes the preset's alone, so a run built the preset and named another value.
    limit_preset = {"WZ_LIMIT_A": "1", "WZ_POLICY_P": "on"}
    limit_stated = arm_limits(limit_preset, {"WZ_LIMIT_A": "8"})
    expect("a stated limit replaces the preset's value of it and leaves the rest of the preset, and the build's "
           "environment carries it though the shell's limits are dropped",
           limit_stated == {"WZ_LIMIT_A": "8", "WZ_POLICY_P": "on"}
           and cost.limit_env({"WZ_LIMIT_A": "1", "WZ_LIMIT_B": "5", "PATH": "/bin"}, limit_stated)
           == {"PATH": "/bin", "WZ_LIMIT_A": "8", "WZ_POLICY_P": "on"})
    expect("a build environment that does not carry a stated limit at its value is named, and one that does is not",
           limits_not_taken({"WZ_LIMIT_A": "1"}, {"WZ_LIMIT_A": "8", "WZ_LIMIT_B": "3"})
           == ["WZ_LIMIT_A=8", "WZ_LIMIT_B=3"]
           and limits_not_taken({"WZ_LIMIT_A": "8"}, {"WZ_LIMIT_A": "8"}) == []
           and refused_call(lambda: refuse_untaken("W", {}, {"WZ_LIMIT_A": "8"})))
    expect("the preset arm's record line names the limits stated over the preset, and a line of none names none",
           preset_arm_words("pico-client-coop-nostd", (), False, "WZ_LIMIT_A=8").endswith(
               ", limits stated over the preset: WZ_LIMIT_A=8")
           and "limits stated" not in preset_arm_words("pico-client-coop-nostd", (), False))
    # -- arm X ------------------------------------------------------------------------------------------
    expect("arm X runs every transport but the program's, from a probe of its own, whatever arm W's build is",
           all(binary_name("X", "udp", absent) == "perf_probe_X" and binary_name("X", "tcp", absent) == "perf_probe_X"
               and binary_name("X", "program", absent) is None for absent in (preset_absent, listening_absent)))
    expect("the udp/ listener arm W's udp cells are read from is a feature of wz-capi-pico",
           UDP_LISTENER_FEATURE in wz_config.manifest_features(wz_config.MANIFESTS["pico"]))
    expect("a run measures arm X only when its record says it was built",
           run_arms({"status": "built"}) == ("P", "W", "X")
           and run_arms({"status": "not-measured", "why": "unset"}) == ("P", "W") and run_arms({}) == ("P", "W"))
    expect("arm X with a reason is a record of that reason, never a build",
           external_record({}, "unset") == {"status": "not-measured", "why": "unset"})

    def narrowed(arms: tuple[str, ...], asked: list[str], tracing: bool) -> tuple[str, ...] | None:
        try:
            return traced_arms(arms, asked, tracing)
        except Refused:
            return None
    expect("a traced run narrows to the arms it names, a run named none reads every arm, and a measured run that "
           "names arms or a run that names an arm it does not build is refused",
           narrowed(("P", "W", "X"), ["W"], True) == ("W",) and narrowed(("P", "W"), [], False) == ("P", "W")
           and narrowed(("P", "W"), [], True) == ("P", "W") and narrowed(("P", "W"), ["W"], False) is None
           and narrowed(("P", "W"), ["X"], True) is None and narrowed(("P", "W"), ["W", "Q"], True) is None)
    expect("each wz arm's list is keyed by the transports of its own cells, the traced run and the probe's source, "
           "so a list is not taken for another arm's, another trace's or another probe's",
           len({tuple(trace_words(arm, b"probe")) for arm in LAID_ARMS}) == len(LAID_ARMS)
           and trace_words("W", b"probe") != trace_words("W", b"probe, changed")
           and trace_words("W", b"probe") == trace_words("W", b"probe")
           and TRACE_TOOL_WORD in trace_words("W", b"probe")
           and all(binary_name("W", transport, {}) == f"perf_probe_{arm}" for arm in LAID_ARMS
                   for transport in LAID_ARMS[arm]))
    profiles = [pathlib.Path(name) for name in ("r1-W-tcp-b-rtt-8.ping.11", "r1-W-udp-n-thr-64.pub.12",
                                                "r1-W-multicast-b-thr-8.sub.13", "r1-W-program-n-rtt-8.pong.14",
                                                "notes.txt")]
    expect("an arm is laid out by the profiles of its own transports' cells alone",
           [p.name for p in arm_traces(profiles, LAID_ARMS["W"])] == ["r1-W-multicast-b-thr-8.sub.13",
                                                                       "r1-W-tcp-b-rtt-8.ping.11"]
           and [p.name for p in arm_traces(profiles, LAID_ARMS["Wudp"])] == ["r1-W-udp-n-thr-64.pub.12"]
           and [p.name for p in arm_traces(profiles, LAID_ARMS["Wapp"])] == ["r1-W-program-n-rtt-8.pong.14"])
    with tempfile.TemporaryDirectory() as scratch:
        out, store = pathlib.Path(scratch) / "perf", pathlib.Path(scratch) / "store"
        with contextlib.redirect_stdout(io.StringIO()):
            unlinked = cmd_lay_out(out, store, "", "")
            refused_second = second_link(out, "W", pathlib.Path(scratch) / "libwz_capi_pico.so",
                                         pathlib.Path(scratch) / "list.ld")
        kept = {}
        for arm in LAID_ARMS:
            first_dir(out, arm).mkdir(parents=True)
            (first_dir(out, arm) / "libwz_capi_pico.so").write_bytes(f"first link of {arm}".encode())
            key = run_text.plan_key(f"first link of {arm}".encode(), trace_words(arm, PROBE_SOURCE.read_bytes()))
            kept[arm] = f"list kept for {arm}\n"
            (store / f"{key}.ld").parent.mkdir(parents=True, exist_ok=True)
            (store / f"{key}.ld").write_text(kept[arm], encoding="utf-8")
        with contextlib.redirect_stdout(io.StringIO()):
            hit = cmd_lay_out(out, store, "", "")
        said = json.loads((out / "run-text.json").read_text(encoding="utf-8")) if hit == 0 else {}
        expect("a run lays out no arm before its first links are there, and a library whose list is kept under its "
               "key takes that list and is not traced again",
               unlinked == 2 and refused_second == 2 and hit == 0
               and all(laid_list(out, arm).read_text(encoding="utf-8") == kept[arm] for arm in LAID_ARMS)
               and said.get("layout") == "own"
               and all(said["arms"][arm]["traced"] is False for arm in LAID_ARMS)
               and not any(out.glob("trace-*")))
        # Arm X, a deployment's first link: refused without a record of a built arm, and laid out by the list
        # kept under its key, made of the library, the trace and the config.h its probe was compiled against.
        built = {"status": "built", "library": str(pathlib.Path(scratch) / "libx.so"), "config_h_sha256": "c1"}
        with contextlib.redirect_stdout(io.StringIO()):
            no_record = cmd_lay_out_external(out, store, "", "")
            (out / "external.json").write_text(json.dumps({"status": "not-measured", "why": "unset"}),
                                               encoding="utf-8")
            not_built = cmd_lay_out_external(out, store, "", "")
            (out / "external.json").write_text(json.dumps(built), encoding="utf-8")
            unread = cmd_lay_out_external(out, store, "", "")
            pathlib.Path(built["library"]).write_bytes(b"first link of X")
            x_key = run_text.plan_key(b"first link of X", external_trace_words(built, PROBE_SOURCE.read_bytes()))
            (store / f"{x_key}.ld").write_text("list kept for X\n", encoding="utf-8")
            x_hit = cmd_lay_out_external(out, store, "", "")
        x_said = json.loads((out / "run-text-X.json").read_text(encoding="utf-8")) if x_hit == 0 else {}
        expect("arm X is laid out only once its record says it was built and its library is there, and then by the "
               "list kept under its key, with no trace",
               no_record == 2 and not_built == 2 and unread == 2 and x_hit == 0
               and laid_list(out, "X").read_text(encoding="utf-8") == "list kept for X\n"
               and x_said == {"layout": "own", "arms": {"X": {"key": x_key, "traced": False}}}
               and not any(out.glob("trace-*")))
        expect("arm X's list is keyed by the config.h its probe was compiled against too, and is not a wz arm's",
               external_trace_words(built, b"probe") != external_trace_words({**built, "config_h_sha256": "c2"},
                                                                            b"probe")
               and external_trace_words(built, b"probe") != external_trace_words(built, b"probe, changed")
               and all(external_trace_words(built, b"probe") != trace_words(arm, b"probe") for arm in LAID_ARMS)
               and all(binary_name("X", transport, {}) == "perf_probe_X" for transport in EXTERNAL_LAID_TRANSPORTS))
        with contextlib.redirect_stdout(io.StringIO()):
            unregistered = [cmd_package_include(out, ("--profile", name))
                            for name in ("no-such-profile", "../host-peer", "")]
            taken_name = out / "outside" / "host-peer.conf"
            taken_name.parent.mkdir()
            taken_name.write_bytes((wz_config.PROFILES / "host-peer.conf").read_bytes())
            outside = [cmd_package_include(out, ("--profile-file", str(path)))
                       for path in (taken_name, out / "outside" / "absent.conf")]
            no_reference = cmd_package_include(out, ("--profile", "host-peer"))
        expect("arm X's headers are a registered profile's or a profile file's alone, and over the reference's headers",
               unregistered == [2, 2, 2] and outside == [2, 2] and no_reference == 2
               and not (out / "include-X").exists())
        if wz_config.kconfiglib_module() is not None:
            kept = out / "outside" / "pkg-bench.conf"
            kept.write_bytes((wz_config.PROFILES / "host-peer.conf").read_bytes())
            (out / "include-P" / "zenoh-pico").mkdir(parents=True)
            (out / "include-P" / "zenoh-pico" / "config.h").write_text("/* the reference's */\n", encoding="utf-8")
            headers = []
            for named in (("--profile", "host-peer"), ("--profile-file", str(kept))):
                said = io.StringIO()
                with contextlib.redirect_stdout(said):
                    had = cmd_package_include(out, named)
                headers.append((had, (out / "include-X" / "zenoh-pico" / "config.h").read_bytes()))
            expect("a profile file gives arm X the headers the same lines registered give, and says its digest",
                   headers[0] == headers[1] and headers[0][0] == 0
                   and hashlib.sha256(kept.read_bytes()).hexdigest() in said.getvalue())
        expect("a build's features are read off its cargo arguments, none where they name none",
               cargo_named_features(["--no-default-features", "--features", "os-host,query"]) == ["os-host", "query"]
               and cargo_named_features(["--no-default-features"]) == [])
        (out / "sideways.json").write_text('{"layout": "sideways"}', encoding="utf-8")
        (out / "committed.json").write_text('{"layout": "committed", "why": "its tree\'s wz-arm links no first link"}',
                                            encoding="utf-8")
        expect("a side that wrote no record of its layout, or one of no layout this tree knows, has no plan of its own "
               "build, one an earlier tree wrote of the committed list keeps its why, and a side laid out by its own "
               "trace says so",
               side_layout(out / "none.json") == NO_LAYOUT_SAID and side_layout(out / "sideways.json") == NO_LAYOUT_SAID
               and side_layout(out / "committed.json")
               == {"layout": "none", "why": "its tree's wz-arm links no first link"}
               and side_layout(out / "run-text.json")["layout"] == "own")
        with contextlib.redirect_stdout(io.StringIO()), contextlib.redirect_stderr(io.StringIO()):
            pair_refused = cmd_pair_layout(out / "run-text.json", out / "committed.json", out / "pair-refused.json")
            pair_held = cmd_pair_layout(out / "run-text.json", out / "run-text.json", out / "pair-held.json")
        expect("pair-layout refuses a pair a side of which has no plan of its own build and writes no record of it, "
               "and writes the record of a pair whose sides both have one",
               pair_refused == 2 and not (out / "pair-refused.json").exists() and pair_held == 0
               and json.loads((out / "pair-held.json").read_text(encoding="utf-8"))["layout"] == "own")
    own_side = {"layout": "own", "arms": {}}
    lacking_side = {"layout": "none", "why": "this host has no valgrind, the trace's tool"}
    both = pair_layout(own_side, own_side)
    refusals = []
    for head_side, base_side in ((own_side, lacking_side), (lacking_side, own_side), (lacking_side, lacking_side)):
        try:
            refusals.append(f"held: {pair_layout(head_side, base_side)['layout']}")
        except Refused as no_pair:
            refusals.append(str(no_pair))
    expect("a pair reads both sides by the plans of their own builds, and is refused, naming each side that lacks one "
           "and why, when either has none",
           both["layout"] == "own" and both["used"] == {"head": "own", "base": "own"} and layout_refusal(both) == ""
           and "base side" in refusals[0] and "head side" not in refusals[0]
           and "head side" in refusals[1] and "base side" not in refusals[1]
           and "base side" in refusals[2] and "head side" in refusals[2]
           and all("valgrind" in refusal for refusal in refusals), refusals)
    expect("a run refuses a record of a layout other than the plans of the arms' own builds, a pair whose sides were "
           "read by different layouts or by another than the one its record names, and takes one tree's own layout",
           layout_refusal({"layout": "own", "used": {"head": "own", "base": "committed"}}) != ""
           and layout_refusal({"layout": "committed", "used": {"head": "committed", "base": "own"}}) != ""
           and layout_refusal({"layout": "own", "used": {"head": "committed", "base": "committed"}}) != ""
           and layout_refusal({"layout": "committed", "used": {"head": "committed", "base": "committed"}}) != ""
           and layout_refusal({"layout": "committed", "why": "no own"}) != ""
           and layout_refusal({"layout": "own", "used": {"head": "own"}}) != ""
           and layout_refusal("own") != "" and layout_refusal({"layout": "own", "arms": {}}) == "")
    expect("run-text-check reads no list by default: its words are LIBRARY and SCRIPT, and no other count stands",
           run_text_check_words(["lib.so", "plan.ld"]) == (pathlib.Path("lib.so"), pathlib.Path("plan.ld"))
           and run_text_check_words(["lib.so"]) is None and run_text_check_words([]) is None
           and run_text_check_words(["lib.so", "plan.ld", "more"]) is None)
    with tempfile.TemporaryDirectory() as scratch:
        base = pathlib.Path(scratch)
        (base / "inc" / "zenoh-pico").mkdir(parents=True)
        (base / "inc" / "zenoh-pico" / "config.h").write_text("#define Z_FEATURE_BATCHING 1\n", encoding="utf-8")
        (base / "libx.so").write_bytes(b"x")
        built = external_record({EXTERNAL_LIB: str(base / "libx.so"), EXTERNAL_INCLUDE: str(base / "inc")}, "")
        expect("a built arm X records its library and its config.h by digest, and a label even when none is given",
               built["status"] == "built" and built["name"] == "unnamed"
               and built["library_sha256"] == hashlib.sha256(b"x").hexdigest()
               and built["config_h_sha256"] == hashlib.sha256(b"#define Z_FEATURE_BATCHING 1\n").hexdigest())
        carried = external_record({EXTERNAL_LIB: str(base / "libx.so"), EXTERNAL_INCLUDE: str(base / "inc"),
                                   EXTERNAL_PROGRAM: "1"}, "")
        expect("arm X records whether its probe over the program's transport was built, and it was not unless said",
               built["program_transport"] is False and carried["program_transport"] is True)
        listening = {}
        for said, value in (("off", 0), ("on", 1)):
            text = f"#define ZEXT_FEATURE_UDP_LISTEN {value}\n"
            (base / "inc" / "zenoh-pico" / "config.h").write_text(text, encoding="utf-8")
            listening[said] = external_record({EXTERNAL_LIB: str(base / "libx.so"),
                                               EXTERNAL_INCLUDE: str(base / "inc")}, "")["udp_listener"]
        expect("arm X records the udp/ listener its config.h states, and nothing where the header states none",
               listening == {"off": False, "on": True} and built["udp_listener"] is None, listening)
    with_x = summarize([cell("P", "measured", 1, 100.0), cell("W", "measured", 1, 300.0),
                        cell("X", "measured", 1, 150.0)])
    expect("a run with arm X has W over X beside W over P, and X over P, and its report shows them",
           with_x[0]["w_over_p"]["msgs_per_s"] == 3.0 and with_x[0]["w_over_x"]["msgs_per_s"] == 2.0
           and with_x[0]["x_over_p"]["msgs_per_s"] == 1.5
           and any("W/X" in line and "X/P" in line for line in report_lines(with_x)))
    expect("a run without arm X has no W over X", "w_over_x" not in rows[0])

    # -- the gate ---------------------------------------------------------------------------------------
    def gcell(arm, rep, figures, status="measured", why="", disturbed=False, workload="rtt"):
        c = {"arm": arm, "transport": "tcp", "batching": False, "workload": workload, "size": 8, "rep": rep,
             "status": status, "figures": figures if status == "measured" else {}}
        if why:
            c["why"] = why
        if disturbed:
            c["disturbed"] = True
        return c

    def series(arm, values, metric="rtt_p50_us", workload="rtt"):
        return [gcell(arm, i + 1, {metric: v}, workload=workload) for i, v in enumerate(values)]

    p50 = row_key("tcp", False, "rtt", 8, "rtt_p50_us")
    rate = row_key("tcp", False, "thr", 8, "msgs_per_s")
    expect("a row's key names its transport, batching, workload, size and figure",
           p50 == "tcp/off/rtt/8/rtt_p50_us" and row_key("multicast", True, "thr", 64, "rss_kib")
           == "multicast/on/thr/64/rss_kib")
    win = readings(series("W", [10.0, 11.0, 12.0]) + series("P", [20.0, 21.0, 22.0]), "P")[p50]
    expect("a lower figure's cost ratio is wz over the reference, and a whole interval under 1 is WIN",
           win.state == "ratio" and win.verdict == "WIN" and win.hi < 1 and abs(win.point - 11.0 / 21.0) < 1e-9)
    faster = readings(series("W", [200.0, 210.0, 220.0], "msgs_per_s", "thr")
                      + series("P", [100.0, 105.0, 110.0], "msgs_per_s", "thr"), "P")[rate]
    expect("a higher figure's cost ratio is the reference over wz, so wz's larger rate reads under 1",
           faster.verdict == "WIN" and abs(faster.point - 0.5) < 1e-9)
    tie = readings(series("W", [10.0, 20.0, 30.0]) + series("P", [15.0, 20.0, 25.0]), "P")[p50]
    loss = readings(series("W", [30.0, 31.0, 32.0]) + series("P", [20.0, 21.0, 22.0]), "P")[p50]
    expect("an interval across 1 is TIE and one above it LOSS", tie.verdict == "TIE" and loss.verdict == "LOSS")
    expect("the other held figures of a group the run gave no samples of are too few for an interval",
           readings(series("W", [10.0, 11.0, 12.0]) + series("P", [20.0, 21.0, 22.0]), "P")[
               row_key("tcp", False, "rtt", 8, "rtt_p99_us")].state == "too-few")
    wz_lost = series("W", [10.0, 11.0]) + [gcell("W", 3, {}, "lost", "ping gave no result")]
    expect("a repetition wz lost on its own fails the cell",
           readings(wz_lost + series("P", [20.0, 21.0, 22.0]), "P")[p50].state == "wz-lost")
    disturbed = series("W", [10.0, 11.0]) + [gcell("W", 3, {}, "lost", "busy", disturbed=True)]
    expect("a repetition the host disturbed is no repetition, and two are too few",
           readings(disturbed + series("P", [20.0, 21.0, 22.0]), "P")[p50].state == "too-few")
    ref_lost = [gcell("P", r, {}, "lost", "pub gave no result") for r in (1, 2, 3)]
    gone = readings(series("W", [10.0, 11.0, 12.0]) + ref_lost, "P")[p50]
    expect("a reference that lost every repetition leaves the cell without a ratio, saying why",
           gone.state == "reference-lost" and "pub gave no result" in gone.why)
    expect("a pair the run has no arm for has no rows", readings(series("W", [1.0, 2.0, 3.0]), "X") == {})

    def one(reading, row, present=True, tolerance=0.05):
        return judge({p50: reading} if reading is not None else {}, {p50: row} if present else {}, tolerance)[0]

    expect("a locked row passes a WIN and fails anything else",
           one(win, {"locked": True}).outcome == "PASS" and one(tie, {"locked": True}).outcome == "FAIL"
           and one(loss, {"locked": True}).outcome == "FAIL")
    held = one(tie, {"ratio_at_most": ceil3(tie.hi)})
    expect("a ratchet written from a reading holds that reading and suggests nothing",
           held.outcome == "PASS" and held.edit is None)
    expect("a ratchet the upper end exceeds within the tolerance holds",
           one(tie, {"ratio_at_most": tie.hi / 1.04}).outcome == "PASS")
    expect("a ratchet the upper end exceeds beyond the tolerance fails",
           one(tie, {"ratio_at_most": tie.hi / 1.06}).outcome == "FAIL"
           and one(tie, {"ratio_at_most": tie.hi / 1.01}, tolerance=0.0).outcome == "FAIL")
    tighter = one(tie, {"ratio_at_most": ceil3(tie.hi) + 0.5})
    expect("a reading under the ratchet passes and prints the tighter value",
           tighter.outcome == "PASS" and tighter.edit == {"ratio_at_most": ceil3(tie.hi)})
    locks = one(win, {"ratio_at_most": 1.2})
    expect("a WIN on a ratcheted row passes and prints the edit that locks it",
           locks.outcome == "PASS" and locks.edit == {"locked": True})
    missing = one(win, None, present=False)
    expect("a cell with no row fails, with the row to add",
           missing.outcome == "FAIL" and missing.edit == {"locked": True})
    unfilled = one(tie, None)
    expect("a null row fails, with the row the reading writes",
           unfilled.outcome == "FAIL" and unfilled.edit == {"ratio_at_most": ceil3(tie.hi)})
    expect("a null row a run cannot read fails with no row to write",
           one(Reading("too-few", "two repetitions"), None).edit is None
           and one(Reading("too-few", "two repetitions"), None).outcome == "FAIL")
    expect("a row whose cell the run did not measure is not measured",
           one(None, {"locked": True}).outcome == "NOT-MEASURED")
    expect("a cell wz lost fails whatever its row",
           one(Reading("wz-lost", "lost"), {"ratio_at_most": 9.0}).outcome == "FAIL")
    expect("too few repetitions leave a filled row not measured",
           one(Reading("too-few", "two"), {"locked": True}).outcome == "NOT-MEASURED")
    expect("a reference that still loses the cell passes its row",
           one(gone, {"reference_lost": "pico lost it"}).outcome == "PASS")
    expect("a reference that lost a ratcheted cell leaves it not measured",
           one(gone, {"ratio_at_most": 1.0}).outcome == "NOT-MEASURED")
    expect("a null row of a cell the reference lost is written as such",
           one(gone, None).edit == {"reference_lost": gone.why})
    back = one(tie, {"reference_lost": "pico lost it"})
    expect("a reference that measures the cell again fails its row, with the row the reading writes",
           back.outcome == "FAIL" and back.edit == {"ratio_at_most": ceil3(tie.hi)})
    far = readings(series("W", [40.0, 41.0, 42.0]) + series("P", [10.0, 11.0, 12.0]), "P")[p50]
    owed = debts(judge({"a/off/rtt/8/x": tie, "b/off/rtt/8/x": far, "c/off/rtt/8/x": win}, {}, 0.05))
    expect("the debts are the readings that are not WIN, the largest upper end first",
           far.hi > tie.hi and [j.key for j in owed] == ["b/off/rtt/8/x", "a/off/rtt/8/x"])
    expect("a failure fails the gate, a row not measured is not a pass, and only every row held is",
           exit_status(["PASS", "FAIL", "NOT-MEASURED"]) == 1 and exit_status(["PASS", "NOT-MEASURED"]) == 3
           and exit_status(["PASS", "PASS"]) == 0 and outcome_of([]) == "NOT-MEASURED")
    expect("a value rounds up to three decimals for its ratchet", ceil3(0.9301) == 0.931 and ceil3(0.93) == 0.93)

    def table(rows, pair="W/P", tolerance=0.05, schema=TABLE_SCHEMA, engine="coop", platform=None, stdlib="std",
              preset=PRESETS[0], debt="debt-x"):
        # Each held row in the table's shape: a filled row that is no lock filed under `debt`, the rest under none.
        doc = {"schema": schema, "pair": pair, "tolerance": tolerance,
               "rows": {key: {"held": held, "debt": None if not isinstance(held, dict) or held.get("locked") is True
                              else debt} for key, held in rows.items()}}
        if debt is not None:
            doc["debt"] = debt
        if preset is not None:
            doc["preset"] = preset
        if engine is not None:
            doc["engine"] = engine
        if platform is not None:
            doc["platform"] = platform
        if stdlib is not None:
            doc["stdlib"] = stdlib
        return json.dumps(doc)

    def refused(text, pair="W/P"):
        try:
            parse_table(text, pair)
        except Refused:
            return True
        return False

    good = {p50: {"locked": True}, rate: {"ratio_at_most": 1.25},
            row_key("tcp", False, "thr", 8, "rss_kib"): {"reference_lost": "why"},
            row_key("tcp", True, "thr", 8, "rss_kib"): None}
    expect("a table of the four row shapes is read", parse_table(table(good), "W/P") == (good, 0.05))
    expect("a table of another schema or another pair is refused",
           refused(table(good, schema="other")) and refused(table(good, pair="W/X")))
    expect("a tolerance outside [0, 1) is refused",
           refused(table(good, tolerance=1)) and refused(table(good, tolerance=-0.1)))
    expect("a key written twice is refused",
           refused('{"schema": "%s", "pair": "W/P", "tolerance": 0.05, "rows": {"%s": null, "%s": null}}'
                   % (TABLE_SCHEMA, p50, p50)))
    expect("every malformed row is refused",
           all(refused(table({p50: bad})) for bad in ({"locked": False}, {"ratio_at_most": 0},
                                                      {"ratio_at_most": True}, {"reference_lost": " "},
                                                      {"locked": True, "ratio_at_most": 1.0}, {"ceiling": 1.0}, 1.0)))
    expect("a key that is not a cell's is refused", refused(table({"tcp/rtt/8/rtt_p50_us": None})))

    def owed(rows: dict, debt: str | None = "debt-x", pair: str = "W/P") -> bool:
        return refused(json.dumps({"schema": TABLE_SCHEMA, "pair": pair, "tolerance": 0.05, "rows": rows,
                                   **({} if debt is None else {"debt": debt})}), pair)

    expect("a row is a held row with its debt: a filled row that is no lock of W over P names one, a lock and a "
           "row not filled none, and a debt is debt-<id>",
           not owed({rate: {"held": {"ratio_at_most": 1.25}, "debt": "debt-x"}, p50: {"held": None, "debt": None}})
           and owed({rate: {"ratio_at_most": 1.25}})
           and owed({rate: {"held": {"ratio_at_most": 1.25}, "debt": None}})
           and owed({rate: {"held": {"reference_lost": "why"}, "debt": None}})
           and owed({rate: {"held": {"ratio_at_most": 1.25}, "debt": "later"}})
           and owed({p50: {"held": {"locked": True}, "debt": "debt-x"}})
           and owed({p50: {"held": None, "debt": "debt-x"}})
           and owed({rate: {"held": {"ratio_at_most": 1.25}, "debt": "debt-x", "note": "x"}}))
    expect("a table of W over P names the debt its written rows are filed under; one of W over X may name none and "
           "leave a ratchet's debt null",
           owed({}, debt=None) and owed({}, debt="later")
           and not owed({rate: {"held": {"ratio_at_most": 1.25}, "debt": None}}, debt=None, pair="W/X")
           and parse_table(table(good), "W/P")[0] == good)
    expect("the default population of W over P holds tcp and multicast whatever arm W's build, of W over X udp "
           "too when arm W listens on udp/",
           len(population("P", preset_absent)) == 2 * 2 * 3 * 8
           and population("P", listening_absent) == population("P", preset_absent)
           == population("P", NOT_APPLICABLE)
           and len(population("X", listening_absent)) == 3 * 2 * 3 * 8
           and len(population("X", preset_absent)) == 2 * 2 * 3 * 8
           and all(key.split("/")[0] in ("tcp", "multicast") for key in population("P", preset_absent))
           and population("P", preset_absent) == sorted(population("P", preset_absent), key=key_order))
    expect("a path in a checkout is inside it, a path beside it is not",
           inside(ROOT / "deploy" / "x.json", [ROOT.resolve()])
           and not inside(ROOT.parent / "elsewhere.json", [ROOT.resolve()]))

    thr = {"msgs_per_s": 200.0, "cpu_ns_per_msg": 1000.0, "cpu_ns_per_msg_sub": 500.0, "rss_kib": 4000}
    slow = {"msgs_per_s": 100.0, "cpu_ns_per_msg": 3000.0, "cpu_ns_per_msg_sub": 1500.0, "rss_kib": 8000}
    run_cells = ([gcell("W", r, dict(thr, msgs_per_s=thr["msgs_per_s"] + r), workload="thr") for r in (1, 2, 3)]
                 + [gcell("P", r, dict(slow, msgs_per_s=slow["msgs_per_s"] + r), workload="thr") for r in (1, 2, 3)])
    keys = [row_key("tcp", False, "thr", 8, m) for m in GATED["thr"]]
    locked = {key: {"locked": True} for key in keys}

    def gate(cells, record, table_rows, external_table="", without=False, x_rows=None, schema=SCHEMA,
             table_engine_="coop", table_platform_=None, table_stdlib_="std", x_stdlib="std",
             table_preset_=PRESETS[0], x_preset=PRESETS[0], lane=False, out=None):
        with tempfile.TemporaryDirectory() as scratch:
            base = pathlib.Path(scratch)
            (base / "perf.json").write_text(json.dumps({"schema": schema, "record": record, "cells": cells}),
                                            encoding="utf-8")
            if external_table == "absent":
                external_table = str(base / "no-such-table.json")
            (base / "table.json").write_text(table(table_rows, engine=table_engine_, platform=table_platform_,
                                                   stdlib=table_stdlib_, preset=table_preset_), encoding="utf-8")
            if x_rows is not None:
                where = base / "x.json"
                where.write_text(table(x_rows, pair="W/X", stdlib=x_stdlib, preset=x_preset), encoding="utf-8")
                external_table = str(where)
            args = argparse.Namespace(result=str(base / "perf.json"), table=str(base / "table.json"),
                                      external_table=external_table, without_external=without,
                                      measured_lane=lane)
            printed = io.StringIO()
            with contextlib.redirect_stdout(printed), contextlib.redirect_stderr(io.StringIO()):
                status = cmd_gate(args)
            if out is not None:
                out.append(printed.getvalue())
            return status

    no_x = {"engine": "coop", "preset": PRESETS[0], "external": {"status": "not-measured", "why": "unset"}}
    expect("a run without arm X is NOT-MEASURED for W/X even when W/P holds",
           gate(run_cells, no_x, locked) == 3)
    expect("asked W/P alone, a run whose every row holds passes", gate(run_cells, no_x, locked, without=True) == 0)
    expect("a row missing from the table fails the gate",
           gate(run_cells, no_x, {k: v for k, v in locked.items() if k != keys[0]}, without=True) == 1)
    x_cells = run_cells + [dict(c, arm="X") for c in run_cells if c["arm"] == "P"]
    built_x = {"engine": "coop", "preset": PRESETS[0], "external": {"status": "built", "name": "lab"}}
    expect("a run that measured arm X and was given no table of it fails, asked W/P alone or not",
           gate(x_cells, built_x, locked, external_table="absent") == 1
           and gate(x_cells, built_x, locked, external_table="absent", without=True) == 1)
    expect("a run that measured arm X passes when both tables hold every row",
           gate(x_cells, built_x, locked, x_rows=locked) == 0)
    expect("a table of W/X inside the repository is refused",
           gate(x_cells, built_x, locked, external_table=str(ROOT / "deploy" / "x.json")) == 2)
    expect("a result of another schema is refused", gate(run_cells, no_x, locked, schema="wz-other/1") == 2)
    expect("a run whose probes ran under the tracer is refused, one that says it did not is judged",
           gate(run_cells, dict(no_x, text_trace=True), locked, without=True) == 2
           and gate(run_cells, dict(no_x, text_trace=False), locked, without=True) == 0
           and gate(run_cells, dict(no_x, fault_trace=True), locked, without=True) == 2)
    # A run of a selection of cells: --cells names them, --only-debts reads them off an earlier run.
    expect("a cell's key is a row's key without its figure",
           cell_key(("tcp", "on", "thr", 64)) == "tcp/on/thr/64"
           and row_key("tcp", True, "thr", 64, "rss_kib").startswith(cell_key(("tcp", "on", "thr", 64)) + "/"))
    expect("a cell list is read as its cells, in the matrix's order, a key named twice once",
           parse_cells("tcp/on/thr/64, multicast/off/rtt/8,tcp/off/rtt/8,tcp/on/thr/64")
           == [("tcp", "off", "rtt", 8), ("tcp", "on", "thr", 64), ("multicast", "off", "rtt", 8)])
    expect("a cell key of another shape, an unknown word, a short payload or a list of no cell is refused",
           all(refused_call(lambda words=words: parse_cells(words))
               for words in ("tcp/on/thr", "tcp/on/thr/64/msgs_per_s", "ip/on/thr/64", "tcp/yes/thr/64",
                             "tcp/on/get/64", "tcp/on/thr/4", "tcp/on/thr/x", " , ")))
    axes = (["tcp", "multicast"], ["off", "on"], ["rtt", "thr"], [8, 64])
    whole, none_left = chosen_cells(*axes, None, "")
    expect("without a selection a run measures the product of its axes, in the matrix's order",
           len(whole) == 16 and none_left == []
           and whole[:3] == [("tcp", "off", "rtt", 8), ("tcp", "off", "thr", 8), ("tcp", "off", "rtt", 64)])
    picked, _ = chosen_cells(*axes, [("multicast", "on", "thr", 64), ("tcp", "on", "thr", 8)], "cells")
    expect("a selection narrows the product to its cells, in the matrix's order",
           picked == [("tcp", "on", "thr", 8), ("multicast", "on", "thr", 64)])
    expect("a cell named by --cells outside the axes is refused",
           refused_call(lambda: chosen_cells(*axes, [("tcp", "on", "thr", 1024)], "cells")))
    kept, dropped = chosen_cells(["tcp"], ["off", "on"], ["rtt", "thr"], [8, 64],
                                 [("tcp", "on", "thr", 64), ("multicast", "off", "rtt", 8)], "only-debts")
    expect("the debts of an earlier run are narrowed by the axes, and those left out are returned",
           kept == [("tcp", "on", "thr", 64)] and dropped == [("multicast", "off", "rtt", 8)])
    swapped = [dict(c, arm="P" if c["arm"] == "W" else "W", batching=True) for c in run_cells]
    wz_short = ([dict(c, size=64) for c in run_cells if not (c["arm"] == "W" and c["rep"] == 3)]
                + [dict(gcell("W", 3, {}, "lost", "pub gave no result", workload="thr"), size=64)])
    no_reference = ([dict(c, transport="udp") for c in run_cells if c["arm"] == "W"]
                    + [dict(c, transport="udp", status="not-applicable", figures={}) for c in run_cells
                       if c["arm"] == "P"])
    better = {"msgs_per_s": 400.0, "cpu_ns_per_msg": 500.0, "cpu_ns_per_msg_sub": 250.0, "rss_kib": 2000}
    only_x = ([dict(c, transport="multicast") for c in run_cells]
              + [dict(gcell("X", r, dict(better, msgs_per_s=better["msgs_per_s"] + r), workload="thr"),
                      transport="multicast") for r in (1, 2, 3)])
    earlier = {"schema": SCHEMA, "record": {}, "cells": run_cells + swapped + wz_short + no_reference + only_x}
    expect("the debts of a run are its cells a row of any pair does not read as a WIN, a cell wz lost among "
           "them, and neither a cell every row of which wins nor one no pair judges",
           debt_cells(earlier)
           == [("tcp", "off", "thr", 64), ("tcp", "on", "thr", 8), ("multicast", "off", "thr", 8)])
    expect("a result of another schema, one traced, or one of no cells names no debts: it is refused",
           refused_call(lambda: debt_cells(dict(earlier, schema="wz-other/1")))
           and refused_call(lambda: debt_cells(dict(earlier, record={"text_trace": True})))
           and refused_call(lambda: debt_cells(dict(earlier, record={"fault_trace": True})))
           and refused_call(lambda: debt_cells(dict(earlier, cells=[]))) and refused_call(lambda: debt_cells([])))
    elsewhere = "multicast/on/rtt/8/rtt_p50_us"
    judged_sel = judge(readings(run_cells, "P"), dict(locked, **{elsewhere: {"locked": True}}), 0.05)
    with contextlib.redirect_stdout(io.StringIO()) as said_sel:
        sel_outcome = print_pair("W/P", "t", 0.05, judged_sel, {"tcp/off/thr/8"})
    expect("a run of a selection has the rows of the cells it left out counted in one line, not measured",
           sel_outcome == "NOT-MEASURED" and elsewhere not in said_sel.getvalue()
           and "NOT-MEASURED 1 row(s) of 1 cell(s) outside the run's selection" in said_sel.getvalue())
    with contextlib.redirect_stdout(io.StringIO()) as said_all:
        print_pair("W/P", "t", 0.05, judged_sel)
    expect("a run of its axes lists every row it did not measure", elsewhere in said_all.getvalue())
    chosen_record = dict(no_x, selection={"by": "cells", "cells": ["tcp/off/thr/8"]})
    expect("the gate over a selection leaves the rows of the cells it did not measure not measured (exit 3)",
           gate(run_cells, chosen_record, dict(locked, **{elsewhere: {"locked": True}}), without=True) == 3
           and gate(run_cells, chosen_record, locked, without=True) == 0)
    expect("a record whose selection lists no cell keys is refused",
           gate(run_cells, dict(no_x, selection={"by": "cells", "cells": "tcp"}), locked, without=True) == 2
           and gate(run_cells, dict(no_x, selection={"by": "cells", "cells": ["tcp/off"]}), locked,
                    without=True) == 2)
    # The package before: arm B's rows are read as a judged pair's are and reported, and move no outcome.
    behind = [dict(c, arm=BASE_ARM, figures=dict(c["figures"], msgs_per_s=c["figures"]["msgs_per_s"] * 4))
              for c in run_cells if c["arm"] == "W"]
    ahead = [dict(c, arm=BASE_ARM, figures=dict(c["figures"], msgs_per_s=c["figures"]["msgs_per_s"] / 4))
             for c in run_cells if c["arm"] == "W"]
    rate_row = row_key("tcp", False, "thr", 8, "msgs_per_s")
    step_back = base_report(run_cells + behind, {"base_package": {"commit": "c" * 40}})
    step_on = base_report(run_cells + ahead, {})
    expect("a run that carries the package before reports every row of W over B with its verdict",
           len(step_back) == 1 + len(GATED["thr"]) and step_back[0].startswith(f"perf-gate {BASE_PAIR}: ")
           and "c" * 12 in step_back[0] and "c" * 13 not in step_back[0]
           and any(line.startswith(f"  {BASE_PAIR} {rate_row}: LOSS, cost ratio ") for line in step_back)
           and any(line.startswith(f"  {BASE_PAIR} {rate_row}: WIN, cost ratio ") for line in step_on)
           and "names no commit" in step_on[0])
    expect("a run without the package before reports nothing of it", base_report(run_cells, {}) == [])
    expect("a base that lost every repetition is said in the report's own words, and two of three repetitions "
           "give no interval",
           any("the package before lost every repetition (r1: gone)" in line for line in base_report(
               run_cells + [dict(c, status="lost", why="gone", figures={}) for c in behind], {}))
           and any("of the package before gave" in line for line in base_report(run_cells + behind[:2], {})))
    expect("W over B moves no outcome: a step back passes a gate whose W/P rows hold, and a step on does not "
           "pass one whose rows do not",
           gate(run_cells + behind, no_x, locked, without=True) == 0
           and gate(run_cells + ahead, no_x, {k: v for k, v in locked.items() if k != keys[0]}, without=True) == 1)
    summed = summarize(run_cells + behind)
    expect("a summary carries W over B beside W over P when the run has arm B, and not otherwise",
           len(summed) == 1 and abs(summed[0]["w_over_b"]["msgs_per_s"] - 0.25) < 1e-9
           and "w_over_b" not in summarize(run_cells)[0]
           and any(" B " in line and " W/B " in line for line in report_lines(summed))
           and not any(" W/B " in line for line in report_lines(summarize(run_cells))))
    # The engine: a run states the one arm W was built on and a table the one its rows were filled from, and
    # a run is judged only against rows of its own engine.
    expect("a run of the engine its table was filled from is judged",
           gate(run_cells, no_x, locked, without=True) == 0)
    expect("a run, or a table, of an engine the pico ABI does not have is refused",
           gate(run_cells, dict(no_x, engine="tokio"), locked, without=True) == 2
           and gate(run_cells, no_x, locked, without=True, table_engine_="tokio") == 2)
    expect("a run whose record names no engine is refused",
           gate(run_cells, {"external": no_x["external"]}, locked, without=True) == 2)
    expect("a table of W/P that does not say its engine is refused",
           gate(run_cells, no_x, locked, without=True, table_engine_=None) == 2)

    def engine_refused(text):
        try:
            table_engine(text)
        except Refused:
            return True
        return False

    expect("a table that names what is no engine is refused, and one that names an engine is read",
           engine_refused(table(good, engine="fast")) and engine_refused(table(good, engine="tokio"))
           and not engine_refused(table(good))
           and table_engine(table(good, engine="coop")) == "coop"
           and table_engine(table(good, engine=None)) is None)
    expect("a run's engine is the one its build's record states, and nothing else",
           run_engine({"wz_engine": "coop"}) == "coop" and run_engine({}) is None
           and run_engine({"wz_engine": "fast"}) is None and run_engine({"wz_engine": "tokio"}) is None)
    # The platform: a run states the one it was made on and a table the one its rows were filled on, and a run
    # is judged only against rows of its own platform; one that names none is Linux's.
    on_windows = dict(no_x, engine="coop", platform=WINDOWS_PLATFORMS["x64"], timer_resolution_us=1000.0,
                      power_plan="Power Scheme GUID: 381b4222-f694-41f0-9685-ff5bb260df2e  (Balanced)")
    expect("a run on Windows is judged against a table of Windows",
           gate(run_cells, on_windows, locked, without=True, table_engine_="coop",
                table_platform_=WINDOWS_PLATFORMS["x64"]) == 0)
    expect("a run on Windows against a table of Linux is refused, and a run on Linux against one of Windows",
           gate(run_cells, on_windows, locked, without=True, table_engine_="coop") == 2
           and gate(run_cells, no_x, locked, without=True, table_platform_=WINDOWS_PLATFORMS["x64"]) == 2
           and gate(run_cells, dict(no_x, platform="linux"), locked, without=True,
                    table_platform_=WINDOWS_PLATFORMS["x64"]) == 2)
    expect("a run on Linux that names its platform is judged as one that names none",
           gate(run_cells, dict(no_x, platform="linux"), locked, without=True) == 0
           and gate(run_cells, no_x, locked, without=True, table_platform_="linux") == 0)
    expect("a run or a table that names no platform of the matrix is refused",
           gate(run_cells, dict(no_x, platform="windows-arm64"), locked, without=True) == 2
           and gate(run_cells, no_x, locked, without=True, table_platform_="plan9") == 2)
    expect("a run on Windows read under a looser foreign-use limit than Windows' is refused, one under it judged",
           gate(run_cells, dict(on_windows, foreign_limit=FOREIGN_LIMIT), locked, without=True,
                table_engine_="coop", table_platform_=WINDOWS_PLATFORMS["x64"]) == 2
           and gate(run_cells, dict(on_windows, foreign_limit=WINDOWS_FOREIGN_LIMIT), locked, without=True,
                    table_engine_="coop", table_platform_=WINDOWS_PLATFORMS["x64"]) == 0
           and gate(run_cells, dict(no_x, foreign_limit=FOREIGN_LIMIT), locked, without=True) == 0)
    # A measured lane: a quiet host read before the first cell, and repetitions to where the sequential rule stops.
    windows_table = {"table_engine_": "coop", "table_platform_": WINDOWS_PLATFORMS["x64"]}

    def lane_cells(reps, wz=thr, ref=slow):
        return ([gcell("W", r, dict(wz), workload="thr") for r in range(1, reps + 1)]
                + [gcell("P", r, dict(ref), workload="thr") for r in range(1, reps + 1)])

    quiet = {"seconds": QUIET_S, "cpus": "4,5,6,7", "busy_share_max": 0.0005, "irq_share_max": 0.0,
             "limit": WINDOWS_FOREIGN_LIMIT, "quiet": True}
    laned = dict(on_windows, foreign_limit=WINDOWS_FOREIGN_LIMIT, host_quiet=quiet, sequential=sequential_rules())
    group = ("tcp", False, "thr", 8)
    ahead_stop = math.ceil(math.log(99.0) / math.log(2.0 * SEQUENTIAL_THETA1))
    expect("a cell arm W wins every repetition of stops once both tests decide, after ceil(ln 99 / ln 1.6)",
           sequential_stops(lane_cells(12))[group] == {"ran": 12, "stop": ahead_stop, "decided": True}
           and ahead_stop == 10, sequential_stops(lane_cells(12)))
    expect("a measured lane's run that stopped where its rule stops it is judged",
           gate(lane_cells(ahead_stop), laned, locked, without=True, lane=True, **windows_table) == 0)
    expect("a run sampled past its verdict, or left off before one, is refused, and judged without the lane",
           gate(lane_cells(ahead_stop + 2), laned, locked, without=True, lane=True, **windows_table) == 2
           and gate(lane_cells(ahead_stop - 1), laned, locked, without=True, lane=True, **windows_table) == 2
           and gate(lane_cells(ahead_stop + 2), laned, locked, without=True, **windows_table) == 0)
    even = lane_cells(SEQUENTIAL_MAX_REPS, ref=thr)
    expect("a cell its two arms read alike in every repetition is undecided at the most repetitions, and its rows "
           "are not measured",
           sequential_stops(even)[group] == {"ran": SEQUENTIAL_MAX_REPS, "stop": SEQUENTIAL_MAX_REPS,
                                             "decided": False}
           and gate(even, laned, locked, without=True, lane=True, **windows_table) == 3)
    wz_lost = even[:1] + [dict(gcell("W", 2, {}, status="lost", why="gone", workload="thr"))] + even[2:]
    expect("an undecided cell whose arm W lost a repetition still fails its rows",
           gate(wz_lost, laned, locked, without=True, lane=True, **windows_table) == 1)
    no_pair = [gcell("W", r, dict(thr), workload="thr") for r in (1, 2, 3)] + [
        dict(gcell("P", r, {}, workload="thr"), status="not-applicable") for r in (1, 2, 3)]
    expect("a cell one arm cannot run is no pair and stops at the least repetitions",
           sequential_stops(no_pair)[group] == {"ran": 3, "stop": MIN_REPS, "decided": True})
    expect("a measured lane's run on a host not read quiet, or read too briefly or too loosely, is refused",
           all(gate(lane_cells(ahead_stop), record, locked, without=True, lane=True, **windows_table) == 2
               for record in ({k: v for k, v in laned.items() if k != "host_quiet"},
                              dict(laned, host_quiet=dict(quiet, quiet=False, busy_share_max=0.01)),
                              dict(laned, host_quiet=dict(quiet, busy_share_max=0.01)),
                              dict(laned, host_quiet=dict(quiet, seconds=QUIET_S / 2)),
                              dict(laned, host_quiet=dict(quiet, limit=FOREIGN_LIMIT)))))
    expect("a measured lane's run by another sequential rule, or none, is refused",
           gate(lane_cells(ahead_stop), dict(laned, sequential=dict(sequential_rules(), theta1=0.7)), locked,
                without=True, lane=True, **windows_table) == 2
           and gate(lane_cells(ahead_stop), {k: v for k, v in laned.items() if k != "sequential"}, locked,
                    without=True, lane=True, **windows_table) == 2)
    # A measured lane's run on Linux: the pinned CPUs read idle before the first cell, then the cells repetition by
    # repetition, each to where its sequential test stops it.

    def refuses(call) -> bool:
        try:
            call()
        except Refused:
            return True
        return False

    stat_before = "cpu  1 1 1 1 1 1 1 1 0 0\ncpu4 100 0 50 1000 0 5 5 0 0 0\ncpu5 7 0 0 9 0 0 0 0 0 0\nintr 1 2\n"
    stat_after = "cpu  2 2 2 2 2 2 2 2 0 0\ncpu4 101 0 50 1997 0 7 5 0 0 0\ncpu5 7 0 0 9 0 0 0 0 0 0\nintr 3 4\n"
    ticks_before, ticks_after = cpu_ticks(stat_before, [4, 5]), cpu_ticks(stat_after, [4, 5])
    expect("a CPU's ticks are those it ran tasks, those of its interrupts and all of them; a CPU with no line is "
           "refused",
           ticks_before == {4: (150, 10, 1160), 5: (7, 0, 16)} and ticks_after[4] == (151, 12, 2160)
           and refuses(lambda: cpu_ticks(stat_before, [4, 6])), ticks_before)
    calm = host_quiet(ticks_before, {**ticks_after, 5: (7, 0, 1016)}, QUIET_S, [4, 5], 0.002)
    expect("the host is quiet when its busiest pinned CPU took no more than the limit, its interrupts read apart",
           calm == {"seconds": QUIET_S, "cpus": "4,5", "busy_share_max": 0.001, "irq_share_max": 0.002,
                    "limit": 0.002, "quiet": True}
           and host_quiet(ticks_before, {**ticks_after, 5: (7, 0, 1016)}, QUIET_S, [4, 5], 0.0005)["quiet"]
           is False, calm)
    expect("a pinned CPU that had no tick between the two readings is read as busy throughout",
           host_quiet(ticks_before, ticks_after, QUIET_S, [4, 5], 0.002)["busy_share_max"] == 1.0)
    lane_plan = [(rep, "tcp", batching, 8, "thr", arm) for rep in range(1, SEQUENTIAL_MAX_REPS + 1)
                 for batching in ("off", "on") for arm in ("P", "W")]
    lane_calls: list[tuple] = []
    disturbed_spec = (4, "tcp", "off", 8, "thr", "W")

    def lane_one(spec: tuple, again: bool) -> dict:
        lane_calls.append((spec, again))
        rep, _, batching, _, _, arm = spec
        if spec == disturbed_spec and not again:
            cell = gcell(arm, rep, {}, status="lost", why="busy", disturbed=True, workload="thr")
        else:
            # Batching off: arm W ahead in every repetition; on: the two arms alike.
            cell = gcell(arm, rep, dict(thr if arm == "W" or batching == "on" else slow), workload="thr")
        return dict(cell, batching=batching == "on")

    laned_run = run_sequential(lane_plan, lane_one, sequential_rules())
    laned_stops = sequential_stops(laned_run)
    expect("a measured lane's run stops a cell where its sequential test stops it and runs a cell it never decides "
           "to the most repetitions",
           laned_stops == {("tcp", False, "thr", 8): {"ran": ahead_stop, "stop": ahead_stop, "decided": True},
                           ("tcp", True, "thr", 8): {"ran": SEQUENTIAL_MAX_REPS, "stop": SEQUENTIAL_MAX_REPS,
                                                     "decided": False}}
           and len(laned_run) == 2 * (ahead_stop + SEQUENTIAL_MAX_REPS), laned_stops)
    expect("a cell the host disturbed is run again within its repetition, and the run keeps the later result",
           [spec for spec, again in lane_calls if again] == [disturbed_spec]
           and lane_calls.index((disturbed_spec, True)) < lane_calls.index(((5, "tcp", "off", 8, "thr", "P"), False))
           and not any(cell.get("disturbed") for cell in laned_run))
    lane_kept, lane_left = measured_lane_cells(laned, laned_run, WINDOWS_PLATFORMS["x64"], "the run")
    expect("the lane's gate takes such a run, and leaves out the cell its test left undecided",
           lane_left == [("tcp", True, "thr", 8)] and lane_kept == [c for c in laned_run if not c["batching"]],
           lane_left)
    expect("a lane's run refused by its lane is refused by the cells it stands on too",
           refuses(lambda: measured_lane_cells({k: v for k, v in laned.items() if k != "host_quiet"}, laned_run,
                                               WINDOWS_PLATFORMS["x64"], "the run")))
    # The timer resolution: a run on Windows states the one its host ran at and its power plan, and the cells of a
    # row read one resolution; a run on Linux states neither.
    windows_table = {"table_engine_": "coop", "table_platform_": WINDOWS_PLATFORMS["x64"]}
    unresolved = {k: v for k, v in on_windows.items() if k != "timer_resolution_us"}
    expect("a run records its timer resolution: a run on Windows that states none or no power plan is refused",
           gate(run_cells, on_windows, locked, without=True, **windows_table) == 0
           and gate(run_cells, unresolved, locked, without=True, **windows_table) == 2
           and gate(run_cells, dict(on_windows, timer_resolution_us=0), locked, without=True, **windows_table) == 2
           and gate(run_cells, {k: v for k, v in on_windows.items() if k != "power_plan"}, locked, without=True,
                    **windows_table) == 2
           and gate(run_cells, no_x, locked, without=True) == 0)
    at_one = [dict(c, timer_resolution_us=1000.0) for c in run_cells]
    at_two = [dict(c, timer_resolution_us=500.0 if c["arm"] == "W" else 1000.0) for c in run_cells]
    expect("a run on Windows whose arms of a row read two timer resolutions is refused",
           gate(at_one, on_windows, locked, without=True, **windows_table) == 0
           and gate(at_two, on_windows, locked, without=True, **windows_table) == 2)
    expect("each platform's runs are judged by default against its own committed table",
           PLATFORMS[DEFAULT_PLATFORM] == CEILING and PLATFORMS[WINDOWS_PLATFORMS["x64"]] == CEILING_WINDOWS
           and PLATFORMS[WINDOWS_PLATFORMS["x86"]] == CEILING_WINDOWS_X86
           and set(PLATFORMS) == {DEFAULT_PLATFORM, *WINDOWS_PLATFORMS.values()}
           and set(FOREIGN_LIMITS) == set(PLATFORMS))
    # The standard library: a run states the one arm W was built with and a table the one its rows were filled
    # from, and a run is judged only against rows of its own form; a reading that names none was built with std.
    bare_run = dict(no_x, engine="coop", stdlib="nostd")
    expect("a run without std is judged against a table filled without std",
           gate(run_cells, bare_run, locked, without=True, table_engine_="coop", table_stdlib_="nostd") == 0)
    expect("a run of the other standard library than its table's is refused, either way",
           gate(run_cells, bare_run, locked, without=True, table_engine_="coop") == 2
           and gate(run_cells, dict(bare_run, stdlib="std"), locked, without=True, table_engine_="coop",
                    table_stdlib_="nostd") == 2)
    expect("a reading that names no standard library is one with std, and is judged against a table of std",
           gate(run_cells, no_x, locked, without=True) == 0
           and gate(run_cells, no_x, locked, without=True, table_stdlib_="nostd") == 2)
    expect("a table of W/P that does not say its standard library is refused, and one of W/X need not",
           gate(run_cells, no_x, locked, without=True, table_stdlib_=None) == 2
           and gate(x_cells, built_x, locked, x_rows=locked, x_stdlib=None) == 0
           and gate(x_cells, built_x, locked, x_rows=locked, x_stdlib="nostd") == 2)
    expect("a reading or a table that names what is no standard library is refused",
           gate(run_cells, dict(no_x, stdlib="alloc"), locked, without=True) == 2
           and gate(run_cells, no_x, locked, without=True, table_stdlib_="alloc") == 2)
    expect("a table written for a run states the standard library it was filled from",
           json.loads(table_document("W/P", {}, 0.05, "coop", "linux", "nostd", PRESETS[0]))["stdlib"] == "nostd")
    # The build: a run states the preset arm W was built as and a table the one its rows were filled from, and a
    # run is judged only against rows of its own build; a run that states none measured the crate's default
    # features, which no committed table holds.
    expect("a run of the preset its table was filled from is judged",
           gate(run_cells, no_x, locked, without=True) == 0
           and gate(run_cells, no_x, locked, without=True, table_preset_=PRESETS[0]) == 0)
    expect("a run of the crate's default features is refused against a table of the preset",
           gate(run_cells, {k: v for k, v in no_x.items() if k != "preset"}, locked, without=True) == 2)
    expect("a table of W/P that does not say its build is refused, and one of W/X need not",
           gate(run_cells, no_x, locked, without=True, table_preset_=None) == 2
           and gate(x_cells, built_x, locked, x_rows=locked, x_preset=None) == 0
           and gate(x_cells, built_x, locked, x_rows=locked, x_preset="zenoh-c") == 2)
    expect("a reading or a table that names what is no preset is refused",
           gate(run_cells, dict(no_x, preset="zenoh-c"), locked, without=True) == 2
           and gate(run_cells, no_x, locked, without=True, table_preset_="zenoh-c") == 2)
    expect("a run's build is the preset its build's record states, and nothing else",
           run_preset({"wz_preset": PRESETS[0]}) == PRESETS[0] and run_preset({}) is None
           and run_preset({"wz_preset": "zenoh-c"}) is None
           and preset_named({}, "r") is None and preset_named({"preset": PRESETS[0]}, "r") == PRESETS[0]
           and refused_call(lambda: preset_named({"preset": "zenoh-c"}, "r")))
    expect("a table written for a run states the build it was filled from",
           json.loads(table_document("W/P", {}, 0.05, "coop", "linux", "nostd", PRESETS[0]))["preset"]
           == PRESETS[0])

    # -- the plan of a run on Windows ------------------------------------------------------------------------
    feature_table = {"default": ["os-host"], "os-host": [], "advanced": [],
                     "app-transport": ["advanced"], "udp-listen": [], "peer-ext": ["udp-listen"]}
    switch_rows = {"switches": [
        {"original": "zenoh-pico", "switch": "Z_FEATURE_ADVANCED_PUBLICATION", "class": "maps",
         "anchor": "wz-capi-pico/advanced"},
        {"original": "zenoh-pico", "switch": "Z_FEATURE_MATCHING", "class": "always"},
        {"original": "zenoh-pico", "switch": "Z_FEATURE_RAWETH_TRANSPORT", "class": "never"},
        {"original": "zenoh-pico", "switch": "BATCH_UNICAST_SIZE", "class": "maps", "anchor": "wz-capi-pico/x"},
        {"original": "zenoh-c", "switch": "Z_FEATURE_SHARED_MEMORY", "class": "always"}],
        "platforms": [{"id": "windows-x86_64-msvc", "triple": "x86_64-pc-windows-msvc"},
                      {"id": "windows-x86-msvc", "triple": "i686-pc-windows-msvc"}]}
    x64 = "x86_64-pc-windows-msvc"
    package_manifest = {"target": x64, "features": ["os-host", "app-transport"], "stdlib": "nostd",
                        "profile": None, "preset": PRESETS[0]}
    profile_manifest = dict(package_manifest, profile="p", preset=None)
    package_build = {"os-host", "app-transport", "advanced"}
    digest = "sha256:" + "1" * 64
    package_statement = {"engine": "coop", "digest": digest}

    def package_preset(engine, stdlib):
        return package_build if (engine, stdlib) == ("coop", "nostd") else set()

    def narrower_preset(engine, stdlib):
        return {"os-host", "zenoh-pico-only"}

    planned = windows_plan(package_manifest, package_statement, feature_table, switch_rows, package_preset, digest)
    expect("a plan pairs the package's library with pico built with the switches its features answer",
           planned["reference_switches"] == {"Z_FEATURE_ADVANCED_PUBLICATION": 1, "Z_FEATURE_MATCHING": 1,
                                             "Z_FEATURE_RAWETH_TRANSPORT": 0}
           and planned["wz_engine"] == "coop" and planned["wz_features"] == ["app-transport", "os-host"]
           and planned["wz_stdlib"] == "nostd")
    expect("a package whose manifest names zenoh-pico's preset, and that is its build, is planned as that build",
           planned["wz_preset"] == PRESETS[0] and planned["wz_beyond_preset"] == []
           and planned["wz_short_of_preset"] == [])
    other = windows_plan(profile_manifest, package_statement, feature_table, switch_rows, narrower_preset, digest)
    expect("a package of a profile is planned as no preset, with what it has beyond the preset and lacks",
           other["wz_preset"] is None and other["wz_beyond_preset"] == ["advanced", "app-transport"]
           and other["wz_short_of_preset"] == ["zenoh-pico-only"])
    same = windows_plan(profile_manifest, package_statement, feature_table, switch_rows, package_preset, digest)
    expect("a package of a profile is planned as no preset even when its features are the preset's",
           same["wz_preset"] is None and same["wz_beyond_preset"] == [] and same["wz_short_of_preset"] == [])
    every_cell = {f"{a}/{t}": why for (a, t), why in NOT_APPLICABLE.items()}
    udp_manifest = dict(package_manifest, features=["os-host", "app-transport", "udp-listen"], **{"with": ["udp-listen"]})
    udp_planned = windows_udp_plan(package_manifest, package_statement, udp_manifest, package_statement, feature_table)
    expect("arm W's udp cells run on arm W's build with the udp/ listener, and the plan runs them",
           udp_planned["wz_udp_features"] == ["app-transport", "os-host", "udp-listen"]
           and udp_planned["not_applicable"] == every_cell and "W/udp" not in udp_planned["not_applicable"])
    listening_manifest = dict(profile_manifest, features=["os-host", "peer-ext"])
    expect("a package whose build has the listener already is its own udp build",
           windows_udp_plan(listening_manifest, package_statement, listening_manifest, package_statement,
                            feature_table)["not_applicable"] == every_cell)

    def udp_refused(udp, udp_statement=package_statement):
        try:
            windows_udp_plan(package_manifest, package_statement, udp, udp_statement, feature_table)
        except Refused:
            return True
        return False

    expect("a udp package that is not arm W's build with the udp/ listener alone is refused",
           udp_refused(package_manifest)
           and udp_refused(dict(udp_manifest, features=["os-host", "app-transport", "peer-ext"]))
           and udp_refused(dict(udp_manifest, features=["os-host", "udp-listen"]))
           and udp_refused(dict(udp_manifest, target="i686-pc-windows-msvc"))
           and udp_refused(dict(udp_manifest, preset=None, profile="p"))
           and udp_refused(udp_manifest, dict(package_statement, digest="sha256:" + "2" * 64))
           and udp_refused(udp_manifest, {"engine": "tokio", "digest": digest})
           and udp_refused(dict(udp_manifest, features=["os-host", "app-transport", "gone"])))

    # The package before: arm W's build of another commit, and nothing else.
    measured = dict(package_manifest, built_from={"commit": "a" * 40})
    before = dict(package_manifest, built_from={"commit": "b" * 40})
    expect("the package before is planned as arm B when it is arm W's build of another commit, or of its own "
           "(the control)",
           windows_base_plan(measured, package_statement, before, package_statement, feature_table)
           == {"wz_base_features": ["app-transport", "os-host"]}
           and windows_base_plan(measured, package_statement, measured, package_statement, feature_table)
           == {"wz_base_features": ["app-transport", "os-host"]}
           and plan_arms(True) == ["P", "W", BASE_ARM] and plan_arms(False) == ["P", "W"])

    # The build before on Linux (`run --base-record`): arm B's programs, its place in each repetition, its refusals.
    absent_b = not_applicable(["udp-listen"], ["app-transport"])
    expect("arm B runs its own builds for the program transport and udp, and none where its udp build has no listener",
           binary_name(BASE_ARM, "tcp", {}) == "perf_probe_B" and binary_name(BASE_ARM, "program", {}) == "perf_probe_Bapp"
           and binary_name(BASE_ARM, "udp", {}) == "perf_probe_Budp" and binary_name("W", "program", {}) == "perf_probe_Wapp"
           and binary_name("W", "udp", {}) == "perf_probe_Wudp" and binary_name("P", "udp", {}) == "perf_probe_P"
           and binary_name(BASE_ARM, "udp", absent_b) is None and binary_name("W", "udp", absent_b) == "perf_probe_Wudp"
           and (BASE_ARM, "udp") not in not_applicable(["udp-listen"], ["udp-listen"]))
    expect("a run given the build before measures arm B, and each repetition starts one arm later",
           run_arms({"status": "not-measured"}, True) == ("P", "W", BASE_ARM)
           and run_arms({"status": "not-measured"}) == ("P", "W")
           and [rotation(("P", "W", BASE_ARM), rep) for rep in (1, 2, 3, 4)]
           == [("P", "W", "B"), ("W", "B", "P"), ("B", "P", "W"), ("P", "W", "B")]
           and [rotation(("P", "W"), rep) for rep in (1, 2)] == [("P", "W"), ("W", "P")])
    same_form = {"wz_engine": "coop", "wz_stdlib": "nostd"}
    expect("a build before is refused without its commit, on another engine or standard library, or without its udp "
           "build's features, and taken otherwise",
           base_refusal(dict(same_form, wz_udp_features=[]), {"engine": "coop", "stdlib": "nostd"}) == "names no commit"
           and "engine" in base_refusal(dict(same_form, commit="c" * 40, wz_engine="tokio", wz_udp_features=[]),
                                        {"engine": "coop", "stdlib": "nostd"})
           and "engine" in base_refusal(dict(same_form, commit="c" * 40, wz_stdlib="std", wz_udp_features=[]),
                                        {"engine": "coop", "stdlib": "nostd"})
           and "wz_udp_features" in base_refusal(dict(same_form, commit="c" * 40), {"engine": "coop", "stdlib": "nostd"})
           and base_refusal(dict(same_form, commit="c" * 40, wz_udp_features=[]),
                            {"engine": "coop", "stdlib": "nostd"}) == "")

    def base_refused(base, base_statement=package_statement):
        try:
            windows_base_plan(measured, package_statement, base, base_statement, feature_table)
        except Refused:
            return True
        return False

    expect("a package before that is another build than arm W's, or names no commit, is refused",
           base_refused(package_manifest)
           and base_refused(dict(before, built_from={}))
           and base_refused(dict(before, target="i686-pc-windows-msvc"))
           and base_refused(dict(before, stdlib="std"))
           and base_refused(dict(before, preset=None, profile="p"))
           and base_refused(dict(before, features=["os-host", "app-transport", "peer-ext"]))
           and base_refused(dict(before, features=["os-host"]))
           and base_refused(dict(before, features=[]))
           and base_refused(dict(before, features=["os-host", "app-transport", "gone"]))
           and base_refused(before, dict(package_statement, digest="sha256:" + "2" * 64))
           and base_refused(before, {"engine": "tokio", "digest": digest}))

    def base_udp_refusal(udp):
        try:
            windows_udp_plan(before, package_statement, udp, package_statement, feature_table, "arm B")
        except Refused as why:
            return str(why)
        return ""

    expect("the package before is held to its own udp build as arm W is, and a refusal names arm B",
           base_udp_refusal(dict(udp_manifest, built_from={"commit": "b" * 40})) == ""
           and "arm B's build with the udp/ listener alone" in base_udp_refusal(before)
           and "arm B's udp cells run on arm B's build" in base_udp_refusal(
               dict(udp_manifest, target="i686-pc-windows-msvc")))

    def plan_refused(manifest, statement, preset_of=package_preset):
        try:
            windows_plan(manifest, statement, feature_table, switch_rows, preset_of, digest)
        except Refused:
            return True
        return False

    expect("a package whose manifest names the preset is refused when its features or its statement are not the "
           "preset's",
           plan_refused(package_manifest, package_statement, narrower_preset)
           and plan_refused(package_manifest, dict(package_statement, digest="sha256:" + "2" * 64))
           and plan_refused(package_manifest, {"engine": "coop"}))
    expect("a package whose manifest names no build, both builds, or a preset of no pico original is refused",
           plan_refused(dict(package_manifest, preset=None), package_statement)
           and plan_refused(dict(package_manifest, profile="p"), package_statement)
           and plan_refused(dict(package_manifest, preset="zenoh-c"), package_statement))

    expect("a package of no Windows width, or one that lists no features, is refused",
           plan_refused(dict(package_manifest, target="aarch64-pc-windows-msvc"), {"engine": "coop"})
           and plan_refused({k: v for k, v in package_manifest.items() if k != "target"}, {"engine": "coop"})
           and plan_refused(dict(package_manifest, features=[]), {"engine": "coop"}))
    x86_planned = windows_plan(dict(package_manifest, target="i686-pc-windows-msvc"), package_statement,
                               feature_table, switch_rows, package_preset, digest)
    on_x86 = dict(on_windows, platform=WINDOWS_PLATFORMS["x86"])
    expect("an x86 package is planned as windows-x86 and judged by its table",
           x86_planned["platform"] == "windows-x86" and x86_planned["wz_arch"] == "x86"
           and x86_planned["reference_cmake_platform"] == "Win32" and x86_planned["vcvars"] == "x86"
           and planned["platform"] == "windows-x64" and planned["reference_cmake_platform"] == "x64"
           and planned["vcvars"] == "x64"
           and gate(run_cells, on_x86, locked, without=True, table_engine_="coop",
                    table_platform_=WINDOWS_PLATFORMS["x86"]) == 0)
    expect("a reading of one width is refused against the other width's table",
           gate(run_cells, on_x86, locked, without=True, table_engine_="coop",
                table_platform_=WINDOWS_PLATFORMS["x64"]) == 2
           and gate(run_cells, on_windows, locked, without=True, table_engine_="coop",
                    table_platform_=WINDOWS_PLATFORMS["x86"]) == 2)
    expect("a package that names a feature the crate does not have is refused",
           plan_refused(dict(package_manifest, features=["os-host", "gone"]), {"engine": "coop"}))
    expect("a statement whose engine is not the one the package's features run is refused",
           plan_refused(package_manifest, {"engine": "tokio"})
           and plan_refused(dict(package_manifest, features=["engine-tokio"]), {"engine": "coop"})
           and plan_refused(package_manifest, {}))
    expect("a package whose manifest states no standard library, or one no package is built with, is refused",
           plan_refused({k: v for k, v in package_manifest.items() if k != "stdlib"}, {"engine": "coop"})
           and plan_refused(dict(package_manifest, stdlib="std"), {"engine": "coop"})
           and plan_refused(dict(package_manifest, stdlib="alloc"), {"engine": "coop"}))
    # The counts of a traced cell: each process's kernel entries are divided by the messages of its own side.
    counted = {"schema": WINDOWS_COUNTS_SCHEMA, "arm": "W", "transport": "multicast", "batching": False,
               "workload": "thr", "size": 8, "status": "counted"}
    sub_count = dict(counted, role="sub", pid=11, syscalls=5000, received=1000, sent=4000,
                     services={"NtWaitForMultipleObjects": 1000, "NtDeviceIoControlFile": 3000},
                     afd={"Microsoft-Windows-Winsock-AFD/AfdReceiveFrom/Info": 2000})
    pub_count = dict(counted, role="pub", pid=12, syscalls=3000, sent=1000, received=4000, services={}, afd={})
    pong_count = dict(counted, workload="rtt", role="pong", pid=13, syscalls=4000, answered=1000, round_trips=500,
                      services={}, afd={})
    ping_count = dict(counted, workload="rtt", role="ping", pid=14, syscalls=4000, round_trips=2000, answered=1000,
                      services={}, afd={})
    rows = count_rows([sub_count, pub_count, pong_count, ping_count])
    expect("a count record is divided by the messages of its side",
           [row["entries"] for row in rows] == [5.0, 3.0, 4.0, 2.0]
           and [row["divided_by"] for row in rows] == ["received", "sent", "answered", "round_trips"]
           and rows[0]["afd"] == 2.0 and rows[0]["services"]["NtDeviceIoControlFile"] == 3.0)
    lost_count = dict(counted, status="lost", why="ping did not finish in 60 s")
    expect("a counted cell the runner lost is kept with why, and divides nothing",
           count_rows([lost_count]) == [{"arm": "W", "transport": "multicast", "batching": False, "workload": "thr",
                                         "size": 8, "status": "lost", "why": "ping did not finish in 60 s"}])

    def count_refused(line):
        try:
            count_rows([line])
        except Refused:
            return True
        return False

    expect("a count of another schema, of no role, of a side that handled nothing or with no count is refused",
           count_refused(dict(sub_count, schema="wz-other/1"))
           and count_refused(dict(sub_count, role="relay"))
           and count_refused(dict(sub_count, received=0))
           and count_refused({k: v for k, v in sub_count.items() if k != "received"})
           and count_refused(dict(sub_count, syscalls=-1))
           and count_refused(dict(sub_count, afd={"AfdReceive": True}))
           and count_refused(dict(sub_count, services=[])))
    expect("a run on Windows leaves out only the transport perf_probe.c does not build there",
           set(WINDOWS_NOT_RUN) == {"program"})
    # The plan reads the package by the packager's own names, called from `cmd_windows_plan` alone, so a
    # rename there would surface only when a plan is made.
    import pico_windows_package as pwp
    expect("the packager still names the widths, the files and the readers a plan is made from",
           set(WINDOWS_PLATFORMS) == set(pwp.ARCHES) == set(pwp.CMAKE_PLATFORMS) and pwp.ARCHES["x64"][0] == x64
           and callable(getattr(pwp, "arch_of_target", None))
           and isinstance(pwp.MANIFEST, str) and isinstance(pwp.STATEMENT, str)
           and callable(getattr(pwp, "extract_zip", None)) and callable(getattr(pwp, "verify_findings", None)))
    import wz_config
    expect("every engine a bench builds on is one a table names",
           set(wz_config.PICO_ENGINES) <= set(ENGINES))
    # Where a cell's time goes: each run's phases by the step that ended them, split by what its programs said.
    ticks = iter([0, 1_000_000_000, 4_000_000_000, 4_500_000_000])
    watch = Phases(250.0, clock=lambda: next(ticks))
    watch.mark("ready")
    watch.mark("client")
    watch.probe(measured_s=0.6)
    watch.mark("teardown")
    expect("a run's phases are the spans between its marks, named by the step that ended each",
           watch.record() == {"ready_s": 1.0, "client_s": 3.0, "teardown_s": 0.5, "total_s": 4.5,
                              "probe_measured_s": 0.6, "paced": 250.0})
    rtt_timed = {"transport": "tcp", "workload": "rtt", "batching": False, "status": "measured",
                 "timing": {"wall_s": 6.0, "runs": [{"ready_s": 0.5, "client_s": 4.0, "teardown_s": 0.5,
                                                     "total_s": 5.0, "probe_measured_s": 0.6}]}}
    rtt_spent = cell_phases(rtt_timed, 3.0)
    expect("a round trip's client side is its open and close, its warm-up and its measured round trips",
           all(abs(rtt_spent[k] - v) < 1e-9 for k, v in {"ready": 0.5, "open": 0.4, "warmup": 3.0, "window": 0.6,
                                                           "tail": 0.0, "mark": 0.0, "teardown": 0.5, "again": 0.0,
                                                           "between": 1.0}.items())
           and abs(sum(rtt_spent.values()) - 6.0) < 1e-9)
    thr_timed = {"transport": "multicast", "workload": "thr", "batching": True, "status": "measured",
                 "timing": {"wall_s": 30.0, "runs": [
                     {"ready_s": 0.2, "client_s": 11.5, "mark_s": 0.3, "teardown_s": 0.5, "total_s": 12.5,
                      "probe_putting_s": 11.0, "probe_window_s": 5.0},
                     {"ready_s": 0.2, "client_s": 11.3, "teardown_s": 0.5, "total_s": 12.0, "paced": 100.0}]}}
    thr_spent = cell_phases(thr_timed, 3.0)
    expect("a throughput cell's putting is its warm-up, its window and its tail; a second run is again",
           all(abs(thr_spent[k] - v) < 1e-9 for k, v in {"ready": 0.2, "open": 0.5, "warmup": 3.0, "window": 5.0,
                                                           "tail": 3.0, "mark": 0.3, "teardown": 0.5, "again": 12.0,
                                                           "between": 5.5}.items())
           and abs(sum(thr_spent.values()) - 30.0) < 1e-9)
    lost_timed = dict(rtt_timed, status="lost", timing={"wall_s": 2.0, "runs": [{"ready_s": 0.5, "client_s": 1.0,
                                                                                 "total_s": 1.5}]})
    expect("a run whose programs said nothing has its whole client side in open",
           cell_phases(lost_timed, 3.0)["open"] == 1.0 and cell_phases(lost_timed, 3.0)["warmup"] == 0.0)
    na_cell = {"transport": "udp", "workload": "rtt", "batching": False, "status": "not-applicable"}
    phased = phase_table({"record": {"warmup_ms": 3000}, "cells": [rtt_timed, thr_timed, lost_timed, na_cell]})
    expect("the phases are summed by transport, workload and batching and over the run, without a cell that did "
           "not run",
           set(phased) == {"tcp/rtt/off", "multicast/thr/on", "all"} and phased["tcp/rtt/off"]["cells"] == 2
           and phased["all"]["cells"] == 3 and abs(phased["all"]["wall"] - 38.0) < 1e-9
           and abs(phased["all"]["window"] - 5.6) < 1e-9)
    expect("a run without timing, or with no cell that ran, is refused",
           refused_call(lambda: phase_table({"record": {}, "cells": [{k: v for k, v in rtt_timed.items()
                                                                      if k != "timing"}]}))
           and refused_call(lambda: phase_table({"record": {}, "cells": [na_cell]}))
           and refused_call(lambda: phase_table({"cells": []})))
    runner = inspect.getsource(Matrix)
    expect("the runner marks each phase of both workloads and writes each cell's timing",
           all(f'watch.mark("{name}")' in runner for name in ("ready", "client", "mark", "teardown"))
           and 'cell["timing"] = ' in runner and "watch.probe(measured_s=" in runner
           and "watch.probe(putting_s=" in runner)
    # Two lengths of the same cells: a row is moved when the shorter run's verdict is not the longer one's.
    long_record = {"tree": "t", "tree_dirty": False, "host": "h", "client_cpus": "4-7", "server_cpus": "8-11",
                   "sizes": "8", "reps": 3, "timeout_ms": 100, "engine": "coop", "stdlib": "std", "preset": None,
                   "platform": "linux", "warmup_ms": 3000, "window_s": 5, "pings": 20000}
    short_record = dict(long_record, warmup_ms=1000, window_s=2)
    won = ([gcell("W", r, dict(thr), workload="thr") for r in (1, 2, 3)]
           + [gcell("P", r, dict(slow), workload="thr") for r in (1, 2, 3)])
    level = ([gcell("W", r, dict(slow), workload="thr") for r in (1, 2, 3)]
             + [gcell("P", r, dict(slow), workload="thr") for r in (1, 2, 3)])
    kept = length_rows({"record": long_record, "cells": won}, {"record": short_record, "cells": won})
    expect("a shorter run that reads every verdict alike moves none",
           kept and not any(row["moved"] for row in kept)
           and all(row["long"][0] == row["short"][0] == "WIN" for row in kept))
    moved = length_rows({"record": long_record, "cells": won}, {"record": short_record, "cells": level})
    expect("a shorter run whose verdict is another moves its rows",
           moved and all(row["moved"] and row["short"][0] == "TIE" for row in moved))
    gone = length_rows({"record": long_record, "cells": won},
                       {"record": short_record, "cells": won[:1] + won[3:]})
    expect("a row the shorter run cannot read any more is moved",
           gone and all(row["moved"] and row["short_state"] == "too-few" for row in gone))
    expect("two runs that differ in more than a cell's length, or whose second is not the shorter, are refused",
           refused_call(lambda: length_rows({"record": long_record, "cells": won},
                                            {"record": dict(short_record, tree="u"), "cells": won}))
           and refused_call(lambda: length_rows({"record": long_record, "cells": won},
                                                {"record": dict(short_record, server_cpus="6-9"), "cells": won}))
           and refused_call(lambda: length_rows({"record": long_record, "cells": won},
                                                {"record": long_record, "cells": won}))
           and refused_call(lambda: length_rows({"record": long_record, "cells": won},
                                                {"record": dict(short_record, pings=40000), "cells": won})))
    placed = {"schema": cpu_layout.SCHEMA, "roles": {"client": [4, 5, 6, 7], "server": [8, 9, 10, 11]},
              "cores": {"client": [[4, 5], [6, 7]], "server": [[8, 9], [10, 11]]}, "how": "derived"}
    expect("two runs on one layout are read, a run made before the record against its recorded flags",
           bool(length_rows({"record": dict(long_record, layout=placed), "cells": won},
                            {"record": dict(short_record, layout=placed), "cells": won}))
           and bool(length_rows({"record": long_record, "cells": won},
                                {"record": dict(short_record, layout=placed), "cells": won})))
    regrouped = dict(placed, cores={"client": [[4, 6], [5, 7]], "server": [[8, 9], [10, 11]]})
    expect("two runs whose layouts do not compare are refused, though their flags agree",
           refused_call(lambda: length_rows({"record": dict(long_record, layout=placed), "cells": won},
                                            {"record": dict(short_record, layout=regrouped), "cells": won}))
           and refused_call(lambda: length_rows(
               {"record": dict(long_record, layout=placed), "cells": won},
               {"record": dict(short_record, layout=dict(placed, roles={"client": [1, 5], "server": [2, 6]})),
                "cells": won})))
    # The table's writer: a run's reading, as its gate printed it, written into the table it was judged against,
    # each row only filled, locked or tightened.
    printed: list[str] = []
    gate(run_cells, dict(no_x, tree="t" * 40, tree_dirty=False, host="h", started="s"), locked, without=True,
         out=printed)
    said = [line for line in "".join(printed).splitlines() if line.startswith(READING_PREFIX)]
    expect("a gate prints its run's readings of W over P as one line, which reads back as them",
           len(said) == 1 and reading_of_log(said)["readings"].keys() == set(keys)
           and readings_of(reading_of_log(said)) == readings(run_cells, "P")
           and reading_of_log(said)["run"]["tree"] == "t" * 40)
    expect("a log with no reading line, or two, is refused",
           refused_call(lambda: reading_of_log(["perf-gate W/P: PASS"]))
           and refused_call(lambda: reading_of_log(said + said)))
    wk = [row_key("tcp", b, "thr", 64, m) for b in (False, True) for m in GATED["thr"]]
    win_read = Reading("ratio", point=0.8, lo=0.7, hi=0.9, verdict="WIN")
    loss_read = Reading("ratio", point=1.3, lo=1.2, hi=1.4, verdict="LOSS")
    before = {wk[0]: None, wk[1]: None, wk[2]: {"ratio_at_most": 1.6}, wk[3]: {"ratio_at_most": 1.2},
              wk[4]: {"locked": True}, wk[5]: {"ratio_at_most": 1.5}}
    found_rows = {wk[0]: win_read, wk[1]: loss_read, wk[2]: loss_read, wk[3]: loss_read, wk[4]: win_read,
                  wk[5]: Reading("too-few", "2 repetition(s)"),
                  row_key("tcp", False, "thr", 2048, "rss_kib"): loss_read}
    run_said = {"tree": "a" * 40, "tree_dirty": False, "host": "h", "started": "2026-12-09T00:00:00Z"}

    def reading_doc(found=found_rows, run=run_said, **said):
        facts = dict({"platform": "linux", "engine": "coop", "stdlib": "nostd", "preset": PRESETS[0]}, **said)
        return reading_document(found, facts["platform"], facts["engine"], facts["stdlib"], facts["preset"], run)

    table_text = table(before, stdlib="nostd")
    written_text, written, failed = recorded_table(table_text, reading_doc())
    after = json.loads(written_text)
    expect("a reading fills a null row, locks a WIN, tightens a ratchet it reads under, and leaves a row it failed, a "
           "lock and a row it could not read as they were; a written row that is no lock is filed under a debt",
           after["rows"] == json.loads(table(
               {wk[0]: {"locked": True}, wk[1]: {"ratio_at_most": 1.4}, wk[2]: {"ratio_at_most": 1.4},
                wk[3]: {"ratio_at_most": 1.2}, wk[4]: {"locked": True}, wk[5]: {"ratio_at_most": 1.5}},
               stdlib="nostd"))["rows"]
           and written == [wk[0], wk[1], wk[2]] and failed == 1, (after["rows"], written, failed))
    kept_text, _, _ = recorded_table(json.dumps(dict(json.loads(table_text), rows=dict(
        json.loads(table_text)["rows"], **{wk[2]: {"held": {"ratio_at_most": 1.6}, "debt": "debt-kept"}}))),
        reading_doc())
    expect("a ratchet tightened keeps the debt it was filed under; a null row filled takes the table's",
           json.loads(kept_text)["rows"][wk[2]] == {"held": {"ratio_at_most": 1.4}, "debt": "debt-kept"}
           and json.loads(kept_text)["rows"][wk[1]] == {"held": {"ratio_at_most": 1.4}, "debt": "debt-x"},
           json.loads(kept_text)["rows"])
    expect("a written table says which run wrote how many rows, and keeps the rest of the table",
           after.get("filled") == [{"tree": "a" * 40, "started": "2026-12-09T00:00:00Z", "host": "h", "rows": 3}]
           and {k: v for k, v in after.items() if k not in ("rows", "filled")}
           == {k: v for k, v in json.loads(table_text).items() if k != "rows"})
    expect("a cell the table has no row for is not written: the population is the default matrix's",
           row_key("tcp", False, "thr", 2048, "rss_kib") not in after["rows"])
    again_text, again, _ = recorded_table(written_text, reading_doc())
    expect("the same reading written again writes nothing", again_text == written_text and again == [])
    expect("a row is only filled, locked or tightened",
           tightens(None, {"ratio_at_most": 2.0}) and tightens({"ratio_at_most": 1.2}, {"locked": True})
           and tightens({"ratio_at_most": 1.2}, {"ratio_at_most": 1.1})
           and tightens({"reference_lost": "why"}, {"ratio_at_most": 1.3})
           and not tightens({"ratio_at_most": 1.2}, {"ratio_at_most": 1.3})
           and not tightens({"ratio_at_most": 1.2}, {"ratio_at_most": 1.2})
           and not tightens({"locked": True}, {"ratio_at_most": 1.0})
           and not tightens({"ratio_at_most": 1.2}, {"reference_lost": "why"}))
    forged = dict(found_rows, **{wk[3]: Reading("ratio", point=1.3, lo=1.2, hi=1.4, verdict="WIN")})
    expect("a reading whose verdict its interval does not give is refused, so no row is loosened by a forged WIN",
           refused_call(lambda: recorded_table(table_text, reading_doc(found=forged))))
    expect("a reading of another engine, standard library, build or platform than the table's is refused",
           all(refused_call(lambda said=said: recorded_table(table_text, reading_doc(**said)))
               for said in ({"engine": "tokio"}, {"stdlib": "std"}, {"preset": None}, {"platform": "windows-x64"})))
    expect("a reading of a tree with changes, or one that does not say, is refused",
           refused_call(lambda: recorded_table(table_text, reading_doc(run=dict(run_said, tree_dirty=True))))
           and refused_call(lambda: recorded_table(table_text, reading_doc(run=dict(run_said, tree_dirty=None))))
           and refused_call(lambda: recorded_table(table_text, reading_doc(run=dict(run_said, tree="unknown")))))
    print(f"  perf-matrix selftest: {ok}/{ok + bad} arm(s) pass")
    return 0 if bad == 0 else 1


def lost_value(call) -> bool:
    """Whether `call` refuses with a ValueError."""
    try:
        call()
    except ValueError:
        return True
    return False


#: How many sites of each role `heap-sites` prints, the most bytes first.
SITES_SHOWN = 12


def site_library(perf: pathlib.Path, arm: str, transport: str) -> pathlib.Path | None:
    """The library a probe of arm `arm` on `transport` loaded, in the arms' build directory `perf` (its `lib-<arm>`,
    named as `binary_name` names the probe); None where none is there."""
    probe = binary_name(arm, transport, {}) or ""
    found = sorted(path for path in (perf / f"lib-{probe.removeprefix('perf_probe_')}").glob("lib*.so*")
                   if path.name.startswith(SMAPS_ARM_LIBRARIES))
    return found[0] if found else None


def cmd_heap_sites(run: pathlib.Path, perf: pathlib.Path, whole: int | None = None) -> int:
    """The heap each role of a run made with --heap-sites held as it ended, by where its blocks were obtained
    (`held_sites`, `sites_report`), each named in the library of its arm in `perf` (`site_library`), and with
    `whole` its blocks of that many bytes by every frame (`whole_sites`): exit 0 when read, 2 when a library's
    symbols did not read or the arms in `perf` were not built with frame pointers (`frame_pointer_refusal`), 3
    when the run holds no sites."""
    try:
        builds = json.loads((perf / "reference.json").read_text(encoding="utf-8"))
    except (OSError, ValueError) as why:
        print(f"perf-matrix: heap-sites refused, the arms' record in {perf} did not read: {why}", flush=True)
        return 2
    built_refusal = frame_pointer_refusal(builds if isinstance(builds, dict) else None, True)
    if built_refusal is not None:
        print(f"perf-matrix: heap-sites refused, {built_refusal}", flush=True)
        return 2
    files = sorted(run.glob(f"*{SITES_SUFFIX}"))
    if not files:
        print(f"perf-matrix: heap-sites NOT-MEASURED, {run} holds no {SITES_SUFFIX} file (a run with --heap-sites "
              "writes them)", flush=True)
        return 3
    symbols_of: dict[pathlib.Path, list[tuple[int, int, str]]] = {}
    for path in files:
        named = SITES_NAME.fullmatch(path.name)
        if named is None:
            continue
        blocks = held_sites(path.read_text(encoding="ascii", errors="replace"))
        if blocks is None:
            print(f"heap-sites {path.name}: no mark, so its role did not end", flush=True)
            continue
        library = site_library(perf, named["arm"], named["transport"])
        if library is None:
            print(f"heap-sites {path.name}: no library of arm {named['arm']} under {perf}", flush=True)
            continue
        if library not in symbols_of:
            try:
                listing = symbol_listing.defined(library, "-S")
            except (OSError, subprocess.CalledProcessError) as why:
                print(f"perf-matrix: heap-sites refused, the symbols of {library} did not read: {why}", flush=True)
                return 2
            symbols_of[library] = run_text.text_symbols(listing)
        rows = sites_report(blocks, symbols_of[library])
        print(f"heap-sites {path.name.removesuffix(SITES_SUFFIX)}: {sum(row[1] for row in rows)} byte(s) in "
              f"{sum(row[2] for row in rows)} block(s) held as the role ended, named in {library.name}", flush=True)
        for site, size, count in rows[:SITES_SHOWN]:
            print(f"heap-sites   {size} B in {count} block(s): {site}", flush=True)
        if whole is not None:
            for frames, count in whole_sites(blocks, symbols_of[library], whole):
                print(f"heap-sites   whole {whole} B x{count}: {frames}", flush=True)
    return 0


def main(argv: list[str]) -> int:
    if argv[1:] == ["--selftest"]:
        return cmd_selftest()
    if len(argv) == 3 and argv[1] == "--check-table":
        return check_table(pathlib.Path(argv[2]))
    if len(argv) >= 2 and argv[1] == "record":
        record = argparse.ArgumentParser(prog="perf_matrix.py record")
        record.add_argument("log")
        record.add_argument("--table", default="")
        asked = record.parse_args(argv[2:])
        return cmd_record(pathlib.Path(asked.log), pathlib.Path(asked.table) if asked.table else None)
    if len(argv) >= 2 and argv[1] == "--gate":
        gate = argparse.ArgumentParser(prog="perf_matrix.py --gate")
        gate.add_argument("result")
        gate.add_argument("--table", default="")
        gate.add_argument("--external-table", default="")
        gate.add_argument("--without-external", action="store_true")
        gate.add_argument("--measured-lane", action="store_true")
        return cmd_gate(gate.parse_args(argv[2:]))
    if len(argv) in (3, 4) and argv[1] == "external-record":
        return cmd_external_record(pathlib.Path(argv[2]), argv[3] if len(argv) == 4 else "")
    if len(argv) in (5, 7) and argv[1] == "windows-plan":
        return cmd_windows_plan(*(pathlib.Path(word) for word in argv[2:]))
    if len(argv) == 4 and argv[1] == "lengths":
        return cmd_lengths(pathlib.Path(argv[2]), pathlib.Path(argv[3]))
    if len(argv) == 3 and argv[1] == "phases":
        return cmd_phases(pathlib.Path(argv[2]))
    if len(argv) >= 4 and argv[1] == "heap-sites":
        sites = argparse.ArgumentParser(prog="perf_matrix.py heap-sites")
        sites.add_argument("run")
        sites.add_argument("perf")
        sites.add_argument("--whole", type=int, default=None)
        asked = sites.parse_args(argv[2:])
        return cmd_heap_sites(pathlib.Path(asked.run), pathlib.Path(asked.perf), asked.whole)
    if len(argv) == 3 and argv[1] == "windows-counts":
        return cmd_windows_counts(pathlib.Path(argv[2]))
    if len(argv) == 3 and argv[1] == "pico-sys-include":
        try:
            print(pico_sys_include(pathlib.Path(argv[2]).read_text(encoding="utf-8").splitlines()))
        except (OSError, ValueError) as why:
            print(f"perf-matrix: {why}", file=sys.stderr)
            return 1
        return 0
    if len(argv) in (2, 3) and argv[1] == "bench-stdlib":
        import pico_windows_package as pwp
        try:
            print(bench_stdlib(argv[2] if len(argv) == 3 else "", tuple(pwp.RELEASE_STDLIBS)))
        except Refused as why:
            print(f"perf-matrix: {why}", file=sys.stderr)
            return 2
        return 0
    if len(argv) >= 2 and argv[1] in ("reference", "wz-arm"):
        build = argparse.ArgumentParser(prog=f"perf_matrix.py {argv[1]}")
        build.add_argument("--out", required=True)
        build.add_argument("--engine", required=True, choices=ENGINES)
        build.add_argument("--stdlib", required=True, choices=STDLIBS)
        if argv[1] == "wz-arm":
            build.add_argument("--arm", required=True)
            build.add_argument("--features", default="")
            linked = build.add_mutually_exclusive_group()
            linked.add_argument("--first-link", action="store_true")
            linked.add_argument("--run-text", default="")
        build.add_argument("--frame-pointers", action="store_true")
        asked = build.parse_args(argv[2:])
        if argv[1] == "reference":
            return cmd_reference(pathlib.Path(asked.out), asked.engine, asked.stdlib, asked.frame_pointers)
        return cmd_wz_arm(pathlib.Path(asked.out), asked.arm, asked.engine, asked.stdlib,
                          [f for f in asked.features.split(",") if f], first=asked.first_link,
                          run_text_list=pathlib.Path(asked.run_text) if asked.run_text else None,
                          frame_pointers=asked.frame_pointers)
    if len(argv) == 6 and argv[1] == "package-include" and argv[2] == "--out" and argv[4] in profile_input.OPTIONS:
        return cmd_package_include(pathlib.Path(argv[3]), (argv[4], argv[5]))
    if len(argv) == 5 and argv[1] == "pair-layout":
        return cmd_pair_layout(pathlib.Path(argv[2]), pathlib.Path(argv[3]), pathlib.Path(argv[4]))
    if len(argv) >= 2 and argv[1] in ("lay-out", "lay-out-external"):
        lay = argparse.ArgumentParser(prog=f"perf_matrix.py {argv[1]}")
        lay.add_argument("--out", required=True)
        lay.add_argument("--store", required=True)
        lay.add_argument("--client-cpus", default="")
        lay.add_argument("--server-cpus", default="")
        asked = lay.parse_args(argv[2:])
        laying = cmd_lay_out if argv[1] == "lay-out" else cmd_lay_out_external
        return laying(pathlib.Path(asked.out), pathlib.Path(asked.store), asked.client_cpus, asked.server_cpus)
    if argv[1:] == ["wz-limits"]:
        return cmd_wz_limits()
    if len(argv) >= 2 and argv[1] == "preset-arm":
        preset = argparse.ArgumentParser(prog="perf_matrix.py preset-arm")
        preset.add_argument("--out", required=True)
        preset.add_argument("--original", required=True)
        preset.add_argument("--stdlib", required=True, choices=STDLIBS)
        preset.add_argument("--turn-on", default="")
        preset.add_argument("--first-link", action="store_true")
        asked = preset.parse_args(argv[2:])
        try:
            turn_on = tuple(turn_on_list(asked.turn_on))
        except Refused as error:
            print(f"perf-matrix: NOT-MEASURED, {error}", flush=True)
            return 2
        return cmd_preset_arm(pathlib.Path(asked.out), asked.original, asked.stdlib, turn_on, asked.first_link)
    if len(argv) in (4, 5) and argv[1] == "resident-text":
        return cmd_resident_text(pathlib.Path(argv[2]), pathlib.Path(argv[3]), argv[4] if len(argv) == 5 else "W")
    if len(argv) >= 2 and argv[1] == "run-text-check":
        checked = run_text_check_words(argv[2:])
        if checked is None:
            print(__doc__, file=sys.stderr)
            return 64
        return run_text.check(*checked)
    if len(argv) == 5 and argv[1] == "run-text-order":
        return run_text.order(pathlib.Path(argv[2]), pathlib.Path(argv[3]), pathlib.Path(argv[4]))
    if len(argv) >= 5 and argv[1] == "run-text":
        return run_text.make(pathlib.Path(argv[2]), pathlib.Path(argv[3]), [pathlib.Path(a) for a in argv[4:]])
    if len(argv) < 2 or argv[1] != "run":
        print(__doc__, file=sys.stderr)
        return 64
    parser = argparse.ArgumentParser(prog="perf_matrix.py run")
    parser.add_argument("--bin-dir", required=True)
    parser.add_argument("--run", required=True)
    parser.add_argument("--reps", type=int, default=3)
    parser.add_argument("--sizes", default=",".join(map(str, DEFAULT_SIZES)))
    parser.add_argument("--transports", default=",".join(TRANSPORTS))
    parser.add_argument("--batching", default="off,on")
    parser.add_argument("--workloads", default=",".join(WORKLOADS))
    parser.add_argument("--links", default=DEFAULT_LINKS)
    parser.add_argument("--client-cpus", default="", help="the client side's CPUs; unset, derived (cpu_layout.py)")
    parser.add_argument("--server-cpus", default="", help="the server side's CPUs; unset, derived (cpu_layout.py)")
    parser.add_argument("--pings", type=int, default=20000)
    parser.add_argument("--warmup-ms", type=int, default=3000)
    parser.add_argument("--window-s", type=int, default=5)
    parser.add_argument("--timeout-ms", type=int, default=100)
    parser.add_argument("--reference-record", default="")
    parser.add_argument("--external-record", default="")
    parser.add_argument("--base-record", default="")
    parser.add_argument("--trace-text", default="")
    parser.add_argument("--fault-trace", default="")
    parser.add_argument("--heap-shim", default="")
    parser.add_argument("--heap-sites", action="store_true")
    parser.add_argument("--arms", default="")
    parser.add_argument("--run-text-record", default="")
    narrowed = parser.add_mutually_exclusive_group()
    narrowed.add_argument("--cells", default="")
    narrowed.add_argument("--only-debts", default="")
    parser.add_argument("--sequential", action="store_true")
    return cmd_run(parser.parse_args(argv[2:]))


if __name__ == "__main__":
    sys.exit(main(sys.argv))
