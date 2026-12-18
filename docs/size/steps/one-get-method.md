# One get method: the get's issue, its replies and its end once each, in the core

Status: design, 2026-12-18, lane `perf-tx`. Structural replacement `GQ`; it carries the size
register's OL-3c (a get and its replies one method of the core), OL-2c (a get one row of the
relation) and OL-8e (the query job to its bound), whose rows are folded into its steps. It is the
get row (step 5) of `docs/size/steps/one-session-layer.md` section 6, read again body by body. It
follows `docs/size/steps/get-one-life.md` (lane `sz-get`, G1 to G3 and section 9 landed), and
deletes nothing that note keeps for a reason it gives (section 3.3). Nothing was built for this
note; section 6 is the experiment that measures each step's new body before the next step starts.

Readings used:

- the size verdict's receipts of main at `3f61d71de9` (2026-12-18), by symbol, for nostd, pdef and
  api: the columns "pdef / api" below (nostd links no get: `query` is off in that image);
- the size ledger's explain of `pico-api-coop-nostd` at `40e52bfc6e` (schema 6, 2026-12-17), for
  the bytes of a wz body by its source line, and zenoh-pico at the pinned `6a881c21` (1.10.2) for
  its bodies, whole (every area summed) and by line.

The ship image was not measured: its base build fails at `scripts/lib/size_image.py` (an input
defect owned elsewhere), as in the readings of DT and OL-8d1.

## 1. The cell

The query job's requesting side, three jobs, every area, linked bytes of whole bodies:

| job | wz bodies | wz pdef / api | zenoh-pico (api) | over (api) |
|---|---|---:|---:|---:|
| issue | `Session::get_on` (with `ask_legs`, `begin_issue`, `settle_issue` inlined) 8,582 / 8,321; `RequestLeg::send_on` 675; `GetSend::send_to` 565; `RequestLeg::on_no_link` 70; `hand_ended_gets` 94; `note_ended_gets` 26 / 34 | 10,012 / 9,759 | 2,863 | 3.41 |
| reply | `registry::admit_to` 2,587 / 2,652; `Session::hand_reply` 2,178 / 2,131; `SessionTables::settle_leg` 658 / 627; `Session::get_call_ended` 558 / 394 | 5,981 / 5,804 | 2,206 | 2.63 |
| end | `Session::retire_gets_by` 2,193 / 1,546; `SessionTables::take_get` 1,140 / 950; `SessionTables::retire_marked` 583 / 572 | 3,916 / 3,068 | 744 | 4.12 |
| **all** | | **19,909 / 18,631** | **5,813** | **3.21** |

zenoh-pico's side, whole bodies: the issue is `_z_query` 1,061, `_z_n_msg_make_query` 469,
`_z_send_n_msg` 397, `_z_pending_query_register_cancellation` 352, the liveliness snapshot's
`_z_liveliness_pending_query_register_cancellation` 318, `_z_unsafe_liveliness_register_pending_query`
148, `_z_liveliness_query` 73 and `_z_unsafe_register_pending_query` 45; the reply is
`_z_trigger_query_reply_partial_inner` 651, `_z_trigger_query_reply_final` 249,
`_z_trigger_query_reply_partial` 217, `_z_trigger_query_reply_err` 142, `_z_unsafe_get_pending_query_by_id`
62, the reply's own bodies (`_z_reply_steal_data`, `_z_reply_move`, `_z_reply_data_copy` and their clears and frees) 503, `_z_reply_err_steal_data` 126 and
`_z_liveliness_pending_query_reply` 256; the end is `_z_pending_query_clear` 134,
`_z_pending_query_process_timeout_task_fn` 79, the cancellation's 79, the unregisters and the
flush 131, the liveliness snapshot's 250 and the filters 71. The doors (`z_get` 335, the
querier's 564; wz's `wz_capi_pico::get::hand_reply::{closure#0}` 735 / 856) and the codec are
counted in neither column.

The answering side (`reply_query` 1,451, `run_peer_queryable` 1,379, `Dispatch::pin_request`
1,353 on api) is the queryable's, section 5's last step. The entity rows' `entity_call_ended` and
`entity_as`, which `one-session-layer.md` section 5 listed with the get, are the declaration's
(`one-declaration-table.md`, lane `decl-table-1218`) and are not this replacement's.

## 2. zenoh-pico's get, line by line

`_z_query` (`vendor/zenoh-pico/src/net/primitives.c` @
`z_result_t _z_query(const _z_session_rc_t *session, _z_optional_id_t querier_id, const _z_declared_keyexpr_t *keyexpr,`),
1,061 B on api, by step, the lines its explain reads in that file: its own lines, then the inlined
headers.

| lines | step | bytes |
|---|---|---:|
| 545-549 | the parameters' check | 83 |
| 551-562 | the Finals counted, one for each peer and one for the session's own queryables; none: the dropper run | 57 |
| 563-565 | the key copied into the record | 4 |
| 567-578 | the consolidation resolved (`AUTO`), `_anyke` read | 124 |
| 580-608 | the record registered under the lock that opens only on an open session and filled field by field: key, target, consolidation, callback, dropper, timeout, start, Finals | 203 |
| 611-627 | the request built and sent once, the transport writing each peer | 151 |
| 628-631 | a failed send unregisters the record | 64 |
| headers | the peers' count 97, the key's copy 52, the slices 138, the session's lock 68, the rest 20 | 375 |

The record's life after the issue:

- a reply: `_z_trigger_query_reply_partial_inner` finds the record by id under the
  lock, tests its key (`vendor/zenoh-pico/src/session/query.c` @ `if (!pen_qry->_anyke && !_z_keyexpr_intersects(&pen_qry->_key, keyexpr)) {`),
  keeps one reply per key for `LATEST` and `MONOTONIC` in a list (`vendor/zenoh-pico/src/session/query.c` @
  `if (_z_declared_keyexpr_equals(&pen_rep->_reply.data._result.sample.keyexpr,`), and calls the
  callback after the lock; 651 B, of which the list's walk and copy are lines 130-172, 329 B;
- a Final: `_z_trigger_query_reply_final` counts it down, hands the held replies at
  zero and drops the record (`vendor/zenoh-pico/src/session/query.c` @
  `bool do_finalize = (pen_qry->_remaining_finals == 0);`), 249 B;
- every end: one filter over the list, by deadline, id, querier or all (`vendor/zenoh-pico/src/session/query.c` @
  `zn->_pending_queries = _z_pending_query_slist_drop_all_filter(zn->_pending_queries, _z_pending_query_timeout, NULL);`),
  and one clear that runs the dropper (`vendor/zenoh-pico/src/session/query.c` @
  `void _z_pending_query_clear(_z_pending_query_t *pen_qry) {`).

What zenoh-pico does once that wz does more than once:

- **one record**: the arguments are written into the registered record, field by field, where it
  lies; nothing describes the get to another layer;
- **one count of what is owed**, set before the send and counted down by the Finals;
- **one send** of one message, the transport writing each peer, the same body a put sends by
  (`_z_send_n_msg`);
- **one refusal**: a failed send unregisters the record, and the dropper is the one end of the
  callback (`_z_drop_handler_execute`), before or after the record was registered;
- **one end** for every reason, one clear.

## 3. wz's get, body by body

### 3.1 The issue

`Session::get_on` on api, 8,321 B, by the layer and step its lines belong to (the explain's line
table; engine lines read at `40e52bfc6e`, cited here at main's `crates/wz-capi-coop/src/engine.rs`):

| step | where | bytes |
|---|---|---:|
| the door's call, the kind read (`GetAsked`), the statement refused | `:20368-20479`, `:10011-10079` | 189 |
| the issue's records built: `GetBy`, `GetSend` and its cells, `RequestNow` | `:20513-20601`, `:9992`, `:10086` | 579 |
| the decision: closed, the key's form, deadline, accept, mode | `:20604-20673`, `:9529-9545` | 214 |
| `begin_issue`: the row record built, the row begun, three refusals taken back into `unbegun`, the token registered | `:21116-21185`, `cancel_get_in` `:7044` | 659 |
| own and group legs owed, the faces walked and owed in `owing`, whole-key faces noted, `owe_legs` | `:20680-20826` | 163 |
| the take, the request written after it (`own_after_take`) | `:20828-20850`, `:19209-19216` | 138 |
| what the links left read, the groups asked by rounds, each round settled | `:20873-21069` | 706 |
| own queryables and tokens, the end, `get_outcome` | `:21070-21108`, `:9889-9910` | 337 |
| `settle_issue`, `end_gets`, `live`, `is_closing` | | 137 |
| the engine's lines with no line of their own (frame, spills, drop glue) | | 1,010 |
| the core's bodies inlined: `session_tables` 1,231 (`begin_get` with four refusals 285, the leg writes 270), `get_legs` 475, `slot_map` 446 (the row's write 246), `lent_request` 202, `bounded` 145 | `crates/wz-session-core` | 2,499 |
| the callback's moves and drops: `handed` 178, `lodge` 145, `once_rows` 128, `callbacks` 62 | `wz-session-core`, `wz-capi-port`, `wz-runtime-coop`, `wz-capi-pico` | 513 |
| the groups' code: `engine/group.rs` 240, `wz-capi-port/src/group.rs` 50, `multicast_tx` 42 | | 332 |
| the rest (faces, direct, reach, ledger, link sets, clock) | | 845 |

### 3.1b The same bytes by zenoh-pico's step

`get_on` of api (explain at `40e52bfc6e`), each line put with the step of `_z_query` it does
(section 2); the lines are of that commit.

| step | wz bytes | where most of it lies | pico |
|---|---:|---|---:|
| the record taken and filled | 1,752 | `begin_get` 452, the row's write into its slot 246, the slot's room 214, `vacant_in` 75 | 331 |
| the callback carried and dropped | 1,332 | the drop of a refused row inlined at `*unbegun = ...` 334, at the end of `ask_legs` 285, the callback moved into `GetBy` 156, `cancel_get` 141 | 64 |
| what is owed | 1,142 | `get_legs` 362, `handed` 178, `lodge` 145, the leg writes of `session_tables` 279 | 57 |
| the frame and code of no line | 1,279 | `get_on`'s own frame 1,010 | |
| the groups asked | 882 | the groups' rounds of `ask_legs` 505, `group.rs` 261 | |
| the request described | 800 | `GetSend` 284, `LentRequest::new` 202, the parts moved 96 | 138 |
| the faces walked and sent | 716 | `names_on_wire` 90, `telling` 81, the walk's own lines 157 | 248 |
| the token registered | 172 | | |
| the door | 149 | | 83 |
| rest | 97 | | 140 |
| all | 8,321 | | 1,061 |

What it shows: the record and its callback (3,084 against 395) are the largest step over zenoh-pico,
then what is owed (1,142 against 57). zenoh-pico writes the callback's three words into the record
where it lies and runs the dropper once; wz moves the callback through `GetBy`, `ReplyRow` and
`PendingGetRow` into the slot, and the drop glue of a whole row is inlined wherever a row may
end. GQ-1 measured that moving the row through the issue's results costs more than it deletes
(section 6): the record is written once, in place, in its slot, or it is not moved at all.

### 3.2 The forms: what is done twice

- **Q1, the get described across the seam four times.** The door's `QueryAsk` is read into
  `GetAsked` (`:10011`); the decision builds `PendingGetAsk` (`:20659`) for the core and
  `GetBy` (`:20516`) for the callback, the token and the stack's arrival; the core answers
  `GetBegun`. zenoh-pico fills one record where it lies.
- **Q2, the callback carried and dropped at five places.** It rides in `GetBy`, is wrapped into the
  row record in `begin_issue` (`:21139`), is handed back by each of `begin_get`'s four refusals
  (`crates/wz-session-core/src/session_tables.rs:7140`, `:7147`, `:7158`, `:7166`) into
  `unbegun` (`:21144`, whose assignment alone inlines the record's drop, 270 B), by a token
  already cancelling (`:21176-21180`) and by a session with no own Final's row
  (`:20703-20708`), and dropped at the end (`:21106`, 195 B with the issue's other drops).
  zenoh-pico runs its dropper in one place.
- **Q3, the get's legs kept in a second column.** The issue builds `owing` (`:20684`),
  `planned`, `took`, `untaken` and `back` beside the row's own column, and writes them into it
  by `owe_legs` and `settle_get_issue`. Section 8 of `get-one-life.md` measured that a record
  of these columns grows (G1b, withdrawn): one word a column inlines cheaper than a shared walk.
  The column that stays is the row's; the issue's copies of it are what go.
- **Q4, the request's send written beside the put's.** `GetSend::offer_to` (`:10242-10272`) is the
  put's leg send (`LinkLeg::send_to`, `crates/wz-capi-coop/src/engine/push/put.rs:1094-1107`):
  the room asked, the chain's sender named, the refusal read and both set back; the request has a
  leg type and a send-to of its own in each lock form (`RequestLeg`, `RequestNow`,
  `own_after_take` twice, `request_pass`); `send_on`, `send_to` and `on_no_link` are 1,310 B on api.
- **Q5, the groups asked by a walk of their own.** Each group in a round of its own, its row's send
  place taken first (`:20908-21069`), where a put sends the groups beside the links by
  `put_on_group_rows` (`put.rs:2627`, `:2730`).
- **Q6, a get ended in three ways.** Its row taken by value, left to its last call
  (`Removal::AfterCalls`), or released over by `get_call_ended`
  (`:19579-19583`); `retire_gets_by` (`:19459-19565`) hands each out and gives back what it
  held under one more hold, `take_get` and `retire_marked` each look the row up.
- **Q7, the replies held as a chain of the session's pools.** `admit_to` is the core's admission
  inlined (`registry.rs:439`, 50 B of its own), 1,731 B of it the consolidation over the held
  chain (`crates/wz-session-core/src/reply_hold.rs`), where zenoh-pico keeps one reply per key in a
  list (lines 130-172 of `_z_trigger_query_reply_partial_inner`, 329 B).

### 3.3 What `get-one-life.md` decided and this note keeps

- the column per face, owed whole in the first hold before any request leaves, and a leg owed by
  a group counted in the hold that writes to it (its sections 8 and 9);
- the leg of the issue's own (`registry::ISSUE_PLACE`) that holds the get while its groups are
  asked;
- one walk of the gets for every end (G3), and `settle_leg` the one write of a row's column (G2).

## 4. The structure

### 4.1 One record, one body each

- **The get is its row.** The door builds one order (`GetOrder`, the core's): the row's columns
  (kind, gate, mode, deadline, how the deadline is told), the callback, and the places the issue
  owes beside the faces (the session's own queryables or tokens, the router, the issue's own leg).
  The core writes it into the row where the row lies; `GetAsked`, `PendingGetAsk` and `GetBy` as
  records crossing the seam go, and `GetBegun` is the row's handle and id.
- **The issue is one body of the core** (`SessionTables::issue_get`), in zenoh-pico's order over
  the session as DT's declaration takes it (`DeclareHost`): room and gate, the row written with
  its callback, the token's link registered, the own places owed, each face the session's walk
  reaches owed in the row as it is walked, and on a refusal at any of these the row retired and
  the callback handed back by one door. The session (`GetHost`, implemented once by the engine)
  gives the walk of its faces, the token's registration and the own queryables' row: the engine's
  work, called by the core, not a copy of the core's.
- **The callback leaves by one door.** Refused, it comes back in the issue's one refusal and is
  dropped after the lock in one place; begun, it leaves with the row by the one retirement.
- **The request is a leg of the one send.** One leg body sends a Push and a Request: the room
  asked, the sender named, the outcome read, once (`LinkLeg::send_to`'s), the message's own
  bytes alone per kind. The issue's per-face outcome is the send's report (`LegSent`), and the
  issue's cells beside it (`GetSend`'s) go. The groups are sent beside the links as a put's are,
  each group's members owed in the hold that writes to it.
- **One retirement.** A get leaves the tables in one body of the core, whatever ends it, and its row
  is dropped by the engine after the lock in one place, or by its last call.
- **The replies held per key**, as zenoh-pico's list: one held reply per key for `Latest`, its
  timestamp compared where it lies (OL-2c).

### 4.2 What goes

Whole, with their bytes (pdef / api):

| body | step | bytes |
|---|---|---:|
| `begin_issue` (inlined in `get_on`), `cancel_get_in` as the issue's take-back, `GetBy`, `PendingGetAsk` across the seam, `unbegun` | GQ-1 | about 900 of `get_on` |
| `GetSend::send_to`, `RequestNow`, `RequestLeg::on_no_link`, `own_after_take` (both forms), `request_pass` | GQ-2 | 635 / 635 and the forms' copies |
| the groups' rounds of `ask_legs` | GQ-3 | about 1,000 of `get_on` |
| `take_get`'s three removals, `retire_marked` as a body apart, `get_call_ended` | GQ-4 | 1,140 / 950, 583 / 572, 558 / 394 |
| the held chain's consolidation inlined in `admit_to` | GQ-5 | about 1,700 of `admit_to` |

Shrunk, not deleted: `get_on` (the door's call, the take and the waits stay), `RequestLeg::send_on`
(the request's own bytes), `retire_gets_by` (the hand-out after the lock), `hand_reply` (the
Response's read).

### 4.3 The bar

The cell's bar is zenoh-pico's side at 1.13, the sessions-one-layer rule: issue 3,235, reply 2,493,
end 841, 6,569 B against 19,909 / 18,631. The structure's estimate by the bodies of section 3: the
issue from 9,759 to about 4,500 on api (the core's body about 2,000, the engine's call, take and
waits about 1,200, the request's leg about 600, the groups' write about 700), the reply from 5,804
to about 3,500, the end from 3,068 to about 1,400: about 9,400 on api against the bar's 6,569.
The rest to the bar is the wz-only work the forms keep (each face's own key form, the link report,
the ledger's deadline), read again at each step. Every figure here is an estimate; section 6
measures each step.

## 5. Steps

Each step deletes its old path whole in the commit that writes the new one, keeps every test green,
and moves no behaviour; a moved behaviour names the test that holds it.

| step | structure | deletes | held by |
|---|---|---|---|
| GQ-1 | one order and the issue one body of the core over `GetHost`; the callback's one door (section 6) | `begin_issue`, `GetBy`, `PendingGetAsk` as a record across the seam, `unbegun`, the issue's `cancel_get_in`, `owing` and `owe_legs` | `tests/get.rs`: `a_get_is_answered_and_ends_with_its_final`, `a_gets_leg_carries_the_id_of_its_row`; the cancellation tests; `local_query.rs`'s own queryables' tests; a new core test of each refusal handing the callback back once |
| GQ-2 | the request a leg of the one send | `GetSend::send_to`, `RequestNow`, `RequestLeg::on_no_link`, `own_after_take`, `request_pass`, `GetSend`'s outcome cells | the `GetSend` tests of `engine.rs` re-pointed at the send's report |
| GQ-3 | the groups sent beside the links as a put's are | `ask_legs`'s rounds | section 9 of `get-one-life.md`'s group tests |
| GQ-4 | one retirement | `take_get`'s three removals, `retire_marked` apart, `get_call_ended` | the G3 tests, `a_cancellation_takes_the_session_once_for_each_get_it_ends` |
| GQ-5 | the replies held per key (OL-2c) | the held chain's consolidation | `reply_hold`'s tests, `a_latest_get_its_deadline_ends_hands_what_it_held_as_the_policy_says` |
| GQ-6 | the answer once: the queryable's reply as one body (OL-8e's `pin_request`) | `Dispatch::pin_request`, `reply_query`'s second look-up | `local_query.rs`, `tests/get.rs` |

The rows in `deploy/size-steps/register/`: `GQ-1` to `GQ-6`; OL-3c, OL-2c and OL-8e are folded
into them. The replacement is judged when GQ-6 lands: the three jobs at or under the bar of
section 4.3, no old body beside its new one, RAM not grown.

## 6. The completion proof

**(a) What completion deletes**, linked bytes of main at `3f61d71de9` (nostd / pdef / api):
the issue's bodies 0 / 10,012 / 9,759, the reply's 0 / 5,981 / 5,804, the end's 0 / 3,916 / 3,068;
0 / 19,909 / 18,631 in all. Ship: not measured (section 0).

**(b) The new shape, one step at a time.** Each step is its own monomorphic experiment: its new
body written once, for the one session type each image links, its old path deleted in the same
commit, and the size verdict read by symbol on nostd, pdef and api against its base. It passes when
its new bodies minus the old bodies it deletes is at or below 0 on every image, and RAM does not
grow. It fails when any image reads above 0; the line then stops and goes back to the
coordinator with the symbols that grew, as `get-one-life.md`'s G1b went back. A step lands as a
step of this replacement whatever its deltas (they are recorded in its row); its pass or fail
decides the next.

GQ-1 was first, and was withdrawn: the get's record made before the hold and every refusal handing
it back by one door grew `get_on` (api +1,008, pdef +256, nostd 0); the begun row handed back by the
core in place of its look-up alone grew it too (api +16). A record as large as `ReplyRow` moved
through a result or an `Err` is copied and its drop glue inlined at each return; the next step
writes the record once, in its slot, and leaves the callback where the door holds it until then
(section 3.1b).
