# A connection taken off a port in one outcome: the accept against zenoh-pico's

Status: design, 2026-12-17, on `dce5155199`. Structural replacement `AC` of the accept cell
of `pico-api-coop-nostd` (and `pico-peer-coop`; `pico-client-coop-nostd` listens on no port and
links none of it). Nothing here was built or measured by this lane: every wz figure is the size
ledger's frames record of that case (`frames-pico-api-coop-nostd.json.gz`, 2026-12-17), every
zenoh-pico figure its explain report of the same day, or the line table of the reference build
(`objdump -dl`, which counts a function's alignment bytes too: 805 B where the explain reads
757 B). An estimate is named as one.

Folded into `PF-4` (`docs/size/steps/peer-as-pico.md` 3.1), 2026-12-18, by the coordinator (c9):
`AC-1`, `AC-2` and `AC-4` are carried by B1 there, with the tests of 7; `AC-3` stays WW-ROW R4's.

## 1. The cell

The session's accept is `DirectFace::accept_links` (`crates/wz-capi-coop/src/engine/direct.rs` @
`fn accept_links(&self) -> Result<(), SessionClosed> {`), inlined whole into `session_turn`, so
the ledger places it in the read turn. Its copy there is 2,555 B in `pico-api-coop-nostd` and
2,275 B in `pico-peer-coop`.

zenoh-pico's accept is one task function and one socket call:
`_zp_unicast_accept_task_fn` (`vendor/zenoh-pico/src/transport/unicast/accept.c` @
`_z_fut_fn_result_t _zp_unicast_accept_task_fn(void *ctx, _z_executor_t *executor) {`), 757 B, and
`_z_tcp_accept` (`vendor/zenoh-pico/src/link/transport/tcp/tcp_posix.c` @
`static z_result_t _z_tcp_posix_accept(const _z_sys_net_socket_t *sock_in, _z_sys_net_socket_t *sock_out) {`),
284 B. Its task also runs the acceptor's handshake (`_z_unicast_handshake_listen`, 610 B) and
calls the peer's add (`_z_transport_peer_unicast_add`, 931 B); wz runs the handshake in the link's
life, shared with the dial, and places the session in `place_link_session` (2,887 B), shared with
the dial too: neither is this cell's. The bar this design holds the cell to is the coordinator's
matched figure, 1,530 B (task, socket call and handshake), which is above the 1,041 B of what the
two sides do alike.

## 2. zenoh-pico, read by line

`_zp_unicast_accept_task_fn`, 805 B by the line table of the reference build, each row the
statements it names of the task (`vendor/zenoh-pico/src/transport/unicast/accept.c` @
`_z_fut_fn_result_t _zp_unicast_accept_task_fn(void *ctx, _z_executor_t *executor) {`), with the inline helpers
they call (`vendor/zenoh-pico/include/zenoh-pico/runtime/executor.h` @
`static inline _z_fut_fn_result_t _z_fut_fn_result_continue(void) {`, and
`vendor/zenoh-pico/include/zenoh-pico/transport/transport.h` @
`static inline void _z_transport_get_link_properties(const _z_transport_common_t *transport, uint16_t *mtu,`):

| statements | what | B |
|---|---|---:|
| `_zp_unicast_accept_task_fn(`, `_z_link_get_socket(`, `listen_socket = *socket_ptr` | the task's entry, the link's socket and its copy | 74 |
| `_z_tcp_accept(&listen_socket, &con_socket)`, its two `if` | the accept and its two answers | 30 |
| `_z_fut_fn_result_ready()`, `_wake_up_after(`, `_continue()` (executor.h) | the executor's answers, each a struct built by value | 204 |
| the closing brace | the return | 50 |
| `_z_transport_peer_unicast_slist_len(ztu->_peers) >= Z_LISTEN_MAX_CONNECTION_NB` | room: the peers counted | 41 |
| `_z_socket_close(&con_socket)` of the refusals | the closes of a refused connection | 21 |
| `_z_socket_set_blocking(&con_socket, true)`, and `false` | blocking for the handshake, and back | 39 |
| `_z_unicast_handshake_listen(&param,` | the handshake's call | 68 |
| `_z_transport_peer_unicast_add(ztu, &param, con_socket, true, &new_peer)` | the peer's add, its call | 42 |
| `_z_interest_push_declarations_to_peer(`, `_zp_unicast_dispatch_connected_event(ztu, new_peer)` | the declarations pushed, the event's call | 28 |
| `_zp_unicast_dispatch_connected_event`'s body (transport.h's peer copy) | the connected event, inlined | 208 |

`_z_tcp_accept` with `_z_tcp_posix_accept` inlined, 324 B by the line table, each row the
statements it names of the call (`vendor/zenoh-pico/src/link/transport/tcp/tcp_posix.c` @
`z_result_t _z_tcp_accept(const _z_sys_net_socket_t *sock_in, _z_sys_net_socket_t *sock_out) {`):

| statements | what | B |
|---|---|---:|
| `z_result_t _z_tcp_accept(`, `return _z_tcp_posix_accept(sock_in, sock_out);` | the wrapper's entry and exit | 63 |
| `int con_socket = accept(sock_in->_fd, &naddr, &nlen);`, `errno == EBADF` | `accept` and its `errno` | 65 |
| `SO_RCVTIMEO` and its `tv` | the receive timeout | 51 |
| `SO_KEEPALIVE` | keep-alive | 43 |
| `TCP_NODELAY` | no delay | 30 |
| `SO_LINGER` and its `ling` | linger | 44 |
| `close(con_socket);` of a refused option | the close | 12 |
| `sock_out->_fd = con_socket;` | the socket written out | 16 |

The shape: one socket per task, one call that accepts, one outcome (`z_result_t`) read once, and
the options set in a row of calls of one form.

## 3. wz, read by body

The bodies of `accept_links`' 2,555 B, by its frames:

| body | B | what |
|---|---:|---|
| `accept_links` itself | 351 | the session's hold, the clock, the ports due again, the hold of the ports, the refusal arms, `Untaken` read |
| `LinkPlan::listen_again` | 93 | the ports due to be listened on again |
| `LinkSupervisor::accept_at`, its own | 243 | the port's row read: `Held`, a listener, `PortState` (`UnderWay` asks the open), the hold, `on`/`ready`, `asleep`, `accept_may_start_work` and the moves |
| `accept_at`'s slice get and drops | 63 | |
| `StreamPort::accept` through `LinkPort` | 235 | the buffers claimed, the link made (`place.link`) |
| `Result` branches and maps | 272 | `Result<Option<_>, LinkOpenError>` re-wrapped from the socket to the port to the row (126 + 107 + 39) |
| `PosixTcpListener::accept` | 421 | `accept`, `accept_failure` (50), close-on-exec (36), non-blocking, `TCP_NODELAY`, keep-alive (37), `learn_ends` (56) |
| `AddedFaces::take_face` | 294 | the face's place (`first_free_place`, 83), its id, its times |
| `DirectFace::take_link` | 570 | the slot, the send hold, the placing, the session placed, the life armed, `drop_taken` (60) |

Out of line, called from it and counted elsewhere: `hold_ports_while_handshaking` 112 (this cell's
alone), `faces_full` 412, `push_face` 239, `remove_face` 315, `port_refused` 719 and
`place_link_session` 2,887 (each shared with the open or the dial).

## 4. Where wz is larger, and why

| part | zenoh-pico | wz | excess |
|---|---:|---:|---:|
| the socket's accept and its options | 324 | 421 + 272 | +369 |
| the walk to a connection (task loop, port rows) | 459 | 750 | +291 |
| the link made around the socket | (in the peer's add) | 235 | +235 |
| the face taken and the session placed, their calls | 110 | 864 | +754 |
| the connected event | 208 | (told elsewhere) | -208 |

1. **One outcome, written three times.** The socket answers `Result<Option<Socket>, LinkOpenError>`
   (`accept_failure` sorts `errno` into it), the port maps it into
   `Result<Option<OpenedLink>, LinkOpenError>`, `accept_at` into `Accepted`, and
   `TransportState::next_accepted` into `Result<AcceptedOf, TransportRefusal>`, which
   `accept_links` matches again. zenoh-pico's outcome is one `z_result_t`, read once.
2. **A port's askability decided at each accept.** `accept_at` reads six facts of the port's row
   at every step to decide whether to ask it; they change only where the hold, the wait, the open's
   answer and a refusal write them.
3. **The face taken in two bodies.** `take_face` makes the row and pushes the face under the
   session's hold, gives the hold up, and `take_link` takes the slot, the send place and the hold
   again to place the session; a failure between them is `drop_taken`'s third take of the hold.
   The order slot-then-session is the face's lock order and stays; the two bodies need not.

## 5. The structure

**AC-1, the accepted socket written where its link is made from.** Decided: the form that
writes the socket into a place its caller hands the accept, as zenoh-pico's call fills `sock_out`,
not a new outcome type returned by value: of the 70 vector moves in `accept_links`' copy, 58 are
the socket and its buffers moved from the socket's `Result` into the port's and on into the
link's opening (posix accept 16, the port's `?` of the socket 16, of the buffers 16, the port 8,
the `map` 2). A place written once erases about 34 of them (the socket's) and the 16 of the
buffers' `?`; the 8 inside `LinkPlace::link` stay, as the opening is built there. A stream listener's accept is
`accept(&self, into: &mut Option<Self::Stream>) -> Taken`, the socket written into `into` and
its ends learnt there (`learn_ends` on the place, not on a value then moved), and `Taken` one
word: `Link`, `Nothing` (none queued, or one that gave up before its options were set),
`NoRoom` (no descriptor, no memory) or `Gone` (the listener broken for good), the `errno` sorted
into it where the call is made. A port's accept writes its link into the place its holder hands
(`LinkListener::accept_in`: the place of a face's row, WW-ROW's `MadeHold`) and answers the same
`Taken`, the place written exactly when it answers `Link`; `accept_at` reads the word once. A
caller that holds no place (a slot node's acceptor, a test) reads an accept as one value through
the provided `accepted`, the link held in a cell of the port's. The order stays: the connection is taken
off the port before the buffers are claimed, so one the tables have no room for is closed, not
left queued to wake the port at every step. `TransportState::next_accepted` stays: it hands
the ports' walk the row's place (WW-ROW). Deletes `accept_failure` (its sort is the match that writes `Taken`), and the `?` re-wraps of
`StreamPort::accept`, `DatagramPort::accept` and `LinkPort::accept`. Every `StreamListen` and
`LinkListener` writes the new form in the same commit (the posix, Windows, Zephyr and lwIP
listeners, the secure channel's, QUIC's, the program's transport, serial, WebSocket, the socket
stream's, the listeners beside each other, and the tests' own). Estimate 250 to 400 B.

**AC-2, a port asked by one word.** `accept_at` decides whether to ask a port by one word,
`Ask` (`Not`, `Open`, `Port`), read off the port's state and the hold (`Listening::ask_for`);
an open under way stays looked at by the ask (`Open`), since a stack's answer to it moves on no
wait the gathering could read. Written: the readiness a wait found is handed to the ask by the
walk (`FoundPorts`), not kept in the row, so the word reads only the state, the hold and, in a
build with a port that sleeps, the sleep; a copy of it kept in the row would take a word of a
row with no padding left (eight bytes a port on a 64-bit target) and save no read. Deletes the
per-step reads of `ready` and of the row's wait in `accept_at` but the one where a wait names
the port. Estimate 150 to 250 B.

**AC-3, the face taken in one body.** Folded into WW-ROW R4 (`docs/size/steps/ww-u-row.md`
6.2): the ports' walk, the take and the faces' room are WW-ROW's bodies (`room_for_taken`, the
row's place handed to the accept, `take_link` through `begin_handshake`), and one seam holds one
design. What follows is the design as it stood, for R4 to read. `take_face` and `take_link` become one body that takes the
face's slot first (the lock order), then the session's hold once: the row made, the face pushed,
the session placed and the life armed under that one hold; a refusal removes the face under it.
Deletes `DirectFace::take_link`, `DirectFace::drop_taken` and `faces_added::Untaken` (a refusal
is `Full` or the handshakes' room, read where it is decided). Written: the slot is the place's
read row, which exists only once made, so the walk's hold picks the first free place and makes its
row (`Session::place_to_take`); `take_link` then holds the slot, the send place and the session
once, and `take_face` takes the face there and tells a refused peer why itself. A place another
face took between the two holds is passed for the next free one. Estimate 150 to 300 B.

**AC-4, the accepted socket's options as one row.** The options a connection takes (close-on-exec,
non-blocking, `TCP_NODELAY`, keep-alive) are one table walked by the call that sets the dialled
socket's (`net::set_flag`), as zenoh-pico's are a row of calls of one form. Estimate 50 to 150 B.
Written: `connection_options` sets Nagle off and keep-alive, one body for both dials and the
accept; close-on-exec and non-blocking are not socket options, so on Linux the accept itself sets
them (`accept4` with `SOCK_CLOEXEC | SOCK_NONBLOCK`), deleting the two `fcntl` calls there; a
kernel whose accept takes no flags keeps them.

## 6. Targets, by case

| case | now | after AC-1, AC-2, AC-4 (estimate) | bar |
|---|---:|---:|---:|
| `pico-api-coop-nostd` | 2,555 | 1,755 to 2,105 | 1,530 |
| `pico-peer-coop` | 2,275 | 1,475 to 1,825 | 1,530 |
| `pico-client-coop-nostd` | 0 | 0 | 0 |

The finished replacement is judged on the first two rows; an image that links no listener stays
at 0. AC-3's 150 to 300 B are WW-ROW R4's to take back.

## 7. Held by

The tests of the ports as they stand: `crates/wz-capi-coop/src/tests/app_listen.rs`
(`a_port_reported_up_after_the_open_listens_and_takes_a_connection`,
`a_port_refused_at_the_open_is_listened_on_behind_it_only_under_the_policy`,
`a_port_refused_after_the_open_is_listened_on_again_at_the_opens_pace`), and the faces' room and
the handshakes' room tests of the engine. Added, red first, with AC-1: each `errno` class of an
accept answers its `Taken` (nothing queued, no descriptor, a bad descriptor, a connection reset
before its options), and a `Gone` port's row is free after it; with AC-2: a held port, a port
whose open is under way, and a port no wait found ready are not asked, and each is asked once
what it waits on is written.
