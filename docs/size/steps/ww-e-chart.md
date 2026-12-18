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

E2 waits on SCE: ADR 0168 stage 2 is not accepted, and it must compile a delayed send whose delay is
computed from host-written words, with the due seam of 6.8 question 3. An image of today links no
delayed-send scheduler of SCE; if stage 2 brings one rather than the seam, its bytes are counted
against section 4's last item and the target is read again before E2 is built.
