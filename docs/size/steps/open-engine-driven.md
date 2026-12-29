# The open driven by the engine's step (replacement OE)

Status: design, 2026-12-24, replacement **OE** (`deploy/size-steps/register/OE.toml`), lane
`one-owner`. Kind: a structural replacement, judged at its completion (section 9). Nothing here is
built. **M** marks a reading of a counted run or of a library's machine code, **R** a reading of the
source at `b860a986a68`, **E** an estimate. Counted figures are instructions, of the
single-threaded package form at `d2cae01c119` where no other form is named; s1 is the session
that listens, s2 the one that dials and declares.

## 0. What it is for, and what it does not do

**It moves work out of the open's call; it removes almost none of it.** The connection's making is
the same work whoever's call it runs in: of the 80,767 of s2's open call **M**, about 43,000 would
be done by the first steps instead. The call and the `links` phase together are 86,325 **M**
before, and stay about that. The default open waits, as zenoh-pico's does, so **the default's call
does not become cheaper**; only a program that states the returning open sees a shorter call. The
default's promise is won as it stands, 83,668 against 150,576; the returning open's is not won by
these steps (section 7).

What it is worth beside the count: one body that opens, waits and tells, where there are five
places today (section 3), and an open that a program with a loop of its own does not block on.

zenoh-pico's `z_open` returns once connected
(`vendor/zenoh-pico/src/net/session.c` @ `z_result_t _z_open(_z_session_rc_t *zn, _z_config_t *config, const _z_id_t *zid) {`,
its contract in the comment above it: `_Z_RES_OK` when the primary transport is established).
That stays the default's contract.

## 1. zenoh-pico's open, by line

Bytes of the bodies are those the sibling notes read (`links-open.md` 3, `ww-e-chart.md`,
`sessions-map.md`), `-` where none did.

| body | lines | B | what it does | where wz does it |
|---|---|---:|---|---|
| `z_open` | `api.c` 917-976 | - | options, zid, the session made (`_z_session_rc_init`), `_z_open`, the config moved in, the tasks registered, the executor started; any refusal drops the session | `open_of`, `place_session`, `steps_past_place` |
| `_z_open` | `session.c` 510- | 505 | the two locator lists read by key; a scout where both are empty | `read_open`, `Lookup` |
| `_z_open_locators` | `session.c` 407-475 | - | counts judged, the four persistence keys read and judged | `read_open`, `OpenRetry` |
| `_z_open_locators_peer` | `session.c` 318-396 | 423 | the listener bound (with its retry), one connect locator only where nothing listens, the others handed to a background task | `open_ports`, `rest_or_require`, `open_besides` |
| `_z_open_bind_listener` | `session.c` 292-316 | - | bind, sleep, bind again until the listen timeout | the port's paced retry |
| `_z_open_connect_locator` | `session.c` 189-266 | 1,385 | each locator pending: transport opened, retryable kept, other refused; sleeps by back-off until the timeout | the link's chart (`unicast_link`: Dialing, Backoff) |
| `_z_new_transport` | `manager.c` | 845 | link opened, handshake run, transport made | `dial_endpoint`, `begin_handshake` |
| `_z_unicast_handshake_open` | `transport.c` 95-200 | 850 | InitSyn, InitAck, OpenSyn, OpenAck, blocking, one deadline | the handshake's chart, stepped |
| `_zp_start_transport_tasks` | `session.c` | 394 | keep-alive, lease, read, add-peers tasks | one step serves them all |
| `_z_client_reopen_task_fn` | `session.c` 554-616 | 977 | **the same `_z_open` again**, 1 s later on a retryable refusal, then every cached declaration sent | the same link chart; `replay` |

What to keep of it: there is one opening body, and a reopen is that body again; wz has that for the
link (the chart), not for the session. What not to copy: it blocks with a sleep, so nothing else of
the program runs, and a reopen blocks its executor.

## 2. What the open costs today

| s2, the open call **M** | instructions | after the move |
|---|---:|---|
| `place_session`: config judged, memory taken, tables made | 18,303 | stays: the start |
| `open_links` | 31,381 | moves |
| of it the first look: dial begun and link's session made | 12,766 | moves |
| of it `read_until_open`: the handshake | 17,745 | moves |
| the two declarations | 19,225 | 7,436 stay |
| of them the declaration sent (`tell_owed_faces`) | 11,789 | moves: the link's first replay sends it |
| the config's documents | 9,552 | stays |
| the config's keys | 1,196 | stays |
| the rest | 1,110 | stays |
| **sum** | **80,767** | **37,597 stay, 43,170 move** |

- The replay's own cost is not the 11,789: it tells a set and not one at a time, so the moved sum is
  an upper bound of what the steps then pay **E**.
- s1's call is 92,494 **M**, of which `open_links` 53,954 (it binds, and waits for its dial):
  38,540 stay.
- **The multi-threaded package form is already at the dial**: its `open_links` is 8,015 of s2's
  call and 7,654 of s1's **M** (at `3277bf771a9`), as that program steps its session and opens
  under `OpenUntil::DialBegun`. What is left to move there is the dial's beginning.

## 3. What opens today, and what is deleted

**R**, bytes **M** from the single-threaded package library at `d2cae01c119`. What the switch's step
(OE-4) already did to a body is said under the table.

| body | B | what becomes of it |
|---|---:|---|
| `Session::open_links`, `open_links_seated` (`engine/direct.rs`) | 2,222 | deleted: the start states the opening and takes no seat; ports, groups and the dial are duties of the step |
| `settle_groups` | 1,787 | deleted: `group_turn` is what a step runs for the row already |
| `read_until_open`, `groups_open`, `open_read` | 651 | become the one wait (section 4.3) |
| `open_besides` | in the above | deleted: its two conditions are the chart's `Settling` |
| `open_links_until`, `open_assembled`, `open_assembled_until` (`engine.rs`) | - | one `start` and one `wait_open` |
| `open_held_links`, `open_held_links_to_start`, `start_held_links`, `mod held` | - | the chart's `Held` and its one event |
| `OpenUntil`, `AfterStart` | - | one value, how far the opener steps (4.3) |
| `Session::dial_opened`, `links_held`, `ProgramDrive::drives` | 3 of RAM | one byte, the chart's state, and the drive's bit of it |
| `StartWindow::hold` (`start_window.rs`) | - | deleted: a sleep of 10 ms in a loop, for which the wait of 4.3 steps |
| `open_ports` | 732 | kept, called by the step |

**With the switch (OE-4).** The ports, the groups and the first dial are one body, `begin_links`, made
by the open that waits in its own call and by the first step of a session whose open returned
(`open_first`): `open_links_seated` and `CoopDrive::open_held_links`, `Session::open_held_links` and
`open_held_links_to_start` are gone, and `read_until_open` and `open_besides` are the waiting open's
alone, as the steps end their opening where a read looks at a face (`settle_opening`). Still two
bodies until OE-3: that end and the waiting open's `open_besides` read the same two conditions.
**Left to OE-2**: a port told to be tried again until its time is over is waited for inside
`open_ports`, so in the first step too, as in the open of a session its program drives.

Not touched: the link's chart `sources/session/unicast_link.scxml` and its duties (dial,
handshake, back-off). **The redial is that chart already**, so opening again after a loss is no
third body; its dial is `Begun::begin_next`, `answer_dial` and `poll_in` of the redial lane
(`1182aaff38d`, not on main), over which OE-2 is written and after which it lands.

## 4. The structure

### 4.1 One chart for the session's opening

`sources/session/session_open.scxml`, a `statechart`, one a session, its state one byte. It
says when a session is open; how one link comes up stays `unicast_link`'s.

| state | on entry | event | to |
|---|---|---|---|
| `Held` | - | `open.start` | `Binding` |
| | | `open.close` | `Closed` |
| `Binding` | `bind_and_join` | `ports.done` (each listener listens, waits for its program or is passed over; each group's JOIN left) | `Connecting` |
| | | `ports.refused` (required, its retry over) | `Failed` |
| `Connecting` | `dial_first` | `link.stands` (up past its replay's first turn) | `Settling` |
| | | `dial.rests` (nothing to dial, or a listener or group stands for it) | `Settling` |
| | | `dial.ended` (the link's chart ended the session) | `Failed` |
| `Settling` | - | `besides.done` (every other endpoint answered or given up; the start window's conditions met) | `Open` |
| | | `window.over` | `Open` |
| | | `besides.short` (required) | `Failed` |
| `Open` | `tell_opened` | `open.close` | `Closed` |
| `Failed` | `tell_opened` | - | - |
| `Closed` | - | - | - |

`open.close` leads from every state but `Failed` to `Closed`. Success, failure and time over
meet in the one duty `tell_opened`: it keeps the result, wakes who waits, and is entered once, as no
transition returns to `Connecting`. A lost link moves the link's chart alone; the session stays
`Open`, as today.

### 4.2 The seam

- **The chart**: the seven states, which event ends the wait, that the end is told once.
- **The engine**: the duties (`bind_and_join`, `dial_first` through the dial role's look,
  `tell_opened`) and the raising of the events from what a step already reads (`rest_or_require`,
  `besides_pending`, `told_pending`, `stands`, `settled`).
- **The link's chart**: untouched. The two meet by the host's events, as the handshake's chart and
  the link's do, so **nothing is asked of SCE**: no region, no invoke, no new kind. What must hold is
  what holds for `unicast_link`: one event at a time, a transition out of a state that asks nothing
  costs a table's row.
- **The deadline of a dialled handshake has one owner, the link's chart**: `Handshaking` is given up
  at the deadline its dial was given (`LinkTimes::open_timeout_ms`), which zenoh-pico's one deadline
  over its four messages is. The session machine's own (`SessionTimeouts::opening_ms`) bounded the
  same wait a second time, and a reading that woke late found the machine's first and answered
  another failure; the engine leaves it unbounded. The opening's chart holds no such deadline either:
  it hears `dial.ended`. An accepted link's bound and the bounds of one exchange are other waits and
  stay where they are.

### 4.3 The start, and one wait over it

`start(session)` makes no step. The opener then steps as far as one value says:

| value | the opener | who |
|---|---|---|
| `Opened`, the default | steps until `Open` or `Failed` | zenoh-pico's contract; every session today |
| `Stepped` | makes one step that waits for nothing | a session its program drives: its transport's events arrive after the call, so a wait inside it would never end (`OpenUntil::DialBegun` today) |
| `Started` | makes none | the returning open |

The wait is **who steps while the state is not final**: the opener takes the reader's seat where it
is free and steps; where another reader sits, it waits on that reader's wake. So where nobody runs
the session the opener does, and that covers the open that hands a session to a program's driver
(`wz-zenoh` `for_driver`): today it returns at the dial and its window then passes with nobody
stepping, always with no link, where upstream waits up to `scouting/delay` for its start conditions
(`zenoh/src/net/runtime/orchestrator.rs` @ `&& tokio::time::timeout(delay, self.state.start_conditions.notified())`).
Such an open is `Opened` with the window as `Settling`'s time, where the transport can answer inside
the call; the lane that repairs it now writes the opener's steps by hand, and OE-3 takes that body
into this one. A driver whose program supplies the transport's events on the opener's own thread
stays `Stepped`.

### 4.4 One dial

A dial is **begun**, **moved by the engine's steps** and **ended in one place**, and the first open
and every redial are that dial. `dial_endpoint` of the link's chart is entered from `Idle`,
`Backoff` and a lost link alike; it begins (`DialOver::begin`, `Begun::begin_next`), a step asks
(`poll_in`), `answer_dial` places the link or the refusal and passes to the host's next address.
No opening has a dial of its own, whoever waits for it: the wait of 4.3 is above the steps, never
in the dial. zenoh-pico blocks in `connect` in both; copied into a step that would stop every
other link of the session for as long as one peer is silent, which is what the redial lane mended.

- **`LNK-4` is withdrawn.** It opened a link in its call over a `connect` that blocks. Kept for a
  waiting open alone it would be a second dial body beside the redial's, which this replacement
  does not allow. What it deleted that does not depend on blocking (a claim in one place, one read
  of the resolver's address) is read again under `DIAL-1`.
- **`DIAL-1`** (`docs/design/coop-dial-paths.md` 7 on the redial lane: the dial's begin, asks and
  answer, nostd +1,872, pdef +1,864, api +2,296 **M**) becomes this replacement's step OE-2b, and
  its row's owner this lane's, once the redial lane has landed and OE-2 takes the body. Its bytes
  are part of this replacement's account: completion asks for them back, not for a new base.

### 4.5 The switch

No new policy: `link-activation` has the value. `at-open` (default, upstream's) is `Opened`;
`at-first-run` is `Started`, for every session, built (OE-4): the links open at the first step made
of it, whoever makes it (the library's task, a task the program runs, or the program's step). Before,
its second value held links back only where the read task did not start with the open. A build or
profile that states `at-first-run` with a read task the open starts now sees its open return sooner
and a refusal arrive later, and `zp_start_read_task` no longer waits for the links nor answers their
refusal; no profile in this repository states it **R** (`deploy/wz-config.toml` states `at-open` in
both that name it). A package's profile states it where its reference does so. A build whose domain
of the policy is its default alone holds no body of the steps' opening.

## 5. What a program sees of the returning open

**How a failure is known.** `z_open` still refuses at once what it can judge without a link: a
malformed config, a refused policy, no memory, no endpoint at all. After that:

1. `z_session_is_closed` answers true: a failed opening closes its session, as a failed open does.
2. The step that found it answers `ZEXT_ERR_SESSION_CLOSED`, as today.
3. **Why** is new: `zext_session_get_state` (`session-state`) answers the code `z_open` would have
   answered, `open_failure`, in one of the six reserved bytes of `zext_session_state_t`, 0 while none
   failed. No new
   function and no new size; the revision is recorded in the ABI register.

Under `Opened` the answer of the call is the whole of it, as now. No callback is added: it would be a
new door, and a program that wants to be told already has the step's answer.

**A single-threaded program that does not step.** Nothing happens: no dial, no bind, no bytes, no
time-out, and no failure is told, as no code of the library runs. `zp_read`, `zp_spin_once`,
`zp_send_keep_alive`, `zp_send_join` and `zext_session_step` are steps. A put, a declaration and a
get are **not**: a call that sometimes connects is a call whose cost and stack nobody can state. The
time of the connect persistence counts from the first step, not from the open, so a program that
steps late is not refused for the time it did not run.

**Calls before the session is open.** The contract `zext/session.h` states for a session its program
drives ("before the session holds a transport") holds unchanged, and is the returning open's:

| call | before it is open | after it failed |
|---|---|---|
| declare, undeclare | kept in the session's tables; told by the link's first replay | `ZEXT_ERR_SESSION_CLOSED` |
| put, delete | nothing sent or kept: `ZEXT_ERR_TRANSPORT_TX_FAILED` under `send-without-link` `refuse`, `Z_OK` under `accept`; counted either way; the session's own subscribers are served | `ZEXT_ERR_SESSION_CLOSED` |
| get | `Z_OK`, its closure dropped before it returns, as with no link today | `ZEXT_ERR_SESSION_CLOSED` |
| batch call | `ZEXT_ERR_TRANSPORT_NOT_AVAILABLE` | `ZEXT_ERR_SESSION_CLOSED` |
| close | the dial let go, the ports closed, no Close where no handshake completed | `Z_OK` |

A put is not queued for the link: it would need memory after the open, and a sample delivered seconds
late is not what the call promised.

## 6. Memory, stack and images

- **Allocation at the open alone.** The start takes all of the session's memory; the opening's
  duties write into places the plan laid out (the dial role's row, the groups' rows, the ports').
  The state of the chart lies in the engine's half. The proof is the refusing-allocator test of the
  steps after the start, not a reading.
- **RAM**: three bytes go and one comes, inside the same alignment: 0.
- **Images** (nostd, pdef, api, ship): each at most 0 at completion **E**, -300 to -800 where groups
  are built: 4,660 B of bodies go in the package library against a chart's table, its duties'
  dispatch and the wait, taken as 2,400. The base is the main before the redial's dial, so OE-2b's
  1,872 to 2,296 are owed here; that estimate does not hold them, as no line reading has. **A chart
  costs a build that has only one value of the policy its table too**; if OE-1 grows nostd, the chart's `Held` and `Settling` are gated
  (`sce:requires`) before anything else is tried.
- **Stack**: s2's opening chain is 7,680 **M**: `open_links` 448, two looks 2,352, the dial below
  them 4,880. As a step's it is the same chain under the step in place of `open_links`; the phase
  that dials again already peaks at 7,168 **M**, so about 7,200 for every open **E**. Under `Started`
  the open's own peak is `place_session`'s 6,240 **M**. Neither reaches the reference's 5,272 and
  2,952: the stack table's steps are apart from this and still owed.

## 7. The numbers it is judged by

s2's open, single-threaded, at main 673a74dc849 **M**; what stands beside an **E** is a count over
those readings and not a run.

**Two promises, each set against the same promise.** The reference's open call begins a connection
that does not block, makes one turn of its link's work (2,983) and returns: nothing is sent to the
peer in it and nothing is waited for. Its handshake and its first declarations are the four turns
(14,863) of the phase after it. It has no open that waits.

| promise | ours **M** | the reference **M** | |
|---|---:|---:|---|
| the open that waits, the default: from the call until the link stands (`open/up`) | 83,668 | 150,576 | won |
| the open that returns: its call alone (`open/call`) | built, not run; 42,825 **E** | 27,042 | to be read with the switch on |

The cell `open/call` as it is read today sets the default's 76,219 against 27,042, one promise
against another. **It is counted as lost until the switch stands**, and the steps of this note do
not win it: they bring it to 42,825 **E**. In the multi-threaded form the call is 40,130 against
40,615, its opener returning at the dial already.

### 7.1 The call by its stages

| stage | single-threaded **M** | multi-threaded **M** | the reference **M** | OE-1 | the returning open **E** |
|---|---:|---:|---:|---:|---:|
| the config: its document read | 9,511 | 5,600 | 0 | 0 | 9,511 |
| the config: its defaults and its inserts | 1,461 | 1,474 | 0 | 0 | 1,461 |
| the pools laid | 17,576 | 18,340 | 9,611 | 0 | 17,576 |
| the link dialled | 3,912 | 3,350 | 3,356 | 0 | 3,912 |
| the handshake begun | 3,807 | 0 | 0 | 0 | moves |
| the handshake's turns | 17,574 | 0 | 0 | 0 | moves |
| the rest of the open, the reference's starting its worker | 2,798 | 2,550 | 5,790 | 0 | 2,798 |
| the declarations written in the tables | 6,711 | 7,742 | 6,272 | 0 | 6,711 |
| the declarations sent in their calls | 12,013 | 0 | 0 | 0 | moves |
| the rest | 856 | 1,074 | 2,013 | 0 | 856 |
| **sum** | **76,219** | **40,130** | **27,042** | **0** | **42,825** |

- **OE-1 takes nothing off any stage.** It is the chart in place of the words; no work moves with it.
  OE-2 to OE-3 move the opening's work under the engine's step, which the waiting open makes in its
  own call: 0 in that column too. What moves, moves with `Started` (OE-4): 21,381 of the handshake
  and 12,013 of the declarations.
- The dial is counted in the call, where the reference has its own. Under `Started` it is begun by
  the first step instead (4.3), which would read 3,912 less; the cell is not to be won by that, and
  completion is judged with the dial added back.
- **The call is read as two values, the config and the rest**, as the scene reads its config inside
  the open's phase and the reference reads its own table there too: single-threaded 76,219 is 10,972
  and 65,247, multi-threaded 40,130 is 7,074 and 33,056, the returning open's 42,825 is 10,972 and
  31,853 **E**. The document is read by a door the program calls, not by `z_open`.
- **Two rests, never one.** The *whole call's* rest is what the open that waits reads **M**: 65,247 at
  673a74dc849; 63,471 beside a config of 7,989, together 71,460, with the document's steps on it.
  The *returning open's* rest is that less the 33,394 which moves out of the call, a count **E**:
  31,853 of the first, 30,077 of the second if what moves is unchanged. Section 7.2 and the budget
  under it are of the returning open's rest alone, at 673a74dc849.
- The document's 9,511 holds one line only the single-threaded profile states, a limit, for 3,911:
  `LimitEntry::id` is asked 67 times a session, each name compared from its start.

### 7.2 What has to go for the returning open to win

42,825 less 27,042 is 15,783, and two values hold it, neither of them this lane's:

| value | from **E** | to **E** | less | owner |
|---|---:|---:|---:|---|
| the config: its document, defaults and inserts | 10,972 | 3,500, the floor counted by its lane | 7,472 | RL-8's data lane |
| the rest: of it the pools laid, 17,576 (`read_open` 4,669, `ArenaPlan::put`, `lay_out_judged`) | 31,853 | 23,888, the pools at the reference's 9,611 | 7,965 | the allocation's lane |
| **the call** | **42,825** | **27,388** | 15,437 | |

**With both at those values the call is still 346 over.** The config at its floor leaves the rest
23,542 to win, 8,311 less than the 31,853 it is, so the pools have to come below the reference's own by
about 350, or that much has to go from the 14,277 of the rest that is no pool: the dial 3,912, the
tables' writes 6,711, the rest of the open 2,798 and 856. Neither value alone wins it. What is
designed so far is less (the plan's first rows, 2,300; the document's names, blanks, limits and place,
2,950; the config's keys in one walk, 700, all **E** of the readings at d2cae01c119), so **the
cell is not proven won by any design yet**.

**The three bodies the 8,311 has to come from, in the order they are built.** The first column is
read **M** at 673a74dc849; the second is what each has to come to for the sum, a budget and not a
count of its design:

| body | is **M** | has to be | less | what goes | step, owner |
|---|---:|---:|---:|---|---|
| the plan counted at the open: `Session::from_config` 3,731, `table_rows` 378, `abi_rows` 350 | 4,459 | 400 | 4,059 | every offset is the build's; the open compares what the config states with it | the plan laid out when the build is compiled, the allocation's lane; then ST-8a1, ST-8a2 |
| the config read again: `read_open` 4,669, `state_input` 634, `place_session`'s own 490, a second `LinkStatements::of_node` 116 | 5,909 | 3,700 | 2,209 | the keys found one by one (`ConfigEntries::get`, `open_persistence`), the snapshots composed twice (608), the input built from the reading (634): each value written once in the session's head | ST-8j, this lane |
| the tables lent: the assembly's own 1,242, `PicoPlaces::laid` 632, `FaceTable::take` 618, `engine_of` 405, `lay_peer_pools` 270, the program's queues 236, `TransportRows::laid` 221, the runtime's 177, the ports' closure 104 | 3,905 | 1,860 | 2,045 | a table's words computed, returned and written again; a head zero bytes state already | ST-8c built, ST-8f, this lane |
| **sum** | **14,273** | **5,960** | **8,313** | | |

The budget leaves nothing over. ST-8c, the plan's first rows and the document read in place took the
assembly from 10,447 to 8,391 and the rest of the whole call 2,871 **M** (78e6abb20fb against
cbb475cae40, other steps between them). A body that stops above its budget has to be paid by the
declarations' writes in the tables, 6,711, or the dial, 3,912, and this table is then drawn again.

### 7.3 The open's lost cells at main f3acc11be025, and what each step is expected to move

The cells read **M** at f3acc11be025; the switch's column is a count over them and not a run.

| cell | is **M** | the reference **M** | over | ST-8j4, ST-8j5 | the switch (OE-4) **E** | then |
|---|---:|---:|---:|---:|---:|---|
| `open/call` s2, single-threaded | 63,926 | 27,044 | 36,882 | 0 | 30,532 | lost by 3,488 |
| `open/start` s2, single-threaded | 38,140 | 19,402 | 18,738 | 0 | 4,746 | lost, a different promise; to be judged with the switch on |
| `open/start` s1, single-threaded | 70,677 | 12,927 | 57,750 | 0 | below | lost, a different promise; to be judged with the switch on |
| `open/prepare` s2, single-threaded | 28,040 | 10,716 | 17,324 | 0 | 28,040 | lost by 17,324 |
| `open/prepare` s2, multi-threaded | 28,492 | 14,556 | 13,936 | 0 | 28,492 | lost by 13,936 |

- The switch's column takes off the 33,394 of section 7.1, read at 673a74dc849: 21,381 of the
  handshake and 12,013 of the declarations sent. Steps landed since may have made it smaller, and
  the cell is then higher by as much.
- **`open/start` compares two promises.** The reference starts its own task in the call and returns;
  its dial, its handshake and its declarations are that task's, later. Ours returns with the session
  up. No step is taken to win it by doing less: the returning open answers it, and the two are
  compared with that switch on. Waiting opens are compared with waiting opens, up to the session
  being up **M** (ea55cee4d65):

  | cell, up to the session being up | ours | the reference |
  |---|---:|---:|
  | `open/start-up` s1 | 68,346 | 919,383 |
  | `open/start-up` s2 | 44,261 | 143,101 |
  | `open/up` s1 | 85,118 | 2,246,280 |
  | `open/up` s2 | 70,299 | 150,506 |

- What the call may still do under the switch, read by stage at 711fe75e13b **M**: s1 opens its port,
  2,609, and begins its dial, 996; s2 begins its dial, 3,123, and takes the dial's answer, 499. With
  the shell of the call both stay under the reference's 12,927 and 19,402 **E**. Everything else of
  the 68,117 and 37,783 is the engine's step's: for s1 the session's turns 13,842, the program's steps
  10,986, the declarations received 8,690, the read turns 7,904, the handshake 7,520, the wait 6,187
  and the declarations sent 4,942.
- The start's win is not the open's. `open/prepare` and `open/start` of s2 are 32,786 together under
  the switch against the reference's 30,118, still over: what is left lies in the prepare.
- **No step of this replacement moves `open/prepare`**; the pools, the config and the tables of
  section 7.2 do.
- **What `open/start` has to hold with the switch on**, the start of a prepared session being what is
  timed: the session's state read and its hold handed on to the first step (one byte written), and
  the read task started where the open asked for it. No port, no group, no dial, no handshake, no
  declaration: those are the first step's and the steps' after it. The dial is added back to the call
  when the two are compared (7.1), as the reference makes its own there. Not run yet.
- ST-8j4 and ST-8j5 move none of these cells: ST-8j4 is of the frames, and no scene looks a node
  up, which is what ST-8j5 writes in place.

By what the instructions do **M**, ours against the reference's:

| what | `open/call` s2, single | `open/prepare` s2, single | `open/prepare` s2, multi |
|---|---:|---:|---:|
| tables, names and public doors | 45,884 / 21,002 | 25,760 / 9,129 | 26,216 / 9,892 |
| sequence numbers, reservation, socket | 9,287 / 1,513 | 697 / 374 | 739 / 375 |
| the engine's turn | 3,354 / 2,273 | 77 / 691 | 97 / 724 |
| messages written | 2,208 / 140 | 143 / 0 | 143 / 0 |
| libc and locks | 2,275 / 1,747 | 1,230 / 495 | 1,162 / 3,103 |
| the scene's own | 918 / 369 | 133 / 27 | 135 / 462 |

The first two rows are 32,656 of the call's 36,882. Its largest function is 1,562, so no one body
closes the cell.

### 7.4 The config an open reads, read once (OC)

A single-threaded open of a second session spends 23,676 in `open/prepare` where the reference
spends 10,713 **M** (336046410e4). The config's part of it is the same few values looked for and read
again by each body that asks: fourteen lookups of a key and thirteen steps of a walk over the rows
cost 921 **M** (7b92df0fe0d, two sessions), and most of those lookups are of keys the config does not
hold. The scheme of one locator is read by the kind of the session, by the endpoint's judging and by
the program's transport. The reading's answer is gathered in a frame and then moved to its place.

| step | what | off, instructions **E** | what it deletes |
|---|---|---:|---|
| OC-1 | a word of the config's table says each key a value was written under, so a key not held is answered without a walk; the counts of rows and text share the word beside it | 700 | the walk of the rows in each body that looks a key up; the walk for the keys of an open's persistence and of TLS |
| OC-2 | the reading's answer is built where the open keeps it | 110 | the move of the answer to its place |
| OC-3a | the reading of the endpoints says whether each is a `tcp/` one it takes, and an open over a program's transport reads no locator again where each is | 300 | nothing yet: the second reading stays for every other config |
| OC-3b | the program's transport judges a locator by the one reading of an endpoint, and an open that names none by what the kind of the session asked already | 60, where a locator is no `tcp/` one | `refused_open`, its two lists read one ahead, and the reading of a scheme it asked of the core's table of links |
| OC-4 | a text the caller hands is told ASCII a word at a time, and is UTF-8 with no second reading | 340 | nothing: a text of other bytes is read as before |
| OC-5a | the carrier of a link is read without its whole statement, which an open asked of each link | 85 | the statement built and copied for one member of it |
| OC-5b | a config that states none of the four keys of an open's persistence is answered with the role's defaults, and a stated id is read in one body | 80 | the four texts gathered and judged where none is stated, their readers in a build that reads no such key, the two calls a digit went through |
| OC-6 | the key ids, the link statements and the groups a config states beside its keys lie in one value it has only once a door writes one, so the reading, a copy and the config as it goes ask one question where it states none | 350 | a question, a copy and a drop for each of the three |
| OC-7 | the values of a config are lists, one for each of zenoh-pico's sixteen buckets, from the value inserted last back; a replaced value's row is written again where it is | 260 | OC-1's word of the keys, the walk back over every row (`rows_to_last`), the walk's own search of a bucket, the copy of the rows after a replaced one |

- The value of OC-6 is made by the one way to write those statements (`beside_mut`), so none can be
  stated and then passed over.
- What does not move: what is refused, its code and its order, all at the open and none at an insert;
  a value of another key of a locator's bucket is still read as a locator, as zenoh-pico reads it; the
  place `zp_config_get` lends stays while other keys are written.
- OC-7 answers what OC-1 left: a set bit of its word said only that a row may hold the key, so a key
  that was held still paid the walk, and the walk was a body beside the ones it was taken out of. A
  bucket's head answers both, and the order a key is read in is its list's and not the rows'. A row is
  8 bytes and not 12, so a config of 32 rows is 116 bytes smaller.

These steps do not win `open/call` of s2 under the release's profile. It reads 142,485 to the
reference's 28,174 **M** (336046410e4, single-threaded, the reference's batch at 2,048), and 36,421 of
it are outside the prepare: 26,544 of the start, and 9,877 of the call's last turn, which tells the
scene's three declarations. With the prepare at nothing the cell is still lost.

Built, OC-1: nostd -80, pdef -112, api -240, ship -96, static RAM 0 **M** (4eb19d380ae on
65e96b64604). Of its 700 it took 258 off the prepare of a second session, single-threaded, and 250
where several threads call **M** (d3999379911): the walk of a held key, a body of its own, gave 264
back.

Built, OC-3a, OC-4, OC-5a and OC-7 in one: nostd +176, pdef +224, api +304, ship +264, static RAM 0 **M**
(e04440d8fa3 on d3999379911). Of it the ASCII check is 188 of each and 270 of ship, the reading of
the endpoints 61 to 119, the write of a key 95. OC-3b and OC-5b are the first of what is deleted for
it, and OC-2 is to follow. Their instructions are not measured.

Built, OC-3b, OC-5b and OC-6 in one: nostd +176, pdef +176, api +16, ship +20, static RAM 0 **M**
(a4aae40753f on e04440d8fa3); the instructions are not measured. The growth is `stated_zid`, 582 for the
387 of the two bodies laid in it.

**To be paid back by the end of OC**: what the two landings above added, nostd +352, pdef +400, api
+320, ship +284. OC is finished only with each image at or
below where it was before OC-1.

Paid, OC-P1: `Session::write_lane` reads its one face or walks its faces over one write of a face,
where it held three copies of that write. What is sent, to which face and in which order does not
move. nostd +0, pdef -528, api -560, ship -356, static RAM 0 **M** (c2fc190dd87 on 191c265b6c1). The
instructions, the first-level misses and the mispredictions of a put to one face and to several, of an
express and a gathered put, of a publisher's and of a query are what they were **M** (one link order).
Left to pay: nostd +352; pdef, api and ship are below where OC began by 128, 240 and 72. The bodies that
pay nostd are not named yet.

## 8. The steps

Each is one landing with its tests; the deltas of the images go to the step's file.

| step | what | tests that hold it |
|---|---|---|
| OE-1 | the chart and its one byte in place of `dial_opened`, `links_held`, `ProgramDrive::drives`; `OpenUntil` and `AfterStart` one value. No behaviour moves | every transition of the chart, refused ones with it; the life words' tests |
| OE-2 | ports, groups and the first dial are the step's duties; `open_links_seated` and `settle_groups` deleted. After the redial lane | the opening's frame order over the simulated transport, unchanged; a step that opens takes nothing of the allocator |
| OE-2b | `DIAL-1`: the bodies of that dial read by line and folded (the answer 909, `LinkShape::link` 893, `begin_next` 651, `poll_in` 346, `pump` 325 **M**; the copy of the shape in the dial, 104 B) | a step asks a silent peer and returns; a host's second address after the first's refusal, at the open and at a redial, one test over both |
| OE-3 | one wait; `read_until_open`, `open_besides` and `StartWindow::hold` deleted; the driver's open under it | an open with no reader steps itself; one with a reader does not take its seat; success, refusal and time over each told once |
| OE-4 | `at-first-run` for every session, the failure's code in `zext_session_state_t`, the header's text | section 5's table, a row a test; a program that never steps sends nothing; the code after a failed opening |
| OE-5 | the frames: the opening's stages under the step | the frame gate |

### 8.1 OE-2b1: the frames of a dial

A dial was answered by value: the stack that began it wrote it in its own frame, and each body it
passed on its way to the face's row moved it once more. The body that asked it for the first time
began it too, so the stack's open ran under the frame that places the answer, the text of an
endpoint named apart in it. A dial is now handed to its holder's place as it begins
(`KeepDial`, `begin_in_place`), and the three parts are siblings under `LinkSupervisor::dial`: begun
(`Dial::begin_on`), asked (`answer_dial`), settled (`settle_dial`, out of line). Frames of the two
images, each with its pushed registers and its return address **M**:

| frame, innermost last | api before | api after | nostd before | nostd after |
|---|---:|---:|---:|---:|
| `LinkSupervisor::answer_dial` | 816 | - | 240 | - |
| `Dial::begin_on` and its hold | - | 224 | - | 224 |
| `Begun::begin_next` | 464 | 144 | 464 | 144 |
| `IpLinks::begin_by` | 480 | 464 | 448 | 448 |
| **under the face's dial, as the stack opens** | **1,760** | **832** | **1,152** | **816** |
| `answer_dial`, a sibling | | 224 | | 208 |
| `settle_dial`, a sibling | | 368 | | 48 |

Against main `1c4cd2d0555` **M**: nostd -16, api -368, pdef -320, static RAM 0. The dial over the
program's transport is in none of these images, so session 2's two paths are read apart
(`session2-stack.md`, 9.3).

### 8.2 OE-2b2: the name of a dial, once

What a dial names of its endpoint beside its life's row, the text of one named apart and the node it
is for, was moved as the dial was settled: out of the dial, into the link held for its handshake, and
out of that into the frame that begins the handshake. `settle_dial` made two of the three, 128
instructions **M** (30dba92ff3e), of a dial that names nothing apart too. The name now stays in the
row's dial until a link is put in the face, which lets go of it as it did, and each reader takes it
there: the handshake's settings and the stack a link rides are read of the endpoint's text, lent to
the transport as a text (`Session::made_on`). A made link carries where it came from, a word.

| frame, with its pushed registers and its return address | api | pdef | nostd |
|---|---:|---:|---:|
| `settle_dial` | 368 to 48 | 48 | 48 as before |

By image, the step alone **E** (its branch's measure less the two steps under it): nostd +32,
api -688, pdef -688; static RAM 0.

### 8.3 OE-F: an admitted open takes no branch past a refusal

An open runs once, so nearly every branch in it is met for the first time, by a predictor that has
seen none of them. The prepare of s2 mispredicts 927 branches over 283 functions **M** (multi-threaded,
a3c5f5a8c1c), about three a function and 40 in the largest: no body to repair, a shape. The machine
code of the open's reading at 2420b5cb13e shows it **R**: a refusal's store and jump lie where the
judging falls through, and the config that is admitted jumps over each. The counts are of a model
that holds a branch it has not met as not taken, which is how that reading makes sense of them **E**;
the table of the taken branches, asked for, says whether it does.

| what | how |
|---|---|
| a refusal's arm | said cold (`core::hint::cold_path`), so the compiler lays it behind the body and the admitted open falls through |
| a config key or a table most opens do not state | the same, where the reading shows the open passes it |
| what does not move | what is judged, its order and its codes |

Built over a run's record the same source mispredicts 0.63 and 0.65 of what it does in s1's prepare
**M** (multi- and single-threaded, one link order). That is the ceiling set for these marks: the
twenty-five largest bodies hold 390 of the 927, of which about 126 would go **E**. The lines of the
refusals between those the open runs go with them, which is what `open/call` of s2 lacks in L1 with
the switch on, about 140 **E**.

Built: the pico open's reading, its judging of the endpoints and its placing (`read_open_in`,
`judged_endpoints`, `place_in`), and every limit an arena's plan is held to (`tried!`). No image
grows by it: nostd -16, api -96, pdef -32, static RAM 0 **M**. What it takes off an open is not
measured yet; the engine's assembly and the tables' declaration follow where a table of the taken
branches says they are met.

### 8.4 OE-R: a link's replay leaves as one frame

An open that returned before its link was up declares into a session with no link, and the link's
replay tells its router every one of those declarations once it comes up. The replay sent each in a
frame of its own, where the open that waits sends them as the program makes them; each send is about
1,094 instructions **M**, of which the message is the smaller part. So the returning open paid at its
link what it saved in its call, for every declaration made before the link.

| what | how |
|---|---|
| a replay of one turn, and the final of the initial interest | gathered in the window a session already has for a burst (`ResponseSink::begin_burst`), sent when the turn ends (`ResponseSink::close_burst`) |
| more than one batch holds | the send place sends the full frame and opens the next: the boundary and the order are its own |
| a frame its link lost | a refusal of what it held (`Reach::scatter`): the replay is refused as it is by a declaration's own refusal |
| a paced replay | as before, a frame a declaration: what its link refuses is tried again one by one |
| a call that cannot keep the face's place to the end of the turn | gathers nothing, since no one would close the window |
| what does not move | what is told, its order, and what a refusal does |

It opens no second door for a burst. The hold a query's answers join (`hold_replies`) is joined by
replies alone and is in no build without `query-replies-with-final`; widening it would have given the
session two windows for one thing. A session's own window is the one under both, so an answer of
several declarations to an interest can be sent through the same two calls.

Both opens tell a router the same set of declarations, held by a test. The peer reads several
declarations of one frame as it reads any frame of several messages, so nothing is told apart by peer.

### 8.5 OE-M: the first key id a dictionary leaves is asked once

A session that holds a dictionary of shared key ids mints none of its ids. The mint counted from 1 and
asked for each id whether the dictionary leaves it, and a dictionary that names its keys from 1 on is
passed only at its end. Under a profile of 24 such keys the key step of the prepare of s2 reads 20,992
instructions where it reads 282 with no dictionary **M** (multi-threaded, 64b3542ba49f, one link
order), about 860 for each id passed.

| what | how |
|---|---|
| the question (`KeyIdRule::next_from`) | the first id from one on that may be taken, in place of whether one may |
| the dictionary's answer (`KeyIds::next_free_id`) | one search for the place of that id, then the entries in a row from it: no search for each |
| a rule that refuses every id up to the last | sends the count round as the last id does, so the rows are searched from there on |
| what does not move | the ids handed out and their order, and when none is left |

About 200 are left for 24 keys **E**. No second table and no kept count: the dictionary is asked again
at each declaration, which finds the count past its ids and ends at its first search.

### 8.6 OE-5a: a frame holds no value of a body that has returned

The frames an open and its turns run over held large values of bodies laid in them, each live only
before or after the calls that go deep **M** (single-threaded, 2505b20893b, pushed registers and the
return address counted):

| frame | was | what lay in it | where it lies now | to be **E** |
|---|---:|---|---|---:|
| `TransportState::listen_row` | 1,456 | the listener, 360, and two copies of it, 328 each, under the program's own open of the port | `AppLinks::keep_port`, once that open returned (`SessionLinks::listen_in`) | 440 |
| `InPlace::open` | 912 | the rooms each stack makes an accepted link in, both stacks' in one frame | a frame of each stack's own, one of the two on the stack | 100, and 400 under it |
| `Session::look` | 752 | a link's statement 176 and a new face's life, and why a session ended | `seat_besides`, `end_at_look` | 380 |
| `Session::session_turn` | 704 | the same statement 176 and life 112 | `seat_besides` | 480 |
| `Session::open_links` | 368 | 176 with no name, read as why the session ended | `why_the_open_ended` | 200 |
| `Session::begin_links` | 336 | a link's statement 176 | `settle_first_open` | 250 |

A stack that wraps another, and one of the host's sockets, hands its listener on as before: the
provided `listen_in` makes it in a frame of its own. What is opened, refused and kept, and in which
order, does not move. `refuse_unplaced`, 576, stays: it is the place of a link the session has no face
for, and lies on the stack only while one is taken and closed.

Built. The frames after it **M** (780385d6d56 to 191c265b6c1, single-threaded): `listen_row` 704,
`look` 384, `open_links` 224, `begin_links` 160, and `session_turn` 704 still. The peak of the start
fell from 4,224 to 3,712 for s2 and from 3,840 to 3,328 for s1; the prepare's was not touched. Images:
nostd +64, pdef -80, api -48, ship +164 (its text +0), static RAM 0 **M**.

### 8.7 OE-5b: what a look does under the session's lock has returned before its replay

The peak of both sessions is now the first turn of a new link's replay, which a look makes at its end
over everything the look held to judge the link's life **M** (single-threaded, 191c265b6c1): `look` 384
of the 3,712.

| what | how |
|---|---|
| the look (`Session::look`) | `look_held` takes the places and the session's lock, tells the life what the link brings, lets go of both, and returns what is left to carry out; the look carries it out after |
| the settings of a new link (`TransportState::life_times`) and the face of one taken off a port (`take_face`) | a frame of their own, which no accepted link's turn is over |
| what does not move | what is taken, in which order, and what is told before the replay: the lost tokens, the ended gets, the faces |

About 290 of the look's 384 and of `session_turn`'s 704 are to leave the deepest call **E**.

Built: nostd +144, pdef +224, api +176, ship +284 (text +272), static RAM 0 **M** (b3f90f8fcee on
dbbe7bbae9b): the calls and the value handed back. The peaks are not measured.

### 8.8 RT: a paced turn counts what its link was sent

A replay of a new link's declarations is paced, so many messages a turn, with a wait between two
turns (`ReplayPacing`). A key expression under `on-use` is told only before the first message that
names a key by it, and what is a group's alone is told to no link; each answered as taken, so each
spent a place of the turn's burst with nothing sent. An open with many keys waited turns for them.

| what | how |
|---|---|
| what a link is told nothing of | one question, `replay::tells_nothing`, asked before the send, in place of an answer inside each send |
| the turn | counts `Wrote::Took` alone; `Wrote::Untold` holds the row told and spends nothing |
| `engine::tell_keyexpr` | deleted: its one case is the question above |

Built: nostd -16, pdef +64, api +64, ship +64 (all text), static RAM 0 **M** (d2e6a29321c on
e950dc6c692). It is `engine::lend_on`, +77 in pdef and +87 in ship, which the compiler lays inline otherwise; no body
was added in it. The two sends it takes inline, `ControlMsg` and `OwedSend`, each ask the question;
the step SO, one send of a change in place of the two, asks it once and is to repay the 64.

### 8.9 PL: the walk of a face's debts hands each change back

The first turn of a link's replay and the telling of a declaration both wrote what a face is owed
from inside the walk that finds it: `write_owed` held a sink and called it over its own frame, so the
link's send lay below the walk. The walk now answers and does not send.

| what | how |
|---|---|
| the walk (`wz_session_control::owed::OwedWalk`) | `next` answers the next change, a frame that has returned before it is sent; `wrote` takes what came of it; `ends` says what the face is still owed |
| the send | one loop of the engine, which a row told ahead of the debts goes through too |
| deleted | `OwedSink`, `write_owed`, and `write_face` in both its forms |
| what does not move | the order of a face's changes, what a refusal and a link with no room leave owed, a key told in the frame of the change made on it |

About 350 of the 3,512 of the chain of a declaration are to leave the deepest call **E**. No image
moves **M** (dadea128d06 on d2e6a29321c): each of the four is built `wz_told_at_once`, which keeps no
debts, so the walk is in the C library's form alone. The peaks are not measured.

### 8.10 ZL: a link's place still at zero is not zeroed

A session's block comes zero from the system, and the first link made in a row found its room in it
zeroed again, twice over: the kernel's room whole before the parameters were laid, and then each field
of the kernel that starts at zero. In the second session's first link, single-threaded, 26 lines of
the C library's fill lie there, 10 of them of memory nothing else in the phase touches **M**
(`a1ee7790487`, stated profile).

| what | how |
|---|---|
| a row's first kernel | made in the zero it lies in: a kernel's token ids start at 1 and only grow, so a counter at 0 says no kernel was made there (`SessionCore::kept_params_place`) |
| a row's later kernels | the room is zeroed as before, once |
| the fields that start at zero | left as they lie (`left_empty`), so `init_core` holds no store for them; a type may be left so only where it says that zero bytes are its empty value (`ZeroEmpty`) |
| a build with its assertions | looks that a room said to be new is zero |
| an accepted link's name | the one placed text of the crate, whose empty value writes its length alone |
| deleted | `Locator` of the accepted links' table |

Sizes against its base: nostd -16, pdef -16, api -16, ship -32, RAM +0. 13 lines of data **E**; the
lines are not counted yet.

### 8.11 EC: a plain link reads no config, no statement and no link it has not

A link's endpoint is most often an address alone, in a session that states nothing of any link. Its
making still read the empty config through the reader of every key, three bodies down, and read the
statement of its endpoint, its path and its node, all empty, to write each of the session's own
values over itself. A face was read the same way: its dial was asked for before its link, though it
is dialled once and read at every step after.

| what | how |
|---|---|
| a text that ends with its address | names its link before any reading of a config span (`reading`); neither rule reads anything of it |
| a statement | read only where the session makes one or the endpoint's config holds something (`link_settings_of`, an `Option`), by the link's making and by its life's times alike |
| what a statement says | written by two bodies of their own, `offer_stated` over the parameters and `state_on` on the actions, which a plain link does not enter |
| the stack a link rides | `Config` at once where no statement is made (`LinkStatements::carrier_of`) |
| a face's link | matched once and first (`read_face`); the dial's answer, a stand-by and a departure are read behind it, where there is none |
| a quiet link | one whose reading is a tick and not over is judged by no node |

About 28 lines of code of the second session's first link **E**: 11 of the text, 12 to 16 of the
statement, 5 of the face; not counted yet. Sizes against its base: nostd -32, pdef -92, api -176,
ship -240, RAM +0.

### 8.12 DL: every step of a dial is taken in one body

A dial already kept its whole state in its face's row: not begun, an address under way, addresses
left. Its steps were still ten bodies, each reading that state again: one began it, one asked it, one
passed it on, one walked its host's addresses, one settled its answer, and a build of two stacks had
a begin of its own beside them. One dial of the second session's first link ran 3,280 bytes of them
in 71 lines **M** (`a1ee7790487`).

| what | how |
|---|---|
| a step of a dial | `crate::dial::step`, told by `DialTurn` whether it begins or asks (two calls again since 8.14); one loop asks, takes a refusal to the next address of the host and begins it |
| the walk of the loop | `walk_turn`, over the stack's calls, so tests that need no stack hold it |
| a face's dial | `LinkSupervisor::step_dial`, which also places what the step came to in the row |
| which stack a dial rides | `EitherLinks::dialled_over`, asked by the plan of the dial and by the begin of each address |
| an address refused or late | passed over as before, on the stack that began it, and asked at the next step |
| deleted | `answer_dial`, `settle_dial`, `Dial::begin_on`, `Dial::answer_on`, `Begun::begin_next`, `Begun::pass_on`, `begin_planned`, `begin_dial_on` in both its forms |

Measured at `dbcfa5b1e5b` **M**: nostd -624, pdef -512, api -608, ship -648; instructions, open/call of the second
session -84 with several threads and -126 with one, and open/links of the second session +329 with
several threads (49,291 to 49,620), which section 8.13 takes back. The lines are not counted yet.

### 8.13 DL-2: a dial under way is asked in its face's own step

With several threads a dial is asked at the reads of its face until it answers, three times in the
second session's open/links. Each ask went through three bodies, though all it reads is the dial's
place **M**:

| body | instructions, three asks | of them for the ask |
|---|---:|---|
| `step_dial` | 289 | the row, the time the address is given up at, the endpoint's text, the answer placed |
| the holder's closure | 93 | the step's nine words handed on, its answer copied twice |
| `dial::step` | 439 | the turn read, the dial polled, the answer written for the caller |
| before DL: `answer_dial`, `settle_dial` | 450, 33 | all of it |

| what | how |
|---|---|
| an ask | `dial::take_turn`, laid in `step_dial`: the dial polled where it lies |
| an address begun, the first or the next | `dial::walk_on`, the one body of its own, entered only then |
| the endpoint's text | read where an address is begun, and by no ask |
| the time an address is given up at | asked of the life where the address is silent and the host has another |

The target is open/links of the second session below 49,291; it is not counted yet.

### 8.14 DL-3: a dial's begin has returned before its answer is asked

An open in one thread is at its deepest where a dial asks the program for its link **M**
(`892e2b20e2e`, 3,224 bytes, the second session): `step_dial` lay under that call with 512 bytes, though
what those hold (the dial's answer, the link it makes, the refusal, their place in the row) is read
only once the address is begun. DL had made the begin and the first ask one step.

| what | how |
|---|---|
| a dial begun | `LinkSupervisor::dial` calls `crate::dial::begin`, which returns before anything is asked |
| the first ask, and every later one | `LinkSupervisor::step_dial`, by `crate::dial::ask` |
| what either came to, placed in the row | `LinkSupervisor::place_answer`, one body out of line |
| an address begun, the first or the next | `dial::walk_on`, still the one body |
| deleted | `DialTurn`, `DialAsk`, `dial::step`, `dial::take_turn`, `Dial::step_on` |

An address passed to at a refusal is still begun under `step_dial`: a host of several addresses
keeps the old depth there. The target of the second session's open is below 3,096 bytes; it is
not measured yet.

### 8.15 DL-4: a link's session is built before it is begun

With DL-3 in, the deepest call of that open is the InitSyn's **M** (`eeb0180ee93`, 3,160 bytes, the second session):
`place_link_session` lies under the frame's making and sending with 752 bytes. The frame was sent from inside the building:
the session's record was written in its place and its machine stepped into its role in one body
(`LinkSession::init_in`), under everything the link is built from.

| what the 752 bytes hold | who reads it once the InitSyn leaves |
|---|---|
| the row, its slot, the hold of its place | the caller, which has them |
| the link the dial made, the endpoint and the node it was made for, the parameters' place | the building |
| the calls the link's session is given, its bounds, the words its row lends it | the building |
| the record's fields on their way to their places, the waits and the halves handed back | the building, and the row, which keeps them |

Nothing in it is wanted under that send, so nothing in it is moved to another place: the building returns, and the
caller begins the session after it.

| what | how |
|---|---|
| a session built | `LinkSession::init_in`: the machine initialised, in no role, nothing sent |
| a session begun | `LinkSession::begin`, by the owner of the record: `begin_handshake` once the row holds the link whole |
| a pump | builds and begins in one call, as before: its loop owns the record |
| the build whose first step begins the session | the same body, `activate`, at that step |
| deleted | the role handed to the building, the machine's steps in it, `PlacedWire::record` |

What the building tells the session's tables of the link, and the gates it closes until the link's Open, now stand
before the link's first frame leaves, not after it. A link the building refuses has sent nothing.

Estimated at 2,400 to 2,500 bytes for this chain. The peak is then another's, at about 3,000; neither is measured yet.

### 8.16 DL-5: a dial's begin and its ask are two calls of one body

DL-3 parted the begin from the ask by giving each its own body in its caller. The frames of the plain
image say what that cost **M** (`f89ea869240` to `277846b78bd`, x86-64, the bytes a body takes of the stack):

| body | before DL-3 | after it |
|---|---:|---:|
| the engine's `dial`, which `LinkSupervisor::dial` is laid in | 56 | 168 |
| the closure the holder's place is handed to at a begin | - | 88 |
| `step_dial` | 120 | 104 |
| on the stack where an address is first begun | 176 | 256 |
| code of the image | - | +288 |

What had to leave the stack under a begin is the placing of an answer, and it did, in `place_answer`. The begin's own
body holds the link made and the refusal a second time.

| what | how |
|---|---|
| a dial begun | `LinkSupervisor::step_dial`, told the stack to begin it on, which returns with nothing asked |
| the first ask | a second call of the same body, once the first returned |
| either step | `dial::step`: the walk's first address, or the one after the address refused, both by one call of `walk_on` |
| deleted | `Dial::begin_on`, `Dial::ask_on`, `dial::ask`, `dial::ask_over`; `dial::begin` is the tests' alone |

**M** (`24b00e97c91` to `295059a4f88`): flash nostd -288, pdef -272, api -288, RAM 0 in each; in the plain image the
engine's `dial` takes 72 bytes and `step_dial` 104 as before, so an address first begun lies 80 less deep. In a build
whose links are the program's the frame of `step_dial` is larger than these and was not read.

With it the replacement of the dial, DL to DL-5, is complete:

| what was promised | what it came to |
|---|---|
| the stack of a second session's open in one thread below 3,096 bytes, from 3,160 | 3,000; under a profile 2,904 and 2,936 **M** (`077fdbea9ac` to `87dcca0178f`, before DL-5) |
| the bytes of code DL-3 and DR-1 left owed: nostd +288, pdef +160, api +192 | repaid by DL-5: 0, -112, -96 over the three |
| no byte of RAM | none in any step measured; DL-4's images were not measured by themselves |
| one body for every step of a dial, none of the old beside it | `dial::step`; every body the steps list as deleted is gone |

The deepest call of that scene is no longer an open's: it is a message handed to its callback, at 3,160, which is not
this replacement's.

## 9. Completion

The default call no dearer than before OE-1; no image larger than before the redial's dial (OE-2b);
one dial for the first open and the redial; RAM 0; none of the bodies of
section 3 left beside the new ones; the open of a session, its start, its held links and its driver's
open through one `start` and one wait; the two promises of section 7 measured, each against its own,
and written here whatever they read, each call as two values, the config and the rest. The cell
`open/call` is won only where, with the switch on, the two are below 27,042 together: the config at
its floor of about 3,500 and the rest below 23,542, from 31,853.

## 10. Decided (2026-12-24)

1. `at-first-run` is widened to every session (4.5). The default open's promise stays, connected or
   an error when it returns, and a test holds it.
2. The failure's code lies in a reserved byte (section 5), 0 for no failure; every place that makes
   the structure is checked to write that byte 0 first. An ABI record, no size moves.
3. The connect persistence is counted from the first step: it bounds the time of trying, and a
   program that starts a session long before it steps it would otherwise fail without one try. For
   the open that waits the two moments are one, which a test holds.
