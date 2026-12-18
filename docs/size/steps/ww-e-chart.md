# WW-E: one transport chart, read by bytes

Status: design, 2026-12-17, lane `link-slots`. Step **WW-E** of the register
(`deploy/size-steps/register/WW-E.toml`), first written in `docs/size/win-design/win-wire.md` section 5
and ruled in `docs/c-abi-migration/transport-l2.md` 6.8 and 6.10. This note is what the replacement rule
asks before a step is built: zenoh-pico's bodies of the job with their bytes, the wz bodies the step
deletes with theirs (linked bodies only), and a target a case.

## 1. The reading

The size ledger's explain reports of pico-api-coop-nostd and pico-client-coop-nostd written
2026-12-17 17:23, zenoh-pico at `6a881c21dad1`, each body given to its family by the register's
families of `origin/main` `41025ef77b`. These are the numbers to read this step by, and not the
register view's rows, which are of the 2026-12-15 reading: by these families `transport/rest` holds
no byte on either side. A family's bytes are its sum over the areas it is read in (sessions, driver,
transport). Numbers are api / client.

| family | wz | zenoh-pico | over |
|---|---:|---:|---:|
| transport | 12,448 / 8,650 | 6,634 / 5,664 | +5,814 / +2,986 |
| peers | 19,737 / 6,617 | 6,766 / 4,017 | +12,971 / +2,600 |
| platform | 3,910 / 2,110 | 6,487 / 2,806 | -2,577 / -696 |
| lease | 3,304 / 2,042 | 1,660 / 756 | +1,644 / +1,286 |

zenoh-pico's peers are read after the family map moves `_zp_start_transport_tasks` (394 / 182 B) to
the executor's family. The lease family is not one of the step's families in win-wire; it is read
here because the deadlines the chart takes over are its bodies (section 4).

## 2. zenoh-pico's job, by function

The handshake and the transport's making, `src/transport/unicast/transport.c` and
`src/transport/manager.c`, api:

| function | source | B | what its lines do |
|---|---|---:|---|
| `_z_unicast_handshake_open` | `transport.c` 95-200 | 850 | one deadline for the whole open (`z_clock_advance_ms(&recv_deadline, Z_TRANSPORT_CONNECT_TIMEOUT)`); InitSyn made and sent; the InitAck read and checked by id and flag; the three size parameters and the patch each taken down or refused; the key and request id widths; a client's initial sn drawn; the OpenSyn made with the cookie and sent; the OpenAck read; the lease taken down; the rx sn |
| `_z_unicast_handshake_listen` | `transport.c` 202-288 | 610 | the same, the other side: InitSyn read, InitAck answered with each parameter taken down, OpenSyn read, OpenAck sent, under one deadline (`Z_TRANSPORT_ACCEPT_TIMEOUT`) |
| `_z_new_transport` | `manager.c` 200 | 813 | the link opened, the handshake run, the transport made |
| `_z_unicast_transport_create` | `transport.c` 76 | 571 | the transport's buffers and locks, cleared again on a failure |
| `_z_unicast_open_peer`, `_open_client` | `transport.c` 290, 295 | 169 | the initial sn and the side chosen |
| `_z_unicast_send_close`, `_transport_close`, `_z_transport_close` | `transport.c` 314, 323 | 87 | a Close made and sent |
| `_z_transport_open_error_is_retryable` | `manager.c` 261 | 24 | which open failure a caller retries |

The handshake is written twice, once a side (850 + 610 B), and its deadline is one clock value a side,
read by each blocking receive. There is no machine and no deadline table: the code's order is the
state, and a passed deadline is a receive's error. The dial and its retries are the session's
(`_z_open_connect_locator` 1,125 B, `_z_client_reopen_task_fn` 892 B, `_zp_add_peers_task_fn`
422 B, all peers), each a loop over endpoints with its own sleep.

## 3. wz's job, by body

Two compiled machines trade events for one life: the link's (`unicast_link.scxml`,
`UnicastLinkCompiled`) and the session's (`session_fsm_unicast.scxml`, `SessionFsmUnicastCompiled`
and its actions `SessionActionsBinding`). The link's machine is driven by hand: `UnicastLink::input`
is a match on the link's state that turns each input and each passed deadline into the machine's
event, and `walk_on` picks the next endpoint or the wait. The session's deadlines and the lease's are
read by hand from the link's state (`TransportTimers::read_due`, `drive::lease_deadlines`,
`drive::keepalive_deadlines`), and the dial's bookkeeping is the supervisor's
(`LinkSupervisor::answer_dial`, `end_dial`, `put_dial`).

| body | family | B api / client |
|---|---|---:|
| `SessionFsmUnicastCompiled::process_event` and its `sce_effect_*`, `SessionFsmUnicastPolicy::sce_enter_*` | transport | 1,027 / 737 |
| `UnicastLinkCompiled::process_event` | transport | 469 / 422 |
| `UnicastLink::input`, `UnicastLink::walk_on`, `FaceLife::input` | transport | 2,001 / 1,561 |
| `LinkSupervisor::answer_dial`, `end_dial`, `put_dial` | peers | 1,056 / 346 |
| `TransportTimers::read_due` | lease | 1,231 / 1,076 |
| `drive::lease_deadlines`, `drive::keepalive_deadlines` | lease | 343 / 335 |
| sum | | 6,127 / 4,477 |

Not deleted, though win-wire named them: `SessionActionsBinding` (1,977 / 1,071 B) is the session
machine's actions, the sends and the records of the handshake, which the one chart calls as its own
actions under the same names; `HandshakeDeadlineTracker` links no byte in either image.
`SessionLinkActions::init_core` (650 / 537 B, platform) is the making of the session's core and stays.

## 4. What the chart deletes, and what it costs

The chart (`sources/session/proposed/transport.scxml`) is one instance a row: the handshake states are
substates of the link's `Opening` and `Accepting`, each deadline is a delayed send of the state that
waits, cancelled on its exit, and the lease and the keep-alive are delayed sends re-armed by the host's
words `heard_ms` and `sent_ms` (transport-l2 6.10 items 1-4). What it takes from the table of section 3:

- the two machines and the events they trade, for one printed step: 1,496 / 1,159 B go, the one step
  costs about 1,300 to 1,900 / 1,100 to 1,600 B (it holds the link's states beside the session's, and
  the deadlines' sends and cancels);
- `UnicastLink::input` and `walk_on`: the match on the state and the deadline compares go into the
  chart's transitions and guards; the writes to the life's data (`has_been_up`, the redial pace, the
  endpoint row) stay as the chart's actions: 1,200 to 2,001 / 1,000 to 1,561 B go;
- the dial's bookkeeping becomes `Dialing`, `Backoff` and `Released`; the host's classification at
  `Released` stays: 500 to 1,056 / 150 to 346 B go;
- the deadlines read by hand go for the due seam, the earliest pending delayed send of the row as one
  value of the session's clock (6.10 item 4), about 150 to 300 B: 1,574 / 1,411 B go.

Per message: none on the data path. Per link event one dispatch instead of two machines trading events.

## 5. Targets, fixed before the measure

| family | api: wz now, after | client: wz now, after |
|---|---|---|
| transport | 12,448, 10,250 to 11,650 | 8,650, 7,030 to 8,090 |
| peers | 19,737, 18,680 to 19,240 | 6,617, 6,270 to 6,470 |
| lease | 3,304, 1,880 to 2,030 | 2,042, 780 to 930 |
| platform | 3,910, 3,910 | 2,110, 2,110 |
| sum of the four | -2,570 to -4,680 | -1,820 to -3,230 |

After WW-E the transport family still loses to zenoh-pico's, and each of its other bodies has a step
and an owner:

| bodies | B api | step | owner |
|---|---:|---|---|
| the unit's receive: `SessionLinkActions::dispatch_network_message_in`, `drive::fragment_in_face` | 1,660 | WW-ROW (WW-U folded into it) | `link-slots` |
| a transport message read by its view: the facts `dispatch_network_message_in` reads twice | in the row above | AX-8 | `ax-form-1216` |
| the transmit's lend: `RingLend::lend`, `TransportTx::emit_on_link` | 590 | OL-6b | `perf-tx` |
| the handshake's sends: `SessionActionsBinding` | 1,977 | E3 below | `link-slots` |

The peers family is WW-R1's and the read-turn lane's (`Session::place_link_session` 1,652 B,
`dial_besides` 907 B, `Session::walk` 756 B).

## 6. Steps

1. **E1, after SCE's review sets its shape.** The 6.10 ruling's two superstates cannot both hold:
   `Established` would sit in the lease's (with `MemberActive`) and in the transmit side's (with
   `GroupRunning`), and the JOIN beacon is not re-armed by `sent_ms` as the keep-alive is. The lease's
   alone, written on a parent, needs its expiry guarded where the child's transition is taken first,
   which the model cannot break (it holds `heard_ms` fixed) and so weakens the coverage run, or a
   guard on `In()`, which stage 2 does not list. What it saves compiled is one send, cancel and
   assign. The question goes to SCE with E2's; the document stays under `proposed/` as it is.

   SCE's answer names the shape: the common superstate arms on entry, cancels on exit and re-arms
   (internal, `heard_ms !== armed_heard_ms`); `Established` and `MemberActive` each expire on
   `heard_ms === armed_heard_ms`. Whether a model that moves `heard_ms` (any increase between two
   macrosteps, in place of the constant it is today) keeps the coverage run's strength:

   - Only with the properties restated. Under a moving `heard_ms` the correct chart takes
     `lease.check` in `Established` and stays there (the re-arm), which `TR-ESTABLISHED-EXIT` as
     written forbids: its lease clause must read "leaves on `lease.check` exactly when
     `heard_ms === armed_heard_ms`", and `TR-LEASE-TIMER` gains "a lease is pending while
     `Established` or `MemberActive`".
   - The alteration named today, the re-arm's condition made true, can then break nothing in this
     shape: the parent is reached only where the child's condition is false, which is where the
     re-arm's is true already. It is an equivalent alteration by construction, and the closed list
     takes two in its place: the child's expiry condition made true (broken by the restated
     `TR-ESTABLISHED-EXIT`) and the re-arm's send taken out (broken by the restated
     `TR-LEASE-TIMER`).
   - The moving word is the generator's to model: the modules are written by `sce-codegen model` and
     Layer B2 refuses one written by hand, and today a word no event writes is held at its initial
     value. The model needs `heard_ms` declared as written by the host (a statechart's
     `sce:direction="in"`, or what SCE names it) and havocked upwards, with the difference
     `heard_ms - armed_heard_ms` kept finite (0 or one step), which is SCE's proof question (3).

   So E1 is built before ADR 0168's revision only if SCE's model already havocs a host-written word
   of a statechart; otherwise it waits for that, and lands with the restated properties and the
   two alterations in one commit.

   SCE's model is built for it (read on SCE's origin/main `0f085dd09f4`, 2026-12-18). ADR 0172
   decides the reading (D6, amended 2026-11-30): the model chooses each input anew as each turn
   opens and `_x.now_ms` never below the last turn's, which is the moving `heard_ms` this step asks
   for. A document that declares `<sce:sampled data="_x.now_ms">` has its model take the instant as
   the turn's input, a field chosen as each turn opens from the moments named and never below the
   last (built 2026-12-08), and an input's values are named the same way (built 2026-12-07); a read
   of either with nothing named is refused by name (`INPUT`, `INSTANT`,
   `sce-build/src/formal/document_model.rs`). ADR 0156's order steps 2a and 2b are built
   (`sce-codegen model` translates a `sce-static` document, its status amended 2026-12-17), 2c in
   part: what is not translated yet is refused by name through the closed list `Construct`. E1's
   code is written once wz's SCE pin is past that commit, with the restated properties, which are
   wz's, and the two alterations in one commit.
2. **E2, at the SCE pin move that compiles it.** The chart moves up beside the four documents it
   replaces, and in that one commit the four documents, their generated forms, the bodies of section
   3 and the hand reading of the deadlines are deleted (6.10 item 5: no image carries both).

3. **E3, after E2.** The handshake's sends written once for both sides, as the chart's transitions are:
   zenoh-pico writes each message inline in its two handshake bodies (section 2), wz one action a
   message a side (`send_init_syn`, `send_init_ack_with_cookie`, `send_open_syn`, `send_open_ack`).
   Its bytes are read on E2's image; it is not in the estimate.

E2 no longer waits on SCE for the timers. ADR 0168's amendment of 2026-12-17 ("The delayed sends
of a compiled machine as slots, and `In()`") is built at SCE `7fcbb85c251`, and wz's pin on main
(`49224fe337e`) is past it: a `<send delayexpr>` over inputs the host writes is of the compiled
class where its delay is the saturating time left of a ranged input, the sends of a document none of
whose timers is armed while it waits are kept in slots the generator allocates (`DueSlots<N>`, no
scheduler linked), and the host reads the earliest armed slot (`next_ready_at`) and fires what has
passed (`tick`), which is the due seam of 6.8 question 3. The chart as written today is not of
that class; section 7.4 lists what its rewrite changes, and section 7 reads the step by bytes.


## 7. Completion proof

Read 2026-12-18 from the size ledger's explain reports of pico-api-coop-nostd and
pico-client-coop-nostd, wz at `45543c07c9`, zenoh-pico at `6a881c21dad1`. A body's bytes are its
symbol's, summed over the areas the report reads it in, its inlined callees with it; a body with no
symbol of its own (inlined into another) is named with its host and read by its lines, **M** where
no report gives them. Numbers are api / client. pico-client-coop-nostd-on-use links the client's
lease and link bodies byte for byte (its reading of 2026-12-15) and is read as client here; pdef and
ship have no explain path and are **M**. No figure of this section is a size-verdict's: each
image's verdict is read once the steps are built.

### 7.1 zenoh-pico's job, by function and line

| function | source lines | B | what its lines do |
|---|---|---:|---|
| `_z_unicast_handshake_open` | `unicast/transport.c` 95-200 | 850 / 850 | one deadline for the whole open; InitSyn, InitAck, OpenSyn, OpenAck in code order, each receive failing at the deadline |
| `_z_unicast_handshake_listen` | `transport.c` 202-288 | 610 / 610 | the same for the accept, under `Z_TRANSPORT_ACCEPT_TIMEOUT` |
| `_z_new_transport` | `transport/manager.c` | 845 / 618 | the link opened, the handshake run, the transport made |
| `_z_unicast_transport_create` | `transport.c` 32-93 | 571 / 424 | buffers and locks, cleared on a failure |
| `_z_unicast_open_peer`, `_open_client` | `transport.c` 290-312 | 169 / 169 | the initial sn and the side |
| `_z_unicast_send_close`, `_transport_close`, `_z_transport_close` | `transport.c` 314-325 | 87 / 87 | a Close made and sent |
| `_z_transport_open_error_is_retryable` | `manager.c` | 24 / 24 | which open failure is retried |
| `_zp_unicast_lease_task_fn` | `unicast/lease.c` 128-170 | 673 / 237 | 130-134 the transport's state; 138-150 a client: the `_received` flag cleared and the task woken one lease later, or the transport failed; 152-167 a peer: the expired peers taken out of the list |
| `_zp_unicast_failed_result` | `lease.c` 75-126 | 469 / 220 | the Close with EXPIRED, the transport cleared, the reopen task spawned |
| `_zp_unicast_keep_alive_task_fn` | `lease.c` 172-214 | 464 / 253 | 181-191 a client: a KeepAlive where nothing was sent, `_transmitted` cleared, woken a lease over the factor later; 194-211 a peer, the same to every peer |
| `_zp_unicast_send_keep_alive`, `_z_send_keep_alive`, `_zp_send_keep_alive` | `lease.c` 66-73 | 92 / 77 | a KeepAlive made and sent |
| `_z_client_reopen_task_fn`, `_drop` | `net/session.c` 554-618 | 977 / 961 | 565-583 the open run again, a retryable failure woken 1 s later; 586-603 the declarations sent again; 607-609 the sibling tasks resumed |
| `_z_open_connect_locator` | `net/session.c` 189-266 | 1,385 / 1,353 | the dial of one locator with its retries and sleeps |
| `_zp_add_peers_task_fn` | `net/session.c` | 453 / 0 | a peer's dial of its other endpoints |
| `_zp_start_transport_tasks` | | 394 / 182 | the read, lease and keep-alive tasks spawned |
| `_zp_multicast_lease_task_fn`, `_keep_alive_task_fn`, `_send_keep_alive` | `multicast/lease.c` | 1,005 / 0 | a group's member expiry and its JOIN beacon |
| sum | | 9,068 / 6,065 | |

The split of a function's bytes over its line spans is **M** (a frames report of the pico image
gives it). The deadlines are lines of these bodies, not bodies: one clock value a side in the
handshake, one wake-after per task, a flag the lease reads a lease later (so a client is lost
between one and two leases after it was last heard).

### 7.2 What the finished replacement deletes, by body

| body | B | goes |
|---|---:|---|
| `SessionFsmUnicastCompiled::process_event` and its `sce_effect_*`, `SessionFsmUnicastPolicy::sce_enter_*` (with the lease monitor's and the keep-alive worker's start and stop, inlined) | 987 / 720 | whole |
| `UnicastLinkCompiled::process_event` | 469 / 422 | whole |
| `SessionFsmMulticastCompiled::process_event` | 135 / 0 | whole |
| `MulticastPeerCompiled::process_event` | 130 / 0 | whole |
| `TransportTimers::read_due` (with `check_link_deadlines`, `HandshakeDeadlineTracker::poll_link` and `drive::judge_lease`, `judge_keepalive` inlined; the lines of `session_timeouts` in it are 203 / 166) | 1,139 / 1,031 | whole, less the due seam of 7.3 |
| `drive::lease_deadlines` | 166 / 166 | whole |
| `drive::keepalive_deadlines` | 198 / 177 | whole |
| `SessionFsmUnicastActions::set_close_reason_generic`, `_invalid`, `_expired` | 27 / 17 | whole: the chart assigns the reason |
| `LinkSupervisor::end_dial` | 274 / 53 | whole |
| `LinkSupervisor::answer_dial`, `put_dial` | no symbol: inlined into `ask_dial`, `hold_dialled` (157 / 110), `put_link` (78 / 61) | **M**, by line |
| `LinkState::end_keepalive_tick`, `LinkStamps::keepalive_tick_at`, `set_keepalive_armed`, the due's `rearm` on arming and lowering a duty | no symbol: inlined into the bodies above and the stamps' doors | **M**, by line |
| `MulticastDispatcher::sweep_with` | no symbol in either image | 0 |
| `UnicastLink::input` (1,643 / 1,299), `UnicastLink::walk_on` (277 / 262), `FaceLife::input` (81 / 0) | 2,001 / 1,561 | in part: the match on the phase and the deadline compares go into the chart's transitions and guards; the writes to `LinkData` (the round, the pace, the rests, the departures) stay as the chart's actions: 800 to 1,400 / 600 to 1,100 |
| `UnicastLink::init_in` | 307 / 291 | in part: `LinkTimes` and `TimesUs` lose the deadlines the chart keeps: 0 to 100 / 0 to 100 |
| the four documents `unicast_link.scxml`, `session_fsm_unicast.scxml`, `session_fsm_multicast.scxml`, `multicast_peer.scxml` and their generated forms under `out/wz-session-core/` | the machines' rows above | whole |

Sum of what goes: 4,325 to 5,025 / 3,186 to 3,786. The whole bodies alone are 3,525 / 2,586.

### 7.3 What stays and is not counted as deleted

The handshake's sends and the actions the chart calls under their names (`send_init_syn` 107 / 121,
`send_init_ack_with_cookie` 435 / 0, `send_open_syn` 223 / 46, `send_open_ack` 223 / 0,
`send_close_frame_with_reason` 117 / 113, `record_established_at` 783 / 730, `release_link` and
`link_driver_open` 40 / 29): E3's. The shell of every compiled machine (`sce_rust_runtime::compiled`,
650 / 249), which the scouting machine and the chart keep. The due word (`due_word`, 996 / 504):
the host stores the chart's earliest armed slot in it, and the loop's one wait reads it as today.
`LinkData`'s classification (the next endpoint, the round's wait, the rests) and its writes.

### 7.4 The new path, by part, and the spike that measures it

The chart as today's document writes it is outside the compiled class at four places (ADR 0168,
the amendment of 2026-12-17, its table), and its rewrite is the first part of E1:

- the host's words `heard_ms` and `sent_ms` are inputs (`sce:direction="in"`), the lease and the
  keep-alive's interval ranged inputs, and every other bound a `uint32` input: a `uint64` variable
  is refused as a delay, and the bounds are the host's;
- the lease and the keep-alive are armed for the time left, `saturatingSub(lease_ms,
  saturatingSub(_x.now_ms, heard_ms))`, and re-armed by the same expression; `armed_heard_ms`,
  `armed_sent_ms` and the differences of two words (`heard_ms - armed_heard_ms`), refused, go;
- every re-arm on a timer's own event cancels the timer first (the lease, the keep-alive, the JOIN
  beacon), or the machine keeps the runtime's scheduler;
- `send_close_frame_with_reason` hands no argument: the host reads the published `close_reason`.

With 6.10 item 3 written as SCE named it (section 6, step 1): the lease armed on the entry of one
superstate of `Established` and `MemberActive`, cancelled on its exit and re-armed there while the
peer is heard, each child expiring under the opposite guard, and a `member.rejoined` that re-arms
for the lease the JOIN restated.

| part | B, estimated |
|---|---:|
| the chart's compiled step: one `process_event` with `In()` folded, the content functions, the slots' stores (from the two machines it replaces, 1,456 / 1,142, with the merge's transitions and the timers' arms and cancels) | 1,500 to 2,100 / 1,100 to 1,600 |
| `DueSlots<2>`: `next_ready_at` and `tick` | 150 to 300 / 150 to 300 |
| the host's seam: the inputs read from the link's stamps as a turn opens, the earliest slot stored in the due word | 100 to 250 / 100 to 250 |
| sum | 1,750 to 2,650 / 1,350 to 2,150 |

The spike that fixes this row before any code step: the rewritten chart generated by the pinned
`sce-codegen` (`generate -l rust --no-std`) and built for the MCU target with an empty policy, its
`process_event`, content functions and slot bodies read by symbol. It is asked of the coordinator
with the design.

RAM, a row: the slots hold two instants, their armed bits and ranks; the life's `deadline_us` and
`until_us`, the handshake tracker's armed deadline, `keepalive_tick_at` and the two machines' state
words go: **M**, judged `<= 0`.

### 7.5 Targets of the finished replacement

| | api | client | client on use | nostd | pdef | ship |
|---|---:|---:|---:|---:|---:|---:|
| deleted (7.2) | 4,325 to 5,025 | 3,186 to 3,786 | as client | as client | **M** | **M** |
| new (7.4) | 1,750 to 2,650 | 1,350 to 2,150 | as client | as client | **M** | **M** |
| change | -1,675 to -3,275 | -1,036 to -2,436 | as client | as client | **M**, judged `<= 0` | **M**, judged `<= 0` |

The peer image, by the same reading (7.6): deleted 3,762 to 4,362, new 1,650 to 2,550, change
-1,212 to -2,712.

Each new-minus-deleted is `<= 0` at both ends of its range. The register's first estimate
(-2,570 to -4,680 api) counted all of `UnicastLink::input` and `walk_on` and the whole of
`LinkSupervisor`'s dial bodies; it is replaced by this one.

### 7.6 The peer image, and its lease row

Read 2026-12-18 from pico-peer-coop's explain report, wz at `e05fe3eebb`, zenoh-pico at
`6a881c21dad1`, as 7.1 and 7.2 read the others. The peer links the unicast path with its accept
and no group. zenoh-pico's job of 7.1 is 7,227 B in it: the group's lease and beacon 0,
`_zp_unicast_lease_task_fn` 484, `_zp_unicast_keep_alive_task_fn` 456, `_zp_unicast_failed_result`
220, `_zp_add_peers_task_fn` 453, `_zp_start_transport_tasks` 198, `_zp_unicast_peer_is_expired` 8,
the rest as api's.

| body | B, peer | goes |
|---|---:|---|
| the session machine, the link machine (the group's and the member's link in no peer) | 928, 431 | whole |
| `TransportTimers::read_due` | 1,069 | whole, less the due seam of 7.3 |
| `drive::lease_deadlines`, `drive::keepalive_deadlines` | 166, 177 | whole |
| `SessionFsmUnicastActions::set_close_reason_*` | 17 | whole |
| `LinkSupervisor::end_dial` | 274 | whole |
| `UnicastLink::input` (1,400), `walk_on` (262), `FaceLife::input` (81) | 1,743 | in part, as 7.2: 700 to 1,200 |
| `UnicastLink::init_in` | 300 | in part: 0 to 100 |
| deleted | 3,762 to 4,362 | whole bodies alone 3,062 |
| new (7.4, from the two machines' 1,359) | 1,650 to 2,550 | |
| change | -1,212 to -2,712 | `<= 0` at both ends |

The lease row. The reading of 2026-12-15 holds the peer's lease cells at sessions 1,079 against
zenoh-pico's 57 and transport 1,244 against 948. Today's explain moves `read_due`,
`lease_deadlines` and `keepalive_deadlines` into `links`: the family table searches the whole
symbol name, and these bodies' type arguments now name `link_body::LinkBody` and `ip_stack`,
which are `links` patterns. Read by each body's own path, its type arguments left out, the row is:

| body | sessions | transport | driver | under WW-E |
|---|---:|---:|---:|---|
| `TransportTimers::read_due` | 259 | 801 | 9 | deleted |
| `drive::lease_deadlines` | 73 | 93 | | deleted |
| `drive::keepalive_deadlines` | | 177 | | deleted |
| `LinkSession::due_ms` | 114 | 74 | 41 | in part: the handshake's and the link's deadlines go, the read of the chart's earliest slot stays |
| `Session::walk_dues` | 69 | 287 | 100 | stays: the engine's walk of the rows' due words |
| `zp_send_keep_alive`, the door | 224 | 102 | | stays |
| `SessionLinkActions::send_keep_alive` | 6 | 119 | | stays: the chart's action |
| `DueWord::write` | 107 | | | stays (7.3) |
| `settle_ledger`, `SessionTimers::lower` | 36 | 6 | | stays |
| `release_link`, `release_entity_handle`, `release_handle` | 30 | 9 | 16 | no lease's: the pattern `lease` finds `release` |
| zenoh-pico | 57 | 813 | 344 | |
| wz | 918 | 1,668 | 166 | |

Targets of the row once WW-E is finished: sessions 918 to 472 to 586, against zenoh-pico's 57;
transport 1,668 to 523 to 597, and with the chart's `DueSlots` where the table reads it in this
area (its name finds `due`, 150 to 300) 673 to 897, against 813; driver 166 to 116 to 157. What
stays over zenoh-pico in sessions is not a body WW-E deletes: the engine's walk of the due words,
the door and the due word's write, each another step's. The row's cell numbers are the gate's
once the table reads these bodies by their own path, which is the coordinator's to rule.

### 7.7 The steps, read against the pin

1. **E1**, the chart: its rewrite into the compiled class (7.4), the explorations naming the
   inputs' and the instant's values (`<sce:sampled>`), and the properties restated with the two
   alterations of section 6. One question stays with SCE: whether a property's step condition may
   read an input and `_x.now_ms` of the turn it observes, which the restated
   `TR-ESTABLISHED-EXIT` needs to say the row leaves on `lease.check` exactly when the lease ran
   out. Images: 0 (the document is under `proposed/`).
2. **E2a**, the chart generated: moved up beside the four documents, generated, and its binding
   over `SessionLinkActions` written with unit tests that drive it; no host runs it yet, so no image
   links it: 0.
3. **E2b**, a unicast row on the chart: the link's life and its session one instance; deletes
   `unicast_link.scxml`, `session_fsm_unicast.scxml`, their generated forms, `TransportTimers`,
   the lease's and the keep-alive's deadlines and judges, `HandshakeDeadlineTracker`, the session's
   timer actions, `end_dial` and the state match of `UnicastLink`: the bulk of 7.2.
4. **E2c**, a group and its members on the chart: deletes `session_fsm_multicast.scxml`,
   `multicast_peer.scxml`, their generated forms and `sweep_with`.
5. **E3**, the handshake's sends written once (section 6, step 3).

E2b and E2c may land apart (coordinator, 2026-12-18): the owner's ruling of 2026-12-17 lands a
replacement's steps as they are ready and judges it finished, so 6.10 item 5 of
`docs/c-abi-migration/transport-l2.md` is the replacement's completion condition, not a rule on
each step. Between E2b and E2c an api image runs a group's rows on their old machines beside the
chart; the replacement is finished when E2c has deleted them. Each step's measured deltas go into
the register row.
