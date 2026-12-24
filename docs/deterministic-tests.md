# Deterministic tests: a flake the test cannot express

Status: in progress, 2026-12-12.

It states the cause of the flake that started it, the census of
where tests touch nondeterminism, the target structure, the layer rule and the gate that holds
it, and the order of the migration. Built: the simulated world and the step tests on it, the gate
of section 5 with its first table, the seeded schedule (section 3), the dial plans and the stand-in's commands in the world, and the
moves of the modules section 8 names; the rest is the plan. The table of the system layer and its
gate (section 5) own which test sits where.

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
  (`Sim::turn`); a turn passes its local set until a pass made while the stand-in rested leaves
  it resting (`StandInInner::rests`, below).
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

**Seeds.** The seed decides the entropy, so cookies and nonces are the seed's, and the schedule:
how many waits pass before one turns the world (none to two, `MOST_DEFERRED_WAITS`), which
stand-in turns first, and, on a network the test has disorder (`Sim::disorder`, asked once its
sessions are open), the order of the datagrams queued at one end (one may overtake up to two) and
a datagram lost (one in sixteen). A test runs the fixed list `SEEDS` through `each_seed`, every
run a function of its seed, and the first seed it fails under is in the message.
`tests::sim::the_seed_decides_the_schedule_and_the_same_seed_the_same_one` holds the schedule to
the seed. A seeded schedule is what reaches the interleaving of section 1 without a second thread.

**Seams of the world.** Beside the network, the waits, the clock and the stand-in: links that wrap
the simulated ones and meet a dial plan on the session's clock (`DialLinks`, `DialPlan`: made,
held then refused, refused or made a while later, never answered), opened by
`Sim::open_dialling`; and the stand-in's commands, one body for the host's stand-in and the
world's (`StandInSession` in the test root, `Command`): the world's `StandIn::send` carries out
any of them, a close letting its end go. `Sim::rest` brings a session to rest before a test
asserts an absence, `Sim::reads_until` reads as a program's loop does, and
`Sim::steps_until_closed` steps a session to its end, the step in which it ends refused as closed.
The world's sends and waits are left out of a thread's allocation count
(`redial_heap::uncounted`), whichever form of the wait the engine makes: a build without `listen`
and `group` waits with `LinkWaits::wait`, whose copy of the entries it sorts is the world's too. A
stand-in frozen (`StandIn::freeze`) reads and sends nothing until it is let go of or thawed
(`StandIn::thaw`), when it reads what reached its end meanwhile: how a test holds one face's
answer back while another's is read. The room of the streams to a peer can be withheld and given back
(`Sim::withhold_room`, `Sim::give_room`), as a stream to a peer that reads nothing fills: a wait
for that room, the owner's (`LinkWaits::wait_room` on the stream's `room_wait`) or the sender's
(`StreamSocket::wait_writable`, which the stream link's `wait_for_room` makes), spends its whole
bound of the session's clock and finds none. What a test runs beside a blocking sender runs once
inside that sender's wait for room withheld (`Sim::beside_withheld_room`), on the test's thread:
the interleaving a second thread reached by its schedule is the script's. A datagram end has no
room to withhold: it names no wait for its room and answers room at once, as the host's UDP link
does (`UdpDriver`), since a socket takes a datagram whole. An end that named one made the
session hold a room's place for a link whose host counterpart makes none, which
`tests::on_use::an_on_use_session_makes_no_room_place_its_faces_do_not_hold` found; a seam
answers for its link kind what that kind's link answers.
`tests::sim::a_datagram_end_names_no_wait_for_room_and_has_room_whatever_is_withheld` and
`a_stream_to_a_peer_whose_room_is_withheld_takes_nothing_and_waits_its_bound` hold the seam.

**Faults of the network.** Each fault a test injects is an event a host's network makes, named by
the call that injects it; a fault with no call of its own names the call that stands for it.

| Fault | Injected by | What the engine meets | Held by |
|---|---|---|---|
| A connection dropped | `Sim::end_stream_at` | each end reads what was written to it, then the end, and takes no write | `tests::multilink_join::a_face_carried_over_a_joined_link_tells_its_own_link_went_and_goes_as_the_last` |
| A connection reset by its peer, its writes refused | `Sim::end_stream_at`, no call of its own | a stream link whose write fails writes nothing more and leaves its end to its receive (`stream_link`'s `fail`), so a reset and a drop end the link alike; a face whose own link it was goes on over a link that joined it | `tests::multilink_join::a_face_carried_over_a_joined_link_tells_its_own_link_went_and_goes_as_the_last` |
| A peer that reads nothing | `Sim::withhold_room`, `Sim::give_room` | no room on the streams to it | `tests::sim::a_stream_to_a_peer_whose_room_is_withheld_takes_nothing_and_waits_its_bound` |
| A datagram socket whose sends fail | `Sim::lose_writes_to` | each write dropped as one whose writer is gone | the tests that call it |
| Datagrams overtaken or lost | `Sim::disorder` | the queue at an end reordered, one datagram in sixteen lost | the tests that call it |
| One path slower than the others | `Sim::hold_input_at` | what the peer sends to one stream end is held in flight, so what it sends over its other links is read first | `tests::multilink_join::a_face_ended_beside_a_joined_link_tells_the_link_went_before_the_face` |

**The stream seam, its datagram half built.** `tests::listen` and `tests::one_face` were planned on a stream
listener, a second engine and a raw end beside the simulated datagram ends. Their subjects, read in the code, are the
stream link's and the listener's own behaviour: the puts of one stream batch handed where they lie
and input held across reads (`StreamDriver`), a connection past `max_faces` closed unread, one
past the accept-pending bound left on its port and one that never speaks let go (`IpLinks::open_listener`
over `StreamListen`), and a port waited on with the links. A listener and stream ends at the
level of the simulated datagram ends (`SessionLinks::open_listener` handing `SimEnd`s) would
stand in for that very code, and the tests would pass over a fake of their subject, the failure
this section names for `wz_session_mcu::memory`. So the seam is the platform's sockets, not the
links: the world implements `DatagramSocket`, `StreamSocket`, `StreamDial` and `StreamListen`
(`wz_runtime_coop::udp_link`, `stream_link`) over its network, with a bounded buffer each way
(the room of seam (d) then being that buffer's), a listen queue, and an end the test holds and
never writes, and the session opens over the real `IpLinks` with those sockets, as
`host_links(..).waited_by_owner()` opens it over the host's. Two facts shape it: the datagram
socket's `bind` takes no receiver, so the network a bind reaches is the world of the binding
thread; and a second engine on the network is stepped by the world's turn as a stand-in is, so a
test of two sessions stays one thread. The tests whose subject is the read task (its stop, its
keep-alive timing) stay with the host's threads.

Built: the datagram half. `SimUdpSocket` is a `DatagramSocket` over the network: its bind reaches
the network of the simulation on its thread (port 0 a port of the dynamic range nobody holds, an
address held refused as in use), it names the network's handle of its address as its wait
(`NAMES_INPUT_WAIT`), so the world's waits find it ready exactly while a datagram waits there, and
a read takes the datagram first in line with who sent it, cut to the buffer. `Sim::open_ip` opens
a session over the engine's own `IpLinks` of those sockets, no stream dial among them (`NoDial`),
waited on by their owner: the links claim the buffers and slots the session's arena lends them and
read and write through the drivers a host's do. The stand-in stays on its end of the network and
meets those datagrams there. `tests::sim::a_socket_of_the_world_binds_sends_and_is_found_ready_by_its_wait`
and `tests::sim::a_session_over_the_engines_own_links_meets_the_stand_in_through_the_worlds_sockets`
hold the half; `tests::arena_links` runs over it.

Built: the stream half. `SimTcpDial` is the TCP stack of one host of the world (`StreamDial`): a
dial to an address something listens at makes the connection at once and queues it on the
listener, as a host's stack completes it before the program accepts it, and a dial to one nothing
listens at is refused; its `listen` binds a `SimTcpListener` (`StreamListen`), port 0 a port of
the dynamic range, a port held refused as in use. A connection is two ends (`SimStream`,
`StreamSocket`, framed by `LengthPrefix` as the host's are), each the byte queue the other writes
into; a shut or a let-go end ends the stream, after which each end reads what was written before
it, then the end, and takes no write. Stream addresses are claimed apart from datagram ones, as a
host's TCP and UDP ports are. Each listener and end names the network's handle as its wait, ready
while a connection waits or bytes or the end can be read. The bounded buffer the plan named is not
built: room on the world's network is one fact, the test's (`Sim::withhold_room`, seam (d)): a
stream end to a peer whose room is withheld takes no byte and its wait for room spends its whole
bound; two rules of room would be two facts for one thing. The end a
test holds and never writes is a dialled `SimStream` the test keeps. `Sim::open_ip` carries
`tcp/` over these (`IpLinks<SimUdpSocket, SimTcpDial, ..>`), as the host's links carry it over
the host's. `tests::sim::a_stream_of_the_world_connects_carries_bytes_both_ways_and_reads_its_end`,
`a_stream_whose_other_side_is_let_go_of_reads_its_end` and
`a_stream_to_a_peer_whose_room_is_withheld_takes_nothing_and_waits_its_bound` hold it.

Built: a second engine stepped by the turn. A test hands an engine to the world (`Sim::beside`,
a hold): while the hold lasts each turn steps it once, bounded at nothing, beside the stand-ins
in the order the seed draws, and it moved when the network did. A wait such an engine makes
inside a turn is the turn's: it turns nothing, and the waits recorded and counted are those of
the engine the test steps. The test does not step an engine it handed over, since a turn inside
that step would step it again from inside itself; so a listener is handed over while a client's
open, which waits for the handshake, runs (`Sim::open_ip_on` opens on another host, its entropy a
stream of the seed for that host), and the client is handed over once the test steps the
listener. `tests::sim::an_engine_handed_to_the_world_is_stepped_by_its_turns_while_held` and
`a_session_of_the_world_takes_another_over_a_stream_and_hears_its_put` (`listen`) hold it.

Built: a stand-in listening on TCP. `Sim::tcp_stand_in` is a router stand-in whose port is a
`tcp/` listener of the engine's own `IpLinks` over the world's sockets, lending its session the
stand-in's slots as the host stand-in's links do (`router_links`); it starts its session over the
first stream a dial makes there, on the turn that finds it waiting. A stand-in is listening,
running or closed (`StandInLink`), and its command is taken while it runs. A turn tells a pass of
it that moved by the network's moves, which nothing but that stand-in makes while it turns,
whichever kind its link is. A test that fills a link dials one of these, as the link that fills on
a host is a stream. `tests::sim::a_stand_in_listening_on_tcp_takes_the_session_that_dials_it_over_a_stream`
holds it.

Built: sessions handed whole. `Sim::hand` hands a session over the engine's own links to the
world for as long as the test holds it (`HandedSession`): each turn steps it, as a read task steps
a host's session, and it is closed when let go of; `Sim::open_handed` opens one on a host and
hands it over. A test whose sessions are all handed over steps none of them: it calls them (puts,
gets, declarations, dials, which wait for nothing) and waits by the turns (`Sim::turns_until`,
`Sim::turns_with_time` with the clock moved each turn, `Sim::turns_to_rest` until a turn made at
rest leaves the world at rest, before an absence is asserted). The order the seed draws for each turn is the order the
sessions are stepped in, which is the interleaving two read tasks reached by their schedule.
`tests::sim::a_handed_session_is_stepped_by_the_turns_and_closed_when_let_go_of` holds it.
`tests::listen`'s tests of what the listener takes, keeps and lets go and `tests::one_face` run
over it. `tests::app_listen`, planned
here, needed none of it: its session listens over the program's transport, which is its links,
and it took only the world's clock and entropy.

Built: a read on the test's thread. Where what one read does is the subject (how many reads a
batch takes, what one read hands out, which faces it turns, what its wait names), the session is
not handed over: the test reads it as a program does where no read task runs, and the reads'
waits turn the world (`Sim::reads_until`, which answers how many reads it took). A client's open
waits on the listener's answer, so the listener is handed to the world while a client arrives and
the world comes to rest, and is the test's again after (`Sim::beside` let go of). The world
records each wait a session asks with the inputs it names (`Sim::take_asked_waits`,
`AskedWait`): an idle listener's one wait names its port and its link together, bounded by the
idle wait, where the host held it by counting wakes over half a second;
`tests::sim::a_reads_wait_is_recorded_with_its_bound_and_the_inputs_it_names` holds the record on
a lone link. A session opens on a host of the world under a policy and key ids of its own
(`Sim::open_ip_keyed`, the one open `Sim::open_ip_on` goes through), and a stand-in announces
itself as the node it is told (`Sim::stand_in_announcing`, a peer where the shared key ids' rule
sends a router another form). Every test of `tests::listen` and of `tests::shared_key_ids`
runs in the world. What stays on the host is `tests::listen_host`: the quiet read a listener's
read task enters on a thread of its own, which no read on the test's thread enters (a program's
read returns once its turn is done), and the keep-alives that read sends. The read task and the
host wait that ends its run are its subject, and its verdicts are read off what the read task
counts of itself (section 11).

Built: the world behind the pico ABI (`wz-capi-pico`'s `sim_world`). The engine's world is a
module of `wz-capi-coop`'s tests, which another crate does not reach, and the pico ABI opens a
cooperative session over one type of links, `PicoLinks`: the host's sockets, or with
`app-transport` the program's transport (`EitherLinks`). So the plan to put the world's ends
under `z_open` would have changed the library's type; the twin uses the one seam the ABI has for
a network that is not the host's, a transport the program supplies (`zext_transport_*`). The
world is that program: an in-memory network of streams between the transports it makes, one a
session, which pairs a dial with the listener's accepted link before the dial is answered,
delivers each send to the other end (a full end answers would-block, and its drain tells the
sender it may write), and tells the other end of a closed link. Each session opens with `z_open`
over its transport and without its read task (`auto_start_read_task` false), and the world's
turns step it with `zext_session_step` waiting for nothing; a pass that carried no byte, dial or
close moved nothing. A dial's open is the one call that waits on a peer, so a send made while an
open is under way turns the world to rest before it returns, as the peer's read task would answer
meanwhile; every other send only delivers. The world rests when rest is a fact of it, not a count
of passes that carried nothing (`World::rests`): no transport but an opening session's owes
anything, which its table answers (`AppLinkTable::rests`: no byte handed in and unread, no
stream a listener accepted and its session has not taken, no byte held for the program), and no
session the turns step holds input its next read takes with no wait (`CoopEngine::holds_input`,
the fact that makes the engine's own wait none). A step can move a session on without moving a
byte, as a listener takes the stream it accepted at the end of one step and reads it in the next
(`read_faces`, `accept_links` after the walk): a rest read off one pass that carried nothing
ended the turn inside a dial's InitSyn on the accept, the InitSyn was never read, and the open was
refused at its deadline (`-102`, all four history tests). `sim_world::tests` holds the
predicate (a stream accepted and not taken, then taken with bytes unread, is no rest) and the
table's own test holds each fact; an open that fails names the streams, the transports still
owing, the sessions holding input and the steps refused.

Built: the engine's world rests by facts too (`tests::sim`). A session rests when it holds no
input its next step takes at once (`CoopEngine::holds_input`), its links owe their stacks no
write (`CoopEngine::owes_write`: the faces' facts in the direct form, the face table's
`LinkSupervisor::owes_write` in the round's), and nothing waits for it at the host the simulation
opened it on (`Net::waiting_on`: datagrams, stream bytes, a stream's end no read has found yet,
connections its listeners have not taken). A stand-in rests when nothing waits at its address
(`NetState::waiting_at`), its link holds no input, its session parked no remainder of its last
unit (`SessionLinkActions::holds_pending_batch`, a reader beside `take_pending_batch`) and owes
nothing asked of it from outside its loop (`out_of_band_owed`); a frozen stand-in, or one whose
session ended, rests. A ready task of the stand-in is no fact: its session loop wakes itself at
every pass (`yield_now`), so `any_local_ready` is always true there, and the facts its pass reads
stand for it. Rest is reached by a step (`Sim::rest`), a turn (`Sim::turns_to_rest`) or a
stand-in's pass made while the facts held that leaves them holding: the one made at rest does
what falls due at the clock's reading without input, which no fact names. The counts are gone
(the stand-in's eight quiet passes, `Sim::rest`'s four steps, `turns_to_rest`'s one quiet turn,
`step.rs`'s and `ticker.rs`'s four steps); every test that rested moved to `Sim::rest` or
`Sim::turns_to_rest`, and the handed-back engine's test waits for the push at its end and turns
once more. Held by `an_unread_end_and_an_untaken_connection_wait_for_their_readers` (a connection
not taken, or an end not read, counted as nothing waiting turns it red) and
`neither_input_waiting_nor_a_write_owed_is_rest` (with `tx-stream-owed`: a push at the session's
end, and an express put its withheld stream took no byte of, are no rest until read and written
out), with each reader's own test in `wz-runtime-coop`
(`the_faces_owe_a_write_while_a_faces_link_owes_one`, and the parked rest in
`a_held_link_leaves_the_rest_of_a_datagram_parked`). Outside an open the test turns the
world itself (`World::turns_until`, `World::turn_until` where a callback of the ABI waits and must not
panic). Guards are passes (1,024 a turn), never time, and a step of the world refused, or an
open's turn that never came to rest, fails the next wait. The links over the transport are the
engine's own (`wz_runtime_coop::app_link`), so nothing of the subject is replaced; its clock is
still the host's, which none of the tests it serves reads (the program's time base,
`time-base`, is the door for one that does). `connectivity::history_tests` runs over it.
With `entropy-source` the world gives each session a seeded source of its own
(`World::on_program_entropy`), as a program does with `zext_config_set_entropy`, and
`entropy::tests` runs it with the system's randomness refused; a package profile carries the door
with `CONFIG_WZ_CAP_ENTROPY_SOURCE=y`, as `configs/profiles/host-peer-ext-admin.conf` does.
A `tls/` link is the one draw that source does not cover: Mbed TLS takes its random bytes from
the process's own generator (its PSA generator, one for the process), so a TLS link draws from
the process and a world that runs on the program's entropy alone carries none.

**What the world does not cover**: the host's sockets and their buffers, the scheduling of
threads the engine starts, the wall clock, and other implementations of the protocol. Those are
the system layer's.

## 4. The layer rule

**Unit layer** (the default for a module): runs in the simulated world. It names none of

- the wall clock: `Instant::now`, `SystemTime`, `thread::sleep`, `PosixClock`, and an async
  runtime's clock while it runs: `tokio::time` in a test that does not itself pause it
  (`start_paused = true`, `time::pause`), or in a function of the module such a test calls. A
  paused one is virtual time, and moves by what the test's tasks wait for alone: it does not wait
  for a thread of the subject's, so a test over such a thread is not decided by its pause;
- the host's sockets: `UdpSocket`, `TcpListener`, `TcpStream`, `PosixLinks`, `host_links(`,
  `PosixTcpDial`, the host stand-in `Router::start`, and the host's Unix sockets and raw
  sockets (`UnixStream`, `UnixListener`, `UnixDatagram`, `socket2::`), and the shared test
  support's port pickers and binders (`free_port`, `refusing_port`, `bind_unautoselected`),
  each of which binds a host socket and hands back a port that is free only until another process
  takes it;
- threads of its own: `thread::spawn`, `thread::Builder`, `thread::scope`, and a runtime's
  workers or blocking pool (`spawn_blocking`, `new_multi_thread`, `worker_threads`); a thread
  the subject starts itself, such as `start_read_task`, is the subject's and not the test's. The
  `flavor` a literal names is not read;
- the host's randomness: `PosixEntropy`, `rand::`, `OsRng`, `getrandom`;
- processes: `Command::new`;
- state every test of the process shares: `env::set_var`, `env::remove_var`,
  `set_current_dir`, `static mut`. libtest runs a binary's tests on threads of one process, so
  a write there is read by whichever test the schedule puts after it.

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

`tools/wz-verify/wz-verify/src/gates/deterministic_test_layer_gate.rs`, run as
`scripts/wz-verify.sh deterministic_test_layer_gate` with `--check`, `--selftest` or `--rows`, a
text read with no build:

- **Population**, derived: every tracked `.rs` file of a covered crate whose path is a test's (a
  `tests/` or `benches/` directory, a file named `tests.rs` or `*_tests.rs`). The covered crates
  are derived, not listed: every crate with a tracked manifest below `crates/` that declares a
  `[package]`, and a file belongs to the deepest of them whose directory holds it. Each file is
  read with its comments and the bodies of its literals blanked by the language's lexer
  (`wz_corpus::strip`). In every covered crate, each
  outermost inline module of a product file that a `cfg` naming `test` compiles only into a
  test build is a module too, named by the file's path and its inline modules
  (`src/held_tick.rs::tests`); it reaches what its own text names, its file's product items
  unread.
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
  subject), the sources it reaches (`clock`, `socket`, `thread`, `random`, `process`,
  `global`), the reason.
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
  once or under load), the other 40 `pending`, each with what it reaches as its reason. On
  2026-12-07 `thread::scope` joined the thread source and `wz-session-core` joined
  `INLINE_CRATES`: nine file modules took a `system` row each, its reason read from the test,
  six rows took `thread`, and each of the
  twelve inline test modules of `wz-session-core` that reach a source took a `system` row
  naming the cross-thread subject or the host clock it measures (184 such modules across every
  crate, 172 outside it, wait for their crates to join). On 2026-12-10 the inline test modules of
  every crate joined, with the `global` source and a runtime's workers and the Unix and raw
  sockets: 267 modules took a row (265 `pending`, each reason naming the seam it is owed a
  move to; the two of `wz-integration-tests` `system`), and 80 rows took a source they reach.
  Later that day the shared test support's port pickers joined `socket`: 22 modules took a row
  and 100 rows took `socket`.
- **Census**: `--rows` prints to stdout, and writes nothing, a row for each module of the tree
  that reaches a source and has no row, in the table's form; the table is changed by a commit
  that adds what it printed.
- **Wiring**: pre-push gate 1g (`.githooks/pre-push`), on the commit a landing puts on main, so a
  table the code has left is refused before it lands; and in Layer C0 of `scripts/run-ci.sh` the
  two legs `deterministic_test_layer_gate.selftest` and `deterministic_test_layer_gate`, the
  second `--after` the first. Layer C0 alone ran it until 2026-12-10, after the landing, and a
  change of the needles landed a table with 62 stale sources that no landing was refused for.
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
  another crate `pending`, and no row to a module with one or that reaches nothing. A product
  file of a covered crate holds an inline test module, one behind `cfg(all(test, ..))` and a
  visibility, one inside a plain module, and as CONTROLs a `cfg(not(test))` module, a plain one
  and one in a comment: the three test modules alone are found, each reaches what it names and
  no product item's needle; an inline test module of another crate reaches what it names, and
  as a CONTROL a test file holds no inline test module of its own. Each source's needles are
  held one case each (an environment write, a working directory, a mutable static, a blocking
  pool, a runtime's workers, a Unix socket pair, a raw socket, each of the three port pickers),
  beside CONTROLs that reach
  nothing: an environment read, a child's environment (`process` alone), a static that is not
  `mut`, a runtime of the current thread.

What the gate does not see, by its construction: a source reached through a macro, a re-export,
an impl block in another file than its type, or a product item; a module an `include!` brings or
a `path` a `cfg_attr` gives is not walked; an inline `#[cfg(test)] mod tests` inside a product
file is in the population in every covered crate; and a `cfg` is
not read, so a source under a `cfg` no lane builds still counts.

What a system-layer module may do on the host it reaches is a second gate's, `host_test_rule_gate`
(`docs/design/flake-zero.md`, section 5.4): it waits through one guard, and its verdict is no time.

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

   Moved: `tests::ticker`, `tests::program_clock`, `tests::runtime_tables`, `tests::redial_wait`,
   `tests::dial_in_flight`, `tests::queryable`, `tests::congestion`, `tests::get`,
   `tests::direct_receive`, `tests::entity_tables`, `tests::faces`, `tests::arena`,
   `tests::held_keys`, `tests::arena_links` and `tests::app_listen` (section 8),
   each in a commit that deletes its row of the table. Moved in part, their rows kept: the get of two faces of
   `tests::face_table`, and the four tests of `tests::redial_heap` that open a session on a
   stand-in (section 8). What is left of each is on the host: the face table's three other tests,
   and the opens refused over the host's links, whose arena reservations are their subject; so
   each module keeps its `pending` row, `tests::redial_heap`'s without `thread`. They needed nothing of the world beyond
   what the step tests use. A helper that a module still on the host takes moves to the test
   root with the move of its module (`settle`, `open_under`), so a moved module opens the world's
   session under the same name and keeps no host form beside it. `tests::arena` moved split by
   subject. The plan an open is held to is the engine's over any links and any clock
   (`arena::plan_over`, the reckoning of `CoopEngine::open_holds`), so an open in the world is held
   to the plan over the world's links and clock, row for row as one on the host is to the host's.
   What is the host's own stays on the host in two modules of its own: the arena an open over the
   host's links on the host's clock reserves, a measurement of what a program on the host
   reserves (`tests::arena_host`, `system`); and what the links the engine opens on a host do
   with the buffers and slots the arena lends them, a datagram read into the lent buffer, puts
   through the one lent slot, a redial over the buffers the lost link held (`tests::arena_links`):
   the world's ends bring buffers of their own and take none the arena lends, so over them those
   tests would pass over a fake of their subject (section 3). It moved with the datagram half of
   the stream seam, over the engine's own links on the world's sockets. The next modules each need the world to grow first, in
   `tests::sim`:

   | Module | What the world needs first |
   |---|---|
   | `tests::redial_wait`, `tests::dial_in_flight` | built (`DialLinks`, `Sim::open_dialling`); both moved |
   | `tests::queryable`, `tests::direct_receive`, `tests::get` | built (`StandIn::send` of any `Command`); all three moved. The helpers that ask a get (`get::ask`) are of any engine, and the host's `settle` is the test root's, so the modules still on the host ask through them |
   | `tests::arena_links` | built: the datagram half of the stream seam (`SimUdpSocket`, `Sim::open_ip`); moved |
   | `tests::listen`, `tests::one_face`, `tests::shared_key_ids` | built: the stream seam, a second engine stepped by the turn, sessions handed whole and a read on the test's thread (section 3: `SimTcpDial`, `Sim::beside`, `Sim::hand`, `Sim::reads_until`, `Sim::open_ip_keyed`); all three moved; the read task's quiet read is `tests::listen_host`'s, on the host |
   | `tests::congestion` | built (`Sim::withhold_room`, `Sim::give_room`, `Sim::beside_withheld_room`, on streams; `Sim::tcp_stand_in`); moved |
   | `wz-capi-pico` `connectivity::history_tests` (`an_arrival_held_untold_at_a_declare_is_told_once`, `a_departure_held_untold_at_a_declare_is_told_after_its_arrival`, `a_history_is_one_state_whatever_changes_while_it_is_read`, `a_history_callback_that_reads_the_transports_completes`) | built: the world behind the pico ABI (section 3, `sim_world`), over the program's transport, since the engine's own world is another crate's test module and `z_open` opens no links but the host's and the program's; all four moved. Each session opens with `z_open` and is stepped by the world's turns from the test's thread, and every wait is a count of turns: the hand-out read once the listener of the other plane heard the change, the face gone inside a history's callback by turns the callback makes itself. The K3 test's declaring thread is its subject and stays a thread of the test, its answer awaited under `STALL`, a guard alone. The tests need the program's transport, so they run in a build with `app-transport` (the leg `app-transport` of `scripts/lib/nondefault-tests-gate.sh`, and Layer C1p32's cooperative set), not in the default one. Outside the gate's population (an inline module of a product file, in a crate the gate does not cover yet) |

   Twenty-six of the `pending` modules take the test root's `open`, `open_with` or `until`
   (the table names what each takes): a simulated pair of those helpers moves the ones among them
   that need no more of the stand-in than a push, a freeze and its tables, the rest once the
   stand-in's commands they send are in the world.
3. **System layer by nature**, kept there and brought to the rules of section 4: the slow-reader
   pool test (`tests::tx_pool`, the kernel's stream buffers are its subject), the host's groups
   (`tests::host_group`), the arena an open over the host's links reserves (`tests::arena_host`,
   a measurement of the host's own plan), the TLS provider and sessions (`tests/tls_provider.rs`,
   `tests/tls_sessions.rs`), `scout/tests.rs`, the two-thread step test, the test root while
   any module needs its host stand-in, and outside this crate the interoperation suites
   (`wz-integration-tests`, `wz-runtime-tokio`'s end-to-end tests), whose past flakes were each
   a step taken before its precondition arrived. These are the table's `system` rows.
4. **The gate** of section 5, with its ratchet table. Done.

Each migration changes test code only (`#[cfg(test)]` modules, `tests/` targets, this note, the
table and `docs/zenoh-logic-as-sce-kinds/files.md`): no byte of the library's text and no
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
| `tests::ticker` | A read with no job due takes the lock twice; a due run adds two | takes counted right after the open | counted once the session rests (`Sim::rest`: no input held, no write owed, nothing waiting at its host) | a step that takes the jobs' lock with nothing due |
| `tests::ticker` | Runs are a period apart, counted from the last run's end | wall-clock gaps of at least 25 ms | gaps of the session's clock, read by a counter the test moves with it, of at least 25 ms, the first at 25 ms or later | a job run again inside its period (a run to catch up) |
| `tests::ticker` | A job that answers `false` ends; a stopped job runs no more | wall-clock loops | the clock moved 1 ms a step; CONTROL: a job beside the stopped one runs in the same steps | a job rearmed after `false` or after its stop |
| `tests::ticker` | A job may publish on its session | stand-in thread hears the tick | the stand-in hears it at its turn | a job run under the session's lock (its publish waits on it) |
| `tests::ticker` | A slow job runs once a step | a 10 ms sleep inside the job | the job moves the clock 10 ms itself | a step that runs a job again to catch up |
| `tests::program_clock` | A lease runs on the clock the session was opened with | reads for 1.6 s of the wall clock, the program's clock still | 64 reads, the clock still: the stand-in is still the peer; then the clock past the lease ends the session | a lease read against anything but the session's clock, or a read counted as time |
| `tests::program_clock` | CONTROL: an expiry is seen when there is one | the same session on `PosixClock` | the same session on the running clock ends, and not inside its lease | a session that outlives, or ends inside, its lease |
| `tests::runtime_tables` | The tables and the runtime's cells a config reserves | sized for `PosixClock` | sized for the simulated world's clock type; every count as before | a table that leaves out a face, a port, a group or the clock's word |
| `tests::redial_wait` | A dial refused after longer than the redial wait is followed by the whole wait, counted from the dial's end | host links whose refusal moves a set clock 2 s; wall-clock loops of 5 s | the dial plan `DialPlan::HeldThenRefused(2_000)` on the session's clock, reads counted (`Sim::reads_until`), under each seed of `SEEDS` | a wait counted from before the dial: a second dial within the ten reads |
| `tests::redial_wait` | Once the clock has run the wait past the dial's end, the reads dial again | same | the clock moved the redial wait, then reads until the second dial | a lost link that is never dialled again |
| `tests::dial_in_flight` | A dial under way holds no read, no question about the peers and no close | host links whose begun dial is never answered and whose waiting dial sleeps 3 s; each call timed against 1 s of the wall clock, in a build with the read task and one without | the dial plan `DialPlan::Unanswered`, whose waiting dial fails the test where it is made; the program's reads, under each seed of `SEEDS` | a read that redials the waiting way (`SessionLinks::open_initiator`) |
| `tests::dial_in_flight` | The lost link is dialled again at once from the first endpoint, as the face's life, and a read asks the dial under way | same | same, the dials counted | a read that drives a life of its own, or begins the dial under way again |
| `tests::dial_in_flight` | An attached dial never answered is given up once the open's time is over, and dialled once; CONTROL: the dial role's link stands | 300 ms open time on the wall clock, a 5 s loop | the open's 300 ms on the session's clock, moved 10 ms a step: still dialling at 290 ms, given up after | a read that keeps no time for a dial it did not begin (`DirectSlot::wake_for_record_dial`) |
| `tests::queryable` | The stand-in's query is answered by the session's queryable outside the session's lock, the Final after the replies | host stand-in thread, reads for up to 5 s | the world's stand-in sends `Command::Query`; steps until the answers come, under each seed of `SEEDS` | a callback run under the session's lock (its own read inside it waits on it), a Final before a reply |
| `tests::queryable` | A kept query holds its Final until it is let go; a query past the Finals held is refused with no callback and ended by its Final alone | 400 ms of wall-clock reads, then the absence asserted | the session at rest (`Sim::rest`: a step made at rest leaves no input held, no write owed, nothing waiting for the session or a stand-in), then the absence asserted | a Final sent while its query is kept, a refused query left with no Final or handed to a callback |
| `tests::congestion` | The session's counters and its message reading are its links' | host stand-in thread over loopback | the world's stand-in, under each seed of `SEEDS` | puts not counted on the link, a reading the port leaves at `None` |
| `tests::congestion` | A droppable publish behind the one face's held send place is dropped at once and told, under pico's profile; CONTROL: sent with the place free | a second thread publishes while the test holds the place, its answer awaited 2 s | the publish made inside the test's own hold of the place (`holding_the_dial_send_place`), under each seed; the hold bars a wait on a face (`NoFaceWait`), so a wait there fails at once; run where the bar is kept, a debug build on `std`'s locks; CONTROL: inside the hold a wait on another face is refused where a face's lend waits | a droppable leg that waits for the place as a blocking one does: the wait's panic, not a hang |
| `tests::congestion` | Behind a blocking publish that holds its full link waiting, a droppable one asks for room within its own `wait_before_drop` under zenoh's profile and is dropped with success, closing nothing; the blocking one waits out `wait_before_close` and the session closes | a peer over TCP that stops reading; blocking publishes of 64 KiB from a thread until one stops moving for 300 ms; times on the wall clock (droppable under 1 s, blocking at least 2 s) | the publisher dials a stand-in listening on TCP (`Sim::tcp_stand_in`) and the stream to it is withheld of room (`Sim::withhold_room`); blocking publishes until one waits (the stream owes the first, the next asks for room), the droppable made inside that wait (`Sim::beside_withheld_room`); built with `tx-stream-owed`, whose stream link answers a question of room by its stream; times on the session's clock, which a withheld wait spends whole (droppable at least its 1 ms and under 1 s, blocking at least 2 s); the close stepped to (`Sim::steps_until_closed`) | a droppable publish that waits for the session, or one that asks no room; a blocking one that does not wait its bound |
| `tests::congestion` | Under pico's profile the same droppable publish is dropped at once and told, asking nothing | as above, under 1 s | as above: it takes none of the session's clock | an ask of the full link under pico's profile |
| `tests::congestion` | That droppable publish allocates nothing, with or without an encoding schema and an attachment | as above, the publishing thread counted | as above, the publish counted inside the wait (`redial_heap::counted`), the world's waits left out | a drop that copies the faces, the schema or the attachment onto the heap |
| `tests::congestion` | Beside a blocking publish on one face's full link, the droppable one is dropped on that face alone and the other face is sent it once, under either profile | a listening publisher and two clients over TCP, one stopped; the other's hearing waited for 5 s, then 300 ms more | the publisher dials two stand-ins listening on TCP (`attach_face`), the stream to the first withheld of room; what the second heard read after one turn of the world | a drop that names every face, a face with room passed over or sent the publish twice |
| `tests::get` | A get is answered and ends with its Final; its callback runs outside the session's lock | the callback steps the session from inside itself (a shared callback holding the engine); until loops of 5 s | a raw leg whose call reads the session from inside itself through the context it is lent, as a C program's callback does; reads until the end, under each seed of `SEEDS` | a callback run under the session's lock (its read inside waits on it) |
| `tests::get` | A get nobody answers ends at its deadline and not before; CONTROL: open halfway | 150 ms of wall-clock reads, then at least 300 ms to the end | the clock moved 10 ms a step: open at 150 ms, ended at 300 ms or later by the session's clock | a deadline swept late or early |
| `tests::get` | A get asked between long reads bounds the wait, ends at its deadline, and the later get's deadline is what is left | the end taken from 200 ms to under 1.5 s of the wall clock | the wait the read asks bounded at the earlier deadline (`Sim::take_waits`), open at 199 ms of the clock, ended at 200 ms; the wait left the later get's | a leg that does not lower the read's wait; a read whose wait ignores it |
| `tests::get` | Replies by kind, latest and in order, cancels, a link's loss, the table's bound, a closed session, no allocation | host stand-in thread; absence after 100 ms of reads | the world's stand-in (`Command::Answer`, `AnswerOnKeys`, `Silence`, `Close`); absence once the session rests (`Sim::rest`); the world's sends left out of the count | as each test names |
| `tests::queryable` | Keeping, answering and letting go of a query allocate nothing | the test thread's allocations counted (`redial_heap::counted`) | the same count, the world's sends and waits left out of it (`redial_heap::uncounted`): the network and the stand-in are not the session | a keep that copies the query's key or parameters onto the heap |
| `tests::direct_receive` | A record's callback runs with the session free, sees what the callback before it did, puts while the frame is lent and reads nothing from inside; a close from it ends the read and lets the link go once; a reply and a query are handed by the read itself | host stand-in thread; loops of 5 s; ten reads, then the absence asserted | the world's stand-in, under each seed of `SEEDS`; reads until the outcome (`Sim::reads_until`); the absence asserted once the session rests (`Sim::rest`) | as each test names |
| `tests::direct_receive` | A get its Final ends is handed out by the read that read the Final; CONTROL: nothing handed before it | a 5 s loop of reads | the same reads, counted, the CONTROL asserted before each | a Final whose dispatch leaves the end to a later read's sweep |
| `tests::direct_receive` | A stream of batches holds off neither the keep-alive nor the router's lease | batches for 2 s of the wall clock | a batch and four reads every 10 ms of the session's clock, for four leases | a read that looks at its timers only once its link is quiet |
| `tests::direct_receive` | Reads that find input held still end a get at its deadline and keep the lease; CONTROL: open halfway | 2 s of wall-clock reads; the end at 300 ms or later | a read every 10 ms of the session's clock, the world turned by the test, since a read on held input waits for nothing and so turns nothing; open at 150 ms, ended at 300 ms or later | a read on held input that leaves the look at the life to the next read that waits |
| `tests::direct_receive` | A keep-alive runs no bookkeeping; CONTROL: the session open after four leases | 2.4 s of wall-clock reads | a read every 10 ms of the session's clock, for four leases | a timer's verdict dispatched to the face's tables |
| `tests::direct_receive` | What a read costs: a frame in one take, one delivery a read, no bookkeeping per batch, each face turned once, the read slot tried as the build's table asks, nothing of the session for a wait on held input | counted right after the host's reads, whatever the stand-in thread had sent meanwhile; a 10 s loop | counted once the session rests, so the counted reads read only what the test had the stand-in send | as each test names |
| `tests::entity_tables` | A declaration, a key, a write filter or a listener past its table, its row, the key arena or the session's bound is refused before an id is taken, a callback minted or anything sent or asked; a row given back takes the next; each is refused as closed on a closed session | host stand-in thread; loops of 5 s; twenty reads, then nothing sent asserted | the world's stand-in, under each seed of `SEEDS`; reads until the stand-in has seen what was sent (`Sim::reads_until`); nothing sent asserted once the session rests (`Sim::rest`) | a refused declaration that sends, asks or mints anything, or keeps its row |
| `tests::entity_tables` | Each filter and each keys' listener asks an Interest of its own and is told its Final; a filter that asks nothing holds its place and is told nothing | as above | as above, each Interest and Final read off the stand-in's record in order | an Interest shared between two askers, or one told to a filter that asked none |
| `tests::faces` | The face a session stands on: the router's zid and role, one UDP link from the session's end to the router's, an outbound budget | host stand-in over loopback, the router's port | the world's stand-in, under each seed of `SEEDS`: the link from the session's host to the stand-in's address, its kind the one the world's end reports of itself, UDP, as the host's datagram link does (`SimEnd::link_subject`) | a snapshot that misses the link, names its ends wrong, or reads its kind from anything but its link |
| `tests::faces` | A watcher is told the face lost and the one dialled again, in order, with the session free; the told bits and tombs of a replaying listener follow the face across its loss and its return, under the same key and under another node's | the stand-in closed, then started again on its port (or as another node), reads until the events, loops of 5 s | the stand-in's close ends the face; a stand-in made again at its address (or as another node, `Sim::stand_in_as`); the dial again stepped on the session's clock, 10 ms a step (`Sim::steps_with_time`), past the redial wait | an event told out of order or under the lock; a tomb lost, kept twice or told twice |
| `tests::faces` | Walking the faces and noting what a listener was told allocate nothing | the test thread's allocations counted | the same count, which covers no call of the world | a row built or a ledger kept on the heap |
| `tests::arena` | An open reserves the arena its plan lays out, with the ABI's handle's place and without it, and an open by a region the plan of its config | host stand-in; the plan over the host's links on the host's clock | the world's stand-in, under each seed of `SEEDS`; the plan over the world's links on its clock (`plan_over::<SimLinks, SetClock>`), the engine's one reckoning over any links and clock | an open that reserves a plan other than the one it lends from |
| `tests::arena` | An open refused for its memory, for a limit over the build's or for limits its region was not laid out for dials nothing; CONTROL: the same open with memory dials | a probe socket on loopback read for 300 ms of the wall clock | the datagrams the network counts sent to the address the open dials (`Sim::addressed_to`), whether or not anything is bound there, read once the open returned | a dial made before the arena is reserved and the limits judged |
| `tests::arena` | An open refused after its lend (an endpoint's text too long, a drawn zid the entropy refused) gives its arena back once, every byte | a static memory shared by one run, over the host's links | a memory of its own for each seed's run (`Recorded::leaked`), over the world's links (`Sim::try_open_made_in`) | an arena kept past a refusal, or given back twice |
| `tests::held_keys` | A key the program holds takes one block with the session's own record of it and gives it back with its last holder; one past the arena or the key bound is refused and takes nothing; a closed session's keys are read, shared and let go of with no lock; a declaration lasts while a row names it, and a hold whose declaration went spares the one that took its id again | host stand-in thread, the session opened on the host's links; reads of the host's loop while the ids wrap | the world's stand-in, under each seed of `SEEDS`; a second session dials a stand-in made again at the address once the first is let go of; the reads while the ids wrap turn the world | as each test names |
| `tests::arena_links` | A datagram link over the buffers the arena lent reads where the arena holds its buffer, and gives them back when it goes | a host UDP socket sends to the link's host socket; reads for up to 5 s of the wall clock | a socket of the world sends to the link's; the datagram waits when the link reads, so one read takes it | a link that reads into a buffer of its own |
| `tests::arena_links` | Puts leave from the one slot the arena lent the link, none on the heap; a redial takes the buffers the lost link held | host stand-in thread over the host's links; loops of 5 s; the stand-in started again on its port | the engine's own links over the world's sockets (`Sim::open_ip`), under each seed of `SEEDS`; the world's stand-in, made again at its address; the dial again stepped on the session's clock, 10 ms a step | a frame built on the heap; a lost link that keeps its buffers, so the redial finds none |
| `tests::app_listen` | A listener at the build's limits opens over the program's transport | the host's clock and entropy | the world's clock and the seed's entropy, under each seed of `SEEDS` | an open at the build's own limits refused |
| `tests::listen` | A listener hears what each of two clients publishes, asks both with one get, and goes on over the other when one is lost; CONTROL: no face before a client | three sessions over loopback, each stepped by its read task; loops of 5 s | three sessions of the world on three hosts, each handed to the world (`Sim::hand`), under each seed of `SEEDS`; waits by turns (`Sim::turns_until`) | a client's face not taken, a leg missing from the get, a lost face that takes the other with it |
| `tests::listen` | A connection past `max_faces` is closed unread and one past `accept_pending` waits on its port until a handshake ends, and what the listener holds goes on; CONTROL: with room the connection is kept | a raw `TcpStream` read with a timeout of 300 ms to 3 s | a stream the test holds (`SimTcpDial::dial`), read for its end once the listener let it go, and found open once the world rests (`Sim::turns_to_rest`) | a full listener that takes the connection, or closes one inside its bound |
| `tests::listen` | A full listener counts a silent face until its lease ends, then takes a new face in its place, and every sample of both links arrives whole; CONTROL: both faces heard before the silence | the silent client's read task stopped; lease 600 ms on the wall clock | the silent client taken back from the world (its `Sim::beside` hold let go of); the lease ended on the clock the turns move, 10 ms a turn | a lost face not counted, or a link that reads into buffers another holds |
| `tests::listen` | A connection that never speaks is let go when the handshake's bound passes, not before, and the port takes the next; CONTROL: kept inside the bound | a raw `TcpStream`; 3 s of the wall clock | a stream the test holds; let go of at 300 ms or later of the session's clock, 10 ms a turn | a bound not kept, or kept too short |
| `tests::listen` | A `udp/` listener takes each client as a face of its own, and a stray datagram takes none (`udp-listen`) | host datagram sockets; a 200 ms sleep before the absence | the world's datagram sockets (`SimUdpSocket`), the absence read once the world rests | a stray that opens a face; two clients folded onto one |
| `tests::listen` | The puts of one stream batch are handed where they lie in a few reads; a read goes on with a second batch its step left held; a listener's read passes over its resting dial face | the listener stepped by the test's thread over loopback, the client stepped by its read task on a thread of its own; 100 ms sleeps for the bytes to land | the listener read on the test's thread (`Sim::reads_until`, `SessionDrive::read`), the client handed to the world, the listener handed only while the client arrives; the bytes lie in the world's stream as the write returns | one read a put; a read that ends with the second batch held; a read that turns the resting dial face |
| `tests::listen` | An idle listener's read waits on its port and its link at once; a lone stream link is waited on as a listener is | reads counted over 500 ms of the wall clock; a client's waits counted while its read task read each put | the one wait an idle read asks, read off the world's record: at least two inputs, bounded by the idle wait; the client read on the test's thread, each put read after a wait of its own, the listener's one read at rest the CONTROL | a wait of one input a millisecond; a lone link whose read waits some other way |
| `tests::listen` | A listener's walk ends at its last held row; an operation holds each face with a link and lets each go, found by its own hold alone, and runs nothing on a closed listener; a row a face left wakes for the face an attach gives it; each face is found quiet by its own look; the zid a config states is announced; a composed key past the row is counted where the session reads it | three sessions over loopback, each stepped by its read task; loops of 5 s | every session handed to the world, under each seed of `SEEDS`; waits by turns, the clock moved 10 ms a turn while a face is waited to be found quiet; the operation's places read once it returned, with nothing else running | as each test names |
| `tests::shared_key_ids` | A put, a subscriber's declaration and a get by a shared id reach a session that holds the dictionary and are dropped by one that does not; each link names its keys as its stated form says; a reply and an Interest follow the link's form; the opens a form refuses | a listener and a client over loopback, each stepped by its read task; a peer stand-in on a host thread; loops of 5 s | a listener and a client of the world on two hosts, handed to it (`Sim::open_ip_keyed`), under each seed of `SEEDS`; the peer is the world's stand-in announcing itself a peer (`Sim::stand_in_announcing`), the session read until it saw the reply or the Interest | as each test names |
| `tests::one_face` | Two nodes that dial each other at once keep one link, the lower zid's, neither seeing a face come up and go down; a second dial to a held node is refused; a node's dial role stands by for a node it holds and dials again once it is lost | twelve rounds of two threads released from one barrier; 300 ms sleeps; a port re-bound on loopback | under each seed of `SEEDS`, both dials begun before either node is stepped again and the seed's order of turns deciding which completes first, each zid order once; one face kept over 300 ms of the clock; the node made again at its fixed address of the world, the redial on the clock | a face kept at each end over different links, or a pair that keeps none |
| `tests::arena` | A link's actions lie in its cell across a redial; a link nothing holds back takes no cell of the gates; a face past `max_faces` is not attached; a session rejoins the chains its config states; the pico preset holds two liveliness subscribers; the planes and the engine lie in the session's memory; a session its lost link ended reads closed | host stand-in thread; loops of 5 s; the stand-in started again on its port | the world's stand-in, under each seed of `SEEDS`; reads until the outcome (`Sim::reads_until`); a stand-in made again at its address and the dial again stepped on the session's clock, 10 ms a step | as each test names |
| `tests::face_table` | A get is asked of every face and ends with the last face's Final | two host stand-in threads; a 5 s wait for two callbacks' ends, which a get could no longer give once it mints one callback for all its legs: the wait timed out on every run | the world's two stand-ins, under each seed of `SEEDS`; the second frozen (`StandIn::freeze`) while the first answers, the get found standing once the session rests (CONTROL), then thawed (`StandIn::thaw`) and read until it ends; its one callback, both payloads and both stand-ins' request ids read | a get ended by the first Final it reads; a leg that mints a callback of its own; a leg asked under an id its face numbers itself |
| `tests::redial_heap` | A lost link dialled again read after read allocates nothing; CONTROL: the reads dialled | host links refused once a switch was set, the host stand-in closed; a 5 s wall-clock loop until three dials | the world's links refused at once (`DialPlan::HeldThenRefused(0)`), the stand-in closed (`Command::Close`); reads until three dials (`Sim::reads_until`), then twenty reads counted, under each seed of `SEEDS` | a dial again that takes memory of the heap |
| `tests::redial_heap` | A face lost is told to a watcher of its rows with nothing allocated; CONTROL: a watcher of snapshots allocates | as above; the open over loopback refused as `NoAnswerInTime` on a loaded host | as above; reads until the face is gone counted, the world's sends and waits left out (`redial_heap::uncounted`, every form of the wait) | a row, or a list of rows, made on the heap at the loss |
| `tests::redial_heap` | A watch made after the open takes nothing of the heap; one without the plane is refused taking nothing | a session opened on the host stand-in | a session of the world on its stand-in, under each seed of `SEEDS` | as each test names |

The program clock's original also held, by its wall clock running 1.6 s, that no timer of the
engine reads the host's clock. In the world, a read's wait takes no time of the host's, so that
half is not a unit test's: it is held by the engine's build without `std` (`no_std` in
`crates/wz-capi-coop/src/lib.rs`), where the engine has no host clock to name.

## 9. Python selftests run twice

The same rule holds for the selftests of the tools under `scripts/`: a selftest is a function of
its script. Its exit code is a verdict a lane reads, and a selftest that reads the order of a set
of strings is a function of a seed Python draws at random for each process.

`scripts/wz-verify.sh python_selftest_determinism`, `--check`, `--selftest` and `--list`, the
port in `tools/wz-verify`, which runs each selftest with the `python3` of the lane:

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
  reaches). Verdicts: SAME; NONDETERMINISTIC, with the first line that differs; NOT-MEASURED,
  both runs exit 2, the status by which a selftest says it gives no verdict because what it
  needs is absent on this machine (a tool, a source), which the machine is given (a tool of
  `bx.toml`) and not the member a row; FAILING, both runs exit non-zero otherwise, outside this
  judgement and reported apart; STALLED, a run passed the stall
  guard (300 s by default, `--stall`), which is a guard named as one and judges nothing.
  `--check` prints a line per member (its verdict and its seconds) and then the count of runs,
  same, different, not measured, failing and stalled.
- **Table**: `docs/deterministic-tests/python-nondeterministic.tsv`, a header (`path`,
  `reason`) and one row per selftest known to differ. The first table is written from the
  first run of `--check`; a selftest made deterministic deletes its row, and a row is added
  only with a reason why the selftest cannot be one yet.
- **Findings**: a member that differs and has no row; a row whose member ran the same twice (the
  row is stale); a row for a path that is not a member, a second row, a row with no reason, a
  line that does not read as a row, a table with no header; a member not measured, one that
  fails both runs or stalls; a run of no selftest. A table of a header and no row is the ratchet's end and not a
  lost subject: the subject is the population, and a run of nothing is the finding for it.
- **Selftest**: fixture scripts written to a temporary directory and run through the same
  judgement with a guard of one second: a steady one (the CONTROL, SAME), one that prints a set
  of strings in its order (NONDETERMINISTIC), one that prints the paths tempfile gives it (SAME),
  one whose exit code counts its runs (NONDETERMINISTIC on the exit code alone), one that always
  fails (FAILING), one that exits 2 (NOT-MEASURED) and one that never ends (STALLED); one tabled copy that differs (no finding)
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

`tools/wz-verify/wz-verify/src/gates/python_selftest_layer_gate.rs`, run as
`scripts/wz-verify.sh python_selftest_layer_gate` with `--check`, `--selftest` or `--rows`, a
read of each script's syntax tree with nothing run:

- **Population**, derived: every tracked `.py` file below `scripts/` with a selftest entry: a
  top-level function named `selftest` or `_selftest`; what the `--selftest` branch of `main` or
  of the `__main__` block names (an `if` or a conditional expression whose test reads
  `--selftest` or a `.selftest` flag, its `else` under a `not`; the value a table of modes keys
  by `--selftest`); in a file named `test_*.py`, each top-level function named `test_*`.
- **Reach**, derived: from the entries, a call whose dotted name, every import alias resolved
  (`import subprocess as sp`, `from time import sleep`), is one of a source's. The read follows,
  to a fixed point, what each unit it reaches names: a function or class of its own file, a
  method of its own file or of a file it imports, and a function or class of a module it imports
  from its own directory or from `scripts/lib` (`from m import f`, `import m` then `m.f`,
  `from m import *`). A method call is read by the method's name and reaches that method of each
  class of the file the reach has named (through a call, a base or a value), one it inherits
  included. A class reaches what its body and its dunder methods call; a file reached runs its
  top level; a name a function binds itself hides its file's item of that name; in a file that
  postpones its annotations (`from __future__ import annotations`), what an annotation names is
  no reach. Each source a script reaches carries the trail from an entry to the call, and the finding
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
  the file's own directory, a generator built with no seed, a method of a class named after the
  call, an inherited method, an annotation the file evaluates; and, held to reach nothing, the
  CONTROL (a selftest that calls no source, its source in a comment and a string, the other
  branch of `main` naming one), a nested function hiding the file's function of its name, an
  imported function that reaches nothing, a seeded generator, a method of a class nothing names
  and a postponed annotation. Against a table that declares
  them it is green; each finding above is driven from it, and an empty population and a table of
  no row are each refused.

What the read does not see: a dynamic call (`getattr`, a function looked up in a table built at
run time, `importlib`), `exec` and `eval`; a source bound to a plain name by assignment or handed
on as a value and called under another name; a read of the environment; a write to the file
system; the code of `main` outside its `--selftest` branch. A method call is joined by its name to every
named class of its file that has the method, so a method of the same name on another named class
joins it too: the read errs to reaching, and a `pending` row it gives is the review's to confirm.

## 11. What the system-layer modules keep

Section 6 step 3: each module that keeps real I/O by nature, brought to section 4's rules. Its
subject stays on the host; what changed is that every verdict is a state observed, never a while
of the wall clock, and a deadline only names a stall (`STALL`).

| Module | What it held before | Now | The line whose change turns it red |
|---|---|---|---|
| `tests::tx_pool` (threads) | the slow stream judged full once its link had owed a frame for 300 ms (`STILL`); a droppable publish answered within 1 s; the blocking publish not finished after a 300 ms sleep, and the session taken at most 15 times in it | the publisher's read task stopped once the slow link owes, so nothing but a publish writes the rest of its frame and the slot stays held; the droppable publish begins no wait for a slot (`Takes::slot_waits_begun`); the blocking one is seen to begin one, on the slow link, bounded by what is left of its `wait_before_close` (`slot_wait_on`, `slot_wait_bound_ms`); the session answers while it still waits; each dropped sample is absent once the blocking one sent after it on the same stream arrived. A try the kernel ends by giving the slow stream room (`slot_wakes` moved, or the link no longer owing) is counted and the stream filled again, at most 32 tries | a droppable publish that waits for a slot; a blocking one that holds the session or waits on a clock; a dropped sample sent |
| `tests::tx_pool` (one thread) | the same 300 ms window, and a droppable publish answered within 1 s | the look at the owing link and the droppable publish made in one call of the publisher's thread, where nothing else writes the link's frame; the droppable publish begins no wait | the same |
| `tests::listen_host` | a put repeated with a 10 ms sleep until the listener heard it; a quiet read judged under way 50 ms after its face was found quiet; the connection taken within 3 s of its dial; the read task stopped within 2 s; no bookkeeping over 2.7 s of sleep after a 500 ms one; the link up after a 3 s sleep | the read task counts what it does (`Takes`, test-only): the waits its quiet read begins and the bound of each (`quiet_waits_begun`, `quiet_waits_ended`, `quiet_wait_bound_ms`), how each quiet read ends (`quiet_ends_ready`, at a port's or the clock wake's readiness; `quiet_ends_at_deadline`), and the KeepAlives its faces send (`keep_alives`, each `Emitted` verdict of a link's keep-alive timer). A put is made once the client's write filter on the key has opened, which the listener's subscriber opens; the connection is judged by the quiet read under way ending at the port's readiness and none at its deadline; the stop by the bound the waiting quiet read was asked (at most `idle_wait_ms`) and that wait having come back once the stop returns; the bookkeeping and the link over a count of KeepAlives sent (eight past the bring-up's two), with a lost face ending the wait. `STALL` names a wait that never comes | a quiet read that leaves the port out of its wait; a quiet deadline without the session's wait bound or without the pump's keep-alive; bookkeeping run at a face's keep-alive |
| `tests::host_group` | a put repeated until the second heard it (the quiet read beside a group is `tests::quiet_read`'s, in the world), under a five-second deadline | the sender's write filter on the key opens once the receiver's subscriber is known to it; the put is then made once and its arrival waited for; the deadline is `STALL` | a put sent before, or never after, the subscriber is known |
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
| `wz-integration-tests` `it::wz_declared_commander_zenohd_target_matrix` (`passive_hold`, on the host process and the Zephyr image) | the status of a peer judged not held by a session that only claims its zid after 2 s more of the node running with it (`CLAIM_WINDOW`, "many ticks") | the status is read once the node has said the claimant's session is up: each target says so after the tick of the same pass (the host's `RunningNode::drive` logs the session after `node.tick`, the image's `say_accepted` runs after `node.tick`), and that tick handed the connect manager the proven peers of every running session (`report_inbound`, then `ConnectManager::tick`, which mirrors what the status reads), so a shell that took a claim for a proof holds the session there; the window and its constant are gone | a session whose key does not prove the zid it claims held as that peer's |
| `wz-integration-tests` `it::wz_router_hat_serves_a_wz_client_the_way_the_sce_zenoh_inbox_does` (`wz_router_hat_replays_a_token_that_was_there_first_only_to_a_subscriber_that_asked`) | the router judged to hold bob's token 1 s after bob said he declared it; the subscriber without history judged not shown it after a 4 s window (`QUIET`) | the router holds bob's token once a witness session's subscriber with history on his key is told of it, by the replay or by a push, either of which is the router's; the subscriber that asked history is started after that. The control is a session opened as a library: a subscriber without history on `sce-mesh/1/up/*`, then on the same session one with history on `sce-mesh/1/fence/*`, a key no token holds. The two interests leave on one link in order and the router reads them in that order, so the end of the second's history (`LivelinessSubscriber::history_complete`, the router's final for it, which it sends whatever the dump holds) comes after anything it sent the first; the absence is judged then, and the wait is `STALL` | a router that replays a token to a subscriber that did not ask for history |
| `wz-integration-tests` `it::pico_link_qos_on_wz_capi` (`StreamProxy`, the relay the congestion and cut legs run through) | the acceptor polled a non-blocking listener every 10 ms to see its stop; each pump read with a 20 ms timeout and, while stalled, slept 5 ms a round | the acceptor waits in `accept` and the relay's drop dials it once after saying it stops; a pump that holds waits on a condition variable that `stall(false)` and the drop wake (`ProxyShared::wait_while_stalled`), and a pump's read blocks until bytes come or the cut or the drop shuts its socket down. A stall set while a pump waits in its read takes effect after that read's bytes are carried. Not changed: the C probe's `FULL_US` (a blocking put in the call for 300 ms is the link judged full), since zenoh-pico says nothing of a put waiting for its link | a relay that stops reading what it should carry, or carries what it should hold |
| `wz-integration-tests` `it::zenoh_c_shm_and_advanced_on_wz_capi_c` (`observe_publisher`, `drive_subscriber_against`, `observe_with_z_sub_shm`) | the capture read a settle window (0.5, 1.5, 2.5 or 3 s) after the first sample, so a leg asserting the absence of `@adv` traffic or comparing the tags of several samples had them in it | the capture is read once a count of the continuous publisher's samples has arrived (`wait_for_lines`: 1, 2, 3 or 4 where the window was 0.5, 1.5, 2.5 or 3 s, the publishers putting once a second), so what is read spans the publisher's own seconds and not this host's; the timeout only names a stall | an `@adv` sample delivered to a wildcard subscriber; a sample whose buffer type or slices differ between the arms |
| `wz-integration-tests` `it::wz_declared_group_pico_interop` (`the_multicast_node_reassembles_a_put_pico_cuts_into_fragments_and_drops_one_too_long`) | a put past the reassembly slot judged dropped by no `len=5000` line 3 s after two such puts | the node says the chains its reassembly gave up: `GroupState::chains_dropped` counts each `ReassemblyDropped` and each chain a `ReassemblyTimeout` evicts, and `HOST-WZ-GROUP` says it as `chains_dropped=` before `members=`. The test waits until the count is two past what it was before the puts, and a chain given up is never kept after, so the capture is final then. The unit test `the_state_counts_every_chain_its_reassembly_gave_up_and_nothing_else` holds the count. The count is 4 bytes of the group state's `.bss` and one add per chain given up, in the fixed-memory node's group plane only, which the zenoh-pico preset does not link | a put longer than the slot kept; a chain given up and not said |
| `wz-integration-tests` `it::wz_declared_group_pico_interop` (`the_multicast_node_keeps_the_latest_sample_a_pico_publisher_puts`) | the stranger's key judged absent from the node's samples after a 1.5 s window | the node says the puts no subscription of it took. The subscribers' dispatch (`SubscriberPeer::dispatch_iteration_event`) returns how many of an event's Pushes reached no row (none matched, the key gate refused it, or it was dropped before a match), `SlotObserverOf::dispatch_event` returns that, `GroupState::pushes_untaken` counts it and `HOST-WZ-GROUP` says it as `untaken=` before `members=`. The test reads the count once the node has kept the publisher's second sample, after which the publisher's puts are taken, and waits until it moves: a put of the stranger's reached no subscription, and a put the node had kept would not have moved it. The unit tests `the_slot_fan_says_how_many_pushes_no_subscription_took` (an unmatched key and an undeclared id counted, the matched Push not) and `the_state_counts_every_push_no_subscription_took` hold the count. The count is 4 bytes of the group state's `.bss` and one add per event, in the fixed-memory node's group plane; the dispatch's result is a register on every path that calls it, which the zenoh-pico preset's registry does not read (a compare and an add per Push it receives, unless the optimizer drops the unread result) | a put on a key the node does not subscribe to kept; a put no subscription took and not said |
| `wz-integration-tests` `it::wz_router_lists_a_pico_multicast_member_in_its_sessions` | the first GET made 600 ms after the admin legs were hosted, for the router's own beacons to come back from the group | the group link counts the datagrams its own send socket sent that it read past (`UdpDriver::own_datagrams_read_past`) and says the first in the log, once for the link (`udp group link from <src>: reads past its own datagrams`); the first GET is made once that line is in the router's capture, so an own beacon has come back and been kept from the session. The unit test `a_link_reads_past_what_its_own_send_socket_sent` holds the count (the own datagram counted, the member's not). Not through the stats registry: its multicast partition is upstream's shape (`MulticastMetrics`), which has no key for a datagram the link read past, and the test's router is built without `transport-stats`. The counter is 8 bytes of the host runtime's UDP driver (`wz-runtime-tokio`), which neither the zenoh-pico preset nor the fixed-memory node links | a router that admits its own beacon |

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

`it::wz_declared_group_pico_interop` keeps no window: its last, the 1.5 s before the stranger's key
was judged absent, is fenced by the count of the puts no subscription took (the row above). A fence
by a later kept sample, as `it::wz_declared_node_zenohd_interop` uses, was not open to it: the
stranger and the kept publisher are separate pico peers on a group, with no order between them.

Kept, with what would retire each:

- `it::zenoh_c_ext_families_twice_and_diff` (`gossip_multihop_links_the_chain_identically_on_wz_and_libzenohc`)
  keeps the C probe's three seconds of unchanged links before it prints them, and the 150 ms after
  each open. The verdict is a comparison with the real `libzenohc`, whose API says nothing of
  gossip (only `z_info_peers_zid`, a snapshot), and the claim on the multihop-off arm is that a
  link does not come: on the reference arm no event can end the wait, as with
  `it::wz_tls_close_on_expiry_zenohd_interop`'s adjudicator.
- `it::pico_link_qos_on_wz_capi`'s C probe judges the link full by a blocking put that stays in
  `z_put` for 300 ms (`FULL_US`), and `SLOW_US`: zenoh-pico reports nothing of a put waiting for
  its link, so the probe has only the wall clock on that arm.

## 12. The emulator's clock

The Zephyr and bare-metal lanes boot their images under QEMU, and an image measures time: its
leases, its retransmissions, its handshake deadlines. Without `-icount` the guest's clock is the
host's, so the time an image's own work takes in guest time grows with the load on the host, and a
deadline the image sets over that work fires on one run and not on the next. Layer Qz was red on
most hosted runs for five days through this: the session fixture the acceptor image answered with
gave a lease of 0 ms, which the host tests' frozen clocks never let expire and which the board
clock under QEMU expired whenever a tick fell between two reads. The image was wrong; the clock
decided on which run it showed.

`scripts/qemu-arm.sh` is the one way the tree starts `qemu-system-arm`: the run-ci lanes, the
cargo runners of the deploy crates and the integration test that boots the Zephyr admin image.
The caller states what to boot; the wrapper adds the clock.

Each instruction advances the guest's clock by 2^S ns. S is the largest shift at which the guest
runs at least as fast as its board at one instruction a cycle (5 for the 25 MHz mps2 machines and
the 16 MHz microbit), so a deadline the board meets is met here and the image's interrupts arrive
about as often per instruction as on the board. A machine the wrapper has no clock for is refused.

- A CLOSED guest (no network, or `-net none` / `-nic none`) runs with
  `-icount shift=S,align=off,sleep=off -rtc clock=vm`. An idle guest jumps to its next deadline,
  so the guest's whole timeline is a function of the image and its arguments: a deadline that
  holds, holds on every run, and one that does not fails on every run. The host's load changes how
  long the run takes and nothing the guest sees.
- An OPEN guest (any other network) has a peer on the host that keeps real time. It runs with
  `-icount shift=S,align=on,sleep=on -rtc clock=vm`: QEMU holds the guest's clock to the host's
  (it waits when the guest runs ahead) and an idle guest waits in real time. The guest is then its
  board talking to a real peer: its work takes the instructions it takes at the board's rate, and a
  lease it holds a silent peer to expires in the peer's real time. A host too loaded to emulate
  the board's rate leaves the guest's clock behind the host's, so the guest's deadlines fire late,
  never early; the peer's deadline on a guest the host starves is the direction that stays open.

The first cut gave an open guest shift 0 without align, a clock that could never run ahead of the
host's. It ran far behind instead: the bare-metal lwIP node polls without sleeping, so its clock
advanced one nanosecond an instruction, a fifth of real time, and Qa.tcp.39 saw a silent peer
still listed 20 s after it went quiet. Holding the clock to the host's, at the board's rate, is
what a board does.

QEMU 8.2's manual describes `sleep=` the wrong way round; what QEMU does is what the wrapper
relies on: `align=on,sleep=off` is refused as incompatible, and sleep=off is the jump.

`scripts/lib/qemu_guest_clock_gate.py` refuses a start of QEMU anywhere else: a
`qemu-system-<arch>` followed by an option in any tracked script, runner, hook or test, comments
removed. `scripts/host-bench/mcu_speed.py` builds its argv from a name it is given and states its
own clock (shift 0, sleep=on: a figure there is a count of instructions, read on the platform its
table pins), which its selftest holds.
