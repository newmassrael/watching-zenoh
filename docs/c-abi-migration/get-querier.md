# Migration lane get-querier: the querier's get under zenoh-pico's

Status: design of lane `get-querier-1128`, on int-1128m `cd4e64b41a`. The subject is the op role of
`scripts/pico-compare.sh opprofile get`: the querier's whole process for one get, its Request sent,
its one reply and its ResponseFinal read through the relay (`query-heap.md` 2.1a), the program
told. Nothing here was built, run or measured by this lane: every figure of a step is an
**estimate** read off the callgrind files of the run below, to be judged by main's run of
`opprofile get` on each step against the base and by the size ledger's explain document.

## 1. The measured gap

Run `host-20261128T113536-2631350`, tree `ba6ca3fc43` (an ancestor of `cd4e64b41a`; the 22
commits between touch no body of the get's path: tests of `keyexpr.rs`, the region's dial rows of
`session.rs`, `pubsub.rs`). Instructions per get, the op role's line (n=1200 past n=200 over
1,000 gets), cut by the rules of `scripts/host-bench/op_stages.tsv`:

| stage | wz | zenoh-pico | wz - pico |
|---|---:|---:|---:|
| probe | 880.3 | 874.9 | 5 |
| entry | 757.0 | 295.4 | 462 |
| register | 1,239.4 | 1,107.6 | 132 |
| request | 2,116.0 | 2,270.9 | -155 |
| wait | 699.9 | 753.3 | -53 |
| executor | 399.2 | 202.9 | 196 |
| read | 1,199.4 | 1,390.3 | -191 |
| decode | 1,272.0 | 1,730.2 | -458 |
| reply | 2,612.1 | 1,430.1 | 1,182 |
| final | 575.5 | 1,772.2 | -1,197 |
| unclassified | 95.5 | 4.0 | 92 |
| **line** | **11,846.3** | **11,831.7** | **15 (1.00)** |

wz's reply and final together (3,188) are zenoh-pico's (3,202): wz pays in the reply what
zenoh-pico pays in the final (its allocations and their frees). The excess is entry, reply,
register and the read task's turn (wait and executor), which `turn-structure-1128` owns.

## 2. What the get pays for twice or for nothing (read in the callgrind files)

Each figure is per get, a function's own instructions with the shared bodies it called.

**G-Q1. The reply's key is judged twice, and the door keeps a key of its own to judge it.** The
get's row in the session's tables keeps the get's gate (`SessionTables::begin_get` with
`ReplyAcceptance::for_query`, read off the options by `QueryOptions::effective_accept_replies`), and
`SessionTables::admit_reply` admits each reply by it under the lock, the two texts compared before
any walk. The door keeps the same gate a second time (`get.rs` `ReplyGate`) and `fire_reply`
judges every admitted reply again (`received_reply_is_covered`, which walks with no text comparison
first): `keyexpr_match::relate` 254 (`keyexpr_walk` 152, `keyexpr_chunk_intersects` 76) in the
reply stage. To keep that key the door makes a `KeyText` of the session's key arena at every get:
`KeyText::kept` 178 in the entry stage (`SessionKeys::key`, `LentKeys::shared` 78 with its
`memcmp`, two holds of the session) and its drop 76 in the final. 508 a get, for a judgement the
row already made. Every engine's row judges a query's replies: the cooperative engine's by
`SessionTables::admit_reply` (`registry::admit_to`: a peer's reply by `Registry::admit_reply`, one of
the session's own queryables by `admit_local_reply`), the tokio engine's by `ReplyRegistry` (`ReplyAcceptanceStored::admits`, its
acceptance made by `ReplyAcceptance::for_query`), the router node's local face the same way.

Two readings differ, and the door keeps them. (a) zenoh-pico reads only a bare `_anyke` as the
flag (`vendor/zenoh-pico/src/utils/query_params.c` @ `bool _z_parameters_has_anyke(`), zenoh any
`_anyke` key, a value allowed (`selector_params::has_param`), which is the row's reading: a get
whose parameters carry `_anyke=<value>` is matching for zenoh-pico and any for the row. For that
get alone the door keeps the key and judges, an Err passing as zenoh-pico passes it (its Err is
handed by `_z_trigger_query_reply_err`, with no key looked at). (b) A liveliness snapshot's rows
judge no key on either engine (`ReplyAcceptance::Any`, `claim_answering_token`), and zenoh-pico
judges each token (`vendor/zenoh-pico/src/session/liveliness.c` @
`if (!_z_keyexpr_intersects(&pq->_key, &ke)) {`): its door keeps its gate.

**G-Q2. A get with no token keeps a cancellation fan.** The get's place holds a
`CancellableFan` whatever the get was handed, and its drop takes the fan's state lock to learn
that no engine was told of it and no token holds it: `CancellableFan::drop` 71 in the final. A
fan is handed to an engine and registered on a token only when the get has a token.

**G-Q3. The reply a `Latest` get holds is written and moved whole.** The default get asks
`Z_CONSOLIDATION_MODE_AUTO`, which resolves to `Latest` (`ConsolidationMode::resolve_auto_on`), so
its reply is held in a row of the session's held replies (`reply_hold::HeldReplies`) until its
Final. A row is the room of a reply's key and payload (`HOLD_ROW_BYTES`, 1,024 + 256 bytes in the
preset). Each hold pushes a new row built whole (`HeldReply::empty` written by `LentSeq::push`:
a `memset` of 92 under `admit_to`), and the delivery takes it out by two moves of the whole row
(`HeldReplies::take`: `Vec::remove`'s read and the `Option`'s return, 173 and 173 in the
deliver pass), where the reply's parts are a few dozen bytes.

Not this lane's: the read task's turn (wait and executor, +143, `turn-structure-1128`); the
`memcpy` of 65 in `read_response_final` (`wz_codecs::lent::ResponseFinal::decode_into`, the
generated codec's: an SCE change); the request, read and decode, where wz pays less.

## 3. The structure

- **Q1. A query's reply key is judged by its row.** The door's `ReplyGate` is the key alone, and a
  get's place keeps one only where the door's reading and the row's differ (2, G-Q1 (a)) or the
  get's rows judge none (a liveliness snapshot, (b)); `fire_reply` judges by it only then. The get
  asks under the caller's key, which the engine keeps in its row (the key arena's shared block), so
  the door makes no `KeyText` for a query.
- **Q2. A get's place holds a fan only when the get has a token** (`Option<CancellableFan>`). The
  fan of a get with a token lies where it did, registered where it lies; the drop order (closure,
  then fan) is kept.
- **Q3. A held reply is written and taken where it lies.** A row of `HeldReplies` is made once, at
  the first hold that needs it, and from then on is filled, freed and filled again where it lies:
  a free row is marked, not removed, so no hold rebuilds it and no removal moves the rows after it.
  The delivery copies the parts of the reply it takes (its fields and the bytes it holds) into a
  room of the deliverer's, made once for the pass (`SessionTables::take_held_into`), and the row is
  freed; nothing moves a whole row.

## 4. Steps and expected effect

Each step is one commit; main measures each against `cd4e64b41a`.

| step | stages moved (estimate, per get) | line (estimate) | bytes, `pico-api-coop-nostd` (estimate) |
|---|---|---|---|
| Q1 | entry -178, reply -254, final -76; the row's acceptance read once more by the door, +10 to +15 | -495 | -100 to -200 (doors: `KeyText::of_session` out of `issue_get`, the walk's call out of the leg's `call`) |
| Q2 | final -70, register -5 (the fan's writes) | -75 | -20 to -50 |
| Q3 | reply -92 (no row built at a hold), deliver pass -346 + 100 to 170 (the parts copied, the room) | -240 to -320 | -100 to +100 |

After the three: about 11,000 against zenoh-pico's 11,832 (0.93), before the turn's lane.

## 5. Tests

Each step's tests are named in section 6 with the line whose change turns each red.

## 6. Steps landed

| commit | step | what it did | what its tests hold |
|---|---|---|---|
| `52a195b000` | design | this note: the stage table of the run, the three causes read in its callgrind files, steps Q1 to Q3 with their estimates | none (a note) |
| `17878d7d70` | Q1 | `get.rs`: `ReplyGate` is the asked key alone, `PendingGet` keeps an `Option` of it; `issue_get` reads zenoh-pico's acceptance (the option's `_anyke` or a bare one written) and the row's (`effective_accept_replies`) and keeps a gate only where `door_judges` says they part; `fan_get` takes the asked key from its caller, `fire_reply` judges only with a gate (`ReplyGate::admits`: an Err passes); `liveliness.rs` keeps its gate; `reply_keyexpr::received_reply_is_covered` takes no `anyke` | `get::tests::the_door_judges_a_reply_only_where_it_keeps_a_gate`: a pattern's gate admits a concrete key, drops a disjoint one, passes an Err, and no gate hands a disjoint key (red if `ReplyGate::admits` drops the `ReplyKind::Err` arm, or `fire_reply` judges with `None`); `the_door_keeps_a_gate_only_where_its_reading_and_the_rows_part`: a plain get, an ANY option, a bare `_anyke`, both, and a decoy keep no gate, `_anyke=1` keeps one (red if `door_judges` or the `anyke \|\| written` OR in `issue_get` changes); `a_gets_place_goes_back_with_its_last_leg` asks under the key it was handed (red if `fan_get` passes another text); the anyke append tests on the new `appends_anyke(written, ..)` |
| `2b369a852d` | Q2 | `get.rs`: `PendingGet::fan` is `Option<CancellableFan>`, made only for a get with a token; the fan handed to the engine and registered is the place's | `a_gets_place_goes_back_with_its_last_leg`: a get with no token is handed no fan and one with a token is, registered once and let go with the place (red if the place's fan is made whatever the token: the no-token `fan.is_none()` reads the place's) |
| `56fe6017cd` | Q3 | `reply_hold.rs`: a row's owner is an `Option`, a free row is filled again before a row is made, `forget`, `drain` and a refused fill free rows in place, `take` is `take_into(owner, room)`, a copy of the reply's parts through `fill` (out of line, one body), `HeldReply::room`; `session_tables.rs` `take_held_into`; `engine.rs` `hand_out_ended_gets` copies each held reply into one room of the walk | `reply_hold::tests::a_freed_row_is_filled_again_where_it_lies` (new): a taken row and a forgotten row are free and filled again with no row made, a take copies the row's last reply whole (red if `hold` pushes while a free row stands, or `take_into`/`forget` leave the owner); `latest_holds_the_newest_of_each_key_for_each_get`, `monotonic_forwards_at_once_and_keeps_only_the_stamp` (a stamp row freed by the take), `a_full_hold_and_a_reply_past_a_row_are_refused_and_counted`, `a_refused_fill_leaves_the_row_no_key` on the new API; `session_tables::tests` `a_latest_get_holds_its_replies_until_they_are_taken_and_retires_with_the_rest` and `a_reply_is_admitted_by_its_gets_gate_mode_and_standing` through `take_held_into` |

Main's run of `opprofile get` on `cd4e64b41a` itself read P 11,827 against W 11,857 (1.00), its stages
those of section 1 within a few instructions.

## 7. What is left of the excess after Q1 to Q3

- **Register** (+132): `issue_get`'s own 610 is the options and the fan inlined (no one body to
  remove), `hold_leg` 146, `begin_get` 137, and seven generation-checked looks at the get's row
  (`find_lent_row` 18 each: `hold_leg`, `end_asker_in`, `admit_reply`, `admit_to`, `end_leg`, the
  deliver pass, `retire_get`). A get with one leg ends its asker's leg in the hold that issues
  that leg already; the looks are the steps' own.
- **Executor** (+196) and wait: the read task's turn, `turn-structure-1128`'s structure
  (`step_pump` 155, `TransportTimers::next_due_ms` 116, `DirectSlot::tell_facts` 85).
- **Entry** after Q1 (about 580 against 295): `get_inner`'s own 207 (the moved options taken,
  adopted and lent as `GetMoved`, `GetHeld`, `GetAsk`), `Lender::lend_into` 73.

## 8. Steps Q4 to Q8: the rest of the excess

Read in main's run of `cd4e64b41a` itself, `host-20261128T132214-3441178` (P 11,827, W 11,857),
the callgrind files of n=1200 past n=200, by function and by call arc. Estimates as in section 4.

**G-Q4. A get's last leg is counted and its asker's own leg ended, in one hold.** The row is begun
with one leg, the asker's, which keeps it standing while the legs are issued; each leg is counted
beside it (`SessionTables::add_leg`, a look at the row), and the hold of the last leg ends the
asker's (`CoopEngine::end_asker_in`: `SessionTables::end_leg`, a second look, and the ended gets
noted). A get of one peer adds one and takes one off in the same hold: `end_asker_in` 52 and the
look of `add_leg` 18 in the register stage. Seven looks at the get's row by its handle a get
(`find_lent_row` 18 each): `hold_leg`'s, `end_asker_in`'s, `Registry::admit_reply`'s and
`admit_to`'s, the Final's `end_leg`, the deliver pass's `begin_reply` and `retire_get`. The Final's,
the deliver pass's and the retirement's are a look each in a hold of their own; the other four are
two pairs.

**G-Q5. A reply's get is looked at twice under one hold.** `Registry::admit_reply` finds the get the
reply's id names (`SessionTables::pending_query`: a look, then whether the row is a query's), and
`admit_to` hands the handle to `SessionTables::admit_reply`, which looks again; a reply let through
looks a third time to begin its call (`begin_reply`). `Registry::admit_reply` own 56 and its look
18 in the reply stage.

**G-Q6. An answered get is forgotten on every face.** The deliver pass retires an ended get and then
walks every face's table of legs and the session's own for legs of it (`Registry::forget_get` 66).
A get ends answered only when its last leg ended, and every way a leg ends takes its entry out of
its face's table first (`GetLegs::end_leg` at its Final, `end_every_leg` with its face,
`forget_unsent_leg`, the session's own `end_local_leg`); only a get its deadline ended
(`GetEnd::TimedOut`) can leave legs on a face.

**G-Q7. The door moves what the options moved in three times.** `get_inner` own 207 (with
`GetMoved::take` 52, `GetMoved::adopt` 51): the options' moved fields are taken into a `GetMoved`,
moved into a `GetHeld` when the closure is adopted, and lent as a `GetAsk` built field by field
from the shape and the held parts.

**The read task's turn (executor +196).** `step_pump` 155, `TransportTimers::next_due_ms` 116,
`DirectSlot::tell_facts` 85: step T3 of `query-heap.md` 6.3 (the pump's due kept between its
services, the facts told only where they moved), which `turn-structure-1128` owns with T2. Read
`open-next-1128` at `40aed25629`: it changes none of `engine/direct.rs` or
`transport_timers.rs` (its diff is the region's plan and the lend of a table), and its note leaves
T2 and T3 to the turn-structure lane. This lane changes the get's own path only and leaves the
turn's body to that lane.

| step | change | stages moved (estimate, per get) | bytes, `pico-api-coop-nostd` (estimate) |
|---|---|---|---|
| Q4 | the last leg takes the asker's own leg: a get's last leg, known in the hold that holds it, is not counted beside the asker's but is handed the asker's count, so the asker ends nothing; a row begun in that hold stands, and one begun in an earlier hold is looked at once (`SessionTables::get_stands`) where `add_leg` and `end_leg` looked twice | register -70 to -80 (`end_asker_in` 52, a look 18, `add_leg`'s write) | -20 to +20 |
| Q5 | one look at a reply's get: `Registry::admit_reply` reads the handle off the reply's id with no look, and `SessionTables::admit_reply` looks once, refuses a row that is not a query's and begins the call of a reply let through on the row it looked at | reply -25 to -35 | -20 to -60 |
| Q6 | an answered get is forgotten on no face: the deliver pass forgets the legs of a get its deadline ended alone | reply -66 | -10 to -30 |
| Q7 | the door moves the options' parts once: `GetMoved` and `GetHeld` are one value, its closure adopted where it is taken, and the get's ask lent off it | entry -60 to -100, by the moves read after | -50 to -150 |
| Q8 | the get's turn: T3 of `query-heap.md` 6.3, by its owner's order; taken here only if main hands it to this lane | executor -150 | tens |

After Q4 to Q7: about 10,750 to 10,850 against zenoh-pico's 11,832, before the turn's lane.

### 8.1 Steps landed

| commit | step | what it did | what its tests hold |
|---|---|---|---|
| `f290f83119` | design | section 8: the seven looks at a get's row, the two looks of a reply, the forget of an answered get, the door's moves, the turn left to its owner; steps Q4 to Q8 | none (a note) |
| `37a503b28f` | Q4 | `engine.rs`: `LegEntry::last`, set where the hold of a leg knows it is the get's last (the links' last face read in the same hold, before the leg is held; the session's own leg); `hold_leg` counts no such leg beside the asker's but hands it the asker's count, with no look for a row begun in that hold and one look (`SessionTables::get_stands`) for a row begun earlier, and `LegHeld::Held` names the get; the links' walk ends no asker after its last leg, and an unsent leg's forget notes the ended gets; a group's leg is never known last and keeps the asker's leg ending in the hold that finds no group | `session_tables::tests::a_get_stands_until_it_ends_or_is_retired` (new: red if `get_stands` reads an ended or retired row as standing); `tests::get::a_get_is_answered_and_ends_with_its_final` (red if the leg takes the count and the asker ends too: the get ends before its reply, the CONTROL; or if the leg adds a count: the get never ends); `tests::face_table::a_get_is_asked_of_every_face_and_ends_with_the_last_final` (red if the first of two legs takes the count: the get ends at the first Final, its CONTROL); `tests::get::a_get_of_one_peer_holds_the_session_once_for_its_links` (one hold); `tests::local_query` (the session's own leg last) |
| `0a63b05419` | Q5 | `session_tables.rs`: `get_of_request`, the handle read back off a request id with no look (`pending_get` uses it); `admit_reply` reads the row where the gets' table keeps it, beside the held replies, refuses a row that is not a query's and begins the call on the row it looked at; `registry.rs`: `Registry::admit_reply` hands the handle off the id, not `pending_query`'s look | `session_tables::tests::a_reply_is_admitted_by_one_look_at_the_row_its_id_names` (new, `liveliness-get` and `storage-profile`: red if `admit_reply` reads no kind, a snapshot's row taking the reply, or `get_of_request` reads past the generation); `a_reply_is_admitted_by_its_gets_gate_mode_and_standing`, `a_responses_id_names_its_query` |
| `a032f26b9c` | Q6 | `engine.rs` `hand_out_ended_gets`: `Registry::forget_get` only for a get that did not end answered | `tests::get::a_run_of_answered_gets_each_finds_its_faces_one_row_free` (new, each seed, one row of gets: red if a leg outlives its Final in its face's table, which refuses the next get as `TableFull`) |
| `2520297d5a` | Q7 | `get.rs`: `GetHeld` went; `GetMoved::adopt` takes `&self`, returns the closure alone and refuses a part with no room where it lies, and `GetMoved::ask` lends the ask off the same value; `get_inner` and `querier.rs` hold one value for the call | `get::tests::a_get_adopts_its_closure_before_a_refusal_for_room` (the null callback, both no-room parts refused after the closure is adopted, and the ask of an adopted get; red if `adopt` refuses before adopting, or the or-pattern drops a part) |

| `b0e5264406` | Q4's failed send | `tests/sim.rs`: `Sim::lose_writes_to(peer)` (query builds), a world under which every write of a datagram end to `peer` is dropped as `LinkDropCause::WriterGone` and reaches nothing: the session learns of it from the drop of its first write after, which closes its link's gate to the sends that follow | `tests::get::a_get_whose_last_leg_is_not_sent_ends_at_once_and_is_handed_out_once` (each seed, two rows of gets: the first get's write is dropped, CONTROL `Ok(1)` and open; the second's one leg is held and its request refused at the closed gate, `Err(Unavailable)`, its one callback let go of before the get returns, no reply; a third get is refused `Unavailable`, not `TableFull`; nothing reaches the stand-in. Red if `forget_unsent_leg` ends no count or `note_ended_gets` after it goes, in a build without `group`: the get open at the return; or if the leg stays in its face's table: the third `TableFull`) |
| `fe0dee5540` | Q8, first step | `runtime_impl.rs`: `CoopRuntime::time_to_next_timer_us` asks the timer table first and reads the clock only where a timer is registered, so a pump's due after each step (`LinkSession::due_ms`) reads no clock in a session whose runtime registers none, as the C ABI's engine's does not | `runtime_impl::tests::the_time_to_the_next_timer_reads_the_clock_only_where_one_is_registered` (red if the clock is read before the table is asked) |
| `cddd1c5d8d` | Q4's own leg | `engine.rs`: the session's own last leg, which holds its asker's count, notes the ended gets once its Final is owed, so the delivery after the issue hands the get out | `tests::local_query::a_get_for_peers_alone_asks_no_queryable_of_the_session` (red if the note goes: the get stays open after the issue) |
| `563a5d5386` | Q5's kind | `session_tables.rs`: `SessionTables::admit_reply` takes the kind of the answer (`GetKind`), and drops a row of another kind (`PendingGetRow::is_of`); `registry.rs`: a peer's and the session's own Response are admitted as `Query`, a snapshot's token as `Snapshot`. Q5 refused every row but a query's, so in a build with `liveliness-get` every token a snapshot was answered by was dropped | `session_tables::tests::a_reply_is_admitted_by_one_look_at_the_row_its_id_names` (a token passes to the snapshot's row, a query takes no token, a snapshot no Response: red if `is_of` reads no kind or `admit_reply` refuses every row but a query's); `tests::snapshot::a_snapshot_lists_the_tokens_alive_and_ends_with_its_final` in a `liveliness-get` build, red at `0a63b05419` |
| `a9797df211` | revert of `fe0dee5540` | `runtime_impl.rs` as before `fe0dee5540`: main read the table-first form at client +97, twin -31, and a case may not grow; its test went with it | none (the order its test held is the one undone) |
| `b667b418b7` | Q4's look | `session_tables.rs`: `add_legs(handle, n)` is `add_leg` with a count, and `get_stands` goes: a last leg of a row begun in an earlier hold is `add_legs(get, 0)`, so `hold_leg` inlines one body over the row, not two | `session_tables::tests::a_get_stands_until_it_ends_or_is_retired` on `add_legs(.., 0)` (red if it reads an ended or retired row as standing, or counts a leg when asked for none: the answered get's one Final then leaves it `Owed(1)`); `a_get_counts_the_legs_added_to_it_and_ends_at_the_last`, the snapshot test, `tests::get` as at `37a503b28f` |
| `1915d960b3` | merge of main `cbdfcef433` | main's `ends_in_hold` (a get with a token ends its asker's leg after the issue, where the fan is read) kept with Q4: a last leg takes the asker's own leg only where `ends_in_hold` (`last: !more && links_last && ends_in_hold`, the own leg `last: ends_in_hold`); the lane's `begin_get` tests take one `PendingGetAsk` | as at `b667b418b7`, and main's tests of the deadline told |
| `4e927778b6` | the place's one end | `get.rs`: `end_get` is a function of the module, out of line, and a get whose token was cancelled before its callback was made goes back by it, not by an inlined `release_entity`, so `GetPlace`'s drop (the closure, the gate, the fan) is compiled once. Expected `pico-client-coop-nostd` 0 (it links no get), `pico-api-coop-nostd` -100 to -250, Ir 0 on the get's path (the cancelled path only) | `get::tests::a_gets_place_goes_back_with_its_callback`, the cancelled get (`DROPS` 6, the place back): red if `fan_get`'s `end_get(place.cast())` gives the place back twice or not at all |
| `f2ab9f96f8` | T3: the duties are a move | `session_actions.rs`: `LinkState::lease_armed`/`keepalive_armed` private, read by `lease_armed()`/`keepalive_armed()` and written by `set_lease_armed`/`set_keepalive_armed`, each counting a move (`note_deadlines_moved`); `stamps_while` takes the duty's reader; a reopen lowers both and clears the stamps under one count; `transport_timers.rs` `ReadUnder` is the count and the handshake's standing. Every reader in `wz-runtime-tokio` and its tests through the getters and setters. Expected both cases -30 to +20 B (two loads and two compares fewer at each of the three inlined reads, a count at each arming), Ir -8 to -12 a pump step | `bundle_tests::link_stamps::raising_and_lowering_a_duty_each_count_a_move` (new: red if a setter counts no move or a getter counts one); `a_duty_armed_after_a_read_has_the_timers_read_again` and `a_duty_armed_after_a_check_is_in_the_next_steps_due` now held by the count alone (red if `set_lease_armed` drops its `note_deadlines_moved`: the expiry missed, the due kept); `a_reopen_clears_every_stamp`, `a_duty_reads_the_stamps_only_while_it_is_armed` on the setters |

### 8.2 The API twin after Q1 to Q3

Main's reading of `c7d074ecbd` against `cd4e64b41a`: `opprofile get` W 11,857 to 11,267, the client
case unchanged (it links no get), `pico-api-coop-nostd` 658,075 to 658,930 (+855 B). Read against
the base's explain document of the twin (built before Q1), the steps' own code accounts for less:

- Q1: the row's acceptance read in the door (`effective_accept_replies`, its
  `from_parameter_bytes` 65 B out of line), the options built before the gate so the refusal for
  no key room drops them, `ReplyGate::admits`' read of the kind; less a `parameters_has_anyke`
  call and the gate's flag: about +50 to +200.
- Q2: the fan made and dropped under a branch: about +20 to +50.
- Q3: `HeldReply::fill` out of line (one body for the hold and the room, its inlined copy in
  `Registry::admit_to` gone), a scan for a free row, the room in `hand_out_ended_gets`; less the
  rows' generic removal and `retain`, and `drain`'s inlined copy of the take: about -150 to +50.

At most about +300. The rest is a body the inliner moved, which only the measured tree's explain
document names: in the base `issue_get` is one body of 1,704 B called by `get_inner` and the
querier's door, and a copy in each caller would read about +1,000 to +1,300 less the steps' own.
To attribute it: the twin's explain document of `c7d074ecbd` (or of each of the three commits),
diffed by symbol against the base's. No size change is made before that reading.

### 8.4 Where the twin's growth lies

Main's readings against one base (main `7dad16d25f`, `cd4e64b41a`'s sizes): Q1 to Q3 alone
(`c7d074ecbd`) +855 B, Q1 to Q7 (`ba0c450585`) +628 B. Q4 to Q7 together therefore took about
227 B off the twin, and the growth at the tip by area (sessions +721, driver +316, codec +42,
doors -49, language -437) is Q1 to Q3's in the main: the language fall is Q3's (the rows' generic
removal and `retain` gone), and nothing Q4 to Q7 changed is driver code. Read in the code, Q1 to
Q3's own changes account for at most about +300 (8.2); the rest is a body the inliner placed
differently, which only an explain document names. Needed to attribute it: the twin's explain
document of `56fe6017cd` (or of `17878d7d70`, `2b369a852d`, `56fe6017cd` each) diffed by symbol
against the base's (`size_ledger_gate.py --explain`, vb-14's of `cd4e64b41a`).

Expected, each step against the one before it, `pico-client-coop-nostd` / `pico-api-coop-nostd`:
`563a5d5386` 0 / 0 to +16 (one argument and a compare against it in `admit_to`); `a9797df211`
-97 / +31 (`fe0dee5540`'s reading undone); `b667b418b7` 0 / -20 to -60 (one look at the row
inlined in `hold_leg`, not two).

### 8.3 Q8, the rest of the get's turn

T3 is taken here (main, 2026-11-28); `open-next-1128` owns the open's turns and changes none of
these bodies. `TransportTimers` already holds the lease's and the keep-alive's deadlines between
checks (`link_due_held`); what a step pays is the question asked twice, by `fire_due` at the end
of each datagram and by `next_due_ms` after the step, each polling the handshake tracker and
reading `ReadUnder::of` (the moves count and the two duties' flags), the second also the
application layer's wake and the runtime's timers (its clock reading went with `fe0dee5540`).

- Next: the timers keep the due a check settles at `now_ms`, and `next_due_ms` at that instant
  answers it with no question while the moves count stands; every store of a duty's flag counts a
  move, so `ReadUnder` is the count and the handshake's standing. Expected about -60 to -90 a
  step. Test: a step that took a datagram and moved no timer reads no due again; one whose record
  armed the keep-alive reads it (red if the held due outlives an arming).
- The facts (`DirectSlot::tell_facts`): the word is stored whether or not it moved; the slot keeps
  the last word told and stores only a changed one. The reads off the link and the session stay.

Status after `f2ab9f96f8`: the duties' flags are private and counted as moves, so `ReadUnder` is the count and the handshake's standing; the held due and the facts word are not taken. Status after `a9797df211`: neither piece is taken yet, and the clock-first form is back. Both
pieces put code on the client's path, which links the same pump: the held due is a field and a
compare at every step, and the facts word a load and a compare where the store is one
instruction, for an Ir gain the store does not have (`tell_facts`' 85 is the facts' reads off the
link, not the store). The duty flags are public atomics written from `session_actions.rs`, the
tokio runtime and its tests (`lease_armed`, `keepalive_armed`), so counting every store of them
as a move needs them private behind `LinkState` setters first, a change across
`wz-session-core` and `wz-runtime-tokio`; `ReadUnder` then becomes the count and the handshake's
standing, which shrinks every case (two loads and two compares fewer at each of its three
inlined reads).

## 9. Follow-up: what a `Latest` get held back, at its deadline

Not code yet; recorded so the preset's contract is decided once, by the owner of the pico preset.

**zenoh-pico.** A get its deadline ends is dropped with every other pending query whose time has
passed (`vendor/zenoh-pico/src/session/query.c` @
`zn->_pending_queries = _z_pending_query_slist_drop_all_filter(zn->_pending_queries, _z_pending_query_timeout, NULL);`),
and the drop clears it: its dropper is called, and then the replies it held back are freed
(`_z_pending_query_clear` @ `_z_pending_reply_slist_free(&pen_qry->_pending_replies);`), never
handed to its callback. A `Latest` get hands what it held only at the Final of its last leg
(`_z_trigger_query_reply_final` @
`if (pen_qry->_consolidation == Z_CONSOLIDATION_MODE_LATEST && do_finalize) {`). So at a deadline a
pico program sees its dropper alone, whatever replies had come.

**wz.** A get its deadline ended hands what it held first, on both engines: the cooperative
engine's deliver pass takes each held reply into its room and hands it before the get's end is
read (`CoopEngine::hand_out_ended_gets`, `SessionTables::take_held_into`), and the tokio sink
flushes before it tells the deadline (`ConsolidatingSink::on_timeout` calls `flush_latest`).
`DeadlineTold::Silent`, which the pico door asks (`z_get`, `z_querier_get`,
`z_liveliness_get`), takes away the timeout reply and nothing else, so the pico preset still
differs from pico here: a `Latest` get with replies held at its deadline hands them, then ends.
`reply_sink::tests::a_boxed_sink_tells_its_deadline_as_its_get_said` asserts the wz behaviour
(`["held", "end"]` for a silent get).

**The item.** Decide whether the pico preset forgets held replies at a deadline, as pico does, or
keeps wz's delivery as an extension of the preset. Before deciding, read what upstream zenoh's own
timeout does with a `Latest` query's held replies in the pinned checkout. If the preset follows
pico:

- how a deadline ends a get grows one field of what the get is asked with (`PendingGetAsk` in
  `session_tables.rs`, `QueryOptions` and `LivelinessGetOptions` for the tokio engine), so no
  signature grows with it; `DeadlineTold` is not overloaded to carry it, since a silent get's
  timeout reply and its held replies are two choices;
- the coop deliver pass forgets the held replies of a get that `GetEnd::TimedOut` ended and is
  asked to, with no call made, and the tokio `ConsolidatingSink` drops its `Latest` hold on
  that timeout in place of flushing it;
- tests: a `Latest` get with two held keys, ended by its deadline, hands both and then its end
  when asked as zenoh, and hands nothing before its dropper when asked as pico, on each engine;
  the pico C door's test reads a `z_get` with `Z_CONSOLIDATION_MODE_LATEST` whose deadline
  passes, its closure's `call` never run and its `drop` run once.
