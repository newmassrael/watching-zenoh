# A test suite with no flaky verdict

Status: in progress, 2026-12-10.

Stages F0 and F1 landed (the test layer gate holds every crate and shared state, section 5); the
rest are in section 6. Owner direction 2026-12-10: flakiness is to be absent by construction, at any cost,
in the structure that stays right longest. The policy of 2026-12-05 is unchanged and is the
premise here: a pass after a retry is recorded as a failure, and nothing is re-run to turn a red
green (`docs/rfc/0001-a-lane-lands-alone-and-a-verdict-is-keyed-by-what-it-read.md` section 5.5, the receipt store's flaky standing).

A test is flaky when one digest of what it reads (its source, its inputs, its build) gives two
verdicts (RFC 0001 section 8). That definition is the one this document builds on: a verdict is
a function of the digest, or the test is defective. The structure below removes each way a
verdict can depend on something outside the digest, and the gates of section 5 refuse a test that
reintroduces one.

## 1. Inventory

### 1.1 Hosted history, 2026-11-27 to 2026-12-09

The last 1000 runs of `ci.yml` and the runs of `nightly.yml` in the same window, with the jobs of
each, read through the hosted API on 2026-12-10.

| Reading | Count | What it shows |
|---|---|---|
| runs of ci.yml | 1000 | 868 cancelled (replaced while queued or running), 129 failed, 3 running |
| run attempts above 1 | 0 | nothing was re-run: the 12-05 policy holds on the hosted side |
| commits with two or more runs | 33 | the population where one digest could give two verdicts |
| jobs whose verdict differs on one commit | 2 | both the lane reuse plan, dispatch against push (a different input, not a flake) |
| jobs whose verdict moved between neighbouring commits | 65 of 178 | 280 moves; most follow a change, so a move is a candidate, never a verdict |
| isolated failures (a failure between two passes on neighbouring commits) | 28 in 23 jobs | the candidates worth a repeat at one digest |

Read plainly: the hosted history cannot separate a flake from a red that a commit made and the
next one paid, because the same digest is almost never run twice. Of 33 commits run more than once
only two show a job whose verdict differs, and both differences come from an input that differs
(the reuse plan of a dispatched run is not that of a push). The isolated failures name where to
look: the Miri units, the fuzz seeds, codec footprint shards, the clippy shards of the largest
feature sets, the non-default test legs, the demo-spawning router e2e lanes, the Zephyr admin node
against a stock zenohd, and the two portability hosts. That nothing in the record can say which of
them is a flake is itself a finding: section 5.3 adds the repeated run that can.

### 1.2 Known flakes, from the record of this tree

| Test | Class | Cause found | State |
|---|---|---|---|
| routing `three_node_combination` | scheduling, external process | a probe waited on a lane lock; four fixes, one process stop of unknown cause | open |
| gossip mesh tests | scheduling, time | peers meet by a gossip round on the wall clock | open |
| Z8 regions shard | external process, time | the zenohd side readied by a sleep | open |
| MCU fragmentation round trip | time, resources | a deadline on a loaded host | open |
| `tests::step` (cooperative engine) | scheduling | a two-thread step judged by its order | moved to the simulated world (`docs/deterministic-tests.md` section 6) |
| three pico C ABI peer tests (attachment, encoding, moved get parts) | time, network | a dial retried on `thread::sleep`, waits of 10 ms on a free port of the host | moved to the simulated world with this design (section 6, F1) |

### 1.3 Test code, read 2026-12-10

A text census of every test file and inline test module of `crates/` (comments and literals
blanked). Lines and files that name each source:

| Source | Needles | Lines | Files |
|---|---|---:|---:|
| wall clock | `Instant::now`, `SystemTime`, `PosixClock` | 1317 | 329 |
| sleep | `thread::sleep`, `tokio::time::sleep` | 1190 | 386 |
| a duration as a deadline | `timeout`, `recv_timeout`, `Duration::from_*` | 3444 | 590 |
| host sockets | `UdpSocket`, `TcpListener`, `TcpStream`, `tokio::net`, `socket2`, ... | 1086 | 186 |
| a port number written down | `127.0.0.1:NNNN`, `:7447`, a group address with a port | 340 | 97 |
| threads of the test | `thread::spawn`, `thread::scope`, `tokio::spawn`, `spawn_blocking` | 360 | 178 |
| a runtime's workers | `multi_thread`, `new_multi_thread`, `worker_threads` | 420 | 89 |
| a paused runtime clock | `start_paused`, `time::pause` | 15 | 4 |
| host entropy | `rand::`, `OsRng`, `getrandom`, `PosixEntropy` | 4 | 3 |
| processes | `Command::new` | 903 | 291 |
| shared state | `static mut`, `env::set_var`, `set_current_dir`, lazy statics | 93 | 77 |
| the file system | a temporary directory, `/tmp/`, `create_dir_all`, `fs::write` | 1386 | 315 |

The gate's own reading of the same tree (section 5.1) after this design's first stage: 2687 test
modules in 104 crates, 1742 in the unit layer, 945 rows in the system layer, 533 of them pending a
move to the simulated world and 412 whose subject is the host.

## 2. Causes

The taxonomy of Luo et al. (FSE 2014) and its revision by Parry et al. (TOSEM 2021), cut along the
seams of this tree:

| Class | Mechanism | Where it lives here |
|---|---|---|
| Time | a wall clock read or slept on, a deadline judged as an outcome | the wall clock, sleep and deadline rows of 1.3 |
| Scheduling | the order the host gives threads, a runtime's workers, async tasks | threads and runtime workers of 1.3 |
| Network | a port taken by another test, a route the host lacks, multicast on a shared interface | sockets and written ports of 1.3 |
| Shared state | the process environment, the working directory, a mutable static, a file path two tests share; test order dependence (Lam et al., iDFlakies, ICST 2019) | shared state and file system rows of 1.3 |
| External process | zenohd, QEMU, a demo binary, readied by a sleep or a line of its log | processes of 1.3 |
| Resources | memory, cores, file descriptors on a loaded host; a deadline sized for an idle one | every deadline of 1.3 on a busy runner |

## 3. The structure for each class

The rule in one line: a test's verdict is a function of its digest and a seed the test names.
Every input outside those two is replaced by a seam the test drives.

### 3.1 Time: an injected clock

The engines are sans-I/O: a session is stepped with `now` and asked when it next needs a step.
That is the seam. A unit test owns its clock (`SetClock` in the cooperative engine's simulated
world, the program's time base `zext_time_base_*` in the pico and C ABIs) and moves it by turns;
a wait is a count of turns, and a run that never brings its outcome about fails at the same turn
on every host (`STALL`, never a deadline judged as an outcome). A runtime's paused clock
(`start_paused`) is the same idea for async code and is accepted where it is the only clock.

### 3.2 Scheduling: deterministic simulation, and model checking at the boundary

Two tools, chosen by what the test is about:

- **Deterministic simulation** for everything that is not itself about concurrency: one thread
  runs every node of the test in turns, the order of the turns and of every choice a scheduler
  would make drawn from one seeded generator, and the seed printed with every failure so a red
  replays exactly. This is the structure of FoundationDB's simulation (Zhou et al., SIGMOD 2021)
  and TigerBeetle's VOPR, and the cooperative engine's world already has it
  (`crates/wz-capi-coop/src/tests/sim.rs`: the seeded schedule, the eight seeds of `each_seed`).
- **Model checking** where the interleaving is the subject (a lock, a seat, an arena shared
  across threads): `loom` explores every interleaving of a bounded test under the C11 memory model
  (after CDSChecker, Norris and Demsky, OOPSLA 2013); `shuttle` samples them by probabilistic
  concurrency testing (Burckhardt et al., ASPLOS 2010) where the state space is too large. Either
  turns a schedule-dependent bug into a deterministic red; a stress test on the host scheduler
  cannot.

The checker the tree uses is wz-host-sync's own (`model`), because the code under test reaches
the host only through that crate: every lock, wait, park, clock read and thread start of a model
run is a point where it may switch threads, the run's clock moves only when every thread waits,
and the search is preemption-bounded (CHESS, Musuvathi and Qadeer, PLDI 2007) followed by PCT runs
from a fixed seed. Its one gap is atomics: a protocol built on `core::sync::atomic` alone (a view
claimed once by a compare-and-swap, a word read under Acquire) runs one thread at a time with no
switch inside it, so no interleaving of it is explored. The structure closes that gap as loom
does: wz-host-sync gives the atomic types, plain `core` atomics in every build but `model`, where
each load, store and read-modify-write is a switch point and is judged by a memory-order model
(at the least, SeqCst as one total order and Acquire/Release as happens-before, a load allowed to
read any store not hidden by one it happens after). Code whose protocol is atomic takes its
atomics from there, and its tests run under `check` like every other boundary test. Until then
such a test stays a pending row, owed this step, never a system row. The types and the model are
in place (`crates/wz-host-sync/src/atomic.rs`, `model.rs`).

The model keeps the crate's own locks to the order their words make (`src/word.rs`): a release
orders the next holder and no other thread, a try that finds the lock held orders nothing and may
read a hold already let go of, and a sleep orders nothing. A model whose every synchronisation
ordered every thread, as this one first did, cannot see the faults that mix a lock with an atomic
beside it, which is the shape of a flag left to a lock's holder; the first search run under the
locks' own order found one in the engine (a close left to a face's place with no fence between
the flag and the try, which neither thread then makes). A stale read counts against the bound as
a preemption does, so a search of many racing loads stays within it. What the model still gives
more order than the hardware has, and so cannot show a fault of: a `SeqCst` fence joins all its
thread's clock had, a failed exchange outside a lock's try reads the latest store, and no load is
made after a store that follows it.

A model build reads pico's monotonic clock from the run (`crates/wz-capi-pico/src/os/unix.rs` and
`os/windows.rs`, `clock_now`), so a deadline the C ABI computes and a timed wait of the run agree
on one clock. The Windows reading is unverified: no machine the fleet's build tool reaches builds
Windows yet. Its arithmetic, nanoseconds to counter ticks, is `os/arith.rs`'s, which every host
compiles and tests; the Windows branch is that one call.

A test with one thread whose only nondeterminism is the clock (a process instrument read on its
period or past a deadline: the supervisor, the sampler) runs as a simulation, `model::simulate`:
one run on the model's clock, which moves only where the test sleeps and then by exactly what it
slept. One thread has one schedule, so that run is the whole search; a run in which the model could
choose between threads fails the simulation, as such a scenario is `check`'s to search. A process
instrument that its first call makes (a `OnceLock`) is made in that run, so the simulation needs
no second run that would find it made.

### 3.3 Network: no host socket in the unit layer, an isolated network in the system layer

- Unit layer: the links are the simulated world's (the program's transport `zext_transport_*`,
  the world's streams). No socket, no port, nothing another test can take.
- System layer: each test runs in a network of its own, a network namespace with its own loopback
  and routes (the test environment lane's fixtures: entering a network, a namespace per test, a
  multicast loopback, a raw Ethernet pair). Inside its own namespace a fixed port is safe; outside
  one a written port is refused (section 5.4). `free_port` (bind, read, close, then bind again)
  is a race by construction and goes with the host loopback.

### 3.4 Shared state: every resource the test's own

The environment, the working directory and mutable statics are process-wide, and libtest runs a
binary's tests on threads of one process: a write there is read by whichever test the schedule
puts after it. A test takes its state by value (a config, a value of its own); a test whose
subject is the environment runs it in a child process (as
`open_takes_no_clock_bound_from_the_environment` does).
Files live in a directory the test creates and owns. The order of tests is part of the seed
(section 5.2), so an order dependence is found and is not luck.

A draw (a key, a nonce, an order) comes from a seed the test names: `each_seed` runs a test under
each seed of the run and a failure prints the one it failed under, so a red is had again from it.

### 3.5 External processes: readiness, never a timed wait

A peer process is ready when it says so, not after a sleep or a log line: the harness hands it a
listening socket it already bound (socket activation, `LISTEN_FDS`), or waits on a readiness
descriptor the child writes once its listener is up (the `sd_notify` protocol). Its deadline is a
stall guard only. A process whose output decides the verdict is read to its end, its exit status
checked.

### 3.6 Resources: budgets in work, not in seconds

A deadline sized for an idle host is a resource flake on a busy one. A test states its budget in
the unit of its subject (turns, bytes, frames); a wall-clock bound, where one remains, is a stall
guard generous enough that only a hang meets it, and its meeting is reported as `STALL` with the
state of the run, never as the test's outcome.

## 4. The verdict of a run

Hermeticity (Bazel's sense: a test reads only what its digest names) makes "run it again" an
experiment with no new information. So the receipt store keys every verdict by digest, a second
verdict at a digest it already holds is a flake by definition, and the 12-05 policy records it as
a failure. Classification is by the sequential probability ratio test (Wald, 1945) over repeated
runs at one digest, the same test the flow verdicts of this tree use; Micco ("Flaky Tests at
Google", 2016) is the scale argument for treating it as data, not anecdote.

## 5. Gates

### 5.1 The test layer gate (landed, F1)

`tools/wz-verify/wz-verify/src/gates/deterministic_test_layer_gate.rs`, the Rust counterpart of
the Python selftest layer gate: a test module that reaches the wall clock, a host socket, a thread
of its own or a runtime's workers, host entropy, a process or shared state with no seam between is
red outside its crate's `tests/system/`, unless it did so at the commit the tree stands on
(`docs/deterministic-tests.md` sections 4 and 5). This design extends it to every crate's inline
test modules (184 modules were outside it), adds the `global` source (an environment write, a
working directory, a mutable static) and reads a runtime's workers and blocking pool, Unix sockets
and raw sockets. How many modules are left is counted from the code, in this tree and in the one it
stands on, and only falls.

### 5.2 The determinism lane (F3, nightly)

For each crate whose tests run in the simulated world: run them with one seed twice and compare
the verdicts and the trace digests the world records; run them with N further seeds and a shuffled
test order (`--shuffle` with its printed seed). Any difference is red, and the seed that shows it
is the reproducer. This is the Rust counterpart of Layer C0det, which runs the Python selftests
twice under `PYTHONHASHSEED` 0 and 1 in separate temporary directories.

What runs now is Layer C1det (`scripts/run-ci.sh`, nightly job `world-seeds`), over the
cooperative engine's simulation, `crates/wz-capi-coop/src/tests`:

- The tests are the modules of that directory that reach nothing of the host, by the layer gate's
  own reading (`simulated_world_modules`).
- They run three times: under the fixed seeds on one test thread, under them again on the
  harness's pool of threads, and under sixteen further seeds. A red in any run is the finding.
- The further seeds are drawn from a digest of the crate's sources, which the lane's key
  holds: the verdict stays a function of the key (class D), and each change of the
  crate tries seeds no earlier run tried. The lane prints them before the first run.
- A run takes them from `WZ_SIM_SEEDS` (decimal or `0x` hexadecimal, between commas or white
  space), read once per process where every world takes its seeds (`run_seeds` in
  `crates/wz-host-test-support/src/seeds.rs`) and handed to each test as a value. A value that does not read fails the test that
  asked, so a lane that named seeds never passes on the fixed ones alone.

Still to come, in this order: a digest of each run's trace compared between the two runs of one
seed (a pass that took another path is a finding too); the test order shuffled under a printed
seed; the feature forms of the non-default test legs under the drawn seeds; and a seed for the
pico C ABI's program world (`tests/support/program_world.rs`), which has no entropy of its own
to seed yet.

### 5.3 Repeats at one digest (F4)

The candidates of 1.1 run again and again at one digest, so the flaky standing is measured rather
than guessed. The hosted nights do it, since their record (`scripts/lib/lane_verdicts.py`, the
manifest of verdicts by key) is the one every lane is judged into:

- **Who.** A unit with a red on record at any key (`suspects`). One that passes at its key now was
  repaired or fails now and then, and only more runs at one key tell which. The set is read from
  the record, so no list of candidates is kept by hand; a unit leaves it when its last red ages out
  (`KEEP_DAYS`).
- **How often.** Every night, at a key it already passed at. A unit with no red on record is drawn on
  a share of the nights, as the audit always drew it.
- **What is kept.** How many runs passed and failed at each key (`runs`). A key that holds both is
  flaky whichever came last, and is never reused as a pass; its plan says how many of its runs
  failed.

One night is one more run of each candidate, so a rare failure takes as many nights as its rate
asks for, and a landing that moves the key starts the count again. A run that was cancelled at a
key held as a pass drops that key and its count. Quarantine (`deploy/quarantine.json`) and its
release (60 stress runs, two green promotions) stay as RFC 0001 defines them.

### 5.4 System-layer rules (F5)

Which modules may reach the host is where they are: `docs/design/system-test-place.md` says the
place, what a file there may do, and where each kind of module left goes. What a test on the host may
do is this rule. A test on the host waits for an event through one function, `until` of
`crates/wz-host-test-support/src/stall.rs`: it returns what came, and has no bound. While it waits
it says for what and where; a run whose event never comes is ended by whoever runs it, with no
verdict. It hands back no time and no "it did not come", so a test that waits through it alone has
no verdict a loaded host can change.

A wait can be the subject itself: a sleep or a timed park is to last at least what it asked. That end
of its length is the one no load moves, so the same file has one more function, `lasted_at_least`: it
runs the wait once and refuses one that ended sooner, with no upper end, no second run and no time
handed back. Only this workspace's own sleeps and timed waits (`wz_host_sync`) are no site within
it. The same timed waits are none in a scenario the model's checker runs: they wait on the model's
clock there, which moves only as every thread of the run sleeps. That a wait is
not longer than it asked by a rounding (up to a millisecond, or to a tick of the system's timer) is
judged with no clock, on the value the wait is handed to the system as.

Why one function and not a list of refused deadlines: a list is evaded by the next shape (the
deadline in a variable, the wait in a helper, the answer of a bounded wait kept and asserted
later), and each evasion is found by a red. With one function allowed, every other read of the
clock, sleep and bound is a site whatever its answer is used for, so there is no shape to find.

`tools/wz-verify/wz-verify/src/gates/host_test_rule_gate.rs` holds it, on the syntax tree of every
test module (a macro's arguments parsed too) and of the test-support crates. Its rules: `verdict`
(a deadline or a bounded wait asserted or branched on), `clock`, `sleep`, `wait` (a bounded wait
whose answer is not the verdict), `helper` (a call of a helper that keeps a deadline of its own),
`log` (a process read as ready from its output), `port` (written down outside a network of the
test's own; one a test looks for in a printed text opens nothing and is no site), `free-port` (picked, let go, bound again), `order` (the order of two threads read as
the answer), `unmodeled` (a lock, a condition variable, a barrier or a channel of `std::sync` where
the model checker searches). A bench's clock is its subject and no site.

The checker runs one thread at a time and gives another the turn at the points it knows. A take of
a `std::sync` lock is none, so a search passes the orders around it untried, and a thread that waits
on one holds the only turn. The rule `unmodeled` reads two places: the test code of a file that names
`wz_host_sync::model`, which is under it from the day it does, and the hooks a `cfg` of `test` puts
into a product file of a crate the checker can be built into, which every searched test runs
through. What `cfg(not(feature = "model"))` holds no search reaches. A lock in another file that a
searched test calls into is not seen.

How many sites there are is no table's: the count is the code's, and a second record of it would
make two changes that each take sites out contradict each other's rows. Where a change lands, the
gate counts two trees with one reader, this one and the commit it left main at, and refuses
a crate that has more sites of a rule than before, naming the modules that grew. Fewer or as many
pass, a module that moves within its crate is no new site, and a crate made later starts at none.
Main's tip is named to it (`--base`) by who asks: the push hook as origin gives it, the check
before a submission as it merges onto it. It reads no `origin/main` of the clone's own, which is as
old as the clone's last fetch and lays on one item what others landed before it; and a clone in
which git has no such commit fails the gate, which says so. The two trees take 29 s in
the test profile on a build host where one took 16: a file both hold alike is parsed once. In a
crate's `tests/system/` it refuses any site, whatever the tree before had; that is all a lane asks
of it, with no base, so its verdict there is the tree's alone.
`--census` prints by crate the modules owed a move and those in the place, with the sites of each
rule: what is left to move, and where. This gate is the only one that counts them: the layer gate says which modules
reach the host, and no line.

What it does not see: it has no types and follows no value out of its function, so a clock handed
in as an argument passes; and so does a claim that something came
at once, which a wait with no bound does not test: the test reads the event that says so, and that
part of the rule is the review's.

## 6. Stages

| Stage | Work | State |
|---|---|---|
| F0 | this document | landed |
| F1 | the layer gate over every crate and shared state; 267 rows taken by census, each pending row naming its seam; three pico C ABI peer tests moved to the simulated world through a shared world helper (`tests/support/program_streams.rs`: a listening and a dialling session), so the other host-loopback pending rows of that crate can follow | landed |
| F2 | retire pending rows crate by crate, the most-reached seams first: the pico and C ABI peer tests onto the program's world, the cooperative engine's remaining stand-in tests onto its simulation, the cross-thread units under wz-host-sync's model checker. In order: the pico rows (host primitives made system rows; the reply channel's waits and the session's time under the model; the session wait loops onto the world), then wz-session-core and wz-runtime-coop (done: no pending row is left), wz-capi-coop and wz-capi-c; wz-runtime-tokio's rows leave with that engine | in progress |
| F2a | atomics in the model checker (3.2): wz-host-sync's atomic types (`atomic.rs`), a switch point and a memory-order model in `model` held by the C11 litmus tests (`tests/model_atomics.rs`), taken by the atomic protocols under test: the pico sample marshal's views first, its two-thread test searched under `check` in place of 64 raced runs | first step done, with the fences and atomic pointers a seqlock needs; wz-session-core's `model` gives its lock-free words (`atomic.rs`: the write filters' verdicts and prepared puts, the rows' call latches) the checker's, and wz-runtime-coop's `model` its places, handles, facts and section; the other protocols of atomics alone follow as their rows come up |
| F3 | a seed injected into every simulated world; the nightly Rust determinism lane (5.2). First step: `WZ_SIM_SEEDS` in the cooperative engine's simulation and Layer C1det; the rest is listed at the end of 5.2 | first step done |
| F4 | repeated runs at one digest feeding the flaky standing (5.3) | with F3 |
| F5 | the system-layer rules gate (5.4), on top of the test environment lane's network fixtures | the gate is in; its sites fall as each crate's modules move |
| F6 | readiness by socket activation for zenohd, QEMU and the demo binaries, which ends the `log` rows and most `free-port` rows | after F5 |

Overlapping lanes: the test environment lane (its network steps: a namespace per test, the
multicast loopback, the raw Ethernet pair, the multicast gate) is F5's foundation and is not
duplicated here; the incremental verification lane's C0det is 5.2's Python half, and F3 reuses its
form.
