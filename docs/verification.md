# Measured verification of the cooperative engine's crates

Status: reference, 2026-12-18.

How wz shows that the code of its cooperative engine is correct and safe, beyond each test's own
assertions: what the tests reach (coverage), whether the threads they run race (ThreadSanitizer),
whether any access is out of bounds or after free (AddressSanitizer), and whether the unsafe code
that lends places of an arena is defined behaviour (the Miri interpreter). Each is a lane of
`scripts/run-ci.sh`, a job of the `ci` workflow and a unit of the fleet (`bx --checks ci`), and each
says below what it proves and what it does not.

## 1. What is measured, and in which builds

The crates are the engine's: `wz-session-core`, `wz-session-mcu`, `wz-runtime-coop`,
`wz-capi-coop`, `wz-capi-pico`, and for the interpreter `wz-platform`. A crate is not tested in
its default features alone: a figure about a build no program links says little about the ones
that programs link. `scripts/lib/verify_plan.py` names each unit (a crate and where its feature set comes from)
and resolves the set when the lane runs:

| source | the set | why |
|---|---|---|
| `library` | the pico C library's profile (`configs/profiles/host-peer-ext-admin.conf`, resolved by the pinned Kconfig interpreter, as the Windows package builds it): for the library's own crate its whole build, the cargo arguments with the limits and policies its build is run with (`wz_config.py --resolve-build`), and for each crate under it the features cargo enables for it in that build | the C library is what a program links |
| `kit:<image>` | the features cargo enables for the crate in a kit image's build (`deploy/zephyr-admin-node/rust` as the fixed-memory client that asks, `deploy/zephyr-capi-pico/rust` with zenoh-pico's multi-threaded arm), from the image's lock file | the kit images are what a board runs |
| `args` | a set written in the plan | a path a lane exists to look at (the cooperative engine's read task with `multi-thread`, the host lock), or a unit the interpreter can run |

A crate whose tests are written behind a feature its build leaves out is tested with that feature
added (`Unit.tests_with`): the library is built without `std`, which the tests of `wz-capi-coop` are
written on, and built as the library is the crate compiled 264 of its tests, and none of the
engine's. What the added feature changes outside the tests there is the checks of the lock order and
the task that keeps a lease beside the reads.

The profile leaves out tasks a program may ask of a session: a team that reads its links, a path's
own lease and dispatch tasks, attributes and deadlines of each, and a close that tells each link's
peer. The unit `library-tasks` is `wz-capi-coop` as the library builds it with those added, and Layer
Vtsan alone runs it, as threads are what it is there to read.

A crate a build does not reach fails the lane; it is never measured as an empty set. Run
`bash scripts/verify.sh units <lane>` to print a lane's units as they resolve.

A lane runs a part of itself alone: `asan tests`, `tsan tests` and `miri` take the units to run
(`library` names every crate of that id, `library/wz-capi-pico` the one) and, after `--`, the
tests, which take the place of the unit's own filters. A test of one unit then runs under the
lane's build without the rest of the lane:

```text
bash scripts/verify.sh asan tests library/wz-capi-pico -- files::coop_sends_overlap::
```

A name the lane has not is refused, and a unit whose filters match no test fails, so a misspelt
name never passes by running nothing.

Every lane builds with the nightly `crates/wz-fuzz/rust-toolchain.toml` pins, the one nightly of
the tree: branch coverage, the sanitizers, `-Zbuild-std` and the interpreter exist only there.
Moving it is a commit of its own, for the fuzz targets and these lanes together.
The machine holds it with the components the lane needs (`llvm-tools`, `rust-src`, `miri`): bx.toml's
`rust-nightly` puts them on a build machine, a step of the job on a hosted runner. No lane installs
them, and one that finds a component missing names it and ends as not measured (exit 2). The sanitizer
lanes also need
`llvm-symbolizer` on PATH (the package `llvm`), which names the functions of a report's stacks, and
refuse to run without it.

## 2. Layer Vcov: line, branch and function coverage

`scripts/verify-coverage.sh` builds the units' tests with `-Cinstrument-coverage
-Zcoverage-options=branch`, every process writes its profile, and the merge is exported over every
test executable with `llvm-cov export`. It is a program of its own because it fills rows by the gate
below, which reads the whole tree: a lane that ran the same program would move with every file.
`scripts/wz-verify.sh coverage_floor_gate` sums each crate's files under `crates/<crate>/src/` (without
the files that hold only tests) and holds lines, branches and functions to the crate's row of
`deploy/coverage_floor.json`: a fall past the tolerance fails, a rise passes and prints the
tighter row to commit, a row not filled yet is NOT-MEASURED, which fails the lane. The functions no
test reached are written to `target/verify/coverage/uncovered.txt` (the hosted job uploads it and
`summary.json` as the artifact `coverage`): each is a test to write.

The same table holds a row for each door module of the doors the pico C ABI has and zenoh-pico does
not (`modules`, a module named by its file, its figure that file and the files of its directory),
so that one door's share cannot fall behind a rise elsewhere in its crate; those rows are the
coverage floor of section 8 of `docs/pico-windows-proof.md`. A module with no branch has
none to cover and passes that measure; a module the export holds no line of fails, as a crate does.

Proves: the share of each crate's lines, branches and functions the tests of all five crates
execute, in the feature sets the C library and the kit images build, and that the share does not fall unnoticed; and the same of
each door module of the pico C ABI's own doors. A test of a table hands its frame on through one
stand-in for the receive (`driver_loop::deliver_frame` in `wz-session-core`), so in the build that
lends every record (the C library's and the MCU kit's) the share counts the lent receive those
builds link, and not an owned path they do not.

Does not prove: that an executed line was checked by an assertion (Layer Cmut measures that, by
mutation, `docs/mutation-testing.md`); anything about code only another feature set compiles;
lines reached only through the C programs, whose processes are not among the exported executables.
A test module inside a source file counts with that file.

## 3. The C library's own code under a sanitizer

Three parts of Layers Vtsan and Vasan run the C library built in its profile's
whole build (features, limits and policies), under the lane's sanitizer:

| part | what runs | built as |
|---|---|---|
| leg `tests`, unit `library-memory` | the library's memory instruments, which no default sweep runs (`#[ignore]`): `allocation_faults`, an allocation failed at every point of `z_open`, the declarations, `z_put` and `z_get`, each a process of its own, and the allocations of traffic between open sessions; `no_heap_after_open`, what each operation family allocates after open. One test at a time, each target held to a test passed of its own (`verify_plan.py --held`) | the crate's test build, the profile's whole build |
| leg `programs` | the Windows package's C programs (`verify_plan.py --programs`) | the library without `std`, the `capi-nostd` profile and configuration (`scripts/pico-c-program.sh`), its limits and policies in its build's environment |
| leg `upstream` | zenoh-pico's own tests, the set `tests` (`verify_plan.py --upstream`): its API tests, its client test and its other test programs of public calls, each beside zenoh-pico's own build of its peers and zenoh-pico first as the control (`scripts/lib/pico_upstream_programs.py --sanitizer`) | the library without `std`, `capi-nostd` and its configuration, the sanitizer's flags joined with the configuration's own; a library that imports nothing of the sanitizer's runtime is refused |

A part that runs nothing fails: a unit whose tests or whose named target passed none, a list of
programs that names none, and a run of zenoh-pico's tests in which no scenario passed. A whole unit
that passes fewer tests than its `least` in `scripts/lib/verify_plan.py` fails too, as tests that left
its build leave nothing else red; a change that takes tests out lowers it in its own commit. The example
sets and the script set of zenoh-pico are left out of the leg `upstream`: the examples are played by
the lanes without a sanitizer, and the script set's leak case runs its programs under valgrind.

## 4. Layer Vtsan: ThreadSanitizer

The units' tests (leg `tests`), the C examples of the library (leg `programs`, the Windows
package's programs built by `scripts/pico-c-program.sh` with `WZ_PICO_SANITIZER=thread`) and
zenoh-pico's tests (leg `upstream`) run with `-Zsanitizer=thread`, the standard library rebuilt
under it, `halt_on_error=1`. Any report fails, including one a test's child process printed.

The tests include `files::ext_handles_across_threads` of `wz-capi-pico`'s integration tests: the
handles of the additional doors (an end-to-end sender and receiver, an instance keyer, a message
catalog and a payload schema) each shared by several threads at once, as their documentation
allows, so that the lock each handle holds its state behind is what this lane reads.

Proves: no data race and no lock-order inversion on any interleaving the runs took, in the
multi-threaded arm of the engine, its host lock, the C ABI's threads and the handles of its
additional doors, with std's own synchronisation seen.

Does not prove: freedom from races on interleavings no run took (the detector observes; it does not
explore); anything about the MCU builds, whose concurrency is interrupts and a single core.

## 5. Layer Vasan: AddressSanitizer

The same units, programs and zenoh-pico's tests with `-Zsanitizer=address` and the standard library
rebuilt under it. Leak detection is off: the tests leak the areas they lend on purpose, the library
keeps its pools for the process's life unless the program gives them back, and a leak is not a
memory-safety defect.

The leg `programs` then runs each C program again under the C compiler's UndefinedBehaviorSanitizer
(`WZ_PICO_SANITIZER=undefined`: `-fsanitize=undefined -fno-sanitize-recover=undefined`), the library
built without a sanitizer, so the run sees none of the lane's flags: a program's signed overflow, a
misaligned, null or out-of-bounds access through a pointer the library handed it, or a shift past
its width, ends the run with its report.

The gate judges it in parts, each with a verdict and a key of its own: every unit by
`<unit>.<crate>`, and the legs `programs` and `upstream` (`python3 scripts/lib/verify_plan.py
--parts asan`). A unit's key holds what a test build of its crate reads, so a change runs the parts
it moved and a red part hides no other's green. `bash scripts/postsubmit.sh --only Vasan` judges
them on the fleet at the newest tip of main, and `--only Vasan:kit-pico.wz-session-core` one.

Proves: no out-of-bounds access, use after free, double free or use after return on the paths the
runs took, in Rust code, in std where wz handed it memory, and in the C programs; the same on every
path an allocation failed at, of the calls the memory instruments sweep; and no undefined behaviour
the C compiler's sanitizer detects in the C programs on those paths.

Does not prove: anything about paths not run; leaks; uninitialised reads (MemorySanitizer, which
this tree does not run); undefined behaviour in Rust code, which no sanitizer reads (the
interpreter's lane, Layer Vmiri, reads it for its units).

## 6. Layer Vmiri: the interpreter

Its units are read from the tree, not listed by hand (`scripts/lib/miri_inventory.py`): every
module of a workspace library whose own non-test code is unsafe (an `unsafe` block, function, impl,
extern block or trait) has its tests run under Miri, in the fewest features beyond the default that
build the module and its tests, the modules of one crate whose builds agree in one unit, selected by
test name. A module whose unsafe code calls the host's C library, an `extern` block's imports, a
`-sys` crate or inline assembly is left out by rule: the interpreter cannot run a foreign call. The
units written by hand beside them (`scripts/lib/verify_plan.py`: `wz-session-core`'s arenas and
lent records, `wz-capi-coop`'s delivery lane and arena plan, the host lock of `wz-platform` and
`wz-host-sync`) stay, and a module one of them already runs is not run twice. A module of unsafe
code that has no test, or no build the interpreter can make, is unread; their count is held by
`miri_inventory.py --check` (Layer C0s), which fails when it rises and when it falls without the
ceiling falling with it. Each part `<unit>.<crate>` runs alone (`WZ_VMIRI_PART`, listed by
`python3 scripts/lib/miri_units.py --parts miri`) and is keyed, as Layer Vasan's are, by what a
test build of its crate reads; a part fails when a filter it names runs no test. The hosted
nightly deals the parts over jobs by their measured seconds, and the count of the jobs is derived
from those seconds (`scripts/lib/test_sets.py`, "The jobs of a sharded lane"). Each job has a time
budget (`WZ_VERIFY_BUDGET_S` of `scripts/verify.sh`): past it no further part starts, and the parts
left are named in a red with no verdict for them rather than ended by the job's limit. A test that opens
the host's sockets is marked `#[cfg_attr(miri, ignore = "...")]`: the interpreter has no sockets.
Leaks are not judged, for the reason above.

Proves: on the runs taken, no undefined behaviour the interpreter detects: an access outside an
allocation or with a pointer whose provenance does not allow it, a borrow the aliasing model
refuses, an uninitialised read, a data race between its threads.

Does not prove: anything about tests not selected, or code that calls the host's C library or a
socket; the aliasing model is the interpreter's default, and a pointer pattern only another model
accepts is reported as it reads under that one.

## 7. What the lanes have found

Each finding is named by the lane that found it, with where it was repaired.

| lane | finding | repair |
|---|---|---|
| Vtsan | Three C examples of the library (`examples/c/profiles.c`, `examples/c/transports.c`, `tests/c/pico_app_transport.c`) waited for a get to end by polling a `volatile` flag that the reply closure's drop sets on a session thread: a data race in the program, which no library can give a happens-before edge to. | The examples wait under a mutex (`ex_counter_t`, a `z_owned_mutex_t`), as zenoh-pico's own `examples/unix/c11/z_get.c` waits for its drop under a mutex and a condition variable. |
| Vtsan | A data race on a key's reference count in the cooperative engine: `z_undeclare_subscriber` drops the subscriber's entry outside the session lock (`crates/wz-capi-coop/src/engine.rs`, the undeclare's `drop((entry, callback))`) while the read task takes a declaration that names the same key (`absorb_declare_view`, `crates/wz-session-core/src/pubsub.rs`). | An undeclared entity is handed back as its callback alone: the tables let go of the row's key where they take the row out, under the session lock, both when no call of it runs (`undeclare_entity`) and when the call that ends last lets the row go (`release_entity_over`, which finds the row by where it lies, maps it `into_callback` under the lock), `crates/wz-session-core/src/session_tables.rs`; what is dropped after the lock (the callback, and the key's anchor, whose counts are atomic) touches no count of the arena. A debug build fails at once when a key of the session's arena is made, shared or let go of on a thread that does not hold the session lock, whether or not another thread holds it meanwhile (`KeySpace::guard_by_owner_lock`, which asks the thread's marks, `SessionHeld::held_on_this_thread`), so the path fails on any run that takes it, not only on one whose timing the detector sees. Whether the hosted step of Layer Vtsan is soft is `deploy/soft_jobs.json`. |
| Vcov | The in-memory link the engine's tests run sessions over (`wz-session-mcu`'s `memory`) lent no outbound slot, so a session of the C library's build, which sends only from storage its link lends, could not send its handshake, and a test of the admission gate never opened. | The memory link lends two slots, as every link of the cooperative runtime does. |
| Vcov | The tests of the lent control records fed the build that lends every record (the MCU kit's) owned frames, which that build asserts it never raises, and one walk test named a record kind the kit's build does not lend. | The tests feed such a build the one form it has and pin the lent result; the walk test is gated on the kinds it walks. |
| Vcov, Vasan | `wz-session-core`'s tests of the tables (the limits each table enforces, the observer's fan and its interest answers, the slot fan, the subscribers, a group's keyexpr answers) handed the build that lends every record owned frames, which it asserts it never raises (`driver_loop::owned_records`): 35 failed in the library's set and 29 in the kit's. | One stand-in for the receive (`driver_loop::deliver_frame`) hands a test's frame to a table as the build delivers it: the outcome itself where the tables read owned records, and in the build that lends every record the frame's batch walked where it lies, each record lent as that build's receive lends it. The plain-put lane's two tests compare that lent delivery there, the build having no such lane. No test is gated off: each checks its claim in the form the build links. |

## 8. Running them

Each lane is opt-in in a full sweep, as Layers S and Cmut are:

```
bash scripts/run-ci.sh --layer Vcov     # or Vtsan, Vasan, Vmiri; WZ_RUN_LAYER_VERIFY=1 adds all four
bx --checks ci -- python3 scripts/lib/runci_plan.py --only Vcov,Vtsan,Vasan,Vmiri
```

The first measurement fills `deploy/coverage_floor.json`: after a Vcov run, `bash
scripts/wz-verify.sh coverage_floor_gate --fill target/verify/coverage/export.json` prints the `crates`
and `modules` objects to commit. A row is never written by hand, and `--fill` never loosens a filled one.
Where a unit of the run fails, the lane is red and judges no floor, and what the units that passed
reach is exported all the same (`export-passed.json`) with the rows it writes (`rows-passed.txt`,
uploaded with the artifact): a floor under what a whole run reaches, which the next green run tightens.
