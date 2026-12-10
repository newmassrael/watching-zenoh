# B1: the read turn, read against zenoh-pico's read task

Status: design, 2026-12-09, on `sizestruct-a1` `b8e1c846cb`. Size lane, family B1 of
`docs/size/readings/work-census-sessions-driver.md` (section 3), the largest excess of the peer case.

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
| B1c (folded: section 9, +382 B against zenoh-pico's accept closure, work zenoh-pico does not do) | the accept a turn of its own over the ports' rows (`ListenRows`), as zenoh-pico's accept task, so the session's turn carries no accept | the accept inlined in `session_turn` | read after B1a |
| B1d (folded: section 9, +75 B against the lease and keep-alive closure) | the dues one walk of one table of deadlines (the session's and each row's), as the lease task reads its own | `dues`, `walk_dues` and the row timers read apart | read after B1c |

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

## 7. What the steps measured

Each against the one before it, on pc5 with one compiler, bytes of wz's functions by body
(`size_ledger_gate.py --explain <case> --bodies .`).

**B1a, the four out of line everywhere** (peer -332, api -647, client +323, client on use +349).
Read by body, each function's own body against what its callers lost:

| function | peer | client | copies in the base: peer / client |
|---|---:|---:|---|
| a row's making (`DirectFace::init_at`) | +272 -282 -258 = -268 | +264 -196 +69 = +137 | `make_row`, `face_slots` / `engine_of` alone |
| the open's `from` | +128 -118 -264 = -254 | +128 -118 = +10 | `open_links` (twice, `open_ports`), `walk_ended` / `walk_ended` alone |
| a stream's ends (`learn_ends`) | +240 -162 +98 +54 = +230 | +240 -162 +98 = +176 | accept, dial, connected stream / dial, connected stream |
| a window's making (`ScoutWindow::new`) | +110 -70 -47 -33 = -40 | not linked | `z_scout`, the look, `window_of` |

- A body made by one caller loses its call: the client image makes its one row and its one
  refusal by a single caller each, and the call and its frame cost what no second copy pays back.
  So the two that win are out of line only in the builds whose callers are two
  (`cfg_attr(any(listen, group))` for the row, `cfg_attr(listen)` for `from`).
- `learn_ends` loses in both: its inlined copies (183-186 B each) are smaller than its own body
  (240 B), and two of its callers grew where they call it (+98, +54): out of line it pays a frame
  and an error path of its own and saves its callers less than that. It stays inlined.
- With `learn_ends` and `from` both inlined again, peer read 260,693 (-308) and client equal to
  the base (206,759): the 24 B between -332 and -308 were `from`'s, which the next commit keeps
  under listen.

**B1b first attempt, the window's loop shared by its two hosts** (peer +296, api +303, client 0;
reverted). `ScoutWindow::run` was split into `start` and `round`, and the lookup drove its window
by them through an adapter of its sockets (`PortIo` as `ScoutIo`). By body, peer:
`datagram` -293 (inlined now), `HelloRecord::stage` for the first-Hello record +176 and `commit`
+16 (out of line now), `round`'s datagram closure +126 and its `dyn FnMut` shim +126 (the same
body twice), the adapter's counting closure +23 and its shim +23, the look +114 and +40. Three
causes, each a rule for the next attempt:

1. **A helper the inliner copies shares nothing.** `z_scout`'s body did not change: `round` was
   inlined into both hosts, so the lookup kept its own copy of the loop and gained the adapter.
   Sharing has to be across one body the image holds once, a driver the two call (the step as
   section 4 states it: the lookup one call of `z_scout`'s driver), not a helper both inline.
2. **A shared body behind `dyn` loses what each concrete host had.** The look stepped a concrete
   `FirstHello`, so the window's record calls were direct and inlined; through `round`'s
   `&mut dyn HelloRecord` they became calls of out-of-line bodies, and the window's datagram
   closure, now a `dyn FnMut` argument, was emitted twice (closure and shim).
3. **An adapter's own glue is not free.** `LookupSockets::drain` says nothing of whether it read,
   so the adapter wrapped the callback to count: one more closure and its shim. The ports' calls
   should answer what the window reads (`ScoutIo`'s shape) rather than be adapted to it.

## 8. B1b again: one stepped scout, every host's

**What the image holds twice.** Every pico image that scouts also looks its node up (`scout`
turns on `lookup-walk`, `crates/wz-capi-pico/Cargo.toml`), and each drives a window of its own.
In the peer base (b8e1c846, `--lines`), `z_scout` (2,999 B) carries the blocking loop
`ScoutWindow::run` (208), the window's `datagram` (86), `open` (45) and `not_taken` (45), the
send-failure count (128) and the host's socket and clock calls (`HostIo`: drain 127, send 57,
`is_empty` 61, wait 52); the look carries the stepped loop (`Lookup::step` 353 in the look,
`window_of` 283, the step's closure 28 + 28) over its port's forwards (open 347, send 206,
drain 198, close 74, gone 48). Two drivers of one window, over two shapes of the same sockets
(`ScoutMembers` through `HostIo`, and through `LookupPort`). zenoh-pico has one: its open's
lookup calls the scout's own `_z_scout_inner` (`vendor/zenoh-pico/src/net/session.c` @
`_z_hello_slist_t *hellos = _z_scout_inner(what, *zid, &mcast_locator, timeout, true);`).

**Why not zenoh-pico's shape.** zenoh-pico's lookup blocks its open and its reopen task for the
scouting budget (`vendor/zenoh-pico/src/net/session.c` @
`z_result_t ret = _z_open(&zs, &s->_config, &s->_local_zid);`, under the transport's mutex).
wz moved its lookup off that shape on purpose (the dial walk's first dial, stepped by the read,
with no thread and no task of its own: `crates/wz-capi-coop/src/look_up.rs` @
`and the session's read steps it as a dial under way, so it runs on no thread and no task of its`).
Blocking the read for a budget would stall every other face's turn and every caller waiting on
the session. So the one driver is the stepped one, and a blocking host is a loop over it, not the
reverse.

**Target.** One stepped scout in `wz-capi-coop` (the `Lookup` of today, generalised), which
every host of a window drives:

| host | record | windows | how it waits |
|---|---|---|---|
| the dial walk's lookup | its first Hello (`FirstHello`) | one, or again within the budget (`asks_again`) | the session's read waits; the look is stepped at each turn |
| `z_scout`, over a socket for each interface or, where the platform walks none, one datagram socket (`scout_datagram`) | every Hello (`HelloTable`) | one of the whole budget | a loop: step, wait on the sockets, until it ends |
| the survey (`scout-survey`, the C ABI and autoconnect) | each Hello handed on (`Handing`) | again within the budget, stopped when asked | a loop: step, rest until the next window |

- The driver is non-generic: the sockets through the port's table of calls (`LookupPort`, one
  body for every platform's sockets), the record through `&mut dyn HelloRecord`. It is then one
  body the image holds once, which section 7's first rule asks for: no helper the inliner copies
  into each host.
- The port answers what the window reads, so no host adapts it (section 7's third rule): it
  gains the wait a blocking host needs (`ReadableAmong`), which the session's read never calls.
  Its drain says nothing of what it read: the wait returns at once where a datagram waits, so
  the loop waits after every step and needs no answer from the read.
- The record stays behind `dyn`, as `z_scout`'s table already is. Section 7's second rule prices
  it: the look's first-Hello record leaves the look's inlined calls (measured +192 B in the first
  attempt) where `z_scout`'s loop and the host's calls (about 800 B in the base) leave the image.
- The window's clock is read before its Scout goes out, rounded up (the look's rule, which the
  driver keeps: it is handed the time, it reads no clock). `z_scout`'s window starts at most the
  send earlier than under `ScoutWindow::run`, and its budget is still the least time it runs from
  the call.
- `ScoutWindow::run` and `HostIo` leave; `ScoutWindow` keeps the machine's events (`open`,
  `sent`, `datagram`, `tick`), which the one driver calls.

**Steps**, each one commit measured against the one before it on pc5:

| step | change | estimate (peer, before measuring) |
|---|---|---:|
| B1b2-1+2 | one commit: the driver (`scout_port::Scouting`) out of `Lookup`, its record by `dyn` and its windows by the ask (one, or again; exit on first or not); a `wait` in the port; `z_scout` over it, its sockets in a place on its own frame (`scout_once`), a loop of step and wait | -300 to -700 |
| B1b2-3 | the survey over the driver; `ScoutWindow::run` and `HostIo` removed | read in the C ABI's images |

What the pair moves and what it removes, read from the peer base (`--lines`). The look's share
of the stepping (`Lookup::step` 353, its window's open, send and datagram about 120, `end` 56,
`until_us` 38: about 570 of the 1,130 B the look holds for its lookup; `write_rows` 344 and
`step_look` 220 are the walk's and stay) is not removed: it moves into the driver's `step`, which
now has two callers and is held once. What leaves is `z_scout`'s second driver: `run` 208, its
inlined `datagram`, `open` and `not_taken` (176) and `HostIo`'s forwards (297), about 680 B,
against what the pair adds: the loop on the caller's frame (`run_on`, about 100), the port's wait
forward (about 50) and a second table of the same calls (`scout_once`'s, 9 words), since the
ABI's `LOOKUP` static is not reachable from `wz-capi-coop`'s window. The pair is measured as one
(base before it, head after it) and reverted whole if it does not fall. Each host's tests stay
(the lookup's `look_up::` and `walk_lookup`, the windows' `scout::tests`, the datagram's), and
the driver run on the caller's thread has its own (`scout_port::tests`: what arrives while it
waits is read to the end of its budget; sockets that do not open are a window nobody answers, at
once; sockets lost end it at that read).

## 9. The pair read again: each side's closure, not its task's body

Section 2 set wz's turn, whose bodies hold the code they inline, against zenoh-pico's task
bodies alone, whose callees are bodies of their own. Read by the closure each task calls into
(peer base b8e1c846, the reference's bodies by the file they are in):

| work | wz (section 3) | zenoh-pico, the task and what it calls | gap |
|---|---:|---|---:|
| accept | 1,803 | the accept task 552, `_z_tcp_accept` 329, `_z_socket_set_blocking` 87, `_z_socket_close` 41, `_z_transport_peer_unicast_add` 326, `_z_interest_push_declarations_to_peer` 86: 1,421 (its handshake, `_z_unicast_handshake_listen` 655, is wz's life's and not in the 1,803) | +382 |
| dues | 1,439 | the lease task 521, the keep-alive task 477, `_zp_unicast_failed_result` 261, `_zp_unicast_send_keep_alive` 93, `_zp_unicast_peer_is_expired` 12: 1,364 | +75 |
| a stream's ends | 183 a copy | `_z_socket_get_endpoints` 495, `_z_ip_port_to_endpoint` 316 | wz smaller |

- The accept's gap is work zenoh-pico does not do: several ports, each listened on again at its
  pace, connections held on their port while the handshakes under way are as many as the session
  takes, a refusal told its reason. The dues' gap is under a tenth of them. Neither is a
  structure to replace: B1c and B1d as section 4 states them would move bytes from the turn into
  bodies of their own, not remove them, and section 4's "read after" stands as "nothing large
  to read".
- The excess is where section 3 put the most bytes, the look, the life's step and the read
  (13,980), spread over the engine's glue (`engine/direct.rs` 5,740 of the turn, `faces.rs`
  2,701, `link_life.rs` 999) with no function above 660 B. zenoh-pico's read side is read.c
  2,476, rx.c 1,950, the link's rx 524 and the session's rx 1,209, with the handshakes
  (transport.c 2,359) and the open and reopen (session.c 5,806) beside it. Pairing that part
  needs the same closure reading, the session job's (wz 76,756 against 27,917 in the peer case)
  and not the turn's, before a step is named.
