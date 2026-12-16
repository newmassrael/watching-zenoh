# F5: a get is one row of L3 with its legs, issued and ended through one door

Lane `sz-get`, step L3-5 of `docs/design/l3-sessions-1215.md` (fact F5). The coordinator handed
the step over on 2026-12-15 with this target: the query family of the api case below zenoh-pico's
query family. This note fixes the reading, the cause, the structure, and each step's acceptance
before any of their code is written. A step is one replacement. It deletes a whole old path on
the branch that builds the new one, so a step whose old path still stands has not happened.

## 1. The reading

The source is the explain report of `pico-api-coop-nostd` at pin `6a881c21dad1`, dated 2026-12-14.
Its bodies are assigned to families by `deploy/size_register.toml` after the commit that gave a
dial's answer to peers. The api case is compared with the api case only. The client's 1,174 B of
zenoh-pico query is a different build.

| sessions area, query family | wz | zenoh-pico |
|---|---:|---:|
| the get: issue, legs, replies, end | 14,933 | 8,793 |
| the queryable: a Request, its answers | 6,703 | 5,750 |
| the querier | 112 | 744 |
| the selector's parameters | 270 | 0 |
| **family** | **22,026** | **15,454** |

Nearly all of the excess is in the get. zenoh-pico's get figure includes its liveliness get, about
1,600 B (`_z_liveliness_query`, its pending query's register, reply, cancel and clear). wz reaches
the same work through the one get body.

The get's bodies, whole image (every area), with the zenoh-pico functions that do the same job:

| job | wz body | B | zenoh-pico | B |
|---|---|---:|---|---:|
| issue | `Session::get_on` (inlines `ask_legs`, `begin_issue`, `settle_issue` and the groups' rounds) | 7,938 | `_z_query`, `_z_liveliness_query` | 1,845 |
| a leg's write | `RequestLeg::send_on`, `GetSend::send_to` | 1,261 | `_z_send_n_msg` (shared with the put) | 397 |
| a leg's change | `SessionTables::settle_leg` | 805 | the pending query's register, both kinds | 222 |
| end | `retire_gets_by` (inlines `hand_held_of`), `next_get_to_end`, `SessionTables::next_get`, `cancel_get`'s mark, `hand_ended_gets`, `note_ended_gets`, `take_ended_gets` | 3,927 | `_z_trigger_query_reply_final`, `_z_pending_query_clear`, the cancel, unregister and clear of both kinds | 1,404 |
| a reply handed to the program | `make_get_call` | 891 | `_z_trigger_query_reply_partial` | 262 |
| deadline | `SessionTables::time_out_gets` | 295 | `_z_pending_query_process_timeout` and its task | 180 |
| a reply read and admitted | `hand_reply` (its read `lend_response` 1,412) | 2,049 | `_z_trigger_query_reply_partial_inner`, `_z_get_keyexpr_from_wireexpr` | 1,126 |

Ranked by excess, the issue comes first (about 6,100 B over its counterpart), then the end (about
2,500 B). The read of a reply is mostly the decoding of a Response, so it is the codec's question.

## 2. Why the get is large

The data structure is already in L3: `PendingGetRow` holds the key, the consolidation, the
deadline, the callback, the held replies and the legs (`get_legs::OwedLegs`). What sits in the
engine is the walk of that row, one primitive at a time, spread over several holds:

1. **Each leg is its own call.** The issue owes one leg per call to `SessionTables::owe_leg`. It
   does this for the session's own queryables, the session's own tokens, the router, the issue's
   own place, every face reached, and every group. It takes legs back the same way through
   `unsent_leg`: once at the leg's refusal, once for each leg no link took, once for each leg an
   egress gate answered, and once for the issue's own place. Each call runs `settle_leg`, which
   finds the row again. One fact also has two column types. The engine reads the faces as
   `registry::LinkLegs` and `DroppedOn` (`planned`, `took`, `ended`, `left`, `answered`,
   `reached`, `after`), while L3 holds `OwedLegs`, and they are converted bit by bit.
2. **The row is carried across holds in cells.** `GetSend` holds `took`, `wrote`, `ended`, `left`,
   `answered`, `refused` and `cut`. A link's write reports each of them through `GetSend::told`
   while the session is let go of. The hold after the write then reads them back and settles the
   legs one by one.
3. **The groups have a send round of their own.** The issue writes each group in a separate hold
   (`place_turn`, `group_place`, `finals_of`, `GroupSide::ask`). That hold owes the group's count
   and takes it back when nothing was queued. The put sends the groups through its own writer
   after its take (`put_on_group_rows`). The get keeps a copy of that write instead of a leg of it.
4. **The end is assembled in the engine.** `retire_gets_by` walks L3's state from outside. It
   picks the lock by ender, finds the next get (`next_get_to_end` over `next_get` /
   `next_claimed`), lends a held reply and gives it back across holds (`lend_held`,
   `give_held_back`), maps the end to an outcome, begins the timeout's call, and retires the row
   with a mark (`cancel_get`). Every one of those steps is an L3 entry the engine calls in its own
   order. L3 cannot state the end itself, so the engine body that states it holds every ender's
   arms inline.

5. **The Request is built per link.** Each face's write builds the Request again
   (`GetSend::send_to`, `RequestWriter::write_layout`), where zenoh-pico encodes it once and
   writes the same bytes to every peer (`_z_send_n_msg`). The key's form is the session's
   (`GetSend::abi`), so nothing in the message differs between two faces except a buffer's
   descriptor where a peer reads shared memory.
6. **The answer turn is written once per answerer.** A queryable's reply is staged by
   `Replying::stage`, then again by `reply_row`, and each answerer (the program's `QueryMarshal`,
   the admin space, the advanced cache) builds its parts in its own closure. The selector's
   parameters are walked three times: by the reply key's gate, by the advanced cache, and by the
   program's reader.

zenoh-pico does the same jobs with a count (`_remaining_finals`) and one send of the encoded
message to every peer. wz does more than that: a lost face ends its own leg, groups' members are
counted, the session answers its own queryables and tokens, there is a router leg, link reports,
and link rules. That extra work is kept. The excess counted above is the way the work is written:
leg by leg and hold by hold, from the engine.

## 3. The structure

**L3 issues and ends a get whole.** `SessionTables` gains two entries, and the per-leg entries
leave the engine's reach:

- `get_issue(ask, callback, legs: &IssueLegs) -> Result<Issued, Refused>`: the admission (the kind's
  room, a slot, the key gate, as `begin_get` reads them now), the row, and every leg owed in one
  column write. The column is the faces reached (one `OwedLegs` word set, the same type the
  engine's reach is read into), plus the local, router and issue places and the groups' pending
  counts. The deadline is lowered there too. The answer carries the handle, the request id, and the
  row's link for a token's registration.
- `settle_get_issue(handle, report: &IssueReport) -> Option<LegEnded>`: what came of the writes, as
  columns. The legs no link took are taken back as a column difference, and so are those an egress
  gate answered. Each group written is owed its members' Finals, and one not written is taken back.
  The issue's own place is let go, and the end is read once. This replaces `settle_issue`'s and
  the untaken loops' `unsent_leg` / `owe_leg` / `settle_get` calls in the engine.
- `get_end_step(ender, cursor, lent) -> Option<EndStep>`: the one step of every walk that ends gets
  (a hold's ends, one get's cancel, an owner's cancel, the close). It gives the lent held reply
  back, finds the next get the ender picks, and lends its next held reply with a begun call where
  it hands held replies. Otherwise it maps its outcome, begins its timeout call, and retires it
  with the ender's mark. `EndStep` is either `Held { call, lent }` or
  `Retired { handle, outcome, timeout, removal }`. The ender is one value the step reads as data
  (`EndsGets`), and one find of the next get (`next_to_end`) takes the place of `next_get` and
  `next_claimed`; `timeout_reply_of`, `lend_held` and `give_held_back` become private to the step.

**The engine keeps one door per direction:**

- `get_on` replaces `ask_legs`. It runs the statement checks, reads the reach, and takes the
  session once to call `tables.get_issue(..)`. Under that take, the faces reached and the groups'
  member counts are read into `IssueLegs`, as the put's take reads its reach. The Request is then
  written through the put's fan-out: the faces by `send_by_passes` / `legs_unheld` with
  `RequestLeg`, and the groups by the put's group-row writer with a request leg in place of its
  own round. Each writer reports into one `IssueReport` of two columns (`took`, `refused`) and a
  group list. That report replaces `GetSend`'s seven cells. One hold then runs
  `tables.settle_get_issue(..)` and takes what ended. The session's own queryables and tokens are
  asked after that, as now.
- `retire_gets_by(ender)` keeps its name, because the run's text layout
  (`crates/wz-capi-pico/link/run-text.ld`) places it by that name. Its body becomes one loop: take
  the session as the ender says, run `get_end_step`, let go, make the call or calls, and drop or
  let go the row as `removal` says. `hand_held_of` and `next_get_to_end` are gone.
  `hand_ended_gets` stays as the hand-out's one out-of-line entry. `note_ended_gets` is the
  issue's, and F5-2 replaces it.

The answer turn becomes one writer. The program, the admin space and the advanced cache hand it
the parts of a reply. The writer stages the reply, writes it to the query's place and owes its
Final. The selector's parameters are read once, when the query is read, into one value that every
reader takes.

The send path's own bodies (`decided`, `own_after_take`, `send_by_passes`, `legs_unheld`) belong
to the send lanes (rtc-stages, thr-cpu). F5-2 calls them and does not change them. Where a change
to their signature is needed, the coordinator is told before the commit.

## 4. Steps and their acceptance

The coordinator reads each step on its tip against its merge base. The four size images (nostd,
pdef, api, ship) must each be at or below the base, and the api query family must have fallen by
the amount stated. A step that does not fall is read by body and fixed before it lands.

Estimates are in the family's own bytes, the sessions bytes of the family's bodies (section 1).
A body the family reads is never renamed out of it: each new body keeps a name the family's
patterns read (`get_on`, `end_gets`, `get_issue`, ...). A rename that moved bytes to another
family would change the reading and not the image, and the whole image is read beside the family.

| step | structure | deletes | family now | estimate | accepted when |
|---|---|---|---:|---:|---|
| F5-1 | the end in L3: `get_end_step`, and the engine's walk (`retire_gets_by`, its name kept where the run's text layout names it) a loop of steps | `retire_gets_by`'s own walk of the table, `hand_held_of`, `next_get_to_end`, `retire_next_get_of`, `next_get`, `next_claimed`; `timeout_reply_of`, `lend_held` as engine entries | 3,228 | -700 to -1,500 | the end's bodies at or under 2,500 family B |
| F5-2 | the legs of the issue owed and taken back as one column each (`SessionTables::owe_legs`, `SessionTables::settle_get_issue`) | the engine's per-place `owe_leg` and `unsent_leg` calls of the issue, its take-back loops | 7,068 | -200 to -400 | the issue's column writes one call each |
| F5-2t | the Request written by the one face write a put takes (S3-6 step 1c, `docs/size/steps/s3-6-put-lane.md` section 7.2), each face's answer its send's own (`Result<Probed, SendWireError>`), in the commit of that step | `RequestLeg`, `GetSend::send_to`, `GetSend::told` and the cells it fills | inside F5-2's 7,068 and the send's bodies | -800 to -1,300 | set with step 1c |
| F5-2g | the groups asked in the hold that counts their members, on the one member table of the group lane's G1 | the get's own round of the groups (a turn, a hold and a find of the group per row) | inside F5-2's 7,068 | -800 to -1,500 | set after G1 |
| F5-3 | a peer's query answered at the place its arrival read (`QueryFrom::at`), with no second lookup of its row | `answer_of`'s look of the row's place under the plane's lock | 1,226 | -100 to -250 | set on F5-2's tip |
| F5-6a | a query's answer kept in its row (`FinalHolds::answering`), and every reply and keep made by one path from any thread, as zenoh's and zenoh-pico's queries answer wherever they are held | the per-thread table of answers (`answering::HEADS`, its lock and search per call and per reply), the answer's record in the call's frame, the in-call reply path beside the kept one, the kept answer's copy in the column of keeps | 1,331 of `run_peer_queryable`, part of `reply_row` and `RowCall::keep` | -600 to -1,000 | set on F5-3's tip |
| F5-4 | a held reply kept as its Response, read by the one reader of a Response (`lend_response`) | `HeldReply::record`'s rebuild of a reply, the held reply's own projection | 711, inside F5-1's bodies today | -400 to -700 | set on F5-3's tip |
| F5-5 | the selector's parameters read once, into one value every reader takes (the reply key's gate, the advanced cache's range, the program's `z_query_parameters`) | `ReplyKeyExpr::from_parameter_bytes_in`'s own walk, `next_param`'s second caller, the advanced cache's own parameter walk | 1,068 | -500 to -700 | set on F5-4's tip |
| F5-6 | one answer turn and one route of a reply: a queryable's reply staged, written and its Final owed by one writer, whatever answers (the program, the admin space, the advanced cache), and the door's marshal holding the session and the row it is answered by, the call's and then the keep's (the door half of `docs/c-abi-migration/doors-l4.md` section 12's GF-2, taken into this step) | `Replying::stage` and `reply_row` as two stagings, `end_answer`'s closures, the per-answerer reply closures (`QueryMarshal::reply`, the admin space's and the cache's `answer` closures, `keyed_meta_run`), `RowCall::keep`'s copy of the row's answer; the `QueryCall` trait, `RowCall`, `lend_call`, `set_call`, `set_session` and the reply's match of two routes | 4,690 | -1,500 to -2,300 | set on F5-7's tip |
| F5-7 | one decision of an operation: a put and a get fill one record of what they send (the key, the reach, the message, a Push or a Request, the report and the shared buffer), decided under the take by the one body both call (`decided`); the get keeps its row's begin and its own legs (the session's, the router's) as members of the plan's column | the issue's own decision (`ask_legs`'s closure: the closing check, the key's wire form, `passes_ended`, the reach and its filter, the report's notes), `GetSend`'s cells for them, the get's own `Reach` beside the put's | about 4,300 of the issue's 6,093 excess left after F5-2 | -1,500 to -3,000 | set on F5-2t's tip; a dialler's get made in one wait (section 6) |
| F5-8 | a get's calls by the one hand-out: a reply, a held reply and a get's end are arms of the walk every sample, token, query and verdict is handed by (`call_pinned`), on the get's row as on an entity's | `make_get_call`, `end_get_call`, `get_call_ended`, `hand_ended_gets`' own delivery, `end_gets` and `end_held`, `retire_gets_by`'s loop (its name kept where the run's text layout places it, or the layout changed with it) | about 1,800 of the end's and 629 of the hand-out's excess left after F5-1 | -800 to -1,800 | set on F5-6's tip |
| F5-2r | the issue's legs owed and taken back by the decision's one column write: `OwedLegs`'s `owe`, `take_links`, `take` and `answer` no longer four bodies beside `settle_leg`, and the request's own `DirectSink::request` folded into the one face write | what F5-2 added out of line on the api image (`owe` +188, `take_links` +188, `take` +121, `answer` +118, `DirectSink::request` +170, against `settle_leg` -183) | F5-2's net of about +610 | -400 to -550 | required: F5-2 grew where its estimate fell |
| F5-1r | the end's step and its loop one body: the state a walk carries between its holds (`GetEndWalk`), the step's two answers (`GetEndStep`, `RetiredGet`) and `retire_gets_by`'s match of them folded, since one loop alone takes the step | what F5-1 left beside its new body (`get_end_step` +1,331 where `retire_gets_by` fell by 1,052 and the finds by 206) | F5-1's net of about +405, less what its ender read as data took back | -400 to -800 | required: F5-1 grew where its estimate fell |

**The sum, read again on 2026-12-17.** F5-1, F5-2, F5-3 and F5-6a were measured together on
`d64ab1b37d` against `01397011e9`: api flash -176 and pdef +144, RAM -200 on each, where their
estimates asked -1,600 to -3,150. By body on api, F5-3 and F5-6a met their estimates (about -1,270
of text); F5-1 (about +405, 88 of it the tables of its two pointed-to closures) and F5-2 (about
+610) grew where their estimates fell. F5-1's pick and mark are read as data since, in the same
bundle, which deletes those tables; F5-1r and F5-2r take back the rest and are required steps, not
margin. The steps left, with the repays: F5-2t -800 to -1,300, F5-7 -1,500 to -3,000, F5-2r -400 to
-550, F5-6 -1,500 to -2,300, F5-8 -800 to -1,800, F5-1r -400 to -800, F5-2g -800 to -1,500, F5-4 and
F5-5 -900 to -1,400: with the -176 read, -7,276 to -12,826 against the gap of 6,572. Without the two
repays the low end, -6,476, misses the gap, so no step may be read as landed without them. After
each step, the figures of the steps after it are fixed again on its tip. A step that lands under its
range raises the next steps' targets by what it missed, so the family is held under 15,454 at every
reading after F5-6, not only by the estimate.

**The verdict of the four, 2026-12-17.** `784bd28b9a` against `01397011e9`: flash nostd 0, pdef
-408, api -696, ship -596; RAM nostd 0 and -200 on each of pdef, api and ship. By body on api (the
per-symbol difference of the two receipts; text -676, RAM -200):

| step | bodies | B |
|---|---|---:|
| F5-1, with its ender read as data | `get_end_step` +1,227, `next_to_end` +463; `retire_gets_by` -1,183, `next_get` -195, `next_get_to_end` -150, `next_claimed` -141, `cancel_get`'s mark -71 | -50 |
| F5-2 | `owe` +188, `take_links` +188, `DirectSink::request` +170, `take` +121, `answer` +118, `get_on` +6; `settle_leg` -183 | +608 |
| F5-3 and F5-6a | `run_peer_queryable` -694, `RowCall::keep` -319, `send_final` -186, `reply_row` -135, `take_record_apart` -60, `stage` -27, `put_row` -19; `end_answer` +183, five bodies +42; `answering::HEADS` -200 of RAM | -1,215 |
| none alone | `call_pinned` -16, `lend_view` -3 | -19 |
| **sum** | | **-676** |

F5-3's look was inlined into `run_peer_queryable`, which F5-6a also changes, so the two are read as
one. F5-1 now nets -50 where it was read at +405, and F5-2 is unchanged: F5-2r's -400 to -550 still
stands, and F5-1r is held to what is left of `get_end_step` and `next_to_end` beside the loop.

**The residue walked by job (2026-12-16).** Walked again by job from section 1's reading, after
F5-1, F5-2's first half, F5-3 and F5-6a were written. The doors' steps of
`docs/c-abi-migration/doors-l4.md` section 12 (GF-1 to GF-3) count the door crates' bodies, outside
this family. Inside it they reach only GF-1's engine entries and `RowCall::keep`, and F5-6 takes the
latter. What the planned steps leave, and the step that takes it:

| job | excess | steps before | left | taken by |
|---|---:|---|---:|---|
| issue | 6,093 | F5-2, F5-2t, F5-2g | 2,700 to 4,300 | F5-7 |
| end | 2,523 | F5-1 | 1,000 to 1,800 | F5-8 |
| a reply handed to the program | 629 | none | 629 | F5-8 |
| a reply read and admitted | 923 | F5-4 | 200 to 500 | the codec's lanes: a Response read as a Push with its request id |

The order from here is F5-1r and F5-2r, which need nothing of the put's write, then F5-2t, F5-7, F5-6
and F5-8. Each figure is set again on its step's tip.

## 5. What stays, and why

- The read of a Response (`lend_response`) is the codec's, read in place. F5-4 makes the held
  reply use it rather than adding a second reader.
- The Request's key in the session's form and its id fixed at the decision stay. Encoding once
  relies on both: every face is first written the declarations it is owed (`tell_owed_on`), so the
  session's key id is one every face reads.
- The token's registration on the row stays where the row is begun, because the C ABI's
  cancellation names the row by its place. It moves into the door, after `issue` answers.
- The session's own queryables and tokens are still asked after the peers, as zenoh-pico asks its
  own only once the send succeeded. Their legs are owed in `issue` with the rest.
- Per-face legs stay. A lost face ends its own leg, where zenoh-pico would wait for the deadline.
  That is work zenoh-pico does not do, and the column keeps it at one word per 64 faces.

## 6. Tests

Every existing test of the get stays green on each step's tip: `tests::get`, `tests::group::asked`,
`tests::listen_host::a_gets_leg_*`, the engine's `a_gets_message_*`, the session tables' `get`
tests, and the liveliness get's. Each step first adds a test that fails on its base, for the
behaviour it moves:

| step | test | asserts |
|---|---|---|
| F5-1 | `SessionTables::get_end_step` over a claim of two, one owner's cancel, one get's cancel, the close | each get found once; held replies lent before the retirement; a timeout's call begun only for a get told by reply; the outcome per ender |
| F5-1 | engine: a get that holds two replies ends by its deadline | two calls, then the timeout, then the drop, with no lock held during the calls |
| F5-2 | `SessionTables::get_issue` with a column of three faces, the local place and one group | every leg owed in one call; a refused key leaves no slot; a table full refuses with its callback handed back |
| F5-2 | `settle_get_issue` with one face untaken and one group written to no member | both taken back; the get ends answered once, in that call |
| F5-2 | engine: a get whose one link refuses its write and whose group is asked | the face's leg taken back, the group's Final ends it |
| F5-7 | `tests::listen_host::a_diallers_gets_are_each_answered_in_one_wait_on_the_kept_set`, taken whole from an earlier lane by its own change | a run of a dialler's gets makes one wait a get, none gathered under the lock; red on the main of 2026-12-16 (79 waits for 40 gets) |
| F5-7 | a put and a get to the same faces under a link rule, a write filter and a report | both reach the same faces, each face reported once, by one decision |
| F5-8 | engine: a get whose two held replies and end are handed while a subscriber's sample is handed on the same thread | each call made once, in order, no lock held, the row let go of after its last call |
