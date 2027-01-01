#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R4619 (no register item) -- zenoh-pico's own API tests and example programs, run against a built
pico C ABI library.

    pico_upstream_programs.py --package ZIP --zenohd EXE [--sets SETS] [--only IDS] [--no-control]
                              [--until EPOCH] [--keep-output DIR]
    pico_upstream_programs.py --host-library PROFILE [--zenohd EXE] [--mbedtls PREFIX] [--sets SETS]
                              [--sanitizer address|thread]
                              [--only IDS] [--no-control] [--until EPOCH] [--keep-output DIR]
    pico_upstream_programs.py --host-library PROFILE --sanitizer address --zenohd EXE [--sets SETS]
                              [--only IDS] [--no-control] [--until EPOCH]      (on Windows)
    pico_upstream_programs.py --package ZIP --zenohd EXE --only IDS --measure N --measure-bound S
                              [--no-control] [--until EPOCH] [--keep-output DIR]
    pico_upstream_programs.py --host-library PROFILE --build-into DIR [--mbedtls PREFIX] [--sets SETS]
                              [--sanitizer address|thread | --coverage block|branch|condition]  (on Linux)
    pico_upstream_programs.py --package ZIP --build-into DIR [--sets SETS | --from TREE]     (on Windows)
    pico_upstream_programs.py --package ZIP --materials [--sets SETS]     (on Windows)
    pico_upstream_programs.py --prebuilt DIR [--zenohd EXE] [--sets SETS] [--only IDS] [--part K/N]
                              [--no-control] [--until EPOCH] [--measure N --measure-bound S] [--keep-output DIR]
                              [--profiles DIR] [--package ZIP] [--width x64|x86]                (both on Windows alone)
    pico_upstream_programs.py --list [--host-library PROFILE | --prebuilt DIR] [--sets SETS] [--only IDS]
                              [--part K/N] [--no-control] [--seconds]
    pico_upstream_programs.py --record-seconds LOG... --source TEXT
    pico_upstream_programs.py --host-program-env
    pico_upstream_programs.py --selftest

`--package` runs them on a Windows host against the library of a Windows package (the zip
`pico_windows_package.py --build` makes): the package is extracted and held to its manifest, and
every program is compiled with MSVC's cl of the package's width against the package's own headers
and the import library of every library of its form, as a program of that package is, and run with
the package DLL beside it. That is the package form when the package is one of a host profile
(the one library, profile `host-peer-ext-admin` or its single-threaded `host-peer-ext-admin-st`).

`--host-library` runs them on Linux against the C library built here from a profile: a registered one
by its name, or one kept outside this tree by its path (`<ID>.conf`), read and refused as
`pico_windows_package.py --profile-file` reads and refuses it (`profile_input.py`, whose docstring says how
a run on another machine is given the file), and named in the output with the digest of its bytes. The
library is `wz-capi-pico-lib` over the profile's features of the ABI crate, without `std` (`os-host`, the
`capi-nostd` profile and configuration, for the host's own target), compiled with `cc` against zenoh-pico's headers with the config.h of that
build, rendered as the package renders it. It is the same run on the host a developer has. On
Windows it builds the DLL under a sanitizer alone (UNDER A SANITIZER, below): a Windows host runs
the package DLL as it lies in its package.

`--sets` narrows the run to some of `tests`, `c11`, `c99`, `windows` and `scripts` (every set the
host runs when it is not given); `--only` to scenarios by id (`c11/z_sub`, `tests/z_api_bytes_test`), a
diagnosis. `--list` prints every scenario and every program left out, with its reason; given a
library (`--host-library`, whose header is rendered with nothing built, or `--prebuilt`), only the
ids of the scenarios a run on it plays, one a line: those of its arm in the sets and ids asked, less
each whose gate its header leaves to a stub (`played_by_header`). Each scenario it prints ends with two
bounds, each the sum of the limits its plays are held to (`play_limits`), and with the seconds it took:

- `turn_s` (`turn_bound`): the most its turn can take, a control that fails and the fewest pairs that can
  decide it among them; a further pair is played only where those leave it undecided;
- `worst_s` (`worst_bound`): the most until its verdict with no deadline to stop it, every pair up to the cap
  played to its limits, with those limits named;
- measured: what it took in a run whose log was read (`pico_upstream_seconds.json`, which `--record-seconds`
  writes from the log of a run, or of its parts, and which names that run).

Narrowed, `--seconds` puts them after the id, each after a tab: `turn_s`, measured (empty where no run was
read), `worst_s` and its limits. Both bounds are its plays' alone: building the programs comes on top (none
with `--prebuilt`), and so do the other scenarios of the run, which play before its further pairs.

To split a run: fill each part by `turn_s` with `--until` at the part's end, then play each scenario the
deadline left NOT-MEASURED again in a run of its own (`--only ID`), its `--until` `worst_s` away, since its
pairs start again from none.

`--check-arguments HOST` refuses, with nothing built, what a run on HOST would refuse of the other arguments that no
library is needed to tell (`arguments_checked`: a scenario of no such name, a part, ports, groups), for a caller that
builds before it runs this one.

`--host-program-env` prints the `WZ_LIMIT_<NAME>=<n>` words of the counts zenoh-pico's own tests hold
a host session to (`HOST_PROGRAM_LIMITS`), which `scripts/lib/wz-builds.sh` hands the build of the
integration arm's library those tests link, as the host profiles state them.

## What runs

THE ARM is the library's, read from its header (`Z_FEATURE_MULTI_THREAD`; a package's arm is first
held to its build statement and its exports, `pico_windows_package.package_findings`). zenoh-pico's
two threading arms run different programs, so each program and script case names the arms it plays
in (`Program.arms`, `ScriptCase.arms`) and a run plays those of the library's arm, with the control
built in the same arm from the same features. The multi-threaded arm plays everything below but the
examples of the single-threaded one, which compile to their stub there. The single-threaded arm plays
what upstream's own build of that arm runs (its CI job `st_build`,
`vendor/zenoh-pico/.github/workflows/ci.yml` @ `python3 ./build/tests/single_thread.py`): the API
tests that need no network, the examples of that arm of each set, each paired with its counterpart,
and `tests/single_thread.py`; the other programs rely on the read and lease tasks the
multi-threaded arm starts at open, which nothing starts in that arm.

THE PROGRAMS are zenoh-pico's, unmodified, from the pinned `vendor/zenoh-pico`: the API tests and
the client test the integration lane runs
(`crates/wz-integration-tests/tests/it/files/pico_upstream_api_tests_on_wz.rs`), built as upstream's
CMake builds them for the host (the TCP proxy beside the two that take it, on a Unix only);
zenoh-pico's two tests of session-local delivery, on a library whose header states their switches on
(`LOCAL_TESTS`); the
other test programs of `tests/` that call zenoh-pico's public API (`PROGRAM_TESTS`); and the example
programs of `examples/unix/c11`, `examples/unix/c99` and, on Windows, `examples/windows`; and the
C++ programs of `tests/cpp`, compiled as C++ as upstream's project there compiles them. Units are
linked beside a program and change none of its text (`crates/wz-capi-pico/tests/c/upstream`):
`unbuffered_stdout.c` beside every one, so what a program prints reaches the file it is read from line
by line and a program that ends only when stopped is read as surely as one that returns; on Windows,
for the Unix programs, `msvc-posix/unistd.h`, the POSIX calls they make beside the API (getopt, sleep
and two thread calls), and `msvc-posix/getopt.h`, which the TLS examples include for getopt; and
`pico_task_calls.c`, zenoh-pico's two task calls of its system layer, beside the two tests that start
their own tasks, when they are built against the library under test. `proxy_peer_gone.c` holds the TCP
proxy's own text and has its thread outlive a session that closed. Where a program reads zenoh-pico's
private layer, the read is replaced by exact match with the
public call that means the same: the client test's reads, the integration lane's own replacements
read from its file. Every program left out is in `NOT_RUN` with its reason, and the selftest holds
the table to the vendored tree, so a program upstream adds is a red there until it is placed. An arm
of a program that is played in another arm is in `ARMS_NOT_JUDGED` with why it cannot be judged, and a
scenario whose every play a race in its own program decides is in `PROGRAM_RACES`: its program is built
against the library and no play of it is a verdict (NOT-JUDGED).

THE SCRIPTS of zenoh-pico's `tests/` (the `scripts` set, `SCRIPT_CASES`) are played case by case as
each script plays its programs: the same arguments, order, pauses and stops, beside the router its
CI starts, and held to the statuses and outputs the script holds them to, read from the script's
own text at the pin. Each script not played is in `SCRIPTS_NOT_PLAYED` with its reason. The scripts
that send past zenoh-pico's CMake defaults of its value switches (a message past FRAG_MAX_SIZE) need
the numbers its `make` builds them at (`MAKE_SWITCHES`, read from its GNUmakefile at the pin),
which the host profile states, as the selftest holds it to: every case plays on the library's own
build. A group's batch is one every member states alike, and a library's session opens at zenoh-pico's
CMake default under the profile's capacity, so a router whose group a case's programs join states the
library's batch (`RouterPlan.group_batch`), where zenoh-pico's CI builds its programs at zenohd's.

THE PEERS are real: a program that talks to another is paired with zenoh-pico's own counterpart
program built against zenoh-pico itself, which is compiled from the pinned tree with CMake as the
same build (every switch the declaration answers set from the library's features,
`wz_config.pico_reference`, as the size gate and the performance matrix build it, and each value
switch at the number the library's own config.h states, `library_values`), through a stock
zenohd started afresh for each scenario. A routed API test is handed the router's locator as
`argv[1]`, as upstream's `tests/api.sh` hands it. The programs that find a router by scouting
(`examples/windows`, the C99 ping and pong) find this one the way they are written to. The
latency pair plays as two peers on one link and no router, the way its querier can be answered.

THE TLS LINK is played where the library's header states it (`ZEXT_FEATURE_LINK_TLS`; zenoh-pico's own
switch is 0 in every header of wz, `tls_guard`): the two TLS examples against a router that also
listens on tls/ with the material they carry (`inline_pems`), the TLS configuration test alone, with
the crypto library of the vendored Mbed TLS beside it for its own call of Mbed TLS (`vendored_crypto`;
a build of it that fails leaves that test NOT-MEASURED, `provide_crypto`),
and the cases of `tls_verify.sh` and of `routed.sh`'s TLS arm, with the certificates their text makes
with openssl. zenoh-pico's control has the link where its build does: on Linux over the Mbed TLS 3 of
`scripts/install-mbedtls.sh` (`--mbedtls`), and on Windows, where its port has none, not at all, so
there the library is judged by the scenario's own checks alone (`Runner.uncontrolled`).

THE NETWORK is the scenario's own on Linux: each plays in a network namespace of its own made by
`scripts/lib/netns-sandbox.sh` (this script again with `--play`, its router and its processes
together), so the only router a scout finds is the scenario's, and a port or a multicast group a
program fixes in its text is held by nobody else. Where there is none (a Windows host, a hosted
runner, a host that cannot make one, `--host-network`), a scenario plays on this process's network at
addresses of its own (`PlayAddresses`), so any number of runs play on one host at once and none hears
another: the router listens on ports the system gives it and scouts on a group of the play, and each port
and group a program or a script fixes stands for one the play holds. Nothing is chosen and then used: the
port that holds a play's block is bound until the play ends, which the host refuses to any other run, and
the play's groups are on ports of that block. A caller that has ports or groups of its own to give says them
(`--ports 21000-21999`, `--groups 239.200.0.0/16`); the router and the proxy then listen on ports of the
block too, and runs given the same range still hold a block each. The programs' text is as upstream
wrote it. Every address of a program is handed to its session by `zp_config_insert`, but the group a
default config scouts on, which `z_config_default` puts there, and the port the tests with a TCP proxy
hand it (`tcp_proxy_create`): those are the places upstream takes only a constant, and the units
`play_addresses.c` and `play_proxy_port.c`, linked beside every program, stand at them and put the play's
own in, read from the environment as the program runs (`WZ_PICO_PLAY_ADDRESSES`). The interface `lo` the
multicast programs name is put in the same way on a Windows host, so no program holds anything of the
host that built it.

THE CONTROL runs first: each scenario is run with zenoh-pico in the place of the library too, and a
scenario the control cannot pass is NOT-MEASURED (the host cannot carry it): never a pass, and never
a red of the library. What a host is known not to carry is declared (`HOST_CANNOT_CARRY`, each row
with its reason), and with the control such a scenario is judged on rates, not on one play: the
control and the library play it in alternate pairs, read by Wald's sequential test on failure rates
(`sequential_rates`, error rates 1 % each way, `Runner.pairs`). The library failing it more often
than the control FAILs; the control failing it as seldom as on a host that carries it FAILs until the
row is dropped; the control failing it as often as on a host that does not is NOT-CARRIED. A scenario
no row declares whose control fails its play is judged on pairs too, that play the first pair's
control, since one failure does not tell a host that cannot carry it from a rare one: the control
failing at a carrying host's rate leaves the library to the same rate test, PASS or FAIL; at the
rate of a host that does not carry it, the scenario is NOT-MEASURED, with the counts a row would be
read from. A play of zenoh-pico's whose own session did not open (`unopened`) is no play of its
scenario, which nothing then asked of the machine: it is a sample of no rate, the pair it began leaves the
library unplayed and counts to the cap, and a scenario no row declares is then read on the library's own
play, PASS where it passes and NOT-MEASURED where it does not (`Runner.beside_unopened`). A play of the
library whose zenoh-pico peer ended at its own open (`peer_unopened`) measured nothing of the library either,
and is said so: the scenario is then played with the library on both its sides (`Runner.own_play`), and in a pair
it is no sample. One that zenoh-pico passes on some machines of a host and not on others is declared by its
cause in zenoh-pico's text and by no host (`MACHINE_CANNOT_CARRY`): it passes on one pair where the
control and the library both pass, and either failing its play is the first pair of more, since the cause
loses zenoh-pico's plays and the library's alike. Where the control failed, it is judged the same way, the
library FAILing where it fails more often. Where the library alone failed, the pairs are read for that alone
(`Runner.carried_once`): FAIL where it fails more often than the control. Where the pairs leave the library
without a verdict, on a machine that cannot carry it or before any rate is read, the scenario is read on the
library on both its sides: PASS where that play passes or its plays fail at a carrying host's rate, else
NOT-MEASURED, since the cause loses the library's plays too. Nothing read before a play says which
machine is which, so what the machine gives is said beside the verdict (`machine_gives`). A declared
scenario whose control does not build is read from that build, which every pair would make again:
NOT-CARRIED where the host's compiler is declared to refuse the program (`HOST_CANNOT_COMPILE`), else NOT-MEASURED with the reason, and
played in neither case. A scenario judged on pairs plays, in its turn, the fewest pairs any outcomes
can decide it in (`deciding_pairs`), and a declared one is started only where the deadline leaves it
those pairs, so none is left undecided after fewer for want of time; its further pairs play after
every other scenario, each scenario an even share of the time the deadline leaves, up to
`SEQUENTIAL_PAIRS`. Pairs that stop undecided (at the cap or at the deadline) are NOT-MEASURED,
never a pass, with the counts and what stopped them. `--no-control` skips the control, for a
narrowed run by hand and for a push, which then does not play a scenario its host is declared not to carry
(NOT-CARRIED) rather than read the host's failure as the library's, and plays one some machines cannot carry
with the library on both its sides alone.

TIMING (`--measure N --measure-bound S`, with `--only`) is a diagnosis, not a verdict: each scenario or
script case named is played N times held to S seconds in the place of its own bound (no shorter), the control's
play and the library's in turn (the library's alone with `--no-control`), and each play is read
against its own bound: ended within it, ended late (every process that ends ended, passing, the last
past it), stalled (one did not end within S), ended failing, or measured nothing, with when each
process ended (`Runner.timed`). A program a script stops has no end to read, and a restore case, whose
waits are its script's and whose every program is stopped, says only whether its checks held. Exit 0 when
every play was played and measured something, else 1.

WHAT IS KEPT (`--keep-output DIR`): a line that is not a pass is read with the last `TAIL_LINES` lines of
each process, which is its end and not its cause; with the option, every output of each play that is
not a pass, its control's among them, is copied whole to `DIR/<scenario>/<play>`, one file a start of
each process and one a router, as the play ends, so a caller's limit that cuts the run leaves what was
played before it. Beside them `sockets.json` says what no output does (`sockets_of`): of each process and each
router its exit status, its starts, the datagrams the kernel dropped at its UDP sockets and the second of the
last; the UDP counters of the play's network as it started and ended; and the buffers that network gives a
socket. Only the play can read them: a sandbox's network is gone when it returns.

THE DEADLINE (`--until`, seconds since the epoch) is the caller's own limit: a scenario whose plays
could outlast it is not started and is NOT-MEASURED with the reason, so the limit never cuts a play
and every scenario still has its line and the run its tally.

THE COMPILER is looked for before anything is built: `cc` (and `c++` for a C++ program) on Linux,
MSVC's `cl` in the environment `vcvarsall.bat` sets up on Windows (`Host.compiler_missing`). A host
without it cannot judge the library: every scenario is NOT-MEASURED with the reason, and nothing is
built. A program that does not compile or link is said with the last `COMPILE_TAIL_LINES` lines the
compiler and the linker printed under its verdict line, on the library and on the control alike.

## What a run provides itself

A host library's run provides what it builds over, each where it first needs it, by the one script
that owns its pin (`Provisions`): the pinned kconfiglib (`scripts/provision-kconfiglib.sh`) before the
profile is resolved, the router at its pin (`scripts/build-zenohd.sh`) unless `--zenohd` hands one,
and, where zenoh-pico built as the same build has the tls/ link, the Mbed TLS 3
(`scripts/install-mbedtls.sh`) in the prefix `--mbedtls` names, else the artifact root's. Each script
leaves what it finds right as it is, so a slot that holds none of them, a lane, bx and a developer's
shell give one verdict; a script that fails refuses the run, naming itself. A package's run is
provided by its action and provides nothing.

## Built once, played in parts

A run's builds and its plays can be split: `--build-into DIR` builds zenoh-pico as the control of the
library (on Linux the library of the profile too; on Windows the library is the package's) and every
program the scenarios of the sets asked in the library's arm build against either (`builds_of`), in a
directory of their own, as many side by side as the run was given room for (`wz_jobs.programs`), and copies
what a play reads into DIR: the headers of the two libraries, each
program, and the libraries, at the same paths under it, each program loading them by a path from its own
directory on Linux (`$ORIGIN`, `run_path_words`) and from beside it on Windows, so DIR plays from wherever
it is moved. `DIR/manifest.json` names every path from DIR and records
each library as a run reads it (its label, header directory, shared libraries, the switches its
header states, its arm, its tls/ link, what it was instrumented with), each build (its executable, or why it did not
build), the sets, the digest of every file of DIR, and the inputs it is a build of with their digest: the
host and the width; on Linux the checkout's tree (`tree_root.identity`), the profile, what the library is
instrumented with and the flags of that, and what rustc, cargo, cc, c++ and cmake say they are; on Windows the checkout's commit, the package's
name, commit and digest, and the pinned MSVC toolset and CMake, with which alone such a tree is built; and the
digest of those inputs and of the build that compiled the programs (`built_at`).
DIR must be empty, and on Linux outside the checkout or under a path git ignores. `--prebuilt DIR`
then plays the scenarios asked (`--sets` else the sets it was built for) as a run plays them, building
nothing: it is refused where the inputs of this checkout and host, and the
package and the width asked, differ from the ones DIR records, naming each part, since a stale build
judges nothing; where a file of DIR is missing, another, or not its own; and before any play
where DIR holds no build a scenario asked needs. A tree of a package plays on any Windows host, one with
no compiler too: what a program needs of its host it is told as it runs (THE NETWORK).

A package's programs are made of its headers and import libraries and not of its DLL, so one tree serves
every package that differs in the DLL alone. `--build-into DIR --from TREE` compiles nothing: it copies
TREE, a tree of a package, into DIR with the DLLs of ZIP beside the programs built against the library.
That the two are alike is read here, of ZIP and of this checkout, and never taken from a name or a time:
the manifest of a package's tree states its `materials` (`package_materials`), each file by the
digest of its bytes, and every compile, link and CMake command a build of the tree here now would run, all
its arguments in their order, with the variables that change what they make (INCLUDE, LIB, LIBPATH, CL, _CL_,
LINK, _LINK_ and CMake's). The commands are made anew for the comparison and never read of TREE; in
them the build's temporary directory, the package's in it and the checkout stand by set names, which the
materials' `schema` states, and a build that is about to run a command its materials do not state ends
there. What CMake made of them is stated beside them (`generated`: each header by its name and digest): two whole
builds of equal materials that made other headers show materials that leave something out (`generated_apart`).
Any field of the materials that differs refuses TREE, the field named with both values, as does a
TREE whose files are not as its manifest states. DIR's manifest states as its inputs what it is played for, and
in `built_at` the build that compiled its programs, the first one through any number of such copies; of a
tree built whole the two are one. A run of such a DIR says so in its first line. `--package ZIP
--materials` prints the materials a tree of ZIP built here now would state, as JSON, and builds nothing.

`--part K/N` plays the K-th of N parts of the scenarios asked, so N runs, at once on one host or each on
its own, play every one of them once between them. The parts are made even by the seconds each
scenario took in the run the record holds of the host, width and arm (`part_seconds`, `parts_of`), and
by nothing else, so N runs of one checkout make the same parts without telling each other; a scenario a run
without the control leaves unplayed takes none of them, nor does one no play judges (`unplayed`); scenarios that
would disturb each other's pass if two parts played them at once are in one part (`ONE_PART`). Each run's
verdict is its part's alone: the whole passed where all N runs did. Layer Zpu plays two parts of one tree
side by side on Linux, and the action plays the parts its caller asks for (`parts`) so on Windows.

## What a pass is

A program that should end exits 0 within its scenario's bound; one that runs until stopped is still
running when it is stopped; every witness line of the scenario was printed by the process it names;
and no program compiled to the stub `main` of a header that lacks a switch it needs, read two ways:
the text the stubs print, and the executable importing the call its body makes from the library
(`z_open` for a program with a session), read with `nm` on Linux and `dumpbin /imports` on Windows.
A one-shot program that can lose a race with a declaration still on its way through the router (a
get, a put, a ping) is started again, up to its scenario's attempts, while its peer stays up. A
script case passes when every check its script makes holds, and nothing else is asked of it.

UNDER A SANITIZER (`--sanitizer`, a host library's run; on Linux scripts/verify.sh, Layers Vasan and
Vtsan): the library is the package build as above, its profile, its limits and policies, its
`capi-nostd` profile and configuration, built by the nightly crates/wz-fuzz pins with rustc's
AddressSanitizer or ThreadSanitizer and its standard library rebuilt under it, in a target directory
of its own; the flags are given to the host's target, which cargo joins with the configuration's
own. A library that imports nothing of the sanitizer's runtime was not instrumented, and the run is
refused. Each program built against it is compiled with the C compiler's same sanitizer and linked
against that nightly's runtime of it, whole and its symbols exported, which the library's
instrumentation calls into. zenoh-pico, the control and every peer, is built as without one. A
process built against the library whose output holds a sanitizer's report fails its scenario, and
its processes run with the sanitizer's options the caller states, else with leaks not read (the
library keeps its pools for the process's life unless the program gives them back) and the first
report fatal. Ten of zenoh-pico's test programs race with themselves, reading with no lock what
their own callback or thread writes (`PROGRAM_OWN_RACES`, each by its file, its functions and its
variables). Under ThreadSanitizer they run on past a report, and every report is read: one whose two
accesses both have such a named function innermost, on a line that names the variable, is counted and
passed over, and any other, one access of the library's enough, fails the scenario as before.
The receiver of the perf pair ends on one droppable message sent behind a flood, and a library under a
sanitizer reads that flood several times slower than the control, built without one, so which play
hears its end says how slow the sanitizer is. Built against such a library it is held to all but that
end where the kernel was dropping datagrams at its socket to the last (`end_dropped`).

On Windows the sanitizer is AddressSanitizer alone, MSVC's compiler having no other, and the DLL is
the package's link (`pico_windows_package.release_link_commands`: the profile, its limits and
policies, `capi-nostd` and its configuration, the package's link arguments) for the host's width
under rustc's AddressSanitizer, its standard library rebuilt under it, linked by the MSVC toolset's
`link.exe` in the place of the toolchain's own linker: rustc links MSVC's runtime of the sanitizer
through that linker alone (`/INFERASANLIBS`), and the library's build script leaves a link by it
to the Windows SDK's libraries. The DLL is held to import functions of the toolset's runtime DLL of
the sanitizer, read with `dumpbin /imports`, and refused where it imports none. Each program built
against it is compiled with `cl /fsanitize=address`, as a package's programs are under
`pico_windows_package.py --test ZIP --sanitizer address`, and runs with the DLL and the toolset's
runtime DLL beside it, the one runtime of the process. Under the sanitizer the DLL takes the
toolset's C runtime, which that runtime stands on, in the place of its own (`wz-msvc-runtime`,
whose build script names it), and so that runtime's entry, which runs the image's initializers,
the sanitizer's constructor among them, which registers the DLL's globals; before the library is
judged, a control proves it (`windows_global_control`): a DLL of one global built the same way and
with the same C runtime (`crates/wz-msvc-asan-probe`), whose read one byte past that global must
end in the sanitizer's report and whose read inside it must not, or the run is refused. The router is handed to the run
(`--zenohd`): a Windows host provides nothing itself.

UNDER COVERAGE (`--coverage LEVEL`, a tree built once on Linux, and `--profiles DIR`, its plays): the library is
the package build as above, under rustc's source-based coverage at LEVEL (`block`, `branch` or
`condition`, the ones rustc takes), built by the same pinned nightly in a target directory of its own, the
flags given to the host's target as a sanitizer's are; its standard library is the toolchain's, which is not
measured. A library without the map, the counters or the runtime that writes them was not instrumented, and
the build is refused. The manifest states the level and the flags (`inputs.instrumentation`), the
toolchain, and the instrumented library's path (`libraries.W.link`), which is what a reader of the profiles
gives llvm-cov. Every process of a play that has a program built against the library is told to write its
profile to `DIR/<scenario id>/%c%p-%m.profraw` (`LLVM_PROFILE_FILE`), through the play's sandbox, so the
profiles of one scenario are one directory; `%c` keeps the counters in the file as they are counted, so a
program that is stopped leaves them. A play of the library that leaves no profile is a failure of its
scenario, and a scenario whose directory holds profiles already is refused. The two options are one door:
a tree under coverage is played with `--profiles` alone, and a tree under none never with it. Such a tree
is no library to measure: `--measure` and `--record-seconds` refuse it, and the size verdict and both
packages refuse an instrumented image by what it holds (`instrumentation.marks`).

One verdict line per scenario and library (`pico-upstream on <host> <width>: <id> on <library>:`
then PASS, FAIL with the reason, or NOT-MEASURED with the reason), and after each scenario's turn
a line of the seconds it took, which names no library (`Runner.took`), appended to GITHUB_STEP_SUMMARY
when that is set, with the tail of each process's output (or of the compiler's, for a program that
did not build) under a line that is not PASS. A scenario its host is declared not to carry is none of the host's:
it is in no count but its own, its line says why, and it FAILs once the control passes it. Exit 0 every other
scenario passed on the library and at least one did; 1 the library failed one; 3 it failed none and one could not
be measured, or none passed, so a run that played nothing is no pass (`run_status`); 2 a refusal (an input that
is not what it claims, or a build every scenario needs that did not happen). A build only some scenarios need (the Mbed TLS crypto library
beside the TLS configuration test, `provide_crypto`) that does not happen refuses nothing: those
scenarios are NOT-MEASURED with its reason, and the rest are judged.
"""

from __future__ import annotations

import argparse
import ast
import base64
import concurrent.futures
import contextlib
import ctypes
import difflib
import hashlib
import io
import ipaddress
import itertools
import json
import math
import os
import pathlib
import random
import re
import select
import shlex
import shutil
import signal
import socket
import subprocess
import sys
import tarfile
import tempfile
import threading
import time
import types
import zipfile
from dataclasses import KW_ONLY, dataclass, field, replace
from typing import Callable

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import capi_library_build  # noqa: E402  the headers a package of a library carries
import pico_windows_package as pwp  # noqa: E402  the package's reader and compiler, the library's build pieces
from artifact_root import artifact, artifact_dir  # noqa: E402  where the checkout's products are
from instrumentation import COVERAGE_LEVELS, NONE, PROFILE_SUFFIX, SANITIZERS, WINDOWS_ASAN_GLOBALS, Instrumentation  # noqa: E402  what a build is under
import elf_facts  # noqa: E402  the reader of an ELF, whose test images the selftest reads
import profile_input  # noqa: E402  the profile a library is built from, registered here or kept outside
import wz_config  # noqa: E402  the declaration, the feature table and the reference's switches
import sequential_rates  # noqa: E402  Wald's test on failure rates, for a scenario a host does not carry
import jobs as wz_jobs  # noqa: E402  the one count of every pool's workers
# lane-digest: builds in . crates/wz-msvc-asan-probe -- the library its programs link, and the sanitizer's probe
# lane-digest: names crates/wz-fuzz -- the toolchain it pins is read of its file

ROOT = pathlib.Path(__file__).resolve().parents[2]
CRATES = ROOT / "crates"
PICO = ROOT / "vendor" / "zenoh-pico"
HARNESS = CRATES / "wz-capi-pico" / "tests" / "c" / "upstream"
UNBUFFERED = HARNESS / "unbuffered_stdout.c"
MSVC_POSIX = HARNESS / "msvc-posix"
TASK_CALLS = HARNESS / "pico_task_calls.c"
# The unit that gives every program the addresses of its play, the two calls of the public API a program's
# compile names otherwise to reach it, and the unit beside the programs that start upstream's TCP proxy,
# which the linker puts before the proxy's own constructor.
PLAY_ADDRESSES = HARNESS / "play_addresses.c"
PLAY_CALLS = ("zp_config_insert=wz_play_config_insert", "z_config_default=wz_play_config_default")
PROXY_PORT = HARNESS / "play_proxy_port.c"
# Upstream's TCP proxy as both runs of its programs compile it (this one and the integration lane's).
PROXY = HARNESS / "proxy_peer_gone.c"
PROXY_WRAP = "-Wl,--wrap=tcp_proxy_create"
# The Mbed TLS the library vendors: a program's own calls of Mbed TLS are linked with its crypto
# library on the library's side (`Program.crypto`, `vendored_crypto`).
VENDORED_MBEDTLS = ROOT / "vendor" / "mbedtls"
VENDORED_CRYPTO = ROOT / "vendor" / "tf-psa-crypto"
# The integration lane's file, whose replacements a program it also runs carries here
# (`Program.lane_corrections`): one statement of each replacement for the two runs of the program.
INTEGRATION_LANE = CRATES / "wz-integration-tests" / "tests" / "it" / "files" / "pico_upstream_api_tests_on_wz.rs"

HOSTS = ("linux", "windows")
SETS = ("tests", "c11", "c99", "windows", "scripts")
# The sets a host compiles: zenoh-pico's Windows programs call the Windows API, which Linux has not.
# `scripts` is zenoh-pico's test scripts, each case played as the script plays it (`SCRIPT_CASES`).
HOST_SETS = {"linux": ("tests", "c11", "c99", "scripts"), "windows": ("tests", "windows", "c11", "c99", "scripts")}
# The router's locator in a program's arguments, and its port in a witness, filled in when the
# router is up: a Hello is read as this router's by the port among its locators, since another
# router on the same network answers a scout too.
ROUTER = "{router}"
PORT = "{port}"
# A listener the harness gives a scenario of two peers and no router: `LISTEN` in the arguments
# of both is `tcp/127.0.0.1:<a port the play holds>`, the first process listening on it and the second
# dialling it.
LISTEN = "{listen}"
# The router's `tls/` listener in a program's arguments (`Scenario.tls`): `tls/127.0.0.1:<its port>`.
TLS_ROUTER = "{tls_router}"
# How long a router gets to accept and to say its scout listener is up, a process to say it is up,
# and the pause after it did before the other side starts: a declaration crosses the router in well
# under it.
ROUTER_READY_S = 30.0
# The router's log level, and the line it logs once its group socket is bound and joined
# (wz-integration-tests' ZENOHD_SCOUT_LINE): nothing sends a lost Scout again, so a scout must not
# go out before it. The filter is a prefix of zenoh's targets.
ROUTER_LOG = "z=debug"
ROUTER_SCOUT_LINE = "Listening scout messages on "
# What zenohd logs for each listener it opened, in the order it was given them (zenoh's
# `Runtime::add_listener`, debug), whatever the link: the locator as the link bound it, so the port the
# system gave a listener asked for port 0. It is the router's readiness and where its ports are read.
ROUTER_LISTENING = re.compile(r"Listener added: (\w+)/(\S+?):(\d+)(?=[\s?#]|$)")
READY_S = 30.0
SETTLE_S = 2.0
# What a side that prints nothing when it is up gets before the other starts.
QUIET_START_S = 4.0
# How long the witnesses of a one-shot program get after it ended: its peer prints what it got.
GRACE_S = 3.0
POLL_S = 0.1
# How long an upstream API test gets: several walk a matrix with a sleep per cell.
TEST_BOUND_S = 400.0
# What the stub `main` of a test or an example prints when its header lacks a switch it needs.
STUB_MARKERS = ("Missing config token to build this test", "ERROR: Zenoh pico was compiled without")
TAIL_LINES = 40
# The files a play writes what its processes and its routers print to, in the play's own directory, one
# a start of each: what `--keep-output` keeps whole of a play that is not a pass.
OUTPUT_SUFFIXES = (".log", ".out", ".err")
# What a program that did not compile or link is read with: the end of what the compiler and the
# linker printed, which holds their error and the command that failed.
COMPILE_TAIL_LINES = 20
# The namespace sandbox (scripts/lib/netns-sandbox.sh, over netns-topology.sh): a network
# namespace of its own with `lo` up and one multicast-capable interface the default route leaves
# by, made without sudo. On Linux every scenario plays inside one when the host gives it, so the
# router a scout finds is the scenario's and a fixed port or group of a program is its alone, at the
# addresses the program's text names; a play gets this much longer than its scenario's bound before the
# sandbox is taken as stuck. A play on the host's own network has addresses of its own instead
# (`PlayAddresses`).
SANDBOX = ROOT / "scripts" / "lib" / "netns-sandbox.sh"
TOPOLOGY = ROOT / "scripts" / "lib" / "netns-topology.sh"
SANDBOX_GRACE_S = 60.0
# The nightly an instrumented library is built by: the one scripts/verify.sh and
# scripts/pico-c-program.sh build theirs with.
NIGHTLY_PINS = CRATES / "wz-fuzz" / "rust-toolchain.toml"
# The first line of a sanitizer's report, as scripts/verify.sh reads one.
SANITIZER_REPORT = re.compile(r"^.*(?:(?:WARNING|ERROR): (?:ThreadSanitizer|AddressSanitizer)"
                              r"|SUMMARY: (?:ThreadSanitizer|AddressSanitizer)).*$", re.M)
# The addresses zenoh-pico's programs and scripts fix: the group every default config scouts on, the group
# its peers meet in and the one its CI hands `routed_peer_client.py`, and the port of their router.
SCOUT_GROUP = "224.0.0.224:7446"
LINK_GROUP = "224.0.0.224:7447"
FIXED_GROUPS = (SCOUT_GROUP, LINK_GROUP, "224.0.0.123:7447")
FIXED_ROUTER_PORT = 7447
# A locator's link, host, port and the rest of it.
LOCATOR_RE = re.compile(r"(\w+)/(\[[^\]]+\]|[^:/#?]+):(\d+)(.*)")


class Unstated(Exception):
    """A build of a package's tree was about to run a command its materials do not state (`Windows.hold_to_plan`).
    No `Refusal`, which the build of a part may take for that part's alone (`provide_crypto`)."""


class Refusal(Exception):
    """The run will not be made as asked."""


# ---------------------------------------------------------------------------
# The programs
# ---------------------------------------------------------------------------


@dataclass(frozen=True)
class Program:
    """One of zenoh-pico's programs (`path` under `vendor/zenoh-pico`) and how upstream builds it.
    `body` is the call a compiled body imports from the library, whose absence is a stub `main`
    (None: the program has no stub arm). `proxy`: upstream's CMake links `tests/utils/tcp_proxy.c`
    (`PROXY` here) and defines `Z_ADVANCED_PUBSUB_TEST_USE_TCP_PROXY` for it on a Unix. `corrections` are
    `(found, replacement)` pairs, each `found` occurring once in the program, made in order;
    `lane_corrections` names the `Build` of the integration lane whose corrections follow them.
    `task_calls`: the library under test is linked with `TASK_CALLS` beside the program. A program
    whose file is C++ (`cxx`) is compiled as upstream's `tests/cpp` CMake project compiles it.
    `tls`: its body is its arm of the tls/ link (`tls_guard`). `crypto`: it calls Mbed TLS itself,
    and is linked with an Mbed TLS crypto library (`Library.crypto`). `iface_lo`: how many times its
    text writes the group interface `#iface=lo`, in whose place a play on a host with no interface of
    that name states the adapter the host sends the group by (`PlayAddresses`). `arms`: the threading arms it plays
    in, True zenoh-pico's multi-threaded one (`Z_FEATURE_MULTI_THREAD 1`). `needs_off`: the other switches its
    text, its corrections made, gates its code on being off (`gate_needs_off`); against a header that
    states one of them on it compiles to the stub `main` its gate leaves (`played_by_header`). `needs_on`: those of
    `LOCAL_DELIVERY` its gate needs on (`gate_needs_on`), which zenoh-pico's default build leaves off;
    against a header that does not state one of them on it is that stub too."""

    path: str
    body: str | None = "z_open"
    proxy: bool = False
    corrections: tuple[tuple[str, str], ...] = ()
    lane_corrections: str | None = None
    task_calls: bool = False
    tls: bool = False
    crypto: bool = False
    iface_lo: int = 0
    arms: tuple[bool, ...] = (True,)
    needs_off: tuple[str, ...] = ()
    needs_on: tuple[str, ...] = ()

    @property
    def name(self) -> str:
        return pathlib.PurePosixPath(self.path).stem

    @property
    def set(self) -> str:
        return set_of(self.path)

    @property
    def cxx(self) -> bool:
        return self.path.endswith(".cpp")


def set_of(path: str) -> str:
    """The set a program of zenoh-pico's tree belongs to, by its directory."""
    parent = pathlib.PurePosixPath(path).parent.as_posix()
    sets = {"tests": "tests", "tests/cpp": "tests", "examples/unix/c11": "c11", "examples/unix/c99": "c99",
            "examples/windows": "windows"}
    if parent not in sets:
        raise Refusal(f"{path} is in no set of zenoh-pico's programs this runner knows")
    return sets[parent]


def test(name: str, **kw) -> Program:
    return Program(f"tests/{name}.c", **kw)


def c11(name: str, **kw) -> Program:
    return Program(f"examples/unix/c11/{name}.c", **kw)


def c99(name: str, **kw) -> Program:
    return Program(f"examples/unix/c99/{name}.c", **kw)


def win(name: str, **kw) -> Program:
    return Program(f"examples/windows/{name}.c", **kw)


# zenoh-pico's two threading arms, True the multi-threaded one, as a header states
# `Z_FEATURE_MULTI_THREAD`, and what a verdict line calls each.
BOTH_ARMS = (True, False)
ARM_WORDS = {True: "multi-threaded", False: "single-threaded"}

# The term of the peer tests' gates that asks for a build that does not deliver a session's own puts to its
# own subscribers. Their bodies are written for either build: where a header states the session-local
# switches on, they declare their publisher and querier for remote destinations alone
# (`vendor/zenoh-pico/tests/z_test_peer_unicast.c` @ `pub_opts.allowed_destination = Z_LOCALITY_REMOTE;`,
# `qry_opts.allowed_destination = Z_LOCALITY_REMOTE;`), so each session hears only the other three, as
# the counts the programs assert are written for. The term alone keeps them off such a library, and
# their correction drops it (`local_delivery_guard`).
NO_LOCAL_DELIVERY_TERM = "Z_FEATURE_LOCAL_SUBSCRIBER == 0 && "
# zenoh-pico's switches of a session's delivery to its own entities, off in its default build
# (`vendor/zenoh-pico/cmake/feature_config.cmake` @ `set(Z_FEATURE_LOCAL_SUBSCRIBER 0`). A library
# whose header leaves one off lacks nothing of the default API, so a test of the switch is not played on
# it (`Program.needs_on`), where a program whose gate needs any other switch on is a stub that fails.
LOCAL_DELIVERY = ("Z_FEATURE_LOCAL_SUBSCRIBER", "Z_FEATURE_LOCAL_QUERYABLE")
# zenoh-pico's own tests of those switches, each with the one it tests.
LOCAL_TESTS = {"z_api_local_subscriber_test": ("Z_FEATURE_LOCAL_SUBSCRIBER",),
               "z_api_local_queryable_test": ("Z_FEATURE_LOCAL_QUERYABLE",)}

# The API tests that need no network have no stub arm, so they import no particular call. They play in
# both threading arms, as upstream's build of each runs them (its CMake's tests, which its CI job
# `st_build` runs in the single-threaded arm).
ALONE_TESTS = ("z_api_null_drop_test", "z_api_double_drop_test", "z_api_bytes_test", "z_api_encoding_test")
ROUTED_TESTS = ("z_api_alignment_test", "z_api_liveliness_test", "z_api_cancellation_test", "z_api_matching_test",
                "z_api_connectivity_test", "z_api_queryable_test", "z_api_advanced_pubsub_test",
                "z_api_callback_drop_on_undeclare_test", "z_api_batching_test", "z_client_test")
# `z_client_test` reads zenoh-pico's private layer for what it prints and for the lists it keeps its
# entities in; the integration lane replaces each such read with the public call that means the same
# (`CLIENT_TEST_PUBLIC_API` there), and the program carries the same replacements here. A hundred
# keys, subscribers, queryables and publishers, a hundred thousand puts, ten thousand fragmented puts
# of 100,000 bytes and ten thousand gets, each phase waited on for up to 60 s.
CLIENT_TEST_CORRECTIONS = "CLIENT_TEST_PUBLIC_API"
# `z_open_test` counts a session's peers off zenoh-pico's private transport and states two listen
# locators by a private call; the integration lane replaces the count with the public one and leaves out
# the case no public call can state (`OPEN_TEST_PUBLIC_API` there), and the program carries the same
# replacements here.
OPEN_TEST_CORRECTIONS = "OPEN_TEST_PUBLIC_API"
# `z_api_advanced_pubsub_test` drops a link's bytes for longer than the lease and expects the link to
# hold, which zenoh-pico's once-a-lease look alone does; the integration lane shortens the waits of those
# cases (`ADVANCED_PUBSUB_WITHIN_THE_LEASE` there, with the reason), and the program carries the same here.
ADVANCED_PUBSUB_CORRECTIONS = "ADVANCED_PUBSUB_WITHIN_THE_LEASE"
ROUTED_CORRECTIONS = {"z_client_test": CLIENT_TEST_CORRECTIONS,
                      "z_api_advanced_pubsub_test": ADVANCED_PUBSUB_CORRECTIONS}
TEST_BOUND_OF = {"z_client_test": 900.0}
PROXIED_TESTS = ("z_api_advanced_pubsub_test", "z_api_callback_drop_on_undeclare_test")
# The loopback ports the test programs listen on by their own text (`Scenario.listens`), which another
# process of the host holding one would fail for a reason that is not the library's: a play on the host's
# own network gives each a port it holds in its place.
FIXED_NETWORK = {
    "z_api_connectivity_test": tuple(range(7448, 7465)),
    "z_api_advanced_pubsub_test": (9000,),
    "z_api_callback_drop_on_undeclare_test": (9000,),
    "z_api_batching_test": (12345,),
    "z_api_local_queryable_test": (10000,),
    "z_test_peer_unicast": (7447, 7448, 7449),
    "z_tls_config_test": (7447,),
    "z_open_test": tuple(range(18101, 18106)) + tuple(range(18111, 18118)) + tuple(range(18121, 18124)),
}

# zenoh-pico's other test programs of `tests/` that call its public API, each played as upstream's own
# CI or its CMake plays it (`scenarios` below). `z_wildcard_subscription_test` runs as upstream wrote
# it: it prints its publisher's private entity id once, a member of zenoh-pico's publisher struct the
# program reads out of its own storage, which a drop-in whose handles are opaque leaves as the program
# had it. Nothing of the program's verdict reads that number (its counts and its exit status do), so
# the line it prints is the harness's fact and not the library's. `z_test_peer_unicast` and
# `z_test_peer_multicast` start their sessions with zenoh-pico's own task calls (`TASK_CALLS`).
# `z_tls_config_test` is the tls/ link's: its two sessions meet over `tls/` with the root, the
# certificate and the key it carries, each encoded with Mbed TLS's own base64 (`Program.crypto`).
# `z_open_test` is upstream's test of its own open, its private reads replaced as the integration lane
# replaces them (`OPEN_TEST_CORRECTIONS`), its sessions on the loopback ports its text fixes.
PROGRAM_TESTS = ("z_wildcard_subscription_test", "z_multi_pubsub_test", "z_multi_queryable_test",
                 "z_condvar_wait_until_test", "z_test_fragment_tx", "z_test_fragment_rx", "z_perf_tx", "z_perf_rx",
                 "z_test_peer_unicast", "z_test_peer_multicast", "z_tls_config_test", "z_open_test")
# zenoh-pico's C++ test programs (`tests/cpp`, its own CMake project over the installed library):
# each is the subject once, and the call its body imports is its stub check (it compiles to an
# empty `main` without `Z_FEATURE_UNSTABLE_API` and `Z_FEATURE_QUERY`).
CXX_TESTS = {"z_cpp_clone_test": "z_cancellation_token_new"}

C11_EXAMPLES = ("z_advanced_pub", "z_advanced_sub", "z_bytes", "z_get", "z_get_attachment", "z_get_channel",
                "z_get_lat", "z_get_liveliness", "z_info", "z_liveliness", "z_ping", "z_pong", "z_pub",
                "z_pub_attachment", "z_pub_thr", "z_pull", "z_put", "z_querier", "z_queryable",
                "z_queryable_attachment", "z_queryable_channel", "z_queryable_lat", "z_scout", "z_sub",
                "z_sub_attachment", "z_sub_channel", "z_sub_liveliness", "z_sub_thr")
C99_EXAMPLES = ("z_get", "z_info", "z_pong", "z_pub", "z_pull", "z_put", "z_queryable", "z_scout", "z_sub")
WINDOWS_EXAMPLES = ("z_get", "z_info", "z_pong", "z_pub", "z_pull", "z_put", "z_queryable", "z_scout",
                    "z_sub")
# The examples of zenoh-pico's single-threaded arm, a subscriber and a publisher that step their
# session themselves (`zp_spin_once`), in each set; each compiles to its stub in the other arm.
ST_EXAMPLES = ("z_pub_st", "z_sub_st")
# What a body imports where it is not `z_open`: the scout opens no session, and the bytes program
# has no stub arm at all.
BODY_OF = {"z_scout": "z_scout", "z_bytes": None}


def example(make, name: str) -> Program:
    return make(name, body=BODY_OF.get(name, "z_open"))


# zenoh-pico's programs of the tls/ link gate their body on `Z_FEATURE_LINK_TLS`, which in zenoh-pico's
# own header also declares its TLS stream over the headers of Mbed TLS 3. A header of wz states that
# switch 0 and the link by `ZEXT_FEATURE_LINK_TLS` (deploy/wz-config.toml, `header_unstated`), so the
# guard is read as either: it asks each library's header whether its build carries the tls/ link, the
# one question it asks. The body calls the public API with the `Z_CONFIG_TLS_*` keys, which every
# header defines
# (`vendor/zenoh-pico/include/zenoh-pico/config.h.in` @ `#define Z_CONFIG_TLS_ROOT_CA_CERTIFICATE_KEY 0x4B`).
TLS_SWITCH = "Z_FEATURE_LINK_TLS == 1"
TLS_EITHER = "(Z_FEATURE_LINK_TLS == 1 || ZEXT_FEATURE_LINK_TLS == 1)"


def tls_guard(guard: str) -> tuple[tuple[str, str], ...]:
    """The correction of a TLS program's guard, its whole `#if` line `guard`: the switch read as either."""
    return ((guard, guard.replace(TLS_SWITCH, TLS_EITHER)),)


# The line of each peer test's gate that holds `NO_LOCAL_DELIVERY_TERM`, as upstream wrote it.
PEER_UNICAST_GATE = ("    Z_FEATURE_MULTI_THREAD == 1 && Z_FEATURE_LOCAL_SUBSCRIBER == 0 && "
                     "Z_FEATURE_UNICAST_PEER == 1 && "
                     "                \\\n")
PEER_MULTICAST_GATE = ("    Z_FEATURE_MULTI_THREAD == 1 && Z_FEATURE_LOCAL_SUBSCRIBER == 0 && "
                       "defined Z_FEATURE_UNSTABLE_API\n")


def local_delivery_guard(line: str) -> tuple[tuple[str, str], ...]:
    """The correction of a peer test's gate, its line `line`: `NO_LOCAL_DELIVERY_TERM` dropped, every other
    term as upstream wrote it. A line without the term is refused, so the correction cannot become one that
    changes nothing."""
    if line.count(NO_LOCAL_DELIVERY_TERM) != 1:
        raise Refusal(f"a peer test's gate line holds {NO_LOCAL_DELIVERY_TERM.strip()} "
                      f"{line.count(NO_LOCAL_DELIVERY_TERM)} times, not once: {line.strip()}")
    return ((line, line.replace(NO_LOCAL_DELIVERY_TERM, "")),)


# The root, the certificate and the key the TLS examples carry in their text, each base64 of a PEM (the
# `*_BASE64` keys read them so), and the file of the router's tls/ listener each is written to.
INLINE_PEMS = {"SERVER_CA_PEM": "ca.pem", "SERVER_CERT_PEM": "server.pem", "SERVER_KEY_PEM": "server-key.pem"}
INLINE_PEM_RE = re.compile(r'static const char (SERVER_(?:CA|CERT|KEY)_PEM)\[\] =\s*((?:"[^"\n]*"\s*)+);')


def inline_pems(text: str, name: str) -> dict[str, bytes]:
    """The files the material a TLS program's text carries makes, by file name; refused when the text
    lacks one of `INLINE_PEMS` or one is not base64 of a PEM, so a constant upstream moves reds rather
    than leaving a router with nothing to listen with."""
    found: dict[str, bytes] = {}
    for m in INLINE_PEM_RE.finditer(text):
        joined = "".join(re.findall(r'"([^"\n]*)"', m.group(2)))
        try:
            pem = base64.b64decode(joined, validate=True)
        except ValueError:
            raise Refusal(f"{name}'s {m.group(1)} is not base64") from None
        if not pem.startswith(b"-----BEGIN "):
            raise Refusal(f"{name}'s {m.group(1)} is not base64 of a PEM")
        found[m.group(1)] = pem
    missing = sorted(set(INLINE_PEMS) - set(found))
    if missing:
        raise Refusal(f"{name} carries no {', '.join(missing)} in its text")
    return {INLINE_PEMS[key]: pem for key, pem in found.items()}


# The interface zenoh-pico's multicast programs write into their locators. zenoh-pico on Windows reads
# `iface` as an adapter's name, the GUID the system knows it by
# (`vendor/zenoh-pico/src/link/transport/udp/udp_multicast_windows.c` @
# `if (_z_str_eq(tmp->AdapterName, iface) == true) {`), and no adapter is named `lo`: a play on a Windows
# host states the name of the adapter the host sends the group by in that place (`PlayAddresses`), at run
# time, so a program is built once for every host. Not the loopback adapter's: zenoh-pico there joins the
# group on the adapter it is named and sends by the host's own choice, since the socket it sends on names
# the interface by the address it is bound to, every address
# (`vendor/zenoh-pico/src/link/transport/udp/udp_multicast_windows.c` @
# `(const char *)&((SOCKADDR_IN *)lsockaddr)->sin_addr.s_addr, addrlen) < 0)) {`), so named any other
# adapter no session of it hears another.
IFACE_LO = "#iface=lo"
# The group those programs join (`vendor/zenoh-pico/tests/z_perf_rx.c` @
# `llocator = "udp/224.0.0.224:7447#iface=lo";`), by which `group_source` asks the host its route.
PICO_GROUP = ("224.0.0.224", 7447)
# Each adapter of a Windows host as .NET lists it: its id (the adapter name zenoh-pico compares), its
# status and its IPv4 addresses.
ADAPTERS_PS = ("[System.Net.NetworkInformation.NetworkInterface]::GetAllNetworkInterfaces() | ForEach-Object { "
               "$n = $_; $a = @($n.GetIPProperties().UnicastAddresses | "
               "Where-Object { $_.Address.AddressFamily -eq 'InterNetwork' } | "
               "ForEach-Object { $_.Address.ToString() }) -join ','; "
               "'{0}|{1}|{2}' -f $n.Id, $n.OperationalStatus, $a }")


def windows_adapter_of(listing: str, address: str) -> str | None:
    """The id of the adapter that is up and holds the IPv4 `address` in a listing of `ADAPTERS_PS`."""
    for line in listing.splitlines():
        words = line.strip().split("|")
        if len(words) == 3 and words[0] and words[1] == "Up" and address in words[2].split(","):
            return words[0]
    return None


def group_source(group: tuple[str, int] = PICO_GROUP) -> str | None:
    """The address this host sends `group` from when a socket names no interface, read off a connected
    datagram socket, which sends nothing; None when the host has no route to it."""
    with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as asked:
        try:
            asked.connect(group)
        except OSError:
            return None
        return asked.getsockname()[0]


PROGRAM_LIST = (
    [test(n, body=None, arms=BOTH_ARMS) for n in ALONE_TESTS]
    + [test(n, proxy=n in PROXIED_TESTS, lane_corrections=ROUTED_CORRECTIONS.get(n))
       for n in ROUTED_TESTS]
    + [test(n, needs_on=on) for n, on in LOCAL_TESTS.items()]
    + [test("z_wildcard_subscription_test"),
       test("z_multi_pubsub_test"), test("z_multi_queryable_test"),
       test("z_condvar_wait_until_test", body="z_condvar_wait_until"),
       test("z_open_test", lane_corrections=OPEN_TEST_CORRECTIONS),
       test("z_test_fragment_tx", iface_lo=1), test("z_test_fragment_rx", iface_lo=1), test("z_perf_tx", iface_lo=1),
       test("z_perf_rx", iface_lo=1),
       test("z_test_peer_unicast", task_calls=True, corrections=local_delivery_guard(PEER_UNICAST_GATE)),
       test("z_test_peer_multicast", task_calls=True, iface_lo=4,
            corrections=local_delivery_guard(PEER_MULTICAST_GATE)),
       test("z_tls_config_test", tls=True, crypto=True, corrections=tls_guard("#if Z_FEATURE_LINK_TLS == 1\n"))]
    + [Program(f"tests/cpp/{n}.cpp", body=body) for n, body in CXX_TESTS.items()]
    + [example(c11, n) for n in C11_EXAMPLES]
    + [c11("z_pub_tls", tls=True,
           corrections=tls_guard("#if Z_FEATURE_PUBLICATION == 1 && Z_FEATURE_LINK_TLS == 1\n")),
       c11("z_sub_tls", tls=True,
           corrections=tls_guard("#if Z_FEATURE_SUBSCRIPTION == 1 && Z_FEATURE_LINK_TLS == 1\n"))]
    + [example(c99, n) for n in C99_EXAMPLES]
    + [example(win, n) for n in WINDOWS_EXAMPLES]
    + [make(n, arms=(False,)) for make in (c11, c99, win) for n in ST_EXAMPLES]
)
PROGRAMS = {p.path: p for p in PROGRAM_LIST}

# zenoh-pico's programs of the same directories that are not run here, each with its reason.
# A program that reads zenoh-pico's private structs as members or links its `_z_*` helpers measures zenoh-pico's
# internals, not the public C ABI that is the contract of a drop-in: it is run on neither library, and the
# completeness scoreboard counts it on neither (`private_internals`). Each reason names the private reads.
_PRIVATE = ("reaches zenoh-pico's private layer, which a drop-in whose handles are opaque does not have; the "
            "integration lane pins the symbols it lacks")


def _private(reads: str) -> str:
    return f"{_PRIVATE}: {reads}"


_PRIVATE_SOURCE_INFO = _private(
    "its callback takes each sample as a `_z_sample_t` and reads its kind, payload and source info as struct "
    "members, the payload with `_z_bytes_len` and `_z_bytes_to_buf`")
_PRIVATE_ADMIN_SPACE = _private(
    "it reads the session's transport, mode, id and admin-space queryable id as members of the struct "
    "`_Z_RC_IN_VAL` yields, builds its keys with `_z_keyexpr_append_substr`, keeps its replies in a list "
    "(`_z_list_push`, `_z_list_find`, `_z_list_len`, `_z_list_free`), walks a transport's peers "
    "(`_z_slist_len`, `_z_slist_next`, `_z_slist_value`) and matches text with `_z_strstr`")
_PRIVATE_TIMESTAMP = _private(
    "it builds pico's session struct itself with `_z_session_init`, `_z_session_generate_zid` and "
    "`_z_session_clear`, sets pico's clock through `_z_timestamp_set_time_since_epoch_override` and compares "
    "stamps with `_z_timestamp_cmp` and `_z_timestamp_ntp64_from_time`")
# A ping that puts the moment it declares its publisher, then waits for the echo with no bound. zenoh-pico's
# write filter opens only when the router answers the publisher's interest (src/net/filtering.c: a filter
# is made active), and a put through an active filter sends nothing and returns success, so the first put
# is lost and the program waits for ever: on zenoh-pico itself, every start, on this host. No option of
# the program changes that, so it measures nothing of the library under it. Its pong is measured against
# the C11 ping, which waits 50 ms before it puts (examples/unix/c11/z_ping.c).
_RACES_ITS_FILTER = ("puts the moment it declares and waits with no bound, so it loses its own write filter's "
                     "race on zenoh-pico itself; its pong is measured against the C11 ping")
NOT_RUN = {
    "examples/unix/c99/z_ping.c": _RACES_ITS_FILTER,
    "examples/windows/z_ping.c": _RACES_ITS_FILTER,
    "tests/z_api_admin_space_test.c": _PRIVATE_ADMIN_SPACE,
    "tests/z_api_source_info_test.c": _PRIVATE_SOURCE_INFO,
    "tests/z_api_timestamp_test.c": _PRIVATE_TIMESTAMP,
}


def private_internals() -> set[str]:
    """The programs left out because they reach zenoh-pico's private layer (`_PRIVATE`)."""
    return {path for path, why in NOT_RUN.items() if why.startswith(_PRIVATE)}


def population(pico: pathlib.Path) -> set[str]:
    """The programs of zenoh-pico's tree this runner answers for: every example of the three example
    directories, every `z_api_*_test` of `tests/`, every C++ program of `tests/cpp`, and the client
    test and the other test programs of public calls (`PROGRAM_TESTS`) the tree has. The rest of
    `tests/` tests zenoh-pico's private code, or is a script (`script_population`); the release-proof
    ledger places each of them."""
    out = {p.relative_to(pico).as_posix() for d in ("examples/unix/c11", "examples/unix/c99", "examples/windows")
           for p in (pico / d).glob("*.c")}
    out |= {p.relative_to(pico).as_posix() for p in (pico / "tests").glob("z_api_*_test.c")}
    out |= {p.relative_to(pico).as_posix() for p in (pico / "tests" / "cpp").glob("*.cpp")}
    out |= {f"tests/{n}.c" for n in ("z_client_test",) + PROGRAM_TESTS if (pico / "tests" / f"{n}.c").is_file()}
    return out


# ---------------------------------------------------------------------------
# The scenarios
# ---------------------------------------------------------------------------


@dataclass(frozen=True)
class Proc:
    """One process of a scenario: a program, its arguments (`ROUTER` filled in), whether it ends by
    itself (exit 0 expected) or runs until stopped, and the text it prints once it is up."""

    program: str
    args: tuple[str, ...] = ()
    ends: bool = True
    ready: str | None = None


@dataclass(frozen=True)
class Scenario:
    """The subject, built against the library under test; its peer, always zenoh-pico's own build;
    which of a pair starts first (`subject`, or None for the peer; a lone subject names none); the
    lines that must be printed, by role (`subject` or `peer`), as regular expressions over the
    output with its line ends made LF (`PORT` the router's port); whether a router is started;
    whether a program of it finds that router by multicast scouting, which then must be up; the loopback
    ports its programs listen on by their text (`FIXED_NETWORK`); how many times the second
    process may be started; how long one start of it may take before it is started again; the
    bound of the whole scenario; the hosts it plays on; and whether its router also listens on
    `tls/` with the root, the certificate and the key the subject carries in its text
    (`inline_pems`), handed to a program as `TLS_ROUTER`. `fed_by`: the role whose messages alone the
    other process ends on, so `FED_GRACE_S` after that role's process ended nothing is left that could
    end it, and the play is over. `fed_says`: of a scenario whose feeder may lose the message that end waits on,
    the line the fed process prints once it hears the last of what comes before that message, and the one it
    prints once it ended (`end_dropped`)."""

    subject: Proc
    peer: Proc | None = None
    first: str | None = None
    witnesses: tuple[tuple[str, str], ...] = ()
    router: bool = True
    scouts: bool = False
    listens: tuple[int, ...] = ()
    attempts: int = 1
    attempt_s: float | None = None
    bound_s: float = 90.0
    router_port: int | None = None
    hosts: tuple[str, ...] = HOSTS
    tls: bool = False
    fed_by: str | None = None
    fed_says: tuple[str, str] | None = None

    @property
    def id(self) -> str:
        program = PROGRAMS[self.subject.program]
        return f"{program.set}/{program.name}"


E = ("-e", ROUTER)
PING_ROUNDS = ("-n", "20", "-w", "500")
UP = "Press CTRL-C"
PONG_UP = "Pong app is running"
# What the programs print, made into the witnesses below.
SUB_GOT_PUB = r">> \[Subscriber\] Received \('demo/example/zenoh-pico-pub'"
SUB_GOT_PUT = r">> \[Subscriber\] Received \('demo/example/zenoh-pico-put'"
PULLED = r">> \[Subscriber\] Pulled \('demo/example/zenoh-pico-pub'"
# A queryable replies on the key of the query it was asked (`z_query_keyexpr`), so a reply is read by
# its form: a key under demo/example and a payload, not an error and not the final notification.
GOT_REPLY = r"(?m)^>> Received (PUT )?\('demo/example/[^']*': '[^']*'\)$"
GOT_QUERY = r">> \[Queryable handler\] Received Query 'demo/example/"
ATTACHED = r"with attachment:"
ROUTER_ID = r"Routers IDs:\n [0-9a-f]{2,}"
# `z_whatami_to_view_string` names a router "Router" (zenoh-pico src/api/api.c), so does every Hello line.
HELLO_ROUTER = r"Hello \{ zid: Some\([0-9A-F]+\), whatami: \"Router\"[^\n]*:" + PORT + "\""
NUMBERS = r"(?m)^[0-9]+$"
RATES = r"(?m)^[0-9]+\.[0-9]{3}$"
ALIVE = r"New alive token \('group1/zenoh-pico'\)"
DROPPED = r"Dropped token \('group1/zenoh-pico'\)"
ADVANCED_GOT = r">> \[Advanced Subscriber\] Received PUT \('demo/example/zenoh-pico-pub'"


def p(path_of, name: str, args: tuple[str, ...] = (), ends: bool = True, ready: str | None = None) -> Proc:
    return Proc(path_of(name).path, args, ends, ready)


def scenarios_of(dialect, routed_by_argument: bool) -> list[Scenario]:
    """The pairs every example set has: a subscriber, a publisher, a put, a get, a queryable, a pull,
    an info, a scout and a ping and pong, each the subject once. `routed_by_argument`: the set's
    programs take the router as `-e`; otherwise they find it by scouting."""
    e = E if routed_by_argument else ()
    # Ending after one sample is the C11 subscriber's `-n`; the other sets have no such option.
    sub_once = e + ("-n", "1") if dialect is c11 else e
    sub_ends = dialect is c11
    pub_n = e + ("-n", "10") if dialect in (c11, c99) else e
    pub_ends = dialect in (c11, c99)
    ping_args = (e + PING_ROUNDS) if dialect is c11 else PING_ROUNDS
    pong_ready = PONG_UP if dialect is c11 else None
    # The C11 pong takes the router as `-e`; the C99 and Windows pongs take no argument and scout.
    pong_args = E if dialect is c11 else ()
    queryable_ends = dialect is c11
    queryable_args = e + ("-n", "1") if dialect is c11 else e
    # A set whose programs take no locator finds the router by scouting, and so do the C99 ping and
    # pong, which take none either.
    scouting = not routed_by_argument
    ping_scouts = dialect is not c11
    # Only the C11 ping is a scenario: the C99 and Windows pings lose their own write filter's race
    # on zenoh-pico itself (`_RACES_ITS_FILTER`, in `NOT_RUN`).
    pings = [
        Scenario(p(dialect, "z_ping", ping_args), p(dialect, "z_pong", pong_args, ends=False, ready=pong_ready),
                 witnesses=(("subject", NUMBERS),), attempts=3, attempt_s=10.0, bound_s=90.0,
                 scouts=ping_scouts),
    ] if dialect is c11 else []
    return pings + [
        Scenario(p(dialect, "z_sub", sub_once, ends=sub_ends, ready=UP), p(dialect, "z_pub", e, ends=False),
                 first="subject", witnesses=(("subject", SUB_GOT_PUB),), scouts=scouting),
        Scenario(p(dialect, "z_pub", pub_n, ends=pub_ends), p(dialect, "z_sub", e, ends=False, ready=UP),
                 witnesses=(("peer", SUB_GOT_PUB),), scouts=scouting),
        Scenario(p(dialect, "z_put", e), p(dialect, "z_sub", e, ends=False, ready=UP),
                 witnesses=(("peer", SUB_GOT_PUT),), attempts=3, scouts=scouting),
        Scenario(p(dialect, "z_get", e), p(dialect, "z_queryable", e, ends=False, ready=UP),
                 witnesses=(("subject", GOT_REPLY),), attempts=3, scouts=scouting),
        Scenario(p(dialect, "z_queryable", queryable_args, ends=queryable_ends, ready=UP), p(dialect, "z_get", e),
                 first="subject", witnesses=(("subject", GOT_QUERY), ("peer", GOT_REPLY)), attempts=3,
                 scouts=scouting),
        Scenario(p(dialect, "z_pull", e, ends=False, ready="Pulling data every"), p(dialect, "z_pub", e, ends=False),
                 first="subject", witnesses=(("subject", PULLED),), scouts=scouting),
        Scenario(p(dialect, "z_info", e, ends=dialect is win), witnesses=(("subject", ROUTER_ID),), scouts=scouting),
        Scenario(p(dialect, "z_scout"), witnesses=(("subject", HELLO_ROUTER),), scouts=True),
        # The pong of a set whose ping races its own write filter is answered by the C11 ping, which
        # waits 50 ms for its declarations before it puts (`z_ping.c` of examples/unix/c11).
        Scenario(p(dialect, "z_pong", pong_args, ends=False, ready=pong_ready), p(c11, "z_ping", E + PING_ROUNDS),
                 first="subject", witnesses=(("peer", NUMBERS),), attempts=3, attempt_s=10.0,
                 scouts=ping_scouts),
    ]


# The latency pair's two peers: the queryable listens, the querier dials it.
LAT_QUERYABLE = ("-m", "peer", "-l", LISTEN)
LAT_QUERIER = ("-m", "peer", "-e", LISTEN, "-n", "50", "-w", "500")


def c11_only_scenarios() -> list[Scenario]:
    """The C11 programs the other sets do not have."""
    return [
        Scenario(p(c11, "z_bytes"), router=False),
        Scenario(p(c11, "z_pub_attachment", E + ("-n", "10")), p(c11, "z_sub_attachment", E, ends=False, ready=UP),
                 witnesses=(("peer", SUB_GOT_PUB), ("peer", ATTACHED))),
        Scenario(p(c11, "z_sub_attachment", E + ("-n", "1"), ready=UP), p(c11, "z_pub_attachment", E, ends=False),
                 first="subject", witnesses=(("subject", SUB_GOT_PUB), ("subject", ATTACHED))),
        Scenario(p(c11, "z_get_attachment", E), p(c11, "z_queryable_attachment", E, ends=False, ready=UP),
                 witnesses=(("subject", GOT_REPLY), ("subject", ATTACHED)), attempts=3),
        Scenario(p(c11, "z_queryable_attachment", E + ("-n", "1"), ready=UP), p(c11, "z_get_attachment", E),
                 first="subject", witnesses=(("subject", GOT_QUERY), ("subject", ATTACHED), ("peer", GOT_REPLY)),
                 attempts=3),
        Scenario(p(c11, "z_get_channel", E), p(c11, "z_queryable", E, ends=False, ready=UP),
                 witnesses=(("subject", GOT_REPLY),), attempts=3),
        Scenario(p(c11, "z_queryable_channel", E, ends=False, ready="Creating Queryable"), p(c11, "z_get", E),
                 first="subject", witnesses=(("subject", GOT_QUERY), ("peer", GOT_REPLY)), attempts=3),
        Scenario(p(c11, "z_sub_channel", E, ends=False, ready="Declaring Subscriber"), p(c11, "z_pub", E, ends=False),
                 first="subject", witnesses=(("subject", SUB_GOT_PUB),)),
        Scenario(p(c11, "z_querier", E + ("-n", "5")), p(c11, "z_queryable", E, ends=False, ready=UP),
                 witnesses=(("subject", GOT_REPLY),)),
        Scenario(p(c11, "z_liveliness", E + ("-t", "3")), p(c11, "z_sub_liveliness", E, ends=False, ready=UP),
                 witnesses=(("peer", ALIVE), ("peer", DROPPED))),
        Scenario(p(c11, "z_sub_liveliness", E, ends=False, ready=UP), p(c11, "z_liveliness", E + ("-t", "3")),
                 first="subject", witnesses=(("subject", ALIVE), ("subject", DROPPED))),
        Scenario(p(c11, "z_get_liveliness", E), p(c11, "z_liveliness", E, ends=False, ready=UP),
                 witnesses=(("subject", r">> Alive token \('group1/zenoh-pico'\)"),), attempts=3),
        Scenario(p(c11, "z_advanced_pub", E, ends=False), p(c11, "z_advanced_sub", E, ends=False, ready=UP),
                 witnesses=(("peer", ADVANCED_GOT),)),
        Scenario(p(c11, "z_advanced_sub", E, ends=False, ready=UP), p(c11, "z_advanced_pub", E, ends=False),
                 first="subject", witnesses=(("subject", ADVANCED_GOT),)),
        # The throughput pair runs 20 s on the publisher's side and 23 s on the subscriber's, and
        # prints a rate only for a window that counted a sample; neither says when it is up.
        Scenario(p(c11, "z_pub_thr", E), p(c11, "z_sub_thr", E), witnesses=(("peer", RATES),), bound_s=120.0),
        Scenario(p(c11, "z_sub_thr", E), p(c11, "z_pub_thr", E), first="subject", witnesses=(("subject", RATES),),
                 bound_s=120.0),
        # The latency pair as two peers on one link, the querier dialling the queryable's listener:
        # the querier gets the moment it declares, and its write filter (zenoh-pico
        # src/net/filtering.c) opens only on a declaration it already holds. Through a router a client
        # holds none until the router answers its interest, after that first get, which is then never
        # sent and the program waits on it for ever; a peer that has read what its peer declared answers a
        # new interest from that at once (`_z_interest_replay_declare`). Whether it has read it by then is
        # the program's race, so no play of the pair is a verdict (`PROGRAM_RACES`); `--measure` plays it.
        # The queryable answers for 20 s, the querier's 50 round trips end well inside them.
        Scenario(p(c11, "z_get_lat", LAT_QUERIER), p(c11, "z_queryable_lat", LAT_QUERYABLE),
                 witnesses=(("subject", NUMBERS),), router=False, bound_s=60.0),
        Scenario(p(c11, "z_queryable_lat", LAT_QUERYABLE), p(c11, "z_get_lat", LAT_QUERIER), first="subject",
                 witnesses=(("peer", NUMBERS),), router=False, bound_s=60.0),
        # The tls/ pair: the subject is a client of the router's tls/ listener, which listens with the
        # root, the certificate and the key the subject carries and verifies by its default, without
        # the name; its counterpart is the program of the same role over the router's TCP listener,
        # which zenoh-pico's build has on every host.
        Scenario(p(c11, "z_pub_tls", ("-e", TLS_ROUTER, "-n", "10")), p(c11, "z_sub", E, ends=False, ready=UP),
                 witnesses=(("peer", SUB_GOT_PUB),), tls=True),
        Scenario(p(c11, "z_sub_tls", ("-e", TLS_ROUTER, "-n", "1"), ready=UP), p(c11, "z_pub", E, ends=False),
                 first="subject", witnesses=(("subject", SUB_GOT_PUB),), tls=True),
    ]


def test_scenarios() -> list[Scenario]:
    """Each API test alone, or beside a router with its locator as `argv[1]`, or, a test of the
    session-local switches, beside a router its two default configs find by scouting; its own asserts
    the verdict."""
    alone = [Scenario(p(test, n), router=False, bound_s=TEST_BOUND_S) for n in ALONE_TESTS]
    routed = [Scenario(p(test, n, (ROUTER,)), bound_s=TEST_BOUND_OF.get(n, TEST_BOUND_S),
                       listens=FIXED_NETWORK.get(n, ()))
              for n in ROUTED_TESTS]
    local = [Scenario(p(test, n), scouts=True, bound_s=TEST_BOUND_S, listens=FIXED_NETWORK.get(n, ()))
             for n in LOCAL_TESTS]
    return alone + routed + local


# What the fragment pair prints, the lines `tests/fragment.py` holds it to.
FRAGMENT_SENT = r"\[tx\]: Sending packet on test/zenoh-pico-fragment, len: 10000"
FRAGMENT_GOT = (r"\[rx\]: Received packet on test/zenoh-pico-fragment, len: 10000, validity: 1, "
                r"qos \{priority: 4, cong_ctrl: 1\}")
# What the receiving side of the perf pair prints for a length it counted, and once the end packet came.
PERF_COUNTED = r"(?m)^End test for pkt len: [0-9]+, msg nb: [0-9]+, time ms: [0-9]+$"
PERF_ENDED = r"(?m)^End of test$"
# What it prints as it hears the first of the last length the sending side puts before its end packet.
PERF_LAST = r"(?m)^Starting test for pkt len: 8$"
# How long the sending side puts each length (`TEST_DURATION_US`), the last one up to its end packet.
PERF_LENGTH_S = 10.0
PERF_UP = "Start listening."
# Any argument puts the perf pair in its peer arm, both sides in the group below with no router; its
# client arm (no argument) is not judged (`ARMS_NOT_JUDGED`).
PERF_PEER = ("peer",)
# How long a process that ends only on what another sends gets once that other ended (`Scenario.fed_by`):
# what is still to come then is what its socket's buffer holds, which a reader that runs at all empties in
# well under it.
FED_GRACE_S = 10.0
# The router release the client arm's stall was measured against; the selftest holds it to the
# router's pin (`zenohd_pin`), so a pin that moves leaves this reason unproven until the arm is
# played again at the new release.
PERF_CLIENT_MEASURED_AT = "1.10.2"
_PERF_CLIENT_ARM = (f"the stock zenohd {PERF_CLIENT_MEASURED_AT} stops forwarding to the receiving side partway through, under the drop "
                    "congestion control the pair puts with (zenoh-pico's default), so the end packet never arrives: "
                    "with zenoh-pico on both sides it stalled in this runner (11 of 12 control plays of Platform runs "
                    "47994178989, 48069704321 and 48121151063 on Windows; 2 of 2 of Nightly run 48298372495 on "
                    "Linux) and outside it (zenoh-pico's own make build of the pin and the router on its defaults, "
                    "started by hand: 4 of the 4 plays that opened their sessions, the router's link to the receiver "
                    "idle with nothing queued either way and every router thread asleep after the sender exited 0), "
                    "while the peer arm of the same build ended 6 of 6")
# The arm of a program that no scenario plays, by scenario id, where the scenario plays it in another
# arm, each with why that arm cannot be judged.
ARMS_NOT_JUDGED = {
    ("tests/z_perf_tx", "client"): _PERF_CLIENT_ARM,
    ("tests/z_perf_rx", "client"): _PERF_CLIENT_ARM,
}
# The second half of `z_test_peer_unicast`, which it prints only after the first half's asserts held.
PEER_CONNECTIONS = r"Test connections\.\.\. Ok"
# What each node of `z_test_peer_multicast` prints as it receives from the others.
PEER_MULTICAST_HEARD = tuple(("subject", rf">> \[{what} {n}\] Received \('test/")
                             for what in ("Subscriber", "Queryable")
                             for n in range(4))


def program_test_scenarios() -> list[Scenario]:
    """The other test programs of public calls (`PROGRAM_TESTS`), each the subject once, played as
    zenoh-pico plays them: the wildcard test beside a router with its locator as `argv[1]` (its
    CMake's `api.sh`); the two multi tests beside a router they find by scouting, as a default
    config does; the condition variable test alone (`add_test`); the fragment pair in its client
    arm through a router on the port it dials, both orders, held to the lines `tests/fragment.py`
    reads; the perf pair in its peer arm in the group it joins on `lo`, both orders, the receiving
    side ending on the end packet (`PERF_PEER`), which nothing but the sending side gives it
    (`Scenario.fed_by`); the unicast peer test alone, its four sessions on
    the ports it fixes (upstream's `unicast_peer_test` job); the multicast peer test alone, its four
    sessions in the group it fixes on `lo` (upstream's `multicast_peer_test` job), on a Windows
    host on the adapter it sends the group by (`PlayAddresses`); the TLS configuration test alone
    (`add_test`), its two sessions on the port it fixes; the open test alone (`add_test`), its sessions on the
    ports it fixes; and each C++ program alone (`add_test` of `tests/cpp`).
    The peer arm of the fragment pair joins the same group on `lo`, and `fragment.py` plays it
    (`SCRIPT_CASES`); no script or CI job of zenoh-pico at the pin plays the perf pair in either
    arm, so it has no case there."""
    # The pair's client arm dials the router on this port, written in its text.
    fixed = {"router_port": FIXED_ROUTER_PORT}
    return [
        Scenario(p(test, "z_wildcard_subscription_test", (ROUTER,)), bound_s=TEST_BOUND_S),
        Scenario(p(test, "z_multi_pubsub_test"), scouts=True, bound_s=TEST_BOUND_S),
        Scenario(p(test, "z_multi_queryable_test"), scouts=True, bound_s=TEST_BOUND_S),
        Scenario(p(test, "z_condvar_wait_until_test"), router=False, bound_s=60.0),
        Scenario(p(test, "z_test_fragment_tx"), p(test, "z_test_fragment_rx", ends=False),
                 witnesses=(("subject", FRAGMENT_SENT), ("peer", FRAGMENT_GOT)), **fixed),
        Scenario(p(test, "z_test_fragment_rx", ends=False), p(test, "z_test_fragment_tx"), first="subject",
                 witnesses=(("subject", FRAGMENT_GOT),), **fixed),
        # The sending side puts each of 18 lengths for 10 s.
        Scenario(p(test, "z_perf_tx", PERF_PEER), p(test, "z_perf_rx", PERF_PEER, ready=PERF_UP), router=False,
                 witnesses=(("peer", PERF_COUNTED), ("peer", PERF_ENDED)), fed_by="subject",
                 fed_says=(PERF_LAST, PERF_ENDED), bound_s=300.0),
        Scenario(p(test, "z_perf_rx", PERF_PEER, ready=PERF_UP), p(test, "z_perf_tx", PERF_PEER), first="subject",
                 router=False, witnesses=(("subject", PERF_COUNTED), ("subject", PERF_ENDED)), fed_by="peer",
                 fed_says=(PERF_LAST, PERF_ENDED), bound_s=300.0),
        Scenario(p(test, "z_test_peer_unicast"), router=False, witnesses=(("subject", PEER_CONNECTIONS),),
                 listens=FIXED_NETWORK["z_test_peer_unicast"], bound_s=200.0),
        # Each of the four nodes puts five samples and queries five times; each asserts it received
        # fifteen of each from the other three, and the asserts are the verdict.
        Scenario(p(test, "z_test_peer_multicast"), router=False, witnesses=PEER_MULTICAST_HEARD, bound_s=120.0),
        # A peer listens on tls/127.0.0.1:7447 and a client dials it, one put between them; its exit
        # status is the verdict (`add_test`).
        Scenario(p(test, "z_tls_config_test"), router=False,
                 listens=FIXED_NETWORK["z_tls_config_test"], bound_s=60.0),
        # Its cases open sessions on the loopback ports it fixes, each with its own connect or listen
        # timeout of a second or two; its asserts and its exit status are the verdict (`add_test`).
        Scenario(p(test, "z_open_test"), router=False, listens=FIXED_NETWORK["z_open_test"], bound_s=180.0),
    ] + [Scenario(Proc(f"tests/cpp/{n}.cpp"), router=False, bound_s=60.0) for n in CXX_TESTS]


def single_thread_scenarios() -> list[Scenario]:
    """The examples of zenoh-pico's single-threaded arm, in each set its subscriber and its publisher,
    each the subject once and the other its peer, as `scenarios_of` pairs those of the other arm: the
    C11 and C99 programs take the router as `-e` and a count as `-n`; the Windows ones take no
    argument, find the router by scouting and run until stopped."""
    out = []
    for dialect in (c11, c99, win):
        counted = dialect is not win
        e = E if counted else ()
        out += [
            Scenario(p(dialect, "z_sub_st", e + ("-n", "1") if counted else e, ends=counted, ready=UP),
                     p(dialect, "z_pub_st", e, ends=False),
                     first="subject", witnesses=(("subject", SUB_GOT_PUB),), scouts=not counted),
            Scenario(p(dialect, "z_pub_st", e + ("-n", "10") if counted else e, ends=counted),
                     p(dialect, "z_sub_st", e, ends=False, ready=UP),
                     witnesses=(("peer", SUB_GOT_PUB),), scouts=not counted),
        ]
    return out


SCENARIOS = (test_scenarios() + program_test_scenarios() + scenarios_of(c11, True) + c11_only_scenarios()
             + scenarios_of(c99, True) + scenarios_of(win, False) + single_thread_scenarios())
SCENARIO_BY_ID = {sc.id: sc for sc in SCENARIOS}



# ---------------------------------------------------------------------------
# zenoh-pico's test scripts
# ---------------------------------------------------------------------------
#
# Each case of a script is played as the script plays it: the same programs with the same arguments,
# started in the same order with the same pauses, stopped as it stops them, beside a router started
# as its CI job starts one, and held to the values it holds them to. The values are read out of the
# script's own text at the pin (`ScriptText`), so a script upstream changes reds here rather than
# being judged by a stale copy. The script itself is not run: it reads its programs from the CMake
# build tree of zenoh-pico (`build/examples`), and the drop-in's programs are built by this runner
# against the library under test. What a case could not take from a script word for word (a pico
# debug line the script waits on) is said where the case is written.

SCRIPTS = "scripts"
# A placeholder in a case's arguments or listeners: the multicast-capable interface other than `lo`
# the host's network gives (upstream's CI picks the first such with `ip -o link`).
IFACE = "{iface}"
# A status the script reads off a program it stopped with SIGINT (Python's `-SIGINT`), which this
# runner reads as stopped (None) on every host: a Windows process has no SIGINT, and is ended.
SCRIPT_SIGINT = -2
# A placeholder in a case's arguments or listeners: the directory the case plays in, where it makes its
# certificates, which the script names `$TESTDIR` (`ScriptCase.certificates`).
TESTDIR = "{testdir}"


@dataclass(frozen=True)
class ScriptText:
    """A value of a script's text: the literal assigned to `name` in `function` (None: at module
    level), the `index`-th such assignment in the text's order, or the pattern `re.compile` is called
    with there (`regex`)."""

    function: str | None
    name: str
    index: int = 0
    regex: bool = False


@dataclass(frozen=True)
class ScriptProc:
    """One program a script case starts, under `role`: its program and arguments; the status the
    script holds it to (a value of its text, a literal for a shell script, or None: unchecked); the
    texts it must print (each a value of the script's text, a substring, or a pattern when it is
    one); what the script replaces in the output before it reads it; whether its standard error
    must be empty; whether the texts are read from its standard error (`memory_leak.py` reads
    valgrind's report there); and whether the script holds it to fail, any status but 0
    (`tls_verify.sh`'s refused handshakes)."""

    role: str
    program: str
    args: tuple[str, ...] = ()
    status: ScriptText | int | None = None
    texts: tuple[ScriptText, ...] = ()
    normalise: tuple[tuple[str, str], ...] = ()
    quiet: bool = False
    reads_err: bool = False
    fails: bool = False


@dataclass(frozen=True)
class RouterPlan:
    """The router a script case plays beside: its listeners (none: the harness's own on a free
    port, for programs that find it by scouting), its multicast scouting, whether a program of
    the case finds it by scouting, and the file of the case's directory it reads its configuration
    from (`-c`), which the case writes from its script (`ScriptCase.certificates`). `group_batch`:
    its group states the library's group batch (`zenohd_words`): zenohd's group states the lesser
    of its link batch and 8,192 and ignores a Join that states another, and every member of a group
    states one batch alike, so a case whose programs join its group plays at the library's."""

    listen: tuple[str, ...] = ()
    scouting: bool = True
    found_by_scout: bool = False
    config: str | None = None
    group_batch: bool = False


@dataclass(frozen=True)
class ScriptCase:
    """One case of one of zenoh-pico's test scripts (`script` under `vendor/zenoh-pico`).

    `kind` is how it plays: `alone` (its one program to its end), `pair` (the first program, a pause
    of `delay_s`, the second; then the one `waits_for` names to its end, a pause of `after_s`, and
    the other stopped as `stopped_as` says: `sigint`, `q` written to its standard input, or `none`, waited
    for to end by itself), or `restore` (the link and router faults of `connection_restore.py`, the
    test function `test` with its `timeout_s`). `quotes` are texts that must occur in a file of
    zenoh-pico's tree (path, text): the command lines and the CI arguments the case copies, so a case
    whose source moved is a finding. `tool` is a host program the script runs its programs under.
    `certificates`: the case first writes the files its script writes and runs the `openssl`
    commands it runs (`script_tls_steps`), in the directory it plays in (`TESTDIR`), and needs the
    tls/ link of the library. `arms`: the threading arms it plays in (`Program.arms`), each of
    which every program it starts plays in."""

    script: str
    name: str
    kind: str
    procs: tuple[ScriptProc, ...]
    router: RouterPlan | None = None
    hosts: tuple[str, ...] = HOSTS
    bound_s: float = 90.0
    delay_s: float = 0.0
    waits_for: str | None = None
    after_s: float = 0.0
    stopped_as: str = "sigint"
    test: str | None = None
    timeout_s: float = 0.0
    tool: tuple[str, ...] = ()
    quotes: tuple[tuple[str, str], ...] = ()
    certificates: bool = False
    arms: tuple[bool, ...] = (True,)

    @property
    def id(self) -> str:
        return f"{SCRIPTS}/{pathlib.PurePosixPath(self.script).stem}/{self.name}"

    @property
    def programs(self) -> tuple[str, ...]:
        return tuple(proc.program for proc in self.procs)

    def ends(self, role: str) -> bool:
        """Whether the program of `role` is to end by itself: not the one of a pair the script stops, nor any of a
        restore case, which are stopped once the test is through."""
        return self.kind == "alone" or (self.kind == "pair" and (self.stopped_as == "none" or role == self.waits_for))


def ex(name: str) -> str:
    """A C11 example's path: `build/examples` of upstream's scripts is the Unix C11 set."""
    return c11(name).path


ATTACHMENT = "tests/attachment.py"
MODULARITY = "tests/modularity.py"
NO_ROUTER = "tests/no_router.py"
ROUTED = "tests/routed.sh"
ROUTED_PEER_CLIENT = "tests/routed_peer_client.py"
MEMORY_LEAK = "tests/memory_leak.py"
FRAGMENT = "tests/fragment.py"
RESTORE = "tests/connection_restore.py"
TLS_VERIFY = "tests/tls_verify.sh"
SINGLE_THREAD = "tests/single_thread.py"
PICO_CI = ".github/workflows/ci.yml"
PICO_CMAKE = "CMakeLists.txt"

# The router upstream's CI starts for the scripts that scout: a stock zenohd, its defaults.
SCOUTED = RouterPlan(found_by_scout=True)
# What `attachment.py` makes of a timestamp before it reads the subscriber's output.
TIMESTAMP_BLANKED = ((r"    with timestamp: \d+\n", "    with timestamp: \n"),)


def attachment_cases() -> list[ScriptCase]:
    def t(function: str, name: str) -> ScriptText:
        return ScriptText(function, name)

    common = {"router": SCOUTED, "delay_s": 2.0, "after_s": 2.0}
    return [
        ScriptCase(ATTACHMENT, "pub_and_sub", "pair", (
            ScriptProc("sub", ex("z_sub_attachment"), ("-n", "5"), t("pub_and_sub", "z_sub_expected_status"),
                       (t("pub_and_sub", "z_sub_expected_output"),), TIMESTAMP_BLANKED),
            ScriptProc("pub", ex("z_pub_attachment"), ("-n", "5"), t("pub_and_sub", "z_pub_expected_status"),
                       (t("pub_and_sub", "z_pub_expected_output"),))),
            waits_for="pub", quotes=((ATTACHMENT, "/z_sub_attachment -n 5\""), (ATTACHMENT, "/z_pub_attachment -n 5\""),
                                     (ATTACHMENT, "re.sub(r'    with timestamp: \\d+\\n', '    with timestamp: \\n'")),
            **common),
        ScriptCase(ATTACHMENT, "query_and_queryable", "pair", (
            ScriptProc("queryable", ex("z_queryable_attachment"), ("-n", "1"),
                       t("query_and_queryable", "z_queryable_expected_status"),
                       (t("query_and_queryable", "z_queryable_expected_output"),)),
            ScriptProc("query", ex("z_get_attachment"), (), t("query_and_queryable", "z_query_expected_status"),
                       (t("query_and_queryable", "z_query_expected_output"),))),
            waits_for="query",
            quotes=((ATTACHMENT, "/z_queryable_attachment -n 1\""), (ATTACHMENT, "/z_get_attachment\"")),
            **common),
    ]


def single_thread_cases() -> list[ScriptCase]:
    """`single_thread.py`'s one case, in the single-threaded arm as upstream's CI job `st_build` plays
    it: the subscriber of that arm for ten samples, two seconds, then the publisher for ten, beside a
    router both find by scouting; each waited for to end by itself and held to its status and output."""
    def t(name: str) -> ScriptText:
        return ScriptText("pub_and_sub", name)

    return [
        ScriptCase(SINGLE_THREAD, "pub_and_sub", "pair", (
            ScriptProc("sub", ex("z_sub_st"), ("-n", "10"), t("z_sub_expected_status"),
                       (t("z_sub_expected_output"),)),
            ScriptProc("pub", ex("z_pub_st"), ("-n", "10"), t("z_pub_expected_status"),
                       (t("z_pub_expected_output"),))),
            router=SCOUTED, delay_s=2.0, waits_for="pub", stopped_as="none",
            quotes=((SINGLE_THREAD, '/z_sub_st -n 10"'), (SINGLE_THREAD, '/z_pub_st -n 10"'),
                    (PICO_CI, "Z_FEATURE_MULTI_THREAD: 0"), (PICO_CI, "python3 ./build/tests/single_thread.py")),
            arms=(False,)),
    ]


def modularity_cases() -> list[ScriptCase]:
    """The two cases with every one of the four switches on, as the host profile has them: the
    first value of each expectation the script assigns is the one of that arm."""
    def t(function: str, name: str) -> ScriptText:
        return ScriptText(function, name, 0)

    common = {"router": SCOUTED, "delay_s": 2.0}
    return [
        ScriptCase(MODULARITY, "pub_and_sub", "pair", (
            ScriptProc("sub", ex("z_sub"), ("-n", "10"), t("pub_and_sub", "z_sub_expected_status"),
                       (t("pub_and_sub", "z_sub_expected_output"),)),
            ScriptProc("pub", ex("z_pub"), ("-n", "10"), t("pub_and_sub", "z_pub_expected_status"),
                       (t("pub_and_sub", "z_pub_expected_output"),))),
            waits_for="pub", quotes=((MODULARITY, "/z_sub -n 10\""), (MODULARITY, "/z_pub -n 10\""),
                                     (MODULARITY, "if args.pub == 1:")),
            **common),
        ScriptCase(MODULARITY, "query_and_queryable", "pair", (
            ScriptProc("queryable", ex("z_queryable"), ("-n", "1"),
                       t("query_and_queryable", "z_queryable_expected_status"),
                       (t("query_and_queryable", "z_queryable_expected_output"),)),
            ScriptProc("query", ex("z_get"), (), t("query_and_queryable", "z_query_expected_status"),
                       (t("query_and_queryable", "z_query_expected_output"),))),
            waits_for="query", quotes=((MODULARITY, "/z_queryable -n 1\""), (MODULARITY, "/z_get\"")),
            **common),
    ]


# The programs `no_router.py` runs, each alone with no router to find: on the host's own network too, where
# it scouts on a group of its play that no router is on.
NO_ROUTER_PROGRAMS = ("z_sub", "z_pub", "z_queryable", "z_get", "z_liveliness", "z_get_liveliness", "z_sub_liveliness")


def no_router_cases() -> list[ScriptCase]:
    return [ScriptCase(NO_ROUTER, n, "alone", (
        ScriptProc("binary", ex(n), (), ScriptText(None, "EXPECTED_STATUS"), (ScriptText(None, "EXPECTED_OUTPUT"),),
                   quiet=True),), bound_s=60.0) for n in NO_ROUTER_PROGRAMS]


# `routed.sh`'s locators, each a router of its own on that one listener and the client test handed it
# as its one argument: those it always plays, and those of its TLS arm (`--enable-tls`, which
# upstream's CMake plays when its build has the tls/ link), with the certificates the arm makes and
# its router's configuration of them.
ROUTED_LOCATORS = (("tcp4", "tcp/127.0.0.1:7447"), ("tcp6", "tcp/[::1]:7447"), ("udp4", "udp/127.0.0.1:7447"),
                   ("udp6", "udp/[::1]:7447"))
ROUTED_TLS_LOCATORS = (("tls4", "tls/127.0.0.1:7447#root_ca_certificate=$TESTDIR/ca.pem"),
                       ("tls6", "tls/[::1]:7447#root_ca_certificate=$TESTDIR/ca.pem"))


def routed_cases() -> list[ScriptCase]:
    # The shell script's status is the last test's; each locator is held to 0 here. Over a reliable
    # link the client test puts messages of `FRAGMENT_MSG_LEN` bytes, which a build at zenoh-pico's
    # host value of FRAG_MAX_SIZE rejoins, as the host profile's is and its control with it.
    return [ScriptCase(ROUTED, name, "alone", (ScriptProc("client", "tests/z_client_test.c", (locator,), 0),),
                       router=RouterPlan(listen=(locator,)),
                       bound_s=TEST_BOUND_OF["z_client_test"],
                       quotes=((ROUTED, '"$TESTBIN" "$LOCATOR"'), (ROUTED, '-l "$LOCATOR"'),
                               ("tests/z_client_test.c", "#define FRAGMENT_MSG_LEN 100000"),
                               ("tests/z_client_test.c", "if (is_reliable) {")))
            for name, locator in ROUTED_LOCATORS] + [
        # Over tls/, a link the client test reads as unreliable, it puts no fragmented message.
        ScriptCase(ROUTED, name, "alone",
                   (ScriptProc("client", "tests/z_client_test.c", (locator.replace("$TESTDIR", TESTDIR),), 0),),
                   router=RouterPlan(listen=(locator.replace("$TESTDIR", TESTDIR),), config="zenohd_tls.json"),
                   bound_s=TEST_BOUND_OF["z_client_test"], certificates=True,
                   quotes=((ROUTED, '"$TESTBIN" "$LOCATOR"'), (ROUTED, './zenohd -c zenohd_tls.json'),
                           (ROUTED, '-l "$LOCATOR"'),
                           (PICO_CMAKE, "add_test(z_client_test bash ${CMAKE_RUNTIME_OUTPUT_DIRECTORY}/routed.sh "
                                        "z_client_test --enable-tls)"),
                           ("tests/z_client_test.c", 'is_reliable = strncmp(argv[1], "tcp", 3) == 0;')))
        for name, locator in ROUTED_TLS_LOCATORS]


# The calls of `tls_verify.sh`'s `run_test`, in its order: the case, what the locator adds to
# `$LOC_BASE`, whether the script expects the client to succeed (`1`) or to be refused (`0`), and the
# configuration its router reads (`script_findings` holds this to the text). Each case is the client test
# alone, handed that locator and `--msgs=1`, beside a router of its own that listens on `$LOC_BASE`.
TLS_LOC_BASE = "tls/127.0.0.1:7447"
TLS_VERIFY_CALLS = (
    ("01_verify_name", "#root_ca_certificate=$TESTDIR/ca.pem", "0", "zenohd_tls.json"),
    ("02_no_verify_name", "#root_ca_certificate=$TESTDIR/ca.pem;verify_name_on_connect=0", "1", "zenohd_tls.json"),
    ("03_mtls_no_client_cert", "#root_ca_certificate=$TESTDIR/ca.pem;enable_mtls=1", "0", "zenohd_tls_mtls.json"),
    ("04_mtls_client_cert", "#root_ca_certificate=$TESTDIR/ca.pem;enable_mtls=1;"
     "connect_private_key=$TESTDIR/client-key.pem;connect_certificate=$TESTDIR/client.pem;verify_name_on_connect=0",
     "1", "zenohd_tls_mtls.json"),
)
TLS_VERIFY_CALL_RE = re.compile(r'(?m)^run_test "\$LOC_BASE([^"]*)" ([01])(?: (\S+))?[ \t]*$')
TLS_VERIFY_DEFAULT_CONFIG = 'config_file="${3:-zenohd_tls.json}"'


def tls_verify_calls(text: str) -> tuple[tuple[str, str, str], ...]:
    """The `run_test` calls of `tls_verify.sh`'s text, each its locator's addition, its expectation and
    its router's configuration (the script's default when it names none)."""
    return tuple((m.group(1), m.group(2), m.group(3) or "zenohd_tls.json") for m in TLS_VERIFY_CALL_RE.finditer(text))


def tls_verify_cases() -> list[ScriptCase]:
    """Each `run_test` of the script. Over tls/ the client test puts no fragmented message (it reads the
    link as unreliable)."""
    out = []
    for name, suffix, expect, config in TLS_VERIFY_CALLS:
        locator = (TLS_LOC_BASE + suffix).replace("$TESTDIR", TESTDIR)
        client = ScriptProc("client", "tests/z_client_test.c", (locator, "--msgs=1"), 0 if expect == "1" else None,
                            fails=expect == "0")
        out.append(ScriptCase(
            TLS_VERIFY, name, "alone", (client,), router=RouterPlan(listen=(TLS_LOC_BASE,), config=config),
            bound_s=TEST_BOUND_OF["z_client_test"], certificates=True,
            quotes=((TLS_VERIFY, '"$TESTBIN" "$locator" --msgs=1'), (TLS_VERIFY, f'LOC_BASE="{TLS_LOC_BASE}"'),
                    (TLS_VERIFY, '-l "$LOC_BASE"'), (TLS_VERIFY, '-c "$config_file"'),
                    (TLS_VERIFY, TLS_VERIFY_DEFAULT_CONFIG),
                    (PICO_CMAKE, "add_test(z_tls_verify_test bash ${CMAKE_RUNTIME_OUTPUT_DIRECTORY}/tls_verify.sh "
                                 "z_client_test)"),
                    ("tests/z_client_test.c", 'is_reliable = strncmp(argv[1], "tcp", 3) == 0;'))))
    return out


# What a script with a TLS arm writes and runs before it plays a program: each file it writes with a
# here-document (`cat > NAME <<EOF`) and each `openssl` command, in the order of its text. A case that
# makes certificates makes them so, in its own directory, with `$TESTDIR` that directory.
HEREDOC_RE = re.compile(r"(?ms)^[ \t]*cat > (\S+) <<EOF\n(.*?)^[ \t]*EOF[ \t]*$")
OPENSSL_RE = re.compile(r"(?m)^[ \t]*(openssl [^\n]*?(?:\\\n[^\n]*?)*)[ \t]*$")


def script_tls_steps(text: str) -> list[tuple]:
    """The steps of a script's text that make its certificates, in its order: `("write", name, body)` for
    a here-document and `("run", words)` for an `openssl` command, its continued lines joined."""
    steps: list[tuple[int, tuple]] = []
    for m in HEREDOC_RE.finditer(text):
        steps.append((m.start(), ("write", m.group(1), m.group(2))))
    for m in OPENSSL_RE.finditer(text):
        steps.append((m.start(), ("run", tuple(shlex.split(re.sub(r"\\\n[ \t]*", " ", m.group(1)))))))
    return [step for _, step in sorted(steps, key=lambda s: s[0])]


def certificates_made(script: str, work: pathlib.Path) -> str:
    """The certificates and the files of `script`'s TLS arm made in `work` (`script_tls_steps`): empty
    when they were, else why not."""
    openssl = shutil.which("openssl")
    if openssl is None:
        return "the case makes its certificates with openssl, which this host does not have on its PATH"
    try:
        steps = script_tls_steps((PICO / script).read_text(encoding="utf-8"))
    except OSError as err:
        return f"{script} cannot be read: {err}"
    for step in steps:
        if step[0] == "write":
            (work / step[1]).write_text(step[2].replace("$TESTDIR", work.as_posix()), encoding="utf-8", newline="\n")
            continue
        done = subprocess.run([openssl, *step[1][1:]], cwd=work, stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                              stdin=subprocess.DEVNULL, encoding="utf-8", errors="replace")
        if done.returncode != 0:
            return f"{' '.join(step[1][:3])} of {script} ended {done.returncode}: {tail(done.stdout, 5)}"
    return ""


# The locators upstream's CI hands `routed_peer_client.py`: its router listens on both.
RPC_TCP = "tcp/127.0.0.1:7447"
RPC_UDP = "udp/224.0.0.123:7447#iface=" + IFACE


def routed_peer_client_cases() -> list[ScriptCase]:
    def t(name: str, regex: bool = False) -> ScriptText:
        return ScriptText("pub_and_sub", name, 0, regex)

    out = []
    for arm, pub_args, listen, hosts in (("tcp", ("-m", "peer", "-e", RPC_TCP), (RPC_TCP,), HOSTS),
                                         ("udp", ("-m", "peer", "-l", RPC_UDP), (RPC_TCP, RPC_UDP), ("linux",))):
        pub = ScriptProc("pub", ex("z_pub"), pub_args + ("-n", "10"), t("z_pub_expected_status"))
        sub = ScriptProc("sub", ex("z_sub"), ("-m", "client", "-e", RPC_TCP, "-n", "1"), t("z_sub_expected_status"),
                         (t("z_sub_expected_pattern", True),))
        for first, procs in (("pub_first", (pub, sub)), ("sub_first", (sub, pub))):
            out.append(ScriptCase(
                ROUTED_PEER_CLIENT, f"{arm}_{first}", "pair", procs,
                # zenohd ignores a Join whose batch is not its own group's, which zenoh-pico's CI meets
                # by building the peer at zenohd's 8192 (the last quote); here the router's group
                # states the library's batch instead, so the UDP arms play on every library.
                router=RouterPlan(listen=listen, group_batch=arm == "udp"), hosts=hosts,
                delay_s=2.0, waits_for="pub",
                quotes=((ROUTED_PEER_CLIENT, '/z_pub {pub_args} -n 10"'),
                        (ROUTED_PEER_CLIENT, '/z_sub {sub_args} -n 1"'),
                        (ROUTED_PEER_CLIENT, 'pub_args = f"-m peer -e {locator}"'),
                        (ROUTED_PEER_CLIENT, 'sub_args = f"-m client -e {locator}"'),
                        (ROUTED_PEER_CLIENT, 'pub_args = f"-m peer -l {udp_locator}"'),
                        (ROUTED_PEER_CLIENT, 'sub_args = f"-m client -e {tcp_locator}"'),
                        (PICO_CI, "routed_peer_client.py tcp/127.0.0.1:7447 udp/224.0.0.123:7447#iface=$IFACE"),
                        (PICO_CI, "-l tcp/127.0.0.1:7447 -l udp/224.0.0.123:7447#iface=$IFACE"),
                        (PICO_CI, "BATCH_MULTICAST_SIZE=8192 BATCH_UNICAST_SIZE=49152 CMAKE_GENERATOR=Ninja make"))))
    return out


# The calls of `memory_leak.py`'s main, in its order (`script_calls` holds this to its text).
MEMORY_LEAK_CALLS = (
    ("failure_mode", ("z_pub -m invalid",)),
    ("pub_and_sub", ("z_pub -n 1", "z_sub -n 1")),
    ("pub_and_sub", ("z_pub_attachment -n 1", "z_sub_attachment -n 1")),
    ("pub_and_sub", ("z_pub -n 1 -a", "z_sub -n 1")),
    ("query_and_queryable", ("z_get", "z_queryable -n 1")),
    ("query_and_queryable", ("z_get_attachment -v Something", "z_queryable_attachment -n 1")),
    ("query_and_queryable", ("z_querier -n 1", "z_queryable -n 1")),
    ("query_and_queryable", ("z_get_liveliness", "z_liveliness -t 3")),
    ("query_and_queryable", ("z_liveliness -t 1", "z_sub_liveliness -h -n 1")),
)
VALGRIND = ("valgrind", "--leak-check=full")


def memory_leak_cases() -> list[ScriptCase]:
    """Each call of the script's main, under valgrind. The script ignores SIGINT before it starts
    anything, and its programs inherit that, so the SIGINT it sends ends nothing: each program is
    waited for to end by itself (`stopped_as` `none`), and only its leak report is read.

    Linux alone: what the script holds a program to is valgrind's own report that every block of the
    whole process's heap was freed at its exit (`NO_LEAK_OUTPUT`). No tool of a Windows host reports
    that of a process run to its end: the C runtime's debug heap sees only the C runtime's heap, where
    the package DLL takes the process heap itself (`HeapAlloc`, `crates/wz-cdylib-runtime/src/lib.rs`),
    and the heap snapshots of the system's tools are taken of a live process, not at its exit."""
    leak = (ScriptText(None, "NO_LEAK_OUTPUT"),)

    def proc(role: str, command: str) -> ScriptProc:
        name, *args = command.split()
        return ScriptProc(role, ex(name), tuple(args), None, leak, reads_err=True)

    out = []
    for i, (function, args) in enumerate(MEMORY_LEAK_CALLS, 1):
        common = {"router": SCOUTED, "hosts": ("linux",), "bound_s": 180.0,
                  "tool": VALGRIND, "stopped_as": "none",
                  "quotes": ((MEMORY_LEAK, 'VALGRIND_CMD = f"stdbuf -oL -eL valgrind --leak-check=full'),
                             (MEMORY_LEAK, "signal.signal(signal.SIGINT, signal.SIG_IGN)"))}
        name = f"{i:02d}_{function}"
        if function == "failure_mode":
            out.append(ScriptCase(MEMORY_LEAK, name, "alone", (proc("binary", args[0]),), **common))
        elif function == "pub_and_sub":
            out.append(ScriptCase(MEMORY_LEAK, name, "pair", (proc("sub", args[1]), proc("pub", args[0])),
                                  delay_s=2.0, waits_for="pub", after_s=2.0, **common))
        else:
            out.append(ScriptCase(MEMORY_LEAK, name, "pair", (proc("queryable", args[1]), proc("query", args[0])),
                                  delay_s=2.0, waits_for="query", after_s=5.0, **common))
    return out


def fragment_cases() -> list[ScriptCase]:
    def t(name: str) -> ScriptText:
        return ScriptText("check_output", name)

    def pair(args: tuple[str, ...]) -> tuple[ScriptProc, ...]:
        return (ScriptProc("rx", "tests/z_test_fragment_rx.c", args, t("z_rx_expected_status"),
                           (t("z_rx_expected_output"),)),
                ScriptProc("tx", "tests/z_test_fragment_tx.c", args, t("z_tx_expected_status"),
                           (t("z_tx_expected_output"),)))

    # The pair sends a message of 10,000 bytes, past zenoh-pico's CMake default FRAG_MAX_SIZE and
    # within its host value, which its CI's `make` builds the pair at and the host profile states.
    common = {"delay_s": 2.0, "waits_for": "tx", "after_s": 1.0, "stopped_as": "q",
              "quotes": ((FRAGMENT, 'z_rx_process.stdin.write("q\\n")'),
                         (PICO_CI, "CMAKE_GENERATOR=Ninja make\n          python3 ./build/tests/fragment.py"))}
    return [
        ScriptCase(FRAGMENT, "client", "pair", pair(()), router=RouterPlan(listen=("tcp/0.0.0.0:7447",)),
                   **common),
        ScriptCase(FRAGMENT, "peer", "pair", pair(("1",)), hosts=("linux",), **common),
    ]


# The calls of `connection_restore.py`'s main, in its order, each with the client commands it names
# and its timeout (`script_calls` holds this to its text; the router command it passes first is the
# script's one router, `RESTORE_ROUTER`).
RESTORE_CALLS = (
    ("test_connection_drop", ("ACTIVE_CLIENT_COMMAND", 15)),
    ("test_connection_drop", ("PASSIVE_CLIENT_COMMAND", 15)),
    ("test_connection_drop", ("ACTIVE_CLIENT_COMMAND", 15)),
    ("test_connection_drop", ("PASSIVE_CLIENT_COMMAND", 15)),
    ("test_router_restart", ("ACTIVE_CLIENT_COMMAND", 8)),
    ("test_router_restart", ("PASSIVE_CLIENT_COMMAND", 8)),
    ("test_router_restart", ("ACTIVE_CLIENT_COMMAND", 15)),
    ("test_router_restart", ("PASSIVE_CLIENT_COMMAND", 15)),
    ("test_pub_sub_survive_router_restart", ("ACTIVE_CLIENT_COMMAND", "PASSIVE_CLIENT_COMMAND", 8)),
    ("test_pub_before_restart_then_new_sub", ("ACTIVE_CLIENT_COMMAND", "PASSIVE_CLIENT_COMMAND", 8)),
    ("test_liveliness_drop", ("LIVELINESS_CLIENT_COMMAND", "LIVELINESS_SUB_CLIENT_COMMAND")),
)
# The router and the proxy in front of it, on the ports the script fixes; every client dials the proxy.
RESTORE_ROUTER_PORT = 7447
RESTORE_PROXY_PORT = 7448
RESTORE_DIAL = f"tcp/127.0.0.1:{RESTORE_PROXY_PORT}"
RESTORE_ROUTER = RouterPlan(listen=(f"tcp/0.0.0.0:{RESTORE_ROUTER_PORT}",), scouting=False)
RESTORE_COMMANDS = {
    "ACTIVE_CLIENT_COMMAND": ("z_pub", ("-e", RESTORE_DIAL)),
    "PASSIVE_CLIENT_COMMAND": ("z_sub", ("-e", RESTORE_DIAL)),
    "LIVELINESS_CLIENT_COMMAND": ("z_liveliness", ("-e", RESTORE_DIAL)),
    "LIVELINESS_SUB_CLIENT_COMMAND": ("z_sub_liveliness", ("-h", "-e", RESTORE_DIAL)),
}
# The values of the script's text its restore cases read at play: its waits and the lines it waits for.
RESTORE_CONSTANTS = ("WAIT_MESSAGE_TIMEOUT_S", "ROUTER_INIT_TIMEOUT_S", "SUBSCRIBER_RECEIVE_MESSAGES",
                     "LIVELINESS_TOKEN_ALIVE_MESSAGES", "LIVELINESS_TOKEN_DROP_MESSAGES", "ROUTER_ERROR_MESSAGE")
# The roles of each test's commands, in the order the script passes them.
RESTORE_ROLES = {
    "test_connection_drop": ("client",),
    "test_router_restart": ("client",),
    "test_pub_sub_survive_router_restart": ("pub", "sub"),
    "test_pub_before_restart_then_new_sub": ("pub", "sub"),
    "test_liveliness_drop": ("token", "watcher"),
}


# The script's own waits and pauses (`WAIT_MESSAGE_TIMEOUT_S`, `ROUTER_INIT_TIMEOUT_S` and the pause of
# `test_liveliness_drop`), and how many of each `RestorePlay` makes in each test: starts of a router, waits
# for a line, and pauses of the test's own timeout (the liveliness test's: of its literal one). The
# selftest holds the numbers to the script's text.
RESTORE_WAIT_S = 15.0
RESTORE_INIT_S = 3.0
RESTORE_LIVELINESS_PAUSE_S = 15.0
RESTORE_STEPS = {
    "test_connection_drop": (1, 5, 2),
    "test_router_restart": (2, 2, 1),
    "test_pub_sub_survive_router_restart": (2, 5, 1),
    "test_pub_before_restart_then_new_sub": (2, 4, 1),
    "test_liveliness_drop": (1, 3, 1),
}
# How long a router a case ends as its script does is given to end (`Router.terminate`).
ROUTER_END_S = GRACE_S + 2.0


def restore_bound_s(test: str, timeout_s: float) -> float:
    """The longest a play of the restore script's `test` can take once its first router is up: every wait
    of it ends at its own limit, polled each second, so the play is as long as their sum and no hang of a
    client adds to it."""
    routers, waits, pauses = RESTORE_STEPS[test]
    return (routers * RESTORE_INIT_S + (routers - 1) * (ROUTER_READY_S + ROUTER_END_S)
            + waits * (RESTORE_WAIT_S + 1.0) + pauses * (timeout_s or RESTORE_LIVELINESS_PAUSE_S))


def restore_cases() -> list[ScriptCase]:
    """Each call of the script's main. The script reads its clients' connection state from
    zenoh-pico's own debug lines (`Z_OPEN(Ack)`, `Closing session because it has expired`, `write
    filter state`), which are zenoh-pico's internals and not its API: a drop-in prints none of them.
    Here the same moments are read from the router, the stock zenohd both libraries talk to: a
    session opened is its `New transport opened`, one ended its `Closing transport with peer`, and
    the write filter is read by what it lets through, the samples a subscriber receives. Every pause
    and wait of the script is kept."""
    quotes = tuple((RESTORE, f"{command} = STDBUF_CMD + [f'{{DIR_EXAMPLES}}/{name}', "
                    + ", ".join(f"'{a}'" for a in args[:-1]) + (", " if args[:-1] else "")
                    + "f'tcp/127.0.0.1:{ZENOH_PORT}']")
                   for command, (name, args) in RESTORE_COMMANDS.items())
    quotes += ((RESTORE, "ROUTER_ARGS = ['-l', f'tcp/0.0.0.0:{ROUTER_PORT}', '--no-multicast-scouting']"),
               (RESTORE, '"type": "timeout"'), (RESTORE, '"attributes": {"timeout": 0}'),
               (RESTORE, "time.sleep(15)"))
    out = []
    for i, (test, args) in enumerate(RESTORE_CALLS, 1):
        commands = [a for a in args if isinstance(a, str)]
        timeout = next((float(a) for a in args if not isinstance(a, str)), 0.0)
        procs = tuple(ScriptProc(role, ex(RESTORE_COMMANDS[c][0]), RESTORE_COMMANDS[c][1])
                      for role, c in zip(RESTORE_ROLES[test], commands))
        out.append(ScriptCase(RESTORE, f"{i:02d}_{test[len('test_'):]}", "restore", procs, router=RESTORE_ROUTER,
                              bound_s=restore_bound_s(test, timeout), test=test, timeout_s=timeout, quotes=quotes))
    return out


# zenoh-pico's test scripts not played, each with its reason.
SCRIPTS_NOT_PLAYED = {
    "tests/api.sh": "the runner of the routed API tests; the scenarios of the `tests` set play it, each test beside "
                    "a router with its locator as its first argument",
    "tests/multicast.sh": "no CMake target or CI job of zenoh-pico runs it at the pin, so it names no program to run; "
                          "the multicast peer test it was written for is played alone, as the multicast_peer_test "
                          "job of zenoh-pico's CI workflow runs it",
    "tests/raweth.py": "a program of the raw Ethernet link, which the library run here does not carry",
}

# The scenarios a host cannot carry: zenoh-pico itself, in the library's place, fails them there
# (read on both widths by Platform run 47994178989's `pico-upstream-windows`, x64 and x86).
# A run with the control plays each in alternate pairs with the library until Wald's test decides
# (`Runner.pairs`): a control failing at the rate of a host that does not carry it is the expected
# NOT-CARRIED, one failing at the rate of a host that does makes the scenario FAIL until its row is
# dropped, so a row outlives no fix of the host, and a library failing more often than the control
# FAILs. A run without it (ci.yml's push) does not play them, since its failure there would read as
# the library's.
# The scenarios above are judged on samples, at the error rates and on at most the pairs of the
# classification of a failing lane (docs/rfc/0001-a-lane-lands-alone-and-a-verdict-is-keyed-by-what-it-read.md,
# section 8.2, step 3; `sequential_rates`).
SEQUENTIAL_PAIRS = 60
# The control's failure rate on a host that carries the scenario, and on one that does not.
HOST_CARRIES = 0.05
HOST_CANNOT = 0.25
# Where only one play of a pair fails, the chance it is the library's when the library's odds of
# failing are nine times the control's.
LIBRARY_WORSE = 0.9
# The line of each example MSVC's cl cannot compile, at the pin, and its text: a pointer at file scope
# initialized from another, which C does not take as a constant expression and cl refuses (C2099),
# whatever header the example is compiled against. The selftest holds each line to the vendored tree.
MSVC_C_INIT_SITES = {
    "examples/unix/c11/z_queryable_attachment.c": (29, "char *value = default_value;"),
    "examples/unix/c11/z_queryable_channel.c": (24, "char *value = default_value;"),
}


def _msvc_c_init(path: str) -> str:
    line, text = MSVC_C_INIT_SITES[path]
    return (f"`vendor/zenoh-pico/{path}:{line}` (`{text}`) initializes a file-scope pointer from another, "
            f"which C does not take as a constant and MSVC's cl refuses (C2099), whatever header it is "
            f"compiled against")


# The programs each host's compiler is known to refuse, by path under `vendor/zenoh-pico`: a declared
# scenario whose control does not build for one of them is not carried, as declared, and not played
# (`Runner.unbuilt_verdict`).
HOST_CANNOT_COMPILE = {"windows": frozenset(MSVC_C_INIT_SITES)}
# The lines zenoh-pico's multi-queryable test reads a reply's id by, at the pin, and their text: it
# parses the payload as a string with sscanf, and the string z_bytes_to_string makes of a payload is its
# bytes alone, allocated at their length with no NUL after them, so the parse reads on into the heap
# past them. The selftest holds each line to the vendored tree.
UNTERMINATED_PARSE_SITES = {
    "tests/z_multi_queryable_test.c": (78, 'if (ptr != NULL && sscanf(ptr, "q=%d", &qid) == 1) {'),
    "src/api/api.c": (265, "s->_val = _z_string_preallocate(len);"),
    "src/collections/string.c": (124, "if (_z_slice_init(&s._slice, len) != _Z_RES_OK) {"),
}


def _site(sites: dict[str, tuple[int, str]], path: str) -> str:
    return f"`vendor/zenoh-pico/{path}:{sites[path][0]}`"


def _unterminated_parse() -> str:
    parse, made, alloc = (_site(UNTERMINATED_PARSE_SITES, path) for path in
                          ("tests/z_multi_queryable_test.c", "src/api/api.c", "src/collections/string.c"))
    return (f"zenoh-pico's test reads each reply's id with sscanf over the payload as a string ({parse}), and "
            f"z_bytes_to_string makes that string of the payload's bytes with no NUL after them ({made}, {alloc}), "
            "so the parse reads on into the heap past them: with zenoh-pico in the library's place every reply "
            "arrived and some parsed to no queryable's id, and the assert after them aborted (0xC0000409), on x64 "
            "in Platform runs 48121151063, 48194602401, 48400900232 and 48493177749 and on x86 in 48493177749, "
            "while on Linux it passed (Nightly run 48298372495)")


# The lines zenoh-pico's open test comes to two refused connects by, at the pin, and their text: the case
# states the endpoint nobody listens on after the one that answers, the config hands the last inserted
# first, the open connects to each in turn and waits for the connect, and what it left is connected to
# once more before it returns; the case waits for that open for a time of its own. The selftest holds
# each line to the vendored tree.
REFUSED_OPEN_SITES = {
    "stated": ("tests/z_open_test.c", 400, "zp_config_insert(z_loan_mut(c2), Z_CONFIG_CONNECT_KEY, bad_locator);"),
    "waited": ("tests/z_open_test.c", 414, "open_test_wait_for_async_open(&ctx, listener_sessions, "
                                           "_ZP_ARRAY_SIZE(listener_sessions), 3000);"),
    "last_first": ("src/protocol/config.c", 37, "res = _z_str_intmap_insert_push(ps, key, _z_str_clone(value));"),
    "in_turn": ("src/net/session.c", 218, "ret = _z_open_inner(zn, locator, zid, _Z_PEER_OP_OPEN, config);"),
    "again": ("src/transport/manager.c", 317, "z_result_t peer_ret = _z_new_peer(zt, session_id, locator, config);"),
    "connect": ("src/link/transport/tcp/tcp_windows.c", 107,
                "if ((ret == _Z_RES_OK) && (connect(sock->_sock._fd, it->ai_addr, (int)it->ai_addrlen) < 0)) {"),
}


def _refused_open() -> str:
    stated, waited, last_first, in_turn, again, connect = (
        f"`vendor/zenoh-pico/{path}:{line}`" for path, line, _ in REFUSED_OPEN_SITES.values())
    return (f"zenoh-pico's test states an endpoint nobody listens on after the one that answers ({stated}), the "
            f"config hands the last inserted first ({last_first}), the open connects to each in turn ({in_turn}) and "
            f"once more to the one it left ({again}), each connect waited for to its end ({connect}), and the test "
            f"waits 3 s for that open ({waited}). Windows answers a connect to a loopback port nobody listens on "
            "after 2.04 s (five of them took 2036 to 2074 ms), where Linux refuses it at once, so the two take "
            "longer than the test waits: on one Windows host, with the x64 package of 2026-12-20, "
            "zenoh-pico failed 60 of 60 plays and the library 60 of 60, while on Linux both pass")


# The lines the perf pair's end is decided by, at the pin, and their text: the sender puts each length
# as fast as its loop turns and its one end packet as the last length's loop ends, then closes its
# session; the receiver ends on that packet alone, its main thread spinning until it comes; the group
# socket both read is opened with no receive buffer of its own. The selftest holds each line to the
# vendored tree.
PERF_END_SITES = {
    "flood": ("tests/z_perf_tx.c", 33, "z_publisher_put(z_loan(*pub), z_move(payload), NULL);"),
    "end": ("tests/z_perf_tx.c", 102, "z_publisher_put(z_loan(pub), z_move(payload), NULL);"),
    "close": ("tests/z_perf_tx.c", 106, "z_drop(z_move(s));"),
    "ends_on": ("tests/z_perf_rx.c", 53, "if (data_len == 1) {"),
    "spin": ("tests/z_perf_rx.c", 110, "while (!test_end) {"),
    "socket": ("src/link/transport/udp/udp_multicast_posix.c", 169,
               "sock->_fd = socket(rep._iptcp->ai_family, rep._iptcp->ai_socktype, rep._iptcp->ai_protocol);"),
    "windows_socket": ("src/link/transport/udp/udp_multicast_windows.c", 195,
                       "sock->_sock._fd = socket(rep._ep._iptcp->ai_family, rep._ep._iptcp->ai_socktype, "
                       "rep._ep._iptcp->ai_protocol);"),
}


def _perf_end_site(name: str) -> str:
    path, line, _ = PERF_END_SITES[name]
    return f"`vendor/zenoh-pico/{path}:{line}`"


def _perf_end() -> str:
    flood, end, close, ends_on, spin, sock, windows = (_perf_end_site(n) for n in PERF_END_SITES)
    return (f"zenoh-pico's sender puts each length as fast as its loop turns ({flood}), nothing on the loopback "
            f"pacing it, and its one end packet the moment the last length's loop ends ({end}), droppable as "
            f"every put of the pair is, then closes its session ({close}); the receiver ends on that packet "
            f"alone ({ends_on}), its main thread spinning a core until it comes ({spin}), and reads the group "
            f"of UDP multicast on a socket that keeps the host's default receive buffer ({sock} and {windows}, no "
            "SO_RCVBUF after either), where a datagram that finds the buffer full is dropped. A receiver still "
            "behind the last length's flood loses the end packet and never ends. Whether it is behind is how the "
            "machine ran the three threads the pair keeps busy at that moment, and no value read before a play "
            "says it: with zenoh-pico on both sides the receiver ended 1 of 4 control plays of one Linux run of "
            "2026-12-12 on one machine, the other three counting each length from 65536 down to 8 and hearing no "
            "end packet, and 8 of 8 on the hosted runners of Nightly runs 48848967821 and 49079052221")


# The lines zenoh-pico asks Windows for its adapters by, at the pin, and their text: once, with a buffer of one
# size, and a table that does not fit it is read as no adapter. The selftest holds each line to the vendored tree.
ADAPTER_TABLE_SITES = {
    "room": ("src/link/transport/udp/udp_multicast_windows.c", 35, "unsigned long outBufLen = 15000;"),
    "asked": ("src/link/transport/udp/udp_multicast_windows.c", 38,
              "if (GetAdaptersAddresses(sa_family, 0, NULL, l_ifaddr, &outBufLen) != ERROR_BUFFER_OVERFLOW) {"),
}


def _adapter_table() -> str:
    room, asked = (f"`vendor/zenoh-pico/{path}:{line}`" for path, line, _ in ADAPTER_TABLE_SITES.values())
    return (f"zenoh-pico joins a group on no Windows host whose table of adapters is larger than 15,000 bytes: it asks "
            f"for the table once, with a buffer of that size ({room}), and reads one that does not fit as no adapter "
            f"({asked})")


# The scenarios zenoh-pico itself passes on some machines of a host and not on others, each with the cause in
# zenoh-pico's own text: no row of `HOST_CANNOT_CARRY`, which speaks for every machine of its host and is to
# be dropped where the control passes. The cause loses a play of zenoh-pico's and one of the library's alike, so
# a play either failed is the first of pairs and no verdict; and on a machine where the pairs leave the library
# without one, it is read on the library on both sides of the scenario (`Runner.own_play`).
MACHINE_CANNOT_CARRY = {
    "tests/z_perf_tx": _perf_end(),
    "tests/z_perf_rx": _perf_end(),
}


# The lines the latency pair's race is, at the pin, and their text: the querier asks right behind its open and
# spins on the reply; zenoh-pico writes what a session declared to a peer that joins only once the handshake with it
# ended, reads it on a task the open starts last, and until then lets a get pass over with success. The selftest
# holds each line to the vendored tree.
LAT_RACE_SITES = {
    "wait": ("examples/unix/c11/z_get_lat.c", 70, "z_sleep_ms(1);"),
    "declare": ("examples/unix/c11/z_get_lat.c", 76, "if (z_declare_querier(z_loan(s), &que, z_loan(ke), NULL) < 0) {"),
    "get": ("examples/unix/c11/z_get_lat.c", 89, "if (z_querier_get(z_loan(que), NULL, z_move(callback), NULL) < 0) {"),
    "spin": ("examples/unix/c11/z_get_lat.c", 93, "prev_val = load_loop(prev_val + 1);"),
    "told": ("src/transport/unicast/accept.c", 149,
             "(void)_z_interest_push_declarations_to_peer(_z_transport_common_get_session(&ztu->_common), "
             "(void *)new_peer);"),
    "read": ("src/api/api.c", 961, "_Z_CLEAN_RETURN_IF_ERR(_z_runtime_start(&_Z_RC_IN_VAL(&zs->_rc)->_runtime, "
                                    "opts.executor_task_attributes),"),
    "closed": ("src/net/filtering.c", 251, "ctx->state = WRITE_FILTER_ACTIVE;"),
    "asks": ("src/api/api.c", 1922, "bool should_proceed = ret == _Z_RES_OK && !_z_write_filter_active(&querier->_filter);"),
}

# The tests that hold the library to its own part of that start-up, each with the order forced and none left to when
# a thread runs: what a peer sent and the link took off its stack behind the answer the open waited for is handed out,
# all of it, by the reads after the open, and a peer that joins is told what the session declared before it came.
LAT_RACE_TESTS = {
    "an_open_leaves_what_its_peer_sent_behind_its_answer_to_the_reads_after_it": "crates/wz-capi-coop/src/tests/open_answer.rs",
    "a_queryable_declared_before_its_peers_join_is_told_to_each_as_it_joins": "crates/wz-capi-coop/src/tests/queryable.rs",
    "declare_before_peer_is_replayed_when_a_peer_connects": "crates/wz-capi-pico/tests/it/files/listener_multipeer.rs",
}


def _lat_race() -> str:
    wait, declare, get, spin, told, read, closed, asks = (
        f"`vendor/zenoh-pico/{path}:{line}`" for path, line, _ in LAT_RACE_SITES.values())
    held = ", ".join(f"`{name}` of {path}" for name, path in LAT_RACE_TESTS.items())
    return (f"a race of the program's own: the querier sleeps 1 ms after its open ({wait}), declares its querier "
            f"({declare}) and sends its first get ({get}) with no wait for a declaration of the queryable's, then "
            f"spins for ever on that get's one reply ({spin}). The queryable's side writes its declaration only once "
            f"the handshake with the querier ended ({told}), so the querier's open may return before it came, and a "
            f"task that open started last reads it ({read}); until it is read the querier's filter is closed "
            f"({closed}) and a get passes over with success, sent to nobody ({asks}). Which comes first is how the "
            "machine ran the threads of both programs, and no library in either place decides it: of 240 plays each "
            "read on one Linux machine on 2026-12-27 zenoh-pico stopped 4 and the library 5. What the library owes "
            f"there is held by tests that force the order: {held}")


# The scenarios a race in zenoh-pico's own program decides, each with the race in that program's text: any play may
# stop with any library in either place, so no play of one is a verdict and none is made for one. A row of
# `MACHINE_CANNOT_CARRY` is read on plays because some machines carry it on every one; no machine does these.
PROGRAM_RACES = {
    "c11/z_get_lat": _lat_race(),
    "c11/z_queryable_lat": _lat_race(),
}


@dataclass(frozen=True)
class OwnRace:
    """A race that is wholly the text of one of zenoh-pico's test files: `waiter`, a function of `path`, reads or
    writes each of `variables` with no lock and no atomic, and so does the one of `others` that runs on another
    thread. An access is one of its own where its innermost function is one of these and its line names the variable."""

    path: str
    waiter: str
    others: tuple[str, ...]
    variables: tuple[str, ...]


# The flag that ends the proxy's thread, which its stop writes from another; the fields its lock guards are not named.
_PROXY_RACE = OwnRace("tests/utils/tcp_proxy.c", "proxy_thread", ("tcp_proxy_stop",), ("run",))

# The data races of zenoh-pico's own test programs, by the program. Each waits by sleeping and then reading what its
# callback wrote, or raises a plain flag for a thread that polls it: no call into a library stands between the two
# accesses, so none can order them. A report ThreadSanitizer makes of such a pair says nothing of the library, and
# every other report does (`race_refusal`): a test program whose accesses the library is to order (a callback's last
# call before its undeclare returns) has no row for them.
PROGRAM_OWN_RACES = {
    "tests/z_client_test.c": (
        OwnRace("tests/z_client_test.c", "main", ("data_handler", "query_handler", "reply_handler"),
                ("datas", "queries", "replies", "total")),),
    "tests/z_api_alignment_test.c": (
        OwnRace("tests/z_api_alignment_test.c", "main", ("data_handler", "query_handler", "reply_handler"),
                ("datas", "queries", "replies")),),
    "tests/z_api_liveliness_test.c": (
        OwnRace("tests/z_api_liveliness_test.c", "test_liveliness_sub", ("on_receive",),
                ("token1_put", "token2_put", "token1_drop", "token2_drop")),),
    "tests/z_api_advanced_pubsub_test.c": (_PROXY_RACE,),
    "tests/z_api_callback_drop_on_undeclare_test.c": (_PROXY_RACE,),
    "tests/z_wildcard_subscription_test.c": (
        OwnRace("tests/z_wildcard_subscription_test.c", "main", ("sub_handler_1", "sub_handler_2"),
                ("sub1_count", "sub2_count")),),
    "tests/z_test_peer_unicast.c": (
        OwnRace("tests/z_test_peer_unicast.c", "node_task", ("pub_handler", "query_handler"),
                ("sub_msg_nb", "qybl_msg_nb")),),
    "tests/z_test_peer_multicast.c": (
        OwnRace("tests/z_test_peer_multicast.c", "node_task", ("pub_handler", "query_handler"),
                ("sub_msg_nb", "qybl_msg_nb")),),
    "tests/z_open_test.c": (
        OwnRace("tests/z_open_test.c", "open_test_wait_for_async_open", ("open_test_async_open_task",), ("done",)),
        OwnRace("tests/z_open_test.c", "open_test_async_spin_task", ("open_test_stop_async_spin",), ("done",))),
    "tests/z_tls_config_test.c": (
        OwnRace("tests/z_tls_config_test.c", "main", ("tls_sample_handler",), ("g_received",)),),
}


def machine_gives(room: int | None, cpus: int, load: float | None) -> str:
    """What a machine gives a scenario of `MACHINE_CANNOT_CARRY` as it starts, said beside its verdict so
    the runs that carried it and those that did not can be compared: the receive buffer a socket has when its
    program asks for none (`room`, which a network namespace of its own may not show), the CPUs of the run, and
    how many threads wanted one over the last minute, where the host counts them."""
    waiting = "" if load is None else f", {load:.1f} runnable on average over the last minute"
    return f"a socket's default receive buffer is {'unread' if room is None else f'{room} bytes'}, {cpus} CPU(s){waiting}"


HOST_CANNOT_CARRY = {
    ("windows", "tests/z_multi_queryable_test"): _unterminated_parse(),
    ("windows", "tests/z_open_test"): _refused_open(),
    ("windows", "c11/z_get_attachment"): _msvc_c_init("examples/unix/c11/z_queryable_attachment.c"),
    ("windows", "c11/z_queryable_attachment"): _msvc_c_init("examples/unix/c11/z_queryable_attachment.c"),
    ("windows", "c11/z_queryable_channel"): _msvc_c_init("examples/unix/c11/z_queryable_channel.c"),
    ("windows", "scripts/attachment/query_and_queryable"):
        _msvc_c_init("examples/unix/c11/z_queryable_attachment.c"),
}


def script_population(pico: pathlib.Path) -> set[str]:
    """zenoh-pico's test scripts: every Python and shell file of `tests/`."""
    tests = pico / "tests"
    return {p.relative_to(pico).as_posix() for p in tests.glob("*") if p.suffix in (".py", ".sh")} \
        if tests.is_dir() else set()


SCRIPT_TREES: dict[str, ast.Module] = {}


def script_tree(pico: pathlib.Path, script: str) -> ast.Module:
    """The script's text parsed, once."""
    key = str(pico / script)
    if key not in SCRIPT_TREES:
        try:
            SCRIPT_TREES[key] = ast.parse((pico / script).read_text(encoding="utf-8"))
        except (OSError, SyntaxError) as err:
            raise Refusal(f"{script} cannot be read as Python: {err}") from None
    return SCRIPT_TREES[key]


def script_constant(pico: pathlib.Path, script: str, ref: ScriptText):
    """The value `ref` names in the script's text; refused when the text has no such value."""
    tree = script_tree(pico, script)
    if ref.function is None:
        scope = tree.body
    else:
        found = [n for n in ast.walk(tree) if isinstance(n, ast.FunctionDef) and n.name == ref.function]
        if not found:
            raise Refusal(f"{script} has no function {ref.function}")
        scope = list(ast.walk(found[0]))
    assigns = sorted((n for n in scope if isinstance(n, ast.Assign)
                      and any(isinstance(t, ast.Name) and t.id == ref.name for t in n.targets)),
                     key=lambda n: (n.lineno, n.col_offset))
    where = f"{script}{'' if ref.function is None else ' ' + ref.function}"
    if len(assigns) <= ref.index:
        raise Refusal(f"{where} assigns {ref.name} {len(assigns)} time(s), and the case reads assignment {ref.index}")
    value = assigns[ref.index].value
    if ref.regex:
        if not (isinstance(value, ast.Call) and isinstance(value.func, ast.Attribute) and value.func.attr == "compile"
                and value.args):
            raise Refusal(f"{where} does not assign {ref.name} a compiled pattern")
        value = value.args[0]
    try:
        return ast.literal_eval(value)
    except ValueError:
        raise Refusal(f"{where} assigns {ref.name} a value that is not a literal") from None


def script_calls(pico: pathlib.Path, script: str, functions: set[str]) -> list[tuple[str, tuple]]:
    """The calls of the named functions in the script's text, in its order, each argument its literal
    or the name it passes; a first argument named `router_command` (the one router) is left out."""
    calls = sorted((n for n in ast.walk(script_tree(pico, script)) if isinstance(n, ast.Call)
                    and isinstance(n.func, ast.Name) and n.func.id in functions),
                   key=lambda n: (n.lineno, n.col_offset))
    out = []
    for call in calls:
        args = []
        for arg in call.args:
            args.append(arg.id if isinstance(arg, ast.Name) else ast.literal_eval(arg))
        if args and args[0] == "router_command":
            args = args[1:]
        out.append((call.func.id, tuple(args)))
    return out


def shell_locators(pico: pathlib.Path) -> tuple[str, ...]:
    """The first `LOCATORS=` of `routed.sh`, the one without its TLS arm."""
    found = re.search(r'(?m)^LOCATORS="([^"$]*)"$', (pico / ROUTED).read_text(encoding="utf-8"))
    if found is None:
        raise Refusal(f"{ROUTED} sets no LOCATORS")
    return tuple(found.group(1).split())


def shell_tls_locators(pico: pathlib.Path) -> tuple[str, ...]:
    """The locators `routed.sh`'s TLS arm adds to `LOCATORS`."""
    found = re.search(r'(?m)^[ \t]*LOCATORS="\$LOCATORS ([^"]*)"$', (pico / ROUTED).read_text(encoding="utf-8"))
    if found is None:
        raise Refusal(f"{ROUTED} adds no locators of a TLS arm")
    return tuple(found.group(1).split())


def expected_statuses(value) -> tuple[int | None, ...]:
    """A status the script holds a program to, as this runner reads one: an exit byte, or None for
    the SIGINT the script stopped it with."""
    values = value if isinstance(value, (list, tuple)) else [value]
    return tuple(None if v == SCRIPT_SIGINT else (v & 0xFF if v >= 0 else v) for v in values)


@dataclass
class Want:
    """What a script case holds one of its processes to, read out of the script."""

    statuses: tuple[int | None, ...] | None
    contains: tuple[str, ...]
    patterns: tuple[str, ...]
    normalise: tuple[tuple[str, str], ...]
    quiet: bool
    reads_err: bool
    fails: bool = False


def wants_of(pico: pathlib.Path, case: ScriptCase) -> dict[str, Want]:
    """Each process's expectations, read from the script's text; refused when the text has moved."""
    out = {}
    for proc in case.procs:
        if isinstance(proc.status, ScriptText):
            statuses = expected_statuses(script_constant(pico, case.script, proc.status))
        elif isinstance(proc.status, int):
            statuses = expected_statuses(proc.status)
        else:
            statuses = None
        contains = tuple(script_constant(pico, case.script, t) for t in proc.texts if not t.regex)
        patterns = tuple(script_constant(pico, case.script, t) for t in proc.texts if t.regex)
        for value in contains + patterns:
            if not isinstance(value, str) or not value:
                raise Refusal(f"{case.id}: an output the script expects is not a text")
        out[proc.role] = Want(statuses, contains, patterns, proc.normalise, proc.quiet, proc.reads_err, proc.fails)
    return out


def script_findings_of(case: ScriptCase, records: list[Record], wants: dict[str, Want]) -> list[str]:
    """Why a played pair or lone case did not hold to its script; empty when it did."""
    why = []
    for rec in records:
        want = wants[rec.role]
        marker = next((m for m in STUB_MARKERS if m in rec.text), None)
        if marker is not None:
            why.append(f"the {rec.role} compiled to its stub main (it printed '{marker}')")
        if want.statuses is not None and rec.status not in want.statuses:
            shown = "was stopped" if rec.status is None else f"exited {rec.status}"
            wanted = " or ".join("stopped" if s is None else str(s) for s in want.statuses)
            why.append(f"the {rec.role} {shown}, where the script expects {wanted}")
        if want.fails and rec.status == 0:
            why.append(f"the {rec.role} exited 0, where the script expects it to fail")
        text = rec.err if want.reads_err else rec.text
        for pattern, replacement in want.normalise:
            text = re.sub(pattern, replacement, text)
        for expected in want.contains:
            if expected not in text:
                why.append(f"the {rec.role} did not print what the script expects, from "
                           f"'{expected.splitlines()[0]}' on")
        for pattern in want.patterns:
            if not re.search(pattern, text):
                why.append(f"the {rec.role} printed no line matching /{pattern}/")
        if want.quiet and rec.err.strip():
            why.append(f"the {rec.role} wrote to its standard error, which the script holds empty: "
                       f"{rec.err.strip().splitlines()[0]}")
    return why


def script_cases() -> list[ScriptCase]:
    return (attachment_cases() + modularity_cases() + no_router_cases() + routed_cases()
            + routed_peer_client_cases() + memory_leak_cases() + fragment_cases() + restore_cases()
            + tls_verify_cases() + single_thread_cases())


SCRIPT_CASES = script_cases()
SCRIPT_BY_ID = {case.id: case for case in SCRIPT_CASES}


def script_findings(pico: pathlib.Path) -> list[str]:
    """Where the script cases disagree with the vendored scripts, the program table or each other."""
    findings = []
    played = {case.script for case in SCRIPT_CASES}
    population = script_population(pico)
    for path in sorted(population - played - set(SCRIPTS_NOT_PLAYED)):
        findings.append(f"{path} is a script of zenoh-pico that is neither played nor left out with a reason")
    for path in sorted(played & set(SCRIPTS_NOT_PLAYED)):
        findings.append(f"{path} is played and left out at once")
    for path in sorted((played | set(SCRIPTS_NOT_PLAYED)) - population):
        findings.append(f"{path} is named here and is no script of zenoh-pico at the pin")
    if len(SCRIPT_BY_ID) != len(SCRIPT_CASES):
        findings.append("two script cases share an id")
    for case in SCRIPT_CASES:
        roles = [proc.role for proc in case.procs]
        if len(set(roles)) != len(roles):
            findings.append(f"{case.id}: two processes share a role")
        for proc in case.procs:
            if proc.program not in PROGRAMS:
                findings.append(f"{case.id}: {proc.program} is not a program of the table")
            elif any(PROGRAMS[proc.program].set not in HOST_SETS[host] for host in case.hosts):
                findings.append(f"{case.id}: plays on a host that does not compile {proc.program}")
            elif not set(case.arms) <= set(PROGRAMS[proc.program].arms):
                findings.append(f"{case.id}: {proc.program} does not play in every threading arm the case plays in")
        if not case.arms or not set(case.arms) <= set(BOTH_ARMS):
            findings.append(f"{case.id}: plays in no threading arm of zenoh-pico's two")
        if case.kind not in ("alone", "pair", "restore"):
            findings.append(f"{case.id}: kind {case.kind} is no way a case plays")
        if case.kind == "alone" and len(case.procs) != 1:
            findings.append(f"{case.id}: alone with {len(case.procs)} processes")
        if case.kind == "pair" and (len(case.procs) != 2 or case.waits_for not in roles
                                    or case.stopped_as not in ("sigint", "q", "none")):
            findings.append(f"{case.id}: a pair is two processes, one it waits for and a stop of sigint, q or none")
        if case.kind == "restore" and (case.test not in RESTORE_ROLES or case.router is None):
            findings.append(f"{case.id}: a restore case names a test of the script and has its router")
        if not case.hosts or not set(case.hosts) <= set(HOSTS):
            findings.append(f"{case.id}: plays on {', '.join(case.hosts) or 'no host'}")
        names_iface = any(IFACE in a for proc in case.procs for a in proc.args) or (
            case.router is not None and any(IFACE in loc for loc in case.router.listen))
        if names_iface and case.hosts != ("linux",):
            findings.append(f"{case.id}: names a multicast interface, which this runner finds on Linux alone")
        names_testdir = any(TESTDIR in a for proc in case.procs for a in proc.args) or (
            case.router is not None and (case.router.config is not None
                                         or any(TESTDIR in loc for loc in case.router.listen)))
        if names_testdir and not case.certificates:
            findings.append(f"{case.id}: names files of its directory that it does not make")
        if any(proc.fails and proc.status is not None for proc in case.procs):
            findings.append(f"{case.id}: holds a process to fail and to a status at once")
        for path, text in case.quotes:
            try:
                if text not in (pico / path).read_text(encoding="utf-8"):
                    findings.append(f"{case.id}: {path} no longer has the text the case copies: {text}")
            except OSError:
                findings.append(f"{case.id}: {path} cannot be read")
        try:
            wants_of(pico, case)
        except Refusal as err:
            findings.append(f"{case.id}: {err}")
    checks = (
        (lambda: script_constant(pico, NO_ROUTER, ScriptText("test_all", "binaries")) == list(NO_ROUTER_PROGRAMS),
         f"{NO_ROUTER} runs other programs than NO_ROUTER_PROGRAMS"),
        (lambda: shell_locators(pico) == tuple(loc for _, loc in ROUTED_LOCATORS),
         f"{ROUTED} names other locators than ROUTED_LOCATORS"),
        (lambda: shell_tls_locators(pico) == tuple(loc for _, loc in ROUTED_TLS_LOCATORS),
         f"{ROUTED}'s TLS arm names other locators than ROUTED_TLS_LOCATORS"),
        (lambda: tls_verify_calls((pico / TLS_VERIFY).read_text(encoding="utf-8"))
         == tuple(call[1:] for call in TLS_VERIFY_CALLS),
         f"{TLS_VERIFY} makes other calls of run_test than TLS_VERIFY_CALLS"),
        (lambda: all(config in {step[1] for step in script_tls_steps((pico / case.script).read_text(encoding="utf-8"))
                                if step[0] == "write"}
                     for case in SCRIPT_CASES if case.router is not None
                     for config in ([case.router.config] if case.router.config else [])),
         "a case reads a router configuration its script does not write"),
        (lambda: script_calls(pico, MEMORY_LEAK, {"failure_mode", "pub_and_sub", "query_and_queryable"})
         == list(MEMORY_LEAK_CALLS), f"{MEMORY_LEAK}'s main makes other calls than MEMORY_LEAK_CALLS"),
        (lambda: script_calls(pico, RESTORE, set(RESTORE_ROLES)) == list(RESTORE_CALLS),
         f"{RESTORE}'s main makes other calls than RESTORE_CALLS"),
        (lambda: script_constant(pico, RESTORE, ScriptText(None, "ROUTER_PORT")) == str(RESTORE_ROUTER_PORT)
         and script_constant(pico, RESTORE, ScriptText(None, "ZENOH_PORT")) == str(RESTORE_PROXY_PORT),
         f"{RESTORE} fixes other ports than 7447 and 7448"),
        (lambda: all(script_constant(pico, RESTORE, ScriptText(None, name)) not in (None, "", [], 0)
                     for name in RESTORE_CONSTANTS), f"{RESTORE} lacks a value its restore cases read"),
    )
    for check, finding in checks:
        try:
            if not check():
                findings.append(finding)
        except (Refusal, OSError, ValueError) as err:
            findings.append(f"{finding} ({err})")
    return findings


# ---------------------------------------------------------------------------
# Pure pieces (the selftest drives them)
# ---------------------------------------------------------------------------


def corrected(text: str, corrections: tuple[tuple[str, str], ...], name: str) -> str:
    """The program's text with its corrections made in order; a correction whose text no longer
    occurs exactly once is refused, so a changed upstream text reds rather than being skipped."""
    for found, replacement in corrections:
        count = text.count(found)
        if count != 1:
            raise Refusal(f"{name} has the text a correction replaces {count} times, not once: the correction "
                          f"is stale ({found.strip().splitlines()[0] if found.strip() else repr(found)})")
        text = text.replace(found, replacement, 1)
    return text


# One pair of the integration lane's `corrections`, two raw strings: every pair of the lane's `Build`
# that a program here carries is written so.
LANE_PAIR = re.compile(r'\(\s*r#"(.*?)"#,\s*r#"(.*?)"#,?\s*\)', re.S)


def lane_corrections(text: str, build: str) -> tuple[tuple[str, str], ...]:
    """The `corrections` of the integration lane's `Build` named `build`, read from the lane's
    text; refused when the Build is not there or a pair of it is not two raw strings, so the two
    runs of a program cannot drift apart unseen."""
    start = text.find(f"const {build}: Build = Build {{")
    if start < 0:
        raise Refusal(f"the integration lane has no Build {build}")
    open_at = text.find("corrections: &[", start)
    close_at = text.find("\n    ],\n};", open_at)
    if open_at < 0 or close_at < 0:
        raise Refusal(f"the integration lane's Build {build} has no list of corrections closed as written")
    block = text[open_at + len("corrections: &["):close_at]
    pairs = tuple(LANE_PAIR.findall(block))
    if not pairs or block.count('r#"') != 2 * len(pairs):
        raise Refusal(f"the integration lane's Build {build} has a correction that is not a pair of raw strings")
    return pairs


def corrections_of(program: Program) -> tuple[tuple[str, str], ...]:
    """Every correction a program carries: its own, then the integration lane's it names."""
    if program.lane_corrections is None:
        return program.corrections
    if not INTEGRATION_LANE.is_file():
        raise Refusal(f"{INTEGRATION_LANE} is missing, and {program.name} carries its corrections")
    return program.corrections + lane_corrections(INTEGRATION_LANE.read_text(encoding="utf-8"),
                                                  program.lane_corrections)


def normalized(raw: bytes) -> str:
    """A process's output as text with its line ends LF (a Windows program writes CR LF)."""
    return raw.decode("utf-8", errors="replace").replace("\r\n", "\n")


def nm_imports(listing: str) -> set[str]:
    """The names `nm --undefined-only` lists, a versioned reference read as its name."""
    out = set()
    for line in listing.splitlines():
        words = line.split()
        if words:
            out.add(words[-1].split("@", 1)[0])
    return out


DUMPBIN_ENTRY = re.compile(r"^\s+[0-9A-Fa-f]+\s+([A-Za-z_][A-Za-z0-9_@?$]*)\s*$")


def dumpbin_imports(listing: str) -> set[str]:
    """The names `dumpbin /imports` lists under every module an executable imports from: each by-name
    import is a line of its hint and its name."""
    return {m.group(1) for line in listing.splitlines() if (m := DUMPBIN_ENTRY.match(line))}


def reference_flags(switches: dict[str, int]) -> list[str]:
    """The CMake definitions of zenoh-pico's switches, in name order."""
    return [f"-D{name}={value}" for name, value in sorted(switches.items())]


def refused_switches(switches: dict[str, int], header: str) -> list[str]:
    """The switches asked of zenoh-pico's build that its generated config.h does not state as asked."""
    on, _ = wz_config.pico_flag_states(header)
    return sorted(name for name, value in switches.items()
                  if (value and name not in on) or (not value and name in on))


def order_of(sc: Scenario) -> list[tuple[str, Proc]]:
    """The processes of a scenario in the order they start."""
    if sc.peer is None:
        return [("subject", sc.subject)]
    pair = [("subject", sc.subject), ("peer", sc.peer)]
    return pair if sc.first == "subject" else pair[::-1]


def needs_tls(sc: Scenario | ScriptCase) -> bool:
    """Whether a scenario or a script case needs the tls/ link of the library it plays on: a program of
    the tls/ link, a router that listens on tls/, or a script case that makes its certificates."""
    if isinstance(sc, ScriptCase):
        return sc.certificates
    return sc.tls or any(proc.program in PROGRAMS and PROGRAMS[proc.program].tls for _, proc in order_of(sc))


@dataclass
class Record:
    """What one process of a scenario did: its last start's output, its exit status (None when it
    was stopped while it still ran) and how many times it was started; `err` is its standard error
    when it was read apart from its output (a script that holds a program to a quiet one), else empty."""

    role: str
    proc: Proc
    status: int | None
    text: str
    starts: int = 1
    err: str = ""
    # Seconds from the play's start to the last start's end (None: stopped, or not timed).
    ended_s: float | None = None
    # The datagrams the kernel dropped at the last start's UDP sockets, full when they arrived
    # (`Watched`); None where the host keeps no table of them.
    drops: int | None = None
    # Seconds from the play's start to the read that last found more of them (None: none, or not timed).
    dropped_s: float | None = None


def dropped_at(rec: Record, fed: bool = False) -> str:
    """What the kernel dropped at a process's UDP sockets, as a clause of why it failed, with when it was
    last seen to; empty where it dropped none or was not read, but for a process that another's messages
    alone end (`fed`): a lost message is the first cause it can have, so that too is said."""
    if rec.drops:
        when = "" if rec.dropped_s is None else f", the last by {rec.dropped_s:.1f} s"
        return f", the kernel dropping {rec.drops} datagram(s) at its UDP sockets{when}"
    if not fed:
        return ""
    return (", what the kernel dropped at its UDP sockets not read on this host" if rec.drops is None
            else ", the kernel dropping no datagram at its UDP sockets")


# The kernel's UDP tables of the network a play stands on. Each row is a socket, its inode in the
# tenth column and the datagrams it dropped, full when they arrived, in the thirteenth: a count that
# starts at the socket's creation, so a process's sockets need no reading before its play.
UDP_TABLES = (pathlib.Path("/proc/net/udp"), pathlib.Path("/proc/net/udp6"))
SOCKET_LINK = re.compile(r"^socket:\[(\d+)\]$")


def udp_drops_of(text: str) -> dict[int, int]:
    """{socket inode: datagrams dropped} of the text of a `UDP_TABLES` table, its header line left out."""
    out: dict[int, int] = {}
    for line in text.splitlines()[1:]:
        cols = line.split()
        if len(cols) >= 13 and cols[9].isdigit() and cols[12].isdigit():
            out[int(cols[9])] = int(cols[12])
    return out


def udp_drop_table() -> dict[int, int] | None:
    """{socket inode: datagrams dropped} of every UDP socket of this network; None where the host keeps
    no such table (a host other than Linux)."""
    found: dict[int, int] | None = None
    for table in UDP_TABLES:
        try:
            text = table.read_text(encoding="ascii", errors="replace")
        except OSError:
            continue
        found = {**(found or {}), **udp_drops_of(text)}
    return found


def socket_inodes(pid: int) -> set[int]:
    """The inodes of the sockets process `pid` holds open: none once it has ended."""
    out: set[int] = set()
    try:
        entries = list(pathlib.Path(f"/proc/{pid}/fd").iterdir())
    except OSError:
        return out
    for entry in entries:
        try:
            link = SOCKET_LINK.match(os.readlink(entry))
        except OSError:
            continue
        if link is not None:
            out.add(int(link.group(1)))
    return out


# What the kernel counts of a network's UDP datagrams, of either family, each with the table it stands in, and
# what it gives a socket for its buffers. A play in a sandbox takes its network away with it, so they are read
# as it starts and as it ends or not at all.
UDP_COUNTERS = (("Udp", pathlib.Path("/proc/net/snmp")), ("Udp6", pathlib.Path("/proc/net/snmp6")))
SOCKET_MEMORY = pathlib.Path("/proc/sys/net/core")
SOCKET_MEMORY_NAMES = ("rmem_default", "rmem_max", "wmem_default", "wmem_max")


def udp_counters_of(family: str, text: str) -> dict[str, int]:
    """The counters of `family` in the text of its table of `UDP_COUNTERS`: a line of names over a line of
    values (`Udp:`), or a name, the family's word in front of it, and its value a line (`Udp6`)."""
    rows = [line.split()[1:] for line in text.splitlines() if line.startswith(f"{family}:")]
    if len(rows) == 2:
        return {name: int(value) for name, value in zip(*rows)}
    pairs = [line.split() for line in text.splitlines() if line.startswith(family)]
    return {cols[0][len(family):]: int(cols[1]) for cols in pairs if len(cols) == 2 and cols[1].isdigit()}


def udp_counters() -> dict[str, dict[str, int] | None]:
    """The counters of each family of this network (`UDP_COUNTERS`), None for one the host keeps no table of."""
    out: dict[str, dict[str, int] | None] = {}
    for family, table in UDP_COUNTERS:
        try:
            out[family] = udp_counters_of(family, table.read_text(encoding="ascii", errors="replace"))
        except OSError:
            out[family] = None
    return out


def socket_memory() -> dict[str, int | None]:
    """The bytes this network gives a socket for what it receives and what it sends, when its program asks for
    none and at the most; None for a value it does not state."""
    out: dict[str, int | None] = {}
    for name in SOCKET_MEMORY_NAMES:
        try:
            out[name] = int((SOCKET_MEMORY / name).read_text(encoding="ascii"))
        except (OSError, ValueError):
            out[name] = None
    return out


class Clock:
    """The time a play and a run go by: the machine's. Whatever waits, or says that a wait is over, asks the one
    its play was handed (`Watch.clock`, `Runner.clock`), so the selftest's own (`Standing`) decides which of
    its bounds pass, and how fast the machine ran decides none."""

    def monotonic(self) -> float:
        return time.monotonic()

    def wall(self) -> float:
        """Seconds since the epoch, as a caller states its deadline."""
        return time.time()

    def sleep(self, seconds: float) -> None:
        time.sleep(seconds)

    def ended(self, popen: subprocess.Popen, seconds: float) -> bool:
        """Whether the process ends by itself within `seconds`."""
        try:
            popen.wait(timeout=max(0.0, seconds))
        except subprocess.TimeoutExpired:
            return False
        return True


CLOCK = Clock()


class Watched:
    """One process of a play as the kernel and the clock show it while it runs (`Watch`)."""

    def __init__(self, popen: subprocess.Popen, clock: Clock = CLOCK):
        self.popen = popen
        self.clock = clock
        # The last count of each UDP socket it held, kept once the socket closes; None until a table was read.
        self.dropped: dict[int, int] | None = None
        # When a read last found more dropped than the one before it, and when one first found it ended.
        self.dropped_at: float | None = None
        self.ended_at: float | None = None

    def read(self, table: dict[int, int] | None) -> None:
        """Keep what `table` (`udp_drop_table`) counts dropped at its UDP sockets while it runs, or that it
        ended. A count only grows, so the last read of a socket is its count up to then."""
        if self.ended_at is not None:
            return
        if self.popen.poll() is not None:
            self.ended_at = self.clock.monotonic()
            return
        if table is None:
            return
        held = self.dropped if self.dropped is not None else {}
        before = sum(held.values())
        for inode in socket_inodes(self.popen.pid):
            if inode in table:
                held[inode] = table[inode]
        if sum(held.values()) > before:
            self.dropped_at = self.clock.monotonic()
        self.dropped = held


class Watch:
    """The processes of one play, its programs and its routers (`follow`), each read every `POLL_S` while it
    runs, on a thread of its own, so a play that waits for one process still reads the others. A process
    takes its sockets' counts with it, so whoever stops one reads first (`read`). Times are told from `begun`:
    when the play started, or when its programs could, where a router had to come up before them (`begin`), on
    the `clock` the whole play goes by."""

    def __init__(self, clock: Clock = CLOCK) -> None:
        self.clock = clock
        self.begun = clock.monotonic()
        self.routers: list[Router] = []
        self.watched: list[Watched] = []
        self.lock = threading.Lock()
        self.over = threading.Event()
        self.thread = threading.Thread(target=self.read_on, daemon=True)

    def __enter__(self) -> Watch:
        self.thread.start()
        return self

    def __exit__(self, *_: object) -> None:
        self.over.set()
        self.thread.join()

    def begin(self) -> None:
        self.begun = self.clock.monotonic()

    def follow(self, popen: subprocess.Popen) -> Watched:
        one = Watched(popen, self.clock)
        with self.lock:
            self.watched.append(one)
        return one

    def read(self) -> None:
        with self.lock:
            table = udp_drop_table()
            for one in self.watched:
                one.read(table)

    def read_on(self) -> None:
        while not self.over.wait(POLL_S):
            self.read()

    def said(self, one: Watched, status: int | None) -> dict[str, float | int | None]:
        """What a `Record` states of a process that ended with `status` (None: it was stopped, and has no end
        of its own): when it ended, what the kernel dropped at its sockets, and when it last did."""
        def at(when: float | None) -> float | None:
            return None if when is None else when - self.begun

        return {"ended_s": None if status is None else at(one.ended_at),
                "drops": None if one.dropped is None else sum(one.dropped.values()), "dropped_s": at(one.dropped_at)}


def witness_pattern(pattern: str, port: int | None) -> str:
    """A witness with the router's port in the place of `PORT` (no router: no port matches)."""
    return pattern.replace(PORT, str(port) if port is not None else "(?!)")


def missing_witnesses(sc: Scenario, texts: dict[str, str], port: int | None = None) -> list[tuple[str, str]]:
    """The witnesses of a scenario not yet printed by the process each names."""
    return [(role, pattern) for role, pattern in sc.witnesses
            if not re.search(witness_pattern(pattern, port), texts.get(role, ""), re.M)]


def end_dropped(sc: Scenario, records: list[Record], slowed: set[str]) -> Record | None:
    """The process of a play that did not end because the kernel dropped the message its end waits on, where that says
    nothing of the library: it is in a role of `slowed`, built against a library under a sanitizer, which reads slower
    than the feeder sends as no control beside it does; its feeder ended as it should; it heard the last of what the
    feeder sent before that message, so it was reading to the end; and the kernel still dropped datagrams at its sockets
    while the feeder sent that last (`PERF_LENGTH_S`). One that lacks any of these is held to its end as every other
    is, a play with nothing dropped first of all. That the library hands on the end that does arrive is held by the
    same scenario against a library under no sanitizer, which reads as fast as zenoh-pico."""
    if sc.fed_says is None:
        return None
    fed = next((rec for rec in records if rec.role != sc.fed_by), None)
    feeder = next((rec for rec in records if rec.role == sc.fed_by), None)
    if (fed is None or feeder is None or fed.role not in slowed or fed.status is not None or feeder.status != 0
            or not fed.drops or fed.dropped_s is None or feeder.ended_s is None
            or feeder.ended_s - fed.dropped_s >= PERF_LENGTH_S or not re.search(sc.fed_says[0], fed.text)):
        return None
    return fed


def judge(sc: Scenario, records: list[Record], bound_s: float, port: int | None = None,
          slowed: set[str] = frozenset()) -> list[str]:
    """Why a played scenario is not a pass; empty when it is. `slowed`: the roles built against a library under a
    sanitizer, of which one whose end the kernel dropped (`end_dropped`) is held to all but that end."""
    why = []
    unended = end_dropped(sc, records, slowed)
    for rec in records:
        marker = next((m for m in STUB_MARKERS if m in rec.text), None)
        if marker is not None:
            why.append(f"the {rec.role} compiled to its stub main (it printed '{marker}')")
        if rec is unended:
            continue
        if rec.proc.ends and rec.status is None:
            feeder = next((r for r in records if r.role == sc.fed_by and r.status is not None), None)
            limit = f"{bound_s:.0f} s"
            if feeder is not None:
                at = "" if feeder.ended_s is None else f" at {feeder.ended_s:.1f} s"
                limit = f"{FED_GRACE_S:.0f} s of the end of the {sc.fed_by}{at}, whose messages alone it ends on"
            why.append(f"the {rec.role} did not end within {limit}{dropped_at(rec, feeder is not None)}")
        elif rec.proc.ends and rec.status != 0:
            why.append(f"the {rec.role} exited {rec.status}")
        elif not rec.proc.ends and rec.status is not None:
            why.append(f"the {rec.role} exited {rec.status} before it was stopped")
    texts = {rec.role: rec.text for rec in records}
    for role, pattern in missing_witnesses(sc, texts, port):
        if unended is not None and (role, pattern) == (unended.role, sc.fed_says[1]):
            continue
        why.append(f"the {role} printed no line matching /{witness_pattern(pattern, port)}/")
    return why


# What zenoh-pico's examples and tests print of a session that did not open, before they end.
SESSION_UNOPENED = "Unable to open session!"
UNOPENED = "zenoh-pico did not open its session"
PEER_UNOPENED = "the peer, zenoh-pico's, could not open its session"


def unopened(sc: Scenario | ScriptCase, records: list[Record]) -> str:
    """Why a play of zenoh-pico's own programs that did not pass was no play of its scenario: a session of
    one of them did not open (`SESSION_UNOPENED`), so nothing after it was asked of the machine. Empty where
    each opened, and for the script that runs its programs with no router to find, whose check that line is."""
    if isinstance(sc, ScriptCase) and sc.script == NO_ROUTER:
        return ""
    count = {rec.role: rec.text.count(SESSION_UNOPENED) for rec in records if SESSION_UNOPENED in rec.text}
    said = ", ".join(f"the {role} printed '{SESSION_UNOPENED}' {n} time(s)" for role, n in count.items())
    return f"{UNOPENED}: {said}" if said else ""


def ended_at_open(rec: Record) -> bool:
    """Whether a process ended at its own open: it failed, and the last it printed is that its session did not
    open (`SESSION_UNOPENED`). One that said so and went on, as a program started again does, did not."""
    return rec.status not in (None, 0) and rec.text.rstrip().endswith(SESSION_UNOPENED)


def dials_subject(sc: Scenario) -> bool:
    """Whether the peer's open is answered by the subject itself, which listens where the peer dials: its failing
    to open may then be the subject's doing. Every other peer opens to a router or to a group."""
    return sc.peer is not None and LISTEN in sc.peer.args and "-l" in sc.subject.args


def peer_unopened(sc: Scenario, records: list[Record], library: set[str]) -> str:
    """Why a play that did not pass measured nothing of the library, which played the roles `library`: zenoh-pico's
    peer ended at its own open (`ended_at_open`), so the library had no peer. Empty where the library ended at
    its open too, or where it is what the peer dials (`dials_subject`): the library may then be why."""
    if dials_subject(sc) or any(ended_at_open(rec) for rec in records if rec.role in library):
        return ""
    ended = [rec for rec in records if rec.role not in library and ended_at_open(rec)]
    return f"{PEER_UNOPENED}: it exited {ended[0].status} having printed '{SESSION_UNOPENED}'" if ended else ""


# What a timed play (`Runner.timed`) shows of a scenario's own bound: its processes that end all ended
# within it, passing; all ended passing, the last past it; one did not end within the measuring bound;
# all ended, failing otherwise (an exit status, a line missing, a sanitizer's report); or the play
# measured nothing (`timed_as`).
TIMED_WITHIN = "ended within its bound"
TIMED_LATE = "ended late"
TIMED_STALLED = "stalled"
TIMED_FAILED = "ended failing"
TIMED_UNMEASURED = "measured nothing"
TIMED_WORDS = (TIMED_WITHIN, TIMED_LATE, TIMED_STALLED, TIMED_FAILED, TIMED_UNMEASURED)


def timed_as(sc: Scenario | ScriptCase, records: list[Record], why: str, measured: bool) -> tuple[str, float | None]:
    """What one play of the scenario at a measuring bound past its own shows of its own bound
    `sc.bound_s` (`TIMED_WORDS`), and the latest end of its processes that end (None: none ended, as none
    of a restore case's is to: its play says only whether its script's checks held)."""
    ending = [rec for rec in records if rec.proc.ends]
    ends = [rec.ended_s for rec in ending if rec.ended_s is not None]
    latest = max(ends) if ends else None
    if not measured:
        return TIMED_UNMEASURED, latest
    if any(rec.status is None for rec in ending):
        return TIMED_STALLED, latest
    if why:
        return TIMED_FAILED, latest
    if latest is not None and latest > sc.bound_s:
        return TIMED_LATE, latest
    return TIMED_WITHIN, latest


def ends_of(records: list[Record]) -> str:
    """When each process of a timed play that ends did, or that it did not."""
    said = [f"the {rec.role} did not end" if rec.status is None
            else f"the {rec.role} ended" if rec.ended_s is None
            else f"the {rec.role} ended at {rec.ended_s:.1f} s" for rec in records if rec.proc.ends]
    return f": {', '.join(said)}" if said else ""


def timing_refusal(args: argparse.Namespace, scenarios: list[Scenario | ScriptCase] | None = None) -> str | None:
    """Why a timed run's arguments are refused (None where they are not): `--measure` times the few
    scenarios and script cases `--only` names, each at `--measure-bound`, no shorter than its own bound.
    `scenarios`, once the library's arm has said which play, are held to the bound."""
    measure, bound = getattr(args, "measure", None), getattr(args, "measure_bound", None)
    if measure is None:
        return "--measure-bound is the bound of --measure's plays, and --measure is not given" \
            if bound is not None else None
    if measure < 1:
        return f"--measure is a count of plays, at least 1, not {measure}"
    if not args.only:
        return "--measure times the scenarios --only names, a diagnosis of a few"
    if bound is None:
        return "--measure needs --measure-bound, the bound in seconds its plays are held to"
    for sc in scenarios or []:
        if bound < sc.bound_s:
            return f"--measure-bound {bound:.0f} s is shorter than the {sc.bound_s:.0f} s {sc.id} is held to"
    if scenarios is not None and not scenarios:
        return "--only names no scenario the library's arm plays, so --measure has nothing to time"
    return None


def tail(text: str, lines: int = TAIL_LINES) -> str:
    return "\n".join(text.splitlines()[-lines:])


def compiler_said(path: str, label: str, said: str) -> str:
    """What a program that did not build against the library `label` is read with: the last
    `COMPILE_TAIL_LINES` lines the compiler and the linker printed, or that they printed nothing."""
    head = f"--- {path} against {label}: "
    if not said.strip():
        return head + "the compiler and the linker printed nothing"
    return head + f"the compiler's and the linker's last {COMPILE_TAIL_LINES} lines\n{tail(said, COMPILE_TAIL_LINES)}"


def diagnostics(sc: Scenario | ScriptCase, tag: str, records: list[Record], router_log: str | None) -> str:
    """What a line that is not a pass is read with: the last lines each process of the play printed
    (its standard output and error, as one stream, or apart when a script reads them apart), and the
    router's."""
    parts = [f"--- {rec.role} {rec.proc.program} ({sc.id}, {tag}, start {rec.starts}, "
             f"{'stopped' if rec.status is None else f'exit {rec.status}'}): its last {TAIL_LINES} lines\n"
             f"{tail(rec.text)}" + (f"\n--- its standard error: its last {TAIL_LINES} lines\n{tail(rec.err)}"
                                    if rec.err else "") for rec in records]
    if router_log is not None:
        parts.append(f"--- zenohd ({sc.id}, {tag}): its last {TAIL_LINES} lines\n{tail(router_log)}")
    return "\n".join(parts)


def keep_output(work: pathlib.Path, kept: pathlib.Path) -> int:
    """Copy every output of the play whose directory is `work` whole into `kept`, made where there is
    one to copy: how many there were."""
    files = sorted({p for p in work.rglob("*") if p.suffix in OUTPUT_SUFFIXES and p.is_file()} | set(race_logs(work)))
    for path in files:
        to = kept / path.relative_to(work)
        to.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(path, to)
    return len(files)


# The file `--keep-output` writes of each play beside its outputs (`sockets_of`).
SOCKETS_NAME = "sockets.json"


def sockets_of(sc: Scenario | ScriptCase, tag: str, played: PlayResult) -> dict:
    """What the kernel did to the UDP sockets of a play, which no output of its programs says: each process and
    each router with its exit status (null: it was stopped), its starts (a router's: which of the play's it was),
    the datagrams dropped at the sockets of its last start and the second of the last (`Watch.begun`: a router can
    have dropped before it), and the counters and the buffers of its network (`play_at`; null where the play did
    not say)."""
    def said(rec: Record) -> dict:
        return {"role": rec.role, "program": rec.proc.program, "status": rec.status, "starts": rec.starts,
                "ended_s": rec.ended_s, "drops": rec.drops, "dropped_s": rec.dropped_s}

    return {"scenario": sc.id, "play": tag, "unmeasured": played.unmeasured,
            "processes": [said(rec) for rec in played.records], "routers": [said(rec) for rec in played.routers],
            "network": played.network}


def selected(host: str, sets: list[str] | None, only: list[str] | None,
             multi: bool = True) -> list[Scenario | ScriptCase]:
    """The scenarios and script cases a run on `host` plays against a library of the threading arm
    `multi` names: those of the sets it names (every set of the host when none) that play on the host
    and in that arm, narrowed to the ids `only` names; a set the host does not run and an id of no
    scenario of the arm are refused."""
    host_sets = HOST_SETS[host]
    chosen = list(host_sets) if not sets else sets
    for s in chosen:
        if s not in host_sets:
            raise Refusal(f"a {host} host does not run the set {s} (it runs {', '.join(host_sets)})")
    out: list[Scenario | ScriptCase] = [sc for sc in SCENARIOS
                                        if PROGRAMS[sc.subject.program].set in chosen and host in sc.hosts
                                        and multi in PROGRAMS[sc.subject.program].arms]
    if SCRIPTS in chosen:
        out += [case for case in SCRIPT_CASES if host in case.hosts and multi in case.arms]
    if only:
        known = {sc.id for sc in out}
        unknown = sorted(set(only) - known)
        if unknown:
            raise Refusal(f"no scenario {', '.join(unknown)} among the sets {', '.join(chosen)} of the "
                          f"{ARM_WORDS[multi]} arm")
        out = [sc for sc in out if sc.id in only]
    return out


def scenario_findings(sc: Scenario) -> list[str]:
    """Where one scenario disagrees with the program table or with itself."""
    findings = []
    procs = [sc.subject] + ([sc.peer] if sc.peer is not None else [])
    roles = {"subject"} | ({"peer"} if sc.peer is not None else set())
    for proc in procs:
        if proc.program not in PROGRAMS:
            findings.append(f"{sc.id}: {proc.program} is not a program of the table")
        elif PROGRAMS[proc.program].set not in (PROGRAMS[sc.subject.program].set, "c11"):
            # Every host that compiles a set compiles the C11 one too, so a peer from there is built
            # wherever its subject is; a peer of a third set may not be.
            findings.append(f"{sc.id}: its peer {proc.program} is of neither its subject's set nor the C11 one")
        if (ROUTER in proc.args) and not sc.router:
            findings.append(f"{sc.id}: {proc.program} is handed a router the scenario does not start")
        if TLS_ROUTER in proc.args and not (sc.router and sc.tls):
            findings.append(f"{sc.id}: {proc.program} is handed a tls/ listener of a router the scenario does not "
                            "start")
    arms = PROGRAMS[sc.subject.program].arms if sc.subject.program in PROGRAMS else ()
    for proc in procs:
        if proc.program in PROGRAMS and not set(arms) <= set(PROGRAMS[proc.program].arms):
            findings.append(f"{sc.id}: {proc.program} does not play in every threading arm its subject plays in")
    if sc.first is not None and sc.first not in ("subject", "peer"):
        findings.append(f"{sc.id}: starts with a {sc.first}, which is neither its subject nor its peer")
    elif sc.first is not None and sc.peer is None:
        findings.append(f"{sc.id}: orders a pair it does not have (it has no peer, and starts with the {sc.first})")
    for role, pattern in sc.witnesses:
        if role not in roles:
            findings.append(f"{sc.id}: a witness of a {role} it does not have")
        try:
            re.compile(witness_pattern(pattern, 0))
        except re.error as err:
            findings.append(f"{sc.id}: witness /{pattern}/ is no regular expression ({err})")
    if not sc.witnesses and not any(proc.ends for proc in procs):
        findings.append(f"{sc.id}: nothing in it ends and nothing is witnessed, so it would pass having shown "
                        "nothing")
    if sc.attempts < 1:
        findings.append(f"{sc.id}: attempts below one")
    if sc.scouts and not sc.router:
        findings.append(f"{sc.id}: scouts for a router the scenario does not start")
    listens = [proc for proc in procs if LISTEN in proc.args]
    if listens and (len(listens) != 2 or LISTEN not in order_of(sc)[0][1].args or "-l" not in order_of(sc)[0][1].args):
        findings.append(f"{sc.id}: a listener the harness gives is listened on by the process that starts first and "
                        "dialled by the other")
    if sc.fed_by is not None and (sc.peer is None or sc.fed_by not in roles or sc.attempts != 1):
        findings.append(f"{sc.id}: a process ends on what another sends, once started, and the scenario has no such "
                        "two")
    if sc.fed_says is not None and (sc.fed_by is None or sc.fed_says[1] not in [pattern for _, pattern in sc.witnesses]):
        findings.append(f"{sc.id}: says what a fed process prints at its end, and none is fed or held to that line")
    if any(PORT in pattern for _, pattern in sc.witnesses) and not sc.router:
        findings.append(f"{sc.id}: a witness names the port of a router the scenario does not start")
    if sc.router_port is not None and not sc.router:
        findings.append(f"{sc.id}: fixes the port of a router the scenario does not start")
    if sc.tls and (sc.router_port is not None or sc.subject.program not in PROGRAMS
                   or not PROGRAMS[sc.subject.program].tls):
        findings.append(f"{sc.id}: its router listens on tls/ with the material of a subject of the tls/ link, on "
                        "free ports")
    if sc.router_port is not None and (sc.router_port != FIXED_ROUTER_PORT or sc.router_port in sc.listens):
        findings.append(f"{sc.id}: fixes its router's port at {sc.router_port}, not at {FIXED_ROUTER_PORT} alone, the "
                        "one a play on the host's own network answers for")
    if not sc.hosts or not set(sc.hosts) <= set(HOSTS):
        findings.append(f"{sc.id}: plays on {', '.join(sc.hosts) or 'no host'}, not on hosts of {', '.join(HOSTS)}")
    else:
        # A host plays the scenario only when it compiles the subject's set (`selected`), so the
        # programs are held to the sets of those hosts alone.
        playing = [host for host in sc.hosts if sc.subject.program in PROGRAMS
                   and PROGRAMS[sc.subject.program].set in HOST_SETS[host]]
        if any(PROGRAMS[proc.program].set not in HOST_SETS[host] for host in playing for proc in procs
               if proc.program in PROGRAMS):
            findings.append(f"{sc.id}: plays on a host that does not compile one of its programs")
    return findings


GATE_OFF_RE = re.compile(r"\b(Z_FEATURE_[A-Z0-9_]+)\s*==\s*0\b")
GATE_ON_RE = re.compile(r"\b(Z_FEATURE_[A-Z0-9_]+)\s*==\s*1\b")
MAIN_RE = re.compile(r"^\s*int\s+main\s*\(")
DIRECTIVE_IF_RE = re.compile(r"^\s*#\s*(?:el)?if\b")


def gate_needs_off(text: str) -> set[str]:
    """The switches a program's text gates code on being off: each `Z_FEATURE_X == 0` of an `#if` or
    `#elif`, its continued lines joined, but the threading switch, which `Program.arms` answers."""
    out: set[str] = set()
    for line in text.replace("\\\n", " ").splitlines():
        if DIRECTIVE_IF_RE.match(line):
            out |= set(GATE_OFF_RE.findall(line))
    out.discard(pwp.THREAD_MACRO)
    return out


def gate_needs_on(text: str) -> set[str]:
    """Those of `LOCAL_DELIVERY` a program's whole body is gated on: each stated `== 1` by the `#if`
    whose `#else` holds a `main` of its own, the stub. A case of a body that one of them gates is no
    such gate: without it the rest of the program still runs."""
    out: set[str] = set()
    opened: list[tuple[str, bool]] = []
    for line in text.replace("\\\n", " ").splitlines():
        words = line.strip().lstrip("#").split(None, 1) if line.lstrip().startswith("#") else []
        word = words[0] if words else ""
        if word.startswith("if"):
            opened.append((line, False))
        elif word == "else" and opened:
            opened[-1] = (opened[-1][0], True)
        elif word == "endif" and opened:
            opened.pop()
        elif MAIN_RE.match(line) and len(opened) == 1 and opened[0][1]:
            out |= set(GATE_ON_RE.findall(opened[0][0])) & set(LOCAL_DELIVERY)
    return out


def table_findings(pico: pathlib.Path) -> list[str]:
    """Where the program table and the scenarios disagree with the vendored tree or with each
    other."""
    findings = []
    pop = population(pico)
    if not pop:
        findings.append(f"no program of zenoh-pico under {pico}: the submodule is not checked out")
    for path in sorted(pop - set(PROGRAMS) - set(NOT_RUN)):
        findings.append(f"{path} is a program of zenoh-pico that is neither run nor left out with a reason")
    for path in sorted(set(PROGRAMS) & set(NOT_RUN)):
        findings.append(f"{path} is run and left out at once")
    for path in sorted((set(PROGRAMS) | set(NOT_RUN)) - pop):
        findings.append(f"{path} is named here and is no program of zenoh-pico at the pin")
    subjects: dict[str, int] = {}
    for sc in SCENARIOS:
        subjects[sc.subject.program] = subjects.get(sc.subject.program, 0) + 1
        findings += scenario_findings(sc)
    for path in sorted(PROGRAMS):
        if subjects.get(path, 0) != 1:
            findings.append(f"{path} is the subject of {subjects.get(path, 0)} scenarios, not one")
        src = pico / path
        if src.is_file():
            try:
                text = corrected(src.read_text(encoding="utf-8"), corrections_of(PROGRAMS[path]), PROGRAMS[path].name)
            except Refusal as refusal:
                findings.append(f"{path}: {refusal}")
                continue
            for gated, stated, word in ((gate_needs_off(text), PROGRAMS[path].needs_off, "off"),
                                        (gate_needs_on(text), PROGRAMS[path].needs_on, "on")):
                if gated != set(stated):
                    findings.append(f"{path} gates code on {', '.join(sorted(gated)) or 'no switch'} {word}, and the "
                                    f"table says {', '.join(sorted(stated)) or 'none'}")
    return findings + script_findings(pico)


# ---------------------------------------------------------------------------
# The libraries and the compilers
# ---------------------------------------------------------------------------


# The letters of the two arms: the library under test and zenoh-pico, the reference.
LIBRARY = "W"
REFERENCE = "P"


@dataclass
class Library:
    """A library the programs are compiled against: the letter of its arm (W the library under test,
    P zenoh-pico), what a verdict line calls it, its include directories, what links it (Linux: cc's
    words; Windows: its import libraries) and the files a program needs beside it to run (Windows:
    its DLLs; Linux: nothing, its link names the directories of `run_from` relative to itself)."""

    letter: str
    label: str
    includes: list[pathlib.Path]
    link: list[str]
    runtime: list[pathlib.Path]
    # Whether its build carries the tls/ link, as its header states it (`header_tls`).
    tls: bool = False
    # Every field below is named where it is given: two of them are a value and its reason, and a
    # value handed in the place of another would read as the build's state.
    _: KW_ONLY
    # The Mbed TLS crypto library a program that calls Mbed TLS itself is built with beside it (None:
    # no such program is built against it), and why it is not there where its build did not happen
    # (`provide_crypto`), which the line of each scenario that needed it says.
    crypto: Crypto | None = None
    crypto_missing: str = ""
    # Its threading arm, as its header states it (`header_multi_thread`).
    multi: bool = True
    # The pico switches its header states on (`wz_config.pico_flag_states`).
    on: frozenset[str] = frozenset()
    # What it was built under, and the runtime of its sanitizer a program built against it uses: on
    # Linux the nightly's, which the program links (`sanitized_link`); on Windows the toolset's DLL,
    # which runs beside the program (in `runtime` too).
    instrumentation: Instrumentation = NONE
    sanitizer_runtime: pathlib.Path | None = None
    # Linux: the directories its shared libraries are loaded from, which a program's link names
    # relative to the program (`run_path_words`), so a tree of programs and libraries moved whole
    # still runs.
    run_from: list[pathlib.Path] = field(default_factory=list)
    # zenoh-pico's: the headers its CMake made, by the path a program includes each by, with their digests.
    generated: dict[str, str] = field(default_factory=dict)


def run_path_words(lib: Library, work: pathlib.Path) -> list[str]:
    """The linker's words that make a program written in `work` load `lib`'s shared libraries from
    `lib.run_from`, each named from the program's own directory (`$ORIGIN`), never by where the tree
    was built: the tree is read from wherever it is moved to (`--build-into`, `--prebuilt`)."""
    return [f"-Wl,-rpath,$ORIGIN/{pathlib.Path(os.path.relpath(d, work)).as_posix()}" for d in lib.run_from]


@dataclass
class Crypto:
    """An Mbed TLS crypto library: its include directories and what links it (Linux: cc's words;
    Windows: its static library)."""

    includes: list[pathlib.Path]
    link: list[str]
    # The headers its build made, as `Library.generated`.
    generated: dict[str, str] = field(default_factory=dict)


def header_tls(header: str) -> bool:
    """Whether a library's config.h states that its build carries the tls/ link: zenoh-pico's switch,
    or wz's own capability macro where its header states that switch 0 (`TLS_EITHER`)."""
    on, _ = wz_config.pico_flag_states(header)
    return "Z_FEATURE_LINK_TLS" in on or wz_config.wz_feature_states(header).get("ZEXT_FEATURE_LINK_TLS") == 1


def header_multi_thread(header: str, name: str) -> bool:
    """Whether a library's config.h states zenoh-pico's multi-threaded arm; refused when it states
    `Z_FEATURE_MULTI_THREAD` neither on nor off, or both."""
    on, off = wz_config.pico_flag_states(header)
    switch = pwp.THREAD_MACRO
    if (switch in on) == (switch in off):
        raise Refusal(f"{name} states {switch} {'both on and off' if switch in on else 'not at all'}")
    return switch in on


# The standard cl compiles a C++ program in (`Windows.compile`).
CXX_STD = "/std:c++14"


def say(line: str) -> None:
    pwp.say(line)


def units_of(program: Program, lib: Library) -> list[pathlib.Path]:
    """The harness units linked beside a program: the unbuffered streams always, and zenoh-pico's task
    calls beside a program that starts its own tasks when it is built against the library under test
    (zenoh-pico, the control, has its own); and always the two calls that give a program the addresses
    of its play (`PLAY_ADDRESSES`)."""
    return [UNBUFFERED, PLAY_ADDRESSES] + ([TASK_CALLS] if program.task_calls and lib.letter == LIBRARY else [])


@dataclass
class Compiled:
    """A program's executable, or None where it did not compile or link, with what the compiler and
    the linker printed for the failing call (empty for a program that built)."""

    exe: pathlib.Path | None
    said: str = ""


class Linux:
    name = "linux"
    width = os.uname().machine if hasattr(os, "uname") else ""

    def compiler_missing(self, work: pathlib.Path, cxx: bool) -> str | None:
        """Why this host cannot compile the run's programs (None where it can): `cc`, and `c++` where a
        program of the run is C++, each on the PATH."""
        missing = [c for c in ("cc", "c++") if (c == "cc" or cxx) and shutil.which(c) is None]
        if not missing:
            return None
        return f"{' and '.join(missing)} {'is' if len(missing) == 1 else 'are'} not on this host's PATH"

    def compile(self, program: Program, lib: Library, work: pathlib.Path) -> Compiled:
        src = prepared(program, work)
        crypto = lib.crypto if program.crypto and lib.crypto is not None else Crypto([], [])
        exe = work / program.name
        compiler, flags, lang, sources, wraps = cc_words(program, lib, crypto, src)
        if lib.instrumentation.sanitizer:
            return self.compile_sanitized(compiler, flags, lang, sources, exe, lib, crypto, work, wraps)
        cmd = ([compiler] + flags + lang + sources + (["-x", "none"] if lang else []) + ["-o", str(exe)]
               + wraps + lib.link + run_path_words(lib, work) + crypto.link)
        built = subprocess.run(cmd, cwd=work, stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                               encoding="utf-8", errors="replace")
        if built.returncode != 0:
            return Compiled(None, built.stdout)
        return Compiled(exe)

    def compile_sanitized(self, compiler: str, flags: list[str], lang: list[str], sources: list[str],
                          exe: pathlib.Path, lib: Library, crypto: Crypto, work: pathlib.Path,
                          wraps: list[str]) -> Compiled:
        """A program compiled under the library's sanitizer and linked in a step of its own, the linker
        given `wraps`, with the nightly's runtime of it and not the C compiler's (`sanitized_link`),
        which a link through `-fsanitize` would bring."""
        if lib.sanitizer_runtime is None:
            raise Refusal(f"{lib.label} names no runtime of {lib.instrumentation.sanitizer} to link a program with")
        objects = work / "objects"
        objects.mkdir(exist_ok=True)
        compiled = subprocess.run([compiler] + flags + sanitized_compile(lib.instrumentation.sanitizer) + lang
                                  + sources, cwd=objects, stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                                  encoding="utf-8", errors="replace")
        if compiled.returncode != 0:
            return Compiled(None, compiled.stdout)
        made = [str(objects / f"{pathlib.Path(source).stem}.o") for source in sources]
        linked = subprocess.run([compiler, "-pthread"] + made + ["-o", str(exe)] + wraps + lib.link
                                + run_path_words(lib, work) + crypto.link
                                + sanitized_link(lib.sanitizer_runtime), cwd=work, stdout=subprocess.PIPE,
                                stderr=subprocess.STDOUT, encoding="utf-8", errors="replace")
        if linked.returncode != 0:
            return Compiled(None, linked.stdout)
        return Compiled(exe)

    def imports(self, exe: pathlib.Path, work: pathlib.Path) -> set[str] | None:
        listed = subprocess.run(["nm", "--undefined-only", str(exe)], stdout=subprocess.PIPE,
                                stderr=subprocess.STDOUT, encoding="utf-8", errors="replace")
        return nm_imports(listed.stdout) if listed.returncode == 0 else None

def cc_words(program: Program, lib: Library, crypto: Crypto,
             src: pathlib.PurePath) -> tuple[str, list[str], list[str], list[str], list[str]]:
    """How Linux compiles `program` from `src` against `lib`: the compiler, its flags, the words that name
    the sources' language, the sources, and what the linker is asked to put in a call's place."""
    includes = (list(lib.includes) + ([PICO / "tests"] if program.set == "tests" else [])
                + list(crypto.includes))
    extra = (([PROXY, PROXY_PORT] if program.proxy else [])
             + units_of(program, lib))
    defines = (["Z_ADVANCED_PUBSUB_TEST_USE_TCP_PROXY"] if program.proxy else []) + list(PLAY_CALLS)
    # pico's own build compiles every example and test as C11 with the compiler's extensions
    # (`set(CMAKE_C_STANDARD 11)`, the examples' `C_STANDARD 11` property), which its Unix
    # header relies on; a C++ program as C++11 with them (`cxx_std_11` of `tests/cpp`), the
    # harness units beside it compiled as C++ too, which their text is written to be.
    compiler, std, lang = (("c++", "-std=gnu++11", ["-x", "c++"]) if program.cxx
                           else ("cc", "-std=gnu11", []))
    flags = ([std, "-DZENOH_LINUX", "-pthread"] + [f"-I{d}" for d in includes]
             + [f"-D{d}" for d in defines])
    return compiler, flags, lang, [str(src)] + [str(x) for x in extra], [PROXY_WRAP] if program.proxy else []


# What the value of a variable changes in what a command here makes: what cl and link search and take
# beside their own arguments, and what CMake and NMake configure and build by; CMake reads others under
# `CMAKE_`.
CL_VARIABLES = ("INCLUDE", "LIB", "LIBPATH", "CL", "_CL_", "LINK", "_LINK_")
CMAKE_VARIABLES = ("CC", "CFLAGS", "CXX", "CXXFLAGS", "LDFLAGS", "RC", "RCFLAGS", "MAKEFLAGS")
CMAKE_VARIABLE = "CMAKE_"


class Windows:
    name = "windows"
    # Every batch script a build of a package's tree runs, where one is under way (`package_commands`).
    planned: frozenset[str] | None = None

    def __init__(self, vcvars: str, width: str):
        # A host with no Visual Studio is one that cannot judge the library (`compiler_missing`), not a
        # refused run.
        try:
            self.vs: pathlib.Path | None = pwp.vs_root()
            self.no_vs = ""
        except pwp.Refusal as err:
            self.vs, self.no_vs = None, str(err)
        self.vcvars = vcvars
        self.width = width
        self.adapters: str | None = None

    def group_adapter(self) -> str | None:
        """The name zenoh-pico knows the adapter this host sends its group by (`PlayAddresses`), or None when
        the host has no route to the group or lists no such adapter that is up."""
        if self.adapters is None:
            listed = subprocess.run(["powershell", "-NoProfile", "-NonInteractive", "-Command", ADAPTERS_PS],
                                    stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, encoding="utf-8",
                                    errors="replace")
            self.adapters = listed.stdout if listed.returncode == 0 else ""
        source = group_source()
        return windows_adapter_of(self.adapters, source) if source is not None else None

    def run_in_vs(self, work: pathlib.Path, name: str, lines: list[str]) -> bool:
        """Whether every line, run in order in the environment `vcvarsall.bat` sets up for the width from
        the pinned toolset (`pwp.vcvars_line`), as each program's `cl` is, succeeded."""
        bat = work / f"{name}.bat"
        script = self.vs_script(work, lines)
        self.hold_to_plan(script)
        bat.write_text(script, encoding="ascii")
        return self.batch(bat)

    def vs_script(self, work: pathlib.Path, lines: list[str]) -> str:
        """The batch script `run_in_vs` runs."""
        text = "@echo off\r\n" + pwp.vcvars_line(self.vs, self.vcvars) + f'cd /d "{work}"\r\n'
        for line in lines:
            text += line + "\r\nif errorlevel 1 exit /b 1\r\n"
        return text + "exit /b 0\r\n"

    def batch(self, bat: pathlib.Path) -> bool:
        return subprocess.run(["cmd.exe", "/c", str(bat)]).returncode == 0

    def hold_to_plan(self, script: str) -> None:
        """Refuse a script the materials of the tree under way do not state: they would not be what it is made of."""
        if self.planned is not None and script not in self.planned:
            raise Unstated(f"the build runs a command its materials do not state: {script.splitlines()[-1]}")

    def compiler_missing(self, work: pathlib.Path, cxx: bool) -> str | None:
        """Why this host cannot compile the run's programs (None where it can): no Visual Studio, or no
        `cl` in the environment `vcvarsall.bat` sets up for the width (`pwp.cl_missing`), which compiles
        C and C++ alike."""
        if self.vs is None:
            return self.no_vs
        return pwp.cl_missing(self.vs, self.vcvars, work)

    def cl(self, work: pathlib.Path, name: str, args: str, std: str = pwp.C_STD) -> tuple[bool, str]:
        """One `cl` call of a program's build, with what it printed (`pwp.run_cl_said`)."""
        assert self.vs is not None, "a run with no Visual Studio compiles nothing (compiler_missing)"
        self.hold_to_plan(pwp.cl_script(self.vs, self.vcvars, work, args, std))
        return pwp.run_cl_said(self.vs, self.vcvars, work, name, args, std)

    def compile(self, program: Program, lib: Library, work: pathlib.Path) -> Compiled:
        src = prepared(program, work)
        crypto = lib.crypto if program.crypto and lib.crypto is not None else Crypto([], [])
        exe = windows_exe(program, work)
        calls = cl_calls(program, lib, crypto, src, exe, work)
        said = ""
        for name, args, std in calls:
            ok, said = self.cl(work, name, args, std)
            if not ok:
                return Compiled(None, said)
        if not exe.is_file():
            return Compiled(None, f"cl ended 0 and wrote no {exe.name}\n{said}")
        for dll in lib.runtime:
            shutil.copy2(dll, work / dll.name)
        return Compiled(exe)

    def imports(self, exe: pathlib.Path, work: pathlib.Path) -> set[str] | None:
        if not self.run_in_vs(work, "imports", self.imports_lines(exe, work)):
            return None
        return dumpbin_imports((work / "imports.txt").read_text(encoding="utf-8", errors="replace"))

    def imports_lines(self, exe: pathlib.Path, work: pathlib.Path) -> list[str]:
        return [f'dumpbin /nologo /imports "{exe}" > "{work / "imports.txt"}"']

    def program_scripts(self, program: Program, lib: Library, work: pathlib.Path) -> list[str]:
        """The scripts a build of `program` against `lib` in `work` runs (`Builder.build`), in their order."""
        crypto = lib.crypto if program.crypto and lib.crypto is not None else Crypto([], [])
        exe = windows_exe(program, work)
        calls = cl_calls(program, lib, crypto, source_place(program, work), exe, work)
        return ([pwp.cl_script(self.vs, self.vcvars, work, args, std) for _, args, std in calls]
                + ([self.vs_script(work, self.imports_lines(exe, work))] if program.body is not None else []))

    def setting(self, work: pathlib.Path) -> tuple[dict[str, str], dict[str, str]]:
        """What this host builds the programs and zenoh-pico in, read in the environment it builds them in: the
        MSVC toolset, the CMake and the Windows SDK (`windows_toolchain`), and the variables that change what the
        commands make, at their values (`windows_variables`)."""
        said = work / "setting.txt"
        # The redirection stands first: a digit before `>` would name a stream. `set NAME` prints every variable
        # whose name so begins, and fails where there is none, which `ver` passes over; a space after the
        # name would be read as part of it.
        asked = ("VCToolsVersion", "WindowsSDKVersion", *CL_VARIABLES, *CMAKE_VARIABLES, CMAKE_VARIABLE)
        if not self.run_in_vs(work, "setting", [f'>"{said}" cmake --version',
                                                *(f'>>"{said}" 2>nul set {name}&ver >nul' for name in asked)]):
            raise Refusal(f"vcvarsall.bat {self.vcvars} of {self.vs} set up no MSVC toolset, or this host has no cmake")
        # A byte outside UTF-8 is kept as it is spelled, so two values that differ in one are not read alike.
        text = said.read_text(encoding="utf-8", errors="backslashreplace")
        return windows_toolchain(text), windows_variables(text)


def windows_exe(program: Program, work: pathlib.Path) -> pathlib.Path:
    return work / f"{program.name}.exe"


def windows_variables(said: str) -> dict[str, str]:
    """The variables of `CL_VARIABLES` and `CMAKE_VARIABLES`, and those under `CMAKE_VARIABLE`, that a text of
    `NAME=value` lines gives a value, by their names in upper case, as Windows tells none apart by case."""
    stated = {}
    for line in said.splitlines():
        name, equals, value = line.partition("=")
        name = name.upper()
        if equals and value and (name in CL_VARIABLES + CMAKE_VARIABLES or name.startswith(CMAKE_VARIABLE)):
            stated[name] = value
    return stated


def windows_toolchain(said: str) -> dict[str, str]:
    """The toolset, the CMake and the Windows SDK of a text that states the first and the last as vcvarsall.bat
    sets them, `NAME=value`, and the second as `cmake --version` prints it; `absent` for one it does not state.
    The SDK's value ends in the separator of the directory it names."""
    def stated(pattern: str) -> str:
        found = re.search(rf"(?m)^{pattern}", said)
        return found.group(1) if found else "absent"

    return {"MSVC toolset": stated(r"VCToolsVersion=([^\s\\]+)"), "cmake": stated(r"cmake version (\S+)"),
            "Windows SDK": stated(r"WindowsSDKVersion=([^\s\\]+)")}


# The C runtime zenoh-pico's own DLL is built against, CMake's default, and so every program beside it.
MSVC_RUNTIME = "/MD"


def cl_calls(program: Program, lib: Library, crypto: Crypto, src: pathlib.PurePath, exe: pathlib.PurePath,
             work: pathlib.PurePath) -> list[tuple[str, str, str]]:
    """The `cl` calls that build `program` from `src` against `lib` into `exe`, each its name, its
    arguments and its one standard (`pwp.cl_script`), in the order they run in `work`."""
    includes = (list(lib.includes) + ([PICO / "tests"] if program.set == "tests" else [])
                + list(crypto.includes))
    if program.set in ("c11", "c99"):
        includes.append(MSVC_POSIX)
    # zenoh-pico's Windows build is C11 with `ZENOH_WINDOWS` (`cl_script` gives both); the C11
    # atomics of the throughput and latency programs are behind their own switch; `/MD` is the C
    # runtime zenoh-pico's own DLL is built against; the programs' text is UTF-8. A C++ program is
    # compiled as C++14, the oldest standard cl names, with the exceptions model CMake gives it,
    # and the harness units beside it as C11, each in a cl of its own language (cl takes one
    # standard a call, D8016), so neither is compiled with the other's meaning; one link joins them.
    runtime = [MSVC_RUNTIME, "/utf-8"] + [f"/D{call}" for call in PLAY_CALLS]
    common = runtime + [f'/I"{d}"' for d in includes]
    c_words = ["/experimental:c11atomics"]
    units = [f'"{u}"' for u in units_of(program, lib)]
    links = [f'"{x}"' for x in lib.link + crypto.link] + [f'/Fe:"{exe}"']
    # Against a library built under a sanitizer every call compiles under it, as a package's programs
    # are (`pwp.program_args`), and the link that ends them takes no incremental linking.
    sanitizer = lib.instrumentation.sanitizer
    closing = [pwp.SANITIZED_LINK] if sanitizer else []

    def opening(name: str) -> list[str]:
        return [pwp.sanitized_cl(sanitizer, work / f"{name}-cl.pdb")] if sanitizer else []

    if not program.cxx:
        words = opening(program.name) + common + c_words + [f'"{src}"'] + units + links + closing
        return [(program.name, " ".join(words), pwp.C_STD)]
    # `tests/cpp` takes the library as the imported target of its installed package, whose include
    # directories CMake gives as system ones, `/external:I` at `/external:W0`: a warning raised
    # inside the library's headers is not the program's. zenoh-pico's C headers raise one in C++
    # that cl makes an error by default (C4576, a C compound literal), so compiled with `/I` the
    # program does not build against zenoh-pico itself.
    cxx_words = runtime + ["/external:W0"] + [f'/external:I"{d}"' for d in lib.includes] + ["/EHsc", "/TP"]
    # Each object is written in `work`, where cl runs, under its source's stem.
    objects = []
    calls = []
    for lang, std, words, sources in (("cxx", CXX_STD, cxx_words, [src]),
                                      ("c", pwp.C_STD, common + c_words + ["/TC"], units_of(program, lib))):
        if not sources:
            continue
        args = opening(f"{program.name}-{lang}") + words + ["/c"] + [f'"{s}"' for s in sources]
        calls.append((f"{program.name}-{lang}", " ".join(args), std))
        objects += [f'"{work / (pathlib.Path(s).stem + ".obj")}"' for s in sources]
    calls.append((program.name, " ".join(opening(program.name) + [MSVC_RUNTIME] + objects + links + closing), pwp.C_STD))
    return calls


def source_compiled(program: Program) -> bytes:
    """The bytes of the program's source as it is compiled: upstream's file, with its corrections made."""
    src = PICO / program.path
    if not src.is_file():
        raise Refusal(f"{src} is missing; run `git submodule update --init vendor/zenoh-pico`")
    corrections = corrections_of(program)
    if not corrections:
        return src.read_bytes()
    return corrected(src.read_text(encoding="utf-8"), corrections, program.name).encode("utf-8")


def source_place(program: Program, work: pathlib.Path) -> pathlib.Path:
    """Where the program's source is compiled from: upstream's file, or the copy in `work` with its corrections."""
    return work / pathlib.PurePosixPath(program.path).name if corrections_of(program) else PICO / program.path


def prepared(program: Program, work: pathlib.Path) -> pathlib.Path:
    """The program's source to compile (`source_place`), its copy written where it has corrections."""
    source, place = source_compiled(program), source_place(program, work)
    if place.parent == work:
        place.write_bytes(source)
    return place


def package_library(archive: pathlib.Path, scratch: pathlib.Path) -> tuple[Library, list[str], str]:
    """The release build of a Windows package's library, the features it was built with and its width."""
    top = pwp.extract_zip(archive, scratch / "package")
    findings = pwp.package_findings(top)
    if findings:
        raise Refusal(f"{archive.name} does not match its manifest: {'; '.join(findings)}")
    manifest = json.loads((top / pwp.MANIFEST).read_text(encoding="utf-8"))
    return packaged_library(top, manifest, archive.name)


def packaged_library(top: pathlib.Path, manifest: dict, name: str) -> tuple[Library, list[str], str]:
    """The release build of the library of the package `name` extracted to `top`, by the names its
    manifest states (a package built under another library's name carries that name's files): each
    library's import library `<library>.lib` and its DLL under the version it is named by
    (`pwp.manifest_named`: the product version the manifest states, else the ABI major;
    `pwp.shipped_dll`), the features it was built with and its width. A file of them missing, or a
    manifest that lists no features, is refused."""
    arch = pwp.arch_of_target(manifest.get("target", ""))
    libraries = pwp.manifest_libraries(manifest)
    named = pwp.manifest_named(manifest)
    features = manifest.get("features")
    if not isinstance(features, list) or not features:
        raise Refusal(f"{name}'s manifest lists no features of the build")
    lib = Library(LIBRARY, f"{top.name} (release)", [top / "include"],
                  [str(top / "release" / "lib" / f"{library}.lib") for library in libraries],
                  [top / pwp.shipped_dll("release", library, named) for library in libraries])
    header = top / "include" / "zenoh-pico" / "config.h"
    for path in [pathlib.Path(x) for x in lib.link] + lib.runtime + [header]:
        if not path.is_file():
            raise Refusal(f"{name} has no {path.relative_to(top).as_posix()}")
    lib.tls = header_tls(header.read_text(encoding="utf-8"))
    lib.multi = header_multi_thread(header.read_text(encoding="utf-8"), f"{name}'s config.h")
    lib.on = frozenset(wz_config.pico_flag_states(header.read_text(encoding="utf-8"))[0])
    return lib, features, arch


def nightly_channel(text: str) -> str:
    """The channel a rust-toolchain.toml's text pins."""
    found = re.search(r'^channel = "([^"]+)"$', text, re.M)
    if found is None:
        raise Refusal(f"{NIGHTLY_PINS.relative_to(ROOT).as_posix()} names no channel")
    return found.group(1)


def library_toolchain(instrument: Instrumentation) -> dict[str, str]:
    """The environment that picks the toolchain a library under `instrument` is built by: the pinned
    nightly (`NIGHTLY_PINS`), which alone takes the flags of one; none for a library under nothing,
    which the checkout's own toolchain file picks."""
    return {"RUSTUP_TOOLCHAIN": nightly_channel(NIGHTLY_PINS.read_text(encoding="utf-8"))} if instrument else {}


def sanitized_compile(sanitizer: str) -> list[str]:
    """What compiles a program's sources into objects under `sanitizer`."""
    return [f"-fsanitize={sanitizer}", "-fno-omit-frame-pointer", "-g", "-c"]


def sanitized_link(runtime: pathlib.Path) -> list[str]:
    """What links a program compiled under a sanitizer against the instrumented library, after the
    library: the nightly's runtime of it, whole and its symbols exported, which the library's
    instrumentation calls into (a system compiler's own runtime can be older than the compiler that
    instrumented the library), and the system libraries that runtime calls."""
    return ["-Wl,--whole-archive", str(runtime), "-Wl,--no-whole-archive", "-Wl,--export-dynamic",
            "-lpthread", "-lm", "-ldl", "-lrt"]


# A module `dumpbin /imports` lists an image importing from, above that module's functions.
DUMPBIN_MODULE = re.compile(r"^ {4}(\S+\.dll)\s*$", re.IGNORECASE)


def dumpbin_import_table(listing: str) -> dict[str, set[str]]:
    """The functions `dumpbin /imports` lists an image importing by name, by the module each is
    imported from, that module's name in lower case."""
    table: dict[str, set[str]] = {}
    module = None
    for line in listing.splitlines():
        found = DUMPBIN_MODULE.match(line)
        if found:
            module = found.group(1).lower()
            table.setdefault(module, set())
            continue
        entry = DUMPBIN_ENTRY.match(line)
        if entry and module is not None:
            table[module].add(entry.group(1))
    return table


def windows_instrumented(listing: str, arch: str) -> bool:
    """Whether a DLL of the width `arch` whose imports `dumpbin /imports` listed was built under
    AddressSanitizer: its instrumentation calls the sanitizer's functions in the toolset's runtime
    DLL (`pwp.ASAN_RUNTIME`), and a DLL built without it imports nothing of that DLL."""
    names = dumpbin_import_table(listing).get(pwp.ASAN_RUNTIME[arch].lower(), set())
    return any(name.startswith("__asan_") for name in names)


def sanitizer_findings(records: list[Record], roles: set[str]) -> list[str]:
    """A finding for each process of `roles` whose output holds a sanitizer's report, with the
    report's first line."""
    out = []
    for rec in records:
        found = SANITIZER_REPORT.search(rec.text + "\n" + rec.err) if rec.role in roles else None
        if found is not None:
            out.append(f"the {rec.role} printed a sanitizer's report: {found.group(0).strip()}")
    return out


# What a program with races of its own is told after ThreadSanitizer's options, the last of an option being the one
# read: it runs on past a report, so one of the library's behind the program's own is made too, ends with its own exit
# status, keeps enough of each thread's past to name both accesses, and writes its reports into files of the play's
# directory, one a process, where no line it prints can fall inside one.
RACE_LOG = "tsan"
RACE_OPTIONS = f":halt_on_error=0:exitcode=0:history_size=7:log_path={RACE_LOG}"

RACE_BAR = re.compile(r"^={18}$", re.M)
RACE_COUNT = re.compile(r"ThreadSanitizer: reported \d+ warnings")
RACE_KIND = re.compile(r"WARNING: ThreadSanitizer: data race \(pid=\d+\)")
RACE_ACCESS = re.compile(r"  (?:Previous )?(?:atomic )?(?:read|write) of size \d+ at 0x[0-9a-f]+ by .*:", re.I)
RACE_FRAME = re.compile(r"    #\d+ (?P<function>.+?) (?P<file>\S+?)(?::(?P<line>\d+))?(?::\d+)? "
                        r"\((?P<module>\S+)\+0x[0-9a-f]+\)(?: \(BuildId: [0-9a-f]+\))?")
# The runtime's own frames, an interceptor's above the call it stands for.
RACE_RUNTIME = re.compile(r"/compiler-rt/lib/(?:tsan|sanitizer_common)/")


@dataclass(frozen=True)
class Frame:
    """One frame of a report: the function, its source file and line (0: none stated) and the image it lies in."""

    function: str
    file: str
    line: int
    module: str

    def __str__(self) -> str:
        return f"{self.function} ({pathlib.PurePosixPath(self.file).name}:{self.line}, {self.module})"


def races_of(sc: Scenario | ScriptCase) -> tuple[OwnRace, ...]:
    """The races the programs of a scenario or script case have of their own (`PROGRAM_OWN_RACES`)."""
    return tuple(race for path in sorted(programs_of([sc])) for race in PROGRAM_OWN_RACES.get(path, ()))


def race_reports(text: str) -> list[str]:
    """The reports in what a process's ThreadSanitizer wrote, whole; its closing count is none."""
    parts = [part.strip("\n") for part in RACE_BAR.split(text)]
    return [part for part in parts if part.strip() and not RACE_COUNT.fullmatch(part.strip())]


def race_tops(report: str) -> tuple[Frame, Frame] | str:
    """The innermost frame of each of the two accesses of a data race's report, the runtime's own passed over; or why
    they cannot be read."""
    lines = report.splitlines()
    if not RACE_KIND.fullmatch(lines[0]):
        return f"it is no data race: {lines[0].strip()}"
    if not any(line.startswith("SUMMARY: ThreadSanitizer: data race ") for line in lines):
        return "the report is cut short"
    tops = []
    for at, line in enumerate(lines):
        if not RACE_ACCESS.fullmatch(line):
            continue
        for below in lines[at + 1:]:
            found = RACE_FRAME.fullmatch(below)
            if found is None:
                return f"the stack of an access is not stated ({line.strip()})"
            if not RACE_RUNTIME.search(found["file"]):
                tops.append(Frame(found["function"], found["file"], int(found["line"] or 0), found["module"]))
                break
    return (tops[0], tops[1]) if len(tops) == 2 else f"it states {len(tops)} accesses, not two"


def raced_text(path: str) -> list[str]:
    """The lines of one of zenoh-pico's test files as a program here is compiled of them (`prepared`)."""
    text = (PICO / path).read_text(encoding="utf-8")
    program = PROGRAMS.get(path)
    return (text if program is None else corrected(text, corrections_of(program), program.name)).splitlines()


def named_there(race: OwnRace, frame: Frame, lines: list[str]) -> set[str]:
    """The variables of `race` that the line a frame of its file stands on names; none for a frame of another file."""
    if pathlib.PurePosixPath(frame.file).name != pathlib.PurePosixPath(race.path).name or not 0 < frame.line <= len(lines):
        return set()
    return set(race.variables) & set(re.findall(r"\w+", lines[frame.line - 1]))


def race_refusal(report: str, races: tuple[OwnRace, ...]) -> str:
    """Why a report is not one of the program's own `races` (empty: it is). Both accesses must be the program's, by
    function and by the variable on the line, so one whose innermost frame lies in a library is never passed over, and
    neither is a report that does not state both."""
    tops = race_tops(report)
    if isinstance(tops, str):
        return tops
    said = f"{tops[0]} against {tops[1]}"
    if any(".so" in top.module for top in tops):
        return f"an access of a library's: {said}"
    for race in races:
        lines = raced_text(race.path)
        for waiter, other in (tops, tops[::-1]):
            if (waiter.function == race.waiter and other.function in race.others
                    and named_there(race, waiter, lines) & named_there(race, other, lines)):
                return ""
    return f"no race named of the program's own: {said}"


def race_findings(work: pathlib.Path, races: tuple[OwnRace, ...]) -> tuple[list[str], str, int]:
    """What the reports the programs of a play left in `work` say against it: a finding for each that is not one of
    `races`, those reports whole, and how many were passed over."""
    findings, whole, passed = [], [], 0
    for path in race_logs(work):
        for report in race_reports(normalized(path.read_bytes())):
            why = race_refusal(report, races)
            if why:
                findings.append(f"ThreadSanitizer reported, in {path.name}: {why}")
                whole.append(report)
            else:
                passed += 1
    return findings, "\n\n".join(whole), passed


def race_logs(work: pathlib.Path) -> list[pathlib.Path]:
    return sorted(path for path in work.rglob(f"{RACE_LOG}.*") if path.is_file())


def sanitizer_runtime(sanitizer: str, target: str, env: dict[str, str]) -> pathlib.Path:
    """The runtime of `sanitizer` the toolchain `env` names ships for `target`."""
    sysroot = pathlib.Path(pwp.run(["rustc", "--print", "sysroot"], CRATES, env).strip())
    libs = sysroot / "lib" / "rustlib" / target / "lib"
    found = sorted(libs.glob(f"librustc*_rt.{SANITIZERS[sanitizer].runtime}.a"))
    if len(found) != 1:
        raise Refusal(f"the toolchain at {sysroot} ships {len(found)} runtime(s) of {sanitizer} for {target}, not one")
    return found[0]


def host_triple() -> str:
    for line in pwp.run(["rustc", "-vV"], CRATES).splitlines():
        if line.startswith("host:"):
            return line.split(":", 1)[1].strip()
    raise Refusal("rustc names no host target")


def host_target_dir(instrument: Instrumentation = NONE, env: dict[str, str] | None = None) -> pathlib.Path:
    """Where the host library's cargo build writes: under `instrument` a directory of its own
    (`Instrumentation.directory`), else the workspace's target directory
    (`CARGO_TARGET_DIR`, from `crates/` where it is relative, else `target`), each at the
    product location of that path (`artifact_root`): under `WZ_ARTIFACT_ROOT` nothing is written into
    the checkout, which a consumer may mount read-only, and without it the place is cargo's own."""
    env = dict(os.environ) if env is None else env
    if instrument:
        return artifact(instrument.directory("pico-upstream"), env)
    named = env.get("CARGO_TARGET_DIR")
    if named:
        return artifact_dir(CRATES / named, env)
    return artifact("target", env)


def host_build_command(features: list[str], patches: list[str], target: str, instrument: Instrumentation = NONE,
                       env: dict[str, str] | None = None) -> list[str]:
    """The cargo command that builds the host library of `features` and the configuration's `patches`
    (`pwp.library_args`) for `target` under `instrument` (`Instrumentation.cargo_configs`), always in
    the target directory `host_target_dir` names for `env`."""
    return ["cargo", "build", "-p", pwp.LIB_CRATE, "--lib", *pwp.library_args(features, patches=patches),
            "--profile", pwp.NOSTD_PROFILE, "--config", pwp.NOSTD_CONFIG,
            "--target", target, "--message-format=json-render-diagnostics",
            *(word for config in instrument.cargo_configs(target) for word in ("--config", config)),
            "--target-dir", str(host_target_dir(instrument, env))]


def host_library(profile: str, scratch: pathlib.Path,
                 instrument: Instrumentation = NONE) -> tuple[Library, list[str]]:
    """The library without `std` of a profile (`resolved_library`), built here for the host's own target
    under `instrument`, and its features, with zenoh-pico's headers carrying the config.h of exactly that
    build. Refused where the library does not hold what a build under it holds (`Instrumentation.lacks`)."""
    if not sys.platform.startswith("linux"):
        raise Refusal("--host-library builds the POSIX library without std on Linux, and the DLL under a "
                      "sanitizer on Windows (windows_host_library)")
    stated = pwp.stated_in_environment(dict(os.environ))
    if stated:
        raise Refusal(f"the environment states {', '.join(stated)}; the library is its profile's alone, so "
                      "unset them")
    target = host_triple()
    plan, features, header = host_header(profile, target)
    said = f"{pwp.LIBRARY} {plan['profile']}"
    say_profile_file(plan)
    env = {**os.environ, **plan["env"], **library_toolchain(instrument)}
    report = pwp.run(host_build_command(features, plan["patches"], target, instrument, env), CRATES, env)
    built = pwp.pick(pwp.artifact_files(report, pwp.LIBRARY), ".so")
    if built is None:
        raise Refusal(f"cargo reported no single shared library of {pwp.LIBRARY}")
    lacking = instrument.lacks(built.read_bytes())
    if lacking:
        raise Refusal(f"{built} holds no {', no '.join(lacking)}, so it was not built under {instrument.title} "
                      "(a RUSTFLAGS in the environment replaces the flags the build gives)")
    runtime = sanitizer_runtime(instrument.sanitizer, target, env) if instrument.sanitizer else None
    built_under = f" under {instrument.title}" if instrument else ""
    libdir = scratch / "lib-W"
    libdir.mkdir(parents=True)
    shutil.copy2(built, libdir / built.name)
    arm = scratch / "include-W"
    multi = header_multi_thread(header, f"the config.h of {said}")
    pwp.stage_pico_headers(pwp.PICO_TREE, arm, multi)
    (arm / "zenoh-pico" / "config.h").write_text(header, encoding="utf-8", newline="\n")
    link = ["-L", str(libdir), f"-l{pwp.LIBRARY}"]
    return (Library(LIBRARY, f"{said} without std ({target}){built_under}", [arm], link, [], header_tls(header),
                    multi=multi,
                    on=frozenset(wz_config.pico_flag_states(header)[0]), instrumentation=instrument,
                    sanitizer_runtime=runtime, run_from=[libdir]), features)


def resolved_library(decl: dict, profile: str) -> dict:
    """The resolved build of the library `--host-library` names with `profile`: a registered profile's by
    its name, and by its path the one of a profile kept outside this tree (`<ID>.conf`), as
    `--profile-file` gives it to every tool that builds a library (`pwp.resolve_build`)."""
    return pwp.resolve_build(decl, profile_input.option_of(profile), profile)


def say_profile_file(plan: dict) -> None:
    """The file a library's profile was read from and the digest of its bytes, where it is one kept
    outside this tree: no commit says its content, so the run's output does."""
    kept = plan["profile_file"]
    if kept is not None:
        say(f"pico-upstream: the library is built from the profile file {kept['name']}, sha256 {kept['sha256']}")


def host_header(profile: str, target: str) -> tuple[dict, list[str], str]:
    """The resolved plan of `profile` (`resolved_library`), the features of its library and the config.h its
    build without std for the host's `target` carries, rendered from the declaration with nothing
    built; refused for a target that is no declared platform."""
    decl = wz_config.load_decl()
    plan = resolved_library(decl, profile)
    features = pwp.library_features(plan["features"], wz_config.manifest_features(wz_config.MANIFESTS["pico"]))
    try:
        platform = wz_config.platform_of_triple(decl, target)
    except ValueError as err:
        raise Refusal(f"the host's target is no declared platform to render its header for: {err}") from err
    return plan, features, pwp.arm_header(decl, features, plan["env"], platform)


def windows_host_library(profile: str, scratch: pathlib.Path, instrument: Instrumentation,
                         host: Windows) -> tuple[Library, list[str]]:
    """The DLL of a profile (`resolved_library`) built on a Windows host under `instrument` as the package
    build makes it (`pwp.release_link_commands`, with `Instrumentation.cargo_configs`) for the host's width, in
    a target directory of its own, and its features, with zenoh-pico's headers carrying the config.h
    the package of that build carries (`pwp.package_header`). The DLL is held to import the
    sanitizer's runtime (`windows_instrumented`); the programs built against it run with it and
    the toolset's runtime DLL of the sanitizer beside them."""
    refusal = windows_instrumentation_refusal(instrument)
    if refusal:
        raise Refusal(refusal)
    if host.vs is None:
        raise Refusal(host.no_vs)
    stated = pwp.stated_in_environment(dict(os.environ))
    if stated:
        raise Refusal(f"the environment states {', '.join(stated)}; the library is its profile's alone, so "
                      "unset them")
    decl = wz_config.load_decl()
    plan = resolved_library(decl, profile)
    said = f"{pwp.LIBRARY} {plan['profile']}"
    say_profile_file(plan)
    features = pwp.library_features(plan["features"], wz_config.manifest_features(wz_config.MANIFESTS["pico"]))
    target = pwp.ARCHES[host.width][0]
    runtime_name = pwp.ASAN_RUNTIME[host.width]
    linker = pwp.toolset_file(host.vs, host.vcvars, scratch, "link.exe")
    runtime_dir = pwp.sanitizer_runtime(host.vs, host.vcvars, scratch, host.width)
    if linker is None or runtime_dir is None:
        raise Refusal(f"the MSVC toolset vcvarsall.bat {host.vcvars} sets up from {host.vs} has no "
                      f"{'link.exe' if linker is None else runtime_name} on its path: its C++ AddressSanitizer "
                      "component is not installed")
    nightly = library_toolchain(instrument)
    env = {**os.environ, **pwp.toolset_env(pwp.vs_instances()), **nightly}
    refusal = build_std_refusal(nightly["RUSTUP_TOOLCHAIN"], toolchain_sysroot(env))
    if refusal:
        raise Refusal(refusal)
    # The name is short: a crate's CMake check writes its state far below it (`pwp.deepest_build_path`),
    # and Windows opens no path past `pwp.PATH_LIMIT`.
    target_dir = artifact(instrument.directory("pico"))
    configs = instrument.cargo_configs(target, linker)
    links = {where: (cmd, build_env) for where, cmd, build_env in pwp.release_link_commands(
        features, plan["env"], target, target_dir, configs, patches=plan["patches"])}
    if "release" not in links:
        raise Refusal(f"the package build links its library as {', '.join(links)}, and no build is named release")
    cmd, build_env = links["release"]
    linked = pwp.reported_link(pwp.run(cmd, CRATES, {**env, **build_env}), pwp.LIBRARY, "release build")
    listing = scratch / "library-imports.txt"
    if (not host.run_in_vs(scratch, "library-imports", [f'dumpbin /nologo /imports "{linked.dll}" > "{listing}"'])
            or not windows_instrumented(listing.read_text(encoding="utf-8", errors="replace"), host.width)):
        raise Refusal(f"{linked.dll} imports no function of {runtime_name}, so it was not built under "
                      f"{instrument.title} (a RUSTFLAGS in the environment replaces the flags the build gives)")
    windows_global_control(host, scratch, {**env, **build_env}, instrument, configs, target, target_dir,
                           runtime_dir / runtime_name)
    libdir = scratch / "lib-W"
    libdir.mkdir(parents=True)
    dll = libdir / linked.dll.name
    implib = libdir / f"{pwp.LIBRARY}.lib"
    shutil.copy2(linked.dll, dll)
    shutil.copy2(linked.implib, implib)
    # The DLL's symbols beside it, by which the sanitizer's reports name its lines.
    if linked.pdb.is_file():
        shutil.copy2(linked.pdb, libdir / linked.pdb.name)
    arm = scratch / "include-W"
    header = pwp.package_header(decl, features, plan["env"], host.width)
    multi = header_multi_thread(header, f"the config.h of {said}")
    pwp.stage_pico_headers(pwp.PICO_TREE, arm, multi)
    (arm / "zenoh-pico" / "config.h").write_text(header, encoding="utf-8", newline="\n")
    runtime = runtime_dir / runtime_name
    return (Library(LIBRARY, f"{said} without std ({target}) under {instrument.title}", [arm],
                    [str(implib)], [dll, runtime], header_tls(header),
                    multi=multi,
                    on=frozenset(wz_config.pico_flag_states(header)[0]), instrumentation=instrument,
                    sanitizer_runtime=runtime), features)


# The control of a DLL under AddressSanitizer on Windows (`windows_global_control`): a DLL of one
# global built as the library is, with the library's C runtime, and the program that reads the
# global's last byte and the byte past it.
PROBE_DIR = CRATES / "wz-msvc-asan-probe"
PROBE_CRATE = "wz-msvc-asan-probe"
PROBE_LIBRARY = "wz_msvc_asan_probe"
PROBE_PROGRAM = PROBE_DIR / "c" / "probe.c"
# What the program prints of the global's last byte (the probe fills it with 0x5A), and the
# sanitizer's report of the read past it.
PROBE_INSIDE = "read 90"
GLOBAL_OVERFLOW = "AddressSanitizer: global-buffer-overflow"
CONTROL_BOUND_S = 60.0


def global_control_findings(inside: tuple[int, str], past: tuple[int, str]) -> list[str]:
    """What the control's two runs, each its exit code and output, show wrong: the read inside the
    global must end 0, print its byte and no report; the read past its end must end in the
    sanitizer's report of a global-buffer-overflow, which a DLL whose globals its constructor never
    registered does not give."""
    findings = []
    code, text = inside
    if code != 0 or PROBE_INSIDE not in text or SANITIZER_REPORT.search(text):
        findings.append(f"the read inside the global ended {code} and printed {tail(text, 5)!r}, not "
                        f"{PROBE_INSIDE!r} and no report")
    code, text = past
    if code == 0 or GLOBAL_OVERFLOW not in text:
        findings.append(f"the read past the global ended {code} without the report of a global-buffer-overflow "
                        f"({tail(text, 5)!r}): the sanitizer does not hold the DLL's globals, so its entry did not "
                        "run the sanitizer's constructor")
    return findings


def windows_global_control(host: Windows, scratch: pathlib.Path, env: dict[str, str], instrument: Instrumentation,
                           configs: tuple[str, ...], target: str, target_dir: pathlib.Path, runtime: pathlib.Path) -> None:
    """The control a Windows run under AddressSanitizer passes before it judges the library: the
    probe DLL built as the library is (the package's profile and configuration, then `configs`, in
    `target_dir`, under `env`), its program compiled with `cl /fsanitize=address` against it and
    run beside the DLL and the runtime DLL `runtime`, reading inside the global and past it; any
    finding of `global_control_findings` refuses the run."""
    work = scratch / "control"
    work.mkdir(parents=True)
    build = pwp.capi_library_build
    report = pwp.run(build.cargo_command(PROBE_DIR / "Cargo.toml", PROBE_CRATE, target, [build.NOSTD_CONFIG, *configs],
                                         [], profile=pwp.NOSTD_PROFILE, tool="build", target_dir=target_dir,
                                         message_format="json-render-diagnostics"), PROBE_DIR, env)
    linked = pwp.reported_link(report, PROBE_LIBRARY, "control build")
    exe = work / "probe.exe"
    args = " ".join([pwp.sanitized_cl("address", work / "probe-cl.pdb"), "/MD", "/utf-8", f'"{PROBE_PROGRAM}"',
                     f'"{linked.implib}"', f'/Fe:"{exe}"', pwp.SANITIZED_LINK])
    built, said = host.cl(work, "probe", args)
    if not built or not exe.is_file():
        raise Refusal(f"the control's program did not build:\n{tail(said, COMPILE_TAIL_LINES)}")
    for dll in (linked.dll, runtime):
        shutil.copy2(dll, work / dll.name)

    def read(where: str) -> tuple[int, str]:
        try:
            done = subprocess.run([str(exe), where], cwd=work, stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                                  env={**os.environ, **instrument.told(os.environ)}, timeout=CONTROL_BOUND_S)
        except subprocess.TimeoutExpired as err:
            return -1, normalized(err.stdout or b"") + f"\n(still running after {CONTROL_BOUND_S:.0f} s)"
        return done.returncode, normalized(done.stdout)

    findings = global_control_findings(read("inside"), read("past"))
    if findings:
        raise Refusal("the control of the build under AddressSanitizer fails: " + "; ".join(findings))
    say(f"pico-upstream on {host.name} {host.width}: the control holds: a read past the probe DLL's global is "
        "reported, a read inside it is not")


def toolchain_sysroot(env: dict[str, str]) -> pathlib.Path | None:
    """The sysroot of the toolchain the environment `env` names, or None where none answers."""
    said = subprocess.run(["rustc", "--print", "sysroot"], cwd=CRATES, env=env, stdout=subprocess.PIPE,
                          stderr=subprocess.DEVNULL, encoding="utf-8", errors="replace")
    return pathlib.Path(said.stdout.strip()) if said.returncode == 0 and said.stdout.strip() else None


def build_std_refusal(toolchain: str, sysroot: pathlib.Path | None) -> str | None:
    """Why the toolchain `toolchain`, whose sysroot is `sysroot` (None: it did not answer), cannot
    rebuild its standard library under a sanitizer (None where it can), with what installs it: the
    toolchain itself, or its `rust-src`, the sources the rebuild compiles."""
    if sysroot is None:
        return (f"the toolchain {toolchain} does not answer: install it with `rustup toolchain install "
                f"{toolchain} --profile minimal --component rust-src`")
    if not (sysroot / "lib" / "rustlib" / "src" / "rust" / "library").is_dir():
        return (f"the toolchain {toolchain} has no rust-src, the sources a build under a sanitizer rebuilds its "
                f"standard library from: install it with `rustup component add rust-src --toolchain {toolchain}`")
    return None


def windows_instrumentation_refusal(instrument: Instrumentation) -> str | None:
    """Why a Windows host builds no library under `instrument` (None where it builds one): MSVC's
    compiler, which every program of the run is compiled with, has AddressSanitizer alone
    (`pwp.SANITIZERS`)."""
    if instrument.sanitizer in pwp.SANITIZERS:
        return None
    return (f"MSVC's compiler has {', '.join(pwp.SANITIZER_NAMES[s] for s in pwp.SANITIZERS)} alone, so a Windows "
            f"host builds no library under {instrument.title or 'nothing'}")


def windows_run_refusal(args: argparse.Namespace, instrument: Instrumentation) -> str | None:
    """Why a run on a Windows host is refused (None where it is not): a host library built without a
    sanitizer, which a Windows host runs as its package holds it (`--package`); a sanitizer MSVC's
    compiler has not; and no router handed, since a Windows host provides nothing itself."""
    if args.host_library:
        refusal = windows_instrumentation_refusal(instrument)
        if refusal:
            return (refusal + "; a Windows host runs the package DLL as its package holds it (--package), "
                    "and builds it here under AddressSanitizer alone (--sanitizer address)")
    if not args.zenohd:
        return "a Windows host is handed its router (--zenohd): it provides nothing itself"
    return None


def export_pico(into: pathlib.Path, pico: pathlib.Path = PICO) -> pathlib.Path:
    """The pinned zenoh-pico tree, exported afresh: its configure writes a header into its source
    tree, which must not dirty the submodule. A tree sent with no git holds the pin's files alone,
    which are copied."""
    if not pwp.holds_git(pico):
        if not (pico / "CMakeLists.txt").is_file():
            raise Refusal(f"{pico} is empty; run `git submodule update --init vendor/zenoh-pico`")
        shutil.copytree(pico, into, dirs_exist_ok=True)
        return into
    archive = subprocess.run(["git", "-C", str(pico), "archive", "--format=tar", "HEAD"], capture_output=True)
    if archive.returncode != 0:
        raise Refusal(f"git could not export {pico}: {archive.stderr.decode(errors='replace').strip()}")
    with tarfile.open(fileobj=io.BytesIO(archive.stdout)) as tar:
        tar.extractall(into, filter="data")
    return into


# zenoh-pico's GNUmakefile: what its `make` builds, which upstream's CI builds every test script's
# programs with (`.github/workflows/ci.yml`, `integration.yaml`).
MAKEFILE = PICO / "GNUmakefile"
# The value switches `make` sets past zenoh-pico's CMake defaults: the largest message rejoined from
# fragments and the batch of a unicast and of a multicast session. Each profile the programs run on
# (`PROGRAM_PROFILES`) states each at its `make` number (configs/profiles/host-peer-ext-admin.conf),
# which the selftest holds them to, so the scripts that send past the CMake defaults play on the
# package build. The multicast one is the capacity of a group's batch there: a session opens at
# zenoh-pico's CMake default, which the library's config.h states (`library_group_batch`). The twin
# the package is held to zenoh-pico by (`pwp.LIKE_PROFILE`) runs no program: its batches stay at the
# number its sessions open at, as the zenoh-pico it is compared with is built, which
# pico_windows_package.py's selftest holds it to (docs/design/limit-layers.md).
MAKE_SWITCHES = ("BATCH_MULTICAST_SIZE", "BATCH_UNICAST_SIZE", "FRAG_MAX_SIZE")
MAKE_VALUE_RE = re.compile(r"^(?P<name>[A-Z_]+)\?=(?P<value>\d+)[ \t]*$", re.M)
# The counts zenoh-pico's own tests hold a host session to: its client test's ten thousand gets
# waiting at once, and its multi publisher test's eight hundred samples held at once, each in a block
# of the payload arena, which holds them beside what else a program holds (256 blocks of 64 bytes and
# 32 of 1,040) and twenty of the largest message its make switches build for: ten subscribers, each
# with a channel of eighty samples, every channel filled before the first is read
# (`vendor/zenoh-pico/tests/z_multi_pubsub_test.c` @ `test_multi_pub_multi_sub(10, 10);`,
# `vendor/zenoh-pico/tests/z_multi_pubsub_test.c` @ `#define NUM_MSGS 8`). A build that states none of
# one holds its declared default, which holds the samples and their bytes, and not the gets, whose
# source configs/profiles/host-peer-ext-admin.conf gives.
HOST_PROGRAM_LIMITS = {"MAX_PENDING_QUERIES": 10000, "HELD_SAMPLES": 800, "HELD_PAYLOAD_BYTES": 6106304}
# The profiles whose libraries zenoh-pico's programs run on: the host profiles' two arms, every
# night, and host-peer-all's two, which ci.yml's `pico-dll-windows` builds on every push
# (`push_program_profiles`).
PROGRAM_PROFILES = (*pwp.RELEASE_PROFILES, "host-peer-all", "host-peer-all-st")
CI_WORKFLOW = ROOT / ".github" / "workflows" / "ci.yml"
PUSH_PROGRAMS_JOB = "pico-dll-windows"


def make_values(text: str) -> dict[str, int]:
    """The value of each of `MAKE_SWITCHES` zenoh-pico's GNUmakefile (`text`) builds with."""
    found = {m["name"]: int(m["value"]) for m in MAKE_VALUE_RE.finditer(text)}
    missing = [name for name in MAKE_SWITCHES if name not in found]
    if missing:
        raise Refusal(f"zenoh-pico's GNUmakefile states no value of {', '.join(missing)}")
    return {name: found[name] for name in MAKE_SWITCHES}


# The function of scripts/lib/wz-builds.sh that builds wz's library of one zenoh-pico header arm.
# The integration arm's is the one zenoh-pico's own API tests and its client test link
# (`pico_upstream_api_tests_on_wz`). It hands the arm's environment words to the function that
# runs the arm's cargo build (`HEADER_BUILD`), as its fourth argument.
WZ_BUILDS = ROOT / "scripts" / "lib" / "wz-builds.sh"
ARM_BUILD = "pico_build_arm"
HEADER_BUILD = "pico_build_header_arm"


def host_limits_past_defaults(decl: dict) -> dict[str, int]:
    """The counts of `HOST_PROGRAM_LIMITS` past the declared default of their limit, which a build
    states to hold them."""
    defaults = {lim["id"]: lim["default"] for lim in decl["limits"]}
    return {name: value for name, value in HOST_PROGRAM_LIMITS.items() if value > defaults[name]}


def host_program_env(decl: dict) -> list[str]:
    """The words that build a library to hold `HOST_PROGRAM_LIMITS`, `WZ_LIMIT_<NAME>=<n>` of each past
    its limit's default, as a lane hands them to cargo."""
    return [f"WZ_LIMIT_{name}={value}" for name, value in host_limits_past_defaults(decl).items()]


def shell_function_body(text: str, name: str) -> str | None:
    """The body of the shell function `name` defined in `text`, or None where it defines none."""
    found = re.search(rf"^(?P<indent>[ \t]*){name}\(\) \{{\n(?P<body>.*?)^(?P=indent)\}}$", text, re.M | re.S)
    return None if found is None else found["body"]


def integration_build_findings(text: str) -> list[str]:
    """What keeps the integration arm's library of wz-builds.sh (`text`) from being built at the counts
    zenoh-pico's own tests hold a host session to: the arms' function reads them from this module
    (`--host-program-env`) for that arm and hands them, among the arm's environment words, to the
    function that runs its cargo build, which runs cargo under them. A build that states none keeps the
    defaults, and its client test's ten thousand gets are refused past sixteen."""
    body = shell_function_body(text, ARM_BUILD)
    if body is None:
        return [f"scripts/lib/wz-builds.sh defines no {ARM_BUILD}"]
    out = []
    if re.search(r'\[\[ "\$1" == integration \]\]; then\n\s*'
                 r'host_env="\$\(python3 scripts/lib/pico_upstream_programs\.py --host-program-env\)"',
                 body) is None:
        out.append(f"{ARM_BUILD} reads no host count for the integration arm "
                   "(pico_upstream_programs.py --host-program-env)")
    if re.search(rf'^\s*{HEADER_BUILD} "\$1" "[^"\n]*" "[^"\n]*" "[^"\n]*\$host_env\b[^"\n]*"\s*$',
                 body, re.M) is None:
        out.append(f"{ARM_BUILD} hands {HEADER_BUILD} no host count ($host_env in its environment words)")
    header = shell_function_body(text, HEADER_BUILD)
    if header is None:
        out.append(f"scripts/lib/wz-builds.sh defines no {HEADER_BUILD}")
    elif re.search(r"\benv \$4 cargo build -p wz-capi-pico-lib\b", header) is None:
        out.append(f"{HEADER_BUILD} runs its cargo build under no environment words (env $4)")
    return out


def profile_values_findings(decl: dict, profile: str, text: str, values: dict[str, int]) -> list[str]:
    """What keeps the profile `profile` (its text `text`) from stating each value switch of `values`
    at its number through the Kconfig symbol of the limit the declaration anchors it to."""
    symbols = {lim["id"]: lim.get("kconfig") for lim in decl["limits"]}
    anchored = dict(wz_config.limit_rows(decl))
    out = []
    for name, value in sorted(values.items()):
        symbol = symbols.get(anchored.get(name, ""))
        if not symbol:
            out.append(f"the declaration anchors zenoh-pico's {name} to no limit with a Kconfig symbol")
        elif re.search(rf"^CONFIG_{symbol}={value}[ \t]*$", text, re.M) is None:
            out.append(f"{profile} does not state CONFIG_{symbol}={value}, zenoh-pico's `make` {name}")
    return out


def host_limit_findings(decl: dict, profile: str, text: str) -> list[str]:
    """What keeps the profile `profile` (its text `text`) from holding each count of
    `HOST_PROGRAM_LIMITS`, by the number it states or the limit's declared default where it states
    none."""
    defaults = {lim["id"]: lim["default"] for lim in decl["limits"]}
    out = []
    for name, least in HOST_PROGRAM_LIMITS.items():
        stated = re.search(rf"^CONFIG_WZ_LIMIT_{name}=(\d+)[ \t]*$", text, re.M)
        held = defaults[name] if stated is None else int(stated[1])
        if held < least:
            out.append(f"{profile} holds CONFIG_WZ_LIMIT_{name} at {held}, under the {least} zenoh-pico's "
                       "own tests hold a host session to")
    return out


PROGRAMS_ACTION = "./.github/actions/pico-upstream-programs"
WORKFLOWS = ROOT / ".github" / "workflows"


def action_calls(text: str) -> list[tuple[str, str | None, str | None]]:
    """Each step of a workflow (`text`) that calls `PROGRAMS_ACTION`: its name, its `timeout-minutes`
    and the `minutes` it hands the action (None where it states none)."""
    out = []
    lines = text.splitlines()
    for i, first in enumerate(lines):
        if re.match(r"[ \t]*- ", first) is None:
            continue
        # A list item runs to the first line that is not indented past its dash.
        indent = len(first) - len(first.lstrip())
        body = [first.strip()[2:]]
        for line in lines[i + 1:]:
            if line.strip() and len(line) - len(line.lstrip()) <= indent:
                break
            body.append(line)
        step = "\n".join(body)
        if re.search(rf"(?m)^[ \t]*uses: {re.escape(PROGRAMS_ACTION)}[ \t]*$", step) is None:
            continue
        name = re.search(r"(?m)^[ \t]*name: (.*)$", step)
        timeout = re.search(r"(?m)^[ \t]*timeout-minutes: (\d+)[ \t]*$", step)
        minutes = re.search(r'(?m)^[ \t]*minutes: "?(\d+)"?[ \t]*$', step)
        out.append((name[1] if name else "(a step with no name)", timeout[1] if timeout else None,
                    minutes[1] if minutes else None))
    return out


def action_call_findings(text: str, rel: str) -> list[str]:
    """Each call of `PROGRAMS_ACTION` in a workflow (`text`, at `rel`) whose `minutes` is not its
    step's `timeout-minutes`: the run's deadline is counted from that number, and a composite action
    cannot read the step's own."""
    return [f"{rel}: {name} hands the action minutes {minutes} and its step's timeout-minutes is {timeout}"
            for name, timeout, minutes in action_calls(text) if timeout is None or minutes != timeout]


def push_program_profiles(text: str) -> list[str]:
    """The profiles of the packages ci.yml's `PUSH_PROGRAMS_JOB` builds (`text`, the workflow),
    whose libraries it runs zenoh-pico's programs on; refused when the workflow has no such job."""
    job = re.search(rf"^  {re.escape(PUSH_PROGRAMS_JOB)}:\n(?P<body>(?:(?:    .*)?\n)*)", text, re.M)
    if job is None:
        raise Refusal(f"the workflow has no job {PUSH_PROGRAMS_JOB}")
    return re.findall(r"^ +profile: ([\w.-]+)[ \t]*$", job["body"], re.M)


def cmake_value(decl: dict, switch: str) -> int:
    """zenoh-pico's CMake default of the value switch `switch`: the default of the limit the
    declaration anchors it to (`wz_config.limit_rows`), which is zenoh-pico's own number."""
    anchored = dict(wz_config.limit_rows(decl))
    defaults = {lim["id"]: lim["default"] for lim in decl.get("limits", [])}
    if anchored.get(switch) not in defaults:
        raise Refusal(f"the declaration anchors zenoh-pico's {switch} to no limit with a default")
    return defaults[anchored[switch]]


def library_group_batch(decl: dict, values: dict[str, int]) -> int:
    """The batch a library's group states, from its value switches (`library_values`, which name
    only a number past zenoh-pico's CMake default): what a router's group takes to admit it."""
    return values.get("BATCH_MULTICAST_SIZE", cmake_value(decl, "BATCH_MULTICAST_SIZE"))


def library_values(library: Library) -> dict[str, int]:
    """zenoh-pico's value switches the library's own `zenoh-pico/config.h` states otherwise than
    zenoh-pico's CMake defaults, each at its number (`wz_config.pico_reference_values` over the
    limits the header's numbers map to): the numbers its control is built at, so a case plays on
    the two builds at one set of them."""
    header = library.includes[0] / "zenoh-pico" / "config.h"
    if not header.is_file():
        raise Refusal(f"{library.label}'s headers hold no zenoh-pico/config.h")
    decl = wz_config.load_decl()
    macros = wz_config.pico_value_macros(wz_config.PICO_CONFIG_IN.read_text(encoding="utf-8"))
    limits, problems = wz_config.pico_limit_values(decl, header.read_text(encoding="utf-8"), macros)
    if problems:
        raise Refusal(f"{library.label}'s config.h does not state its numbers: {'; '.join(problems)}")
    return wz_config.pico_reference_values(decl, limits)


def batch_words(words: list[str]) -> str:
    """A command line of a batch file: each word with a space or a backslash quoted."""
    return " ".join(f'"{w}"' if " " in w or "\\" in w else w for w in words)


# What a run of a host library provides itself: the pinned kconfiglib a profile is resolved with,
# the stock router at its pin, and, where zenoh-pico built as the same build has the tls/ link, the
# Mbed TLS 3 its CMake builds over. Each has one script that owns its pin and its checksum and leaves
# what it finds right as it is, so the run asks each where it needs it, whoever started the run: a
# slot that holds none of them gives the verdict a provisioned one gives. A run handed a router
# (`--zenohd`) uses that one.
KCONFIGLIB_SCRIPT = "scripts/provision-kconfiglib.sh"
ZENOHD_SCRIPT = "scripts/build-zenohd.sh"
MBEDTLS_SCRIPT = "scripts/install-mbedtls.sh"
# The router's pin as its script declares it (`ZENOHD_VERSION="${ZENOHD_VERSION:-<release>}"`).
ZENOHD_PIN_RE = re.compile(r'^ZENOHD_VERSION="\$\{ZENOHD_VERSION:-([^}"]+)\}"', re.M)
# Where the router's and the Mbed TLS's scripts put them, under the artifact root.
ZENOHD_PRODUCT = "target/zenohd/zenohd"
MBEDTLS_PRODUCT = "target/mbedtls"


def zenohd_pin(text: str) -> str | None:
    """The router release the script `text` of `ZENOHD_SCRIPT` pins, or None where it pins none."""
    found = ZENOHD_PIN_RE.search(text)
    return None if found is None else found[1]


def run_provider(script: str, env: dict[str, str]) -> int:
    """Run the provisioning script `script` (its path from the checkout's root) with bash from the
    root, `env` over the process's environment, its output on the run's standard error, as every
    diagnostic is (standard output carries what a caller reads, `--list`'s ids): its exit status."""
    sys.stdout.flush()
    return subprocess.run(["bash", str(ROOT / script)], cwd=ROOT, env={**os.environ, **env},
                          stdout=sys.stderr.fileno()).returncode


def provide(script: str, run: Callable[[str, dict[str, str]], int], env: dict[str, str] | None = None) -> None:
    """Have `script` provide what it owns; refused, naming it, when it fails."""
    rc = run(script, env or {})
    if rc != 0:
        raise Refusal(f"{script} did not provide what the run needs (exit {rc}); its own lines above say why")


@dataclass
class Provisions:
    """What a run builds over and how it provides what it was not handed. `run` calls a
    provisioning script; None for a Windows package's run, which provides nothing itself: its
    action (`.github/actions/pico-upstream-programs`) builds the router with the toolchain the
    router's release names, and zenoh-pico's port there has no tls/ link to build Mbed TLS for."""
    zenohd: pathlib.Path | None
    mbedtls: pathlib.Path | None
    run: Callable[[str, dict[str, str]], int] | None

    def configuration(self) -> None:
        """The pinned kconfiglib, which resolving the library's profile reads."""
        if self.run is not None:
            provide(KCONFIGLIB_SCRIPT, self.run)

    def router(self) -> pathlib.Path:
        """The router handed, else the one its script builds at the pin."""
        if self.zenohd is not None:
            return self.zenohd
        if self.run is None:
            raise Refusal("no router was handed (--zenohd), and a package's run provides none")
        provide(ZENOHD_SCRIPT, self.run)
        return artifact(ZENOHD_PRODUCT)

    def tls(self) -> pathlib.Path:
        """The prefix of the Mbed TLS 3 zenoh-pico's tls/ link builds over: the one handed, else the
        artifact root's, which its script provides first where the run provides."""
        if self.run is None:
            return mbedtls_prefix(self.mbedtls)
        prefix = self.mbedtls if self.mbedtls is not None else artifact(MBEDTLS_PRODUCT)
        provide(MBEDTLS_SCRIPT, self.run, {"WZ_MBEDTLS_PREFIX": str(prefix)})
        return mbedtls_prefix(prefix)


def mbedtls_prefix(prefix: pathlib.Path | None) -> pathlib.Path:
    """The prefix of the Mbed TLS 3 zenoh-pico's CMake finds through pkg-config when its build has the
    tls/ link (it refuses Mbed TLS 4, `vendor/zenoh-pico/CMakeLists.txt` @ `Never accept 4.x or newer`),
    as `scripts/install-mbedtls.sh` installs it; refused when there is none."""
    if prefix is None or not (prefix / "lib" / "pkgconfig" / "mbedtls.pc").is_file():
        raise Refusal("zenoh-pico built as the same build has the tls/ link (Z_FEATURE_LINK_TLS 1), which its CMake "
                      f"builds over an Mbed TLS 3 it finds through pkg-config, and {prefix or 'no prefix'} has none: "
                      "run scripts/install-mbedtls.sh and pass its prefix with --mbedtls")
    return prefix


def reference_switches(features: list[str], target: str) -> dict[str, int]:
    """zenoh-pico's switches as the build of the library of `features` for `target` answers them
    (`wz_config.pico_reference`), which its control is configured with."""
    table = wz_config.manifest_features(wz_config.MANIFESTS["pico"])
    try:
        enabled = wz_config.enabled_features(table, features)
    except KeyError as err:
        raise Refusal(f"the library names a feature this tree's wz-capi-pico does not have: {err}") from None
    return wz_config.pico_reference(wz_config.load_decl(), enabled, target)


def reference_configure(scratch: pathlib.Path, switches: dict[str, int], values: dict[str, int]) -> list[str]:
    """The CMake command that configures zenoh-pico, exported to `pico-src` of `scratch`, in its `pico-build`."""
    return ["cmake", "-S", str(scratch / "pico-src"), "-B", str(scratch / "pico-build"), "-DCMAKE_BUILD_TYPE=Release",
            "-DBUILD_SHARED_LIBS=ON", "-DBUILD_EXAMPLES=OFF", "-DBUILD_TESTING=OFF", *reference_flags(switches),
            *reference_flags(values)]


def windows_reference_lines(scratch: pathlib.Path, switches: dict[str, int], values: dict[str, int]) -> list[str]:
    """How a Windows host builds zenoh-pico: with NMake in the environment of the package's width, whose compiler
    builds it."""
    return [batch_words(reference_configure(scratch, switches, values)) + ' -G "NMake Makefiles"',
            f'cmake --build "{scratch / "pico-build"}"']


def windows_reference_files(scratch: pathlib.Path) -> tuple[pathlib.Path, pathlib.Path, pathlib.Path]:
    """Where a Windows host keeps the zenoh-pico it built, wherever its build left them: its headers, its
    import library and its DLL."""
    return scratch / "include-P", scratch / "lib-P" / "zenohpico.lib", scratch / "lib-P" / "zenohpico.dll"


def reference_library(host, features: list[str], target: str, scratch: pathlib.Path,
                      values: dict[str, int], tls: Callable[[], pathlib.Path]) -> Library:
    """zenoh-pico built as the same build as the library of `features` and the value switches
    `values` (`library_values`): every switch the declaration answers set from those features for
    the library's `target` (`wz_config.pico_reference`, a switch zenoh-pico's port for that target
    has not left off), and each value switch of `values` at its number, a shared library, no
    examples and no tests; its headers are its source tree's with the config.h its CMake generated
    on top. With the tls/ link it is built over the Mbed TLS 3 under the prefix `tls` answers,
    whose headers its own then include and whose crypto library a program that calls Mbed TLS itself
    is linked with."""
    switches = reference_switches(features, target)
    tls_prefix = tls() if switches.get("Z_FEATURE_LINK_TLS") == 1 else None
    src = export_pico(scratch / "pico-src")
    # Read before its configure, which writes into this tree too.
    pinned = digests_under(src / "include")
    build = scratch / "pico-build"
    configure = reference_configure(scratch, switches, values)
    if host.name == "windows":
        built = host.run_in_vs(scratch, "pico-reference", windows_reference_lines(scratch, switches, values))
    else:
        env = dict(os.environ)
        if tls_prefix is not None:
            found = [env["PKG_CONFIG_PATH"]] if env.get("PKG_CONFIG_PATH") else []
            env["PKG_CONFIG_PATH"] = os.pathsep.join([str(tls_prefix / "lib" / "pkgconfig")] + found)
        built = (subprocess.run(configure, env=env).returncode == 0
                 and subprocess.run(["cmake", "--build", str(build), "--parallel", str(wz_jobs.programs())])
                 .returncode == 0)
    if not built:
        raise Refusal("zenoh-pico did not build as the reference")
    header = (build / "include" / "zenoh-pico" / "config.h").read_text(encoding="utf-8")
    refused = refused_switches(switches, header)
    if refused:
        say(f"pico-upstream on {host.name} {host.width}: zenoh-pico's build does not state as asked: "
            f"{', '.join(refused)}")
    macros = wz_config.pico_value_macros(wz_config.PICO_CONFIG_IN.read_text(encoding="utf-8"))
    unstated = wz_config.pico_unstated_values(values, header, macros)
    if unstated:
        raise Refusal(f"zenoh-pico's build does not state {', '.join(unstated)} at the values asked")
    include = scratch / "include-P"
    shutil.copytree(src / "include", include)
    shutil.copytree(build / "include", include, dirs_exist_ok=True)
    generated = {name: digest for name, digest in digests_under(include).items() if pinned.get(name) != digest}
    label = "zenoh-pico (control)" + "".join(f" {name}={value}" for name, value in sorted(values.items()))
    tls = header_tls(header)
    crypto = (Crypto([tls_prefix / "include"], [str(tls_prefix / "lib" / "libmbedcrypto.a")])
              if tls and tls_prefix is not None else None)
    includes = [include] + ([tls_prefix / "include"] if tls_prefix is not None else [])
    if host.name == "windows":
        def one(pattern: str) -> pathlib.Path:
            hits = [x for x in build.rglob(pattern) if "CMakeFiles" not in x.relative_to(build).parts]
            if len(hits) != 1:
                raise Refusal(f"the reference build left {len(hits)} {pattern} under {build}, not one")
            return hits[0]
        _, link, dll = windows_reference_files(scratch)
        link.parent.mkdir()
        for kept in (link, dll):
            shutil.copy2(one(kept.name), kept)
        return control_library(label, includes, [str(link)], [dll], header, crypto, generated=generated)
    built_lib = build / "lib"
    if not (built_lib / "libzenohpico.so").exists():
        raise Refusal(f"the reference build left no libzenohpico.so in {built_lib}")
    # Beside its headers, as the library's own is (`lib-W`), so the programs and the two libraries
    # are one tree apart from the build's, which a run moves whole (`--build-into`).
    libdir = scratch / "lib-P"
    libdir.mkdir(parents=True)
    for so in sorted(built_lib.glob("libzenohpico.so*")):
        shutil.copy2(so, libdir / so.name, follow_symlinks=False)
    return control_library(label, includes, ["-L", str(libdir), "-lzenohpico"], [], header, crypto, [libdir],
                           generated)


def control_library(label: str, includes: list[pathlib.Path], link: list[str], runtime: list[pathlib.Path],
                    header: str, crypto: Crypto | None, run_from: list[pathlib.Path] | None = None,
                    generated: dict[str, str] | None = None) -> Library:
    """The control as the programs are built against it: its tls/ link and its threading arm as the
    config.h its build generated (`header`) states them; on Linux its shared library is loaded from
    `run_from`; `generated` the headers its build made."""
    return Library(REFERENCE, label, includes, link, runtime, header_tls(header), crypto=crypto,
                   multi=header_multi_thread(header, "zenoh-pico's config.h"), run_from=list(run_from or []),
                   generated=dict(generated or {}))


def provide_crypto(lib: Library, build: Callable[[], Crypto], where: str) -> None:
    """The Mbed TLS crypto library `build` makes, beside `lib`. It serves the one program that calls
    Mbed TLS itself, so a build that does not happen is that program's and not the run's: `lib.crypto`
    stays None with the refusal kept as why (`Library.crypto_missing`), each scenario that starts the
    program is NOT-MEASURED with it, and every other scenario is played and judged."""
    try:
        lib.crypto = build()
    except Refusal as err:
        lib.crypto, lib.crypto_missing = None, str(err)
        say(f"pico-upstream on {where}: no Mbed TLS crypto library beside {lib.label} ({err}); the scenarios "
            "of a program that calls Mbed TLS itself are not measured, and the rest play")


def crypto_configure(scratch: pathlib.Path) -> list[str]:
    """The CMake command that configures the vendored Mbed TLS in `mbedtls-build` of `scratch`, to be installed
    under its `mbedtls`."""
    return ["cmake", "-S", str(VENDORED_MBEDTLS), "-B", str(scratch / "mbedtls-build"), "-DCMAKE_BUILD_TYPE=Release",
            f"-DCMAKE_INSTALL_PREFIX={scratch / 'mbedtls'}", f"-DTF_PSA_CRYPTO_DIR={VENDORED_CRYPTO}",
            "-DENABLE_PROGRAMS=OFF", "-DENABLE_TESTING=OFF", "-DGEN_FILES=OFF", "-DMBEDTLS_FATAL_WARNINGS=OFF",
            "-DTF_PSA_CRYPTO_FATAL_WARNINGS=OFF", "-DUSE_SHARED_MBEDTLS_LIBRARY=OFF",
            "-DUSE_STATIC_MBEDTLS_LIBRARY=ON"]


def windows_crypto_lines(scratch: pathlib.Path) -> list[str]:
    build = scratch / "mbedtls-build"
    return [batch_words(crypto_configure(scratch)) + ' -G "NMake Makefiles"', f'cmake --build "{build}"',
            f'cmake --install "{build}"']


def crypto_files(host_name: str, scratch: pathlib.Path) -> Crypto:
    """Where a host keeps the vendored Mbed TLS it built, wherever its install left the library."""
    name = "tfpsacrypto.lib" if host_name == "windows" else "libtfpsacrypto.a"
    return Crypto([scratch / "mbedtls" / "include"], [str(scratch / "mbedtls-lib" / name)])


def vendored_crypto(host, scratch: pathlib.Path) -> Crypto:
    """The crypto library of the Mbed TLS the library vendors (`vendor/mbedtls` over
    `vendor/tf-psa-crypto`, as `crates/wz-tls-mbedtls/build.rs` builds it, at their default
    configuration), built and installed under `scratch` for a program that calls Mbed TLS itself and is
    built against the library under test: the library links its Mbed TLS inside and exports none of it."""
    for tree in (VENDORED_MBEDTLS, VENDORED_CRYPTO):
        if not (tree / "CMakeLists.txt").is_file():
            raise Refusal(f"{tree} is empty; run `git submodule update --init vendor/mbedtls vendor/tf-psa-crypto`")
    build, prefix = scratch / "mbedtls-build", scratch / "mbedtls"
    if host.name == "windows":
        built = host.run_in_vs(scratch, "mbedtls", windows_crypto_lines(scratch))
    else:
        built = (subprocess.run(crypto_configure(scratch)).returncode == 0
                 and subprocess.run(["cmake", "--build", str(build), "--parallel", str(wz_jobs.programs())])
                 .returncode == 0
                 and subprocess.run(["cmake", "--install", str(build)]).returncode == 0)
    if not built:
        raise Refusal("the vendored Mbed TLS did not build")
    crypto = crypto_files(host.name, scratch)
    kept = pathlib.Path(crypto.link[0])
    hits = sorted(prefix.rglob(kept.name))
    if len(hits) != 1:
        raise Refusal(f"the vendored Mbed TLS installed {len(hits)} {kept.name} under {prefix}, not one")
    kept.parent.mkdir()
    shutil.copy2(hits[0], kept)
    vendored = {file_digest(path) for tree in (VENDORED_MBEDTLS, VENDORED_CRYPTO) for path in tree.rglob("*.h")}
    crypto.generated = {name: digest for name, digest in digests_under(crypto.includes[0]).items()
                        if digest not in vendored}
    return crypto


# ---------------------------------------------------------------------------
# The router and the processes
# ---------------------------------------------------------------------------


# ---------------------------------------------------------------------------
# The addresses of a play
# ---------------------------------------------------------------------------

# What a program of a play on the host's own network reads the play's addresses from
# (`crates/wz-capi-pico/tests/c/upstream/play_addresses.c`).
PLAY_ADDRESSES_ENV = "WZ_PICO_PLAY_ADDRESSES"
# Where the ports a play holds are taken from, a block at a time: below the ports Windows gives a socket
# that names none, and tried outside the range this Linux host gives one, so no connection of another
# process stands on one by the system's choice.
PORTS_FROM, PORTS_END, PORT_BLOCK = 20000, 32000, 32
EPHEMERAL_PORTS = pathlib.Path("/proc/sys/net/ipv4/ip_local_port_range")
# A host's any address, and the loopback one a client of the same host dials a listener on it by.
DIALLED_HOSTS = {"0.0.0.0": "127.0.0.1", "[::]": "[::1]"}


class NoAddresses(RuntimeError):
    """This host had no free addresses for a play, so the play says nothing of the library."""


@dataclass(frozen=True)
class AddressRange:
    """What the plays of a run take their addresses from: the ports from the first to the last of `ports`,
    where its caller gave them (`--ports`; None: this host's `port_blocks`), and the multicast groups of
    `groups` (`--groups`). Every block of every range starts at a multiple of `PORT_BLOCK`, so two ranges
    that overlap name the same blocks, and the port that holds a block holds it against both."""

    ports: tuple[int, int] | None = None
    groups: ipaddress.IPv4Network = ipaddress.IPv4Network("239.192.0.0/14")

    def blocks(self) -> list[int]:
        if self.ports is None:
            return port_blocks(ephemeral_ports())
        first, last = self.ports
        return list(range(math.ceil(first / PORT_BLOCK) * PORT_BLOCK, last + 2 - PORT_BLOCK, PORT_BLOCK))

    def drawn_group(self, port: int) -> str:
        """A group of the range on `port`, which is the play's alone and so keeps the group the play's."""
        return f"{self.groups[random.SystemRandom().randrange(self.groups.num_addresses)]}:{port}"


# The range of a run whose caller names none: the organisation-local groups, and any port.
ANY_ADDRESSES = AddressRange()


def addresses_asked(ports: str | None, groups: str | None) -> AddressRange:
    """The range `--ports` and `--groups` name (`ANY_ADDRESSES`' where one is not given); refused where it
    could hold no play."""
    asked = ANY_ADDRESSES
    if ports is not None:
        found = re.fullmatch(r"(\d+)-(\d+)", ports)
        first, last = (int(found.group(1)), int(found.group(2))) if found else (0, 0)
        if not 1024 <= first <= last <= 65535:
            raise Refusal(f"--ports names a first and a last port from 1024 to 65535, as 21000-21999, not '{ports}'")
        asked = replace(asked, ports=(first, last))
        if not asked.blocks():
            raise Refusal(f"--ports {ports} holds no block of {PORT_BLOCK} ports that starts at a multiple of "
                          f"{PORT_BLOCK}, and each play takes one")
    if groups is not None:
        try:
            network = ipaddress.IPv4Network(groups)
        except ValueError:
            network = None
        if network is None or not network.is_multicast:
            raise Refusal(f"--groups names a range of IPv4 multicast addresses, as 239.200.0.0/16, not '{groups}'")
        asked = replace(asked, groups=network)
    return asked


def port_blocks(ephemeral: tuple[int, int]) -> list[int]:
    """The first port of each block a play may hold: those clear of the host's `ephemeral` range, or every
    one where that range covers them all."""
    blocks = list(range(PORTS_FROM, PORTS_END, PORT_BLOCK))
    return [b for b in blocks if b + PORT_BLOCK <= ephemeral[0] or b > ephemeral[1]] or blocks


def ephemeral_ports() -> tuple[int, int]:
    try:
        low, high = EPHEMERAL_PORTS.read_text(encoding="ascii").split()
        return int(low), int(high)
    except (OSError, ValueError):
        return 49152, 65535


def bound_alone(kind: int, port: int) -> socket.socket:
    """A socket bound to `port` on every address that nobody else can bind while it is open; OSError where
    somebody has it."""
    held = socket.socket(socket.AF_INET, kind)
    try:
        if os.name == "nt":
            held.setsockopt(socket.SOL_SOCKET, socket.SO_EXCLUSIVEADDRUSE, 1)
        held.bind(("", port))
    except OSError:
        held.close()
        raise
    return held


def held_ports(given: AddressRange = ANY_ADDRESSES) -> tuple[socket.socket, int]:
    """A block of ports of `given` held for a play, as the socket that holds it and the block's first port:
    the first stays bound while the play lasts, so no other run of this host takes the block, and each of the
    rest was free, over TCP and UDP, when the block was taken. The programs bind the rest themselves."""
    blocks = given.blocks()
    low, high = min(blocks), max(blocks) + PORT_BLOCK - 1
    random.SystemRandom().shuffle(blocks)
    for first in blocks:
        try:
            holder = bound_alone(socket.SOCK_STREAM, first)
        except OSError:
            continue
        try:
            for port in range(first + 1, first + PORT_BLOCK):
                for kind in (socket.SOCK_STREAM, socket.SOCK_DGRAM):
                    bound_alone(kind, port).close()
        except OSError:
            holder.close()
            continue
        return holder, first
    raise NoAddresses(f"this host has none of the blocks of {PORT_BLOCK} ports from {low} to {high} free: each is held "
                      "by another play or has a port in use")


class PlayAddresses:
    """The ports and the multicast groups of one play, held from before its first process to after its
    last. `listen` is the port a scenario that hands its programs one (`LISTEN`) hands them.

    `mapped` is a play on the host's own network, beside whatever else the host runs, another run of these
    programs among them: each address the programs fix in their text stands for one of the play's own
    (`own`), a program replacing it where it hands it to its session. Those are the groups
    (`FIXED_GROUPS`), each one of the block's ports on an address of the organisation-local scope drawn at
    random; the loopback ports the programs listen on (`listens`), each another of the block; the ports of
    the router and the proxy, which the system gives them or, of a run whose caller gave its ports
    (`AddressRange`), the block (`open_port`), and which are known once they listen; and the interface `lo`, where `adapter` names the one of this host in its place. A
    play in a network of its own is not mapped: every address stands as the text has it."""

    def __init__(self, mapped: bool, listens: tuple[int, ...] = (), adapter: str | None = None,
                 given: AddressRange = ANY_ADDRESSES, told: dict[str, str] | None = None):
        self.mapped = mapped
        self.given = given
        # What a program of the play is told in its environment besides its addresses (`Runner.told`).
        self.told = dict(told or {})
        self.holder, first = held_ports(given)
        self.ports = iter(range(first + 1, first + PORT_BLOCK))
        self.listen = next(self.ports)
        self.own: dict[str, str] = {}
        if mapped:
            for group in FIXED_GROUPS:
                self.own[group] = given.drawn_group(next(self.ports))
            for port in listens:
                self.own[f"127.0.0.1:{port}"] = f"127.0.0.1:{next(self.ports)}"
            if adapter is not None:
                self.own[IFACE_LO] = f"#iface={adapter}"

    def __enter__(self) -> PlayAddresses:
        return self

    def __exit__(self, *_exc) -> None:
        self.holder.close()

    @property
    def scout_group(self) -> str:
        return self.own.get(SCOUT_GROUP, SCOUT_GROUP)

    def names(self, text: str, own: str) -> None:
        """Have `own` stand for `text` in the programs started from now on."""
        if self.mapped and text != own:
            self.own[text] = own

    def open_port(self) -> int:
        """The port a router's listener or the proxy is started on: 0, for one the system gives, which nothing
        else can hold; or, of a run whose caller gave its ports, the next of the play's block."""
        return 0 if self.given.ports is None else next(self.ports)

    def router_listener(self, locator: str) -> str:
        """What the router is asked to listen on for `locator` of a script or a scenario: a group's own, and
        else `open_port`."""
        link, host, port, rest = locator_parts(locator)
        if not self.mapped:
            return locator
        if f"{host}:{port}" in self.own:
            return f"{link}/{self.own[f'{host}:{port}']}{rest}"
        return f"{link}/{host}:{self.open_port()}{rest}"

    def router_listens(self, locator: str, bound: str) -> None:
        """The router asked for `locator` listens on `bound`: a program that dials the first dials the
        second."""
        link, host, port, _ = locator_parts(locator)
        _, at, own, _ = locator_parts(bound)
        if port != "0" and f"{host}:{port}" not in FIXED_GROUPS:
            self.names(f"{link}/{DIALLED_HOSTS.get(host, host)}:{port}", f"{link}/{DIALLED_HOSTS.get(at, at)}:{own}")

    def text(self) -> str:
        return "|".join(f"{text}>{own}" for text, own in self.own.items())

    def environment(self) -> dict[str, str]:
        """This process's environment with what the play tells its programs (`told`) and its addresses as
        they now are, for a program started now."""
        env = {name: value for name, value in os.environ.items() if name != PLAY_ADDRESSES_ENV} | self.told
        if self.own:
            env[PLAY_ADDRESSES_ENV] = self.text()
        return env


def locator_parts(locator: str) -> tuple[str, str, str, str]:
    found = LOCATOR_RE.fullmatch(locator)
    if found is None:
        raise Refusal(f"{locator} is no locator of a host and a port")
    return found.group(1), found.group(2), found.group(3), found.group(4)


def bound_listeners(asked: tuple[str, ...], log: str) -> tuple[str, ...]:
    """The listeners a router was `asked` for at the ports it logged them added with, each port the system
    gave in the place of its 0."""
    added = ROUTER_LISTENING.findall(log)
    out = []
    for locator in asked:
        link, host, port, rest = locator_parts(locator)
        at = next((a for a in added if a[0] == link), None)
        if at is None:
            raise RouterDown(f"zenohd logged no {link}/ listener added for {locator}", log)
        added.remove(at)
        out.append(f"{link}/{host}:{at[2] if port == '0' else port}{rest}")
    return tuple(out)


def listen_port(listen: tuple[str, ...]) -> int:
    """The port of the first TCP listener of `listen` (0 when it names none)."""
    for locator in listen:
        found = re.fullmatch(r"tcp/.*:(\d+)(?:#.*)?", locator)
        if found:
            return int(found.group(1))
    return 0


def accepts(port: int) -> bool:
    try:
        with socket.create_connection(("127.0.0.1", port), timeout=1.0):
            return True
    except OSError:
        return False


class RouterDown(RuntimeError):
    """The router of a scenario did not come up; `log` is what it printed."""

    def __init__(self, why: str, log: str):
        super().__init__(why)
        self.log = log


def zenohd_words(listen: tuple[str, ...], scouting: bool, config: pathlib.Path | None, batch: int | None,
                 group: str = SCOUT_GROUP) -> list[str]:
    """The arguments a stock zenohd of a case is started with: its configuration file, its
    listeners, its multicast scouting off when `scouting` is not and else on `group` where that is not
    its default one, and its link batch at `batch` where one is given, which its group states the
    lesser of with 8,192 (`RouterPlan.group_batch`)."""
    words = ["-c", str(config)] if config is not None else []
    words += [w for locator in listen for w in ("-l", locator)]
    if not scouting:
        words.append("--no-multicast-scouting")
    elif group != SCOUT_GROUP:
        words += ["--cfg", f'scouting/multicast/address:"{group}"']
    if batch is not None:
        words += ["--cfg", f"transport/link/tx/batch_size:{batch}"]
    return words + ["--rest-http-port", "none"]


class Router:
    """A stock zenohd for one scenario, listening on every address so that the Hello it answers a
    scout with carries a locator a client can dial (on the loopback form alone it answers with
    none), its multicast scouting as its defaults have it, on the group of the play (`addresses`).
    `scouting` says whether its scout listener came up: a host whose group cannot be joined still
    routes, and only the scenarios that scout are then not measured. A script that names its router's
    listeners (`listen`, and its multicast scouting off when the script turns it off) gets exactly
    those. A port a program writes in its text (`port`, or a locator of `listen`) is the router's where
    the play has the network to itself; everywhere else, and for every router nothing names the port of,
    the system gives the port (a listener asked for port 0), and the router is up once zenohd logged
    each listener added, where its ports are read (`self.listen`) and told to the play."""

    def __init__(self, zenohd: pathlib.Path, work: pathlib.Path, scouts: bool, addresses: PlayAddresses,
                 watch: Watch, port: int = 0, listen: tuple[str, ...] = (), scouting: bool = True,
                 log_name: str = "zenohd.log", config: pathlib.Path | None = None, batch: int | None = None):
        named = listen or (f"tcp/0.0.0.0:{port}",)
        asked = tuple(addresses.router_listener(locator) for locator in named)
        self.scout_line = ROUTER_SCOUT_LINE + addresses.scout_group
        self.log = work / log_name
        self.out = open(self.log, "wb")
        words = zenohd_words(asked, scouting, config, batch, addresses.scout_group)
        self.proc = subprocess.Popen([str(zenohd), *words],
                                     stdout=self.out, stderr=subprocess.STDOUT, stdin=subprocess.DEVNULL,
                                     env={**os.environ, "RUST_LOG": ROUTER_LOG})
        self.watch = watch
        self.seen = watch.follow(self.proc)
        self.stopped = False
        watch.routers.append(self)

        def up() -> bool:
            return len(ROUTER_LISTENING.findall(self.text())) >= len(asked)

        clock = watch.clock
        deadline = clock.monotonic() + ROUTER_READY_S
        while clock.monotonic() < deadline and self.proc.poll() is None and not up():
            clock.sleep(POLL_S)
        if self.proc.poll() is not None or not up():
            self.stop()
            raise RouterDown(f"zenohd did not listen on {', '.join(asked)} within {ROUTER_READY_S:.0f} s", self.text())
        try:
            self.listen = bound_listeners(asked, self.text())
        except RouterDown:
            self.stop()
            raise
        self.port = listen_port(self.listen)
        for locator, bound in zip(named, self.listen):
            addresses.router_listens(locator, bound)
        # The scout listener is logged once the group socket is bound and joined; only a scenario
        # that scouts waits for it.
        while (scouts and clock.monotonic() < deadline and self.proc.poll() is None
               and self.scout_line not in self.text()):
            clock.sleep(POLL_S)
        self.scouting = self.scout_line in self.text()

    def text(self) -> str:
        return normalized(self.log.read_bytes())

    @property
    def locator(self) -> str:
        return f"tcp/127.0.0.1:{self.port}"

    @property
    def tls_locator(self) -> str:
        """Its tls/ listener, which a program dials as it is written ('' when it has none)."""
        return next((locator for locator in self.listen if locator.startswith("tls/")), "")

    def stop(self) -> None:
        self.watch.read()
        if self.proc.poll() is None:
            self.stopped = True
            self.proc.kill()
            self.proc.wait()
        self.out.close()

    def terminate(self) -> None:
        """Ended as a script ends its router: asked to end (SIGTERM; a Windows process is killed),
        and killed when it has not ended within the script's grace."""
        self.watch.read()
        if self.proc.poll() is None:
            self.stopped = True
            self.proc.terminate()
            if not self.watch.clock.ended(self.proc, ROUTER_END_S):
                self.proc.kill()
                self.proc.wait()
        self.out.close()

    def record(self, n: int) -> Record:
        """What this router did, the `n`-th of its play, once it is stopped. What it printed is the play's
        (`PlayResult.router_log`)."""
        status = None if self.stopped else self.proc.returncode
        return Record("router", Proc("zenohd", ends=False), status, "", n, **self.watch.said(self.seen, status))


class Running:
    """One start of a process of a scenario, its output going to a file of its own."""

    def __init__(self, role: str, proc: Proc, exe: pathlib.Path, locator: str, listen: str, work: pathlib.Path,
                 start: int, env: dict[str, str], watch: Watch, tls_locator: str = ""):
        self.role = role
        self.proc = proc
        self.log = work / f"{role}-{start}.log"
        self.out = open(self.log, "wb")
        args = [a.replace(ROUTER, locator).replace(LISTEN, listen).replace(TLS_ROUTER, tls_locator) for a in proc.args]
        # A pong waits on its standard input for a `q`: an open pipe nobody writes keeps it waiting.
        # In the play's own directory: what a program writes is not left in a tree built once.
        self.popen = subprocess.Popen([str(exe), *args], cwd=work, stdin=subprocess.PIPE, stdout=self.out,
                                      stderr=subprocess.STDOUT, env=env)
        self.watch = watch
        self.seen = watch.follow(self.popen)
        self.started = watch.clock.monotonic()
        self.stopped = False

    def text(self) -> str:
        return normalized(self.log.read_bytes())

    def poll(self) -> int | None:
        return self.popen.poll()

    def stop(self) -> None:
        self.watch.read()
        if self.popen.poll() is None:
            self.stopped = True
            self.popen.kill()
        self.popen.wait()
        if self.popen.stdin is not None:
            self.popen.stdin.close()
        self.out.close()

    def record(self, starts: int) -> Record:
        status = None if self.stopped else self.popen.returncode
        return Record(self.role, self.proc, status, self.text(), starts, **self.watch.said(self.seen, status))


def wait_ready(run: Running, ready: str | None, deadline: float, listen_port: int | None = None) -> None:
    """Until the process says it is up, accepts on the listener it was given, or (a quiet one with
    no listener) has had its time; or it ends, or the deadline."""
    clock = run.watch.clock
    if listen_port is not None:
        while clock.monotonic() < deadline and run.poll() is None and not accepts(listen_port):
            clock.sleep(POLL_S)
        return
    if ready is None:
        clock.sleep(min(QUIET_START_S, max(0.0, deadline - clock.monotonic())))
        return
    while clock.monotonic() < deadline and run.poll() is None and ready not in run.text():
        clock.sleep(POLL_S)


def play(sc: Scenario, exes: dict[str, pathlib.Path], router: Router | None, work: pathlib.Path,
         addresses: PlayAddresses, watch: Watch, fed_grace_s: float = FED_GRACE_S) -> list[Record]:
    """Run a scenario once at the play's `addresses`, beside `router` when it starts one, and return what
    each process did, as `watch` saw it. The second process is started again while its witnesses are
    missing, when it ended cleanly or outlived `attempt_s`, up to the
    scenario's attempts. A scenario one of whose processes ends on the other's messages alone is over
    `fed_grace_s` after that other ended (`Scenario.fed_by`)."""
    clock = watch.clock
    watch.begin()
    deadline = watch.begun + sc.bound_s
    locator = router.locator if router is not None else ""
    tls = router.tls_locator if router is not None else ""
    port = router.port if router is not None else None
    order = order_of(sc)
    listen = f"tcp/127.0.0.1:{addresses.listen}"
    env = addresses.environment()
    running: dict[str, Running] = {}
    starts = {role: 1 for role, _ in order}
    try:
        first_role, first = order[0]
        running[first_role] = Running(first_role, first, exes[first_role], locator, listen, work, 1, env, watch,
                                      tls)
        if len(order) == 2:
            wait_ready(running[first_role], first.ready, min(deadline, clock.monotonic() + READY_S),
                       addresses.listen if LISTEN in first.args else None)
            clock.sleep(SETTLE_S)
            second_role, second = order[1]
            if running[first_role].poll() is None or first.ends:
                running[second_role] = Running(second_role, second, exes[second_role], locator, listen, work, 1,
                                               env, watch, tls)
        while clock.monotonic() < deadline:
            texts = {role: run.text() for role, run in running.items()}
            witnessed = not missing_witnesses(sc, texts, port)
            if witnessed and all(run.poll() is not None for run in running.values() if run.proc.ends):
                break
            if any(run.poll() is not None for run in running.values() if not run.proc.ends):
                break
            if any(run.poll() not in (None, 0) for run in running.values()):
                break
            fed = running.get(sc.fed_by) if sc.fed_by is not None else None
            if (fed is not None and fed.seen.ended_at is not None
                    and clock.monotonic() - fed.seen.ended_at >= fed_grace_s):
                break
            if len(order) == 2 and order[1][0] in running:
                role, again = order[1]
                run = running[role]
                status = run.poll()
                ended_clean = (status == 0 and run.seen.ended_at is not None
                               and clock.monotonic() - run.seen.ended_at >= GRACE_S)
                overdue = (sc.attempt_s is not None and status is None
                           and clock.monotonic() - run.started >= sc.attempt_s)
                if not witnessed and (ended_clean or overdue) and starts[role] < sc.attempts:
                    run.stop()
                    starts[role] += 1
                    running[role] = Running(role, again, exes[role], locator, listen, work, starts[role], env, watch,
                                            tls)
            clock.sleep(POLL_S)
    finally:
        for run in running.values():
            run.stop()
    return [running[role].record(starts[role]) for role, _ in order if role in running]


@dataclass
class PlayResult:
    """What one play of a scenario or a script case gave: why it measured nothing (empty when it
    played), what each process did, the router's port and what the router printed (None: no
    router), for a script case why the script's own checks did not hold (empty when they did), what each
    router it started did, and what its network said of it (`play_at`; None: the play did not say)."""

    unmeasured: str
    records: list[Record]
    port: int | None
    router_log: str | None
    findings: list[str] = field(default_factory=list)
    routers: list[Record] = field(default_factory=list)
    network: dict | None = None

    def to_json(self) -> dict:
        def said(r: Record) -> dict:
            return {"role": r.role, "program": r.proc.program, "args": list(r.proc.args), "ends": r.proc.ends,
                    "ready": r.proc.ready, "status": r.status, "text": r.text, "starts": r.starts, "err": r.err,
                    "ended_s": r.ended_s, "drops": r.drops, "dropped_s": r.dropped_s}

        return {"unmeasured": self.unmeasured, "port": self.port, "router_log": self.router_log,
                "findings": self.findings, "records": [said(r) for r in self.records],
                "routers": [said(r) for r in self.routers], "network": self.network}

    @staticmethod
    def from_json(doc: dict) -> PlayResult:
        def read(r: dict) -> Record:
            return Record(r["role"], Proc(r["program"], tuple(r["args"]), r["ends"], r["ready"]), r["status"],
                          r["text"], r["starts"], r["err"], r["ended_s"], r["drops"], r["dropped_s"])

        return PlayResult(doc["unmeasured"], [read(r) for r in doc["records"]], doc["port"], doc["router_log"],
                          list(doc["findings"]), [read(r) for r in doc["routers"]], doc["network"])


def play_scenario(sc: Scenario, exes: dict[str, pathlib.Path], zenohd: pathlib.Path, work: pathlib.Path,
                  addresses: PlayAddresses, watch: Watch) -> PlayResult:
    """The scenario played once on the network this process stands on, at the play's `addresses`: its
    router started when it has one, and held to its scout listener when the scenario scouts."""
    router = None
    try:
        if sc.router:
            try:
                if sc.tls:
                    listen, config = tls_listeners(sc, work)
                    router = Router(zenohd, work, sc.scouts, addresses, watch, listen=listen, config=config)
                else:
                    router = Router(zenohd, work, sc.scouts, addresses, watch, sc.router_port or 0)
            except RouterDown as err:
                return PlayResult(str(err), [], None, err.log)
            except Refusal as err:
                return PlayResult(f"the router's tls/ listener has no material: {err}", [], None, None)
            if sc.scouts and not router.scouting:
                return PlayResult(f"zenohd logged no '{router.scout_line}' within {ROUTER_READY_S:.0f} s: multicast "
                                  "scouting is not up here, and a program of the scenario finds the router only by "
                                  "scouting", [], router.port, router.text())
        records = play(sc, exes, router, work, addresses, watch)
    finally:
        if router is not None:
            router.stop()
    return PlayResult("", records, router.port if router is not None else None,
                      router.text() if router is not None else None)


def tls_listeners(sc: Scenario, work: pathlib.Path) -> tuple[tuple[str, ...], pathlib.Path]:
    """The listeners of a router that also listens on tls/ with the root, the certificate and the key
    the subject carries in its text (`inline_pems`), and the configuration that names them: the TCP
    listener on every address every router of a scenario has, and a tls/ one on the loopback, each on
    a port the system gives it."""
    program = PROGRAMS[sc.subject.program]
    files = inline_pems((PICO / program.path).read_text(encoding="utf-8"), program.name)
    for name, pem in files.items():
        (work / name).write_bytes(pem)
    config = work / "zenohd-tls.json"
    config.write_text(json.dumps({"transport": {"link": {"tls": {
        "root_ca_certificate": (work / "ca.pem").as_posix(),
        "listen_private_key": (work / "server-key.pem").as_posix(),
        "listen_certificate": (work / "server.pem").as_posix()}}}}, indent=2), encoding="utf-8")
    return ("tcp/0.0.0.0:0", "tls/127.0.0.1:0"), config


def play_sandboxed(sc: Scenario | ScriptCase, exes: dict[str, pathlib.Path], zenohd: pathlib.Path,
                   work: pathlib.Path, group_batch: int | None = None,
                   told: dict[str, str] | None = None) -> PlayResult:
    """The scenario or script case played once inside a namespace sandbox of its own: this script
    again, under `netns-sandbox.sh`, with `--play`, its routers and its processes all in the one
    namespace, and what it gave read back from the file it writes. `group_batch` is a script case's
    (`play_script`), `told` what its programs are told (`play_at`), both said in the file the play is
    asked by, so neither rests on what the sandbox lets through."""
    spec = work / "play.json"
    result = work / "played.json"
    spec.write_text(json.dumps({"scenario": sc.id, "exes": {role: str(exe) for role, exe in exes.items()},
                                "zenohd": str(zenohd), "work": str(work), "result": str(result),
                                "group_batch": group_batch, "told": told or {}, "bound_s": sc.bound_s,
                                "fed_by": getattr(sc, "fed_by", None)}),
                    encoding="utf-8")
    bound = plays_bound(sc, True, False)
    try:
        done = subprocess.run(["bash", str(SANDBOX), sys.executable, str(pathlib.Path(__file__).resolve()), "--play",
                               str(spec)], stdout=subprocess.PIPE, stderr=subprocess.STDOUT, encoding="utf-8",
                              errors="replace", timeout=bound)
    except subprocess.TimeoutExpired:
        return PlayResult(f"the namespace sandbox did not return within {bound:.0f} s", [], None, None)
    if not result.is_file():
        return PlayResult(f"the namespace sandbox ended {done.returncode} and wrote no result\n{tail(done.stdout)}",
                          [], None, None)
    return PlayResult.from_json(json.loads(result.read_text(encoding="utf-8")))


def cmd_play(spec_path: pathlib.Path) -> int:
    """Inside the sandbox: play the scenario or script case a spec names and write what it gave."""
    spec = json.loads(spec_path.read_text(encoding="utf-8"))
    exes = {role: pathlib.Path(exe) for role, exe in spec["exes"].items()}
    zenohd, work = pathlib.Path(spec["zenohd"]), pathlib.Path(spec["work"])
    # The bound the caller played it at and whether a fed process ends it, which a timed play
    # (`Runner.timed`) sets otherwise than the table.
    if spec["scenario"] in SCRIPT_BY_ID:
        sc = replace(SCRIPT_BY_ID[spec["scenario"]], bound_s=spec["bound_s"])
    else:
        sc = replace(SCENARIO_BY_ID[spec["scenario"]], bound_s=spec["bound_s"], fed_by=spec["fed_by"])
    # The namespace is the play's alone, so its programs keep the addresses their text names.
    played = play_at(sc, exes, zenohd, work, False, "", spec.get("group_batch"), told=spec["told"])
    pathlib.Path(spec["result"]).write_text(json.dumps(played.to_json()), encoding="utf-8")
    return 0


# ---------------------------------------------------------------------------
# Playing a script case
# ---------------------------------------------------------------------------

# How long a program a case stopped is given to end before it is killed, the script itself waiting
# on it with no bound.
SCRIPT_STOP_S = 10.0


def script_status(rc: int | None, forced: bool) -> int | None:
    """A program's status as a script case reads it: None while it runs, when it was killed, or when
    it ended on the SIGINT it was sent; else its exit byte (a Windows exit code is a 32-bit word)."""
    if rc is None or forced:
        return None
    if rc < 0:
        return None if rc == SCRIPT_SIGINT else rc
    return rc & 0xFF


class ScriptRun:
    """One program a script case starts: its standard output and its standard error each to a file
    of its own, as the script reads them apart; its standard input a pipe the case may write to; under
    the case's host tool when it has one."""

    def __init__(self, proc: ScriptProc, exe: pathlib.Path, args: tuple[str, ...], tool: tuple[str, ...],
                 work: pathlib.Path, env: dict[str, str], watch: Watch, start: int = 1):
        self.proc = proc
        self.args = args
        self.out_path = work / f"{proc.role}-{start}.out"
        self.err_path = work / f"{proc.role}-{start}.err"
        self.out = open(self.out_path, "wb")
        self.err = open(self.err_path, "wb")
        self.popen = subprocess.Popen([*tool, str(exe), *args], cwd=work, stdin=subprocess.PIPE,
                                      stdout=self.out, stderr=self.err, env=env)
        self.watch = watch
        self.seen = watch.follow(self.popen)
        self.forced = False

    def text(self) -> str:
        return normalized(self.out_path.read_bytes())

    def err_text(self) -> str:
        return normalized(self.err_path.read_bytes())

    def running(self) -> bool:
        return self.popen.poll() is None

    def kill(self) -> None:
        self.watch.read()
        if self.popen.poll() is None:
            self.forced = True
            self.popen.kill()
        self.popen.wait()

    def end(self, deadline: float) -> bool:
        """Waited for to end by itself until the deadline, then killed; whether it ended by itself."""
        clock = self.watch.clock
        if clock.ended(self.popen, deadline - clock.monotonic()):
            self.watch.read()
            return True
        self.kill()
        return False

    def stop(self, how: str) -> None:
        """Stopped as the script stops it: `q` written to its standard input, or SIGINT (a Windows
        process has none, and is killed); killed when it has not ended `SCRIPT_STOP_S` later."""
        self.watch.read()
        if self.popen.poll() is not None:
            return
        if how == "q":
            try:
                self.popen.stdin.write(b"q\n")
                self.popen.stdin.flush()
            except OSError:
                pass
        elif os.name == "nt":
            self.kill()
            return
        else:
            self.popen.send_signal(signal.SIGINT)
        if not self.watch.clock.ended(self.popen, SCRIPT_STOP_S):
            self.kill()

    def close(self) -> None:
        self.kill()
        if self.popen.stdin is not None:
            try:
                self.popen.stdin.close()
            except OSError:
                pass
        self.out.close()
        self.err.close()

    def record(self, ends: bool, start: int = 1) -> Record:
        """What it did, once it ended or was stopped; `ends`, whether it was to end by itself (`ScriptCase.ends`)."""
        status = script_status(self.popen.poll(), self.forced)
        return Record(self.proc.role, Proc(self.proc.program, self.args, ends), status, self.text(), start,
                      self.err_text(), **self.watch.said(self.seen, status))


def multicast_interface() -> str | None:
    """The interface upstream's CI hands a multicast locator: the first one up and multicast capable
    that is neither `lo` nor a container's (`ip -o link show`)."""
    try:
        listing = subprocess.run(["ip", "-o", "link", "show"], stdout=subprocess.PIPE, stderr=subprocess.DEVNULL,
                                 encoding="utf-8", errors="replace").stdout
    except OSError:
        return None
    for line in listing.splitlines():
        found = re.match(r"\d+: ([^:@ ]+)(?:@[^:]+)?: <([^>]*)>", line)
        if found is None:
            continue
        name, flags = found.group(1), set(found.group(2).split(","))
        if name != "lo" and not name.startswith(("docker", "veth")) and {"UP", "MULTICAST"} <= flags:
            return name
    return None


class Proxy:
    """The link fault of `connection_restore.py`: a TCP proxy from `listen` to `upstream` on the
    loopback, which, blocked, drops every byte of every connection both ways and holds each open, as
    the toxiproxy `timeout` toxic of timeout 0 the script sets on both streams does. `listen` 0 is a
    port the system gives. A close of either side is passed on, blocked or not, as that toxic passes it on; a connection the upstream
    refuses is closed."""

    def __init__(self, listen: int):
        # The router's port, None while no router is up.
        self.upstream: int | None = None
        self.blocked = threading.Event()
        self.closing = threading.Event()
        self.lock = threading.Lock()
        self.socks: list[socket.socket] = []
        self.server = socket.create_server(("127.0.0.1", listen))
        self.port = self.server.getsockname()[1]
        self.server.settimeout(POLL_S)
        self.thread = threading.Thread(target=self.accept_loop, daemon=True)
        self.thread.start()

    def accept_loop(self) -> None:
        while not self.closing.is_set():
            try:
                client, _ = self.server.accept()
            except socket.timeout:
                continue
            except OSError:
                return
            client.settimeout(None)
            upstream = self.upstream
            if upstream is None:
                client.close()
                continue
            try:
                up = socket.create_connection(("127.0.0.1", upstream), timeout=2.0)
                up.settimeout(None)
            except OSError:
                client.close()
                continue
            with self.lock:
                self.socks += [client, up]
            threading.Thread(target=self.pump, args=(client, up), daemon=True).start()

    def pump(self, a: socket.socket, b: socket.socket) -> None:
        try:
            while not self.closing.is_set():
                ready, _, _ = select.select([a, b], [], [], POLL_S)
                for s in ready:
                    data = s.recv(65536)
                    if not data:
                        return
                    if not self.blocked.is_set():
                        (b if s is a else a).sendall(data)
        except OSError:
            pass
        finally:
            a.close()
            b.close()

    def block(self) -> None:
        self.blocked.set()

    def unblock(self) -> None:
        self.blocked.clear()

    def close(self) -> None:
        self.closing.set()
        self.server.close()
        with self.lock:
            for s in self.socks:
                s.close()
        self.thread.join(timeout=2.0)


class ScriptFailed(Exception):
    """A check of a script case did not hold, where the script raises and ends its test."""


# The router lines the restore cases read a client's session by: one opened, one closed.
ROUTER_OPENED = "New transport opened between"
ROUTER_CLOSED = "Closing transport with peer:"


class RestorePlay:
    """One test of `connection_restore.py`, played as the script plays it: the router started under
    the proxy, the clients dialling the proxy, the link blocked and the router restarted with the
    script's pauses and its waits (each its `WAIT_MESSAGE_TIMEOUT_S`, polled each second as it polls).
    What the script reads from its clients' debug lines is read here from the router (`restore_cases`)."""

    def __init__(self, case: ScriptCase, exes: dict[str, pathlib.Path], zenohd: pathlib.Path, work: pathlib.Path,
                 addresses: PlayAddresses, watch: Watch):
        def constant(name: str):
            if name not in RESTORE_CONSTANTS:
                raise Refusal(f"{name} is not among the values of {RESTORE} the restore cases read")
            return script_constant(PICO, RESTORE, ScriptText(None, name))

        self.case = case
        self.exes = exes
        self.zenohd = zenohd
        self.work = work
        self.addresses = addresses
        self.watch = watch
        self.wait_s = float(constant("WAIT_MESSAGE_TIMEOUT_S"))
        self.init_s = float(constant("ROUTER_INIT_TIMEOUT_S"))
        self.received = tuple(constant("SUBSCRIBER_RECEIVE_MESSAGES"))
        self.alive = tuple(constant("LIVELINESS_TOKEN_ALIVE_MESSAGES"))
        self.dropped = tuple(constant("LIVELINESS_TOKEN_DROP_MESSAGES"))
        self.router_error = constant("ROUTER_ERROR_MESSAGE")
        self.routers: list[Router] = []
        self.runs: dict[str, ScriptRun] = {}
        self.procs = {proc.role: proc for proc in case.procs}
        self.proxy: Proxy | None = None

    def router_up(self) -> None:
        plan = self.case.router
        self.routers.append(Router(self.zenohd, self.work, False, self.addresses, self.watch, listen=plan.listen,
                                   scouting=plan.scouting, log_name=f"zenohd-{len(self.routers) + 1}.log"))
        self.proxy.upstream = self.routers[-1].port
        self.pause(self.init_s)

    def pause(self, seconds: float) -> None:
        self.watch.clock.sleep(seconds)

    def router_down(self) -> None:
        self.proxy.upstream = None
        self.routers[-1].terminate()

    def start_role(self, role: str) -> None:
        proc = self.procs[role]
        self.runs[role] = ScriptRun(proc, self.exes[role], proc.args, (), self.work, self.addresses.environment(),
                                    self.watch)

    def count(self, line: str) -> int:
        return self.routers[-1].text().count(line)

    def alive_check(self) -> None:
        for role, run in self.runs.items():
            if not run.running():
                raise ScriptFailed(f"the {role} ended ({run.popen.returncode}) while the script still ran it")

    def wait(self, held, why: str) -> None:
        """As the script's `wait_messages`: true within its wait, polled each second, or the test fails."""
        start = self.watch.clock.monotonic()
        while self.watch.clock.monotonic() - start < self.wait_s:
            if held():
                return
            self.pause(1.0)
        if not held():
            raise ScriptFailed(why)

    def printed(self, role: str, texts: tuple[str, ...], since: int):
        return lambda: any(t in self.runs[role].text()[since:] for t in texts)

    def opened(self, at_least: int, why: str) -> None:
        self.wait(lambda: self.count(ROUTER_OPENED) >= at_least, why)
        self.alive_check()

    def connection_drop(self, timeout: float) -> None:
        self.router_up()
        self.start_role("client")
        self.opened(1, "the client opened no session through the proxy")
        # Twice, as the script loops: its second wait for a connection is met by the first reconnection.
        for _ in range(2):
            closed = self.count(ROUTER_CLOSED)
            self.proxy.block()
            self.pause(timeout)
            self.wait(lambda: self.count(ROUTER_CLOSED) > closed,
                      f"with the link blocked for {timeout:.0f} s, the router closed no session")
            opened = self.count(ROUTER_OPENED)
            self.proxy.unblock()
            self.opened(opened + 1, "after the link came back, the client opened no new session")

    def router_restart(self, timeout: float) -> None:
        self.router_up()
        self.start_role("client")
        self.opened(1, "the client opened no session with the first router")
        self.router_down()
        self.pause(timeout)
        # The router it lost is gone, so what the client noticed is read by its session with the next.
        self.alive_check()
        self.router_up()
        self.opened(1, f"with the router restarted after {timeout:.0f} s, the client opened no session with it")

    def pub_sub_survive_router_restart(self, timeout: float) -> None:
        self.router_up()
        self.start_role("sub")
        self.opened(1, "the subscriber opened no session")
        self.start_role("pub")
        self.opened(2, "the publisher opened no session")
        self.wait(self.printed("sub", self.received, 0), "before the restart, the subscriber received no sample")
        self.router_down()
        self.pause(timeout)
        self.alive_check()
        self.router_up()
        self.opened(2, "after the restart, the publisher and the subscriber did not both open a session")
        # The samples the subscriber receives after the restart are what the publisher's write filter
        # let through, where the script reads the filter's state from the publisher's debug lines.
        since = len(self.runs["sub"].text())
        self.wait(self.printed("sub", self.received, since), "after the restart, the subscriber received no sample")

    def pub_before_restart_then_new_sub(self, timeout: float) -> None:
        self.router_up()
        self.start_role("pub")
        self.opened(1, "the publisher opened no session")
        self.router_down()
        self.pause(timeout)
        self.alive_check()
        self.router_up()
        self.opened(1, "after the restart, the publisher opened no session")
        self.start_role("sub")
        self.opened(2, "the subscriber started after the restart opened no session")
        self.wait(self.printed("sub", self.received, 0),
                  "a subscriber started after the restart received no sample of the publisher started before it")

    def liveliness_drop(self) -> None:
        self.router_up()
        self.start_role("watcher")
        self.start_role("token")
        self.wait(self.printed("watcher", self.alive, 0), "the watcher saw no token alive")
        since = len(self.runs["watcher"].text())
        self.proxy.block()
        self.pause(RESTORE_LIVELINESS_PAUSE_S)
        self.wait(self.printed("watcher", self.dropped, since),
                  "with the link blocked, the watcher saw no token dropped")
        since = len(self.runs["watcher"].text())
        self.proxy.unblock()
        self.wait(self.printed("watcher", self.alive, since),
                  "with the link back, the watcher saw no token alive again")
        self.alive_check()

    def play(self) -> PlayResult:
        findings = []
        try:
            try:
                self.proxy = Proxy(self.addresses.open_port() if self.addresses.mapped else RESTORE_PROXY_PORT)
            except OSError as err:
                return PlayResult(f"the proxy could not listen: {err}", [], None, None)
            self.addresses.names(RESTORE_DIAL, f"tcp/127.0.0.1:{self.proxy.port}")
            test = self.case.test[len("test_"):]
            if test in ("connection_drop", "router_restart", "pub_sub_survive_router_restart",
                        "pub_before_restart_then_new_sub"):
                getattr(self, test)(self.case.timeout_s)
            else:
                getattr(self, test)()
        except RouterDown as err:
            return PlayResult(str(err), self.records(), self.router_port(),
                              self.router_log() + err.log)
        except ScriptFailed as err:
            findings.append(str(err))
        finally:
            for run in self.runs.values():
                run.close()
            for router in self.routers:
                router.stop()
            if self.proxy is not None:
                self.proxy.close()
        for n, router in enumerate(self.routers, 1):
            errors = [line for line in router.text().splitlines() if self.router_error in line]
            if errors:
                findings.append(f"router {n} logged an {self.router_error}: {errors[0]}")
        return PlayResult("", self.records(), self.router_port(), self.router_log(),
                          findings)

    def records(self) -> list[Record]:
        return [run.record(self.case.ends(role)) for role, run in self.runs.items()]

    def router_port(self) -> int | None:
        return self.routers[-1].port if self.routers else None

    def router_log(self) -> str:
        return "".join(f"--- router {n}\n{router.text()}" for n, router in enumerate(self.routers, 1))


def batch_unplayable(case: ScriptCase, group_batch: int | None) -> str | None:
    """Why `case` is not played with the group batch `group_batch` it is handed: a router whose group
    states the library's group batch (`RouterPlan.group_batch`) is started at that batch, so a case
    with one is not played without it. None for a case the batch does not stop."""
    if case.router is not None and case.router.group_batch and group_batch is None:
        return "its router's group states the library's group batch, and the batch was not given"
    return None


def play_at(sc: Scenario | ScriptCase, exes: dict[str, pathlib.Path], zenohd: pathlib.Path, work: pathlib.Path,
            mapped: bool, adapter: str | None, group_batch: int | None = None,
            given: AddressRange = ANY_ADDRESSES, told: dict[str, str] | None = None,
            watch: Watch | None = None) -> PlayResult:
    """The scenario or script case played once on the network this process stands on, with the addresses
    of that play, of the range `given`, held around it (`PlayAddresses`), each of its programs told
    `told` in its environment. What the network counted is read around it: the play's alone in a sandbox, and
    else every program's of this host (`own`). `watch` is who follows its processes, and the clock it goes by:
    one of the machine's where none is given."""
    try:
        addresses = PlayAddresses(mapped, sc.listens if isinstance(sc, Scenario) else (), adapter, given, told)
    except NoAddresses as err:
        return PlayResult(str(err), [], None, None)
    with addresses, watch or Watch() as watch:
        started = udp_counters()
        played = (play_script(sc, exes, zenohd, work, addresses, watch, group_batch) if isinstance(sc, ScriptCase)
                  else play_scenario(sc, exes, zenohd, work, addresses, watch))
        network = {"own": not mapped, "udp_at_start": started, "udp_at_end": udp_counters(), **socket_memory()}
    return replace(played, routers=[router.record(n) for n, router in enumerate(watch.routers, 1)], network=network)


def play_script(case: ScriptCase, exes: dict[str, pathlib.Path], zenohd: pathlib.Path,
                work: pathlib.Path, addresses: PlayAddresses, watch: Watch,
                group_batch: int | None = None) -> PlayResult:
    """The script case played once on the network this process stands on, at the play's `addresses`, and
    held to the script's own checks (`PlayResult.findings`). `group_batch` is the batch the library's group states
    (`library_group_batch`), which a router whose group takes it (`RouterPlan.group_batch`) is
    started at."""
    unplayable = batch_unplayable(case, group_batch)
    if unplayable:
        return PlayResult(unplayable, [], None, None)
    try:
        wants = wants_of(PICO, case)
    except Refusal as err:
        return PlayResult(f"the script's checks cannot be read: {err}", [], None, None)
    if case.kind == "restore":
        try:
            restore = RestorePlay(case, exes, zenohd, work, addresses, watch)
        except Refusal as err:
            return PlayResult(f"the script's checks cannot be read: {err}", [], None, None)
        return restore.play()
    names_iface = any(IFACE in a for proc in case.procs for a in proc.args) or (
        case.router is not None and any(IFACE in loc for loc in case.router.listen))
    iface = multicast_interface() if names_iface else ""
    if iface is None:
        return PlayResult("this host has no interface other than lo that is up and multicast capable, which the "
                          "case hands its multicast locator", [], None, None)
    if case.certificates:
        unmade = certificates_made(case.script, work)
        if unmade:
            return PlayResult(unmade, [], None, None)
    testdir = work.as_posix()
    router = None
    runs: dict[str, ScriptRun] = {}
    late: list[str] = []
    try:
        if case.router is not None:
            listen = tuple(loc.replace(IFACE, iface).replace(TESTDIR, testdir) for loc in case.router.listen)
            try:
                router = Router(zenohd, work, case.router.found_by_scout, addresses, watch, listen=listen,
                                scouting=case.router.scouting,
                                config=work / case.router.config if case.router.config else None,
                                batch=group_batch if case.router.group_batch else None)
            except RouterDown as err:
                return PlayResult(str(err), [], None, err.log)
            if case.router.found_by_scout and not router.scouting:
                return PlayResult(f"zenohd logged no '{router.scout_line}' within {ROUTER_READY_S:.0f} s: multicast "
                                  "scouting is not up here, and a program of the case finds the router only by "
                                  "scouting", [], router.port, router.text())
        watch.begin()
        deadline = watch.begun + case.bound_s

        def start(proc: ScriptProc) -> ScriptRun:
            args = tuple(a.replace(IFACE, iface).replace(TESTDIR, testdir) for a in proc.args)
            runs[proc.role] = ScriptRun(proc, exes[proc.role], args, case.tool, work, addresses.environment(), watch)
            return runs[proc.role]

        if case.kind == "alone":
            if not start(case.procs[0]).end(deadline):
                late.append(case.procs[0].role)
        else:
            first, second = case.procs
            start(first)
            watch.clock.sleep(case.delay_s)
            start(second)
            other = first if second.role == case.waits_for else second
            if not runs[case.waits_for].end(deadline):
                late.append(case.waits_for)
            watch.clock.sleep(case.after_s)
            if case.stopped_as == "none":
                if not runs[other.role].end(deadline):
                    late.append(other.role)
            else:
                runs[other.role].stop(case.stopped_as)
    finally:
        for run in runs.values():
            run.close()
        if router is not None:
            router.stop()
    records = [runs[proc.role].record(case.ends(proc.role)) for proc in case.procs if proc.role in runs]
    findings = [f"the {role} did not end by itself within {case.bound_s:.0f} s" for role in late]
    findings += script_findings_of(case, records, wants)
    return PlayResult("", records, router.port if router is not None else None,
                      router.text() if router is not None else None, findings)


@dataclass(frozen=True)
class Network:
    """Where the scenarios play: each in a namespace sandbox of its own (`sandbox`), at the addresses its
    programs' texts name; or on this process's network, whatever else runs there, each play at addresses
    of its own in their place (`PlayAddresses`), taken of `addresses`, `why` saying why there is no sandbox."""

    sandbox: bool
    why: str = ""
    addresses: AddressRange = ANY_ADDRESSES


def linux_network(on_host: bool = False, environ: dict[str, str] | None = None) -> Network:
    """The network a Linux host gives the scenarios: this process's where the caller asks for it
    (`--host-network`), inside a sandbox already, or on a hosted runner (as `scripts/run-ci.sh` leaves
    its pico legs there); a sandbox when `netns_sandbox_probe` says one can be made here; this process's
    otherwise. `environ` is the process's environment unless given."""
    env = os.environ if environ is None else environ
    if on_host:
        return Network(False, "--host-network asked for it")
    if env.get("WZ_NETNS_SANDBOX") == "1":
        return Network(False, "it is a sandbox's already")
    if env.get("GITHUB_ACTIONS") == "true":
        return Network(False, "a hosted runner holds nothing but this run")
    probe = subprocess.run(["bash", "-c", 'source "$1" && netns_sandbox_probe; rc=$?; echo "$NETNS_TOPOLOGY_WHY"; '
                            'exit $rc', "netns-probe", str(TOPOLOGY)], stdout=subprocess.PIPE,
                           stderr=subprocess.STDOUT, encoding="utf-8", errors="replace")
    if probe.returncode == 0:
        return Network(True)
    why = probe.stdout.strip().splitlines()[-1] if probe.stdout.strip() else f"probe rc {probe.returncode}"
    return Network(False, f"this host makes no namespace sandbox ({why})")


def network_at(network: Network, addresses: AddressRange) -> Network:
    """`network` with its plays at the addresses the run's caller gave; refused of a sandbox, where a play
    keeps the addresses of its programs' text and would leave what was given unused."""
    if network.sandbox and addresses != ANY_ADDRESSES:
        raise Refusal("--ports and --groups are of plays on the host's own network (--host-network): here each play "
                      "has a network of its own, at the addresses its programs' texts name")
    return replace(network, addresses=addresses)


def network_of(args: argparse.Namespace, host_name: str) -> Network:
    """Where a run plays: on a Windows host, which has no namespace to give a scenario, on its own network; on
    a Linux one where `linux_network` says; at the addresses of `--ports` and `--groups` where they are given."""
    asked = addresses_asked(getattr(args, "ports", None), getattr(args, "groups", None))
    return network_at(Network(False) if host_name == "windows"
                      else linux_network(getattr(args, "host_network", False)), asked)


# ---------------------------------------------------------------------------
# The run
# ---------------------------------------------------------------------------


@dataclass
class Built:
    """A program compiled against one library, or why it is not, and whether that measured the library
    (a host that cannot give the program what it is built with measures nothing of it)."""

    exe: pathlib.Path | None
    why: str = ""
    measured: bool = True
    # Under the verdict line of a program that did not build: the end of what the compiler and the
    # linker printed, headed by what it is.
    said: str = ""

    def to_json(self, top: pathlib.Path) -> dict:
        """The build as a manifest of the tree `top` records it, its executable named from `top`."""
        return {"exe": None if self.exe is None else self.exe.relative_to(top).as_posix(), "why": self.why,
                "measured": self.measured, "said": self.said}

    @staticmethod
    def from_json(doc: dict, top: pathlib.Path) -> Built:
        exe = doc.get("exe")
        return Built(None if exe is None else top / exe, doc.get("why", ""), bool(doc.get("measured", True)),
                     doc.get("said", ""))


@dataclass
class Prebuilt:
    """A tree of programs and their two libraries built once (`--build-into`) and read where it now
    lies, `top`: every build it holds (`Builder.build`), by program and library letter."""

    top: pathlib.Path
    built: dict[tuple[str, str], Built]


@dataclass
class Paired:
    """The samples of a scenario judged on pairs, on a run with the control: one its host is declared
    not to carry (`uncarried` the declaration's reason), or one no row of the host declares whose control
    failed its play (`uncarried` empty; `cause` why some machines cannot carry it, of
    `MACHINE_CANNOT_CARRY`, empty where none is known). The control and the library are played in alternate pairs
    (`Runner.pairs`), read by three tests: whether the control's failure rate is a carrying host's or
    not (`host`), whether the library fails more often than the control (`rates`), and, for a
    scenario no row declares, whether the library's own failure rate is a carrying host's (`library`).
    `unread` counts the pairs whose control measured nothing, the last for `last_unread`: no sample of any test.
    `stopped` is why the pairs stopped before a verdict (empty while none stopped them). `alone`: some
    machines cannot carry it, the control passed its first play and the library failed its own, so what is
    asked is whether the library fails it more often, and that test alone answers."""

    sc: Scenario | ScriptCase
    uncarried: str
    host: sequential_rates.RateTest = field(
        default_factory=lambda: sequential_rates.RateTest(HOST_CARRIES, HOST_CANNOT))
    rates: sequential_rates.PairTest = field(default_factory=lambda: sequential_rates.PairTest(LIBRARY_WORSE))
    library: sequential_rates.RateTest = field(
        default_factory=lambda: sequential_rates.RateTest(HOST_CARRIES, HOST_CANNOT))
    pairs: int = 0
    unread: int = 0
    last_unread: str = ""
    library_failed: int = 0
    control_failed: int = 0
    last_library: str = ""
    last_control: str = ""
    shown_library: str = ""
    shown_control: str = ""
    unmeasured: str = ""
    stopped: str = ""
    cause: str = ""
    alone: bool = False

    @property
    def declared(self) -> bool:
        return bool(self.uncarried)

    @property
    def played(self) -> int:
        """The pairs started, those that gave no sample among them."""
        return self.pairs + self.unread

    def add(self, library_failed: bool, control_failed: bool) -> None:
        """One pair that measured the library, added to every test."""
        self.pairs += 1
        self.library_failed += library_failed
        self.control_failed += control_failed
        self.host.add(control_failed)
        self.rates.add(library_failed, control_failed)
        self.library.add(library_failed)

    def decided(self) -> bool:
        """Whether no further pair can change the verdict. The library failing more often FAILs whatever
        the host's rate. Declared: a carrying host's rate FAILs the row whatever the library's, and
        NOT-CARRIED takes both the rate of a host that does not carry it and a library that fails no
        more often. Undeclared: the rate of a host that does not carry it with a library that fails no
        more often is NOT-MEASURED, and a carrying host's rate leaves the library to its own rate test.
        `alone`: a library that fails no more often is asked nothing further."""
        H0, H1 = sequential_rates.H0, sequential_rates.H1
        if self.unmeasured or self.rates.verdict() == H1:
            return True
        if self.alone:
            return self.rates.verdict() == H0
        if self.rates.verdict() == H0 and self.host.verdict() == H1:
            return True
        if self.declared:
            return self.host.verdict() == H0
        return self.host.verdict() == H0 and self.library.verdict() is not None

    def counts(self) -> str:
        return (f"in {self.pairs} alternate pair(s) of plays the library failed {self.library_failed} "
                f"and zenoh-pico in its place {self.control_failed}"
                + (f"; {self.unread} more pair(s) read nothing of zenoh-pico, the last because {self.last_unread}"
                   if self.unread else ""))

    def undecided(self) -> str:
        """The counts of a scenario no verdict was reached on, and what stopped its pairs."""
        return self.counts() + (f"; the pairs stopped {self.stopped}" if self.stopped else "")


def deciding_plays() -> int:
    """The fewest plays in which a failure rate is read at all (`sequential_rates.RateTest`), by failing each."""
    rate, plays = sequential_rates.RateTest(HOST_CARRIES, HOST_CANNOT), 0
    while rate.verdict() is None:
        rate.add(True)
        plays += 1
    return plays


# The fewest pairs that can decide a scenario judged on pairs, declared and not (`deciding_pairs`).
_DECIDING_PAIRS: dict[bool, int] = {}


def deciding_pairs(declared: bool) -> int:
    """The fewest pairs in which any outcomes decide a scenario judged on pairs (`Paired.decided`): each
    test moves by one fixed step per kind of sample, so each verdict is reached first by a run of one
    outcome of a pair, and the fewest is read by playing each of the four outcomes over and over. A
    scenario judged on pairs is started only where the deadline leaves it these pairs, and plays them
    in its turn, so it is never left undecided after fewer for want of time it was not given."""
    if declared not in _DECIDING_PAIRS:
        found = []
        for library_failed in (False, True):
            for control_failed in (False, True):
                paired = Paired(None, "declared" if declared else "")  # type: ignore[arg-type]
                while not paired.decided() and paired.pairs < SEQUENTIAL_PAIRS:
                    paired.add(library_failed, control_failed)
                if paired.decided():
                    found.append(paired.pairs)
        _DECIDING_PAIRS[declared] = min(found)
    return _DECIDING_PAIRS[declared]


def play_limits(sc: Scenario | ScriptCase, sandboxed: bool) -> list[tuple[float, str]]:
    """The limits one play of a scenario runs into at the longest, each with its name, one after another:
    the scenario's bound; the router's start, where it starts one; and, of a pair of a script, the pause after
    its first program ended and the time the program it then stops is given. A sandbox is given the bound, a
    router's start and its grace whatever its scenario does (`play_sandboxed`)."""
    limits = [(sc.bound_s, "the scenario's bound")]
    if sandboxed or sc.router:
        limits.append((ROUTER_READY_S, "the router's start"))
    if sandboxed:
        limits.append((SANDBOX_GRACE_S, "the sandbox's grace"))
    elif isinstance(sc, ScriptCase) and sc.kind == "pair":
        limits.append((sc.after_s, "the script's pause before its stop"))
        if sc.stopped_as != "none":
            limits.append((SCRIPT_STOP_S, "the stopped program's end"))
    return [limit for limit in limits if limit[0]]


def plays_bound(sc: Scenario | ScriptCase, sandboxed: bool, paired: bool) -> float:
    """The longest one play of a scenario can take (`play_limits`), or, `paired`, the two of a pair, the
    control's and the library's."""
    return sum(seconds for seconds, _ in play_limits(sc, sandboxed)) * (2 if paired else 1)


def judged_on_pairs(host_name: str, sc: Scenario | ScriptCase, control: bool) -> bool:
    """Whether a run may judge a scenario on pairs: with the control, where the host has one for it."""
    return control and not (host_name == "windows" and needs_tls(sc))


def unplayed(host_name: str, sc: Scenario | ScriptCase, control: bool) -> bool:
    """Whether a run leaves a scenario unplayed: one a race in its own program decides, in every run
    (`PROGRAM_RACES`), and one its host is declared not to carry, in a run without the control that would say
    whether it still does not."""
    return sc.id in PROGRAM_RACES or not control and (host_name, sc.id) in HOST_CANNOT_CARRY


def turn_bound(host_name: str, sc: Scenario | ScriptCase, sandboxed: bool, control: bool) -> tuple[int, float]:
    """How many times a run plays a scenario at most in its turn, and the longest each can take: with the
    control, the pairs that can decide it (`deciding_pairs`), which a scenario no row declares plays
    once its control failed, and of one some machines cannot carry as many plays of the library on both its
    sides (`Runner.own_play`); without it, or where the host has no control for it, the library's one play and,
    beside a peer, the one on both sides that stands for it where the peer did not open, of one some machines
    cannot carry those alone that can read its rate (`deciding_plays`), and none of a scenario it leaves unplayed
    (`unplayed`)."""
    one, own = plays_bound(sc, sandboxed, False), sc.id in MACHINE_CANNOT_CARRY
    if unplayed(host_name, sc, control):
        return 0, one
    if judged_on_pairs(host_name, sc, control):
        return deciding_pairs((host_name, sc.id) in HOST_CANNOT_CARRY), plays_bound(sc, sandboxed, True) + own * one
    return (deciding_plays() if own else 1 if isinstance(sc, ScriptCase) or sc.peer is None else 2), one


def worst_bound(host_name: str, sc: Scenario | ScriptCase, sandboxed: bool, control: bool) -> tuple[int, float]:
    """`turn_bound` of a scenario no deadline stops until its verdict: where it may be judged on pairs, every
    pair up to the cap (`SEQUENTIAL_PAIRS`), and where it is read on the library's own plays as many of those,
    each play as long as its limits let it."""
    times, each = turn_bound(host_name, sc, sandboxed, control)
    capped = judged_on_pairs(host_name, sc, control) or sc.id in MACHINE_CANNOT_CARRY
    return (SEQUENTIAL_PAIRS if times and capped else times), each


def seconds_of(bound: tuple[int, float]) -> int:
    """The whole seconds that hold a `turn_bound` or a `worst_bound`."""
    return math.ceil(bound[0] * bound[1])


def basis_of(bound: tuple[int, float], host_name: str, sc: Scenario | ScriptCase, sandboxed: bool,
             control: bool) -> str:
    """The limits a bound of a scenario's plays is the sum of, by name."""
    if not bound[0]:
        return "not played" if sc.id in PROGRAM_RACES else "not played without the control"
    paired = judged_on_pairs(host_name, sc, control)
    own = f" and {bound[0]} play(s)" if paired and sc.id in MACHINE_CANNOT_CARRY else ""
    return ((f"{bound[0]} pair(s) of 2 plays{own}" if paired else f"{bound[0]} play(s)") + " of "
            + " + ".join(f"{seconds:g} s {name}" for seconds, name in play_limits(sc, sandboxed)))


def build_directory(scratch: pathlib.Path, letter: str, program: Program) -> pathlib.Path:
    return scratch / "build" / letter / program.set / program.name


class Builder:
    """The programs of a run, each built against a library once (`build`) in `scratch`; given a tree
    built once (`prebuilt`, `--prebuilt`), read from that tree and never compiled, a build it does
    not hold refused. `libs` is the runner's own table of the two libraries."""

    def __init__(self, host, libs: dict[str, Library], scratch: pathlib.Path, prebuilt: Prebuilt | None = None):
        self.host = host
        self.libs = libs
        self.scratch = scratch
        self.prebuilt = prebuilt
        self.built: dict[tuple[str, str], Built] = dict(prebuilt.built) if prebuilt is not None else {}

    def build(self, path: str, letter: str) -> Built:
        """The program `path` built against the library `letter` names, once: compiled into
        `scratch/build/<letter>/<set>/<name>`, or read from the tree built once."""
        key = (path, letter)
        if key in self.built:
            return self.built[key]
        if self.prebuilt is not None:
            raise Refusal(f"{self.prebuilt.top} holds no build of {path} against {self.libs[letter].label}: it is "
                          "a build of other sets or of the other arm (--build-into)")
        program = PROGRAMS[path]
        work = build_directory(self.scratch, letter, program)
        work.mkdir(parents=True, exist_ok=True)
        if program.crypto and self.libs[letter].crypto is None:
            missing = self.libs[letter].crypto_missing
            done = Built(None, f"{program.path} calls Mbed TLS itself, and no Mbed TLS crypto library is built "
                               f"beside {self.libs[letter].label}" + (f" ({missing})" if missing else ""),
                         measured=False)
            self.built[key] = done
            return done
        compiled = self.host.compile(program, self.libs[letter], work)
        exe = compiled.exe
        if exe is None:
            label = self.libs[letter].label
            done = Built(None, f"{program.path} did not compile or link against {label}",
                         said=compiler_said(program.path, label, compiled.said))
        elif program.body is None:
            done = Built(exe)
        else:
            imported = self.host.imports(exe, work)
            if imported is None:
                done = Built(None, f"what {program.path} imports could not be read")
            elif program.body not in imported:
                done = Built(None, f"{program.path} compiled to a main that never calls {program.body}: the header "
                                   "lacks a switch its body is gated on, so nothing would run")
            else:
                done = Built(exe)
        self.built[key] = done
        return done

    def build_all(self, keys: list[tuple[str, str]], pool: wz_jobs.PoolOf) -> None:
        """Every build of `keys` (`builds_of`), side by side on `pool` (`wz_jobs.program_pool` for a run):
        each is written in a directory of its own, so none reads what another makes. A refusal of one is
        raised once those running have ended."""
        with pool(len(keys)) as building:
            for _ in building.map(lambda key: self.build(*key), keys):
                pass


class Runner:
    def __init__(self, host, subject: Library, reference: Library, zenohd: pathlib.Path, scratch: pathlib.Path,
                 control: bool, network: Network | None = None, group_batch: int | None = None,
                 until: float | None = None, prebuilt: Prebuilt | None = None, keep: pathlib.Path | None = None,
                 profiles: pathlib.Path | None = None, clock: Clock = CLOCK):
        self.host = host
        # Where the plays of a library under coverage write their profiles, each scenario's in a directory of
        # its id (None under no coverage), and those each scenario's plays had left when last read.
        self.profiles = profiles
        self.profiled: dict[str, set[str]] = {}
        # Where every output of a play that is not a pass is kept whole (None: nowhere).
        self.keep = keep
        # The seconds since the epoch, on `clock`, past which no play may run: a scenario whose plays
        # could outlast it is not started, so a caller's own time limit never cuts a play and every
        # scenario still gets its line.
        self.until = until
        self.clock = clock
        # The batch the library's group states (`library_group_batch`), which the control is built
        # at too; a script case's router whose group takes it is started at it.
        self.group_batch = group_batch
        self.network = network if network is not None else Network(False)
        self.libs = {LIBRARY: subject, REFERENCE: reference}
        self.zenohd = zenohd
        self.scratch = scratch
        self.control = control
        # The programs' builds; from the tree `prebuilt` names, read and not compiled.
        self.builder = Builder(host, self.libs, scratch, prebuilt)

    def line(self, sc: Scenario | ScriptCase, lib: Library, verdict: str) -> None:
        say(f"pico-upstream on {self.host.name} {self.host.width}: {sc.id} on {lib.label}: {verdict}")

    def build(self, path: str, letter: str) -> Built:
        return self.builder.build(path, letter)

    def attempt(self, sc: Scenario, letters: dict[str, str], tag: str) -> tuple[str, bool, str]:
        """One play of the scenario with each role's program built against the library its letter
        names: why it is not a pass (empty for a pass), whether it measured the library at all, and
        the tail of what each process and the router printed, for a line that is not a pass
        (`play_once`)."""
        why, measured, shown, _ = self.play_once(sc, letters, tag)
        return why, measured, shown

    def play_once(self, sc: Scenario | ScriptCase, letters: dict[str, str],
                  tag: str) -> tuple[str, bool, str, list[Record]]:
        """`attempt`'s play, with what each process did besides. A router
        that did not come up, a scouting scenario beside a router whose scout listener did not, a
        program that names the interface `lo` on a host that has no adapter to name in its place, and a
        program that did not build against zenoh-pico measured nothing. A script case has no peer: every program it starts
        is built against the subject's letter, as the script runs one build's programs together."""
        if isinstance(sc, ScriptCase):
            return self.script_attempt(sc, letters["subject"], tag)
        exes = {}
        for role, proc in order_of(sc):
            built = self.build(proc.program, letters[role])
            if built.exe is None:
                return built.why, letters[role] == LIBRARY and built.measured, built.said, []
            exes[role] = built.exe
        played = self.played(sc, exes, tag, self.told(sc, set(letters.values())))
        if played.unmeasured:
            return played.unmeasured, False, self.shown(sc, tag, played), played.records
        library = {role for role, _ in order_of(sc) if letters[role] == LIBRARY}
        slowed = library if self.libs[LIBRARY].instrumentation.sanitizer else set()
        unended = end_dropped(sc, played.records, slowed)
        if unended is not None:
            say(f"pico-upstream on {self.host.name} {self.host.width}: {sc.id}: the {unended.role} was stopped and is "
                f"held to all but its end: it runs slowed under {self.libs[LIBRARY].instrumentation.title}, heard the "
                f"{sc.fed_by} to its last message but the droppable one it ends on{dropped_at(unended)}")
        why = judge(sc, played.records, sc.bound_s, played.port, slowed) + self.reported(
            sc, played.records, library, self.work(sc, tag))
        return self.read(sc, tag, played, why, library)

    def script_attempt(self, case: ScriptCase, letter: str, tag: str) -> tuple[str, bool, str, list[Record]]:
        """One play of a script case with every program it starts built against the library `letter`
        names, read as `play_once` reads a scenario's: the script's own checks are the verdict."""
        exes = {}
        for proc in case.procs:
            built = self.build(proc.program, letter)
            if built.exe is None:
                return built.why, letter == LIBRARY and built.measured, built.said, []
            exes[proc.role] = built.exe
        played = self.played(case, exes, tag, self.told(case, {letter}))
        if played.unmeasured:
            return played.unmeasured, False, self.shown(case, tag, played), played.records
        why = played.findings + self.reported(case, played.records,
                                              {proc.role for proc in case.procs} if letter == LIBRARY else set(),
                                              self.work(case, tag))
        return self.read(case, tag, played, why, {proc.role for proc in case.procs} if letter == LIBRARY else set())

    def read(self, sc: Scenario | ScriptCase, tag: str, played: PlayResult, why: list[str],
             library: set[str]) -> tuple[str, bool, str, list[Record]]:
        """What `play_once` answers of a play whose checks found `why`, the library in the roles `library`. One of
        zenoh-pico alone whose session did not open is no failure of the scenario: it was not played (`unopened`);
        and one whose zenoh-pico peer ended at its open is none of the library's (`peer_unopened`)."""
        never = ""
        if why and not library:
            never = unopened(sc, played.records)
        elif why and isinstance(sc, Scenario):
            never = peer_unopened(sc, played.records, library)
        if never and self.host.name == "windows" and any(PROGRAMS[path].iface_lo for path in programs_of([sc])):
            never = f"{never}; one cause in its text: {_adapter_table()}"
        return (never or "; ".join(why), not never, self.shown(sc, tag, played) if why else "", played.records)

    def work(self, sc: Scenario | ScriptCase, tag: str) -> pathlib.Path:
        """The directory of one play, `tag`'s of the scenario: what its processes write lies in it."""
        return self.scratch / "runs" / sc.id.replace("/", "-") / tag

    def shown(self, sc: Scenario | ScriptCase, tag: str, played: PlayResult) -> str:
        """What the line of a play that is not a pass is read with (`diagnostics`), every output of the
        play kept whole first where the run keeps them (`--keep-output`), and what the kernel did to its sockets
        beside them (`sockets_of`). A copy that fails is said there and changes no verdict."""
        text = diagnostics(sc, tag, played.records, played.router_log)
        if self.keep is None:
            return text
        kept = self.keep / sc.id.replace("/", "-") / tag
        try:
            outputs = keep_output(self.work(sc, tag), kept)
            kept.mkdir(parents=True, exist_ok=True)
            (kept / SOCKETS_NAME).write_text(json.dumps(sockets_of(sc, tag, played), indent=2) + "\n", encoding="utf-8")
            said = f"{outputs} output(s) of this play kept whole in {kept}, and its sockets' counts in {SOCKETS_NAME}"
        except OSError as err:
            said = f"the outputs of this play could not be kept whole in {kept}: {err}"
        return "\n".join(part for part in (text, f"--- {said}") if part)

    def told(self, sc: Scenario | ScriptCase, letters: set[str]) -> dict[str, str]:
        """What the programs of a play built against the libraries `letters` name are told besides its
        addresses: what the library's instrumentation reads (`Instrumentation.told`), and nothing where
        none is built against it. A program built against zenoh-pico reads none of it. One with races of its
        own is told under ThreadSanitizer how they are read apart (`RACE_OPTIONS`). The directory the
        scenario's profiles are told to go to is made here."""
        if LIBRARY not in letters:
            return {}
        into = None if self.profiles is None else self.profiles / sc.id
        if into is not None:
            into.mkdir(parents=True, exist_ok=True)
        told = self.libs[LIBRARY].instrumentation.told(os.environ, into)
        return {name: said + RACE_OPTIONS for name, said in told.items()} if self.own_races(sc) else told

    def own_races(self, sc: Scenario | ScriptCase) -> tuple[OwnRace, ...]:
        """The races of the scenario's own programs, where the library is built under what reports one."""
        return races_of(sc) if self.libs[LIBRARY].instrumentation.sanitizer == "thread" else ()

    def played(self, sc: Scenario | ScriptCase, exes: dict[str, pathlib.Path], tag: str,
               told: dict[str, str] | None = None) -> PlayResult:
        """One play of the programs `exes`, in a sandbox or on this process's network, where the interface
        `lo` a program names is, on a host that has none, the adapter this host sends the group by, asked
        of the host now and never of the one that built the program."""
        work = self.work(sc, tag)
        work.mkdir(parents=True, exist_ok=True)
        for stale in race_logs(work):
            stale.unlink()
        if self.network.sandbox:
            return play_sandboxed(sc, exes, self.zenohd, work, self.group_batch, told)
        adapter = None
        named = sorted(path for path in programs_of([sc]) if PROGRAMS[path].iface_lo)
        if named and self.host.name == "windows":
            adapter = self.host.group_adapter()
            if adapter is None:
                return PlayResult(f"{', '.join(named)} names the interface lo, and this host has no adapter that is "
                                  f"up and sends {PICO_GROUP[0]} to name in its place", [], None, None)
        return play_at(sc, exes, self.zenohd, work, True, adapter, self.group_batch, self.network.addresses, told)

    def reported(self, sc: Scenario | ScriptCase, records: list[Record], roles: set[str],
                 work: pathlib.Path) -> list[str]:
        """What the library's instrumentation says against a play of the scenario whose processes of
        `roles` are built against it: a sanitizer's reports among what they printed, and, under coverage, no
        profile the play left, since what it ran would then be missing from the measurement unsaid. The
        reports of a program with races of its own lie in the play's directory `work`: those of its races are
        passed over with a line that counts them, and the others join what its process printed."""
        instrument = self.libs[LIBRARY].instrumentation
        if instrument.sanitizer:
            races = self.own_races(sc) if roles else ()
            findings, whole, passed = race_findings(work, races) if races else ([], "", 0)
            if passed:
                say(f"pico-upstream on {self.host.name} {self.host.width}: {sc.id}: {passed} report(s) of "
                    f"{instrument.title} passed over, each a race of the program's own (PROGRAM_OWN_RACES)")
            found = sanitizer_findings(records, roles) + findings
            for rec in [rec for rec in records if rec.role in roles][:1] if whole else []:
                rec.err = f"{rec.err}\n{whole}".strip("\n")
            return found
        if self.profiles is None or not roles:
            return []
        into = self.profiles / sc.id
        before, left = self.profiled.get(sc.id, set()), profiles_in(into)
        self.profiled[sc.id] = left
        return [] if left - before else [f"the library was built under {instrument.title} and the play left no profile "
                                         f"in {into}"]

    def raced(self, sc: Scenario, race: str) -> str:
        """The verdict of a scenario a race in its own program decides (`PROGRAM_RACES`), with no play of it: that
        its program builds against the library is no part of the race, so one that does not is read as a play of it
        would be, and one that does is NOT-JUDGED."""
        subject = self.libs[LIBRARY]
        built = self.build(sc.subject.program, LIBRARY)
        if built.exe is None:
            verdict = "FAIL" if built.measured else "NOT-MEASURED"
            self.line(sc, subject, f"{verdict}: {built.why}")
            if built.said:
                print(built.said, flush=True)
            return verdict
        self.line(sc, subject, f"NOT-JUDGED: its program builds against the library, and no play of it is a verdict: {race}")
        return "NOT-JUDGED"

    def scenario(self, sc: Scenario | ScriptCase, opened: list[Paired] | None = None) -> str | None:
        """PASS, FAIL, NOT-MEASURED or, for one its host is declared not to carry, NOT-CARRIED, or, for one a race in
        its own program decides, NOT-JUDGED (`raced`), for the scenario or script case on the library under test;
        under a line that is not a pass, the tails of what its processes printed. Where zenoh-pico leaves the library without a verdict (its peer did not open, `peer_unopened`, or
        the machine is one that cannot carry the scenario) it is read on the library on both sides (`own_play`). A script case
        that runs its programs under a host tool this host lacks measures nothing, on either library.
        A scenario judged on pairs (`pairs`), declared, one whose control failed its play, or one some machines
        cannot carry that the library alone failed (`carried_once`), plays the pairs that can decide it in its
        turn (`opening`); one they do not decide is put on `opened`, when one is given, for its caller to play
        on later, and has no verdict yet (None). A declared
        one is started only where the deadline leaves it those pairs (`reserve_s`), and one whose
        control does not build is read from that build first (`unbuilt_verdict`)."""
        reference, subject = self.libs[REFERENCE], self.libs[LIBRARY]
        tool = sc.tool if isinstance(sc, ScriptCase) else ()
        if tool and shutil.which(tool[0]) is None:
            self.line(sc, subject, f"NOT-MEASURED: it runs its programs under {tool[0]}, which this host does not have")
            return "NOT-MEASURED"
        if isinstance(sc, ScriptCase) and sc.certificates and shutil.which("openssl") is None:
            self.line(sc, subject, "NOT-MEASURED: it makes its certificates with openssl, which this host does not "
                                   "have on its PATH")
            return "NOT-MEASURED"
        if needs_tls(sc) and not subject.tls:
            self.line(sc, subject, "NOT-MEASURED: it needs the tls/ link, which the library's header does not state "
                                   "(ZEXT_FEATURE_LINK_TLS is not 1)")
            return "NOT-MEASURED"
        race = PROGRAM_RACES.get(sc.id)
        if race is not None:
            return self.raced(sc, race)
        uncarried = HOST_CANNOT_CARRY.get((self.host.name, sc.id))
        if uncarried is not None and not self.control:
            self.line(sc, subject, f"NOT-CARRIED: it is no scenario of this host, which cannot carry it, as the control "
                                   f"reads every night ({uncarried}); not played without the control")
            return "NOT-CARRIED"
        cause = MACHINE_CANNOT_CARRY.get(sc.id, "")
        uncontrolled = self.uncontrolled(sc)
        need, left = self.reserve_s(sc, bool(uncontrolled)), self.left_s()
        if left is not None and left < need:
            pairs = (f" (the {deciding_pairs(True)} alternate pairs that can decide it)"
                     if self.control and not uncontrolled and uncarried is not None else "")
            self.line(sc, subject, f"NOT-MEASURED: the run's deadline leaves {max(left, 0.0):.0f} s, less than the "
                                   f"{need:.0f} s its plays can take{pairs}")
            return "NOT-MEASURED"
        if cause:
            gives = machine_gives(socket_memory()["rmem_default"], wz_jobs.cpus(),
                                  os.getloadavg()[0] if hasattr(os, "getloadavg") else None)
            say(f"pico-upstream on {self.host.name} {self.host.width}: {sc.id}: {gives}")
        if cause and not self.control:
            return self.own_play(sc, "some machines cannot carry it with zenoh-pico, and this run has no control to say "
                                     "whether this one does")
        if self.control and uncontrolled:
            self.line(sc, reference, f"NOT-MEASURED: {uncontrolled}")
        elif self.control and uncarried is not None:
            unbuilt = self.unbuilt(sc, REFERENCE)
            if unbuilt is not None:
                return self.unbuilt_verdict(sc, uncarried, *unbuilt)
            return self.opening(Paired(sc, uncarried), opened)
        elif self.control:
            why, control_measured, shown = self.attempt(sc, {"subject": REFERENCE, "peer": REFERENCE}, "control")
            if why.startswith(UNOPENED) and not control_measured:
                return self.beside_unopened(sc, why, shown)
            if not why and cause:
                return self.carried_once(sc, cause, opened)
            if why and control_measured:
                # One failed play of the control does not say the host cannot carry it: the scenario is
                # judged on pairs, its control's play the first pair's.
                paired = Paired(sc, "", cause=cause)
                self.pair(paired, (why, shown))
                return self.opening(paired, opened)
            self.line(sc, reference, "PASS" if not why else f"FAIL: {why}")
            if why:
                # A play that measured nothing of zenoh-pico (a program that does not build, a router that
                # did not come up) is no sample of the host's rate.
                self.line(sc, subject, f"NOT-MEASURED: the control did not pass, so the host cannot carry it ({why}); "
                                       "HOST_CANNOT_CARRY does not declare it")
                print(shown, flush=True)
                return "NOT-MEASURED"
        why, measured, shown = self.attempt(sc, {"subject": LIBRARY, "peer": REFERENCE}, "subject")
        if not why:
            self.line(sc, subject, "PASS")
            return "PASS"
        if why.startswith(PEER_UNOPENED) and not measured:
            return self.own_play(sc, why, shown)
        verdict = "NOT-MEASURED" if not measured else "FAIL"
        self.line(sc, subject, f"{verdict}: {why}")
        print(shown, flush=True)
        return verdict

    def carried_once(self, sc: Scenario | ScriptCase, cause: str, opened: list[Paired] | None) -> str | None:
        """The library's play of a scenario some machines cannot carry (`cause`) whose control passed its own.
        One the library fails is the first pair of the scenario's pairs (`Paired.alone`): what the cause loses,
        zenoh-pico in the library's place loses on other plays, and one play does not say which lost more."""
        reference, subject = self.libs[REFERENCE], self.libs[LIBRARY]
        why, measured, shown = self.attempt(sc, {"subject": LIBRARY, "peer": REFERENCE}, "subject")
        if why and measured:
            paired = Paired(sc, "", cause=cause, alone=True, last_library=why, shown_library=shown)
            paired.add(True, False)
            return self.opening(paired, opened)
        self.line(sc, reference, "PASS")
        if why.startswith(PEER_UNOPENED):
            return self.own_play(sc, why, shown)
        self.line(sc, subject, f"NOT-MEASURED: {why}" if why else "PASS")
        if why:
            print(shown, flush=True)
        return "NOT-MEASURED" if why else "PASS"

    def own_play(self, sc: Scenario, said: str, shown: str = "", carried: bool = True) -> str:
        """The verdict of a scenario zenoh-pico leaves the library without one on this machine (`said`): it is played
        with the library on both its sides, whose programs then need nothing of zenoh-pico's here. One play that
        passes PASSes. One that fails FAILs where the control opened its session here, or none was asked to
        (`carried`), and is NOT-MEASURED where it did not, since the machine may be why. Of a scenario some machines
        cannot carry one failure is no verdict: its plays go on until its failure rate is read (HOST_CARRIES against
        HOST_CANNOT) or `SEQUENTIAL_PAIRS` are played or the run's deadline leaves no time for one, and a rate
        that is not a carrying host's is NOT-MEASURED, as the cause loses a play of the library's as it does one of
        zenoh-pico's and nothing here tells the two apart."""
        cause = MACHINE_CANNOT_CARRY.get(sc.id, "")
        need = plays_bound(sc, self.network.sandbox, False)
        rate = sequential_rates.RateTest(HOST_CARRIES, HOST_CANNOT)
        plays, failed, last, stopped = 0, 0, "", ""
        both = "with the library on both its sides"
        while rate.verdict() is None:
            left = self.left_s()
            if left is not None and left < need:
                stopped = (f"the run's deadline left {max(left, 0.0):.0f} s, less than the {need:.0f} s a play "
                           "can take")
                break
            if plays >= SEQUENTIAL_PAIRS:
                stopped = f"at the cap of {SEQUENTIAL_PAIRS} plays"
                break
            why, measured, printed = self.attempt(sc, {"subject": LIBRARY, "peer": LIBRARY}, f"own-{plays + 1}")
            if why and not measured:
                stopped = why
                break
            plays, failed = plays + 1, failed + bool(why)
            rate.add(bool(why))
            if why:
                last, shown = why, printed or shown
            if not cause or not failed:
                break
        counts = f"{both} it failed {failed} of {plays} play(s)" + (f"; the last: {last}" if last else "")
        if stopped:
            verdict, why = "NOT-MEASURED", f"{counts}; its plays stopped: {stopped}"
        elif not failed or rate.verdict() == sequential_rates.H0:
            verdict, why = "PASS", counts if failed else f"it passes {both}"
        elif cause:
            verdict, why = "NOT-MEASURED", f"{counts}, and some machines cannot carry it ({cause})"
        elif carried:
            verdict, why = "FAIL", counts
        else:
            verdict, why = "NOT-MEASURED", f"{counts}; and no play of zenoh-pico says whether this machine carries it"
        self.line(sc, self.libs[LIBRARY], f"{verdict}: {why} ({said})")
        if verdict != "PASS" and shown:
            print(shown, flush=True)
        return verdict

    def beside_unopened(self, sc: Scenario | ScriptCase, control: str, control_shown: str) -> str:
        """The verdict of a scenario whose control did not open its session (`control`), so nothing says whether
        this machine carries it: the library's own play is read alone. One that passes PASSes. One whose peer did
        not open either, or that fails a scenario some machines cannot carry, is read on the library on both sides
        (`own_play`); any other that fails is NOT-MEASURED, since the machine may be why."""
        reference, subject = self.libs[REFERENCE], self.libs[LIBRARY]
        self.line(sc, reference, f"NOT-MEASURED: {control}")
        why, measured, shown = self.attempt(sc, {"subject": LIBRARY, "peer": REFERENCE}, "subject")
        if not why:
            self.line(sc, subject, "PASS")
            return "PASS"
        if why.startswith(PEER_UNOPENED) or (measured and sc.id in MACHINE_CANNOT_CARRY):
            return self.own_play(sc, why, shown or control_shown, carried=False)
        self.line(sc, subject, f"NOT-MEASURED: {why}" + ("; and no play of zenoh-pico says whether this machine carries "
                                                         "the scenario" if measured else ""))
        for said in (control_shown, shown):
            if said:
                print(said, flush=True)
        return "NOT-MEASURED"

    def unbuilt(self, sc: Scenario | ScriptCase, letter: str) -> tuple[str, Built] | None:
        """The first program of the scenario, in the order a play builds them, that does not build
        against the library `letter` names, with its build; None when each builds."""
        paths = sc.programs if isinstance(sc, ScriptCase) else [proc.program for _, proc in order_of(sc)]
        for path in paths:
            built = self.build(path, letter)
            if built.exe is None:
                return path, built
        return None

    def unbuilt_verdict(self, sc: Scenario | ScriptCase, uncarried: str, path: str, built: Built) -> str:
        """The verdict of a declared scenario whose control does not build `path`, with no play: a
        build is the same on every play, so pairs would read it again and again, and the library's
        play needs zenoh-pico's own build of each peer. A program the host's compiler is declared to
        refuse (`HOST_CANNOT_COMPILE`) is NOT-CARRIED as declared; any other build that fails is
        NOT-MEASURED with its reason, as it is not what the declaration gives."""
        reference, subject = self.libs[REFERENCE], self.libs[LIBRARY]
        self.line(sc, reference, f"FAIL: {built.why}")
        if built.measured and path in HOST_CANNOT_COMPILE.get(self.host.name, frozenset()):
            verdict, why = "NOT-CARRIED", (f"zenoh-pico's own {path} does not build on this host, as declared "
                                          f"({uncarried}), so neither library plays it")
        else:
            verdict, why = "NOT-MEASURED", (f"the control cannot be built ({built.why}), and HOST_CANNOT_COMPILE "
                                            f"does not name {path} for this host")
        self.line(sc, subject, f"{verdict}: {why}")
        if built.said:
            print(built.said, flush=True)
        return verdict

    def pair(self, paired: Paired, control: tuple[str, str] | None = None) -> None:
        """One more pair of plays of a scenario judged on pairs, the control's and then the library's,
        added to every test; `control` is the control's play already made (why it is not a pass and
        what it printed), the first pair's of a scenario no row declares. A control's play that measured
        nothing is no sample of a rate and leaves the library unplayed, and a library's play whose peer did not open
        is none either; any other library's play that measured nothing ends the sampling."""
        n = paired.played + 1
        sc = paired.sc
        if control is None:
            control_why, control_measured, control_shown = self.attempt(sc, {"subject": REFERENCE, "peer": REFERENCE},
                                                                        f"control-{n}")
            if control_why and not control_measured:
                paired.unread, paired.last_unread = paired.unread + 1, control_why
                paired.shown_control = paired.shown_control or control_shown
                return
        else:
            control_why, control_shown = control
        why, measured, shown = self.attempt(sc, {"subject": LIBRARY, "peer": REFERENCE}, f"subject-{n}")
        if why.startswith(PEER_UNOPENED) and not measured:
            paired.unread, paired.last_unread = paired.unread + 1, why
            paired.shown_library = paired.shown_library or shown
            return
        if why and not measured:
            paired.unmeasured, paired.shown_library = why, shown
            if control_why:
                paired.last_control, paired.shown_control = control_why, control_shown
            return
        if control_why:
            paired.last_control, paired.shown_control = control_why, control_shown
        if why:
            paired.last_library, paired.shown_library = why, shown
        paired.add(bool(why), bool(control_why))

    def opening(self, paired: Paired, opened: list[Paired] | None) -> str | None:
        """A scenario judged on pairs in its turn: pairs until it is decided or the fewest that can
        decide it are played (`deciding_pairs`; as many of one the library alone failed first, which may take
        more to decide), each started only where the run's deadline leaves a pair's plays; then its verdict,
        or, undecided with `opened` given and its pairs not stopped by the deadline, a place on `opened` and no
        verdict yet (None), said: the further pairs of a long scenario print nothing for many minutes, and a run
        cut in them would not say what it was at."""
        fewest = deciding_pairs(paired.declared)
        what = "of its turn" if paired.alone else "that can decide it"
        need = self.pair_need_s(paired)
        while not paired.decided() and paired.played < fewest:
            left = self.left_s()
            if left is not None and left < need:
                paired.stopped = (f"after {paired.played} of the {fewest} {what}: the run's deadline "
                                  f"left {max(left, 0.0):.0f} s, less than the {need:.0f} s a pair can take")
                break
            self.pair(paired)
        if opened is None or paired.decided() or paired.stopped:
            return self.pairs(paired, 1)
        opened.append(paired)
        say(f"pico-upstream on {self.host.name} {self.host.width}: {paired.sc.id}: no verdict yet, {paired.counts()}; "
            f"further pairs play after every other scenario, up to {SEQUENTIAL_PAIRS} in all")
        return None

    def pairs(self, paired: Paired, share: int) -> str:
        """The verdict of a scenario judged on pairs, on a run with the control: pairs are played until
        its tests decide it (`Paired.decided`), `SEQUENTIAL_PAIRS` are played (the cap), or the
        scenario's share of the time the run's deadline leaves (one part in `share`) is less than a
        pair's plays can take, so the cap a run reaches is fitted to its deadline. What stopped the
        pairs before a verdict is said with the counts (`Paired.stopped`)."""
        need = self.pair_need_s(paired)
        left = self.left_s()
        share_s = None if left is None else max(left, 0.0) / max(share, 1)
        while not paired.decided() and not paired.stopped:
            if paired.played >= SEQUENTIAL_PAIRS:
                paired.stopped = f"at the cap of {SEQUENTIAL_PAIRS} pairs"
                break
            if share_s is not None and left is not None and share_s - (left - self.left_s()) < need:
                paired.stopped = (f"after {paired.played}: its share of the time the run's deadline left was less "
                                  f"than the {need:.0f} s a pair can take")
                break
            self.pair(paired)
        return self.paired_verdict(paired)

    def paired_verdict(self, paired: Paired) -> str:
        """The lines and the verdict of a scenario judged on pairs, from what its tests read: the
        library failing more often FAILs. Declared: else the control failing at a carrying host's rate
        FAILs the row; else the control failing at the rate of a host that does not carry it is
        NOT-CARRIED. One the library alone failed first is `alone_verdict`'s. Undeclared
        (`undeclared_verdict`): the control failing at a carrying host's rate leaves the library to its own
        rate, and at the rate of a host that does not carry it the scenario is NOT-MEASURED. Else
        NOT-MEASURED, with the counts and what stopped the pairs. A scenario some machines cannot carry that
        zenoh-pico leaves without a verdict so is read on the library on both its sides (`own_play`)."""
        reference, subject = self.libs[REFERENCE], self.libs[LIBRARY]
        sc, counts = paired.sc, paired.counts()
        if paired.pairs:
            self.line(sc, reference, f"FAIL: it failed {paired.control_failed} of {paired.pairs} plays; the last: "
                                     f"{paired.last_control}" if paired.control_failed
                      else f"PASS: it passed {paired.pairs} of {paired.pairs} plays")
        elif paired.last_control:
            self.line(sc, reference, f"FAIL: {paired.last_control}")
        rates, host = paired.rates.verdict(), paired.host.verdict()
        if paired.unmeasured:
            verdict, why = "NOT-MEASURED", paired.unmeasured + (f" ({counts} before)" if paired.pairs else "")
        elif rates == sequential_rates.H1:
            verdict, why = "FAIL", (f"the library fails it more often than zenoh-pico in its place on this host "
                                    f"({counts}); the last: {paired.last_library}")
        elif paired.alone:
            verdict, why = self.alone_verdict(paired)
        elif not paired.declared:
            verdict, why = self.undeclared_verdict(paired)
        elif host == sequential_rates.H0:
            verdict, why = "FAIL", (f"HOST_CANNOT_CARRY declares that this host cannot carry it ({paired.uncarried}), "
                                    f"and zenoh-pico in the library's place fails it at {HOST_CARRIES:.0%} or less "
                                    f"({counts}), so the declaration is to be dropped")
        elif host == sequential_rates.H1:
            verdict, why = "NOT-CARRIED", (f"zenoh-pico in the library's place fails it at {HOST_CANNOT:.0%} or more "
                                           f"on this host, as declared ({paired.uncarried}); {paired.undecided()}; "
                                           + ("the library fails it no more often" if rates == sequential_rates.H0
                                              else "whether the library fails it more often is not decided"))
        else:
            verdict, why = "NOT-MEASURED", f"whether this host carries it is not decided ({paired.undecided()})"
        shown = paired.shown_library or paired.shown_control
        if paired.cause and verdict == "NOT-MEASURED" and not paired.unmeasured:
            return self.own_play(sc, why, shown)
        self.line(sc, subject, f"{verdict}: {why}")
        if shown:
            print(shown, flush=True)
        return verdict

    @staticmethod
    def alone_verdict(paired: Paired) -> tuple[str, str]:
        """The verdict of a scenario some machines cannot carry whose first play the library alone failed, the
        library not read to fail it more often than zenoh-pico: NOT-MEASURED, whether it is read to fail it no
        more often or neither, with the counts and what stopped the pairs."""
        declared = f"MACHINE_CANNOT_CARRY declares it of some machines ({paired.cause})"
        if paired.rates.verdict() == sequential_rates.H0:
            return "NOT-MEASURED", (f"the library fails it no more often than zenoh-pico in its place on this machine "
                                   f"({paired.counts()}; the library's last: {paired.last_library}); {declared}")
        return "NOT-MEASURED", (f"whether the library fails it more often than zenoh-pico in its place is not decided "
                                f"({paired.undecided()}; the library's last: {paired.last_library}); {declared}")

    @staticmethod
    def undeclared_verdict(paired: Paired) -> tuple[str, str]:
        """The verdict of a scenario no row of the host declares whose control failed its play, the library
        not failing it more often: with the control failing at a carrying host's rate, the library PASSes
        failing at that rate too and FAILs at the rate of a host that does not carry it; with the control
        failing at the rate of a host that does not carry it, NOT-MEASURED, with the counts a row would be read
        from, or, where some machines are declared not to (`Paired.cause`), that this is one of them; else
        NOT-MEASURED, not decided."""
        H0, H1 = sequential_rates.H0, sequential_rates.H1
        host, library, rates = paired.host.verdict(), paired.library.verdict(), paired.rates.verdict()
        undeclared = (f"MACHINE_CANNOT_CARRY declares it of some machines ({paired.cause})" if paired.cause
                      else "HOST_CANNOT_CARRY does not declare it")
        more = ("the library fails it no more often" if rates == H0
                else "whether the library fails it more often is not decided")
        if host == H0 and library == H0:
            return "PASS", (f"zenoh-pico in its place failed it, at {HOST_CARRIES:.0%} or less on this host, and the "
                            f"library fails it at that rate too ({paired.counts()})")
        if host == H0 and library == H1:
            return "FAIL", (f"the library fails it at {HOST_CANNOT:.0%} or more where zenoh-pico in its place fails "
                            f"it at {HOST_CARRIES:.0%} or less on this host ({paired.counts()}); the last: "
                            f"{paired.last_library}")
        if host == H1 and paired.cause:
            return "NOT-MEASURED", (f"zenoh-pico in the library's place fails it at {HOST_CANNOT:.0%} or more on this "
                                   f"machine ({paired.undecided()}; the last: {paired.last_control}), one of those "
                                   f"that cannot carry it ({paired.cause}); {more}")
        if host == H1:
            return "NOT-MEASURED", (f"the control did not pass: zenoh-pico in the library's place fails it at "
                                    f"{HOST_CANNOT:.0%} or more on this host ({paired.undecided()}; the last: "
                                    f"{paired.last_control}), so the host cannot carry it, and {undeclared}; {more}")
        return "NOT-MEASURED", (f"the control did not pass, and whether this host carries it is not decided "
                                f"({paired.undecided()}; the control's last: {paired.last_control}); {undeclared}")

    def reserve_s(self, sc: Scenario | ScriptCase, uncontrolled: bool) -> float:
        """The time a scenario is started only where the deadline leaves it: its plays' (`need_s`), or,
        for one its host is declared not to carry, on a run with the control, the pairs that can decide
        it (`deciding_pairs`)."""
        need = self.need_s(sc, uncontrolled)
        if self.control and not uncontrolled and (self.host.name, sc.id) in HOST_CANNOT_CARRY:
            return need * deciding_pairs(True)
        return need

    def pair_need_s(self, paired: Paired) -> float:
        """The time a further pair is begun only where the deadline leaves it: the pair's, and, of a scenario some
        machines cannot carry, a play's of the library on both its sides besides, on which its verdict may rest."""
        return self.need_s(paired.sc, False) + (plays_bound(paired.sc, self.network.sandbox, False) if paired.cause else 0.0)

    def need_s(self, sc: Scenario | ScriptCase, uncontrolled: bool) -> float:
        """The longest the plays of a scenario can take on this run (`plays_bound`): the library's, and the
        control's where the run plays it."""
        return plays_bound(sc, self.network.sandbox, self.control and not uncontrolled)

    def left_s(self) -> float | None:
        """The seconds the run's deadline leaves (None: the run has none)."""
        return None if self.until is None else self.until - self.clock.wall()

    def uncontrolled(self, sc: Scenario | ScriptCase) -> str:
        """Why the control does not play a scenario that needs the tls/ link (empty when it does): zenoh-pico
        built as the same build has none on this host. The library is then judged by the scenario's own
        checks alone, its peers zenoh-pico's programs that need no tls/ link."""
        if not needs_tls(sc) or self.libs[REFERENCE].tls:
            return ""
        why = ("zenoh-pico's TLS stream is POSIX sockets only, which its Windows port has not "
               "(`vendor/zenoh-pico/src/link/transport/upper/tls_stream.c` @ `#include <sys/socket.h>`)"
               if self.host.name == "windows" else "its config.h states Z_FEATURE_LINK_TLS 0")
        return (f"it needs the tls/ link, and zenoh-pico built as the same build has none here ({why}); the library "
                "is judged without a control")

    def tally(self, scenarios: list[Scenario | ScriptCase]) -> dict[str, int]:
        """How many of the scenarios pass, fail, are not measured, are not carried by this host as
        declared and are judged by no play, on the library under test, played in the order `by_need` gives. A scenario judged
        on pairs (`pairs`) plays the pairs that can decide it in that order (`opening`) and the further
        pairs that decide it after every other scenario, each in an even share of the time the deadline
        leaves."""
        tally = dict.fromkeys(VERDICTS, 0)
        opened: list[Paired] = []
        for sc in self.by_need(scenarios):
            began = time.monotonic()
            verdict = self.scenario(sc, opened)
            self.took(sc, "its turn", began)
            if verdict is not None:
                tally[verdict] += 1
        for i, paired in enumerate(opened):
            began = time.monotonic()
            tally[self.pairs(paired, len(opened) - i)] += 1
            self.took(paired.sc, "its further pairs", began)
        return tally

    def took(self, sc: Scenario | ScriptCase, what: str, began: float) -> None:
        """The line of how many seconds a part of a scenario's plays took (`what`, begun at the
        monotonic `began`), its builds and every play of both libraries in it: a run's log says where
        its time went, by which a caller splits the scenarios across runs. Not a verdict line, whose
        shape (`line`) names a library."""
        say(f"pico-upstream on {self.host.name} {self.host.width}: {sc.id}: {what} took "
            f"{time.monotonic() - began:.1f} s")

    def timed(self, sc: Scenario | ScriptCase, plays: int, bound_s: float) -> bool:
        """`plays` plays of the scenario or script case held to `bound_s` in the place of its own bound, the control's
        (zenoh-pico in both roles) and the library's in turn, the library's alone without the control,
        each read against its own bound (`timed_as`): a TIMED line per play, the tails of what a play
        that did not end within its bound printed, and a line per library with the counts. No play is
        a verdict on the library, and none is ended by what its other process did (`Scenario.fed_by`), since
        when a process ends is what is asked. A play the run's deadline leaves no time for is not started, nor any
        after it. Whether every play was played and measured something."""
        long = replace(sc, bound_s=bound_s, **({} if isinstance(sc, ScriptCase) else {"fed_by": None}))
        sides = ([("control", {"subject": REFERENCE, "peer": REFERENCE}, REFERENCE)] if self.control else []) \
            + [("subject", {"subject": LIBRARY, "peer": REFERENCE}, LIBRARY)]
        counts = {letter: dict.fromkeys(TIMED_WORDS, 0) for _, _, letter in sides}
        latest_of: dict[str, list[float]] = {letter: [] for _, _, letter in sides}
        need = self.need_s(long, True)
        whole = True
        for n in range(1, plays + 1):
            for word, letters, letter in sides:
                left = self.left_s()
                if left is not None and left < need:
                    self.line(sc, self.libs[letter], f"TIMED: play {n} and those after it not started: the run's "
                                                     f"deadline leaves {max(left, 0.0):.0f} s, less than the "
                                                     f"{need:.0f} s a play can take")
                    whole = False
                    break
                why, measured, shown, records = self.play_once(long, letters, f"timed-{word}-{n}")
                word_as, latest = timed_as(sc, records, why, measured)
                counts[letter][word_as] += 1
                if latest is not None and word_as in (TIMED_WITHIN, TIMED_LATE):
                    latest_of[letter].append(latest)
                whole = whole and measured
                self.line(sc, self.libs[letter], f"TIMED: play {n}: {word_as}{ends_of(records)}"
                                                 + (f" ({why})" if why else ""))
                if word_as != TIMED_WITHIN and shown:
                    print(shown, flush=True)
            if not whole and self.left_s() is not None and self.left_s() < need:
                break
        for _, _, letter in sides:
            c, ended = counts[letter], latest_of[letter]
            self.line(sc, self.libs[letter],
                      f"TIMED: {sum(c.values())} play(s) held to {bound_s:.0f} s against its own {sc.bound_s:.0f} s: "
                      f"{c[TIMED_WITHIN]} ended within its bound, {c[TIMED_LATE]} ended late, "
                      f"{c[TIMED_STALLED]} did not end within {bound_s:.0f} s, {c[TIMED_FAILED]} ended failing, "
                      f"{c[TIMED_UNMEASURED]} measured nothing"
                      + (f"; the ends of those that ended passing, {min(ended):.1f} s to {max(ended):.1f} s"
                         if ended else ""))
        return whole

    def by_need(self, scenarios: list[Scenario | ScriptCase]) -> list[Scenario | ScriptCase]:
        """The scenarios in the order they play: the longest their plays can take first (`reserve_s`),
        the table's order among equals. A scenario starts only where the deadline leaves it that long,
        and its plays take far less: played last, a long one is refused a time the short ones before
        it did not use; played first, it is reserved while the run is young, so the run needs its
        plays' own time and the shortest reservation after them."""
        return sorted(scenarios, key=lambda sc: -self.reserve_s(sc, bool(self.uncontrolled(sc))))


def cmd_run(args: argparse.Namespace, run: Callable[[str, dict[str, str]], int] = run_provider) -> int:
    sets = [s for s in args.sets.split(",") if s] if args.sets else None
    only = [s for s in args.only.split(",") if s] if args.only else None
    arguments_checked(args, "windows" if args.package or sys.platform == "win32" else "linux")
    if getattr(args, "build_into", None):
        return cmd_build(args, sets, run)
    if getattr(args, "materials", False):
        return cmd_materials(args, sets)
    if getattr(args, "prebuilt", None):
        return cmd_replay(args, sets, only, run)
    host_name = "windows" if args.package or sys.platform == "win32" else "linux"
    instrument = instrumentation_asked(args)
    if args.package and sys.platform != "win32":
        raise Refusal("a package is run on a Windows host: its programs are compiled with MSVC's cl")
    if host_name == "windows":
        refusal = windows_run_refusal(args, instrument)
        if refusal:
            raise Refusal(refusal)
    network = network_of(args, host_name)
    provisions = Provisions(pathlib.Path(args.zenohd) if args.zenohd else None,
                            pathlib.Path(args.mbedtls) if args.mbedtls else None,
                            None if host_name == "windows" else run)
    provisions.configuration()
    zenohd = provisions.router()
    if not zenohd.is_file():
        raise Refusal(f"no zenohd at {zenohd}")
    # A process the run stopped can hold its log a moment longer on Windows; what is left is a
    # temporary directory's, not a verdict.
    with tempfile.TemporaryDirectory(prefix="pico-upstream-", ignore_cleanup_errors=True) as tmp:
        scratch = pathlib.Path(tmp)
        if args.package:
            subject, features, arch = package_library(pathlib.Path(args.package), scratch)
            target = pwp.ARCHES[arch][0]
            host = Windows(pwp.ARCHES[arch][1], arch)
        elif host_name == "windows":
            target = host_triple()
            arch = pwp.arch_of_target(target)
            host = Windows(pwp.ARCHES[arch][1], arch)
            subject, features = windows_host_library(args.host_library, scratch, instrument, host)
        else:
            host = Linux()
            target = host_triple()
            subject, features = host_library(args.host_library, scratch, instrument)
        say_instrumentation(host, subject)
        scenarios = played_part(args, host, subject, arm_scenarios(host, subject, sets, only))
        refusal = timing_refusal(args, scenarios)
        if refusal:
            raise Refusal(refusal)
        say_arm(host, subject, network, len(scenarios))
        # A host that cannot compile judges nothing: each scenario is not measured, nothing is built.
        missing = host.compiler_missing(scratch, any(PROGRAMS[p].cxx for p in programs_of(scenarios)))
        if missing is not None:
            tally = unmeasured_all(host, subject, scenarios, missing)
            say_tally(host, subject, scenarios, tally, args.no_control)
            return run_status(tally, len(scenarios))
        values = library_values(subject)
        reference = prepared_reference(host, subject, features, target, scratch, values, provisions.tls, scenarios)
        runner = Runner(host, subject, reference, zenohd, scratch, not args.no_control, network,
                        library_group_batch(wz_config.load_decl(), values), args.until, keep=output_kept(args))
        return judged(args, runner, host, subject, scenarios)


def instrumentation_asked(args: argparse.Namespace) -> Instrumentation:
    """What the arguments of a run or a build ask its library to be built under (`arguments_refused` holds
    them to one)."""
    level = getattr(args, "coverage", None)
    if level:
        return Instrumentation.with_coverage(level)
    return Instrumentation.of_word(getattr(args, "sanitizer", None) or "")


def profiles_asked(args: argparse.Namespace, instrument: Instrumentation) -> pathlib.Path | None:
    """Where the plays of a tree built under `instrument` write their coverage profiles (`--profiles`; None of
    a tree under no coverage). Refused where a tree under coverage is given no place, whose plays would
    measure nothing anyone reads, and where any other is given one, which nothing would write into; where
    the path holds a `%`, which the profile runtime reads as a pattern of its own; and with `--measure`,
    since what counts its own regions is not what the library takes."""
    given = getattr(args, "profiles", None)
    if not instrument.coverage:
        if given:
            raise Refusal(f"the tree was built under {instrument.title or 'no instrumentation'}, so no play of it writes "
                          "a coverage profile into --profiles; build it with --coverage")
        return None
    if not given:
        raise Refusal(f"the tree was built under {instrument.title}: --profiles names the directory its plays write "
                      "their profiles into")
    if getattr(args, "measure", None) is not None:
        raise Refusal(f"--measure times the library's plays, and a library under {instrument.title} counts its own "
                      "regions as it runs; time a tree built without it")
    place = pathlib.Path(given).resolve()
    if "%" in str(place):
        raise Refusal(f"--profiles {place} holds a %, which the profile runtime reads as a pattern of its own")
    return place


def profiles_refusal(profiles: pathlib.Path | None, scenarios: list[Scenario | ScriptCase]) -> str | None:
    """Why the scenarios' plays may not write their profiles into `profiles` (None where they may): the
    directory of one of them holds profiles already, which a reader would merge with this run's."""
    held = [sc.id for sc in scenarios if profiles is not None and profiles_in(profiles / sc.id)]
    if not held:
        return None
    return (f"{profiles} holds profiles of {', '.join(held[:3])}" + (f" and {len(held) - 3} more" if len(held) > 3 else "")
            + " already, which would be read with this run's; name a directory without them")


def profiles_in(directory: pathlib.Path) -> set[str]:
    """The names of the coverage profiles in `directory`; none where it is not there."""
    return {path.name for path in directory.glob(f"*{PROFILE_SUFFIX}")}


def say_instrumentation(host, subject: Library) -> None:
    """What the run's library was instrumented with, in the words its log is told by (`INSTRUMENTED_RE`)."""
    if subject.instrumentation:
        programs = " and the programs built against it run" if subject.instrumentation.sanitizer else " runs"
        say(f"pico-upstream on {host.name} {host.width}: {subject.label}{programs} under "
            f"{subject.instrumentation.title}; zenoh-pico and its programs under none")


def arm_scenarios(host, subject: Library, sets: list[str] | None,
                  only: list[str] | None) -> list[Scenario | ScriptCase]:
    """The scenarios of the sets and ids asked that a run on `subject` plays: those of its threading
    arm (`selected`) less those its header leaves a program of to the stub of its gate
    (`played_by_header`), each of which is said."""
    scenarios, gated = played_by_header(selected(host.name, sets, only, subject.multi), subject.on)
    for sc, needs in gated:
        say(f"pico-upstream on {host.name} {host.width}: {sc.id} on {subject.label}: not played: its gate "
            f"needs {', '.join(needs)}, and the library's header states otherwise")
    return scenarios


def say_arm(host, subject: Library, network: Network, played: int) -> None:
    say(f"pico-upstream on {host.name} {host.width}: {subject.label} is zenoh-pico's "
        f"{ARM_WORDS[subject.multi]} arm; {played} scenario(s) of that arm play")
    say(f"pico-upstream on {host.name} {host.width}: the scenarios play "
        + ("each in a network namespace of its own" if network.sandbox
           else "on this process's network, each at ports and multicast groups of its own"
           + (f" from {network.addresses.ports[0]} to {network.addresses.ports[1]}" if network.addresses.ports else "")
           + (f" in {network.addresses.groups}" if network.addresses.groups != ANY_ADDRESSES.groups else "")
           + (f" ({network.why})" if network.why else "")))


def prepared_reference(host, subject: Library, features: list[str], target: str, scratch: pathlib.Path,
                       values: dict[str, int], tls: Callable[[], pathlib.Path],
                       scenarios: list[Scenario | ScriptCase]) -> Library:
    """The control of `subject`: zenoh-pico built as the same build (`reference_library`) at the
    numbers of the library's own value switches `values`, so a script that sends past zenoh-pico's
    CMake defaults plays on two builds that both rejoin it or neither; refused in the other threading
    arm. Beside `subject`, the Mbed TLS crypto library where a program of the scenarios calls Mbed TLS
    itself (`provide_crypto`)."""
    reference = reference_library(host, features, target, scratch, values, tls)
    if reference.multi != subject.multi:
        raise Refusal(f"zenoh-pico built as the same build is its {ARM_WORDS[reference.multi]} arm, and the "
                      f"library its {ARM_WORDS[subject.multi]} one")
    if any(PROGRAMS[proc.program].crypto for sc in scenarios if isinstance(sc, Scenario)
           for _, proc in order_of(sc)):
        provide_crypto(subject, lambda: vendored_crypto(host, scratch), f"{host.name} {host.width}")
    return reference


def output_kept(args: argparse.Namespace) -> pathlib.Path | None:
    """Where the run keeps every output of a play that is not a pass (`--keep-output`; None: nowhere)."""
    keep = getattr(args, "keep_output", None)
    return pathlib.Path(keep) if keep else None


def judged(args: argparse.Namespace, runner: Runner, host, subject: Library,
           scenarios: list[Scenario | ScriptCase]) -> int:
    """The run's exit status: the timing diagnosis's (`--measure`), else the tally's (`run_status`)."""
    if getattr(args, "measure", None) is not None:
        timed = [runner.timed(sc, args.measure, args.measure_bound) for sc in scenarios]
        return 0 if all(timed) else 1
    tally = runner.tally(scenarios)
    say_tally(host, subject, scenarios, tally, args.no_control)
    return run_status(tally, len(scenarios))


# ---------------------------------------------------------------------------
# Built once, played in parts
# ---------------------------------------------------------------------------

PREBUILT_SCHEMA = "pico-upstream-prebuilt/4"
PREBUILT_MANIFEST = "manifest.json"
PREBUILT_HOST = ("on a Windows host a tree built once is of a package (--package ZIP --build-into DIR), which a "
                 "Windows package build makes, and on Linux of a profile's library (--host-library PROFILE --build-into "
                 "DIR)")
# The tools a tree built once is made with, besides the source: each one's own words of what it is.
TOOLCHAIN_COMMANDS = (("rustc", ("rustc", "-vV")), ("cargo", ("cargo", "-V")), ("cc", ("cc", "--version")),
                      ("c++", ("c++", "--version")), ("cmake", ("cmake", "--version")))


def builds_of(scenarios: list[Scenario | ScriptCase]) -> list[tuple[str, str]]:
    """Every build a run of the scenarios with the control asks for (`Builder.build`), by program and
    library letter: a scenario's subject and its peer, and a script case's programs, each against the library and
    zenoh-pico: a scenario is played by the library beside zenoh-pico's peer, by zenoh-pico alone, and by the
    library alone where zenoh-pico leaves it without a verdict (`Runner.own_play`)."""
    keys: set[tuple[str, str]] = set()
    for sc in scenarios:
        keys |= {(path, letter) for path in programs_of([sc]) for letter in (LIBRARY, REFERENCE)}
    return sorted(keys)


def toolchain_of(instrument: Instrumentation,
                 commands: tuple[tuple[str, tuple[str, ...]], ...] = TOOLCHAIN_COMMANDS) -> dict[str, str]:
    """What each tool a tree is built with says it is (`TOOLCHAIN_COMMANDS`), run from `crates/`, where
    the toolchain file picks rustc and cargo, or as the library under `instrument` is built
    (`library_toolchain`); `absent` for a tool this host does not have. What a tool writes on its standard
    error is of the run it was started in (a jobserver it was not handed) and not of the tool, so it is
    said of one that fails alone."""
    env = {**os.environ, **library_toolchain(instrument)}
    said: dict[str, str] = {}
    for name, cmd in commands:
        try:
            done = subprocess.run(list(cmd), cwd=CRATES, env=env, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                                  encoding="utf-8", errors="replace")
        except FileNotFoundError:
            said[name] = "absent"
            continue
        said[name] = (done.stdout.strip() if done.returncode == 0
                      else f"exit {done.returncode}: {(done.stdout + done.stderr).strip()}")
    return said


def profile_inputs(profile: str) -> dict[str, str]:
    """What names the profile `--host-library` gives in a tree built once: its name, and for one kept
    outside this tree the digest of its file, which no checkout holds."""
    given = profile_input.given(profile_input.option_of(profile), profile)
    return {"name": given.id} | ({} if given.registered else {"sha256": given.sha256})


def build_inputs(profile: dict[str, str], instrument: Instrumentation) -> dict:
    """What a tree built once is a build of: the checkout (`tree_root.identity`: HEAD's tree, each
    change against it and each untracked file git does not ignore, every submodule the same, and not
    the path), the profile (`profile_inputs`), what it is built under with the flags of that
    (`Instrumentation.record`), and the toolchain (`toolchain_of`)."""
    import tree_root  # it takes locks with fcntl, which Windows has not; a tree built once is Linux's

    try:
        source = tree_root.identity(ROOT)
    except (tree_root.Unusable, tree_root.GitError) as err:
        raise Refusal(f"the checkout cannot be named, so no build of it can be told from another's: {err}") from err
    return {"host": "linux", "width": Linux.width, "source": source,
            "profile": profile, "instrumentation": instrument.record(), "toolchain": toolchain_of(instrument)}


def package_facts(archive: pathlib.Path) -> dict[str, str]:
    """What names one Windows package: its name, the commit of this core its manifest says it was built
    from, and the digest of the zip."""
    try:
        with zipfile.ZipFile(archive) as zipped:
            inside = [name for name in zipped.namelist() if name.count("/") == 1 and name.endswith(f"/{pwp.MANIFEST}")]
            if len(inside) != 1:
                raise Refusal(f"{archive} is no package: it holds {len(inside)} {pwp.MANIFEST}, not one")
            manifest = json.loads(zipped.read(inside[0]).decode("utf-8"))
        return {"name": manifest["name"], "commit": manifest["core"]["commit"], "sha256": file_digest(archive)}
    except (OSError, zipfile.BadZipFile, ValueError, KeyError, TypeError) as err:
        raise Refusal(f"{archive} cannot be read as a package: {err!r}") from err


def package_inputs(package: dict, width: str) -> dict:
    """What a tree built once from a Windows package is a build of: this core's commit (`pwp.tree_source`,
    read from git or, on a machine sent the files with no git, from what the caller states), which holds
    zenoh-pico, the programs and what they are compiled with; the package (`package_facts`); the width; and
    the pinned MSVC toolset and CMake, which the build is held to. Nothing of the host is in it but that
    toolchain, so the tree plays on any Windows host. A checkout changed over its commit is refused: the
    commit does not say what was changed."""
    source = pwp.tree_source()
    if not source.clean:
        raise Refusal(f"this checkout is changed over {source.commit[:12]}, so no commit names it: a tree built once "
                      "is of a commit")
    return {"host": "windows", "width": width, "source": source.commit, "package": package,
            "toolchain": {"MSVC toolset": pwp.MSVC_TOOLSET, "cmake": pwp.CMAKE_VERSION}}


def sources_compiled(builds: list[tuple[str, str]], harness: pathlib.Path = HARNESS) -> dict:
    """What the programs of `builds` are compiled from beside the headers of their libraries: which are built
    against which, the source of each as it is compiled, and every file of the harness, whose units
    and headers stand beside them. zenoh-pico's own headers are its commit's."""
    return {"builds": sorted(f"{path} {letter}" for path, letter in builds),
            "programs": {path: {"source": hashlib.sha256(source_compiled(PROGRAMS[path])).hexdigest(),
                                "calls": PROGRAMS[path].body} for path in sorted({path for path, _ in builds})},
            "harness": digests_under(harness)}


def package_commands(host: Windows, subject: Library, switches: dict[str, int], values: dict[str, int],
                     builds: list[tuple[str, str]], scratch: pathlib.Path) -> dict[str, list[str]]:
    """Every batch script a build of the package's tree in `scratch` runs, by the directory it builds in and in the
    order it runs them there: zenoh-pico's, the vendored Mbed TLS's where a program calls it itself, and
    each program's. The scripts are the ones the build is held to (`Windows.hold_to_plan`)."""
    include, link, dll = windows_reference_files(scratch)
    scripts = {"pico-build": [host.vs_script(scratch, windows_reference_lines(scratch, switches, values))]}
    libs = {LIBRARY: subject, REFERENCE: Library(REFERENCE, "", [include], [str(link)], [dll])}
    if any(PROGRAMS[path].crypto for path, _ in builds):
        scripts["mbedtls-build"] = [host.vs_script(scratch, windows_crypto_lines(scratch))]
        libs[LIBRARY] = replace(subject, crypto=crypto_files(host.name, scratch))
    for path, letter in builds:
        program = PROGRAMS[path]
        if not program.crypto or libs[letter].crypto is not None:
            work = build_directory(scratch, letter, program)
            scripts[work.relative_to(scratch).as_posix()] = host.program_scripts(program, libs[letter], work)
    return scripts


# How materials state what a build runs, which a tree of another statement is not compared by: the names that
# stand in a command and in a variable's value for the directories one build has and another has not.
MATERIALS_SCHEMA = "pico-upstream-materials/2"
COMMAND_PATHS = {"{package}": "the directory the package was unpacked in",
                 "{scratch}": "the temporary directory of the build", "{checkout}": "this checkout"}


def paths_named(text: str, places: dict[str, pathlib.PurePath]) -> str:
    """`text`, a command or a variable's value, with each directory of `places` written as its name of
    `COMMAND_PATHS`, the longest first, since one may lie in another. Text that holds the build's
    temporary directory by another spelling is refused: it is another in every build."""
    for name, place in sorted(places.items(), key=lambda at: -len(str(at[1]))):
        text = re.sub(re.escape(str(place)) + r"""(?=[\\/"'\s;]|$)""", lambda _, name=name: name, text)
    if places["{scratch}"].name in text:
        raise Refusal(f"a command of the build names its temporary directory other than as {places['{scratch}']}, so what "
                      f"another build would run cannot be told: {text}")
    return text


def package_materials(subject: Library, features: list[str], width: str, source: pwp.Source,
                      switches: dict[str, int], commands: dict[str, list[str]], builds: list[tuple[str, str]],
                      tools: dict[str, str], variables: dict[str, str], scratch: pathlib.Path,
                      harness: pathlib.Path = HARNESS) -> dict:
    """All that the programs of a package's tree and its zenoh-pico are made of, by what it holds and not by a
    name or a time, so two packages of equal materials have equal programs and only the library's DLL is to be
    changed beside them (`lay_in`): the package's width, arm, features and DLL names, its headers and import
    libraries, the pins of what is built from source, the programs' sources and the harness's
    (`sources_compiled`), every command a build in `scratch` runs (`package_commands`), the variables that change
    what they make and the tools of this host (`Windows.setting`). What CMake makes for a build of its own,
    its config.h and its compiler's calls among them, follows from its command, its version, the pin
    and those variables."""
    if switches.get("Z_FEATURE_LINK_TLS") == 1:
        raise Refusal("zenoh-pico built with its tls/ link is built over an Mbed TLS 3 of the host, which no materials "
                      "of a tree name")
    places = {"{package}": subject.includes[0].parent, "{scratch}": scratch, "{checkout}": ROOT}
    return {"schema": {"name": MATERIALS_SCHEMA, "paths": COMMAND_PATHS},
            "width": width, "multi": subject.multi, "features": sorted(features),
            "dll": sorted(dll.name for dll in subject.runtime),
            "headers": json_digest(digests_under(subject.includes[0])),
            "import_libraries": {pathlib.Path(link).name: file_digest(pathlib.Path(link)) for link in subject.link},
            "pico": source.pico, "mbedtls": source.mbedtls, "tf_psa_crypto": source.tf_psa_crypto,
            "programs": json_digest(sources_compiled(builds, harness)),
            "commands": {at: [paths_named(script, places) for script in scripts] for at, scripts in commands.items()},
            "environment": {name: paths_named(value, places) for name, value in variables.items()},
            "toolchain": dict(tools)}


# How many parts of one field `materials_differ` names: a change of one compiler option moves every program's.
PARTS_NAMED = 3


def first_apart(was: object, here: object) -> tuple[object, object]:
    """The first line of two lists of texts that is not in both at its place; two other values whole."""
    if not (isinstance(was, list) and isinstance(here, list)):
        return was, here
    lines = [[line for text in texts for line in str(text).splitlines()] for texts in (was, here)]
    return next(((a, b) for a, b in itertools.zip_longest(*lines, fillvalue="absent") if a != b), (was, here))


def materials_differ(built: dict, now: dict) -> list[str]:
    """Each field of the materials a tree's programs were built of (`built`) that `now` states otherwise, named
    with both (`first_apart`); of a field with parts, the first parts (`PARTS_NAMED`) and how many more."""
    differ = []
    for name in sorted(set(built) | set(now)):
        was, here = built.get(name, "absent"), now.get(name, "absent")
        parts = [(name, was, here)]
        if isinstance(was, dict) and isinstance(here, dict):
            parts = [(f"{name} {part}", was.get(part, "absent"), here.get(part, "absent"))
                     for part in sorted(set(was) | set(here))]
        apart = [(part, *first_apart(a, b)) for part, a, b in parts if a != b]
        differ += [f"{part} (built with {a}, now {b})" for part, a, b in apart[:PARTS_NAMED]]
        if len(apart) > PARTS_NAMED:
            differ.append(f"{len(apart) - PARTS_NAMED} more of {name}")
    return differ


def file_digest(path: pathlib.Path) -> str:
    digest = hashlib.sha256()
    with open(path, "rb") as opened:
        while block := opened.read(1 << 20):
            digest.update(block)
    return digest.hexdigest()


def generated_apart(one: dict, other: dict) -> list[str]:
    """What tells two trees of a package apart, by their manifests, that their materials do not: where the
    materials are equal, each header CMake made of them (`generated`) that is another or in one tree alone,
    named with both. None where they are the same, and none where the materials differ, whose headers may;
    one tree of equal materials that states no headers cannot be told from the other, and is named. Anything
    here says the materials leave out what a build is made of."""
    if "materials" not in one or one["materials"] != other.get("materials"):
        return []
    if "generated" not in one or "generated" not in other:
        return ["generated (a tree states none, so what its build made cannot be compared)"]
    return materials_differ(one["generated"], other["generated"])


def digests_under(top: pathlib.Path) -> dict[str, str]:
    """The digest of every file under `top`, by its path from `top`."""
    return {path.relative_to(top).as_posix(): file_digest(path) for path in sorted(top.rglob("*")) if path.is_file()}


def tree_files(top: pathlib.Path) -> dict[str, str]:
    """The digest of every file of the tree built once at `top` but its manifest."""
    return {name: digest for name, digest in digests_under(top).items() if name != PREBUILT_MANIFEST}


def files_differ(stated: dict[str, str], found: dict[str, str]) -> list[str]:
    """Each file of a tree built once that is not as its manifest states it: missing, another, or one it
    does not name, which a program beside it could load."""
    return ([f"{name} is missing" for name in sorted(set(stated) - set(found))]
            + [f"{name} is another file" for name in sorted(set(stated) & set(found)) if stated[name] != found[name]]
            + [f"{name} is not its own" for name in sorted(set(found) - set(stated))])


def json_digest(doc: object) -> str:
    return hashlib.sha256(json.dumps(doc, sort_keys=True, separators=(",", ":")).encode()).hexdigest()


def built_at(inputs: dict) -> dict:
    """The build that compiles the programs of a tree of `inputs`, which a tree laid in from it goes on naming."""
    return {"source": inputs["source"], "package": inputs.get("package"), "digest": json_digest(inputs)}


def named_by(inputs: dict, at: dict) -> dict:
    """What a manifest names its tree by: the `inputs` it is played for, the build `at` that compiled its
    programs, and the digest of the two."""
    return {"inputs": inputs, "built_at": at, "digest": json_digest({"inputs": inputs, "built_at": at})}


def played_for(manifest: dict) -> str:
    """Where the programs of a tree were built and what they are played for; empty where the two are one."""
    inputs, at = manifest["inputs"], manifest["built_at"]
    now = built_at(inputs)
    if (at["source"], at["package"]) == (now["source"], now["package"]):
        return ""

    def said(of: dict) -> str:
        package = of["package"] or {}
        return f"{of['source']} of the package {package.get('name')} (sha256 {package.get('sha256')})"

    return f"programs built at {said(at)}, played for {said(now)}"


def inputs_differ(built: dict, now: dict) -> list[str]:
    """Each part of the inputs a tree was built from (`built`) that this checkout and host (`now`)
    state otherwise, named with both."""
    def first(text: object) -> str:
        return str(text).splitlines()[0] if str(text) else ""

    differ = []
    if built.get("width") != now.get("width"):
        differ.append(f"the width (built for {built.get('width')}, asked for {now.get('width')})")
    package, asked = built.get("package") or {}, now.get("package") or {}
    for name in sorted(set(package) | set(asked)):
        if package.get(name) != asked.get(name):
            differ.append(f"the package's {name} (built from {package.get(name)}, asked of {asked.get(name)})")
    if built.get("source") != now.get("source"):
        differ.append(f"the source tree (built from {built.get('source')}, this checkout is {now.get('source')})")
    if built.get("profile") != now.get("profile"):
        differ.append(f"the profile (built as {built.get('profile')}, asked as {now.get('profile')})")
    if built.get("instrumentation") != now.get("instrumentation"):
        differ.append(f"what it is built under (built as {built.get('instrumentation')}, asked as "
                      f"{now.get('instrumentation')})")
    tools, here = built.get("toolchain") or {}, now.get("toolchain") or {}
    for name in sorted(set(tools) | set(here)):
        if tools.get(name) != here.get(name):
            differ.append(f"{name} (built with {first(tools.get(name, 'absent'))!r}, this host has "
                          f"{first(here.get(name, 'absent'))!r})")
    return differ


def git_ignores(path: pathlib.Path) -> bool:
    return subprocess.run(["git", "-C", str(ROOT), "check-ignore", "-q", "--", str(path)], stdout=subprocess.DEVNULL,
                          stderr=subprocess.DEVNULL).returncode == 0


def build_dir_refusal(top: pathlib.Path, root: pathlib.Path = ROOT,
                      ignored: Callable[[pathlib.Path], bool] = git_ignores) -> str | None:
    """Why `top` cannot take a tree built once (None where it can): it holds anything already, whose
    files would stand beside the new tree's as if they were its own; or it lies inside the checkout
    `root` where git does not ignore it, so the tree written there would move the identity of the
    checkout it is recorded as a build of (`build_inputs`)."""
    if top.exists() and (not top.is_dir() or any(top.iterdir())):
        return f"{top} is not an empty directory; a tree is built into one of its own"
    if (top == root or root in top.parents) and not ignored(top):
        return (f"{top} lies inside the checkout where git does not ignore it, so the tree written there would "
                "change the checkout it is a build of; build it outside the checkout or under an ignored path")
    return None


def prebuilt_manifest(scratch: pathlib.Path, inputs: dict, sets: list[str], libs: dict[str, Library],
                      built: dict[tuple[str, str], Built], materials: dict | None = None) -> dict:
    """The manifest of the tree built in `scratch`, every path named from the tree's top: the inputs it
    is a build of (`named_by`), of a package's its materials (`package_materials`) with their digest and the headers
    CMake made of them (`generated_apart`), the sets it was built for, each library as a run reads it (its label,
    its header directory, the shared libraries the programs load, what its header states, what it
    was built under and why its Mbed TLS crypto library is missing), and each build, its executable and the DLLs beside
    it (`Library.runtime`), or why there is none. `place_prebuilt` adds the digest of every file."""
    def rel(path: pathlib.Path) -> str:
        return path.relative_to(scratch).as_posix()

    libraries = {letter: {"label": lib.label, "include": f"include-{letter}",
                          "link": [rel(f) for d in lib.run_from for f in sorted(d.iterdir())],
                          "tls": lib.tls, "multi": lib.multi, "on": sorted(lib.on),
                          "instrumentation": lib.instrumentation.word,
                          "crypto_missing": lib.crypto_missing}
                 for letter, lib in sorted(libs.items())}
    stated = {}
    if materials is not None:
        crypto = libs[LIBRARY].crypto
        stated = {"materials": materials, "materials_digest": json_digest(materials),
                  "generated": {"zenoh-pico": libs[REFERENCE].generated}
                  | ({"mbedtls": crypto.generated} if crypto is not None else {})}
    return {"schema": PREBUILT_SCHEMA, **named_by(inputs, built_at(inputs)), **stated, "sets": list(sets),
            "libraries": libraries,
            "built": [{"path": path, "letter": letter, **b.to_json(scratch),
                       "beside": [dll.name for dll in libs[letter].runtime] if b.exe is not None else []}
                      for (path, letter), b in sorted(built.items())]}


def place_prebuilt(scratch: pathlib.Path, top: pathlib.Path, manifest: dict, libs: dict[str, Library]) -> None:
    """The products `manifest` names, copied from `scratch` to `top`, the programs and their libraries at
    the same paths under it, so the programs find their libraries as they were linked to
    (`run_path_words`); the manifest last, with the digest of every file copied (`files`), so a copy cut
    short is no tree a run reads."""
    for letter, doc in manifest["libraries"].items():
        shutil.copytree(libs[letter].includes[0], top / doc["include"], symlinks=True)
        for name in doc["link"]:
            (top / name).parent.mkdir(parents=True, exist_ok=True)
            shutil.copy2(scratch / name, top / name, follow_symlinks=False)
    for doc in manifest["built"]:
        if doc["exe"] is not None:
            into = (top / doc["exe"]).parent
            into.mkdir(parents=True, exist_ok=True)
            for name in (pathlib.PurePosixPath(doc["exe"]).name, *doc["beside"]):
                shutil.copy2((scratch / doc["exe"]).parent / name, into / name)
    write_manifest(top, manifest, tree_files(top))


def write_manifest(top: pathlib.Path, manifest: dict, files: dict[str, str]) -> None:
    """The manifest of the tree at `top`, whose files are `files`: the last thing written of a tree."""
    (top / PREBUILT_MANIFEST).write_text(json.dumps({**manifest, "files": files}, indent=1, sort_keys=True) + "\n",
                                         encoding="utf-8")


def read_kept(tree: pathlib.Path) -> dict:
    """The manifest of the tree `--from` names, held to its files (`read_prebuilt`), whatever it was built from:
    that is asked of its materials. One that states none is refused."""
    manifest = read_prebuilt(tree, lambda built: built)[0]
    if not isinstance(manifest.get("materials"), dict):
        raise Refusal(f"{tree} states no materials, which a tree built of a package alone does, so nothing says its "
                      "programs are another package's")
    return manifest


def kept_refusal(tree: pathlib.Path, top: pathlib.Path) -> str | None:
    """Why the tree at `tree` is not laid into `top` (None where it may be): the two are one, or one lies in
    the other, so writing the new tree would change the one it is copied from."""
    if top == tree or tree in top.parents or top in tree.parents:
        return f"{top} and the tree {tree} it is laid in from are not apart; lay it into a directory of its own"
    return None


def lay_in(tree: pathlib.Path, top: pathlib.Path, kept: dict, subject: Library, inputs: dict, materials: dict) -> dict:
    """The tree `tree`, whose manifest is `kept`, laid into `top` for the package of `subject`, whose `inputs`
    and `materials` were read of the package and of this checkout, and its manifest: nothing is compiled, and
    beside every program built against the library stand the package's DLLs. Refused where the
    materials differ in any part, where a program's directory holds other DLLs than the package ships, and
    where what was copied is not what `kept` states."""
    unlike = materials_differ(kept["materials"], materials)
    if unlike:
        raise Refusal(f"{tree} is of other materials, so its programs are not this package's: {'; '.join(unlike)}; "
                      "build them with --build-into and no --from")
    ships = {dll.name: dll for dll in subject.runtime}
    places = sorted(str(pathlib.PurePosixPath(doc["exe"]).parent) for doc in kept["built"]
                    if doc["letter"] == LIBRARY and doc["exe"] is not None)
    holds: dict[str, set[str]] = {place: set() for place in places}
    for name in map(pathlib.PurePosixPath, kept["files"]):
        if str(name.parent) in holds and name.suffix.lower() == ".dll":
            holds[str(name.parent)].add(name.name)
    for place, dlls in holds.items():
        if dlls != set(ships):
            raise Refusal(f"{tree / place} holds {', '.join(sorted(dlls)) or 'no DLL'} beside its program, and "
                          f"{subject.label} ships {', '.join(sorted(ships))}")
    shutil.copytree(tree, top, dirs_exist_ok=True,
                    ignore=lambda at, _: [PREBUILT_MANIFEST] if pathlib.Path(at) == tree else [])
    files = dict(kept["files"])
    for place in places:
        for name, dll in ships.items():
            shutil.copy2(dll, top / place / name)
            files[f"{place}/{name}"] = file_digest(dll)
    unlike = files_differ(files, tree_files(top))
    if unlike:
        raise Refusal(f"{top} is not {tree} with the package's DLLs: {'; '.join(unlike[:3])}: a file changed as it was "
                      "copied")
    laid = {**kept, **named_by(inputs, kept["built_at"]),
            "libraries": {**kept["libraries"], LIBRARY: {**kept["libraries"][LIBRARY], "label": subject.label}}}
    write_manifest(top, laid, files)
    return laid


def read_prebuilt(top: pathlib.Path, now: Callable[[dict], dict]) -> tuple[dict, dict[str, Library], Prebuilt]:
    """The tree built once at `top`, wherever it was moved: its manifest, its two libraries and its
    builds, each path read from `top`. Refused where it has no manifest a run reads, where its digest
    is not that of the inputs it records, where `now` (the inputs of this checkout and host and of what
    was asked, given the ones it records) differs from them, naming each part that differs, and where a
    file of the tree is missing, another, or none it names (`files_differ`)."""
    path = top / PREBUILT_MANIFEST
    if not path.is_file():
        raise Refusal(f"{top} holds no {PREBUILT_MANIFEST}: it is no tree --build-into wrote, or its copy is not whole")
    try:
        manifest = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, ValueError) as err:
        raise Refusal(f"{path} cannot be read: {err}") from err
    schema = manifest.get("schema") if isinstance(manifest, dict) else None
    if schema != PREBUILT_SCHEMA:
        raise Refusal(f"{path} is of the schema {schema}, and this runner reads {PREBUILT_SCHEMA}, which states what a "
                      "tree is made of")
    inputs, at = manifest.get("inputs"), manifest.get("built_at")
    if (not isinstance(inputs, dict) or not isinstance(at, dict) or set(at) != {"source", "package", "digest"}
            or named_by(inputs, at)["digest"] != manifest.get("digest")):
        raise Refusal(f"{path} states a digest that is not the digest of the inputs it records and of the build of its "
                      "programs")
    if "materials" in manifest and json_digest(manifest["materials"]) != manifest.get("materials_digest"):
        raise Refusal(f"{path} states a digest that is not the digest of the materials it records")
    current = now(inputs)
    if json_digest(current) != json_digest(inputs):
        raise Refusal(f"{top} was built from other inputs than this checkout's and this host's: "
                      f"{'; '.join(inputs_differ(inputs, current))}; a stale build judges nothing, so build it again "
                      "with --build-into")
    stated = manifest.get("files")
    unlike = files_differ(stated, tree_files(top)) if isinstance(stated, dict) else ["it states no files"]
    if unlike:
        raise Refusal(f"{top} is not the tree its manifest states: {'; '.join(unlike[:3])}"
                      + (f" and {len(unlike) - 3} more" if len(unlike) > 3 else "") + "; copy it whole, or build it again "
                      "with --build-into")
    try:
        libs: dict[str, Library] = {}
        for letter in (LIBRARY, REFERENCE):
            doc = manifest["libraries"][letter]
            include = top / doc["include"]
            links = [top / name for name in doc["link"]]
            for needed in (f"{doc['include']}/zenoh-pico/config.h", *doc["link"]):
                if needed not in stated:
                    raise Refusal(f"{path} names {needed} and no digest of it: it is no tree --build-into wrote")
            libs[letter] = Library(letter, doc["label"], [include], [], [], bool(doc["tls"]),
                                   crypto_missing=doc["crypto_missing"], multi=bool(doc["multi"]),
                                   on=frozenset(doc["on"]),
                                   instrumentation=Instrumentation.of_word(doc["instrumentation"]),
                                   run_from=sorted({link.parent for link in links}))
        built: dict[tuple[str, str], Built] = {}
        for doc in manifest["built"]:
            if doc["exe"] is not None and doc["exe"] not in stated:
                raise Refusal(f"{path} names {doc['exe']} and no digest of it: it is no tree --build-into wrote")
            built[(doc["path"], doc["letter"])] = Built.from_json(doc, top)
    except (KeyError, TypeError, ValueError) as err:
        raise Refusal(f"{path} does not state {err} as a manifest of a tree built once does") from err
    return manifest, libs, Prebuilt(top, built)


@dataclass
class OfPackage:
    """What a package's tree is built or laid in from, read of the package, of this checkout and of this Windows
    host with nothing built: the host of the package's width and the target it builds for, the package's
    library and its features, the scenarios of the sets asked its arm plays, the `inputs`
    (`package_inputs`) and the `materials` (`package_materials`)."""

    host: Windows
    target: str
    subject: Library
    features: list[str]
    scenarios: list[Scenario | ScriptCase]
    inputs: dict
    materials: dict


def compiling_host(host, scenarios: list[Scenario | ScriptCase], scratch: pathlib.Path) -> None:
    """Refuse a host that cannot compile the scenarios' programs."""
    missing = host.compiler_missing(scratch, any(PROGRAMS[p].cxx for p in programs_of(scenarios)))
    if missing is not None:
        raise Refusal(f"this host cannot compile the programs, so it builds no tree to play ({missing})")


def of_package(archive: pathlib.Path, sets: list[str] | None, scratch: pathlib.Path) -> OfPackage:
    """What the package `archive` is, held to its manifest; refused on a host that cannot compile its programs, or
    does with other tools than the pinned, and in a checkout changed over its commit."""
    subject, features, arch = package_library(archive, scratch)
    host, target = Windows(pwp.ARCHES[arch][1], arch), pwp.ARCHES[arch][0]
    inputs = package_inputs(package_facts(archive), arch)
    scenarios = arm_scenarios(host, subject, sets, None)
    compiling_host(host, scenarios, scratch)
    tools, variables = host.setting(scratch)
    unpinned = inputs_differ({**inputs, "toolchain": {name: tools[name] for name in inputs["toolchain"]}}, inputs)
    if unpinned:
        raise Refusal(f"this host does not build with the pinned tools: {'; '.join(unpinned)}, where the second "
                      "is the pin; a tree that states the pins would not be theirs")
    switches, builds = reference_switches(features, target), builds_of(scenarios)
    commands = package_commands(host, subject, switches, library_values(subject), builds, scratch)
    host.planned = frozenset(script for scripts in commands.values() for script in scripts)
    materials = package_materials(subject, features, arch, pwp.tree_source(), switches, commands, builds, tools,
                                  variables, scratch)
    return OfPackage(host, target, subject, features, scenarios, inputs, materials)


def cmd_materials(args: argparse.Namespace, sets: list[str] | None) -> int:
    """`--package ZIP --materials`: the materials a tree of the package built here now would state, and their
    digest, as one JSON document on standard output; what else is said goes to standard error."""
    if sys.platform != "win32":
        raise Refusal(PREBUILT_HOST)
    with contextlib.redirect_stdout(sys.stderr), \
            tempfile.TemporaryDirectory(prefix="pico-upstream-materials-", ignore_cleanup_errors=True) as tmp:
        materials = of_package(pathlib.Path(args.package), sets, pathlib.Path(tmp)).materials
    print(json.dumps({"materials": materials, "materials_digest": json_digest(materials)}, indent=1, sort_keys=True))
    return 0


def cmd_build(args: argparse.Namespace, sets: list[str] | None, run: Callable[[str, dict[str, str]], int]) -> int:
    """`--build-into DIR`: the library of the profile, on a Windows host the package's, zenoh-pico as its
    control, and every program the scenarios of the sets asked in the library's arm build against them
    (`builds_of`), built once in a directory of their own and copied into DIR with its manifest
    (`prebuilt_manifest`), to be played in parts with `--prebuilt DIR`, from wherever DIR is moved to and,
    of a package, on whatever Windows host. A program that does not build is recorded with why, as a run
    would say it; a host that cannot compile is refused, and a Windows one that builds with other tools
    than the pinned. With `--from TREE` nothing is built: TREE, a tree of a package of the same materials, is laid
    into DIR with this package's DLLs (`lay_in`), for the sets it was built for."""
    on_windows = sys.platform == "win32"
    if on_windows != bool(args.package):
        raise Refusal(PREBUILT_HOST)
    host_name = "windows" if on_windows else "linux"
    top = pathlib.Path(args.build_into).resolve()
    tree = pathlib.Path(args.from_tree).resolve() if getattr(args, "from_tree", None) else None
    refusal = kept_refusal(tree, top) if tree is not None else None
    if refusal:
        raise Refusal(refusal)
    if not top.exists():
        top.mkdir(parents=True)
    # A package's tree is of the commit alone (`package_inputs`), which a file beside the checkout's own does
    # not move.
    refusal = build_dir_refusal(top, ignored=(lambda _: True) if on_windows else git_ignores)
    if refusal:
        raise Refusal(refusal)
    kept = read_kept(tree) if tree is not None else None
    if kept is not None:
        sets = list(kept["sets"])
    instrument = instrumentation_asked(args)
    began = time.monotonic()
    provisions = Provisions(None, pathlib.Path(args.mbedtls) if args.mbedtls else None, None if on_windows else run)
    provisions.configuration()
    with tempfile.TemporaryDirectory(prefix="pico-upstream-build-", ignore_cleanup_errors=True) as tmp:
        scratch = pathlib.Path(tmp)
        materials = None
        if on_windows:
            package = of_package(pathlib.Path(args.package), sets, scratch)
            host, target, subject, features = package.host, package.target, package.subject, package.features
            scenarios, inputs, materials = package.scenarios, package.inputs, package.materials
        else:
            host, target = Linux(), host_triple()
            inputs = build_inputs(profile_inputs(args.host_library), instrument)
            subject, features = host_library(args.host_library, scratch, instrument)
            scenarios = arm_scenarios(host, subject, sets, None)
            compiling_host(host, scenarios, scratch)
        if kept is not None:
            manifest = lay_in(tree, top, kept, subject, inputs, materials)
            say(f"pico-upstream on {host.name} {host.width}: {top} is {tree} with the DLLs of {subject.label}, nothing "
                f"compiled (digest {manifest['digest']}): {played_for(manifest) or 'its programs were built for it'}; "
                f"laid in {time.monotonic() - began:.1f} s; play them with --prebuilt {top}")
            return 0
        reference = prepared_reference(host, subject, features, target, scratch, library_values(subject),
                                       provisions.tls, scenarios)
        builder = Builder(host, {LIBRARY: subject, REFERENCE: reference}, scratch)
        builder.build_all(builds_of(scenarios), wz_jobs.program_pool)
        manifest = prebuilt_manifest(scratch, inputs, sets or list(HOST_SETS[host_name]), builder.libs, builder.built,
                                     materials)
        place_prebuilt(scratch, top, manifest, builder.libs)
    unbuilt = sum(1 for doc in manifest["built"] if doc["exe"] is None)
    say(f"pico-upstream on {host.name} {host.width}: {top} holds {len(manifest['built']) - unbuilt} build(s) of the "
        f"programs of {len(scenarios)} scenario(s) of the {ARM_WORDS[subject.multi]} arm against {subject.label} "
        f"and {reference.label}, and {unbuilt} that did not build, with why (digest {manifest['digest']}); "
        f"built in {time.monotonic() - began:.1f} s; play them with --prebuilt {top}")
    return 0


def read_asked(args: argparse.Namespace) -> tuple[dict, dict[str, Library], Prebuilt]:
    """The tree built once at `--prebuilt`, read on this host (`read_prebuilt`): refused where it is a tree
    of the other host, and where what it records is not this checkout and this host's toolchain on Linux,
    or, on Windows, this checkout's commit, its pinned toolchain, the width asked (`--width`) and the
    package asked (`--package`). Where neither is asked the tree's own stand, which its lines name. A
    Windows host that plays it needs no compiler, so none is asked of it."""
    here = "windows" if sys.platform == "win32" else "linux"
    package, width = getattr(args, "package", None), getattr(args, "width", None)
    if here == "linux" and (package or width):
        raise Refusal("a tree built once on Linux is of no package and of this host's width: --package and --width "
                      "are asked of a Windows one")

    def now(built: dict) -> dict:
        if built.get("host") != here:
            raise Refusal(f"the tree was built on a {built.get('host')} host, and this is a {here} one")
        if here == "linux":
            # The tree's own profile stands: a replay is asked of none, so a file it was built from is not read again.
            stated = {key: str(value) for key, value in (built.get("profile") or {}).items()}
            try:
                instrument = Instrumentation.of_word(str((built.get("instrumentation") or {}).get("word", "")))
            except ValueError as err:
                raise Refusal(f"the tree was built under what this runner does not know: {err}") from err
            return build_inputs(stated, instrument)
        return package_inputs(package_facts(pathlib.Path(package)) if package else built.get("package") or {},
                              width or str(built.get("width", "")))

    return read_prebuilt(pathlib.Path(args.prebuilt).resolve(), now)


def cmd_replay(args: argparse.Namespace, sets: list[str] | None, only: list[str] | None,
               run: Callable[[str, dict[str, str]], int]) -> int:
    """`--prebuilt DIR`: the scenarios asked (`--sets`, else the sets DIR was built for; `--only`)
    played and judged as a run judges them, every program read from DIR and none built. Refused where
    DIR is not the build asked (`read_asked`), and, before anything plays, where it holds no build a scenario asked needs."""
    on_windows = sys.platform == "win32"
    manifest, libs, prebuilt = read_asked(args)
    top = prebuilt.top
    subject, reference = libs[LIBRARY], libs[REFERENCE]
    profiles = profiles_asked(args, subject.instrumentation)
    host_name = "windows" if on_windows else "linux"
    moved = played_for(manifest)
    if moved:
        say(f"pico-upstream on {host_name} {manifest['inputs']['width']}: {moved}")
    sets = sets if sets is not None else list(manifest.get("sets") or HOST_SETS[host_name])
    if on_windows and not args.zenohd:
        raise Refusal("a Windows host is handed its router (--zenohd): it provides nothing itself")
    zenohd = Provisions(pathlib.Path(args.zenohd) if args.zenohd else None, None, None if on_windows else run).router()
    if not zenohd.is_file():
        raise Refusal(f"no zenohd at {zenohd}")
    network = network_of(args, host_name)
    if on_windows:
        arch = manifest["inputs"]["width"]
        host = Windows(pwp.ARCHES[arch][1], arch)
    else:
        host = Linux()
    with tempfile.TemporaryDirectory(prefix="pico-upstream-", ignore_cleanup_errors=True) as tmp:
        scratch = pathlib.Path(tmp)
        say_instrumentation(host, subject)
        scenarios = played_part(args, host, subject, arm_scenarios(host, subject, sets, only))
        refusal = timing_refusal(args, scenarios) or profiles_refusal(profiles, scenarios)
        if refusal:
            raise Refusal(refusal)
        unheld = [key for key in builds_of(scenarios) if key not in prebuilt.built]
        if unheld:
            named = ", ".join(f"{path} against {libs[letter].label}" for path, letter in unheld[:3])
            raise Refusal(f"{top} holds no build of {named}" + (f" and {len(unheld) - 3} more" if len(unheld) > 3 else "")
                          + f": it was built for the sets {', '.join(manifest.get('sets') or [])}")
        package = (manifest["inputs"].get("package") or {})
        say(f"pico-upstream on {host.name} {host.width}: the programs are read from {top}, built once "
            f"(digest {manifest['digest']})"
            + (f" from the package {package.get('name')} (sha256 {package.get('sha256')})" if package else "")
            + ", and none is built")
        say_arm(host, subject, network, len(scenarios))
        runner = Runner(host, subject, reference, zenohd, scratch, not args.no_control, network,
                        library_group_batch(wz_config.load_decl(), library_values(subject)), args.until, prebuilt,
                        output_kept(args), profiles)
        return judged(args, runner, host, subject, scenarios)


def played_by_header(scenarios: list[Scenario | ScriptCase], on: frozenset[str],
                     table: dict[str, Program] | None = None) \
        -> tuple[list[Scenario | ScriptCase], list[tuple[Scenario | ScriptCase, list[str]]]]:
    """The scenarios a library whose header states the switches `on` on plays, and those it does not,
    each with what its programs' gates need of the switches that the header states otherwise (`<switch>
    off`, `<switch> on`): built against that header such a program is the stub `main` its gate leaves,
    which calls nothing of the library. `table` is the programs by path, `PROGRAMS` when not given."""
    table = PROGRAMS if table is None else table
    kept: list[Scenario | ScriptCase] = []
    left: list[tuple[Scenario | ScriptCase, list[str]]] = []
    for sc in scenarios:
        programs = [table[path] for path in programs_of([sc])]
        needs = sorted({f"{switch} off" for program in programs for switch in program.needs_off if switch in on}
                       | {f"{switch} on" for program in programs for switch in program.needs_on if switch not in on})
        if needs:
            left.append((sc, needs))
        else:
            kept.append(sc)
    return kept, left


def programs_of(scenarios: list[Scenario | ScriptCase]) -> set[str]:
    """The paths of every program the scenarios start."""
    return {path for sc in scenarios
            for path in (sc.programs if isinstance(sc, ScriptCase) else [proc.program for _, proc in order_of(sc)])}


def unmeasured_all(host, subject: Library, scenarios: list[Scenario | ScriptCase], why: str) -> dict[str, int]:
    """The tally of a run on a host that cannot compile (`compiler_missing`): every scenario's line
    NOT-MEASURED with `why`, none played."""
    for sc in scenarios:
        say(f"pico-upstream on {host.name} {host.width}: {sc.id} on {subject.label}: NOT-MEASURED: this host "
            f"cannot compile the programs, so it cannot judge the library ({why})")
    return {**dict.fromkeys(VERDICTS, 0), "NOT-MEASURED": len(scenarios)}


def say_tally(host, subject: Library, scenarios: list[Scenario | ScriptCase], tally: dict[str, int],
              no_control: bool) -> None:
    judged = len(scenarios) - tally["NOT-CARRIED"] - tally["NOT-JUDGED"]
    say(f"pico-upstream on {host.name} {host.width}: {tally['PASS']}/{judged} "
        f"scenario(s) of this host pass on {subject.label}; {tally['FAIL']} fail, "
        f"{tally['NOT-MEASURED']} could not be measured; {tally['NOT-CARRIED']} besides are no scenario of this host, "
        f"as HOST_CANNOT_CARRY declares, and {tally['NOT-JUDGED']} are judged by no play, as PROGRAM_RACES declares, "
        "each with its reason in its line"
        + ("" if not no_control else " (no control was run)"))


# What a scenario's verdict on the library is (`Runner.scenario`), each a count of a run's tally.
VERDICTS = ("PASS", "FAIL", "NOT-MEASURED", "NOT-CARRIED", "NOT-JUDGED")
# A run's exit status by its tally (`run_status`); 2 is a refusal's.
EXIT_PASSED, EXIT_FAILED, EXIT_UNMEASURED = 0, 1, 3


def run_status(tally: dict[str, int], scenarios: int) -> int:
    """What a run's tally exits with: `EXIT_FAILED` where the library failed a scenario; else
    `EXIT_UNMEASURED` where one has no verdict, or none passed (none played, or none of them one this host
    carries); else `EXIT_PASSED`. A scenario the host is declared not to carry (`HOST_CANNOT_CARRY`) is none of
    the host's, and its row FAILs once the control passes it; one no play judges (`PROGRAM_RACES`) keeps no run
    from passing and makes none pass."""
    if tally["FAIL"]:
        return EXIT_FAILED
    passed = tally["PASS"] > 0 and tally["PASS"] + tally["NOT-CARRIED"] + tally["NOT-JUDGED"] == scenarios
    return EXIT_PASSED if passed else EXIT_UNMEASURED


def played_ids(host_name: str, sets: list[str] | None, only: list[str] | None, multi: bool,
               on: frozenset[str]) -> list[str]:
    """The ids of the scenarios a run on `host_name` plays against a library of the threading arm
    `multi` whose header states the switches `on` on (`selected`, then `played_by_header`)."""
    return [sc.id for sc in played_by_header(selected(host_name, sets, only, multi), on)[0]]


def list_library(args: argparse.Namespace,
                 run: Callable[[str, dict[str, str]], int]) -> tuple[str, str, bool, frozenset[str]]:
    """The host, its width, the threading arm and the switches on of the library `--list` is narrowed to: a host
    library's, read from the header its build would carry (`host_header`; on Windows the package's,
    `pwp.package_header`) with nothing built, or a tree built once's, read from its manifest
    (`read_asked`, refused where it is stale)."""
    if args.prebuilt:
        manifest, libs, _ = read_asked(args)
        return manifest["inputs"]["host"], manifest["inputs"]["width"], libs[LIBRARY].multi, libs[LIBRARY].on
    target = host_triple()
    if sys.platform == "win32":
        decl = wz_config.load_decl()
        plan = resolved_library(decl, args.host_library)
        features = pwp.library_features(plan["features"], wz_config.manifest_features(wz_config.MANIFESTS["pico"]))
        header = pwp.package_header(decl, features, plan["env"], pwp.arch_of_target(target))
        host_name, width = "windows", pwp.arch_of_target(target)
    else:
        Provisions(None, None, run).configuration()
        header = host_header(args.host_library, target)[2]
        host_name, width = "linux", Linux.width
    return (host_name, width, header_multi_thread(header, f"the config.h of {pwp.LIBRARY} {args.host_library}"),
            frozenset(wz_config.pico_flag_states(header)[0]))


# Scenarios kept in one part of a run played in parts (`--part`), so that no two of them play at once: each
# of the perf pair's programs keeps a core busy to its end, the sender in its loop and the receiver in its
# wait, and the pair passes only where its one droppable end packet finds the receiver caught up with the
# flood before it (`PERF_END_SITES`), which two pairs on one host would decide for each other.
ONE_PART = (("tests/z_perf_tx", "tests/z_perf_rx"),)


def arguments_checked(args: argparse.Namespace, host_name: str) -> None:
    """Refuse what the arguments of a run on `host_name` get wrong that no library is needed to tell, so a run
    says it before it builds anything: a set the host does not run, an id of no scenario of either threading arm,
    a part, a timing's counts and bounds, and ports or groups that could hold no play."""
    sets, only = ([w for w in (getattr(args, name, None) or "").split(",") if w] or None for name in ("sets", "only"))
    known = {sc.id: sc for multi in BOTH_ARMS for sc in selected(host_name, sets, None, multi)}
    unknown = [i for i in only or [] if i not in known]
    if unknown:
        near = [i for name in unknown for i in difflib.get_close_matches(name, known, 2, 0.5)]
        raise Refusal(f"no scenario {', '.join(unknown)} among those of a {host_name} host's "
                      f"{'sets ' + ', '.join(sets) if sets else 'sets'}"
                      + (f" (near it: {', '.join(dict.fromkeys(near))})" if near else "") + "; --list prints them")
    if getattr(args, "part", None) is not None:
        part_asked(args.part)
    refusal = timing_refusal(args) or (timing_refusal(args, [known[i] for i in only]) if only else None)
    if refusal:
        raise Refusal(refusal)
    addresses_asked(getattr(args, "ports", None), getattr(args, "groups", None))


def part_asked(text: str) -> tuple[int, int]:
    """The part `--part` names and how many there are."""
    found = re.fullmatch(r"([1-9][0-9]*)/([1-9][0-9]*)", text)
    if found is None or int(found.group(1)) > int(found.group(2)):
        raise Refusal(f"--part names one of the parts of a run as K/N, the first 1/N and the last N/N, not {text}")
    return int(found.group(1)), int(found.group(2))


def part_seconds(record: dict, host_name: str, width: str, multi: bool,
                 scenarios: list[Scenario | ScriptCase], control: bool) -> dict[str, float]:
    """What each scenario the run plays is taken to last when it is parted: what it took in the run the record
    holds of the host, width and arm, or of another width where it holds none of that one; a scenario no run
    was read of takes of its plays' bound what the others took of theirs, and all of it where none was
    read. One the run leaves unplayed (`unplayed`) has no row: weighed by what it takes where it is played,
    it would hold a part to itself, which plays nothing, while the others play the run."""
    scenarios = [sc for sc in scenarios if not unplayed(host_name, sc, control)]
    bounds = {sc.id: plays_bound(sc, False, True) for sc in scenarios}
    took: dict[str, float] = {}
    for sc in scenarios:
        by_width = measured_seconds(record, host_name, multi, sc.id)
        if by_width:
            took[sc.id] = by_width.get(width, max(by_width.values()))
    share = sum(took.values()) / sum(bounds[sc_id] for sc_id in took) if took else 1.0
    lasts = {sc_id: took.get(sc_id, bound * share) for sc_id, bound in bounds.items()}
    if not control:
        # A run with the control reads these on pairs, whose seconds say nothing of the library's one play.
        lasts.update({sc.id: plays_bound(sc, False, False) for sc in scenarios if sc.id in MACHINE_CANNOT_CARRY})
    return lasts


def parts_of(scenarios: list[Scenario | ScriptCase], seconds: dict[str, float],
             count: int) -> list[list[Scenario | ScriptCase]]:
    """The scenarios in `count` parts, each in one of them and in the order given, the parts as even by
    `seconds` as the longest first, each to the part with the least so far, makes them; those of one
    `ONE_PART` row go together, and those `seconds` has no row of, which are not played, are placed last. The
    same arguments make the same parts. Refused where there are fewer played than parts, since a part that
    plays nothing judges nothing."""
    together = {sc_id: row for row in ONE_PART for sc_id in row}
    units: dict[tuple[str, ...], list[str]] = {}
    for sc in scenarios:
        units.setdefault(together.get(sc.id, (sc.id,)), []).append(sc.id)
    lengths = {ids: sum(seconds[i] for i in ids) for ids in map(tuple, units.values()) if seconds.keys() & set(ids)}
    if count > len(lengths):
        raise Refusal(f"{len(seconds)} scenario(s) to play do not make {count} parts: a part would play nothing")
    parts: list[set[str]] = [set() for _ in range(count)]
    lasts = [0.0] * count
    for ids in sorted(map(tuple, units.values()), key=lambda ids: (ids not in lengths, -lengths.get(ids, 0.0), ids)):
        least = min(range(count), key=lambda n: (lasts[n], len(parts[n]), n))
        parts[least].update(ids)
        lasts[least] += lengths.get(ids, 0.0)
    return [[sc for sc in scenarios if sc.id in part] for part in parts]


def played_part(args: argparse.Namespace, host, subject: Library,
                scenarios: list[Scenario | ScriptCase]) -> list[Scenario | ScriptCase]:
    """The scenarios of the part asked (`--part`), said with how long the runs read took over them; all of
    them where none is asked."""
    asked = getattr(args, "part", None)
    if asked is None:
        return scenarios
    k, n = part_asked(asked)
    seconds = part_seconds(seconds_record(), host.name, host.width, subject.multi, scenarios,
                           not getattr(args, "no_control", False))
    mine = parts_of(scenarios, seconds, n)[k - 1]
    say(f"pico-upstream on {host.name} {host.width}: part {k} of {n}: {len(mine)} of the {len(scenarios)} "
        f"scenario(s), {sum(seconds.get(sc.id, 0.0) for sc in mine):.0f} s of {sum(seconds.values()):.0f} s by {SECONDS.name}")
    return mine


# The seconds each scenario's turn took in a run whose log was read (`recorded`), beside the most it can take.
SECONDS = pathlib.Path(__file__).resolve().with_name("pico_upstream_seconds.json")
SECONDS_SCHEMA = "pico-upstream-seconds/1"
TOOK_RE = re.compile(r"pico-upstream on (\w+) (\S+): (\S+): its (?:turn|further pairs) took ([0-9.]+) s")
INSTRUMENTED_RE = re.compile(r"pico-upstream on \w+ \S+: .* runs? under (.+); zenoh-pico and its programs under none")
ARM_RE = re.compile(r"pico-upstream on (\w+) (\S+): .* is zenoh-pico's (multi-threaded|single-threaded) arm;")


def recorded(record: dict, logs: list[str], source: str) -> dict:
    """`record` with the seconds every scenario took in the `logs` of one run, its parts or the whole of
    it (`Runner.took`), in the place of what it held of the same host, width and arm. Refused where the
    logs are of more than one of them, or say no scenario's, and where one is of an instrumented library,
    whose plays take what its instrumentation makes of them."""
    arms: set[tuple[str, str, str]] = set()
    seconds: dict[str, float] = {}
    for log in logs:
        under = INSTRUMENTED_RE.search(log)
        if under:
            raise Refusal(f"a log is of a library under {under.group(1)}, whose seconds are not the library's")
        arms |= {(m.group(1), m.group(2), m.group(3)) for m in ARM_RE.finditer(log)}
        for m in TOOK_RE.finditer(log):
            seconds[m.group(3)] = round(seconds.get(m.group(3), 0.0) + float(m.group(4)), 1)
    if len(arms) != 1 or not seconds:
        raise Refusal(f"the logs are of {len(arms)} host, width and arm, not one, and say the seconds of "
                      f"{len(seconds)} scenario(s)")
    host, width, arm = arms.pop()
    rows = [row for row in record["runs"] if (row["host"], row["width"], row["arm"]) != (host, width, arm)]
    rows.append({"host": host, "width": width, "arm": arm, "source": source, "seconds": dict(sorted(seconds.items()))})
    return {"schema": SECONDS_SCHEMA, "runs": sorted(rows, key=lambda row: (row["host"], row["width"], row["arm"]))}


def seconds_record() -> dict:
    record = json.loads(SECONDS.read_text(encoding="utf-8"))
    if record.get("schema") != SECONDS_SCHEMA:
        raise Refusal(f"{SECONDS.name} is not of the schema {SECONDS_SCHEMA}")
    return record


def measured_seconds(record: dict, host: str, multi: bool, sc_id: str) -> dict[str, float]:
    """What the scenario took on `host` in that arm, by the width of the run it was read of."""
    return {row["width"]: row["seconds"][sc_id] for row in record["runs"]
            if row["host"] == host and row["arm"] == ARM_WORDS[multi] and sc_id in row["seconds"]}


def cmd_record(logs: list[str], source: str) -> int:
    """`--record-seconds LOG... --source TEXT`: the record written with what a run's logs say."""
    record = recorded(seconds_record(), [pathlib.Path(log).read_text(encoding="utf-8", errors="replace")
                                         for log in logs], source)
    SECONDS.write_text(json.dumps(record, indent=1) + "\n", encoding="utf-8", newline="\n")
    return 0


def cmd_list(args: argparse.Namespace | None = None,
             run: Callable[[str, dict[str, str]], int] = run_provider) -> int:
    """Every scenario of each host and arm and every program left out, with its reason; narrowed to a
    library (`--host-library` or `--prebuilt`, with `--sets`, `--only` and `--part`), the ids of the
    scenarios a run on it plays alone, one a line (`played_ids`), each, when asked (`--seconds`), with its
    `turn_s` (`turn_bound`), the seconds it took in the run the record holds of that host, width and arm
    (`SECONDS`), empty where it holds none, its `worst_s` (`worst_bound`) and the limits that is the sum of.
    The whole list states them of every scenario, a Linux host's as in a sandbox, where a play is given the
    longest."""
    record = seconds_record()
    control = args is None or not getattr(args, "no_control", False)
    if args is not None and (getattr(args, "host_library", None) or getattr(args, "prebuilt", None)):
        if args.host_library and args.prebuilt:
            raise Refusal("--list reads one library: a host library's (--host-library) or a tree built once's "
                          "(--prebuilt)")
        sets = [s for s in args.sets.split(",") if s] if args.sets else None
        only = [s for s in args.only.split(",") if s] if args.only else None
        host_name, width, multi, on = list_library(args, run)
        ids = played_ids(host_name, sets, only, multi, on)
        if getattr(args, "part", None) is not None:
            k, n = part_asked(args.part)
            listed = [sc for sc in selected(host_name, sets, only, multi) if sc.id in ids]
            ids = [sc.id for sc in parts_of(listed, part_seconds(record, host_name, width, multi, listed, control),
                                              n)[k - 1]]
        if getattr(args, "seconds", False):
            asked = {sc.id: sc for sc in selected(host_name, sets, only, multi)}
            sandboxed = host_name == "linux" and linux_network(getattr(args, "host_network", False)).sandbox
            rows = []
            for i in ids:
                turn, worst = (bound_of(host_name, asked[i], sandboxed, control) for bound_of in (turn_bound, worst_bound))
                rows.append(f"{i}\t{seconds_of(turn)}\t{measured_seconds(record, host_name, multi, i).get(width, '')}"
                            f"\t{seconds_of(worst)}\t{basis_of(worst, host_name, asked[i], sandboxed, control)}")
            ids = rows
        for line in ids:
            print(line)
        return 0
    if getattr(args, "seconds", False):
        raise Refusal("--seconds goes with a list narrowed to a library; the whole list states them of itself")
    if getattr(args, "part", None) is not None:
        raise Refusal("--part goes with a list narrowed to a library, whose scenarios the parts are of")
    for host in HOSTS:
        for multi in BOTH_ARMS:
            where = f"{host} {ARM_WORDS[multi]}"
            for sc in selected(host, None, None, multi):
                turn, worst = (bound_of(host, sc, host == "linux", control) for bound_of in (turn_bound, worst_bound))
                took = measured_seconds(record, host, multi, sc.id)
                most = (f": turn_s {seconds_of(turn)}, worst_s {seconds_of(worst)} "
                        f"({basis_of(worst, host, sc, host == 'linux', control)}), measured "
                        + (", ".join(f"{s:g} s on {width}" for width, s in sorted(took.items())) or "in no run"))
                if isinstance(sc, ScriptCase):
                    print(f"{where}: {sc.id} with {', '.join(sc.programs)}{most}")
                    continue
                peer = f" with {sc.peer.program}" if sc.peer else ""
                print(f"{where}: {sc.id}{peer}{'' if sc.router else ' (no router)'}{most}")
    for path, why in sorted(NOT_RUN.items()):
        print(f"not run: {path}: {why}")
    for path, why in sorted(SCRIPTS_NOT_PLAYED.items()):
        print(f"not played: {path}: {why}")
    for (sc_id, arm), why in sorted(ARMS_NOT_JUDGED.items()):
        print(f"not judged: {sc_id} in its {arm} arm: {why}")
    for sc_id, why in sorted(PROGRAM_RACES.items()):
        print(f"not judged: {sc_id} by any play: {why}")
    return 0


# ---------------------------------------------------------------------------
# selftest
# ---------------------------------------------------------------------------


# Seconds only a defect lets pass: what the selftest waits for comes of itself, however slow the machine, and a
# wait that outlasts this is said to hang.
HANGS = 300.0
# What a clock of the selftest's says at first. Any instant would do: no bound is read against the machine's.
STOOD_AT = 1_000_000.0


class Standing(Clock):
    """A clock that stands where a test leaves it: a play that waits on it gives its processes the machine, and no
    bound of the play passes meanwhile but by what the test moves (`passes`)."""

    def __init__(self) -> None:
        self.now = STOOD_AT
        self.hangs_at = time.monotonic() + HANGS

    def monotonic(self) -> float:
        return self.now

    def wall(self) -> float:
        return self.now

    def sleep(self, seconds: float) -> None:
        if time.monotonic() > self.hangs_at:
            raise TimeoutError(f"what the selftest waits for did not come within {HANGS:.0f} s")
        time.sleep(0.01)
        self.passes(seconds)

    def passes(self, _seconds: float) -> None:
        """What a wait of so many seconds moves the clock by: nothing."""

    def ended(self, popen: subprocess.Popen, seconds: float) -> bool:
        return super().ended(popen, HANGS)


class Feeding(Standing):
    """A clock that goes on, by what is waited, only once `watch` saw a process end."""

    watch: Watch

    def passes(self, seconds: float) -> None:
        if any(one.ended_at is not None for one in self.watch.watched):
            self.now += seconds


class Telling(Watch):
    """A watch that writes the file `told`, once, when it has read drops at a socket of both processes of a play, or
    where the host counts none: a program that waits for it ends read. Its clock goes on `AFTER_S` first."""

    AFTER_S = 7.0

    def __init__(self, told: pathlib.Path) -> None:
        super().__init__(Standing())
        self.told = told

    def read(self) -> None:
        super().read()
        with self.lock:
            read = len(self.watched) == 2 and all(sum((one.dropped or {}).values()) for one in self.watched)
            if not self.told.exists() and (read or udp_drop_table() is None):
                self.clock.now += self.AFTER_S
                self.told.write_text("", encoding="utf-8")


# A library that keeps a config and nothing else, and a program written as zenoh-pico's are: it names its
# addresses in its text, reads back what its session would be opened with, and, not asked only to show
# that, joins its group on lo, sends its own process id there, dials its router, and prints each process
# it hears and what the router says. Two of them play at once: each is told a directory and which of the two it is,
# waits there for the other to have joined before it sends, and ends only once both heard what they wait for, so
# both are there for the whole of what each says, whichever the machine ran first.
STANDIN_HEADER = """
#include <stdint.h>
typedef int8_t z_result_t;
typedef struct { char at[8][256]; } z_owned_config_t;
typedef z_owned_config_t z_loaned_config_t;
#define Z_CONFIG_CONNECT_KEY 1
#define Z_CONFIG_LISTEN_KEY 2
#define Z_CONFIG_MULTICAST_LOCATOR_KEY 3
#define Z_CONFIG_MULTICAST_LOCATOR_DEFAULT "udp/224.0.0.224:7446"
#ifdef __cplusplus
extern "C" {
#endif
z_result_t z_config_default(z_owned_config_t *config);
z_result_t zp_config_insert(z_loaned_config_t *config, uint8_t key, const char *value);
const char *zp_config_get(const z_loaned_config_t *config, uint8_t key);
const z_loaned_config_t *z_config_loan(const z_owned_config_t *config);
z_loaned_config_t *z_config_loan_mut(z_owned_config_t *config);
#ifdef __cplusplus
}
#endif
"""
STANDIN_LIBRARY = """
#include "zenoh-pico.h"
#include <string.h>
z_result_t z_config_default(z_owned_config_t *config) { memset(config, 0, sizeof(*config)); return 0; }
z_result_t zp_config_insert(z_loaned_config_t *config, uint8_t key, const char *value) {
    strcpy(config->at[key], value);
    return 0;
}
const char *zp_config_get(const z_loaned_config_t *config, uint8_t key) {
    return config->at[key][0] != 0 ? config->at[key] : 0;
}
const z_loaned_config_t *z_config_loan(const z_owned_config_t *config) { return config; }
z_loaned_config_t *z_config_loan_mut(z_owned_config_t *config) { return config; }
"""
STANDIN_PROGRAM = """
#include "zenoh-pico.h"
#include <arpa/inet.h>
#include <poll.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <unistd.h>
/* Say what this play did, with its process id, where the other reads it. */
static void say(const char *meet, const char *what, int of, int mine) {
    char path[1024], made[1032];
    snprintf(path, sizeof(path), "%s/%s-%d", meet, what, of);
    snprintf(made, sizeof(made), "%s.new", path);
    FILE *file = fopen(made, "w");
    if (file == 0) exit(6);
    fprintf(file, "%d", mine);
    if (fclose(file) != 0 || rename(made, path) != 0) exit(6);
}
/* The process id of play `of`, once it said that it did `what`; the end of this one where it said it cannot. */
static int told(const char *meet, const char *what, int of) {
    char path[1024];
    int other = 0;
    FILE *file;
    snprintf(path, sizeof(path), "%s/%s-%d", meet, what, of);
    while ((file = fopen(path, "r")) == 0) usleep(1000);
    if (fscanf(file, "%d", &other) != 1) exit(6);
    fclose(file);
    if (other == 0) exit(7);
    return other;
}
static int heard[16], n = 0;
/* Read one process id of the group and print it where it is new. */
static void hear(int s) {
    int other;
    if (recv(s, &other, sizeof(other), 0) != sizeof(other)) return;
    for (int i = 0; i < n; i++) if (heard[i] == other) return;
    if (n < 16) { heard[n++] = other; printf("heard %d\\n", other); }
}
static int has(int process) {
    for (int i = 0; i < n; i++) if (heard[i] == process) return 1;
    return 0;
}
static struct sockaddr_in at(const char *locator) {
    struct sockaddr_in out;
    char host[64];
    const char *from = strchr(locator, '/') + 1, *to = strrchr(locator, ':');
    memset(&out, 0, sizeof(out));
    memcpy(host, from, to - from);
    host[to - from] = 0;
    out.sin_family = AF_INET;
    out.sin_port = htons(atoi(to + 1));
    inet_pton(AF_INET, host, &out.sin_addr);
    return out;
}
int main(int argc, char **argv) {
    z_owned_config_t config;
    z_config_default(&config);
    zp_config_insert(z_config_loan_mut(&config), Z_CONFIG_LISTEN_KEY, "udp/224.0.0.224:7447#iface=lo");
    zp_config_insert(z_config_loan_mut(&config), Z_CONFIG_CONNECT_KEY, argc == 3 ? argv[2] : "tcp/127.0.0.1:7447");
    const char *group = zp_config_get(&config, Z_CONFIG_LISTEN_KEY);
    const char *router = zp_config_get(&config, Z_CONFIG_CONNECT_KEY);
    const char *scout = zp_config_get(&config, Z_CONFIG_MULTICAST_LOCATOR_KEY);
    printf("listen %s\\nconnect %s\\nscout %s\\n", group, router, scout != 0 ? scout : "none");
    if (strcmp(argv[1], "show") == 0) return 0;
    int s = socket(AF_INET, SOCK_DGRAM, 0), on = 1, mine = getpid(), me = atoi(argv[3]);
    struct sockaddr_in to = at(group);
    struct ip_mreq join;
    join.imr_multiaddr = to.sin_addr;
    join.imr_interface.s_addr = htonl(INADDR_LOOPBACK);
    setsockopt(s, SOL_SOCKET, SO_REUSEADDR, &on, sizeof(on));
    int apart = 0;
    if (bind(s, (struct sockaddr *)&to, sizeof(to)) != 0) apart = 3;
    else if (setsockopt(s, IPPROTO_IP, IP_ADD_MEMBERSHIP, &join, sizeof(join)) != 0) apart = 4;
    if (apart != 0) {
        say(argv[2], "joined", me, 0);
        return apart;
    }
    setsockopt(s, IPPROTO_IP, IP_MULTICAST_IF, &join.imr_interface, sizeof(join.imr_interface));
    printf("I am %d\\n", mine);
    say(argv[2], "joined", me, mine);
    int other = told(argv[2], "joined", !me), routed = strcmp(argv[1], "routed") == 0;
    struct pollfd wait = {s, POLLIN, 0};
    /* Said again while nothing comes, as a group loses what its host has no room for. */
    while (!has(mine) || (!routed && !has(other))) {
        sendto(s, &mine, sizeof(mine), 0, (struct sockaddr *)&to, sizeof(to));
        if (poll(&wait, 1, 50) > 0) hear(s);
    }
    /* One who heard itself has what it said handed to every socket of its group. */
    say(argv[2], "heard", me, mine);
    told(argv[2], "heard", !me);
    while (poll(&wait, 1, 0) > 0) hear(s);
    if (routed) {
        char said[32] = {0};
        struct sockaddr_in r = at(router);
        int c = socket(AF_INET, SOCK_STREAM, 0);
        if (connect(c, (struct sockaddr *)&r, sizeof(r)) != 0 || read(c, said, sizeof(said) - 1) <= 0) return 5;
        printf("router %s\\n", said);
    }
    return 0;
}
"""
# What stands for zenohd beside the probe: it listens where it is told, logs each listener and its group as
# zenohd does, and tells each process that dials it which process it is.
STANDIN_ROUTER = """#!%s
import os, socket, sys
words, listeners = sys.argv[1:], []
group = next((w.split(':', 1)[1].strip('"') for w in words if w.startswith('scouting/multicast/address:')), None)
for locator in [words[i + 1] for i, w in enumerate(words) if w == '-l']:
    link, at = locator.split('/', 1)
    host, port = at.rsplit(':', 1)
    listeners.append(socket.create_server((host, int(port))))
    print(f"Listener added: {link}/{host}:{listeners[-1].getsockname()[1]}", flush=True)
print(f"Listening scout messages on {group or '%s'}", flush=True)
while True:
    dialled, _ = listeners[0].accept()
    dialled.sendall(str(os.getpid()).encode())
    dialled.close()
"""


def probe_built(top: pathlib.Path) -> tuple[pathlib.Path, pathlib.Path] | str:
    """The probe compiled in `top` as a program of zenoh-pico is, with the unit that gives it its play's
    addresses, and its router; or what the compiler said."""
    (top / "zenoh-pico.h").write_text(STANDIN_HEADER, encoding="utf-8")
    (top / "library.c").write_text(STANDIN_LIBRARY, encoding="utf-8")
    (top / "program.c").write_text(STANDIN_PROGRAM, encoding="utf-8")
    router = top / "zenohd"
    router.write_text(STANDIN_ROUTER % (sys.executable, SCOUT_GROUP), encoding="utf-8")
    router.chmod(0o755)
    program = replace(PROGRAMS["tests/z_test_fragment_tx.c"], path="examples/unix/c11/program.c")
    lib = Library(REFERENCE, "a probe", [top], [str(top / "library.o")], [])
    compiler, flags, _, sources, wraps = cc_words(program, lib, Crypto([], []), top / "program.c")
    for cmd in (["cc", "-c", f"-I{top}", "-o", str(top / "library.o"), str(top / "library.c")],
                [compiler, *flags, "-Wall", "-Werror", "-o", str(top / "program"), *sources, *wraps, *lib.link],
                # The unit stands beside C++ programs too, compiled as C++.
                ["c++", "-std=gnu++11", "-Wall", "-Werror", f"-I{top}", *[f"-D{call}" for call in PLAY_CALLS],
                 "-x", "c++", "-c", "-o", str(top / "cxx.o"), str(PLAY_ADDRESSES)]):
        if cmd[0] == "c++" and shutil.which("c++") is None:
            continue
        done = subprocess.run(cmd, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, encoding="utf-8", errors="replace")
        if done.returncode != 0:
            return done.stdout
    return top / "program", router


def proxy_masks(top: pathlib.Path, proxy: pathlib.Path) -> list[bool] | str:
    """Whether a write to a closed socket is an error and no signal at each thread of a program that started
    `proxy`, its main one first; or what the compiler said. Read once the program says so, which it does once the
    proxy's thread made a call of its own: a thread is made with every signal blocked, and has the mask it was
    given only from its first turn on."""
    exe = top / f"starts-{proxy.stem}"
    built = subprocess.run(["cc", "-pthread", "-Wall", "-Werror", f"-I{PICO / 'tests'}", "-o", str(exe), str(top / "starts.c"),
                            str(proxy)], stdout=subprocess.PIPE, stderr=subprocess.STDOUT, encoding="utf-8",
                           errors="replace")
    if built.returncode != 0:
        return built.stdout
    with subprocess.Popen([str(exe)], stdin=subprocess.PIPE, stdout=subprocess.PIPE, encoding="utf-8") as up:
        started = up.stdout.readline()
        threads = sorted(pathlib.Path(f"/proc/{up.pid}/task").iterdir(),
                         key=lambda task: (int(task.name) != up.pid, int(task.name)))
        held = [int(re.search(r"^SigBlk:\s*([0-9a-f]+)$", (task / "status").read_text(), re.M).group(1), 16)
                for task in threads]
        up.communicate("over\n")
    return [bool(mask >> (signal.SIGPIPE - 1) & 1) for mask in held] if started == "1\n" else started


def said_by(text: str, word: str) -> list[str]:
    return [line[len(word) + 1:] for line in text.splitlines() if line.startswith(f"{word} ")]


def addresses_selftest(expect, refused) -> None:
    """The addresses of a play: held by it alone, said to its programs and its router, covering every one a
    program or a script fixes, and keeping two plays at once on one host apart."""
    first = port_blocks((32768, 60999))
    expect("a play's ports are taken clear of the ports the host gives a socket that names none, or anywhere where "
           "the host gives every port", first[0] == PORTS_FROM and first[-1] + PORT_BLOCK <= PORTS_END
           and all(b + PORT_BLOCK <= 25000 for b in port_blocks((25000, 60999)))
           and port_blocks((1024, 65535)) == first)
    with PlayAddresses(True, (7448, 9000), "{A}") as one, PlayAddresses(True) as other:
        ports = [{int(own.rsplit(":", 1)[1]) for own in play.own.values() if ":" in own} | {play.listen}
                 for play in (one, other)]
        expect("two plays hold no port and no group in common, and the block of one is refused to the other",
               not ports[0] & ports[1] and len(ports[0]) == 6 and len(ports[1]) == 4
               and not set(one.own.values()) & set(other.own.values())
               and one.holder.getsockname()[1] not in ports[0] | ports[1])
        taken = subprocess.run([sys.executable, "-c", "import socket, sys\ns = socket.socket()\ntry:\n"
                                "    s.bind(('', int(sys.argv[1])))\nexcept OSError:\n    sys.exit(7)",
                                str(one.holder.getsockname()[1])]).returncode
        expect("another process cannot bind the port that holds a play's block", taken == 7, taken)
        asked = ("tcp/0.0.0.0:7447", "tls/[::1]:7447#root_ca_certificate=x", "udp/224.0.0.123:7447#iface=e0",
                 "tcp/0.0.0.0:0")
        given = tuple(one.router_listener(locator) for locator in asked)
        expect("a router of a play on the host's network is asked for ports the system gives, and for its play's "
               "group in the place of the one its script fixes",
               given == ("tcp/0.0.0.0:0", "tls/[::1]:0#root_ca_certificate=x",
                         f"udp/{one.own['224.0.0.123:7447']}#iface=e0", "tcp/0.0.0.0:0"), given)
        log = (f"DEBUG net: Listener added: tcp/0.0.0.0:40001\nListener added: tls/[::1]:40002\n"
               f"Listener added: udp/{one.own['224.0.0.123:7447']}?iface=e0\nListener added: tcp/0.0.0.0:40003\n")
        bound = bound_listeners(given, log)
        expect("the ports a router was given are read off its log, each listener's by its link in their order",
               bound == ("tcp/0.0.0.0:40001", "tls/[::1]:40002#root_ca_certificate=x", given[2], "tcp/0.0.0.0:40003"),
               bound)
        try:
            bound_listeners(given, "Listener added: tcp/0.0.0.0:40001\n")
            expect("a router that logged fewer listeners than it was asked for is down", False)
        except RouterDown:
            expect("a router that logged fewer listeners than it was asked for is down", True)
        held = dict(one.own)
        for locator, at in zip(asked, bound):
            one.router_listens(locator, at)
        expect("a program that dials the router where its text says it is dials it where it is, over that link alone",
               {text: own for text, own in one.own.items() if text not in held}
               == {"tcp/127.0.0.1:7447": "tcp/127.0.0.1:40001", "tls/[::1]:7447": "tls/[::1]:40002"}, one.own)
        expect("a program is told its play's addresses in its environment, and nothing else of it changes",
               one.environment()[PLAY_ADDRESSES_ENV] == one.text() and "#iface=lo>#iface={A}" in one.text()
               and {k: v for k, v in one.environment().items() if k != PLAY_ADDRESSES_ENV}
               == {k: v for k, v in os.environ.items() if k != PLAY_ADDRESSES_ENV})
    asked = addresses_asked("21001-21999", "239.200.0.0/16")
    expect("a range a caller gives holds whole blocks on the grid every range's are on, and no other port",
           asked.blocks()[0] == 21024 and asked.blocks()[-1] + PORT_BLOCK - 1 <= 21999
           and all(b % PORT_BLOCK == 0 for b in [*asked.blocks(), *port_blocks((1024, 65535))])
           and addresses_asked("21024-21055", None).blocks() == [21024]
           and addresses_asked(None, None) == ANY_ADDRESSES)
    expect("ports and groups that could hold no play are refused",
           all(refused(lambda ports=ports: addresses_asked(ports, None))
               for ports in ("21000", "21999-21000", "80-2000", "65000-70000", "21025-21086"))
           and all(refused(lambda groups=groups: addresses_asked(None, groups))
                   for groups in ("10.0.0.0/8", "239.200.0.1/16", "ff05::/16", "near")))
    expect("a run in namespaces of its own refuses addresses given to it, and one on the host's network takes them",
           refused(lambda: network_at(Network(True), asked))
           and network_at(Network(True), ANY_ADDRESSES) == Network(True)
           and network_at(Network(False, "why"), asked) == Network(False, "why", asked)
           and network_of(argparse.Namespace(ports="21001-21999", groups="239.200.0.0/16"), "windows")
           == Network(False, "", asked))
    # As wide as the range of a run that is given none, so a busy host leaves it a block as surely.
    given = addresses_asked(f"{PORTS_FROM}-{PORTS_END - 1}", "239.200.0.0/16")
    with PlayAddresses(True, (7448,), None, given) as one, PlayAddresses(True, (7448,), None, given) as other:
        ports = []
        for held in (one, other):
            opened = [int(locator_parts(held.router_listener("tcp/0.0.0.0:7447"))[2]), held.open_port()]
            ports.append({int(own.rsplit(":", 1)[1]) for own in held.own.values()} | {held.listen, *opened})
        expect("two plays given one range hold none of its ports in common, the router's and the proxy's among them, "
               "and their groups are of the range given",
               all(len(taken) == 7 and taken <= set(range(PORTS_FROM, PORTS_END)) for taken in ports)
               and not ports[0] & ports[1]
               and all(ipaddress.IPv4Address(held.own[group].split(":")[0]) in given.groups
                       for held in (one, other) for group in FIXED_GROUPS), ports)
        first = one.holder.getsockname()[1]
        full = addresses_asked(f"{first}-{first + PORT_BLOCK - 1}", None)
        try:
            PlayAddresses(True, (), None, full)
            expect("a play given a range another play holds whole gets no addresses", False)
        except NoAddresses as err:
            expect("a play given a range another play holds whole gets no addresses",
                   f"from {first} to {first + PORT_BLOCK - 1}" in str(err), str(err))
        unheld = play_at(SCENARIO_BY_ID["c11/z_pub"], {}, pathlib.Path("zenohd"), pathlib.Path("."), True, None, None, full)
        expect("a scenario that has no addresses of the range given is not measured, and starts nothing",
               "free: each is held by another play" in unheld.unmeasured and unheld.records == [], unheld)
    # Red when a play could ask its block for more ports than it has: the holder, the listener, a port for each group
    # and each port its programs listen on, and one for each listener of each router and the proxy.
    asks = {sc.id: 2 + len(FIXED_GROUPS) + (
        len(sc.listens) + 2 if isinstance(sc, Scenario) else
        1 + max(1, len(sc.router.listen) if sc.router is not None else 0)
        * (RESTORE_STEPS[sc.test][0] if sc.kind == "restore" else 1))
        for multi in BOTH_ARMS for host in HOSTS for sc in selected(host, None, None, multi)}
    expect("a block of ports is enough for every scenario", max(asks.values()) <= PORT_BLOCK,
           max(asks.items(), key=lambda ask: ask[1]))
    with PlayAddresses(False, (7448,)) as alone:
        alone.router_listens("tcp/0.0.0.0:7447", "tcp/0.0.0.0:7447")
        expect("a play in a network of its own keeps every address its programs' texts name",
               alone.own == {} and alone.scout_group == SCOUT_GROUP and PLAY_ADDRESSES_ENV not in alone.environment()
               and alone.router_listener("tcp/0.0.0.0:7447") == "tcp/0.0.0.0:7447")
    # Red when a program or a script fixes an address no play holds another for, so two runs on one host
    # would meet there. The arm of the perf pair that dials a router is not played (`ARMS_NOT_JUDGED`).
    written = re.compile(r'"(?:(tcp|udp|tls)/)?((?:\d+\.){3}\d+|localhost|\[[0-9a-fA-F:]+\]):(\d+)')
    loose = []
    for sc in SCENARIOS:
        for _, proc in order_of(sc):
            for link, host, port in written.findall((PICO / proc.program).read_text(encoding="utf-8")):
                fixed_router = sc.router_port is not None or (sc.id, "client") in ARMS_NOT_JUDGED
                if (f"{host}:{port}" not in FIXED_GROUPS and not (host == "127.0.0.1" and int(port) in sc.listens)
                        and not (fixed_router and f"{link}/{host}:{port}" == f"tcp/127.0.0.1:{FIXED_ROUTER_PORT}")):
                    loose.append(f"{sc.id}: {proc.program} names {link}/{host}:{port}")
    proxied = {m for name in PROXIED_TESTS for m in re.findall(
        r"setup_two_peers_with_proxy\([^;]*?, (\d+)\)", (PICO / "tests" / f"{name}.c").read_text(encoding="utf-8"))}
    expect("every address a program's text fixes is one its scenario gives a play another for",
           not loose and proxied == {"9000"} and all(FIXED_NETWORK[name] == (9000,) for name in PROXIED_TESTS),
           (loose, proxied))
    loose = []
    for case in SCRIPT_CASES:
        with PlayAddresses(True) as play_of:
            for locator in case.router.listen if case.router is not None else ():
                link, host, _, _ = locator_parts(locator)
                play_of.router_listens(locator, f"{link}/{host}:1")
            if case.kind == "restore":
                play_of.names(RESTORE_DIAL, "tcp/127.0.0.1:1")
            for arg in (a for proc in case.procs for a in proc.args if LOCATOR_RE.fullmatch(a)):
                link, host, port, _ = locator_parts(arg)
                if f"{link}/{host}:{port}" not in play_of.own and f"{host}:{port}" not in play_of.own:
                    loose.append(f"{case.id}: {arg}")
    expect("every locator a script hands a program is its router's, its proxy's or a group's", not loose, loose)
    for program, lib in ((p, letter) for p in (PROGRAMS["tests/cpp/z_cpp_clone_test.cpp"],
                                                     PROGRAMS["examples/unix/c11/z_pub.c"])
                         for letter in (LIBRARY, REFERENCE)):
        library = Library(lib, "a library", [pathlib.Path("inc")], ["x.lib"], [])
        words = cc_words(program, library, Crypto([], []), pathlib.Path("p.c"))
        calls = cl_calls(program, library, Crypto([], []), pathlib.Path("p.c"), pathlib.Path("p.exe"), pathlib.Path("w"))
        expect(f"{program.path} is compiled against {lib} with the two calls that read its play's addresses",
               all(f"-D{call}" in words[1] for call in PLAY_CALLS) and str(PLAY_ADDRESSES) in words[3]
               and any(str(PLAY_ADDRESSES) in args and all(f"/D{call}" in args for call in PLAY_CALLS)
                       for _, args, _ in calls), (words, calls))
    proxy = PROGRAMS["tests/z_api_advanced_pubsub_test.c"]
    words = cc_words(proxy, Library(LIBRARY, "a library", [], [], []), Crypto([], []), pathlib.Path("p.c"))
    expect("a program that starts the proxy is linked with the unit that hands it the play's port, and with one proxy",
           str(PROXY_PORT) in words[3] and words[4] == [PROXY_WRAP]
           and [w for w in words[3] if "tcp_proxy" in w or w == str(PROXY)] == [str(PROXY)], words)
    if not sys.platform.startswith("linux") or shutil.which("cc") is None:
        return
    with tempfile.TemporaryDirectory(prefix="pico-upstream-selftest-") as tmp:
        top = pathlib.Path(tmp)
        built = probe_built(top)
        expect("a program compiled as zenoh-pico's are builds with the unit that gives it its addresses",
               not isinstance(built, str), built)
        if isinstance(built, str):
            return
        exe, zenohd = built

        def shown(addresses: str | None, *words: str) -> tuple[int, str]:
            env = {k: v for k, v in os.environ.items() if k != PLAY_ADDRESSES_ENV}
            done = subprocess.run([str(exe), "show", *words], stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                                  encoding="utf-8",
                                  env=env if addresses is None else {**env, PLAY_ADDRESSES_ENV: addresses})
            return done.returncode, done.stdout

        expect("a program told no addresses keeps those of its text",
               shown(None) == (0, "listen udp/224.0.0.224:7447#iface=lo\nconnect tcp/127.0.0.1:7447\nscout none\n"),
               shown(None))
        told = "224.0.0.224:7446>239.192.0.1:20002|224.0.0.224:7447>239.192.0.2:20003|tcp/127.0.0.1:7447>" \
               "tcp/127.0.0.1:40001|#iface=lo>#iface={A}"
        expect("a program told its play's addresses hands its session those, its default scouting group's among them, "
               "with its text as it was",
               shown(told) == (0, "listen udp/239.192.0.2:20003#iface={A}\nconnect tcp/127.0.0.1:40001\n"
                                  "scout udp/239.192.0.1:20002\n"), shown(told))
        expect("an address is replaced whole and over its own link: a longer port and another link stand",
               said_by(shown(told, "tcp/127.0.0.1:74470")[1], "connect") == ["tcp/127.0.0.1:74470"]
               and said_by(shown(told, "udp/127.0.0.1:7447")[1], "connect") == ["udp/127.0.0.1:7447"]
               and said_by(shown(told, "tcp/127.0.0.1:7447?x=1#iface=lo")[1], "connect")
               == ["tcp/127.0.0.1:40001?x=1#iface={A}"])
        expect("an entry that names no address ends the program rather than letting two plays meet",
               shown("nothing")[0] == -signal.SIGABRT and shown(">x")[0] == -signal.SIGABRT)
        program = "tests/z_test_fragment_tx.c"

        def at_once(sc: Scenario, mapped: bool, names: tuple[str, str],
                    of: AddressRange = ANY_ADDRESSES) -> list[PlayResult]:
            """Two plays of the probe at the same time, as two runs on one host make them, each told where they
            meet and which of the two it is."""
            out: list[PlayResult | None] = [None, None]
            meet = top / f"meet-{names[0]}"
            meet.mkdir()

            def one_play(i: int) -> None:
                work = top / names[i]
                work.mkdir()
                told_to = replace(sc.subject, args=(*sc.subject.args, str(meet), str(i)))
                try:
                    out[i] = play_at(replace(sc, subject=told_to), {"subject": exe}, zenohd, work, mapped, None, None,
                                     of, watch=Watch(Standing()))
                except TimeoutError as err:
                    out[i] = PlayResult(str(err), [], None, None)

            threads = [threading.Thread(target=one_play, args=(i,)) for i in (0, 1)]
            for thread in threads:
                thread.start()
            for thread in threads:
                thread.join()
            return [played for played in out if played is not None]

        routed = Scenario(Proc(program, ("routed",)), router_port=FIXED_ROUTER_PORT, scouts=True, bound_s=30.0)
        for of, names, whose in ((ANY_ADDRESSES, ("one", "other"), "addresses the runner picks"),
                                 (given, ("one-given", "other-given"), "addresses of one range given to both")):
            apart = at_once(routed, True, names, of)
            texts = [played.records[0].text if played.records else played.unmeasured for played in apart]
            mine = [said_by(text, "I am") for text in texts]
            routers = [said_by(text, "router") for text in texts]
            expect("two plays at once on one host's network each hear their own program alone and dial their own "
                   f"router, at {whose}",
                   all(played.records and played.records[0].status == 0 for played in apart)
                   and all(said_by(text, "heard") == me and len(me) == 1 for text, me in zip(texts, mine))
                   and mine[0] != mine[1] and len(routers[0]) == len(routers[1]) == 1 and routers[0] != routers[1]
                   and apart[0].port != apart[1].port
                   and (of is ANY_ADDRESSES or all(PORTS_FROM <= played.port < PORTS_END for played in apart)), texts)
        routers = [[(rec.role, rec.status, rec.starts) for rec in played.routers] for played in apart]
        networks = [played.network or {} for played in apart]
        expect("a play says what its router did and what its network counted as it started and as it ended",
               routers == [[("router", None, 1)]] * 2
               and all(net.get("own") is False and set(net) == {"own", "udp_at_start", "udp_at_end", *SOCKET_MEMORY_NAMES}
                       and all((net[when]["Udp"] is None) == (udp_counters()["Udp"] is None)
                               for when in ("udp_at_start", "udp_at_end"))
                       and (net["udp_at_start"]["Udp"] is None or net["udp_at_start"]["Udp"]["InDatagrams"]
                            <= net["udp_at_end"]["Udp"]["InDatagrams"]) for net in networks), (routers, networks))
        # A socket of its own that holds less than it is sent, for a program and for its router.
        drops = ("import pathlib, socket, time\nfull = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)\n"
                 "full.setsockopt(socket.SOL_SOCKET, socket.SO_RCVBUF, 1024)\nfull.bind(('127.0.0.1', 0))\n"
                 "for _ in range(64):\n    full.sendto(b'x' * 512, full.getsockname())\n")
        for name, text in (("dropper", f"#!{sys.executable}\n{drops}while not pathlib.Path('told').exists():\n"
                                       "    time.sleep(0.01)\n"),
                           ("zenohd-drops", zenohd.read_text(encoding="utf-8").replace("while True:",
                                                                                       f"{drops}while True:", 1)),
                           ("zenohd-ends", "#!/bin/sh\nexit 3\n")):
            (top / name).write_text(text, encoding="utf-8")
            (top / name).chmod(0o755)
        case = replace(SCRIPT_BY_ID["scripts/routed/tcp4"], bound_s=30.0)
        (top / "case").mkdir()
        played = play_at(case, {"client": top / "dropper"}, top / "zenohd-drops", top / "case", True, None,
                         watch=Telling(top / "case" / "told"))
        counted = udp_drop_table() is not None
        # Red where only a scenario's processes are read, or a script's router is not: the program ends once both were.
        expect("a script case's program and its router each say what the kernel dropped at their sockets and when, "
               "and the program when it ended",
               not played.unmeasured and not played.findings and len(played.records) == len(played.routers) == 1
               and played.records[0].ended_s == Telling.AFTER_S
               and all(bool(rec.drops) == counted and (rec.dropped_s is not None) == counted
                       for rec in played.records + played.routers), played)
        down = play_at(case, {"client": top / "dropper"}, top / "zenohd-ends", top / "case", True, None,
                       watch=Watch(Standing()))
        expect("a router that did not come up says the status it ended with beside a play that measured nothing",
               down.unmeasured != "" and [rec.status for rec in down.routers] == [3] and down.network is not None, down)
        if linux_network().sandbox:
            (top / "asks").write_text("#!/bin/sh\necho \"told $WZ_PICO_SELFTEST\"\n", encoding="utf-8")
            (top / "asks").chmod(0o755)
            (top / "boxed").mkdir()
            boxed = play_sandboxed(SCENARIO_BY_ID["tests/z_api_bytes_test"], {"subject": top / "asks"}, zenohd,
                                   top / "boxed", None, {"WZ_PICO_SELFTEST": "so"})
            # Red where the sandbox is asked for the play and not for what it was told, or keeps what it counted.
            expect("a play in a sandbox is told what its caller tells it, and hands back its own network's counters",
                   [rec.text for rec in boxed.records] == ["told so\n"] and boxed.network is not None
                   and boxed.network["own"] is True and boxed.network["udp_at_end"]["Udp"] is not None, boxed)
        # The same two with no addresses of their own meet, so the arm above reads the addresses and not a host
        # that carries no group.
        met = at_once(Scenario(Proc(program, ("alone",)), router=False, bound_s=30.0), False, ("a", "b"))
        texts = [played.records[0].text for played in met if played.records]
        expect("the same two plays at the addresses of their text hear each other",
               len(texts) == 2 and all(set(said_by(one, "I am")) < set(said_by(other, "heard"))
                                       for one, other in (texts, texts[::-1])), texts)
        (top / "proxy.c").write_text(
            '#include "utils/tcp_proxy.h"\n#include <stdio.h>\n'
            "int main(void) { return tcp_proxy_create(0, 0, 9000) != 0; }\n", encoding="utf-8")
        (top / "create.c").write_text(
            '#include "utils/tcp_proxy.h"\n#include <stdio.h>\n'
            "tcp_proxy_t *tcp_proxy_create(const char *a, const char *b, uint16_t port) {\n"
            '    (void)a; (void)b; printf("to %u\\n", (unsigned)port); return 0;\n}\n', encoding="utf-8")
        linked = subprocess.run(["cc", f"-I{top}", f"-I{PICO / 'tests'}", *[f"-D{call}" for call in PLAY_CALLS],
                                 "-o", str(top / "proxy"), str(top / "proxy.c"), str(top / "create.c"),
                                 str(PROXY_PORT), str(PLAY_ADDRESSES), str(top / "library.o"), PROXY_WRAP],
                                stdout=subprocess.PIPE, stderr=subprocess.STDOUT, encoding="utf-8", errors="replace")
        hands = [subprocess.run([str(top / "proxy")], stdout=subprocess.PIPE, encoding="utf-8",
                                env={**os.environ, PLAY_ADDRESSES_ENV: told_so}).stdout
                 for told_so in ("127.0.0.1:9000>127.0.0.1:20007", "127.0.0.1:9001>127.0.0.1:20007")] \
            if linked.returncode == 0 else []
        expect("the proxy dials the port its play gives the session in front of it",
               hands == ["to 20007\n", "to 9000\n"], (linked.stdout, hands))
        (top / "starts.c").write_text(
            '#include "utils/tcp_proxy.h"\n#include <arpa/inet.h>\n#include <stdio.h>\n#include <sys/socket.h>\n'
            "#include <unistd.h>\n"
            "int main(void) {\n    struct sockaddr_in at = {.sin_family = AF_INET};\n    socklen_t of = sizeof(at);\n"
            "    struct sockaddr *to = (struct sockaddr *)&at;\n"
            f"    int dials = socket(AF_INET, SOCK_STREAM, 0), hears = socket(AF_INET, SOCK_STREAM, 0);\n    alarm({HANGS:.0f});\n"
            "    at.sin_addr.s_addr = htonl(INADDR_LOOPBACK);\n"
            "    if (bind(hears, to, of) != 0 || listen(hears, 1) != 0 || getsockname(hears, to, &of) != 0) return 2;\n"
            "    int port = tcp_proxy_start(tcp_proxy_create(0, 0, ntohs(at.sin_port)), 0);\n"
            "    at.sin_port = htons((uint16_t)port);\n"
            "    /* Only the proxy's thread dials what hears here. */\n"
            "    int ran = port >= 0 && connect(dials, to, of) == 0 && accept(hears, 0, 0) >= 0;\n"
            '    printf("%d\\n", ran);\n    fflush(stdout);\n    return getchar() == 0;\n}\n', encoding="utf-8")
        # Red where the proxy is upstream's file, whose write to a session that closed ends the program, and
        # where the whole program is spared the signal, which would hide a library that raises it.
        blocked = {of: proxy_masks(top, of) for of in (PROXY, PICO / "tests" / "utils" / "tcp_proxy.c")}
        expect("the proxy's thread alone outlives a write to a session that closed, and upstream's does not",
               list(blocked.values()) == [[False, True], [False, False]], blocked)
        # Red when a receiver that can be sent nothing more is waited for to the scenario's bound.
        fed = replace(SCENARIO_BY_ID["tests/z_perf_tx"], witnesses=(), bound_s=40.0)
        for name, text in (("feeder", "exit 0"), ("waiter", f"echo '{fed.peer.ready}'\nexec sleep 86400")):
            (top / name).write_text(f"#!/bin/sh\n{text}\n", encoding="utf-8")
            (top / name).chmod(0o755)
        (top / "fed").mkdir()
        clock = Feeding()
        with PlayAddresses(True) as play_of, Watch(clock) as clock.watch:
            records = play(fed, {"subject": top / "feeder", "peer": top / "waiter"}, None, top / "fed", play_of,
                           clock.watch, 0.5)
        took = clock.now - STOOD_AT
        why = judge(fed, records, fed.bound_s, None)
        expect("a play whose receiver can be sent nothing more ends soon after its sender, and fails saying so",
               0.5 <= took < 0.5 + 2 * POLL_S and any("did not end within 10 s of the end of the subject" in w for w in why), (took, why))
        expect("the same receiver not said to be fed is held to the bound",
               any("did not end within 40 s" in w for w in judge(replace(fed, fed_by=None), records, 40.0, None)))


def seconds_selftest(expect, refused) -> None:
    """The waits a restore case is bounded by, and the record of what scenarios took."""
    class Counted(RestorePlay):
        """The steps of a restore test as `RestorePlay` plays them, counted and not played."""

        def __init__(self) -> None:
            self.steps = [0, 0, 0]
            self.proxy = types.SimpleNamespace(block=lambda: None, unblock=lambda: None, upstream=None)
            self.received = self.alive = self.dropped = ()
            self.runs = {role: types.SimpleNamespace(text=lambda: "") for role in ("pub", "sub", "watcher", "token")}

        def router_up(self) -> None:
            self.steps[0] += 1

        def wait(self, held, why: str) -> None:
            self.steps[1] += 1

        def pause(self, seconds: float) -> None:
            self.steps[2] += 1

        def router_down(self) -> None:
            pass

        def start_role(self, role: str) -> None:
            pass

        def count(self, line: str) -> int:
            return 0

        def alive_check(self) -> None:
            pass

    counted = {}
    for test in RESTORE_STEPS:
        play_of = Counted()
        getattr(play_of, test[len("test_"):])(*([1.0] if test != "test_liveliness_drop" else []))
        counted[test] = tuple(play_of.steps)
    expect("a restore test's bound counts every router it starts, every line it waits for and every pause it makes",
           counted == RESTORE_STEPS and {test for test, _ in RESTORE_CALLS} == set(RESTORE_STEPS), counted)
    text = (PICO / RESTORE).read_text(encoding="utf-8")
    expect("the restore script's waits are the ones its bounds are made of",
           float(script_constant(PICO, RESTORE, ScriptText(None, "WAIT_MESSAGE_TIMEOUT_S"))) == RESTORE_WAIT_S
           and float(script_constant(PICO, RESTORE, ScriptText(None, "ROUTER_INIT_TIMEOUT_S"))) == RESTORE_INIT_S
           and f"time.sleep({RESTORE_LIVELINESS_PAUSE_S:.0f})" in text[text.index("def test_liveliness_drop"):])
    record = seconds_record()
    known = {host: {sc.id for multi in BOTH_ARMS for sc in selected(host, None, None, multi)} for host in HOSTS}
    strange = [f"{row['host']}: {sc_id}" for row in record["runs"] for sc_id in row["seconds"]
               if sc_id not in known[row["host"]]]
    expect("the record of seconds is of scenarios its hosts play, each run named",
           not strange and all(row["source"] for row in record["runs"]), strange)
    log = ("x pico-upstream on windows x64: L is zenoh-pico's multi-threaded arm; 2 scenario(s) of that arm play\n"
           "x pico-upstream on windows x64: c11/z_pub: its turn took 2.5 s\n"
           "pico-upstream on windows x64: tests/z_a: its turn took 10.0 s\n")
    further = log.splitlines()[0] + "\npico-upstream on windows x64: tests/z_a: its further pairs took 1.5 s\n"
    old = {"host": "windows", "width": "x64", "arm": "multi-threaded", "source": "s0", "seconds": {"gone": 1.0}}
    kept = {**old, "width": "x86"}
    made = recorded({"runs": [old, kept]}, [log, further], "s1")
    expect("the parts of a run are one row of the record, in the place of the row of its host, width and arm",
           made["runs"] == [{**old, "source": "s1", "seconds": {"c11/z_pub": 2.5, "tests/z_a": 11.5}}, kept], made)
    expect("a log that says no scenario's seconds, and logs of two widths, are refused",
           refused(lambda: recorded({"runs": []}, ["nothing"], "s"))
           and refused(lambda: recorded({"runs": []}, [log, log.replace("x64", "x86")], "s")))
    for instrument in (Instrumentation.with_coverage("block"), Instrumentation.under_sanitizer("thread"), NONE):
        said = io.StringIO()
        with contextlib.redirect_stdout(said):
            say_instrumentation(Linux(), Library(LIBRARY, "w", [], [], [], instrumentation=instrument))
        expect("the seconds of a run are no record of its scenarios' where its library was instrumented, which the run "
               f"says ({instrument.word or 'none'})",
               refused(lambda said=said: recorded({"runs": []}, [said.getvalue() + log], "s")) == bool(instrument),
               said.getvalue())
    expect("a scenario's measured seconds are read by host, arm and width",
           measured_seconds(made, "windows", True, "tests/z_a") == {"x64": 11.5}
           and measured_seconds(made, "windows", False, "tests/z_a") == {}
           and measured_seconds(made, "linux", True, "tests/z_a") == {})


def parts_selftest(expect, refused) -> None:
    """A run played in parts: that the parts make the whole, how even they are and what they are made by, and
    that the wrapper and the lane that play them ask for every one."""
    record = seconds_record()
    for host_name, width, control in (("linux", Linux.width, True), ("windows", "x64", True), ("windows", "x86", True),
                                      ("linux", Linux.width, False), ("windows", "x64", False)):
        whole = selected(host_name, None, None, True)
        seconds = part_seconds(record, host_name, width, True, whole, control)
        for count in (1, 2, 3, 5):
            parts = parts_of(whole, seconds, count)
            placed = [sc.id for part in parts for sc in part]
            # Red when a scenario is dropped or played twice, or a part plays in another order than the run.
            expect(f"the {count} part(s) of a {host_name} {width} run hold each scenario once, in the run's order",
                   sorted(placed) == sorted(sc.id for sc in whole) and all(parts)
                   and all([sc for sc in whole if sc in part] == part for part in parts), placed)
            # Red when a scenario the run leaves unplayed is given the seconds it takes where it is played: the
            # longest pair is one of these without the control, and would be a part of its own.
            expect(f"each of the {count} part(s) of a {host_name} {width} run "
                   f"{'with' if control else 'without'} the control plays a scenario",
                   all(any(not unplayed(host_name, sc, control) for sc in part) for part in parts), parts)
            expect(f"the scenarios one part is to hold are in one of the {count} part(s) of a {host_name} {width} run",
                   all(len({n for n, part in enumerate(parts) if {sc.id for sc in part} & set(row)}) == 1
                       for row in ONE_PART))
        loads = [sum(seconds.get(sc.id, 0.0) for sc in part) for part in parts_of(whole, seconds, 2)]
        longest = max([*seconds.values(), *(sum(seconds.get(i, 0.0) for i in row) for row in ONE_PART)])
        # Red when the parts are made by how many scenarios they hold and not by how long those take.
        expect(f"the longer of the two parts of a {host_name} {width} run lasts within a twentieth of half the "
               "run, or of the longest scenarios no part can divide",
               max(loads) <= 1.05 * max(sum(loads) / 2, longest), (loads, longest))
    three = [SCENARIO_BY_ID[i] for i in ("c11/z_pub", "c11/z_sub", "tests/z_api_bytes_test")]
    row = {"host": "linux", "width": "w1", "arm": ARM_WORDS[True], "source": "s",
           "seconds": {"c11/z_pub": 10.0, "c11/z_sub": 30.0}}
    bound = {sc.id: plays_bound(sc, False, True) for sc in three}
    share = 40.0 / (bound["c11/z_pub"] + bound["c11/z_sub"])
    read = part_seconds({"runs": [row]}, "linux", "w1", True, three, True)
    expect("a scenario no run was read of is taken to last of its bound what the measured ones took of theirs",
           read == {"c11/z_pub": 10.0, "c11/z_sub": 30.0,
                    "tests/z_api_bytes_test": bound["tests/z_api_bytes_test"] * share}, read)
    expect("another width's run serves where none of this width was read, and the bounds alone where none was",
           part_seconds({"runs": [row]}, "linux", "w2", True, three, True) == read
           and part_seconds({"runs": [row]}, "linux", "w1", False, three, True) == bound
           and part_seconds({"runs": []}, "linux", "w1", True, three, True) == bound)
    even = parts_of(three, {"c11/z_pub": 10.0, "c11/z_sub": 30.0, "tests/z_api_bytes_test": 15.0}, 2)
    expect("the longest goes first, and each to the part with the least so far",
           [[sc.id for sc in part] for part in even] == [["c11/z_sub"], ["c11/z_pub", "tests/z_api_bytes_test"]], even)
    expect("scenarios of no length still leave no part empty",
           all(parts_of(three, dict.fromkeys(bound, 0.0), 3)))
    expect("more parts than there are scenarios to place are refused",
           refused(lambda: parts_of(three, bound, 4))
           and refused(lambda: parts_of([SCENARIO_BY_ID[i] for i in ONE_PART[0]], dict.fromkeys(ONE_PART[0], 1.0), 2)))
    # Red when a scenario no part plays is counted as one to give a part.
    pair = [SCENARIO_BY_ID[i] for i in ("tests/z_open_test", "tests/z_multi_queryable_test")]
    left = part_seconds({"runs": []}, "windows", "x64", True, [*pair, *three], False)
    expect("scenarios left unplayed are placed after the others and make no part of their own",
           set(left) == {sc.id for sc in three}
           and all(set(part) & set(three) for part in map(frozenset, parts_of([*pair, *three], left, 3)))
           and refused(lambda: parts_of([*pair, *three], left, 4)))
    # Red when a run without the control weighs the perf pair by the pairs a run with it plays.
    timed_pair = [SCENARIO_BY_ID[i] for i in ONE_PART[0]]
    weighed = part_seconds(record, "windows", "x64", True, timed_pair, False)
    expect("a scenario some machines cannot carry is weighed, without the control, by the library's one play",
           weighed == {sc.id: plays_bound(sc, False, False) for sc in timed_pair}
           and part_seconds(record, "windows", "x64", True, timed_pair, True) != weighed, weighed)
    expect("a part is named K/N, from the first to the last of them",
           part_asked("1/2") == (1, 2) and part_asked("12/12") == (12, 12)
           and all(refused(lambda text=text: part_asked(text))
                   for text in ("", "1", "0/2", "3/2", "1/0", "a/b", "1/2/3", " 1/2", "-1/2", "01/2")))
    expect("a build plays nothing, so it takes no part; a replay and a run of a host library do",
           arguments_refused(argparse.Namespace(package=None, host_library="p", zenohd=None, build_into="d", part="1/2"))
           and not arguments_refused(argparse.Namespace(package=None, host_library=None, zenohd=None, prebuilt="d",
                                                        part="1/2"))
           and not arguments_refused(argparse.Namespace(package=None, host_library="p", zenohd=None, part="1/2")))
    expect("the whole list, of every host and arm, has no parts",
           refused(lambda: cmd_list(argparse.Namespace(host_library=None, prebuilt=None, part="1/2"))))
    said = io.StringIO()
    asked = argparse.Namespace(part="2/2")
    host = types.SimpleNamespace(name="linux", width=Linux.width)
    whole = selected("linux", None, None, True)
    library = Library(LIBRARY, "w", [], [], [], multi=True)
    with contextlib.redirect_stdout(said):
        mine = played_part(asked, host, library, whole)
        every = played_part(argparse.Namespace(), host, library, whole)
    expect("a run asked for a part plays that part and says how much of the whole it is, and one asked for none "
           "plays the whole",
           mine == parts_of(whole, part_seconds(record, "linux", Linux.width, True, whole, True), 2)[1]
           and every == whole
           and said.getvalue().count(f"part 2 of 2: {len(mine)} of the {len(whole)} scenario(s)") == 1, said.getvalue())

    # The wrapper as a caller runs it, with a python3 that prints the words it was given.
    if sys.platform.startswith("linux") and (PICO / "CMakeLists.txt").is_file():
        with tempfile.TemporaryDirectory(prefix="pico-upstream-selftest-") as tmp:
            echo = pathlib.Path(tmp) / "python3"
            echo.write_text('#!/bin/sh\nshift\necho "$*"\n', encoding="utf-8")
            echo.chmod(0o755)

            def wrapped(*words: str, **named: str) -> str:
                env = {name: value for name, value in os.environ.items()
                       if name not in ("WZ_ZENOHD_BIN", "WZ_MBEDTLS_PREFIX")}
                env.update(named, PATH=f"{tmp}{os.pathsep}{env['PATH']}")
                done = subprocess.run(["bash", str(ROOT / "scripts" / "pico-upstream-programs.sh"), *words], env=env,
                                      cwd=tmp, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, encoding="utf-8")
                return done.stdout.strip() if done.returncode == 0 else f"exit {done.returncode}"

            named = {"WZ_ZENOHD_BIN": "/z", "WZ_MBEDTLS_PREFIX": "/m"}
            got = [wrapped(), wrapped("p", "--", "--until", "9", **named),
                   wrapped("p", "--", "--build-into", "/t", **named), wrapped("--", "--build-into=/t", **named),
                   wrapped("--prebuilt", "/t", "--", "--part", "1/2", **named), wrapped("--prebuilt", "/t"),
                   wrapped("--prebuilt")]
            expect("the wrapper hands a run the router and the prefix its environment names, a build no router, and a "
                   "replay no library and no prefix to build over",
                   got == ["--host-library host-peer-ext-admin", "--host-library p --zenohd /z --mbedtls /m --until 9",
                           "--host-library p --mbedtls /m --build-into /t",
                           "--host-library host-peer-ext-admin --mbedtls /m --build-into=/t",
                           "--prebuilt /t --zenohd /z --part 1/2", "--prebuilt /t", "exit 2"], got)
            here = os.path.realpath(tmp)
            files = [wrapped("a.conf"), wrapped("/k/a.conf")]
            expect("the wrapper hands a profile file by the place its caller names it from",
                   files[1] == "--host-library /k/a.conf" and files[0].endswith("/a.conf")
                   and os.path.realpath(files[0].removeprefix("--host-library ")) == f"{here}/a.conf", files)
    lane = (ROOT / "scripts" / "run-ci.sh").read_text(encoding="utf-8")
    lane = lane[lane.index("\nlayer_zpu_pico_upstream_linux() {"):]
    lane = lane[:lane.index("\n}\n")]
    played = re.findall(r"--part ([0-9]+)/([0-9]+)", lane)
    expect("the lane that plays the programs in parts plays every part, as many at once as there are",
           {n for _, n in played} == {str(len(played))}
           and [k for k, _ in played] == [str(k) for k in range(1, len(played) + 1)]
           and f"_runci_legs_at_once {len(played)} " in lane, played)
    # Red when the night builds a router another job has built, or a job looks for the entry the router job
    # saves under other paths or another key than it was saved with, or saves one it built under other paths than
    # it looked for it by, or a part is left to provide a router of its own.
    flows = {name: (WORKFLOWS / f"{name}.yml").read_text(encoding="utf-8") for name in ("ci", "nightly")}
    night = flows["nightly"][flows["nightly"].index("\n  pico-upstream-linux:\n"):]
    night = night[:night.index("--layer Zpu")]
    # What a cache step is given: its paths, and its key.
    given = r"        with:\n(?: +#.*\n)*          path: \|\n((?: {12}target/\S+\n)+)(?: +#.*\n)*          key: "
    restore = r"uses: actions/cache/restore@v4\n" + given + r"(.+)\n"
    made = re.compile(r"        id: (\S+)\n(?: +#.*\n)*        " + restore)
    save = re.compile(r"uses: actions/cache/save@v4\n" + given
                      + r"\$\{\{ steps\.(\S+)\.outputs\.cache-primary-key \}\}\n")

    def routers(text: str) -> list[tuple[str, str]]:
        """The router's entries `text` restores, by the router's own path or by its key."""
        return [(paths, key) for paths, key in re.findall(restore, text)
                if "            target/zenohd\n" in paths or re.match(r"zenohd-\S+-src-", key)]

    def unlike(text: str) -> list[tuple[str, str]]:
        """The router's entries a job of `text` saves under the key of its restore and under other paths."""
        out = []
        for job in re.split(r"\n(?=  [a-z0-9-]+:\n)", text):
            took = {step: (paths, key) for step, paths, key in made.findall(job) if (paths, key) in routers(job)}
            out += [(paths, step) for paths, step in save.findall(job) if step in took and took[step][0] != paths]
        return out

    def misread(ci: str, nightly: str) -> list[tuple[str, str]]:
        """The router's entries a job of either workflow restores that are not of the paths and the key the
        router job saves its own by, every one where it saves none, and those one saves `unlike` its restore."""
        router = ci[ci.index("\n  router:\n") + 1:]
        router = router[:re.search(r"\n  [a-z0-9-]+:\n", router).start()]
        saved = [(paths, key) for step, paths, key in made.findall(router)
                 if routers(router) == [(paths, key)] and (paths, step) in save.findall(router)]
        return [read for read in routers(ci) + routers(nightly) if [read] != saved] + unlike(ci) + unlike(nightly)

    found = misread(**flows)
    expect("the night's lane, as every job that restores the router the router job saved, looks for it by its "
           "paths and its key", len(routers(night)) == 1 and not found, found)
    # Each path and each key with a part of it taken out, the router job's own save among them.
    parts = [(flow, part.span()) for flow, text in flows.items()
             for part in re.finditer(r" {12}target/zenohd-build/zenoh-src\n|(?<=[0-9])-src(?=-ubuntu)", text)]
    passed = [part for part in parts
              if not misread(**(flows | {part[0]: flows[part[0]][:part[1][0]] + flows[part[0]][part[1][1]:]}))]
    expect("a job that looks for the router by other paths or another key than it was saved with is told",
           len(parts) > 2 and not passed, passed)
    expect("where no entry is restored the night's lane has the channel the router's release names to build it with",
           "upstream_release_distance.py --toolchain eclipse-zenoh/zenoh" in night
           and 'rustup toolchain install "$channel"' in night)
    expect("each part is handed the router the lane made",
           lane.count('env WZ_ZENOHD_BIN="$router"') == len(played), lane)


def package_tree_selftest(expect, refused) -> None:
    """A tree built once from a Windows package: what it is held to, and that it plays on hosts whose
    adapters are named otherwise."""
    said = ("VCToolsVersion=14.52.37025\nWindowsSDKVersion=10.0.26100.0\\\ncmake version 4.5.1\n\n"
            "CMake suite maintained by Kitware\n")
    nothing = {"MSVC toolset": "absent", "cmake": "absent", "Windows SDK": "absent"}
    expect("the toolset, the CMake and the SDK a Windows host builds with are read off what it says of them",
           windows_toolchain(said) == {"MSVC toolset": "14.52.37025", "cmake": "4.5.1", "Windows SDK": "10.0.26100.0"}
           and windows_toolchain("") == nothing == windows_toolchain("VCToolsVersion=\nWindowsSDKVersion=\n"),
           (windows_toolchain(said), windows_toolchain("VCToolsVersion=\nWindowsSDKVersion=\n")))
    variables = windows_variables("cmake version 4.5.1\nINCLUDE=C:\\a;C:\\b\nLIBPATH=x=y\nLIBRARY=z\nCL=\n_link_=/OPT:REF\n"
                                  "CMAKE_GENERATOR=Ninja\nCCACHE=1\nSECRET=s\n")
    expect("the variables that change what cl, link and CMake make are read, by their names in upper case, and no other",
           variables == {"INCLUDE": "C:\\a;C:\\b", "LIBPATH": "x=y", "_LINK_": "/OPT:REF", "CMAKE_GENERATOR": "Ninja"},
           variables)
    word = pwp.Source("a" * 40, True, 1, *["b" * 40] * 3).word()
    held = os.environ.get(pwp.SOURCE_ENV)
    try:
        os.environ[pwp.SOURCE_ENV] = word
        real = pwp.holds_git
        pwp.holds_git = lambda root: False  # a machine sent the files and no git
        facts = {"name": "wz", "commit": "c", "sha256": "d"}
        inputs = package_inputs(facts, "x64")
        expect("a package's tree is named by the checkout's commit, the package, the width and the pinned tools",
               inputs == {"host": "windows", "width": "x64", "source": "a" * 40, "package": facts,
                          "toolchain": {"MSVC toolset": pwp.MSVC_TOOLSET, "cmake": pwp.CMAKE_VERSION}}, inputs)
        os.environ[pwp.SOURCE_ENV] = pwp.Source("a" * 40, False, 1, *["b" * 40] * 3).word()
        expect("a checkout changed over its commit names no tree built once",
               refused(lambda: package_inputs(facts, "x64")))
    finally:
        pwp.holds_git = real
        if held is None:
            os.environ.pop(pwp.SOURCE_ENV, None)
        else:
            os.environ[pwp.SOURCE_ENV] = held
    differ = inputs_differ(inputs, {**inputs, "width": "x86", "source": "e", "package": {**facts, "sha256": "f"},
                                    "toolchain": {**inputs["toolchain"], "cmake": "4.0"}})
    expect("another width, package, commit or tool is each named",
           len(differ) == 4 and "the width" in differ[0] and "the package's sha256 (built from d, asked of f)" == differ[1]
           and "the source tree" in differ[2] and differ[3].startswith("cmake"), differ)
    expect("a Windows tree's package and width are asked of no Linux one, and a width of nothing but a tree",
           not arguments_refused(argparse.Namespace(package="z", host_library=None, zenohd="r", prebuilt="d", width="x64"))
           and arguments_refused(argparse.Namespace(package="z", host_library=None, zenohd="r", width="x64"))
           and not arguments_refused(argparse.Namespace(package="z", host_library=None, zenohd=None, build_into="d"))
           and arguments_refused(argparse.Namespace(package="z", host_library="p", zenohd=None, build_into="d"))
           and (sys.platform == "win32" or all(refused(lambda given=given: read_asked(argparse.Namespace(
               prebuilt="d", **given))) for given in ({"package": "z", "width": None}, {"package": None, "width": "x64"}))))
    with tempfile.TemporaryDirectory(prefix="pico-upstream-selftest-") as tmp:
        top = pathlib.Path(tmp)
        archive = top / "p.zip"
        with zipfile.ZipFile(archive, "w") as zipped:
            zipped.writestr("wz/manifest.json", json.dumps({"name": "wz", "core": {"commit": "c"}}))
        expect("a package is named by its name, its core's commit and its zip's digest; another file is refused",
               package_facts(archive) == {"name": "wz", "commit": "c",
                                          "sha256": hashlib.sha256(archive.read_bytes()).hexdigest()}
               and refused(lambda: package_facts(pathlib.Path(__file__))))
        if not sys.platform.startswith("linux") or shutil.which("cc") is None:
            return
        probe = probe_built(top)
        if isinstance(probe, str):
            return  # `addresses_selftest` says it
        scratch, tree = top / "scratch", top / "tree"
        libs = {}
        for letter in (LIBRARY, REFERENCE):
            where = scratch / "deep" / letter / "include"
            (where / "zenoh-pico").mkdir(parents=True)
            (where / "zenoh-pico" / "config.h").write_text("", encoding="utf-8")
            dll = scratch / f"{letter}.dll"
            dll.write_text(letter, encoding="utf-8")
            libs[letter] = Library(letter, letter, [where], ["x.lib"], [dll])
        path = "tests/z_test_fragment_tx.c"
        work = scratch / "build" / LIBRARY / "tests" / "z_test_fragment_tx"
        work.mkdir(parents=True)
        shutil.copy2(probe[0], work / "z_test_fragment_tx")
        shutil.copy2(scratch / "W.dll", work / "W.dll")
        tree.mkdir()
        place_prebuilt(scratch, tree, prebuilt_manifest(scratch, inputs, ["tests"], libs, {
            (path, LIBRARY): Built(work / "z_test_fragment_tx")}), libs)
        shutil.rmtree(scratch)
        expect("a package's tree holds each program with the library's DLL beside it",
               (tree / "build/W/tests/z_test_fragment_tx/W.dll").read_text(encoding="utf-8") == "W"
               and (tree / "include-W/zenoh-pico/config.h").is_file())

        class Named:
            """A Windows host whose adapter that sends the group is named `adapter`."""

            name, width = "windows", "x64"

            def __init__(self, adapter: str | None) -> None:
                self.adapter = adapter

            def group_adapter(self) -> str | None:
                return self.adapter

        heard = {}
        shows = Scenario(Proc(path, ("show",)), router=False, bound_s=30.0)
        for adapter in ("{A}", "{B}", None):
            _, read, prebuilt = read_prebuilt(tree, lambda built: built)
            runner = Runner(Named(adapter), read[LIBRARY], read[REFERENCE], probe[1], top / f"runs{adapter}", True,
                            prebuilt=prebuilt)
            played = runner.played(shows, {"subject": runner.build(path, LIBRARY).exe}, "t")
            heard[adapter] = said_by(played.records[0].text, "listen")[0].rsplit("#", 1)[1] if played.records \
                else played.unmeasured
        # Red when a program holds anything of the host that built it: one tree, hosts whose adapters differ.
        expect("one tree built once plays on two hosts whose adapters are named otherwise, each program naming its "
               "host's, and measures nothing on a host that has none to name",
               heard["{A}"] == "iface={A}" and heard["{B}"] == "iface={B}" and "no adapter that is up" in heard[None],
               heard)


def let_go_of_freed() -> None:
    """Give the machine back what this process freed and its C library keeps. The first run after this tool or a
    module it reads changed compiles it here, and glibc keeps those pages under what the modules hold: that run
    held 58 MB more than the next one from its start to its end, and went past the tool's budget."""
    if sys.platform.startswith("linux"):
        # Another C library than glibc has no such call.
        with contextlib.suppress(AttributeError):
            ctypes.CDLL(None).malloc_trim(0)


def freed_selftest(expect) -> None:
    if not sys.platform.startswith("linux") or not hasattr(ctypes.CDLL(None), "malloc_trim"):
        return

    def held_kb() -> int:
        return int(re.search(r"^RssAnon:\s+(\d+)", pathlib.Path("/proc/self/status").read_text(), re.M)[1])

    # Red if what was freed under a piece that stands is kept: 16 MB in pieces under what glibc maps apart.
    pieces = [b"x" * 65536 for _ in range(256)]
    most = held_kb()
    del pieces[:-1]
    let_go_of_freed()
    expect("what the process freed goes back to the machine", most - held_kb() > 8192 and len(pieces) == 1,
           (most, held_kb()))


def selftest() -> int:
    ok = bad = 0

    def expect(name: str, cond: bool, detail: object = "") -> None:
        nonlocal ok, bad
        if cond:
            ok += 1
        else:
            bad += 1
            print(f"  pico-upstream selftest FAIL: {name} {detail}", file=sys.stderr)
        # An arm may be the first to read a module, compiled here, or to resolve a profile.
        let_go_of_freed()

    def refused(call) -> bool:
        try:
            call()
        except Refusal:
            return True
        return False

    findings = table_findings(PICO)
    expect("the table holds against the vendored tree", findings == [], findings)
    freed_selftest(expect)
    addresses_selftest(expect, refused)
    seconds_selftest(expect, refused)
    package_tree_selftest(expect, refused)
    kept_tree_selftest(expect, refused)
    planned_build_selftest(expect)
    parts_selftest(expect, refused)
    if (PICO / "CMakeLists.txt").is_file():
        moved = {path: (line, text) for path, (line, text) in MSVC_C_INIT_SITES.items()
                 if (PICO / path).read_text(encoding="utf-8").splitlines()[line - 1].strip() != text}
        expect("each line cited as one MSVC's cl cannot compile reads its text in the vendored tree", not moved, moved)
    expect("each scenario declared not carried for MSVC's C2099 cites the line in the vendored tree",
           all(any(f"vendor/zenoh-pico/{path}:{line}`" in why for path, (line, _) in MSVC_C_INIT_SITES.items())
               for why in HOST_CANNOT_CARRY.values() if "C2099" in why))
    if (PICO / "CMakeLists.txt").is_file():
        drifted = {path: (line, text) for path, (line, text) in UNTERMINATED_PARSE_SITES.items()
                   if (PICO / path).read_text(encoding="utf-8").splitlines()[line - 1].strip() != text}
        expect("each line the multi-queryable test's parse is cited by reads its text in the vendored tree",
               not drifted, drifted)
    expect("the multi-queryable test is declared not carried on Windows alone, for the parse its own text makes",
           HOST_CANNOT_CARRY.get(("windows", "tests/z_multi_queryable_test")) == _unterminated_parse()
           and ("linux", "tests/z_multi_queryable_test") not in HOST_CANNOT_CARRY)
    if (PICO / "CMakeLists.txt").is_file():
        strayed = {name: (path, line, text) for name, (path, line, text) in REFUSED_OPEN_SITES.items()
                   if (PICO / path).read_text(encoding="utf-8").splitlines()[line - 1].strip() != text}
        expect("each line the open test's two refused connects are cited by reads its text in the vendored tree",
               not strayed, strayed)
    expect("the open test is declared not carried on Windows alone, for the two refused connects its open waits out",
           HOST_CANNOT_CARRY.get(("windows", "tests/z_open_test")) == _refused_open()
           and ("linux", "tests/z_open_test") not in HOST_CANNOT_CARRY)
    import lane_decl  # the lanes' declaration, read for what the lane that runs these programs declares
    entries, _ = lane_decl.parse((ROOT / lane_decl.DECL_PATH).read_text(encoding="utf-8"))
    lane = [e for e in entries if e.fn == "layer_zpu_pico_upstream_linux"]
    built_from = {p.relative_to(ROOT).as_posix() for p in (PICO, VENDORED_MBEDTLS, VENDORED_CRYPTO)}
    expect("the lane that runs these programs declares each submodule they build from, so its pointer keys it",
           len(lane) == 1 and built_from <= set(lane[0].decl), lane)
    expect("a hosted runner, a sandbox already entered and a caller that asks for it play on the process's own "
           "network, with no probe, and say why",
           all(not given.sandbox and given.why for given in (
               linux_network(environ={"GITHUB_ACTIONS": "true"}), linux_network(environ={"WZ_NETNS_SANDBOX": "1"}),
               linux_network(True, {}))))
    expect("the programs left out for zenoh-pico's private layer are the three API tests that read it",
           private_internals() == {"tests/z_api_admin_space_test.c", "tests/z_api_source_info_test.c",
                                   "tests/z_api_timestamp_test.c"}, private_internals())
    arms = Runner(Linux(), Library(LIBRARY, "w", [], [], []), Library(REFERENCE, "p", [], [], []),
                  pathlib.Path("zenohd"), pathlib.Path("."), True).libs
    expect("a runner holds the library under test and the reference by their two letters",
           sorted(arms) == sorted([LIBRARY, REFERENCE]) and LIBRARY != REFERENCE, sorted(arms))
    expect("the nightly a sanitizer builds with is the channel crates/wz-fuzz pins, and a text naming none is "
           "refused", nightly_channel(NIGHTLY_PINS.read_text(encoding="utf-8")).startswith("nightly")
           and nightly_channel('[toolchain]\nchannel = "nightly-2026-01-02"\n') == "nightly-2026-01-02"
           and refused(lambda: nightly_channel("[toolchain]\n")))
    under_asan, under_tsan = Instrumentation.under_sanitizer("address"), Instrumentation.under_sanitizer("thread")
    built_under = host_build_command(["z"], [], "x86_64-unknown-linux-gnu", under_asan, {"WZ_ARTIFACT_ROOT": "/t"})
    plain_build = host_build_command(["z"], [], "x86_64-unknown-linux-gnu", NONE, {"WZ_ARTIFACT_ROOT": "/t"})
    expect("a library under a sanitizer rebuilds its standard library with the abort runtime, gives the flags to "
           "the host's target beside the configuration's own, and builds in a directory of its own; the rest of "
           "its command is the package build's",
           built_under[len(plain_build) - 2:] == [
               "--config", 'unstable.build-std=["std", "panic_abort"]', "--config",
               'target.x86_64-unknown-linux-gnu.rustflags=["-Zsanitizer=address", "-Cforce-frame-pointers=yes"]',
               "--target-dir", "/t/target/pico-upstream-address"]
           and plain_build[-2:] == ["--target-dir", "/t/target"]
           and built_under[:len(plain_build) - 2] == plain_build[:-2], built_under)
    expect("a library under nothing is built by the checkout's toolchain, and an instrumented one by the pinned "
           "nightly", library_toolchain(NONE) == {}
           and library_toolchain(under_tsan)["RUSTUP_TOOLCHAIN"].startswith("nightly"))
    expect("a program under a sanitizer is compiled with the C compiler's and linked with the nightly's runtime, "
           "whole and exported, after the library",
           sanitized_compile("thread") == ["-fsanitize=thread", "-fno-omit-frame-pointer", "-g", "-c"]
           and sanitized_link(pathlib.Path("/r/librustc-x_rt.tsan.a"))[:4]
           == ["-Wl,--whole-archive", "/r/librustc-x_rt.tsan.a", "-Wl,--no-whole-archive", "-Wl,--export-dynamic"])
    def library_image(called: list[str]) -> bytes:
        return elf_facts.build_test_elf(soname="libl.so", symbols=[(name, False, True) for name in called])

    asan_image = library_image(["__asan_init", "malloc"])
    expect("a library is read as instrumented by the runtime's load call it makes, and only that sanitizer's",
           under_asan.lacks(asan_image) == [] and under_tsan.lacks(asan_image) == ["the call of __tsan_init"]
           and under_asan.lacks(library_image(["malloc"])) != [] and NONE.lacks(library_image(["malloc"])) == [])
    reports = [Record("subject", Proc("t.c"), 1, "up\n==7==ERROR: AddressSanitizer: heap-use-after-free on x\nmore\n"),
               Record("peer", Proc("p.c"), 0, "WARNING: ThreadSanitizer: data race (pid=9)\n"),
               Record("other", Proc("o.c"), 0, "", err="SUMMARY: ThreadSanitizer: data race /w/f.c:3 in g\n"),
               Record("quiet", Proc("q.c"), 0, "runtime error: none here\n")]
    found_reports = sanitizer_findings(reports, {"subject", "other", "quiet"})
    expect("a report is read from the output and the standard error of a process built against the library, its "
           "first line said, and not from a peer's or a process that printed none",
           found_reports == ["the subject printed a sanitizer's report: ==7==ERROR: AddressSanitizer: "
                             "heap-use-after-free on x",
                             "the other printed a sanitizer's report: SUMMARY: ThreadSanitizer: data race /w/f.c:3 in g"],
           found_reports)

    a_play = SCENARIO_BY_ID["c11/z_pub"]

    def instrumented_runner(instrument: Instrumentation) -> Runner:
        return Runner(Linux(), Library(LIBRARY, "w", [], [], [], instrumentation=instrument),
                      Library(REFERENCE, "p", [], [], []),
                      pathlib.Path("zenohd"), pathlib.Path("."), True)

    expect("a run reads the reports only of a library built under a sanitizer",
           instrumented_runner(NONE).reported(a_play, reports, {"subject"}, pathlib.Path(".")) == []
           and len(instrumented_runner(under_asan).reported(a_play, reports, {"subject"}, pathlib.Path("."))) == 1)
    raced_play = SCENARIO_BY_ID["tests/z_client_test"]
    own = races_of(raced_play)

    def line_of(path: str, function: str, variable: str) -> int:
        """The first line of `function` in the compiled text of `path` that names `variable`; 0 where none does."""
        inside = False
        for at, line in enumerate(raced_text(path), 1):
            inside = (inside or re.match(rf"(?!\s)[^;#]*\b{function}\([^;]*$", line) is not None) and line != "}"
            if inside and variable in re.findall(r"\w+", line):
                return at
        return 0

    def stack(function: str, file: str, line: int, module: str = "z_client_test") -> str:
        return (f"    #0 {function} {file}:{line}:9 ({module}+0x1f) (BuildId: 0a)\n"
                f"    #1 <wz_capi_pico::ffi::InCallback>::run_thin wz.0-cgu.0 (libwz_capi_pico.so+0xed0a6) (BuildId: 5b)\n")

    def race_report(first: str, second: str, kind: str = "data race") -> str:
        return (f"{'=' * 18}\nWARNING: ThreadSanitizer: {kind} (pid=7)\n  Read of size 4 at 0x5a by main thread:\n{first}\n"
                f"  Previous atomic write of size 4 at 0x5a by thread T4 (mutexes: write M0):\n{second}\n"
                f"  Location is heap block of size 256 at 0x72 allocated by main thread:\n"
                f"    #0 calloc /rustc/llvm/src/llvm-project/compiler-rt/lib/tsan/rtl/tsan_interceptors_posix.cpp:692:5 (z+0x3f)\n"
                f"    #1 __wrap_tcp_proxy_create /w/play_proxy_port.c:30:12 (z+0x39)\n\n"
                f"SUMMARY: ThreadSanitizer: {kind} /w/z_client_test.c:9 in main\n{'=' * 18}\n")

    client_c = "tests/z_client_test.c"
    main_at, handler_at = line_of(client_c, "main", "datas"), line_of(client_c, "data_handler", "datas")
    waits, writes = stack("main", "/w/z_client_test.c", main_at), stack("data_handler", "/w/z_client_test.c", handler_at)
    intercepted = ("    #0 free /rustc/llvm/src/llvm-project/compiler-rt/lib/tsan/rtl/tsan_interceptors_posix.cpp:9:3 "
                   "(z_client_test+0x3)\n")
    in_library = stack("<wz_capi_pico::pool::Pool>::take", "wz.0-cgu.0", 1, "libwz_capi_pico.so")

    def refusal(text: str) -> str:
        found = race_reports(text)
        return race_refusal(found[0], own) if len(found) == 1 else f"{len(found)} reports"

    # Red if a pair the program's text does not order by itself stops being passed over, or either side alone is enough.
    expect("a race both of whose accesses are the program's own named ones is passed over, whichever came first, whoever "
           "called them and whoever made the memory",
           main_at > 0 and handler_at > 0 and refusal(race_report(waits, writes)) == ""
           and refusal(race_report(writes, waits)) == "" and refusal(race_report(intercepted + waits, writes)) == "",
           (main_at, handler_at, refusal(race_report(waits, writes))))
    kept_red = {
        "the library's as the first access": race_report(in_library, writes),
        "the library's as the second access": race_report(waits, in_library),
        "the library's under an interceptor": race_report(waits, intercepted + in_library),
        "the library's by a function of the program's name": race_report(
            waits, stack("data_handler", "/w/z_client_test.c", handler_at, "libwz_capi_pico.so")),
        "a harness wrapper's": race_report(stack("_z_task_init", "/w/pico_task_calls.c", 37), writes),
        "a line that names no such variable": race_report(waits, stack("data_handler", "/w/z_client_test.c", 1)),
        "two variables": race_report(stack("main", "/w/z_client_test.c", line_of(client_c, "main", "replies")), writes),
        "a callback's with itself": race_report(writes, writes),
        "another file's": race_report(waits, stack("data_handler", "/w/z_api_alignment_test.c", handler_at)),
        "another kind": race_report(waits, writes, "lock-order-inversion (potential deadlock)"),
        "a stack the runtime lost": race_report(waits, "    [failed to restore the stack]\n"),
        "a report cut short": race_report(waits, writes).split("SUMMARY", 1)[0],
    }
    passed_over = sorted(name for name, text in kept_red.items() if not refusal(text))
    expect("a race with one access of the library's is a finding always, and so is every report that is not wholly of "
           "the named races", passed_over == [], passed_over)
    # Red if a row names a function or a variable the vendored text no longer has there.
    unread = [(program, race.path, race.waiter) for program, races in PROGRAM_OWN_RACES.items() for race in races
              if any(line_of(race.path, race.waiter, name) == 0 or not any(line_of(race.path, by, name) for by in race.others)
                     for name in race.variables)
              or any(not any(line_of(race.path, by, name) for name in race.variables) for by in race.others)]
    expect("each race named of a test program stands in its text, each variable in the function that waits and in one that "
           "runs beside it", unread == [] and PROGRAM_OWN_RACES.keys() <= PROGRAMS.keys(), unread)
    racing = instrumented_runner(under_tsan)
    with tempfile.TemporaryDirectory(prefix="pico-upstream-selftest-") as tmp:
        play_dir = pathlib.Path(tmp)
        (play_dir / f"{RACE_LOG}.7").write_text(race_report(waits, writes) + "ThreadSanitizer: reported 1 warnings\n",
                                                encoding="utf-8")
        quiet = racing.reported(raced_play, [Record("subject", raced_play.subject, 0, "")], {"subject"}, play_dir)
        (play_dir / f"{RACE_LOG}.8").write_text(race_report(waits, writes) + race_report(waits, in_library), encoding="utf-8")
        loud_record = Record("subject", raced_play.subject, 0, "")
        loud = racing.reported(raced_play, [loud_record], {"subject"}, play_dir)
        other = racing.reported(raced_play, [Record("subject", raced_play.subject, 0, "")], set(), play_dir)
        printed = racing.reported(raced_play, [Record("subject", raced_play.subject, 0, race_report(waits, writes))],
                                  {"subject"}, play_dir / "none")
        kept_reports = keep_output(play_dir, play_dir / "kept")
        expect("the reports a play left are each read, one of the library's behind the program's own too, and it alone "
               "joins what the process printed; one printed past the file is a finding, and the files are kept",
               quiet == [] and len(loud) == 1 and "a library's" in loud[0] and "Pool" in loud_record.err
               and loud_record.err.count("WARNING:") == 1 and other == [] and len(printed) == 1 and kept_reports == 2,
               (quiet, loud, other, printed, kept_reports))
    expect("a program with races of its own, and no other, runs on past a report under ThreadSanitizer, whatever the "
           "caller states, and under another sanitizer is told what every program is",
           racing.told(raced_play, {LIBRARY}) == {
               name: said + RACE_OPTIONS for name, said in under_tsan.told(os.environ).items()}
           and racing.told(a_play, {LIBRARY}) == under_tsan.told(os.environ)
           and racing.told(raced_play, {REFERENCE}) == {}
           and instrumented_runner(under_asan).told(raced_play, {LIBRARY}) == under_asan.told(os.environ))
    expect("a play of the library is told its sanitizer's options, those the caller states before the runner's, "
           "and a play of zenoh-pico alone is told nothing",
           set(instrumented_runner(under_asan).told(a_play, {LIBRARY, REFERENCE})) == {"ASAN_OPTIONS"}
           and instrumented_runner(under_asan).told(a_play, {REFERENCE}) == {}
           and instrumented_runner(NONE).told(a_play, {LIBRARY}) == {}
           and under_tsan.told({"TSAN_OPTIONS": "x=1"}) == {"TSAN_OPTIONS": "x=1"}
           and "halt_on_error=1" in under_tsan.told({})["TSAN_OPTIONS"])
    expect("a library under a sanitizer that names no runtime links no program",
           refused(lambda: Linux().compile_sanitized("cc", [], [], ["a.c"], pathlib.Path("a"),
                                                     Library(LIBRARY, "w", [], [], [], instrumentation=under_asan),
                                                     Crypto([], []), pathlib.Path("."), [])))
    run_words = run_path_words(Library(LIBRARY, "w", [], [], [], run_from=[pathlib.Path("/t/run/lib-W")]),
                               pathlib.Path("/t/run/build/W/tests/z_a"))
    expect("a program names its library's directory from its own, with no path of the tree it was built in",
           run_words == ["-Wl,-rpath,$ORIGIN/../../../../lib-W"], run_words)
    if sys.platform.startswith("linux") and shutil.which("cc") is not None:
        with tempfile.TemporaryDirectory(prefix="pico-upstream-selftest-") as tmp:
            built_in, moved_to = pathlib.Path(tmp) / "built", pathlib.Path(tmp) / "moved"
            libdir, work = built_in / "lib-W", built_in / "build" / "W" / "tests" / "probe"
            libdir.mkdir(parents=True)
            work.mkdir(parents=True)
            (libdir / "probe.c").write_text("int probe(void) { return 7; }\n", encoding="utf-8")
            (work / "main.c").write_text("int probe(void);\nint main(void) { return probe() == 7 ? 0 : 1; }\n",
                                         encoding="utf-8")
            steps = [["cc", "-shared", "-fPIC", "-o", str(libdir / "libprobe.so"), str(libdir / "probe.c")],
                     ["cc", "-o", str(work / "probe"), str(work / "main.c"), "-L", str(libdir), "-lprobe",
                      *run_path_words(Library(LIBRARY, "w", [], [], [], run_from=[libdir]), work)]]
            said = [subprocess.run(step, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, encoding="utf-8",
                                   errors="replace") for step in steps]
            made = all(step.returncode == 0 for step in said)
            if made:
                shutil.move(str(built_in), str(moved_to))
            unaided = {k: v for k, v in os.environ.items() if k != "LD_LIBRARY_PATH"}
            ran = made and subprocess.run([str(moved_to / "build" / "W" / "tests" / "probe" / "probe")], env=unaided,
                                          stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL).returncode == 0
            expect("a program linked by those words loads its library from the tree moved whole to another path",
                   ran and not built_in.exists(), [step.stdout for step in said])
    covered_by = Instrumentation.with_coverage("condition")
    coverage_flags = ["-Cinstrument-coverage", "-Zcoverage-options=condition", "-Csymbol-mangling-version=legacy",
                      "-Zunstable-options", "-Cllvm-args=-runtime-counter-relocation"]
    under_coverage = host_build_command(["z"], [], "x86_64-unknown-linux-gnu", covered_by, {"WZ_ARTIFACT_ROOT": "/t"})
    expect("a library under coverage gives its flags to the host's target beside the configuration's own, as a "
           "sanitizer's are given, keeps the toolchain's standard library and builds in a directory of its own; the "
           "rest of its command is the package build's",
           under_coverage[len(plain_build) - 2:] == [
               "--config", f"target.x86_64-unknown-linux-gnu.rustflags={json.dumps(coverage_flags)}",
               "--target-dir", "/t/target/pico-upstream-coverage-condition"]
           and under_coverage[:len(plain_build) - 2] == plain_build[:-2]
           and library_toolchain(covered_by) == library_toolchain(under_tsan), under_coverage)
    levels = [Instrumentation.with_coverage(level) for level in COVERAGE_LEVELS]
    expect("each level of coverage is an instrumentation of its own, told by its word, and records its level in its "
           "flags",
           COVERAGE_LEVELS == ("block", "branch", "condition") and len({level.word for level in levels}) == 3
           and [Instrumentation.of_word(level.word) for level in levels] == levels
           and [level.rustflags()[1] for level in levels] == [f"-Zcoverage-options={name}" for name in COVERAGE_LEVELS]
           and covered_by.record() == {"word": "coverage-condition", "flags": coverage_flags}, levels)

    def unknown(make: Callable[[], object]) -> bool:
        try:
            make()
        except ValueError:
            return True
        return False

    expect("a level rustc does not take is no instrumentation, by the option or by a tree's word",
           unknown(lambda: Instrumentation.with_coverage("mcdc")) and unknown(lambda: Instrumentation.with_coverage(""))
           and unknown(lambda: Instrumentation.of_word("coverage-mcdc")))
    plain_so = elf_facts.build_test_elf(soname="libl.so")
    covered_so = elf_facts.build_test_elf(soname="libl.so", notes_=[
        (name, "n", 1, b"LLVM_PROFILE_FILE") for name in ("__llvm_covmap", "__llvm_prf_cnts")])
    expect("a library built under coverage holds its map, its counters and the runtime that writes them, and one "
           "that lacks any is named for it",
           covered_by.lacks(covered_so) == []
           and covered_by.lacks(plain_so) == ["__llvm_covmap section", "__llvm_prf_cnts section", "profile runtime"]
           and covered_by.lacks(covered_so.replace(b"LLVM_PROFILE_FILE", b"LLVM_PROFILE_NONE")) == ["profile runtime"],
           (covered_by.lacks(covered_so), covered_by.lacks(plain_so)))

    def asks(**given) -> argparse.Namespace:
        return argparse.Namespace(**{"package": None, "host_library": None, "zenohd": None, **given})

    expect("coverage is asked of a host library's tree built once and of nothing else, beside no sanitizer, and a "
           "directory of profiles of a tree's plays alone",
           not arguments_refused(asks(host_library="p", build_into="d", coverage="branch"))
           and arguments_refused(asks(host_library="p", coverage="branch"))
           and arguments_refused(asks(package="z", build_into="d", coverage="branch"))
           and arguments_refused(asks(package="z", zenohd="r", coverage="branch"))
           and arguments_refused(asks(prebuilt="d", coverage="branch"))
           and arguments_refused(asks(host_library="p", build_into="d", coverage="branch", sanitizer="address"))
           and not arguments_refused(asks(prebuilt="d", profiles="o"))
           and arguments_refused(asks(host_library="p", profiles="o"))
           and arguments_refused(asks(host_library="p", build_into="d", coverage="branch", profiles="o")))
    expect("what is asked is one instrumentation", instrumentation_asked(asks(coverage="condition")) == covered_by
           and instrumentation_asked(asks(sanitizer="thread")) == under_tsan and instrumentation_asked(asks()) == NONE)
    with tempfile.TemporaryDirectory(prefix="pico-upstream-selftest-") as tmp:
        into = pathlib.Path(tmp)
        expect("a tree under coverage is played with a directory for its profiles and no other is: each way round is "
               "refused, and so are a directory whose name the profile runtime would read as a pattern and a timing",
               profiles_asked(asks(profiles=str(into)), covered_by) == into.resolve()
               and profiles_asked(asks(), NONE) is None and profiles_asked(asks(), under_asan) is None
               and refused(lambda: profiles_asked(asks(), covered_by))
               and refused(lambda: profiles_asked(asks(profiles=str(into)), NONE))
               and refused(lambda: profiles_asked(asks(profiles=str(into)), under_asan))
               and refused(lambda: profiles_asked(asks(profiles=str(into / "a%pb")), covered_by))
               and refused(lambda: profiles_asked(asks(profiles=str(into), measure=1), covered_by)))
        sc_a, sc_b = SCENARIO_BY_ID["c11/z_put"], SCENARIO_BY_ID["tests/z_api_bytes_test"]
        before_any = profiles_refusal(into, [sc_a, sc_b])
        covering = Runner(Linux(), Library(LIBRARY, "w", [], [], [], instrumentation=covered_by),
                          Library(REFERENCE, "p", [], [], []), pathlib.Path("z"), into / "runs", True, profiles=into)
        told = covering.told(sc_a, {LIBRARY, REFERENCE})
        expect("the programs of a play of the library are told to write their profiles into their scenario's own "
               "directory, made for them, whatever the caller's own environment says, and a play of zenoh-pico alone "
               "is told nothing",
               told == {"LLVM_PROFILE_FILE": f"{into}/c11/z_put/%c%p-%m.profraw"}
               and covered_by.told({"LLVM_PROFILE_FILE": "/elsewhere"}, into)["LLVM_PROFILE_FILE"].startswith(f"{into}/")
               and (into / "c11" / "z_put").is_dir() and covering.told(sc_b, {REFERENCE}) == {}
               and not (into / "tests").exists(), told)
        empty = covering.reported(sc_a, reports, {"subject"}, into)
        (into / "c11" / "z_put" / "7-1_0.profraw").write_bytes(b"p")
        wrote = covering.reported(sc_a, [reports[1]], {"subject"}, into)
        again = covering.reported(sc_a, [reports[1]], {"subject"}, into)
        expect("a play of the library that leaves no profile of its own is no pass, since what it ran would be missing "
               "from the measurement unsaid; one of zenoh-pico alone leaves none",
               len(empty) == 1 and "profile" in empty[0] and wrote == [] and len(again) == 1
               and covering.reported(sc_b, reports, set(), into) == [], (empty, wrote, again))
        expect("a scenario whose directory holds profiles of another run is refused before anything plays, as two runs' "
               "would be read as one",
               before_any is None and "c11/z_put" in (profiles_refusal(into, [sc_a, sc_b]) or "")
               and profiles_refusal(into, [sc_b]) is None and profiles_refusal(None, [sc_a]) is None)
    expect("a sanitizer is a host library's: a package's run naming one is refused",
           arguments_refused(argparse.Namespace(package="z", host_library=None, zenohd="d", sanitizer="address"))
           and not arguments_refused(argparse.Namespace(package=None, host_library="p", zenohd=None,
                                                        sanitizer="thread")))
    windows_listing = ("Dump of file wz_capi_pico.dll\n\n  Section contains the following imports:\n\n"
                       "    clang_rt.asan_dynamic-x86_64.dll\n             180040000 Import Address Table\n"
                       "                     0 time date stamp\n\n                           2A __asan_report_load8\n"
                       "                           31 __asan_init\n\n    KERNEL32.dll\n"
                       "                          5E4 Sleep\n\n  Summary\n\n        1000 .data\n")
    expect("dumpbin's imports are read by the module each is imported from",
           dumpbin_import_table(windows_listing) == {"clang_rt.asan_dynamic-x86_64.dll": {"__asan_report_load8",
                                                                                         "__asan_init"},
                                                     "kernel32.dll": {"Sleep"}}, dumpbin_import_table(windows_listing))
    expect("a DLL is read as built under AddressSanitizer by the sanitizer's functions it imports from the "
           "toolset's runtime DLL of its width, and from no other DLL",
           windows_instrumented(windows_listing, "x64") and not windows_instrumented(windows_listing, "x86")
           and not windows_instrumented(windows_listing.replace("clang_rt.asan_dynamic-x86_64.dll", "other.dll"), "x64")
           and not windows_instrumented(windows_listing.replace("__asan_", "__other_"), "x64"))
    windows_configs = under_asan.cargo_configs("x86_64-pc-windows-msvc",
                                               pathlib.PureWindowsPath(r"C:\VS\bin\link.exe"))
    expect("a DLL under a sanitizer rebuilds its standard library with the abort runtime, gives the flags to its "
           "target with its globals in no COMDAT of their name and the MSVC linker's flavor last, and names that "
           "linker by its path",
           windows_configs[:2] == ('unstable.build-std=["std", "panic_abort"]',
                                   'target.x86_64-pc-windows-msvc.rustflags=["-Zsanitizer=address", '
                                   '"-Cforce-frame-pointers=yes", "-Cllvm-args=-asan-globals-live-support=0", '
                                   '"-Clinker-flavor=msvc"]')
           and windows_configs[2].startswith("target.x86_64-pc-windows-msvc.linker=")
           and json.loads(windows_configs[2].split("=", 1)[1]) == r"C:\VS\bin\link.exe", windows_configs)
    fuzzed = Instrumentation.under_sanitizer("address", ("-Cpasses=sancov-module",))
    covered = fuzzed.cargo_configs("x86_64-pc-windows-msvc", pathlib.PureWindowsPath(r"C:\l.exe"))
    expect("a fuzzer's coverage flags go after the sanitizer's and before the linker's flavor, which stays last",
           json.loads(covered[1].split("=", 1)[1]) == ["-Zsanitizer=address", "-Cforce-frame-pointers=yes",
                                                       WINDOWS_ASAN_GLOBALS, "-Cpasses=sancov-module",
                                                       "-Clinker-flavor=msvc"]
           and covered[0] == windows_configs[0], covered)
    checkouts = (pathlib.PureWindowsPath(pwp.HOSTED_CHECKOUT), pathlib.PureWindowsPath("C:\\" + "c" * 41))
    deepest = [str(pwp.deepest_build_path(str(at / of.directory("pico")),
                                          "x86_64-pc-windows-msvc", [pwp.profile_dir(args) for _, args in pwp.NOSTD_BUILDS],
                                          ["wz-tls-mbedtls"])) for at in checkouts for of in (under_asan, fuzzed)]
    expect("a sanitized build and a fuzzer's write in directories apart, with no path past Windows' limit in a hosted "
           "runner's checkout or a build machine's, 44 characters long",
           len(set(deepest)) == len(deepest) and all(len(path) <= pwp.PATH_LIMIT for path in deepest),
           [(len(path), path) for path in deepest])

    def windows_args(**given) -> argparse.Namespace:
        return argparse.Namespace(**{"package": None, "host_library": None, "zenohd": "d", **given})

    expect("a Windows host builds a library under AddressSanitizer alone, runs a package as packaged, and is "
           "handed its router",
           windows_run_refusal(windows_args(host_library="p"), under_asan) is None
           and "--package" in (windows_run_refusal(windows_args(host_library="p"), NONE) or "")
           and windows_run_refusal(windows_args(host_library="p"), under_tsan) is not None
           and windows_run_refusal(windows_args(package="z"), NONE) is None
           and windows_run_refusal(windows_args(host_library="p", zenohd=None), under_asan) is not None
           and windows_instrumentation_refusal(under_asan) is None
           and windows_instrumentation_refusal(under_tsan) is not None)

    with tempfile.TemporaryDirectory() as tmp:
        sysroot = pathlib.Path(tmp)
        absent = build_std_refusal("nightly-x", None) or ""
        no_source = build_std_refusal("nightly-x", sysroot) or ""
        (sysroot / "lib" / "rustlib" / "src" / "rust" / "library").mkdir(parents=True)
        expect("a build under a sanitizer on Windows asks for its nightly and that nightly's rust-src, each "
               "refusal naming what installs it",
               "rustup toolchain install nightly-x" in absent and "rustup component add rust-src" in no_source
               and build_std_refusal("nightly-x", sysroot) is None, (absent, no_source))

    overflow = "==3==ERROR: AddressSanitizer: global-buffer-overflow on address 0x1\n"
    expect("the control holds when the read past the global is reported and the read inside it is not, and "
           "fails when the read past it passes, a report is not the overflow's, or the read inside it is reported",
           global_control_findings((0, "read 90\n"), (1, overflow)) == []
           and len(global_control_findings((0, "read 90\n"), (0, "read 0\n"))) == 1
           and "constructor" in global_control_findings((0, "read 90\n"), (0, "read 0\n"))[0]
           and len(global_control_findings((0, "read 90\n"), (-1073741819, ""))) == 1
           and len(global_control_findings((1, overflow), (1, overflow))) == 1
           and len(global_control_findings((0, "read 91\n"), (1, overflow))) == 1)
    expect("the control's probe and program are where the runner builds them from",
           (PROBE_DIR / "Cargo.toml").is_file() and PROBE_PROGRAM.is_file()
           and f'name = "{PROBE_CRATE}"' in (PROBE_DIR / "Cargo.toml").read_text(encoding="utf-8")
           and f'name = "{PROBE_LIBRARY}"' in (PROBE_DIR / "Cargo.toml").read_text(encoding="utf-8")
           and PROBE_INSIDE == f"read {0x5A}"
           and "[0x5A; TABLE_LEN]" in (PROBE_DIR / "src" / "lib.rs").read_text(encoding="utf-8"))

    class RecordingWindows(Windows):
        """A Windows host whose cl records each call and compiles nothing, no Visual Studio looked for."""

        def __init__(self) -> None:
            self.vs, self.no_vs, self.vcvars, self.width, self.adapters = pathlib.Path("C:/vs"), "", "x64", "x64", ""
            self.calls: list[tuple[str, str]] = []

        def cl(self, work: pathlib.Path, name: str, args: str, std: str = pwp.C_STD) -> tuple[bool, str]:
            self.calls.append((name, args))
            return True, ""

    with tempfile.TemporaryDirectory() as tmp:
        c_program = next(prog for prog in PROGRAMS.values()
                         if prog.set == "tests" and not prog.cxx and not prog.iface_lo)
        cxx_program = next(prog for prog in PROGRAMS.values() if prog.cxx and not prog.iface_lo)
        plain_host, asan_host = RecordingWindows(), RecordingWindows()
        for recording, instrument in ((plain_host, NONE), (asan_host, Instrumentation.under_sanitizer("address"))):
            for prog in (c_program, cxx_program):
                recording.compile(prog, Library(LIBRARY, "w", [], ["w.lib"], [], instrumentation=instrument),
                                  pathlib.Path(tmp))
        expect("against a library under a sanitizer every cl call of a program compiles under it and the link "
               "that ends a build takes no incremental linking; against one under none, no call does",
               all(not args.startswith("/fsanitize") and "/INCREMENTAL:NO" not in args for _, args in plain_host.calls)
               and len(asan_host.calls) == len(plain_host.calls) == 4
               and all(args.startswith("/fsanitize=address /Zi /Fd:") for _, args in asan_host.calls)
               and [args.endswith(" /link /INCREMENTAL:NO") for _, args in asan_host.calls]
               == [True, False, False, True],
               asan_host.calls)
    single = control_library("p", [], [], [], "#define Z_FEATURE_MULTI_THREAD 0\n#define Z_FEATURE_LINK_TLS 0\n", None)
    multi = control_library("p", [], [], [], "#define Z_FEATURE_MULTI_THREAD 1\n#define Z_FEATURE_LINK_TLS 0\n", None)
    expect("the control's arm is the one its config.h states", not single.multi and multi.multi
           and not single.tls and single.crypto is None, (single, multi))

    def positional_past_tls() -> bool:
        try:
            Library(REFERENCE, "p", [], [], [], False, None)  # type: ignore[misc]
        except TypeError:
            return True
        return False

    expect("a library's fields after its tls/ link are named where they are given, so none lands in another's "
           "place", positional_past_tls())
    for (host, sc_id), why in HOST_CANNOT_CARRY.items():
        found = [sc for multi in BOTH_ARMS for sc in selected(host, None, None, multi) if sc.id == sc_id]
        expect(f"{sc_id} is declared not carried by {host} of a scenario that host plays, with its control, "
               "and says why", host in HOSTS and found != [] and not any(needs_tls(sc) for sc in found)
               and len(why) > 40, (host, sc_id))
        if "C2099" in why:
            expect(f"{sc_id}, declared for MSVC's C2099, plays a program {host}'s compiler is declared to refuse",
                   any(path in HOST_CANNOT_COMPILE.get(host, frozenset()) for path in programs_of(found)), sc_id)

    class Played(Runner):
        """A runner on a Windows host whose plays give the verdicts `results` names by the tag's first
        word: one verdict for every play, or a list the plays take in turn. A play of a word in
        `unmeasured` measured nothing. Every program builds."""

        def __init__(self, control: bool, results: dict[str, str | list[str]], until: float | None = None,
                     unmeasured: tuple[str, ...] = ()):
            super().__init__(types.SimpleNamespace(name="windows", width="x64"),
                             Library(LIBRARY, "w", [], [], []), Library(REFERENCE, "p", [], [], []),
                             pathlib.Path("zenohd"), pathlib.Path("."), control, until=until, clock=Standing())
            self.results, self.played, self.lines, self.unmeasured = results, [], [], unmeasured
            self.letters: list[dict[str, str]] = []

        def build(self, path, letter):
            return Built(pathlib.Path(path))

        def attempt(self, sc, letters, tag):
            word = tag.split("-")[0]
            turn = sum(1 for t in self.played if t.split("-")[0] == word)
            self.played.append(tag)
            self.letters.append(letters)
            given = self.results[word]
            why = given if isinstance(given, str) else given[turn % len(given)]
            return why, word not in self.unmeasured, ""

        def line(self, sc, lib, verdict):
            self.lines.append(verdict)

    by_id = {sc.id: sc for sc in selected("windows", None, None, True)}
    carried, uncarried = by_id["tests/z_api_bytes_test"], by_id["tests/z_open_test"]
    with contextlib.redirect_stdout(io.StringIO()):
        alone = Played(False, {"subject": "the peer did not end"})
        expect("a run without the control plays no scenario its host is declared not to carry",
               alone.scenario(uncarried) == "NOT-CARRIED" and alone.played == [], alone.played)
        pairs_of = lambda n: [f"{word}-{i}" for i in range(1, n + 1) for word in ("control", "subject")]  # noqa: E731
        ruled = Played(True, {"control": "the peer did not end", "subject": ""})
        expect("a declared scenario whose control fails and whose library passes is not carried, after the three "
               "pairs that put the control's rate at a host's that cannot carry it and the library's no higher",
               ruled.scenario(uncarried) == "NOT-CARRIED" and ruled.played == pairs_of(3)
               and "no more often" in ruled.lines[-1], (ruled.played, ruled.lines))
        both = Played(True, {"control": "the peer did not end", "subject": "the peer did not end"})
        expect("a declared scenario both fail every time is not carried, the library's rate undecided after the "
               "most pairs", both.scenario(uncarried) == "NOT-CARRIED" and both.played == pairs_of(SEQUENTIAL_PAIRS)
               and "not decided" in both.lines[-1], (len(both.played), both.lines))
        stale = Played(True, {"control": "", "subject": ""})
        expect("a declared scenario whose control passes the twenty pairs that put its rate at a carrying host's "
               "fails, so its row is dropped", stale.scenario(uncarried) == "FAIL" and stale.played == pairs_of(20)
               and "HOST_CANNOT_CARRY" in stale.lines[-1], (len(stale.played), stale.lines))
        once = Played(True, {"control": ["", "the peer did not end", "the peer did not end", "the peer did not end"],
                             "subject": ""})
        expect("one pass of the control among failures does not drop the row",
               once.scenario(uncarried) == "NOT-CARRIED" and once.played == pairs_of(6), (once.played, once.lines))
        worse = Played(True, {"control": ["the peer did not end", ""], "subject": "the subject did not end"})
        expect("a library that fails each pair the control passes fails after the eight such pairs that decide it "
               "fails more often", worse.scenario(uncarried) == "FAIL" and worse.played == pairs_of(16)
               and "more often" in worse.lines[-1], (len(worse.played), worse.lines))
        lost = Played(True, {"control": "the peer did not end", "subject": "the router did not come up"},
                      unmeasured=("subject",))
        expect("a library's play that measured nothing ends the pairs, not measured",
               lost.scenario(uncarried) == "NOT-MEASURED" and lost.played == pairs_of(1)
               and "router" in lost.lines[-1], (lost.played, lost.lines))
        never = f"{UNOPENED}: the subject printed '{SESSION_UNOPENED}' 4 time(s)"

        class Unopened(Played):
            """A runner whose control did not open its session on each of its plays that `never` is given for."""

            def attempt(self, sc, letters, tag):
                why, measured, shown = super().attempt(sc, letters, tag)
                return why, measured and why != never, shown

        # Red when a play zenoh-pico did not open is a sample of the rate its host's row is read from.
        absent = Unopened(True, {"control": [never, "", never, *[""] * 99], "subject": ""})
        expect("a control's play that did not open its session is no sample of the host's rate, and the library is "
               "not played beside it",
               absent.scenario(uncarried) == "FAIL" and "in 20 alternate pair(s)" in absent.lines[-1]
               and "zenoh-pico in its place 0; 2 more pair(s) read nothing" in absent.lines[-1]
               and absent.played.count("subject-1") == absent.played.count("subject-3") == 0
               and absent.played[0] == "control-1" and absent.played[-1] == "subject-22", (absent.played, absent.lines))
        closed = Unopened(True, {"control": never, "subject": ""})
        expect("a control that opens its session on none of its plays decides nothing, and stops at the cap",
               closed.scenario(uncarried) == "NOT-MEASURED"
               and closed.played == [f"control-{i}" for i in range(1, SEQUENTIAL_PAIRS + 1)]
               and "at the cap" in closed.lines[-1] and never in closed.lines[-1], (len(closed.played), closed.lines))
        for library, verdict in (("", "PASS"), ("the peer did not end", "NOT-MEASURED")):
            beside = Unopened(True, {"control": never, "subject": library})
            expect(f"a scenario no row declares whose control did not open its session is read on the library's own "
                   f"play alone, to {verdict}",
                   beside.scenario(carried) == verdict and beside.played == ["control", "subject"]
                   and beside.lines[0] == f"NOT-MEASURED: {never}"
                   and beside.lines[-1].startswith(verdict) and library in beside.lines[-1],
                   (beside.played, beside.lines))
        pair_s = Played(True, {}).need_s(uncarried, False)
        expect("the fewest pairs that can decide a scenario judged on pairs are three, declared or not: the "
               "control failing each and the library none decides both the host's rate and the library's",
               deciding_pairs(True) == 3 and deciding_pairs(False) == 3, (deciding_pairs(True), deciding_pairs(False)))
        expect("a pair cap a scenario is judged on reaches the fewest deciding pairs", SEQUENTIAL_PAIRS >= 3)
        expect("a declared scenario both fail every time stops at the cap and says so",
               "at the cap of 60 pairs" in both.lines[-1], both.lines[-1:])
        starved = Played(True, {"control": "the peer did not end", "subject": ""}, until=STOOD_AT + 1.5 * pair_s)
        opened: list[Paired] = []
        expect("a declared scenario whose deciding pairs the deadline cannot hold is not started, and says so, "
               "rather than left undecided after one pair",
               starved.scenario(uncarried, opened) == "NOT-MEASURED" and starved.played == [] and opened == []
               and "deadline" in starved.lines[-1] and "3 alternate pairs that can decide it" in starved.lines[-1],
               (starved.played, starved.lines))
        undecided = {"control": ["the peer did not end", ""], "subject": ""}
        shared = Played(True, undecided, until=STOOD_AT + 3.5 * pair_s)
        with contextlib.redirect_stdout(io.StringIO()) as waiting:
            first = shared.scenario(uncarried, opened)
        expect("a scenario left without a verdict in its turn says that further pairs of it play after the others",
               [line for line in waiting.getvalue().splitlines() if f": {uncarried.id}: no verdict yet, in 3 " in line
                and "further pairs play after" in line] == waiting.getvalue().splitlines() != [], waiting.getvalue())
        expect("a declared scenario plays the three pairs that can decide it in its turn, and waits on the run's "
               "list where they do not, without a verdict yet",
               first is None and len(opened) == 1 and shared.played == pairs_of(3), shared.played)
        expect("its further pairs stop when its share of the time the deadline leaves is less than a pair needs, "
               "not decided, with the counts and what stopped them",
               shared.pairs(opened[0], 4) == "NOT-MEASURED" and shared.played == pairs_of(3)
               and "not decided" in shared.lines[-1] and "in 3 alternate pair(s)" in shared.lines[-1]
               and "the pairs stopped after 3" in shared.lines[-1], (shared.played, shared.lines))
        ruled_early = Played(True, {"control": "the peer did not end", "subject": ""}, until=STOOD_AT + 3.5 * pair_s)
        expect("a declared scenario the three pairs decide has its verdict in its turn",
               ruled_early.scenario(uncarried, []) == "NOT-CARRIED" and ruled_early.played == pairs_of(3),
               ruled_early.played)
        mixed = Played(True, {"control": "", "subject": ""})
        mixed_tally = mixed.tally([by_id["c11/z_sub"], uncarried])
        expect("a run plays a declared scenario's three deciding pairs in its turn and the pairs that decide it "
               "after the rest",
               mixed.played[:6] == pairs_of(3) and mixed.played[6:8] == ["control", "subject"]
               and mixed.played[8:] == pairs_of(20)[6:]
               and mixed_tally == {**dict.fromkeys(VERDICTS, 0), "PASS": 1, "FAIL": 1},
               (mixed.played[:8], mixed_tally))
        undeclared_pairs = lambda n: ["control", "subject-1"] + pairs_of(n)[2:]  # noqa: E731
        unruled = Played(True, {"control": "it exited 1", "subject": ""})
        expect("a control that fails a scenario no row declares every time is read on the three pairs that put its "
               "rate at a host's that cannot carry it, and leaves it not measured, undeclared, with the counts",
               unruled.scenario(carried) == "NOT-MEASURED" and unruled.played == undeclared_pairs(3)
               and "does not declare it" in unruled.lines[-1] and "in 3 alternate pair(s)" in unruled.lines[-1]
               and "no more often" in unruled.lines[-1], (unruled.played, unruled.lines))
        flaky = Played(True, {"control": ["it exited 1"] + [""] * 99, "subject": ""})
        expect("a control that fails a scenario no row declares once and then passes is read until its rate is a "
               "carrying host's, the twenty-seven passes that outweigh the failure, and the library passing at "
               "that rate PASSes",
               flaky.scenario(carried) == "PASS" and flaky.played == undeclared_pairs(28)
               and "at that rate too" in flaky.lines[-1], (len(flaky.played), flaky.lines[-1:]))
        undeclared_worse = Played(True, {"control": ["it exited 1", ""], "subject": "it exited 1"})
        expect("a library that fails each pair the undeclared scenario's control passes fails, more often",
               undeclared_worse.scenario(carried) == "FAIL" and undeclared_worse.played == undeclared_pairs(16)
               and "more often" in undeclared_worse.lines[-1], (len(undeclared_worse.played), undeclared_worse.lines))
        undeclared_lost = Played(True, {"control": "it exited 1", "subject": "the router did not come up"},
                                 unmeasured=("subject",))
        expect("an undeclared scenario whose library's first play measured nothing is not measured, the control's "
               "failure said",
               undeclared_lost.scenario(carried) == "NOT-MEASURED"
               and undeclared_lost.played == ["control", "subject-1"]
               and undeclared_lost.lines == ["FAIL: it exited 1", "NOT-MEASURED: the router did not come up"],
               (undeclared_lost.played, undeclared_lost.lines))

        # Red when one play of a scenario some machines cannot carry is the verdict where the library alone
        # failed it: the datagram its receiver ends on is lost to zenoh-pico in its place too.
        some = by_id["tests/z_perf_rx"]
        begun_pairs = lambda n: ["control", "subject"] + pairs_of(n)[2:]  # noqa: E731
        fails = "the peer did not end"
        for control, library, verdict, n, said in (
                ("", fails, "FAIL", 8, "more often"),
                (["", *[fails] * 9], [fails, *[""] * 9], "PASS", 5, "no more often"),
                ("", [fails, *[""] * 99], "PASS", SEQUENTIAL_PAIRS, f"at the cap of {SEQUENTIAL_PAIRS} pairs")):
            read_on = Played(True, {"control": control, "subject": library, "own": ""})
            got = read_on.scenario(some)
            expect(f"a scenario some machines cannot carry that the library alone fails first is read on in pairs, that "
                   f"play the first of them, and on the library on both its sides where they leave it without a verdict, "
                   f"to {verdict}",
                   got == verdict and read_on.played == begun_pairs(n) + ["own-1"] * (verdict == "PASS")
                   and said in read_on.lines[-1]
                   and f"in {n} alternate pair(s)" in read_on.lines[-1] and len(read_on.lines) == 2,
                   (got, len(read_on.played), read_on.lines))
        unread = Played(True, {"control": "", "subject": "the router did not come up"}, unmeasured=("subject",))
        expect("one whose library's play measured nothing has no pair to begin with",
               unread.scenario(some) == "NOT-MEASURED" and unread.played == ["control", "subject"]
               and unread.lines == ["PASS", "NOT-MEASURED: the router did not come up"], (unread.played, unread.lines))
        passes, known = Played(True, {"control": "", "subject": ""}), Played(True, {"control": "", "subject": fails})
        expect("one both pass passes on that play, and a scenario nothing is declared of that the library alone fails "
               "FAILs on it",
               passes.scenario(some) == "PASS" and passes.lines == ["PASS", "PASS"]
               and known.scenario(carried) == "FAIL" and known.lines == ["PASS", f"FAIL: {fails}"]
               and passes.played == known.played == ["control", "subject"], (passes.lines, known.lines))

        class Clocked(Played):
            """A runner whose plays each take `play_s` of a deadline `budget_s` away."""

            def __init__(self, results, budget_s: float, play_s: float):
                super().__init__(True, results, until=STOOD_AT + budget_s)
                self.spent, self.budget_s, self.play_s = 0.0, budget_s, play_s

            def attempt(self, sc, letters, tag):
                self.spent += self.play_s
                return super().attempt(sc, letters, tag)

            def left_s(self):
                return self.budget_s - self.spent

        hurried = Clocked({"control": "", "subject": fails, "own": fails}, 2.5 * Played(True, {}).need_s(some, False),
                          Played(True, {}).need_s(some, False) / 2)
        # Red when a pair is begun that leaves the library's own play no time.
        expect("the pairs a first play of the library's failure begins stop where the run's deadline leaves the time "
               "of the library's own play, and that one's failure is not measured",
               hurried.scenario(some) == "NOT-MEASURED" and hurried.played == [*begun_pairs(2), "own-1"]
               and "its plays stopped: the run's deadline" in hurried.lines[-1]
               and "the pairs stopped after 2" in hurried.lines[-1], (hurried.played, hurried.lines))
        flips = {"control": ["it exited 1", ""], "subject": ""}
        for sc in (carried, uncarried):
            times, each = turn_bound("windows", sc, False, True)
            whole, short = (Clocked(flips, times * each - cut, each / 2) for cut in (0.0, 1.0))
            waiting: list[Paired] = []
            whole.scenario(sc, waiting)
            short.scenario(sc, [])
            expect("a deadline of the most seconds a scenario's turn can take, each play taking its bound, leaves "
                   "it every pair that can decide it, and one of a second less does not",
                   len(waiting) == 1 and waiting[0].pairs == times == deciding_pairs(sc is uncarried)
                   and whole.spent == times * each and len(short.played) < len(whole.played),
                   (sc.id, times, each, whole.played, short.played))
        routed_sc, tls_alone = by_id["c11/z_sub"], by_id["tests/z_tls_config_test"]
        stopped = replace(next(sc for sc in SCRIPT_CASES if sc.kind == "pair" and sc.stopped_as == "q" and sc.router
                               and not needs_tls(sc)), after_s=0.0)
        # Red when the worst leaves a pair, a play or a limit of one out, or counts one no play runs into.
        for sc, results, what in (
                (by_id["tests/z_perf_tx"], {"control": "the peer did not end", "subject": "the peer did not end",
                                            "own": ["the peer did not end", *[""] * 7]},
                 "the cap of pairs and of the library's own plays"),
                (tls_alone, {"subject": ""}, "the library's one play")):
            worst = worst_bound("windows", sc, False, True)
            paired = judged_on_pairs("windows", sc, True)
            longest = Clocked(results, 10 * seconds_of(worst), worst[1] / (3 if paired else 1))
            longest.host = types.SimpleNamespace(name="windows", width="w")
            longest.libs[REFERENCE].tls = False
            longest.libs[LIBRARY].tls = True
            longest.scenario(sc)
            expect(f"plays that each take all their limits let them, to {what}, take the seconds of the worst",
                   math.ceil(longest.spent) == seconds_of(worst), (sc.id, longest.spent, worst, longest.lines[-1:]))

        def worst_s(sc, sandboxed: bool = False, control: bool = True, **limits: float) -> int:
            """The worst of a scenario on Windows with each limit named that much longer."""
            stood = {name: globals()[name] for name in limits}
            globals().update({name: stood[name] + more for name, more in limits.items()})
            try:
                return seconds_of(worst_bound("windows", sc, sandboxed, control))
            finally:
                globals().update(stood)

        both_plays = 2 * SEQUENTIAL_PAIRS
        expect("the worst follows each limit it is the sum of by as much as the limit moves for every play",
               worst_s(routed_sc, ROUTER_READY_S=1.0) - worst_s(routed_sc) == both_plays
               and worst_s(replace(carried, bound_s=carried.bound_s + 1.0)) - worst_s(carried) == both_plays
               and worst_s(carried, True, SANDBOX_GRACE_S=1.0) - worst_s(carried, True) == both_plays
               and worst_s(stopped, SCRIPT_STOP_S=1.0) - worst_s(stopped) == both_plays
               and worst_s(replace(stopped, after_s=stopped.after_s + 1.0)) - worst_s(stopped) == both_plays
               and worst_s(routed_sc, SEQUENTIAL_PAIRS=1) - worst_s(routed_sc)
               == 2 * (routed_sc.bound_s + ROUTER_READY_S))
        expect("the worst counts no router a scenario starts none of, no stop of a program that ends by itself, and no "
               "play of a scenario not played without the control",
               worst_s(tls_alone, ROUTER_READY_S=1.0) == worst_s(tls_alone) == tls_alone.bound_s
               and worst_s(replace(stopped, stopped_as="none"), SCRIPT_STOP_S=1.0)
               == worst_s(replace(stopped, stopped_as="none")) and worst_s(uncarried, control=False) == 0)
        bound = worst_bound("windows", stopped, False, True)
        expect("the basis of a worst names the pairs and every limit of a play",
               basis_of(bound, "windows", stopped, False, True)
               == f"{SEQUENTIAL_PAIRS} pair(s) of 2 plays of {stopped.bound_s:g} s the scenario's bound + "
                  f"{ROUTER_READY_S:g} s the router's start + {SCRIPT_STOP_S:g} s the stopped program's end"
               and basis_of((1, 60.0), "windows", tls_alone, False, True)
               == f"1 play(s) of {tls_alone.bound_s:g} s the scenario's bound"
               and "not played" in basis_of((0, 1.0), "windows", uncarried, False, False),
               basis_of(bound, "windows", stopped, False, True))
        tls_sc = next(sc for sc in by_id.values() if needs_tls(sc) and sc.router)
        expect("a turn without the control is the library's one play and, beside a peer, the one on both sides that "
               "stands for it; none of a scenario the host is declared not to carry; and the same where zenoh-pico "
               "has no control on the host",
               turn_bound("windows", carried, False, False) == (1, carried.bound_s)
               and turn_bound("windows", routed_sc, False, False) == (2, routed_sc.bound_s + ROUTER_READY_S)
               and turn_bound("windows", uncarried, False, False)[0] == 0
               and turn_bound("windows", tls_sc, False, True)
               == (1 if tls_sc.peer is None else 2, tls_sc.bound_s + ROUTER_READY_S)
               and turn_bound("linux", tls_sc, True, True)[1] == 2 * (tls_sc.bound_s + ROUTER_READY_S
                                                                      + SANDBOX_GRACE_S))
        whole_list = io.StringIO()
        with contextlib.redirect_stdout(whole_list):
            cmd_list()
        turn, worst = (bound_of("windows", carried, False, True) for bound_of in (turn_bound, worst_bound))
        listed_lines = whole_list.getvalue().splitlines()
        expect("the whole list ends each scenario's line with the seconds of its turn, its worst and the worst's limits",
               any(l.startswith(f"windows {ARM_WORDS[True]}: {carried.id}")
                   and f": turn_s {seconds_of(turn)}, worst_s {seconds_of(worst)} "
                       f"({basis_of(worst, 'windows', carried, False, True)}), measured " in l for l in listed_lines)
               and all(re.search(r": turn_s \d+, worst_s \d+ \([^)]", l) for l in listed_lines
                       if l.startswith(tuple(f"{h} " for h in HOSTS))),
               listed_lines[:3])
        expect("seconds are refused of a list no library narrows, which states them itself",
               refused(lambda: cmd_list(argparse.Namespace(host_library=None, prebuilt=None, seconds=True))))
        carried_s = Played(True, {}).need_s(carried, False)
        clocked = Clocked({"control": "it exited 1", "subject": ""}, 1.5 * carried_s, carried_s / 2)
        expect("an undeclared scenario whose control failed, with no time left for a further pair, is not measured, "
               "saying the deadline stopped its pairs before the three that can decide it",
               clocked.scenario(carried, []) == "NOT-MEASURED" and clocked.played == ["control", "subject-1"]
               and "after 1 of the 3 that can decide it" in clocked.lines[-1], (clocked.played, clocked.lines))
        nightly = Clocked({"control": ["it exited 1"] + [""] * 99, "subject": ""}, 10.5 * carried_s, carried_s / 2)
        nightly_tally = nightly.tally([carried])
        expect("an undeclared scenario whose control flaked plays its further pairs only within its share of the "
               "time the run's deadline leaves, never past it, and is not measured where they stop undecided",
               nightly_tally["NOT-MEASURED"] == 1 and nightly.played == undeclared_pairs(10)
               and nightly.spent <= 10.5 * carried_s and "the pairs stopped after 10" in nightly.lines[-1]
               and "does not declare it" in nightly.lines[-1], (len(nightly.played), nightly.lines[-1:]))
        # Red if a scenario only some machines carry plays more than one pair where both pass, or excuses the
        # library by how often the control fails.
        perf_tx = by_id["tests/z_perf_tx"]
        for host in HOSTS:
            carries = Played(True, {"control": "", "subject": ""})
            carries.host = types.SimpleNamespace(name=host, width="w")
            expect(f"a scenario some machines cannot carry passes on one pair where the control and the library both "
                   f"pass on {host}", carries.scenario(perf_tx, []) == "PASS"
                   and carries.played == ["control", "subject"], carries.played)
        # Red when a machine zenoh-pico cannot carry the scenario on leaves the library without a verdict, or when
        # its verdict there is anything but the play with the library on both sides.
        machine_lost = Played(True, {"control": "the peer did not end", "subject": "", "own": ""})
        expect("a scenario some machines cannot carry is read on the library on both its sides where the control fails "
               "the three pairs that say this is one, naming the cause",
               machine_lost.scenario(perf_tx) == "PASS" and machine_lost.played == [*undeclared_pairs(3), "own-1"]
               and _perf_end() in machine_lost.lines[-1] and "no more often" in machine_lost.lines[-1]
               and machine_lost.letters[-1] == {"subject": LIBRARY, "peer": LIBRARY},
               (machine_lost.played, machine_lost.lines))
        lost_plays = [f"own-{i}" for i in range(1, deciding_plays() + 1)]
        both_lost = Played(True, dict.fromkeys(("control", "subject", "own"), "the peer did not end"))
        expect("a scenario some machines cannot carry that fails every time, with the library on both sides too, could "
               "not be measured",
               both_lost.scenario(perf_tx) == "NOT-MEASURED"
               and both_lost.played == [*undeclared_pairs(SEQUENTIAL_PAIRS), *lost_plays]
               and "not decided" in both_lost.lines[-1] and "failed 3 of 3 play(s)" in both_lost.lines[-1],
               (len(both_lost.played), both_lost.lines))
        worse_there = Played(True, {"control": ["the peer did not end", ""], "subject": "the peer did not end"})
        expect("a machine that cannot carry a scenario does not excuse a library that fails it more often",
               worse_there.scenario(perf_tx) == "FAIL" and worse_there.played == undeclared_pairs(16)
               and "more often" in worse_there.lines[-1], (len(worse_there.played), worse_there.lines))
        once_lost = Played(True, {"control": ["the peer did not end"] + [""] * 99, "subject": ""})
        expect("one failure of the control among passes leaves such a scenario to the rate of a host that carries it",
               once_lost.scenario(perf_tx) == "PASS" and once_lost.played == undeclared_pairs(28),
               (len(once_lost.played), once_lost.lines[-1:]))
        # Red when a run without the control leaves such a scenario out and is green, or fails the library by the
        # cause; or when one lost play of the library's own is its verdict.
        for own, verdict, n, said in (
                ("", "PASS", 1, "it passes with the library on both its sides"),
                ([fails, *[""] * 99], "PASS", 28, "failed 1 of 28 play(s)"),
                (fails, "NOT-MEASURED", 3, _perf_end()),
                ([fails, *[""] * 7], "NOT-MEASURED", SEQUENTIAL_PAIRS, f"at the cap of {SEQUENTIAL_PAIRS} plays")):
            unasked = Played(False, {"own": own})
            got = unasked.scenario(perf_tx)
            expect(f"a run without the control reads a scenario some machines cannot carry on the library on both its "
                   f"sides, by the rate of its {n} play(s), to {verdict}",
                   got == verdict and unasked.played == [f"own-{i}" for i in range(1, n + 1)]
                   and said in unasked.lines[-1], (got, len(unasked.played), unasked.lines))
        gone = Played(False, {"own": "the router did not come up"}, unmeasured=("own",))
        expect("a play with the library on both sides that measured nothing is no failure of it, and ends them",
               gone.scenario(perf_tx) == "NOT-MEASURED" and gone.played == ["own-1"]
               and "failed 0 of 0" in gone.lines[-1] and "the router did not come up" in gone.lines[-1], gone.lines)
        expect("the turn of a scenario some machines cannot carry is, without the control, the library's own plays that "
               "can read its rate, and with it the pairs that can decide it with as many plays of the library's own",
               all(turn_bound(host, perf_tx, False, False) == (3, perf_tx.bound_s)
                   and turn_bound(host, perf_tx, False, True) == (3, 3 * perf_tx.bound_s)
                   and worst_bound(host, perf_tx, False, False) == (SEQUENTIAL_PAIRS, perf_tx.bound_s)
                   for host in HOSTS), [turn_bound(host, perf_tx, False, True) for host in HOSTS])

        # What zenoh-pico leaves a machine unable to say: its peer ended at its own open beside the library.
        shut = f"{PEER_UNOPENED}: it exited 1 having printed '{SESSION_UNOPENED}'"

        class PeerShut(Played):
            """A runner whose plays measured nothing where they say zenoh-pico did not open its session."""

            def attempt(self, sc, letters, tag):
                why, measured, shown = super().attempt(sc, letters, tag)
                return why, measured and not why.startswith((UNOPENED, PEER_UNOPENED)), shown

        # Red when the peer's own open is the library's failure, or a green, or when what the library fails with
        # both sides its own is excused.
        for control, given, own, want, played in (
                (True, "", "", "PASS", ["control", "subject", "own-1"]),
                (True, "", fails, "FAIL", ["control", "subject", "own-1"]),
                (True, never, "", "PASS", ["control", "subject", "own-1"]),
                (True, never, fails, "NOT-MEASURED", ["control", "subject", "own-1"]),
                (False, None, "", "PASS", ["subject", "own-1"]),
                (False, None, fails, "FAIL", ["subject", "own-1"])):
            beside = PeerShut(control, {"control": given, "subject": shut, "own": own})
            got = beside.scenario(routed_sc)
            expect(f"a play whose zenoh-pico peer could not open its session is said so and stood for by the library on "
                   f"both sides, to {want} ({'control: ' + (given or 'passed') if control else 'no control'})",
                   got == want and beside.played == played and shut in beside.lines[-1]
                   and beside.lines[-1].startswith(want) and beside.letters[-1] == {"subject": LIBRARY, "peer": LIBRARY},
                   (got, beside.played, beside.lines))
        for own, want, n in (("", "PASS", 1), (fails, "NOT-MEASURED", 3)):
            nowhere = PeerShut(True, {"control": never, "subject": shut, "own": own})
            got = nowhere.scenario(perf_tx)
            expect(f"the perf pair on a machine where zenoh-pico opens no session is read on the library alone, to {want}",
                   got == want and nowhere.played == ["control", "subject", *[f"own-{i}" for i in range(1, n + 1)]],
                   (got, nowhere.played, nowhere.lines))
        # Red when a peer that did not open is a sample of the library's rate.
        between = PeerShut(True, {"control": [fails, *[""] * 99], "subject": [shut, *[""] * 99]})
        expect("a pair whose peer could not open its session is no sample of a rate",
               between.scenario(carried) == "PASS" and "library fails it at that rate too" in between.lines[-1]
               and "1 more pair(s) read nothing of zenoh-pico" in between.lines[-1], (len(between.played), between.lines))
        unplayed = Played(True, {"control": "the router did not come up", "subject": ""}, unmeasured=("control",))
        expect("a control's play that measured nothing is no sample: the undeclared scenario is not measured, "
               "with no pairs", unplayed.scenario(carried) == "NOT-MEASURED" and unplayed.played == ["control"]
               and "does not declare it" in unplayed.lines[-1], (unplayed.played, unplayed.lines))

        failed = Played(False, {"subject": "it exited 1"})
        expect("without the control, an undeclared scenario the library fails is a FAIL",
               failed.scenario(carried) == "FAIL" and failed.played == ["subject"])
        late = Played(True, {"control": "", "subject": ""}, until=STOOD_AT + carried.bound_s)
        expect("a scenario whose two plays could outlast the run's deadline is not started, and is not measured",
               late.scenario(carried) == "NOT-MEASURED" and late.played == [] and "deadline" in late.lines[-1],
               late.lines)
        timely = Played(False, {"subject": ""}, until=STOOD_AT + carried.bound_s + ROUTER_READY_S + 60.0)
        expect("one play that fits the deadline is played",
               timely.scenario(carried) == "PASS" and timely.played == ["subject"], timely.lines)
        client, encoding, sub = by_id["tests/z_client_test"], by_id["tests/z_api_encoding_test"], by_id["c11/z_sub"]
        order = Played(False, {"subject": ""}).by_need([sub, encoding, client, carried])
        expect("a run plays the longest reservation first, and the table's order among equal ones",
               order == [client, encoding, carried, sub], [sc.id for sc in order])

        # Red if a play of a scenario its own program's race decides is made, whatever the run asks.
        for sc_id in PROGRAM_RACES:
            for control in (True, False):
                still = Played(control, {})
                expect(f"no play of {sc_id} is made {'with' if control else 'without'} the control, and its line says "
                       "the race",
                       still.scenario(by_id[sc_id]) == "NOT-JUDGED" and still.played == []
                       and still.lines == [f"NOT-JUDGED: its program builds against the library, and no play of it is a "
                                           f"verdict: {PROGRAM_RACES[sc_id]}"], (still.played, still.lines))
                bounds = [bound_of(host, by_id[sc_id], sandboxed, control) for bound_of in (turn_bound, worst_bound)
                          for host in HOSTS for sandboxed in (True, False)]
                expect(f"{sc_id} takes no time of a run {'with' if control else 'without'} the control",
                       all(seconds_of(bound) == 0 for bound in bounds)
                       and basis_of(bounds[0], "windows", by_id[sc_id], False, control) == "not played"
                       and part_seconds({"runs": []}, "windows", "x64", True, [by_id[sc_id]], control) == {}, bounds)
        beside_races = Played(True, {"control": "", "subject": ""})
        with_races = [carried, *(by_id[i] for i in PROGRAM_RACES)]
        races_tally = beside_races.tally(with_races)
        # Red if a run is kept from passing by a scenario no play judges, or passes on one alone.
        expect("a run passes beside the scenarios no play judges, and not on them alone",
               races_tally == {**dict.fromkeys(VERDICTS, 0), "PASS": 1, "NOT-JUDGED": len(PROGRAM_RACES)}
               and run_status(races_tally, len(with_races)) == EXIT_PASSED
               and run_status(Played(True, {}).tally(with_races[1:]), len(PROGRAM_RACES)) == EXIT_UNMEASURED,
               races_tally)

        class Unbuilt(Runner):
            """A runner on a Windows host with the control, where the program `refused` builds against
            neither library and every other one builds; it counts the plays it is asked for."""

            def __init__(self, refused: str):
                super().__init__(types.SimpleNamespace(name="windows", width="x64"),
                                 Library(LIBRARY, "w", [], [], []), Library(REFERENCE, "p", [], [], []),
                                 pathlib.Path("zenohd"), pathlib.Path("."), True)
                self.refused, self.attempts, self.lines = refused, 0, []

            def build(self, path, letter):
                if path == self.refused:
                    return Built(None, f"{path} did not compile or link against {letter}", said="error C2099")
                return Built(pathlib.Path(path))

            def attempt(self, sc, letters, tag):
                self.attempts += 1
                return super().attempt(sc, letters, tag)

            def line(self, sc, lib, verdict):
                self.lines.append(verdict)

        refusing = c11("z_queryable_attachment").path
        getter = Unbuilt(refusing)
        expect("a declared scenario whose zenoh-pico peer the host's compiler is declared to refuse is not "
               "carried, read from that build before any play",
               getter.scenario(by_id["c11/z_get_attachment"]) == "NOT-CARRIED" and getter.attempts == 0
               and getter.lines[0].startswith("FAIL: ") and "as declared" in getter.lines[-1], getter.lines)
        scripted = Unbuilt(refusing)
        expect("a declared script case whose program the host's compiler refuses is not carried, with no pairs",
               scripted.scenario(by_id["scripts/attachment/query_and_queryable"]) == "NOT-CARRIED"
               and scripted.attempts == 0, (scripted.attempts, scripted.lines))
        other = Unbuilt(test("z_open_test").path)
        expect("a declared scenario whose control does not build a program no host's compiler is declared to "
               "refuse is not measured, and says so",
               other.scenario(uncarried) == "NOT-MEASURED" and other.attempts == 0
               and "HOST_CANNOT_COMPILE does not name" in other.lines[-1], other.lines)
        # Red if a program that no longer builds against the library is passed over for the race of its plays.
        unlinked = Unbuilt(by_id["c11/z_get_lat"].subject.program)
        expect("a scenario no play judges whose program does not build against the library FAILs, unplayed",
               unlinked.scenario(by_id["c11/z_get_lat"]) == "FAIL" and unlinked.attempts == 0
               and "did not compile or link" in unlinked.lines[-1], unlinked.lines)
    def ended_as(passed: int, failed: int, unmeasured: int, uncarried: int, scenarios: int) -> int:
        return run_status({"PASS": passed, "FAIL": failed, "NOT-MEASURED": unmeasured, "NOT-CARRIED": uncarried,
                           "NOT-JUDGED": 0}, scenarios)

    # Red when a scenario without a verdict leaves the run green, or is told as the library's failure.
    expect("a run passes when each scenario of the host passed; one failed is its status, and with none failed one that "
           "could not be measured, or that no count holds, is another",
           ended_as(3, 0, 0, 1, 4) == EXIT_PASSED and ended_as(3, 0, 1, 0, 4) == EXIT_UNMEASURED
           and ended_as(3, 0, 0, 0, 4) == EXIT_UNMEASURED and ended_as(3, 1, 0, 0, 4) == EXIT_FAILED
           and ended_as(2, 1, 1, 0, 4) == EXIT_FAILED and len({EXIT_PASSED, EXIT_FAILED, EXIT_UNMEASURED, 2}) == 4)
    expect("a run in which nothing passed is no pass: none played, or every one no scenario of the host",
           ended_as(0, 0, 0, 0, 0) == ended_as(0, 0, 0, 2, 2) == EXIT_UNMEASURED)
    with contextlib.redirect_stdout(io.StringIO()) as counted:
        say_tally(types.SimpleNamespace(name="windows", width="x64"), Library(LIBRARY, "w", [], [], []),
                  [carried, uncarried, perf_tx, by_id["c11/z_get_lat"]],
                  {**dict.fromkeys(VERDICTS, 1), "FAIL": 0}, True)
    expect("a tally counts the scenarios of the host alone, and says apart how many are none of its",
           "1/2 scenario(s) of this host pass" in counted.getvalue() and "1 could not be measured" in counted.getvalue()
           and "1 besides are no scenario of this host" in counted.getvalue()
           and "1 are judged by no play" in counted.getvalue(), counted.getvalue())
    # Red if a timed play is read otherwise than its processes' ends say, or a timed run plays at the
    # scenario's own bound, or is let past its arguments' limits.
    perf = {sc.id: sc for sc in selected("windows", None, None, True)}["tests/z_perf_tx"]

    def perf_records(rx_status: int | None, rx_end: float | None, tx_end: float = 190.0,
                     rx_text: str = "End test for pkt len: 8, msg nb: 9, time ms: 10\nEnd of test\n"):
        return [Record("subject", perf.subject, 0, "Sending end pkt\n", ended_s=tx_end),
                Record("peer", perf.peer, rx_status, rx_text if rx_status is not None else "Start listening.\n",
                       ended_s=rx_end)]

    expect("a timed play whose processes all ended passing within the scenario's own bound ended within it",
           timed_as(perf, perf_records(0, 200.0), "", True) == (TIMED_WITHIN, 200.0))
    expect("a timed play whose processes all ended passing, the last past the scenario's own bound, ended late",
           timed_as(perf, perf_records(0, 450.0), "", True) == (TIMED_LATE, 450.0))
    expect("a timed play with a process that did not end within the measuring bound stalled, whenever the "
           "others ended", timed_as(perf, perf_records(None, None), "the peer did not end within 900 s", True)
           == (TIMED_STALLED, 190.0))
    expect("a timed play whose processes ended, one failing, ended failing",
           timed_as(perf, perf_records(1, 200.0), "the peer exited 1", True)[0] == TIMED_FAILED)
    expect("a timed play that measured nothing is said so before anything else",
           timed_as(perf, [], "the router did not come up", False) == (TIMED_UNMEASURED, None))
    expect("a timed play says when each process that ends ended, or that it did not",
           ends_of(perf_records(None, None)) == ": the subject ended at 190.0 s, the peer did not end"
           and ends_of([Record("peer", perf.peer, 0, "")]) == ": the peer ended", ends_of(perf_records(None, None)))
    round_trip = PlayResult.from_json(json.loads(json.dumps(PlayResult("", perf_records(0, 200.0), None,
                                                                       None).to_json())))
    expect("a sandboxed play hands back when each process ended",
           [rec.ended_s for rec in round_trip.records] == [190.0, 200.0], round_trip.records)

    # Red if a table's drops column is read from another column, or a row of another shape is read.
    table_text = ("  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode ref "
                  "pointer drops\n"
                  " 1: 00000000:1D27 00000000:0000 07 00000000:00034000 00:00000000 00000000  1000        0 4242 2 "
                  "0000000000000000 7\n"
                  " 2: 0100007F:9C40 00000000:0000 07 00000000:00000000 00:00000000 00000000  1000        0 4343 2 "
                  "0000000000000000 0\n"
                  " 3: a row cut short\n")
    expect("a UDP table is read as each socket's inode and the datagrams it dropped",
           udp_drops_of(table_text) == {4242: 7, 4343: 0}, udp_drops_of(table_text))
    # Red if a process that ends on another's messages alone, and did not, leaves the one cause it has
    # unsaid: that the kernel dropped there, when it last did beside the other's end, that it dropped
    # nothing, or that the host does not say.
    lost = [Record("subject", perf.subject, 0, "Sending end pkt\n", ended_s=190.04),
            Record("peer", perf.peer, None, "Start listening.\n", drops=5, dropped_s=190.02)]
    expect("a process fed by another that did not end says when the other ended and the kernel last dropped at it",
           judge(perf, lost, 300.0)[0] == (
               "the peer did not end within 10 s of the end of the subject at 190.0 s, whose messages alone it ends "
               "on, the kernel dropping 5 datagram(s) at its UDP sockets, the last by 190.0 s"), judge(perf, lost, 300.0))
    for drops, said in ((0, ", the kernel dropping no datagram at its UDP sockets"),
                        (None, ", what the kernel dropped at its UDP sockets not read on this host")):
        got = judge(perf, [lost[0], replace(lost[1], drops=drops, dropped_s=None)], 300.0)[0]
        expect(f"a process fed by another that did not end, the kernel's count there {drops}, says so",
               got.endswith(f"it ends on{said}"), got)
    stalled_rx = Record("peer", perf.peer, None, "Start listening.\n", drops=5)
    expect("a process that did not end says what the kernel dropped at its sockets, and one that dropped none "
           "says nothing of it",
           judge(perf, [stalled_rx], 300.0)[0] == ("the peer did not end within 300 s, the kernel dropping 5 "
                                                   "datagram(s) at its UDP sockets")
           and all(judge(perf, [replace(stalled_rx, drops=n)], 300.0)[0] == "the peer did not end within 300 s"
                   for n in (0, None)), judge(perf, [stalled_rx], 300.0))
    perf_rx = SCENARIO_BY_ID["tests/z_perf_rx"]
    counted = ("Start listening.\nStarting test for pkt len: 16\nEnd test for pkt len: 16, msg nb: 3, time ms: 9999\n"
               "Starting test for pkt len: 8\n")
    flooded = [Record("subject", perf_rx.subject, None, counted, drops=60406455, dropped_s=185.1),
               Record("peer", perf_rx.peer, 0, "Sending end pkt\n", ended_s=185.2)]

    def held_to(fed: dict, feeder: dict | None = None, slowed: set[str] = {"subject"}) -> list[str]:
        return judge(perf_rx, [replace(flooded[0], **fed), replace(flooded[1], **(feeder or {}))], 300.0, None, slowed)

    # Red if the end a flood drops in front of a library under a sanitizer is held against it, or if anything else of
    # the play stops being: each case below lacks one thing the kernel's drop is told by.
    expect("a receiver slowed by a sanitizer whose end the kernel dropped behind a flood it read to the last is held to "
           "all but that end, in either order of the pair",
           held_to({}) == [] and judge(perf, [replace(flooded[1], role="subject", proc=perf.subject),
                                              replace(flooded[0], role="peer", proc=perf.peer)], 300.0, None, {"peer"}) == [],
           held_to({}))
    still_red = {
        "a library under no sanitizer": held_to({}, slowed=set()),
        "zenoh-pico's receiver": held_to({}, slowed={"peer"}),
        "nothing dropped": held_to({"drops": 0}),
        "drops not read": held_to({"drops": None, "dropped_s": None}),
        "drops of an earlier length alone": held_to({"dropped_s": 170.0}),
        "a receiver that stopped reading": held_to({"text": counted.replace("Starting test for pkt len: 8\n", "")}),
        "a sender that did not end": held_to({}, {"status": None}),
        "a sender that failed": held_to({}, {"status": 1}),
        "a receiver that crashed": held_to({"status": 66}),
        "a receiver that counted no length": held_to({"text": "Start listening.\nStarting test for pkt len: 8\n"}),
    }
    passes = sorted(name for name, why in still_red.items() if not why)
    expect("a receiver that did not end for any other cause fails its scenario", passes == [], passes)
    expect("a scenario that says a fed process's end with no feeder, or an end it is not held to, is a finding",
           all(any("says what a fed process prints" in f for f in scenario_findings(sc)) for sc in (
               replace(perf_rx, fed_by=None), replace(perf_rx, fed_says=(PERF_LAST, "another line")))))
    len_array, puts_for = (re.search(pattern, (PICO / "tests/z_perf_tx.c").read_text(encoding="utf-8"), re.S)
                           for pattern in (r"len_array\[\] = \{([^}]*)\}", r"#define TEST_DURATION_US (\d+)"))
    expect("the last length the sending side puts, and for how long, are its text's",
           re.search(PERF_LAST, f"Starting test for pkt len: {len_array[1].split(',')[-1].strip()}\n") is not None
           and int(puts_for[1]) == PERF_LENGTH_S * 1_000_000, (len_array[1], puts_for[1]))
    dropped_trip = PlayResult.from_json(json.loads(json.dumps(PlayResult("", lost, None, None).to_json())))
    expect("a sandboxed play hands back what the kernel dropped at each process's sockets, and when it last did",
           [(rec.drops, rec.dropped_s) for rec in dropped_trip.records] == [(None, None), (5, 190.02)],
           dropped_trip.records)
    own_process = types.SimpleNamespace(pid=os.getpid(), poll=lambda: None)
    grown, said_by_watch = Watched(own_process), Watch()
    with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as at:
        own = os.fstat(at.fileno()).st_ino
        stamps = []
        for count in (0, 3, 3):
            grown.read({own: count})
            stamps.append(grown.dropped_at)
    if sys.platform.startswith("linux"):
        said_by_watch.begun = stamps[1] - 7.0
        # Red if the time is that of a read that found no more dropped than the one before it.
        expect("the time a process's sockets last dropped is that of the read its count grew at, told from its "
               "play's start, and a process that was stopped has no end of its own",
               stamps[0] is None and stamps[2] == stamps[1]
               and said_by_watch.said(grown, None) == {"ended_s": None, "drops": 3, "dropped_s": 7.0}, stamps)
    if udp_drop_table() is not None:
        # The kernel's own count, read as a play reads it: a socket left unread with a small buffer
        # drops what does not fit, and the count stays with a process once the socket closes.
        with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as full, \
                socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as sender:
            full.setsockopt(socket.SOL_SOCKET, socket.SO_RCVBUF, 1024)
            full.bind(("127.0.0.1", 0))
            for _ in range(64):
                sender.sendto(b"x" * 512, full.getsockname())
            inode = os.fstat(full.fileno()).st_ino
            # What a socket is sent is handed to it, or dropped, when the kernel comes to it, which may be later.
            waits = Standing()
            while not (udp_drop_table() or {}).get(inode):
                waits.sleep(POLL_S)
            here = Watched(own_process)
            here.read(udp_drop_table())
            counted = (here.dropped or {}).get(inode, 0)
            here.read({})
            kept_count = (here.dropped or {}).get(inode)
            # Red if a process that ended is read again: its sockets are another process's by then.
            here.popen = types.SimpleNamespace(pid=os.getpid(), poll=lambda: 0)
            for _ in range(2):
                here.read({inode: counted + 1000})
            said_by_watch.begun = (here.ended_at or 0.0) - 2.0
            expect("a process's UDP socket is found by its inode, its kernel count of what it dropped kept once the "
                   "socket is gone, and an ended process is not read again but for when it ended",
                   inode in socket_inodes(os.getpid()) and counted > 0 and kept_count == counted
                   and said_by_watch.said(here, 0)["drops"] == counted and said_by_watch.said(here, 0)["ended_s"] == 2.0,
                   (counted, kept_count, here.dropped))
    # Red if a family's counters are read from another's line, the lite ones of either among them.
    snmp = ("Tcp: ActiveOpens PassiveOpens\nTcp: 5 6\nUdp: InDatagrams NoPorts RcvbufErrors\nUdp: 11 2 3\n"
            "UdpLite: InDatagrams NoPorts RcvbufErrors\nUdpLite: 7 8 9\n")
    snmp6 = "Icmp6InMsgs  \t4\nUdp6InDatagrams  \t21\nUdp6RcvbufErrors\t1\nUdpLite6InDatagrams\t9\n"
    expect("the UDP counters of a network are read by their names, each family's alone",
           udp_counters_of("Udp", snmp) == {"InDatagrams": 11, "NoPorts": 2, "RcvbufErrors": 3}
           and udp_counters_of("Udp6", snmp6) == {"InDatagrams": 21, "RcvbufErrors": 1}
           and udp_counters_of("Udp", "") == {}, (udp_counters_of("Udp", snmp), udp_counters_of("Udp6", snmp6)))

    def timing_args(**given) -> argparse.Namespace:
        return argparse.Namespace(**{"only": "tests/z_perf_tx", "measure": 3, "measure_bound": 900.0, **given})

    script_case = next(sc for sc in selected("linux", ["scripts"], None, True) if isinstance(sc, ScriptCase))
    expect("a timed run's arguments are refused where they are not a few scenarios or script cases each held to a "
           "bound no shorter than its own",
           timing_refusal(timing_args()) is None and timing_refusal(timing_args(), [perf]) is None
           and timing_refusal(timing_args(measure=None, measure_bound=None)) is None
           and "--measure is not given" in timing_refusal(timing_args(measure=None))
           and "at least 1" in timing_refusal(timing_args(measure=0))
           and "--only" in timing_refusal(timing_args(only=None))
           and "--measure-bound" in timing_refusal(timing_args(measure_bound=None))
           and "shorter than the 300 s" in timing_refusal(timing_args(measure_bound=200.0), [perf])
           and timing_refusal(timing_args(), [script_case]) is None
           and "shorter than" in timing_refusal(timing_args(measure_bound=1.0), [script_case])
           and "nothing to time" in timing_refusal(timing_args(), []))

    class Timed(Runner):
        """A runner whose timed plays give, by the tag's middle word, the records of `plays`, a list the
        plays take in turn; it keeps the bound each play was held to."""

        def __init__(self, control: bool, plays: dict[str, list[tuple[str, bool, list[Record]]]],
                     until: float | None = None):
            super().__init__(types.SimpleNamespace(name="windows", width="x64"),
                             Library(LIBRARY, "w", [], [], []), Library(REFERENCE, "p", [], [], []),
                             pathlib.Path("zenohd"), pathlib.Path("."), control, until=until, clock=Standing())
            self.plays, self.tags, self.bounds, self.lines = plays, [], [], []

        def play_once(self, sc, letters, tag):
            word = tag.split("-")[1]
            turn = sum(1 for t in self.tags if t.split("-")[1] == word)
            self.tags.append(tag)
            self.bounds.append(sc.bound_s)
            why, measured, records = self.plays[word][turn % len(self.plays[word])]
            return why, measured, "tail", records

        def line(self, sc, lib, verdict):
            self.lines.append(f"{lib.label}: {verdict}")

    stalled = ("the peer did not end within 900 s", True, perf_records(None, None))
    with contextlib.redirect_stdout(io.StringIO()):
        timer = Timed(True, {"control": [stalled, ("", True, perf_records(0, 450.0))],
                             "subject": [("", True, perf_records(0, 200.0))]})
        whole = timer.timed(perf, 3, 900.0)
    expect("a timed run plays the control's and the library's plays in turn, each held to the measuring bound, "
           "and counts each library's plays by how they ended",
           whole and timer.tags == [f"timed-{w}-{n}" for n in (1, 2, 3) for w in ("control", "subject")]
           and timer.bounds == [900.0] * 6
           and "p: TIMED: 3 play(s) held to 900 s against its own 300 s: 0 ended within its bound, 1 ended late, "
               "2 did not end within 900 s, 0 ended failing, 0 measured nothing; the ends of those that ended "
               "passing, 450.0 s to 450.0 s" in timer.lines
           and "w: TIMED: 3 play(s) held to 900 s against its own 300 s: 3 ended within its bound, 0 ended late, "
               "0 did not end within 900 s, 0 ended failing, 0 measured nothing; the ends of those that ended "
               "passing, 200.0 s to 200.0 s" in timer.lines
           and "p: TIMED: play 1: stalled: the subject ended at 190.0 s, the peer did not end (the peer did not "
               "end within 900 s)" in timer.lines, (timer.tags, timer.lines))
    with contextlib.redirect_stdout(io.StringIO()):
        alone = Timed(False, {"subject": [("the router did not come up", False, [])]})
        whole = alone.timed(perf, 2, 900.0)
    expect("without the control a timed run plays the library alone, and a play that measured nothing is "
           "no whole measurement", not whole and alone.tags == ["timed-subject-1", "timed-subject-2"]
           and alone.lines[-1].endswith("2 measured nothing"), (alone.tags, alone.lines))
    with contextlib.redirect_stdout(io.StringIO()):
        cut = Timed(True, {"control": [stalled], "subject": [stalled]}, until=STOOD_AT + 100.0)
        whole = cut.timed(perf, 2, 900.0)
    expect("a timed play the run's deadline leaves no time for is not started, nor any after it",
           not whole and cut.tags == [] and "not started" in cut.lines[0], (cut.tags, cut.lines))
    # Red if a script case is held to its own bound as it is timed, or its plays say nothing of their ends.
    script_ended = lambda at: ("", True, [Record("client", Proc("tests/z_client_test.c"), 0, "", ended_s=at)])  # noqa: E731
    with contextlib.redirect_stdout(io.StringIO()):
        scripted = Timed(True, {"control": [script_ended(12.0)], "subject": [script_ended(script_case.bound_s + 1.0)]})
        whole = scripted.timed(script_case, 2, 900.0)
    expect("a script case is timed as a scenario is, the control's plays and the library's in turn at the measuring bound",
           whole and scripted.tags == [f"timed-{w}-{n}" for n in (1, 2) for w in ("control", "subject")]
           and scripted.bounds == [900.0] * 4 and "p: TIMED: play 1: ended within its bound: the client ended at 12.0 s"
           in scripted.lines and any(l.startswith("w: TIMED: play 1: ended late") for l in scripted.lines),
           scripted.lines)
    pair = next(sc for sc in SCRIPT_CASES if sc.kind == "pair" and sc.stopped_as != "none")
    both = next((sc for sc in SCRIPT_CASES if sc.kind == "pair" and sc.stopped_as == "none"), None)
    restore = next(sc for sc in SCRIPT_CASES if sc.kind == "restore")
    expect("of a script case's programs those end by themselves that its script waits for, and none of a restore case's",
           [pair.ends(proc.role) for proc in pair.procs] == [proc.role == pair.waits_for for proc in pair.procs]
           and (both is None or all(both.ends(proc.role) for proc in both.procs))
           and script_case.ends(script_case.procs[0].role) == (script_case.kind == "alone"
                                                              or script_case.procs[0].role == script_case.waits_for)
           and not any(restore.ends(proc.role) for proc in restore.procs))
    expect("a timed play whose program the script stops is not read as one that stalled, and one whose awaited program "
           "did not end is",
           timed_as(pair, [Record(proc.role, Proc(proc.program, ends=pair.ends(proc.role)),
                                  0 if pair.ends(proc.role) else None, "", ended_s=3.0 if pair.ends(proc.role) else None)
                           for proc in pair.procs], "", True) == (TIMED_WITHIN, 3.0)
           and timed_as(pair, [Record(proc.role, Proc(proc.program, ends=pair.ends(proc.role)), None, "")
                               for proc in pair.procs], "it did not end", True) == (TIMED_STALLED, None)
           and timed_as(restore, [Record(proc.role, Proc(proc.program, ends=False), None, "") for proc in restore.procs],
                        "", True) == (TIMED_WITHIN, None))
    # Red if the host library's build writes into the checkout under WZ_ARTIFACT_ROOT, which a consumer
    # may mount read-only, or leaves the place cargo would write in without one.
    def target_of(cmd: list[str]) -> pathlib.Path | None:
        at = [i for i, word in enumerate(cmd) if word == "--target-dir"]
        return pathlib.Path(cmd[at[0] + 1]) if len(at) == 1 else None

    rooted = {"WZ_ARTIFACT_ROOT": "/art"}
    under_asan = Instrumentation.under_sanitizer("address")
    triple = "x86_64-unknown-linux-gnu"
    expect("the host library's build under WZ_ARTIFACT_ROOT names one target directory, under the root where the "
           "checkout's would be, with a sanitizer and without",
           target_of(host_build_command([], [], triple, NONE, rooted)) == pathlib.Path("/art/target")
           and target_of(host_build_command([], [], triple, under_asan, rooted))
           == pathlib.Path("/art/target/pico-upstream-address"),
           (host_build_command([], [], triple, NONE, rooted), host_build_command([], [], triple, under_asan, rooted)))
    expect("a CARGO_TARGET_DIR in the checkout moves under the root and one outside it is kept; without a root "
           "the build writes where cargo would",
           host_target_dir("", {**rooted, "CARGO_TARGET_DIR": "t2"}) == pathlib.Path("/art/crates/t2")
           and host_target_dir("", {**rooted, "CARGO_TARGET_DIR": "/elsewhere/t"}) == pathlib.Path("/elsewhere/t")
           and host_target_dir("", {}) == artifact("target", {})
           and host_target_dir("", {"CARGO_TARGET_DIR": "/elsewhere/t"}) == pathlib.Path("/elsewhere/t"),
           [host_target_dir("", e) for e in ({**rooted, "CARGO_TARGET_DIR": "t2"}, {})])
    # Red if a program that did not build is said without the compiler's own words, or with more of
    # them than the tail, on the library or on the control.
    cl_said = "\n".join(f"cl line {i}" for i in range(1, 26))

    class Uncompiled(Runner):
        """A runner whose host compiles nothing and prints `cl_said` each time."""

        def __init__(self, control: bool, scratch: pathlib.Path):
            host = types.SimpleNamespace(name="linux", width="x86_64",
                                         compile=lambda program, lib, work: Compiled(None, cl_said))
            super().__init__(host, Library(LIBRARY, "w", [], [], []), Library(REFERENCE, "p", [], [], []),
                             pathlib.Path("zenohd"), scratch, control)
            self.lines = []

        def line(self, sc, lib, verdict):
            self.lines.append(f"{lib.label}: {verdict}")

    with tempfile.TemporaryDirectory(prefix="pico-upstream-selftest-") as tmp:
        built = Uncompiled(False, pathlib.Path(tmp)).build(carried.subject.program, LIBRARY)
        kept = built.said.splitlines()
        expect("a program that did not build keeps the compiler's last lines, and no more",
               built.exe is None and "did not compile or link against w" in built.why
               and kept[1:] == [f"cl line {i}" for i in range(26 - COMPILE_TAIL_LINES, 26)]
               and kept[0].startswith(f"--- {carried.subject.program} against w"), kept)
        for control, label, verdict in ((False, "w", "FAIL"), (True, "p", "NOT-MEASURED")):
            runner, out = Uncompiled(control, pathlib.Path(tmp) / str(control)), io.StringIO()
            with contextlib.redirect_stdout(out):
                got = runner.scenario(carried)
            expect(f"the compiler's words are printed under the verdict line ({'with' if control else 'without'} "
                   "the control)", got == verdict and "cl line 25" in out.getvalue()
                   and f"--- {carried.subject.program} against {label}" in out.getvalue()
                   and "cl line 5\n" not in out.getvalue(), (got, runner.lines, out.getvalue()))
    expect("a compiler that printed nothing is said so", compiler_said("t.c", "w", " \n").endswith("printed nothing"))
    # Red if a crypto build that fails refuses the whole run, or leaves its program's line without why.
    def no_crypto() -> Crypto:
        raise Refusal("the vendored Mbed TLS did not build")

    unbuilt = Library(LIBRARY, "w", [], [], [])
    summary_was = os.environ.pop("GITHUB_STEP_SUMMARY", None)
    try:
        with contextlib.redirect_stdout(io.StringIO()):
            provide_crypto(unbuilt, no_crypto, "linux x86_64")
    finally:
        if summary_was is not None:
            os.environ["GITHUB_STEP_SUMMARY"] = summary_was
    with tempfile.TemporaryDirectory(prefix="pico-upstream-selftest-") as tmp:
        tls_config = Uncompiled(False, pathlib.Path(tmp))
        tls_config.libs[LIBRARY] = unbuilt
        lacking = tls_config.build("tests/z_tls_config_test.c", LIBRARY)
    expect("a crypto build that fails leaves the program that calls Mbed TLS unbuilt, not measured, and says why",
           unbuilt.crypto is None and lacking.exe is None and not lacking.measured
           and "the vendored Mbed TLS did not build" in lacking.why, (unbuilt.crypto_missing, lacking))
    built_crypto = Library(LIBRARY, "w", [], [], [])
    provide_crypto(built_crypto, lambda: Crypto([pathlib.Path("inc")], ["tfpsacrypto.lib"]), "linux x86_64")
    expect("a crypto build that happens is kept beside the library",
           built_crypto.crypto is not None and built_crypto.crypto_missing == "", built_crypto)
    # Red if a host without a compiler fails the library, or plays anything. Its lines are said, and a
    # selftest run in a hosted step does not write them to that step's summary.
    summary_was = os.environ.pop("GITHUB_STEP_SUMMARY", None)
    try:
        with contextlib.redirect_stdout(io.StringIO()) as out:
            tally = unmeasured_all(types.SimpleNamespace(name="windows", width="x64"),
                                   Library(LIBRARY, "w", [], [], []), [carried, uncarried], "MSVC's cl is not on the PATH")
    finally:
        if summary_was is not None:
            os.environ["GITHUB_STEP_SUMMARY"] = summary_was
    expect("a host with no compiler leaves every scenario not measured, and the run not passed",
           tally == {**dict.fromkeys(VERDICTS, 0), "NOT-MEASURED": 2}
           and run_status(tally, 2) == EXIT_UNMEASURED
           and out.getvalue().count("NOT-MEASURED: this host cannot compile") == 2, (tally, out.getvalue()))
    path_was = os.environ.get("PATH")
    with tempfile.TemporaryDirectory(prefix="pico-upstream-selftest-") as empty:
        os.environ["PATH"] = empty
        try:
            no_cc, no_cxx = Linux().compiler_missing(pathlib.Path(empty), False), Linux().compiler_missing(
                pathlib.Path(empty), True)
        finally:
            if path_was is None:
                os.environ.pop("PATH", None)
            else:
                os.environ["PATH"] = path_was
    expect("a Linux host with no cc, and no c++ for a C++ program, cannot compile, and says which",
           no_cc == "cc is not on this host's PATH" and no_cxx == "cc and c++ are not on this host's PATH",
           (no_cc, no_cxx))
    finds = pwp.cl_script_finds(pathlib.Path("C:/VS"), "x64", pathlib.Path("C:/w"))
    expect("the Windows host asks for cl where vcvarsall.bat set the width up",
           "vcvarsall.bat\" x64" in finds and finds.endswith("where cl\r\n"), finds)
    calls = {wf.name: wf.read_text(encoding="utf-8") for wf in sorted(WORKFLOWS.glob("*.yml"))}
    found = [f for rel, text in calls.items() for f in action_call_findings(text, rel)]
    expect("every workflow step that runs zenoh-pico's programs hands the action its own timeout-minutes",
           found == [] and sum(len(action_calls(text)) for text in calls.values()) >= 4, found)
    step = (f"      - name: a\n        timeout-minutes: 9\n        uses: {PROGRAMS_ACTION}\n        with:\n"
            "          arch: x64\n          minutes: \"9\"\n\n      - name: b\n        run: true\n")
    expect("a call whose minutes are its step's passes, and one with other minutes, none or no timeout is named",
           action_call_findings(step, "w") == [] and action_calls(step) == [("a", "9", "9")]
           and len(action_call_findings(step.replace('minutes: "9"', 'minutes: "8"'), "w")) == 1
           and len(action_call_findings(step.replace('          minutes: "9"\n', ""), "w")) == 1
           and len(action_call_findings(step.replace("        timeout-minutes: 9\n", ""), "w")) == 1
           and len(action_call_findings(step.replace("        timeout-minutes: 9\n", "") + "  next:\n"
                                        "    timeout-minutes: 9\n", "w")) == 1)
    # Red where the action's run keeps its outputs in one directory and the upload reads another, or where
    # the night's Linux parts keep none.
    action = (ROOT / PROGRAMS_ACTION / "action.yml").read_text(encoding="utf-8")
    expect("the Windows runs and the night's Linux parts keep every output of a play that is not a pass, and the "
           "action uploads what it kept",
           action.count('--keep-output "$WZ_PROGRAMS_OUTPUT"') == 1
           and action.count('--keep-output "$WZ_PROGRAMS_OUTPUT/part-$part"') == 1 and "path: ${{ env.WZ_PROGRAMS_OUTPUT }}\n" in action
           and (ROOT / "scripts" / "run-ci.sh").read_text(encoding="utf-8").count(
               '--until "$until" --keep-output "$RUNCI_FAILED_DIR/pico-upstream"') == 2)
    expect("the harness units exist",
           UNBUFFERED.is_file() and (MSVC_POSIX / "unistd.h").is_file() and (MSVC_POSIX / "getopt.h").is_file()
           and TASK_CALLS.is_file() and PLAY_ADDRESSES.is_file() and PROXY_PORT.is_file())
    expect("every test the integration lane runs is run here, and the test programs of public calls",
           {p.name for p in PROGRAM_LIST if p.set == "tests"}
           == set(ALONE_TESTS) | set(ROUTED_TESTS) | set(LOCAL_TESTS) | set(PROGRAM_TESTS) | set(CXX_TESTS)
           and len(ALONE_TESTS) + len(ROUTED_TESTS) == 14
           and not set(PROGRAM_TESTS) & (set(ALONE_TESTS) | set(ROUTED_TESTS)))
    takes_locator = set(ROUTED_TESTS) | {"z_wildcard_subscription_test"}
    expect("a test that takes a locator is handed the router as its one argument, and no other test is",
           all((sc.subject.args == (ROUTER,)) == (PROGRAMS[sc.subject.program].name in takes_locator)
               and (sc.router or PROGRAMS[sc.subject.program].name not in takes_locator)
               for sc in SCENARIOS if PROGRAMS[sc.subject.program].set == "tests"))
    lane_text = INTEGRATION_LANE.read_text(encoding="utf-8") if INTEGRATION_LANE.is_file() else ""
    client = PROGRAMS["tests/z_client_test.c"]
    client_src = PICO / "tests" / "z_client_test.c"
    expect("the client test carries the integration lane's replacements, each found once, and reads no private "
           "name after them",
           client.lane_corrections == CLIENT_TEST_CORRECTIONS and client_src.is_file()
           and not refused(lambda: corrections_of(client))
           and len(corrections_of(client)) == len(lane_corrections(lane_text, CLIENT_TEST_CORRECTIONS))
           and not refused(lambda: corrected(client_src.read_text(encoding="utf-8"), corrections_of(client),
                                             "z_client_test"))
           and re.search(r"\b_z_\w+|->_\w+", corrected(client_src.read_text(encoding="utf-8"),
                                                       corrections_of(client), "z_client_test")) is None)
    opener = PROGRAMS["tests/z_open_test.c"]
    opener_src = PICO / "tests" / "z_open_test.c"
    expect("the open test carries the integration lane's replacements, each found once, and reads no private "
           "name after them",
           opener.lane_corrections == OPEN_TEST_CORRECTIONS and opener_src.is_file()
           and not refused(lambda: corrections_of(opener))
           and len(corrections_of(opener)) == len(lane_corrections(lane_text, OPEN_TEST_CORRECTIONS)) == 3
           and not refused(lambda: corrected(opener_src.read_text(encoding="utf-8"), corrections_of(opener),
                                             "z_open_test"))
           and re.search(r"\b_z_\w+|->_\w+", corrected(opener_src.read_text(encoding="utf-8"),
                                                       corrections_of(opener), "z_open_test")) is None)
    proxied = PROGRAMS["tests/z_api_advanced_pubsub_test.c"]
    proxied_src = PICO / "tests" / "z_api_advanced_pubsub_test.c"
    expect("the advanced pubsub test carries the integration lane's waits, each found once",
           proxied.proxy and proxied.lane_corrections == ADVANCED_PUBSUB_CORRECTIONS and proxied_src.is_file()
           and not refused(lambda: corrections_of(proxied))
           and len(corrections_of(proxied)) == 2
           and not refused(lambda: corrected(proxied_src.read_text(encoding="utf-8"), corrections_of(proxied),
                                             "z_api_advanced_pubsub_test")))
    lane = ('const X: Build = Build {\n    tcp_proxy: false,\n    corrections: &[\n        (\n'
            '            r#"a"#,\n            r#"b"#,\n        ),\n    ],\n};\n')
    expect("a Build of the integration lane is read as its pairs", lane_corrections(lane, "X") == (("a", "b"),))
    expect("a Build the integration lane lacks is refused", refused(lambda: lane_corrections(lane, "Y")))
    expect("a correction of the integration lane that is not two raw strings is refused",
           refused(lambda: lane_corrections(lane.replace('r#"b"#', '"b"'), "X")))
    expect("the wildcard test runs as upstream wrote it",
           corrections_of(PROGRAMS["tests/z_wildcard_subscription_test.c"]) == ())
    expect("the task calls are linked beside the two programs that start their own tasks, for the library alone",
           {p.name for p in PROGRAM_LIST if p.task_calls} == {"z_test_peer_unicast", "z_test_peer_multicast"}
           and TASK_CALLS in units_of(PROGRAMS["tests/z_test_peer_unicast.c"], Library(LIBRARY, "w", [], [], []))
           and TASK_CALLS not in units_of(PROGRAMS["tests/z_test_peer_unicast.c"], Library(REFERENCE, "p", [], [], []))
           and units_of(PROGRAMS["tests/z_api_bytes_test.c"], Library(LIBRARY, "w", [], [], []))
           == [UNBUFFERED, PLAY_ADDRESSES])
    expect("the fragment pair dials the router on the port its text fixes",
           all(sc.router_port == FIXED_ROUTER_PORT and sc.router
               for sc in SCENARIOS
               if PROGRAMS[sc.subject.program].name in ("z_test_fragment_tx", "z_test_fragment_rx")))
    perf = [sc for sc in SCENARIOS if PROGRAMS[sc.subject.program].name in ("z_perf_tx", "z_perf_rx")]
    expect("the perf pair plays its peer arm in both orders, on every host, with no router, its receiver ending on "
           "what the sender sends",
           len(perf) == 2 and all(not sc.router and sc.router_port is None and sc.hosts == HOSTS
                                  and PROGRAMS[{"subject": sc.subject, "peer": sc.peer}[sc.fed_by].program].name
                                  == "z_perf_tx" and sc.subject.args == PERF_PEER
                                  and sc.peer is not None and sc.peer.args == PERF_PEER for sc in perf), perf)
    # Red if the perf pair is declared by a host, whose every machine the row would then speak for, or for a
    # reason other than the end packet its own text puts droppable and waits on.
    expect("the perf pair, and it alone, is declared by its cause and by no host: the end packet its own text "
           "waits on",
           MACHINE_CANNOT_CARRY == {"tests/z_perf_tx": _perf_end(), "tests/z_perf_rx": _perf_end()}
           and all(_perf_end_site(name) in _perf_end() for name in PERF_END_SITES)
           and not any(sc_id in MACHINE_CANNOT_CARRY for _, sc_id in HOST_CANNOT_CARRY), sorted(MACHINE_CANNOT_CARRY))
    # Red if a scenario is left out of every play for a reason other than the pair's own text, or beside a row that
    # has it played.
    expect("the latency pair, and it alone, is judged by no play, for the get its own text sends unasked for",
           PROGRAM_RACES == {"c11/z_get_lat": _lat_race(), "c11/z_queryable_lat": _lat_race()}
           and all(f"`vendor/zenoh-pico/{path}:{line}`" in _lat_race() for path, line, _ in LAT_RACE_SITES.values())
           and all({SCENARIO_BY_ID[i].subject.program, SCENARIO_BY_ID[i].peer.program}
                   == {SCENARIO_BY_ID[j].subject.program for j in PROGRAM_RACES} for i in PROGRAM_RACES)
           and not PROGRAM_RACES.keys() & (MACHINE_CANNOT_CARRY.keys() | {i for _, i in HOST_CANNOT_CARRY}),
           sorted(PROGRAM_RACES))
    # Red if a test the row leans on is gone, renamed or no test any more.
    untested = [name for name, path in LAT_RACE_TESTS.items()
                if not re.search(rf"^#\[test\]\n(?:#\[[^\n]*\]\n)*fn {name}\(\)", (ROOT / path).read_text(encoding="utf-8"), re.M)
                or f"`{name}` of {path}" not in _lat_race()]
    expect("each test that holds the library to its part of the latency pair's start-up is a test of the tree",
           LAT_RACE_TESTS and not untested, untested)
    # Red if what a host does not keep is told as a number, or one it keeps is not told.
    told = (machine_gives(212992, 8, 3.14), machine_gives(None, 2, None))
    expect("what a machine gives the perf pair is said with numbers where the host keeps them",
           told == ("a socket's default receive buffer is 212992 bytes, 8 CPU(s), 3.1 runnable on average over the last minute",
                    "a socket's default receive buffer is unread, 2 CPU(s)"), told)
    if (PICO / "CMakeLists.txt").is_file():
        shifted = {(path, line): text for path, line, text in (*PERF_END_SITES.values(), *ADAPTER_TABLE_SITES.values(),
                                                               *LAT_RACE_SITES.values())
                   if (PICO / path).read_text(encoding="utf-8").splitlines()[line - 1].strip() != text}
        expect("each line the perf pair's end, Windows' adapters and the latency pair's race are cited by reads its text "
               "in the vendored tree",
               not shifted, shifted)
    expect("every scenario some machines cannot carry has a peer, whose side the library can take",
           all(SCENARIO_BY_ID[i].peer is not None for i in MACHINE_CANNOT_CARRY))
    expect("the perf pair's client arm is the arm not judged, with its reason",
           set(ARMS_NOT_JUDGED) == {("tests/z_perf_tx", "client"), ("tests/z_perf_rx", "client")})
    pinned = zenohd_pin((ROOT / ZENOHD_SCRIPT).read_text(encoding="utf-8"))
    expect("the client arm's reason was measured at the router's pin; a pin that moved plays the arm again",
           pinned == PERF_CLIENT_MEASURED_AT, (pinned, PERF_CLIENT_MEASURED_AT))
    expect("a router script's pin is read from its declared default, and one that declares none pins nothing",
           zenohd_pin('ZENOHD_VERSION="${ZENOHD_VERSION:-0.0.1}"\n') == "0.0.1"
           and zenohd_pin('echo "$ZENOHD_VERSION"\n') is None)
    for (sc_id, arm), why in ARMS_NOT_JUDGED.items():
        playing = [sc for sc in SCENARIOS if sc.id == sc_id]
        expect(f"{sc_id} is not judged in its {arm} arm, a scenario plays it in another, and says why",
               arm == "client" and playing != [] and not any(sc.router for sc in playing) and len(why) > 40,
               (sc_id, arm))
    expect("a router port fixed with no router, at another port than the one a play answers for, or at one a "
           "program listens on is a finding",
           any("fixes the port of a router" in f for f in scenario_findings(
               Scenario(Proc("tests/z_perf_tx.c"), router=False, router_port=7447)))
           and all(any("fixes its router's port at" in f for f in scenario_findings(sc)) for sc in (
               Scenario(Proc("tests/z_perf_tx.c"), router_port=7448),
               Scenario(Proc("tests/z_perf_tx.c"), router_port=7447, listens=(7447,)))))
    expect("a scenario fed by a role it does not have, or by one it starts again, is a finding",
           all(any("ends on what another sends" in f for f in scenario_findings(sc)) for sc in (
               Scenario(Proc("tests/z_perf_tx.c"), fed_by="subject"), replace(perf[0], fed_by="other"),
               replace(perf[0], attempts=2))) and all(scenario_findings(sc) == [] for sc in perf))
    expect("the proxy is the two tests upstream's Unix arm links it to",
           {p.name for p in PROGRAM_LIST if p.proxy} == set(PROXIED_TESTS))

    with tempfile.TemporaryDirectory() as tmp:
        root = pathlib.Path(tmp)
        for rel in ("examples/unix/c11/z_sub.c", "examples/windows/z_new.c", "tests/z_api_x_test.c",
                    "tests/z_other_test.c"):
            (root / rel).parent.mkdir(parents=True, exist_ok=True)
            (root / rel).write_text("int main(void) { return 0; }\n", encoding="utf-8")
        expect("the population is the examples and the API tests, nothing else",
               population(root) == {"examples/unix/c11/z_sub.c", "examples/windows/z_new.c", "tests/z_api_x_test.c"})
        found = table_findings(root)
        expect("a program upstream adds is a finding until it is placed",
               any("examples/windows/z_new.c is a program of zenoh-pico" in f for f in found), found)
        expect("a program named here that the tree lacks is a finding",
               any("examples/unix/c11/z_pub.c is named here and is no program" in f for f in found))
        expect("an empty tree is a finding, never a pass", table_findings(root / "none") != [])

    expect("the sets are read off the directories",
           set_of("tests/z_api_bytes_test.c") == "tests" and set_of("examples/unix/c11/z_sub.c") == "c11"
           and set_of("examples/unix/c99/z_sub.c") == "c99" and set_of("examples/windows/z_sub.c") == "windows")
    expect("a directory of no set is refused", refused(lambda: set_of("examples/zephyr/z_sub.c")))
    expect("Linux does not run zenoh-pico's Windows programs",
           all(PROGRAMS[proc].set != "windows" for sc in selected("linux", None, None)
               for proc in (sc.programs if isinstance(sc, ScriptCase) else (sc.subject.program,))))
    expect("Windows runs all four sets of programs, and the scripts",
           {PROGRAMS[sc.subject.program].set for sc in selected("windows", None, None) if isinstance(sc, Scenario)}
           == set(SETS) - {SCRIPTS}
           and any(isinstance(sc, ScriptCase) for sc in selected("windows", None, None)))
    for host in HOSTS:
        for multi in BOTH_ARMS:
            owed = {prog.path for prog in PROGRAM_LIST if prog.set in HOST_SETS[host] and multi in prog.arms}
            unplayed = sorted(owed - programs_of(selected(host, None, None, multi)))
            expect(f"every program of a set a {host} host runs is started there in the {ARM_WORDS[multi]} arm, "
                   "where it plays in that arm", unplayed == [], unplayed)
    expect("the scripts set is the script cases of the host and the arm, and only they",
           [sc.id for sc in selected("linux", [SCRIPTS], None)]
           == [case.id for case in SCRIPT_CASES if "linux" in case.hosts and True in case.arms]
           and not any(case.tool for case in selected("windows", [SCRIPTS], None))
           and any(case.tool for case in selected("linux", [SCRIPTS], None)))
    expect("a scenario is held to the programs of the hosts that compile its subject's set, and no other",
           scenario_findings(SCENARIO_BY_ID["windows/z_sub"]) == []
           and any("plays on a host that does not compile" in f for f in scenario_findings(
               Scenario(Proc(ex("z_get")), Proc("examples/windows/z_queryable.c", ends=False), first="subject",
                        hosts=("linux",)))))
    expect("the C++ test is compiled as C++, in the tests set",
           PROGRAMS["tests/cpp/z_cpp_clone_test.cpp"].cxx and set_of("tests/cpp/z_cpp_clone_test.cpp") == "tests"
           and not PROGRAMS["tests/z_client_test.c"].cxx)
    expect("a gate's off switches are read from #if and #elif, continued lines joined, but the threading one",
           gate_needs_off("#if Z_FEATURE_A == 1 && \\\n    Z_FEATURE_LOCAL_SUBSCRIBER == 0\n#elif Z_FEATURE_B==0\n"
                          "#if Z_FEATURE_MULTI_THREAD == 0\nint x = Z_FEATURE_C == 0;\n")
           == {"Z_FEATURE_LOCAL_SUBSCRIBER", "Z_FEATURE_B"})
    sub = SCENARIO_BY_ID["c11/z_sub"]
    off_gated = Program("tests/z_off_gated_test.c", needs_off=("Z_FEATURE_LOCAL_SUBSCRIBER",))
    gated = Scenario(Proc(off_gated.path), router=False)
    table = {**PROGRAMS, off_gated.path: off_gated}
    kept, left = played_by_header([gated, sub], frozenset({"Z_FEATURE_LOCAL_SUBSCRIBER", "Z_FEATURE_QUERY"}), table)
    expect("a header that states on a switch a program's gate needs off does not play it, and says which",
           kept == [sub] and left == [(gated, ["Z_FEATURE_LOCAL_SUBSCRIBER off"])], (kept, left))
    expect("a header that states none of them on plays every scenario",
           played_by_header([gated, sub], frozenset({"Z_FEATURE_QUERY"}), table) == ([gated, sub], []))
    peers = [SCENARIO_BY_ID[f"tests/{name}"] for name in ("z_test_peer_unicast", "z_test_peer_multicast")]
    peer_texts = [(PICO / sc.subject.program).read_text(encoding="utf-8") for sc in peers]
    peer_fixed = [corrected(text, corrections_of(PROGRAMS[sc.subject.program]), sc.subject.program)
                  for sc, text in zip(peers, peer_texts)]
    expect("the peer tests' gates are corrected to drop their one term on session-local delivery and no other, "
           "so a header that states the session-local switches on plays them, as one that states them off does",
           all(gate_needs_off(text) == {"Z_FEATURE_LOCAL_SUBSCRIBER"} for text in peer_texts)
           and all(gate_needs_off(text) == set() and NO_LOCAL_DELIVERY_TERM not in text for text in peer_fixed)
           and all(len(text) == len(fixed) + len(NO_LOCAL_DELIVERY_TERM)
                   and text.replace(NO_LOCAL_DELIVERY_TERM, "", 1) == fixed for text, fixed in zip(peer_texts, peer_fixed))
           and all("pub_opts.allowed_destination = Z_LOCALITY_REMOTE;" in text
                   and "qry_opts.allowed_destination = Z_LOCALITY_REMOTE;" in text for text in peer_fixed)
           and all(not PROGRAMS[sc.subject.program].needs_off for sc in peers)
           and played_by_header(peers, frozenset(LOCAL_DELIVERY)) == (peers, [])
           and played_by_header(peers, frozenset()) == (peers, []))
    expect("a peer test's gate correction is refused on a line without its term, or with it twice",
           refused(lambda: local_delivery_guard("#if Z_FEATURE_QUERY == 1\n"))
           and refused(lambda: local_delivery_guard(NO_LOCAL_DELIVERY_TERM * 2 + "\n"))
           and local_delivery_guard("#if A == 1 && " + NO_LOCAL_DELIVERY_TERM + "B == 1\n")
           == (("#if A == 1 && " + NO_LOCAL_DELIVERY_TERM + "B == 1\n", "#if A == 1 && B == 1\n"),))
    local = [SCENARIO_BY_ID[f"tests/{name}"] for name in LOCAL_TESTS]
    expect("the tests of the session-local switches play where the header states each on, and are said where it "
           "does not", played_by_header(local, frozenset(LOCAL_DELIVERY)) == (local, [])
           and played_by_header(local, frozenset()) == ([], [(sc, [f"{on[0]} on"])
                                                             for sc, on in zip(local, LOCAL_TESTS.values())]),
           played_by_header(local, frozenset()))
    expect("a test of one session-local switch is not played for the other",
           played_by_header(local, frozenset({"Z_FEATURE_LOCAL_SUBSCRIBER"}))[0] == local[:1])
    expect("a gate's on switches are the session-local ones of the #if whose #else is the stub main, continued "
           "lines joined, and not those of a case within a body",
           gate_needs_on("#if Z_FEATURE_A == 1 && \\\n    Z_FEATURE_LOCAL_SUBSCRIBER == 1\nint main(void) {}\n#else\n"
                         "int main(void) {}\n#endif\n") == {"Z_FEATURE_LOCAL_SUBSCRIBER"}
           and gate_needs_on("#if Z_FEATURE_A == 1\n#if Z_FEATURE_LOCAL_QUERYABLE == 1\nvoid f(void) {}\n#endif\n"
                             "int main(void) {}\n#else\nint main(void) {}\n#endif\n") == set())
    inc, work = pathlib.Path("inc"), pathlib.Path("work")
    lib_w = Library(LIBRARY, "w", [inc], ["w.lib"], [])
    cxx_calls = cl_calls(PROGRAMS["tests/cpp/z_cpp_clone_test.cpp"], lib_w, Crypto([], []), pathlib.Path("t.cpp"),
                         work / "t.exe", work)
    c_calls = cl_calls(PROGRAMS["tests/z_client_test.c"], lib_w, Crypto([], []), pathlib.Path("c.c"), work / "c.exe",
                       work)
    expect("a C++ program takes the library's headers as system ones at no warning level, as CMake does an "
           "imported target's", len(cxx_calls) == 3 and f'/external:I"{inc}"' in cxx_calls[0][1]
           and "/external:W0" in cxx_calls[0][1] and f'/I"{inc}"' not in cxx_calls[0][1] and cxx_calls[0][2] == CXX_STD,
           cxx_calls)
    expect("its C units, and a C program, take the library's headers as their own",
           len(c_calls) == 1 and all(f'/I"{inc}"' in args and "/external:" not in args
                                     for _, args, _ in (cxx_calls[1], c_calls[0])), (cxx_calls, c_calls))
    expect("a set the host does not run is refused", refused(lambda: selected("linux", ["windows"], None)))
    expect("an unknown id is refused", refused(lambda: selected("linux", None, ["c11/z_nothing"])))
    # Red when a run builds before it says what its arguments got wrong.
    def wrong(host: str, **given: object) -> str:
        try:
            arguments_checked(argparse.Namespace(**{"sets": None, "only": None, **given}), host)
        except Refusal as err:
            return str(err)
        return ""

    expect("arguments no run could take are refused with no library read, naming the scenarios near a wrong name",
           "near it: c11/z_pub" in wrong("windows", only="tests/c11/z_pub")
           and "z_nowhere" in wrong("linux", only="z_nowhere")
           and "does not run the set" in wrong("linux", sets="windows") and "K/N" in wrong("windows", part="3/2")
           and "--ports" in wrong("windows", ports="21000") and "--groups" in wrong("windows", groups="10.0.0.0/8")
           and "shorter" in wrong("windows", only="tests/z_perf_tx", measure=1, measure_bound=1.0)
           and "--only" in wrong("windows", measure=1, measure_bound=900.0),
           [wrong("windows", only="tests/c11/z_pub"), wrong("linux", sets="windows")])
    expect("arguments a run could take pass, a scenario of either threading arm and one of the host alone among them",
           all(wrong(host, only=",".join(sc.id for sc in selected(host, None, None, multi)), part="1/2",
                     ports="21000-21999", groups="239.200.0.0/16") == "" for host in HOSTS for multi in BOTH_ARMS)
           and wrong("linux") == "")
    nowhere = argparse.Namespace(package=None, host_library="no-such-profile", zenohd=None, sets=None, only="z_nowhere",
                                 build_into=None, prebuilt=None)
    began_nothing: list[str] = []
    try:
        cmd_run(nowhere, lambda script, env: began_nothing.append(script) or 0)
        said_first = ""
    except Refusal as err:
        said_first = str(err)
    expect("a run refuses an id of no scenario before it provides or builds anything",
           "z_nowhere" in said_first and began_nothing == [], (said_first, began_nothing))
    expect("an id narrows to its one scenario",
           [sc.id for sc in selected("windows", None, ["c99/z_sub"])] == ["c99/z_sub"])
    st_ids = {host: {sc.id for sc in selected(host, None, None, False)} for host in HOSTS}
    upstream_st = ({f"tests/{n}" for n in ALONE_TESTS} | {f"c11/{n}" for n in ST_EXAMPLES}
                   | {f"c99/{n}" for n in ST_EXAMPLES} | {"scripts/single_thread/pub_and_sub"})
    expect("the single-threaded arm plays what upstream's build of that arm runs: the API tests that need no "
           "network, its examples of each set the host compiles, and single_thread.py",
           st_ids["linux"] == upstream_st
           and st_ids["windows"] == upstream_st | {f"windows/{n}" for n in ST_EXAMPLES}, st_ids)
    mt_programs = {path for sc in selected("windows", None, None, True)
                   for path in (sc.programs if isinstance(sc, ScriptCase)
                                else (sc.subject.program,) + ((sc.peer.program,) if sc.peer else ()))}
    expect("the multi-threaded arm plays no program of the single-threaded one, and still the tests both run",
           not any(False in PROGRAMS[path].arms and True not in PROGRAMS[path].arms for path in mt_programs)
           and {f"tests/{n}.c" for n in ALONE_TESTS} <= mt_programs
           and "scripts/single_thread/pub_and_sub" not in {sc.id for sc in selected("windows", None, None)})
    expect("every program of a single-threaded scenario is of that arm, its peer too",
           all(False in PROGRAMS[proc.program].arms for sc in SCENARIOS if isinstance(sc, Scenario)
               and False in PROGRAMS[sc.subject.program].arms for _, proc in order_of(sc)))
    expect("a peer of the other threading arm is a finding",
           any("does not play in every threading arm" in f for f in scenario_findings(
               Scenario(p(c11, "z_sub_st", E + ("-n", "1"), ready=UP), p(c11, "z_pub", E, ends=False),
                        first="subject", witnesses=(("subject", SUB_GOT_PUB),)))))
    expect("an id of the other arm is refused",
           refused(lambda: selected("linux", None, ["c11/z_pub_st"], True))
           and refused(lambda: selected("linux", None, ["c11/z_pub"], False)))
    expect("a header's threading arm is read from its switch, and one that does not state it is refused",
           header_multi_thread("#define Z_FEATURE_MULTI_THREAD 1\n", "h")
           and not header_multi_thread("#define Z_FEATURE_MULTI_THREAD 0\n", "h")
           and refused(lambda: header_multi_thread("#define Z_FEATURE_QUERY 1\n", "h")))

    pair = ("check(&e2));", "check(&e4));")
    text = "a\n    assert(z_internal_encoding_check(&e2));\n"
    expect("the correction replaces its one line",
           "check(&e4));" in corrected(text, (pair,), "t") and "check(&e2));" not in corrected(text, (pair,), "t"))
    expect("a correction found twice is refused", refused(lambda: corrected(text + text, (pair,), "t")))
    expect("a correction not found is refused", refused(lambda: corrected("a\n", (pair,), "t")))
    expect("corrections are made in order, a later one reading what an earlier one wrote",
           corrected("a", (("a", "b"), ("b", "c")), "t") == "c")
    expect("the encoding test runs as upstream wrote it",
           corrections_of(PROGRAMS["tests/z_api_encoding_test.c"]) == ())
    expect("no correction leaves the text as it is", corrected("x", (), "t") == "x")

    expect("line ends are made LF", normalized(b"a\r\nb\n") == "a\nb\n")
    expect("nm's undefined names, a versioned one read as its name",
           nm_imports("                 U z_open\n                 U __libc_start_main@GLIBC_2.34\n")
           == {"z_open", "__libc_start_main"})
    listing = ("Dump of file z_sub.exe\n\n  Section contains the following imports:\n\n    wz_capi_pico.dll\n"
               "             140012000 Import Address Table\n\n                           1A z_open\n"
               "                          2B z_open_options_default\n\n    KERNEL32.dll\n"
               "                          5E4 Sleep\n\n  Summary\n\n        1000 .data\n")
    expect("dumpbin's imports by name", dumpbin_imports(listing) == {"z_open", "z_open_options_default", "Sleep"},
           dumpbin_imports(listing))
    expect("a longer name is not z_open", "z_open" not in dumpbin_imports("                  2B z_open_x\n"))
    with tempfile.TemporaryDirectory() as tmp:
        top = pathlib.Path(tmp) / "pinned"
        (top / "include" / "zenoh-pico").mkdir(parents=True)
        (top / "include" / "zenoh-pico" / "config.h").write_text(
            "#define Z_FEATURE_MULTI_THREAD 1\n#define Z_FEATURE_LINK_TLS 0\n", encoding="utf-8")
        (top / "release" / "lib").mkdir(parents=True)
        (top / "release" / "bin").mkdir(parents=True)
        (top / "release" / "lib" / "pinned_pico.lib").write_bytes(b"lib")
        (top / "release" / "bin" / "pinned_pico-2.dll").write_bytes(b"dll")
        named = {"target": pwp.ARCHES["x64"][0], "form": "single", "libraries": ["pinned_pico"],
                 "core": {"abi_major": 2}, "features": ["f"]}
        lib, features, arch = packaged_library(top, named, "pinned.zip")
        expect("a package built under another library's name is read by the names its manifest states, "
               "the import library as `<library>.lib` and the DLL under the ABI major",
               lib.link == [str(top / "release" / "lib" / "pinned_pico.lib")]
               and lib.runtime == [top / "release" / "bin" / "pinned_pico-2.dll"]
               and features == ["f"] and arch == "x64" and lib.multi and not lib.tls, (lib, features, arch))
        for manifest, missing in (({k: v for k, v in named.items() if k != "libraries"},
                                   f"release/lib/{pwp.LIBRARY}.lib"),
                                  ({**named, "core": {"abi_major": 3}}, "release/bin/pinned_pico-3.dll")):
            try:
                packaged_library(top, manifest, "pinned.zip")
                expect(f"a package that has no {missing} is refused", False)
            except Refusal as err:
                expect(f"a package that has no {missing} is refused by that file ({err})",
                       str(err) == f"pinned.zip has no {missing}")
        expect("a manifest that lists no features is refused",
               refused(lambda: packaged_library(top, {**named, "features": []}, "pinned.zip")))
        (top / "release" / "bin" / "pinned_pico-0_1.dll").write_bytes(b"dll")
        versioned = {**named, "product_version": "0.1.0", "version": "0.1.0"}
        # Red if the DLL is looked for under the ABI major where the manifest names it by a product
        # version, the name the package wrote it under.
        expect("a package that names its DLL by a product version is read by that name",
               packaged_library(top, versioned, "pinned.zip")[0].runtime
               == [top / "release" / "bin" / "pinned_pico-0_1.dll"])
    expect("the reference's switches in name order",
           reference_flags({"Z_FEATURE_B": 0, "Z_FEATURE_A": 1}) == ["-DZ_FEATURE_A=1", "-DZ_FEATURE_B=0"])
    header = "#define Z_FEATURE_A 1\n#define Z_FEATURE_B 0\n"
    expect("a switch the header states as asked is not refused",
           refused_switches({"Z_FEATURE_A": 1, "Z_FEATURE_B": 0}, header) == [])
    expect("a switch the header states otherwise is refused",
           refused_switches({"Z_FEATURE_A": 0, "Z_FEATURE_B": 1}, header) == ["Z_FEATURE_A", "Z_FEATURE_B"])
    made = make_values(MAKEFILE.read_text(encoding="utf-8"))
    expect("zenoh-pico's GNUmakefile states a make value of each value switch, read as written",
           list(made) == list(MAKE_SWITCHES) and all(value > 0 for value in made.values()), made)
    expect("a GNUmakefile that states a value switch no value is refused",
           refused(lambda: make_values("FRAG_MAX_SIZE?=300000\nBATCH_UNICAST_SIZE?=65535\n")))
    decl = wz_config.load_decl()
    for profile in (pwp.LIKE_PROFILE, *PROGRAM_PROFILES):
        text = (wz_config.PROFILES / f"{profile}.conf").read_text(encoding="utf-8")
        if profile in PROGRAM_PROFILES:
            found = profile_values_findings(decl, profile, text, made)
            expect(f"{profile} states each of zenoh-pico's make values through the limit its switch is "
                   "anchored to, so a script that sends past zenoh-pico's CMake defaults plays on it",
                   found == [], found)
        found = host_limit_findings(decl, profile, text)
        expect(f"{profile} holds each count zenoh-pico's own tests hold a host session to", found == [], found)
    # A program built against a header that states zenoh-pico's local switches compiles in the
    # cases that reach its own session (z_api_matching_test's locality cases, the local cases of
    # z_api_advanced_pubsub_test and z_api_callback_drop_on_undeclare_test, z_api_queryable_test's
    # local gets), which wait on a delivery the session must make with nothing stated.
    policies = [pol for pol in decl["policies"] if pol.get("brought_by")]
    for profile in PROGRAM_PROFILES:
        kconf = wz_config.resolve([wz_config.PROFILES / f"{profile}.conf"])
        feats = set(wz_config.configured_features(decl, "pico", kconf))
        off = [pol["id"] for pol in policies
               if feats & set(pol["brought_by"]) and wz_config.resolved_policy(kconf, pol) != "on"]
        expect(f"{profile} opens its sessions with each delivery its header's local switches state on",
               off == [], off)
    expect("the deliveries zenoh-pico's local switches bring are declared as brought by them",
           {pol["id"] for pol in policies} >= {"local-subscriber", "local-queryable"})
    pushed = push_program_profiles(CI_WORKFLOW.read_text(encoding="utf-8"))
    expect(f"every profile ci.yml's {PUSH_PROGRAMS_JOB} runs zenoh-pico's programs on is held as one they run on",
           pushed != [] and set(pushed) <= set(PROGRAM_PROFILES), pushed)
    job_text = ("jobs:\n  other:\n    with:\n      profile: x\n  pico-dll-windows:\n    steps:\n"
                "      - with:\n          profile: a\n\n      - with:\n          profile: a-st\n  next:\n"
                "      profile: y\n")
    expect("the push's profiles are read from its job alone, and a workflow without the job is refused",
           push_program_profiles(job_text) == ["a", "a-st"]
           and refused(lambda: push_program_profiles("jobs:\n  other:\n      profile: x\n")))
    past = list(host_limits_past_defaults(decl))
    gets = "CONFIG_WZ_LIMIT_MAX_PENDING_QUERIES=10000\n"
    expect("a profile silent on a host count its default is under, or that states one below it, is named, and "
           "one at it, past it or silent where the default holds it is not",
           past == ["MAX_PENDING_QUERIES"]
           and len(host_limit_findings(decl, "p", "")) == 1
           and len(host_limit_findings(decl, "p", gets + "CONFIG_WZ_LIMIT_HELD_SAMPLES=18\n")) == 1
           and host_limit_findings(decl, "p", gets) == []
           and host_limit_findings(decl, "p", gets + "CONFIG_WZ_LIMIT_HELD_SAMPLES=900\n") == [], past)
    kconfigs = {lim.get("kconfig") for lim in decl["limits"]}
    words = host_program_env(decl)
    expect("the host counts past a default are one word each, named as the build reads a declared limit",
           dict(word.split("=", 1) for word in words)
           == {f"WZ_LIMIT_{name}": str(HOST_PROGRAM_LIMITS[name]) for name in past}
           and all(word.split("=", 1)[0] in kconfigs for word in words), words)
    found = integration_build_findings(WZ_BUILDS.read_text(encoding="utf-8"))
    expect("wz-builds.sh builds the integration arm's library at the counts zenoh-pico's own tests hold a "
           "host session to", found == [], found)
    stated = ('pico_build_header_arm() {\n'
              '    (cd crates && env $4 cargo build -p wz-capi-pico-lib --no-default-features \\\n'
              '}\n'
              'pico_build_arm() {\n'
              '    if [[ "$1" == integration ]]; then\n'
              '        host_env="$(python3 scripts/lib/pico_upstream_programs.py --host-program-env)" || return 1\n'
              '    fi\n'
              '    pico_build_header_arm "$1" "$header" "$target" "$arm_env $host_env"\n'
              '}\n')
    expect("an integration build that reads no host count, or hands its cargo none, is named, and one "
           "that does both is not",
           integration_build_findings(stated) == []
           and len(integration_build_findings("pico_build_arm() {\n    cargo build\n}\n")) == 3
           and len(integration_build_findings(stated.replace("integration", "local"))) == 1
           and len(integration_build_findings(stated.replace(" $host_env", ""))) == 1
           and len(integration_build_findings(stated.replace("env $4 ", ""))) == 1
           and integration_build_findings("") == [f"scripts/lib/wz-builds.sh defines no {ARM_BUILD}"])
    expect("zenoh-pico's CMake default of a value switch is its anchored limit's default, and a switch "
           "anchored to no limit has none",
           cmake_value(decl, "BATCH_MULTICAST_SIZE") == 2048 and refused(lambda: cmake_value(decl, "Z_NONE")))
    expect("a library's group batch is the number its value switches name, else zenoh-pico's CMake default",
           library_group_batch(decl, {"BATCH_MULTICAST_SIZE": 8192}) == 8192
           and library_group_batch(decl, {"FRAG_MAX_SIZE": 300000}) == 2048)
    rpc = {case.name: case for case in routed_peer_client_cases()}
    expect("the routers of routed_peer_client.py's UDP arms state the library's group batch, and its TCP "
           "arms' keep zenohd's own",
           len(rpc) == 4 and all(case.router is not None and case.router.group_batch == name.startswith("udp_")
                                 for name, case in rpc.items()), sorted(rpc))
    expect("a router given a batch is started with its link batch at it, and one given none is not",
           zenohd_words(("tcp/0.0.0.0:0",), True, None, 2048)[-4:-2]
           == ["--cfg", "transport/link/tx/batch_size:2048"]
           and "--cfg" not in zenohd_words(("tcp/0.0.0.0:0",), True, None, None))
    expect("a router scouts on the group of its play where it has one, and is told nothing of it where it scouts "
           "on its default or not at all",
           zenohd_words(("tcp/0.0.0.0:0",), True, None, None, "239.192.0.1:20002")[:4]
           == ["-l", "tcp/0.0.0.0:0", "--cfg", 'scouting/multicast/address:"239.192.0.1:20002"']
           and "--cfg" not in zenohd_words((), True, None, None, SCOUT_GROUP)
           and "--cfg" not in zenohd_words((), False, None, None, "239.192.0.1:20002"))
    expect("a case whose router states the library's group batch is not played without the batch, and "
           "is with it",
           "group batch" in (batch_unplayable(rpc["udp_pub_first"], None) or "")
           and batch_unplayable(rpc["udp_pub_first"], 2048) is None)
    expect("a case whose router keeps zenohd's own batch is played without one",
           all(batch_unplayable(case, None) is None for name, case in rpc.items() if not name.startswith("udp_"))
           and any(not name.startswith("udp_") for name in rpc), sorted(rpc))
    expect("a profile silent on a make value or at another number is named, and a switch anchored to "
           "no limit is a finding",
           len(profile_values_findings(decl, "p", "CONFIG_WZ_LIMIT_PICO_FRAG_MAX_BYTES=4096\n",
                                       {"FRAG_MAX_SIZE": 300000, "BATCH_UNICAST_SIZE": 65535})) == 2
           and profile_values_findings(decl, "p", "CONFIG_WZ_LIMIT_PICO_FRAG_MAX_BYTES=300000\n",
                                       {"FRAG_MAX_SIZE": 300000}) == []
           and len(profile_values_findings(decl, "p", "", {"Z_FEATURE_PUBLICATION": 1})) == 1)
    with tempfile.TemporaryDirectory(prefix="pico-upstream-selftest-") as tmp:
        top = pathlib.Path(tmp)
        (top / "zenoh-pico").mkdir()
        (top / "zenoh-pico" / "config.h").write_text(
            "#define Z_FRAG_MAX_SIZE 300000\n#define Z_BATCH_UNICAST_SIZE 2048\n", encoding="utf-8")
        held = library_values(Library(LIBRARY, "a library", [top], [], []))
        expect("the control is asked for each value switch the library's header states past zenoh-pico's "
               "default, and for none it states at the default", held == {"FRAG_MAX_SIZE": 300000}, held)
        expect("a library whose headers hold no config.h is refused",
               refused(lambda: library_values(Library(LIBRARY, "a library", [top / "absent"], [], []))))

    sc = Scenario(Proc("examples/unix/c11/z_get.c", E), Proc("examples/unix/c11/z_queryable.c", E, ends=False),
                  witnesses=(("subject", GOT_REPLY), ("peer", GOT_QUERY)))
    good = [Record("peer", sc.peer, None, " >> [Queryable handler] Received Query 'demo/example/**'\n"),
            Record("subject", sc.subject, 0, ">> Received PUT ('demo/example/zenoh-pico-queryable': 'x')\n")]
    expect("the peer first unless the scenario says the subject", [r for r, _ in order_of(sc)] == ["peer", "subject"])
    expect("a pair that says the subject starts with it",
           [r for r, _ in order_of(Scenario(sc.subject, sc.peer, first="subject"))] == ["subject", "peer"])
    lone = Scenario(Proc("examples/unix/c11/z_info.c", E), witnesses=(("subject", ROUTER_ID),))
    expect("a lone subject that names no first holds and starts alone",
           scenario_findings(lone) == [] and [r for r, _ in order_of(lone)] == ["subject"], scenario_findings(lone))
    expect("a lone subject that names a first orders a pair it does not have",
           any("orders a pair it does not have" in f
               for f in scenario_findings(Scenario(lone.subject, first="peer", witnesses=lone.witnesses))))
    expect("a first that is neither role is a finding",
           any("neither its subject nor its peer" in f for f in scenario_findings(Scenario(sc.subject, sc.peer,
                                                                                            first="router"))))
    expect("a pair as the table writes it holds", scenario_findings(sc) == [], scenario_findings(sc))
    expect("a pair that ended as it should with every witness passes", judge(sc, good, 1.0) == [],
           judge(sc, good, 1.0))

    def changed(index: int, **kw) -> list[Record]:
        out = [Record(r.role, r.proc, r.status, r.text) for r in good]
        for key, value in kw.items():
            setattr(out[index], key, value)
        return out

    expect("a one-shot that did not end is red",
           any("did not end" in w for w in judge(sc, changed(1, status=None), 1.0)))
    expect("a one-shot that exited non-zero is red", any("exited 3" in w for w in judge(sc, changed(1, status=3), 1.0)))
    expect("a server that exited before it was stopped is red",
           any("before it was stopped" in w for w in judge(sc, changed(0, status=0), 1.0)))
    expect("a missing witness is red", any("the subject printed no line" in w
                                          for w in judge(sc, changed(1, text="nothing\n"), 1.0)))
    expect("a witness printed by the other process does not count",
           any("the peer printed no line" in w for w in judge(sc, changed(0, text=good[1].text), 1.0)))
    expect("a stub main is red even with a clean exit",
           any("stub main" in w for w in judge(sc, changed(1, text=good[1].text + STUB_MARKERS[0] + "\n"), 1.0)))
    expect("the router id is read across its line",
           not missing_witnesses(Scenario(Proc("examples/windows/z_info.c"), witnesses=(("subject", ROUTER_ID),)),
                                 {"subject": "Own ID: 01ab\nRouters IDs:\n 9f8e7d\nPeers IDs:\n"}))
    hello = 'Hello { zid: Some(0A1B), whatami: "Router", locators: , locators: ["tcp/10.0.0.5:7447"] }\n'
    scout = Scenario(Proc("examples/unix/c11/z_scout.c"), witnesses=(("subject", HELLO_ROUTER),), scouts=True)
    expect("a Hello is this router's by its port",
           not missing_witnesses(scout, {"subject": hello}, 7447)
           and missing_witnesses(scout, {"subject": hello}, 7448) != [])
    expect("a witness of the router's port matches nothing without a router",
           missing_witnesses(scout, {"subject": hello}, None) != [])
    expect("a witness of the router's port in a scenario with no router is a finding",
           any("names the port of a router" in f
               for f in scenario_findings(Scenario(scout.subject, witnesses=scout.witnesses, router=False))))
    expect("a scenario that scouts with no router is a finding",
           any("scouts for a router" in f for f in scenario_findings(Scenario(Proc("examples/unix/c11/z_bytes.c"),
                                                                              router=False, scouts=True))))
    expect("a reply is read by its form, on the key the query asked",
           re.search(GOT_REPLY, ">> Received PUT ('demo/example/**': 'Queryable from Pico!')\n", re.M) is not None
           and re.search(GOT_REPLY, ">> Received ('demo/example/**': 'x')\n", re.M) is not None
           and re.search(GOT_REPLY, ">> Received query final notification\n", re.M) is None
           and re.search(GOT_REPLY, ">> Received an error: Demo error\n", re.M) is None)
    expect("every program that takes no locator scouts for the router",
           all(sc.scouts for sc in SCENARIOS if PROGRAMS[sc.subject.program].set == "windows")
           and all(sc.scouts for sc in SCENARIOS if PROGRAMS[sc.subject.program].name == "z_scout")
           and all(sc.scouts for sc in SCENARIOS if sc.id == "c99/z_pong")
           and {PROGRAMS[sc.subject.program].name for sc in SCENARIOS
                if sc.scouts and PROGRAMS[sc.subject.program].set == "tests"}
           == {"z_multi_pubsub_test", "z_multi_queryable_test"} | set(LOCAL_TESTS))
    # At 1.10.2 zenoh-pico with this cache on answers a key from a lookup older than a subscriber
    # registered after it, and `z_api_advanced_pubsub_test`'s history cases receive nothing
    # (eclipse-zenoh/zenoh-pico PR 1243): the judge of the programs is built without it.
    decl = wz_config.load_decl()
    pico_table = wz_config.manifest_features(wz_config.MANIFESTS["pico"])
    expect("the reference is built without the receive cache zenoh-pico leaves off",
           all(wz_config.pico_reference(decl, wz_config.enabled_features(pico_table, named), target)
               .get("Z_FEATURE_RX_CACHE", 0) == 0
               for named in (["default"], ["default", "advanced"]) for target in (None, "x86_64-pc-windows-msvc")))
    expect("a Hello is read as zenoh-pico renders a router, \"Router\"",
           missing_witnesses(scout, {"subject": hello.replace('"Router"', '"Peer"')}, 7447) != [])
    expect("the programs that listen on a loopback port of their text are scenarios of their own, each saying the "
           "ports",
           all(SCENARIO_BY_ID[f"tests/{n}"].listens == ports for n, ports in FIXED_NETWORK.items())
           and not any(sc.listens for sc in SCENARIOS if PROGRAMS[sc.subject.program].name not in FIXED_NETWORK))
    lat = SCENARIO_BY_ID["c11/z_get_lat"]
    expect("the latency pair is two peers on a listener the queryable holds, with no router",
           not lat.router and lat.peer is not None and LISTEN in lat.peer.args and "-l" in lat.peer.args
           and LISTEN in lat.subject.args and "-e" in lat.subject.args and order_of(lat)[0][0] == "peer")
    expect("a listener only one process names is a finding",
           any("a listener the harness gives" in f for f in scenario_findings(
               Scenario(lat.subject, Proc(lat.peer.program, ("-m", "peer")), router=False,
                        witnesses=lat.witnesses))))
    pong = SCENARIO_BY_ID["c99/z_pong"]
    expect("a pong whose own set's ping races is answered by the C11 ping",
           pong.peer is not None and PROGRAMS[pong.peer.program].set == "c11" and scenario_findings(pong) == [])
    expect("a peer of neither the subject's set nor the C11 one is a finding",
           any("of neither its subject's set" in f for f in scenario_findings(
               Scenario(pong.subject, Proc("examples/windows/z_pub.c"), first="subject",
                        witnesses=pong.witnesses, scouts=True))))
    written = [Record(r.role, r.proc, r.status, r.text, r.starts, "e" if n else "") for n, r in enumerate(good)]
    round_trip = PlayResult.from_json(json.loads(json.dumps(PlayResult(
        "", written, 7447, "log", ["f"], [replace(written[0], role="router", drops=2)], {"own": True}).to_json())))
    expect("a play read back from the sandbox's file is the play written",
           [(r.role, r.proc, r.status, r.text, r.starts, r.err) for r in round_trip.records]
           == [(r.role, r.proc, r.status, r.text, r.starts, r.err) for r in written]
           and round_trip.port == 7447 and round_trip.router_log == "log" and round_trip.unmeasured == ""
           and round_trip.findings == ["f"] and round_trip.network == {"own": True}
           and [(r.role, r.drops) for r in round_trip.routers] == [("router", 2)])
    expect("a runner told no network plays on this process's", not Runner(Linux(), Library(LIBRARY, "w", [], [], []),
                                                                Library(REFERENCE, "p", [], [], []),
                                                                pathlib.Path("zenohd"), pathlib.Path("."),
                                                                True).network.sandbox)
    shown = diagnostics(sc, "t", good, None)
    expect("a line that is not a pass is read with the tail of each process",
           "--- peer examples/unix/c11/z_queryable.c" in shown and "--- subject examples/unix/c11/z_get.c" in shown
           and "exit 0" in shown and "stopped" in shown and "Queryable handler" in shown, shown)
    # Red where only the tail of a play that is not a pass is left once its directory is gone, or where a
    # run of passes keeps anything.
    with tempfile.TemporaryDirectory(prefix="pico-upstream-selftest-") as tmp:
        keep = pathlib.Path(tmp) / "keep"
        keeper = Runner(Linux(), Library(LIBRARY, "w", [], [], []), Library(REFERENCE, "p", [], [], []),
                        pathlib.Path("zenohd"), pathlib.Path(tmp) / "scratch", True, keep=keep)
        keeper.build = lambda path, letter: Built(pathlib.Path("exe"))  # type: ignore[method-assign]
        whole = {name: "".join(f"{name} line {n}\n" for n in range(3 * TAIL_LINES))
                 for name in ("subject-1.log", "subject-2.log", "peer-1.out", "peer-1.err", "zenohd.log")}

        def play_of(result: PlayResult) -> Callable[..., PlayResult]:
            def played(sc: Scenario | ScriptCase, exes: dict[str, pathlib.Path], tag: str,
                       told: dict[str, str] | None = None) -> PlayResult:
                work = keeper.work(sc, tag)
                work.mkdir(parents=True)
                for name, text in (*whole.items(), ("play.json", "{}")):
                    (work / name).write_text(text, encoding="utf-8")
                return result
            return played

        letters = {"subject": LIBRARY, "peer": REFERENCE}
        case = SCRIPT_CASES[0]
        keeper.played = play_of(PlayResult("", good, 7447, None))  # type: ignore[method-assign]
        passed = keeper.attempt(sc, letters, "passed")
        kept_by_a_pass = keep.exists()
        failing = [good[0], replace(good[1], status=1, text=whole["subject-2.log"], drops=4, dropped_s=1.5)]
        router = Record("router", Proc("zenohd", ends=False), None, "", 1, drops=2, dropped_s=-0.5)
        keeper.played = play_of(PlayResult("", failing, 7447, None, [], [router],  # type: ignore[method-assign]
                                           {"own": True, "rmem_default": 212992}))
        failed = keeper.attempt(sc, letters, "failed")
        keeper.played = play_of(PlayResult("no router", [], None, None))  # type: ignore[method-assign]
        unmeasured = [keeper.attempt(one, letters, "unmeasured") for one in (sc, case)]
        ran = PlayResult("", [Record(proc.role, Proc(proc.program), 0, "", ended_s=4.0) for proc in case.procs], None, None)
        keeper.played = play_of(ran)  # type: ignore[method-assign]
        expect("a play of a script case hands back what each of its programs did, as a scenario's does",
               keeper.play_once(case, letters, "records") == ("", True, "", ran.records))
        # Red when zenoh-pico's play whose session did not open is a failure of its scenario, or the library's is not.
        absent = [replace(rec, status=1, text=f"Opening session...\n{SESSION_UNOPENED}\n") for rec in good]
        alone = replace(case, script=NO_ROUTER)
        ran_absent = [replace(rec, text=SESSION_UNOPENED) for rec in ran.records]
        control = {"subject": REFERENCE, "peer": REFERENCE}
        passing = [replace(good[0], text=good[0].text + SESSION_UNOPENED), good[1]]
        reads = {}
        for word, one, result, given in (
                ("control", sc, PlayResult("", absent, 7447, None), control),
                ("library", sc, PlayResult("", absent, 7447, None), letters),
                ("passing", sc, PlayResult("", passing, 7447, None), control),
                ("script", case, replace(ran, records=ran_absent, findings=["a line is not there"]), control),
                ("no router", alone, replace(ran, records=ran_absent, findings=["a line is not there"]), control)):
            keeper.played = play_of(result)  # type: ignore[method-assign]
            reads[word] = keeper.attempt(one, given, f"unopened-{word}")[:2]
        # Red when the library's failure is put on a peer that opened, went on, dials the library, or that the library
        # did not outlast; or a peer that ended at its open is the library's failure.
        def shut_at(role: str, **said) -> list[Record]:
            return [replace(rec, **{"status": 1, "text": f"Opening session...\n{SESSION_UNOPENED}\n", **said})
                    if rec.role == role else rec for rec in good]

        beside, own_side = shut_at("peer"), shut_at("subject")
        went_on = shut_at("peer", text=f"{SESSION_UNOPENED}\nOpening session...\n")
        still = shut_at("peer", status=None)
        lat_subject = SCENARIO_BY_ID["c11/z_queryable_lat"]
        peers = {word: peer_unopened(one, records, {"subject"})
                 for word, one, records in (("beside", sc, beside), ("own side", sc, own_side), ("both", sc, absent),
                                            ("went on", sc, went_on), ("still", sc, still), ("dials", lat_subject, beside))}
        expect("a peer that ended at its own open is said so, and none that went on, that is still running, that dials "
               "the library, or beside a library that ended at its open too",
               peers.pop("beside") == f"{PEER_UNOPENED}: it exited 1 having printed '{SESSION_UNOPENED}'"
               and not any(peers.values()) and dials_subject(lat_subject)
               and not dials_subject(SCENARIO_BY_ID["c11/z_get_lat"]), peers)
        keeper.played = play_of(PlayResult("", beside, 7447, None))  # type: ignore[method-assign]
        shut_out = keeper.attempt(sc, letters, "peer-unopened")[:2]
        expect("a play of the library whose peer ended at its own open measured nothing of the library",
               shut_out[0].startswith(PEER_UNOPENED) and not shut_out[1], shut_out)
        group = SCENARIO_BY_ID["tests/z_perf_rx"]
        joined = [Record("subject", group.subject, None, "Start listening.\n"),
                  Record("peer", group.peer, 1, f"{SESSION_UNOPENED}\r\n")]
        hosted = Runner(types.SimpleNamespace(name="windows", width="x64"), keeper.libs[LIBRARY], keeper.libs[REFERENCE],
                        pathlib.Path("zenohd"), pathlib.Path(keep), True)
        told_why = {name: runner.read(group, "t", PlayResult("", joined, None, None), ["the subject did not end"],
                                      {"subject"})[:2] for name, runner in (("windows", hosted), ("linux", keeper))}
        expect("one that joins a group on a Windows host is said with the lines zenoh-pico reads the host's adapters by",
               told_why["windows"][0].startswith(PEER_UNOPENED) and _adapter_table() in told_why["windows"][0]
               and told_why["linux"][0].startswith(PEER_UNOPENED) and _adapter_table() not in told_why["linux"][0]
               and not told_why["windows"][1], told_why)
        expect("a play of zenoh-pico alone that fails with a session of its own unopened measured nothing and says "
               "whose; one with the library in it or that passes is read by its checks, and so is the script "
               "that looks for no router",
               reads["control"][0].startswith(UNOPENED) and "subject" in reads["control"][0]
               and not reads["control"][1] and reads["library"][1] and "exited 1" in reads["library"][0]
               and reads["passing"] == ("", True) and not reads["script"][1]
               and reads["no router"] == ("a line is not there", True), reads)
        kept_at = {tag: keep / one.id.replace("/", "-") / tag
                   for one, tag in ((sc, "failed"), (sc, "unmeasured"), (case, "unmeasured"))}
        held = {tag: {p.name: p.read_text(encoding="utf-8") for p in at.iterdir()} if at.is_dir() else {}
                for tag, at in kept_at.items()}
        counts = {tag: json.loads(held[tag].pop(SOCKETS_NAME, "{}")) for tag in held}
        # Red where a play leaves what its programs printed and not what the kernel dropped, or its router unsaid.
        expect("beside the outputs of a play that is not a pass one file says what each process and each router did "
               "and dropped, with what its network counted, and one that measured nothing why",
               [(rec["role"], rec["status"], rec["starts"], rec["drops"], rec["dropped_s"])
                for rec in counts["failed"].get("processes", [])]
               == [(rec.role, rec.status, rec.starts, rec.drops, rec.dropped_s) for rec in failing]
               and [(rec["role"], rec["program"], rec["status"], rec["drops"], rec["dropped_s"])
                    for rec in counts["failed"].get("routers", [])] == [("router", "zenohd", None, 2, -0.5)]
               and counts["failed"].get("network") == {"own": True, "rmem_default": 212992}
               and counts["unmeasured"] == {"scenario": case.id, "play": "unmeasured", "unmeasured": "no router",
                                            "processes": [], "routers": [], "network": None}, counts)
        keeper.keep = None
        unkept = keeper.attempt(sc, letters, "unkept")
        expect("every output of a play that is not a pass is kept whole, its earlier starts and its router's among "
               "them, a play that measured nothing and a script case's too, and where is said; a pass keeps nothing",
               passed == ("", True, "") and not kept_by_a_pass
               and failed[0] != "" and held["failed"] == whole and str(kept_at["failed"]) in failed[2]
               and "subject line 0\n" not in failed[2]
               and all(not measured and "5 output(s)" in text for _, measured, text in unmeasured)
               and (keep / case.id.replace("/", "-") / "unmeasured" / "zenohd.log").is_file()
               and "kept whole" not in unkept[2], (passed, failed, unmeasured, held.keys()))
        keeper.keep = pathlib.Path(tmp) / "a-file"
        keeper.keep.write_text("", encoding="utf-8")
        keeper.played = play_of(PlayResult("", failing, 7447, None))  # type: ignore[method-assign]
        unheld = keeper.attempt(sc, letters, "unheld")
        expect("outputs that cannot be kept are said so and leave the verdict as it is",
               unheld[:2] == failed[:2] and "could not be kept whole" in unheld[2], unheld)
    expect("a rate of the throughput pair", re.search(RATES, "x\n1234.567\n", re.M) is not None
           and re.search(RATES, "0.5\n", re.M) is None)
    expect("a status a script holds a program to is its exit byte, its SIGINT read as stopped",
           expected_statuses([0, -2]) == (0, None) and expected_statuses(255) == (255,)
           and script_status(4294967295, False) == 255 and script_status(-2, False) is None
           and script_status(0, True) is None and script_status(None, False) is None
           and script_status(-11, False) == -11)
    with tempfile.TemporaryDirectory() as tmp:
        root = pathlib.Path(tmp)
        (root / "tests").mkdir()
        (root / "tests" / "s.py").write_text(
            'X = 1\ndef f():\n    if a:\n        y = [0, -2]\n    else:\n        y = [254]\n'
            '    p = re.compile(r"a\\d")\n    q = g()\n', encoding="utf-8")
        expect("a script's value is read from its text, the index-th assignment in its order",
               script_constant(root, "tests/s.py", ScriptText("f", "y")) == [0, -2]
               and script_constant(root, "tests/s.py", ScriptText("f", "y", 1)) == [254]
               and script_constant(root, "tests/s.py", ScriptText(None, "X")) == 1
               and script_constant(root, "tests/s.py", ScriptText("f", "p", regex=True)) == r"a\d")
        expect("a value the script's text does not hold as a literal is refused",
               refused(lambda: script_constant(root, "tests/s.py", ScriptText("f", "y", 2)))
               and refused(lambda: script_constant(root, "tests/s.py", ScriptText("f", "q")))
               and refused(lambda: script_constant(root, "tests/s.py", ScriptText("g", "y")))
               and refused(lambda: script_constant(root, "tests/s.py", ScriptText(None, "y")))
               and refused(lambda: script_constant(root, "tests/none.py", ScriptText(None, "X"))))
        expect("a script of the tree neither played nor left out is a finding",
               any("tests/s.py is a script of zenoh-pico" in f for f in script_findings(root)))
    fake = ScriptCase("tests/s.py", "x", "pair", (ScriptProc("a", ex("z_sub")), ScriptProc("b", ex("z_pub"))),
                      waits_for="b")
    wants = {"a": Want((0, None), ("t: \nend",), (), ((r"t: \d+\n", "t: \n"),), True, False),
             "b": Want((255,), ("no leaks",), (r"(?m)^ok \d$",), (), False, True)}

    def played(a_status, a_text, a_err, b_status, b_err) -> list[Record]:
        return [Record("a", Proc(ex("z_sub")), a_status, a_text, 1, a_err),
                Record("b", Proc(ex("z_pub")), b_status, "", 1, b_err)]

    held = script_findings_of(fake, played(None, "t: 42\nend\n", "", 255, "ok 1\nno leaks"), wants)
    expect("a play that holds to its script's checks has no finding", held == [], held)
    broken = script_findings_of(fake, played(1, "t: 42\nnot the end\n", "a warning", None, "no leaks"), wants)
    expect("each check of a script is a finding of its own when it does not hold",
           any("the a exited 1" in f for f in broken) and any("the b was stopped" in f for f in broken)
           and any("the a did not print what the script expects" in f for f in broken)
           and any("the a wrote to its standard error" in f for f in broken)
           and any("the b printed no line matching" in f for f in broken), broken)
    restore = [case for case in SCRIPT_CASES if case.kind == "restore"]
    expect("every call of the restore script is a case, its clients dialling the proxy in front of its router",
           len(restore) == len(RESTORE_CALLS)
           and all(RESTORE_DIAL in proc.args for case in restore for proc in case.procs)
           and all(case.router == RESTORE_ROUTER for case in restore))

    tls_programs = [p for p in PROGRAM_LIST if p.tls]
    expect("the programs of the tls/ link are the two TLS examples and the TLS configuration test, each with its "
           "guard read as either switch, and the test alone calls Mbed TLS itself",
           {p.name for p in tls_programs} == {"z_pub_tls", "z_sub_tls", "z_tls_config_test"}
           and all(TLS_EITHER in corrected((PICO / p.path).read_text(encoding="utf-8"), corrections_of(p), p.name)
                   for p in tls_programs)
           and {p.name for p in PROGRAM_LIST if p.crypto} == {"z_tls_config_test"})
    pub_tls_text = (PICO / c11("z_pub_tls").path).read_text(encoding="utf-8")
    pems = inline_pems(pub_tls_text, "z_pub_tls")
    expect("a TLS example's material is read as the three PEM files of the router's listener",
           sorted(pems) == sorted(INLINE_PEMS.values())
           and all(pem.startswith(b"-----BEGIN ") for pem in pems.values()))
    expect("a TLS program's text that lacks a PEM, or carries one that is not base64 of a PEM, is refused",
           refused(lambda: inline_pems(pub_tls_text.replace("SERVER_KEY_PEM[]", "OTHER_KEY[]"), "t"))
           and refused(lambda: inline_pems("".join(f'static const char {n}[] = "aGVsbG8=";\n' for n in INLINE_PEMS),
                                           "t")))
    pub_tls = SCENARIO_BY_ID["c11/z_pub_tls"]
    expect("a TLS example dials the router's tls/ listener, and its peer the TCP one",
           pub_tls.tls and TLS_ROUTER in pub_tls.subject.args and pub_tls.peer is not None
           and ROUTER in pub_tls.peer.args and scenario_findings(pub_tls) == [], scenario_findings(pub_tls))
    expect("a tls/ listener handed to a program of a scenario whose router has none is a finding",
           any("tls/ listener" in f
               for f in scenario_findings(Scenario(pub_tls.subject, pub_tls.peer, witnesses=pub_tls.witnesses))))
    expect("a header states the tls/ link by zenoh-pico's switch or by wz's own macro",
           header_tls("#define Z_FEATURE_LINK_TLS 1\n")
           and header_tls("#define Z_FEATURE_LINK_TLS 0\n#define ZEXT_FEATURE_LINK_TLS 1\n")
           and not header_tls("#define Z_FEATURE_LINK_TLS 0\n#define ZEXT_FEATURE_LINK_TLS 0\n"))
    expect("zenoh-pico's build with the tls/ link is refused without the prefix of an Mbed TLS 3",
           refused(lambda: mbedtls_prefix(None)) and refused(lambda: mbedtls_prefix(pathlib.Path("none"))))

    # A slot with no prerequisites: each script that owns one is asked for it, in the order the run
    # needs them, and what it provides is where the run then reads it.
    asked: list[tuple[str, dict[str, str]]] = []

    def provider(rc: int = 0, writes_pc: bool = False):
        def run(script: str, env: dict[str, str]) -> int:
            asked.append((script, env))
            if writes_pc and script == MBEDTLS_SCRIPT:
                pc = pathlib.Path(env["WZ_MBEDTLS_PREFIX"]) / "lib" / "pkgconfig" / "mbedtls.pc"
                pc.parent.mkdir(parents=True, exist_ok=True)
                pc.write_text("Version: 3.6.4\n", encoding="utf-8")
            return rc
        return run

    empty = Provisions(None, None, provider())
    empty.configuration()
    router = empty.router()
    expect("a slot with no prerequisites provides kconfiglib, then the router at its pin, where the run reads it",
           [script for script, _ in asked] == [KCONFIGLIB_SCRIPT, ZENOHD_SCRIPT] and router == artifact(ZENOHD_PRODUCT),
           (asked, router))
    asked.clear()
    expect("a router handed to the run is the one it uses, and none is built",
           Provisions(pathlib.Path("zenohd-given"), None, provider()).router() == pathlib.Path("zenohd-given")
           and asked == [], asked)
    with tempfile.TemporaryDirectory(prefix="pico-upstream-selftest-") as tmp:
        handed = pathlib.Path(tmp) / "mbedtls"
        asked.clear()
        prefix = Provisions(None, handed, provider(writes_pc=True)).tls()
        expect("the tls/ link's Mbed TLS is provided in the prefix handed, and read from there",
               prefix == handed and asked == [(MBEDTLS_SCRIPT, {"WZ_MBEDTLS_PREFIX": str(handed)})], (prefix, asked))
    asked.clear()
    expect("with no prefix handed, the Mbed TLS is provided under the artifact root; its failure refuses the run",
           refused(Provisions(None, None, provider(rc=1)).tls)
           and asked == [(MBEDTLS_SCRIPT, {"WZ_MBEDTLS_PREFIX": str(artifact(MBEDTLS_PRODUCT))})], asked)
    asked.clear()
    expect("a provisioning script that fails refuses the run, naming the script",
           refused(Provisions(None, None, provider(rc=2)).configuration) and asked == [(KCONFIGLIB_SCRIPT, {})], asked)
    try:
        provide(ZENOHD_SCRIPT, provider(rc=3))
        named = ""
    except Refusal as err:
        named = str(err)
    expect("the refusal names the script that failed", ZENOHD_SCRIPT in named, named)
    asked.clear()
    package = Provisions(None, None, None)
    package.configuration()
    expect("a package's run provides nothing: a router or an Mbed TLS it is not handed is refused",
           asked == [] and refused(package.router) and refused(package.tls), asked)
    expect("a host library's run needs no router handed; a package's does, and one library is named",
           not arguments_refused(argparse.Namespace(package=None, host_library="p", zenohd=None))
           and arguments_refused(argparse.Namespace(package="z", host_library=None, zenohd=None))
           and not arguments_refused(argparse.Namespace(package="z", host_library=None, zenohd="d"))
           and arguments_refused(argparse.Namespace(package="z", host_library="p", zenohd="d"))
           and arguments_refused(argparse.Namespace(package=None, host_library=None, zenohd="d")))

    took_runner = Runner(Linux(), Library(LIBRARY, "w", [], [], []), Library(REFERENCE, "p", [], [], []),
                         pathlib.Path("zenohd"), pathlib.Path("."), True)
    took_ids = ("c11/z_pub", "tests/z_api_bytes_test")

    def turn(sc: Scenario | ScriptCase, opened: list[Paired] | None = None) -> str | None:
        if sc.id == took_ids[0] and opened is not None:
            opened.append(Paired(sc, ""))
            return None
        return "PASS"

    took_runner.scenario = turn  # type: ignore[method-assign]
    took_runner.pairs = lambda paired, share: "PASS"  # type: ignore[method-assign]
    took_out = io.StringIO()
    with contextlib.redirect_stdout(took_out):
        took_tally = took_runner.tally([SCENARIO_BY_ID[i] for i in took_ids])
    took_lines = took_out.getvalue().splitlines()
    expect("each scenario's turn, and the further pairs of one judged on pairs, say the seconds they took on a line "
           "of their own that names no library, and the tally is the verdicts'",
           took_tally["PASS"] == 2
           and all(sum(1 for line in took_lines
                       if re.fullmatch(rf"pico-upstream on linux \S*: {re.escape(i)}: its turn took \d+\.\d s", line)) == 1
                   for i in took_ids)
           and sum(1 for line in took_lines if line.endswith(" s")
                   and f": {took_ids[0]}: its further pairs took " in line) == 1
           and not any(f": {took_ids[1]}: its further pairs" in line for line in took_lines), took_lines)

    pub_sc = SCENARIO_BY_ID["c11/z_pub"]
    pub_keys = builds_of([pub_sc])
    script_keys = builds_of([SCRIPT_CASES[0]])
    # Red when a tree built once holds no build of a peer against the library, which a play with it on both sides asks.
    expect("a build asks for a scenario's subject and its peer, and a script case's programs, each against both libraries",
           pub_sc.peer is not None and pub_sc.peer.program != pub_sc.subject.program
           and pub_keys == sorted((path, letter) for path in (pub_sc.subject.program, pub_sc.peer.program)
                                  for letter in (LIBRARY, REFERENCE))
           and script_keys == sorted({(p, letter) for p in SCRIPT_CASES[0].programs for letter in (LIBRARY, REFERENCE)}),
           (pub_keys, script_keys))
    class Meets(Linux):
        """Compiles nothing: a call ends once another is running beside it, and one no other joins says
        so; `broken` raises."""

        def __init__(self, broken: str = "") -> None:
            self.beside = threading.Barrier(2, timeout=HANGS)
            self.broken = broken

        def compile(self, program: Program, lib: Library, work: pathlib.Path) -> Compiled:
            if program.path == self.broken:
                raise Refusal(f"{program.path} is missing")
            try:
                self.beside.wait()
            except threading.BrokenBarrierError:
                return Compiled(None, "it was built alone")
            return Compiled(work / program.name)

        def imports(self, exe: pathlib.Path, work: pathlib.Path) -> set[str] | None:
            return {program.body for program in PROGRAMS.values() if program.body}

    def two_at_once(_items: int) -> concurrent.futures.ThreadPoolExecutor:
        return concurrent.futures.ThreadPoolExecutor(max_workers=2)

    both_libs = {letter: Library(letter, letter, [], [], [], True, crypto_missing="none") for letter in (LIBRARY, REFERENCE)}
    with tempfile.TemporaryDirectory(prefix="pico-upstream-selftest-") as tmp:
        meeting = Builder(Meets(), both_libs, pathlib.Path(tmp))
        meeting.build_all(pub_keys[:2], two_at_once)
        lost = refused(lambda: Builder(Meets(pub_keys[0][0]), both_libs, pathlib.Path(tmp)).build_all(
            pub_keys[:1], wz_jobs.SerialPool))
    expect("the programs of a tree built once are built side by side, every one of them, and one that cannot be "
           "asked of the compiler refuses the build",
           sorted(meeting.built) == pub_keys[:2] and all(b.exe is not None for b in meeting.built.values()) and lost,
           meeting.built)
    places = [(program.set, program.name) for program in PROGRAMS.values()]
    expect("no two programs are built in one directory", len(set(places)) == len(places),
           sorted({place for place in places if places.count(place) > 1}))
    with tempfile.TemporaryDirectory(prefix="pico-upstream-selftest-") as tmp:
        base = pathlib.Path(tmp)
        scratch = base / "scratch"
        for rel in ("include-W/zenoh-pico/config.h", "include-P/zenoh-pico/config.h", "lib-W/libwz.so",
                    "lib-P/libzenohpico.so", "build/W/tests/z_a/z_a", "build/P/tests/z_a/z_a", "build/P/c11/z_b/z_b"):
            (scratch / rel).parent.mkdir(parents=True, exist_ok=True)
            (scratch / rel).write_text(rel, encoding="utf-8")
        built_libs = {LIBRARY: Library(LIBRARY, "the library", [scratch / "include-W"], ["-lwz"], [], True,
                                       crypto_missing="no crypto", multi=False, on=frozenset({"Z_FEATURE_X"}),
                                       instrumentation=Instrumentation.under_sanitizer("address"),
                                       run_from=[scratch / "lib-W"]),
                      REFERENCE: Library(REFERENCE, "zenoh-pico (control)", [scratch / "include-P"], ["-lzenohpico"],
                                         [], False, multi=False, run_from=[scratch / "lib-P"])}
        built_table = {("tests/z_a.c", LIBRARY): Built(scratch / "build/W/tests/z_a/z_a"),
                       ("tests/z_a.c", REFERENCE): Built(scratch / "build/P/tests/z_a/z_a"),
                       ("c11/z_b.c", REFERENCE): Built(scratch / "build/P/c11/z_b/z_b"),
                       ("c11/z_b.c", LIBRARY): Built(None, "it did not compile", measured=True, said="tail")}
        inputs = {"host": "linux", "width": "w", "source": "s1", "profile": {"name": "p"},
                  "instrumentation": Instrumentation.under_sanitizer("address").record(),
                  "toolchain": {"cc": "cc 1\nmore", "rustc": "rustc 1"}}
        made = prebuilt_manifest(scratch, inputs, ["tests", "c11"], built_libs, built_table)
        first_top, moved_top = base / "first", base / "moved"
        first_top.mkdir()
        place_prebuilt(scratch, first_top, made, built_libs)
        shutil.rmtree(scratch)
        shutil.move(str(first_top), str(moved_top))
        asked: list[dict] = []

        def same(built: dict) -> dict:
            asked.append(built)
            return inputs

        manifest, read_libs, prebuilt = read_prebuilt(moved_top, same)
        w_lib, p_lib = read_libs[LIBRARY], read_libs[REFERENCE]
        expect("a tree built once and moved whole is read where it now lies: its libraries' headers and shared "
               "libraries, what their headers state, and each build, every path under the new place",
               asked == [inputs] and manifest["sets"] == ["tests", "c11"]
               and w_lib.includes == [moved_top / "include-W"] and w_lib.run_from == [moved_top / "lib-W"]
               and p_lib.run_from == [moved_top / "lib-P"] and w_lib.label == "the library" and p_lib.label == "zenoh-pico (control)"
               and w_lib.tls and not p_lib.tls and not w_lib.multi and w_lib.on == frozenset({"Z_FEATURE_X"})
               and w_lib.instrumentation == Instrumentation.under_sanitizer("address") and w_lib.crypto_missing == "no crypto"
               and prebuilt.top == moved_top
               and prebuilt.built[("tests/z_a.c", LIBRARY)].exe == moved_top / "build/W/tests/z_a/z_a"
               and all(b.exe is None or b.exe.is_file() for b in prebuilt.built.values())
               and prebuilt.built[("c11/z_b.c", LIBRARY)] == Built(None, "it did not compile", True, "tail")
               and all(not str(v).startswith(str(base)) for doc in made["built"] for v in doc.values()),
               (manifest, read_libs, prebuilt))
        replayer = Runner(Linux(), w_lib, p_lib, pathlib.Path("zenohd"), base / "runs", True, prebuilt=prebuilt)
        expect("a run of a tree built once reads each build from it and refuses one it does not hold, compiling "
               "nothing",
               replayer.build("tests/z_a.c", REFERENCE).exe == moved_top / "build/P/tests/z_a/z_a"
               and refused(lambda: replayer.build("c11/z_pub.c", LIBRARY)) and not (base / "runs").exists())
        expect("a tree is not read where it no longer is",
               refused(lambda: read_prebuilt(first_top, same)))
        stale_reasons = []
        for changed in ({**inputs, "toolchain": {**inputs["toolchain"], "cc": "cc 2"}}, {**inputs, "source": "s2"},
                        {**inputs, "toolchain": {"rustc": "rustc 1"}}, {**inputs, "width": "x"}):
            try:
                read_prebuilt(moved_top, lambda profile, changed=changed: changed)
                stale_reasons.append("")
            except Refusal as err:
                stale_reasons.append(str(err))
        expect("a tree built from other inputs than this checkout's and this host's is refused, each part that "
               "differs named with both",
               "cc (built with 'cc 1', this host has 'cc 2')" in stale_reasons[0]
               and "the source tree (built from s1, this checkout is s2)" in stale_reasons[1]
               and "cc (built with 'cc 1', this host has 'absent')" in stale_reasons[2]
               and "the width (built for w, asked for x)" in stale_reasons[3]
               and all("--build-into" in why for why in stale_reasons), stale_reasons)
        manifest_path = moved_top / PREBUILT_MANIFEST
        kept = manifest_path.read_text(encoding="utf-8")
        manifest_path.write_text(kept.replace('"source": "s1"', '"source": "s3"'), encoding="utf-8")
        expect("a manifest whose digest is not that of the inputs it records is refused",
               refused(lambda: read_prebuilt(moved_top, lambda profile: {**inputs, "source": "s3"})))
        manifest_path.write_text(kept, encoding="utf-8")
        # Red when a run judges with a program or a library that is not the one the tree was built with.
        lib_w = moved_top / "lib-W" / "libwz.so"
        strange = moved_top / "build/P/tests/z_a/other.dll"
        unlike = []
        for spoil, mend in ((lambda: lib_w.write_text("another", encoding="utf-8"),
                             lambda: lib_w.write_text("lib-W/libwz.so", encoding="utf-8")),
                            (lambda: strange.write_text("x", encoding="utf-8"), strange.unlink),
                            ((moved_top / "build/P/c11/z_b/z_b").unlink, lambda: None)):
            spoil()
            try:
                read_prebuilt(moved_top, same)
                unlike.append("")
            except Refusal as err:
                unlike.append(str(err))
            mend()
        expect("a tree with a file changed, one that is not its own, or one lost is refused, each named",
               "lib-W/libwz.so is another file" in unlike[0] and "build/P/tests/z_a/other.dll is not its own" in unlike[1]
               and "build/P/c11/z_b/z_b is missing" in unlike[2], unlike)
        full = base / "full"
        (full / "x").mkdir(parents=True)
        inside = base / "checkout" / "products"
        expect("a tree is built into an empty directory, inside a checkout only where git ignores it",
               build_dir_refusal(full, base / "checkout", lambda path: True) is not None
               and build_dir_refusal(base / "none", base / "checkout", lambda path: False) is None
               and build_dir_refusal(inside, base / "checkout", lambda path: False) is not None
               and build_dir_refusal(inside, base / "checkout", lambda path: True) is None)
    with tempfile.TemporaryDirectory() as tmp:
        sent = pathlib.Path(tmp) / "zenoh-pico"
        (sent / "src").mkdir(parents=True)
        expect("an empty zenoh-pico with no git is refused", refused(lambda: export_pico(sent.parent / "none", sent)))
        (sent / "CMakeLists.txt").write_text("project(zenohpico)\n", encoding="utf-8")
        (sent / "src" / "a.c").write_text("int a;\n", encoding="utf-8")
        copied = export_pico(sent.parent / "copy", sent)
        expect("a zenoh-pico sent with no git is exported by its files",
               sorted(p.relative_to(copied).as_posix() for p in copied.rglob("*") if p.is_file())
               == ["CMakeLists.txt", "src/a.c"])
    if sys.platform.startswith("linux"):
        registered_one = pwp.RELEASE_PROFILES[0]
        read_twice = [build_inputs(profile_inputs(registered_one), NONE) for _ in range(2)]
        expect("this checkout's inputs are read alike twice: its tree by its identity, the profile, and each tool",
               read_twice[0] == read_twice[1] and re.fullmatch(r"[0-9a-f]{64}", read_twice[0]["source"]) is not None
               and read_twice[0]["profile"] == {"name": registered_one}
               and read_twice[0]["instrumentation"] == {"word": "", "flags": []}
               and sorted(read_twice[0]["toolchain"]) == sorted(name for name, _ in TOOLCHAIN_COMMANDS), read_twice)
        # Red if a warning a tool writes beside its words, which a variable of the caller's environment
        # brings, makes one tool two.
        says = [toolchain_of(NONE, (("tool", ("sh", "-c", f"{said}echo tool 1.2; exit {status}")),))["tool"]
                for said, status in (("", 0), ("echo 'warning: no jobserver' >&2; ", 0), ("echo 'no such channel' >&2; ", 3))]
        expect("a tool is what it says on its standard output, whatever it warns of on its standard error, which is "
               "said too of one that fails", says == ["tool 1.2", "tool 1.2", "exit 3: tool 1.2\nno such channel"], says)
    with tempfile.TemporaryDirectory(prefix="pico-upstream-selftest-") as tmp:
        kept = pathlib.Path(tmp) / "pkg-release.conf"
        kept.write_bytes((wz_config.PROFILES / f"{pwp.RELEASE_PROFILES[0]}.conf").read_bytes())
        first = profile_inputs(str(kept))
        kept.write_bytes(kept.read_bytes() + b"# changed\n")
        then = profile_inputs(str(kept))
        expect("a tree built once from a profile file is told from another's by the digest of the file's bytes, which no "
               "checkout holds, and one of a registered profile by its name alone",
               first == {"name": kept.stem, "sha256": hashlib.sha256(kept.read_bytes()[:-len(b"# changed\n")]).hexdigest()}
               and then["sha256"] == file_digest(kept) != first["sha256"]
               and profile_inputs(pwp.RELEASE_PROFILES[0]) == {"name": pwp.RELEASE_PROFILES[0]}
               and any("the profile" in f for f in inputs_differ({**inputs, "profile": first}, {**inputs, "profile": then})),
               (first, then))
        for path in (pathlib.Path(tmp) / "absent.conf", wz_config.PROFILES / f"{pwp.RELEASE_PROFILES[0]}.conf"):
            try:
                resolved_library(wz_config.load_decl(), str(path))
                expect(f"--host-library refuses {path.name} as a build from a profile file refuses it", False)
            except pwp.Refusal as err:
                expect(f"the refusal of {path.name} names it", path.stem in str(err), err)
    expect("a build into a directory is of one library and plays nothing; a replay names no other library, "
           "sanitizer or Mbed TLS",
           not arguments_refused(argparse.Namespace(package=None, host_library="p", zenohd=None, build_into="d"))
           and arguments_refused(argparse.Namespace(package=None, host_library=None, zenohd=None, build_into="d"))
           and arguments_refused(argparse.Namespace(package=None, host_library="p", zenohd="z", build_into="d"))
           and arguments_refused(argparse.Namespace(package=None, host_library="p", zenohd=None, build_into="d",
                                                    keep_output="k"))
           and arguments_refused(argparse.Namespace(package=None, host_library="p", zenohd=None, build_into="d",
                                                    only="c11/z_pub"))
           and not arguments_refused(argparse.Namespace(package=None, host_library=None, zenohd="z", prebuilt="d"))
           and not arguments_refused(argparse.Namespace(package=None, host_library=None, zenohd=None, prebuilt="d"))
           and arguments_refused(argparse.Namespace(package=None, host_library="p", zenohd=None, prebuilt="d"))
           and arguments_refused(argparse.Namespace(package=None, host_library=None, zenohd=None, prebuilt="d",
                                                    sanitizer="address")))

    peer_ids = {"tests/z_test_peer_unicast", "tests/z_test_peer_multicast"}
    plain_ids = played_ids("linux", None, None, True, frozenset())
    gated_ids = played_ids("linux", None, None, True, frozenset(LOCAL_DELIVERY))
    local_ids = {f"tests/{name}" for name in LOCAL_TESTS}
    c11_ids = played_ids("linux", ["c11"], None, True, frozenset())
    expect("a list narrowed to a library names the ids a run on it plays: not one whose gate its header leaves to a "
           "stub, and only those of the sets and ids asked",
           peer_ids <= set(plain_ids) and peer_ids <= set(gated_ids) and local_ids
           and set(gated_ids) - set(plain_ids) == local_ids and set(plain_ids) <= set(gated_ids)
           and c11_ids and all(i.startswith("c11/") for i in c11_ids)
           and played_ids("linux", ["c11"], ["c11/z_pub"], True, frozenset()) == ["c11/z_pub"]
           and set(played_ids("linux", ["tests"], None, False, frozenset())) < set(played_ids("linux", ["tests"], None,
                                                                                               True, frozenset())),
           (plain_ids, gated_ids))
    if sys.platform.startswith("linux"):
        # The whole door as a caller runs it, through the real header of a host profile: the
        # provisioning script and the command traces print, and none of it may reach the ids.
        listed_profile = pwp.RELEASE_PROFILES[0]
        listed = subprocess.run([sys.executable, str(pathlib.Path(__file__).resolve()), "--list", "--host-library",
                                 listed_profile, "--sets", "tests"], cwd=ROOT, stdout=subprocess.PIPE,
                                stderr=subprocess.PIPE, encoding="utf-8", errors="replace")
        header = host_header(listed_profile, host_triple())[2]
        want_ids = played_ids("linux", ["tests"], None, header_multi_thread(header, listed_profile),
                              frozenset(wz_config.pico_flag_states(header)[0]))
        if shutil.which("cc") is not None and shutil.which("c++") is not None:
            with tempfile.TemporaryDirectory(prefix="pico-upstream-selftest-") as tmp:
                real = pathlib.Path(tmp) / "include"
                pwp.stage_pico_headers(pwp.PICO_TREE, real, header_multi_thread(header, listed_profile))
                (real / "zenoh-pico" / "config.h").write_text(header, encoding="utf-8")
                unread = []
                for path in ("tests/z_api_advanced_pubsub_test.c", "tests/z_perf_rx.c", "tests/cpp/z_cpp_clone_test.cpp",
                             "examples/unix/c11/z_pub.c"):
                    program = PROGRAMS[path]
                    compiler, flags, lang, sources, _ = cc_words(program, Library(REFERENCE, "p", [real], [], []),
                                                                 Crypto([], []), PICO / path)
                    done = subprocess.run([compiler, *flags, "-Werror=implicit-function-declaration", "-fsyntax-only",
                                           *lang, *sources], stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                                          encoding="utf-8", errors="replace")
                    if done.returncode != 0:
                        unread.append(f"{path}: {done.stdout[:1500]}")
                macros = pwp.PICO_TREE / "include" / pwp.GENERIC_MACROS_HEADER
                uses = pathlib.Path(tmp) / "uses.c"
                uses.write_text(pwp.generic_uses_program(macros.read_text(encoding="utf-8")), encoding="utf-8")
                as_they_are = pathlib.Path(tmp) / "unchanged"
                shutil.copytree(real, as_they_are)
                shutil.copyfile(macros, as_they_are / pwp.GENERIC_MACROS_HEADER)

                def refuses(compiler: list[str], include: pathlib.Path) -> str:
                    done = subprocess.run([*compiler, "-D_GNU_SOURCE", "-DZENOH_LINUX", "-Wall", "-Werror", "-fsyntax-only",
                                           "-I", str(include), str(uses)], stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                                          encoding="utf-8", errors="replace")
                    return done.stdout[:1500] if done.returncode != 0 else ""

                in_c, in_cpp = ["cc", "-std=c11"], ["c++", "-std=c++17", "-x", "c++"]
                # Red when the headers are staged without the arms zenoh-pico's C macros lack.
                expect("a program of the staged headers hands every generic macro in C each type it takes in C++",
                       refuses(in_c, real) == "" and refuses(in_cpp, real) == "", refuses(in_c, real))
                expect("CONTROL: zenoh-pico's own header refuses that program in C", refuses(in_c, as_they_are) != "")
                # A program of the headers as a package of each threading arm holds them, in ISO C with no
                # extension on: its clock has a size. Red where the staged Unix header is zenoh-pico's own.
                clock = pathlib.Path(tmp) / "clock.c"
                clock.write_text("#include <zenoh-pico.h>\n#include <zext.h>\nz_clock_t at;\n", encoding="utf-8")

                def in_iso_c(include: pathlib.Path) -> str:
                    done = subprocess.run([*in_c, "-DZENOH_LINUX", "-Wall", "-Werror", "-fsyntax-only", "-I", str(include),
                                           str(clock)], stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                                          encoding="utf-8", errors="replace")
                    return done.stdout[:1500] if done.returncode != 0 else ""

                for profile in pwp.RELEASE_PROFILES:
                    armed = pathlib.Path(tmp) / profile
                    capi_library_build.stage_headers(armed, host_header(profile, host_triple())[2])
                    unbuilt = in_iso_c(armed)
                    expect(f"a program compiles in ISO C against the headers of {profile}", unbuilt == "", unbuilt)
                shutil.copyfile(pwp.PICO_TREE / "include" / pwp.UNIX_TYPES_HEADER, armed / pwp.UNIX_TYPES_HEADER)
                expect("CONTROL: with zenoh-pico's own Unix header the single-threaded arm's clock has no type",
                       "z_clock_t" in in_iso_c(armed), in_iso_c(armed))
                # Red when a pin's header declares the two calls otherwise than the unit that stands at them.
                expect("zenoh-pico's own headers declare the calls the units stand at as the units do, in C and C++",
                       not unread, unread)
        with_seconds = io.StringIO()
        with contextlib.redirect_stdout(with_seconds):
            cmd_list(argparse.Namespace(host_library=listed_profile, prebuilt=None, sets="tests", only=None,
                                        no_control=True, seconds=True))
        rows = [line.split("\t") for line in with_seconds.getvalue().splitlines()]
        halves = []
        for part in ("1/2", "2/2"):
            half = io.StringIO()
            with contextlib.redirect_stdout(half):
                cmd_list(argparse.Namespace(host_library=listed_profile, prebuilt=None, sets="tests", only=None,
                                            part=part))
            halves.append(half.getvalue().splitlines())
        expect("a narrowed list asked for each part gives every id of the whole once between them",
               all(halves) and sorted(halves[0] + halves[1]) == sorted(want_ids), halves)
        expect("a list narrowed to a host library, asked for seconds, gives each id, the most its turn can take, "
               "what it took in the run the record holds, its worst and the limits of that",
               [row[0] for row in rows] == want_ids
               and all(len(row) == 5 and int(row[3]) >= int(row[1]) and (" of " in row[4]) == (int(row[3]) > 0) and (int(row[1]) > 0) == (("linux", row[0]) not in HOST_CANNOT_CARRY)
                       and row[2] == str(measured_seconds(seconds_record(), "linux", True, row[0]).get(Linux.width, ""))
                       for row in rows) and any(row[2] for row in rows), rows)
        # The same door given the profile by a file kept outside this tree.
        with tempfile.TemporaryDirectory(prefix="pico-upstream-selftest-") as tmp:
            kept = pathlib.Path(tmp) / "pkg-release.conf"
            kept.write_bytes((wz_config.PROFILES / f"{listed_profile}.conf").read_bytes())
            plans = [resolved_library(wz_config.load_decl(), given) for given in (listed_profile, str(kept))]
            from_file = io.StringIO()
            with contextlib.redirect_stdout(from_file):
                cmd_list(argparse.Namespace(host_library=str(kept), prebuilt=None, sets="tests", only=None))
            said_file = io.StringIO()
            with contextlib.redirect_stdout(said_file):
                for plan in plans:
                    say_profile_file(plan)
            expect("a host library of a profile file is the one the same lines registered build, plays what that one "
                   "plays, and is the one whose file the run says, by its digest",
                   plans[0]["features"] == plans[1]["features"] and plans[0]["env"] == plans[1]["env"]
                   and plans[1]["profile"] == kept.stem and from_file.getvalue().splitlines() == want_ids
                   and said_file.getvalue().count("\n") == 1 and file_digest(kept) in said_file.getvalue(),
                   (from_file.getvalue(), said_file.getvalue()))
            # Red when a host's build leaves the patches off: the tree's empty slot is linked then.
            slotted = pathlib.Path(tmp) / "pkg-slotted.conf"
            slot = wz_config.ROOT / "crates" / wz_config.PACKAGE_SLOT_CRATE
            slotted.write_text(kept.read_text(encoding="utf-8")
                               + f'CONFIG_{wz_config.PACKAGE_SLOT_SYMBOL}="{slot.as_posix()}"\n', encoding="utf-8")
            filled = resolved_library(wz_config.load_decl(), str(slotted))
            named = pwp.library_args(["z"], patches=filled["patches"])
            built = {"linux": host_build_command(["z"], filled["patches"], "x86_64-unknown-linux-gnu"),
                     **{f"windows {where}": cmd for where, cmd, _ in pwp.release_link_commands(
                         ["z"], {}, "x86_64-pc-windows-msvc", pathlib.Path(tmp), patches=filled["patches"])}}
            expect("a host library of a profile that fills the package's slot is built with the slot's patch, on "
                   "Linux and on Windows",
                   filled["patches"] != [] and plans[1]["patches"] == []
                   and all(any(cmd[at:at + len(named)] == named for at in range(len(cmd))) for cmd in built.values()),
                   built)
        expect("a list narrowed to a host library prints its ids alone on standard output, one a line, as its "
               "rendered header plays them, and every diagnostic of rendering it on standard error",
               listed.returncode == 0 and want_ids and listed.stdout.splitlines() == want_ids
               and "+ rustc -vV" in listed.stderr, (listed.returncode, listed.stdout, listed.stderr[-2000:]))
    expect("a list narrowed to both a host library and a tree built once is refused",
           refused(lambda: cmd_list(argparse.Namespace(host_library="p", prebuilt="d", sets=None, only=None))))

    def runner_of(reference_tls: bool) -> Runner:
        return Runner(Linux(), Library(LIBRARY, "w", [], [], [], True), Library(REFERENCE, "p", [], [], [],
                                                                                 reference_tls),
                      pathlib.Path("zenohd"), pathlib.Path("."), True)

    tls_config = SCENARIO_BY_ID["tests/z_tls_config_test"]
    tv_cases = [case for case in SCRIPT_CASES if case.script == TLS_VERIFY]
    expect("a scenario of the tls/ link plays without a control where zenoh-pico has no tls/ link, with one where "
           "it has, and a scenario of no tls/ link always with one",
           needs_tls(tls_config) and needs_tls(pub_tls) and needs_tls(tv_cases[0])
           and not needs_tls(SCENARIO_BY_ID["c11/z_pub"])
           and runner_of(False).uncontrolled(tls_config) != "" and runner_of(True).uncontrolled(tls_config) == ""
           and runner_of(False).uncontrolled(SCENARIO_BY_ID["c11/z_pub"]) == "")
    expect("the TLS configuration test plays alone on the port it fixes",
           not tls_config.router and tls_config.peer is None and tls_config.listens == (FIXED_ROUTER_PORT,))
    lo_programs = {p.name for p in PROGRAM_LIST if p.iface_lo}
    expect("the programs that name the interface lo are the multicast peer test and the fragment and perf pairs, "
           "each as many times as the table says",
           lo_programs == {"z_test_peer_multicast", "z_test_fragment_tx", "z_test_fragment_rx", "z_perf_tx",
                           "z_perf_rx"}
           and all((PICO / p.path).read_text(encoding="utf-8").count(IFACE_LO) == p.iface_lo
                   for p in PROGRAM_LIST if p.iface_lo))
    expect("the multicast peer test plays on both hosts",
           SCENARIO_BY_ID["tests/z_test_peer_multicast"].hosts == HOSTS)
    adapters = "{A}|Up|127.0.0.1\n{B}|Down|192.0.2.7\n{C}|Up|\n{D}|Up|198.51.100.1,192.0.2.7\n"
    expect("the group's adapter is the one that is up and holds the address the host sends the group from",
           windows_adapter_of(adapters, "192.0.2.7") == "{D}" and windows_adapter_of(adapters, "127.0.0.1") == "{A}"
           and windows_adapter_of(adapters, "192.0.2") is None and windows_adapter_of("", "192.0.2.7") is None)
    expect("the group the programs that name lo join is the one the host is asked its route to",
           all(f'udp/{PICO_GROUP[0]}:{PICO_GROUP[1]}{IFACE_LO}"' in (PICO / p.path).read_text(encoding="utf-8")
               for p in PROGRAM_LIST if p.iface_lo))
    expect("a host is asked the address it sends a destination from with nothing sent, and one it has no route "
           "to has none", group_source(("127.0.0.1", 9)) == "127.0.0.1"
           and group_source(("255.255.255.255", 9)) is None)
    verify_steps = script_tls_steps((PICO / TLS_VERIFY).read_text(encoding="utf-8"))
    routed_steps = script_tls_steps((PICO / ROUTED).read_text(encoding="utf-8"))
    expect("tls_verify.sh writes four files and runs openssl five times, each file before the command that reads it",
           [s[1] for s in verify_steps if s[0] == "write"]
           == ["server.cnf", "client.cnf", "zenohd_tls.json", "zenohd_tls_mtls.json"]
           and [s[1][0] for s in verify_steps if s[0] == "run"] == ["openssl"] * 5
           and verify_steps[0][:2] == ("write", "server.cnf"), verify_steps)
    expect("an openssl command continued on the next line is read whole, its quoted word one word",
           any(s[0] == "run" and s[1][-2:] == ("-extensions", "san") for s in verify_steps)
           and any(s[0] == "run" and "/CN=Test CA" in s[1] for s in verify_steps))
    expect("routed.sh's TLS arm writes its two files and runs openssl three times",
           [s[1] for s in routed_steps if s[0] == "write"] == ["server.cnf", "zenohd_tls.json"]
           and sum(1 for s in routed_steps if s[0] == "run") == 3, routed_steps)
    expect("tls_verify.sh's run_test calls are read as the case table writes them",
           tls_verify_calls((PICO / TLS_VERIFY).read_text(encoding="utf-8"))
           == tuple(call[1:] for call in TLS_VERIFY_CALLS))
    expect("a refused handshake is held to fail and an accepted one to 0, beside a router of the configuration "
           "its call names",
           [(case.procs[0].fails, case.procs[0].status) for case in tv_cases]
           == [(True, None), (False, 0), (True, None), (False, 0)]
           and [case.router.config for case in tv_cases] == [call[3] for call in TLS_VERIFY_CALLS]
           and all(case.certificates and TESTDIR in case.procs[0].args[0] for case in tv_cases))
    expect("routed.sh's TLS arm is a case per locator, with its certificates",
           [case.id for case in SCRIPT_CASES if case.script == ROUTED and case.certificates]
           == [f"{SCRIPTS}/routed/{name}" for name, _ in ROUTED_TLS_LOCATORS])
    want_fail = {"c": Want(None, (), (), (), False, False, True)}
    fail_case = ScriptCase("tests/s.py", "y", "alone", (ScriptProc("c", ex("z_sub"), fails=True),))
    expect("a process the script holds to fail is red when it exits 0, and holds with any other status",
           any("expects it to fail" in f
               for f in script_findings_of(fail_case, [Record("c", Proc(ex("z_sub")), 0, "")], want_fail))
           and script_findings_of(fail_case, [Record("c", Proc(ex("z_sub")), 1, "")], want_fail) == [])
    print(f"  pico-upstream selftest: {ok}/{ok + bad} arm(s) pass")
    return 1 if bad else 0


def kept_tree_selftest(expect, refused) -> None:
    """A tree of one package laid in for another (`--from`): what the two must have in common, and what the new
    tree says of itself."""
    def why(call) -> str:
        try:
            call()
        except Refusal as err:
            return str(err)
        return ""

    program = "tests/z_test_fragment_tx.c"
    builds = [(program, LIBRARY), (program, REFERENCE)]
    tools = {"MSVC toolset": pwp.MSVC_TOOLSET, "cmake": pwp.CMAKE_VERSION, "Windows SDK": "10.0.1.0"}
    source = pwp.Source("a" * 40, True, 1, "b" * 40, "c" * 40, "d" * 40)
    host = Windows.__new__(Windows)
    host.vs, host.vcvars, host.width = pathlib.Path("C:/VS"), "x64", "x64"
    variables = {"INCLUDE": "C:/VS/include", "LIB": "C:/VS/lib"}
    with tempfile.TemporaryDirectory(prefix="pico-upstream-selftest-") as tmp:
        base, turns = pathlib.Path(tmp), itertools.count()

        def package(name: str, dll: str = "wz.dll", header: str = "h", lib: str = "l") -> Library:
            top = base / "packages" / name
            for rel, text in (("include/zenoh-pico/config.h", header), ("release/lib/wz.lib", lib),
                              (f"release/bin/{dll}", f"the DLL of {name}")):
                (top / rel).parent.mkdir(parents=True, exist_ok=True)
                (top / rel).write_text(text, encoding="utf-8")
            return Library(LIBRARY, f"{name} (release)", [top / "include"], [str(top / "release/lib/wz.lib")],
                           [top / "release/bin" / dll])

        def materials(of: Library, harness: pathlib.Path = HARNESS, **changed) -> dict:
            asked = {"features": ["f", "e"], "width": "x64", "source": source, "switches": {"Z_A": 1}, "values": {},
                     "builds": builds, "tools": tools, "variables": variables} | changed
            # Each in a temporary directory of its own, as every build and every question is.
            at = base / f"tmp-{next(turns)}"
            commands = package_commands(host, of, asked["switches"], asked.pop("values"), asked["builds"], at)
            return package_materials(of, commands=commands, scratch=at, harness=harness, **asked)

        def inputs_of(name: str, commit: str) -> dict:
            return {"host": "windows", "width": "x64", "source": commit * 40,
                    "package": {"name": name, "commit": commit * 40, "sha256": commit * 64},
                    "toolchain": {"MSVC toolset": pwp.MSVC_TOOLSET, "cmake": pwp.CMAKE_VERSION}}

        def whole(of: Library, name: str, commit: str) -> tuple[pathlib.Path, dict]:
            scratch, tree = base / f"scratch-{name}", base / f"whole-{name}"
            control = Library(REFERENCE, "zenoh-pico (control)", [scratch / "include-P"], [], [scratch / "zenohpico.dll"])
            (scratch / "include-P").mkdir(parents=True)
            (scratch / "include-P" / "zenoh-pico.h").write_text("p", encoding="utf-8")
            (scratch / "include-P" / "zenoh-pico").mkdir()
            (scratch / "include-P" / "zenoh-pico" / "config.h").write_text("p", encoding="utf-8")
            (scratch / "zenohpico.dll").write_text("p", encoding="utf-8")
            libs, built = {LIBRARY: of, REFERENCE: control}, {}
            for path, letter in builds:
                work = scratch / "build" / letter / "tests" / "z_test_fragment_tx"
                work.mkdir(parents=True)
                (work / "z_test_fragment_tx.exe").write_text(f"a program against {letter}", encoding="utf-8")
                for dll in libs[letter].runtime:
                    shutil.copy2(dll, work / dll.name)
                built[(path, letter)] = Built(work / "z_test_fragment_tx.exe")
            tree.mkdir()
            place_prebuilt(scratch, tree, prebuilt_manifest(scratch, inputs_of(name, commit), ["tests"], libs, built,
                                                            materials(of)), libs)
            return tree, json.loads((tree / PREBUILT_MANIFEST).read_text(encoding="utf-8"))

        first, second, third = package("one"), package("two"), package("three")
        tree, one = whole(first, "one", "1")
        two = whole(second, "two", "2")[1]
        laid_top = base / "laid"
        lay_in(tree, laid_top, read_kept(tree), second, inputs_of("two", "2"), materials(second))
        laid = read_prebuilt(laid_top, lambda built: inputs_of("two", "2"))[0]
        apart = {name for name in set(laid) | set(two) if laid.get(name) != two.get(name)}
        expect("a tree laid in for a package is the tree built whole of it, its files, libraries and inputs, but for the "
               "build it names, and the digest that covers it",
               apart == {"built_at", "digest"} and laid["built_at"] == one["built_at"] == built_at(inputs_of("one", "1"))
               and laid["libraries"][LIBRARY]["label"] == "two (release)", apart)
        dll = laid_top / "build/W/tests/z_test_fragment_tx/wz.dll"
        expect("beside its programs stands the package's DLL, and zenoh-pico's is the tree's",
               dll.read_text(encoding="utf-8") == "the DLL of two"
               and (laid_top / "build/P/tests/z_test_fragment_tx/zenohpico.dll").read_text(encoding="utf-8") == "p")
        expect("a run of it names where its programs were built and what it plays, and one of a tree built whole does not",
               played_for(laid) == f"programs built at {'1' * 40} of the package one (sha256 {'1' * 64}), played for "
                                   f"{'2' * 40} of the package two (sha256 {'2' * 64})"
               and played_for(one) == "", played_for(laid))
        expect("a tree laid in for a package is refused to a run of the one its programs were built for",
               "the package's name" in why(lambda: read_prebuilt(laid_top, lambda built: inputs_of("one", "1"))))
        again = lay_in(laid_top, base / "again", read_kept(laid_top), third, inputs_of("three", "3"), materials(third))
        expect("a tree laid in from one laid in names the build that compiled its programs",
               again["built_at"] == one["built_at"] and again["inputs"] == inputs_of("three", "3"), again["built_at"])

        # Red when two builds of equal materials that made another header are taken for one.
        def made(**changed) -> dict:
            return {**one, "generated": {"zenoh-pico": {"zenoh-pico/config.h": "1" * 64}, **changed}}

        other = made(**{"zenoh-pico": {"zenoh-pico/config.h": "2" * 64}})
        silent = {name: value for name, value in one.items() if name != "generated"}
        expect("two trees of equal materials whose builds made another header are told apart by its name and both "
               "digests, one that states none is named, and nothing is said of the same or of other materials",
               generated_apart(made(), made()) == [] == generated_apart(laid, one)
               and generated_apart(made(), other)
               == [f"zenoh-pico zenoh-pico/config.h (built with {'1' * 64}, now {'2' * 64})"]
               and len(generated_apart(made(), made(mbedtls={"mbedtls/x.h": "3"}))) == 1
               and len(generated_apart(made(), silent)) == len(generated_apart(silent, made())) == 1
               and generated_apart(made(), {**other, "materials": {**one["materials"], "pico": "e"}}) == [],
               generated_apart(made(), other))

        # Red when a program compiled of anything else is taken for the package's.
        harness = base / "harness"
        shutil.copytree(HARNESS, harness)
        same = materials(second, harness)
        with open(harness / PLAY_ADDRESSES.name, "r+b") as unit:
            byte = unit.read(1)
            unit.seek(0)
            unit.write(bytes([byte[0] ^ 1]))
        kept = read_kept(tree)
        changed = {"headers": materials(package("header", header="i")),
                   "import_libraries wz.lib": materials(package("import", lib="m")),
                   "programs": materials(second, harness),
                   "dll": materials(package("dll", dll="wz-2.dll")),
                   "multi": materials(replace(second, multi=not second.multi)),
                   "features": materials(second, features=["f"]), "width": materials(second, width="x86"),
                   "commands pico-build": materials(second, switches={"Z_A": 0}),
                   "environment CL": materials(second, variables={**variables, "CL": "/O1"}),
                   "environment INCLUDE": materials(second, variables={**variables, "INCLUDE": "C:/other"}),
                   "schema name": {**same, "schema": {**same["schema"], "name": "another"}},
                   "pico": materials(second, source=replace(source, pico="e" * 40)),
                   "mbedtls": materials(second, source=replace(source, mbedtls="e" * 40)),
                   "tf_psa_crypto": materials(second, source=replace(source, tf_psa_crypto="e" * 40)),
                   "toolchain MSVC toolset": materials(second, tools={**tools, "MSVC toolset": "14.0"}),
                   "toolchain cmake": materials(second, tools={**tools, "cmake": "4.0"}),
                   "toolchain Windows SDK": materials(second, tools={**tools, "Windows SDK": "10.0.2.0"})}
        untold = []
        for name, now in changed.items():
            said = why(lambda now=now: lay_in(tree, base / "refused", kept, second, inputs_of("two", "2"), now))
            if len(materials_differ(kept["materials"], now)) != 1 or f": {name} (built with " not in said:
                untold.append((name, said))
        expect("one changed byte of a header, of an import library or of a harness unit, and any other change of the "
               "materials, refuses the tree, the field named with both values, and nothing is copied",
               same == kept["materials"] and untold == [] and not (base / "refused").exists()
               and {name.split(" ")[0] for name in changed} == set(kept["materials"]), untold)
        runtime = MSVC_RUNTIME
        try:
            globals()["MSVC_RUNTIME"] = f"{runtime} /O2"
            fast = materials(second)
            globals()["MSVC_RUNTIME"] = f"{runtime} /O1"
            small = materials(second)
        finally:
            globals()["MSVC_RUNTIME"] = runtime
        said = why(lambda: lay_in(tree, base / "refused", {**kept, "materials": fast}, second, inputs_of("two", "2"), small))
        expect("a checkout that compiles the programs /O1 and is alike in all else refuses a tree of /O2, the two "
               "commands named, and nothing is copied",
               [name for name in fast if fast[name] != small[name]] == ["commands"] and " /O2 " in said and " /O1 " in said
               and not (base / "refused").exists(), said)
        texts = [text for scripts in same["commands"].values() for text in scripts] + list(same["environment"].values())
        expect("no command names the directory of one build, of the package or of the checkout, each under its name",
               not any(str(at) in text for at in (base, ROOT) for text in texts)
               and all(any(name in text for text in texts) for name in COMMAND_PATHS), texts)
        roots = {"{package}": base / "t" / "p", "{scratch}": base / "t-1", "{checkout}": base / "t"}
        expect("a directory is named only where a path ends there or goes on below it, the longest first",
               paths_named(f'"{base / "t"}" {base / "t" / "p"}/a {base / "t-10"};{base / "t"}', {**roots, "{scratch}": base / "elsewhere"})
               == f'"{{checkout}}" {{package}}/a {base / "t-10"};{{checkout}}'
               and refused(lambda: paths_named("cd T-1/x t-1", roots)))
        many = materials_differ({"commands": {str(at): [f"{at}"] for at in range(9)}, "dll": ["a"]},
                                {"commands": {str(at): ["x"] for at in range(9)}, "dll": ["b"]})
        expect("a field of many parts names the first and counts the rest, so no other field is lost behind it",
               len(many) == PARTS_NAMED + 2 and "6 more of commands" in many and many[-1] == "dll (built with a, now b)", many)
        expect("a program built against the two libraries is not one built against one",
               materials_differ(same, materials(second, builds=builds[:1])) != [])
        expect("zenoh-pico over a host's own Mbed TLS has no materials",
               refused(lambda: materials(second, switches={"Z_FEATURE_LINK_TLS": 1})))

        # Red when a run judges the library of another package than the tree names.
        fresh = dll.read_bytes()
        shutil.copy2(first.runtime[0], dll)
        expect("the DLL of the tree a tree was laid in from, put back beside a program, refuses a run of it",
               "wz.dll is another file" in why(lambda: read_prebuilt(laid_top, lambda built: built))
               and "wz.dll is another file" in why(lambda: read_kept(laid_top)))
        dll.write_bytes(fresh)

        def stated(name: str, edit: Callable[[dict, pathlib.Path], None]) -> pathlib.Path:
            """`tree` again, its files and manifest as `edit` leaves them, the manifest true of the files."""
            top = base / name
            shutil.copytree(tree, top)
            doc = json.loads((top / PREBUILT_MANIFEST).read_text(encoding="utf-8"))
            edit(doc, top)
            write_manifest(top, doc, tree_files(top))
            return top

        beside = "build/W/tests/z_test_fragment_tx"
        for name, edit, words in (("bare", lambda doc, top: (top / beside / "wz.dll").unlink(), "holds no DLL beside"),
                                  ("other", lambda doc, top: (top / beside / "wz.dll").rename(top / beside / "old.DLL"),
                                   "holds old.DLL beside"),
                                  ("two-of-them", lambda doc, top: shutil.copy2(top / beside / "wz.dll",
                                                                                top / beside / "old.dll"),
                                   "holds old.dll, wz.dll beside")):
            top = stated(name, edit)
            said = why(lambda top=top: lay_in(top, base / "refused", read_kept(top), second, inputs_of("two", "2"),
                                              materials(second)))
            expect("a tree whose program has not the DLLs the package ships beside it is refused", words in said, said)
        older = stated("older", lambda doc, top: doc.update(schema="pico-upstream-prebuilt/3"))
        untold = why(lambda: read_kept(stated("untold", lambda doc, top: doc.pop("materials"))))
        moved = why(lambda: read_kept(stated("moved", lambda doc, top: doc["materials"].update(pico="e" * 40))))
        claimed = why(lambda: read_kept(stated("claimed", lambda doc, top: doc["built_at"].update(source="e" * 40))))
        expect("a tree of an older schema, one that states no materials, and one whose materials or build are not the "
               "ones its digests are of, are each refused",
               "pico-upstream-prebuilt/3" in why(lambda: read_kept(older)) and PREBUILT_SCHEMA in why(lambda: read_kept(older))
               and "states no materials" in untold and "digest of the materials" in moved and "of the build" in claimed,
               (untold, moved, claimed))
        expect("a tree is laid into a directory apart from its own",
               kept_refusal(tree, tree) is not None and kept_refusal(tree, tree / "in") is not None
               and kept_refusal(tree, tree.parent) is not None and kept_refusal(tree, base / "new") is None)
    names = {"package": "z", "host_library": None, "zenohd": None}
    laying = {**names, "build_into": "d", "from_tree": "t"}
    asking = {**names, "materials": True}
    expect("a tree is laid in for a package, of the sets it was built for; a package's materials are asked of it alone",
           not arguments_refused(argparse.Namespace(**laying)) and not arguments_refused(argparse.Namespace(**asking))
           and not arguments_refused(argparse.Namespace(**asking, sets="c11"))
           and all(arguments_refused(argparse.Namespace(**given)) for given in (
               {**laying, "build_into": None}, {**laying, "package": None, "host_library": "p"}, {**laying, "sets": "c11"},
               {**laying, "mbedtls": "m"}, {**laying, "zenohd": "e"}, {**asking, "package": None},
               {**asking, "host_library": "p"}, {**asking, "build_into": "d"}, {**asking, "prebuilt": "d"},
               {**asking, "from_tree": "t"}, {**asking, "only": "c11/z_pub"}, {**asking, "width": "x64"},
               {**asking, "sanitizer": "address"}, {**asking, "part": "1/2"})))


def planned_build_selftest(expect) -> None:
    """A whole build of a package's programs on a Windows host whose scripts are not run but answered: it runs the
    scripts its materials state, all of them and no other."""
    target = pwp.ARCHES["x64"][0]
    features = ["multi-thread"]
    switches = {**reference_switches(features, target), pwp.THREAD_MACRO: 1}
    header = "".join(f"#define {name} {value}\n" for name, value in switches.items())
    ran: list[str] = []

    class Answered(Windows):
        def __init__(self) -> None:
            self.vs, self.no_vs, self.vcvars, self.width, self.adapters = pathlib.Path("C:/VS"), "", "x64", "x64", ""

        def batch(self, bat: pathlib.Path) -> bool:
            ran.append(bat.read_text(encoding="ascii", errors="replace").replace("\n", "\r\n"))
            made = {"pico-reference": ("pico-build/include/zenoh-pico/config.h", "pico-build/lib/zenohpico.lib",
                                       "pico-build/bin/zenohpico.dll"),
                    "mbedtls": ("mbedtls/lib64/tfpsacrypto.lib", "mbedtls/include/mbedtls/made.h")}.get(bat.stem, ())
            for name in made:
                (bat.parent / name).parent.mkdir(parents=True, exist_ok=True)
                (bat.parent / name).write_text(header, encoding="utf-8")
            if bat.stem == "mbedtls":
                shutil.copy2(next((VENDORED_MBEDTLS / "include" / "mbedtls").glob("*.h")),
                             bat.parent / "mbedtls/include/mbedtls")
            if bat.stem == "imports":
                calls = " ".join(sorted({program.body for program in PROGRAMS.values() if program.body}))
                (bat.parent / "imports.txt").write_text(
                    "".join(f"                          2B {name}\n" for name in calls.split()), encoding="utf-8")
            return True

    def answered(vs, vcvars, work, name, args, std=pwp.C_STD) -> tuple[bool, str]:
        ran.append(pwp.cl_script(vs, vcvars, work, args, std))
        exe = re.search(r'/Fe:"([^"]+)"', args)
        if exe:
            pathlib.Path(exe.group(1)).write_text("exe", encoding="utf-8")
        return True, ""

    real = pwp.run_cl_said
    builds = sorted({build for multi in BOTH_ARMS for build in builds_of(selected("windows", None, None, multi))})
    with tempfile.TemporaryDirectory(prefix="pico-upstream-selftest-") as tmp:
        scratch = pathlib.Path(tmp)
        subject = Library(LIBRARY, "w", [scratch / "package" / "wz" / "include"], [str(scratch / "wz.lib")], [])
        host = Answered()
        plan = package_commands(host, subject, switches, {}, builds, scratch)
        stated = [script for scripts in plan.values() for script in scripts]
        host.planned = frozenset(stated)
        try:
            pwp.run_cl_said = answered
            with contextlib.redirect_stdout(io.StringIO()):
                control = reference_library(host, features, target, scratch, {}, lambda: scratch)
                provide_crypto(subject, lambda: vendored_crypto(host, scratch), "windows x64")
                builder = Builder(host, {LIBRARY: subject, REFERENCE: control}, scratch)
                for build in builds:
                    builder.build(*build)
            expect("a build runs the scripts its materials state, in each directory in their order, all of them and no other",
                   sorted(ran) == sorted(stated) and len(set(stated)) == len(stated)
                   and [script for script in ran if script in plan["build/W/tests/z_client_test"]]
                   == plan["build/W/tests/z_client_test"] and "mbedtls-build" in plan,
                   (len(ran), len(stated), sorted(set(ran) ^ set(stated))[:2]))
            expect("the headers a build's CMake made are stated by the paths they are included by, and those of the pin and "
                   "of the vendored Mbed TLS are not",
                   control.generated == {"zenoh-pico/config.h": hashlib.sha256(header.encode()).hexdigest()}
                   and subject.crypto is not None
                   and subject.crypto.generated == {"mbedtls/made.h": hashlib.sha256(header.encode()).hexdigest()},
                   (control.generated, subject.crypto))
            unstated = []
            for run in (lambda: host.cl(scratch, "x", "/O1"), lambda: host.run_in_vs(scratch, "x", ["cmake -N"]),
                        lambda: provide_crypto(subject, lambda: host.run_in_vs(scratch, "x", ["cmake -N"]), "w")):
                try:
                    run()
                except Unstated as err:
                    unstated.append(str(err))
            expect("a command the materials do not state is not run, and the build ends there", len(unstated) == 3, unstated)
        finally:
            pwp.run_cl_said = real


def arguments_refused(args: argparse.Namespace) -> bool:
    """Whether a run's arguments name no single library, or a package with no router: a host
    library's run provides its router where it is handed none (`Provisions`); or a sanitizer for
    a package, whose DLL is run as packaged. Coverage is asked of the build of a host library's tree alone,
    beside no sanitizer, since the tree's manifest is what tells it from a library to measure; the place of its
    profiles (`--profiles`) of a replay alone. A build into a directory (`--build-into`) is of one library
    and plays nothing, so it takes no router, no addresses, no ids, no part, no deadline, no timing, no outputs to keep and no `--no-control` (its
    replays split and time the run); one that lays in a tree (`--from`) is of a package, of the tree's own sets. The
    question of a package's materials (`--materials`) takes the package and the sets alone. A replay (`--prebuilt`) is of the tree it reads, so it names no
    host library, no sanitizer and no Mbed TLS to build over, and a package or a width only to hold the
    tree to (`read_asked`). A width is asked of nothing else."""
    build_into, prebuilt = getattr(args, "build_into", None), getattr(args, "prebuilt", None)
    played = (bool(args.zenohd) or any(getattr(args, name, None) is not None
                                       for name in ("part", "ports", "groups", "until", "measure"))
              or any(getattr(args, name, None) for name in ("width", "host_network", "only", "keep_output", "no_control")))
    if getattr(args, "from_tree", None) and (not build_into or not args.package or bool(getattr(args, "sets", None))
                                             or bool(getattr(args, "mbedtls", None))):
        return True
    if getattr(args, "materials", False):
        return (not args.package or bool(args.host_library) or bool(build_into) or bool(prebuilt) or played
                or any(getattr(args, name, None) for name in ("sanitizer", "coverage", "profiles", "mbedtls")))
    if getattr(args, "coverage", None) and (not build_into or bool(args.package) or bool(getattr(args, "sanitizer", None))):
        return True
    if getattr(args, "profiles", None) and not prebuilt:
        return True
    if build_into:
        return (bool(args.host_library) == bool(args.package) or bool(prebuilt) or played
                or (bool(args.package) and bool(getattr(args, "sanitizer", None))))
    if prebuilt:
        return (bool(args.host_library) or bool(getattr(args, "sanitizer", None))
                or bool(getattr(args, "mbedtls", None)))
    return (bool(getattr(args, "width", None)) or bool(args.package) == bool(args.host_library) or (bool(args.package) and not args.zenohd)
            or (bool(args.package) and bool(getattr(args, "sanitizer", None))))


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description="zenoh-pico's own programs on a pico C ABI library",
                                     usage=__doc__.split("\n\n")[1])
    parser.add_argument("--package")
    parser.add_argument("--host-library")
    parser.add_argument("--build-into")
    parser.add_argument("--from", dest="from_tree")
    parser.add_argument("--materials", action="store_true")
    parser.add_argument("--prebuilt")
    parser.add_argument("--width", choices=sorted(pwp.ARCHES))
    parser.add_argument("--host-network", action="store_true")
    parser.add_argument("--ports")
    parser.add_argument("--groups")
    parser.add_argument("--record-seconds", nargs="+", metavar="LOG")
    parser.add_argument("--source")
    parser.add_argument("--zenohd")
    parser.add_argument("--sets")
    parser.add_argument("--only")
    parser.add_argument("--part")
    parser.add_argument("--no-control", action="store_true")
    parser.add_argument("--until", type=float)
    parser.add_argument("--measure", type=int)
    parser.add_argument("--measure-bound", type=float)
    parser.add_argument("--keep-output")
    parser.add_argument("--mbedtls")
    parser.add_argument("--sanitizer", choices=sorted(SANITIZERS))
    parser.add_argument("--coverage", choices=COVERAGE_LEVELS)
    parser.add_argument("--profiles")
    parser.add_argument("--list", action="store_true")
    parser.add_argument("--seconds", action="store_true")
    parser.add_argument("--host-program-env", action="store_true")
    parser.add_argument("--selftest", action="store_true")
    parser.add_argument("--play")
    parser.add_argument("--check-arguments", choices=HOSTS)
    args = parser.parse_args(argv)
    try:
        if args.play:
            return cmd_play(pathlib.Path(args.play))
        if args.selftest:
            return selftest()
        if args.list:
            return cmd_list(args)
        if args.check_arguments:
            arguments_checked(args, args.check_arguments)
            return 0
        if args.record_seconds:
            if not args.source:
                raise Refusal("a record of seconds says the run it was read of (--source)")
            return cmd_record(args.record_seconds, args.source)
        if args.host_program_env:
            print(" ".join(host_program_env(wz_config.load_decl())))
            return 0
        if arguments_refused(args):
            print(__doc__, file=sys.stderr)
            return 2
        return cmd_run(args)
    except (Refusal, Unstated, pwp.Refusal) as err:
        print(f"  pico-upstream REFUSED: {err}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    let_go_of_freed()
    sys.exit(main(sys.argv[1:]))
