# The read's pass and its wait, against zenoh-pico's read task

Status: design, lane l3-readturn, the steps of replacement l3-W2 that follow (a)2B
(`deploy/size-steps/register/l3-W2.toml`). Figures are marked as `read-life-by-events.md` marks
them: **L** read from the size ledger's explain reports, **R** reasoned from the source, **M** a
measurement the main session is asked for. The **L** figures are the explain reports of main at
`6eb30e98ae` for `pico-api-coop-nostd`, `3c696f0ff3` for `pico-client-coop-nostd` and
`f440d10fa5` for `pico-peer-coop`, zenoh-pico pin `6a881c21dad1`; a body's bytes are its
symbol's, summed over the areas its lines lie in. None of them is of the branch that carries (a)2B
(`c4c6aee81b`), which deletes `Session::link_wait` and folds its gather into `Session::seat_wait`:
the line tables of that tip are **M**.

The cell: the pass and its wait (`Session::pump`, `Session::seat_wait`, `Session::link_wait`,
`Session::end_wait`, `face_waits`, `IdleWait::wait`), 5,810 B over zenoh-pico's on
`pico-api-coop-nostd` by the main session's reading of 2026-12-18. The look and the session's own
turn (`Session::look`, `look_input`, `next_input`, `session_turn`, `walk_dues`) are not this
note's: they are l3-W1's and RD-1's, which change `session_turn` once this replacement took the
wait out of it.

## 1. zenoh-pico's pass and wait, by line

`src/transport/unicast/read.c` and its calls. The explain reports keep no line table of
zenoh-pico; each function's bytes are its symbol's **L**, its lines' bytes **M**.

| function @ needle | lines and what they do | api | client | peer |
|---|---|---:|---:|---:|
| `_zp_unicast_read_task_fn` @ `ztu->_common._state == _Z_TRANSPORT_STATE_CLOSED` | the state read: a closed transport ends the task, one reconnecting suspends it | in the task | | |
| @ `if (mode == Z_WHATAMI_CLIENT)` | the client's read: `_z_unicast_client_read`, then the units processed; none read, the task wakes again after `Z_RUNTIME_IDLE_READ_TASK_SLEEP` | in the task | | |
| @ `bool has_peers = !_z_transport_peer_unicast_slist_is_empty` | a peer with no peer wakes again after 100 ms | in the task | | |
| `_z_unicast_wait_peer_event` @ `_z_socket_wait_iter_t iter = {` | the wait over the peers as the list stands, at most `Z_CONFIG_SOCKET_TIMEOUT` | inlined | | |
| `_zp_unicast_process_peer_event` @ `if (curr_peer->_pending)` | each peer the wait marked read, processed, dropped on a failure | inlined | | |
| `_z_unicast_peer_read` @ `switch (peer->flow_state)` | a stream's framing kept per peer across reads | inlined | | |
| sum of the task | | 1,627 | 252 | 1,432 |
| `_z_socket_wait_readable` | one walk of the iterator: each socket set in the set and its ready mark cleared; one `select`; one walk marking each ready peer (`_set_ready`) | 340 | 340 | 340 |
| `_z_unicast_client_read` | a stream's two reads (the length, the unit) or a datagram's one | 264 | 264 | 264 |
| `_z_unicast_update_rx_buffer` | the read buffer made anew where a reader kept the old one | 136 | 136 | 136 |
| `_z_link_socket_recv_zbuf` | the read into the buffer | 42 | 42 | 42 |
| sum | | 2,409 | 1,034 | 2,214 |

What the read shows **R**. The wait has no bound of its own to compute: it is a fixed timeout, and
every timer of the session (the lease, the keep-alive, a get's deadline) is another task's, which
the executor wakes. The wait walks the peers once to name their sockets and once to mark the ready
ones on the peer (`_pending`); the processing reads that mark. Nothing is told after the wait under a
lock, nothing decides whether the last wait still holds, and the list of peers is the wait: it
changes only where a peer is added or dropped.

## 2. wz's bodies of the cell

| body | api | client | peer | what it does |
|---|---:|---:|---:|---|
| `Session::pump` (`pump_wait`, `turn_rows`, `walk_rows`, `pass_reading`, `read_ends` inlined) | 1,988 | 297 | 895 | the pass: the wait, the pass's reading, each row turned, again while the run goes on |
| `Session::seat_wait` | 2,964 | - | - | the kept seat's wait with nothing held, or the lock taken and the seat written anew |
| `Session::link_wait` (deleted by (a)2B) | 2,894 | 1,287 | 2,150 | the gather under the lock |
| `face_waits` | 798 | in `link_wait` | in `link_wait` | the faces' half off the rows |
| `IdleWait::wait` | 448 | 613 | 448 | the wait made, its found entries kept |
| `Session::end_wait` | 73 | - | 73 | the found entries told under a take where no look told them |
| sum | 9,165 | 2,197 | 3,566 | |

Each pass, on `c4c6aee81b` **R**, walks the face rows twice before it waits: whether a face holds
input (`faces_hold_input`), then each row's entry (`face_entries`, `row_wait`). The rows' earliest
due is one word where no row is lent (`timers_due_us`), as in every image measured, where
`concurrent-reads` is off; where rows are lent it is a third walk (`unlent_due_us`). zenoh-pico walks
once. Where the
seat is not kept (a build without `threads`, or without both `listen` and `group`; a session that
joins groups; the first wait, and each wait after the session's own entry came due), the pass takes
the session's lock and reads under it: the ports held while handshakes run
(`hold_ports_while_handshaking`), whether a count moved (`counts_moved`), the session's dues
(`Timing::dues`, `until_due_us`), a group's receive bound (`group_receive_most_us`), and the
session's entries written into the wait's buffer (`Timing::seat_waits` with `SeatTarget::Anew`,
`LinkSupervisor::seat_into`, `head_wait`). After the wait, what it found is read into the pass's
set (`pass_reading`) and told again, under a take of its own where no look told it
(`end_wait`, `tell_found`).

## 3. The steps

Each step deletes what it names and keeps every test green; the measured deltas go to its row.

- **PW-1, one walk of the rows a pass.** The pass gathers its faces' half first, before anything of
  the session is read, and the gather's own stop at a row holding input (`FacesWaited::holds`)
  makes the wait none, with no take of the lock, as `faces_hold_input` made it. Deletes the
  held-input walk inlined in `seat_wait`; `Session::faces_hold_input` stays the one body of
  `Session::holds_input`, what a program reads to know a step has work. The lent rows' due walk
  (`unlent_due_us`) is linked in no image (`concurrent-reads` is off in each) and stays. Target **R**:
  that walk's copy, **M**.
- **PW-2, the seat kept in every form.** `ReaderOwn::seat` is kept in every build, and written
  only where its entries move, under the lock that moves them: the open, the session's turn, a port
  held or let go of as a handshake begins or ends (the hold owed, `hold_owed`, is written where it
  arises, not read by the pass), a group joined or left. A group's socket is an entry of the seat as
  a port's is; what a group holds is told as held input of its row, as a face's is, so a session that
  joins groups keeps its seat as any other. The pass reads the seat and one due word of the session
  (`SessionDue`), kept in every build, with nothing held, and takes the lock only where that due came
  (`session_came`) or its wait found a session entry. Deletes: `Session::seat_wait`'s lock path (its
  `live` take, `hold_ports_while_handshaking` as the pass's read, the `counts_moved` bound, the
  `Timing::dues` and `until_due_us` reads, the `anew` branch, `group_receive_most_us`'s read in the
  pass), `SeatTarget` and its `Anew`, `LinkSupervisor::seat_into`, `head_wait`, `SeatHead`, and
  the runtime's test form of the anew wait (`LinkSupervisor::wait_anew`). The client form's pass
  takes no lock to wait, as zenoh-pico's client takes none. Target **R**: `seat_wait` to the kept
  seat's path, about a third of it; on the client, the gather now in its pass, **M**.
- **PW-3, the found entries marked by the wait.** `IdleWait::wait` writes each found entry where its
  reader reads it, as `_set_ready` writes `_pending`: a face's row in the pass's set (`ReadyRows`),
  a port's row in the seat. Deletes: `pass_reading`'s walk of the found entries, `Session::end_wait`
  and its take, and `FoundPorts`. The face part of `tell_found` is the look's (l3-W1), which reads
  the same marks.

What stays, and why **R**: the bound of the wait by the rows' and the session's dues. zenoh-pico
bounds its wait by a fixed timeout because each timer is a task of its executor; wz's session has
one reader, so its timers bound that reader's wait. The bound is read off the row entries and one
word, with no walk of its own after PW-1 and no lock after PW-2.

## 4. Targets per case

The cell, wz over zenoh-pico, **L** now and the target after PW-3:

| case | wz now | zenoh-pico | over | after PW-3 |
|---|---:|---:|---:|---|
| `pico-api-coop-nostd` | 9,165 | 2,409 | 6,756 by this note's bodies; 5,810 by the main session's cell | 0 over the cell, the target the register row names |
| `pico-client-coop-nostd` | 2,197 | 1,034 | 1,163 | at or under zenoh-pico's |
| `pico-peer-coop` | 3,566 | 2,214 | 1,352 | at or under zenoh-pico's |

The figures of each step are **M** until the main session reads them on its tip.

## 5. Order, and what the steps touch beside this lane

PW-1 first: it is inside the pass alone. PW-2 changes who writes the seat and the session's due
word, which the session's turn writes today: RD-1 (lane unit-receive) replaces that turn, so the
writes PW-2 names are stated to RD-1 before either changes `session_turn`, and the turn's `back` and
`told` arguments stay this lane's. PW-3 changes the marks the look reads, which l3-W1 is told of
before it lands.
