# Tests that count: on the world, never on the host's threads

Status: design note, 2026-12-21. It names why two counting tests of `tests::listen_host` fail
only in a loaded full run, the counting tests that share the cause, the harness they move to,
the rule for the tests that stay on the host, and the gate that holds the rule. Built: steps
2 and 3 (section 6); the harness it names is the simulated world of
`docs/deterministic-tests.md` section 3. Like the other notes under `docs/`, the atomic store does not parse it.

The owner's rule (2026-12-10): no flaky test. A flake is designed out by the structure of the
test, never by a retry, a longer deadline or a settling sleep.

## 1. The cause

`tests::listen_host::an_owned_round_trip_costs_each_side_one_wait_one_read_and_one_write`
(`crates/wz-capi-coop/src/tests/listen_host.rs:3986`) asserts that a steady round trip costs
each side exactly one owner wait, one lock take, one read, one write and one slot try, and no
pass of the seat. Alone it passed 20 to 40 runs in a row; in two loaded full runs of the crate
(`--all-features --lib`, 2026-12-21) the asking side counted 2 takes, 2 or 3 waits, 2 or 3
seat waits, 4 slot tries, and 2 or 3 walks of the rows and readings of the faces' dues on one
trip. `two_faces_are_processed_in_parallel` (`listen_host.rs:2431`) stalled once in such a
run, waiting for the second callback begun beside the first.

Both sessions are read by threads of the host (the read task, the pool's owners: `pool_of`,
`reading_concurrently`), over the host's loopback, and the test waits for each outcome by
polling with a 1 ms sleep (`until`, `listen_host.rs:101`). So which thread does what between two
of the test's reads is the host scheduler's, and the counts are a function of it:

- an owner reads a turn it saw run for `STUCK_NS` (20 ms, `engine/owners.rs:83`) on the host's
  monotonic clock (`owners.rs:1368`) as stuck and takes its faces: a thread descheduled that
  long under load is "stuck";
- a face its owner finds not ownable at that moment (`Session::ownable`,
  `engine/direct.rs:9658`: a link waiting for a receive buffer or for room) goes back to the
  seat, which then waits, walks the rows and reads the faces' dues for it, and gives it out again:
  each of those is a count the trip did not owe, and whether the moment comes depends on where the
  scheduler stopped the test thread's put;
- an owner whose slot try failed waits 1 ms (`direct.rs:10271`) and turns again: a second wait.

Each is the engine behaving correctly under that schedule. What is wrong is a test that asserts
an exact count of work while it hands the schedule to the host.

## 2. Census

Counted on origin/main `d9c30d7c65` over the `#[test]` functions of
`crates/wz-capi-coop/src/tests.rs` and `src/tests/*.rs` (2,026): a test counts here when its
body has an `assert_eq!` and reads a count (`takes.`, `.load(Ordering`, a `*Work` record,
`.since(`, `polls`, `counts`), names a host thread (a read task started, `Stepped`,
`pool_of`, a host listener or client, `thread::spawn` or `scope`, the host stand-in) or the
wall clock (`sleep`, `Instant::now`, `until*`, `STALL`), and names no world (`Sim::new`,
`each_seed`, `every_schedule`). 164 tests in 31 modules; 1,282 tests already run in the world.
The match over-counts (a payload compared as a list is no count of work): each move reads the
test first.

| Module (`crates/wz-capi-coop/src/`) | Counting tests | Host threads | Wall clock | Layer row |
|---|---|---|---|---|
| `tests/listen_host.rs` | 47 | 47 | 43 | system |
| `tests/group.rs` | 29 | 27 | 21 | pending |
| `tests.rs` | 24 | 24 | 17 | system |
| `tests/arena.rs` | 6 | 6 | 0 | system |
| `tests/redial_heap.rs` | 6 | 6 | 0 | pending |
| `tests/send_lock.rs` | 5 | 5 | 2 | system |
| `tests/scout_answer.rs` | 4 | 3 | 3 | system |
| `tests/app_step.rs` | 3 | 3 | 0 | none |
| `tests/gap_after_sync.rs` | 3 | 0 | 3 | system |
| `tests/host_group.rs` | 2 | 2 | 1 | system |
| `tests/one_lock.rs` | 3 | 3 | 0 | system |
| `tests/replay.rs` | 3 | 1 | 3 | pending |
| `tests/router_group.rs` | 3 | 3 | 3 | none |
| `tests/driven_host.rs` | 2 | 2 | 2 | system |
| `tests/face_order.rs` | 2 | 2 | 0 | none |
| `tests/group_congested.rs` | 2 | 2 | 2 | pending |
| `tests/host_app.rs` | 2 | 2 | 2 | system |
| `tests/joins_host.rs` | 2 | 2 | 1 | system |
| `tests/routed_ping.rs` | 2 | 2 | 2 | system |
| `tests/tx_pool.rs` | 2 | 2 | 0 | system |
| `tests/congestion.rs` | 1 | 0 | 1 | system |
| `tests/host_serial.rs` | 1 | 1 | 1 | system |
| `tests/host_unixpipe.rs` | 1 | 1 | 0 | system |
| `tests/link_policies.rs` | 1 | 1 | 0 | pending |
| `tests/one_thread.rs` | 1 | 1 | 0 | pending |
| `tests/publish_fallback.rs` | 1 | 0 | 1 | none |
| `tests/region.rs` | 1 | 1 | 0 | none |
| `tests/scout_autoconnect.rs` | 1 | 1 | 1 | system |
| `tests/step_host.rs` | 1 | 1 | 1 | system |
| `tests/ticker.rs` | 1 | 1 | 0 | system |
| `tests/udp_loss.rs` | 1 | 1 | 1 | system |

## 3. The harness

It exists: the simulated world (`docs/deterministic-tests.md` section 3). One thread; an
in-memory network whose waits take no time; a clock (`SetClock`) that moves only when the test
moves it; the schedule and the entropy drawn from a seed, each test run under every seed of
`SEEDS` (`each_seed`, `tests/sim.rs:247`); and a session read by a team handed to the world
(`Sim::hand_team`, `sim.rs:3627`), whose seat and owners the world turns on the test's thread,
each only when its wait would end (a handle it waits on ready, or its bound past on the clock).
The model checker (`wz_host_sync::model`, `every_schedule`, `sim.rs:272`) searches every
schedule of the threads a test starts, up to its bound. What the counting tests need of it:

1. **The team's harness carries a test's subject in its `cfg`.** `hand_team` is built only
   without `close-scope-link` and with `wz_face_joins` and `connectivity`, copied from the
   first test that used it (a joined session's Close). The harness needs `wz_owners` and
   `driven-reader` alone; narrowed to those, it builds in the full form, where the flakes were
   seen.
2. **The pool read a second clock.** `take_stuck` read the host's monotonic clock beside the
   clock the session was opened on: two clocks in one engine. It now judges a turn on the clock
   of the session the turn is in (`PooledSession::now_us`, the session's `TimeBase`), so a
   pool the world drives reads the world's clock with no seam of its own and no test-only branch
   in the product, and a stuck take is a function of the script and its seed.
3. **A read task's read on the test's thread.** A session with one reader (`not(wz_owners)`,
   or its `concurrent-reads` policy off) is counted as its read task reads it
   (`Session::read_as_task`, the task's own path; a driven read takes another and counts
   otherwise). The world's waits block as a host's (`Sim::waits_block`): a wait of the test's
   thread turns the world until it finds input or the world rests, and at rest runs the test's
   hook or spends its bound, never ending early on a turn the schedule deferred.
   `Sim::read_task_at_each_rest` reads a session so, the other sessions handed to the world,
   and runs the test's script inside each wait at rest, as a program's thread acts while the read
   task waits: each wait the test counts is one a read task on a host makes.
4. **A trip ends at rest.** A trip is: the put on the test's thread, then the world turned with its
   clock still until the answer is heard and every turned party waits with nothing ready. The
   counts read then are the work the message caused, nothing else.
5. **What a second thread did inside a read, done by the read's own thread.** Three of
   `listen_host`'s counts acted on a read from a second thread while it waited or walked; on the
   world each act is a hook the read's thread runs at that point, with no open waited for and no
   rest needed:
   - A connection arriving during a quiet read: a dial begun inside the read's wait at rest. The
     world's dialling stand-ins (`Sim::tcp_stand_in_dialling`) need the simulation, which a hook
     cannot hold; `Sim::dialler` hands the hook what a dial needs (the network, the clock, the
     seed), the dial connects at once and the world's turns run it, so the wait finds the port
     ready as a host's would.
   - Reads of input held already: such a read makes no wait, so the world does not rest while
     they go on and no hook at rest could end them. They count themselves down
     (`Takes::input_held_for`, set while the session is not read): the read waits again by itself
     after them, and the rest that wait comes to reads what they counted.
   - A datagram sorted behind a walk: the walk held after a quiet face's turn spun on a flag
     another thread cleared. The hold is now the test's hook, run on the reading thread at that
     point (`engine::hold_walk_with`), so what it sends lies on the socket before the walk goes
     on; the spin is deleted with the host's tests that cleared it.

## 4. The rule

1. A test that asserts a count of the engine's work (`Takes`, the read team's counts, the lock's
   takes) runs in the world. Same seed, same counts.
2. A test whose subject is the host's threads running at once (`two_faces_are_processed_in_parallel`,
   `a_read_teams_threads_run_two_peers_callbacks_at_once`) asserts no count and no time: it
   asserts a happens-before by a barrier (both callbacks entered before either returns: a meeting
   of two, `Meet` in `tests/listen_host.rs`, a `std::sync::Barrier` of two with a way out for the
   test that failed; the `STALL` guard only naming a hang). The orders the threads may take are the
   model checker's (`every_schedule`), not the load of the run.
3. The wall clock and `thread::sleep` appear in one host guard module of the crate's tests (the
   `until` and `STALL` that every host module copies today), and in no other lib test module.

## 5. The gate

No new CI job. `deterministic_test_layer_gate` (`tools/wz-verify/wz-verify/src/gates/`, section 5
of the layer note) gains a ratchet table, `docs/deterministic-tests/wall-clock-lines.tsv`: a row
per lib test module (a test module under a crate's `src/`) with the count of its lines that name
`thread::sleep` or `Instant::now`, read on the stripped text the gate reads already. The harness
modules (`tests/sim.rs`, the host guard module) are named in the gate and have no row. A finding: a
module whose lines grew past its row or that has lines and no row; a row above its module's lines
(the ratchet: lower it in the same commit); a row of zero. On origin/main `d9c30d7c65` the crate
has 420 such lines in 42 modules (`listen_host` 98, `tests.rs` 44, `group` 33, `send_lock` 29).
The gate reads every covered crate, so the first table holds the lib test modules of all of them:
1,340 lines in 168 modules, 445 in 50 of this crate's (its inline test modules among them, and
`listen_host` at 91 once its three counting tests moved and its guard went to the harness). Each
move lowers its row, and the table ends empty.

## 6. Steps

1. This note.
2. The harness: `hand_team`'s `cfg` narrowed (3.1), the pool on its session's clock (3.2), the
   read task's read on the test's thread (3.3), each with a test that holds it. Built.
3. `listen_host`'s three counting tests moved into the world, beside the world tests of
   `tests::listen`, and deleted from the host module: the owned round trip (`:3986`), the round
   trip of one reader (`:1581`, each side read in a world of its own), and the one reader's
   lock takes over its messages (`:2082`). Built. The world's own look at whether a session
   rests (`Session::holds_input`) is left out of the session's counts: a build with groups reads
   a group's input under the session's lock, a take each rest that no host's session makes. Each
   team of the world turns its own pool's owners alone (`turn_owners`): the first team to turn had
   taken every pool's, so the close of a session whose owner another team held never returned.
4. `two_faces_are_processed_in_parallel` and `a_read_teams_threads_run_two_peers_callbacks_at_once`
   to the barrier form (4.2). Built: neither counts the reads' work or reads a clock; the second no
   longer lets its first callback go at a bound of 10 s, which a loaded run reached. The barrier
   changes how the order is read, not what the reads do: the stall of section 1 (the second callback
   never began in 20 s) is not explained by it, and the orders of two reads of one session are not
   searched yet, since the world is one thread's and the checker runs no session read on two
   (a harness gap, the next one of section 3).
5. The host guard module and the ratchet table (section 5). Built: `tests/host_guard.rs` holds
   `STALL` and `until`, which `listen_host` takes from it now; the gate holds the ratchet
   (`CLOCK_TABLE`, `HARNESS`) with its own selftest cases, and the table's first rows are every
   lib test module's count at this step.
6. The other modules of section 2, the ones with the most counting tests first. Under way:
   `group`'s eight that need no thread of the host moved onto the group world's turns (`Turns`),
   the queryable a member answers by and the get it is asked declared as they are; `tests.rs`'s
   ten moved, eight to a world module of their own (`tests::work_counts`, the read's clock
   readings among them: counted right after the declarations came, as a read after the world
   rested finds its wait's entries kept and takes nothing for them), the frame of Interests to
   `tests::peer_interests`, and the stepped client's round trip into its world twin in
   `tests::step`, which takes its asserts of the router's identity. Read and left on the host,
   their subject the host's: a thread that holds a group's or a face's place while a read runs
   (`group`'s beacon, join, declaration and Final held behind the place; `tests.rs`'s four
   Interests read while a place is held), a step's thread a publish waits behind, the read task's
   wait on a real socket, a team the system gives too few threads, a read task's stop at its
   deadline. Counted by the match but counting no work: the matching listeners of a filter, the
   places an open lends from its arena. `listen_host`'s counts of a quiet read moved to a world
   module of their own (`tests::quiet_read`), the read task's read made on the test's thread with
   each put or get made inside one of its waits at rest: the faces' turns over a run of puts from
   one and from two clients and over a run of gets, the waits past a look over a run on a `tcp/`
   and a `udp/` port, the readings of the faces' dues, and the look a step owes a link that ends.
   The harness's read as a task (`Sim::read_task_at_each_rest`) is built wherever the read is,
   the one-lock form among them. Two of `tests.rs`'s Interests moved to `tests::peer_interests`:
   a FUTURE Interest answered by a later declaration, read with the world turning the peer alone,
   and a link that answers no Interest, its absence read once the world rested. On the harness of
   3.5, `listen_host`'s last counts of a quiet read moved to `tests::quiet_read`: a connection
   arriving during a quiet read on a `tcp/` and on a `udp/` port, the reads of input held
   already, and a datagram sorted behind a walk and behind a claimed step. `host_group`'s quiet
   read of a face beside a group moved there too, which no lane ran where it was: the world's
   network carries a group's datagrams to its members (`tests::world_group`). Read and left on
   the host: a chain staged in a face's Router
   beside the read, which reaches the face's slot from a second thread, and the tests whose subject
   is the team's threads, the owners, a lead and its followers, or a place held while a read runs.
