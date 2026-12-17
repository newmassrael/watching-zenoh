# The query area as one structure, body for body against zenoh-pico

Lane `sz-get`. The query family of the api case (`pico-api-coop-nostd`) is 1.4 to 1.5 times
zenoh-pico's, and the F5 steps of `docs/design/f5-get-one-row.md` take it back a few hundred
bytes at a time inside the old structure. This note replaces that path: it pairs each job of the
area with the zenoh-pico bodies that do it, sets the structure that does each job in as many bodies
as zenoh-pico uses, deletes the old bodies whole, and folds the work wz does beyond zenoh-pico into
a policy that is 0 B in the default build. Every step below lowers the image.

## 1. The reading

Source: the explain report of `pico-api-coop-nostd` at zenoh-pico pin `6a881c21dad1`, dated
2026-12-15, its bodies given to the `query` family by the patterns of `deploy/size_register.toml`,
in all three areas the family spans (sessions, driver, transport). zenoh-pico's paths are under
`vendor/zenoh-pico/`. The verdict of `784bd28b9a` (F5-1, F5-2, F5-3, F5-6a: api -696) is read
after this report; its bodies are among those section 3 deletes.

| job | zenoh-pico bodies (file:line, B) | bodies | B | wz bodies (B) | bodies | B | wz over |
|---|---|---:|---:|---|---:|---:|---:|
| J1 a get issued | `_z_query` src/net/primitives.c:539 951, `_z_liveliness_query` src/net/liveliness.c:314 525, `_z_pending_query_register_cancellation` src/session/query.c:306 454, its liveliness twin src/net/liveliness.c:283 411, `z_querier_get_with_parameters_substr` src/api/api.c:1888 174, `_z_unsafe_liveliness_register_pending_query` src/session/liveliness.c:138 84, `_z_unsafe_register_pending_query` src/session/query.c:98 74, `_z_msg_query_required_extensions` src/protocol/definitions/message.c:32 24 | 8 | 2,697 | `Session::get_on` 6,914 (inlines `ask_legs`, the decision, the groups' round, the settle), `RequestWriter::write_layout` 403, `Getting::ask` 251, `get_family` 225, the legs' bits 167, `lend_whole` 29, `session_get` 9, `Session::get` 5 | 10 | 8,003 | 5,306 |
| J2 a reply read, admitted, held | `_z_trigger_query_reply_partial_inner` src/session/query.c:106 688, `_z_liveliness_pending_query_reply` src/session/liveliness.c:152 313, `_z_get_keyexpr_from_wireexpr` src/session/resource.c:116 298, `_z_trigger_query_reply_partial` src/session/query.c:187 172, `_z_unsafe_get_pending_query_by_id` src/session/query.c:77 81, `_z_trigger_reply_partial` src/session/reply.c:22 38, the reply value's copy, move, steal, clear and free src/net/reply.c:21-94 and its checks src/api/api.c:1743 712 | 17 | 2,302 | `hand_reply` 1,719, `make_get_call` 590, the parameters' walks (`ReplyKeyExpr::from_parameter_bytes_in` 491, `next_param` 270, `admits_reply` 74), `decode_responder_ext_body` 100, the door's `hand_reply` closure 96, `reply_hold::append` 66, `HeldReply::part` 46, `FaceTable::get` 43 | 10 | 3,495 | 1,193 |
| J3 a get ended | `_z_trigger_query_reply_final` src/session/query.c:222 284, `_z_trigger_query_reply_err` src/session/query.c:201 242, `_z_pending_query_clear` src/session/query.c:29 184, the cancels src/session/query.c:290 and src/net/liveliness.c:267 284, `_z_unregister_pending_queries_from_querier` src/session/query.c:267 142, the unregisters src/session/query.c:259 and src/session/liveliness.c:200 281, `_z_liveliness_pending_query_clear` src/session/liveliness.c:127 122, the timeout (src/session/query.c:48-64) 206, the cancels' argument drops 90, eight compare and clear bodies 147 | 20 | 1,960 | `retire_gets_by` 2,854, `SessionTables::time_out_gets` 219, `hand_ended_gets` 94, `note_ended_gets` 30, `take_ended_gets` 27 | 5 | 3,224 | 1,264 |
| J5 a peer's query run | `_z_trigger_queryables` src/session/queryable.c:232 1,711, `z_query_take_from_loaned` src/api/api.c:2047 296, `_z_query_clear` src/net/query.c:54 82 (the Final sent at the last reference's drop), `_z_query_free` 51, `z_query_drop` 43, `z_query_clone` 17, `_z_session_deliver_query_locally` src/session/loopback.c:121 7 | 7 | 2,207 | `run_peer_queryable` 1,312, `dispatch_reply_parts` 414, `QueryPlane::end_arrivals` 365, `lent_projection` 253, `Arrival::close` 126 and `owe_final` 114, `z_query_accepts_replies` 105, `FinalHolds` `put_row` and `take_row` 97, `show_query` 3 | 10 | 2,789 | 582 |
| J6 a reply sent | `_z_send_reply` src/net/primitives.c:432 517, `_z_session_deliver_reply_locally` src/session/loopback.c:166 510, `_z_session_deliver_reply_err_locally` src/session/loopback.c:200 265, `_z_send_reply_err` src/net/primitives.c:472 171, `_z_query_send_reply_final` src/net/query.c:43 165, `_z_session_send_reply_final` src/net/query.c:31 124, `z_query_reply`, `z_query_reply_del`, `z_query_reply_err`, `_z_query_reply_sample` src/api/api.c:2159-2249 253, `_z_session_deliver_reply_final_locally` src/session/loopback.c:216 20 | 12 | 2,025 | `Replying::stage` 1,012, `reply_row` 850, `QueryMarshal::reply` and its closures 669, `RowCall::keep` 601, `write_at_query_place` 554, `end_answer` and its closures 463, `AnswerParts::keyed_meta_run` 151, `send_reply` and its closures 157, `Replying`'s `ReplyOut` arms 162, `RowCall::answer` 95, `write_answer` 53, `RowCall::session_closed` 17 | 24 | 4,784 | 2,759 |
| J8 the admin space and the advanced cache answering | src/api/admin_space.c:899 and :938, src/collections/advanced_cache.c:122, src/api/advanced_subscriber.c:791-1000 | 6 | 814 | `answer_cache_with`'s closure 323, `answer_from_ring`'s closure 211, the admin `Answerer`'s closure and its shim 402, `answer_cache` 85, `zext_session_set_history_queryables` 86, two readers of a recovered reply 42 | 8 | 1,149 | 335 |
| J4 a queryable declared | `_z_register_queryable` src/net/primitives.c:320 671, `_z_undeclare_queryable` src/net/primitives.c:382 540, `_z_register_session_queryable` src/session/queryable.c:165 530, and 15 more | 18 | 2,880 | `z_queryable_keyexpr` 114, `queryable_order` 13 (the declaration itself is the `declare` family's) | 2 | 127 | -2,753 |
| J9 a querier declared | `_z_declare_querier` src/net/primitives.c:498 298, `_z_undeclare_querier` src/net/primitives.c:521 237, three accessors | 5 | 609 | `release_querier` 52, `z_querier_id` 40, `declare_querier_into` 11, `z_querier_keyexpr` 9 | 4 | 112 | -497 |
| J11 no query work | the resource and subscription finds, the entity and resource ids, the time and the links' mtu, which the patterns `_z_get` and `query` take | 10 | 541 | none | 0 | 0 | -541 |
| **family** | | **103** | **16,035** | | **73** | **23,683** | **7,648** |

The sessions area alone is 15,454 for zenoh-pico. J4, J9 and J11 are counted on zenoh-pico's side
and not on wz's, so on the jobs both sides count (J1, J2, J3, J5, J6, J8) zenoh-pico is 12,005
against wz's 23,444: 1.95 times. wz does the area in fewer bodies than zenoh-pico (73 against
103); what it loses is the bytes of each: `get_on`, `retire_gets_by`, `hand_reply` and the two
stagings of a reply are each larger than zenoh-pico's whole job.

## 2. Why the bodies differ

zenoh-pico does each job with one row and one count. A get is one list node
(`_z_pending_query_t`): `_z_query` fills it with `_remaining_finals` = the peers plus one for the
session's own queryables, encodes the Request once and writes the same bytes to every peer
(`_z_send_n_msg`). A Final decrements the count; at zero the node is dropped from the list, and the
node's clear runs the dropper. Every other end (a cancel, a querier's undeclare, the timeout, the
close) is the same drop with another filter. A query run is one reference-counted value whose last
drop sends its Final. A reply is sent by one body per kind.

wz spends its bytes on four things zenoh-pico does not have:

1. **Legs per face.** The get owes a leg per face, per group member, per local and router place
   (`get_legs::OwedLegs`), so that a lost face ends its own leg before the deadline. This is the
   column `owed: L` of `PendingGetRow` (crates/wz-session-core/src/session_tables.rs:2439), and
   every write of it is a body: the issue's owe and take-back, the face loss, the group's count.
2. **The end walked across holds.** The end lends each held reply out of the hold, calls it, and
   gives it back (`retire_gets_by`, crates/wz-capi-coop/src/engine.rs:19004), so that no call runs
   under the session's hold. zenoh-pico calls the held replies under its mutex.
3. **The Request built per face and the groups' own round.** `RequestWriter::write_layout` runs per
   face, and the groups are written in their own hold, where the put writes both by one fan-out.
4. **The answer staged twice and routed per answerer.** `Replying::stage` and `reply_row` each
   stage a reply; the program, the admin space and the advanced cache each build it in a closure.

## 3. The structure

One row, one count, one removal, one writer. Each job keeps the bodies listed, and the bodies the
last column names are deleted whole on the step's branch; none is kept beside its replacement.

| job | wz bodies kept | zenoh-pico's own bodies of the job (non-trivial) | deleted whole |
|---|---|---|---|
| J1 | `get_on` (one decision, one Request, the put's fan-out, the local place), `SessionTables::get_issue` (the row and its count), the cancellation's registration | `_z_query`, `_z_unsafe_register_pending_query`, `_z_pending_query_register_cancellation` | `ask_legs`' closure, `Getting::ask`, `GetSend` and its cells, `RequestWriter`'s per-face write, the groups' round (`place_turn`, `group_place`, `finals_of`, `GroupSide::ask`), `settle_get_issue`'s columns |
| J2 | `hand_reply` (the find, the gate, the latest hold, the call by `call_pinned`), `HeldReplies::append` | `_z_trigger_query_reply_partial`, `_inner`, `_z_unsafe_get_pending_query_by_id` | `make_get_call`, the door's `hand_reply` closure, the per-reply walk of the parameters (read once at the issue into the row's `gate`, as zenoh-pico's `_anyke`) |
| J3 | `SessionTables::take_gets(filter)` (the rows an ender names, taken out by value under one hold), `GetRow::finish(self, outcome)` (its held replies handed, its callback let go, outside the hold) | `_z_trigger_query_reply_final`, `_z_pending_query_clear`, `_z_unregister_pending_query` | `retire_gets_by`'s loop, `get_end_step`, `next_to_end`, the enders' data (`EndingGets`), `GetEndStep`, `RetiredGet`, `hand_ended_gets`, `note_ended_gets`, `take_ended_gets`, `lend_held`, `give_held_back`, `time_out_gets`' own walk (a deadline is a filter of `take_gets`) |
| J5 | `run_peer_queryable`, the query's owed Final as a count on its row, sent at its last release | `_z_trigger_queryables`, `_z_query_clear` | `end_arrivals`' walk by generation, `Arrival::close` and `owe_final` as two, `FinalHolds`' `put_row` and `take_row` as a second store of the row, `lent_projection`'s second projection |
| J6 | one writer `send_reply(place, parts)` for a Data, a Del and an Err, local or remote, and `send_final`; the C wrappers | `_z_send_reply`, `_z_send_reply_err`, `_z_query_send_reply_final`, the local deliveries | `Replying::stage` and `reply_row` as two stagings, `QueryMarshal::reply`'s closures, `RowCall::keep`, `RowCall::answer`, `end_answer`'s closures, `keyed_meta_run`, `write_answer` |
| J8 | the admin space and the advanced cache hand the writer their parts | the two handlers | the admin `Answerer`'s and the cache's answer closures |

Per job wz keeps at most as many bodies as zenoh-pico's non-trivial bodies of that job. zenoh-pico's
other bodies of J2 and J3 (the reply value's copy, move, steal, clear and free; the compares; the
cancels' argument drops) are C's hand-written drops, which the drop of a row taken by value does.

**The policy.** `PendingGetRow` is already generic in its legs (`owed: L`). The default build
takes `L` = a count of the Finals owed (`u32`, zenoh-pico's `_remaining_finals`): a face lost
before its Final leaves the get to its deadline, as in zenoh-pico. The wider form, a face's loss
ending its own legs and a group counted by member, is `OwedLegs` behind one Kconfig policy, off by
default (the owner's rulings that the core's defaults are zenoh-pico's and a wider switch defaults
off). In the default build `OwedLegs`, `LegColumn`'s bodies, the bit helpers, the face loss's walk
of the gets and the group's recount compile to nothing.

**Q1 as built.** The wider column is the capability `get-legs-by-face` (`WZ_CAP_GET_LEGS_BY_FACE`),
not a run-time policy: it changes the type of the row's column, so a build decides it. It is off
in the zenoh-pico preset and on in the zenoh-c ABI's and in the core's own default build, as
zenoh's router ends the queries a closed face owed. What changes where it is off, the cooperative
engine's default for the pico ABI:

- a face lost before its Final ends none of its gets' legs: the get stands until its deadline
  (`tests::get::a_lost_face_leaves_a_counted_get_to_its_deadline`;
  the wider form keeps `tests::get::a_get_ends_with_its_link`,
  `a_get_ends_with_its_link_where_the_session_dials_again` and
  `tests::snapshot::a_snapshot_ends_with_its_link`);
- a Final of the get from any face takes one, and a reply from any face is the get's while it
  owes one (`get_legs::tests::a_count_takes_a_final_of_any_face_and_a_loss_takes_nothing`,
  `session_tables::tests::a_counted_get_ends_at_its_last_final_whichever_face_sends_it`);
- a group past the groups a session joins is counted, not refused
  (`engine::registry::count_tests::the_count_owes_every_leg_it_is_asked_wherever_its_face_lies`);
- a group's leg that went out to nobody is taken back by the members it owed
  (`get_legs::tests::a_count_takes_back_what_an_unsent_leg_owed_and_no_more`).

**The end without lending.** `take_gets` takes the ended rows out of the table under one hold, and
the held replies' chain with them: the chain's rows are the taker's alone once their get is out of
the table, so `finish` reads them without the session's hold and gives the chain back in one
release. A call never runs under the hold, which wz keeps, and the end takes two holds whatever
number of replies it hands, where it now takes two per reply.

**Q2 as built.** The take is `SessionTables::take_get`, one get under each hold the engine's loop
(`retire_gets_by`) takes, its ender read as a filter (`next_to_end`). It hands back a `TakenGet`:
the row by value where no call of it runs, the timeout it owes, its held chain lent whole
(`HeldView::lend_chain`, given back in one release under the next hold) and whether another get
follows, so a walk that finds none left takes no hold to learn it. Deleted: `GetEndWalk`,
`GetEndStep`, `RetiredGet`, `get_end_step`, `lend_held`, `HeldLent`, `HeldView::lend_next` and
`give_back`. Where the design differs:

- a get a call of which runs as it is taken (a reply's call on another thread) still hands what it
  held and its timeout, through one call begun before its retirement (`TakenGet::call`); its row
  stays where it lies until that call ends;
- the claims a hold takes of the gets it ended (`take_ended_gets`, `note_ended_gets`,
  `hand_ended_gets`) stay: they are the filter's data, so the thread that ended a get hands it out;
- `time_out_gets` keeps its own walk, which marks the gets its deadline ended for the next claim.

## 4. Size

| job | zenoh-pico | wz now | wz after | by |
|---|---:|---:|---:|---|
| J1 | 2,697 | 8,003 | 1,800 to 3,500 | Q1, Q6 |
| J2 | 2,302 | 3,495 | 2,000 to 2,600 | Q3 |
| J3 | 1,960 | 3,224 | 700 to 1,800 | Q1, Q2 |
| J5 | 2,207 | 2,789 | 1,700 to 2,200 | Q5 |
| J6 | 2,025 | 4,784 | 1,500 to 2,300 | Q4 |
| J8 | 814 | 1,149 | 850 to 1,150 | Q4 |
| J4, J9, J11 | 4,030 | 239 | 239 | |
| **family** | **16,035** | **23,683** | **8,800 to 13,800** | |

The estimate is 0.55 to 0.86 times zenoh-pico's family, under the 1.0 the area is held to; on the
jobs both sides count, 8,550 to 13,550 against 12,005, 0.71 to 1.13 times: the high end of J1 and
J2 is over zenoh-pico's, so those two are the ones read by body after their steps, and a step that
leaves either over zenoh-pico's own job is not done. With the wider leg policy built, add 1,400
to 2,000 B to J1 and J3.

## 5. Steps

Each step deletes the old bodies on its own branch and lowers all four images; a step that does not
lower them is read by body before it lands. The order puts first the steps that need nothing of
another lane.

| step | structure | estimate |
|---|---|---:|
| Q1 | the legs a count by default, `OwedLegs` the wider policy | -1,500 to -2,500 |
| Q2 | the end the removal of a row by value: `take_gets` and `finish`, every ender a filter | -1,200 to -2,000 |
| Q3 | a get's calls by the one hand-out, riding in its walk; no row grows (section 6) | -600 to -1,200 |
| Q4 | one writer of a reply, whatever answers | -2,500 to -3,300 |
| Q5 | a query's Final owed as a count on its row, sent at its last release; its parameters read once, the value every reader takes (F5-5) | -1,100 to -1,800 |
| Q6 | one decision, one Request, the put's fan-out; after the put's write lands on main | -3,000 to -4,500 |

F5-1r and F5-2r (branch `sz-get-f51r`) reshape `get_end_step` and `OwedLegs`, which Q2 deletes and
Q1 takes out of the default build; with this design they are not landed. The F5 steps not started
(F5-2t, F5-2g, F5-4 to F5-8) are folded into Q1 to Q6.

## 6. Q3: a get's call by the one hand-out

Judged 2026-12-17, twice. The get's reply call goes by the one hand-out (`call_pinned`), and no
row of either table grows: a net rise in RAM does not land. The first plan, the get as a row of
the one table of entities, is dropped: every column kept per place of that table (the told sets and
the retraction debts of `told.rs`, the planned rows' bits, the rows published) would gain a place
for each get, and every entity row would grow to the get's columns. The reading of a peer's query's
parameters once (F5-5) is J5's, and goes with Q5.

**Where the get's call rides.** The rows stay as they are: `Listener` gains no variant, the get's
row keeps `callback: ReplyCallback<F>`, and `SubscriberCallback<F>` and `PendingGet<F, P>` keep
their sizes. A variant naming the get's handle was weighed and refused: the get's row would keep a
second callback column of the `Listener`'s size beside its reply callback, one more word group per
get. The get's call rides in the walk instead:

- `Walk::Reply(&ReplyRef, GetCall)`: the call `admit_reply` began, made by `call_pinned` with no
  lock held, the get's reply handed through it and the call ended by the one end; a get retired
  while it ran is let go of by the call that ends last (`release_get_over`);
- `Walk::Ended(&TakenGet)`: a get taken out by `take_get` (Q2), what it held and its timeout
  handed from its row in hand, or through its own call where one of it ran.

`call_pinned` takes the room as `Option<&mut PinnedSubscribers>`: a reply's hand-out pins no row
of the one table and keeps no room in its frame, so its stack does not grow by the room.

**The five ways in, one way out.** A peer's reply, the session's own queryable's, an own token, a
routed reply and a token answering a snapshot each admit the reply under their hold, let it go
and hand `call_pinned` the walk; the get's end hands it the same walk's other arm.

**Deleted whole.** `make_get_call`, `end_get_call`, `hand_admitted`, `GetCall::hand` and the
engine's separate delivery of an ended get in `retire_gets_by`, which becomes the producer of the
end's walk.

**Held to its size.** A const assertion in the engine keeps the walk to the words of its largest
variant before this step (`size_of::<Walk>()`), and one keeps the room's call to one pointer
(`size_of::<RowCall<SubscriberCallback<F>>>()`); the rows are untouched by construction. The size
verdict reads data and bss beside the text.

**Tests, written first, each red on the base.**

- A reply's call runs on another thread as its get ends: the end's walk hands what the get held and
  its timeout through its own call, and the row is let go of by the call that ends last. Red where
  the row is let go of while a call runs, or the timeout is lost.
- A get's deadline passes while subscribers and queryables stand: it is handed what it held, then
  its timeout, by the end's walk from the row taken by value, and no other row is read. Red where
  the timeout comes before what it held, or is handed twice.
- A full room: a reply admitted from inside the call of a subscriber whose sample's pin filled the
  room (`PINNED_ROWS` subscribers) reaches its get, its walk keeping no room. Red where the reply
  waits for a room or is dropped.

**Commits.** This memo; the walk's two arms and the five producers with the deleted bodies, in one
commit of the cooperative engine; the "as built" note.

**Q3 as built.** `Walk` names the ABI and gains `Reply(&ReplyRef, GetCall)` and
`Ended(&mut EndedGet)`; `call_pinned` takes its room as `Option`, and a get's arm hands its
reply, or what the ended get held then its timeout, through the call in the walk or the row in hand
(`EndedBy`), and ends the call by the one end of a get's calls (`get_call_ended`). The five
producers (a peer's reply and a token answering a snapshot in `replies`, the session's own
queryable's reply and an own token in the engine, a routed reply and a routed token in
`router_role`) and `retire_gets_by`, the producer of the end's walk, hand `call_pinned` the
walk. Deleted: `make_get_call`, `end_get_call`, `hand_admitted`, `GetCall::hand` and the end's
`hand_out` closure with its match of the removal. Where the design differs:

- a build without gets names the ABI by a variant no value of it is made of (`Walk::Unbuilt`, of
  `Infallible`), so `Walk` takes one parameter list in every build;
- the walk's size is held by asserting a get's arm is no larger than a sample's, which every build
  with Pushes has; a build of gets without Pushes has no sample's arm to hold it to.

**Q4 as built.** An engine's one reply body is `SessionApi::reply_query(row, key, &QueryAnswer,
ReplyFrom)`: the answer by value, and beside it the responder and the timestamp stack a responder
object holds (`ReplyFrom`, written by `QueryAnswer::write_as`). The cooperative engine stages it
once (`Session::reply_query`), the routed arm writing it the same way (`reply_routed`). Writing
through a responder is `wz_capi_port::answer_query`, a free function over `reply_query` by the
responder `ByValue`, which hands each answer with what was set on it and states the row
unanswered once one answer was refused for want of its query. zenoh-pico's doors reach their
query by `Route` (the session's handle and the row, two words) and answer through the same body.
Deleted: `SessionApi::answer_query`, the cooperative engine's `Replying` (its staging and its
`ReplyOut`), `reply_row`, `write_answer` and its own `answer_query`; zenoh-pico's
`QueryCall`, `RowCall` with its `keep` and `answer`, `lend_call`, `answer_by_row`,
`name_the_responder` and `Deferred::reply`. Where the design differs:

- each reply of a kept query is its own turn of the engine, where one call of the old
  `answer_query` held one turn for all its replies;
- the doors' tests meet a session the simulated world asks (`query/door_tests.rs`), where they
  met a seam of the door;
- `end_answer`'s closures and `keyed_meta_run` stay: they are the Final's and the cache's, which
  Q5 and J8 reach.

## 7. Q5: a query's Final as a count on its row

Read at `5286bca835` (Q4 on main `8e39eed95e`). Bytes are **[measured]** from the explain report
of `pico-api-coop-nostd` (zenoh-pico `6a881c21dad1`), by body and by the source a body's bytes
came from, or **[estimate]**.

### 7.1 zenoh-pico: one count, the Final at its last drop

| body | B | what it does |
|---|---:|---|
| `_z_trigger_queryables` | 1,711 | `queryable.c` 676, `net/query.h` 500 (`_z_query_move_data`, inlined), the rest the inlined vector and cache reads: the queryables matched, one `_z_query_rc_t` made, each callback handed a clone of it, the last the query itself, then `_z_query_rc_drop(&query)` |
| `_z_query_clear` | 95 | `if (!_Z_RC_IS_NULL(&q->_zn) && _z_query_send_reply_final(q) != _Z_RES_OK) {`: the Final leaves as the last reference goes, whoever held it |
| `_z_query_free`, `z_query_drop`, `z_query_clone` | 51, 43, 17 | the count's three doors |
| `z_query_take_from_loaned` | 296 | a callback's query taken whole |
| `_z_parameters_has_anyke` | 131 | read once, into the query's `_anyke` (`dst->_anyke = implicit_anyke || _z_parameters_has_anyke(`); `z_query_accepts_replies` reads the field (`return _Z_RC_IN_VAL(query)->_anyke ?`) |

A query with no queryable sends its Final at once (`_z_session_send_reply_final(zn, qid, is_local);`).
There is no table of arrivals and no walk: the dispatch holds one reference like any callback's
clone, and the Final is the count reaching zero.

### 7.2 wz today

| body | B | what it does |
|---|---:|---|
| `FinalHold` and its `Stage` (`query_rows.rs`) | 16 a row | the dispatch's hold is a stage (`Arriving`), not a count; `holds` counts calls and keeps |
| `Kept`, `KeptRow`, `KeptAnswers` (`query_rows.rs`) | 2 a row, a second sequence | which of a row's holds are keeps, a column kept in step with the rows |
| `FinalHolds::put_row`, `take_row` | 35, 47 | the two columns put and taken together |
| `QueryPlane::end_arrivals`, `end_arrivals_unsent`, `end_next_arrival` | 210 + 118 + 15 | after a dispatch, a walk by generation finds each row still `Arriving` that owes its Final and lets its stage go |
| `DirectFace::end_arrivals` (`direct.rs`) | in its caller | the walk's caller on each read |
| `Arrival::owe_final`, `Arrival::close` | 61 + 17 + 13, 103 + 13 | a dispatch's two ends; `forget` and the debug defect for a third |
| `RequestFinals` (`reply_stage.rs`) | its three implementers | `arrive`, `owe_final`, `close`, `forget`, `refused` over `Arrivals`, `LinkRows`, the engine's `Arriving` |
| `z_query_accepts_replies` (pico) | 105 | the parameters read again on each call, though the row keeps `ANY_KEY` |
| `lent_projection` | 169 + 40 + 8 + 36 | a lent query's projection beside the owned one's (`project_owned_query`) |

### 7.3 The structure

**Q5a, the dispatch's hold a count.** A Request's arrival puts its row with one hold, the
dispatch's, and owes its Final of the Request's QoS from then on, as zenoh-pico's query owes it
from its making. The dispatch's end lets go of that hold as a call or a keep does
(`FinalHolds::release`), and the row goes, its Final handed to the place it came by, at the
last release. A Request that owes none (dropped whole, or not answered by the session's rule for
a key that resolves nowhere) withdraws its Final before its release. The dispatch releases its
query once its callbacks returned and its replies were staged in the face's held frame, so the
Final still follows them in that frame. Deleted: `Stage::Arriving`, `end_next_arrival`,
`end_owed`, `end_arrival`, `end_owing`, `QueryPlane::end_arrivals` and `end_arrivals_unsent`,
`DirectFace::end_arrivals`, `Arrival::owe_final`, `Arrival::hand_on`, `Arrival::untaken`,
`RequestFinals::owe_final` and `forget`, and the count of forgotten Requests with the debug defect
(an `Arrival` dropped is the dispatch's end, which owes the Final by construction).

**Q5b, the keeps in the row.** The row's stage byte becomes its count of keeps: `Arriving` is gone
(Q5a) and `Owed` is one more bit of the row's marks. The row stays 16 B and the second column
goes, 2 B a row and one sequence's header less of the session's memory. A keep past 255 is
refused, as one past the column's count is today. Deleted: `KeptAnswers`, `NoKeeps`, `Kept`,
`KeptRow`, `KeptRows`, `FinalHolds::put_row`'s and `take_row`'s second store and
`unput_row`.

**Q5c, the parameters read once (register step F5-5), withdrawn:** no road brings the reading to
the door for less than the parse it would delete, as the register row's reason lists. What was
written of it: The marshal a queryable is handed carries the reading
the session made as the query arrived (`Session::accepts`, the row's `ANY_KEY`), and
`z_query_accepts_replies` reads it, as zenoh-pico reads `_anyke`. Deleted: the door's second
parse (`parameters_has_anyke` in `lent_query.rs`).

**Q5d, one projection, withdrawn:** no image links the owned projection (the pico ABI's sessions
read only what the session lends), so one body over the two deletes nothing an image holds; the
register row gives the receipts. What was written of it: the lent query's projection and the
owned one's are one body over the parts both read. Read line by line before its commit; its estimate stands until then.

| step | target | estimate |
|---|---|---:|
| Q5a | J5's arrival and end: no walk, one end of a dispatch | -600 to -900 |
| Q5b | the row's one store | -150 to -300, and RAM 2 B a row less |
| Q5c | J5's `_anyke` read once | -100 to -150 |
| Q5d | J5's one projection | -200 to -400 |

**Tests, written first.** A query with no queryable is answered its Final at once; a query whose
callback keeps it is answered its Final at the last drop of its copies and not at the dispatch's
end; two Requests in one batch each end at their own dispatch's end, their Finals after their own
replies; a Request the session drops whole sends no Final; a keep past the most a row counts is
refused, the row unchanged; `z_query_accepts_replies` answers the arrival's reading after the
parameters' bytes are let go of.

**Commits.** This memo and the register's rows; then each of Q5a to Q5d, new body and deleted
bodies in one commit, landed as it is ready.
