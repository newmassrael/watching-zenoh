# The receive of a unit: what wz does after a unit is decoded, against zenoh-pico's

Status: closed 2026-12-18 with steps RXU-1 and RXU-2 built, lane unit-receive. Every figure is read from the
size ledger's explain reports of the three cases (`pico-api-coop-nostd`, `pico-client-coop-nostd`,
`pico-peer-coop`; measured commit `f11c06562588`, zenoh-pico pin `6a881c21dad1`), bytes given as
api / client / peer. A wz body's bytes are its symbol's; a line's bytes are the report's line table.
Nothing in this note was measured by this lane: the size of each step is the coordinator's to read.

**Closed, and why** (the coordinator's ruling of 2026-12-18 on this reading): the cell is work and
not form, the non-blocking establishment's checks, the stray-message policy, the kept datagram's
read on and the QoS gate (part 3); no structural replacement is opened for it past RXU-1 and RXU-2.

The cell is `docs/size/steps/one-drive.md` part 2's D6. That part listed in it the send's dispatch
(`SessionLinkActions::dispatch_network_message_in` 1,070 / 989 / 1,010, `dispatch_asked`,
`dispatch_written`, `dispatch_reply_parts`, `session::batch_door`, `engine::batch_link`,
`write_wire`, the `PlaceState` bodies): they are D7's, and are left out here.

## 1. zenoh-pico's same work, by line

zenoh-pico 1.10.2 (`vendor/zenoh-pico`). The explain reports keep no line table of zenoh-pico, so a
function's bytes are its symbol's and its lines are named by what each does; a function the compiler
inlined has no row and is counted in its caller.

| function (rooted path @ needle) | lines and what they do | B |
|---|---|---:|
| `src/transport/unicast/read.c` @ `static z_result_t _z_unicast_process_messages(` | a view of `to_read` bytes, then `while (_z_zbuf_len(&zbuf) > 0)`: one transport message decoded, handed to the switch below; the read position moved once | 281 |
| `src/transport/unicast/rx.c` @ `z_result_t _z_unicast_handle_transport_message(` | rx.c 280-323, a switch on the MID: Frame and Fragment to their handlers; KeepAlive, Init and Open cleared and passed over ("zenoh clients are not expected to handle accept messages on established sessions"); Close returns `_Z_ERR_CONNECTION_CLOSED`, which the read task ends the transport on; any other id cleared | 191 |
| `src/transport/unicast/rx.c` @ `static z_result_t _z_unicast_handle_frame(` | rx.c 104-132 the SN gate of each reliability (`_z_sn_precedes`, a drop clears the channel's defragmentation buffer and returns OK); rx.c 137-141 the records decoded and dispatched one by one | 297 |
| `src/transport/utils.c` @ `_z_sn_precedes`, `_z_sn_consecutive` | the gate's two tests | 27 + 14 |
| `src/transport/unicast/rx.c` @ `static z_result_t _z_unicast_handle_fragment_inner(` | rx.c 155-185 the gate as a Frame's; 187-205 the consecutive test and the markers; 207-224 the buffer allocated and appended; 226-258 the last fragment decoded and dispatched | 790 |
| `src/transport/unicast/transport.c` @ `static z_result_t _z_unicast_handshake_open(` | the initiator's establishment, straight-line and blocking: 112-118 the InitAck read and its MID checked (`_Z_ERR_MESSAGE_UNEXPECTED`); 121-156 its three sizes and its patch checked against the InitSyn and taken; 166 the peer's zid; 184-198 the OpenAck read, its MID checked, its lease and initial SN taken; the rest builds and sends the InitSyn and the OpenSyn | 850 |
| `src/transport/unicast/transport.c` @ `z_result_t _z_unicast_handshake_listen(` | the acceptor's, the same shape: the InitSyn and the OpenSyn read, checked and taken, the answers sent | 610 |

What the read shows. zenoh-pico's receive of an open session is one walk and one switch, and the
switch knows four messages; every refusal is a return code that goes up to the one place that
handles it, the read task, which closes the transport. Its establishment does not pass through that
receive at all: it is a blocking sequence of its own, which reads the one message it waits for and
fails on any other. The receive of a unit after its decode, for an open session, is 281 + 191 + 297
+ 41 = 810 B in every case, the fragment 790 more; the establishment's reads are part of 850 + 610.

## 2. wz's bodies of the cell

| body | api | client | peer | whose |
|---|---:|---:|---:|---|
| the unit walk and a Frame's dispatch inlined in `StreamFlow::receive` (its session-core lines: `dispatch_unit`, `walk_units`, `frame_in_place`, `admit_head_in_place`, `dispatch_units`) | 1,644 | 1,555 | 1,581 | this note |
| `drive::read_control_in_place` (`decide_admitted` inlined) | 2,153 | 1,331 | 1,960 | this note |
| `drive::control_unit` | 353 | 253 | 253 | this note |
| `drive::unit_out_of_step` | 315 | 299 | 299 | RXU-1 |
| `drive::refuse_frame` | 195 | 175 | 175 | this note |
| `drive::admit_fragment` | 203 | 146 | 146 | this note |
| `drive::end_unread` | 153 | 127 | 127 | this note |
| `drive::pass_over_records` | 94 | 87 | 87 | this note |
| sum of this note's | 5,110 | 3,973 | 4,628 | |
| `StreamFlow::receive`'s link lines and its lines with no source line | 2,500 | 1,563 | 2,516 | WW-ROW (`docs/size/steps/ww-u-row.md`) |
| `LinkRx::take_held`, `LinkRx::serve` | 1,452 | 1,327 | 1,327 | WW-ROW |
| `drive::fragment_in_face` | 911 | 1,607 | 1,607 | the rejoin's (`docs/size/steps/one-store-of-chunks.md`) |
| `fragment_in_face::{closure#0}` | 373 | 321 | 321 | WW-H3 |
| `inbound::read_control` (the decode of a control message) | 2,428 | 2,332 | 2,299 | the decode's (codec-rx) |
| `unit_walk::read_head` (the decode of a Frame's head) | 722 | 0 | 0 | the decode's (codec-rx) |
| `StreamFlow::receive`'s decode lines | 108 | 520 | 511 | the decode's (codec-rx) |
| `LentRecords::take_record_apart` | 1,229 | 476 | 476 | codec-rx C3 (becomes `hand_over`) |

The boundary with the decode lane was agreed with it: this note takes what follows the decode of a
transport message (its judgement, the machine's step, the report, the gate and the walk of its
units), the decode lane the decode itself; no step of either changes a body of the other.

Against zenoh-pico: 5,110 / 3,973 / 4,628 against 810 for the open session's receive, and with the
whole of both establishment bodies, 2,270 in every case: wz is over by 2,840 / 1,703 / 2,358.

## 3. The cause

Read by line, the cell's bytes fall in three kinds.

**Work zenoh-pico's receive does not do**, the most of it:

| work | where, by line (api) | B api |
|---|---|---:|
| the establishment's checks and records, run in the receive because the engine does not block: the InitAck's caps, patch and zid; the acceptor's admission (the half-open cap, the rate token, the cookie); the region name, the key table, the protocol version, a peer of the node's own zid; what an admitted Init and Open record (`record_init`, `seed_rx_sn`, `store_session_bytes`, under the facts' lock) | `decide_admitted` 285, `record_init` 117, `seed_rx_sn` 83, the host lock 132, `store_session_bytes` 68, `decode_wire_caps` 56, the caps and zid checks 75, the patch 49, and some forty more lines of the session's actions under 40 B each | about 1,500 |
| the step table and its policy (`handshake-stray-message`: fail, ignore, or the held answer sent again) | `link_step::judge` and `of_header` 134 (two copies), `replay_held_answer`, `refuse_awaited` | about 200 |
| a datagram the link keeps, read on from where a step stopped | `resumes` 41, `walk_lent_repeats` 95, `holds_datagram` 29 | about 165 |
| the priority gate of a session that negotiated no QoS, and the gap's policy | `admit_head_in_place` 135, `refuse_frame` 107 of its own | about 240 |

**Form**, the receive's verdicts: a unit that is not read on is judged, stepped into the machine and
reported in each body that refuses it. `unit_out_of_step`, `control_unit`, `refuse_frame`,
`end_unread` and `fragment_in_face` each hold a copy of the machine's step (`step_session`, with
`carry_link_intents`, the due's rearm and its word, and the end's cause: about 290 B api over
the five) and of the report to the sink; the step table is read in `unit_out_of_step` and again in
`read_control_in_place`. zenoh-pico returns one code to one place.

**No source line**: 437 / 323 / 541 B of the drive's bodies the line table names no line for, the
frames and moves of five bodies that each take the session's machine, its actions and the sink.

So the cell is not a structure zenoh-pico has in fewer bodies: its traffic path is already zenoh-pico's
shape (one walk of units, one switch, the Frame read inline in the walk), and most of what is over is
work. What is form is the verdict's handling, about 400 to 700 B api, 300 to 500 in the others.

## 4. The target

Two bodies step the machine and report for a unit that is not read on, where five did. `control_unit`
already does it for a control message and a refused unit, and takes the unit out of its link's step
(RXU-1). The units a gate ends the link on and the batch that does not decode share one cold body,
`end_by` (RXU-2); they are not handed to `control_unit`, whose step is the receive's deepest path
(the answer to a handshake written and sent), so a call more there would deepen it.

| step | what it changes | deletes | target, api / client / peer |
|---|---|---|---:|
| RXU-1 (built) | a unit off an open session is judged by the step table as one arm of `control_unit` (`step_verdict`), which steps and reports it; the control read asks the open row alone (`link_step::open_takes`), since a unit off an open session was judged before it was read | `drive::unit_out_of_step` (315 / 299 / 299); the second copy of `judge` in `read_control_in_place` (35) | -150 to -250 each |
| RXU-2 (built) | the link ended by a gate (`refuse_frame`'s `LinkLost`) and a batch that does not decode, from the frame, the lean batch and the inflate, end through one cold body `end_by` over a small reason (`UnitEnd`), `refuse_frame` keeping only the verdict | `drive::end_unread` (its 153 / 127 / 127 become `end_by`'s), `refuse_frame`'s step and report (about 90 / 30 / 30) | -40 to -90 api, -10 to -30 the others |

Sum -190 to -340 api, -160 to -280 the others. The work of part 3 stays: it is the establishment a non-blocking engine
runs in its receive, and policies zenoh-pico's preset already fixes to one value. The bodies of
other steps are not this note's (part 2).

## 5. The proof

| | api | client | peer |
|---|---:|---:|---:|
| (a) bodies RXU-1 deletes, by symbol and line | `unit_out_of_step` 315 + `judge` 35 = 350 | 299 + 35 = 334 | 334 |
| (b) what it adds, estimated by line | the arm in `control_unit` (`judge` 35, `of_header` 32, the verdict's four arms, the stats note) about 110 to 140; `open_takes` about 10; `Option` back from `control_unit` about 10 | same | same |
| (b) - (a), estimated | -190 to -220 | -175 to -205 | -175 to -205 |
| measured | below, by the verdict's images | | |

Measured by the coordinator against each commit's merge-base with main, in the verdict's images
(`scripts/size-verdict.sh`: api, nostd the client's no-std case, pdef the default case):

| commit | api | nostd | pdef | RAM |
|---|---:|---:|---:|---:|
| RXU-1 (`13c52ef99b`) | -140 | -208 | +4 (rodata) | 0 |
| RXU-1 and RXU-2 (`50f5274440`) | -172 | -272 | -28 | 0 |

So RXU-2 alone takes back 32 api, 64 nostd and 32 pdef, within its target, and the two together
grow no image, the diet's rule.

RAM: no field moves. The spike is the commit that changes `crates/wz-session-core/src/drive.rs` and
`link_step.rs` (Change-Id `I1e054ab803a8f7490865af970de073fe7d9a78d0`), the register row
`deploy/size-steps/register/RXU-1.toml`. Behaviour kept: every verdict's outcome and event as
before; one order moved, the stats' count of a message rejected out of its step now made before the
machine's step rather than after it, as the control read and a refused unit already count theirs.

## 6. The steps

1. RXU-1, measured. Its red-making tests: `link_step::tests::the_open_row_read_alone_is_the_tables`
   (the row the control read asks), and the dispatch's own, `handshake::handshake_stray_message` in
   `wz-session-core`'s `it` target (each step's message out of its step under each value of the
   policy, through the real dispatch).
2. RXU-2, built on RXU-1 and measured with it. Its red-making tests are the gate's through the real dispatch,
   `handshake::session_fsm_driver_loop` in `wz-session-core`'s `it` target (a forward gap on the reliable
   channel ends the link only as the policy says, never on the best-effort one), and the
   undecodable batch's.
3. Closed: what is left is listed in part 3 with its bytes, for a step that would make a piece of
   it a capability of its own, off in the zenoh-pico preset, where its owner rules that a preset
   may go without it.
