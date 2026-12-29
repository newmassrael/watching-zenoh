# Session 2's stack: a query answered by the turn, not under the receive (replacement S2)

Status: S2Q-1 written and read in the scene (section 4), 2026-12-22, lane `s2stack-1222` (S2). Its steps are S2Q-0 to S2Q-3, as
S2-0 to S2-4 name the steps of an earlier replacement, landed. Register row
`deploy/size-steps/register/S2.toml`. Kind: a structural replacement, judged at its completion
(section 7). It takes over ST-8g, ST-8h and ST-8i of `open-in-place.md` section 8 from the ST lane
(2026-12-22): ST-8g and ST-8h become S2Q-2 and S2Q-3 here, ST-8i is withdrawn (section 5.4).
Figures are **M** for a reading of a measured run or of a library's machine code, **R** read from
the source at origin/main `ab5793386fe` (zenoh-pico at its pinned 1.10.2), **E** estimated.

## 0. The cell

Session 2's stack peak in the deterministic run of the multi-threaded form, the package's cost
scene `DETSIM_STACK` (two sessions in one process; puts, queries, declarations, the loss of a link),
read by the measuring session at `401462115c3` **M**:

| side | session 2 | how it is counted |
|---|---:|---|
| wz | 11,720 | one thread: its deepest chain, 30 frames |
| the compared library | 9,776 | two threads: program 3,800 + the task its replies leave on 5,976 |
| zenoh-pico 1.10.2 | 8,960 | two threads: program 6,120 + executor 2,840 |

zenoh-pico's peer does not dial a lost link again, so its recovery in the scene runs no handshake;
wz's does. That asymmetry is in pico's favour and is not counted out of the figures.

Target: session 2 at most **8,900 B**, under zenoh-pico's 8,960 B and the compared library's
9,776 B, both of which count two threads where wz counts one.

## 1. zenoh-pico 1.10.2: where a reply leaves

Read line by line from the pinned source (`vendor/zenoh-pico`, the tree the citation gate resolves as
`PICO_ROOT`). A peer session's read task is a future of the background executor, and a query is
received, handed to its queryable and answered on that one stack. Frames are **M** from
`stack-paths.md` section 2 (a build of the pinned source, the read task of another scene); the
frames marked "asked" are asked of the measuring session (Q1).

| # | frame (innermost last) | B | what it holds | stack |
|---:|---|---:|---|---|
| 1 | the executor's thread function, `_z_background_executor_inner_run_forever` | asked | the executor's lock and state | executor |
| 2 | `_z_executor_spin` | asked | the next future picked from the executor's map | executor |
| 3 | `_zp_unicast_read_task_fn` | 184 | the transport, the session's mode | executor |
| 4 | `_zp_unicast_process_peer_event` (a peer) | asked | the peers' list walked under the peer mutex, the bytes to read | executor |
| 5 | `_z_unicast_process_messages` | 328 | a view of the read buffer and one transport message decoded whole | executor |
| 6 | `_z_unicast_handle_transport_message` | 24 | | executor |
| 7 | `_z_unicast_handle_frame` | 408 | the frame's SN checked; one network message decoded at a time, and its arc slice | executor |
| 8 | `_z_handle_network_message` | 104 | the switch on the message's kind | executor |
| 9 | `_z_handle_request` | 584 | the request's switch on its body | executor |
| 10 | `_z_trigger_queryables` | 216 | the queryables the key reaches (a cache entry), the query object (counted, on the heap) | executor |
| 11 | the program's callback | (program) | | executor |
| 12 | `z_query_reply` | 104 | the options copied | executor |
| 13 | `_z_send_reply` | 456 | the key checked; the reply message built by value, its parts aliased | executor |
| 14 | `_z_send_n_msg` | 72 | the transport's kind | executor |
| 15 | `_z_transport_tx_send_n_msg` with its inner body | 264 | the tx mutex; the frame header and the message encoded into the transport's one write buffer | executor |
| 16 | the encoders, `_z_network_message_encode` down | 56 to 136 each | | executor |
| 17 | `_z_transport_tx_flush_buffer`, `_z_link_send_wbuf`, the link's write | asked | the batch written to the socket unless batching holds it | executor |

So zenoh-pico's reply leaves **on the receive's own stack, below the callback**: the frames of the
receive, 3 to 10, 1,848 B **M**, lie under the reply's, 12 to 15 896 B **M** and the encoders and the link's write
below them. It
pays the receive under every reply as wz does today; its receive is small, and its two threads'
sum still beats wz's one thread.

The compared library takes the other shape: its replies leave on a task separate from the receive
path, so the receive's frames and the reply's never share a stack (its task's 5,976 B holds one or
the other).

## 2. wz at `401462115c3`: the chain, frame by frame

The measuring session's stack sites of the run **M**, innermost last, with the values each frame
of 400 B or more holds read from the run's debug information (each variable's frame slot; slots
of values whose lives do not meet are shared, so a frame lists what lies there in turn).

| # | frame | B | what it holds |
|---:|---|---:|---|
| 30 | `Session::row_turn` (`Session::walk` inlined) | 992 | a kept Request's view, `RequestRead` 672, decoded by `hand_kept` (`lend_kept_request` inlined); `RecordsLent` 96, a cursor 64, `LentRequest` 56, the record 40. The debug reading counts 1,152 with its pushes |
| 29 | `Session::walk_read` | 608 | `Option<(Walked, DirectSink)>` 184, the sink `DirectSink` 176, `RecordsLent` 96 |
| 28 | `RowRx::take_held` | 160 | the link's lend |
| 27 | `StreamFlow::receive` | 272 | |
| 26 | `OnUnit::call` (the unit's walk, `frame_in_place`, `dispatch_unit` inlined) | 368 | |
| 25 | `DirectSink::walk_lent` | 960 | the run of Pushes' hand: `SampleMarshal` 208, `SampleRef` 192, `RowRecord` 88 in six scopes, a cell 80, the run's next 72 |
| 24 | `pull::lend_view` (`hand_record`, `on_record` inlined) | 1,312 | the Request's view `RequestRead` 672, `keep_request`'s key room (`KeyexprBuf`, 256 + 8) 264, `MappingSpaces` 80 |
| 23 | `DirectSink::request` (`hand_query` inlined) | 1,520 | the pin's room `PinnedCalls` 816, the pinned query `Result<Option<PinnedQuery>>` 184, the walk 56, `QueryFrom` 32, `Arriving` 32 |
| 22 | `Session::call_pinned` (`Deliveries::deliver` inlined) | 592 | every kind's arm: a get's row `GetSink` 152 and 144, `ReplyRef` 184 twice, the walk 56 in five scopes, a token's sample 32 |
| 21 | `Session::run_peer_queryable` (`marshal_query` inlined) | 704 | the program's query object `QueryMarshal` 408, the record copied with its link's peer `QueryRef` 160, the route 32 |
| 20 | the program's `on_query` | 80 | |
| 19 | `send_reply` (the pico ABI's door) | 480 | `BoundedEncoding` 264, `AnswerParts` 120 twice, `SendParts` 64, `ErrParts` 48, the timestamp 40 |
| 18 | `Session::reply_query` (`stage_answer`, `send_reply` inlined) | 816 | `LocalReplyView` 184, `ReplyRef` 184, `ReplyParts` 144 twice, `PartsKind` 96 in three scopes, `Answer` 80, `AnswerOf` 64 |
| 17 to 8 | `write_at_query_place` 112, `write_plan` 176, its closure 224, `write_leg` 368, `Answer::send_to` 256, `dispatch_reply_parts` 368, `dispatch_asked` 32, `dispatch_network_message_in` 272, `TxRoute::push` 256, `PlaceState::push_within` 240 | 2,304 | the reply's encode into the face's open batch |
| 7 to 3 | `send_batch` 32, `commit_record` 64, `StreamFlow::hand_over` 96, `stream_write` 64, `AppTransport::send_once` 240 | 496 | the link's write |
| 2, 1 | the simulator's `t_send`, `detsim_sim_in` | 56 | |
| | total | 11,720 | |

By part: the receive, frames 30 to 22, **6,784 B**; the queryable's call 704 and the callback 80;
the reply's staging and encode, frames 19 to 8, **3,600 B**; the link's write 496; the simulator 56.

### 2.1 Why the steps sketched before do not reach the target

ST-8g (`request` to 584), ST-8h (`call_pinned` and `run_peer_queryable` to 216 each) and
ST-8i (the link's write after the receive returns) take 936 + 376 + 488 + 496 = 2,296 B: session 2
would read 9,424 B **E**, over 8,900. What is left is the receive itself, 6,784 B less 936 and 376,
under every callback. Shrinking its frames is the receive lane's and the decode lane's work and
cannot alone bring 6,784 B under the 1,850 B zenoh-pico holds there. The structure has to take the
receive off the callback's stack.

## 3. The structure

**A Request is handed once the walk that found it has returned, by one out-of-line body, in the
lend of the link that holds it.**

The walk of a `Frame` reads its records as it does; at a Request it stops before reading it
(`LentRecords::takes`) and returns: its frames (`walk_lent`, the run of Pushes' hand) leave the
stack. Since S2Q-1g every walk of every sink stops so, and one out-of-line loop for each sink
(`driver_loop::walk_lending_requests`) then asks the host, lends the Request where it lies by the
Request's reader (`pull::lend_request`), handed by the sink's hand of a Request
(`DirectSink::request`), and walks on. S2Q-1 lent it from the walk of the datagram's transport
messages (`unit_walk::walk_units`) by a body of its own for a link, `drive::lend_left_request`,
which read the frame's head again at the unit. The walk goes on after it, in the
same `Frame` once the host takes another record, or at the next transport message. The stop does
not end the frame's records (`EventSink::end_records`): the lent Request does, as a record of its
frame, so what a run of Pushes before it put off is done before its callback runs, as when the
walk handed it.

The lend happens inside the link's lend of its unit, not after it, because most links keep
nothing they read (`SessionDatagramLink::lend` says so of each unit by default: a memory link, the
acceptor of a board, a fuzz feed, the simulator's links that keep nothing): once the link's lend
returned, no turn can borrow their bytes again. Lending in the link's lend is one body for every
link and every build, with no copy and no RAM.

A link that keeps its unit and owes answers it has no room for (`DirectSink::leaves_request`)
still keeps the unit at the Request: the stop stands, the reader keeps its place
(`DatagramResume`), and the Request is lent from there by the same body once the link owes none.

Under the callback lie the turn, the link's lend and the lend: `row_turn`, `walk_read`,
`take_held`, `receive`, `OnUnit`, `walk_lending_requests`, `lend_view`, `request`,
`call_pinned`, `run_peer_queryable`. The reply leaves at once on that stack, as zenoh-pico's
leaves under its callback: what reaches the wire, and when, does not change, and the
`query-replies-with-final` policy keeps its meaning.

What stays as it is:

- **Order.** A record after a Request in its batch (a Push, a Declare, another Request) is handed
  after that Request's callbacks returned, as today and as zenoh-pico hands them.
- **A link that owes answers.** A stream's read goes on and keeps its Requests in the store
  (`parked`), as `docs/design/reader-stops-for-room.md` says. The store cannot be deleted: a
  stream session has to read on while it owes answers, so that its peer's stream drains and the
  peer finds room to read what it owes in turn (section 5 there), and a unit kept cannot be read
  past. A session of datagrams alone keeps no store and keeps its datagram instead. The store's
  Request is lent by `hand_kept` (`lend_kept_request`), taken out of `row_turn`'s frame
  (`Session::hand_kept_of`).
- **A Request with a Put or Del body.** It is a Request: lent like the rest.
- **Samples.** A Push is handed in the walk, as zenoh-pico hands it under its read: no reply is
  made under a subscriber's callback by the protocol, and moving every Push out of the walk would
  cost the traffic's path a stop each. Out of this replacement.

Why this form: it is the event loop's textbook split of a read from its work, parse until a unit of
work is found, unwind, run the work, then parse on, made with no queue and no copy (the unit's
bytes are the entry, lent where the link holds them). The compared library makes the same
separation with a second task and its stack; zenoh-pico does not make it. This form costs no
thread, no RAM and no copy of a Request.

### 3.1 What it takes from the receive

- The walk's place (`DatagramResume`) where a link keeps its unit. Every build the coop engine
  makes has an allocator (`wz-capi-coop` turns on `wz-runtime-coop/alloc`, which turns on
  `wz-session-core/alloc`), so the place is read in every build of the engine; the step once named
  S2Q-0 has nothing to do and is withdrawn.
- One body that reads the one Request the walk stopped before: `walk_lending_requests` (until
  S2Q-1g `lend_left_request`) over `driver_loop::lend_request`, `network_message::lend_one_request` (the same admission and count
  wrappers as the walk's) and `pull::lend_request`, which reads the record by `lend_view` with the
  Request's reader, the same one the walk uses.
- `keep_request` out of line, so its key room (`KeyexprBuf`, 264) leaves `lend_view`'s frame.

## 4. The bytes

The base is the merge-base `ab5793386fe` and S2Q-1 is `d1a058d6c76`, both read in one harness by
the measuring session (the base reads 11,800 there, 80 B over section 2's `401462115c3`, all of it
in `row_turn`).

| chain | base **M** | after S2Q-1 **M** | after S2Q-2 **E** | after S2Q-3 **E** |
|---|---:|---:|---:|---:|
| the turn: `row_turn` | 1,072 | 272 | 272 | 272 |
| the link's lend: `walk_read`, `take_held`, `receive`, `OnUnit` | 1,408 | 1,424 | 1,424 | 1,424 |
| the walk of the run: `walk_lent` | 960 | 0 | 0 | 0 |
| the lend of one Request: `lend_left_request` | 0 | 224 | 224 | 224 |
| `lend_view` | 1,312 | 832 | 832 | 832 |
| `request` | 1,520 | 1,520 | 584 | 584 |
| `call_pinned` | 592 | 592 | 592 | 216 |
| `run_peer_queryable` | 704 | 704 | 704 | 480 |
| the callback | 80 | 80 | 80 | 80 |
| the reply to the socket, the simulator | 4,152 | 4,152 | 4,152 | 4,152 |
| **a query answered** | **11,800** | **9,800** | **about 8,860** | **about 8,260** |

- S2Q-1 took `walk_lent` (960) from under the callback, 800 B out of `row_turn`'s frame, which
  every read carries, and 480 B out of `lend_view`; the lend's own frame is 224 B and `OnUnit`
  16 B more. -2,000 **M**, 400 B past the estimate. Session 2's peak is now another chain
  (section 4.1).
- S2Q-2 (ST-8g): the pin's room a chunk of rows, the walk fenced at its first pin
  (`stack-paths.md` section 4.1), and the query's key read where the record holds it:
  `request` 1,520 to at most 584 B, -936.
- S2Q-3 (ST-8h): each kind's call by its own body (`stack-paths.md` section 4.2), `call_pinned` to
  at most 216 B; the queryable's record lent, not copied with its link's peer (`QueryRef` 160), so
  `run_peer_queryable` holds the program's query object (408) and its words, at most 480 B.
- The query's chain reaches about 8,260 B at S2Q-3, an estimate. The link's lend (1,424 B) is the
  next share (section 9); the reply's 4,152 B is LC-7's (`Session::send_on_place`) and the decode's
  frames are DEC's; whatever they take comes off this chain too, measured in their rows.

Images: S2Q-1 reads +1,456 B of `.text` in the multi-threaded form **M**, +1,426 of it in named
bodies (the measuring session's symbol diff, Q6):

| body | B | why |
|---|---:|---|
| `Session::row_turn` | -2,393 | `hand_kept` left it |
| `Session::hand_kept_of` | +2,316 | `hand_kept` out of line: the store's walk, a kept Request read again by its own reader (`lend_kept_request`, the 672 B view), its hand and the answers owed after it |
| the walk's body over `KnowsRepeats` | -1,539 | `keep_request` left it |
| `DirectSink::keep_request` | +1,432 | out of line: the Request's key resolved into its room (`KeyexprBuf`), the Request written to the store, the Final of one refused |
| a closure (2,009 to 2,702) and a new body of 528 B | +1,221 | their names are cut in the reading; read as the lend of one Request (`lend_left_request` and the reader of a Request it inlines), to be named at S2Q-1b's reading |
| `frame_head_in_place`, `unit_walk::read_head` | +390, -383 | the frame's head read once by one body, at the walk and at the lend |
| `walk_lent`, a rejoined chain's closure, two others | +225, +165, -8 | the walk's stop before a Request |

`hand_kept_of` and `keep_request` do not split one job: the second writes a Request into the
store while the link owes answers, the first reads the store once it owes none; moved out of line
they cost 184 B less than where they were. What grew is the lend's own reader of a Request beside
the two that stay: the walk's Request arm and the store's (`lend_kept_request`). S2Q-1b reads the
store's Requests by the lend's body, which takes `lend_kept_request`'s reader out of
`hand_kept_of`; S2Q-1c deletes the walk's Request arm in every build. They are what pays the
1,456 B back.

S2Q-1 adds the lend of one Request (`lend_left_request`, `lend_request` and a
`lend_view` of the Request's reader for the lend's records); the walk's Request arm stays for the
group's walk, a rejoined chain and the lean path until S2Q-1b and S2Q-1c. Read at the step's build.
RAM: 0; nothing is added to a row or to the session's image. Instructions: a Request followed by
another record in its `Frame` costs one stop, the frame's head read again and one walk entered
again; a Request last in its unit costs the head read again. Read on the query speed run at S2Q-1's
tip (Q3).

Images at S2Q-1c (`74504243e93`), read by the measuring session against the merge base
`7d37a7fe347` **M**: `.text` +5,040 B, S2Q-1's +1,456 not paid back. Of the +3,584 S2Q-1b and
S2Q-1c add over S2Q-1, +2,616 is the lend of a Request, +680 the join's readers out of the
group's step and +231 the dial's endpoint text (S2Q-5). The +2,616 by body, from S2Q-1's tip:

| body | B | why |
|---|---:|---|
| `DirectSink`'s `walk_lent` | +1,055 | the walk's stop before a Request, and the lend of one in place where the walk does not hand it apart: `driver_loop::lend_request` is `inline(always)`, so its records, the namespace's wrapper, the counter and the call of the reader are written again here |
| `walk_rejoined_records` | +647 | the same lend written again in a rejoined message's walk (`walk_lending_requests`, S2Q-1b) |
| `lend_member_records`, `lend_member_request`, the group's step | +790, +395, -482 | the member's walk now has two callers, the step's and the kept datagram's lend (`KeptUnits`), so it is out of line, and its Request arm writes the lend again; it left the step's closure |
| `lend_view` of the Request's reader | +1,221, -1,148, +433 | the lend's records are `KnowsNone` where S2Q-1's were `KnowsRepeats` (+73, the kept key's arm); one more copy for the store's hand of a kept Request (`KeptHand`, a sink of its own) |
| `Session::hand_kept_of` | -306 | `lend_kept_request`'s read of a kept Request left it for that copy |
| `read_request`, the chain's judging closure | +1,085, -1,096 | one body now: the closure had two callers and is inlined in its one |
| `OnUnit::call`, `lend_left_request` | +16, +7 | |

What grew is one body written again where it is reached: the lend of one Request, inlined in four
walks (a link's, a rejoined message's, a member's, the store's) and instanced once more for the
store's sink. The bodies the replacement deleted (the walk's Request arm, `lend_kept_request`'s
reader) were smaller than those copies. What pays it back, as S2Q-1d (estimate -1,600 to -800 **E**,
read at its tip):

- the sink's lend of one Request one body for each sink (`EventSink::lend_request` out of line,
  as `EventSink::walk_lent` is), which the four walks and the store call;
- the store's kept Request lent through `DirectSink`'s own lend, its record handed to the sink's
  hand of a kept Request (`EventSink::kept_request`, asked by `report_lent_record` of a kept
  walk), which hands it to the queryables and to nothing else of a record's arm, as `KeptHand` did;
- the walk's lend in place, for a sink that hands Requests apart where its caller set no stop,
  is then a call of that one body, read at S2Q-1d's tip before it is taken further.

Images at S2Q-2a with S2Q-5 and the calls a panic leaves ended (`3bb1d7749c0`), against the merge
base `cd00a9bd7de` **M**: nostd +2,328 B of flash, RAM 0. S2Q-1d did not pay it back. By body, with
S2Q-1e's target:

| body | base | tip | why it grew | target |
|---|---:|---:|---|---:|
| `lend_view` of an Interest | 478 | 1,024 | `report_lent_record` asks each record whether it is a kept Request, and is inlined in the read of each kind: each kind got a second hand, of a record only a Request can be | 478 |
| `lend_view` of a Declare, an Oam, a Push | 4,470 | 4,804 | the same | 4,470 |
| `lend_view` of a Request | 393 | 505 | the same, with the kept key's write | about 450 |
| `DirectSink::kept_request` | 0 | 411 | the default, the hand of a record of any kind, in a build that keeps no Request | 0 |
| `DirectSink::walk_lent`, with `hand_records` | 635 | 889 | the lend in place, which a sink that hands Requests apart reaches only where a caller set no stop | about 650 |
| `fragment_in_face` | 1,238 | 1,585 | `walk_lending_requests` inlined | about 1,250 |
| `walk_lending_requests` | 0 | 0 | one body out of line, for a rejoined message, a lean batch, a member's frame and a dropped one | about 250 |
| `DirectSink::lend_request`, `lend_left_request` | 306 | 437 | the lend of a Request a body of its own | 437 |
| `pin_walk` and others | | +173 | the fence of S2Q-2a and the calls a panic leaves ended | read at the tip |

No kind has an instance it had not: `lend_view` is one body for each kind's own reader, at the base
as at the tip, and each reader decodes another view. One body for all of them would put the largest
view under every hand, which is the stack S2Q-1 took. What is written again is the hand, not the
read, and a hand of a kept record belongs to one kind. S2Q-1e leaves it there, and has every walk of
a sink that hands Requests apart stop before each, whoever called it, so that sink's walk is built
with no lend in place.

The +680 is `join_patch`, `named_body`, `read_join` and `judge_join` read out of line from the
group's step since the step's closure is smaller; their one caller is the step, and with its
closure's -482 the move is +198. The +231 is S2Q-5's (`AppLinks::begin`). Stack: session 2's
peak 11,800 to 9,816 (query and warm 9,816, open 9,672, recover 9,672); `walk_lent`'s frame
976 to 1,072, which raises session 1's warm, query and declare and session 2's put by 96 B, none
of them a session's peak.

`inet_ntop` stays imported after S2Q-5: S2Q-5 takes the address's text off the dial only, and the
text of an address is still written by `TextOut::push_ip` where the build names
`host-address-text`: a group member's end (`face::member_end`), a group's destinations
(`app_link_table`), the group's log line (`host_group`, `AddrText`) and a websocket's host
(`ws_link`). The `sprintf` under it in the dial's chain was the C library's own, inside
`inet_ntop` (`___sprintf_chk`); wz's Rust calls none, and the one call of the `printf` family wz's
tree names is the C side's, Mbed TLS formatting a certificate's names (`snprintf`,
`wz-tls-mbedtls`), no step of S2's.

Images and stack at S2Q-1e (`42c44964a27`), against `cd00a9bd7de` **M**, static RAM +0 wherever an
image was read:

| what | S2Q-2a (`3bb1d7749c0`) | S2Q-1e | S2's target |
|---|---:|---:|---:|
| nostd, flash | +2,328 | +800 | 0 or less |
| pdef, flash | +3,780 | +1,648 | 0 or less |
| api, flash | +3,700 | not read | 0 or less |
| ship, flash | +4,140 | not read | 0 or less |
| the shared library with every feature on, `.text` | +15,648 | +4,480 | 0 or less |
| session 2's stack peak in that library | -1,056 (9,608) | -1,056 (9,608) | below 9,776, held |

In that library S2Q-1e left a Request's read (`lend_view`) at 2,566 B from 1,148. It keeps Requests,
so the read hands one record to two hands: the hand of a kept one, by the record's address, and the
sink's. Read by its calls, the second is there with the arm of every kind, a Push's, a Declare's, an
Interest's and a Response's, where at the base it was a Request's alone; the likely cause **E** is
that a record whose address went out has its kind read back out of memory. `Session::hand_push_apart`
(3,190 B) stands out of a Push's read, 2,951 B smaller, since a Request's read calls it too, and
`answer_member`, `keep_refused`, `dispatch_reply` and `awaits_answer` (658 B) stand out of line by the
same second caller. S2Q-1f makes the kept Request's record a value of its own. By body, with its
target:

| body | base | S2Q-1e | target |
|---|---:|---:|---:|
| library: `lend_view` of a Request | 1,148 | 2,566 | about 1,150 |
| library: `lend_view` of a Push with `hand_push_apart` | 3,718 | 3,957 | 3,718 |
| library: the four hands out of line | 0 | 658 | 0, inlined in their one caller |
| nostd: `walk_lending_requests` | 0 | 478 | about 390 |
| nostd: `walk_lent`, with `hand_records` | 635 | 561 | 561 |
| nostd: `lend_request`, with `lend_left_request` | 306 | 429 | the next step's |
| nostd: `lend_view` of a Request, `pin_walk` | | +216 | the next step's |

Left after S2Q-1f, for the steps after it: in the library `walk_lending_requests` (588), a group
member's Requests (`lend_member_records`, `lend_member_request`: 950 less the group step's 482) and the
readers of a JOIN (789); in nostd about 700 B, most of it the lend of a Request out of the walk.
`read_request` (+1,085) is `ChainAdmission::judged`'s closure (-1,096) moved.

At S2Q-1f (`4b679b67ca7`), against `cd00a9bd7de` **M**, static RAM +0 in each image: nostd +784,
pdef +1,568, api +1,440, ship +1,656 of flash; the library with every feature on +2,608 of
`.text`, session 2's peak 9,608. A query costs that library 15 more instructions, a receive 2 to 3
more, a declaration 8 fewer.

What is left is most of all the lend of a Request beside the walk. Three loops do one thing, walk to
a Request, lend it, walk on: `walk_units` over a datagram, with a body for each receive that reads
the `Frame`'s head again and builds the walk again to lend the one record (`lend_left_request`,
`lend_member_request`); `walk_lending_requests` over a payload; and `walk_lent_into` for a sink that
hands none apart. S2Q-1g keeps one, `walk_lending_requests`, over the walk it is handed, and every
receive uses it. A Request it lends lies above the loop's frame alone, the walk that stopped before
it having returned, so no receive has to return to the walk of the datagram for it.

A first form had the read of a message resumed at the Request lend it, one turn of a walk
(`driver_loop::walk_turn`). It was built and read at `fdd4104c19e`: nostd +896 against main, more
than S2Q-1f's +784, the turn written into the link's receive (`StreamFlow::receive` +923, less 536 of
the head's read inlined there) beside the loop. It is withdrawn.

The chosen form, step by step, flash against main `bd712704361` **M** and S2Q-1f's against
`cd00a9bd7de` **M**; static RAM +0 in each image read. The library is the one with every feature on,
its `.text` against `cd00a9bd7de` with main's own steps between the two in it; receives, queries and
declarations are instructions against `bd712704361`; a dash was not read:

| tip | nostd | pdef | api | library | a receive | a query | a declaration | session 2 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| S2Q-1f, `4b679b67ca7` | +784 | +1,568 | +1,440 | +2,608 | +2 to +3 | +15 | -8 | 9,608 |
| one loop, `523a245cf12` | +128 | 0 | -192 | -2,752 | +40 | -200 | +160 | 9,008 |
| the lend of a Request inlined in it, `2122fed8587` | - | - | - | -2,784 | +41 | -186 | +164 | 9,008 |
| a `Frame` walked before the loop, `8beebf7d502` | - | - | - | -2,336 | -9 to -8 | -177 | -20 | 9,008 |

The loop alone cost every receive the entry of a body that a frame with no Request does not need
(`walk_lending_requests` +56 a message). `driver_loop::walk_frame` walks a link's `Frame` and a
member's first and enters the loop only where that walk stopped before a Request; it costs that
library 448 B, in the link's and the group's read of a `Frame`. Session 1's peak is 6,488 as main's.
Session 2 is 600 B under S2Q-1f's 9,608 and 768 B under the compared library's 9,776. The program's
call that opens session 1 read 184 instructions more there, which was the dial's `begin_link` out of
line (below).

With main `4b5e47a8740`, which holds S2Q-1f, merged and `begin_link` left to the compiler, the
measuring session read `f2cdbebdf91` against that main **M**, over the simulator and over real
sockets: no line grew. A receive -11 instructions (sockets -8), a query -204, a declaration -12, the
call that opens session 1 -35, session 2 -29; session 2's stack 9,176 to 8,968, session 1's 6,440 as
it was. Flash of the same code over **M**: nostd -608, pdef -1,216, api -1,152, ship -1,760, static RAM
+0 in each. Added to S2Q-1f's reading that leaves nostd +176, pdef +352, api +288 and ship -104 against
`cd00a9bd7de`; the sum is not a reading of its own.

#### 4.0.1 What pays S2 back, by body

The library with every feature on, bodies S2 moved, bytes of `.text` read from the two libraries'
symbols **M** (`cd00a9bd7de`, S2Q-1f at `4b679b67ca7`, S2Q-1g at `8beebf7d502`):

| body | base | S2Q-1f | S2Q-1g | paid by |
| --- | ---: | ---: | ---: | --- |
| `walk_lending_requests`, with `lend_request` inlined at S2Q-1g | 0 | 847 | 976 | the one loop |
| `lend_left_request` | 528 | 402 | 0 | deleted |
| `lend_member_request`, `lend_member_records` | 0 | 950 | 0 | deleted; in its one caller |
| the group step's `read_one` | 4,875 | 4,393 | 4,773 | holds the member's records and a JOIN again |
| a JOIN's readers (`join_patch`, `named_body`, `read_join`, `judge_join`) | 0 | 789 | 0 | in `read_one` again, their one caller |
| a unit's read (`OnUnit`) | 2,715 | 2,715 | 2,345 | no Request asked at a unit |
| `DirectSink::walk_lent` | 9,069 | 9,162 | 8,740 | no apart walk beside it |
| `lend_view` of a Push, with `last_id` | 3,718 | 4,077 | 3,638 | a full room's fence out of line, once |
| `lend_view` of a Request | 1,148 | 1,106 | 1,106 |  |
| `call_pinned` | 3,128 | 3,015 | 3,015 |  |
| `pin_walk` | 2,189 | 2,278 | 2,278 | not paid: the fence of S2Q-2a |
| `keep_refused` | 0 | 215 | 215 | not paid: the Final of a refused Request, out of the Request's hand |
| **these bodies** | **27,370** | **29,949** | **27,086** | **-284 against the base** |

So the library is at 0 or less by its bodies. The images against S2's target of 0 or less: api holds
it and pdef holds it at `523a245cf12`; ship was not read there; nostd is +128 over, where three
bodies are left:

| nostd, `523a245cf12` | B | what is left |
| --- | ---: | --- |
| the loop and the walk (`walk_lending_requests` +335, `walk_lent` +222, `hand_records` -378, `lend_left_request` -306) | -127 | paid |
| the link's receive with the head's read inlined (`receive` +399, `frame_head_in_place` -536) | -137 | paid |
| `DirectSink::lend_request` | +163 | inlined in the loop by `2122fed8587`; read at the step's tip |
| `lend_view` of a Request | +130 | candidate S2Q-2b, which reads the key where the record holds it |
| `pin_walk` | +86 | S2Q-2a's fence; candidate S2Q-3, which gives each kind's call its own body |
| others | +13 |  |

What stands between nostd and 0 is the Request's own read and the pin's fence. S2Q-2b and S2Q-3
work on those bodies for the stack; that either pays these bytes is not shown, and what it takes is
estimated with its design.

Three outlinings were tried beside S2Q-1g (named S2Q-1h). The last id a full room is fenced at,
read out of line (`last_id`), took 439 B of the library and is kept. A JOIN's arm out of line
(`member_join`) read pdef +15 and api -26, and the dial's `begin_link` out of line read its four
bodies 4,224 B from 4,158, main's own change to that file in it, and cost the open's call its 184
instructions: both are taken back.

### 4.1 The chains that bound session 2 after S2Q-1

Read at `d1a058d6c76` **M**, the phases' peaks of session 2: open 10,312, recover 10,136, query
and warm 9,800, put 8,200, declare 4,824, close 4,040. The open's and the recovery's peaks are one
chain, the dial of a face's endpoint, below two different turns: `Session::open_links` (448) at the
open, `Session::row_turn` (272) at a lost link's redial. From `Session::look` down:

| frame (innermost last) | B | what it is |
|---|---:|---|
| `Session::look` | 480 | the session's look under its lock |
| `SessionState::look` | 3,056 | the life's carry loop (`link_life.rs`, `carry` inlined) with every effect of the engine's I/O inlined (`DirectIo`: the loss, the bring-up, the handshake's end, a dial given up, a face taken out, the dial) |
| `DirectFace::dial_endpoint` (`SessionRowOwn`) | 720 | the dial of the row's endpoint |
| `dial::held`, `InPlace::open`, its closure | 1,712 | the dial begun in the place its holder hands |
| `EitherLinks::begin_dial_on`, `AppLinks::begin`, `begin_at` | 1,568 | the program asked for a link at the address |
| `EndpointText::write`, `address_text`, `write_ip` | 400 | the address's text the program is handed |
| the host library's `inet_ntop` and its `sprintf` | 1,928 | the address written by the host library (`host-address-text`) |
| **from `Session::look` down** | **9,864** | |

S2Q-2 and S2Q-3 do not reach this chain: they take the query's pin and calls. Below the 8,900 B
target the recovery needs -1,236 of it and the open -1,412. The open's other chain, the link's
session placed (`place_link_session` under `begin_handshake`, below the same
`SessionState::look`), is the ST lane's (ST-8e1, ST-8d).

- **S2Q-4: the look holds its loop.** Each effect of the engine's I/O is carried by a body of its
  own, so the dial's chain holds the carry loop and the dial's own frame, not every effect's
  values at once. The measuring session read the frame slot by slot (Q5) **M**: 3,000 B of locals,
  1,522 named; the dial's arm alone uses 1,920 of them and reaches the frame's end, all of it on a
  group's join (`DirectIo::join`, `place_group_link`): `SessionInitParams` 1,088, two copies
  of 584, the group's open answer 184. Next reach the dial's bound read (`life_times`, to 2,588)
  and the bring-up (to 2,496). So S2Q-4 goes by those, each a step measured at its tip: the
  group's join out of the look first (about -560 **E**), then `life_times` and the bring-up, then
  the rest. `SessionState::look` to about 600 with the dial's frame at the end **E** (-1,800 to
  -2,600): the recovery about 7,700 and the open's dial about 7,900 **E**, the address's text
  still in them. It shortens the open's chain of a link's session as well, by the same frame. The
  params value itself, read where it lies, is the ST lane's (ST-8d); S2Q-4 moves bodies only.
  Written so, three bodies: the join, the dial's bound, the bring-up. Read at `b33b5335f45` **M**
  from `1d1e719dd69`: `SessionState::look` 3,120 to 688, the open 8,928 to 6,496, the recovery
  8,736 to 6,344, the close 4,104 to 3,400, and no line of instructions grew. The query is the peak
  alone, 8,968. Flash over S2Q-1g: nostd +16, pdef -288, api -32, ship +388. The rest of the
  effects stay where they are: the chains they lie in are 2,400 B under the target.
- **S2Q-5: a dial hands the program its endpoint's own text.** Why the dial writes an address,
  read by line: the program's transport opens a link it is handed by its locator's text
  (`AppTransport::begin_open`, `app_transport.rs`, the port's `open` call); `AppLinks::begin`
  reads the address of the endpoint (`kind_at`) and `begin_at` writes it back as text
  (`Locator::text`, `EndpointText::write`, `address_text`, `write_ip`, the host library's
  `inet_ntop` and its `sprintf`) to hand it. No log and no diagnosis reads that text. The program's
  links resolve no name (`SessionLinks::RESOLVES` is false, so the dial's plan reads the endpoint
  by `read_dial_address`), so the address written is always the one the endpoint's own text names:
  the write turns the text into an address and back. zenoh-pico writes no address at a dial: its open
  takes the locator's text (`vendor/zenoh-pico/src/link/link.c` @
  `z_result_t _z_open_link(_z_link_t *zl, const _z_string_t *locator, const _z_config_t *session_cfg) {`)
  and reads the address out of it; it writes one only for a peer's address it was handed by its
  socket (`vendor/zenoh-pico/src/link/transport/common/address.c` @
  `z_result_t _z_ip_port_to_endpoint(`) and for a debug line of a listen. S2Q-4 leaves these
  2,328 B in the chain, at its bottom under every dial. So S2Q-5 is a condition of the completion,
  not an option: the program is handed the endpoint's scheme and address as written, the address
  still read for the link's ends; a listen and a group's join keep `begin_at`. About -2,328 on
  both chains.

## 5. The steps

| step | change | deletes | estimate |
|---|---|---|---|
| S2Q-0 | withdrawn: the walk's place is read in every build of the engine (section 3.1) | | |
| S2Q-1 | a link's Request handed apart: the walk of a link's `Frame` stops before each Request and returns; the walk of the datagram lends it by `lend_left_request` in the link's lend and goes on | the Request's hand under the walk of a link's `Frame` (`walk_lent` and the run of Pushes' hand under the callback); `hand_kept` and `lend_kept_request`'s view inlined in `row_turn`; `keep_request`'s key room in `lend_view`'s frame | query 11,800 to 9,800 **M**; s2 to 10,312 |
| S2Q-1b | a rejoined message's Request lent apart from its walk (`walk_lending_requests`), and the store's kept Requests read by the lend's one read (`pull::lend_request`), the kept key written into the lent view (`LentView::name`, asked by `EachRecord::kept_key`) | the hand of a rejoined Request under the walk of its message; `lend_kept_request`'s own read of a Request (`read_request_view` inlined in `hand_kept_of`) and its rewrite of the key, `lend_kept_request` left the store's entry to the lend | images down |
| S2Q-1c | every Request lent by the sink's one lend (`EventSink::lend_request`): the walk of a sink stops before each, unread, and lends it in its place, or leaves it to its caller where the sink hands Requests apart; a group's walk of a datagram its transport keeps lends its member's apart (`KeptUnits`, `lend_member_request`); the store lends its kept Requests by the same lend (`LentWalk::kept`, `KeptHand`) | the walk's Request arm in every build (`EachRecord::READS_REQUESTS`); the hand of a group member's Request under the walk of its frame; `lend_kept_request` and `KeptRequest` | images down |
| S2Q-1d | the sink's lend of one Request one body for each sink (`EventSink::lend_request` out of line), which every walk and the store call; the store's kept Request lent through `DirectSink`, handed to its hand of a kept one (`EventSink::kept_request`) | the lend written again in `walk_lent`, `walk_rejoined_records`, `lend_member_records` and `lend_left_request`; `KeptHand` with its lend and its `lend_view` instance | -1,600 to -800 **E** |
| S2Q-1e | a kept Request's hand in the Request's read alone, none in a build that keeps none; every walk of a sink that handed Requests apart stops before each, and one body lends them for the callers that hold the whole payload (`walk_lending_requests`) | the kept record's hand in every other kind's read; the lend in place in that sink's walk; `LentWalk::apart` | -2,300 to -1,300 **E**, stack unchanged |
| S2Q-1f | a kept Request's record a value of its own, so a Request's read holds a Request's hand alone; a whole payload's walk makes what is left of it once | the hand of the other kinds in a Request's read; the second copy in `walk_lending_requests` | images -150 to -40 **E**; the library with every feature on -2,300 to -1,400 **E**; stack unchanged |
| S2Q-1g | every walk of every sink stops before each Request, and one loop for each sink lends them (`walk_lending_requests`), for a link's `Frame`, a member's, a rejoined message, a lean batch, a frame stepped over and a kept Request; a `Frame` is walked first and enters the loop only at a Request (`walk_frame`); a full room's last id out of line | `lend_left_request`, `lend_member_request`, `UnitReader` with its two readers, `EventSink::hands_requests_apart` and the walk that lent in place | nostd -608, pdef -1,216, api -1,152, ship -1,760 **M** over main `4b5e47a8740`; session 2 9,176 to 8,968 **M** |
| S2Q-2a | ST-8g: the pin's room a chunk of 8, no more than the most rows of a kind; a walk that fills it fenced at the last entity id handed out then, so its later pins reach the rows its first pin saw, as zenoh-pico's list taken under its lock; an aggregate's holders pinned a room at a time | the room of every row of a kind in each delivery's frame (808 to 80 B); `hand_routed_sample`'s one room for every holder | stack about -726 **E**, images +16 to +64 **E** |
| S2Q-2b | the key read where the lent record holds it | the key's room in `DirectSink::request` | stack about -210 **E** |
| S2Q-3 | ST-8h, as section 9.1 has it: a get's call, the reply to the session's own get, the query's one record | a get's call in `call_pinned`; the own get's reply in `send_reply`; `run_peer_queryable`'s copy of the record with its link's peer | session 2 8,968 to 7,864 **M** with the walk's hand of `89977fa7f96` (section 9.1), the images by the difference of two readings nostd +16, pdef -328, api -24, ship +24 |
| S2Q-4 | the look holds its loop: each effect of the engine's I/O a body of its own (section 4.1) | the effects of `DirectIo` inlined in `SessionState::look`'s carry: the join, the dial's bound, the bring-up | open -2,432, recovery -2,392 **M** |
| S2Q-5 | a dial hands the program its endpoint's own text, as zenoh-pico's open takes its locator's | the address written again under the dial (`begin_at`'s text for a dial, with the host library's `inet_ntop` under it) | about -2,328 |

Each step lands as it is ready and is read by the measuring session at its tip; its deltas go in
the row. Order: S2Q-5, then S2Q-1b, S2Q-1c and S2Q-1d, then S2Q-4 once the ST lane's steps that write the
same files have landed, then S2Q-2 and S2Q-3. S2Q-6 to S2Q-10 are section 9's: S2Q-9 after S2Q-7,
then S2Q-2b, then S2Q-8.

### 5.4 ST-8i withdrawn

ST-8i kept the link's write off the receive's frames by writing the reply into the face's open
batch under the callback and writing the link after the receive returned. It would take 496 B of
the chain at the cost of a reply reaching the wire only once the callback returned, where it now
leaves as it is made, as zenoh-pico's does. The send's layers are LC-7's; S2 writes no send path.

## 6. What the replacement deletes

- the hand of a Request under the walk of a link's `Frame`, with `walk_lent`'s frame under the
  callback (S2Q-1); under a rejoined chain, with `lend_kept_request`'s reader of a kept Request (S2Q-1b); under a group's walk, and with it the walk's
  Request arm in every build, and `lend_kept_request` with its consumer `KeptRequest`, the store's
  Requests lent by the sink's one lend of a Request (`LentWalk::kept`) (S2Q-1c);
- `hand_kept` inlined in `Session::walk` with `lend_kept_request`'s view in `row_turn`'s frame (S2Q-1);
- the lend of one Request written again in each walk that reaches it, and its instance for the
  store's own sink (S2Q-1d);
- the second and third loop that walk to a Request and lend it: `lend_left_request`,
  `lend_member_request`, the lend in the walk of a sink that handed none apart, and the question
  which sink does (`EventSink::hands_requests_apart`) (S2Q-1g);
- `keep_request`'s key room (`KeyexprBuf`) in `lend_view`'s frame (S2Q-1);
- the room of every row of a kind in each delivery's frame, with `hand_routed_sample`'s one
  room for every holder (S2Q-2a), and the key's `KeyexprBuf` room in `DirectSink::request`
  (S2Q-2b);
- a get's call inlined in `call_pinned`, the own get's reply inlined in `send_reply`,
  `run_peer_queryable`'s `QueryRef` copy (S2Q-3);
- the effects of the engine's I/O inlined in `SessionState::look`'s carry (S2Q-4);
- the address written as text under a dial (S2Q-5);
- the view of a Request under its queryable's callback (S2Q-7);
- the walk's, the unit's, the link's and the take's frames under the callback of a Query whose
  datagram its link keeps; a Request unfolded in `pin_request` for a host that pins its queries, beside
  the unfolding of one left as what it asks; and the hand of a Request left written in each walk's
  lend (S2Q-9).

The store (`parked`) and `leaves_request` stay: the store for a stream that owes answers (section
3), `leaves_request` as what decides whether a link that keeps its unit lends the Request now or
keeps the unit at it.

## 7. Completion

Judged at the last step: session 2 at most 8,900 B in every phase of the scene, under zenoh-pico's
8,960 B and the compared library's 9,776 B; one reader of a Request, the lend's, with no
`lend_kept_request` and no Request arm in the walk of any build (the three readers S2Q-1 leaves
are a state between its steps, which S2Q-1b and S2Q-1c end next, after S2Q-5 and before S2Q-4);
no old body beside its replacement; the four images not grown over the replacement; RAM not grown; every step's tests
green.

### 7.1 Tests

- S2Q-1, `wz-session-core`, `a_request_handed_apart_is_lent_after_its_walk_and_the_walk_goes_on`:
  a Push, a Request and a Push in one `Frame` are handed in that order, the Request after the
  walk's end; two Requests in one `Frame` are each lent after a walk, in order; a Request last in
  its `Frame` is lent before the next `Frame`'s Push; a link that keeps its unit and owes answers
  keeps it at the Request, and lends it on the next read once it owes none; a link that keeps
  nothing lends it even while it owes. Until S2Q-1g its CONTROL was a walk not lent apart.
- S2Q-1, `wz-capi-coop`, `a_push_between_two_queries_of_one_frame_keeps_the_frames_order`: a
  query, a Push and a query in one batch reach the first query's callback, the subscriber and the
  second query's callback in that order, each query's reply before its Final, the first query's
  answers before the second's. The tests of `reader-stops-for-room.md`, of a fragmented query and
  of a query between Pushes run unchanged.
- S2Q-1b, `wz-session-core`, `a_rejoined_request_is_lent_apart_from_the_walk_of_its_message`: a
  query sent as a chain and a put behind it; a sink is handed the query once with no walk under the
  hand, then the put, the CONTROL, within its `Frame`'s walk. The kept Requests' tests of
  `wz-capi-coop` (`reader-stops-for-room.md`, a fragmented query) run unchanged.
- S2Q-1c, `wz-session-core`, `a_members_request_is_lent_apart_from_the_walk_of_its_frame`: a
  query and a put in one `Frame` of a member are handed in order, the query lent apart, its
  frame's records ended once it is lent and again after the put; a datagram kept at a query its
  host leaves stops before it with nothing handed, and the next walk lends it and reads on. The group's query tests and the link's of `wz-capi-coop` run unchanged.
- S2Q-1c, `wz-session-core`, `a_kept_request_is_lent_again_under_the_key_it_was_resolved_to`: a
  kept query is lent once from its bytes under the key it was resolved to, on its channel at its
  band, the lend reading all of it; the bytes of a put are lent to no one. The kept Requests'
  tests of `wz-capi-coop` run unchanged.
- S2Q-1d, `wz-session-core`, `a_kept_request_is_handed_to_the_hosts_hand_of_a_kept_one`: a kept
  query is handed to its host's hand of a kept Request and not as a record; the CONTROL, the same
  bytes lent as a Request read now, is a record. The kept Requests' tests of `wz-capi-coop` run
  unchanged.
- S2Q-1g, `wz-session-core`, `lending_walk_tests`: a payload is walked past its Requests, each
  record handed once in order; one that may stop stops before a Request its host leaves or has no
  room for, and behind the last one it had room for; the records end at the transport message behind
  a Request; and each payload walked as a `Frame`'s (`walk_frame`) answers and hands the same as the
  loop alone. The CONTROLs above that were sinks handing none apart are gone with the question.
- S2Q-2 and S2Q-3: `stack-paths.md` sections 4.1 and 4.2.
- S2Q-4: what a look carries does not change; the life's tests (`link_life.rs`, `state_look_tests`)
  and the engine's open, redial and loss tests run unchanged.

## 8. Questions

- **Q1** (measuring session): zenoh-pico's executor chain at its peak in this scene, frame by
  frame, so section 1's "asked" rows and its 2,840 B are one reading.
- **Q2** (measuring session): session 2's second and third deepest chains in this scene (its
  open, a link's session), which bound it once S2Q-1 lands.
- **Q3** (main session): the query speed run at S2Q-1's tip, the instructions a query takes beside
  zenoh-pico's.
- **Q4** (measuring session): S2Q-1's tip read in the scene: answered, section 4 and 4.1.
- **Q5** (measuring session): `SessionState::look`'s frame read value by value: answered, section
  4.1.
- **Q6** (measuring session): the symbols whose bytes moved in S2Q-1's `.text`: answered, section 4.

## 9. The next share: the link's lend under the callback

The frames of the link's lend stay under the callback after S2Q-3, 1,408 B **M** (401462115c3),
read value by value where the run's debug information names them:

| frame | B | values |
|---|---:|---|
| `Session::walk_read` | 608 | `Option<(Walked, DirectSink)>` 184; a second slot of the sink's type, `DirectSink` 176; `RecordsLent` 96; 152 not named (spills, the calls' arguments) |
| `RowRx::take_held` | 160 | the link's lend; no value of 64 B or more named |
| `StreamFlow::receive` | 272 | no value of 64 B or more named |
| `OnUnit::call` (`dispatch_unit` inlined) | 368 | no value of 64 B or more named; `frame_in_place` now leaves it at a Request |

What a structure takes of it, each an estimate to be read: the sink built once and lent to the
walk, not held by value in the walk's answer beside a second slot of its type (-176 to -360); the four frames'
unnamed bytes are spills and arguments, which only a read of the three frames' code by the
measuring session can attribute. The share is about 1,000 B at most, which the turn could take only
by lending a kept unit after the link's lend returned, a second path for links that keep their
unit beside the one for links that keep none; the replacement does not make it.

### 9.1 S2Q-3: the query's answer, after S2Q-4

At `b33b5335f45` the query answered in its callback is the peak alone, 8,968 B **M**. Its largest
frames, and what S2Q-3 takes of each, by the values read from the source:

| frame | B **M** | what it holds for another path | taken by |
|---|---:|---|---:|
| `reply_query` | 816 | the reply as the session's own get is handed it (`LocalReplyView`, `ReplyRef`), which a reply that goes onto a link never makes | -368 **E** |
| `run_peer_queryable` | 704 | the query's record twice, the second to name the asker's link | -184 **E** |
| `walk_read` | 608 | the walk's hand twice: where it is made, and beside what the walk came to | -360 **E**, landed by `89977fa7f96` |
| `call_pinned` | 592 | a get's call (its reply, its row's sink), which no pinned row makes | read at the tip |

A get's call has one body (`call_get`), which each of its sources reaches with the reply or the
ended get; `Walk` names pinned rows alone. The subscribers' path loses the same bytes under its
callback.

The key's room in `DirectSink::request` (`KeyexprBuf`, 264, S2Q-2b) is not taken here. A key that
lies whole in the frame or in the peer's table needs none, so a body with the room, entered for a key
that is joined or is the session's own alias, would lower the frame for the others. It would leave
the joined key's chain as deep as now, and a call deeper: it lowers what the scene reads, not the
bound. S2Q-2b is decided on that ground, with the reading of S2Q-3 in hand.

The walk's hand is kept where it is made by commit `89977fa7f96` (row AO-rx-stack), which landed first
and whose form stands. S2Q-3 did the same in its fourth commit, so every reading below holds that
work, and S2Q-3's own deletions are the other three.

Read at `c3009ee8b0d` against main `4b5e47a8740` **M**, S2Q-1g, S2Q-4 and the receive note's rxs-W3 in it:
session 2's peak is 7,864 B, 1,104 under the 8,968 of S2Q-4 and 1,036 under the target; session 1's is
6,440 as it was. The target of the stack is met without S2Q-2b, whose one ground left is the
bytes of `lend_view` of a Request in nostd (section 4.0.1): it is decided with what
pays the images (below).

A receive reads +29 instructions at each of its three sizes. rxs-W3 with one-read's step 4a costs
it 116 at 8 bytes (`rx-session.md` section 2.4), S2Q-1g gives 11 back and S2Q-4 moves none. The 116 are
owed by IDLE-1, whose step gathers no wait where its link holds input. The four commits alone,
`a2dd3d9c671` against `8c2ca0422e8` **M**: session 2's stack 9,000 to 7,864, a receive -77 at each size, a
query -209, a declaration -154, session 2's opening again -482, no case worse.

The images of S2Q-1g, S2Q-4 and S2Q-3 together over main `399f0a003b8`, read at `e868451012b` **M**: nostd
-576, pdef -1,832, api -1,208, ship -1,348, static RAM 0 in each. What S2 costs in all is read on one
main in section 9.2. The bodies S2 left larger, from the symbols of the same receipts **M**, `cd00a9bd7de` to `4b5e47a8740` (S2Q-1 to S2Q-1f, with what other
lanes landed there) and then `399f0a003b8` to the tip:

| body | nostd | api | ship | what holds the bytes |
| --- | ---: | ---: | ---: | --- |
| `pin_walk` | +86 | +116, +35 | +85, +81 | the fence of a walk that fills its room (S2Q-2a) |
| `lend_view`, every kind | +131 | +92 | +90 | the Request's read (S2Q-2b); other lanes took 95 to 193 of these bodies since |
| `look` against `DirectIo`'s bodies of its effects | +16 | -46 | +265 | S2Q-4: each body's own entry and unwinding |
| `call_pinned` against `call_get` | -13 | -95 | -117 | paid by S2Q-3 |

What pays them is a step of its own, S2Q-6 (section 9.2).

### 9.2 S2Q-6: the bytes S2 left in the images

S2 on one main, `23e56125455`: the tip with every step of S2 to S2Q-3, less the tree with its 26
commits of code reversed, each against that main. nostd and pdef were read on both sides **M**. The api's
and the ship's reversed side was read there and their full side over `399f0a003b8`, where nostd and
pdef read the same to the byte, so those two are near and not a reading of one main. Static RAM 0 in
each reading.

| image | S2 reversed | S2 in | S2 |
| --- | ---: | ---: | ---: |
| nostd | -752 | -576 | +176 **M** |
| pdef | -1,536 | -1,832 | -296 **M** |
| api | -1,520 | -1,208 | about +312 |
| ship | -1,716 | -1,348 | about +368 |

What holds them, by the symbols, and what a step can take. The takes are read from the code of the
bodies and are estimates **E**.

| what | nostd | api | ship | taken by S2Q-6 |
| --- | ---: | ---: | ---: | --- |
| the read of a Request in a build that keeps none: it asked each whether it was a kept one, wrote a kept one's key into the view and held the hand twice (`lend_view`) | +129 | +92 | +90 | first: -118, -92, -90. The host says it keeps none (`EventSink::keeps_requests`) |
| `pin_walk`: which walk it is, asked four times of its place and its fence | +86 | +151 | +166 | second: -80, -100, -110. The place and the fence as one value, read once and written once |
| `walk_lending_requests`: the bytes left taken again at two places, and three ways out | | | | third: about -90 in each, decided on what the first two leave |
| `issue_order` and a group's `ask`, which S2 does not write: the compiler lays them out another way | 0 | +177 | +92 | no |
| `look` against the bodies of its effects (S2Q-4) | +16 | -46 | +265 | no: AO's division of the look writes it again |

Read with the first two in **M**: `0dc9544924d`, which holds S2Q-3 also, against main `9abbb284680`:
nostd -144, pdef -504, api -104, ship -168, static RAM 0 in each. S2Q-3 alone read +16, -328, -24 and
+24 over an earlier main, so the two give about -160, -176, -80 and -192 **E**; `lend_view` reads -128,
-92, -92, -90 of it **M**. By that S2 has left about +16 in nostd, +232 in the api and +176 in the ship
**E**, of which `issue_order` holds 177 of the api's and `look` 265 of the ship's. The third step is
therefore taken, as S2Q-6b: with those two apart, nostd and the api are still over.

`issue_order` read in the assembly of the api: the closure that asks a leg, a body of its own that
held `ask` inlined (204 B), is inlined in `issue_order` (+183) and `ask` stands out of line (+198). The
frame is the same 0x1e8. No line of either is written by S2.

Withdrawn: a group's join and the open of its session as one body, which gives at most 265 B back in
the ship alone and puts under the look the frame S2Q-4 took off it (opening -2,432, recovering -2,392);
and the key's room (S2Q-2b), which is stack and not code. S2Q-2b goes on as a step of the stack, after
the two steps that end a delivery's stay under the receive (section 10).

The stack is judged in the form of one thread too. There session 2 reads 8,152 B at `23e56125455` **M**
at a query answered, against 5,656 of the library compared (as read with main `cbb475cae40`). S2 is
complete there only at 5,656 or less in every phase; section 9.3 holds the chain and what each step
takes of it.

### 9.3 S2Q-7: a Query handed once its read has returned

What a queryable is called for is the values a Request states and slices of its frame, not the view
they were read from. `lend_request` has them (`RequestAsk`) left as `lend_view` reads the Request, and
hands them once `lend_view` has returned: V2 of section 10, by a record of its own kind
(`RecordView::Asked`) and not by a value the sink returns, so a sink that dispatches a record
dispatches this one. A sink says it takes one (`EventSink::takes_asks`); the C libraries' does. The slot
profile's did with this step and does not since S2Q-9: V1 of section 10 gives its dispatch the pinned
form. A publication sent as a Request is handed as its view, off which its subscribers are lent it, and
so is a Request whose key is a group member's literal, lent for the hand alone.

The chain of the form of one thread at its peak, a query answered in its callback, by the bytes of
the peak that lie in each frame: at main `cbb475cae40` **M**, at S2Q-7 with S2Q-6b (`1353706b82f` on main
`a7f89afbc80`, which reads 7,128) **M**, and what S2Q-9 and S2Q-2b leave of it **E**. The library compared
reads 5,656 there.

| frame | `cbb475cae40` **M** | S2Q-7 **M** | S2Q-9 **E** | S2Q-2b **E** |
| --- | ---: | ---: | ---: | ---: |
| the reply's send, under `reply_query` | 2,088 | 1,848 | 1,848 | 1,848 |
| `reply_query` | 496 | 496 | 496 | 496 |
| `send_reply` of the ABI, and the callback | 768 | 768 | 768 | 768 |
| `run_peer_queryable` | 704 | 704 | 704 | 704 |
| `hand` | 400 | 384 | 384 | 384 |
| `call_pinned` | 80 | 80 | 80 | 80 |
| `DirectSink::request`, in `hand_asked` from S2Q-9 | 784 | 752 | 880 | 624 |
| `lend_view` | 816 | 0 | 0 | 0 |
| `walk_lending_requests`, the ask in it at S2Q-7 | 176 | 480 | 0 | 0 |
| `OnUnit` | 368 | 368 | 0 | 0 |
| `receive` | 320 | 320 | 0 | 0 |
| `take_held` | 192 | 192 | 0 | 0 |
| `walk_read`, the ask's place in it from S2Q-9 | 128 | 192 | 432 | 432 |
| `row_turn` | 0 | 32 | 32 | 32 |
| peak | 7,320 | 6,616 | 5,624 | 5,368 |

The two that grow at S2Q-9 are taken from the pdef image, whose `request` of 736 B and `walk_read` of 256 read
864 (in `hand_asked`) and 496 at S2Q-9 **M**; the frames of the form of one thread are not read yet.
**S2Q-9 ends 32 B under 5,656 by that estimate**, S2Q-2b 288 under it. What is held twice widens it
**R**:

| what is held twice | where | to look for |
| --- | --- | ---: |
| the Query as an ask and again as a pinned query, which copied its slices and source info: gone with S2Q-13 (9.9) | `walk_read` and `request` | about 130 |
| a reply's parts, as the ABI reads them and as the engine sends them | `send_reply` 480 and `reply_query` 496 | not read |
| the query as the engine lends it and as the ABI shows it | `hand` 384 and `run_peer_queryable` 704 | not read |

**Two more paths of session 2 stand over 5,656** at `cbb475cae40` **M**: its open, 6,272, and its
recover, 5,936. They are one chain: the 13 innermost frames are the same, 5,568 B, under
`Session::look` (432 and 368) and, in the open alone, `open_links` (272). The largest of it:

| frame | open | recover | written by |
| --- | ---: | ---: | --- |
| `SessionTransport::begin_open`, the application's link opened | 896 | 896 | none |
| `LinkSupervisor::answer_dial` | 816 | 816 | OE-2b |
| `begin_on_side`, and as much in `begin_dial_on` | 720 | 720 | none |

The open owes 616 and the recover 280, so what is taken of the shared frames counts for both.
S2Q-8 takes it from the frames no step writes, after S2Q-2b.

At `78e6abb20fb`, with ST-8c, the open reads 5,824 B and the recover 5,488 **M**, and `begin_open` is
448 B. S2Q-8 takes the link's row, whose memory `take_row` may map, before the frame that keeps the
program's answer (`AppTransport::ask_open`), and has `AppLinks::begin` answer the dial whole, which
`begin_on_side` made of three parts and then moved into the side's.

Read at `ece50d03909`, S2Q-8 with one thread **M**: the open 5,904 B and the recover 5,696, over the 5,840
and 5,632 of main `a3c5f5a8c1c`. The mapping left the chain, and `ask_open` came into it with 416 B:
the due item, the retired runs and the loop that does what is due, of which an open's answer leaves
nothing but where the link was waited on or let go of inside the program's open. S2Q-8b takes the
answer in one hold of the table and what is due in another, out of line, as a send does
(`AppTransport::perform`). `begin_on_side` read 832 there, 112 more, for the dial it was then answered
and moved; the dial's frames are the open engine's step's (`open-engine-driven.md`). The open owes 248
and the recover 40; what S2Q-8b leaves of them is not read.

At `ece50d03909`, S2Q-8 alone, the open reads 5,904 B and the recover 5,696 **M**, 64 over the main
under each: `begin_open` fell from 448 to 64, `ask_open` stands below it at 416, and `begin_on_side`
grew from 720 to 832 by two copies of the dial, 60 instructions **M**. OE-2b1
(`open-engine-driven.md`, 8.1) hands the dial to its place through that body and takes the begin from
under `answer_dial`, 816. At its tip `30dba92ff3e` the recover reads 4,168 from 5,152, the two copies
read 0, and the open 5,344 as before **M**: there its deepest chain is the assembly's, which ST-8j2 and
ST-8j3 lower, and the dial's chain, 5,344 at `372dcaded9d` without OE-2b1 **M**, is read again where the
three stand together.

The images of S2Q-7 with S2Q-6b and the answer's commit under them, at `ba48229aba9` against main
`cbb475cae40`, which holds S2Q-3 and S2Q-6 **M**: nostd +1,040, pdef +1,648, api +1,648, ship +1,616,
static RAM 0 in each. The symbols that hold them **M**:

| symbol | nostd | pdef | api | ship |
| --- | ---: | ---: | ---: | ---: |
| `RequestAsk::of`, inlined in `lend_view` of nostd | in the next row | +986 | +986 | +1,029 |
| `lend_view` of a Request | +800 | +268 | +268 | +275 |
| `walk_lending_requests` | +209 | +689 | +689 | +737 |

S2 is judged at 0 or less in the four, so these are owed. S2Q-9 writes `RequestAsk::of` and
`walk_lending_requests` again and takes back all but 128 to 192 of them in three images and all in nostd
(section 9.4).

Not taken: a reply left where it lies and written once its callback has returned. It takes the six
frames of the socket, 608 B **E**, off the chain, and changes what the program is told: a reply the
link does not take is answered as sent, where zenoh-pico answers its failed send in the call. A reply
past the open frame is written in the callback all the same, so the bound does not move.
`query-replies-with-final` is that form, under its own name.

### 9.4 S2Q-9: the call after the receive

A queryable of a Query its link keeps the datagram of is called once the link's receive has
returned: none of the walk's, the unit's, the link's and the take's frames lie under its callback.

Every Request of a host that takes asks is unfolded once, each part written where it lies
until it is handed: the host's one place (`AskPlace`, `EventSink::ask_place`), in the frame that makes the
host. One body hands it (`EventSink::hand_asked`), whichever walk or read asks for it.

| the Request | handed |
| --- | --- |
| a Query of a datagram its link keeps, read by a face's read (`AskPlace::after_take`) | by the face's read (`run_rx`), once `take_held` has returned and before it reads or serves anything else |
| a Query of a datagram the link does not keep, of a group's datagram, of a rejoined message, or one the reader kept | by the walk that read it, once its read has returned, before the next record |
| a publication sent as a Request, a key that is a member's literal, a record of a batch the host holds itself | under its read, with the view it was read by |

The walk of a kept datagram ends at a Query it left, as it ends before a record its host has no room for
(`DatagramResume::at`), so the link keeps the batch at its front and the read goes on from there in the
same turn. The Query is not read again: the place borrows the datagram, which its link writes and lets
go of no sooner than its next receive (`LentDatagram::kept`). What this asks of the link holds in each:
the read slot of the face's row is held across the hand, so nothing else receives on it or ends it;
and a stream that is told of a pool for its receive takes the pool only once no batch is kept
(`StreamFlow::keep_pool`).

| what a program sees | before | after |
| --- | --- | --- |
| the order of records and callbacks | a record's callback returns before the next record is read | the same: the take ends at a Query, and the next one is made after the hand |
| a read made in the callback (`zp_read`) | reads nothing: a delivery marks its thread, and the reader's seat is taken | the same: the hand is a delivery, made inside the turn, under the seat |
| a read of another thread meanwhile | finds the seat, or the row's read slot, taken | the same: the turn holds both across the hand |
| a close made in the callback | ends the walk before the next record, and the link goes once the read has returned | the same |

`a_query_is_called_for_while_its_datagram_is_held` holds the first two,
`a_queryables_callback_that_closes_its_session_reads_its_query_until_it_returns` the last. One body in both
thread forms: the read is the same function in each. A link that keeps no input (lwIP, DTLS), a group and a
batch inflated to a buffer of its own stay on the hand under the walk, so their bound does not move
and is not claimed.

The four images at `cff2245b4f3` against its main `a7f89afbc80` **M**, so S2Q-7, S2Q-6b and S2Q-9 together,
beside what S2Q-7 and S2Q-6b owed over `cbb475cae40`. Static RAM is 0 in each.

| image | S2Q-7 and S2Q-6b | with S2Q-9 | taken back |
| --- | ---: | ---: | ---: |
| nostd | +1,040 | -48 | 1,088 |
| pdef | +1,648 | +128 | 1,520 |
| api | +1,648 | +128 | 1,520 |
| ship | +1,616 | +192 | 1,424 |

Of pdef's and api's +128, by the symbols **M**: `hand_asked` +908 with `request` (-438) in it;
`pin_request` -916, which reads no Request now, and `lend_view` of a Request +460, which does; `walk_read`
+117; the rest under 40 each but the projection's drop glue, -77. It counts in what S2 owes at its
completion.

### 9.5 What a face's row holds twice

Read on main `377c806f10f` **R**: values that wrap or repeat what a face's row or its link's record holds.
Their bytes are not read, and no step of S2 takes them yet.

| value | where | what holds the same |
| --- | --- | --- |
| `RowLink` | `crates/wz-runtime-coop/src/transport/state.rs` | the link's body lies in the row; it adds a second handle on the row's gate (`RowPlace`) |
| `LinkCells` | `crates/wz-capi-coop/src/engine/direct.rs` | the reader's waker, which the face's place keeps too (`FaceSite::tell_reader_or_next`), and the link's session, whose state is the link's record |
| `RowSend` | the same | one field, `RowTx` |
| `WRITTEN_ENDS` with `LinkTexts` | `crates/wz-session-core/src/face.rs` | the two ends of a row, written as text beside the row that names them |

### 9.6 S2Q-10: a datagram that ends in a Query is taken once

S2Q-9 has the link keep the datagram of a Query it left, so a datagram whose last record is the Query,
which is a query's usual one, was lent a second time for nothing. The take now ends such a datagram where
the bytes lie on until the Query is handed, and its link passes over it.

| where the batch lies | its last record a Query |
| --- | --- |
| the receive buffer the link has of its own, which its next receive alone writes | passed over, not lent again |
| a buffer of a pool, which another link may read into first | kept, as in S2Q-9; since S2Q-11 left (9.7) |
| a place of the stream's own, let go of as the receive ends | kept; since S2Q-11 left (9.7) |
| the buffer a link holds while the pool its session told it of waits | kept: the receive that takes the pool lets go of it |
| a batch inflated into the reader's buffer | kept: the buffer lies as long as the stop stands |
| a link that does not say (the provided form of `leave_lent`) | kept |

The link says it from inside the lend (`SessionDatagramLink::leave_lent`), and is asked only of a
datagram whose walk stopped, so a datagram with no Query left asks nothing. A Query with a record
behind it stops the walk as before: the datagram is kept, and read on from there.

The three images read at `48d1283af78` against S2Q-9's tip, with the commits that take back what a
received message paid **M**: nostd +176, pdef +256, api +256, static RAM 0. Of the instructions, read in
the form of one thread before this step **M**: a query takes 404 to 430 more than before S2Q-9, its link
asked to receive three times and not two; a message received 3 fewer. `a_query_that_ends_its_datagram_has_it_taken_once`
counts the lends and the receives of a query against a world whose links do not say the datagram
lies on, which costs one more of each. What the step leaves of the query's instructions is not read yet.

### 9.7 S2Q-11: the same in a pool's buffer and in a stream's own place

Read at S2Q-10, one thread, against main `98c14191105` **M**: session 2 peaks at 5,504 B, from 6,376,
under 5,656; a query answered costs 293 instructions more, and its link is still asked to receive
three times. S2Q-10's test counted over the simulator's links, which hold a buffer of their own. The
session measured reads into the pool its links share, and there the link did not leave the datagram:
the buffer went back as the receive ended, for any link of the session to read into.

The session now asks the link to leave the datagram (`SessionDatagramLink::leave_lent`), and the link
holds what it lies in past the receive, the pool's buffer or the place of a stream that holds its
input, until the session is done with the Query (`let_go_lent`), which the face's walk says once its
hand returned (`FaceRx::let_go`). Under the callback the buffer is held as it was when the callback ran
inside the receive. A callback that unwinds leaves it held until the link's next receive. Not left:
a datagram its socket lent where it queued it, which the socket has back as the lend ends.

The count is held over a stream link of a session with a pool of one buffer
(`tests::app_step::a_query_over_a_link_of_a_shared_pool_is_read_once`): one unit a query, two where the
link leaves nothing, and the other link's next put unread where the walk does not let go.

The images, with S2Q-10, against main `4023e06d37b` **M**: nostd +128, pdef +416, api +416, RAM 0.
Read at `b4d6a6601e3`, two threads, against main `98c14191105` **M**: a query answered 28,224 to
28,208 instructions, 298 of S2Q-10's gone, and its link asked to receive twice.

### 9.8 S2Q-12: what a receive and an idle read were asked more

The same reading **M** has a put received at +4, recovery at +142 in session 2 and +106 in session 1, and
the links up at +109 and +75. The growth is in three bodies: the walk of a face's read (+91 of the
142), the receive's end (+42) and the unit's hand (+13). A walk that took a message is 6 fewer there, so
the walk's share is of the reads that find nothing.

Read from the machine code of `pico-default` **R**, a walk that took nothing went through the joined
causes of its serve, 25 instructions from the take to the serve, and asked a session in its handshake
twice whether it completed. It asks nothing now after such a take: 8 instructions to the serve. The
receive's end put the spent places to 0 for a batch left and one not left, and asked of the left one
apart; a left batch keeps them now, as a buffer of the link's own does, until `let_go_lent` puts them to
0 and gives the buffer back, and the end asks one question more than it did before S2Q-11.

The images, with S2Q-11, against main `d930f3885dd` **M**: nostd -64, pdef +192, api +192, RAM 0.

Read at `6c4383280a5`, two threads, against main `98c14191105` **M**:

| | `98c14191105` | S2Q-11 | S2Q-12 |
| --- | ---: | ---: | ---: |
| a put received | 3,622 | 3,626 | 3,609 |
| a batch of puts received | 6,862 | not read | 6,839 |
| the same, each with a timestamp | 16,254 | not read | 15,430 |
| the same, each with an encoding | 16,208 | not read | 15,346 |
| a query received | 12,569 | not read | 12,537 |

Recovery is at +1 in session 2 and +58 in session 1, and the open's links phase at +158. Still over the
main: the unit's hand +4, whose body ST-8 writes, and the stream's receive +3.

### 9.9 S2Q-13: a pinned query is shown by what its Request asks

What a queryable is shown of a Query was held three times: in the ask its reader left (`RequestAsk`),
in the pinned query, which copied each part of it out of the lock's hold, and in the record the
callback reads (`QueryRef`). The pinned query now borrows the ask's parts where they lie
(`AskedQuery`), as it borrows the frame: the place outlives the call. The two pins with no ask, a
Request the copying receive decoded and the session's own get, write one in a room of their caller's.

A Request is asked whether it carries a publication before the session is taken for it. Its body went
to a call that took the hold and gave it back for every Query; now a publication's subscribers are
handed it first, and the session is taken once for the Final, as before.

| symbol of pdef | S2Q-12 | S2Q-13 |
| --- | ---: | ---: |
| `Dispatch::pin_request` | 1,367 | 1,102 |
| `DirectSink::hand_asked` | 908 | 814 |
| `DirectSink::publish_request` | 170 | 141 |
| `Session::run_peer_queryable` | 347 | 382 |

Of `hand_asked`'s frame, which stands under a queryable's callback, 128 B go: 808 to 680 in pdef **M**.
The form of one thread is not read.

The images **M**, S2Q-12's reading less this step's: nostd -48, pdef -416, api -416, RAM 0. What S2 owed,
S2Q-6b to S2Q-12 added up over the mains each was read on: nostd +64, pdef +576, api +576. S2Q-9 is not what
pays them, as the rows of S2Q-11 and S2Q-12 first said: it gave back S2Q-7's. S2Q-14 is to pay the +16, +160
and +160 left.

### 9.10 S2Q-14: the Query a walk leaves lies in its row

The ask a walk leaves for its host (`LeftAsk`, 224 B) lay in the frame of the face's walk, under every callback of
every record, a Push's among them, which has no ask. It lies now at the end of the face's row
(`RowBody`): one room a row, which the holder of the row's read slot alone reaches, so two readers of two
rows never share one and two of one row never run at once. A link holds 224 B more of heap for it.
Nothing writes it before the link's first Query (`a_links_room_for_a_query_is_written_by_its_first_query`); the pages
after an open are below.

The bytes S2Q-13 left owed are paid by what a query's arrival did twice:

| was | is |
| --- | --- |
| a row found for the Request, then found again for its QoS and the replies it accepts | written by the hold that takes the row (`FinalHolds::arrive_answering`) |
| an `Arrival` that ended marked so, then dropped by a body that asks the mark | consumed, with no drop |
| a refused Request kept beside the dispatch and answered after it | its Final left as it is refused |
| the walk of a hand-out moved into the frame that calls | borrowed from the frame under it |

Frames in pdef **M**, a reading of the machine code:

| frame | S2Q-13 | S2Q-14 |
| --- | ---: | ---: |
| `Session::walk_read` | 440 | 232 |
| `DirectSink::hand_asked` | 680 | 584 |
| `Session::pin_and_call` | 136 | 88 |

A put's chain has the first and the last of them, a query's the first two.

Painted at `89dfe61b691` beside `96fb4cd3be7` **M**, session 2 of the main scene, in bytes. The difference holds what the
merged main brought too:

| phase | two threads | | one thread | |
| --- | ---: | ---: | ---: | ---: |
| a query answered, the deepest | 6,008 | 5,704 | 5,288 | 4,968 |
| open | 5,384 | 4,168 | 5,264 | 4,344 |
| a put received | 5,464 | 5,144 | 4,584 | 4,248 |
| recover | 5,464 | 5,144 | 5,072 | 4,248 |
| declare | 4,008 | 3,960 | 3,848 | 3,832 |

A query takes 27,630 instructions from 27,940 with two threads, 25,734 from 26,197 with one. The memory after an open
is 164,288 B from 184,768, and 147,904 from 156,096.

The images of the whole branch, S2Q-12 to S2Q-14 with the closing of links under them, against main
`80bf85885ad` **M**: nostd +56, pdef +64, api +144, RAM 0. S2Q-13 read against `c1f7a59a090` nostd +72, pdef +480,
api +544; the step's own figures in its row are the difference of the two, over two mains.

### 9.11 S2Q-15: one walk reads every record of a Frame, and is run once the take returned

Step a is built, step b is not. Frames are the measuring lane's, the form of one thread at `a1389efb227` **M**;
what is to come of them is a difference of frames and no reading **E**.

A put received peaked at 4,248 B with one thread at S2Q-14 **M**, against 1,688. Of the frames over its callback,
five hold only how the bytes were read:

| frame | bytes | what of it the callback needs |
| --- | ---: | --- |
| `take_held` | 192 | nothing |
| `StreamFlow::receive` | 320 | the bytes, which lie in the link's buffer |
| the call of a unit (`OnUnit`) | 368 | the Frame's channel, sequence number and priority |
| `walk_behind_front` | 576 | nothing |
| `lend_view` of the Push | 592 | the Push's view |

**Step a, one walk.** The walk of a Frame stopped before each Request, one body read and handed it, and a loop over
the two went on. The reason to stop was the Request's view, which lay under its queryable; since S2Q-7 and S2Q-9 a
Query is handed after its read returned, so the walk can read it and hand it itself
(`EachRecord::request_read`). The loop is gone and each record is read by one body.

**What fills `walk_behind_front`.** 576 is 520 of frame, 48 of saved registers and the return address. The sample a
kept Push is compared with (`SampleRef`) takes 192 of it, a reader's cursor 64 twice, the key's view 56 and the
records' hand 72. All but one cursor and the hand are `RepeatedPush::keep`'s, which reads a Push's bytes again after
the walk handed it: it is a body of its own now, off every callback's chain. About 366 leave the walk **E**, for a
Push and for a Declare alike. The frame of the speed build at this step is not read.

**What a does not move.** `lend_view` of a Push keeps its 592. Handing a Push after its read, as a Query is, takes its
view into the row: `PushRead` is 512 B against the 216 of the room a Query is left in, 296 more of heap for each link.
It is left to the third step, which gives the view, the key's row and the sample one room.

**The scenes that are over.** One thread, session 2, against 4,152, the chains read on main `57d5640d7da` **M**. The
walk's frame is 592 there, so about 382 leave it, or 366 by the frame of `a1389efb227`; the smaller is taken:

| scene, phase | peak **M** | with step a **E** | whose chain |
| --- | ---: | ---: | --- |
| watch, open | 4,424 | 4,424 | the open's (`place_in`, `state_input`), no frame of the receive in it |
| second, open | 4,264 | 4,264 | the open's |
| second, warm-reset | 4,280 | 3,914 | a put received, `walk_behind_front` in it |
| built, warm-publisher-schema | 4,408 | 4,042 | a Declare received, if the chain listed is the peak's: its frames sum to 3,304, not 4,408 |

So step a does not bring the cell under its limit: the open of the watch scene holds it (4,552 in the official run),
and that is the open's lane to move. Of the receive it is enough for a put, and for a Declare if the chain is the one
listed. Step b takes three frames more off the same chains, 928 at that main.

**The library's code.** The release of two threads, functions both products have, `4b5e47a8740` against
`57d5640d7da` **M**:

| body | was | is | what it is |
| --- | ---: | ---: | --- |
| `DirectSink::walk_lent` | 9,162 | 167 | held the next two inlined |
| `DirectSink::take_repeats` | in it | 4,939 | the repeats of a Frame's front |
| `walk_behind_front` | in it | 2,555 | the walk of the records behind them |
| `repeated_push::read_body` | none | 1,037 | new work: a repeat known by its body's header |
| `walk_lending_requests` | 618 | 959 | the loop over the walk |

The first three are one body in three parts, 1,501 less than it was; no old body stands beside them. The five together are
123 less. Step a deletes the last, 959, whole; what the walk grows by for reading a Request is 165 in the pdef image and
is not read in this library.

**The images** of step a over main `57d5640d7da` **M**: nostd -544, pdef -816, api -816, RAM 0. `ship` is not read.

| | lines of code added | deleted |
| --- | ---: | ---: |
| step a, product | 69 | 387 |
| step a, tests | 93 | 88 |
| step b, product | not counted | not counted |

Step b is there for the 880 B, and deletes the wait of a Query for its take. Its lines are stated with the count of a
burst, before it is written, and where it adds more than it deletes, why.

**Step b, after the take.** The unit's call answers a Frame with where its records begin, and the face's
read walks them once the take returned: 192, 320 and 368 leave the chain of every record, a repeated Push
among them, whose limit no other step reaches. Then no record waits by itself.

The bytes lie in a buffer the link holds past its receive until the reader says it is done (`leave_lent`,
`let_go_lent`), as they do for a Query since S2Q-11 **R**.

**What has to be shown before it lands.**

| to hold | by |
| --- | --- |
| records reach the host in the order of the wire, a repeat behind a new Push among them | a test over a batch of both |
| a run of Declares takes the session once | the count of holds a Declare run has today |
| a record that does not decode ends the link as it does now, those before it handed | the walk's error tests |
| the link goes on at the end of the records, which a Frame does not state | a batch with a transport message behind its Frame |
| a burst of Frames in one read costs no more | the count of a burst, first; if it does, step b waits |

**The receive a query was asked once more.** S2Q-9 had a query's link asked to receive three times and not two; S2Q-10
and S2Q-11 took that back (9.7), and step b keeps it so: the walk after the take tells the link where the
records ended, and does not ask it to receive for that.

**What goes with step b.** The wait of a Query for its take (`AskPlace::after_take`, `waits`), the stop of a walk inside
a Frame at a Query, and the hand after each take (`hand_left`).

**The third step.** `hand_lent_push_held`, 1,024 with two threads: the row a key is composed in, 264, and the sample, 176,
which can lie in one room of the row with the Push's view.

**A query with a policy** took 294 instructions more at `705ac2c67ac`, as a plain query did (283). The plain query came
back to where it was and that one did not; the cause is not read, and the cell is won.

## 10. After S2: a Request's view under its delivery

A client of the slot profile answers a query below `lend_view` of the Request, a frame of 568 B in the
hosted reading of 2026-12-23 of `zephyr-client-fixed`, whose bound of 4,112 B is over its stack of
3,904; the kit's highest reading is 2,608, and calls no rule names are left in the chain, so the bound is
not proved. `walk_lent`, 104 B there, is off the chain with S2Q-1g: to be read again at its landing.

Read from the source **R**; no value's size was read on that target.

| value | made by | what the delivery reads of it | where its bytes lie |
| --- | --- | --- | --- |
| `RequestRead::view`, the envelope | `read_request`, into `lend_view`'s frame | the id, the target and the QoS, read before the first queryable is called (`read_envelope_extensions`) | by value |
| the key's view | the same | the key, resolved before the first call | the frame, the peer's table, or `KeyexprBuf` |
| the Query's view with its kept entries | the same | parameters, attachment, source info, value (`AskedQuery::of`) | slices of the frame |
| `RequestRead::wire` | the same | nothing: a reader that keeps the Request reads it | the frame |
| `KeyexprBuf` | `dispatch_lent` | a key joined of an alias and a suffix | the room |

So the delivery needs of the view its id, its target, its QoS and slices of the frame, and
`pin_request_in_place` already makes that value (`PinnedQuery`) for the engine of the C libraries.

| candidate | what it changes | what it takes off the chain | what stands in the way |
| --- | --- | --- | --- |
| V1: a Request read to a pinned query, delivered after its read returned | the slot profile's dispatch takes `pin_request_in_place`, and `lend_view` returns before a queryable is called | `lend_view`'s 568 B, less the pinned query | the projection's slices are lent for the view's life and must be for the frame's; the key's room moves to the frame that calls |
| V2: V1 for the engine of the C libraries | `DirectSink::request` returns its pinned query to the loop | `lend_view` and `request` under the callback of session 2 | the room of the pinned calls and the group's hold live in `request` |
| V3: the view narrowed where it lies | the Query's entries kept as their slices alone | the difference of the two forms | the codec's document keeps the entries, so SCE's change |

V1 is first: where every caller of `dispatch_record` can take the pinned form, it deletes the second
dispatch of a lent Request (`dispatch_lent`, `fire_lent_query`), which reads the pinned one's rules. The size of `PinnedQuery` on
the target is to be read before its saving is stated. The answer's send below the queryable is
another lane's.

### 9.12 S2R-1: a turn of the declarations holds one whole change

The open of session 2 with one thread peaks where the declarations already standing are told to the link that came up.
At `04cb09da9b4` it is 4,168 B **M**, 16 over the limit of 4,152, and on main `0db17f6ad93` 4,200 **M**. Two frames of
that chain, as the measuring lane read them **M**, and what lay in them **R**:

| frame | bytes | what lay in it past its own work |
| --- | ---: | --- |
| `Replays::tell_owing` | 416 | the end of the transfer, held as a whole `Change` for the one id it says |
| `write_owed` | 496 | two whole `Change`s: the one it hands, and the key expression's message beside it |

A `Change` is 104 B with the parts of a group, of liveliness and of a link's key forms **M**. A key expression's message is
an id and a text, 24 B **M** by the test that holds it, and the end of a transfer says nothing the send does not know.

So the message beside a change is a `KeyMessage`, in a walk and where a made row is told straight to a face. The end of a
transfer is what `send_change` sends when it is given no change, and `Change::Final` is gone. About 80 B leave `write_owed`
and 70 to 110 `tell_owing` **E**: the frames of this step are not read, for the form of one thread is the measuring lane's to
build. `Replays::tell_made` still reads the key's change and the entity's whole, one beside the other.

**The images** over main `50cb40bbcc9` **M**: nostd -4, pdef -32, api -48, RAM 0. None of the three has the chain: each
tells a change as it is made and keeps no account of what a peer was told, so the bytes are the kind that left `Change`.

| | lines added, comments among them | deleted |
| --- | ---: | ---: |
| S2R-1, product | 110 | 95 |
| S2R-1, tests | 37 | 26 |

No body stands beside the ones it replaces, and nothing is held at run time that was not.

### 9.13 S2R-2: a declared entity's row lies in one place

Below every declaration stand the send and what it tells, so what `declare_row` holds is under the peak of session 1's
declarations. At `30eff23f9d0` that chain is 3,544 B in the scene that watches declarations **M**, `declare_row` 544 of it
and `tell_made` 608 **M**, against the 2,840 session 1 is to stay under. What lay there more than once, as the api image's
instructions and the measuring lane's table of an earlier tip place it **M**:

| value | bytes | how often it lay in `declare_row` |
| --- | ---: | --- |
| the row a refused declaration takes back | 88, 80 with one thread | four times: the answer of `undo`, two on its way, the place it is let go from |
| what the tables' step answers | 40 | twice |
| what the declaration asks (`RowAsk`) | 48 | twice, once with the step's closure |

So `undo` writes the row to its caller's place, the tables' `declare` is lent the ask, and the step's answer is read where
it lies. `undeclare_row_as` and the end of a set of rows are handed the row the same way. `tell_made` holds one whole
`Change` (104 B): a key waits as its `KeyMessage` (24 B) while the change of the entity it is for is read, and a key whose
entity is told nothing or goes apart is read again and told alone.

| frame, the api image | before | after |
| --- | ---: | ---: |
| `declare_row` | 584 | 328 **M** |
| `undeclare_row_as` | 536 | 264 **M** |

The frames in the one-thread library, `tell_made`'s among them, and the peak of the scene are the measuring lane's to read.
None of the three images has `tell_made`.

**The images** over main `6f0bd337c4b` **M**: nostd -496, pdef -412, api -928, RAM 0.

| | lines added, comments among them | deleted |
| --- | ---: | ---: |
| S2R-2, product | 102 | 75 |
| S2R-2, tests | 23 | 7 |

Nothing stands beside what it replaces. What the chain has yet to give is in the next steps: the admission's frame is still
under the send (S2R-3), an Interest is made twice on its way (S2R-4) and the options read stay under the declaration (S2R-5).

### 9.14 S2Q-16: a reply is handed once its read has returned

A get's callback ran at the bottom of the walk that read its reply. In the one-thread library at `7b92df0fe0d` a reply
peaks at 3,960 B on the main thread and the end of a request's replies at 3,528 **M**, against 3,528, 3,256 and 3,000 for
the scenes of session 1. Five frames of the reply's chain, 1,920 B, and as many of the end's, 1,376, hold only how the bytes
were read: `take_held`, the link's `receive`, the call of a unit, `walk_behind_front` and `lend_view` of the record **M**.

A Query has been left in the row's room and handed after the take since S2Q-9 and S2Q-14. A Response and a ResponseFinal
are now left there too, as what they say (`ReplyAsk`, and the end's own view, which borrows the frame alone), the view they
were read by let go of. What the body of a reply says is the one value a Push's delivery reads too (`LentBody`), which
borrowed the view for three of its fields and borrows the frame alone now; the frames of a Push do not move by it. Three
replies are still handed under their read, for what they say does not outlive it: a Put sent as slices, a Response that
carries a timestamp stack, and a reply a group's member keys by its literal text.

The room grew by 8 bytes a link on 64 bits, for the kinds it holds had no spare value left to be told apart by; a build
compared the two asks alone and did not see it. S2Q-18a's base takes it back, and the build now compares the whole of what
is left with a Query, its record and whether it was kept. An open writes no page more.

| frame, the api image **M** | before | after |
| --- | ---: | ---: |
| `lend_view` of a Response | 712 | 664 |
| `lend_view` of a Request | 744 | 728 |
| `lend_view` of a ResponseFinal | 152 | 200 |
| `AskPlace::leave` and `ReplyAsk::read_said` under it, returned before any callback | none | 88, 208 |
| `hand_asked`, over a reply's callback now too | 584 | 472 |
| `hand_reply` | 696 | 872 |

A reply's callback stands over `hand_asked` where it did not, and `hand_reply` is 176 larger, for the reply it reads off
its place is a value of its own there. With both added, a reply on the main thread comes to about 2,690 and the end to about
2,620 **E**: the frames taken off are the one-thread library's and those added the api image's, so the sums are the measuring
lane's to read. A reply that names its source peaks in its read, not under its callback, and this step takes 48 of it: its
3,744 is S2R-8's.

What it costs: a datagram whose reply and end arrive in one batch is taken once more, for the walk ends at the record it
left. That is about 260 instructions **E**, and is not measured.

**The images** over main `1ad0159f047` **M**: nostd -32, pdef +1,328, api +1,216, RAM 0. The api image by symbol:

| | bytes |
| --- | ---: |
| `AskPlace::leave`, each kind written where it lies | +1,076 |
| `ReplyAsk::lent`, the reply under its key | +833 |
| `ReplyAsk::read_said`, the body and the chains | +540 |
| `hand_asked`, the hand of a reply and of an end | +478 |
| `hand_query` and `walk_lent` | +217 |
| `PublicationBody::lent`, a body's parts off its view | +122 |
| `hand_reply` | -933 |
| `lend_view` of a Request, a Response, a ResponseFinal and a Push | -1,001 |
| `decode_responder_ext_body` and `hand_lent_push_held` | -157 |

No old body stands beside these: the one reader of a reply (`ReplyAsk`) serves the registry's lent path, the hand past the
read and the reply whose key is too long for the room. What is left over is the record written to its place and read back
from it, which a call under the read did not do. S2R-8 is to pay it: a Response read straight into its `ReplyAsk` needs
neither the view `read_response` fills, 2,042 B **M** of code, nor the second pass of `read_said`. That is a design and
its bytes are not worked out.

| | lines added, comments among them | deleted |
| --- | ---: | ---: |
| S2Q-16, product | 703 | 399 |
| S2Q-16, tests | 336 | 37 |

### 9.15 S2Q-18a: the place of a stream stays held between two records left in it

S2Q-16 ended a take at each record it left, and each take held the stream's place, read one batch and let go of the place
again. In the one-thread library a stream of 16 queries, whose replies and ends lie as 32 whole batches in one place, took
2 takes before it and 32 after, and 212,331 instructions against 193,453 **M**.

The place now stays the link's while another batch lies whole behind the record left there and the walk reads on: the next
take goes on at `spent`, with no hold and no let go between. It is let go of behind the last whole batch, where the walk ends
before the link's input did, and where the link is dropped. A link closed meanwhile is read out once the place is let go of.
The frames a callback stands over are the ones it stood over.

Where the place starts is 8 bytes more of the link's receive half. The buffer's length became a word of 32 bits, what lies
behind the last batch one byte, and the flag of a batch left there went, so the half is as large as it was on 64 and on 32
bits, and 8 smaller on 64 where no stream holds places, by the fields' sizes **E**.

| 16 queries, instructions **M** | `1ad0159f047` | before | after | the reference |
| --- | ---: | ---: | ---: | ---: |
| query-stream, one thread | 193,453 | 213,035 | 206,344 | 251,643 |
| stream-query-policy, one thread | 191,045 | 210,591 | 203,900 | 207,291 |
| stream-querier-policy, one thread | 191,413 | 211,151 | 204,460 | 207,291 |
| stream-reply-error, one thread | 183,933 | 203,531 | 196,840 | 190,593 |
| stream-reply-error, threads | 191,551 | 211,453 | 204,762 | 220,913 |

The step gives back 6,691 of the 19,598 lost, 9,455 having been expected of it, and stream-reply-error with one thread still
loses by 6,247. A take of its own for each record costs what is left on this side: the receive 4,174, `take_held` 1,854 and
the walk 1,776, against 1,851, 56 and 94. The hand of a record left is the rest. The next step is to take 6,247 of them.

**The images** over `7056f5263f6` **M**: nostd +48, pdef -36, api -36, RAM 0. The nostd holds no place and pays 48 for the
packed state of its receive.

| | lines added, comments among them | deleted |
| --- | ---: | ---: |
| S2Q-18a, with its tests | 249 | 108 |

### 9.16 S2Q-17: a reply is handed from where it was read, each kind under its own frame

What a reply says was written to its place, read back into a record of its own, and that record copied once more before the
get's callback was called over it. `hand_reply` now completes the record where `ReplyAsk::lent` made it and hands that one.
A library that lends alone keeps no owned projection, so a reply it could not lend is left with its id and no view, and the
second reader of a Response's view is not built.

A reply and the end of a request's replies were handed under the frame a Request is handed under, for one body handed the
three. `hand_asked` now only tells an answer from a Request and goes on to a body for each. With the answer's body called
from the Request's, a reply's callback stood over 1,648 bytes in place of 1,600 **M**; the two had to stand apart.

| frame, the api image **M** | before | after |
| --- | ---: | ---: |
| `hand_asked` | 672 | 8 |
| a Request's hand | in `hand_asked` | 656 |
| an answer's hand | in `hand_asked` | 192 |
| `hand_reply` | 928 | 800 |
| under a reply's callback, of these | 1,600 | 992 |
| under a query's callback, of these | 672 | 656 |
| `ReplyAsk::lent` and `ReplyAsk::read_said`, returned before the callback | 240, 216 | within `hand_reply` and `leave` |

**The images** over main `00b358ab6ac` **M**: nostd +16, pdef -636, api -604, RAM 0. The nostd's 16 are
`hand_lent_push_held`, whose body's parts are written into a place it lends; they are S2Q-19's to pay with S2Q-18a's 48. The
two hands apart cost 48 of the api image, which was -652 without them. The instructions are not measured.

Of S2Q-16's 1,328 bytes the pdef has 656 left to pay after this step and S2Q-18a's 36.

| | lines added, comments among them | deleted |
| --- | ---: | ---: |
| S2Q-17, with its tests | 218 | 90 |

### 9.17 S2Q-19: a reply passes through as few bodies as before it was left

S2Q-16 took the frames of a read off a reply's callback and paid in code: a reply passes through four bodies more, and three
that served a whole place run once for each record. The cells of a stream's queries lose by the lines of code they fetch,
and the lines of data did not grow. Other landings lie between the two commits; these bodies are the step's. Code lines a run of 16 queries misses, the mean of twenty link orders **M**:

| | stream-query-to, one thread | | stream-query-policy, threads | |
| --- | ---: | ---: | ---: | ---: |
| | `1ad0159f047` | `29c6441c7ad` | `1ad0159f047` | `29c6441c7ad` |
| `hand_asked` | 0 | 62 | 0 | 104 |
| `ReplyAsk::lent` | 0 | 88 | 0 | 125 |
| `ReplyAsk::read_said` | 0 | 63 | 0 | 64 |
| `AskPlace::leave` | 0 | 43 | 0 | 48 |
| `take_held` and `walk_read` | 16 | 40 | 17 | 67 |
| `receive_placed` and `let_go_lent` | 29 | 56 | 46 | 73 |
| `hand_reply` | 117 | 82 | 185 | 143 |
| `decode_responder_ext_body` | 23 | 0 | 20 | 0 |
| all code lines | 5,986 | 6,616 | 7,565 | 8,656 |
| all lines | 6,119 | 6,753 | 7,754 | 8,808 |
| the reference, all lines | | 6,625 | | 8,293 |

RXS's step 5d-1 reads on in the unit a record was left in, which is `take_held`, `walk_read` and `receive_placed`. S2Q-17
took `ReplyAsk::lent` and `read_said` as bodies of their own. What stays is that a reply is written to a place by one body
and read from it by another.

**The design.** The walk is to stop at a Response with its bytes unread: it leaves where the record begins and what the walk
judged of its header. The hand reads the record there, once, by a body that returns before the callback, straight into the
record the callback is handed, and tells the walk where the next one begins. `ReplyAsk`, `AskPlace::leave`'s arm of it and
`Asked::Viewed` go. The bodies a reply passes through are then the walk, the read and `hand_reply`. The read's frame is
beside the callback's chain and not under it, so the 992 bytes above are kept.

- Target: code lines under 5,986 and 7,565, and stream-reply-error with one thread under 190,017 instructions.
- To be settled before it is built: where a Response that does not parse ends its link, for its walk will have returned.
- To be measured first, with 5d-1 and S2Q-17 both on main: the stack and the lines of the three cells.

### 9.18 S2A-1: a query is answered under the frames it needs

The callback of a query stood over the room of a key that has to be composed, over a second record of the query and over a
record of what the program was lent that held each part twice.

| what lay under the callback | why it lay there | after |
| --- | --- | --- |
| the 264-byte room of a composed key in `request` | a key by an id with a suffix, or one of the session's own space, is composed; a literal key or a declared id lies whole and needs none | `request_composed` holds it, and only a key that must be composed goes there |
| the 168-byte record of the query in `run_peer_queryable` | it was filled, then shown | each callback is shown the query by `PeerQuery::shown`, which returns before the call |
| `QueryMarshal`'s views beside what keeps them | the call of a program and a query it keeps were one record of both | each part is held once, and what a kept query needs is taken when it is kept |

A marshal cannot leave the callback's side: the program reads it during the call, and a place of its own in the query's row
would grow the session.

| frame, the api image **M** | before | after |
| --- | ---: | ---: |
| `run_peer_queryable` | 672 | 320 |
| a Request's hand | 656 | 176, and 288 in `request_in` |
| `request_composed`, for a composed key alone | in `request_in` | 272 |
| `write_at` | 96 | 80 |
| `write_for_call`, `ask_library` | in `run_peer_queryable` | 240, 192, beside the callback |
| `send_reply`, `reply_query`, `call_pinned`, `dispatch` | 592, 432, 400, 400 | the same |

Under a query's callback 544 bytes less. The session's peak was read as 4,968 at S2Q-17 and is to come under 3,096, so
`send_reply`, `reply_query`, `dispatch` and `call_pinned` are next.

**The images** over `f1819ba6b45` **M**: nostd -48, pdef +144, api -32, RAM 0. The nostd's 48 pay S2Q-17's 16 and 32 of
S2Q-18a's 48. The pdef's 144 are the bodies that now stand apart; S2R-8 is to pay them, by the read of a Response it
deletes.

### 9.19 S2G-1: a get asks the session itself only where a queryable stands

A get that allows the session's own queryables owed a leg of the session's own whether or not one stood. A session that
only asks took a Final's row, held the engine again, walked a table with no row, settled the leg and let it go, for each get.

| body, sixteen gets of stream-reply-error at `dbbe7bbae9b` **M** | instructions | code lines |
| --- | ---: | ---: |
| `hand_own_get` | 2,816 | 20 |
| its closure | 1,920 | 9 |
| `pin_walk` | 992 | 8 |
| `settle_leg`, the third of three calls | 1,072 | none, the peer's leg runs it |

The issue reads whether the table has a row under the hold that takes the get, so a queryable declared meanwhile is asked
or not as before: by the order of the two holds. No body goes, as a session with a queryable runs each of them. zenoh asks
its own queryables by the same rule, those that match, and zenoh-pico makes the calls and hands the Final whether or not one
stands.

### 9.20 S2W-1: a get's request leaves by one pass

One question of a session with one link, of the build where each face has a send place of its own
(`wz_request_places`), read at dbbe7bbae9b as instructions a question **M**: `own_after_take` 60,
its pass 143, the lend's call inside it 105, `GetSend::send_to` 41 and the call inside that 66, 415
in five bodies on 40 lines. Each was entered once a question and lent the face at one of two places,
so no body could hold the next.

| body | before | after |
|---|---|---|
| `own_after_take` | a body of its own, its pass inlined and its later passes a second copy | held in the issue |
| the pass | twice in the image: the first pass in `own_after_take`, the later ones behind their callback | `request_pass`, one body, which the first pass and the later ones call |
| the lend | `lend_actions` for a wait and `try_lend_actions` for a try, the send behind each | `lend_actions_where`, told whether it waits: the send lies in the pass |
| the set walked | copied from the take's before the first face | the take's own, a copy only of the faces found held |
| `GetSend::send_to` | a call | held in the leg, its one caller in this build |

What a pass does is unchanged: the faces whose place is free first, a wait for the last alone, a
link of another generation than the take's passed over, the order of the lines, the later passes'
waits. The register keeps the images; the instructions and the lines are the measuring lane's to
read. The ways a send asks for room and names its chain (`RoomAsk`, the sender's name) are still set
on the link and set back: S2W-2 passes them as values, with the dispatch's own reads.

### 9.21 S2W-6: an asking session runs fewer lines of code

Sixteen questions asked at once (`stream-query-to`, the threaded profile at 81988fb4501, link order
one) touch 1,147 lines of code of the asking session, and the first cache of code holds 512, so its
64 sets are all over their eight places: moving a body does not help, and a line no longer run does.
A step here is stated in lines run.

| body | lines run **M** | what goes | after **E** |
|---|---:|---|---:|
| `issue_order` | 91, of 3,756 bytes run: 41 of each line's 64 | the refusals, the querier's filter row, the rule's links and the rounds past the first are told cold, so they lie past what a plain get runs | 65 |
| `issue_order`, the pending gets | the table's rows walked at every question: 17 steps and 9.5 rows a question, in 2 lines | a table of fewer rows than the kind's bound has room for it, and is not walked | 0 |
| `RequestWriter::write_wire` | 23, of 891 bytes run | the envelope's list of three made and taken apart; the value, the source and the attachment of a Query are a body of their own | 16 |

The querier's own row is still read where a querier asks, in a body past the rest. The count of a
kind's gets is made as before once the table holds as many rows as the kind's bound.

### 9.22 S2V-1: an operation's own message is one of a closed list

The write that carries an operation's own message to a face took it as a `&dyn SendTo`, so the
library kept a table of five calls (64 bytes of data with its header, relocated as it is loaded) for
each type handed so: the reply of an answer, the end of an answer's turn and the judge of the
keep-alives a turn beside the read sends. The three are 192 bytes of the library's data, which is
64 bytes over the line it must be under (1,824 for 1,760).

| what | before | after |
|---|---|---|
| the message | a `&dyn SendTo`: two words, each call through the table | `&OwnMsg`: one word, the kind read and its body called by name |
| the reply, the end of a turn | a closure each, and `replay::Answer` around it for a group, a type each | `AnswerReply` and `AnswerEnd`, records with a body for a link and one for a group |
| a leg's outcome | `Noted`, a message around the message, handed by its own table | the entries' write answers it |
| tables a build that writes plans keeps | 64 for each of the reply, the end, the lease, the paced windows, the keep-alive and `Noted` | none |

A build that writes no plan tells its faces through `Legs`, which carries a message with those of
the declarations: there the list is handed as one `&dyn SendTo`, so one table stands where each
kind had its own. A get's request is on the list only where the take that decides it tells the faces
(`Through`); elsewhere it is written after its take and is none of these.

### 9.23 S2R-11: a get's end finds its row once

A get's last Final ended it on its row, and the same hold then looked for that row again: a walk of
the table from its first row for the claim's number, a look-up of the handle the walk found, and one
more by the retirement. The walk passes every get that stands before the ended one.

| what | before | after |
|---|---|---|
| a claim of one get | its number, which a walk of the table finds the row by | its number and the get's handle |
| the row of a get taken out | found by the walk, by `kept_pending_get` and by `retire_marked` | found once, read, marked and retired through that one entry |
| the mark of a retirement | a `&mut dyn FnMut` | the taker's own closure |
| the faces up, read again | the second half of the one walk of `faces_reached` | `read_faces_up`, run after a change of a link alone |

A claim of more than one get (a sweep of deadlines, a face lost) walks as before. The handle of the
get that ended last is one word of the tables beside the claim's word. A get that left between its
end and its take is found by no one: the handle's generation is not its slot's any more.

### 9.24 S2W-8: the faces a get is asked of are kept once

A get written after its take kept the faces it was asked of six times: the set the take read, a set
owed built from it one place at a time, a copy of that, and three planes of notes, one of which was
a bit set for each link that took the request. The issue then folded the planes back into the set.
Where every link takes the request the six say one thing.

| what | before | after |
|---|---|---|
| a leg whose link took it | a bit set in `Took` | nothing: `LegNote::Lost` is noted of a link that did not |
| the legs owed | a walk of the take's faces, a bit set for each | the words of the take's set, taken whole |
| a key named by a declaration | asked of each face in that walk, a bit set for each face not told it | asked once (`names_everywhere`), as a put asks it, and named one way on every link |
| the fold after the write | made of every get | made where a face was noted |

A leg may be left with nothing told of it: a face with no room when the wait was given up, or one of
a session closed while the request waited. It is noted lost before the try that may be its last. A
build that sends the request under its take, or under the session's send lock, notes every face
lost before the first is asked, and each link that takes the request clears its own.

A key some face was not told the declaration of goes whole to every face, as a put's does: the
other faces are sent the longer name until that face's replay has told it. The column of faces a
get named its key whole to, and the flag of the face it went to next, are gone.

### 9.25 S2W-9: a get's row is written once

The row of a get written after its take was begun owing nothing, and found again by its handle in
the same hold to be told which faces owe it a Final. The faces are now read before the row is
reserved, which nothing of the row is needed for, and the row is begun owing them.

| what | before | after |
|---|---|---|
| the faces a get is asked of | read after its row is begun | read before its row is reserved |
| the legs it owes | `SessionTables::owe_legs`, a second look-up of the row | an argument of `GetSlot::fill` |
| the deadline told to the ledger | an `Option` made of `u64::MAX` | the deadline itself |

A get refused for want of a row, or begun under a token that is cancelling, has read its faces by
then and is written to none of them: the write after the take asks whether the get stands. A build
that sends under its take still owes each leg as its link takes it, by `owe_legs`.

### 9.26 S2K-2: a replay's end is sent over no frame of its walk

The deepest call of an open in the one-thread profile (the `keys` scene) is a new link's first turn
of its replay, down to the socket: 3,576 bytes at da8726c649a against 3,256 at 567ddbfba4d, the
reference 3,096 (measured on the target's own scenes). The two chains have the same 20 frames and
differ in one, `tell_owing`: 336 bytes before the walk of a face's debts was brought into it, 656
after. What that chain sends is the `DeclareFinal` behind the walk, over the walk's own locals.

| the call under | before | after |
|---|---|---|
| a replay's `DeclareFinal`, a frame's end, a refusal's answer | `tell_owing` with the walk's change, its key and the offer in it (656 B) | `tell_owing` and `settle_owed`, which hold what the walk came to: a record of nine facts |
| a replay's turn from a look | `look` with what the look under the lock came to, the gets it ended among it (400 B) | `look` with what the turn's answer is read by; `look_told` returned |

A change of the walk itself is written over one frame more than before, `tell_owing`'s own, which
keeps no local but the record. Target: `tell_owing` and `settle_owed` together at most 336 bytes
and `look` at most 240, which puts the open at 3,096 or under (estimated; the frames are the
measuring lane's to read). The receive path stands at 3,192 behind it and is not this step's.

### 9.27 S2K-3: a handshake's first send is made over no frame of a replay

With the replay's end off its walk the open stands at 3,480 bytes in the one-thread profile (measured
at 9d21e0ae7d4), 384 over the reference. The deepest send is now the `InitSyn` of a handshake, 23
frames, and four of them are the looks: `Session::look` 400, `look_told` 96, `look_held` 304 and
the life's `SessionState::look` 352. The first holds the turn of a replay, which that send is not in.

| what lies over a handshake's first send | before | after |
|---|---|---|
| the turn of a replay: the hold it takes, the legs it writes through | in `Session::look` where a build writes no plan, whose `replay_face` was laid out in it | `replay_face`, a call of its own in every build |
| what the look tells once nothing is held | `look_told`, a frame between the two looks | the end of `look_held` |
| a dial's begin, a dial given up, a handshake's end, a link's loss | laid out in the life's look | a call each |

What the look tells runs over `look` and `look_held`, 496 bytes before for the two frames it ran
over. A replay's turn runs over `look` and `replay_face`, about the 400 of before. Target: the four
frames together at most 700 bytes for 1,152, which puts the open at 3,030 or under (estimated; the
frames, and the instructions of an open, are the measuring lane's to read).


### 9.28 S2R-8: an answer is left by the read of its kind

A reply left for its hand was written three times: the room was given a record with no ask, the ask
was laid over it with a body of nothing, and the body was read over that. The one body that left a
record chose its kind again from the record each read had just named.

| what is left | before | after |
|---|---|---|
| a reply | `Asked::Viewed`, then `ReplyAsk` with an empty body, then the body | `ReplyAsk` once, its body's place unwritten, then the body in it |
| what the reply says beside its body: the node that answered, its QoS | read with the body, through the place | read with the id and the key |
| the end of a request's replies | `Asked::Viewed`, then `Asked::End` | `Asked::End` |
| the choice of the kind | made in `AskPlace::leave`, one body of every kind, out of line | made by the read that calls it: an answer's is laid out in its arm, a Request's is `leave_request` |

An ask says whether its body was read (`said`), and hands no body before. `PublicationBody::lent`
answers the body where it wrote it, for a reply and for a publication alike. The library's asking
loop leaves an answer over fewer lines of code: `leave` was 12 lines of them (measured), of which 3
stay in the arms (estimated).

### 9.29 S2K-4: a change is sent over the parts of its own kind alone

The look above a handshake stood at 400 bytes after 9.27: the turn of a replay was not what filled
it. Where one thread reads, what a look tells a group was laid out in the look of a link, with the
hold of a send place it takes. The same reading of the declaration's chain, 3,368 bytes of session 1
where the reference takes 2,840 (measured at 67b87cca43bb), finds two bodies that hold what the send
under them does not read.

| what lies over the send of an interest | before | after |
|---|---|---|
| what a look tells a group | in `Session::look` where one thread reads | `tell_group`, a call in every build |
| the parts a declaration and its retraction are written from | in `Reach::send` with the interest's | `write_declaration`, a call of its own |
| the message of a key and its entity in one frame | a second message beside the one it wraps | the one message, its body the two |
| the key's declaration | made in the sender's frame | made as the frame is written |
| the key's message handed on | copied at each of five calls | made once and lent |

| frame | before (measured) | target (estimated) |
|---|---|---|
| `Session::look` | 400 | 100 |
| `Reach::send` and what it runs | 384 | 200 |
| `SessionLinkActions::send_interest` | 352 | 220 |

The write of a pair makes the key's declaration under the send place's hold, where the chain is
not at its deepest.

### 9.30 S2K-5: a put's decision stands once

The frame of `put_on_faces` is 1,296 bytes in the one-thread profile (measured at 29735ed4ed5), and
the put's decision, `PutGoes` of 240, stands in it twice. `Fresh::decide` answered the take beside
the decision, so the decision was made in the pair's place and copied to its own. Now it answers the
decision alone, and the take is had back by `Fresh::taken`, which gives the `Fresh` up. What the
module holds is unchanged: only a decision reads the state before the take is had, and nothing
decides by a take that is had. Target: 1,056 (estimated).

What a request's leg came to is noted by one body out of line, `GetSend::note_leg`, which runs where
a link did not take the request, its gate answered it, or an earlier leg has a note. The sends of a
leg and the end of a leg with no link each laid it out. It pays part of what 9.24 and 9.25 left in
the images: pdef 560 and api 736 bytes (measured at cb00ad95f0a over
eb8f94d282b).

### 9.31 S2K-6: an answer is stated once on its way down

The deepest chain of the second session is a callback that answers the query it was handed, 4,296
bytes in the one-thread profile (measured at ab9376f90d0) of which the answer's own bodies above
the send are `send_reply` 576, `reply_query` 256 and `reply_stated` 352. The parts of the answer
stood in three of them.

- `reply_query` copied the parts to put the clock's time in them and called `reply_stated`. The
  stage that writes the answer already asks a clock for a reply left bare (`AnswerOf::reply_clock`),
  so the session is that clock (`ReplyClock`) and the two bodies are one. A reply the query's key
  expression refuses now takes no time of the clock. A reply to a query the router handed is stamped
  where it is handed on, as the router's responder holds no clock of the session.
- `send_reply` read the timestamp of its options into an owned one and lent that. It lends the
  options' own, and makes its source info once.
- `dispatch_beside` made a message of the caller's to change two of its fields. It changes them in
  the message it was given.
- `send_declare_entity_in` is written in its caller, `write_declaration`: 9.29 left the chain that
  tells a declaration 80 bytes deeper (measured, c5310788f09 to ab9376f90d0, less what an unlanded
  step of the declaration's own accounts for).

Target: the three answering bodies 1,184 to 890 (estimated).

### 9.32 S2K-7: a query's calls are made in the frame its parts lie in

Between the read of a query and its callback stand `request_in` 336 bytes, `call_pinned` 176 and
`run_peer_queryable` 336 (measured at 065e639af00). `call_pinned` is the hand-out of every kind of
record, and what it keeps for a query is the loop's own state: the walk is an enum the caller fills
from what it already holds, the far end's node a second time with it.

- The loop that makes the calls one pin began is one source, `Session::make_calls`, given how a row
  is told and how the walk is taken up again. `call_pinned` makes a sample's, a token's and a
  verdict's calls by it, and `call_queryables` a query's, in the frame of `request_in`.
- `Walk::Query` is gone with its arm in the hand-out and its two places in `request_in`. The pin
  stays one body (`pin_reach`), of a record's fan and of a query's reach.
- `run_peer_queryable` is left to the compiler: a build whose queries are its peers' alone has one
  call of it.
- The C query object's route is made in the frame that writes the object, which is given back before
  the callback is called.

The loop is compiled twice where a build has both subscribers and queryables. Target: the three
frames 848 to about 580 (estimated).

### 9.33 S2K-9: a reply is read where its answer lies

What fills the frames of the answering chain was read slot by slot at 065e639af00. The body of a
reply kept `ReplyParts` of 144 bytes, of which the answer's encoding, body, timestamp, attachment
and source info are second copies of the caller's: it was made field by field of the answer lent.

- `PartsKind` names the answer: a reply its `AnswerParts` and the timestamp minted for it, an Err
  its `ErrParts`. The kind is two words and no field of an answer is stated twice. What a reply
  goes with as its timestamp is one reading, `PartsKind::timestamp`.
- `ResponseWriter::naming` took the writer and gave it back to set one field, so its first place
  stood under the send. `on_wire_by` makes the writer with its key, and asks for the key only where
  the reply names one. The two senders of a reply make their writer in one body, `reply_writer`.
- `dispatch_beside` makes its message once, of the writer that lays the pair or of the message's own.
  It took the message made and moved it to change its body, so an interest with no key beside it
  paid the move too: 6 to 8 instructions of a query (read at 545bf673f81).

Target: the reply's body 80 bytes less and `dispatch_reply_parts` 24 to 32 less (estimated).

### 9.34 S2K-10: the seat an answer is written from holds no declaration

What fills the five frames above was read at 93ca8c4dc79. The seat that writes an answer took the
hold every operation takes, `planned_with`, which lays the rows a declaration tells, its faces and
its key (`Legs`) under the write: 96 bytes, and none of them is an answer's.

- `write_at_query_place` takes the session and the link and writes the answer to it, with no
  `Legs` and no table call between the seat and the answer's own send. Where a face is owed changes
  of the declarations it is written behind them, in a function of its own (`answer_behind_owed`),
  which only such an answer's frame holds.
- A Request's key form is noted off the record lent (`note_request`), with no event made of a copy
  of it.
- `admit_reply` takes the key and what the query accepts, so the parts a reply is staged from are
  read as fields and never laid out for it.
- The encoding of a C reply is read where the answer is made, and the note of a reply that cannot
  be written is out of line.

The rule of these and of the declarations' chain (S2K-12): the values of a rare arm lie in that
arm's own function, not under the usual one.

The two chains, in bytes, each step's share estimated from the slot tables:

| step | the answer's chain, sessions 1 and 2 | the declaration's chain, session 1 |
|---|--:|--:|
| read at 6223d1bba190, which holds S2K-7 and S2K-11 | 3,752 | 3,080 |
| S2K-9 | -110 | 0 |
| S2K-10 | -296 | 0 |
| S2K-12, the arms of the write | 0 | -272 to -288 |
| the values of a refusal, the step after it | 0 | -144 |
| left | 3,346 | 2,648 to 2,664 |
| the reference | 2,984 and 3,096 | 2,984 |

The answer's chain is still over by this count: S2K-13 and S2K-14 (9.36, 9.37) take the frames it
stands on.

### 9.35 S2K-12: each kind of change is written in a function of its own

What fills the four frames a change of the declarations is told through was read at 6223d1bba190
(one-thread named profile, the replay of the watch scene): 1,104 bytes. `walk_owed`, the lowest of
them, reads 162 of its own again after the send; most of the rest belongs to arms the change does not
take.

- `write_change` calls one function a kind: `write_entity`, `write_declaration` (a key expression's
  declaration, and a retraction), `write_interest` and `end_transfer`. The parts of a retraction, the
  names of an interest and the message of a transfer's end lie under no entity's declaration.
- `send_told` takes its six arguments in registers, so `Reach::send` lays no closure and no value of
  it. A change that goes with its key's message goes through `send_with_key`, whose frame alone holds
  that message.

| frame | read | expected |
|---|--:|--:|
| `write_declaration`, now `write_entity` | 224 | 112 to 128 |
| the closure of `Reach::send`, now `send_told` | 192 | 64 |
| `Reach::send` | 96 | 48 |

Expected 272 to 288 bytes less under every declaration told to a link, in either session. A change
with its key beside it holds `send_with_key` besides, about 100.

The next steps are the frames under these. `declare_row` (704) holds 112 bytes a refusal alone fills:
the row the tables took back (80) and what a refusal is made of (32); one new word in the frame would
cost 16 of them. `tell_made` (480) keeps 46 over the send for a refusal, which is 32 of its frame.
The row taken back has the program's callback in it, which is dropped with no lock held, and
`decided_apart` returns under the lock: it hands the callback out by the refusal's own way. No peak
of session 1 falls by these alone: the publication of the same scene stands at 3,096.

### 9.36 S2K-13: a reply's door and its send are one frame

At 6223d1bba190 (one-thread default form) the reply a queryable makes in its callback is the deepest
chain of both sessions, 3,752 bytes, where the reference is 2,984 in session 1 and 3,096 in session
2. The door of the C reply (480) and the engine's body under it (464) are the largest two of it.

What has to stand while the reply is written, in either: the payload moved in (32), what the options
moved in (56) and the source info read of them (28), the answer (120), the parts that name it (72),
the query's record (40), the reply's own message (32) and the session's zid (16): 396 bytes, and one
set of saved registers (56). The two frames hold 944.

- `reply_query` lies in its caller's body. The kind and the responder handed between the two (40),
  the key read twice, and the second set of saved registers are no longer there, and what each read
  for the last time gives its place to what the other makes.
- The reply's message holds no mark of its own for the hold on its link's replies: the record's
  `raised` is the one, set where the hold is taken.

| step | sessions 1 and 2, bytes |
|---|--:|
| read at 6223d1bba190 | 3,752 |
| S2K-9 | -110 |
| S2K-10 | -296 |
| S2K-13 | -150 to -250 |
| left | 3,096 to 3,196 |
| the reference, session 1 and session 2 | 2,984 and 3,096 |

All but the first row are estimated. Session 1 stays over by this count. The next frames are the two
the callback stands on, `request_in` (368) and `within` (368), and the send's (448).

### 9.37 S2K-14: the query, its calls and what the callback is shown are one frame

Under the program's callback stand `request_in` (368) and the delivery's `within` (368). What has to
stand while the callback runs:

| value | bytes |
|---|--:|
| what the callback is shown of the query (`QueryMarshal`) | 264 |
| the query read under the lock (`PinnedQuery`), read again for the next queryable | 96 |
| the calls begun on the rows, four of them | 80 |
| the generation and the node at the link's far end (`QueryFrom`) | 32 |
| what names them: the sink, the records, the cell the callback is lent, the delivery | 48 |
| one set of saved registers and the return address | 56 |
| in all | 576 |

The two frames hold 736.

- `within` of a build of one thread is written into its caller, as the threads' form is.
- A Request's query is read and handed in one body, `request_in`, whichever form it is read off. The
  projection of a Request the lent form does not represent is made by a function of its own, which
  asks that body again under a hold of its own; the second body of a query's hand-out is deleted.
- The request's id and QoS are read off the query after the calls, and not kept beside it.

| step | sessions 1 and 2, bytes |
|---|--:|
| left after S2K-13 | 3,096 to 3,196 |
| S2K-14 | -120 to -160 |
| left | 2,936 to 3,076 |
| the reference, session 1 and session 2 | 2,984 and 3,096 |

Estimated. Session 2 is under by either end of the count; session 1 by one of them, and the send's
own frame (`push_message_apart`, 448) is the next.
