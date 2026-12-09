# B1: the read turn, read against zenoh-pico's read task

Status: design, 2026-12-09, on `sizestruct-a1` `b8e1c846cb`. Size lane, family B1 of
`docs/design/work-census-sessions-driver.md` (section 3), the largest excess of the peer case.

## 1. Measurement basis

`size_ledger_gate.py --explain pico-peer-coop --lines '.'` and `--bodies '.'` at `b8e1c846cb`,
one host (pc5) and one compiler. Each line row names its body, file and line; a line is put in
the source function whose definition precedes it in that file.

## 2. The pair

wz's read turn is 22 bodies, 23,513 B: `SessionState::look::<DirectIo>` 3,943,
`Session::session_turn` 3,791, `Session::look` 3,022, `link_wait` 2,640, `FaceRx::serve` 1,744,
`LinkSupervisor::read_node` 1,196, `pump` 1,076, `row_turn` 1,069, `take_dial_answer` 865,
`walk_dues` 560, `face_slots` 499, `link_to_node` 396, `port_refused_at` 394, `make_row` 360,
`end_dial` 341, `drop_link` 320, `ports_again_us` 300, `carry_look` 288, `seen` 272,
`put_dial` 194, `end_wait` 133, `face_pass` 110.

zenoh-pico does the same work in tasks of their own: the read
(`vendor/zenoh-pico/src/transport/unicast/read.c` @ `_z_fut_fn_result_t _zp_unicast_read_task_fn(`
1,469, with `_z_unicast_process_messages` 334 and `_z_unicast_client_read` 264), the wait
(`vendor/zenoh-pico/src/system/unix/network.c` @ `z_result_t _z_socket_wait_readable(` 396), the
accept (`vendor/zenoh-pico/src/transport/unicast/accept.c` @
`_z_fut_fn_result_t _zp_unicast_accept_task_fn(` 552), the lease
(`vendor/zenoh-pico/src/transport/unicast/lease.c` @ `_z_fut_fn_result_t _zp_unicast_lease_task_fn(`
521), and the scouting its open asks (`vendor/zenoh-pico/src/net/session.c` @ `_z_scout_inner(`),
one body with `z_scout`'s (`vendor/zenoh-pico/src/session/scout.c` @
`_z_hello_slist_t *_z_scout_inner(` 2,977). About 3.5 KB against 23.5 KB.

## 3. What wz's bytes are

By the work each line does (bytes of the 23,513):

| work | B | zenoh-pico |
|---|---:|---|
| accept: a port's connection taken, its two ends read, its buffers claimed, its face made | 1,803 | the accept task, 552 |
| lookup: the open's scouting for the dial walk's node, stepped in the look | 1,552 | `_z_scout_inner`, shared with `z_scout` |
| dues: the session's and each row's deadlines walked | 1,439 | the lease task, 521 |
| dial: a dial's answer taken, put, ended, given up | 1,311 | the open's connect, outside the read |
| wait: the waits gathered and what they found told | 1,229 | `_z_socket_wait_readable`, 396 |
| rows: a face's row made in place | 1,136 | none: a peer's record is allocated |
| node: the links to one node judged against each other | 1,063 | none |
| the look, the life's step and the read itself | 13,980 | the read task, 2,067 |

Two kinds of difference are in it:

- **Code compiled in more than one body.** A row's making (`init_at`, 253 B) is in
  `face_slots` and in `make_row`; a stream's two ends (`PosixTcpSocket::learn_ends`, 183 B)
  in the accept, the dial and the connected stream; a scouting window's making
  (`ScoutWindow::new`, 110 B) in the look, `z_scout` and the window of the scout. Across the
  whole peer image, wz's own functions whose code lies in two or more bodies at 60 B a copy or
  more hold at most about 11.7 KB beyond one copy each (84 functions; the figure counts a closure
  of a function as a second body and is an upper bound). zenoh-pico's C compiles each function
  once.
- **Work done in the turn that zenoh-pico does in a task of its own.** The lookup, the accept
  and the dues each run inside the read's turn, and the turn carries them in each look and each
  pass.

## 4. Target structure and steps

| step | change | removes | estimate |
|---|---|---|---:|
| B1a | one body for each piece of the read turn and the open compiled in two or more bodies: a row's making, a stream's ends, a scouting window's making, the open's `from` | the second and third copies | -600 to -900 |
| B1b | the lookup one call of the scouting driver `z_scout` uses (B6), made by the open and by the walk that looks its node up again, not a step of the look | the lookup's own window walk and its steps in the look | -1,000 to -1,500 |
| B1c | the accept a turn of its own over the ports' rows (`ListenRows`), as zenoh-pico's accept task, so the session's turn carries no accept | the accept inlined in `session_turn` | read after B1a |
| B1d | the dues one walk of one table of deadlines (the session's and each row's), as the lease task reads its own | `dues`, `walk_dues` and the row timers read apart | read after B1c |

Each step is one commit, measured alone against the one before it on one host and compiler, and
reverted if the peer image does not fall. B1b changes when the lookup runs (a step of the look
today); it keeps what the lookup answers and when the walk dials.

## 5. Order

B1a was committed first (no behaviour moves) and is measured alone; B1b with B6 comes next, as
the largest structural step. Then the step that holds code compiled in two or more bodies by
policy and by gate (section 6), and after it B1c and B1d.

## 6. Code in two or more bodies: a policy and a gate, not annotations

Whether a function's code is copied into each caller is the inliner's decision, which the build
makes by profile, not by function. A function marked out of line by hand fixes one copy and none
of the next ones, and a later change of the code moves the copies back without a word. The
coordinator ruled (2026-12-09) that the copies are not paid by marking the 84 functions one by
one, but in this order:

1. **The profile.** The inlining of the size cases (the MCU images and the cases the size
   ledger reads) is one choice of their build profile: `opt-level` `s` or `z`, the inliner's
   threshold. Each candidate profile is measured for size and, in the same run, for speed (the
   CPU profile and the MCU instruction counts the speed matrices read); a profile that loses
   speed is refused, whatever it saves.
2. **A gate.** What copies the chosen profile leaves are held by a gate that reads the line table
   (`size_ledger_gate.py --explain --lines`): the count and bytes of wz's functions whose code
   lies in two or more bodies at N bytes a copy or more are a ratchet, and a new copy is refused
   unless a reason row names it.
3. **Annotations** only where the profile does not reach, each with the measurement that
   decided it. B1a's four are read again under the chosen profile: one the profile reaches goes,
   one it does not keeps its measured reason.
