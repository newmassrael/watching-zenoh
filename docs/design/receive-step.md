# receive-step: the seat's wait in a step that reads a message

Kind: a reading of the receive cell's drive, with its steps. Lane: `decl`. Register row:
`deploy/size-steps/register/receive-step-1.toml`.

The receive cell is lost outside the hand-out of a Push (`rx-per-message.md`, RX-5'c). This note
reads what a step of the receiving session does from its entry to the turn of its row, and from
the end of that turn to its report: the pump (`Session::pump`, `Session::pump_wait`), the seat's
wait (`Session::seat_wait`), the pass's end (`Session::end_pass`) and the report
(`Session::report_read`). The turn of a row, with the receive and the frame, is
`pass-cost.md`'s (PC-4); a step that finds nothing is `step-at-rest.md`'s. The unit is the
instruction count of the comparison harness; the figures of each row are filled in from its
reading, and a step is judged on them.

## 1. zenoh-pico's read, line by line

A program that steps its session calls `zp_read`, whose options read the whole buffer
(`vendor/zenoh-pico/src/api/api.c` @ `void zp_read_options_default(zp_read_options_t *options) { options->single_read = false; }`);
the read task reads the same way. The single read, `_z_unicast_recv_t_msg`, is a read of one
transport message the program asks for by name.

| where | what |
|---|---|
| `vendor/zenoh-pico/src/transport/unicast/read.c` @ `z_result_t _zp_unicast_read(_z_transport_unicast_t *ztu, bool single_read) {` | the first peer, the buffer reset |
| `vendor/zenoh-pico/src/transport/unicast/read.c` @ `if (_z_unicast_client_read(ztu, curr_peer, &to_read)) {` | one receive from the socket; nothing read returns `_Z_NO_DATA_PROCESSED` |
| `vendor/zenoh-pico/src/transport/unicast/read.c` @ `static bool _z_unicast_client_read(_z_transport_unicast_t *ztu, _z_transport_peer_unicast_t *peer, size_t *to_read) {` | a stream's length read, then its bytes, each by one receive where the buffer holds too few |
| `vendor/zenoh-pico/src/transport/unicast/read.c` @ `static z_result_t _z_unicast_process_messages(_z_transport_unicast_t *ztu, _z_transport_peer_unicast_t *peer,` | a view of the batch, then a loop of decode and handle |
| `vendor/zenoh-pico/src/transport/unicast/read.c` @ `ret = _z_unicast_handle_transport_message(ztu, &t_msg, peer);` | a transport message handled where it lies |
| `vendor/zenoh-pico/src/transport/unicast/rx.c` @ `static z_result_t _z_unicast_handle_frame(_z_transport_unicast_t *ztu, uint8_t header, _z_t_msg_frame_t *msg,` | the SN, then each network message |
| `vendor/zenoh-pico/src/transport/unicast/rx.c` @ `_Z_RETURN_IF_ERR(_z_handle_network_message(&ztu->_common, &curr_nmsg, &peer->common));` | the dispatch, whose Push arm is the hand-out |
| `vendor/zenoh-pico/src/transport/unicast/read.c` @ `if (_z_unicast_update_rx_buffer(ztu) != _Z_RES_OK) {` | the buffer kept or made anew |
| `vendor/zenoh-pico/src/transport/unicast/read.c` @ `_Z_RETURN_IF_ERR(_z_unicast_recv_t_msg(ztu, &t_msg));` | the single read: one message read through `vendor/zenoh-pico/src/transport/unicast/rx.c` @ `_z_zbuf_t zbuf = _z_zbuf_view(&ztu->_common._zbuf, to_read);` |

Nothing in it reads a clock, a due or a lock of the session. The lease and the keep-alive are a
task of their own (`vendor/zenoh-pico/src/transport/unicast/lease.c` @ `_zp_unicast_lease_task_fn(`).
A peer's read waits on its peers' sockets first and marks each it found
(`vendor/zenoh-pico/src/transport/unicast/read.c` @ `static z_result_t _z_unicast_wait_peer_event(_z_transport_unicast_t *ztu) {`,
`vendor/zenoh-pico/src/transport/unicast/read.c` @ `peer->_pending = ready;`), then reads those
(`vendor/zenoh-pico/src/transport/unicast/read.c` @ `static z_result_t _zp_unicast_process_peer_event(_z_transport_unicast_t *ztu) {`).

## 2. wz's step that reads a message, body by body

The session listens, its step has no bound of its own, and its link is on the program's
transport. Bodies in the order the step runs them, each with what it does there:

| body | what it does in the step | zenoh-pico's pair | verdict |
|---|---|---|---|
| `Session::step_reported`, `step_at`, `read_for_program`, `read_direct`, `read_seated` | a step inside a callback refused, the seat taken | `zp_read`, `_zp_read` | stays: the refusal by name (`one-read.md` 3.10) |
| `Session::pump` (rows form) | the loop of a wait and a turn, the seat let go | `_zp_unicast_read` | stays |
| `Session::seat_wait`: the clock | one reading of the clock for the pass | none in the read; the lease task reads it | stays: one reading a step |
| `Session::seat_wait`: `face_entries` | each face's due word read anew where stale, its due, its entry, whether it owes a turn | the peer read's wait iterator | stays (section 3.3) |
| `Session::seat_wait`: the session's entries | where none were kept: the session's lock, the ports held, `Timing::own_waits` with `put_session_waits`, the ports asked, the lock let go | the accept task's own wait | goes where kept (RS-1) |
| `Session::seat_wait`: `due_left_us` | the session's due read, its first reading | none | RS-2, read before code |
| `wait_rows`, `AppWaits::wait_ready` | a look of no time: one load of each entry's mark | `vendor/zenoh-pico/src/transport/unicast/read.c` @ `peer->_pending = ready;` | stays |
| `Session::pump_wait`: `mark_found`, `pass_reading` | the found faces in the pass's set, the ports in the reader's; the closed word read again | the peer read's walk of `_pending` | stays |
| `Session::turn_rows`, `walk_rows`, `row_turn` | the turn of the row | `vendor/zenoh-pico/src/transport/unicast/read.c` @ `static z_result_t _z_unicast_process_messages(_z_transport_unicast_t *ztu, _z_transport_peer_unicast_t *peer,` | PC-4's |
| `Session::end_pass` | the session's due read, its second reading; its turn where it came or a port was found | none | RS-2 |
| `Session::report_read` | the closed word, the links up, the rows' dues walked again, the session's due, its third reading | none | RS-2 |

## 3. What the reading finds

### 3.1 RS-1: entries kept under a bound of no time

The session's entries of a wait (its ports, a dial's answer, its wake) are kept in the reader's
rows from one wait to the next where nothing they name moved, so a quiet wait takes nothing of the
session. Whether they are kept is the bound they were put under, with 0 for none kept
(`crates/wz-capi-coop/src/engine/direct.rs` @ `own.kept_ms = if keeps {`, `crates/wz-capi-coop/src/engine/direct.rs` @ `let (session_us, ports_stack_us, session_look) = if kept_ms == 0 {`).
A session the application drives opens with a bound of 0, as its step waits for nothing
(`crates/wz-capi-pico/src/session.rs` @ `let idle_wait_ms = if app_driven {`): its entries are
kept under 0 and read as none kept, so every step of it takes the session's lock to put the same
entries again (`crates/wz-capi-coop/src/engine/direct.rs` @ `let held = holds.insert(self.live()?);`).

The mark of none kept becomes `u32::MAX` (`NOT_KEPT`), and a bound of `u32::MAX` ms is kept as
one less, past every due a session keeps; the reads of the mark keep their one comparison, and a
form with a tag beside the bound (`Option<u32>`) cost the api 96 bytes more. Deletes, at each
step of a session the application drives: the session's hold in `seat_wait` (`Session::live` and
its `CoreGuard` drop), the writer's mark (`SendingOn::enter`), `hold_ports_while_handshaking`,
`Timing::own_waits` with `LinkSupervisor::put_session_waits` and its edit of the ports, and
`ports_to_ask`. No body is added. Kind: a defect fix, since the keeping the field promises is lost
to one value of the bound. Made on branch `rs1-1221`; its test is
`tests::listen::a_read_bounded_at_nothing_keeps_the_sessions_entries`, red before it at its CONTROL,
a read that takes nothing.

### 3.2 RS-2: the dues a step reads, and what its turn moves

zenoh-pico's read moves no due and reads none. A receipt sets a flag on the peer
(`vendor/zenoh-pico/src/transport/unicast/read.c` @ `peer->common._received = true;`); the lease is
judged by a task of its own, which reads and clears that flag once a lease
(`vendor/zenoh-pico/src/transport/unicast/lease.c` @ `if (curr_peer->common._received) {`, `vendor/zenoh-pico/src/transport/unicast/lease.c` @ `return _z_fut_fn_result_wake_up_after((unsigned long)ztu->_common._lease);`).

wz's step reads the dues at these places:

| reading | where | what it reads |
|---|---|---|
| 1 | `seat_wait` @ `let due_us = self.due_left_us(faces_due_us, now_us);`, after `face_entries` | the rows' dues, then the session's word twice: `session_came`, then `due_us` again in `due_left_us` |
| 2 | `end_pass` @ `if found \|\| self.session_came(pass.now_us) {` | the session's word once |
| 3 | `report_read` @ `self.due_left_us(self.rows_due_us(), now_us)`, only where the program asks a report | the rows' dues walked again, the session's word twice |

What the turn of a row that reads a Push writes between them:

| write | where | moves a due |
|---|---|---|
| the receipt's stamp | `crates/wz-session-core/src/session_actions.rs` @ `pub(crate) fn note_received_at(&self, now_ms: u64) {` | no: one store, no re-arm, as zenoh-pico's flag; the timers find the later lease when the one they hold falls due |
| the pump's due | `crates/wz-capi-coop/src/engine/direct.rs` @ `self.arm_pump(face, due_us);`, at the end of every step of the row | written each step; on an established link whose word is held it is the chains' due alone, the same as before the step unless a chain was staged |
| the link's word | `rearm`, `hold_due`, `lower_due` in `session_actions.rs` | only where a stamp other than the receipt's changed (a keep-alive's tick, the establishment, a lease adopted) or the word was to be read anew |
| the session's word | `crates/wz-capi-coop/src/engine.rs` @ `lock.due.leave(core);` | only where a hold of the session let go with its due's inputs moved (`let_go_moved`); a hold that moved nothing writes nothing |
| the life's due | `crates/wz-capi-coop/src/engine/direct.rs` @ `face.words.read.due.life.set(at_us);` | only where the turn looked at the life |

So the turn moves a due only where it did more than read: a look, a hold that moved the session,
a stamp other than the receipt's. Readings 2 and 3 read after it and stay: each is what the turn
left, and a sign that the turn moved nothing would be a write in every one of those places, to
save one load (reading 2) or a walk made only for a report the program asked (reading 3), which
zenoh-pico does not make at all.

What is read twice with nothing between: the session's word inside `due_left_us`.
`session_came` loads and decodes it, and `due_left_us` loads and decodes it again on the same
`now_us`. Reading it once saves one load and one decode in each wait and each report, and deletes
no body: not done, the reason being that it is one load
(`deploy/size-steps/register/receive-step-2.toml`, withdrawn). The rows' second walk and reading 2
are not steps either.

### 3.3 Not a step: the relay of what the wait found

The faces' entries are put in the reader's rows, the wait marks the ones it found, and the pass
reads its set of found faces. zenoh-pico's peer read has the same three parts: its wait walks its
peers through an iterator, marks each it found ready on the peer, and its read walks the peers for
the mark. Its client read has one socket and no wait, which is wz's read of one face
(`wz_one_face_read`, `Session::one_face_wait`). Nothing here is done twice.

## 4. Order and the other lanes

RS-1 changes `seat_wait` and the reader's `ReaderOwn` alone. The empty step (`step-at-rest.md`)
gains by it too, where its session is driven by the application. PC-4 takes the turn and
`one-read.md` the walks beside it; neither moves the kept entries.

## 5. The pump against zenoh-pico's read, body by body

zenoh-pico reads a batch and hands its messages on with nothing between the socket and the
handler. Its read task (`_zp_unicast_read_task_fn`) calls `_z_unicast_client_read`, which
receives into the transport's buffer (`vendor/zenoh-pico/src/transport/unicast/read.c` @ `static bool _z_unicast_client_read(`), then
`_z_unicast_process_messages` (`vendor/zenoh-pico/src/transport/unicast/read.c` @ `static z_result_t _z_unicast_process_messages(`). That
function sets the receipt's flag (`vendor/zenoh-pico/src/transport/unicast/read.c` @ `peer->common._received = true;`) and loops over the
batch, decoding each transport message (`vendor/zenoh-pico/src/transport/unicast/read.c` @
`z_result_t ret = _z_transport_message_decode(&t_msg, &zbuf);`) and handing it to the handler
(`vendor/zenoh-pico/src/transport/unicast/read.c` @ `ret = _z_unicast_handle_transport_message(ztu, &t_msg, peer);`). It ends by moving the
read position and checking whether the buffer is still its own (`vendor/zenoh-pico/src/transport/unicast/read.c` @
`if (_z_unicast_update_rx_buffer(ztu) != _Z_RES_OK) {`). A peer's read handles what one receive
left behind its first batch with no clock and no due between (`vendor/zenoh-pico/src/transport/unicast/read.c` @
`} while (message_to_process);`). It keeps no per-peer deadline and tells no word of what it read:
the next wait asks the socket again.

wz's step for one batch holding one Push, on an established link, owed because the wait found its
entry, and not due. In the table, *form* means a body built only under the cfg named, which the
explain reads as 0 B where the case leaves the cfg off:

| # | body | where | per message | zenoh-pico | verdict |
|---|---|---|---|---|---|
| P1 | the layers from the walk to the dispatch: `walk`, `walk_read`, `FaceRead::walk_beside`, `through_rx`, `walk_rx`, `run_rx`, `RowRx::take_held`, `LinkRx::stepped`, the record's `take_input_now`, `LinkSession::take_input_now`, `take_or_lose`, `take_input`, the lend's `OnUnit`, `InputTurn::datagram`, `UnicastRx::dispatch_datagram` | `crates/wz-capi-coop/src/engine/direct.rs`, `crates/wz-session-core/src/face_read/walk.rs`, `crates/wz-runtime-coop/src/session_drive.rs` | 15 calls, most inlined | 3: `_zp_unicast_read`, `_z_unicast_client_read`, `_z_unicast_process_messages` | claimed: `LinkSession`, `SessionPump`, `LinkRx` and `OnUnit` are WW-ROW's (`docs/size/steps/ww-u-row.md` 5, 6); `walk_read` as a body apart is PC-4's |
| P2 | the debts before the input: `write_mark`, the owes word, `mark_owed` and `send_answers_owed`, `write_told`, `resume_answer_owed`, `reads_stop_for_room`, `hand_kept` | `crates/wz-capi-coop/src/engine/direct.rs` @ `let debts = face.words.owes.word();` | 1 to 3 loads, a call where owed | none: its send waits for room in the call | form (`wz_owes_answers`, `wz_told_at_once` off, `wz_runtime_link_owes`, `interest-answer`); the room a send waits for, not the pump |
| P3 | the router's gate, the sorted take, the chains' room and sweep | `crates/wz-capi-coop/src/engine/direct.rs` @ `read.rx_mut().sweep_chains(now_ms);` | 1 to 3 loads | none: a partial message waits for its next fragment with no deadline | form (`router`, `udp-listen`, `reassembly-router`) |
| P4 | the state of the link read four times: `established`, `stands` before the take, `is_established` in it, `stands` after it | `crates/wz-session-core/src/face_read/walk.rs` @ `let settled = rx.established();`, `crates/wz-runtime-coop/src/session_drive.rs` @ `let runs = actions.is_established();` | 4 loads of 2 words | one test of `_state` at the task's head | kept: loads, no body |
| P5 | the run on past the first unit, with the clock read and the link's due asked between two units (`FaceRx::time_now`: `now_ms`, `owes_out_of_band`, `LinkSession::due_ms`, out of line) | `crates/wz-session-core/src/face_read/walk.rs` @ `let (now_ms, due_now) = rx.time_now();` | per further unit: a clock read, a call, 2 to 3 loads | none: a peer's read handles what one receive left with no clock between | **candidate D1** |
| P6 | the take's own bookkeeping: `takes_units` around the lend, `kept_by_link`, `resumes_datagram` and `keep`, `read_on` | `crates/wz-runtime-coop/src/session_drive.rs` @ `on_event.takes_units(true);` | 2 to 4 branches | the read position moved once (`_z_zbuf_set_rpos`) | claimed: the lend is WW-ROW's |
| P7 | the step's report: `taken`, `Took::of_step` | `crates/wz-capi-coop/src/engine/direct.rs` @ `took.and(Took::of_step(taken, || {` | 1 subtraction, 1 branch | the result code of `_zp_unicast_read` | kept: the step report's |
| P8 | the facts told after every step: `tell_facts` (`ReadFacts::of_link`, `after_step`, the close word, `handshake_loss`, the chain wait, `read_wrote`, the compare, `SiteFacts::tell`) | `crates/wz-capi-coop/src/engine/direct.rs` @ `let moved = face.tell_facts(` | 6 to 9 loads, 1 store | none: the next wait asks the socket | kept: the wait reads the rows' facts (`one-drive`, landed); a row whose wait asked the socket again would take the seat's design back |
| P9 | the pump's due worked out again after every step: `chains_due_ms`, `in_word`, `anew` (the row's word read), `pump.due_ms` where the word is to be read anew, the sum to microseconds, `mark_owed`, `arm_pump` | `crates/wz-capi-coop/src/engine/direct.rs` @ `self.arm_pump(face, due_us);` | 2 to 4 loads, the arithmetic, 1 store | none: no read deadline per peer | **candidate D2** |
| P10 | what the step leaves to the others: `buffer_back`, `waits_moved`, `owe_router_room`, `gate_face`, the end's store | `crates/wz-capi-coop/src/engine/direct.rs` @ `let ended = walked == Walked::Ended;` | 1 to 4 branches | none | form (`reassembly-router`, `udp-listen` with `wz_leaders`, `router`); the end's store kept |

**D1: a run of units is what one receive brought, with no clock between** (step
`receive-step-3`). The run already reads nothing more of the stack past its first unit
(`FaceRx::holds_whole_unit`), so it is bounded by what the link took off its stack, as zenoh-pico's
peer read is. The step deletes `FaceRx::time_now`: the trait's method, `RowRx`'s, `PumpRx`'s, the
group's (with `GroupStep::walk_ms`), the tokio receive's (with its clock field), and the borrow's
forward. It also deletes the serve inside the loop. The due a run would have served is served by
the next walk, which the link's due word makes owed at once (`wait_due_ms`). The three readings it
was held to, each pinned by a test before the code:
- every unit of a run is taken at the walk's reading
  (`face_read::walk::tests::a_run_takes_what_its_link_holds_at_the_walks_reading`); a lease is
  stamped from that reading, earlier than the unit's own by at most the run's length;
- a datagram link holds the next datagram its socket queued whole
  (`udp_link::tests::a_datagram_link_holds_the_next_queued_datagram_whole`), so a run on a
  datagram link takes what its socket queued, as a stream's takes what one read brought;
- the lease is still judged after the unit the link holds
  (`face_read::walk::tests::a_due_walk_judges_the_lease_after_the_unit_the_link_holds`, unchanged),
  and a unit that establishes its link is served at the walk's reading
  (`face_read::walk::tests::a_unit_that_establishes_its_link_is_served_at_the_walks_reading`): a
  deadline the session stamped a millisecond past it stands in the link's due for the next walk.

**D2: the pump's due written where it moves.** On an established link whose due lies in its row's
word, the pump's due holds only the chains' deadline and what the link owes, and with
`reassembly-router` and `wz_owes_answers` off it is the end of time after every step. The step
then writes the pump's due only where the step moved it: a link not yet in its word, a chain staged
or swept, a debt owed or paid. It deletes the per-step sum and the store on the path a Push takes.
Before the step: whether the store's own bytes in `walk` are more than the tests that skip them.

Bytes: none of P1 to P10 is read in bytes here. The completion table needs the explain of the three
cases (api / client / peer) on the bodies of P5 and P9, with the pattern
`time_now|run_rx|LinkSession.*due_ms|Session.*::walk\b|arm_pump|tell_facts`. D1 and D2 stand
as candidates until that reading says each one's deletion outweighs what it adds; neither is a step
before then.
