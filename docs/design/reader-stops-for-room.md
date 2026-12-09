# The read of a face stops for room, at the record that owes it

Status: implemented, 2026-12-08. Branch `zcrash-1208`. Decided with the coordinator by message
(direction B, rulings D1 and D2). The red test is
`tests::queryable::a_frame_of_queries_read_while_the_link_has_no_room_is_answered_whole`
(`crates/wz-capi-coop`).

## 1. The defect

zenoh-pico's `tests/z_client_test` against the Windows DLL failed at reply 9522 of 10000: its
assert on the queries' wait aborted (`0xC0000409` is the UCRT's `abort()`, not a stack
overrun). The cooperative engine's reader waits for no room (`room_wait.rs`,
`waits_for_no_room`). When the router read slowly and the link had no room:

1. a reply a callback made on the reader was refused (`ReplyError::NoRoom`) and lost;
2. the query's Final stayed in its row (`FinalHolds`, stage `Unsent`);
3. once `MAX_PENDING_FINALS` rows held such Finals, every later Request was refused with no
   callback and no Final (`FinalHolds::arrive` answering `false`), and the requester waited out
   its timeout.

## 2. How upstream answers on its reader

Both originals answer in the task that reads, and both block it until the transmit side has room.

- zenoh 1.10.2: the read of a link hands each message to the session in the link's RX task
  (`io/zenoh-transport/src/unicast/universal/rx.rs` @ `callback.handle_message(msg)`); a reply
  is pushed into the transmission pipeline (`zenoh/src/net/primitives/mux.rs` @
  `fn send_response(&self, msg: &mut Response) -> bool {`), which waits up to
  `wait_before_close` for a batch for a message that may not be dropped
  (`io/zenoh-transport/src/common/pipeline.rs` @
  `(self.status.waits.wait_before_close, None)`) and closes the transport past it.
- zenoh-pico: the read task triggers the queryables
  (`src/session/rx.c` @ `return _z_trigger_queryables(transport, &req->_body._query,`); a reply
  and the Final are sent blocking (`src/net/primitives.c` @
  `if (_z_send_n_msg(zn, &z_msg, Z_RELIABILITY_RELIABLE, Z_CONGESTION_CONTROL_BLOCK, NULL) != _Z_RES_OK) {`,
  `src/net/query.c` @
  `z_result_t ret = _z_send_n_msg(session, &z_msg, Z_RELIABILITY_RELIABLE, Z_CONGESTION_CONTROL_BLOCK, NULL);`),
  taking the transmit mutex as a block (`src/transport/common/tx.c` @
  `ret = _z_transport_tx_mutex_lock(ztc, cong_ctrl == Z_CONGESTION_CONTROL_BLOCK);`).

The cooperative engine reads every face and runs every timer on one thread, so a reader that
blocked for one link's room would stop all of them. What stops here is the READ OF ONE LINK,
not a thread: the decided deviation (`docs/upstream-parity.md`, section 7).

## 3. Invariants

1. An answer owed (a reply, a Final) is never dropped or refused silently.
2. The reader never blocks the engine. With no room, only the read of that link stops, at the
   record that owes, and goes on from there when the room comes back. Other faces and links run.
3. A reply a callback makes on the reader that its link has no room for is held, in a store of
   fixed size named by its query; the read of that link stays stopped until what is held is sent.
4. A read stopped past `wait_before_close` is settled by the expiry policy, as upstream
   settles a mutual fill. The rule for a put from the reader (`reader_room.rs`) is unchanged.

## 4. The state

### The resume point

A unit (a batch) is walked a record at a time. The hand of a face's read answers
`takes_another() == false` after a record that left its face owing; the walk stops before the
next record, and the stream link keeps the batch where it lies (`SessionDatagramLink::keep`)
with the transport's resume point (`UnicastRx::resumes_datagram`: the unit's offset and the next
record's), the mechanism a read that runs out of delivery room already uses. While the face owes,
its walk takes no unit (it is served alone when its own time comes, and otherwise only its facts
are told), and its told facts carry `waits_for_room` with `holds_input` `false`. Its wait is for ROOM ALONE (`LinkWait::room`), not
for input: input it will not read would wake a level wait at once, a spin. A face that waits for
room goes to no owner thread and to no kept set, as one waiting for a receive buffer does not.
When the step finds room, it writes what the link owes, then sends the held replies and Finals,
and the read goes on from the kept batch.

### The held rows

- A Final the link had no room for stays in its query's row (stage `Unsent`), as now.
- A reply a callback makes on the reader with no room is written whole, as the network message its
  link is handed, into a fixed store made in the engine's place at the open
  (`OwedAnswers` in `crates/wz-capi-coop/src/engine/owed.rs`): the bytes of one reply of
  `MAX_REPLY_PAYLOAD_BYTES` and its head, shared in the order held by at most
  `MAX_PENDING_REPLIES` replies, each named by its query (link generation, request id, place). A
  read stops at the record that left it owing, so what is held is what is left of one callback's
  replies on each link that stopped: one reply of any size the session allows is held where
  nothing else is, and smaller ones share the same bytes; one let go of moves those after it down.
  The query's Final stays in its row while a reply of it is held, and leaves after them. A reply
  past the store is refused to the callback with an explicit error and counted (ruling D2); a
  program that answers more on the reader takes the query and answers it outside the callback,
  where a send may wait.
- A Request that finds every row held by the program's kept queries is not handed to a callback
  but is answered by its Final, so its requester ends with no reply instead of a timeout (ruling
  D1). Refusals are counted. The Final waits in one place of the face it came by, named by the
  link's generation, so one sent after the place came to hold another session is let go of and
  counted stale. A face's read stops at the first answer it owes, so one place a face is enough,
  and the room grows with the faces made, not with the most the face table holds: no fixed array
  of `MAX_FACES` Finals sits in the engine, the read of every link is not stopped where such an
  array fills, and no count of Finals the array had no place for is kept.
- That place is in the face's send place (`RowSend::refused`, among the parts `FaceSite::hold_send`
  lends), so the send place's lock is its lock and no row has a lock of its own; it is reached
  only through a hold of the send place, which the type keeps. The read that refuses the Request
  holds the session's lock, which comes after the send place, so it leaves the Final on its own
  stack (`RecordsLent::refused`) and keeps it in the place once the Request's dispatch let the
  session go (`CoopEngine::keep_refused_final`), where the sends of what the reader owes already
  hold the place. The Final goes with the place's parts as the link goes.
- Whether a face owes anything of the two is one fact with one owner: a mark beside the face's
  place (`owed::OwesMark`), one bit for the Final its place keeps, set and cleared under the
  place, and one for the replies the store holds for it, set and cleared under the store's lock.
  What looks for the faces that owe without a lock (the read's own stop, the senders' walk of the
  places, a reply or a Final that goes behind what is held) reads the mark, and the store keeps no
  place of its own to find them by. A mark whose Final went with its link's parts is cleared, and
  the Final counted stale, by the next holder of the place, or by a sender that found the place
  with no parts. The store counts the marked faces, so the senders walk the marks only while one
  is.

### A group's read is not stopped

A group's walk could stop the same way: it already stops before a record its hand takes no
other of and walks the kept datagram on from there (`GroupStep::read_one`, `ReadOne::Kept`, on
a transport that keeps its input). It is not used for room, by decision. A group is one socket
read for every member, over datagrams: a stopped read slows no sender, as a stream's does, and the
socket's buffer drops what every member sends past it, the members' JOINs (their leases) and
their reliable data among it. A stop for one Final's room would turn the group's send congestion
into loss on every member's receive. A group therefore answers as its congestion does every other
reply (`GroupTx::count_reply_drop`, and upstream's multicast, which drops on congestion and
closes nothing): its read goes on, the refused Request's Final waits in the group's row while the
socket has no room, and one refused while that place is taken is dropped and counted among the
group's dropped replies (`CoopEngine::keep_refused_final`). A link whose read cannot stop
inside a unit counts such a Final with the replies the store had no place for
(`OwedAnswers::unheld`).

### The expiry

A face records when its read stopped (`DirectFace::owed_since_us`), and its walk is due again
when the wait ends. Past `wait_before_close` (never past the lease) the session's
`tx-expiry-keeps-session` policy settles it as a blocking message's expiry: off, the link is
closed, as zenoh closes the transport; on, what the face holds is dropped, counted, and the read
goes on.
