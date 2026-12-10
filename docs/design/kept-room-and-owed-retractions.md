# The send lock's writes: what each face was told, and what it is owed

Where the faces share the session's send lock (`wz_send_lock`, the pico preset's threads with
listen or group and without `face-send-places`), every write to a link is made under that lock,
and a write that waited for a link's room there would hold every other operation of the session
behind it. This note is how a change of the declarations reaches each face without any take of
the session waiting for a link's room.

## 1. The tables keep what each face was told

Beside each row of the session's tables (key expressions, entities, write filters) the tables
keep the faces the row was told to, tagged by the row's generation so a slot taken again starts
told to none (`wz-session-core`, `session_tables/told.rs`, `ToldRows`). Beside them, a store
of the retractions owed (`OWED_RETRACTIONS`, sixteen in the cooperative engine), each with the
faces it is owed to, and a mark of the faces that may be owed something. Every other form keeps
none of it (`Untold`, zero bytes) and tells each change as it is made.

What a face is owed is read off this state, not kept as copies of messages: a declaration that
stands and was not told to the face, and a retraction owed to it. One reading gives the order
(`SessionTables::next_owed`): the retractions first, in the order the rows went, then the
declarations in the tables' order. So a key declared again after a retraction is told under its
new id after the old id's retraction, and an entity's retraction goes before that of the key
expression its going let go of.

## 2. A change marks; one writer writes

A decision changes the rows and marks what it changed: a declaration marks every face as maybe
owed it; a row that goes is owed, as a debt, to the faces it was told to and to no other
(`SessionTables::owe_retraction`). A declaration retracted before any face was told it is owed
to none: no face is sent a retraction of an id it never held. A redeclaration owes every face the
row again (`tell_again`).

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

## 3. A retraction past the store ends the link it is owed to

A retraction cannot be refused: most undeclarations come from a drop, which has no caller to
answer and has already let go of the callback's context. So its local effect is made at once,
whatever the store holds. Where the store has no room for its debt, the debt is not kept and the
faces it was owed to are lost (`take_lost`): their links are ended, and each comes up again told
nothing, its peer holding what a new link's peer holds and told what stands by its replay. This
adds no policy of its own: it is the path a lost link already takes. A client's session holds
one link, so it ends with it.

No declaration is refused for want of room, and no change is answered as written and then
dropped unseen.

## 4. One body

The take of an operation is one out-of-line body for every operation (`Session::planned_told`,
`tell_owed_before`, `tell_owed_after`); the writer is one out-of-line body for the operation,
the read, the send after a take and the replay's turn alike (`Replays::tell_owed`); a face's
tell, through an operation's legs or through a link lent to the writer, is one body
(`tell_face_by`).
