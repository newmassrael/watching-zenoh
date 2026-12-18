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
- **PW-2a, the threaded pass with no lock** (`threads` with `listen` or `group`: `pico-default`,
  `pico-api-coop-nostd`, the release's DLL). The seat is written only where its entries move, under
  the lock that moves them: the open, the session's turn, a port held or let go of as a handshake
  begins or ends, a group joined or left. A session that joins groups keeps its seat as any other:
  its groups' inputs are entries of the seat, and what a group holds is told as held input of its
  row, as a face's is. The pass reads the seat and the session's entries of its due with nothing
  held; it needs three things apart that the one due word merges today (section 6), which RD-1's
  entries of the session's own work give, so PW-2a lands after them (main session, 2026-12-18). The
  group's wait in its own receive stays, one system call a datagram (section 6). Deletes:
  `Session::seat_wait`'s lock path (its `live` take, `hold_ports_while_handshaking` as the pass's
  read, the `counts_moved` bound, the `Timing::dues` and `until_due_us` reads, the `anew` branch,
  `group_receive_most_us` read under the lock), the `SeatTarget::Anew` arm in these images. Target
  **L** (section 8): the lock's path, about 1,620 of `seat_wait`'s 3,789 on api, and `Timing::dues`.
- **PW-2b, the single-threaded forms** (`pico-client-coop-nostd`, `pico-peer-coop`). Their pass
  takes the lock to wait today, and the seat's own due would bring the let-go's reading of it
  (`quiet_dues`, `due_inputs`, `left_dues`) into images that link none of it now. It starts only
  where a spike measures the new shape at or under the bodies it deletes in each image (the
  completion table, owner 2026-12-18). Once both are in, `SeatTarget`, `LinkSupervisor::seat_into`,
  `head_wait`, `SeatHead` and `LinkSupervisor::wait_anew` have no user and go.
- **PW-3, the found entries marked by the wait.** One walk of what the wait found, as it ends,
  writes each found entry where its reader reads it, as `_set_ready` writes `_pending`: a face's
  row in the pass's set (`ReadyRows`), a port's row and the scouting socket in the reader's own
  marks, a dial's answer on its face's life (section 7). Deletes: `pass_reading`'s walk of the
  found entries, `Session::end_wait` and its take, `FoundPorts`, `tell_found` with its walk of
  the dials (`LinkSupervisor::dials_answered`) and the looks' telling of the wait (`RowWalk`'s
  `untold`), `TELLS_WAITS`, and the turn's `back` and `told` arguments.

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

PW-1 first: it is inside the pass alone. PW-2a changes who writes the seat, and reads the session's
due by its kinds, which RD-1 (lane unit-receive) makes entries of the session's own work: PW-2a
follows RD-1's entries. The seat's one writer (`Timing::seat_waits`, from the open and the session's
turn) is where RD-1's seat entry is let go of, at the line that sets `seat_at`; RD-1 arms it where
the links' entries move and where the ports' hold is asked (`read-life-by-events.md` 8.4.3).
PW-2b follows its measurement. PW-3 needs neither: its port and scouting marks are the reader's
own, not the seat's, and its face marks are the pass's set. It changes the turn's `back` and
`told` arguments, which stay this lane's, and the condition that asks the ports takes RD-1's form
(`entries.came(Entry::Ports, ..)`) with the port marks beside it; it changes the marks the look
reads, which l3-W1 is told of before it lands.

## 6. PW-2a in detail

**What the pass reads, with nothing held.** The seat's entries and what they add beside them, as the
last turn that moved them wrote them; the faces' rows (PW-1); and the session's own due, which must
tell three things apart that `DUE_READ_ANEW` merges today **R**:

| what the due says | what the pass does | today, by the lock path |
|---|---|---|
| the seat no longer holds the entries as they stand (a port or dial moved, a hold owed) | looks with no time at its faces alone; the turn at the pass's end writes the seat | writes the seat under the lock, then waits on it |
| a turn is owed now (a count a step moved with no look) | looks with no time; the turn serves it | waits with no time (`counts_moved` bound 0) |
| a turn is owed at the pass's end, its timers bounding the wait (a port asked at every step, a clock the program moves with no wake, the ledger owed) | waits on the seat, bounded by the timers' due and the faces' | waits on the seat written anew, bounded by `Timing::dues` |

A pass that read only the one word would either look with no time at every pass where the third
kind lasts (a port asked at every step keeps it for the session's life) or wait on entries the
first kind made stale. RD-1's entries are these kinds, each armed where it arises; the pass reads
which came.

**The group's own receive.** A read that would wait on one group's input, with nothing beside it but
the session's wake, waits in that group's receive instead (`group::awaited_alone`,
`GroupStep::waits_until`): one receive a datagram, which waits, where a wait on the socket and a
receive after it would be two, as zenoh-pico's read task makes one receive a datagram
(`vendor/zenoh-pico/src/transport/multicast/read.c` @ `ret = _z_transport_message_decode(&t_msg, &zbuf);`).
PW-2a keeps it. The seat records, where its turn writes the group's entry, whether that group's
receive waits (`GroupFace::awaits_receive`, `GroupFace::awaits`), read under the lock at every
pass today (`Timing::group_receive_most_us`); the pass reads the record off the seat. Where the
faces' half is empty and the seat's one input is that group's, the pass waits in its receive for the
bound it reads off the faces and the session's due, at most the config's bound of a wait for input,
and at most `WAKE_LEFT_MOST_MS` where it leaves the wake out, as today. The record moves with the
group's join, leave and end, each a move of the seat's entries, so a turn writes it again.

System calls a pass and a datagram make on the group's path **R** (a take of the session's lock is no
system call uncontended, a futex wait contended):

| case | now | after PW-2a |
|---|---|---|
| the group is the session's transport and its receive waits | a pass: a take of the lock, a reading of the clock; a datagram: one receive, which waits; `setsockopt(SO_RCVTIMEO)` at most once in two milliseconds of a wait (`arms_again`) | a pass: no take, a reading of the clock; a datagram: one receive, which waits; the same `setsockopt` |
| the group beside unicast links, its input and the wake alone gathered | a pass: a take, the wait written anew; a datagram: one receive in the group's receive | a pass: no take, the seat's wait; a datagram: one receive in the group's receive |
| the group beside faces or ports that give entries | a pass: a take, one `poll` over every entry; a burst: one receive of up to `GROUP_READS_PER_MOVE` datagrams | a pass: no take, one `poll`; a burst: one receive |
| the group took a burst to its bound (input held) | a pass: a take, no wait | a pass: no take; the row's held input ends the gather, no wait |

No case makes a system call more; each pass takes the lock once less. The bytes of each case are
**M**.

## 7. PW-3 in detail

**Where a found entry is written.** Each entry names its reader already: a face's row
(`LinkWait::face_row`, a link's input or room, or a dial's answer), a port's row
(`LinkWait::port_row`), the session's turn (`LinkWait::owes_turn`, the scouting socket's
entry, made by `LinkWait::for_turn`), or none (the wake, a group's input). The reader marks each
entry the wait found where its reader reads it, in one walk of the found entries as the wait ends
(`Session::mark_found`), and puts the buffer back to its room at once:

| entry | its mark | read by | walk it deletes |
|---|---|---|---|
| a face's input or room | the face's bit in the pass's set (`ReadyRows`) | the pass's turns (`step_owed`) | `pass_reading`'s walk of `found()` |
| a dial's answer | the dialling face's life armed now, with no lock (`dial_answered`), where the entry waits for room alone and names no link the face holds | the face's look | `tell_found`'s `dials_answered` (every placed face against every found entry) and its take |
| a port | the port's bit in the reader's own marks (`ReaderOwn::ports`, `PortsFound`, a bit for each port row) | the turn's accept, those ports first | `FoundPorts`'s walk of `found()` |
| the scouting socket | a flag in the reader's own marks (`ReaderOwn::scouts`) | the turn's answer to Scouts | `answer_scouts`'s read of `found()` |
| the wake, a group's input | none: their wait ends the pass, and the group's step reads its socket | | |

The walk is the reader's, not the stack's: `LinkWaits::wait_ready` and every implementation of
it stay as they are (the POSIX stack still moves what it found to the buffer's front, which the
reader's walk reads as `IdleWait::found`). A walk inside each stack would save the one walk of the
found prefix and cost a change of every stack's wait (`wz-runtime-posix`, `wz-runtime-zephyr`,
the test stacks) in one commit; the found prefix is a handful of entries a pass.

**What the turn no longer carries.** With the marks written as the wait ends, the buffer goes back
to the reader's room before the pass turns any row, and the turn takes no wait: no `back`, no
`told`, no `end_wait` and its take where no look told the wait, and no look tells it. The pass's
end takes the session's turn where its due came, a port was found or the scouting socket was; a
build whose dials name their answers takes no lock for them.

System calls: none changes; the marks are written by one walk of what the wait found.

## 8. `seat_wait` by line, at `e05fe3eebb`

The explain reports the main session ran for this note's bodies (pattern on `Session.*::seat_wait`,
`Timing`'s due readers, `LinkSupervisor`'s seat writers, `faces::wait`'s gather and
`hold_ports_while_handshaking`; the three cases at `e05fe3eebb`) give each body's bytes by the
source line its line table names. `seat_wait` is the only one of the pattern's names that stands
as a body in every case; the rest are inlined into it, but where named below. Its lines are sorted by
the path they lie on (`direct.rs` at `e05fe3eebb`, `fn seat_wait` lines 10332 to 10548), the
inlined callees by the path that calls them **L**:

| bytes | api | client | peer |
|---|---:|---:|---:|
| `seat_wait`, the symbol | 3,789 | 976 | 1,999 |
| the kept seat's path, its own lines (10342 to 10391) | 159 | 33 | 26 |
| the lock's path, its own lines (10392 to 10548) | 475 | 153 | 132 |
| the lock's path, inlined: `Timing::dues` 294, `seat_waits` 111, the groups' reads (`joins`, `group_receive_most_us`, the group's marks) about 320, `counts_moved`, `live`, `now_us`; in the single-threaded forms the head written anew (`put_session_waits` 216, `count_port` 126, `finish_wait` 101 in peer) | 860 | 118 | 505 |
| both paths: the faces' half (`face_waits`, `gather`, `put`, `row_wait`), the seat's wait, the bounds | 1,621 | 532 | 1,018 |
| no source line | 674 | 140 | 318 |
| the lock's path, its no-line share by the lined bytes' proportion | about 290 | about 50 | about 120 |
| **the lock's path in all** | **about 1,620** | **about 320** | **about 760** |

Beside it, out of line, the api case links `Timing::dues` again (557), called by the lock path
alone, and `hold_ports_while_handshaking` (130), which the accept calls too and stays. RD-1's
readers (`left_dues` 462, `due_inputs` 83, `seat_moved` 109) and the seat's writers that the
session's turn keeps (`seat_waits` 259, `put_session_waits` 464, `gather` 552, `finish_wait`
219) are not counted here.

What it gives the steps' targets:

- **PW-2a** (api, and pdef and ship by the same form): the lock's path, about 1,620 in
  `seat_wait`, and `Timing::dues`'s 557, go; what stays is the kept seat's path and both paths'
  common part, about 2,170 with the no-line rest. The section 3 estimate (a third of
  `seat_wait`) was low: the lock's path is about 43 % of it. Target: -1,900 to -2,200 on api, before
  what PW-2a adds for the session's entries read off the seat (RD-1's kinds, read with no lock).
- **PW-2b** (client and peer): there the lock's path is the only one, so what goes is not the path
  but its take and its anew head: about 320 of 976 on the client and 760 of 1,999 on the peer would
  go if the seat stood, against the seat's own writer and the let-go's due reading that the form
  would link anew. That is the spike the step waits for; these are the bodies it is read against.
