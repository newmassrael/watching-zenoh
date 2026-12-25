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
| SD-5 | the interest a publisher's filter asks and ends each time | a publisher's matching, both sessions |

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
thread's case under the reference. The cell is not read yet.

**A place is given on, and a number is not.** A face that goes while a token is handed may leave its
place to one that comes. The peer of that face declares its tokens to a subscriber that stands already,
so each is told as news, and the history reads none of them, as it reads no face numbered since the
subscriber was declared. Before this step it told such a token once more. By the same rule the place
alone names a face for the whole walk, and no number is kept beside it.

**The order.** The faces are read in the order of their places. The dialled face has the first place
and the highest number, so its tokens are told first where they were told last.

**Not closed.** A token that a face which stood already declares while the history is handed is told as
news, and the walk may read it too, as before this step.

**Images.** At `c066e15c18d` over main `2e0bf05d7b8` (M): nostd +0, pdef -64, api +0 and the DLL -96, static RAM +0
in each.

## 2. SD-5: what a publisher's matching sends

Design, no code. A matching listener asks nothing of its own: it is a callback on the row of its
publisher's filter (`declare_filter_matching_listener`), and reads the answer that row holds. The
bytes are the filter's. It asks its peers for the subscribers on its key as the publisher is declared
(`put_filter`), and ends that interest as the publisher goes (`end_filter`). The scene declares and
undeclares the two together, so both are sent each time. The reference sends neither: the figures of its
second session are those of an empty turn.

| cell | wz | reference |
|---|---:|---:|
| declared, the first session: L1 misses, many / one thread | 680 / 628 | 502 / 436 |
| undeclared, the first session: L1 misses, one thread | 405 | 355 |
| declared, the second session: instructions, many / one thread | 4,186 / 3,797 | 880 / 989 |
| undeclared, the second session: instructions, many / one thread | 3,600 / 3,212 | 880 / 989 |

If neither is sent (E): about 130 lines of cache go from the first session, and all of the second
session's work. The read of the verdicts stays, about 30 lines.

One form is on the table: a filter that goes leaves its interest standing, one a session and in the slot
it had, and the next filter on the same key, plane and links takes it up with the answer it holds. To be
settled before any code:

- zenoh-pico ends the interest each time as a client, so a build that is to send what it sends cannot
  leave one standing unasked;
- whether a listener on a filter that took one up is told the standing answer at once, as one on a filter
  answered in the usual way is;
- the first declaration on a key asks as before.
