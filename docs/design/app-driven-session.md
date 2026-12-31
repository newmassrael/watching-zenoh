# The application-driven session (lane A-prime)

Status: design, 2026-11-30, on the integration base `f5814f3c6f`. Nothing here was built or run by
this lane; every claim about the code is a reading of that base, cited by file and function.

## 1. The property

A session of the pico C ABI is driven in one of two ways, chosen when it is opened:

- **by the library** (today's default in the multi-threaded arm): the read task the library starts
  reads the links, keeps the lease, sends the keep-alives, dials a lost link again and runs the
  callbacks on a thread of its own;
- **by the application**: none of that runs unless the application calls into the library, and
  every call the library makes into a link is made on one thread, the session's *drive thread*.

The property this note designs, and the tests in section 10 hold, is:

> **P.** In a session opened in the application-driven mode, every call the library makes into the
> program's transport (`open`, `send`, `close`, `drained` of `zext_transport_t`), including the
> ones a reconnect, a keep-alive, a lease expiry and a close make, is made on the drive thread,
> inside a call the application made on that thread (`z_open`, `zext_session_step`, a put, a
> declaration, a get, `z_close`). The library starts no thread
> for the session.

Why it matters: an integrator that hands the library its own network stack through the transport
door commonly holds that stack to a thread rule (every call into it from the one thread that owns
it). A library thread that sends a keep-alive or redials through the stack breaks that rule, and so
does a put made on another application thread that writes through the stack on that thread.

P is stated for the program's transport because that is where a thread rule exists. Over the host's
own sockets (section 5.4) the mode gives the weaker, still useful guarantee that no library thread
touches a socket.

## 2. What the base already has

Read on `f5814f3c6f`; the brief's facts were read on an older main and miss most of this.

| fact | where |
|---|---|
| A session of the multi-threaded arm may be opened without its read task (`auto_start_read_task` false) | `crates/wz-capi-pico/src/session.rs` `open_request` (`let start_read_task = options.is_null() \|\| (*options).auto_start_read_task;`) |
| Such a session is stepped by the application with `zext_session_step(session, timeout_ms)`, refused with `ZEXT_ERR_READ_TASK_RUNS` (-18) while the read task runs | `crates/wz-capi-pico/src/session_step.rs` `zext_session_step`, `crates/wz-capi-port/include/zext.h` (the periodic run API section) |
| The port's step: `SessionDrive::step_once(most_ms)`, `Unsupported` unless an engine says otherwise | `crates/wz-capi-port/src/drive.rs` `SessionDrive::step_once`, `StepRefused` |
| The cooperative engine's step and its read task run one body: the task loops `read_on_task` (direct form) or `read(false)` (round form), the step calls `read_for_program(most_us)`, which ends at its door or is `read_direct(most_us)` | `crates/wz-capi-coop/src/engine.rs` `ReaderBody::run`, `impl SessionDrive for CoopEngine` `step_once`; `crates/wz-capi-coop/src/engine/direct.rs` `read_direct`, `read_on_task`, `read_faces(task, most_ms)` |
| The step reads, keeps the lease, redials and hands out on the caller's thread; a lease that lapses between steps is redialled by the steps | `crates/wz-capi-coop/src/tests/step.rs` `a_lease_that_runs_out_between_steps_is_dialled_again_by_the_steps` and the four tests beside it |
| The read task is the only thread the engine starts for a session | `crates/wz-capi-coop/src/engine.rs` `CoopEngine::start_reader` (the one `os::spawn` of the engine, called from `SessionDrive::start_read_task`) |
| A time the program supplies (`zext_time_base_*`, `zext_config_set_time_base`), read at each step | `crates/wz-capi-pico/src/time_base.rs` module doc |
| The package's Windows DLL is the `host-peer-ext` preset on the cooperative engine over the system's own calls, multi-threaded arm | `configs/profiles/host-peer-ext.conf` (`CONFIG_WZ_ENGINE_COOP=y`), `scripts/lib/pico_windows_package.py` (the DLL is the cooperative engine; a tokio profile is refused) |
| A pico ABI test world over the program's transport, stepped from the test's thread | `crates/wz-capi-pico/src/sim_world.rs` |

So the step door, the open option that leaves the read task off, one step body with two drivers,
and the dues served inside a step already exist. What does not exist:

1. **A mode that is a commitment.** `auto_start_read_task` false means "not started at the open";
   `zp_start_read_task` may start the task later (the declare-then-start pattern the periodic run
   API describes). Nothing tells the library that this session must never be driven by a thread of
   its own, so nothing can refuse a start, and nothing can bind a drive thread.
2. **P for calls made on other application threads.** A put, a declaration, a get or a close made
   on thread B of a session stepped on thread A writes through the link on thread B today: the
   cooperative app link calls the program's `send` from whatever thread writes
   (`crates/wz-runtime-coop/src/app_link.rs` `Held::send_once`, the module's one
   `port().send` call), and `AppTransport::perform` calls the program's `close` and `drained` on
   whatever thread performs (`crates/wz-session-core/src/app_transport.rs`).
3. **A step that tells the application when to step again.** `zext_session_step` answers `Z_OK`
   and nothing else, so an application that sleeps between steps must guess its period against
   the session's keep-alive interval.
4. **Stale text.** `zext.h` (the periodic run API section, "on Windows, the only engine") and
   `docs/periodic-run-api.md` ("so on Windows a session runs on the tokio engine") say the tokio
   engine runs on Windows, which the package DLL no longer does.

## 3. The mode, chosen at the open

A config door, beside `zext_config_set_time_base`, since the mode is a property of the session the
config opens:

```c
typedef uint8_t zext_drive_t;
#define ZEXT_DRIVE_LIBRARY     0  /* the read task drives the session (default) */
#define ZEXT_DRIVE_APPLICATION 1  /* the application steps it; one drive thread */
z_result_t zext_config_set_drive(z_loaned_config_t *config, zext_drive_t drive);
```

- Default (no call, or `ZEXT_DRIVE_LIBRARY`): exactly today's behaviour, including
  `auto_start_read_task` and a later `zp_start_read_task`.
- `ZEXT_DRIVE_APPLICATION`: `z_open` starts no read task whatever `auto_start_read_task` says
  (a program that passes NULL options, whose default starts the task, gets the mode it asked for).
  The thread that calls `z_open` becomes the drive thread (section 4).
- Answers: `Z_OK`; `Z_ERR_NULL` for a NULL config; `Z_EINVAL` for a value that is neither;
  `ZEXT_ERR_UNSUPPORTED` for `ZEXT_DRIVE_APPLICATION` in a build of the tokio engine, which runs
  the session on a thread of its own. A second call replaces the first.
- Declared, like `zext_session_step`, in the multi-threaded arm only
  (`#if Z_FEATURE_MULTI_THREAD == 1`, `#[cfg(feature = "multi-thread")]`). In the single-threaded
  arm there is no read task to rule out; section 12 names that arm's residue.
- It needs no new capability switch: it is part of the step door's surface, which the
  `multi-thread` feature already carries in every preset that has it, `host-peer-ext` included.
  The new exports are counted by the census lists that count `zext_session_step` (section 11).

The config keeps the mode in `ConfigState` (`crates/wz-capi-pico/src/config.rs`, a `drive` field
beside `time_base`, copied by the config's clone as `time_base` is), and `open_request` reads it.

## 4. The drive thread

- **Bound at the open** to the thread that calls `z_open`: the open's dial and handshake already
  call the transport on that thread, so no other choice keeps P from the first call. The session's
  handle keeps it (`PicoSessionHandle`, `crates/wz-capi-pico/src/session.rs`, a field
  `drive_thread: Option<ThreadId>`, `None` for a library-driven session), with the identity of
  `wz_platform::os::current`.
- **Refused off the drive thread**, with a new code `ZEXT_ERR_NOT_DRIVE_THREAD` (-20) and nothing
  done: `zext_session_step` and `z_close` of an application-driven
  session. These are the calls whose work is the drive's (a step reads and dials, a close writes the
  Close and closes the links), so a call from elsewhere cannot be done without breaking P and is not
  deferred: the application learns at once that it called from the wrong thread.
- **Refused in the mode**, with a new code `ZEXT_ERR_APP_DRIVEN` (-19): `zp_start_read_task`.
  `zp_stop_read_task` answers `Z_OK` (there is nothing to stop) and `zp_read_task_is_running`
  answers false.
- **Made off the drive thread and accepted**: a put, a delete, a publisher's put, a declaration, an
  undeclaration, a get, a liveliness token, a batch flush. Their wire bytes are not written through
  the link on the calling thread but held for the drive thread (section 5). A put's delivery to the
  session's own local subscribers runs inside the put, on the calling thread, as in every arm today
  (no link is called for it).
- **Shared transport.** One transport may carry several sessions, of either drive and of several
  drive threads, opened in any order. Which thread may call the program is each link's, not the
  transport's: a link's row of the table keeps whether its session is driven and by which thread, a
  listener's is given to the links it accepts, and each call is judged by the row it is for.

## 5. Link calls off the drive thread

### 5.1 The gate, in the transport every engine reads

`AppTransport` (`crates/wz-session-core/src/app_transport.rs`) is the one place every call into
the program passes: `begin_open` (`port.open`), `perform` (`port.close`, `port.drained`), and the
cooperative link's `Held::send_once` (`port().send`). It gains a gate:

- The ABI's reader of the calling thread's word (`fn() -> usize`,
  `wz_platform::os::current_word`), given by a builder, `AppTransport::with_thread_reader`, which
  the pico ABI's `zext_transport_new_in` (`crates/wz-capi-pico/src/app_transport.rs`) calls.
  `AppTransport::new` is unchanged, so its other callers (the tokio link, the test transports) are
  untouched, and a session cannot be driven over a transport given no reader. The session core
  stays free of any thread type.
- `SessionTransport::driven_on(word)`: the links the session opens are that thread's, each row
  marked at its open before the program is asked (`AppLinkTable::drive_on`), and
  `AppTransport::end_drive(word)` once the session has let them go.
- `perform` performs the wakes from any thread and leaves queued every `Due::Close` and
  `Due::Drained` of a link another thread drives (`AppLinkTable::next_due_of`), so their order among
  themselves is kept.
- `AppTransport::settle()`: performs what is queued. Called on the drive thread at the start of
  every wait and every flush of the cooperative links (5.2), so whatever a call on another thread
  left is done at the next step.
- `begin_open` off the drive thread does not call the program and answers the link refused. No
  path reaches it there (a dial is made by the open or by a step), so this is the gate's closed
  default, which a unit test holds.

### 5.2 The cooperative app link

In `crates/wz-runtime-coop/src/app_link.rs`:

- `Held::send_once` off the drive thread takes no send ticket and calls nothing: it answers that the
  program took nothing, without the table marking the link blocked (a blocked mark waits for the
  program's writable event, which a program never called would never send). `Held::send_all` then
  holds the bytes as the link's remainder (`AppLinkTable::hold_remainder`), as it holds what a
  program takes only part of today, and wakes the transport's wake.
- A step on the drive thread finds that remainder: `AppWaits::ready` already counts an open link
  that holds a remainder as ready ("which a step offers and no later call of the program's
  announces"), and `AppStreamSocket::try_read` flushes it before it reads. So a step bounded at
  nothing writes it, and a step waiting on the wake is ended by it. `Held::flush` and
  `AppWaits::wait` call `AppTransport::settle` first.
- Room: a held remainder is bounded by the link's quota (`APP_LINK_QUEUE_BYTES`). A put, on any
  thread, that finds no room fails at once and waits for nothing (5.5).
- Datagram and group links (`AppDatagramSocket::send_to`,
  `AppGroupTransport::send_to_group`, `try_send_to_group`) go whole or not at all, and the
  remainder is a byte stream with no datagram boundaries. Off the drive thread their send is not
  made: the link keeps the datagram for the next step (5.7).

### 5.3 What this does not change

The engine's own send paths (`CoopEngine::live_to_publish`, `send_through`, `live_on_link` in
`crates/wz-capi-coop/src/engine.rs`) are unchanged: they write to the link as today, and the link
decides whether the program is called now. The tokio engine carries no
program's transport, so it has no app link and refuses the mode (3).

### 5.4 Over the host's sockets

A session over the system's sockets in the mode starts no thread: every socket call is made inside
a call of the application. A put on another application thread writes its socket on that thread, as
a program of zenoh-pico's single-threaded arm does when it calls from two threads; the system's
sockets have no thread rule. Holding those writes for the drive thread too would be the engine's
send paths staging bytes per face, a change of the engine's transmit walk that this lane leaves to
section 12.

### 5.5 No call waits for a program event (B1)

A host may deliver the program transport's events (connected, writable, received, closed) through a
callback on the same thread the application steps on. On such a host any call on the drive thread
that waits for one of those events never returns: the event can only come once the call has. So in
this mode no call of the library waits for a program event, on any thread:

- **The open starts the dial and returns.** `z_open` of an application-driven session dials its
  first endpoint (the transport's `open` is called on the drive thread) and returns `Z_OK` with the
  session opening; the handshake runs in the steps that follow, as a redial's does. The cooperative
  engine's open loops `open_turn` and `open_wait` until the link is up
  (`crates/wz-capi-coop/src/engine/direct.rs` `CoopEngine::open_links`); in this mode it stops after
  the first `drive_link(.., LinkInput::Open, ..)` and its `pay_site`, and the dial face's slot is
  left to `read_faces`, which already completes a handshake begun by a redial. A config the open
  would have to scout for (no locator) is refused with `ZEXT_ERR_UNSUPPORTED`: a scout waits for its
  answers. The application learns the session is up from the step report's `faces_up` (6.2).
- **The open does not wait for a listener either.** A listener (stream or datagram) whose open the
  program answers `ZEXT_LINK_WOULD_BLOCK` is kept under way, as a dial is: the open's links ask
  the program without waiting (`app_link::open_port`), the listener answers
  `LinkListener::opening` with `PortOpen::UnderWay`, and `LinkSupervisor::accept_at` asks it for
  no connection until the program reports it. The first step after `CONNECTED` listens on it;
  until then it is not listed as listening (`LinkSupervisor::ports_listening`), so it makes no
  partial connectivity, and a dial no endpoint answers rests on it only while it may still listen
  (`Core::rest_or_require`). The step that hears `CLOSED` retries it as the open retries a
  listener it could not open (`Core::port_refused_at`): at the pace of `OpenPersistence::listen`
  (zenoh-pico's `Z_CONFIG_LISTEN_TIMEOUT_KEY`), counted from its first late refusal, the port
  listened on again when its wait is over (`Core::listen_again`, due in the session's dues).
  Once the retry is over the port is let go of and judged as the open judges a listener that
  failed (`Core::judge_ports`): a required one (`listen_required`, zenoh-pico's
  `Z_CONFIG_LISTEN_EXIT_ON_FAILURE_KEY`, on by default), or one whose loss leaves no port, no dial
  that still stands and no group, ends the session as a lost dial does, and that step and every
  later one answer
  `Z_ERR_SESSION_CLOSED`; any other is passed over, and the dial is judged again on what is left
  (`Core::rest_dial`). A session the library drives still waits for
  the report inside the open.
- **The open does not wait for a group's join.** A join (`ZEXT_LINK_GROUP`) the program answers
  `ZEXT_LINK_WOULD_BLOCK` is kept under way the same way (`AppGroupTransport::join_bounded`); its
  receive answers `GroupReceive::opening` with `GroupOpen::UnderWay`, and the group's life waits
  for it as for a dial under way (`join_answered`): no session is opened on it, the group's face
  is due at no time and changes no send place, so nothing is sent to the group, and it is no
  transport (`Session::has_transport`), until the program reports it. After
  `CONNECTED` the next step builds the session, which sends its first JOIN.
- **A listener and a group refused are judged by one rule: the open's listen persistence.**
  zenoh-pico opens a multicast group as a listen locator, under the same
  `Z_CONFIG_LISTEN_TIMEOUT_KEY` and `Z_CONFIG_LISTEN_EXIT_ON_FAILURE_KEY`
  (`vendor/zenoh-pico/src/net/session.c` @ `if (listen_exit_on_failure) {`). A listener or a
  group, both listen locators to zenoh-pico, that the program refuses at the open or after it is
  opened again at the pace of the open's listen persistence (`Z_CONFIG_LISTEN_TIMEOUT_KEY`),
  counted from its first refusal; once that time is over, or at once where it tries nothing again,
  the open fails, or the step that hears it ends the session, where the open requires its listen
  locators (`Z_CONFIG_LISTEN_EXIT_ON_FAILURE_KEY`, on by default) or nothing else is left to
  listen on, dial or join; otherwise it is passed over and never opened again. A dial that never
  came up and that the program refuses, at the open or after it, is judged by the same rule read
  for the connect locators: it is dialled again at the pace of the open's connect persistence
  (`Z_CONFIG_CONNECT_TIMEOUT_KEY`), counted from the open; once that time is over, or at once where
  it tries nothing again, the open fails, or the step that hears it ends the session, where the
  open requires its connect locators (`Z_CONFIG_CONNECT_EXIT_ON_FAILURE_KEY`, on by default for a
  client) or nothing else is left to listen on or join; otherwise it is passed over and never
  dialled again. A group reported `CLOSED` while the open is under way fails the open as a group
  whose link did not open. At the
  open a refusal the program answers at once is tried again inside the open, which waits the pace
  as zenoh-pico's does (`Core::listen_retrying`), in a session the library drives as in one the
  application drives; after it, the step whose time it is opens it again (`Core::port_refused_at`,
  `Core::group_refused`). One pace (`Core::listen_again_pace`) and one judgment
  (`Core::goes_on_without`) serve both listen locators and both drives; the same judgment, read
  for the connect locators (`OpenPersistence::connect_required`), says whether the dial role's
  face rests or ends the session once its walk is over (`Core::rest_dial`, asked before the first
  dial and whenever a listen locator is let go of), and its walk keeps the connect retry's pace
  (`RetryPace` of `OpenPersistence::connect`). A join is joined once its
  session went past its first step (`GroupFace::went_on`): a join of a group none of whose joins
  was joined, whose link did not open at its first step, is judged the same way, the open's join
  and each join again alike (`Core::group_link_judged`). A group lost after it joined is joined
  again after `redial_ms` whatever the persistence, as before.
- **A put never waits for room.** On a bound transport every wait of the cooperative app link for
  a program event is a look of no time (`Held::wait_readable`, `Held::wait_writable`,
  `Held::wait_room`, `until_writable`, `AppWaits::wait`'s entries on the transport's links,
  `AppWaits::wait_room`, the open's bounded wait `wait_while_bound`). A put whose bytes the program
  does not take now is held up to the link's quota; past the quota it fails at once
  (`Z_ERR_TRANSPORT_TX_FAILED`), whatever its congestion control, instead of blocking. The
  engine's own wait for room (`CoopEngine::until_room`) is not made either
  (`CoopEngine::waits_for_no_room`), and a DROP put is sent as a BLOCK one is
  (`CoopEngine::drops_for_room`), so it is refused, never dropped and answered `Z_OK`. A build
  without `app-transport` has no program transport: its links are the host's sockets, whose room
  the host's stack makes without a step, so there `CoopEngine::program_drives` is `false` and a
  put waits for room, or is dropped, as in a session the library drives.
- **The step never waits.** The session's own wait bound (`CoopConfig::idle_wait_ms`) is 0 for an
  application-driven session, so `Core::idle_wait` and the direct form's `link_wait` look and do not
  wait, and `zext_session_step`'s `timeout_ms` has no effect in the mode: the application waits, on
  its own host, for `next_due_ms` or its own events (6.2).
- **The close writes what it can.** `z_close` offers each Close to the program once; what the
  program does not take now is dropped with the link, which is closed (`close` called) in the
  same call. The peers' leases end what a lost Close leaves.

### 5.6 A step from inside a transport call (B2)

A program may call back into the library from inside its transport callbacks (`open`, `send`,
`close`, `drained`) or from inside a subscriber's callback a step runs. A step made there would
re-enter a step or a door that holds the session, so it is refused at once with a new code,
`ZEXT_ERR_STEP_REENTERED` (-21), and nothing is done:

- `AppTransport` marks the program call under way (the calling thread's word, in the table, set
  before and cleared after each of `open`, `send`, `close`, `drained`, through one
  `AppTransport::call` that every call goes through; the cooperative link's `Held::send_once`
  calls it instead of `port().send`), and `AppTransport::in_program_call()` reads it.
- The session's handle marks a step under way on the drive thread (`PicoSessionHandle`, a flag set
  for the length of `zext_session_step`).
- The step doors answer `ZEXT_ERR_STEP_REENTERED` when either mark is set for the calling thread.

### 5.7 Datagram sends off the drive thread

A datagram sent off the drive thread is refused there and kept by its link, which offers it again at
the drive thread's next step, as it does one the program would block on (`stream_link/paced.rs`). A
group's link does so as a link to one peer does, whatever its session's policy
(`multicast-send-hold`) has it make of a full program where the library drives. What a call was
answered `Z_OK` for so leaves in the next step, in its order, and a message there is no room for
behind what is kept is refused to its sender and counted once. A datagram handed off the drive
thread to a joined group itself (`AppGroupTransport`), which keeps nothing, is counted beside the
wake the links of its session share (`LinkWaits::take_sends_not_made`), and that session's step
report hands the count since its last report to the application (`sends_not_made`, 6.2).

### 5.8 What the application does while the session is opening

Between `z_open` returning (the dial begun, no link up) and the handshake completing in the steps:

- **A declaration is accepted at once.** A subscriber, a queryable, a liveliness token, a publisher
  or a key expression declared then answers `Z_OK` and exists in the session's tables; when the
  link comes up it is declared to the peer by the path a link that comes up again already takes
  (the replay of the session's declarations), once. Nothing new is written for it.
- **A write is not held, and one that goes nowhere is counted.** A session holds no transport while
  no link is up, no port listens and no group is joined, the judgment the batch doors make too
  (`Session::has_transport`). A put or a delete made then, a publisher's among them, is answered
  by the session's `send-without-link` policy, whoever drives the session: under `refuse` with
  `Z_ERR_TRANSPORT_TX_FAILED`, as zenoh-pico answers a put its transport did not send
  (`vendor/zenoh-pico/src/net/primitives.c` @ `ret = _Z_ERR_TRANSPORT_TX_FAILED;`), and under
  `accept` as one it sent, to no link.
- **A get asks the session's own queryables, link or no link.** Which of them it asks is decided by
  its destination and the session's `local-queryable` policy alone, in one body for both drives
  (`Session::issue_get`), as zenoh's get hands its query to the session's own queryables whatever
  its links (`zenoh/src/api/session.rs` @ `if destination != Locality::Remote {`) and as
  zenoh-pico's does where it is built with them (`vendor/zenoh-pico/src/net/primitives.c` @
  `if (ret == _Z_RES_OK && allow_local) {`). A get that asks none of them and has no transport asks
  nobody: it answers `Z_OK` and its closure is dropped within the call, as zenoh-pico's get with no
  one to ask ends.
- **The count.** In a session opened with `OpenUntil::DialBegun` the engine counts each put and
  delete refused so, and each get that asked nobody so (`Session::take_writes_not_sent`), and the
  step report hands the count out beside `sends_not_made` (`writes_not_sent`, 6.2). A reply answers
  a query a link brought, so a reply with no link up has no one to go to and is not counted apart.

Tests: `what_is_done_while_opening_is_declared_once_or_refused_and_counted`
(`crates/wz-capi-coop/src/tests/step.rs`: a subscriber declared before the first step reaches
the stand-in once, a write before it is refused and counted and never sent),
`a_get_with_no_transport_is_answered_by_the_sessions_own_queryables_whoever_drives_it`
(`crates/wz-capi-coop/src/tests/local_query.rs`: under both drives) and
`an_application_driven_session_refuses_writes_until_its_steps_bring_the_link_up`
(`crates/wz-capi-pico/src/drive_mode.rs`: through `z_put`).

## 6. The step door

### 6.1 One step body, two drivers

The application-driven step is `SessionDrive::step_once` of the cooperative engine, unchanged: the
same `read_direct` the read task's loop reaches, with the application's bound. No second session
loop is written. On U1's one-session-core shape (`docs/design/one-session-core.md` at
`2877f0eddd`, and `docs/design/session-table-core.md`: the step split by lock into
`SessionState::look` and
`FaceRead::walk`) the two drivers stay two callers of that one
step: the read task's loop and the door.

### 6.2 The report

```c
typedef struct zext_session_step_report_t {
    size_t struct_size;       /* set by the program; the bytes written */
    uint32_t next_due_ms;     /* how long the session can go unstepped */
    uint32_t sends_not_made;  /* group datagrams not sent off the drive thread (5.7) */
    uint32_t writes_not_sent; /* writes refused with no transport (5.8) */
    uint16_t faces_up;        /* links up, groups joined among them */
    uint16_t reserved;        /* zero */
} zext_session_step_report_t;
z_result_t zext_session_step(const z_loaned_session_t *session, uint32_t timeout_ms,
                             zext_session_step_report_t *report); /* report NULL: none */
```

- A step with a report answers as one without it, plus `Z_EINVAL` for a `struct_size` short of
  the struct (the session not stepped), the drive thread refusal of 4 and the re-entry refusal of
  5.6; a NULL report is none, and the report is written only with `Z_OK`.
  `zext_session_step` stays as it is for a library-driven session; in the mode it never waits
  (5.5).
- The report is a sized struct (`zext.h` SIZED STRUCTS, `crates/wz-capi-pico/src/sized.rs`): the
  program sets `struct_size`, the door writes no further than it and sets it to the bytes
  written, and a later build appends its fields after `reserved`, which names the bytes a
  compiler would otherwise pad the struct with.
- `next_due_ms`: 0 when input is held for the next step; otherwise how long until the earliest of
  the session's dues (the life and the keep-alive of each link, a redial's wait, a get's deadline,
  a replay's next turn, a periodic job, a group's next turn), in milliseconds of the session's
  clock (the time base's when the config named one), not capped by the session's own wait bound
  (0 in the mode, 5.5); `UINT32_MAX` for nothing due. The dues are the ones the wait reads: the
  round form's `Core::idle_wait` is split into `Core::dues` (the earliest due) and the rest of the
  wait, and the report reads `Core::left_ms` over the same `dues`, the direct form's faces' due
  gathered first as its read's `link_wait` gathers it (`CoopEngine::next_due_ms` in each form).
- The engine answers through an inherent method, `CoopEngine::step_reported` (a `StepReport` of
  `next_due_ms`, `faces_up`, `writes_not_sent`, `sends_not_made`), reached on the engine's own type as the pico ABI
  reaches it; the port's `SessionDrive` is not widened, the tokio engine having no step.
  `sends_not_made` is the count beside the session's links' wake
  (`LinkWaits::take_sends_not_made`), read with no hold of the transport's table.
- A flag of whether the step ran a callback, in the first version of this note, is not in the
  report: the program's callbacks tell it themselves.

An application sleeps for `next_due_ms` (or until its own work or its transport's input wakes it)
and steps again.

## 7. What a step serves, and when

Every due is served inside a step, on the drive thread, as the read task serves it now:

- **Input**: read and handed to the callbacks before the step returns, on the drive thread.
- **Keep-alive and lease**: the lease of each link is checked and its keep-alive sent when due by
  the session's clock; a link whose peer's lease ran out is closed.
- **Open and reconnect**: the first dial is begun by `z_open` and its handshake completed by the
  steps (5.5); a dial face whose link was lost is dialled again by the step that finds it due, and
  its declarations are sent again over the new link; the transport's `open` is called inside that
  step.
- **Close**: `z_close` on the drive thread settles what calls on other threads queued (5.1), offers
  the Closes once and closes the links there, waiting for nothing (5.5).
- **Time**: with a time base, every due is read on the program's time, and `next_due_ms` is in it.

## 8. Locks

The step takes the session's lock exactly as the read task's pass takes it; it is the same
function. A put on another thread takes the same lock and the link's send place as today; the only
difference is that the link answers its write by holding the bytes. The transport's table lock is
held for one table method at a time, never across a program call (the module's rule, unchanged), so
`settle` calls the program with no lock held.

## 9. If the application never steps

Nothing is read and nothing is sent but what the application's own calls send. The peers' leases of
this session run out after their lease time and they close their links; the session finds its links
closed at its next step and redials. Held bytes stay held up to the link's quota; puts past it
fail at once. The header and `docs/periodic-run-api.md` say that an application-driven session
is kept alive only while it is stepped at least once per keep-alive interval, which
`next_due_ms` gives.

## 10. Tests

The test seam for P is the program's transport itself: a `zext_transport_t` whose `open`, `send`,
`close` and `drained` record the calling thread (`wz_platform::os::current`) with the call, in the
pico ABI's test world (`crates/wz-capi-pico/src/sim_world.rs`, which already opens sessions over a
program's transport and steps them from the test's thread). Every test is deterministic: the world
turns by counted passes, the clock is a time base the test moves, threads are joined before what
they did is read, no sleep decides an outcome.

| test | asserts | turned red by |
|---|---|---|
| `an_application_driven_session_calls_its_transport_on_the_drive_thread_only` | open, declare, put, receive, keep-alive (time moved past the interval), lease lapse and redial, close: every recorded call's thread is the test's; CONTROL: the same script library-driven records a call from the read task's thread | a library thread calling the transport; a redial or keep-alive outside a step |
| `a_put_on_another_thread_reaches_the_link_at_the_next_step` | a put made on a joined thread records no transport call; the next step records a `send` on the drive thread carrying it; the peer receives it | the gate not checked in `Held::send_once`; `settle` or the flush not run by the step |
| `a_step_serves_a_due_keep_alive` | after the time base moves past the keep-alive interval, one step bounded at 0 sends exactly one keep-alive, on the drive thread; CONTROL: before the move it sends none | a keep-alive sent off the step, or not at its due |
| `a_reconnect_happens_inside_a_step` | the world drops the link; no `open` is recorded until a step; the step that finds the redial due records the `open` on the drive thread | a redial outside a step |
| `callbacks_run_on_the_stepping_thread` | a subscriber's callback records the drive thread for every sample from a peer | a delivery made on another thread |
| `an_application_driven_session_refuses_the_read_task` | `zp_start_read_task` answers `ZEXT_ERR_APP_DRIVEN`, `zp_read_task_is_running` false, with options NULL (whose default would start it) | the mode not read by `open_request` |
| `calls_of_the_drive_off_its_thread_are_refused` | `zext_session_step`, `z_close` from a joined thread answer `ZEXT_ERR_NOT_DRIVE_THREAD` and the session is still open | a missing thread check |
| `the_drive_door_refuses_what_it_does_not_take` | NULL config, an unknown value: `Z_ERR_NULL`, `Z_EINVAL`; the tokio engine's build answers `ZEXT_ERR_UNSUPPORTED` (gated on `engine-tokio`) | an unchecked value |
| `a_step_report_tells_the_next_due_the_links_up_and_the_writes_refused` (coop), `the_step_report_tells_the_application_its_link_and_what_was_not_sent` (pico) | the write refused while opening reported once; with the link up and at rest, `next_due_ms` above 0 and within the lease | a due computed apart from the wait |
| `no_call_waits_for_a_transport_event` | in a world whose program transport delivers its events (connected, received, writable) only between the test's steps, never from inside a call of the library: `z_open` returns with `faces_up` 0, the steps that follow bring the link up, a put past the link's quota answers `Z_ERR_TRANSPORT_TX_FAILED` at once, `z_close` returns; a watchdog fails the test if any call has not returned after a bound of wall time (a hang detector only; nothing passes by time) | any wait for a program event on the drive thread: the open's handshake loop, a put's wait for room, the close's write |
| `a_step_from_inside_a_transport_call_is_refused` | the recording transport's `send` calls `zext_session_step`, with and without a report: both answer `ZEXT_ERR_STEP_REENTERED` and the outer step completes; the same from inside a subscriber's callback | a missing re-entry mark |
| `a_datagram_off_the_drive_thread_is_refused_for_its_link_to_keep`, `a_group_datagram_off_the_drive_thread_is_counted_where_it_is_lost` (`app_link.rs`) | a datagram sent on a joined thread records no `send`; its link keeps it, a group's as a peer's, and it is counted where nothing keeps it, on no other session | a group's link that keeps none for the step, a datagram dropped with no count, and one counted that is sent later |
| `an_application_driven_open_that_would_scout_is_refused` | a config with no locator: `z_open` answers `ZEXT_ERR_UNSUPPORTED` and calls no transport | an open that waits on a scout |
| `a_listener_the_program_reports_up_after_the_open_takes_a_dial_and_carries_samples` (pico, stream and datagram) | the program answers the listener's open `ZEXT_LINK_WOULD_BLOCK`: `z_open` returns `Z_OK`, a step answers `Z_OK` with no face; after `CONNECTED` a session dials it, its face comes up on the listener, and a put on each side is heard on the other | an open that refuses a listener under way (`app_link::open_port`); a listener never asked for a connection once it listens (`LinkSupervisor::accept_at`) |
| `a_listener_the_program_reports_failed_after_the_open_ends_the_session` (pico, stream and datagram) | after `CLOSED` on a required listener the step and the next answer `Z_ERR_SESSION_CLOSED`; CONTROL: `Z_OK` before the report | a failed listener passed over whatever the open required (`Core::port_refused`); a failure no step judges |
| `a_port_reported_up_after_the_open_listens_and_takes_a_connection`, `a_required_port_the_program_fails_after_the_open_ends_the_session`, `a_port_not_required_that_fails_after_the_open_is_passed_over_while_another_stands` (coop) | the same at the engine's `SessionDrive::step_once`; a listener not required is passed over while another stands, and with none left the session ends; a listener under way is not listed as listening | as above; a requirement read without what else the session opens; a port under way counted as listening |
| `a_port_refused_after_the_open_is_listened_on_again_at_the_opens_pace` (coop) | with `OpenRetry::For`, a listener reported `CLOSED` is opened again after 100 ms and not before, listens once reported up; with a bound of 150 ms the third refusal ends the session that required it | a late refusal judged at once; a pace counted anew at each refusal; a port listened on again before its time or never |
| `a_dial_rests_on_a_port_under_way_until_the_port_is_refused` (coop) | a dial no one answers rests on a listener under way; `CLOSED` ends the session, `CONNECTED` keeps it listening; told to reach its endpoints, the open fails as unreachable with the listener under way and as partial connectivity with one up | a rest only for a port that listens; partial connectivity read off a port under way; a rested dial counted as standing |
| `a_group_reported_joined_after_the_open_is_sent_its_join_then`, `a_group_join_refused_after_the_open_is_joined_again_at_the_opens_pace` (coop, `group`) | nothing is sent to a group under way and it is no transport, its first JOIN at the step after `CONNECTED` and a transport from then; with a listen retry, after `CLOSED` the session goes on and joins again after the pace's first wait, not before and not at `redial_ms`, nothing sent on the refused join; a bound of 150 ms joins again after 100 ms and 50 ms, then ends the session that required the group | a session seated on a join under way; a group under way counted as a transport; a refused join judged at once whatever the persistence, joined again at the redial, or a pace counted anew at each refusal |
| `a_group_whose_link_goes_before_its_first_step_is_joined_again_at_the_opens_pace` (coop, `group`) | a join the stack joined whose link goes before the first step, none joined before it, is no transport and is joined again after 100 ms and 50 ms of a 150 ms bound, then ends the session that required it, the link closed at the test seam where the session read the join's answer, once per join; CONTROL: a join whose link stays is a transport from the open | a join again whose link did not open read as a lost group and joined again at `redial_ms`; a join counted as a transport before its first step |
| `a_group_refused_at_the_open_is_judged_as_one_refused_after_it` (coop, `group`) | a join refused at once fails the open by its row when required, or when nothing else is left; passed over beside a port and not joined again; under a retry joined again inside the open, and a bound of 150 ms asks three times, then fails the open | a refusal at the open that fails it whatever the persistence; a group passed over while nothing else stands; an open that tries once whatever its retry |
| `a_group_reported_failed_while_the_open_is_under_way_fails_it_as_one_that_did_not_open` (coop, `group`) | `CLOSED` reported from another thread before the open's first turn of the group fails the open with `GroupLinkDidNotOpen` for its row; not required beside another group, the open goes on and the other group is joined (CONTROL) | the session's end answered as `NoEndpoint`; a report the open does not judge |
| `a_group_the_stack_does_not_join_is_passed_over_where_the_open_goes_on_without_it` (coop, `group`, library drive) | a group the stack refuses fails the open by its row when required; not required beside a group the stack joins, the open goes on and the other group beacons (CONTROL) | a refusal that fails the open whatever the persistence |
| `a_group_join_refused_after_the_open_with_nothing_to_retry_is_judged_at_once` (coop, `group`) | with `Once`, `CLOSED` on a required group ends the session, and so on one not required with nothing else; one not required beside a listening port is passed over and not joined again at `redial_ms` | a refused join read as a lost group whatever the persistence; a requirement read without what else the session holds; a group passed over joined again |
| `a_session_that_only_joins_a_group_takes_a_write_once_the_group_is_joined` (coop, `group`) | a write while the join is under way is refused and counted; after `CONNECTED` and the step that sends the first JOIN a write is taken and its put sent on the group; the report counts the refused write once and the group as a link up | a write judged by the unicast faces alone (`write_unlinked` reading `faces_up`); a report that counts no group |
| `a_group_join_of_a_bound_transport_is_kept_under_way_until_the_program_reports_it` (runtime-coop app link) | a join of a bound transport answers `UnderWay` and is not open until reported; `Joined` and open after `CONNECTED`, `Refused` after `CLOSED`; CONTROL: an unbound join is `Joined` | a join waited for as `open_link` waits; an `opening` that answers joined whatever the program said |
| session core unit tests | `perform` off the drive thread performs wakes only and keeps closes in order; `settle` on it performs them; `begin_open` off it calls nothing; a second bind from another thread is refused, a release of the last binder unbinds; `in_program_call` is true inside each program call and false after it | the gate's branches |
| cooperative app link unit tests | `send_once` off the drive thread takes no ticket and leaves the link writable; the bytes are held and `ready` answers the link ready; on a bound transport `wait_room`, `wait_writable` and `wait_readable` return at once | a blocked mark that strands the bytes; a wait on a bound transport |

A thread of the library's would show as a recorded call from a thread other than the test's; the
property test therefore also covers "the session starts no library thread that touches the link"
for the program's transport.

## 11. Steps and files

Each step is one commit that keeps every existing test, with its own tests.

| step | change | files and functions |
|---|---|---|
| A1 | the gate in the transport | `crates/wz-session-core/src/app_transport.rs`: `AppTransport::with_thread_reader`, `DriveGate`, `bind_drive`, `release_drive`, `may_call`, `settle`, `perform`, `begin_open`, `call`, `in_program_call`, `waits_are_looks`; `crates/wz-session-core/src/app_link_table.rs`: `next_due_where`, `bind_drive`, the call mark, `sends_not_made`; `crates/wz-capi-pico/src/app_transport.rs` `zext_transport_new_in` (gives the reader) |
| A2 | the cooperative link honours it | `crates/wz-runtime-coop/src/app_link.rs`: `Held::send_once` (through `AppTransport::call`), `Held::flush`, `Held::send_all` (wake), the waits of 5.5 (`Held::wait_readable`, `wait_writable`, `wait_room`, `until_writable`, `AppWaits::wait`, `AppWaits::wait_room`, `wait_while_bound`), `AppDatagramSocket::send_to` and the group sends (5.7) |
| A3 | the mode, the drive thread, the open that does not wait | `crates/wz-capi-coop/src/engine/direct.rs` (`CoopEngine::open_links` stops after the first dial; `CoopConfig` says so, beside `idle_wait_ms` 0), `crates/wz-capi-coop/src/engine.rs` (the round form's `open_links` refuses the mode: the host build is the direct form), `crates/wz-capi-pico/src/config.rs` (`ConfigState::drive`), new `crates/wz-capi-pico/src/drive_mode.rs` (`zext_drive_t`, `zext_config_set_drive`), `crates/wz-capi-pico/src/session.rs` (`open_request`, `PicoSessionHandle`, `z_close`, `zp_start_read_task`, `zp_stop_read_task`, `zp_read_task_is_running`), `crates/wz-capi-pico/src/session_step.rs` (`zext_session_step`), `crates/wz-capi-pico/src/result.rs` (three codes), `crates/wz-capi-pico/src/lib.rs` (the module), `crates/wz-capi-port/include/zext.h` |
| A4 | the report | `crates/wz-capi-coop/src/engine.rs` (`StepReport`, `CoopEngine::step_reported`, `Core::dues` and `Core::left_ms` split out of `Core::idle_wait`), `crates/wz-capi-coop/src/engine/direct.rs` (`CoopEngine::next_due_ms`), `crates/wz-capi-pico/src/session_step.rs` (`zext_session_step_report_t`, the report of `zext_session_step`), `zext.h` |
| A5 | the property tests and the docs | `crates/wz-capi-pico/src/sim_world.rs` (a recording transport, a drive-mode open, a mode that delivers the program's events only between steps), a new test module beside it; `docs/periodic-run-api.md`, the package's usage notes (the package maker's input, `--notes`), `zext.h` (the stale Windows lines of 2) |

Outside the pico ABI's own modules: `wz-session-core` (A1), `wz-runtime-coop` (A2), `wz-capi-port`
and `wz-capi-coop` (A4). The new export (`zext_config_set_drive`) and the report of `zext_session_step` are
for the main session to add where `zext_session_step` is counted
(`scripts/lib/capability_cost_gate.py`, `scripts/lib/pico_windows_package.py` `RELEASE_DOORS`,
`scripts/lib/feature_public_surface_census.py`, the symbol census of the integration tests), which
this lane does not run.

## 12. Review

The review of the first version of this note (from the integrator's side) added 5.5 and 5.6 as
blocking, and agreed the rest for a first landing, with 5.7 in place of a silent drop:

1. **Datagram and group links off the drive thread** are not sent there: their link keeps
   them for the next step (5.7).
2. **The host's sockets** keep writes of other application threads on those threads (5.4). P is
   stated for the program's transport only.
3. **`z_close` and the step doors off the drive thread are refused**, not deferred (4). A
   `z_session_drop` cannot answer: dropped off the drive thread, the session's link closes stay
   queued on the transport (5.1) and are made at the transport's next call on the drive thread, or
   by the session's `end_drive`; the header states drop on the drive thread as part of the mode's
   contract.
4. **The single-threaded arm** has no read task, so it is application-driven by construction, but
   it binds no drive thread and its other-thread calls write on their threads. Not in this lane's
   steps.
5. **The drive thread is the opener.** A program that opens on one thread and steps on another is
   refused; a door that hands the drive to another thread is possible later if a real use needs it.
