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
| R4 | the send half a field of the record under the row's send lock, not parts lent through a place | `FaceSite`'s lend of the parts (with WW-R2's change of it) | -370 to -580 (6.2) |
| R5 | withdrawn: the session's record names the row by its place in the table it already walks | none | none |

Sum -670 to -1,430 B api: R5 withdrawn, R4 as read in 6.2. `LinkRx::stepped` outlives R2: it lends the face's Router to a step
(`reassembly-router`), and where the Router is not lent (api) it is inlined and has no body. Each step lands as it is built, its measured change in the register.
Every step keeps the tests that read a link's life, its receive and its close green. R1 changes
`wz-runtime-coop` and the direct engine's making of a pump; it comes first because each later step
writes the record R1 leaves.

R5 is withdrawn on a measurement. Naming the row by its place is the form
`face-site-out-of-session-record.md` 8.2 built first and measured in 8.7: each read by place checks the place
against the rows' count, reads the row's made mark and multiplies by the row's stride, about 35 B
inlined at 46 reads in api, so that step stood at +509 B api by place and at -388 B with the one
handle on the row (`3e925ea266`), nostd +1,203 against +31. `DirectPlaced` keeps that handle
(`faces.rs` @ `pub struct PlacedLink<R: SiteRow> {`). A record that needs no handle is one that lies
in its row, so a walk of the rows hands it the row: that joins the faces' records, kept under the
session's lock, to the rows' fields, kept apart from it, and is read again once R4 has cleared
`FaceSite`'s lend, not as a step of this table.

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

### 6.2 R4: the send half under the row's lock

**The reading.** The size ledger's explain of pico-api-coop-nostd dated 2026-12-17 (library
sha256 `34e178c1676f`) and of pico-client-coop-nostd dated 2026-12-14 (`242e3ee2a243`, before
R3), zenoh-pico at `6a881c21dad1`. A body's bytes are its symbol's, its inlined callees counted in
it; numbers are api / client. A client body with no symbol of its own is inlined into its callers
and is **M**, read at R4's first measurement.

**zenoh-pico's send half** (`src/transport/common/tx.c`). The send half is fields of the session's
one transport, `_z_transport_common_t` (`transport.h` 168 to 185: `_link`, `_wbuf`,
`_sn_tx_reliable`, `_transmitted`, `_mutex_tx`, `_batch_state`, `_batch_count`), reached by the
pointer the caller holds and held by `_mutex_tx`:

| line | what it does | B |
|---|---|---:|
| `_z_send_n_msg` @ `ret = _z_transport_tx_send_n_msg(ztc, z_msg, reliability, cong_ctrl, NULL);` | a client's send: the transport a field of the session (`zn->_tp._transport._unicast._common`) | 397 (tx.c 327) / 459 |
| @ `_z_transport_peer_mutex_lock(ztc);` | a peer's send: the peers' list held while one write goes to each | 70 of the 397 / none |
| `_z_transport_tx_send_n_msg` @ `ret = _z_transport_tx_mutex_lock(ztc, cong_ctrl == Z_CONGESTION_CONTROL_BLOCK);`, @ `_z_transport_tx_mutex_unlock(ztc);` | the hold of the send half, taken or tried by congestion control, and its let go (`transport.h` 330 to 338, inlined) | 132 of 1,365 / 0: one thread, the lock is `_ZP_UNUSED` |
| @ `ret = _z_transport_tx_send_n_msg_inner(ztc, n_msg, reliability, peers);` | the write on the fields, with no lend | 1,233 / inlined into `_z_send_n_msg` |
| `_z_send_n_batch` @ `ret = _z_transport_tx_flush_buffer(ztc, peers);` | the batch flushed under the same hold | 514 (transport.h 125) / 260 |
| `_z_transport_tx_send_t_msg` @ `_z_transport_tx_mutex_lock(ztc, true);` | a transport message (keep-alive, close) under the same hold | 440 (transport.h 61) / 408 |
| `_z_mutex_lock`, `_z_mutex_try_lock`, `_z_mutex_unlock` (`src/system/unix/system.c`) | the platform's lock | 75 / none |

zenoh-pico's holds of its send half: 132 + 70 + 125 + 61 + 75 = 463 B api, 0 client. Nothing is
lent and nothing carried: a send writes the fields under the mutex.

**wz's.** The face's place (`FaceSite`) holds the send half as a value (`InPlace::Parts`, a
`FaceHeld<DirectParts>`: `RowSend` and `LinkCells`), and every reach of it is a lend:

| body | what it does | B | R4 |
|---|---|---:|---|
| `PlacedLink::lend_link` | a view's act on the link: a try of the place, `FaceHeld`'s `Send` lend, `WireParts::link`'s `LentLink`, the written mark told | 275 / **M** | the try answers the row's send half by reference; the nested lend, `LentLink` and the `Lend<Option<()>>` folding go: about -120 **R** |
| `lend_on`, `LendInto::on`, `ActOn<SiteWire>::on` (two) | the `OnLink` objects a lend runs the caller's act through | 65 + 44 + 30 + 11 = 150 / **M** | go: the caller acts on the field under the hold: -100 to -150 **R**, less what the act inlines back |
| `FaceSite::fill_held`, in `Session::place_link_session` | the parts gathered (`FaceHeld::gather`, `PartsMade`, the `OnThisThread` carry) and put in the place | 219 (section 5) / **M** | the fields written where they lie: -80 to -150 **R** |
| `close_held::<DirectParts>` | a close left to the place (`NEXT_CLOSE`) made through `LentLink::close` | 148 / 135 | the carry is the read's; the close reads the field: -30 to -60 **R** |
| `SiteSend::drop` | the written mark told, the change carried, the let go | 172 / 71 | `parts_in` goes: -20 **R** |
| `FaceSite::hold_send` | the hold, the change carried, whether the place holds parts (`parts_in`) | 102 / 56 | that becomes the row's mark: -10 to -20 **R** |
| `wake_reader::<DirectParts>` | the reader, from `LinkCells::reader` or `InPlace::Gone` | 24 / **M** | one place for it: -10 **R** |
| the drop of `Option<FaceHeld<DirectParts>>` | the session, then `PlacedActions` | inlined / 171 | kept: the row's fields drop in that order |
| `open`, `dial_besides`, `refuse_unplaced` | R3b's growth over its base (`WW-ROW-R3b`): the link opened into the row's place, a dial beside the dial role's begun into its row, and a taken link with no row closed in the read's frame | +968, +439, +475 api / **M** | read again with the parts' fill gone, each body's growth a body R4 is to take back: **M** |
| `carry_late` 187, `let_go_called` 58, `taken_if_free_called` 55, `taken_called` 42, `carry_after` 28, `look_after_let_go` 22 | the place's lock and its next change | 392 / inlined | the read's, kept by R4 |

**Targets.** api -370 to -580 B, the sum of the R4 column. client -100 to -250 B: its three
bodies above lose their lend's share (-60 to -100 **R**), and the lend and the fill inlined into
its callers are **M**. The table's first figure (-500 to -900) read the whole of `FaceSite` as
R4's; 392 B api of it is the read's half, which zenoh-pico's 463 B of holds is to be set against,
with the holds' own bodies, in the read's lane. RAM does not grow (below). R3b grew api by 2,288 B
(`deploy/size-steps/register/WW-ROW-R3b.toml`), 1,882 B of it in the three bodies above: the
replacement is judged on the whole row once R4 is built, those three included, and is not split
into a diet of its own.

**The counted handle.** Read on the parts as R3 leaves them (`direct.rs` @ `struct LinkCells<`):

- `RowSend`'s session reaches its actions by `CoopActions`, a reference that counts nothing
  (`direct.rs` @ `struct RowRoom<V>`).
- `LinkCells::facts` is a `CellRef` (`link_cells.rs` @ `pub struct CellRef<`): `Copy`, a pointer
  in a release build, a debug build's generation beside it; made as `PlacedWire::facts`, "a
  reference on the link that counts nothing" (`transport/state.rs` @ `pub facts: HandleOn<`).
- `LinkCells::_placed` (`PlacedActions`) owns the session in the row's room and the link
  (`RowLink`: the gate's place and `PlacedBody`, a pointer that owns the body where it lies). An
  owner, not a count: its drop, after the session and with no send holding the place, is the one
  order the parts keep.
- `LinkCells::reader` is a `Waker`.

So the parts of the images R4 is judged on (`IpLinks`, whose links take no cell:
`LINKS_TAKE_CELLS` false) hold no counted handle. A stack whose links take cells (stream, QUIC,
unixpipe, DTLS) keeps the counted handles inside the link's body, which the parts reach only through
`PlacedActions`' owner and never lend: `WireParts::link` hands out the session and the facts by
reference. The `Send` bounds of `FaceHeld::lend` therefore keep nothing a hold of the lock does
not keep, and R4 deletes the lend; the drop order becomes the order of the row's fields.

**RAM.** Two fields of the parts name what the row knows: `PlacedActions::row`, the row the parts
lie in (a word), and `LinkCells::facts`, a reference on the link `PlacedActions::link` owns (two
words, `dyn`). As fields of the row neither is needed: up to three words a row less where the build
reaches both from the row, none more. The reader kept with no link stays in the room the absent
send half leaves (`KEEPS_READER_IN_PLACE`).

**Deletes.** `InPlace::Parts` as the parts' wrapper and `parts_in`; `FaceHeld` and its `Send`
contract (`gather`, `gathered`, `lend`, `parts_mut`; `FaceParts`' unsafe impl on `DirectParts`
and its safety comment); `DirectParts`, `LinkCells` and `PartsMade`; `WireParts::link` and
`LentLink`; the lend's objects (`OnLink`, `LendInto`, `ActOn`) and `lend_on`; the uses of
`OnThisThread` that carry the parts or a lend of them; `RowSite::fill_under` and
`RowSite::try_lend_under`, and the lend form of `FaceSite`'s `hold`, `fill`, `take`, `lend`,
`try_lend`, `hold_send`, `try_hold_send` and `SiteSend::tx`, each becoming a hold that answers
the row's send half.

**Completion proof.** Read from `size-verdict` and from size-explain of `47f3dcb01f` (api and
client; pdef is no case of the explain and ship has no explain path). The cases are nostd
(pico-client-coop-nostd), pdef (pico-default), api (pico-api-coop-nostd) and ship (the all-doors
DLL); a body inlined into another has no symbol of its own and is read by its lines where the
explain names them.

| | nostd | pdef | api | ship |
|---|---:|---:|---:|---:|
| (a) deleted so far: `FaceHeld` (R4-1), `lend_row_link` and the `OnLink` objects (`TurnOn`, `LendInto`, `ActOn`, `WriteOn`) and their vtables (R4-2) | 151 | 44 + **M** | 271 + 169 + 128 | not measured |
| (b) the path that replaced them: the try of the place answered as a value (`FaceSite::try_hold_send`, out of line only where another thread may hold the place), the acts read under it where they are made | 177, inlined into `batch_door` | **M** | 134 + 112 + 88 + 77 + 51, less what R4-2's second commit folded back | not measured |
| (a) deleted by R4-3's facts step: `LinkCells::facts`, `PlacedWire::facts` and the table the place read the link through (`LinkReadiness`'s vtable, `fact_owes_write_if_free` 67 and `fact_write_owed_now` 170 as its entries) | 237 + 40 | **M** | 237 + 48, and the callers that loaded the table | not measured |
| (b) its path: `RowLink::facts`, the link's own answer read where it is asked (`batch_door` +170, `told_owes` kept out of line) | 261 | **M** | see the total | not measured |
| so far, R4-1 (`size-verdict` against `5fba0f26e4`), R4-2 (against `28db018d96`), R4-3's fill (against `120e3a19ce`) and its facts step (against `5805ec3d65`) | +0 +16 +0 -24 = -8 | not comparable: base and head built by different tools | +32 -232 +0 -768 = -968 | not measured |
| R4-4's first commit: the link's facts read with nothing of the session's between the pump and its link (`LinkCalls::gate`, `gated_link` gone, `cc8785fd73`, against `b1da38775d`) | not comparable: base and head built by different tools | **M** | +0: the compiler had folded the gate | not measured |
| (b) R4-4's experiment: the parts' drop finds its row through the session's room (`RowSession::of_actions`, `DirectFace::of_session`) and `PlacedActions::row` goes (`e4f4b78cfa`, against `cc8785fd73`) | -16 | **M** | +80: `group_life` +39, `drop_link` +20, the row's drop glue +17, `init_at` +14 | not measured |
| (a) left for R4-3: the parts' fill made where the place keeps them (`PartsMade`, `DirectParts::holding`, inlined into `Session::place_link_session`) | 0 | **M** | 0: built at `a69e3787ef` and measured 0 in api and nostd, the compiler had folded the carrier already | not measured |
| (a) left for R4-3: the parts' drop (`drop_glue::<InPlace<DirectParts>>`, 193 B client): `PlacedActions`' share at `direct.rs` 4608 to 4633 | 50 | **M** | **M** | not measured |
| (a) left for R4-3: `LentLink` and `WireParts::link` read in `close_held` (`faces.rs` 651 to 657, 1317 to 1328) | about 40 of 132 | **M** | about 40 of 178 | not measured |

What stays in any form of the row and is not counted as deleted: the session's and the link's
drop inside the parts' drop (the other 143 B client), `close_held`'s close, `SiteSend`'s let go
(71 / 172 / 172) and the holds, which R4-3 rewrites to read the row's fields; the read lane's
bodies (`carry_late` 366 and the lock's doors).

**The target read again.** R4's -370 to -580 B api read the lend's half by body before R4-2 was
built; R4-2 took 568 B out of api and its path cost 336 of them back, as the acts now read the
link where they are made. R4-3 was read as -170 to -240 B api (the fill -80 to -150, the parts'
drop about -50, `LentLink`'s reads about -40) and -3 words of RAM a row (`PlacedActions::row`,
`LinkCells::facts`); its first experiment, the fill written in place (`a69e3787ef`), measured 0
in api and nostd, so the fill's share is 0 and R4-3 is left -90 B api at most, the parts' drop
and `LentLink`'s reads, with the RAM. Read so, the target of the finished R4 is -200 to -290 B
api, the fill having been folded by the compiler before R4 wrote it in place, and R4 goes on for
the RAM, which a row of an MCU build pays per face. Its finish is judged on nostd `<= 0`, -3 words
of RAM a row and api below the base R4 began on. The facts step then measured past that reading
(`f349ab1a95`, `62ff1a0634`): api -768, nostd -24, -2 words a row. The place read its link
through `LinkReadiness`' table, which the compiler could not see through, so each entry stayed a
body of its own and each caller a call through the table; read off the link the row holds, the
link's own answer is called where it is asked, and `told_owes` keeps the one teller's copy. The
word left is `PlacedActions::row`: the parts drop where they lie under the place's hold, in
`FaceSite`'s bodies, which hold the site and not the row, and a row reached back from its
field's reference is outside what that reference may reach (the interpreter's lane, Vmiri). The
reasoning the earlier range rested on: the read of each act where it is made is
the cost a send pays once in zenoh-pico too (`_z_transport_tx_mutex_lock` inlined at each
caller), and the shared lend that saved it was the body R4 set out to delete. (b) - (a) is `<= 0`
for api and, since the facts step, for nostd; pdef and ship are unread.

**R4 closed on the word.** The third word, `PlacedActions::row`, stays. R4-4 measured the drop
without it (`e4f4b78cfa`): the parts drop under the place's hold, in bodies that hold the site and
not the row, so the row is found again from the session's room, a place reached from the whole row
(no field's reference narrows it), by two offsets. Where the word was one load, each body that
drops the parts now computes those offsets, and a row's drop glue and its making carry them too: api
+80, nostd -16. The word is the drop's place under the hold, kept at 8 bytes a row against +80 B of
code, and R4's finish is read as api -968, nostd -8 and -2 words of RAM a row, nostd `<= 0` and
api below the base R4 began on. The experiment is not landed.

**The accepted link's take.** The accept path's take of a face (`take_face` in `faces_added.rs`,
`take_link` and `accept_links` in `direct.rs`, `next_accepted` in `state.rs`) is folded into
R4, the same seam: `take_face` and `take_link` become one body. The face's slot, its read row,
is taken first, as the lock order asks; then, under one hold of the session, the row is made, the
face pushed, the session placed and its life armed. A refusal takes the face out under that hold
and `take_face` tells its reason itself. A slot exists only once its row is made, so the walk's
hold picks the first free place and makes its row; a face that takes that place between the two
holds sends the take on to the next free place. It deletes `DirectFace::drop_taken` and
`faces_added::Untaken`. Estimate 150 to 300 B api, read on today's bodies: `take_face` 294,
`take_link` 570, `drop_taken` 60. A reference build lies on its own branch (`95dc53e09f`, its
tests `23656cc8e3`), taken by cherry-pick when R4 reaches these bodies.

**With the read's lane.** R4 and the read's lane (`read-life-by-events.md`, L7b and W2) divide `FaceSite` (`faces.rs` @
`pub struct FaceSite<K: LockKind, P: WireParts> {`) by its two halves. The lock and the word beside
it are the read's: the next change's bits (`NEXT_CLOSE`, `NEXT_EMPTY`, `NEXT_TELL`) and the doors
that leave and carry them (`tell_reader_or_next`, `know_reader`, `empty_or_next`, `carry_next`,
the fence pair of `leave` and `after_let_go`), with what L7b adds to them, keep their signatures
through R4, and R4 writes none of their bodies. What the lock guards is R4's: `InPlace` and
`FaceHeld`'s lend of `DirectParts` (`gather`, `parts_mut`, `parts_in`), the doors that answer it
(`hold`, `fill`, `take`, `lend`, `try_lend`, `hold_send`, `try_hold_send`, `SiteSend::tx`),
`RowSite`'s doors over them (`row_site.rs`), `LinkCells` and `WireParts::link`. After R4 a hold of
the place answers the row's `RowSend`, a field of the row, link's or group's, written under the lock
with no lend. The lend's `Send` bounds guard no counted handle any more (the reading
below), so the hold answers the field. The reader the place keeps while it holds no
link (`InPlace::Gone`) stays in the room the absent send half leaves, under the same compile-time
assertion (`KEEPS_READER_IN_PLACE`), so the read's doors find it where they do now; `SiteFacts`
stays beside the place as it is. R4 begins once L7b is on main: L7b rewrites the holds the read takes
of the place (`PlaceTurn`, `Session::send_answers_owed`, `SendHeld`'s drop) over `hold_send_under`.
W2 changes the read's wait and its look, not the place, and runs beside R4.
