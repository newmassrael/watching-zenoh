# The read of a face stops for room, at the record that owes it

Status: reference, 2026-12-21.

Sections 1 to 6 are the contract of a build with the capability `reader-never-waits` (rulings D1
and D2, direction B). Since the owner's ruling of 2026-12-14 makes zenoh-pico's behaviour the
core's default, that reader is a capability, off in the zenoh-pico preset; section 7 is the contract
of a build without it. The red test is
`tests::queryable::a_frame_of_queries_read_while_the_link_has_no_room_is_answered_whole`
(`crates/wz-capi-coop`). The stop of the read itself is replaced by section 5 (2026-12-10): the
read of a link goes on whatever its room, and what stops is the dispatch of its Requests.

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
2. The reader never blocks the engine. With no room, the read of a stream goes on and only the
   dispatch of its Requests waits, in their order, until the room comes back; the read of a
   session of datagram links stops (section 5). Other faces and links run.
3. A reply a callback makes on the reader that its link has no room for is held, in a store of
   fixed size named by its query; no Request of that link is dispatched until what is held is
   sent.
4. A read stopped past `wait_before_close` is settled by the expiry policy, as upstream
   settles a mutual fill. The rule for a put from the reader (`reader_room.rs`) is unchanged.

## 4. The state

### The resume point

A unit (a batch) is walked a record at a time. The hand of a face's read answers
`takes_another() == false` after a record that left its face owing; the walk stops before the
next record, and the stream link keeps the batch where it lies (`AfterUnit::Keep`)
with the transport's resume point (`UnicastRx::resumes_datagram`: the unit's offset and the next
record's), the mechanism a read that runs out of delivery room already uses. While the face owes,
its walk took no unit and it was waited on for its room alone. Section 5 replaces that stop: the
walk reads on, and the face is waited on for its input or its room.

### The held rows

- A Final the link had no room for stays in its query's row (`FinalHolds::owed_at`), as now. Where a
  Request finds no row free, the rows nothing holds any more are joined first (`FinalHolds::join_ends`):
  the Finals of queries numbered one after another, of one link, priority and end, are owed by one row,
  the first's request id and how many follow it. A peer that asks on and reads nothing numbers its
  queries so, and its next one is handed. The joining is made only then, so a table that never fills
  does none of it, and the row is no longer for it.
- A reply a callback makes on the reader with no room is written whole, as the network message its
  link is handed, into a fixed store made in the engine's place at the open
  (`OwedAnswers` in `crates/wz-capi-coop/src/engine/owed.rs`): the bytes of one reply of
  `MAX_REPLY_PAYLOAD_BYTES` and its head, shared in the order held by at most
  `UNSENT_ROWS` replies, each named by its query (link generation, request id, place). A
  read stops at the record that left it owing, so what is held is what is left of one callback's
  replies on each link that stopped: one reply of any size the session allows is held where
  nothing else is, and smaller ones share the same bytes; one let go of moves those after it down.
  Where the session's block is the system's pages (`wz_replies_by_link`) each place of the faces has
  such a store of its own (`LinkStores`), so a peer that reads nothing has no reply to another peer
  refused: the open reserves the stores' addresses, and the first reply held in one touches its pages.
  A session in static memory or on a heap with no pages, a microcontroller's among them, keeps one
  store for all its links, as each more would take its bytes for good.
- A put past one frame, made before a link was told the end of the declarations it is told as it comes
  up, lies in the same store (`Session::keep_put`, `wz_keeps_puts`), where each link has its own: a peer
  may end the link on a fragment before that end, so its first one waits, and the caller does not. It has
  rows and bytes past the replies' own (`PUT_ROWS`, `PUT_BYTES`), so neither kind takes the other's room.
  What the store holds leaves in the order it was made, and a put made after one held goes behind it; no
  reply is held before that end, as the Requests read meanwhile are kept, so none waits behind a put for
  longer than the puts take to leave. Until the end left the puts are no debt the link may be sent
  (`Debts::owes_now`): the declarations go before them, whoever writes them.
  The query's Final stays in its row while a reply of it is held, and leaves after them. A reply
  past its link's store, or past the one where the links share it, waits for its link's room in the callback where the wait leaves no other link
  unread (section 6, "A reply longer than the store"), and is refused to it with an explicit error
  and counted where it may not wait or its wait was spent (ruling D2); a program that answers more
  there takes the query and answers it outside the callback, where a reply past the store waits as the
  program's puts do. A query a reply of which was refused for want of room, on the reader or
  after its wait, is marked so in its row (`FinalHolds::refuse_reply`), and its Final leaves behind
  an Err that says the answer was cut, so its requester does not take what came for the whole. A
  reply made inside the program's own transport is refused as one with no room, and marks the row
  alike. The mark is taken back by each reply refused, made again and gone (`FinalHolds::reply_went`):
  the table knows them by a print of 128 bits of the key and all else each states
  (`ReplyParts::print`), kept apart from the row (`RefusedReplies`), so a program that asks for the
  room and lets the query go, or makes another reply in the place of one, leaves the Err. A row keeps a few of them (`REFUSED_KEPT`), as each of the queryables that answer one
  query may be refused one at once; one refused past those leaves the Err though all go, which says too
  much and loses nothing. Two refused replies of the same bytes are read as one made twice. A cache that
  stops at the reply it was refused and goes on from it marks nothing (`ReplyOut::goes_on`): it alone
  knows what is left of its part, and gives the answer up where it does not go on
  (`Session::give_up_answer`), however many caches answer one query. A reply refused for its size
  (`ReplyError::PayloadTooLarge`), or whose own bytes cannot be written (`ReplyError::Unwritable`),
  marks the row too, and nothing takes that mark back. A get of the session's own is told by the same
  mark, right before it ends (`Session::cut_own_get`), and so is whoever asks through a router whose
  session answers: a query a router hands its session holds a row as a link's does
  (`Session::end_routed`).
- A Request that finds every row held by the program's kept queries is not handed to a callback
  but is answered by its Final, so its requester ends with no reply instead of a timeout (ruling
  D1). Refusals are counted. A link's is owed by the rows where they have a place for it
  (`FinalHolds::keep_end`): beside one near it in number, or in a row that came free. A row that holds no
  query says how its own ends and, in the two bytes only a held one needs, either how many of those
  numbered next end alike, up to 65,535, or how each of the next eight ends: whole, cut, asked of no
  queryable, or not a query of the link (`FinalHold::past`). Two sessions that ask each other for answers
  of every kind are owed more than those say: where that leaves fewer than two rows, a row says how each
  of 48 queries of an earlier row's link ends, two bits a number in the bytes it needs for no query of its
  own (`FinalHold::is_more`), and lies behind that row, no number further from its own than a byte counts.
  The first Final a place owes stays its row's own, as a writer may be sending it, and the last of a link
  does too, which those that end alike behind it join. The read of each goes on so for as many as its rows
  say, eight rows those of 240; two reads that both stop at an end with no place wait for each other till
  the lease. While a Final is owed the last
  free row is no query's: it is left to those refused, whose Finals share it as they follow one another
  (`FinalHolds::admits_query`), so a table of 1,024 answers 1,023 queries at once then.
  Where they have none it waits in one place of the face it came by, named by the
  link's generation, so one sent after the place came to hold another session is let go of and
  counted stale. A face's read once stopped at the first answer it owed, so one place a face was
  enough; section 5 keeps a few (`REFUSED_FINALS`). The room grows with the faces made, not with the most the face table holds: no fixed array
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
closes nothing): its read goes on, and what waits is the end of the query, kept as the numbers it is
written from and never as a message. The group's row has a place for the request id and the QoS of
each refused Request's Final, with whether an Err leaves before it (`OwedFinals` in
`crates/wz-capi-coop/src/engine/owed_finals.rs`, `OWED_FINALS` places of five bytes made with the
row), which the read fills with no lock. A Final past them is dropped and counted among the group's
dropped replies (`GroupNotes::owes_end`). Whoever holds the group's send place next sends what is
owed before its own message, as many ends in one datagram as its batch takes
(`GroupTx::send_finals`), so a program that puts without a pause cannot take the room they wait for. A link whose read cannot stop
inside a unit counts such a Final with the replies the store had no place for
(`OwedAnswers::unheld`).

The members' sockets take an answer the same way, and none can say that it is full: a socket is charged
for each datagram it holds, a small one for many times its bytes. A maker that knows what it answers
next says so with each reply (`AnswerParts::after`), and a group sends as many of those in the reply's
datagram as its batch takes (`GroupTx::replies`): a replay cache's history leaves so. A link ignores
it, as its stack joins what it is sent.

An answer longer than a member's socket holds is lost past it, however few datagrams it leaves in. A
session that tells its declarations at a pace (`declaration-sync-pacing`) sends such a maker's answer
to a group at the same one: each reply takes the place of a declaration in the turn
(`Replays::replies_left`), and one past the turn is refused as one the socket had no room for. Its
maker's ask for the room (`Session::after_answer`) is then an ask for the next turn
(`Session::waits_its_turn`): the group's step is due as it comes, and its maker goes on. The state is
the one a link's answered Interests keep their turn in, at the group's place of the faces' table. With
no pace the maker is told of no turn, and what the group's own socket has no room for is passed over.

### The expiry

A face keeps since when its link's peer takes nothing of what it was sent (`DirectWords::progress`),
and a walk whose read stopped is due again when the wait ends. Past `wait_before_close` the session's
`tx-expiry-keeps-session` policy settles it as a blocking message's expiry: off, the link is
closed, as zenoh closes the transport; on, the expiry is counted, what the face holds waits on for as
long as the link lives and holds nothing back, and the read goes on: the Requests kept are handed in
their order, though the link has no more room for their answers than it had. A reply made then that
the store has no place for is refused, and its query ends with an Err before its Final. The lease does not bound this wait, as it bounds a send that waits in its call: nothing is
held while it runs, so the link's KeepAlive and every other link's work go on.

The rest of the peer is one fact of the link, which the read and every send that waits for the link
(`Session::progress_left_us`) read against a bound of their own: a peer that stopped is waited for
once, and an answer or a put that comes to it later waits for what is left of that wait, or for
nothing. The rest counts from when the peer was last found to have taken more. A stack that filled
takes no byte until a part of what it holds went, however evenly its peer reads (Linux tells of room
once a third of the send buffer is free), so the read asks the stack what the peer acknowledged
(`StreamSocket::acked_by_peer`) as its wait begins and as it ends: where that moved, the peer reads,
and the rest counts anew.

A blocking put that finds the wait over, in a session no other thread reads, has what the link owes
settled there by the same policy (`Session::settle_owed`), and does not wait for the next read to do
it. What a callback that waited left owed takes up the wait that callback spent: a session such a wait does
not close loses none of it, as a held reply and a Final go on waiting past theirs, holding nothing back.

| Link | What says that the peer reads |
|---|---|
| TCP and TLS on Linux and Android | `tcpi_bytes_acked` of `TCP_INFO` |
| TCP and TLS on Windows | `BytesOut` less `BytesInFlight` of `SIO_TCP_INFO`, the probes of a shut window left out |
| any other (macOS, lwIP, Zephyr, a Unix-domain socket, vsock, WebSocket, QUIC, a program's transport) | the bytes the link takes alone: a peer that leaves it no room for `wait_before_close` is one that reads nothing |

The lease of a link whose read stopped is judged by the peer's bytes. What the peer sends meanwhile, its
KeepAlives among it, lies unread in the stream, so nothing the session reads says that it lives; and
that something lies there says it of no one, as a peer that stopped leaves its last bytes there for
good. Nor does what a reply that waited read of the link and the session keeps. Where the lease ends, and
only there, the stack is asked what it counts of the peer (`StreamSocket::peer_counts`): the bytes that
came, read or not, and those it acknowledged. The peer is heard where they moved since a lease of the link last ended, so a peer that lives keeps its link for as
long as the read stands still, and one that stopped has at most one lease more. A peer whose stream is
full both ways moves neither, and the lease ends its link: two sessions that stop each other's read
have that end or the spent wait above, whichever comes first.

| Link | What says that the peer lives |
|---|---|
| TCP and TLS on Linux and Android | `tcpi_bytes_received` and `tcpi_bytes_acked` of `TCP_INFO` |
| TCP and TLS on Windows | `BytesIn`, and `BytesOut` less `BytesInFlight`, of `SIO_TCP_INFO`, those probes left out |
| any other | what the session reads alone: a read that stands still for a lease ends the link |

A link has no such expiry while the maker of an answer waits for its room to go on with it
(`Session::owed_until`, the node `ZEXT_AFTER_ANSWER_ROOM` names), nor while a node stands for it: the
answer of a history cache is whole once the peer reads again, however long it stopped, and the link's
lease alone ends it before. A reply such a maker goes on from is refused at once and never waited with
in the query's callback, so it holds up no step of the session.

That expiry is of a message the read owes. What a link owes for frames answered as sent has no expiry:
the link keeps them while its peer lives, which its lease alone judges, so a peer that speaks while its
program holds its reader keeps its link and hears every frame. A deployment that would rather lose such
a peer states `LINK_TX_NO_PROGRESS_MS`. The session then asks each link, as it reads its deadlines, how
long its stream took none of what it is owed (`BoxedLinkDriver::takes_nothing_ms`), and ends one past
the bound with the one body that ends a link whose lease ran out (`drive::end_as_expired`). A byte taken
starts the time again. The time counts from the first of those questions that found the stream taking
none, and one is due within each bound, so the link ends no sooner than the bound and at most as long
again after it. At 0, the default, no link is asked.

## 5. The read stops past a batch

Decided with the coordinator, 2026-12-10: the read of a link stops only when the Requests it read
and could not answer pass one batch. The tests are
`tests::queryable::two_sessions_that_fill_each_others_stream_with_answers_both_finish`,
`tests::queryable::queries_past_a_batch_kept_while_the_link_has_no_room_wait_in_the_stream_and_are_answered`,
`tests::queryable::with_every_row_held_and_no_room_each_refused_final_leaves_in_order_once_the_link_frees`,
`tests::queryable::two_sessions_that_stop_each_others_read_are_ended_by_their_spent_wait_for_room`,
`engine::parked::tests::a_read_hands_another_while_a_batch_or_less_is_kept_and_the_most_then_fits`
(`crates/wz-capi-coop`) and
`faces::tests::a_link_owed_answers_is_waited_on_for_its_input_and_its_room`
(`crates/wz-runtime-coop`).

### The cycle a stop at the first owed answer made

Two sessions that each ask the other gets whose answers fill the stream between them each come to
owe their link answers it has no room for. Under section 4 each then stopped reading that link at
once and waited for its room alone; the room of each was made only by the other's read, which had
stopped too. Neither read again, though each had only a few Requests unanswered. A stream's room is
its peer's read: a reader that stops at its first owed answer makes its own room depend on itself.

### The invariant

A link that owes answers is read on while the Requests read past them fit one batch. A Request read
while its link owes is kept undispatched in the link's line (`KeptRecords`,
`crates/wz-capi-coop/src/engine/parked.rs`): its bytes as the frame held them, its key resolved as
it was read, and the channel and priority of its frame. What is no Request makes no answer this link
is owed, so it is handed as it is read while no Request waits before it: a peer's answers to this
session's gets, its declarations, its Interests, its data. Behind one that waits it is kept in the
same line, undecoded, with its frame's sequence number, so the program is handed what a peer sent in
the order it sent it ("The line of a link, and the one way past it"). An answer to a get may wait for the program besides (section 8).
Once the link owes nothing its walk hands the line in the order it came, before it reads its input,
until the link owes again.

### A Request read before the end of the declarations

A link that comes up owes its peer the declarations the session holds and the `DeclareFinal` that
ends them. Told at a pace (`declaration-sync-pacing`), that end leaves some time after the first of
them. A peer may take a fragment that comes before it for a fault and end the link, so no chain of
fragments begins there until it left (`Session::hold_chains_of`): a put that fits a frame goes, a
longer one waits as one its link has no room for.

A Request read meanwhile is kept as one read while the link owes answers is
(`owed::Debts::requests_wait`), and handed once the end left. The length of an answer is not known
before its query is dispatched, and a callback on the reader that made one too long would have it
refused where it is longer than the one reply the store holds. zenoh-pico answers no query before
that end either, as it tells a new peer all of it in one call
(`vendor/zenoh-pico/src/session/interest.c` @
`z_result_t _z_interest_push_declarations_to_peer(_z_session_t *zn, void *peer) {`). The link has
its room all the while, so nothing it waits on names that end: the write that sends it wakes the
read. A session that keeps no Request reads on until it comes to one, which it leaves in its
datagram.

### A peer's Interest read while an answer is owed

The answer to a peer's Interest is written as it is read, and stops where its link has no room or
another send holds its face's send place: what is left is owed (`OwedAnswer`, one a face at
most), and its rest is written before the read hands another record. An Interest read while it is
owed is not answered then, and does not stop the read: its CURRENT half is kept owed in the rows
the peer's side keeps its Interests in (`InterestSide::owe`, `crates/wz-session-core/src/pubsub.rs`),
on the row of its FUTURE half or on a row of its own that keeps nothing else, with the entity id
the session numbered next as it was read. Once the owed answer is written, those kept are answered
in turn under the same holds, each from where the session's numbering stood at its read, so an
entity made after it is told by its FUTURE half and not by its answer, as for one answered at once.
The next one that stops is what the face owes then.

One asked again under the id of one kept owed takes its place, and an end of either the one under
way or one kept removes that one alone. The rows are the ones the quota of a face's Interests
bounds (`MAX_INBOUND_SUB_INTERESTS`): no store is added, and a build without `interest-answer`
has none of it. The read stops before its next record only where an answer is owed and the rows
hold that quota (`OwedAnswers::stops`): an Interest read then could be kept nowhere, and a FUTURE
one would be refused its row. So a peer's Interests never hold back its data until it has asked
more than a face keeps, and none is refused a row for the ones kept owed.

The tests are
`tests::owed_interests::a_peers_interests_read_while_an_answer_is_owed_hold_back_none_of_its_data`,
`tests::owed_interests::a_peers_interest_asked_again_while_owed_is_answered_as_asked_last`,
`tests::owed_interests::a_peers_interests_ended_while_owed_are_answered_with_nothing`,
`tests::owed_interests::a_faces_read_stops_at_an_interest_only_where_none_could_be_kept_owed` and
`tests::reader_room::two_interests_in_two_frames_on_a_full_link_are_each_answered_whole`
(`crates/wz-capi-coop`).

### Where the read stops

The read of a link stops before its next record (`Session::reads_stop_for_room`, asked as
`DirectSink::takes_another` after each record and before each walk of the face) where the link owes
and either:

- the Requests kept take more than one batch of the build (`caps::PICO_UNICAST_BATCH_BYTES`); or
- the Final of a Request refused for want of a row waits in its face's send place, no row having a
  place for it; or
- the record it came to has no room in the store below (`KeptRecords::room_for`,
  `KeptRecords::room_for_record`) and nothing of the line can make some: other links' Requests take
  it, or it is a Request longer than the store.

The record it would read next stays where the link holds it, in its stream or in the datagram its
receive keeps (`UnicastRx::resumes_datagram`). The face is told so (`ReadFacts::reads_stopped`)
and waited on for its room alone (`LinkWait::room`): its input is left unread, and a wait on it
would end at once. Its own time is served as a face whose input is held back is
(`ThroughInput::Serve`), so its lease, by what the stack counts of the peer (section 4, "The expiry"),
and its wait for room are judged.

The store is one per session, fixed when it opens: the batch, and past it a head, a key of the
session's own bound, `caps::MAX_KEYEXPR_BYTES`, and the longer of a batch and a message rejoined
from its fragments, `caps::PICO_FRAG_MAX_BYTES`. A key that lies in the Request's own bytes, as one
written whole does, takes none beside them, whatever its length. One composed of a key the peer
declared and what the Request says after it takes its own. How long that is is not known before the
Request is read, so its room is taken for one of four times the session's own bound, and a longer one
takes the bytes it is short of past what is kept and taken, where the store has them. The read is
asked whether it takes another after every record it hands, so the one Request of a batch one read
is let on to past the batch fits; a longer one, rejoined beside others kept, may find no room.

A Request read behind others kept is never handed before them: it is kept, or left where its link
holds it, or, its key one the session has no room for, refused with an Err and never asked
of a queryable. The order is of the Requests that name a key: one that names an alias its peer never
declared is that peer's fault, asks no queryable, and has an Err and its Final at once, before what
the kept ones are answered. The test is
`tests::queryable::queries_behind_one_kept_are_handed_in_their_order_whatever_their_keys_length`.

Several threads may read several links at once (`concurrent-reads`), each let on by the same bytes, so the room of a Request is taken for it
before it is read, in the one hold of the store's lock that says there is some
(`EventSink::leaves_request`, asked with the most bytes the Request takes): it is kept in that
room, or the room is given back. One with no room beside what another read took stays where its
link holds it: no Request is refused for want of room among those kept. The Pushes a read
hands as a run (`docs/design/one-message-paths.md`, R2) count as one such record: a Push takes
none of that room and leaves no Final, so the read is asked before the first of them and before the
record after the last, and a run is never longer than the frame it lies in. The store is
shared by every face; a Request longer than that, which a build whose chains grow to the session's
`transport/link/rx/max_message_size` may rejoin (`growing-chains`), is kept nowhere: while its link
owes answers, or Requests read before it are kept, its last fragment stays in the stream
and the fragments before it in their chain, and it is handed whole
in its turn. A message in fragments of another kind, known by the first byte of its chain, takes its
room in the line before its last fragment is taken, and one longer than the store is handed once
nothing but Requests is kept before it, so the read of the peer's answers goes on past one of any
length. zenoh waits in the same place, its receive task in
the send of the answer before the Request (section 2), and its requester is answered late and not
with nothing. The store holds each kept Request with its face's link (`FaceGate::link`). Those kept as the link's own
read finds its session over are handed first, in the order they came, and then the program is told that
the link went: their answers have nowhere to go, so none waits and none is owed an end
(`DirectSink::hand_kept`). One of a link let go of in another way, a session closed by its program
or a link another one of its peer took the place of, is let go of undispatched and counted stale.

A link's Request is refused only for want of a row, as it is dispatched, and only a Request its
link owes nothing before is dispatched. The refused one's Final is owed by the rows, and the read goes
on. Where they have no place for it, the program keeping every row, or the Finals in every row more than
eight apart from each other in number, it waits in the send place, makes the link owe and
stops its read until it is sent or a row takes it, so a link's send place keeps one refused Final at most
(`LINK_REFUSED_FINALS`, tied to `REFUSED_FINALS` by a constant assertion); the place's overflow
is unreachable for a link (a debug assertion, and a count where it is not built). Nothing on the link
tells of a row that comes free, so past the wait for room the link is looked at again within
`session_drive::LOOK_US` (`Session::owed_until`). The lease of a link so stopped is judged as any
stopped read's is (section 4, "The expiry"): a peer that lives keeps it. The tests are
`tests::queryable::stopped_peer::queries_behind_more_ends_than_the_rows_hold_are_handed_and_each_ends`,
`a_query_behind_ends_that_do_not_follow_one_another_still_ends`,
`a_read_goes_on_over_ends_of_every_kind` and
`queries_wait_unread_only_while_the_program_keeps_every_row`. A group's read
never stops for room: it keeps `OWED_FINALS` of them and its congestion drops past them, as it
drops a reply.

### Why the frame of queries is still answered whole

The test of ruling D1 reads a frame of queries while its link has no room. The first query's
answers fill the link and are held; the read goes on through the frame, and each later record of it
is kept, in order, since a frame is never past a batch. Once the link takes bytes again the held
answers leave, then each kept query is handed and answered, its replies and its Final in the order
the frame asked them.

### The line of a link, and the one way past it

The records of a link are handed to the program in the order its peer sent them, whatever their
kind: from the first Request that waits on, each is kept in the link's line, in the one store, and
`DirectSink::hand_kept` hands the line from its first. Both upstreams read a link in one line, so a
program written to them reads that order, and a queryable that answers from what its subscriber was
handed answers a query with what was sent before it.

A line that could never be passed would stop two sessions for good. A Request handed makes messages
the other way, so where each session's stream is full of what the other has to read first, neither
goes on: the message-dependent deadlock of request and reply over one bounded channel (Song and
Pinkston, IEEE TPDS 14(3), 2003). With a bounded store, order and progress cannot both be promised
whole. What is promised is progress always, and order wherever the store has room:

- where the store has no room for what the link brings next, the first record of the line that is no
  Request goes past the Requests before it (`Session::line_next`, `Next::Past`), and so on until
  there is room. Such a record waits for nothing of the peer's, so the way past always empties: it
  is the escape channel of Duato's condition (IEEE TPDS 4(12), 1993);
- a Request with no room has the records of every link go past, as those of another link may take it
  (`Session::want_room`), and none is kept again until all of them went;
- records that are no Request keep their order among themselves, always, and so do Requests. An
  answer so never goes before a put its peer sent before it, which a subscriber that takes the
  history of a key by a get counts on: the values put meanwhile come before the end of that history.

Each record that goes past a Request is counted (`KeptRecords::pass`) and noted at the first and at
each doubling. The program is told of it
(`crates/wz-capi-port/include/zext/handles.h`, "A QUERY WAITS, AND WHAT FOLLOWS IT WAITS BEHIND IT").

The rule is modelled in `docs/formal/line-in-order`: what is handed stays in order among its own
kind, a record passes a Request only where the store has no room, and everything sent is handed; a
configuration without the way past finds the two sessions standing still.

Decided so, and not otherwise, by what the other rules lose:

| Rule | What it loses |
|---|---|
| The line is never passed; the read stops where the store is full | two sessions that each owe the other more than a stream and a store stand still, where they end today |
| Answers pass at once, puts and declarations wait | the same stop, once the puts behind a Request take the store; and an answer goes before a put sent before it, which loses a value to a subscriber that takes a history |
| Everything but a Request is handed as it is read | the order, with room to keep it |

What a peer declares a key's number to be is the session's own table, and a Request's key is resolved
as it is read, so a declaration of a number is handed as it is read where no record is kept before
it that can name the number (`DirectSink::keep_in_line`). One that gives a number another key waits
until none is kept. A record that is kept is counted against the frame it came in as it is read, so
nothing of the link's own order (its sequence numbers, its lease) waits with it.

The records behind the Requests take what the store has past the batch a read stops at
(`KeptRecords::room_for_record`), so they stop no read sooner than Requests alone do. A group and a
session of datagram links alone keep no Request, so no line stands there: a group's records are
handed as they come, and a datagram link's Request is left in its datagram with what follows it.

The tests are `tests::queryable::line_in_order` (`crates/wz-capi-coop`): what comes behind a Request
that waits is handed behind it, whatever its kind; puts past the room go before it, oldest first,
and are counted; a Request with no room has the puts before it go first, whichever link brought them.
`tests::queryable::two_sessions_that_fill_each_others_stream_with_answers_both_finish` holds the way
past.

### The cycle that remains, and how it ends

A cycle of waits needs each session's read to wait for room only the other's read makes. A
session's read now waits for room only once it has read a batch of Requests it could not answer, so
two sessions that each send the other a few gets drain each other's streams and both finish. Two
that each send the other more than a batch of Requests whose answers fill the stream both stop, and
neither reads the other's answers: the cycle is the one upstream has, and it ends as upstream ends
it. Each link's wait for room is spent after `wait_before_close` (`owed_wait_us`) in which its peer
read nothing; what it owes is then sent as a send whose wait was spent (`RoomAsk::Spent`), which the
session's expiry policy settles, closing the link where the policy closes (section 4, "The
expiry"). No step waits in between: a stopped face is waited on for its room and its due.

### A session of datagram links keeps no Request

Decided by the coordinator, 2026-12-11. The invariant above is a stream's: the cycle needs a room
that only the peer's read makes. A datagram link's room is made by its own socket, which takes
each datagram whole and at once (`StreamFlow::wait_for_room` over a datagram socket), whatever the peer reads. So a
session whose links are datagrams alone (`arena::PlanShape::streams` false: it dials and listens
on `udp/` and learns no locator as it runs, or its build carries no stream link) stops its read at
the first answer it owes, and its room still comes back. It keeps no Request, so it has no store:
the bytes of `KeptRecords` are a place of the session's plan (`PlaceRows`), laid out for a
session that may open a stream and for no other. A session of streams is as the sections above
say.

A stop alone does not keep "no Request dispatched while its link owes". The walk asks whether it
goes on after a record and the reader asks before a walk, and a writer on another thread may leave
the link owing between that question and the next record: the reader may have waited for the
record for seconds. A store of one Request would cover it; what covers it here holds nothing:

- A Request is looked at before it is taken. The walk of a datagram the link keeps asks its sink
  about each Request it read (`EventSink::leaves_request`), before the record is counted, admitted
  or handed. Where the link owes, the sink leaves it: the walk ends at that record, not past it,
  and the datagram is kept with the record's own offset as its resume point
  (`UnicastRx::resumes_datagram`). The bytes lie where they were received, in the link's one
  receive buffer, and the same Request is read again, first, once the link owes nothing. The run
  of units the read was on ends there too (`EventSink::reads_on`), or it would read the same
  Request again at once. An answer owed between that look and the dispatch it lets through is
  one owed during the dispatch, which every session has: an answer is not owed under the
  session's lock.
- A Request rejoined from fragments is looked at before its last fragment is taken, known by the
  first byte of its chain, and of no other message.
  It is asked before the fragment's sequence number is admitted, so a fragment left has moved
  nothing: the fragments before it stay in the reassembly place, which is let go of only when the
  message is dispatched, and the last one stays in its datagram. Both originals rejoin one network
  message from a chain, so no second Request follows the first in it.

The cost is loss, and it is upstream's. While the read is stopped the socket's receive buffer
takes what the peer sends, and drops what is past it. zenoh-pico stops reading in the same place
for as long, blocked in the send of the answer (section 2), with the same socket buffer behind it.
A session of streams loses nothing there, and keeps its store.

The tests are `tests::queryable::queries_read_with_no_room_are_left_in_their_datagrams_and_answered_in_order`,
`tests::queryable::a_query_read_after_another_writer_left_the_link_owing_is_left_in_its_datagram` and
`tests::queryable::a_fragmented_query_is_left_at_its_last_fragment_while_the_link_owes`
(`crates/wz-capi-coop`), and
`session_actions::bundle_tests::a_request_its_sink_leaves_is_read_again_from_its_datagram`
(`crates/wz-session-core`).

### Against the originals

zenoh 1.10.2 reads a link in one loop that hands each batch to its messages' handlers before it
reads the next (`io/zenoh-transport/src/unicast/universal/link.rs` @
`transport.read_messages(batch, link, #[cfg(feature = "stats")] &stats)?;`). An answer made there
that may not be dropped is pushed with `wait_before_close` as its deadline
(`io/zenoh-transport/src/common/pipeline.rs` @ `(self.status.waits.wait_before_close, None)`)
and waits for room inside that push (`io/zenoh-transport/src/common/pipeline.rs` @
`let mut sent = queue.push_network_message(msg, priority, &mut deadline)?;`): the read of the link
stops at the first answer it has no room for, and two peers that fill each other's stream both stop
until the deadline closes the transport. zenoh-pico sends its replies and Finals blocking from its
read task (section 2), with the same cycle. wz stops later, past a batch of unanswered Requests, so
the cycle forms only for peers that send each other more than that, and it ends as upstream's does,
by the spent wait and the expiry policy.

## 6. Every form keeps what its link has no room for

Decided with the coordinator, 2026-12-10. The red test is
`tests::queryable::a_frame_of_queries_read_while_the_link_has_no_room_is_answered_whole`
(`crates/wz-capi-coop`), which failed in the send-lock form (zenoh-pico's three locks, the
multi-threaded library's default) and in both forms of one thread; the contract's test is
`session_runtime::cookie_nonce_draw_tests::a_session_over_a_link_that_cannot_wait_asks_it_for_room_once`
(`crates/wz-runtime-coop`).

### The defect

The store of sections 4 and 5 was built only beside the plans (`wz_plans`). In every other form
a reply or a Final the reader made for a link with no room was sent as a send that waits
(`RoomAsk::Waits`), and the cooperative link answered it at once: it never waits, as a wait under
the holds a send is made under would stop the read that makes room. Its answer, `Congested`, says
a wait was spent, so the session settled a Final as a blocking message's expiry with no wait made,
and a session whose policy closes on expiry closed at the first full ring.

### The contract

- A profile states whether its links wait for room (`SessionRuntime::LINKS_WAIT_FOR_ROOM`,
  `crates/wz-session-core/src/link.rs`). The cooperative profile's do not.
- On a session whose links do not wait, a send that names no way, or names `RoomAsk::Waits`, is
  asked once, as `RoomAsk::Tries` asks: one that finds no room is handed back to its caller as
  `SendWireError::NoRoom`, nothing sent, minted or closed, for the caller to keep or to wait for
  with nothing held.
- A congestion is settled as an expiry only where a wait was spent: the link's own, or the
  engine's, which it names by `RoomAsk::Spent` once its wait with nothing held ran out
  (`owed_wait_us`, `room_wait.rs`).

### One store, every form

The store (`owed.rs`, `parked.rs`, `RowSend::refused`) is built in every build that answers
queries, with no cfg of its own. The forms differ only in the locks its sends take: the plan form
holds a face's place before the session's lock; the send-lock form takes the session's send lock
before any face's place, as every other send of that form does (`Session::send_held`); the
one-lock form and the forms of one thread hold a face's place as their own sends do. A writer that
is not the reader, in a form that writes no plan, sends its reply at once under the hold its
operation takes, where no wait may be made, so it keeps a reply its link has no room for as the
reader does; in the plan form it waits for room with nothing held (`Session::write_plan`).
The form of one face and one thread that keeps nothing of what its peer was told keeps no change
of the declarations a callback makes either: one its link has no room for ends the link, whose
next one is told what stands by its replay (docs/design/kept-room-and-owed-retractions.md,
section 6).

### One writer

What a place is owed is sent by one body (`Session::write_owed`), under the face's send place: the
replies held for it, then the Final of a Request refused there, then each Final its queries' rows
owe, up to the first the link has no room for. The walk of what is owed calls it for each place
(`Session::send_owed_at`), and so do the end of a query, whose Final is owed in its row first
(`Session::answer`), and a reply that goes behind what is held (`Session::reply_behind_owed`).
Each reads what is owed, sends it and lets it go under the one hold of the place, so nothing is
sent twice; what another link's query is owed there is left to the walk, which drops it and counts
it. A peer's Interest is answered under the same place, tried: a place another send holds leaves
the answer owed from its start, and the holder tells the reader as it lets go
(`FaceSite::tell_reader_or_next`), so the read waits behind no send.

### The bounds

Every place an answer is kept is fixed when the session opens. Past each, what does not fit is
refused to whoever made it, and counted; no overflow closes a session, since no wait for room was
made. The tests are `a_reply_past_the_replies_held_for_a_link_with_no_room_is_refused_and_counted`,
`a_reply_made_outside_the_read_waits_for_its_links_room_with_nothing_held`,
`queries_past_a_batch_kept_while_the_link_has_no_room_wait_in_the_stream_and_are_answered` and
`with_every_row_held_and_no_room_each_refused_final_leaves_in_order_once_the_link_frees`
(`tests::queryable`).

| What is kept | Where | Bound | Past the bound |
|---|---|---|---|
| A reply its link has no room for, made on the reader, by a program that drives the session, or by any writer of a form that writes no plan | `OwedAnswers` (`engine/owed.rs`), a store for each place of the faces where the block is the system's pages, one per session elsewhere | `UNSENT_ROWS` replies a store, sharing the bytes of one reply of `MAX_REPLY_PAYLOAD_BYTES` and its head | waited with where it is made ("A reply longer than the store"); that wait spent, or where its maker may not wait, refused to its maker (`ReplyError::NoRoom`), counted (`OwedAnswers::unheld`), an Err before its query's Final; the session stays |
| A query's Final its link has no room for | the query's row (`FinalHolds`, stage `Owed`) | the rows, `MAX_PENDING_FINALS` a session, one for up to 65,536 Finals numbered one after another once none is free | no row is taken past them: the next Request is refused, answered by an Err and its Final (next rows) |
| A put past one frame, or behind one kept, made before its link was told the end of its declarations | the same store, in a form with one for each place and a send place for each face | `PUT_ROWS` puts and `PUT_BYTES` bytes a link, beside the replies' | as a put the link has no room for: refused to a program that drives the session, waited with or dropped past its wait elsewhere; one of more than `PUT_BYTES` waits for the end itself, its wait counted from there |
| A Request read while its link owes | `KeptRecords` (`engine/parked.rs`), one per session that may open a stream; none of datagram links alone | one receive batch (`caps::PICO_UNICAST_BATCH_BYTES`), and room for one Request of the most bytes past it | not reached: the read stops past the batch and the next Request stays in the stream, or in its datagram where none is kept (section 5) |
| What is no Request, read behind one that waits | `KeptRecords`, in the order it came among them | what the row above has past its batch | the oldest of them goes past the Requests before it, counted, and room is made (section 5, "The line of a link, and the one way past it") |
| What a link brings while a reply waits in a callback, past the link's own buffer | `KeptRecords`, beside the Requests | of a stream, what the batch of the row above leaves; a datagram, or a group's, is let in as a Request is, while no more than that batch is kept | the link alone is left to its stack: a stream's peer waits, a datagram socket's queue goes on taking until it is full |
| A refused Request's Final | a link's in the rows, as above, and with no place there in its face's send place (`RowSend::refused`); a group's in the group's row (`engine/owed_finals.rs`) | of the send place, a link's one (`LINK_REFUSED_FINALS`); a group's `OWED_FINALS` (256 on a host, 32 elsewhere) | a link's: not reached, its read stops while its one Final waits; a group's: dropped and counted among its dropped replies; the session stays |

What the store holds is sent once the link has room, in the order held. Its wait is the one wait
in all of this: a link that stays full for `wait_before_close` (`owed_wait_us`), its peer reading
nothing, has what it owes sent once more as a send whose wait was spent
(`RoomAsk::Spent`), which the session's expiry policy settles (section 4, "The expiry"). Where that
policy keeps the session, a reply held is not let go of then, as its maker was told it went: it waits
on for as long as the link lives, as a late Final does, a refused Request's among them, and holds
nothing else back
(`Session::write_owed`). One whose link ends first is counted among the session's lost messages.

### The least store

Asked by the coordinator, 2026-12-10: whether a store of `max(B, R)` bytes, the read stopping
where the store is not empty and has less than `R` free, keeps the same "no Request refused".
Here `B` is the batch (`caps::PICO_UNICAST_BATCH_BYTES`, 2048 by default), `R` the most one kept
Request takes (`REQUEST_MOST` in `parked.rs`: a head of 10 bytes, `caps::MAX_KEYEXPR_BYTES`, 256,
and the longer of a batch and `caps::PICO_FRAG_MAX_BYTES`, 4096: 4362 bytes), and `S` the store
(`KEPT_BYTES`, `B + R`, 6410 bytes).

- It does keep "no Request refused". A Request is handed only where the read was let on: with the
  store empty, which holds it since `S >= R`, or with `R` or more free. Any `S >= R` with that stop
  refuses none.
- It does not keep section 5. Under that stop the read keeps Requests while `used <= S - R`. To
  read on through a batch of them, as section 5 needs to drain a peer that fills the stream with
  its gets, `S - R >= B`: the store is `B + R` again. At `S = max(B, R) = R` the read keeps one
  Request and stops, which is the stop at the first owed answer that section 5 replaced, and the
  cycle of two sessions that each send the other a few gets comes back. The test that holds
  section 5 is `two_sessions_that_fill_each_others_stream_with_answers_both_finish`; it was not
  run against the smaller store.
- The two stops are one rule. "Kept bytes past `B`" (`KeptRecords::takes_another`) and "less
  than `R` free" are the same test at `S = B + R`, so the store as built is already the least that
  keeps both "no Request refused" and section 5. It stays at `B + R`.
- All of this is a stream's. A session of datagram links alone has no cycle to break, and keeps
  no Request at all (section 5, "A session of datagram links keeps no Request").

What makes `R` large is the fragment bound: a Request rejoined from its fragments may be
`PICO_FRAG_MAX_BYTES`. A build that states that bound at or under its batch
(`WZ_LIMIT_PICO_FRAG_MAX_BYTES`) has `R = 10 + 256 + B`, 2314 bytes, and a store of 4362 bytes,
with the same two guarantees. The store follows the build's limits and needs no form of its own.

### A reply longer than the store

A store's bytes are the build's (`UNSENT_BYTES`: `MAX_REPLY_PAYLOAD_BYTES` and a head), and a
program may make a longer reply, or more of them than it holds, while its link has no room. Such a
reply waits for that room in the call that makes it, as the originals' does (section 2):
`Session::reply_lacks_room` in `crates/wz-capi-coop/src/engine/reply_lacks_room.rs`. Nothing is
allocated for it, a reply the store holds is held as before and waits for nothing, and a build with
one link and one thread, or one whose sends end in their call, has none of this body.

- It holds neither the session's lock nor the face's send place between its tries, and its chain of
  fragments goes on from the last one the link took.
- Its bound is the link's want of progress and not the clock: it goes on for as long as the peer
  acknowledges more of what it is sent within each wait, and ends once none was for `wait_before_close`,
  by the one judge of every send that waits (`Session::progress_left_us`). A reply made outside every
  callback waits 5 s where its link states no wait (`LATE_ANSWER_US`), and not what the session states
  for a put: the host of a peer whose receive buffer filled tells of room again only when about all of it
  was read, so the acknowledgements of one that reads slowly lie as far apart as that buffer divided by
  the rate it reads at. No bound tells such a peer from one that stopped, so a program that sends to a
  slower one states a longer wait (`send_ms` in `crates/wz-capi-port/include/zext/links.h`). On a link whose stack says nothing of its peer (the last row of the
  table in section 4, lwIP among them) the bytes the link takes are its progress alone, so a peer that
  leaves it no room for a whole wait is taken as one that stands still, however it reads. The link is
  then known to stand still, and the replies after it are refused at once until its peer takes
  something again.
- A session its spent wait does not close (`tx-expiry-keeps-session`) refuses that reply alone:
  what is held for the same link was told as sent, and outlives that wait as long as the link does.
- It is judged as its link's queue judges an answer (`TxQueueConf::drops_answer`): zenoh-pico sends
  every answer as a blocking message, whatever congestion control its query stated, so there it waits so;
  under zenoh's queue the reply to a droppable query waits as a droppable put does, and is refused alone.
- A reply refused is lost on its link once, as its query's answer ends, whoever drives the session
  (`Session::refused_reply_lost`); one its maker makes again, which then goes, is not lost.
- It leaves no link of the session unread (next subsection). A reply made in a callback is refused at once
  in a session whose `callback-reply-waits` policy is off, and in five places whatever it says: in a step
  the program makes on its own cycle (`zext_session_step`, `Session::steps_for_program`), which returns
  at once whatever a peer does, where the program's own loop over `zp_read` or `zp_spin_once` waits as
  a read task would; where its
  maker goes on from it by itself once the link has room (`ReplyFrom::goes_on`), as an advanced
  publisher's cache does with its memory's lock held, which its publisher's puts take; on a
  link a node of the program stands for, whose runs come back for the room; in a session its program
  drives, whose own steps make the room; and where the wait would hold the last of the receive buffers
  the owners of a pool share, which only a build that states fewer of them than owners has: no link
  could be read into any then.
- A reply made outside every callback, but for one its maker goes on from, waits whatever other links the
  session has, as each blocking put of that thread does. On the one thread of a build the wait sends every link its KeepAlives as they
  fall due (`Session::keep_in_wait`): a peer that reads slowly may hold the reply for longer than the
  other links' leases. What those links' peers send stays in their streams until the program reads.

### The links are read while the reply waits

A callback runs on the thread that reads the session's links. Were they left unread while it waits, a
datagram socket's queue would overflow with nothing said, and two sessions whose callbacks answer each
other would each wait for the other to read. The owner approved this structure on 2026-12-29. Its tests
are those of `tests::waiting_replies`, `tests::owned_faces` and `tests::group_beside`
(`crates/wz-capi-coop`).

1. Where another thread may read, it does: an owner of the pool gives its other links back to the session's
   seat for the wait (`OwnerPool::mark_here`), which reads them or gives them to another owner, as leader and
   followers do.
2. What the waiting thread keeps it reads itself (`Session::read_on`): the link its query came by always,
   whose reader it is, and where it is no owner, as the seat and the one reader are, every other link no
   owner holds. A link given back to a seat that waits itself is read on by that wait, which the give rings
   (`Session::back_owned`). It sends the KeepAlives that fall due, as the read it stands in for would
   (`Session::keep_links`).
3. Nothing it reads is handed over, so no callback runs inside a callback. The bytes lie in the link's own
   buffer behind the unit handed out, which stays where the callback reads it, and past that buffer in
   the session's store. The link's next step takes them back in the order they came, before it reads
   its socket (`Session::takes_input_back`). A group's datagrams are lent to its next step from the store
   (`parked::KeptDatagrams`), each with the address it came from.
4. The peer's leaving is told at once: its Close among what was read, or its stream's end, ends the wait
   if it is the asker's link, and what it sent before is handed over first in any case. Every other
   message keeps its place in the link's order. One handled ahead of the values before it, a declaration
   or a Final, would be handled out of the order its peer sent it in.
5. The wait ends on what it reads as on the room it waits for. The one thread of a build names every
   link that can take more in its wait (`LinkSupervisor::owing_waits`); a group's socket, and every link
   of a build of threads, whose links are read under their own slots, it looks at each millisecond, as it
   looks at the room.

Nothing is allocated, and a build whose sends end in their call has none of it. A step of a link that
keeps nothing in the store asks one bit of a word it has loaded.

What it leaves:

- The store is bounded. Two sessions whose callbacks answer each other make each other's room as long as
  what each sends fits the other's buffer and store. Past that neither makes progress, and the wait of
  one ends at its bound, its replies refused and counted, which is the room the other waits for.
  zenoh-pico's client stands there with no bound, as its socket blocks and has no send timeout
  (`vendor/zenoh-pico/src/link/transport/tcp/tcp_posix.c` @ `return (size_t)send(sock._fd, ptr, len, MSG_NOSIGNAL);`).
- A session of datagram links alone has no store (section 5): each of its links is read into its own
  buffer and past that is left to its socket's queue.
- A group whose own step runs the callback is left to its socket's queue as well: the step is inside its
  walk, whose datagram the callback reads, and the group's receive has the one buffer.

### One line of answers

A link that owes answers held in the store and whose program answers from threads of its own has two
sources for the room it makes: the session's reader, which sends what is held, and the line of the sends
that wait for that room (`FaceLine` in `crates/wz-capi-coop/src/engine.rs`), where a thread's answer
stands, and a callback's that is longer than the store. Either one always first would keep the other's
answers out for as long as it goes on: callbacks that go on answering fill the store as fast as it
drains. So the two take turns, on the count of one line (`wz_replies_in_line`):

- as an answer comes to stand in the line, those held then go first, and then the line;
- once an answer of the line left, by its send or by the end of its wait, those held by then go first
  again, and so on while one stands there;
- a callback's reply made while an answer stands in the line is held and not sent before it, and the
  callback's reply that waits stands in the line behind the others;
- an answer the link keeps a chain of goes on whoever's turn it is, as nothing else leaves before it.

The replies of one query leave in the order they were made and its Final after them, whichever source
each came from: a reply in the line leaves behind any held for its own query, and a Final behind both.
The turns say nothing of the order between answers to different queries, nor between an answer and a put.
A read whose link has the line's turn waits for the line's send and not for the link's room, and that
send's end wakes it (`Session::wake_owed_after`). Nothing new waits: a callback waits only where the
section above has it wait, so not in a session its program drives, nor with a cache's answer.

## 7. The build whose sends end where they are made

Decided by the coordinator, 2026-12-14, under the owner's ruling that the core's defaults are
zenoh-pico's. It is the build without `reader-never-waits` (`wz-capi-coop`'s feature,
`deploy/wz-config.toml`'s capability). No body of sections 4 to 6 is in it.

### The contract

1. A send ends in the call that makes it. A message that may not be dropped (a put with
   `CongestionControl::Block`, a get's request, a reply, a Final, a declaration, a retraction, an
   Interest's answer) waits there for its link's room, whoever makes it: the program's thread, the
   read task, or a callback on it. Nothing is kept for a later step to send: no reply, no Final, no
   Request, no record of what a peer was told, no retraction. The KeepAlive a tick owes is no such
   message: the read asks the link for its room with no wait, and one it has no room for stays owed for
   the link's next turn (`SessionLinkActions::send_owed_keep_alive`), since what fills the stream is
   what its peer hears next, and the read has the session's other links to read.
2. The wait has a bound: `wait_before_close`, never past the lease (`wait_within_lease_us`), the bound a
   put has in every build, since the call may hold up the read that hears the peer and the KeepAlive the
   peer waits for. What a build with `reader-never-waits` keeps for a later step holds up neither, and
   the lease does not bound its wait (section 4, "The expiry"). A spent wait is an expiry, which the session's policy settles
   (`tx-expiry-keeps-session`): off, the link is closed; on, the message is dropped and counted, as
   zenoh-pico's client leaves its session open past a send its socket failed. A stream that took
   nothing for its wait is asked once by each send behind, with no wait, until it takes a byte, which
   gives its link the whole wait again. A frame the stream took a part of was sent: its rest stands
   first in the link's ring, and the session's read, woken for it, writes it on as the stream takes it;
   the next send of the link, its KeepAlive or its close does so before anything of its own. So the
   peer reads every frame whole, as soon as it reads. No wait's end ends a link: its
   lease alone judges its time, and a peer that is slow and speaks keeps it. A session closed by the
   policy drains its links as every closed link does, within its keep-alive interval
   (`docs/upstream-parity.md`, the row on a link's close).
3. Nothing is lost without a word. A close is the link's departure, with its cause, which the
   program's link and connectivity events tell it; a message refused or dropped is answered to its
   sender and counted.
4. A droppable message waits for the transmit lock and for its link's room no longer than
   `wait_before_drop`, and is dropped and counted. That is one wait for all of its links and all of its
   fragments, a link after the first asked for what those before it left of the wait
   (`SendWait::left_in_turn`), made where each asks for room: its frame waits for nothing in its write, and what the stream does not
   take of it is the rest clause 2 speaks of. A get's request that waits with nothing held
   (`wz_request_waits`, `wz-capi-coop`'s `build.rs`) waits no longer than the get's own deadline
   either, in every build: one no link took by then is refused by its call, and its callback is let go
   of with nothing told; one a link took ends by its deadline, told once.
5. What waits with it: every send behind the transmit lock, as zenoh-pico's senders wait for
   `_mutex_tx`, and, where the read makes the send, the read of every link of the session. A wait is
   made with the session's lock let go of where a second thread can need it: a put, a get and a
   reply are decided under that lock and wait and write under the transmit lock alone, and a change
   of the declarations waits for its links' room before it takes that lock. Two waits are made with
   it held, each within the bound: a frame past a change's first, and the rows that stand told to a
   link that comes up, which are read out of the tables that lock guards as they are written.
6. Two sessions that fill each other's streams, each read waiting for the room only the other's read
   makes, stop until the bound, when each wait is spent as clause 2 says. A session whose program
   needs otherwise names `reader-never-waits`.

### Against zenoh-pico

| | zenoh-pico (the pinned version) | this build |
|---|---|---|
| A client's link with no room | the socket blocks and the write waits in it (`vendor/zenoh-pico/src/link/link.c` @ `size_t wb = link->_write_f(link, bs.start, n, socket);`), no send timeout being set on it; the read task waits so for a reply it makes | the same wait, in the send |
| Its bound | none: the write waits as long as the other end does not read. Two zenoh-pico sessions do not wait on each other, since the listener's accepted sockets do not block (next row) | `wait_before_close`, never past the lease, as every wait in a call is, then what clause 2 says |
| A link to a peer with no room | the socket does not block (`vendor/zenoh-pico/src/transport/manager.c` @ `_z_socket_set_blocking(_z_link_get_socket(zl), false)`); the write that took a part or nothing is a failure (`vendor/zenoh-pico/src/link/link.c` @ `if (link_is_streamed && wb != n) {`) the send to the peers does not read, so the message is lost with no word and the next batch follows a torn one on the stream | the wait of a client's link |
| A sender behind another | a blocking one waits for the transmit lock, a droppable one tries it (`vendor/zenoh-pico/src/transport/common/tx.c` @ `ret = _z_transport_tx_mutex_lock(ztc, cong_ctrl == Z_CONGESTION_CONTROL_BLOCK);`) | clause 4 and clause 5 |

The second and the third rows differ by decision (coordinator, 2026-12-14): a wait that never ends and
a message lost with no word are faults of the reference, not a contract a program asks for
(`docs/upstream-parity.md`, section 7). A link to a peer waits for its room as a client's does, where
zenoh-pico drops what the socket did not take, because that drop leaves a torn batch on the stream,
past which the peer reads nothing right. A message to a group is a datagram and tears nothing: a
reply or a Final the group's socket has no room for is dropped and counted.

What the third row comes to was measured on 2026-12-14 with the pinned zenoh-pico on both ends: four
sessions, three dialling the fourth, each putting with `Z_CONGESTION_CONTROL_BLOCK` and asking gets
for 10 seconds over TCP sockets held to 64 KB of buffer, the load of `coop_sends_overlap`
(`wz-capi-pico`).

- No call stopped the run. The longest blocking put took 462 ms, and every thread ended.
- With the three as peers, the fourth last heard two of them 0.8 s and 0.6 s into the 10, while their
  puts went on answering `Z_OK` to the end and no session closed. Those peers heard about 220 of the
  12,000 puts the fourth made.
- With the three as clients, each putter had between 190 and 520 blocking puts answered `Z_OK` that
  the fourth did not hear.
- Two gets had no answer within their 30 seconds.

So the reference passes where this build refuses what found no room within `wait_before_close`, and
passes by losing what it answered as sent. Under this load clause 6 is what this build does instead.

### The locks, form by form

- The send-lock form (`wz_send_lock`: zenoh-pico's three locks) is the zenoh-pico preset's. The
  transmit lock is taken before the session's. A sender takes it, decides under the session's lock,
  lets go of the session's, and waits and writes under the transmit lock. The read task's step holds
  the read slot of its face and takes the session's lock a record at a time, so it goes on while
  another thread waits, and stops only for a send of its own.
- The plans' form (`wz_plans`) writes after the session's lock under the face's own place already;
  its writer waits there.
- The one-lock form (`wz_one_lock`) has a second thread beside the sender, so it may not wait with
  its one lock held: the read step is made under that lock and a droppable put takes it. It lets go
  of the lock for the wait and takes it again. No callback is run with the lock held, so a callback's
  send takes it as any thread's does.
- With one thread nothing stands behind a wait, and the send waits with whatever it holds.

### Which builds name it

| Build | `reader-never-waits` |
|---|---|
| the zenoh-pico preset; `host-peer`, `host-peer-admin`, `host-peer-admin-st`; `host-client-tcp-query`, a client of one link | off |
| `host-peer-raweth` | on: each face's own send place, which it names, keeps one face's wait from another's send |
| `host-peer-ext`, `host-peer-ext-admin`, `host-peer-ext-admin-st`, `host-peer-all`, `host-peer-all-st` | on |
| every build of the zenoh-c ABI and of wz-zenoh on the cooperative engine, the router's among them (`host-c-peer`) | on |

`face-send-places` (which the router names), `app-transport` and a publish to several faces or to none
(`atomic-tx`, `publish-targets`) turn it on: a face's own place is there so that one face's wait holds
no other, a program's own transport makes its room in the program's own steps, and a promise of room on
every face is asked with no face waited for.

## 8. The read of a link stops behind a get's callback

### The defect

The calls of one get never overlap. A reply another link brings while one runs waits in the session's
hold of replies (`MAX_PENDING_REPLIES` rows, and the bytes of the key arena), and one that found no
room there was let go of: two peers answering faster than the callback takes them lost what the hold
could not keep. zenoh waits in that place, its receive task inside the callback of the reply before.

### The invariant

What an answer is handed or kept by is taken before the answer is read, in the one hold of the
session's lock that asks for it (`SessionTables::place_answer`): the call of its get, where none runs
and none is waited for, or a place in the hold. Where there is neither, the read of THAT LINK stops
before the answer (`EventSink::leaves_answer`, `crates/wz-capi-coop/src/engine/direct/left.rs`): the
record stays where the link holds it, the link's stream holds its peer back, and the thread reads its
other links. A thread never waits. The last fragment of a long answer is left so, the fragments before
it staying joined. A call or a place taken and not used (a reply consolidated away, or of a get that
ended) is given back once the reply is handled.

Only a reply whose get may be answered from more than one place asks: while every get of a session was
asked of one link alone, its answers come one after the other and nothing is taken for them.

### What waited is handed one by one, by a thread that holds no link

The end of a call says whether something waits for it. A link's step that is told so notes it, lets go
of the link and only then hands what waited (`Session::hand_waited`), one reply in each call, its room
given back after each. An owner of the
pool is marked blocked for that time, so its links are read by another, and the seat gives the calls to
an owner as it gives the ends of gets. The other owner may stand in a call of its own, which no mark
tells: ten milliseconds after it began, the owner leaves the rest owed to the pool (`OwnerPool::owe`),
and an owner makes the calls owed for a session once between two turns of its links. A step that made such a call reads no other
record, of any kind, before it lets go of the link: a slow subscriber's Push behind the answer would hold
up what waited. Nor does a step go on past a call that returns ten milliseconds or more after it began.
So where a thread reads several links, each waits for one call of every link that answers, one round of
them, and not for those of a batch, however the answers lie in their frames. The pass behind a look at
the session's own entries, which a read whose links always hold input makes once in `UNLOOKED_UNITS`,
reads every link as well: the look asked for none of them.

The gets whose replies wait are served by turns, one reply each (`SessionTables::take_waiting`): a get
whose answer never ends holds each other back for one call of its own at a time.

A link left behind keeps its receive buffer. So a host's session has a buffer for each link
(`RX_POOL_BUFFERS`); an image for no operating system has two by default. Wherever the links that answer
hold every buffer, another link is read only as one of them is read through: late by the calls of the
answers left, not lost. Where the memory of a session is committed in parts, its open commits two of
them and each other one as a link first holds it. A link whose buffer finds no memory then waits as one
that finds none free does, and asks again.

### Whose turn it is

What comes free is handed over, in the order of a ticket lock: the links left stand in one line
(`crates/wz-session-core/src/answer_line.rs`), and what the first of them waits for is its. A link that
asks later finds it taken, though it is free, and stands behind them all. A link's turn is spent where it
takes a place or the call, in the hold that asks (`SessionTables::place_answer`), and not where it is
told: one told of room it did not come to in time was asked again only after a turn of every other
link, and could lose that one too, while the others were read on.

| Promise | What holds it |
|---|---|
| Of `n` links in line, one waits for at most one answer of each other | the one that takes is first, and asks for its next answer behind every link that waits by then |
| An answer however long finds its room | the room is the first's until it takes it, so what is given back gathers for it |
| A link never waits for another get's callback where its own is free | the call of a get is kept for the first link of that get, a place for the first of all |
| No link is left with nothing to tell it | what frees a place, a call or a get, and a link that leaves the line, tells the line in a hold of the session's lock (`Session::tell_line`), and a call that runs is left to say at its end that something waits |

A search of every schedule of three links and two gets, a link lost and a get ended at any time, holds the
first and the last (`answer_line`'s tests). What the session answers its own get takes no turn.

### Its ends, and its lease

A get that ends (its deadline, its cancellation, its querier's undeclaration, the session's close) has
every link left before an answer to it read on at once, whether the call that runs has returned or not
(`Session::tell_line`). A link that ends leaves the line as its step finds it over
(`Session::leave_line_over`). A link stopped here waits for the program and not for its peer, so what
its peer sent and nobody read counts as heard at each look at its lease
(`LinkPump::hear_unread`), and the link's own KeepAlives leave meanwhile. This is not the rule of a
read stopped for the link's room (sections 4 to 6), which leaves the link to its lease. Where both stop
one link, the rule of the room holds.

### What it leaves

- Everything else a stopped link carries waits behind the answer: its peer's values, its answers to
  other gets, its declarations and its Close. A peer that dies meanwhile is found once the link is read
  on.
- A callback that itself waits for something a stopped link is yet to bring waits till its get's
  deadline. Where as many callbacks as reading threads stand, no link is read.
- A peer whose answers are taken so slowly that its link has no room for the length of a send's wait is
  refused by its own session. One batch of many short replies may take longer to hand than that.
- A datagram link holds nobody back: what its socket has no room for is lost.
- An answer longer than the longest message the session rejoins is let go of, whoever sent it: no room
  would hold it. Its first bytes name the get, which is told `Reply lost`, and a router sends the error
  back to whoever asked.
- A reply that no link's read can stop before is still let go of where the hold is full, and its get told
  `Reply lost`: one of the session's own queryables or tokens, of a group's member, or passed on by the
  engine's router.

## 9. The read of a link stops behind a declaration watch's callback

### The defect

One call of a session's declaration watches is out at a time, and what the reads hear while it runs
waits in a room of two events (`HEARD_EVENTS`, `crates/wz-capi-coop/src/engine/decl_watch.rs`). Two
are enough beside one read. Where threads read a session's links beside one another, or the call is the
one that tells a watch, as it is declared, what the peers hold, the third event found no place and was
counted lost: a program that asks each queryable it is told of asked one too few, and never learnt
which.

### The invariant

While a watch is declared, the read of a link asks before each Declare, under the session's lock,
whether the room has a place for the one event it may make (`DirectSink::leaves_declare`,
`crates/wz-capi-coop/src/engine/direct/left.rs`). Where it has none the read of that link stops before
the Declare, by the stop of section 8: the record stays where the link holds it, unread, and the
thread goes on to its other links. The hold it asked under is the one the Declare is dispatched under,
so no event of another link takes the place in between. No event is copied anywhere else, and no
place is added. A session with no watch reads one word for each Declare.

A place comes free only as a call ends, so the caller of the calls tells the links left after each
(`Session::read_left_declares`), in their turn of the line of section 8: a place is the link's that
waited longest for one. A link notes itself in the one word that says whether a call is out, and asks
again once it has: either the caller finds the note as its call ends, or the link finds the place.

Its lease is that of section 8: what the peer sent and nobody read counts as heard, and the link's own
KeepAlives leave meanwhile.

### What it leaves

- Everything behind the Declare waits with it, and a Declare that would reach no watch is left too: its
  key is not read to ask. A callback that waits for what such a link is yet to bring waits for itself.
- What finds no place is still told as a loss (`DeclWatchEvent::Lost`) in a build that carries no
  `query`, whose links have no such stop, and in one of a single thread where the callback that tells a
  watch what the peers hold steps the session itself. A group's members are not watched.
- A session set to lose a link whose peer's declarations make no progress counts the time its own
  callback stops them.
