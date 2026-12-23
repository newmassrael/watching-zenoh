# win-wire: the wire layers won by job, each by a structure that deletes

Lane `win-wire-1216`. The transport, driver, codec and heap areas of the cooperative images, read job by
job against the reference (zenoh-pico at the size gate's pin) by the per-job bound of
`docs/size/steps/size-steps.md` section 2. A job's bound is the reference's same job; a job the reference
does in another area is bounded by 0 here. Each job over its bound gets a structure: what path is deleted by
name, what one thing replaces it, why the replacement is smaller than the reference's same job by
construction, and which way it moves instructions, system calls and stack a message. Only steps that delete
an old path whole are steps. Every figure is marked: **L** read from the explain reports or a lane's own
document, **R** read from the code by this note (an estimate before a build), **M** a measurement the main
session is asked for.

## 1. The reading

The explain reports of the size ledger (schema 6) of 2026-12-15, reference pin `6a881c21dad1`, for
`pico-api-coop-nostd` and `pico-client-coop-nostd`, read at a tree whose crates are main's at
`2046ddc676` (no commit under `crates/` since). They are on main's area boundary: the engine's link modules
(`engine::{direct, group, faces_added, standing, transport, lease_turn, keep_alive_judge}`) count in the
transport area and its places (`arena`, `image`, `look_up`, `engine::{seat, owners, room_wait, owed,
parked, driven}`) in the driver area (`docs/design/l3-session-owners.md` section 3). The register rows read at
`59a1f16e3d` are on the boundary before that move (transport 40,731 B there, 73,907 B here, api): this note
uses the moved boundary throughout. **L**.

| case | transport | driver | codec | heap | four areas | reference |
|---|---:|---:|---:|---:|---:|---:|
| api | 73,907 / 27,662 | 46,827 / 26,086 | 60,004 / 36,707 | 5,917 / 1,521 | 186,655 | 91,976 |
| client | 24,101 / 13,951 | 18,933 / 16,049 | 33,135 / 35,440 | 2,932 / 1,521 | 79,101 | 66,961 |
| client on use | 23,923 / 13,951 | 18,318 / 16,049 | 33,154 / 35,440 | 3,765 / 1,521 | 79,160 | 66,961 |
| peer | 38,610 / 16,863 | 28,742 / 16,560 | 37,230 / 35,547 | 3,117 / 1,521 | 107,699 | 70,491 |

The api and client rows are the explain reports' sums; the on-use and peer rows are the ledger's rebased
rows (`deploy/size_ledger.json`), with no explain of their own on this boundary yet. The api's gap over the
four areas is 94,679 B: transport and driver 66,986, codec 23,297, heap 4,396.

## 2. The method

The two areas transport and driver are read as one: the boundary between them is a module's, not a job's,
and the reference splits the same job between its transport and its link layer the same way. Each body of the
explain (an out-of-line symbol with what is inlined into it) is given to one job by its name; a reference body
the same way. Where the reference does a job in an area outside these four (its sessions' tables, its
definitions of a message), the job is bounded by 0 here, and where wz does one of its jobs outside, the
reference's bytes for it stay as slack of the area (admin, tasks, text below).

## 3. Transport and driver by job

### 3.1 The api

| job | wz transport | wz driver | wz | reference | over |
|---|---:|---:|---:|---:|---:|
| read | 22,516 | 9,104 | 31,620 | 4,646 | +26,974 |
| group | 12,332 | 9,378 | 21,710 | 11,295 | +10,415 |
| session work the engine moved | 7,696 | 2,686 | 10,382 | 502 | +9,880 |
| peers | 11,061 | 2,880 | 13,941 | 5,447 | +8,494 |
| sockets and link bodies | 195 | 8,143 | 8,338 | 3,380 | +4,958 |
| transmit | 5,544 | 2,649 | 8,193 | 4,278 | +3,915 |
| frames | 5,146 | 420 | 5,566 | 1,799 | +3,767 |
| region | 369 | 1,829 | 2,198 | 0 | +2,198 |
| handshake | 6,041 | 527 | 6,568 | 4,378 | +2,190 |
| scouting | 159 | 1,592 | 1,751 | 25 | +1,726 |
| close | 612 | 914 | 1,526 | 0 | +1,526 |
| unread | 511 | 1,096 | 1,607 | 131 | +1,476 |
| interfaces | 0 | 947 | 947 | 698 | +249 |
| lease | 1,558 | 346 | 1,904 | 1,812 | +92 |
| admin | 0 | 129 | 129 | 1,485 | -1,356 |
| tasks and their sync | 38 | 3,392 | 3,430 | 8,110 | -4,680 |
| text | 129 | 795 | 924 | 5,762 | -4,838 |
| sum | 73,907 | 46,827 | 120,734 | 53,748 | +66,986 |

The jobs over their bound sum to 77,860 B; the three under it leave 10,874 B of slack. The largest bodies of
each job over its bound (api, B, **L**): read `Session::look` 6,491, `Session::pump` 3,959,
`SessionState::look` 3,261, `Session::session_turn` 3,201, `Session::link_wait` 1,973,
`StreamFlow::receive` 1,769; group `TransportState::open_group` 4,928, `Session::group_step` 2,680,
`StepReads::take` 2,603; session work `engine::group::tell_group` 970, `Session::get_on` 734,
`replay::send_change` 494; peers `Session::place_link_session` 2,056, `TransportState::listen_row`
1,444, `Session::open_links` 1,018, `Session::dial_besides` 907; sockets `IpLinks::begin_initiator_for`
2,312, `dial::begin` 888, `LinkPlace::stream` 590; transmit `LinkLeg::send_as` 1,718,
`SessionLinkActions::dispatch_network_message_in` 1,149, `StreamFlow::room_for` 738, `RingLend::lend`
600; frames `drive::read_control_in_place` 2,011, `UnicastLink::input` 1,627, `drive::fragment_in_face`
759; handshake `SessionLinkActions::init_core` 650, `SessionActionsBinding::record_established_at` 617,
`SessionFsmUnicastCompiled::process_event` 477, `UnicastLinkCompiled::process_event` 417; scouting
`scout_port::open` 723, `ScoutMembers::open_asker` 413; close `Session::close` 560 and its drop glue 523.

### 3.2 The client and the peer

| job (client) | wz | reference | over |
|---|---:|---:|---:|
| read | 9,651 | 3,171 | +6,480 |
| sockets and link bodies | 7,659 | 3,234 | +4,425 |
| peers | 4,746 | 2,239 | +2,507 |
| frames | 4,168 | 1,799 | +2,369 |
| region | 1,475 | 0 | +1,475 |
| unread | 1,192 | 45 | +1,147 |
| session work | 1,178 | 164 | +1,014 |
| transmit | 4,955 | 4,030 | +925 |
| close | 529 | 0 | +529 |
| lease | 1,350 | 909 | +441 |
| handshake | 4,207 | 3,926 | +281 |
| group, admin, interfaces | 30 | 1,046 | -1,016 |
| tasks and their sync | 1,251 | 3,654 | -2,403 |
| text | 643 | 5,762 | -5,119 |
| sum | 43,034 | 30,000 | +13,034 |

The client has no group, so its read, sockets, peers and frames are the same structures as the api's at a
third to a half of their size: every step of section 5 reaches it. The peer's transport and driver are 67,352
against 33,423 B (**L**, ledger rows); its job split is read once its explain is made on this boundary (**M**).

## 4. The read job, and whether the read-turn lane covers it

The read is the largest job gap of the image: 31,620 B against 4,646 (api), 26,974 over. Split by what the
bodies do (**L**):

| part of the read | wz api | reference | wz client | reference | what the reference does |
|---|---:|---:|---:|---:|---|
| the look at a face's life (`Session::look`, `SessionState::look`, `DirectFace::begin_look`, `step_look`, `Session::row_turn`, `Session::walk`) | 12,576 | 0 | 3,150 | 0 | nothing: a read that fails closes its transport in the read task's loop, the lease task expires a silent peer |
| the pass and its wait (`Session::pump`, `Session::link_wait`, `poll_on`, `PosixWaits`) | 6,956 | 2,117 | 1,027 | 668 | `_zp_unicast_read_task_fn`, `_z_socket_wait_readable`, the wait iterator |
| the session's own entry (`Session::session_turn`) | 3,331 | 0 | 0 | 0 | nothing: the accept is its own task, the periodic jobs the lease task's |
| the hand-out of a record (`OnUnit`, `LentRecords::take_record_apart`, `DirectSink::event`, `walk_lent`) | 3,576 | 332 | 1,609 | 332 | `_z_unicast_process_messages` |
| the socket's receive (`StreamFlow::receive`, `LinkRx::take_held`, `serve`, `DatagramFlow::recv_copied`) | 5,181 | 2,197 | 3,865 | 2,171 | `_z_link_recv_t_msg`, `_z_unicast_recv_t_msg`, the read-exact bodies |
| sum | 31,620 | 4,646 | 9,651 | 3,171 | |

**The read-turn lane's figure.** `docs/design/face-read-turn-and-link-life.md` (lane `l3-readturn-1215`) section 5
states the one byte figure the lane has: its F8 bodies 23,964 to 18,000 B or less once F8-3 lands, -5,964
(**L**). Its other steps (`docs/design/one-session-body.md` S1 to S5, section 8.4 steps 0 to 5, section 9.5
steps 1 to 3) carry no figure. Read against the code, every read-turn step together reaches -10,000 to
-17,100 B over read, peers and close (section 8, **R**), of which -6,500 to -10,500 in the read: about a
quarter to two fifths of the read's 26,974. **It does not cover the read.** What it leaves is the look
itself (a look stands in its section 8.4 step 1, one a row, at its due or where its step moved the life),
the three layers a record and a byte pass through, and the socket's receive. The structures below delete
those; with them the read is covered at the high estimate and left 9,974 B short at the low one (section 8).

## 5. The structures

### WW-E: one transport chart, the link and its session one machine

Deletes the two machines a link's life is held by today and the hand code between them: the generated
`SessionFsmUnicastCompiled` and `UnicastLinkCompiled`, `SessionActionsBinding` (the session machine's
action seam), `HandshakeDeadlineTracker`, `UnicastLink::input`'s translation of a passed deadline into an
event, and the supervisor's dial bookkeeping (`LinkSupervisor::answer_dial`, `end_dial`). Replaced by the one
transport chart already written and ruled (`sources/session/proposed/transport.scxml`;
`docs/c-abi-migration/transport-l2.md` sections 6.8 and 6.10): one instance a row, the handshake states
substates of the link's opening, each deadline a delayed send of its state. Smaller than the reference by
construction: the reference writes the handshake twice, once a side (`_z_unicast_handshake_open` 873 B,
`_z_unicast_handshake_listen` 646 B), and its deadlines by hand in each task; the chart writes each transition
once for both sides and its deadlines as states. It waits on SCE compiling a delayed send computed from host
words (ADR 0168 stage 2); the code it deletes is listed in transport-l2 6.8. Per message: none on the data path;
per link event one dispatch instead of two machines trading events over a queue. Estimate -3,200 to -5,390 B api
over handshake, frames (the life's input) and peers (the dial), **R**.

### WW-R1: the life is stepped by what meets it, never looked at

Deletes the look: `SessionState::look` (the carry loop that tells the life machine an input made by
looking and carries each effect it names through `DirectIo`), `DirectFace::begin_look`, `step_look`,
`LinkTurn`, and the look a row that read-turn section 8.4 step 1 keeps. Replaced by the chart's own
events at the place they happen: the receive that reads end-of-stream or an error raises `link.lost` on the
row's instance where it reads it, a due raises the chart's delayed send through SCE's due seam (WW-E), a close
the program asks is a word on the row the read takes at its next pass (as section 9.2's room word), and each
`sce:action` carries its effect where it is named. Smaller by construction: the reference has no look (its
read loop closes the transport on a failed read, its lease task expires the peer), and the effects themselves
(bring-up, loss, let-go) stay, bounded in the handshake and close jobs. Per message: the look before and after a
row's step is gone from every pass, which is a fixed cost a batch: with batching off and at 1,024 B a message
(one message a batch, section 9) it is a cost a message. After WW-E. Estimate -5,000 to -7,500 B api, -2,000 to
-2,800 B client, **R**.

### WW-R2: the reader is the row's only writer

Deletes the try and the debt of a face's place: `Session::owe_placing`, `FaceSite::empty_or_next` (a close
or a let-go left beside a place its holder carries out), the order of locks a look takes (read slot, send
place, session), and the session's lock taken to change a life. Replaced by one rule: the life and the place of
a row are written by the read alone; a send that finds its link down returns the refusal and changes nothing;
the session's lock is taken only to hand a network message to the tables, as the reference takes its session
mutex only inside the handling of a network message (the triggers of `src/session/subscription.c`). Smaller by construction: the reference's read task is the only
writer of its peers' receive side and has no deferred placing. Per message: one lock fewer a batch on the read.
Estimate -1,000 to -2,000 B api, **R**.

### WW-U: one receive of a unit

Deletes the receive's paths a shape: `drive::read_control_in_place`, `drive::fragment_in_face`,
`drive::dispatch_datagram_in`, `drive::dispatch_datagram_reassembling`, `drive::lean_in_place`,
`drive::pass_over_records`, `driver_loop::tell_empty_frame` and the `OnUnit` closure between the runtime
and the core. Replaced by one body a row: a unit in, the sequence gate, the fragment's reassembly, the control
message to the chart and the frame's messages to the session's one hand (read-turn's lane leaves that hand
to L3-4). Smaller by construction: the reference has one (`_z_unicast_recv_t_msg`,
`_z_unicast_handle_transport_message`, `_z_unicast_process_messages`), and a unit read once by one body
is the reference's shape with no per-path copy. The register's `D1-left` (owner `sized-1210`, a lane no
longer live) states the same aim with no deletes: proposed folded into this step. Per message: one dispatch on
the unit's kind instead of a path chosen per shape before it. Estimate -2,300 to -3,600 B api, **R**.

### WW-L: one link body

Deletes the per-kind link forms of the driver: `IpLinks::begin_initiator_for`'s arms a kind, `LinkPlace::stream`,
`ErasedSocket` (the erased layer between a link and its socket), `StreamFlow::hand_over`,
`LinkBody::waits_for_buffer`, and `DatagramFlow::recv_copied` beside `StreamFlow::receive`. Replaced by one
link: one `open(endpoint, role)`, one receive and one write, the framing (a stream's length prefix, a
datagram's bound) data of the link and not a type. Smaller by construction: the reference has one link record
with its per-kind function table (`_z_link_t`), and a stream and a datagram differ in it by one framing
function. The session config reading this touches is the open-links lane's accessor step: that lane is told
before the step starts. Per message: no virtual call through the erased socket. Estimate -4,000 to -6,500 B api
over sockets and the read's receive, **R**.

### WW-RL: one row through the three layers

Deletes the trait seams a row's byte crosses between the runtime, the session core and the engine:
`FaceRx`, `EventSink`, `SessionDatagramLink`, `LinkWaits`, each monomorphised into every body of the read.
Replaced by one row type the three layers share, the engine's face being the runtime's face row. Smaller by
construction: the reference's read reads its `_z_transport_unicast_t` and its peer list, one type. After WW-U
and WW-L. Estimate -1,000 to -2,000 B api, **R**.

### WW-S: a scout is a group row's read

Deletes the scout's own port and its open (`scout_port::open`, `scout_port::drain`,
`ScoutMembers::open_asker`). Replaced by a row of the face table of the group kind (l3-group's G4 opens it):
the scout's socket is a group row's socket, its Hellos read by the group row's turn. Smaller by construction:
the reference's scouting job (`_z_scout_inner`) is counted outside these areas (bound 25 B here), and a row
the table already has costs no open of its own. After l3-group's G4. Estimate -800 to -1,500 B api, **R**.

### 5.1 The unit, the link and the row, read against the code

Read on the crates of `2046ddc676` and the symbols of the api image built from them (**L**), after the
steps above were written. Section 8.1's rows for WW-U, WW-L and WW-RL read as this section.

**What the first forms named.** No receive path a shape is left: `dispatch_datagram` and
`dispatch_datagram_reassembling` wrap `dispatch_datagram_in`, which has no symbol of its own, and a
unit is told by its kind once (`dispatch_unit`, inlined). Each body WW-U named is one copy in the
image: the take's closure through `OnUnit` 1,672 B (the receive itself), `read_control_in_place`
2,379, `control_unit` 319, `fragment_in_face` 1,019, `pass_over_records` 94, `tell_empty_frame`
71; `lean_in_place` is in none of the four images. Deleting a name inlines its body, so the bytes
move; `read_control_in_place` stays out of line by the stack gate (`scripts/lib/stack_frame_gate.py`),
which keeps a handshake's frame off a Frame's walk. The control half of the gap (2,698 B against the
reference's switch on a transport message, 191 B) is the translation of a control message into the
session machine's event (`decide_admitted`), which WW-E deletes: it is counted there. WW-RL's traits
have one implementor each in the image, and a type parameter of one type costs no byte (D1-L2,
`docs/design/receive-one-reader.md` section 8.9): deleting them deletes nothing, so WW-RL folds into
WW-U, whose bytes are the bodies of its layers. `D1-left` landed with its D1-L1 (`ecd184278a`) and its
design leaves nothing more.
WW-L's `ErasedSocket` is the reference's table of a link's functions already, and a place of one
socket a flow reads it with no table (`StackSockets`): about 110 B of it are left in the image.

**WW-U: one pulled receive.** The read reaches a unit through layers that each hand the next a
closure: the walk's take (`FaceRx::take_held` of `LinkRx`, 743 B) runs the pump's take
(`LinkSession::take_input`), which lends the link a callback (`OnUnit`) that the flow calls with the
unit (`StreamFlow::receive`, `DatagramFlow::recv_copied`), and the session's receive
(`UnicastRx::dispatch_datagram`) runs inside it; the session's bookkeeping is a second entry through
the same layers (`FaceRx::serve`, 598 B). Replaced by a link that answers the unit it holds as a
borrow and is told after the dispatch whether the unit was used or kept: the read dispatches it in its
own frame, so the take is one body and no closure is erased or called. Smaller by construction: the
reference's read fills its buffer and calls the transport's handling of what it read, one call. Per
message: one indirect call and one closure frame fewer. Deletes `OnUnit`,
`SessionDatagramLink::lend` and `recv_with`, and the take and serve bodies of `LinkRx`. After WW-L, so
one flow is changed. Estimate -500 to -1,500 B api, **R**.

**WW-L: one link flow.** The link is two flows under one tag (`LinkBody`): `StreamFlow` 5,018 B in 16
bodies and `DatagramFlow` 1,754 B in 7 in the api image, the tag's arms 940 B in 17. Replaced by one
flow whose framing is data: a datagram is one unit whole, a stream's unit is behind its length (or a
WebSocket's frame); the receive reads into its buffer and finds the unit's bounds by the framing, the
send writes a whole batch or owes the rest. Deletes `DatagramFlow`, the tag's datagram arm and the
two makers of `LinkPlace`. Smaller by construction: the reference has one link record and one receive
that asks whether its link is streamed. Per message: no match on the tag at each call. Estimate -800
to -2,000 B api, **R**: the bound is `DatagramFlow`'s bodies and the tag's arms, less what only a
datagram does (its peer's binding, its send to the peer), which stays, and the framing's branch.

### 5.2 WW-ROW: the transport is the row

**What a link's row is today.** Placing one link (`Session::place_link_session`, 2,785 B api) writes
the link four times, once for each layer that keeps its own view of it: its pump (the link's session
`LinkSession`, with its own handles on the runtime, the actions and the clock, and the transport
`UnicastTransport`: the receive and the timers) into the row's read column (`LinkRx`, a union of
a link's pump and a group's handles, `ReadColumn`); the session's actions into the row's room
(`RowRoom<RowSession>`); the link's send parts into the face's send place (`FaceSite`, with its next
change and its facts beside it); and a handle on the row into the transport's record of the link
(`DirectPlaced`), through which every read of the link goes again. The link itself lies in a cell of
its own (`link_cells`), reached from the pump and from the send parts through a handle
(`HandleOn`). Each layer reaches the next through a trait whose one implementor is the next layer
(`FaceRx`, `SessionDatagramLink`, `BoxedLinkDriver`, `LinkWaits`): no byte of their own, but every
call between them passes the layer's own state again (a handle read, a cell borrowed, a place held).

**The record.** One row record a link: the link's flow by value (WW-L), its receive state (the
reader and the stage its fragments rejoin in), its timers, its life (the chart's instance, WW-E), and
the send half as a field under the row's send lock, not parts lent through a place. The session's
shared state (runtime, actions' kernel, clock) is the context a step is handed, not a handle a link
keeps. Placing a link writes the record once; a read steps the row it holds; a send holds the row's
send half. Deletes `LinkSession` and `SessionPump`, `LinkRx` and `ReadColumn` (the group's handles
become a row of the group kind, l3-group's G4), the link's cell and its handles, `DirectPlaced`'s
second way into the row, and `FaceSite`'s lend of the parts (its next change is WW-R2's). The traits
named above lose their layer and stay only where a second implementor is real (a host's runtime).

**Why smaller.** The reference's transport is its row: `_z_transport_unicast_t` holds its link, its
buffers, its sequence numbers and its lease, and its read task and its send take it with no other
view. A record written once and read where it lies costs no copy of the placing per layer and no
hand-over per call. Per message: no handle read and no cell borrowed between the read and the link.

**Order and estimate.** After WW-L (the flow by value) and WW-U (the pulled receive), beside WW-E (the
life in the record) and WW-R2 (the reader the row's only writer). Estimate -2,500 to -4,500 B api over
peers and the read, **R**: half of the placing and the bodies of the layers it removes; the look itself
is WW-R1's and is not counted here.

### 5.3 WW-L field by field

Read on thr-cpu's ring (`t1-ring-1215` at `b4039b69e1`), which this step is built on: there both flows
keep their frames in one `TxRegion` and a datagram link of the slot profile publishes into it and
writes it at its transmit stage (`DatagramFlow::write_owed_now`), as a stream does, so the send halves
already have one shape. The one flow is `StreamFlow` renamed `Flow`, its framing told by a value:

| part | stream today | datagram today | the one flow |
|---|---|---|---|
| socket | `ErasedSocket<P, C, StreamSide>` | `ErasedSocket<P, C, DatagramSide>` | `ErasedSocket<P, C, AnySide>`, each call read through the one socket type the place names for the flow of that call (`P::STREAM` for a write and a read, `P::DATAGRAM` for a send to and a receive from), so neither flow's calls go through the table where today they do not |
| framing | `StreamFraming` (length, a WebSocket's frame, lean) | none: a datagram is a unit | `StreamFraming` with a `Datagram` arm: no headroom, no seal, the unit the whole datagram |
| peer | the connection's ends | `PeerBinding` (dialled or accepting) | the binding beside the framing's datagram arm, no field for a stream |
| receive buffer | `RxHalf` (`held`, `spent`, `behind`, `asked`) | `rx_buf`, `rx_len`, `ahead`, `keeping` | `RxHalf`: a datagram is read only into an empty buffer, so `held` is its length, its unit `Front::Batch` at 0, and a kept datagram is `Asked::Keep` as a stream's kept batch is (`ahead` and `keeping` go) |
| receive | `receive` (loop over fronts) | `recv_copied`, `recv_lent` chosen by a function pointer | `receive`, whose read of the socket is the framing's: a stream reads what the socket holds behind `held`, a datagram one admitted datagram into the empty buffer; `recv_lent` stays as the arm of a socket that lends in place, chosen by the same constant (`LENT_CAPACITY`) with no pointer |
| send | `hand_over` into the ring, the stream written as far as it takes | `send_now` (heap) or `post` (slot) into the ring | `hand_over`: a datagram's write of the ring's first record is `send_to` the peer and takes it whole or loses it |
| waits | `service` writes what is owed | `service`, `service_within` arm a receive timeout and wait | the framing's arm in one `service` |
| errors | `Lost`, `FirstError<SocketFault>` | `rx_error`, `tx_fault`, `tx_lost` | `Lost` and `FirstError`; a datagram lost alone is counted, a send after which the socket sends no more ends the writes as a stream's failure does |

Deleted with it: `DatagramFlow` and its `ReceiveOf` pointer, `LinkBody::Datagram` (the body is one
flow and the added kind; with `NoLink` the tag is gone), `Held`'s datagram constructor and
`Flows::DATAGRAM` (a body that holds no datagram link states it by its place having no datagram
socket), and `LinkPlace`'s two makers, which become one that takes the framing. The order of the
commits: the tests of the datagram link restated over the one flow's makers (they compile on both,
the old makers kept as wrappers); then the flow and the deletes in one commit.

**As built.** The table above is what was read before the step; the flow differs from it in five parts.

| part | as built | why |
|---|---|---|
| the kind's state | `FlowKind`, one variant a flow, in place of a `Datagram` arm of `StreamFraming`. Each variant holds its state through `Carry` (`Present`, `Absent`), which every socket type states of itself and a place composes: a flow the place carries none of is a variant of no value | a field beside the framing would be a byte of every stream link's RAM for a datagram's peer, and a framing that says `Datagram` would hold a stream's close and sieve state for it. A link over one flow lays out that flow alone, with no tag |
| errors | one `FirstError` for both: `rx_error` and `tx_fault` went. `Lost`, the close and the handshake sieve are a stream's state alone. A datagram socket's first failure, of a receive too, ends its sends | one record of the failure a flow is ended by. A datagram the socket refuses without failing is still counted and the link sends on |
| the link's making | one record of what a stack opens over (`Opening`: the held socket and its flow) and one `LinkPlace::link`; the datagram's bounds check, its subject and the lent receive are read off the held socket in the flow's one maker | `LinkPlace::datagram` was a body a socket type |
| the send of a datagram | in the call, in both profiles (`send_datagram`): the base this is built on has no transmit stage, so `DatagramFlow::write_owed_now` above is not in it | the stage is the rtc lane's |
| the name | `StreamFlow` stays the type's name | a rename deletes nothing |

The RAM of a link does not grow. The two-flow `LinkBody` was 256 bytes on `thumbv7em-none-eabihf` in
the slot profile, 456 with `link-interfaces` and 720 with `link-interfaces` and
`transport-lowlatency`; a `size_of` assertion holds the one flow's at or under each, over a place of
datagrams alone, of streams alone and of both (`link_body::layout_bound`), and a host test holds the
heap profile's at the two-flow 448 (`link_body::tests`).

## 6. The codec

| job (api) | wz | reference | over |
|---|---:|---:|---:|
| network message write | 19,584 | 7,156 | +12,428 |
| network message read | 17,047 | 7,724 | +9,323 |
| extensions | 6,848 | 3,266 | +3,582 |
| transport message read | 4,953 | 1,893 | +3,060 |
| transport message write | 3,137 | 1,583 | +1,554 |
| unread | 4,430 | 0 | +4,430 |
| primitives and scouting | 4,005 | 3,610 | +395 |
| the definitions of a message (make, copy, clear) | 0 | 11,475 | -11,475 |
| sum | 60,004 | 36,707 | +23,297 |

The owners are the codec lane (SCE generated readers, `docs/size/steps/codec-parity.md`) and ax-form (the
writers over one layout). Their steps cover -6,800 to -14,000 B by their documents' estimates (AX-2b, the layout sink
and heads, C6, C8, C9); `codec-C11` (the cold codecs as tables) measured about 0, so a table walker is not the structure
that is missing. What stays (**R**): the writers build a tree of parts and then run the generated encoder over
it (`RequestWriter::write_layout` 4,348 B, `ResponseWriter::write_layout` 1,708, `lay_push` 1,741,
`LentDeclaration::lay` 1,631), and the reader is one `lend_view` a kind wrapped around the codec's view
(Declare 3,274 B, Interest 1,019, OAM 836, ResponseFinal 526, Response 335, Request 304, Push 268). The two
larger structures this note proposes to those owners: the generated writer reads the session's record with no
parts tree (S-ONCE of `docs/size/win-budget/codec-scale.md` section 4, ax-form), and the codec's view is the
record L3-4's one hand reads, with no `lend_view` a kind (codec and l3-sessions). Each -2,000 to -4,000 B,
**R**. With them the codec is covered from -10,800 to -22,000 of 23,297: short by 1,297 to 12,497 B. The
shortfall is the owners' to design: this note registers no codec step.

## 7. The heap

| owner (api) | wz | its bodies |
|---|---:|---|
| `session_core::chunks` | 1,668 | `ChunkPool`, `ChunkTable`: take, give, take_chain, give_place |
| `capi_pico::object_slot` | 1,053 | `Lender`: lend_into, give_back, retire_lent |
| `session_core::byte_cells` | 977 | `CountedByteCells`, `LentByteCells`, `HeapByteCells`: flag claims and a count head |
| `runtime_coop::kept` | 748 | counted values with a head of their own |
| `runtime_coop::link_cells` | 730 | `CellRc`, its own `CellHead`, `lent_head`, `heap_head` |
| `capi_pico::process_pool` | 608 | `Reserved::region` over chunks |
| sum with the rest | 5,917 | the reference: `malloc`, `realloc`, `free`, `__malloc_grow_chunk`, 1,521 |

### WW-H: one store of blocks

Deletes the second and third ways of holding a fixed place: the byte cells' flag claims
(`CountedByteCells`, `LentByteCells`, `HeapByteCells`), the link cells' `CellHead` and its lent and heap
heads, the counted value's own head, and the lenders over chunks (`object_slot::Lender`,
`process_pool::Reserved`), with the arena's and the image's takes of a block (`image::take_block`,
`take_tail`, `arena::admit_region`). Replaced by one: every fixed place is a chunk of one `ChunkTable`,
taken and given by one out-of-line pair, counted by one head (retain, let go) where it is shared. Smaller by
construction: the reference holds every place through one allocator of four functions; one table and one count
is that allocator's shape with no free list search. Per message: none on the data path (a place is taken at a
declaration or a link's open). Estimate -2,500 to -3,800 B api in the heap and -300 to -500 B in the region
job, client -1,000 to -1,400, **R**. The register's
`left-heap` (unowned) and `D5-left`'s heap half (owner no longer live) fold into it. The step's design is
`docs/size/steps/one-store-of-chunks.md`: read in the code, `object_slot::Lender` and
`process_pool::Reserved` hold no store of their own and stay (its section 1).

## 8. The coverage sums

Estimates are each step's for the api image, **R** unless the owner lane's document states one. A step
named in two rows is split between them, never counted twice.

### 8.1 Transport and driver

| job | wz | bound | over | step | owner | estimate |
|---|---:|---:|---:|---|---|---:|
| read: the look at a face's life | 12,576 | 0 | +12,576 | F8-1, S3, 8.4 step 1 | readturn | -2,500 / -4,000 |
|  |  |  |  | WW-R1 | unowned | -5,000 / -7,500 |
|  |  |  |  | WW-R2 | unowned | -1,000 / -2,000 |
| read: the pass and its wait | 6,956 | 2,117 | +4,839 | F8-3, 9.5 steps 1-3 | readturn | -2,500 / -4,000 |
|  |  |  |  | pp-F5 | pp-wait | -0 / -500 |
| read: the session's own entry | 3,331 | 0 | +3,331 | 8.4 steps 3 and 5 | readturn | -1,500 / -2,500 |
| read: the hand-out of a record | 3,576 | 332 | +3,244 | L3-4 | l3-sessions | -1,500 / -2,500 |
|  |  |  |  | WW-U, its hand-out half | unowned | -500 / -800 |
| read: the socket's receive | 5,181 | 2,197 | +2,984 | WW-L, its receive half | unowned | -1,500 / -2,500 |
| read: three layers' views of a row |  |  |  | WW-RL | unowned | -1,000 / -2,000 |
| peers | 13,941 | 5,447 | +8,494 | S1, S4, 8.4 step 4 | readturn | -2,500 / -4,500 |
|  |  |  |  | S1R-6, S1R-8 (fold) | readturn | -700 / -1,500 |
|  |  |  |  | WW-E, its dial half | unowned | -1,000 / -2,000 |
| group | 21,710 | 11,295 | +10,415 | G1-G4 (GK5b, GK5c fold) | l3-group | -7,000 / -10,415 |
| session work the engine moved | 10,382 | 502 | +9,880 | L3-2 | l3-sessions | -3,000 / -4,000 |
|  |  |  |  | L3-3, L3-5 | l3-sessions | -1,800 / -3,500 |
|  |  |  |  | declaration send | decl-sync | -300 / -600 |
|  |  |  |  | the group's telling | l3-group | -1,000 / -1,500 |
| sockets and link bodies | 8,338 | 3,380 | +4,958 | WW-L, its link half | unowned | -2,500 / -4,000 |
|  |  |  |  | OC1 | session-open | -300 / -600 |
|  |  |  |  | config accessor | open-links | -0 / -300 |
| transmit | 8,193 | 4,278 | +3,915 | 1b, 1c, 2, 2b | perf-tx | -1,000 / -2,000 |
|  |  |  |  | ring, T0-b (ltx-R2, R4, R5 fold) | thr-cpu | -800 / -1,500 |
| frames | 5,566 | 1,799 | +3,767 | WW-U (D1-left fold) | unowned | -1,800 / -2,800 |
|  |  |  |  | WW-E, its life half | unowned | -700 / -1,200 |
| handshake | 6,568 | 4,378 | +2,190 | WW-E, its handshake half | unowned | -1,500 / -2,190 |
| region and close | 3,724 | 0 | +3,724 | OC1-OC4 | session-open | -1,000 / -1,800 |
|  |  |  |  | WW-H, the arena's lenders | session-open-s1c-1216 | -300 / -500 |
|  |  |  |  | the session's end a Close a face | readturn | -300 / -600 |
| scouting and interfaces | 2,698 | 723 | +1,975 | WW-S | unowned | -800 / -1,500 |
| lease | 1,904 | 1,812 | +92 | irb-R2 | drv-wait | -0 / -92 |
| unread | 1,607 | 131 | +1,476 | none | - | 0 |

Over the bound: 77,860 B. Covered: -45,300 to -75,397, of which the lanes that own steps -27,700 to -46,407
and the unowned steps of this note -17,600 to -28,990. The area gap is 66,986 (the three jobs under their
bound give 10,874 back): covered at the high estimate (the two areas end at about 45,337 against 53,748), short
by 21,686 at the low one.

**What is left at the low estimate, and the larger structure for it.** The low leaves the read 9,974 short,
the peers 4,294, the group 3,415, the session work 3,780, sockets 2,158, transmit 2,115, region and close 2,124, and the unread
1,476. A structure that removes the job itself rather than shrinking it: **the transport is the row**. The
driver's link (WW-L), the core's transport (WW-U, WW-E) and the engine's face (WW-R1, WW-R2, WW-RL) become one
record a row with one step, and the read is a wait that hands back rows and that step (read-turn's section
9.3). Nothing of a row's life remains outside its chart and its one receive. It is the end state the steps
above walk to, and it is named so the main session judges the low estimate against it after WW-R1 and F8-3
are measured, not before (**M**).

### 8.2 Codec

| job | wz | bound | over | step | owner | estimate |
|---|---:|---:|---:|---|---|---:|
| net-write | 19,584 | 7,156 | +12,428 | AX-2b | ax-form | -2,000 / -4,000 |
|  |  |  |  | layout sink, heads over Layout | ax-form | -1,000 / -2,000 |
| net-read | 17,047 | 7,724 | +9,323 | C6, C8 | codec | -1,000 / -3,200 |
| extensions | 6,848 | 3,266 | +3,582 | C9a, C9b | codec | -2,500 / -4,000 |
| transport read | 4,953 | 1,893 | +3,060 | none | - | 0 |
| transport write | 3,137 | 1,583 | +1,554 | heads over Layout | ax-form | -300 / -800 |
| unread | 4,430 | 0 | +4,430 | none | - | 0 |
| primitives, scouting | 4,005 | 3,610 | +395 | none | - | 0 |
| the view the record the session reads |  |  |  | lend_view a kind into L3-4's hand | codec, l3-sessions | -2,000 / -4,000 |
| S-ONCE: no parts tree |  |  |  | the writer reads the record | ax-form | -2,000 / -4,000 |

### 8.3 Heap

| job | wz | bound | over | step | owner | estimate |
|---|---:|---:|---:|---|---|---:|
| heap | 5,917 | 1,521 | +4,396 | WW-H | session-open-s1c-1216 | -2,500 / -3,800 |

### 8.4 The four areas

| area | gap | covered, low | covered, high | short at low | short at high |
|---|---:|---:|---:|---:|---:|
| transport and driver | 66,986 | 45,300 | 75,397 | 21,686 | 0 |
| codec | 23,297 | 10,800 | 22,000 | 12,497 | 1,297 |
| heap | 4,396 | 2,500 | 3,800 | 1,896 | 596 |
| four areas, api | 94,679 | 58,600 | 101,197 | 36,079 | 0 |

The four areas reach 128,055 B at the low estimate and 85,458 B at the high one, against the reference's
91,976. Each step is measured on its tip and the table is read again from what it measured.

## 9. Performance: the send of the losing throughput cells

The cells the pc5 matrix loses are `tcp/on/thr/1024`, `tcp/off/thr/8` and `tcp/off/thr/64`. The last
reading committed of the two unbatched ones (`docs/design/perf-cells-linux.md` section 1) has the
reference ahead on messages a second by 1.09 and 1.12: the send's kernel time level (2,610 against 2,663 ns a
message at 8 B) and the put's user time 306 to 330 ns more, the subscriber's 63 to 90 ns more (**L**). No
committed reading of `tcp/on/thr/1024` decides (the reference lost its repetitions in that run); the pc5
reading is the main session's (**M**).

What the three cells share: one message is one batch. With batching off each put is its own batch; at 1,024 B
a message with the preset's 2,048 B batch, two messages do not fit one batch, so each is one too. A cost wz pays
a batch is then paid a message on both sides.

| side | cost a batch today (R) | the structure that removes it | owner |
|---|---|---|---|
| put | the send lock, the session's lock, the put's decision and the filter's plan read again, each face's leg under the send lock (`Session::fan_out_unheld`) | the put's plan held by the publisher and renewed when the tables change: a put takes the transmit place and encodes, as the reference's put takes its transmit mutex and encodes | perf-tx (steps 2 and 2b of `docs/size/steps/s3-6-put-lane.md` section 7), l3-sessions L3-3 |
| put, 1,024 B | the payload copied into the batch | the frame's head in the batch and the payload written from the caller's bytes in the same gathered write | thr-cpu (gathered write of a ring's records) |
| send, backlog | one write a batch | the ring's full batches written by one gathered write: under backlog fewer than one system call a message, which the reference's one send a batch cannot reach | thr-cpu, RTC stage T |
| receive | a pass: the gather of the wait under the lock, a look before and after the row's step, the record handed through three layers | the standing wait set (read-turn section 9), no look (WW-R1), one receive of a unit (WW-U), one hand (L3-4) | readturn, this note's steps |
| receive, stream | the receive a link shape (`StreamFlow::receive`, `DatagramFlow::recv_copied`) and the hand-over between them | one receive reading as many bytes as the socket holds and walking every whole batch in them before the next wait, as the reference's read task reads into its whole buffer (`_z_link_recv_zbuf`), with no copy between shapes | WW-L |

Direction (**R**): instructions a message down on both sides, system calls a message at most the reference's
and below it under backlog, and the stack a message no higher (no frame is added; the look's frames go). Each
owner reads its cells with `pico-compare.sh perf` on its tip; the put's user time and the subscriber's are
the figures that decide (**M**).

## 10. Owners, folds and the unowned steps

| step | owner | registered |
|---|---|---|
| F8-1 to F8-3, S1 to S5, 8.4 steps 0 to 5, 9.5 steps 1 to 3 | readturn | by its lane |
| G1 to G4 | l3-group | by its lane; `GK5b`, `GK5c` (owner `group1-1212`) proposed folded into them |
| L3-2 to L3-5 | l3-sessions | by its lane |
| OC1 to OC4 | session-open | by its lane |
| 1b, 1c, 2, 2b | perf-tx | by its lane |
| ring, T0-b | thr-cpu, RTC | by its lane; `ltx-R2`, `ltx-R4`, `ltx-R5` (owner `sized-gap2-1211`) proposed folded into them |
| irb-R2 | drv-wait | registered |
| pp-F5 | pp-wait | registered (owner field `sz-get`) |
| AX-2b, the layout sink | ax-form | registered (owner field `sz-codec-1210`) |
| C6, C8, C9 | codec | registered |
| `S1R-6`, `S1R-8` (owner `s1life-1212`) | proposed folded into readturn | registered |
| `D1-left` (owner `sized-1210`) | proposed folded into WW-U | registered |
| WW-R1, WW-R2 | l3-readturn | folded into `l3-W1`: the read's bodies have one owner, and `docs/design/read-life-by-events.md` reads WW-R1 against the code |
| WW-E, WW-U, WW-L, WW-RL, WW-S, WW-H | unowned | registered by this note |

A move of work from the transport area to the sessions area (the session work the engine moved, L3-2 to L3-5)
counts only for what it deletes: the image does not shrink by a move.

## 11. What this note does not claim

- No estimate here is measured. Each step is read on its tip against the four images, and a step whose tip
  grows any image does not land.
- The peer's and the client on use's job split is not read: their rows are totals until their explain is made
  on this boundary.
- The register rows of this note carry the api's estimate only, so the register's sum a case is not read for
  the client from them; the client's estimates are in sections 4, 5 and 7.
