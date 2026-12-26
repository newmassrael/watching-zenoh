# One declaration, one take of its session

Status: in progress, 2026-12-25.

The structural replacement ODT: a program's declaration goes from the C door to its row in one body and
under one take of the session's lock, and no step of it is made twice. The peer's half of a declaration
is `docs/size/steps/decl-receive.md`'s, the arrays the rows lie in `docs/size/steps/tables-at-open.md`'s.

## 1. The cells

Two cells lose by the same bodies, on main of `7b92df0fe0d` (M, one thread unless said).

| cell | session | wz | reference |
|---|---|---:|---:|
| two declarations before any peer is up, instructions | 2 | 6,510 | 2,987 |
| data lines, a publisher whose matching is watched | 1 | 212 | 160 |
| data lines, a declaration watched | 1 | 206 | 167 |
| data lines, a token | 2 | 182 | 156 |
| data lines, a token watched | 2 | 182 | 155 |

## 2. One declaration by instruction

What one of the two costs, body by body (M, the profile of `7b92df0fe0d` halved), and what is left once
the step named has gone in (E, counted in the source).

| part | now (M) | after (E) | step |
|---|---:|---:|---|
| the door's layers, from the exported function to the engine's | 661 | 240 | ODT-4 |
| the session taken and let go of, three times a declaration | 200 | 65 | ODT-1 |
| what a let go judges | 260 | 90 | ODT-2 |
| the handle looks its row up again | 100 | 0 | ODT-1 |
| the row seated: found, taken, written, its columns placed | 990 | 440 | ODT-3 |
| the key: found, its facts read, its number made | 577 | 430 | ODT-3, ODT-4 |
| judged apart, under the lock | 228 | 110 | ODT-2 |
| told to the faces and the groups | 221 | 20 | ODT-2 |
| one declaration | 3,237 | 1,395 | |
| two | 6,474 | 2,790 | |

The bar is 2,987, so about 200 is to spare (E), which is thin: it is judged by a reading, not by this sum.

## 3. The steps

| step | what goes | bodies deleted |
|---|---|---|
| ODT-1 | the take that asks for a lost link before the declaration, and the take that lends the handle its key after it | `write_row_owner`, `EntityHandle::keyless`, `EntityFacts::lends_key` |
| ODT-2 | a declaration announced while no face is up and no group is joined; the deadline written again by a hold that moved the verdicts alone | `let_go_at`, `publish_verdicts_at` |
| ODT-3 | a free slot hung on the free list to be taken off it; the walk of the key rows a number is made by | `add_free_span_slot` |
| ODT-4 | four layers of the door, each with a copy of what is asked; a row written by one body in each table | `door::declare_on`, `door::declare_read`, `SessionTables::write_listener`, `SessionTables::put_entity_filter` |
| ODT-5 | the rows of each table counted in the body that writes one; a kind's bound judged by a body for the queryables and by one for the rest | `SessionTables::entity_room`, `SessionTables::subscriber_kind_room`, `SessionTables::queryables_room`, `session_tables::quota_room` |
| ODT-6 | the engine, the policy, the role, the rule and the owner handed for each part of a composite, all read of its one session | none: `door::declare_part` stays, and why is below |

**ODT-1.** Whether the session's link is lost is asked at the start of the take that writes the row, and
the key is lent to the handle's row by the owner the declaration states. An option that is refused is
told before the lost link is, where the link was told first; each kind keeps its codes.

**ODT-2.** A row waits in the table for the face that comes up: its replay is what tells it. So a
declaration asks once whether anyone hears, and tells no one when none does. This moves the first cell
alone; the other four have a face up. The verdicts and the deadline each keep what they were last
written at, and a let go writes the one whose own inputs moved.

**ODT-3.** No two keys share a number before the counter has gone round, so the rows are walked for one in
use only after it has. A slot is added to a table only when none is free, so the slot added is the
row's as it is added, at the generation it would have been taken at. A let go asks once whether what the
deadline is read off moved: moved, it is written with no second compare, and not moved, a let go that
moved the verdicts alone writes them and does not read it.

**ODT-4.** The door reads the session and the key, asks the entity's facts and hands the engine the
declaration in one frame. A composite, which read both before its first part, declares its parts by one body
apart. The tables write a row of either kind by one body: the slot, the key, its id and its hold are
taken in that body's frame, and a refusal is answered there. What a key's text says of itself is read
for the row that keeps it, once, and not for a write filter's nor for a refused one.

In the nostd image a subscriber's row is written by 229 instructions over 23 code lines, where the
admission and the write apart were 286 over 27, counted by hand along the path in the two images
(callees not counted). The bytes grow: +176 there, +248, +632 and +580 in the other three, static RAM
0. The write branches on the row's kind twice and counts the rows of each table in a loop of its own,
and a library with composites holds the ask of an entity twice, in the door and in the body of a
part. ODT-5 and ODT-6 are to pay for them.

**ODT-5.** A row is written without its table's rows being counted wherever fewer slots are taken than its
bound, which is every declaration but one at a bound. That one reading stands in the write; the count, and
the judgement of what is left, are one cold body for every kind of both tables. A queryable's bound was
judged by a body of its own: a history cache's row past the share kept for caches counts against the
common bound, and every other kind's judgement is that one with no cache beside it.

The four images are 304, 256, 336 and 172 bytes smaller (nostd, pdef, api, ship), static RAM 0. With
ODT-4 the first two are 128 and 8 below where the replacement's fourth step found them, and the last two
still 296 and 408 above.

The engine's own layers stay. The decision has a frame apart where each change is told as it is decided,
so that the telling does not stand on what the row was worked out in; the tables' declaration drawn into
it was built and measured, and what the decision captures is then laid out in memory and read back, which
costs more than the call it saves.

**ODT-6.** A composite reads the session before its first part, so its parts are declared by a body apart
from the door's. Every part was handed the engine, the policy of its key, the role, whether it is told
on the caller's key and the owner of its loan, each read of the session or of the part's kind. The body
reads them now, of the one session it is handed. No composite but the advanced subscriber has a key the
program declared, so the others hand none.

ship is 280 bytes smaller and api 24; nostd and pdef, which hold no composite, are the same to the byte.
Static RAM 0. api and ship still owe 272 and 128 of what ODT-4 cost them. Of api's, 148
stand in the declaration of a matching listener, which grew by 178 in ship at ODT-4 too and by 16 in
pdef; why is not read yet.

The door's body declaring a part too, which was this step as it was planned, was built and measured: api
grew by 416. The door read a part's values out of memory beside its own, 461 bytes more for the 462 of
the two bodies that went, and each composite laid them out for it, 57 to 142 more apiece. One body called
by both would be 89 bytes smaller (ODT-4 found it so) and put a call back on every lone declaration.
