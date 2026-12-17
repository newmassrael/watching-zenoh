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
is replaced by it. Its steps are section 6.

## 6. WW-ROW on main's image, and its steps

Read on main at `cc803f479b` (WW-L landed), the size ledger's explain of the three cases
(api / client / peer):

| body | B |
|---|---:|
| `StreamFlow::receive` (the one flow, with the take's closure inlined into it) | 4,352 / 3,284 / 4,299 |
| `Session::place_link_session` | 2,887 / 1,956 / 2,513 |
| `LinkRx::take_held`, `LinkRx::serve` | 1,381 / 1,224 / 1,224 |
| `LinkSession::init_in`, `due_ms` | 531 / 544 / 539 |
| `link_cells` | 386 / 360 / 360 |
| `FaceSite` | 494 / 56 / 0 |

The closure through `OnUnit` has no body of its own on main: with one flow the take's closure is
inlined into the receive, which is what WW-U's own part would have deleted.

The placing's bytes, read by line (api): the pump written in its place 278
(`transport/state.rs` 1097), the actions and their halves written in the row's room 260 + 175
(`session_actions.rs` 4394, 4180), the send place filled 187 (`faces.rs` 782), the session's
parameters copied 101 (`direct.rs` 13965), the record's handle 82 (`direct.rs` 14096). It writes
a link once for each layer that keeps it: the pump (`LinkSession`: its runtime, its link, its
actions, its clock and its machine), the actions in the row's room, the parts in the send place, and
the handle in the session's record.

| step | what it changes | deletes | target api |
|---|---|---|---:|
| R1 | the pump keeps its link and its machine: the actions are the ones its machine's binding holds, the clock theirs, the runtime's next timer the context a step is handed | `LinkSession`'s `runtime`, `actions`, `clock` | -100 to -300 |
| R2 | the read column holds the session and its transport as the row's record (`LinkRecord`): the loop's runtime and its iteration cap stay with `SessionPump`, which only a driver that runs a loop holds | `SessionPump` in the direct engine, and in each row its runtime, its count of iterations and its cap (4 words of RAM) | -50 to -150 |
| R3 | the face's link written in the row's place and not a cell of the session's table: the row is chosen before the link is opened | the link's cell, `CellOwner`/`CellRef` of a face's link, `RowCell` | -150 to -400 (6.1) |
| R4 | the send half a field of the record under the row's send lock, not parts lent through a place | `FaceSite`'s lend of the parts (with WW-R2's change of it) | -500 to -900 |
| R5 | withdrawn: the session's record names the row by its place in the table it already walks | none | none |

Sum -800 to -1,750 B api, R5 withdrawn.

R5 is withdrawn on a measurement. Naming the row by its place is the form
`e2d-face-site-steps.md` 8.2 built first and measured in 8.7: each read by place checks the place
against the rows' count, reads the row's made mark and multiplies by the row's stride, about 35 B
inlined at 46 reads in api, so that step stood at +509 B api by place and at -388 B with the one
handle on the row (`3e925ea266`), nostd +1,203 against +31. `DirectPlaced` keeps that handle
(`faces.rs` @ `pub struct PlacedLink<R: SiteRow> {`). A record that needs no handle is one that lies
in its row, so a walk of the rows hands it the row: that joins the faces' records, kept under the
session's lock, to the rows' fields, kept apart from it, and is read again once R4 has cleared
`FaceSite`'s lend, not as a step of this table.

R4 and the read's lane (`read-life-by-events.md`, L7b and W2) divide `FaceSite` (`faces.rs` @
`pub struct FaceSite<K: LockKind, P: WireParts> {`) by its two halves. The lock and the word beside
it are the read's: the next change's bits (`NEXT_CLOSE`, `NEXT_EMPTY`, `NEXT_TELL`) and the doors
that leave and carry them (`tell_reader_or_next`, `know_reader`, `empty_or_next`, `carry_next`,
the fence pair of `leave` and `after_let_go`), with what L7b adds to them, keep their signatures
through R4, and R4 writes none of their bodies. What the lock guards is R4's: `Placed` and
`FaceHeld`'s lend of `DirectParts` (`gather`, `parts_mut`, `parts_in`), the doors that answer it
(`hold`, `fill`, `take`, `lend`, `try_lend`, `hold_send`, `try_hold_send`, `SiteSend::tx`),
`RowSite`'s doors over them (`row_site.rs`), `LinkCells` and `WireParts::link`. After R4 a hold of
the place answers the row's `RowSend`, a field of the row, link's or group's, written under the lock
with no lend. The lend's `Send` bounds keep a counted cell's handles inside the parts; R4 first reads
which the parts still hold once R3 put the link in the row's room (`LinkCells::facts`), and the hold
answers the field only when none is a counted cell's. The reader the place keeps while it holds no
link (`Placed::Gone`) stays in the room the absent send half leaves, under the same compile-time
assertion (`KEEPS_READER_IN_PLACE`), so the read's doors find it where they do now; `SiteFacts`
stays beside the place as it is. R4 begins once L7b is on main: L7b rewrites the holds the read takes
of the place (`PlaceTurn`, `Session::send_answers_owed`, `SendHeld`'s drop) over `hold_send_under`.
W2 changes the read's wait and its look, not the place, and runs beside R4. `LinkRx::stepped` outlives R2: it lends the face's Router to a step
(`reassembly-router`), and where the Router is not lent (api) it is inlined and has no body. Each step lands as it is built, its measured change in the register.
Every step keeps the tests that read a link's life, its receive and its close green. R1 changes
`wz-runtime-coop` and the direct engine's making of a pump; it comes first because each later step
writes the record R1 leaves.

### 6.1 R3: the link written in the row's place

**Now.** A stack opens a link into a cell it claims of the cells the session lends it
(`ip_stack::heap_link`, `CellClaim::made`; `IpLinks::open_with`, `PlacesStream::place` for the
stacks that wrap one) and hands back `OpenedLink`: the cell's one owner (`sink`, a `CellOwner`)
and a reference on it that counts nothing (`pump`). The direct engine keeps the owner in a
`RowCell` beside the row's gate, carried into the send part (`PartsMade::held`,
`LinkCells::_held`); the record and the face's facts read the link through `CellRef`s, which a
debug build checks against the cell's head. The link lies in one place and is owned from another.

**The contract (R3a).** A stack names the value a place holds, `SessionLinks::Body`: the link
itself for a closed set (`IpLink`), the owner of its heap cell for a stack whose links are of more
than one type. Every open is handed the place, `&mut MaybeUninit<Self::Body>`:
`open_acceptor`, `open_initiator`, `begin_initiator`, `PendingDial::poll`,
`LinkListener::accept`. `Ok` means the place is written and answers the pump, a reference on it
that counts nothing; an error or `None` leaves the place as it was. `OpenedLink` loses its
`sink`: the owner of the place drops the body, after every reference on it. The stacks claim no
cell: `heap_link`, `placed_behind_tables`, the `cells` of `PlacesStream::place`,
`SessionLinks::lend_cells` and `LINK_CELL_BYTES` go from the link's path. A holder that is not a
row (an owned session, a held one, a test) places the body in a cell of its own; `link_cells`
stays for it and for the ports and groups, which keep their cells.

**The row (R3b).** The direct engine's row holds `MaybeUninit<L::Body>`; whoever holds the
link owns it there (the face's record from the dial or the accept, then the placed parts) and
drops it in place. A dial's row is known when the dial begins (the face's record holds the dial), so the
place is the row's from `begin_initiator` on, and a dial that fails gives it back at once. A
listener's link is taken as zenoh-pico's is (`_zp_unicast_accept_task_fn`, `accept.c` 65): into
the row the face table gives, or, with no row free, into a place of the read's frame and closed
there, as pico closes `con_socket`. Deleted: `PartsMade::held`, `LinkCells::_held`, the row's use
of `RowCell` (an owned session keeps it, as it keeps its link in a cell of its own), the face
link's `CellOwner` (the record and the facts read the row's place by references that
count nothing, made over the place with no cell head), and the link cells of the session's arena
(`LINK_CELL_BYTES` of each row's link).

**One place a row, and the link before it.** The row has one place for a link's body, so a dial
or an accept writes it only once the parts of the row's last link went. On one thread they go
as the link ends, so the place is free at once. Where another thread's send may hold the face's
send place (`threads`), the parts go when that holder lets go, and one word of the row says
whether they went (`actions_placed`). The look runs under the session's lock, so where that word
says they are held it takes the place by a try. A try that finds the place free lets the last
parts go there, and the dial begins. A try that finds it held leaves the place's tell
(`NEXT_TELL`, kept in the room the parts leave, step L5 of `l3-W1`) and the life owes its dial:
the holder wakes the row's reader as it lets go, and the look that wake brings begins the owed
dial (`Session::dial_left`). A dial is begun only with the place free, so one under way never
answers into a held place; the owed dial is the one state a held place leaves, and no second path
is made for the dial. zenoh-pico runs one thread and never meets this case. RAM does not grow: a
row holds one body. A test holds the wake to its order: a holder takes the place, the dial is not
begun and the read returns, the holder lets go, and the look that follows begins the dial once.

**A new face never waits.** A face taken off a port, or dialled beside the dial role's, is given
the face table's first free place whose row's place is free (`Session::row_for`): a row whose
last link's parts a send still holds is not a free place yet, and is passed over unless the try
lets them go. A row that owes the parts of a joined link it lost (`Left::JoinedOwed`, step L7a of
`l3-W1`) is such a row too: one guard (`Session::room_takes_link`) pays them first by a try of
the joined face's place, for a dial's begin and a taken link's row alike, so the handshake's
placing never meets owed parts and keeps no wait of its own. With every free row held, the link is refused as one past `max_faces` is, the
answer it would have had had it come before the last link went: the connection is taken into a
place of the read's frame and closed there. A dial beside the dial role's is refused the same
way, so nothing keeps its endpoint's name to begin it later. Tests hold both cases: with one row,
held, the connection is closed and the row takes the next once let go of; with two, the held row
is passed over and the second takes the link.

**Bytes (api, explain 2026-12-17).** The link cell's bodies, `link_cells::lent_head` 243,
`let_go` 166, `heap_head` 120, `hold` 116, `release` 90 and `give_back` 31, stay: the ports'
and the groups' cells call them. What goes is the link's own use of them, inlined where a link is
opened, placed and let go of, and the head every link's cell carries. Estimate -150 to -400 B api,
below the -300 to -600 of the table above; RAM: each link's cell head (its flag and its count) and
the arena's table of link cells, against the body each row now holds whole.
