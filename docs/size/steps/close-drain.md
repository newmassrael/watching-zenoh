# A link's close by one path, and the read turn's wait (rem-P7)

Status: design, 2026-12-10. Step **rem-P7** of the register (`deploy/size_register.toml`,
"one read turn", `docs/design/sessions-remainder.md` 4b) is taken by this lane; its first step,
**close-D1**, is built on `99a352ecbd` and measured (section 3). Families `peers` and `open-close` (the close),
`read-turn` (the wait). Section 5 (**close-P1**, the drain a policy, off in the zenoh-pico
preset) is a design of lane `unit-receive`, 2026-12-18, withdrawn on 2026-12-25: nothing of it is
built.

## 1. The reading

`size_ledger_gate.py --explain --lines` of pico-client-coop-nostd at `ff844ae29d`, by the lines
each body's owner is read from:

| body | B | of it |
|---|---:|---|
| `link_wait` (the read's wait, `engine/direct.rs`) | 1,616 | `LinkSupervisor::idle_wait` (`faces.rs`) 559, the session's dues and bounds (`engine.rs`) the rest |
| `end_links` (the session's end, `engine.rs`) | 1,492 | `LinkSupervisor::drain_closes` 334, the two walks of `end_faces` 263 |

The client's table holds the dial role's face alone (`FACE_PLACES` is one where the build fixes
its shape, so `FacePlaces::TAKES` is false).

## 2. What was proposed, read against the code

The close's drain read as the read turn's wait: a link told it ends gathered by `idle_wait` as a
wait for room, its close's due bounding the wait as a dial's wake does. Not taken:

- **The wait it would gather in is the reader's.** `idle_wait` gathers into the reader's buffer
  (`WaitRoom`), which the reader holds; the end runs under the session's lock and holds no seat,
  and its drain gathers into a buffer of its own frame (`OwingWaits`), so the close allocates
  nothing and waits for no reader.
- **A closing link is asked otherwise.** The read asks a link what it holds (`FaceWire::look`)
  and waits for its input; the drain turns the link's close (`FaceWire::close_turn`, a write) and
  waits for its room alone, since input on a link no one reads any more ends every wait at once.
  The read's wait would carry a branch for the close at every face of every read.
- **The bounds differ where nothing is waited on.** Where no link names a wait, the drain sleeps
  to its first due; the read answers no wait at all unless a dial or a port bounds it.

What the read and the drain share is the wait itself (`LinkWaits::wait`), which is one body already.

## 3. close-D1: a table of one face closes its link by the link's own end (built)

A link's close has two paths. Its own end (`FaceSession::end`, the session's `end_link`) tells
the peer and drains the close on the link's stream (`StreamFlow::close_blocking` and the
datagram flow's), a loop of the link's close turns and its stream's wait for room. The end of
the faces (`LinkSupervisor::end_faces`) tells every link apart (`FaceWire::tell_close`) and
drains them side by side (`drain_closes`), so the end waits for its slowest link and not for the
sum of them; then it ends each link (`FaceWire::close`), which finds the close drained.

Side by side is a fact of several links. A table of one face has none beside its own, and there
the two paths are the same behaviour: tell, then drain one link to its due. So `end_faces` tells
apart and drains side by side only where the table takes faces (`FacePlaces::TAKES`), a constant
of the table's type; a table of one face ends its link by the link's own end, which it called
already. The drain, its gather and its wait leave such an image whole. A link whose place another
thread holds is closed by that holder as it lets go (`SiteWire::close`, `close_or_next`), as the
drain left such a link before.

Test: `faces::tests::a_table_of_one_face_ends_its_link_by_the_links_own_end`: in a table of one
place the link is told nothing apart, takes no turn of a drain and no wait, and is ended once;
the CONTROL is the same link in a table that takes faces, told and drained side by side. The
drain's own tests run on tables that take faces and stand unchanged.

Estimate -250 to -450 B in pico-client-coop-nostd (`drain_closes` 334, the tell's walk, the
drain's clock and waits handed from `end_links`); nothing in a build whose table takes faces.

Measured (`size_ledger_gate.py` of the step's image against the same tree without it):
pico-client-coop-nostd -909 B (driver -588, sessions -32, the rest of the drain's wait and clock
out of the other areas); its on-use form, pico-peer-coop and pico-api-coop-nostd 0, their tables
taking faces. The engine's close over a table of one face is the default form of `wz-capi-coop`
(no `listen`, no `group`), whose close tests run it.

Overlap: none. `e2d-T2-4`, which would have moved the supervisor's state in `faces.rs`, is
withdrawn.

## 4. What stays of rem-P7

The read turn's own bytes (`session_turn`, `pump`, `link_wait`'s dues) are read by line after
close-D1 is measured, against `sessions-remainder.md` 4b's table, and their steps written here.

## 5. close-P1: the drain a policy, off in the zenoh-pico preset (withdrawn)

Withdrawn on 2026-12-25. The off form's one difference on the wire is that a peer may never read the
last bytes a program put (5.2). That is zenoh-pico's defect and no choice of a preset: wz keeps the
promise and never the defect (owner 2026-12-24, `docs/capi-pico-differential.md` 4.5). The cell
`z_close 0 scene-peer-unread` of `deploy/capi-pico-differential/cells.toml` holds both answers and
names its test. The bytes of the drain are the price of the delivery; what follows is kept as the
reading it was made from.

The CLOSE work of the links job is over zenoh-pico's by 683 / 609 / 555 B (api / client / peer,
`links-map.md` 4.3), and no step owns it. The core's defaults are zenoh-pico's (owner ruling
2026-12-15) and a difference on the wire is one policy. So the close becomes zenoh-pico's in the
zenoh-pico preset, and today's drain and linger becomes a capability and a policy of the same name,
`close-drain`, that a named profile turns on. The policy is on in the zenoh and zenoh-c presets
(`original_default`).

### 5.1 zenoh-pico's close, line by line

Bytes are from the explain report of `40e52bfc` (`links-map.md` 2), zenoh-pico pin `6a881c21dad1`.

| step | zenoh-pico | B |
|---|---|---:|
| the session's close writes nothing on its transport (wz's `close-tells-peers` off) | `vendor/zenoh-pico/src/session/utils.c` @ `z_result_t _z_session_close(_z_session_t *zn) {` | - |
| every frame was written whole at its send, by a write that blocks | `_z_link_send_wbuf` (TX work) | 230 |
| the link is let go of: close, then free | `_z_link_clear` 44, `_z_link_free` 47 | 91 |
| the socket ends both directions and is closed | `vendor/zenoh-pico/src/link/transport/tcp/tcp_posix.c` @ `shutdown(sock->_fd, SHUT_RDWR);` (`_z_socket_close` 41) | 41 |
| the close lingers in the kernel until the peer acknowledges, at most the lease | `vendor/zenoh-pico/src/link/transport/tcp/tcp_posix.c` @ `ling.l_linger = Z_TRANSPORT_LEASE / 1000;` | 0 (socket option) |

zenoh-pico reads nothing of its peer at its close, and nothing at its close waits for room: what it
sent was written at the send. zenoh (Rust) drains its pipeline onto the wire before the link goes
(`io/zenoh-transport/src/unicast/universal/link.rs` @ `// Drain the transmission pipeline and write remaining bytes on the wire`)
and lingers by a constant of its build
(`io/zenoh-links/zenoh-link-tcp/src/lib.rs` @ `static ref TCP_LINGER_TIMEOUT: i32 = 10;`). The
read of the peer to its end is wz's own in both presets.

### 5.2 The behaviour difference, and what the off form keeps

A TCP stack resets a connection that is let go of with input of its peer's still unread, and the
reset throws away what it had not yet delivered of the link's own (RFC 1122 4.2.2.13;
`StreamSocket::CLOSE_WITH_UNREAD_RESETS`). zenoh-pico's close has this: a peer that sent anything
after the last read (a keep-alive, a declaration) may never read the last bytes. The drain reads the
peer to its end before it lets go, so those bytes reach the peer. Off, the close loses them as
zenoh-pico's does, and keeps everything else:

- **What the link owes is still written.** wz's send is a non-blocking ring, so the close's turns
  still write what the ring holds, waiting for room within the close's wait
  (`TxPipeline::close_wait_us`). zenoh-pico's blocking send wrote it before the close. The Close
  that a session tells its peer (`close-tells-peers`) is still written behind it.
- **The sending half ends behind the last byte**, then the stream is let go of. This is
  zenoh-pico's order: written, shutdown, close.
- **A stream whose protocol runs in the link itself** (QUIC, `DELIVERS_IN_LINK`) still owes until
  `StreamSocket::delivered`. zenoh-pico has no such link, and the check is a constant false in a
  build without one.

The policy is read per session at its open (`binding = "open"`, `wire = "visible"`). It is carried
to the link as `TxPipeline::close_drains` beside `close_wait_us`, and held by the stream's close
state where the capability is built (`StreamState::drains`). Without the capability, the field and
the state are absent and `drains()` is a constant `false`. A build without the capability has only
off, so a profile that states on is refused by key path. The zenoh-c ABI
and the Rust API carry the capability in every build, and their presets open it on.

### 5.3 What the off image deletes

| body or part (`wz-runtime-coop` unless named) | api / client / peer B, `40e52bfc` |
|---|---:|
| `StreamFlow::read_to_peer_end` (inlined in `close_turn`): the scratch, the reads, `CLOSE_READS_PER_TURN`, `CLOSE_SCRATCH_BYTES` | 38 / 38 / 38 |
| `wz-runtime-posix` `PosixTcpSocket::try_read` reached from it (`recv`, its errno) | 45 / 45 / 45 |
| the linger: `wait_us.max(CLOSE_LINGER_US)` and its branch on `wrote.done` | 16 / 16 / 16 (and part of 20) |
| the ask of `close_with_unread_resets` and `waits` past `owes` | in the 53 B of `close_turn` with no line |
| `StreamFlow::close`'s arms of `CloseTurn::Reads`, `looks` and `LOOKS_LINGERING`, its `wait_readable` and `poll` | 0 / 73 / 0 |
| `LinkSupervisor::drain_closes`'s arm of `CloseTurn::Reads` and its `input_wait` | 5 / 0 / 5 and the wait's share |
| `CloseTurn::Reads` (`session_drive.rs`), `CloseWait::PeerEnd`'s meaning at the link | the matches above |

Estimate: 130 to 260 B per image. The client is at the top (its own close lingers and looks); the
api and the peer are at the bottom (they close side by side). This is not the whole 683 / 609 /
555 B: the rest is writing what is owed without blocking (`close_turn`'s write, its due and its
fault), which is the ring's work and stays (`links-map.md` 4.2). RAM: the 16 B scratch leaves the
close's frame. The off image adds nothing, and an image with the capability adds one bool per
stream link.

Builds with the capability on keep every byte above, plus the bool and its store at the shape.

### 5.4 The tests

The policy on, the drain as it is: every close test of `stream_link.rs` that reads or lingers
(`a_close_reads_its_peer_to_its_end_before_it_lets_go`,
`a_close_whose_peer_never_ends_lets_go_at_its_linger`,
`a_close_reads_a_slow_peer_to_its_end_past_the_keep_alive_interval`,
`an_ended_link_waits_for_its_peers_end_for_its_linger`,
`a_close_over_a_stream_that_resets_nothing_lets_go_with_its_peer_unread`) and
`wz-runtime-posix`'s test of a delayed peer that reads every byte run unchanged in the form with
`close-drain`. They move to a leg of `nondefault_test_legs.toml` under that feature. Each gets a
twin, `..._with_the_drain` where its name says nothing of the policy, so the same check stands in
the form with the capability and the policy on.

The policy off, zenoh-pico's order, in the default form. Each test names the line whose change
turns it red:

- `a_close_without_the_drain_writes_what_it_owes_then_ends_its_stream_and_reads_nothing`: a
  scripted stream with the peer's input pending records its calls. The close writes the owed
  bytes, shuts the sending half once, and ends with `LostCause::PeerClosed` in the turn that wrote
  all. It makes no `try_read` and no `wait_readable`, and the clock took no linger. Red when
  `close_turn` reads, lingers or waits past `owes` without `drains()`.
- `a_close_without_the_drain_waits_for_room_for_what_it_owes`: the stream takes nothing for two
  turns, then takes all. The close waits for room on the close's clock, writes all, then ends. Red
  when the off form drops what is owed, the difference from zenoh-pico's blocking send.
- `a_close_without_the_drain_over_a_stream_that_delivers_in_the_link_owes_until_delivered`:
  `delivered()` answers false twice. The close owes and does not end until it answers true. Red
  when the QUIC check is tied to the policy.
- `a_close_with_the_drain_off_at_open_is_zenoh_picos_in_a_build_that_carries_it`: the capability
  on, the policy off at the shape (`close_drains = false`). The link closes as in the first test.
  Red when the capability alone turns the drain on.
- `wz-runtime-posix`: `a_close_without_the_drain_lets_go_once_written`, over a socket pair whose
  peer reads nothing until the close returns. The close returns before the peer's delay, and the
  peer reads every byte then the end of the stream. Red when the off form waits for the peer.
- `wz-session-core` `policy`: the existing
  `a_capabilitys_policy_admits_on_only_where_the_build_carries_it` gains its `carries-close-drain`
  leg. `wz-capi-pico` `session`: a session whose policy is on is shaped with
  `close_drains = true`, and one whose policy is off with `false`. A build without the capability
  is refused `on` by key path.

### 5.5 Where it is declared

- `deploy/wz-config.toml`: `[[capability]] close-drain` (`WZ_CAP_CLOSE_DRAIN`, default off,
  `upstream_off = ["zenoh-pico"]`, `abis = ["core", "pico"]`) and `[[policy]] close-drain`
  (bool, `WZ_POLICY_CLOSE_DRAIN`, default off, scope session, binding open, wire visible,
  `original_default` zenoh on, zenoh-c on, zenoh-pico off). Then
  `python3 scripts/lib/wz_config.py --write`.
- Features: `wz-runtime-coop/close-drain`, `wz-session-core/carries-close-drain`, chained
  through `wz-capi-coop` and `wz-capi-pico` as `close-tells-peers` is. `wz`, `wz-capi-c`
  and `wz-runtime-posix`'s drain test turn it on where they reach the cooperative runtime.
- The limit `WZ_LIMIT_LINK_CLOSE_LINGER_US` is read only by the drain, so its binding names the
  capability.
- The register row `close-P1` (`deploy/size-steps/register/close-P1.toml`).

Overlap: `links-map.md` 4.2 (TX, the room's ask) owns `close_turn`'s write and stays apart. RXU
and WW-ROW touch the receive, not `try_read`'s close caller.

## 6. close-W1: one body closes a link with a Close

A link was closed with a Close by two bodies, one calling the other, and each of its callers sent the
batches still open before it called: a link's end walked its conduits twice, once in
`tell_link_end` or `send_close_with_reason` and once in the write of the Close. `close_and_take_down`
wrote the same steps out a third time.

`SessionLinkActions::close_here` is the one body, and `ClosedBy` names who closes. The order is the
Close's own: the cause is noted, the send gate is shut, the open batches leave, the Close goes behind
them. The gate is shut before the walk, so the one walk finds every frame a sender opened. Who closes
decides what differs: the machine's step and the answer to a peer's Close wait for no conduit a sender
holds, and a session taken down at once has its Close overtake what the link holds.

The Close and the last open frame stay two writes. In one batch zenoh-pico's receiver reads the Close
as another message of the Frame and refuses the unit (`vendor/zenoh-pico/src/transport/unicast/rx.c` @
`while (_z_zbuf_len(msg->_payload) > 0) {`), and an ordinary close has no frame open.
