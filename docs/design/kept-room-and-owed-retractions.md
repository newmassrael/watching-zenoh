# What each face was told, and what it is owed

Status: reference, 2026-12-14.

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

Beside each row of the session's tables (key expressions, entities, write filters) the tables
keep the faces the row was told to, tagged by the row's generation so a slot taken again starts
told to none (`wz-session-core`, `session_tables/told.rs`, `ToldRows`). A row told to a face
keeps its slot past its going (`RawSlots::keep` in `slot_map.rs`): it leaves every lookup and
its callback is let go of as any row's, but no row takes the slot and its generation stays, so
its told set still names the faces its retraction is owed to, and what that retraction says is
kept beside the set. Beside them, a mark of the faces that may be owed something. Every form of
the coop engine but those of section 6 keeps them (`CoopTables::TOLD_KEPT`); tables that keep
none (`Untold`, zero bytes) are those forms' and those of the engines outside it, the C ABI
core's (`wz-capi-core`) among them.

What a face is owed is read off this state, not kept as copies of messages: a declaration that
stands and was not told to the face, and a retraction of a row that went while the face was told
it, the told set less what stands. One reading gives the order
(`SessionTables::next_owed`): the retractions first, in the order the rows went, then the
declarations in the tables' order. So a key declared again after a retraction is told under its
new id after the old id's retraction, and an entity's retraction goes before that of the key
expression its going let go of.

## 2. A change marks; one writer writes

A decision changes the rows and marks what it changed: a declaration marks every face as maybe
owed it; a row that goes is owed to the faces it was told to and to no other, marked with the
order of its going, as the tables take it out (`SessionTables::owe_retraction`, called by the
undeclarations of each table), and the engine names what the retraction says beside its id
(`name_retraction`). A declaration retracted before any face was told it is owed to none and
its slot is free at once: no face is sent a retraction of an id it never held. A redeclaration
owes every face the row again (`tell_again`).

One writer writes a face what it is owed (`wz-session-control`, `owed.rs`, `write_owed`;
`Replays::tell_owed` in the engine), one change at a time, each asking the face's link for room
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
what its peers are owed is held by the slot its row keeps until every face told the row took the
retraction (`hold_told_slot`), when the slot is let go of. A face whose link ends holds nothing
from then on (`forget_told`), so the slots held only for it are let go of too. The retractions
owed are as many as the tables' rows at most, and none is ever dropped or ends a link for want of
a place to keep it.

What this costs is a table's room, and it is counted where the row was: a kept slot counts under
its row's own bound beside the table's rows (`Quota`, written into the told set as the row
goes), an entity's under its kind's, a write filter's under its owner's and plane's, a key
declaration's under the table's alone. So one kind whose peers are slow to take its retractions
fills its own bound and no other kind's, and a row its kept slots leave no room for is refused at
the declaration as waiting on retractions (`RegisterError::RetractionsOwed`,
`Refusal::RetractionsOwed`), not as a full table: the standing rows alone would have left it
room, and the room comes back as the retractions are told, not by an undeclaration. No
declaration made is answered as written and then dropped unseen.

## 4. One body

The take of an operation is one out-of-line body for every operation (`Session::planned_told`,
`tell_owed_before`, `tell_owed_after`); the writer is one out-of-line body for the operation,
the read, the send after a take and the replay's turn alike (`Replays::tell_owed`); a face's
tell, through an operation's legs or through a link lent to the writer, is one body
(`tell_face_by`).

## 5. What it costs

A row's told set is its faces' bits, `W` words of eight bytes, and eight bytes beside them
(the generation, the mark of going and the bound it counts under): `8 + 8W` bytes a row
(`a_told_set_costs_a_row_eight_bytes_beside_its_faces`). `W` is the words of a bit for each
face a session holds at most, `ceil((1 + MAX_FACES + GROUP_FACES) / 64)` (`FACE_SLOT_WORDS`
in `wz-capi-coop`, `arena.rs`), and one word in a build that takes no face beside its dial
role's (neither `listen` nor `group`, `TAKES_FACES`), whose `MAX_FACES` counts none. The rows are those of the three tables at the build's bounds:
`MAX_DECLARED_KEYEXPRS` key expressions, `SUBSCRIBER_ROWS` entities and `FILTER_ROWS` write
filters. Beside them, what each row's retraction says: four bytes a key expression and a write
filter (an id), one `Debt` an entity; and one set of the faces that may be owed.

| Form | cfg | `W` at the default bounds | bytes a row |
|---|---|---|---|
| threads, the send lock | `wz_send_lock` | 16 | 136 |
| threads, one lock | `wz_one_lock` | 16 | 136 |
| threads, plans | `wz_plans` | 16 | 136 |
| one thread, listen | `wz_one_send_place` | 16 | 136 |
| any form without `reader-never-waits` | `wz_told_at_once` | none | none (section 6) |
| one thread, dial alone | `wz_told_at_once` | none | none (section 6) |
| threads, one lock, dial alone | `wz_one_lock`, neither `listen` nor `group` | 1 | 16 |
| threads, groups beside links | `group`, `multicast-beside-unicast` | 16 | 136 |

At the default bounds (`MAX_FACES` 1000, `MAX_TASKS` 16) every form that takes faces counts
sixteen words. A build for a small part states its faces: with `MAX_FACES` at most 62 (63 with no
group) `W` is one and a row costs 16 bytes. A build that takes no face beside its dial role's
holds that face alone, so it counts one face whatever `MAX_FACES` says, and its rows cost 16
bytes at every bound (`a_build_that_takes_no_face_counts_its_dial_face_alone`).

## 6. The builds that keep nothing of it

Two builds keep nothing of what a face was told (`wz_told_at_once`, `build.rs`): no told set, no
kept slot, no retraction owed, no face marked. Each change is sent where it is made, to each face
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
