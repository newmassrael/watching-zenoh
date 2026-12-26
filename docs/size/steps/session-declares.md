# What a session's own declarations cost

Status: in progress, 2026-12-25.

Diet steps SD of a session that declares while it is open: a subscriber, a liveliness subscriber with
history, a publisher whose matching is watched. The bar is the reference's total in each case.
`docs/size/steps/decl-receive.md` owns what the peer's half of the same scenes costs.

| step | what goes | cells it moves |
|---|---|---|
| SD-1 | the walk of every face for each face a history reads | a history |
| SD-2 | the bytes two keys share, compared twice by the relation of two keys | a subscriber, a publisher's matching |
| SD-3 | a declaration judged twice for the watches of declarations | a history, a subscriber |
| SD-4 | a filter's verdict and its matching status, a walk each | a publisher's matching |
| SD-10 | a key walked against the one it is equal to | a declaration received on a key watched or written |
| SD-12 | a pass of the session's own entry to tell a matching listener | a declaration received on a key written |
| SD-13 | a second round of the watches' hand-out, to find it empty | a declaration received on a key watched |
| SD-14 | the walk of the peers' rows for a filter a declaration opened | a declaration received on a key written |
| SD-15 | the walk that looks for the matching listener just declared | a publisher's matching |

Instructions of the session that declares, on main of `57d5640d7da` (M):

| case | many threads | reference | one thread | reference |
|---|---:|---:|---:|---:|
| a history that meets no token | 21,574 | 21,649 | 20,443 | 18,203 |
| a second subscriber on a key | 12,398 | 9,543 | 11,787 | 10,556 |
| a subscriber undeclared and declared | 11,556 | 9,347 | 10,943 | 10,357 |
| the subscriber's undeclaration alone | 4,064 | 2,729 | 3,887 | 2,366 |

## 1. SD-1: a history walks the places, not the numbers

A history is handed a token at a time with the session let go of between two, so its walk goes on from
where it stood in a later hold. It stood at a face's number, and found the next face by the least
number above it among all: a walk of every face for each face, then a look-up of the one found. In the
first line above that walk is 3,018 instructions (M, many threads, main of `f3acc11be02`; no body of it
changed since), and it grows as the square of the faces.

It stands at a place now, and passes each place once: about 400 is left (E), which would take the one
thread's case under the reference.

**Read.** On main of `4a2f91890ec` (M) a history that meets no token is 18,033 with one thread against
18,203, so that cell is won. One that meets tokens moved from 12,383 to 12,142 with one thread and from
13,142 to 12,904 with many, against 9,470 and 11,332, so it is not.

**A place is given on, and a number is not.** A face that goes while a token is handed may leave its
place to one that comes. The peer of that face declares its tokens to a subscriber that stands already,
so each is told as news, and the history reads none of them, as it reads no face numbered since the
subscriber was declared. Before this step it told such a token once more. By the same rule the place
alone names a face for the whole walk, and no number is kept beside it.

**The order.** The faces are read in the order of their places. The dialled face has the first place
and the highest number, so its tokens are told first where they were told last.

**Once.** Each token is told once to a subscriber with history. A peer's token keeps the last entity id
the session had handed out as it was bound, in the room its row had for a completeness no token states.
A history reads the tokens bound before its subscriber's own id, whichever face they came by, and one
bound since is news alone. The session's own token is handed under a later hold than the one that
declared it, so its walk stops at the token's id. zenoh-pico and zenoh each read the tokens that stand in
one hold and hand a later one as news (`vendor/zenoh-pico/src/net/liveliness.c` @
`_z_liveliness_subscription_trigger_history`, `zenoh/src/api/session.rs` @
`let known_tokens = if history {`).

**Images.** At `c066e15c18d` over main `2e0bf05d7b8` (M): nostd +0, pdef -64, api +0 and the DLL -96, static RAM +0
in each.

## 2. What a publisher's matching sends, and that it stays

A matching listener asks nothing of its own: it is a callback on the row of its publisher's filter
(`declare_filter_matching_listener`), and reads the answer that row holds. Neither does the filter here:
the sessions are peers with no router, and such a peer sends no Interest, as zenoh-pico's does not
(`vendor/zenoh-pico/src/net/primitives.c` @ `_z_session_has_router_peer(zn)`). The two messages of the
scene are the key's: 21 bytes declare it as the publisher is declared and 7 undeclare it as the publisher
goes. The figures of the reference's second session are those of an empty turn.

| cell | wz | reference |
|---|---:|---:|
| declared, the first session: L1 misses, many / one thread | 680 / 628 | 502 / 436 |
| undeclared, the first session: L1 misses, one thread | 405 | 355 |
| declared, the second session: instructions, many / one thread | 4,143 / 3,746 | 880 / 989 |
| undeclared, the second session: instructions, many / one thread | 3,597 / 3,209 | 880 / 989 |

**Both messages stay under the default.** zenoh-pico's publisher declares its key to every peer
(`vendor/zenoh-pico/src/net/primitives.c` @ `_z_declared_keyexpr_declare(zn, &publisher->_key, keyexpr)`)
and undeclares it as its last holder goes, and the default is to send what it sends. So the second
session cannot reach an empty turn, by SD-4 or by any step that keeps the default: it takes a message in.

**Without the messages.** The `key-wire-form` policy, on a build that carries the `key-wire-forms`
capability, declares no key under `literal`, where each write names it whole, and under `on-use` declares
it as a link's first write names it. A publisher declared and undeclared with no write between sends
nothing under either. No row is read under them yet.

**What SD-4 is worth.** It moves the first session alone. The verdict's walk is 564 instructions there and
the listener's own reading of the same rows a part of 239 (M, one thread, main of `f3acc11be02`), so one
walk for both saves 300 to 500 (E) of the 1,349 the case is over the reference (12,619 against 11,270, M,
one thread, main of `4a2f91890ec`). The rest is mostly the message: writing it is 621, and numbering it
and handing it to the link are counted beside.

## 3. SD-10: a key equal to a watched one is known by its text

What a peer declares is asked of each filter and of each watch of the session: does its key meet theirs. In the scene
both are the declared key itself, and the relation of two keys walked both texts a chunk at a time to say so. Of a
subscriber declared to a session that writes the key and watches it, one listener on, many threads (M, extension profile, main of
`ecfc7127691`, 9,966 against 6,709): `keyexpr_walk` 1,216, the relation 756 and `keyexpr_chunk_relate` 628, in four
relations.

A text relates to itself in every way where it is a key at all: a chunk covers itself, and a verbatim one its equal alone.
The receive path had the rule already (`keyexpr_intersects_asked`: a key equal to a pattern has the pattern's facts). The
relation of two keys answers by it now, reading the one text once. A row that keeps its key's facts reads neither: the
watches keep them, as the entities did (`keyexpr_intersects_known`), and a filter keeps that its own key met it once. Two
keys that differ are walked as they were, whichever way they are named: two numbers may name keys that meet.

| what is asked | before | after |
|---|---|---|
| a filter, of a declaration on its key | two texts walked | one compare, once the first was read |
| a watch, of a declaration on its key | two texts walked, as it is heard and as it is handed | one compare, as it is heard |
| the session's own subscribers, of a filter's key | two texts walked for each | one compare for each |
| any of them, of another key | two texts walked | two texts walked |

**Two sessions name a key by one number, and it is not what is compared.** The number would save the compare of the
texts, about 30 instructions for a key of 17 bytes (E), and hold only for a key both ends declared.

**What is taken back.** Four relations of about 650 each, for four compares: 2,480 (E) of the 3,257 the case is over.

## 4. SD-3: a watch is asked of a declaration once

The dispatch asked each watch whether an event reached it, to know whether to keep the event at all, and the hand-out asked
each again, with the session let go of between. The room keeps the answer now, a mark for each row, and the event goes
to the rows it marks. A watch that left its row since is not handed it, and one that came since is owed its catch-up first,
which is how the two are told apart.

A catch-up told a declaration at a time counted those told, and read the peers' tables from the start to reach the next:
the square of what a peer holds, each asked of the key again. It goes on from the face and the id told last, as the walk
of a token's history does (section 1), and the walk that finds the last declaration says so, so no walk is made to find
nothing. A declaration that goes between two calls moves none of the others.

## 5. SD-4: a filter judged again by what moved

A filter's verdict is written again as any hold lets go of the session with something moved, and it holds two halves: the
session's own entities and the peers'. A peer's declaration moves the second alone, and both were read. The first is the
verdict's own word now, where nothing else moved since it was written. Where it did, the session's own subscribers are walked
once for the two answers read of them, what a publisher's filter lets through and whether a write is wanted here. A build
that delivers nothing to its own entities keeps no first half, and none of this.

A listener is told by the peers' answer before the session's own entities are walked, since the row keeps the one for the
verdict that asks it next.

What goes with the three: the count of the declarations a catch-up told, the plane and the row a held event kept, and
the walk of a peer's declarations that lent the arena's key of each (`iter_declared_held`, three bodies). Memory: a
filter's row keeps one mark of its key and a held event a mark for each watch.

**Read.** Sections 3 to 5 together, the session that declares, extension profile with many threads (M, `fcc958ef089` over
`ac6e2f17681`):

| case | before | after | reference |
|---|---:|---:|---:|
| a subscriber to a session that writes the key and watches it | 9,943 | 7,359 | 6,709 |
| its undeclaration | 8,800 | 7,304 | 6,151 |
| the same with a matching listener | 10,607 | 8,420 | 6,866 |
| its undeclaration | 9,105 | 8,249 | 6,495 |
| a queryable to a session that asks the key and watches it | 7,232 | 5,775 | 6,675 |
| a subscriber undeclared and declared | 3,912 | 2,572 | 2,729 |

The last two are won and the first four are not: what is left of them is the pass the session makes of itself after a
declaration that met a filter, and the watches' second round.

**Images.** At `c456c6239e2` over main `0f496031e18` (M): nostd +176, pdef -80, api -80 and the DLL -128, static RAM +0 in
each. The nostd image takes the compare and has no watch whose second judging would leave: `KeyMeets` is 125 more and
the relation of two keys 50 more. The bytes are owed back by the relation, whose generated body reads the shape of a key
twice in line, 233 and 257 B: one body for both is 230 less (E), and is SD-2.

## 6. SD-12: a listener is told where its filter is judged

A peer's declaration that met a filter wrote the faces' tables, and that write alone owed the session a pass of its own
entry: the session taken again, its ledger settled, its due computed, each listener's filter walked once more. The hold that
read the declaration judges the filters as it lets go. It reads each listener's status beside the verdict, and the thread
that let go tells the listener with the session free, where zenoh-pico calls it
(`vendor/zenoh-pico/src/net/filtering.c` @ `_z_write_filter_ctx_update_state`).

A hold whose thread tells no one, as that of a lost link, leaves the telling owed. It is part of the session's due, so the
session's entry makes it.

| a declaration on a key the session writes | before | after |
|---|---|---|
| holds of the session | the step's, and the entry's | the step's |
| the filter's peers walked | for the verdict, and for each listener | for the verdict, and for a listener whose filter's count moved |
| what owes the entry | every write of the faces' tables | a listener left owed |

What goes: the walk that read each listener's status, in its two forms, the count of the tables' writes the ledger kept, and
the count the listeners were last read at, whose place holds the mark of a telling owed. Memory: none.

**Expected (E).** Of a subscriber declared to a session that writes the key, 800; with a matching listener on it 1,258. Not
measured.

## 7. SD-13: the watches' hand-out ends where it finds nothing owed

One caller hands the watches' calls out at a time. After the last call it let the claim go and asked again whether anything
was owed, since a caller that found the claim taken may have left an event for it: the claim taken a second time, the
session with it, and no call found.

The claim ends under the lock that finds nothing owed. An event held before that is handed out by the claim's holder, and
one held after it by the caller that held it, which finds the claim free. The session is taken for a call alone.

What goes: the round that finds nothing. Memory: none.

**Expected (E).** 200 of a declaration or an undeclaration that a watch is told. Not measured.

## 8. SD-14: a declaration answers the filter it opens

The record that binds a peer's declaration asks each filter whether the key meets its own, and the let-go then walked every
face's rows to ask whether any meets it. A declaration adds a row, so it can only open a filter: where it met one, the peers'
half of that filter's verdict is known. It is written there, stamped with the count of the tables' writes this declaration is
about to make, and the judging that finds the stamp of the count it judges at reads it and walks nothing.

A filter that does not open for the meeting alone is judged by the walk, as before: one that counts a complete queryable, or one
whose key covers its own; one whose Interest names one node; and one that asked for an aggregated answer, but on its own key.
So is every filter after an undeclaration, which may close it, and in a build with the router, whose own tables answer for
the other nodes. A declaration the peer's rows had no room for opens it too: rows that miss one are read as reaching every
key.

A session with no write filter compared what a verdict is read off twice, once to know whether to judge and once to know what
stood; the second is asked where a filter is judged.

| a declaration on a key the session writes | before | after |
|---|---|---|
| the filter's key, against the declaration's | once | once |
| the peers' rows | walked for each filter | not read for a filter it opened |

What goes: no body, since the walk still answers an undeclaration. Memory: none; the stamp is the word the listener's
answer was kept in.

**Expected (E).** Of a subscriber declared to a session that writes the key, 170; with a matching listener on it 600, of
which 443 are SD-12's too. Not measured.

## 9. SD-15: a matching listener's first call is begun where it is declared

A listener declared on a filter that matches already is called before its declaration returns. The hold that declared it read
the filter's status and let the session go. The telling then took the session again, walked the table of entities for a
listener owed its status, and found the row just written; after the call it walked once more, to find none owed.

| a listener declared | before | after |
|---|---|---|
| holds of the session after the declaring one, the filter matching | two | one, after the call |
| walks of the table of entities, the filter matching | two | one, after the call |
| both, the filter not matching | one each | none |

The hold begins the call on the row it wrote and records the status as told. The walk after the call stays: a status that
moves while the call runs is told by the thread that ran it.

The door that names the filter's row for the declaration is part of its caller's body now, and no function of its own.

What goes: the walk that looked for the row just written. Memory: none.

**Expected (E).** 13 lines of the first level of the cache for a publisher declared with its listener, and 3 for the door.
Not measured.
