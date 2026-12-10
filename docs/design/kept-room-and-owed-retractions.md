# The send lock's writes: what each face was told, and what it is owed

Where the faces share the session's send lock (`wz_send_lock`, the pico preset's threads with
listen or group and without `face-send-places`), every write to a link is made under that lock,
and a write that waited for a link's room there would hold every other operation of the session
behind it. This note is how a change of the declarations reaches each face without any take of
the session waiting for a link's room.

## 1. The tables keep what each face was told

Beside each row of the session's tables (key expressions, entities, write filters) the tables
keep the faces the row was told to, tagged by the row's generation so a slot taken again starts
told to none (`wz-session-core`, `session_tables/told.rs`, `ToldRows`). A row told to a face
keeps its slot past its going (`RawSlots::keep` in `slot_map.rs`): it leaves every lookup and
its callback is let go of as any row's, but no row takes the slot and its generation stays, so
its told set still names the faces its retraction is owed to, and what that retraction says is
kept beside the set. Beside them, a mark of the faces that may be owed something. Every other
form keeps none of it (`Untold`, zero bytes) and tells each change as it is made.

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
  declaration that stands, at the replay's pace.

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
