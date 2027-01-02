# What each face was told, and what it is owed

Status: reference, 2026-12-26.

A change of the declarations is made under the session's take, and a write that waited for a
link's room there would hold every other operation of the session behind it: where the faces
share the session's send lock (`wz_send_lock`), where one lock holds the state and every link
(`wz_one_lock`), and in a build of one thread with more than one face, where the other faces wait
with it. A read that waited for room is the cycle of docs/design/reader-stops-for-room.md. This
note is how a change of the declarations reaches each face without any take of the session, or
its read, waiting for a link's room, in every form of the coop engine but those of section 6: the
build without `reader-never-waits`, whose every send waits where it is made, and the one whose one
face and one thread leave nothing behind such a wait.

## 1. The tables keep what each face was told

Each row of the session's tables (key expressions, entities, write filters) keeps the faces it was
told to, in bytes its other fields leave (`wz-session-core`, `session_tables/told.rs`, `RowTold`). A
row told to a face stays in its slot past its going, retired and pinned by its retraction, as a row
a call of which runs is pinned by the call (`owe_if_told`): it leaves every lookup and its callback
is let go of as any row's, but no row takes the slot, so its told set still names the faces its
retraction is owed to, and what that retraction says is read off the row
(`SessionTables::owed_retraction`). Over the rows the tables keep which are told, which went, and a
mark of the faces that may be owed something (`ToldRows`). Every form of
the coop engine but those of section 6 keeps them (`CoopTables::TOLD_KEPT`); tables that keep
none (`Untold`, zero bytes) are those forms' and those of the engines outside it, the C ABI
core's (`wz-capi-core`) among them.

What a face is owed is read off this state, not kept as copies of messages: a declaration that
stands and was not told to the face, and a retraction of a row that went while the face was told
it, the told set less what stands. One reading gives the order
(`SessionTables::next_owed`): the retractions first, in the order the rows went, then the
declarations in the tables' order, and an entity's retraction goes before that of the key
expression its going let go of.

One declaration goes ahead of a retraction (`replacement_owed`): that of a subscriber or a
queryable, whichever the gone one is, which stands on a key meeting its, is not yet told to the
face, and that of its key expression. A peer told the retraction alone holds none while the
declaration is on its way, and its write filter drops what it puts meanwhile, whichever of the two
calls the program made first. A peer with no room for both misses the one told ahead, and a table
that misses a declaration holds nothing back. A token's table that misses one tells no one of it,
so a token's retraction goes first.

## 2. A change marks; one writer writes

A decision changes the rows and marks what it changed: a declaration marks every face as maybe
owed it; a row that goes is owed to the faces it was told to and to no other, marked with the
order of its going, as the tables take it out (`owe_if_told`, in the undeclaration of each table),
and an entity's row notes then the declaration its retraction names, which may go before the last
face takes it. A declaration retracted before any face was told it is owed to none and
its slot is free at once: no face is sent a retraction of an id it never held. A redeclaration
owes every face the row again (`tell_again`).

One walk answers what a face is owed (`wz-session-control`, `owed.rs`, `OwedWalk`) and one loop
writes it (`Replays::tell_owed` in the engine), one change at a time, each asking the face's link for room
once and waiting for none (`TriedSend`, `RoomAsk::Tries`). A change the link has no room for
stays owed. The writer runs:

- under an operation's take, before it decides and after: a face still owed something stands
  behind it, so a message of the operation's own (a put, a get's request) is not sent ahead of
  a declaration it may name; that message is written after what the face is owed, waiting for
  room as the message itself would;
- in the face's read, once its link has room: a face left owing is marked
  (`DirectFace::told_owed`), its read made due, and it waits for its link's room as well as
  its input;
- in a send made after the take (a put's or a get's pass over the faces), before its own message
  to a face that is marked;
- in a turn of a replay: a link that comes up holds nothing (`forget_told`) and is owed every
  declaration that stands, at the replay's pace;
- in the form that writes plans (`wz_plans`), under the decision's own take, each face whose send
  place is free, its place tried alone (`Session::write_told_decided`); a face whose place another
  send holds is written once the take is let go of, under its place and then the session's lock,
  as a plan's leg is written (`Session::write_told_of`, `tell_owed_on`). Both come before the
  plan's legs, and a leg to a face still owed stands behind it as a face with no room does; a
  replay's turn is written under the place and then the lock too.
  A face another send's wait for its room stands on is passed over there as a leg passes it
  (`Session::passes_over`): the room its link makes is that send's, and the face's read writes
  what it is owed after.

A refusal by a link excludes its face where a refusal excludes (`declaration-refusal-excludes`)
and ends a paced turn as a refused turn does; a client's one link refusing a declaration the
operation fails whole fails it whole.

## 3. Every retraction is held by the slot of its row

A retraction cannot be refused: most undeclarations come from a drop, which has no caller to
answer and has already let go of the callback's context. So its local effect is made at once, and
what its peers are owed is held by its row, which stays in its slot until every face told it took
the retraction (`SessionTables::pay_debt`). An undeclaration waits for the calls of the row that
run and for no peer (`holds_row`). A face whose link ends holds nothing
from then on (`forget_told`), so the slots held only for it are let go of too. The retractions
owed are as many as the tables' rows at most, and none is ever dropped or ends a link for want of
a place to keep it.

What this costs is a slot of the row's table, and the text of the row's key, until then. The slot
counts under no kind's bound: the rows that stand count under theirs (`Quota`, read off the row), so
a program that changes its entities all at once beside a peer that reads nothing declares again as
many as went while the table has slots idle. The one table of entities has the slots of every kind's
bound together, and the write filters' has those of the publishers, the queriers and the matching
listeners. A row whose kind has room, and that finds no slot left, is refused as waiting on
retractions (`RegisterError::RetractionsOwed`, `Refusal::RetractionsOwed`), not as a full table: the
room comes back as the retractions are told or the link they are owed to ends, not by an
undeclaration. The pico ABI answers it `ZEXT_ERR_BUSY`, and a full table as out of memory. No
declaration made is answered as written and then dropped unseen.

So a kind changed again and again beside a peer that reads nothing takes the idle slots of the
others, and one of those may be refused for as long as the peer neither reads nor is let go of. To
count a kept slot under its kind instead keeps each kind's slots its own, and refuses a program that
changes more than half of a full kind at once, whatever slots are idle. Slots of their own for the
rows that went would need more places in each set that names a row by its place: the sets of the
tables, which a write reads whole, and the plan of each alias a peer declares, which a delivery
copies (`PlannedRows`).

## 4. One body

The take of an operation is one out-of-line body for every operation (`Session::planned_told`,
`tell_owed_before`, `tell_owed_after`); the writer is one out-of-line body for the operation,
the read, the send after a take and the replay's turn alike (`Replays::tell_owed`); a face's
tell, through an operation's legs or through a link lent to the writer, is one body
(`tell_face_by`).

## 5. What it costs

A row's told set is four bytes that count its going and a bit for each face a session holds at most,
in single bytes (`RowTold`). They lie between the row's other fields, so what a row grows by is what
those leave no room for (`a_told_set_lies_in_the_bytes_its_row_leaves`), and an entity's row keeps
beside them, in the bytes its key's fields leave, the two words its retraction names its key by. The
places counted are `ROW_FACES`: every place of the engine's face table where it holds faces beside
its dial (`wz_many_faces`), those of its groups among them (`told-group-faces`), and sixteen where
it holds none; the coop engine asserts that its own count fits (`arena.rs`).

| Build | places | bytes of the set | a key's row | an entity's | a write filter's |
|---|---:|---:|---:|---:|---:|
| the pico library's bounds, one group | 16 or less | 6 | +0 | +0 | +0 |
| the same bounds, groups beside links | 24 or less | 7 | +0 | +0 | +0 |
| the default bound of 1,000 faces | 1,002 to 1,017 | 130 to 132 | +128 | +128 | +128 |
| no told set (section 6) | none | 0 | +0 | +0 | +0 |

Against the rows as they were before any told set lay in them, on a target of eight-byte words. To
leave the room, an entity's key keeps its `KeyFacts` and a filter's verdict is two cells and not a
padded pair. Beside the rows, one set each of the rows told and the rows gone, and one each of the
faces that may be owed and those up. A build of many faces that counts its memory states its bound of
them (`MAX_FACES`).

## 6. The builds that keep nothing of it

Two builds keep nothing of what a face was told (`wz_told_at_once`, `build.rs`): no told set, no
row held in its slot, no retraction owed, no face marked. Each change is sent where it is made, to each face
whose link is up, and waits there for that link's room, as zenoh-pico's send waits in its socket's
write (`engine/replay/at_once.rs`). A change its link makes no room for within the wait of a message
that may not be dropped is not sent on it, and the link stands, as zenoh-pico's declaration whose
send fails leaves its link: a client's declaration is refused whole and taken back, a peer's stands
for its other faces. A retraction takes its row out either way; a client's that its link did not
take is answered as unsent (`Retraction::Unsent`, `Z_ERR_TRANSPORT_TX_FAILED` in the pico ABI), as
zenoh-pico's undeclaration answers a send that failed, and a peer's is answered as made.

- A build without `reader-never-waits` (`wz_in_place`), whatever its faces: its every send ends in
  the call that makes it (docs/design/reader-stops-for-room.md, section 7). Where the faces share
  the session's send lock, an operation waits for each link's room under that lock before it takes
  the session's (`Session::wait_links_room`), so the take finds the room and the wait holds no
  reader from the session; a link that wait was spent on is waited for no more. The capabilities
  whose changes are decided by what a peer asked or by the program's own steps (`interest-answer`,
  `app-transport`, the router's `face-send-places`) name `reader-never-waits`, so none is in it.
- A build with it that takes no face beside its dial role's and runs one thread, and joins no group,
  routes nothing and answers no Interest: nothing waits behind a change that waits for its link's
  room, as the thread that makes it is the one that would read.

In the second, a sender that may not wait for room, the session's reader and a callback on it, would
wait for the read that makes it; a change of the declarations it makes that the link has no room for
ends the link at once instead, its departure's cause `Resync` (`ZEXT_LINK_CAUSE_RESYNC`), and the
replay of the link the session dials next, at the redial's pace, tells the peer what stands, as
the peer forgot every declaration of the link that ended (`at_once::send`). The send reads
which sender it is where the link has no room, from the reader's seat (one thread calls the
session, so a reader seated is the sender or the read whose callback it is), and from the link's
replay: while it is under way the send waits, as a turn of it that ended its link would end each
next one too, each owing every row. In the first, the reader waits as every sender does.
Nothing of a change is kept apart from the tables: keeping what each face was told is the state
these builds leave out, measured at 10,670 bytes of the no-heap image's text.

A link that comes up is told the rows that stand in the order of section 1, one walk of their
places (`SessionTables::next_declared`), then the `DeclareFinal` of the initial interest where it is
owed one, and a paced replay keeps the place of the next row (`Replay::next`). A row or a retraction
at a place the replay has not reached is left to it: the row is told in its turn, and a row that went
before its turn is told as neither.
