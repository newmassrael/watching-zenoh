# WW-U and WW-ROW: the read of a unit and the link's row, read by bytes

Status: design, 2026-12-17, lane `link-slots`. Steps **WW-U** and **WW-ROW** of the register
(`deploy/size-steps/register/`), first written in `docs/size/win-design/win-wire.md` 5.1 and 5.2.
This note is what the replacement rule asks before a step is built: zenoh-pico's read by function
with its bytes, wz's bodies a step deletes with theirs, and a target a case.

## 1. The reading

The size ledger's explain and frames reports of three cases, read 2026-12-17: pico-api-coop-nostd
(library `a1aca80ae283`), pico-client-coop-nostd (`080bcf260e35`) and pico-peer-coop
(`9edffb99834b`), zenoh-pico at `6a881c21dad1`. The wz images are of main before WW-L: the
datagram link is still `DatagramFlow`. A body's parts are the calls inlined into it, read from the
frames report (DWARF inlined subroutines), each counted once. Numbers are api / client / peer.

## 2. zenoh-pico's read of a unit

| function | source | B |
|---|---|---:|
| `_zp_unicast_read` | `src/transport/unicast/read.c` 117 | 285 / 285 / 285 |
| `_z_unicast_client_read` | `read.c` 82 | 264 / 264 / 264 |
| `_z_unicast_process_messages` | `read.c` 40 | 334 / 334 / 334 |
| `_z_unicast_recv_t_msg` | `src/transport/unicast/rx.c` 32 | 377 / 377 / 377 |
| `_z_link_recv_t_msg` | `src/transport/common/rx.c` 73 | 290 / 290 / 290 |
| `_z_link_recv_t_msg_cap_flow_stream`, `_datagram` | `common/rx.c` 35, 64 | 234 / 234 / 234 |
| `_z_link_recv_zbuf`, `_z_link_socket_recv_zbuf`, `_z_link_recv_exact_zbuf` | `src/link/link.c` | 124 / 124 / 124 |
| `_z_unicast_update_rx_buffer` | `rx.c` | 181 / 181 / 181 |
| sum: from the socket to a decoded unit | | 2,089 |

The read is one call chain with no callback: `_zp_unicast_read` fills the transport's buffer by
the link's flow (`switch (ztu->_common._link->_cap._flow)`), decodes, and calls
`_z_unicast_handle_transport_message` (191 B, the dispatch, counted with the session's receive and
not here). A failed read returns its error to the read task, which closes the transport there.

## 3. wz's read of a unit

| body | parts | B |
|---|---|---:|
| `LinkRx::take_held` (`FaceRx`) | the pump's take: `take_input` 169 / 121 / 121 (the lend 34, the units' flag 34), the link's loss `lose` 365 / 249 / 249 (`dispatch_link_lost` 338), `lost` 86 / 59 / 59 | 731 / 569 / 569 |
| `LinkRx::serve` (`FaceRx`) | the session's timers `service_due`: `service_within` 299, `open_step` 141, `on_time` 112 | 589 / 596 / 596 |
| the take's closure through `OnUnit` | the session's receive `datagram_in` 1,626 / 1,532 / 1,551; the link's asks `keep` 29, `runs_on` 25, `resumes_datagram` 18, `read_on` 14; its own code about 108 | 1,844 / 1,736 / 1,755 |
| `StreamFlow::receive` | own 587; `leave` 194, `bytes_watched` 192 and 153 (two copies), `room_end` 123, `front_of` 109 | 1,888 / 1,124 / 1,923 |
| `DatagramFlow::recv_copied` | deleted by WW-L | 712 / 544 / 734 |

From the socket to a unit handed over, without the session's receive and the timers: 3,549 B api
against zenoh-pico's 2,089.

## 4. WW-U: what a pulled receive deletes

win-wire 5.1 named the take and serve bodies of `LinkRx` among WW-U's deletes. The reading says
their bytes are the take's loss path (`lose`, 365 B) and the session's timers (`service_due`,
569 B), which any form of the take keeps: deleting the two names inlines their bodies and moves the
bytes. What a pulled receive deletes:

| part | B api |
|---|---:|
| the closure's own code (its frame, the captures it reloads, the thin call) | about 108 |
| the lend's call in the take | 34 |
| the units' flag (`takes_units`) and `runs_on`, `read_on`: the walk already goes on unit by unit while the next lies whole (`FaceRx::holds_whole_unit`), so the receive's own loop over batches (`Asked::ReadOn`) goes | about 73 |
| kept: `keep` and `resumes_datagram` become the verdict the read hands back with the unit | 0 |

Target: api -150 to -250 B, client and peer -150 to -230 B, in the read-turn and transport
families. The register's first estimate (-500 to -1,500 B) counted the two `LinkRx` bodies as
deleted and is replaced by this one.

**The form.** `SessionDatagramLink` answers the unit it holds as a borrow,
`fn hold(&self) -> Option<Self::Held<'_>>` with `type Held<'a>: Deref<Target = [u8]>`, the
borrow of the receive buffer inside it, and is handed it back with the read's verdict,
`fn let_go(&self, held: Self::Held<'_>, kept: bool)`. The take dispatches the unit in its own
frame. A socket that lends a datagram where it queued it (`DatagramSocket::lend_recv`: lwIP, the
lane sockets) answers the head of its queue and takes it off at the let-go, which changes that
trait's five implementors as well. Deleted: `OnUnit`, `SessionDatagramLink::lend` and
`recv_with`, `Asked::ReadOn` and `read_on`, `EventSink::takes_units`.

**Folded into WW-ROW.** The borrow the pulled receive hands back passes the layers WW-ROW deletes
(the link's cell and its handle, the pump in the read column): built first, it would be written
through them and written again when they go. WW-U is carried by WW-ROW, whose take of the row's
record is the pulled receive, and its target is added to WW-ROW's.

## 5. WW-ROW: the link's row

| body | parts | B |
|---|---|---:|
| `Session::place_link_session` | `place_wire` 1,406 (`build_wire` 1,096, of it `place_actions` 800), `fill` 226 (the send place, `FaceSite::fill_held` 219), `link_params` 195, `link_tables` 72, `placing` 67 | 2,786 / 2,034 / 2,543 |
| `LinkSession::init_in`, `due_ms` | the pump's own handles and its deadline | 531 / 544 / 539 |
| `link_cells` | `lent_head` 123, `let_go` 83, `heap_head` 60, `hold` 58, `release` 45, `give_back` 17 | 386 / 360 / 360 |
| `FaceSite` | `carry_late` 187, `hold_send` 102, `let_go_called` 58, `taken_if_free_called` 55, `taken_called` 42, `carry_after` 28, `look_after_let_go` 22 | 494 / 56 / 0 |

zenoh-pico places a peer in `_z_new_peer` (566 / 311 / 311), `_z_unicast_transport_create`
(616 / 469 / 469) and `_z_transport_peer_unicast_add` (992 / 326 / 326): 2,174 / 1,106 / 1,106 B,
one record written once. The four rows above are 4,197 / 2,994 / 3,442 B. WW-ROW writes the link's
record once and deletes the pump's handles, the cell and `FaceSite`'s lend; the session's actions
(`place_actions`) stay. Target of the row alone: api -2,000 to -2,700 B, client -1,000 to
-1,500 B, peer -1,400 to -2,000 B, over the peers, read-turn and links families; with WW-U's pulled
receive folded in, api -2,150 to -2,950 B. The register's first estimate (-2,500 to -4,500 B api)
is replaced by it. Its steps are written on main's image after WW-L.
