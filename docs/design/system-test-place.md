# The system layer is a place

Status: stages 1 and 2 of section 5 are in, 2026-12-24. It belongs to `docs/design/flake-zero.md`
(3 and 5.4); the gate that holds it is told in `docs/deterministic-tests.md`, section 5.

The owner's condition: a flaky test is impossible by structure. A table that says which modules may
reach the host is a place to write an exception, and a row is as easy to add as to remove. So the
layer is where a file is, and what a file may do follows from it.

## 1. The place

`crates/<crate>/tests/system/`, one test target per crate, laid out as `tests/it/` is:

    tests/system/main.rs          mod files;
    tests/system/files/mod.rs     mod <name>;
    tests/system/files/<name>.rs  the tests

with a `[[test]]` table naming the target `<package>_system` (a `-` of the package is a `_`). A test
of it is `files::<name>::<test>`, and `wz_test_args <crate> <name>` finds the file there as it does
under `tests/it`. It is a process of its own, so nothing of it shares a libtest run with a unit test.

A test there that counts what its whole process allocates is an executable of its own beside that one,
`tests/system/<name>.rs` named `<package>_<name>`: a process has one global allocator, and a session
another test holds open would be counted with its own.

Every other test module is the unit layer: `src/`, `tests/it/`, `tests/*.rs`. A bench is excepted,
whose subject is a time and which judges none: what stands in a `benches/` directory, the crate's or
one among its unit tests for what only a private item shows. There is no second place and no list of
crates or files beside it. A crate's tests that need its private items are no reason for one: what
only a private item shows is the unit's, and is judged in the world or under the checker.

## 2. What the unit layer may do

It reaches no source of the host: no wall clock, socket, thread of its own, process, host entropy or
state its process shares. A module that does goes one of five ways, chosen by what it is about:

| What the test is about | It goes to |
|---|---|
| a protocol, a session, an exchange between nodes | the simulated world: one thread runs every node, and the links are the world's |
| a time: a lease, a deadline, a retry | a clock that stands until the test moves it (`SetClock`, `still_clock`, a paused runtime) |
| what threads may do to each other: a lock, a seat, an arena | `wz_host_sync::model::check`, on wz-host-sync's locks and atomics |
| a draw: a key, a nonce, an order | a seed the test names (`wz_host_test_support::seeds::each_seed`), which a failure prints |
| the host itself: a system call, a stock program, this program's command line | `tests/system/`, waiting for events (section 3) |

A test another one already proves is deleted, which is the answer to ask for first.

## 3. What the system layer may do

It may open sockets, start processes and run threads, since those are its subject. Its verdict is
still no time:

- **It waits for an event, through one function** (`wz_host_test_support::stall::until`). An event is
  something the other side does: a connection that arrives, a line on a pipe the test holds, a
  message, a process's end, a thread's end. It reads no clock, sleeps nowhere and bounds no wait of
  its own.
- **A wait that is the subject is held to its least length alone** (`stall::lasted_at_least`), which
  no load changes; its rounding is judged on numbers, where the wait is handed to the system.
- **"Nothing came" is read from what came after it**, never from a time in which nothing did: the
  test sends one more thing on the same ordered way and sees it arrive with nothing before it.
- **A process is up when it does something only a process that is up does.** A stock zenohd dials a
  socket the test holds once its listeners are bound; a program of this tree writes a line on a
  pipe. A file its output goes to is not read over and over for a line.
- **A port is the kernel's choice and is held**: bound at 0 by the one that listens, and read from
  it. None is written down, and none is picked, let go and bound again.
- **A draw takes a seed** as in the unit layer, and the order two threads ran in is no answer.

**The wait has no bound.** `until` ends with its event alone. Every 10 s it writes what it waits for,
where, and in which test, to the process's own standard error (past the harness, which keeps what a
test prints until the test ends). A run whose event never comes is ended by whoever runs it, and the
last such line names the wait. Two things follow:

- A look at an event that another thread or process owes fails where that one ended without it: a
  child's line is waited for as `the line, or the child's end`. Else a peer's failure is a hang.
- An end by the runner's limit is no answer, and must be recorded as none. Section 7 says where it is.

## 4. The gate

`deterministic_test_layer_gate` places a module by its path and `host_test_rule_gate` reads what it
does; both run before a landing (pre-push gates 1g and 1n, the landing's preflight).

| Module | Refused |
|---|---|
| outside `tests/system/` | any reach to a source of the host, by its text or by what it takes from another module |
| in `tests/system/` | any site of `host_test_rule_gate`: a clock, a sleep, a bound, a helper with a deadline, a log read for readiness, a written port, a port let go, an order of threads |

Until no module is owed a move, the first row is judged against the commit the tree left main at,
read with the same reader: a module that reaches what it did not there is refused, and so is a new
one, unless it is one of that crate's under a new name. The hook and the preflight name main's tip
to both gates, and a lane, which names none, judges the place alone. In the place itself the count is held at
none from the first file, so a file that moves there moves clean.

There is no table, no list of exceptions and no comment that turns the gate off. How many are left
is `deterministic_test_layer_gate --owed`, and with the sites of each `host_test_rule_gate --census`,
both read from the code.

## 5. Order

1. The gate takes the place: a module there needs no row, and any site in it is red. The wait loses
   its bound. From here a lane moves its rows straight to the place, clean, and deletes their rows.
   Landed with this document's second change.
2. The table is gone, with its kinds: the reading of two trees takes its part. Layer C1det takes the
   world's modules from the same reading (`simulated_world_modules`).
3. The interoperation suites. `wz-integration-tests` and `wz-host-interop-tests` hold 321 of the 506
   `system` rows and are tests of the host whole. They move to the place, a file at a time, each
   when it has no site left. The gate does not learn the two crates by name in place of that: a crate
   it knew would be a list, and its files would be of the layer with their sites in them. A leg
   names its file by `wz_test_args`, which finds it in either folder, so a move changes no leg that
   does. Until a file moves the reading of two trees holds it.
4. The other 185 `system` rows, each judged again by section 2: 110 are modules in `src/`, of which
   51 have threads alone as their source and go to the checker or the world. A row that said
   `system` is not thereby right.
5. The count of two trees reads none in every crate, and the comparison is deleted: a reach outside
   the place is red, whatever the tree it stands on had.
6. The runners' own bounds of section 7 that are read as a red become no answer.

Done is stage 6: no module owed, no table, and no place to write an exception.

## 6. What it does not see

The gates have no types. A clock handed in as an argument passes, and so does a reach made by a
macro's expansion. A product function that itself sleeps or reads the host's clock is called by a
unit test unseen when the test names no source; the seeded runs at one digest
(`docs/design/flake-zero.md`, 5.2 and 5.3) are what finds it.

## 7. A run that did not end

Read 2026-12-24, in the code of the readers and in the hosted runs of the two days before.

| What ends the run | What is recorded | No answer? |
|---|---|---|
| a hosted job's `timeout-minutes` | the job and its open step conclude `cancelled`: the run of 2026-12-23 at 16:37 has two such jobs, 31 and 30 minutes long, each with a red `Budget margin` step beside the lane's, which judges the job's clock | yes: `lane_verdicts.py` takes no verdict and drops the pass its key held, `commit_verdict.py` says `unjudged`, `verdict_ledger.py` counts it as no word |
| a person or a later run | `cancelled` | yes, the same |
| a step's own `timeout-minutes` (two steps, zenoh-pico's programs on the DLL) | the step fails | no: a red |
| `timeout` inside a lane of `scripts/run-ci.sh`: C1mq's two legs, Layer Ewirez's witnesses, the QEMU rows | exit 124, which its lane reports as FAIL; the QEMU rows alone say it was the time | no: a red |
| a conclusion `timed_out` | `lane_verdicts.py`, `commit_verdict.py` and `hosted_ranges.py` read a fail, `verdict_ledger.py` none | the readers disagree; no run read had one |

So a test that waits for ever in a hosted lane is recorded as no answer today, at the price of its
job: what the job had not reached has no answer either. The three rows below the second are what
stage 6 changes. Until then a file of the place is run by no leg that wraps it in `timeout`.
