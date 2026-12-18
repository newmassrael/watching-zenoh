# The get's issue: a query writes its legs into its row, and the walk writes them (replacement get-issue)

Kind: a structural replacement, `get-issue` (`GI`), of the core's issue of a get in the api image
(`pico-api-coop-nostd`): `Session::get_on`, the largest body of the query area, with the bodies it
calls to send a request. It takes the issue half of `one-get-method.md` (`GQ`), whose first step
`GQ-1` was withdrawn (section 6 there) and whose `GQ-2` and `GQ-3` are folded into this
replacement's `GI-3` and `GI-4`. It is not `query-path.md`'s (`QP`): the doors write the order,
this replacement is what the engine does with it. Its rows are `GI-1` to `GI-4` of
`deploy/size-steps/register/`.

Every wz figure is a line of the explain of `3f9a22d68f` (`QP-1`'s experiment, 2026-12-18) on api,
each byte by the file and line its owner is read from; the engine's lines are cited at that
commit. At origin/main before `QP-1` lands, `get_on` is 8,337: `QP-1` moves the session's and the
key's reading out of it into `issue_get`. zenoh-pico's figures are the explain of the same build
(pico-api-coop-nostd, zenoh-pico `6a881c21dad1`, 2026-12-18), each body read by line. nostd links
no get (the client builds none) and reads 0 throughout; ship is not read.

## 1. The cell

| | wz, api | zenoh-pico, api |
|---|---:|---:|
| the issue's body | `get_on` 7,983 (`ask_legs`, `ruled_legs`, `settle_issue` and the core's bodies inlined) | `_z_query` 1,061 |
| the request's send | `RequestLeg::send_on` 675, `GetSend::send_to` 565, `RequestLeg::on_no_link` 70 (`one-get-method.md` 1, at `3f61d71de9`) | `_z_send_n_msg` 397 |
| the request's record | inlined (`RequestWriter::new` 200) | `_z_n_msg_make_query` 469 |
| the cancellation's registration | inlined (172) | `_z_pending_query_register_cancellation` 417 |
| the record's room and its take-back | inlined | `_z_unsafe_register_pending_query` 70, `_z_unregister_pending_query` 96 |
| the Finals counted | inlined (the faces' walk) | `_z_transport_get_peers_count` 126 |
| the key's wire form | inlined (`names_on_wire`, `abi_names`) | `_z_declared_keyexpr_alias_to_wire` 104 |
| the session's own queryables | inlined (none asked by the preset) | `_z_session_deliver_query_locally` 3 |
| **all** | **about 9,290** | **2,743** |

Counted on neither side: the transport's write of a network message to each peer's link, which a
put's message takes too (zenoh-pico's `_z_transport_tx_send_n_msg` 1,328 and
`_z_network_message_encode` 91; wz's link write past `RequestLeg::send_on`).

## 2. zenoh-pico's same work, line by line

`_z_query` (`vendor/zenoh-pico/src/net/primitives.c` @ `z_result_t _z_query(const _z_session_rc_t *session,`), 1,061:

| lines | step | bytes |
|---|---|---:|
| 545-549 | the parameters checked | 83 |
| 550-562 | the Finals counted, one per peer and one for the session's own queryables; none: the dropper run | 57 |
| 563-565 | the key copied into the record | 4 |
| 566-578 | the consolidation resolved (`AUTO`), `_anyke` read | 124 |
| 579-609 | the record registered under the lock that opens only on an open session, filled field by field where it lies, the cancellation registered | 203 |
| 610-627 | the request built and sent once | 151 |
| 628-631 | a failed send unregisters the record | 64 |
| headers | the session's lock and its open test (`session.h` 97, `utils.h` 68), the slices 138, the key's copy 52, the rest 20 | 375 |

The bodies it calls, each read by line:

- `_z_n_msg_make_query` (`vendor/zenoh-pico/src/protocol/definitions/network.c` @
  `void _z_n_msg_make_query(`), 469: the message's fields written one by one from the arguments;
  lines 194-197, the payload, the encoding, the source info and the attachment copied by value into
  the message, 306 of it. The request is a value on the stack, made once for every peer.
- `_z_send_n_msg` (`vendor/zenoh-pico/src/transport/common/tx.c` @
  `z_result_t _z_send_n_msg(_z_session_t *zn, const _z_network_message_t *z_msg, z_reliability_t reliability,`), 397:
  the entry (487, 23); one switch on the transport's type (497-509, 134); in unicast every peer's
  link written by one call of the transport under the peers' lock (514-532, 120, and the peers'
  list and lock of `transport.h` 66), a peer named alone pushed into a list of one; multicast and
  the default arm (540, 54). There is no leg: the
  message is one, the writes per peer are the transport's, the same call a put makes.
- `_z_pending_query_register_cancellation` (`vendor/zenoh-pico/src/session/query.c` @
  `z_result_t _z_pending_query_register_cancellation(_z_pending_query_t *pq,`), 417: the record's
  cancellation data cleared (308-310, 53); a handler's argument made on the heap with a weak
  session (311-317, 42 and `weak_session.h` 23); the handler added to the token (319-326, 60 and
  `cancellation.h` 107); the token cloned into the record and its notifier read (327-334, 90 and
  `session.h` 42).
- `_z_unsafe_register_pending_query` (`vendor/zenoh-pico/src/session/query.c` @
  `_z_pending_query_t *_z_unsafe_register_pending_query(_z_session_t *zn) {`), 70: the id taken,
  a record pushed onto the list, its id written. `_z_unregister_pending_query` (@
  `void _z_unregister_pending_query(_z_session_t *zn, _z_zint_t qid) {`), 96: the lock, one filter
  of the list by id.
- `_z_transport_get_peers_count` (`vendor/zenoh-pico/src/transport/transport.c` @
  `size_t _z_transport_get_peers_count(_z_transport_t *zt) {`), 126: the peers' list's length under
  the peers' lock, per transport type.
- `_z_declared_keyexpr_alias_to_wire` (`vendor/zenoh-pico/src/session/keyexpr.c` @
  `_z_wireexpr_t _z_declared_keyexpr_alias_to_wire(const _z_declared_keyexpr_t *key, const _z_session_t *session) {`), 104: the key's
  declared id where this session declared it, its text otherwise.

What zenoh-pico does once: **one record**, filled where it lies; **one count** of what is owed,
the peers' number, set before the send; **one message** made on the stack and **one send**, the
transport writing each peer; **one refusal**, the record unregistered and the dropper run.

## 3. wz's bodies of the cell, by what each asks

`get_on`'s 7,983 B on api by file: `engine.rs` 4,085 (of which `ask_legs` 2,255 and lines of no line
1,059), `session_tables.rs` 950, `get_legs.rs` 471, `slot_map.rs` 425, `engine/group.rs` 242,
`lent_request.rs` 200, `handed.rs` 155, `bounded.rs` 148, `once_rows.rs` 135, the rest 1,172
(the port, the callbacks, the faces, `direct`, `replay`, `ledger`, `reach`, the transport's write).

### 3.1 `ask_legs`, 2,255

| what its lines ask | lines (`3f9a22d68f`) | bytes |
|---|---|---:|
| the issue's own records: the request read off the query, `GetBy` with the callback and the token, `GetSend` and its cells, `unbegun`, `planned`, `owing` | `:20663-20725`, `:20853` | 593 |
| the decision: closed, the key's form on the wire, the deadline, the accept, the mode, a column's hold | `:20769-20839` | 163 |
| the callback taken out of `GetBy` and written into the row, the token's link registered, a cancelling token's row taken back into `unbegun` | `:20875-20919` | 276 |
| the faces walked and owed, the faces owed the key whole | `:20938-20984` | 147 |
| the hold's answer read, the links' outcome read (`took`, `untaken`) | `:21038-21106` | 88 |
| the groups asked, each in a round of its own: the row's place, the take-back of what no link took, the settle, the group's write | `:21114-21280` | 702 |
| the drops at the end of the issue: `unbegun`, `by`, the cells | `:21317-21319` | 260 |
| the statement refused, the destination read | `:20621-20678` | 26 |

### 3.2 The lines of no line, 1,059

`get_on`'s frame: the records of 3.1 spilled and reloaded around every call that takes `&self`
and the closure passed to `planned_with`/`decided`, and the drop glue of `ReplyRow` and `GetBy`
inlined where either may end. They are the cost of the records, not work: they go with them.

### 3.3 The core's bodies inlined

| body | asks | bytes |
|---|---|---:|
| `session_tables.rs` | the row taken: `reserve_get` 196 and its room and id (`kind_has_room`, `GetBounds::of_kind`, `pending_gets_lend`, `EntityIds`, `begun`, `into_callback`) 399; the legs written into the row's column (`owe_legs` 89, `owe_leg` 60, `unsent_leg` 49, `settle_get_issue` 47, `settle_get` 31) 276; `names_on_wire` 90; `cancel_get` 80; `lower_due` 42; no line 63 | 950 |
| `get_legs.rs` | the issue's second column beside the row's: `places_owing` 122, `is_empty` 82, `set` 73, `less` 63, `next_owed` 18, no line 113 | 471 |
| `slot_map.rs` | the row written into its slot: `insert` 175, `vacant_in` 70, `is_full` 43, the slot's room and limit 43, `drop` 23, the rest 71 | 425 |
| `bounded.rs` | the slot's room, `room` 120 | 148 |
| `lent_request.rs` | the request described: `RequestWriter::new` | 200 |
| `handed.rs` | the faces the request is written to after the take (`FaceSlots`) | 155 |
| `engine/group.rs`, the port's group, `multicast_tx` | the groups' rounds | 334 |

### 3.4 By zenoh-pico's step

| step | wz | zenoh-pico |
|---|---:|---:|
| the record taken and filled (3.3's row, slot and room, the decision) | about 1,140 | 331 |
| the callback carried and dropped (`GetBy`, `unbegun`, the end's drops, `cancel_get`, `cancel_get_in`, `once_rows`, `lodge`, `callbacks`) | about 1,120 | 64 |
| what is owed, in two columns (`get_legs`, the leg writes, `handed`, `owing`/`planned`) | about 930 | 57 |
| the groups asked by rounds | about 1,040 | 0 |
| the request described (`GetSend`, the request, `RequestWriter`) | about 580 | 138 and `_z_n_msg_make_query` |
| the faces walked and written (the walk, `names_on_wire`, `direct`, `faces`, `reach`, `replay`, the transport's write) | about 620 | 248 and `_z_send_n_msg` |
| the frame and code of no line | about 1,380 | |
| the rest (the hold, the ledger's due, the token, the outcome) | about 1,170 | 280 |
| **all** | **7,983** | **1,061** |

## 4. The cause

- **The get is described across the issue in records of its own** (`GetAsked`, `GetBy`,
  `PendingGetAsk`, `GetSend` and its twelve cells), each moved, spilled and dropped; zenoh-pico fills
  one record where it lies.
- **The callback leaves by five doors** (`unbegun` at a refusal of the row, a cancelling token, an
  own queryables' row missing, the end of the issue, the row's retirement), each inlining a
  row's drop glue.
- **What is owed is kept twice**: the row's column, and the issue's `owing`, `planned`, `took`,
  `untaken` and `back` beside it, written into the row by `owe_legs` and `settle_get_issue`.
- **The issue sends**: it walks the faces under the take, writes or plans each request, reads what
  each link made of it, takes back what none took, and asks the groups in rounds of their own; a
  put's legs and the declarations owed to a face are written by the engine's walk of the faces
  (`Replays::tell_owed`), which already writes what a face is owed and settles it at the write.

## 5. The structure, and its target per case

**A query writes its legs into its row; the walk writes them.** The issue does what `_z_query` does
and nothing else: under one hold of the session it reserves the row, writes into it where it lies
the callback, the token's link, the deadline, the mode and the accept from the order, and owes in
the row's one column every place the get reaches (each face whose link is up and the reach admits,
the session's own queryables, each group's place, the router's): one word, the count of its
Finals. It lets the hold go and runs, in the same call, the walk of the faces' owed writes over
this row: each owed place is written its Request by the same body that writes a face what it is
owed (`Replays::tell_owed`'s turn), the request's own bytes alone per kind; a group's place by the
group's turn, as a put's groups are. A write a link refuses, or a link lost before its write,
takes the place back by the row's one retirement of a leg (a lost face's, `settle_leg`); the get
whose last place is taken back ends there, as a get whose Final comes. The issue refuses only what
`_z_query` refuses: a closed session, a full table, a token already cancelling, the callback
dropped by the door's one drop with no row written.

What goes: `GetBy`, `GetSend` and its cells, `unbegun`, `owing`, `planned`, `untaken`, `back`,
`settle_get_issue`, `owe_legs` as a second write, `ask_legs`'s groups' rounds, `RequestNow`,
`own_after_take` (both forms), `request_pass`, `GetSend::send_to`, `RequestLeg::on_no_link`,
`FaceSlots` as the issue's after-take set. What stays and shrinks: `get_on` (the hold and the row's
write), `RequestLeg::send_on` (the request's bytes), `RequestWriter`.

Target per case (linked bytes of the cell, section 1):

| case | now | target | zenoh-pico | how it is read |
|---|---:|---:|---:|---|
| api (`pico-api-coop-nostd`) | about 9,290 | at most 3,300: the issue's hold and row about 1,200, the owed word 150, the token 170, the frame 500, the request's leg in the walk 600, the groups' turn 300, the refusal 150, the rest 230 | 2,743 | the explain's line table of each step, by section 3's rows |
| pdef | read at `GI-1` | the api figure's share, as api | read at `GI-1` | the size verdict |
| nostd | 0 | 0 | | not linked |
| RAM | | not grown: the row is the one record; the issue's records were on the stack | | |

**Open gap.** The steps of section 6.2 reach about 7,600 to 8,200 on api, once the send-lock form
keeps its second column and its request writer (section 5.1): the target is not lowered. The gap
is read after `GI-4` lands, from that step's line table: the frame of no line (1,059), the
`GetSend` start (about 340), the callback's hold (`GetBy`, about 240), set line by line against
the body `_z_query` writes one face with (section 2), and the next step (`GI-5`) is designed from
that table. Whether the target moves is decided on it.

The rest above zenoh-pico's 2,743 is the work wz does that it does not: a column per face (a lost
face's leg ends at once where `get-legs-by-face` is built), the groups' places, the key's form per
link (`names_on_wire`), the ledger's deadline.

### 5.1 Where a leg not taken is settled, weighed against the lock form

The structure above writes the Request under the session's lock, as `Replays::tell_owed` writes a
declaration. The api image is the send-lock form (`wz_send_lock`, `wz_request_after_take`): the
first hold decides and owes the legs, the hold is let go of, and each face is written the Request
under the send lock with the session's lock not held. Holding the session's lock over a wait for a
link's room is the coupling that form exists to remove, so the walk-writes-it structure is not
taken there.

The second column (`planned`, `took`, `untaken`, `back`) is weighed against the row settling
itself: each write clears its place in one word of the row under the face's send lock, and the
next hold takes back what is left. Read off the line table of `get_on` at 3f9a22d68f:

| what the row's word would delete | bytes |
|---|---:|
| `planned`, `untaken`, `back` in `ask_legs` | 114 |
| `OwedLegs::less` | 63 |
| `took` and its `OwedLegs::places_owing` (the count of legs issued, kept as a count) | about 80 |
| total | about 260 |

What it would add: the next hold still takes back the leg and reads the get's end under the
session's lock (the row is written only there), so `settle_get_issue` stays; the write reaches the
row with the session's lock not held, so the leg's writer holds a pointer into the arena, and a
token's cancel or the deadline's sweep on another thread can retire the row and a new get reserve
it between the decision and the write: a stale write would clear the new get's place (a leg lost)
unless the row stays unreusable while its issue writes (a mark per row, and its clear on every
path out of the issue). The word is one per pending row (`MAX_PENDING_QUERIES` words), where
`took` is a word on the issue's stack. The writer's settle is already that one word: `took`, set
by `GetSend::told` at the write, read by the next hold, which is the only reader. So the row's
word moves the word, grows RAM, and adds the retirement guard, for at most 260 B.

Correctness the guard would need pinned, which no test pins today because no write reaches a row
with the session's lock let go of: a get whose row its token's cancel retires on another thread
while its Request is written, a new get reserving that row before the write returns, the new get's
leg on that face still owed afterwards (lost otherwise), and the first get's callback told once
(`a_cancel_racing_its_get_on_another_thread_returns` pins the second half alone).

Not taken: the second column stays in the send-lock form, and `GI-2` and `GI-3` are re-read
against it (section 6.2).

## 6. Completion proof and steps

### 6.1 What completion deletes

Of `get_on`'s 7,983 on api, by the steps of section 6.2 as section 5.1 leaves them: the callback's
second door (`unbegun` and `cancel_get_in`, about 300), `planned` in the send-lock form (about
100), and the one group's rounds, its issue's own leg and its `unsent_leg` (about 400): about 800,
with `QP-1`'s doors the cell reaches about 7,600 to 8,200. The rest to section 5's target is the
open gap section 5 names, designed from `GI-4`'s line table as `GI-5`.

### 6.2 Steps

Each step deletes its old path whole in the commit that writes the new one, keeps every test
green, and is measured on the four images against its merge-base; its deltas go in its row. A
step lands when ready (a structural replacement); the replacement is judged when `GI-4` lands: the
cell at or under section 5's target, no old body beside its new one, RAM not grown.

| step | structure | deletes | estimate, api | held by |
|---|---|---|---:|---|
| GI-1 | the callback's one door out: a get begun under a token already cancelling is ended after the hold by the one retirement its token's cancel uses (`Session::cancel_get`), not taken back into the issue. The row is already reserved and then written once where it lies (`reserve_get`, `GetSlot::fill`), the callback and token held by the issue's `GetBy` until then (the lesson of `GQ-1`: no record of the row moved through a result) | `unbegun`, `cancel_get_in` | 300 to 500 | `tests/get.rs`, the cancellation tests, a test of each refusal dropping the callback once |
| GI-2 | the issue's planned legs read off the faces the take owes the request to: in the send-lock form every face of the after-take set is planned, so the column of what no link took is that set less `took` (section 5.1 keeps `took` and the take-back hold) | `planned` in the send-lock form | 50 to 200 | `get_completion.rs`, the after-take tests of `tests/get.rs` |
| GI-3 | withdrawn: the walk writes under the session's lock, which the send-lock form does not hold over a link's wait for room, and `RequestNow` is the one-lock form's alone (section 5.1) | | | |
| GI-4 | the group of a session whose one transport is its group (`multicast-beside-unicast` off, the measured image's form) asked in the hold that decides the get: its row's place taken in the place's turn before the session's lock, its members counted and the query written under both, its leg owed once written; such a session has no link, so no link's answer comes before the group is owed and a get addressed to one node always falls back. The form with groups beside links keeps its rounds | in that form: `ask_legs`'s groups' rounds and their walk of the rows, the issue's own leg (`ISSUE_PLACE`) for the group, the group's `unsent_leg`, the re-read of the get's standing | 300 to 500 | the group tests of `get-one-life.md` 9, `app_transport_doors::a_two_member_group_carries_a_put_and_a_get`, a test of a group's get cancelled by its token in the hold's wait |
