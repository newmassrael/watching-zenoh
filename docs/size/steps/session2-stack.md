# Session 2's stack: a query answered by the turn, not under the receive (replacement S2)

Status: design, 2026-12-22, lane `s2stack-1222` (S2). Register row
`deploy/size-steps/register/S2.toml`. Kind: a structural replacement, judged at its completion
(section 7). It takes over ST-8g, ST-8h and ST-8i of `open-in-place.md` section 8 from the ST lane
(2026-12-22): ST-8g and ST-8h become S2-2 and S2-3 here, ST-8i is withdrawn (section 5.4).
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

**A Request is handed by its face's turn, never inside the receive's walk.**

The walk reads records as it does; at a Request it stops before reading it, and the Request stays
where its unit lies (the link keeps the unit and notes where the walk stopped, as it does today for
a Request a link that owes answers leaves, `DirectSink::leaves_request`). The walk returns. The
face's turn (`Session::row_turn`) then lends that Request where it lies, by one out-of-line body
that reads one record with its frame's reliability and priority, hands it (`DirectSink::request`:
the key resolved and the rows pinned under the session's lock, the calls made with it let go of),
moves the walk's place past it, and reads on. A Request kept while its link owes answers it had no
room for (`parked`, the store that exists for that case) is lent by the same body from the store:
two places a Request lies, one hand, and the hand runs on the turn's frame alone.

Under the callback lie only the turn and the hand: `row_turn`, the lend of one Request,
`request`, `call_pinned`, `run_peer_queryable`. The reply leaves at once on that stack, as zenoh-pico's
leaves under its callback: what reaches the wire, and when, does not change, and the
`query-replies-with-final` policy keeps its meaning.

What stays as it is:

- **Order.** A record after a Request in its batch (a Push, a Declare, another Request) is handed
  after that Request's callbacks returned, as today and as zenoh-pico hands them: the walk stops
  before the Request and goes on after the turn handed it.
- **A link that owes answers.** Its read goes on and keeps its Requests in the store, as
  `docs/design/reader-stops-for-room.md` says; they are lent by the turn as before.
- **A Request with a Put or Del body.** It is a Request: lent by the turn like the rest, its
  subscribers handed it there (`publish_request`).
- **Samples.** A Push is handed in the walk, as zenoh-pico hands it under its read: no reply is
  made under a subscriber's callback by the protocol, and moving every Push to the turn would cost
  the traffic's path a stop each. Out of this replacement.

Why this form: it is the event loop's textbook split of a read from its work, parse until a unit of
work is found, return, run the work at the loop's level, then parse on, made with no queue and no
copy (the unit's bytes are the queue's entry, and the link already keeps them). The compared
library makes the same separation with a second task and its stack; zenoh-pico does not make it.
This form costs no thread, no RAM and no copy of a Request.

### 3.1 What it takes from the receive

- The walk's stop before a record in every build. Today the place a walk stopped at
  (`DatagramResume`, two words a link's reader holds in every build) is read only where the build has
  an allocator (`DatagramReader::resumes`), so a build without one cannot stop mid-unit. The field
  is there in every build; S2-0 reads it in every build, and the links that lend their unit again
  (a stream's buffer, a kept datagram) keep it there too.
- One body that reads the Request the walk stopped before: the frame's head at the noted unit,
  the record at the noted place, read by the reader `lend_kept_request` uses (a Request's view, its
  key left in its wire form for `request` to resolve, as the walk's hand resolves it), the place
  moved past the record. `lend_kept_request` and it become one body over the bytes and the key's form.

## 4. The bytes

| chain | today **M** | after S2-1 **E** | after S2-2 **E** | after S2-3 **E** |
|---|---:|---:|---:|---:|
| the turn: `row_turn` | 992 | 320 | 320 | 320 |
| the lend of one Request (out of line; today inlined in `row_turn`) | (672) | 900 | 900 | 900 |
| `request` | 1,520 | 1,520 | 584 | 584 |
| `call_pinned` | 592 | 592 | 592 | 216 |
| `run_peer_queryable` | 704 | 704 | 704 | 480 |
| the callback | 80 | 80 | 80 | 80 |
| the reply to the socket, the simulator | 4,152 | 4,152 | 4,152 | 4,152 |
| **a query answered (the turn's chain)** | **11,720** | **8,268** | **7,332** | **6,732** |
| the receive to the stop (`row_turn` to `lend_view`, no callback) | (under the above) | 4,000 | 4,000 | 4,000 |

- S2-1 takes the receive's frames from under the callback: `walk_read` 608, `take_held` 160,
  `receive` 272, `OnUnit` 368, `walk_lent` 960, `lend_view` 1,312, 3,680 B, and the 672 B of a
  kept Request's view out of `row_turn`'s frame, which every read carries today. It adds the lend's
  own frame, about 900 B with the view, and, where the Request lies in a unit, the link's lend of
  that unit (`take_held`, 160): 8,268 to 8,428 B **E**, under 8,900 at this step.
- S2-2 (ST-8g): the pin's room a chunk of rows, the walk fenced at its first pin
  (`stack-paths.md` section 4.1), and the query's key read where the record holds it, which the
  turn's lend hands resolved: `request` 1,520 to at most 584 B, -936.
- S2-3 (ST-8h): each kind's call by its own body (`stack-paths.md` section 4.2), `call_pinned` to
  at most 216 B; the queryable's record lent, not copied with its link's peer (`QueryRef` 160), so
  `run_peer_queryable` holds the program's query object (408) and its words, at most 480 B.
- Session 2 is then the deepest of its chains: a query answered, about 6,700 B **E**; its open, which
  session 1 reads at 7,016 B **M** (ST-8's, target at most 4,400); a link's session, about 6,600 B **E**
  (ST-8d, ST-8e). The target holds at S2-1 whatever the other replacements reach; at completion
  session 2 is at most 7,100 B **E** until ST-8 lands, under zenoh-pico's 8,960 and the compared
  library's 9,776.
- The reply's 4,152 B is LC-7's (`Session::send_on_place`, the one send body) and the decode's frames
  are DEC's; whatever they take comes off the turn's chain too, measured in their rows.

Images: S2-1 adds the lend of one Request where a unit holds it and deletes the Request's hand from
the walk's arms; about 0 **E** in the four images, read at the step's build. RAM: 0, the store and
the reader's place exist; nothing is added to a row or to the session's image. Instructions: a
Request followed by another record in its unit costs one stop and one walk entered again; a
Request last in its unit costs nothing more. Read on the query speed run at S2-1's tip (Q3).

## 5. The steps

| step | change | deletes | estimate |
|---|---|---|---|
| S2-0 | the walk's place read in every build: the walk stops before a record and goes on from it where the build has no allocator too, its links keeping the unit lent | the allocator's gate on `DatagramReader::resumes` and on `dispatch_units`' place | stack 0, images +0 to +100 |
| S2-1 | a Request handed by its face's turn: the walk stops before every Request; the turn lends it from its unit or from the store by one out-of-line body and hands it, then reads on | the Request's hand inside the walk (`DirectSink::record`'s Request arm handing to `request`, `keep_request`'s handing back for a hand now); `hand_kept` and `lend_kept_request`'s view inlined in `row_turn`; the stop's gate to a link that owes (`owes_unkept` as the condition of `leaves_request`) | s2 11,720 to about 8,300 |
| S2-2 | ST-8g: the pin's room a chunk, the walk fenced at its first pin; the key read where the lent record holds it | `PinnedRoom`'s bound by the kinds of rows (its `most` block); the key's room in `DirectSink::request` | -936 |
| S2-3 | ST-8h: each kind's call by its own body; the queryable's record lent | the kinds' arms inlined in `call_pinned`; `run_peer_queryable`'s copy of the record with its link's peer | -600 |

Each step lands as it is ready and is read by the measuring session at its tip; its deltas go in
the row. S2-0 is the receive's file (`wz-session-core`'s `drive.rs`, `unit_walk.rs`): its owner is
told before it is touched.

### 5.4 ST-8i withdrawn

ST-8i kept the link's write off the receive's frames by writing the reply into the face's open
batch under the callback and writing the link after the receive returned. Under S2-1 no receive
frame lies under the callback, so it would take 496 B of the turn's chain at the cost of a reply
reaching the wire only once the callback returned, where it now leaves as it is made, as
zenoh-pico's does. The send's layers are LC-7's; S2 writes no send path.

## 6. What the replacement deletes

- the hand of a Request inside the receive's walk: `DirectSink::record`'s Request arm calling
  `DirectSink::request`, and `keep_request` handing the session back for a hand now (S2-1);
- `hand_kept` inlined in `Session::walk` with `lend_kept_request`'s view in `row_turn`'s frame (S2-1);
- the stop before a Request gated on a link owing answers in a session that keeps none
  (`owes_unkept` as `leaves_request`'s condition) (S2-1);
- the allocator's gate on the walk's place (`DatagramReader::resumes`, `dispatch_units`) (S2-0);
- `PinnedRoom`'s bound read off the kinds of rows, and the key's `KeyexprBuf` room in
  `DirectSink::request` (S2-2);
- the kinds' arms inlined in `call_pinned`, and `run_peer_queryable`'s `QueryRef` copy (S2-3).

## 7. Completion

Judged at S2-3: session 2's query chain, read the same way, at most 6,800 B and session 2 at most
8,900 B in the scene, under zenoh-pico's 8,960 B and the compared library's 9,776 B; no Request
handed inside the walk in any build; no old body beside its replacement; the four images not
grown over the replacement; RAM not grown; every step's tests green.

### 7.1 Tests

- S2-0: a unit stopped before its second record in a build with no allocator goes on from that
  record on the next step and hands each record once, in order.
- S2-1: a batch of a Request and a Push hands the queryable's callback before the subscriber's;
  a Push, a Request and a Push hand in wire order; two Requests in one batch are handed in order,
  each by the turn; a Request handed counts on the turn's hand and never on the walk's (a test
  count); a Request whose key does not resolve is answered with its Final and calls nothing; a
  callback that closes the session hands no record after its Request; a Request of a datagram link
  is lent where the datagram lies and the walk goes on after it; a link that owes answers keeps
  its Requests and the turn hands them once it owes none (the tests of
  `reader-stops-for-room.md` unchanged); a reply made in the callback reaches the peer before
  the Final, as today.
- S2-2 and S2-3: `stack-paths.md` sections 4.1 and 4.2.

## 8. Questions

- **Q1** (measuring session): zenoh-pico's executor chain at its peak in this scene, frame by
  frame, so section 1's "asked" rows and its 2,840 B are one reading.
- **Q2** (measuring session): session 2's second and third deepest chains in this scene (its
  open, a link's session), which bound it once S2-1 lands.
- **Q3** (main session): the query speed run at S2-1's tip, the instructions a query takes beside
  zenoh-pico's.
- **Q4** (receive and decode lanes): S2-0 moves the walk's place to every build; S2-1 adds the
  one lend of a Request where its unit lies, which reads a Request by the decode's reader.
