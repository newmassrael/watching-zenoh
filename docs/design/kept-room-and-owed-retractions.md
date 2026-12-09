# The send lock's keep: room reserved, retractions owed

Where the faces share the session's send lock (`wz_send_lock`, the pico preset's threads with
listen or group and without `face-send-places`), an operation decides under its take and keeps
each change it tells a face in one bounded keep (`engine/kept.rs`, `KeptChanges`): sixteen
changes and four keys of text. The changes are written once the take is let go of, with nothing
of the session held while a link's room is waited for. This note is what the session does when
that keep has no room.

## 1. A declaration reserves its room before it decides

A declaration (an entity of any kind, a write filter, a key the program declares, a matching
listener, a redeclaration of one entity) reserves the most one operation keeps
(`OPERATION_CHANGES`, `OPERATION_TEXT`) under its take, before it changes anything of the
session (`Declarations::reserve_behind_owed`, `Legs::reserve`). No other operation keeps a
change while the take holds the keep, so the room is the operation's from the check to the
write: there is no gap in which another thread takes it. Refused, nothing is declared and the
caller reads an explicit error (`Declined::ExceedsCapacity`, `RedeclareRefusal::NoRoom`); the
peers are told nothing. A decision that keeps more than it reserved is a fault of the decision,
found in a debug build (`KeptChanges::charge`).

A liveliness subscriber with history asks its Interest after it was handed the tokens the session
knows, outside the take, as zenoh-pico does. Its declaration reserves the ask's room with its own
and pledges it to the ask (`Keeping::pledge`), which no other reservation can take until the ask
redeems it: the two are made or refused as one operation, and no declaration stands whose
Interest then finds no room.

## 2. A retraction is made locally at once; only its wire message is owed

A retraction cannot be refused. Most undeclarations come from a drop (a C handle's drop, a Rust
`Drop`), which has no caller to answer and has already let go of the callback's context; an
entity left declared would call a callback whose context is gone. So the local effect happens
now, whatever the keep holds: the row leaves every lookup, its callback is let go of and the calls
in flight are waited for. What the keep has no room for is the message the peers are told, and
that is owed.

The debt is the row's own state, one per row, so what is owed is bounded by the tables and never
grows a store of its own. A key expression declaration let go of by its last holder with no room
for its retraction stays in its table as `KeyexprStage::RetractionOwed` (`wz-session-core`,
`SessionTables::owe_keyexpr_retraction`): its id stays taken, its row keeps its place in the
table, so a new declaration may find the table full meanwhile, and the replay still counts it, so
a face that joins in between is told it and then its retraction, never a retraction of a
declaration it was not told. The session's close ends every debt, as it ends what the peers hold.

## 3. Owed retractions go first, and are paid when room is made

What the peers are told stays in the order the session decided it:

- Every operation of this form keeps the retractions owed first, in the table's order, each once
  room is reserved for it (`Declarations::repay_retractions`). A declaration reserves its own
  room only behind them: where they cannot all be kept, it is refused.
- The writer of the changes that held the room pays the rest as soon as it has written them
  (`Session::repay_owed`), whatever operation comes next or none. Room in the keep is freed only
  by those writes, and the send lock orders each write against each debt, so a debt is never left
  for an operation that may never come.

A declaration of a key whose retraction is owed would hold the row again with nothing to tell
(`declare_keyexpr_on` takes a `RetractionOwed` row as it takes a `Retired` one). Through the
engine it is refused instead: its reservation stands behind the debt, so while the debt has no
room neither has it, and once the debt is paid the key is declared anew. The peer is told the
key went and, if the program asks again later, that it came back: the order the session decided.

## 4. Stage 1 and stage 2

Stage 1 owes the retraction of a key the program lets go of. An entity's and a write filter's
retraction still decide with no reservation: where the keep has no room their face leaves the view
and its link is ended (`Replays::exclude_refused_now`), the local effect made at once all the
same. The test `an_entitys_retraction_with_no_room_in_the_keep_leaves_its_face_for_now` names
that path. Stage 2 gives the entity and filter rows the same owed state: the row leaves every
lookup and its callback goes, its id is not handed out again until the debt is paid, the replay
counts the row and does not tell it, so paying it sends no retraction a face was never told, and
that test turns into the owed retraction's.

## 5. One body

The send lock's decision is one out-of-line body for every operation
(`Session::planned_kept_once`, `planned_kept_body`, `planned_now`), each caller's generic
wrapper only moving its answer out of a `&mut dyn FnMut`: the reservation, the repayment and the
write are not copied into each declaring door.
