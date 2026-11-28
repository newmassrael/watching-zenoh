# Deterministic tests: a flake the test cannot express

Status: design note, 2026-11-27. It states the cause of the flake that started it, the census of
where tests touch nondeterminism, the target structure, the layer rule and the gate that holds
it, and the order of the migration. Built: the simulated world and the step tests on it, the gate
of section 5 with its first table, and the moves of `tests::ticker`, `tests::program_clock` and
`tests::runtime_tables` (section 8); the rest is the plan. Like the other notes under `docs/`, the atomic store does not
parse it.

The owner's instruction: a flake is to be made impossible by the structure of the test, not
lowered by retries, longer timeouts or settling sleeps. A unit test is a function of its script
and its seed. A run that fails fails on every run with that seed, and the seed is in the message.

## 1. What the step test found

`tests::step::a_session_without_its_read_task_round_trips_by_its_steps_alone` failed 3 to 4 runs
in 10 on main, in the build form of the `WZ_COOP_VALUE_LOCKS=off` lane (`wz_round`, with `listen`
and `group`). It ran over the host's UDP loopback against the router stand-in on a thread of
its own, waited on the wall clock (five seconds) and used a 100 ms sleep as its CONTROL.

### The path

A step bounded at nothing, `SessionDrive::step_once(engine, 0)`:

1. `CoopEngine::read_within` (`crates/wz-capi-coop/src/engine.rs:12251`, the round's form) asks
   `Core::idle_wait(0)` (`engine.rs:6230`). The bound is `idle_wait_ms.min(most_ms)`, zero, so
   it returns `IdleWait::None` before any wait is made (`engine.rs:6286`).
2. `step_after` (`engine.rs:9706`) hands that to `LinkSupervisor::waited`
   (`crates/wz-runtime-coop/src/faces.rs:2984`), which tells each link what a wait found only for
   `IdleWait::Input`: after a step that made no wait, no link is told anything.
3. In a build with `listen` or `group`, each link of the round sits behind a `RoundGate`
   (`crates/wz-capi-coop/src/round.rs:222`) that keeps what it knows of the link's stack
   (`Stack`, `round.rs:235`). A read that finds nothing turns `Look` into `Quiet`
   (`gave_nothing`, `round.rs:310`), and a step passes over a `Quiet` link that holds nothing
   (`passes_over`, `round.rs:303`; `try_recv`, `round.rs:360`).
4. Only two things make a `Quiet` link `Look` again: a wait that found its handle ready
   (`faces.rs:2993`) and a move of the links (`links_moved`, `faces.rs:3016`, called by
   `poll_links`, `engine.rs:5242`). `poll_links` runs from `move_links` (`engine.rs:5094`)
   only when the bookkeeping is owed (`engine.rs:9626`) and the links are not settled; an up
   link with no replay turn due settles at `u64::MAX` (`links_settle`, `engine.rs:5121`), and a
   settled session owes no bookkeeping until a count it follows moves.

So once the links have settled and one step bounded at nothing found the link empty, no step
bounded at nothing reads that link again: what arrives after is passed over for as long as the
program steps that way. A read task, or any step with a bound above zero, waits, and the wait
re-arms the gate; that is why the lease test (bound 10) and the two-thread test (bound 5) were
never seen to fail, and why the direct read (`not(wz_round)`) and a round without `listen` and
`group` (whose gate keeps no `Stack`) are not affected.

### The race in the test

The open returns with the link `Look` (its last move). The first step after the declaration reads
the empty link (`Quiet`), then runs the bookkeeping a new ledger owes (`ledger.rs`,
`Ledger::new`), which moves and settles the links (`Look`). If the stand-in's thread counted the
declaration before the test thread's second step, the loop ends with the link `Look` and the push
is read: green. If the stand-in had not, the second step reads the empty link (`Quiet`), nothing
moves the links again, and the push waits unread until the five seconds end: red, "timed out
waiting for the push". The window is one step of the test thread against the stand-in thread's
schedule, which the lane's parallel tests widen.

This is a defect of the engine, not of the test: a program that drives its session with steps
bounded at nothing (a cooperative main loop that never blocks) stops receiving in that build form.

### How the main session confirms it (bx, 50 runs each)

All on main's tree, in the lane's form (`WZ_COOP_VALUE_LOCKS=off`, features
`app-transport,group,listen,liveliness,local-subscriber,query,queryable`), filter
`tests::step::a_session_without_its_read_task_round_trips_by_its_steps_alone`, unless stated:

| Run | Change to the old test | Expected |
|---|---|---|
| A | none | about a third red, every red "timed out waiting for the push" |
| B | the push's wait bounded at 1 ms (`steps_until(&engine, 1, "the push", ..)`) | 0 red: the wait re-arms the gate |
| C | `for _ in 0..4 { SessionDrive::step_once(&*engine, 0).unwrap(); }` before `router.send(Command::Push(..))` | 50 red: the gate is `Quiet` before the push on every run |
| D | none, default features (value locks, no round) | 0 red |

The same mechanism is one deterministic test,
`tests::step::a_step_bounded_at_nothing_reads_what_came_after_a_step_found_nothing`: red on its
first run in the round's form with `listen` or `group` without the fix below, and run in every
form.

The same holds for a port a session listens on, in either form: once a wait has named the port
(the open's own wait does, for a session that dials as well), the port is asked for a connection
only after a wait found it ready (`LinkSupervisor::accept_at`), so a program that steps only
bounded at nothing never asks it again.

### The fix

A wait of no time is still a wait: bounded at nothing, a read waits for no input, but it still
looks at the links and ports, and what the look finds ready is told to them as any wait's is.

- `LinkSupervisor::idle_wait` (`crates/wz-runtime-coop/src/faces.rs`) makes a wait bounded at
  nothing `IdleWait::Input { on, ms: 0 }` over the same entries, one poll of no time whatever
  their count; with nothing to wait on it is `IdleWait::None`, as before.
- `Core::idle_wait` (`crates/wz-capi-coop/src/engine.rs`) hands a bound of nothing on where a
  step reads only what a wait found ready: `listen` (the ports), and `group` in the round's
  form (the gate). Elsewhere a step reads every link and group as it is, and the read makes no
  wait, as before. A group's burst (`group_took`) still makes none: the move that ends it has
  each link read again.

Only a wait bounded at nothing changes. A read whose bound is above nothing (the read task's
wait, the arm the receive measurements wait in) takes the same path as before, and a read that
finds input held makes no wait before the bound is looked at, as before.

### What the lane's form found next

Run in the lane's form with the fix, the three step tests that receive a push from the stand-in
(the round trip, the lease, and the step bounded at nothing) were red on every run, whatever the
bound of their steps (the lease test steps bounded at 10 ms). The cause was the simulated world,
not the engine. The round's form reads a record's parts only where its link lent them (`place` in
`wz_session_core::round`, which keeps no area to copy a part into), and the first simulated ends
copied each datagram out of the network and let the copy go, so every sample with a payload was
refused there. Every link the engine opens on a host lends its datagram from a buffer of its own
until its next receive (`lends_until_next_receive`: the UDP, stream and serial drivers) and keeps
one its session stopped in (`keeps_input`); the simulated ends now do the same (section 3).

The engine's part holds as above: in the lane's form a step bounded at nothing makes a look of no
time (no early return under `listen`, nor under `group` in the round's form), and what the look
finds reaches each link's gate (`LinkSupervisor::waited`, `FaceSession::input_seen`,
`RoundGate::input_seen`). A group's burst (`group_took`) still makes no look; the bookkeeping,
owed at every step while the session holds a group (`links_settle`), moves the links once the
burst ends.

## 2. Census: where tests reach nondeterminism

Counted on origin/main `a9126d3242`, over the tracked `.rs` files whose path is a test's (a
`tests/` directory, `tests.rs`, `*_tests.rs`, `benches/`): 871 files, 826 in the crates below.
Each figure is the number of lines that match (`git grep -c -E`):

- clock: `Instant::now|SystemTime|thread::sleep|tokio::time::sleep|PosixClock`
- socket: `TcpListener|TcpStream|UdpSocket|PosixLinks|host_links\(|PosixTcpDial|\.bind\(|tokio::net::`
- thread: `thread::spawn|thread::Builder|tokio::spawn|spawn_blocking|#\[tokio::test`
- random: `rand::|thread_rng|getrandom|OsRng|PosixEntropy`
- process: `Command::new|process::Command`

| Crate | Test files | Files that match | Clock | Socket | Thread | Random | Process |
|---|---|---|---|---|---|---|---|
| `wz-integration-tests` | 342 | 291 | 648 | 191 | 143 | 0 | 757 |
| `wz-runtime-tokio` | 133 | 107 | 238 | 245 | 533 | 0 | 0 |
| `wz-capi-coop` | 48 | 37 | 345 | 142 | 26 | 62 | 0 |
| `wz-capi-pico` | 84 | 55 | 357 | 19 | 45 | 7 | 3 |
| `wz-capi-c` | 44 | 39 | 309 | 25 | 13 | 0 | 8 |
| `wz-ap-demo` | 23 | 21 | 70 | 5 | 16 | 0 | 29 |
| `wz-tls-mbedtls` | 10 | 9 | 29 | 65 | 6 | 2 | 2 |
| `wz-analyze` | 1 | 1 | 0 | 0 | 0 | 0 | 96 |
| `wz-replay` | 4 | 2 | 0 | 5 | 3 | 0 | 24 |
| `wz-capture` | 48 | 5 | 5 | 26 | 0 | 0 | 0 |
| `wz-capi-core` | 1 | 1 | 23 | 0 | 2 | 0 | 0 |
| `wz-rest` | 3 | 3 | 5 | 12 | 6 | 0 | 0 |
| `wz-link-lwip` | 2 | 2 | 0 | 12 | 1 | 0 | 0 |
| `wz-session-lwip` | 22 | 5 | 0 | 11 | 1 | 0 | 0 |
| `wz-session-core` | 32 | 6 | 1 | 4 | 2 | 0 | 3 |
| `wz-runtime-coop` | 5 | 1 | 0 | 7 | 0 | 0 | 0 |
| `wz-codegen-build` | 2 | 1 | 2 | 0 | 0 | 0 | 4 |
| `wz-host-net` | 2 | 1 | 3 | 3 | 0 | 0 | 0 |
| `wz-host-interop-tests` | 2 | 2 | 0 | 0 | 0 | 0 | 4 |
| `wz-capi-dissect` | 9 | 3 | 1 | 2 | 0 | 0 | 0 |
| `wz-zenoh-keyexpr` | 3 | 2 | 0 | 0 | 0 | 2 | 0 |
| `wz-ext-pubsub` | 6 | 1 | 0 | 0 | 1 | 0 | 0 |
| total | 826 | 595 | 2036 | 774 | 798 | 73 | 930 |

In `wz-capi-coop` the host's sockets are mostly behind the router stand-in of `tests.rs`
(`Router::start*`, `open(&router)`), which the socket column does not see: 31 of its 44 test
modules (`src/tests.rs` and `src/tests/*.rs`) start it, 307 starts in all. Per module, clock / socket / thread / random:

| Module (`crates/wz-capi-coop/src/`) | Clock | Socket | Thread | Random |
|---|---|---|---|---|
| `tests.rs` | 42 | 29 | 4 | 16 |
| `scout/tests.rs` | 28 | 15 | 1 | 0 |
| `tests/listen.rs` | 25 | 9 | 3 | 0 |
| `crates/wz-capi-coop/tests/tls_provider.rs` | 18 | 8 | 2 | 0 |
| `tests/dial_in_flight.rs` | 18 | 9 | 0 | 4 |
| `tests/group.rs` | 23 | 0 | 3 | 4 |
| `tests/arena.rs` | 11 | 14 | 0 | 5 |
| `tests/redial_heap.rs` | 11 | 12 | 0 | 7 |
| `tests/congestion.rs` | 18 | 0 | 2 | 0 |
| `tests/tx_pool.rs` | 14 | 5 | 1 | 2 |
| `tests/runtime_tables.rs` | 16 | 0 | 0 | 0 |
| `tests/host_group.rs` | 6 | 8 | 0 | 2 |
| `tests/direct_receive.rs` | 13 | 0 | 0 | 0 |
| `tests/one_thread.rs` | 6 | 6 | 1 | 2 |
| `crates/wz-capi-coop/tests/tls_sessions.rs` | 9 | 3 | 1 | 0 |
| `tests/program_clock.rs` | 8 | 4 | 0 | 2 |
| `tests/redial_wait.rs` | 4 | 7 | 0 | 2 |
| `tests/step.rs` | 9 | 0 | 1 | 0 |
| `tests/group_congested.rs` | 8 | 0 | 1 | 2 |
| `tests/queryable.rs` | 8 | 0 | 0 | 0 |
| `tests/ticker.rs` | 8 | 0 | 0 | 0 |
| `tests/local_query.rs` | 5 | 0 | 2 | 0 |
| `tests/replay.rs` | 5 | 2 | 0 | 2 |
| `crates/wz-capi-coop/tests/engine_rows.rs` | 3 | 4 | 0 | 2 |
| `tests/local.rs` | 2 | 0 | 4 | 0 |
| `tests/get.rs` | 4 | 0 | 0 | 0 |
| `tests/region.rs` | 2 | 2 | 0 | 2 |
| `tests/shared_key_ids.rs` | 2 | 2 | 0 | 2 |
| `tests/timestamps.rs` | 2 | 2 | 0 | 2 |
| `tests/decl_watch.rs` | 3 | 0 | 0 | 0 |
| `tests/direct_runtime.rs` | 3 | 0 | 0 | 0 |
| `tests/group_stack.rs` | 3 | 0 | 0 | 2 |
| `tests/advanced.rs` | 2 | 0 | 0 | 0 |
| `tests/app_listen.rs` | 2 | 0 | 0 | 2 |
| `tests/face_table.rs` | 2 | 0 | 0 | 0 |
| `tests/one_face.rs` | 1 | 1 | 0 | 0 |
| `tests/snapshot.rs` | 1 | 0 | 0 | 0 |

What the count does not see, to be audited per crate as it migrates:

- inline `#[cfg(test)] mod tests` inside product files (counted nowhere above);
- the iteration order of a hash map with a random hasher (`wz-session-core` names `HashMap` or
  `HashSet` in 35 files: each is either a fixed hasher or a map whose order no output reads);
- the engine's own real sleeps (`sleep_ms` of an `IdleWait::Sleep`), which cost wall time and
  decide nothing in the simulated world, since its clock does not move with them.

## 3. Target structure: the simulated world

The engine is already generic over everything a test needs to own: `CoopEngine<L, C>` over any
`SessionLinks<LinkCount>` and any `ClockSource` (`tests::tx_pool` opens
`CoopEngine<SlowLinks, PosixClock>`; `tests::program_clock` a clock the test sets), its entropy is
a parameter of the open, and its waits are the stack's (`SessionLinks::waits`, `LinkWaits`).
`crates/wz-capi-coop/src/tests/sim.rs` puts one world behind those seams:

- **Network**: an in-memory network of datagram ends (`Net`, `SimEnd`, `SimLinks`), keyed by
  address and port, with the peer binding of a real datagram link
  (`wz_session_core::datagram_peer`) and the outbound slots a lend-only session needs. A
  datagram for an end nobody bound is lost, as UDP loses it. An end receives as the host's
  datagram link does: it lends each datagram from a buffer of its own, where the datagram lies
  until the end's next receive, and lends one its session asked it to keep again
  (`lends_until_next_receive`, `keeps_input`).
- **Waits**: the session's ends are waited on by their owner (`input_wait`), as the host's links
  the engine opens are (`waited_by_owner`). A wait (`SimWaits`) takes no time: it turns the world,
  then finds ready exactly the ends that hold a datagram.
- **Clock**: `SetClock`, which moves only when the test moves it (`Sim::advance_ms`); the session
  and the stand-in read the same one.
- **Entropy**: drawn from the test's seed (splitmix64), a second stream for the stand-in.
- **Peer**: the router stand-in (`StandIn`) is a plain acceptor session on a local set of the
  test's own thread. It runs when the session waits, or when the test turns the world
  (`Sim::turn`); a turn passes its local set until eight passes in a row move nothing.
- **Guards**: counts, never time. A wait for an outcome makes 4,096 steps at most, a turn 1,024
  passes, and 100,000 waits in a row on a world that never moved fail the test: a script that
  never brings its outcome about fails rather than hangs.

So the order of everything is the script's: the session sends, the stand-in reads only when the
session waits or the test turns, and nothing arrives between two calls the test makes unless one
of them moved the world. The test reads the world directly where the host test had to sleep: the
round trip's CONTROL now asserts that the push waits at the session's end before it asserts that
nothing was handed out, where the old 100 ms sleep proved nothing on a run in which the push had
not landed yet.

**A seam must model what the engine relies on.** `wz_session_mcu::memory` already has an in-memory
network, and it was the first candidate. It serves one count kind (`SessionLinks<OneTask>`, while
the default build counts a link's handles per face) and its ends name no owner wait, so the
gate of section 1 never runs over it: a harness on it would have passed the very defect this note
found. The simulated ends give the owner's wait because the host's links the engine opens do.
The same holds for the receive: the round's form reads a record's parts where its link lent them,
and ends that handed out a copy had every pushed sample refused in that form (section 1, "What
the lane's form found next").
`tests::sim::an_end_lends_what_it_received_where_it_lies_until_its_next_receive` holds the ends
to the host link's lend.

**Seeds.** Today the seed decides the entropy, so cookies and nonces are the seed's. The next
step gives it the schedule: how many steps a wait makes before the world turns, which stand-in
turns first, the order of the datagrams queued at one end, a datagram dropped. A test then runs a
fixed list of seeds, every one a function of itself, and the failing seed is in the message. A
seeded schedule is what reaches the interleaving of section 1 without a second thread.

**What the world does not cover**: the host's sockets and their buffers, the scheduling of
threads the engine starts, the wall clock, and other implementations of the protocol. Those are
the system layer's.

## 4. The layer rule

**Unit layer** (the default for a module): runs in the simulated world. It names none of

- the wall clock: `Instant::now`, `SystemTime`, `thread::sleep`, `PosixClock`;
- the host's sockets: `UdpSocket`, `TcpListener`, `TcpStream`, `PosixLinks`, `host_links(`,
  `PosixTcpDial`, and the host stand-in `Router::start`;
- threads of its own: `thread::spawn`, `thread::Builder` (a thread the subject starts itself,
  such as `start_read_task`, is the subject's and not the test's);
- the host's randomness: `PosixEntropy`, `rand::`, `OsRng`, `getrandom`;
- processes: `Command::new`.

**System layer**: a module that needs one of those (real I/O, the host's scheduler, another
implementation of the protocol) is declared, with the reason, in the gate's table. Within it:

- **Register before arrival.** Wait for the event that makes the next step valid (the
  declaration seen, the token held, the interest answered) before sending what depends on it.
  Most of the flake history of this tree was a step taken before its precondition had arrived.
- **No fixed tolerance on two reads of a clock.** Bracket the event (`before <= sample <= after`).
- **No sleep-then-assert-absence.** Assert what is waiting (the sim's `waiting_for_the_session`),
  or wait for an acknowledgement, and only then assert that nothing was delivered.
- **A deadline is a stall guard only**, named as one (`STALL` in `tests::step_host`), and no
  outcome is judged by whether it came before it.

## 5. The gate

`scripts/lib/deterministic_test_layer_gate.py`, `--check`, `--selftest` and `--rows`, Python 3.10
at the lowest, a text read with no build:

- **Population**, derived: every tracked `.rs` file of a covered crate whose path is a test's (a
  `tests/` or `benches/` directory, a file named `tests.rs` or `*_tests.rs`). The covered crates
  are derived, not listed: every crate with a tracked manifest below `crates/` that declares a
  `[package]`, and a file belongs to the deepest of them whose directory holds it. Each file is
  read with its comments and the bodies of its literals blanked
  (`scripts/lib/rust_comments.py`).
- **Place**, derived: the target a module is compiled into and its path from that target's
  root. Each target (`src/lib.rs`, `src/main.rs`, `src/bin/*`, each `tests/*`, `benches/*` and
  `examples/*`, and every target path a manifest names) is walked from its root through the
  `mod name;` declarations of its files by the compiler's rule: a `#[path]` from the declaring
  file's directory, the children of a root or a `mod.rs` in its own directory and those of any
  other file in the directory of its name, an inline module adding its name. So a file of
  `tests/it/files/` is `crate::files::..` of the `tests/it` target, a support module two test
  targets declare is a module of each, and one a `#[path]` brings from another crate (the TLS
  helpers of `wz-tls-mbedtls`) is the module of the target that declares it. A test file no walk
  reaches is placed by its path, where the compiler would look for it.
- **Reach**, derived: a module reaches a source when its text names one of the source's needles
  (section 4), or when it takes from another module of the population placed in the same target
  an item that reaches it: a `use` of a `crate::`, `super::` or `self::` path, or of a path
  that starts at a file module it declares (`mod common; use common::..`), or such a path in its
  code (a `super`, a `self` or a declared module's name inside an inline module stays in its
  file). An item's text is its definition and, for a type, every impl block of that type in its
  file; an item reaches what its text names, what the items of its own module it names reach,
  and what its module's imports it names reach, to a fixed point. The read through imports is
  load-bearing: `tests::admission_heap` names no source and opens its sessions on the host's
  links through the test root's `open_with`, and a read of what a module names alone put it in
  the unit layer.
- **Table**: `docs/deterministic-tests/system-layer.tsv`, a header and one row per system-layer
  module: path, kind (`pending`: owed a move to the simulated world; `system`: the host is its
  subject), the sources it reaches (`clock`, `socket`, `thread`, `random`, `process`), the
  reason.
- **Findings**: a module that reaches a source and has no row; a row for a path that is not a
  tracked test module of a covered crate, or a second row; a kind, a source list or a reason that
  does not read; a row that declares a source its module no longer reaches (the row is stale:
  the module moved, and the source or the row goes) or that leaves out one it reaches; a
  population of zero modules or a table read as empty (the gate lost its subject). A line that
  does not read as a row is a finding, never dropped.
- **Ratchet**: the first table listed every module of `wz-capi-coop` that reached a source the
  day it was written (47 rows of 50 modules: 40 `pending`, 7 `system`). Every crate is covered
  since 2026-11-28, and the table took that day a row for each module of the other crates that
  reached a source (`--rows`: kind `system` in the interoperation suites `wz-integration-tests`
  and `wz-host-interop-tests`, `pending` elsewhere, the census as the reason), so the gate is
  green on the day each crate joined and every migration deletes a row. A crate made later is
  covered from its first file, with no census of its own. A row is never added for a module that
  is unit-layer today; that rule is the review's: the gate cannot tell a new system-layer module
  from a unit module that went back to the host. The census rows of `wz-capi-pico` were reviewed
  the day they landed: 15 are `system` (a raw host stream, a child process, a tty pair, threads at
  once or under load), the other 40 `pending`, each with what it reaches as its reason.
- **Census**: `--rows` prints to stdout, and writes nothing, a row for each module of the tree
  that reaches a source and has no row, in the table's form; the table is changed by a commit
  that adds what it printed.
- **Wiring**, beside the census coverage gate: the pre-push list (`.githooks/pre-push`, after
  `"logic_census_coverage_gate.py --check"`), and in Layer C0 of `scripts/run-ci.sh` the two legs
  `deterministic_test_layer_gate.selftest` and `deterministic_test_layer_gate`, the second
  `--after` the first.
- **Selftest**: a fixture tree whose modules each hold one way to reach a source: a needle named
  directly, an item imported from the test root, an item of the root that names another, a type
  whose impl block names one, `super::super` from an inline module, a path in code; and, held
  to reach nothing, a glob inside an inline module, a needle only in a comment or a string, and
  the CONTROL, an import from the root of an item that reaches nothing. Against a table that
  declares them it is green; a module with its row taken out, a row for a missing file, a row
  with no reason, a stale source, a row for a module that reaches nothing, a source left out, an
  unknown kind or source, a row of three cells and a wrong header are each a finding; an empty
  population and a table of no row are each refused. A second tree holds the other layouts: a
  `tests/it` target whose files take a `crate::` item of a `#[path]` module and a `super::`
  item of a sibling, test targets that share a declared `common` module by `use` and by a path
  in code, a `#[path]` into another crate, and under `src/` a `tests.rs` with a child, a
  `#[path]` test file and a file an inline module declares; each is placed where the compiler
  puts it and reaches what it takes, the CONTROLs (an item that reaches nothing, a root that
  only declares) reach nothing, and the census gives the interoperation suites kind `system`,
  another crate `pending`, and no row to a module with one or that reaches nothing.

What the gate does not see, by its construction: a source reached through a macro, a re-export,
an impl block in another file than its type, or a product item; a module an `include!` brings or
a `path` a `cfg_attr` gives is not walked; an inline `#[cfg(test)] mod tests` inside a product
file is outside the population (section 2); and a `cfg` is not read, so a source under a `cfg`
no lane builds still counts.

## 6. Migration order

1. **`tests::step`**: the flake above. The two-thread test stays on the host
   (`tests::step_host`, system layer). Done.
2. **The modules whose waits are the wall clock's** and whose verdict is a deadline:
   `tests::program_clock` (its CONTROL is a lease on the wall clock), `tests::redial_wait`,
   `tests::dial_in_flight`, `tests::listen`, `tests::congestion`, `tests::direct_receive`,
   `tests::runtime_tables`, `tests::ticker`, `tests::queryable`, then every module that starts
   the host stand-in, the most starts first (`tests::direct_receive`, `tests::entity_tables`,
   `tests::arena`, `tests::get`, `tests::faces`, `tests::held_keys`, ...). The stand-in's
   commands (`Command`) move to the simulated stand-in as each module needs them.

   Moved: `tests::ticker`, `tests::program_clock` and `tests::runtime_tables` (section 8),
   each in a commit that deletes its row of the table. They needed nothing of the world beyond
   what the step tests use. The next modules each need the world to grow first, in
   `tests::sim`:

   | Module | What the world needs first |
   |---|---|
   | `tests::redial_wait`, `tests::dial_in_flight` | the session opened over links that wrap the simulated ones (a dial refused, or answered, a while of the session's clock later), and the steps of `Sim` taking an engine of such links on its clock |
   | `tests::queryable`, `tests::direct_receive`, `tests::get` | the host stand-in's commands on `StandIn`: a query and its replies, a batch of pushes, a declaration, a close |
   | `tests::listen`, `tests::one_face` | a peer that dials the session's port in the world, and ends the test holds of its own |
   | `tests::congestion` | a link whose room the test withholds and gives back |
   | `wz-capi-pico` `connectivity::history_tests` (`an_arrival_held_untold_at_a_declare_is_told_once`, `a_departure_held_untold_at_a_declare_is_told_after_its_arrival`, `a_history_is_one_state_whatever_changes_while_it_is_read`, `a_history_callback_that_reads_the_transports_completes`) | a twin of the world behind the pico ABI: `z_open` of the listening session and of the client sessions that dial it over simulated ends in place of the loopback (`listening_on_loopback`), each stepped from the test's thread rather than by its read task, so a verdict waits on steps counted and not on the wall clock; the K3 test's declaring thread is its subject (a history callback that reads the session from the thread that declares) and stays a thread of the test. Until the twin is built the four stay system layer under section 4's rules: each wait is for a state the step before brought about, `STALL` a stall guard alone, and every verdict is read off an event that proves its change was handed out. Outside the gate's population (an inline module of a product file, in a crate the gate does not cover yet), so this row, not `system-layer.tsv`, records what is owed |

   Twenty-six of the `pending` modules take the test root's `open`, `open_with` or `until`
   (the table names what each takes): a simulated pair of those helpers moves the ones among them
   that need no more of the stand-in than a push, a freeze and its tables, the rest once the
   stand-in's commands they send are in the world.
3. **System layer by nature**, kept there and brought to the rules of section 4: the slow-reader
   pool test (`tests::tx_pool`, the kernel's stream buffers are its subject), the host's groups
   (`tests::host_group`), the TLS provider and sessions (`tests/tls_provider.rs`,
   `tests/tls_sessions.rs`), `scout/tests.rs`, the two-thread step test, the test root while
   any module needs its host stand-in, and outside this crate the interoperation suites
   (`wz-integration-tests`, `wz-runtime-tokio`'s end-to-end tests), whose past flakes were each
   a step taken before its precondition arrived. These are the table's `system` rows.
4. **The gate** of section 5, with its ratchet table. Done.

Each migration changes test code only (`#[cfg(test)]` modules, `tests/` targets, this note, the
table and `docs/zenoh-logic-as-sce-kinds/files.md`): no byte of the shipped text and no
instruction count moves. `git diff --stat` of each step names no file outside those, and the
size and instruction lanes read the same as on its base.

## 7. What the migrated step tests keep

| What the original held | Original (host, `tests::step` on main) | Now | The line whose change turns it red |
|---|---|---|---|
| The open starts no read task | `read_task_is_running` after the open | same, in the world | an open that starts the read task |
| A round trip by the program's steps alone, each bounded at nothing | `steps_until(.., 0, ..)` against the stand-in thread, five seconds | `Sim::steps_until(.., 0, ..)`: a step, then a turn, 4,096 steps at most | a delivery or a send that needs a read task |
| Nothing is handed out between two steps | 100 ms sleep, then `received == 0` | the push asserted waiting at the session's end, then `received == 0` | a delivery made outside a step |
| A step bounded at nothing waits for no input | at least 60 steps in 600 ms of the wall clock (`threads`) | every wait a step bounded at nothing asks is bounded at 0 (round trip, every build; and the `threads` test) | a step that waits past its bound |
| A read of no bound waits up to the config's 100 ms (CONTROL) | at most 8 reads in 600 ms | the read asks a wait bounded at 100 ms | a read that does not wait for the config's bound |
| A lease that runs out between steps is kept by the steps, and the session dials again | lease 600 ms on the wall clock, frozen stand-in thread, restarted on its port | lease 600 ms on the test's clock, moved 10 ms a step; frozen stand-in let go of and made again at its address | a lease kept by anything but the steps; a session that ends with its link |
| What the session holds is declared again over the new link, and the new link carries the push | `declares >= 1`, `received == 1` | same | a redial that declares nothing |
| A step is refused while the read task runs, and as closed after the close | `threads` test | same, in the world | a step beside a running read task |
| A step of a closed session is refused, one thread too | test of every build | same | a closed session that steps |
| Two steps at once hand each sample out once | host test | unchanged, moved to `tests::step_host` (system layer: two threads of the host) | a sample handed twice or lost |
| (new) A step bounded at nothing reads what came after a step found nothing | not tested: it was the flake | `a_step_bounded_at_nothing_reads_what_came_after_a_step_found_nothing`, in every form (the fix of section 1) | a step that passes over a link its last read found empty |

## 8. What the moved modules keep

| Module | What the original held | Original (host) | Now (simulated world) | The line whose change turns it red |
|---|---|---|---|---|
| `tests::ticker` | A job does not run before its time, nor without a step | 80 ms sleep with no step, then a step; its run no sooner than 60 ms of the wall clock | a read at 59 ms runs nothing; the clock at 119 ms with no step runs nothing (CONTROL); the next read runs it once | a job run by anything but a step, or before `due_ms <= now_ms` |
| `tests::ticker` | A read with no job due takes the lock twice; a due run adds two | takes counted right after the open | counted once the session rests (no datagram waits, links settled) | a step that takes the jobs' lock with nothing due |
| `tests::ticker` | Runs are a period apart, counted from the last run's end | wall-clock gaps of at least 25 ms | gaps of the session's clock, read by a counter the test moves with it, of at least 25 ms, the first at 25 ms or later | a job run again inside its period (a run to catch up) |
| `tests::ticker` | A job that answers `false` ends; a stopped job runs no more | wall-clock loops | the clock moved 1 ms a step; CONTROL: a job beside the stopped one runs in the same steps | a job rearmed after `false` or after its stop |
| `tests::ticker` | A job may publish on its session | stand-in thread hears the tick | the stand-in hears it at its turn | a job run under the session's lock (its publish waits on it) |
| `tests::ticker` | A slow job runs once a step | a 10 ms sleep inside the job | the job moves the clock 10 ms itself | a step that runs a job again to catch up |
| `tests::program_clock` | A lease runs on the clock the session was opened with | reads for 1.6 s of the wall clock, the program's clock still | 64 reads, the clock still: the stand-in is still the peer; then the clock past the lease ends the session | a lease read against anything but the session's clock, or a read counted as time |
| `tests::program_clock` | CONTROL: an expiry is seen when there is one | the same session on `PosixClock` | the same session on the running clock ends, and not inside its lease | a session that outlives, or ends inside, its lease |
| `tests::runtime_tables` | The tables and the runtime's cells a config reserves | sized for `PosixClock` | sized for the simulated world's clock type; every count as before | a table that leaves out a face, a port, a group or the clock's word |

The program clock's original also held, by its wall clock running 1.6 s, that no timer of the
engine reads the host's clock. In the world, a read's wait takes no time of the host's, so that
half is not a unit test's: it is held by the engine's build without `std` (`no_std` in
`crates/wz-capi-coop/src/lib.rs`), where the engine has no host clock to name.

## 9. Python selftests run twice

The same rule holds for the selftests of the tools under `scripts/`: a selftest is a function of
its script. Its exit code is a verdict a lane reads, and a selftest that reads the order of a set
of strings is a function of a seed Python draws at random for each process.

`scripts/lib/python_selftest_determinism.py`, `--check`, `--selftest` and `--list`, Python 3.10
at the lowest, standard library only:

- **Population**, derived: every tracked `.py` file below `scripts/` whose code reads
  `--selftest` from its command line. A file that carries `--selftest` as a string constant (AST,
  so a comment or a docstring is not one) is read for the shape that takes it: an `add_argument`
  call, a comparison against the constant or a list, tuple or set holding it, a key of a dict of
  modes, or a `case` of a `match`. A file that carries the constant in no such shape is a
  finding, not skipped (`changed_gate_selftests.py` measured that a rule of the shapes its
  author thought of missed four real selftests). `--list` prints the population.
- **Two runs**, one after the other from the repository's root: `PYTHONHASHSEED=0` with
  `TMPDIR` a fresh directory A, then `PYTHONHASHSEED=1` with `TMPDIR` a fresh directory B. The
  seed changes the hash of every `str`, and so the iteration order of a set or a dict of strings
  built in another order than the one it is read in; the directory changes every path tempfile
  hands out. The runs are compared on their exit codes and on their stdout and stderr, each read
  with its run's `TMPDIR` as one token and each entry directly below it named by its order of
  first appearance (tempfile draws those names from the system's randomness, which no seed
  reaches). Verdicts: SAME; NONDETERMINISTIC, with the first line that differs; FAILING, both
  runs exit non-zero, outside this judgement and reported apart; STALLED, a run passed the stall
  guard (300 s by default, `--stall`), which is a guard named as one and judges nothing.
  `--check` prints a line per member (its verdict and its seconds) and then the count of runs,
  same, different, failing and stalled.
- **Table**: `docs/deterministic-tests/python-nondeterministic.tsv`, a header (`path`,
  `reason`) and one row per selftest known to differ. The first table is written from the
  first run of `--check`; a selftest made deterministic deletes its row, and a row is added
  only with a reason why the selftest cannot be one yet.
- **Findings**: a member that differs and has no row; a row whose member ran the same twice (the
  row is stale); a row for a path that is not a member, a second row, a row with no reason, a
  line that does not read as a row, a table with no header; a member that fails both runs or
  stalls; a run of no selftest. A table of a header and no row is the ratchet's end and not a
  lost subject: the subject is the population, and a run of nothing is the finding for it.
- **Selftest**: fixture scripts written to a temporary directory and run through the same
  judgement with a guard of one second: a steady one (the CONTROL, SAME), one that prints a set
  of strings in its order (NONDETERMINISTIC), one that prints the paths tempfile gives it (SAME),
  one whose exit code counts its runs (NONDETERMINISTIC on the exit code alone), one that always
  fails (FAILING) and one that never ends (STALLED); one tabled copy that differs (no finding)
  and one tabled copy that does not (stale). The judgement takes its runner as a parameter, and a
  runner of no process drives a stall of the second run and the table's findings.

What two runs do not see: a selftest that reads the date, the host, the network or the clock
differs only when it reads them across a boundary the two runs a few seconds apart did not
straddle, and a network that answers the same twice is not a function of the script either; a
name drawn from the clock directly below `TMPDIR` is read as its order; a temporary path not
below `TMPDIR` (a hard-coded `/tmp`) is not replaced; and state one run leaves in the tree is
seen only as the difference it makes to the second.

## 10. Python selftests: the layer rule

Section 9 runs each selftest twice and sees what differed between two runs; this section holds
what a selftest may reach at all, read from its code. A selftest is a function of its fixtures:
it names none of the sources below, and a selftest that must is declared with its reason, as a
Rust test module is (sections 4 and 5).

- the wall clock: `time.sleep`, `time.time`, `time.monotonic`, `time.perf_counter` (and their
  `_ns` forms), `datetime.now`, `datetime.utcnow`, `datetime.today`, `date.today`;
- processes: what of `subprocess` starts one (`run`, `Popen`, `call`, `check_call`,
  `check_output`, `getoutput`, `getstatusoutput`; its types and constants start none),
  `os.system`, `os.popen`, `os.exec*`, `os.fork`, `os.spawn*`, `os.posix_spawn`;
- the host's sockets: `socket.*`, `urllib.request`, `http.client`, `requests`;
- threads of its own: `threading.Thread` and `Timer` (called or subclassed),
  `multiprocessing`, `asyncio.run`, `asyncio.get_event_loop`, an `Executor` of
  `concurrent.futures`;
- the host's randomness: the functions of `random`, `random.Random()` built with no seed (one
  the test seeds is its own), `secrets`, `os.urandom`, `uuid.uuid1`, `uuid.uuid4`.

`scripts/lib/python_selftest_layer_gate.py`, `--check`, `--selftest` and `--rows`, Python 3.10
at the lowest, standard library only, a read by `ast` with nothing run:

- **Population**, derived: every tracked `.py` file below `scripts/` with a selftest entry: a
  top-level function named `selftest` or `_selftest`; what the `--selftest` branch of `main` or
  of the `__main__` block names (an `if` or a conditional expression whose test reads
  `--selftest` or a `.selftest` flag, its `else` under a `not`; the value a table of modes keys
  by `--selftest`); in a file named `test_*.py`, each top-level function named `test_*`.
- **Reach**, derived: from the entries, a call whose dotted name, every import alias resolved
  (`import subprocess as sp`, `from time import sleep`), is one of a source's. The read follows,
  to a fixed point, what each unit it reaches names: a function or class of its own file, a
  method by its name (of its own file or of a file it imports), and a function or class of a
  module it imports from its own directory or from `scripts/lib` (`from m import f`, `import m`
  then `m.f`, `from m import *`). A class reaches what its body and its dunder methods call; a
  file reached runs its top level; a name a function binds itself hides its file's item of that
  name. Each source a script reaches carries the trail from an entry to the call, and the finding
  of a script with no row prints it.
- **Table**: `docs/deterministic-tests/python-system-layer.tsv`, a header (`path`, `kind`,
  `sources`, `reason`) and one row per system-layer script. `pending`: owed the split of its
  judgement from its fact-gathering, so that the selftest hands the judgement fixtures behind a
  seam; `system`: the host is its subject, such as a selftest that runs git or a shell script
  over a fixture tree it made.
- **Findings**: a script that reaches a source and has no row; a row for a path that is not a
  tracked script with a selftest entry, or a second row; a kind, a source list or a reason that
  does not read; a row that declares a source its script no longer reaches (stale) or leaves out
  one it reaches; a tracked file that does not parse; a population of no script or a table read
  as empty (the gate lost its subject). A line that does not read as a row is a finding, never
  dropped.
- **Ratchet**: the first table is `--rows` on the day it lands: every script that reached a
  source, kind `pending`, the reason `census 2026-11-28: reached before the gate` until a review
  says which are `system` and why. `--rows` prints the rows the table lacks (with no table, the
  table's head first). A move behind a seam deletes a row; a row is added only for a script whose
  subject is the host, which is the review's rule, as in section 5.
- **Selftest**: a fixture tree of scripts, each holding one way to reach a source or one way not
  to: a call named directly, a module alias, a name alias, a function imported from
  `scripts/lib` by name, by module and by star, a method of the file and of an imported class, a
  dunder method, a subclass of a thread class, the `--selftest` branch of `main`, a mode table
  and the `__main__` block, an imported module's top level, a `test_*` function, an import from
  the file's own directory, a generator built with no seed; and, held to reach nothing, the
  CONTROL (a selftest that calls no source, its source in a comment and a string, the other
  branch of `main` naming one), a nested function hiding the file's function of its name, an
  imported function that reaches nothing, and a seeded generator. Against a table that declares
  them it is green; each finding above is driven from it, and an empty population and a table of
  no row are each refused.

What the read does not see: a dynamic call (`getattr`, a function looked up in a table built at
run time, `importlib`), `exec` and `eval`; a source bound to a plain name by assignment or handed
on as a value and called under another name; a read of the environment; a write to the file
system; the code of `main` outside its `--selftest` branch. A method is joined by its name alone,
so a method of the same name on another type joins it too: the read errs to reaching, and a
`pending` row it gives is the review's to confirm.

## 11. What the system-layer modules keep

Section 6 step 3: each module that keeps real I/O by nature, brought to section 4's rules. Its
subject stays on the host; what changed is that every verdict is a state observed, never a while
of the wall clock, and a deadline only names a stall (`STALL`).

| Module | What it held before | Now | The line whose change turns it red |
|---|---|---|---|
| `tests::tx_pool` (threads) | the slow stream judged full once its link had owed a frame for 300 ms (`STILL`); a droppable publish answered within 1 s; the blocking publish not finished after a 300 ms sleep, and the session taken at most 15 times in it | the publisher's read task stopped once the slow link owes, so nothing but a publish writes the rest of its frame and the slot stays held; the droppable publish begins no wait for a slot (`Takes::slot_waits_begun`); the blocking one is seen to begin one, on the slow link, bounded by what is left of its `wait_before_close` (`slot_wait_on`, `slot_wait_bound_ms`); the session answers while it still waits; each dropped sample is absent once the blocking one sent after it on the same stream arrived. A try the kernel ends by giving the slow stream room (`slot_wakes` moved, or the link no longer owing) is counted and the stream filled again, at most 32 tries | a droppable publish that waits for a slot; a blocking one that holds the session or waits on a clock; a dropped sample sent |
| `tests::tx_pool` (one thread) | the same 300 ms window, and a droppable publish answered within 1 s | the look at the owing link and the droppable publish made in one call of the publisher's thread, where nothing else writes the link's frame; the droppable publish begins no wait | the same |
| `tests::host_group` | a put repeated until the second heard it (twice, the second a put and a 10 ms sleep a round, in the quiet read), under a five-second deadline | the sender's write filter on the key opens once the receiver's subscriber is known to it; the put is then made once and its arrival waited for; the deadline is `STALL` | a put sent before, or never after, the subscriber is known |
| `tests::step_host` | already a wait for its event under `STALL`; the guard's message said "timed out" | unchanged but for the message, which names a stall | a sample handed twice or lost |
| `tests/tls_provider.rs` | a refused peer judged by no connection in 1.5 s (300 ms for a dial with no chain), reads and accepts each under a deadline that ended as a quiet `None` | the listener is asked until the refused dial has ended and yields nothing meanwhile; then a trusted client pings and its connection is the first the listener yields; each accept and read waits for its event under `STALL` | a listener that takes a refused peer; a stream yielded for it |
| `tests/tls_sessions.rs` | the listener's count read after 60 s of the wall clock, each read under 20 s | each client says how its dial ended; the listener is asked until it holds every connection or every dial ended and one was refused; the count is judged then, with `STALL` a guard | a handshake past the key store's room dropped |
| `scout/tests.rs` | a window's end judged by the wall clock: at least its budget less 1 ms, a lookup under 2 s, no member under 500 ms, the public window at least 100 ms of 150 | a window that runs to its deadline is read between two readings of the clock it runs on, with the window's own millisecond grain; a lookup's early end is read from the second Hello of the same answer left unrecorded; a window with no member ends on a clock that never moves | a window that ends before its deadline, or waits past its first answer, or waits with no member |
| `wz-runtime-tokio` stream and datagram end-to-end tests (`quic`, `quic_datagram`, `unixpipe`, `unixsock`, `vsock`, `ws`, `tls`, `lowlatency`) | a 200 or 300 ms settling sleep before the publish, and delivery judged within a ~3 s budget | no sleep before the publish: both sessions are established and their drives run beside it, so what it sends waits in the link; the delivery is waited for under `STALL`, which only names a hang | a put that never arrives |
| `wz-runtime-tokio` `serial_link_e2e` | a 300 ms settling sleep before each of its three publishes and delivery within ~3 s; a live link's second accept judged parked by 400 ms without completing; stale bytes on a kept device given 200 ms to arrive before the re-accept, and the wire judged clear by 300 ms of nothing read; INIT and stale frames written and the accept made at once, though a pty moves what its master writes to the slave on a kernel worker | no sleep before a publish, delivery waited for under `STALL`; the second accept is polled once and is pending, since the park is its first act and a re-open or a refusal is ready at once; every byte the peer writes before an accept is waited for in the device's input queue (`bytes_to_read` on the pts the test holds, which leaves the bytes there); the wire is judged clear by that queue holding nothing after the accept and by the accepted stream reading the peer's next bytes (a marker) first | a put that never arrives; an accept that re-opens or refuses a live device; a stale byte the accept leaves, or an INIT it drops |
| `wz-runtime-tokio` `udp_seam_e2e` | a 300 ms settling sleep before each publish and delivery within ~3 s; a cancelled accept made by a 50 ms timer winning a race; the stray datagram given 300 ms for the pump to read it | no sleep before a publish, delivery waited for under `STALL`; the accept is polled once, found pending and dropped; the put is made once the pump has counted the stray refused: the pump counts each datagram whose source it cannot hand to a listener (`UdpSourceRefusals`, shared with the listener and read through `BoundListener::udp_source_refusals` before the listener is dropped), so the stray has been read, and a pump that tears the session down on it has done so, before the put leaves. The count is unconditional, as the accept loop's refusal counts are: the runtime has no feature for its instruments, and the cooperative engine of the zenoh-pico preset does not link it. `udp_pipeline`'s `udp_demux_counts_a_source_it_refuses_once_the_listener_is_gone` holds the count itself: two strays two counts, a known source and a source a live listener took none, the accepted face still served | a put that never arrives; an accept that completes with nothing sent; a pump that ends on a stray source or does not count it |
| `wz-runtime-tokio` `it::session_program_time` | each wait on the program's time spawned, then 200 ms (a second, for the lease) of the wall clock slept on a two-worker runtime before judging that it had not ended | the runtime's clock is paused (`start_paused`); `TokioTime::new` and every tokio timer read it, and the test's sleep moves it only once every task is idle, firing each timer it passes in order, so when the sleep returns every task such a timer could wake has run; the wait is judged not ended then, and ended once the program's time passes it and the program says so; the lease loop's own deadline is a named stall guard on the host's clock | a wait, timeout, bound, retry, phase budget or lease that runs on the runtime's clock instead of the program's |
| `wz-runtime-tokio` `it::compression_e2e`, `it::layer3_reassembly_tx`, `it::namespace_reassembly_e2e`, `it::shm_e2e`, `it::udp_frag_e2e` | a 150 to 300 ms settling sleep before each publish, and delivery judged within a count of 30 ms polls (~3 s, ~4.5 s, or 600 polls for the fragment tests) | no sleep before a publish: both sessions are established and their drives run beside it, so what it sends waits in the link; each delivery, and each barrier delivery of the fragment-credit arms, is waited for under `STALL`, which only names a hang (20 s where a busy host was seen to take 3.5 s) | a put, a fragment chain or a barrier that never arrives |
| `wz-runtime-tokio` `it::namespace_e2e` | a 150 ms settling sleep before the publish; a delivery within 400 polls of 30 ms; a non-delivery judged after an 800 ms window | no sleep before the publish, and a delivery waited for under `STALL`; a non-delivery waited for until the acceptor's trace counts the put dropped (`ActionTrace::namespace_dropped_pushes`, the pushes `strip_outcome` drops, added under the session's one lock), or until a delivery ends the wait for the caller to judge. The count is of pushes, not of records: the put is the one push the initiator sends, while the session's own declarations and interests are dropped by the same namespace and would move a count of records first. It is kept only in a build with `action-trace`, so the C library, which takes the session core without it, carries none of it. The bundle test `a_push_the_namespace_ingress_drops_is_counted_and_nothing_else` holds it: a kept push, a dropped declaration and a session with no namespace count nothing | a put across namespaces delivered; a put within one never delivered; a dropped put not counted |
| `wz-runtime-tokio` `it::session_close_ingress` (the running loop) and `it::session_congestion_close` | a 50 ms sleep for the drive loop to park, then the close frame (or the session's end) judged within 500 ms on a two-worker runtime | one thread and a paused clock (`start_paused`): the test's first sleep returns only once every task is idle, so the loop has parked; after the request the test yields, which moves no clock, at most 64 turns, so only the request can have brought the loop round; the close frame sent, or the link released, is judged then; the drive task's end is awaited under a guard on the paused clock | a request (a close asked from outside, a blocking message finding no room) that does not wake the parked loop |
| `wz-runtime-tokio` `router_forward::fanout_io_tests` | already a wait for every face's writes, under a 30 s deadline whose message read as a count | unchanged but for the deadline, which is `STALL` and says it stalled; the writes of the routing thread are judged only once every face has been written every put | a fan-out written by the routing thread, or a put a face never gets |
| `wz-runtime-tokio` `quic_e2e::an_expiring_client_chain_closes_the_listener_that_asked_for_it` | the unarmed listener judged to keep its link by no close reason after the client leaf's lifetime and 2 s more; the armed one by the connection closing within the lifetime and 12 s more | a QUIC link (`QuicLink`, `QuicDatagramLink`) carries the expiry watchers it armed (`quic_pipeline::ExpiryWatchers`): `arm_expiry_close` counts one when it spawns a watcher, and the watcher tells its end once it has closed the connection, on a channel made only when one is armed. The test reads the count when the accept returns, which is the listener's decision: one for the armed listener, none for the unarmed, whose leg ends there, since nothing else closes a link on expiry. The armed leg then waits for the watcher's end and finds the connection closed. The one wall-clock wait left is the leaf's own lifetime, which is the subject (rustls and `stream_link::sleep_until_unix` read `SystemTime`); the bound past it only names a stall. The unit test `expiry_watchers_count_what_was_armed_and_end_when_each_has_told` holds the count and the wait | an unarmed listener that arms a watcher; an armed one whose watcher never ends or leaves the link open |
| `wz-runtime-tokio` `tls_e2e::an_expiring_peer_chain_closes_only_the_tls_link_that_asked_for_it`, `tls_e2e::an_expiring_peer_chain_closes_a_tls_link_whose_kind_asked_for_it` | the unarmed (or disarmed) link judged to survive its peer's expiry by no event in 2 s after the armed one was lost | a TLS read half says whether `close_link_on_expiration` was armed on it (`StreamReadDriver::expiry_armed`, read off the expiry signal `wire_tls_stream` sets), and nothing else loses a link to its peer's expiry, so the refuted leg reads that decision when the link is wired and holds no window; the armed leg asserts the same decision and then waits for its loss with `LostCause::CertificateExpired`. The one wall-clock wait left is the certificate's own lifetime, the subject. The unit test `a_read_half_says_whether_its_expiry_was_armed` holds the accessor. Not changed: `it::wz_tls_close_on_expiry_zenohd_interop` keeps its read after the expiry, because its verdict is a stock zenohd's account of each dialer's link and zenohd as a dialer says nothing of what it armed | a link that arms with no key, or one whose key arms nothing |
| `wz-runtime-tokio` `it::runtime_partition` (`holders_that_arrive_far_apart_still_hold_together`, `saturated_rx_starves_tx_on_one_shared_runtime`) | a task spawned on a runtime whose workers two holders occupy judged not run after `OBSERVE_MS`; the second holder spawned 1.5 s after the first | unchanged: host scheduling by nature. The claim is that no worker thread is free, and a task that never runs has no event to wait for; the 1.5 s stagger is the test (a hold that ends on its own clock frees a worker in the window). The deterministic twins are the positive legs, each a wait for an event: `a_released_holder_gives_its_worker_back` (the same task runs once a holder is released) and `saturated_rx_does_not_starve_tx_when_partitioned` (it runs while RX is held, on its own runtime) | a hold that ends on its own clock; a shared runtime that runs TX while both workers are held |
| `wz-integration-tests` `it::pico_additional_split_wire`, `it::pico_declared_keyexpr_census_witness`, `it::pico_keyexpr_declaration_twice_and_diff`, `it::zenoh_ext_body_foreign_witness` (the recording relay) | the recording read 200 ms after the processes ended, to let the relay's threads see the end of both streams | the relay keeps the thread that carries its one connection (`wire_tap::tap_relay`, `TapRelay`), and the recording is read once that thread has ended, when no segment is still on its way into it (`TapRelay::ended`, under `RELAY_STALL`, which only names a hang); `tap_proxy` is the same relay with the thread let go. Not changed: the twice-and-diff provider still waits 500 ms for the router to record its declarations, which the router says nowhere | a segment recorded after the recording was read; a relay that never sees a stream end |
| `wz-integration-tests` `it::wz_encoding_table_to_pico_zsub`, `it::wz_encoding_to_pico_zsub` | readiness read on the line `z_sub_attachment` prints before it declares its subscriber (`Declaring Subscriber on`), so the Puts were made again on a 250 ms (150 ms) cadence until pico had printed each sample, within 20 s (12 s); a disagreement read once more after another 250 ms | readiness is the line `z_sub_attachment` prints once `z_declare_subscriber` has returned (`Press CTRL-C to quit...`); each Put is made once, since the subscriber is installed and the link is a stream; pico's lines are waited for under `STALL`, and a disagreement is final when first seen, because `observed_pairs` reads whole lines only. The eight siblings are the next row | a sample pico never prints; a MIME pico decodes differently from wz |
| `wz-integration-tests` `it::wz_source_info_to_pico_zsub`, `it::wz_attachment_to_pico_zsub`, `it::wz_qos_congestion_express_to_pico_zsub`, `it::wz_del_source_info_to_pico_zsub`, `it::wz_priority_to_pico_zsub`, `it::wz_fragment_tx_to_pico_zsub`, `it::wz_timestamp_to_pico_zsub`; `common::spawn_subscribed_zsub` (behind `it::wz_unixpipe_zenohd_dataplane` and the other tests that spawn a pico `z_sub` against a router) | readiness read on the line pico prints before it declares its subscriber (`Declaring Subscriber on`), so the Put (the Delete) was made again on a 150 ms cadence until pico had printed it, within 12 s | readiness is the line `z_sub.c` and `z_sub_attachment.c` print once `z_declare_subscriber` has returned (`Press CTRL-C to quit...`); in the seven in-test acceptors the sample is published once and pico's lines are waited for under `STALL`, and the shared helper returns the subscriber only once it is declared. Not changed: a test that hands the helper's subscriber to a router still has the router read the declaration off its link, which pico's line does not say; those tests wait on the router's own line where it has one | a sample pico never prints; a field pico decodes differently from wz |
| `wz-integration-tests` `it::wz_shm_payload_zenohd_interop` | each wait a count of 50 ms polls (12, 60, 80, 100, 200 or 400 of them), and a 500 ms sleep before each publish through shared memory to let the session settle; the late reader's control read 2.5 s after the thaw | each wait reads its capture or its header until the event (the samples seen, the chunk home, the reference given back, the handoff counter lowered, the subscriber's line) under `STALL`, through one `wait_until`; no sleep before a publish, since `z_sub_shm` declared its subscriber before the dial and `TokioSession::publish_shm` has no write filter to wait for; the control is read once the thawed subscriber has printed a sample for every put made by the thaw. Kept as wall time, being the subject: the held chunk's six windows of zenoh's validator, and the freezes of ten and fifteen windows (`VALIDATOR_WINDOW`), since the validator runs on its own clock | a sample, a chunk or a reference that never comes; a held chunk the validator invalidates |
| `wz-integration-tests` `it::wz_declared_node_zenohd_interop` (`zenohd_other_key_is_not_kept_...`) | a put on a key the node did not subscribe to judged not kept by no such line after a 3 s window (`ABSENCE_WINDOW`) | the next put, on a key the node keeps, is the fence: zenohd routes both REST puts in order over the node's one link at one priority, and the node prints in order, so the capture read once the second is kept holds the first if it was ever kept; the window and its constant are gone | a sample of a key the node did not subscribe to, kept |
| `wz-integration-tests` `it::wz_router_query_target_zenoh_interop` | the two queryables judged declared to the router by its stderr holding two lines with the word `queryable`, which the router never printed (its readiness line fired once, at the first queryable), so the wait fell through after 10 s and a 500 ms sleep was what ordered the second declaration before the first query | the router says how many queryables it holds from the write of its tables that moves the count (`router: holds N queryable(s)`: a declaration, a withdrawal, a mesh node's purge or a face's end, wrapped in `moving_queryables`), and each store keeps its count as it is written (`ClientStore::declarations`, `LinkstatepeerInterest::count`), so the line costs a read per hat at a change and nothing at an application tick, where `wz-ap-demo` used to recount every held queryable; the other router-hat tests that waited on the first-queryable line wait on this one. The unit tests `the_queryables_held_follow_each_declaration_withdrawal_and_face_end`, `declarations_count_each_id_of_each_face_and_move_only_when_one_comes_or_goes` and `count_moves_on_a_new_or_gone_peer_only` hold the count; the test waits under `STALL` until it holds two, which are these two since a zenoh client declares to its router only what its application declares | a query sent before the router knows both queryables; a router that never learns the second |
| `wz-integration-tests` `it::pico_keyexpr_declaration_twice_and_diff` (`spawn_provider`, the router topology) | the provider's declarations judged held by the router 500 ms after the router logged the provider's face, since the router said nothing of what it held | the router says how many queryables it holds from the write of its tables that moves the count (`router: holds N queryable(s)`, the same line `it::wz_router_query_target_zenoh_interop` waits on), and the provider declares its subscriber before its queryable on its one link, which the router reads in order, so the helper returns once that line is in the router's capture; the module reads no clock now, and its row keeps `process` alone | a recording taken before the router holds the provider's entities |

A stall guard reads the wall clock (`Instant::now`, tokio's too), and the gate counts the read as
a reach of `clock` whatever the deadline is for. So each module this lane moved onto a guard declares it
in `system-layer.tsv`: the six of `wz-runtime-tokio` whose subject is a host link (the QUIC stream
and datagram links, the serial pty, the named pipe, the unix-domain socket, vsock) take a row of
kind `system` with `clock` alone, their only read of the clock being the guard of an event they
await; nine `pending` rows over loopback TCP, UDP and WebSocket add `clock` to `socket` for the
same guard; `it::wz_shm_payload_zenohd_interop` adds `clock` for its guards and the validator
window it holds. `it::pico_additional_split_wire` and `it::pico_declared_keyexpr_census_witness`
lost their one sleep when they came to read a relay's recording once it ended, and their rows keep
`process` alone.

`it::wz_declared_group_pico_interop` keeps its two windows (the 1.5 s before the stranger's key is
judged absent, and the 3 s before the put past the reassembly slot is judged dropped). A fence by a
later kept sample, as `it::wz_declared_node_zenohd_interop` uses, needs one sender whose samples
arrive in order on one link; here the stranger and the kept publisher (and each `z_put`) are
separate pico peers on a group, with no order between them, and the fixed-memory node says nothing
of a push no subscription took or a chain it dropped. What retires the windows is such a count,
said on the node's `HOST-WZ-GROUP` line, which is a change to the slot group's state and its
console and not to the test.
