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
