# One get life: its legs owed at once, one end walk

Status: design, 2026-12-10, read at `a65c97f3d8` (the twin reading R3 of
`docs/size/readings/api-twin-over-peer.md` section 4.5). Documentation only; no code changes with it. It is the
code-level design of that section's largest structural excess, *the get's life in several
holders* (+20,388 B), in the shape of `docs/size/steps/s3-1-one-put-record.md`: what each image holds, the target,
the steps, their tests and their order. Every step is measured on its own against one base and
reverted if the image does not shrink. No budget or ratchet moves.

## 0. Owners and what they left

- **A4** (`docs/design/api-one-body-per-job.md` @ `| A4 | the get one row with its legs, one reply admit |`)
  was carried by U6. **U6-1 to U6-5, U6-3b and U6-2b are all done** on main
  (`docs/design/u456-advanced-group-kinds.md` section 4.1, @ `| U6-1 | -3,000 to -5,000 | U1 K2, P1 | done (4.1) |`),
  and none of them waits on SCE.
- **H3** (`docs/design/api-one-body-per-job.md` @ `| H3 | a get's end handed out by the get row in one body (U6-4) |`):
  its first step (`GetsEnder::One`) is done, at -333 B on the twin. Its second step, folding the
  answered and timed-out walk into the same walk (`GetsEnder::Ended`), is held at an estimated
  -100 B. Step G3 below takes that second step in with the expiry walk.
- **U6-2b's ruling is only half realised.** It said "the leg count derived (the bits set plus
  `group_finals`), not stored". The row still stores the count beside the column:
  `crates/wz-session-core/src/session_tables.rs` @
  `/// The legs that owe a Final, a group's member each, and the asker's own while it issues them.`
  The count stays because of the asker's own leg: the issue holds one leg of its own so that no
  hold between two legs ends the get (section 2, F1). Step G1 removes that reason.
- **SCE is not a precondition.** The get's rows are S2 66 (`SessionTables`, "bounded-collection
  rows ... with M for the lookups") and S2 72 (`GetLegs`, kind U1) in
  `docs/zenoh-logic-as-sce-kinds/S2.md`. Gap M is "No keyed table can be held by a machine"
  (`docs/zenoh-logic-as-sce-kinds/S1.md` @ `**M**, 12 rows`), and U1 is in the pin
  (`docs/zenoh-logic-as-sce-kinds.md` @ `` At the pin `ac5e3072e04` (2026-12-08): ADR 0154 ``).
  Nothing below changes a row's kind: the row keeps one keyed table with a column. Moving the
  get's life into a machine is a later, separate step, and no Rust step waits for it.

## 1. What each image holds

zenoh-pico keeps one record per get, `_z_pending_query_t`, with:
- key, consolidation, callback, dropper, timeout and start time;
- a count of the Finals still owed;
- the list of replies held back for a `Latest` get;
- the cancellation.

The record's life:

| step | where |
|---|---|
| **issue** | `_z_query` counts the Finals before anything is sent (`vendor/zenoh-pico/src/net/primitives.c` @ `size_t remaining_finals = (allow_local ? 1 : 0) + remote_targets;`), registers the record once under the session's lock (@ `_z_pending_query_t *pq = _z_unsafe_register_pending_query(zn);`, @ `pq->_remaining_finals = (uint32_t)remaining_finals;`), sends one message and unregisters on a failed send (@ `_Z_CLEAN_RETURN_IF_ERR(ret, _z_unregister_pending_query(zn, qid));`) |
| **end by Final** | one decrement; at zero it hands what `Latest` held and drops the record (`vendor/zenoh-pico/src/session/query.c` @ `bool do_finalize = (pen_qry->_remaining_finals == 0);`) |
| **end by deadline** | one filter over the list (@ `zn->_pending_queries = _z_pending_query_slist_drop_all_filter(zn->_pending_queries, _z_pending_query_timeout, NULL);`) |
| **end by cancel, querier or close** | the same filter by id or querier (@ `void _z_unregister_pending_queries_from_querier(`, @ `void _z_flush_pending_queries(_z_session_t *zn) {`) |

The dropper, called by the one clear (@ `void _z_pending_query_clear(_z_pending_query_t *pen_qry) {`),
is the end every path shares. zenoh-pico's API rows in R3 are:

| job | bytes |
|---|---:|
| P3, get out | 5,011 |
| P4, reply in | 4,345 |
| P5, get end | 1,139 |
| total | 10,495 |

wz's get life in R3 is 26 bodies, 31,138 B. Grouped by the same three jobs:

| job | wz bodies (B) | wz total | pico | excess |
|---|---|---:|---:|---:|
| issue | `Session::get_on` 8,963 (`ask_legs` inlined, 3,394 of its own lines); `hold_leg` 3,109; `end_asker_in` 142; `unsent_leg` 236; the door: `get_family` 3,590, `session_source` 617, `GetMoved::of` 382, `fan_get_told` 317, `GetShape::of` 120 | 17,476 | 5,011 | 12,465 |
| reply in | `DirectSink::response` 2,883; `admit_to` 1,656; `HeldReply::fill` 970; `HeldReply::record` 628; `answer_leg_of` 259; `snapshot_get` 162; the door: `marshal_reply` 867, `keep_copy` 696 | 8,121 | 4,345 | 3,776 |
| end | `hand_ended_gets` 2,273; `retire_gets_by`'s closure 1,068; `retire_gets_by` 872; `make_get_call` 753; `forget_face_legs` 415; `cancel_get`'s closures 138; `look_after_let_go` 22 | 5,541 | 1,139 | 4,402 |

These lists sum to 20,643 B of excess. Section 4.5 read 20,388 B because its rule picks bodies
whose query lines are at least a quarter of them, and a few bodies near that line fall
differently. Each figure is an upper bound on what a step can remove.

## 2. The forms: the same work written more than once

**F1. The issue: one plan hold, then a hold per group, each leg begun alone.** `ask_legs`
(`crates/wz-capi-coop/src/engine.rs` @ `fn ask_legs(`) holds, in its first hold (`planned_with`),
the leg to the session's own queryables, a snapshot's leg to its own tokens, the router role's leg
and each link's; the links' writes follow that hold where the build writes a plan, and what no
link took is taken back in a hold after them. Each group is then asked in a hold of its own, its
send place taken before the session. The session's own queryables and tokens are asked last.

Each leg passes through `hold_leg`, which has six outcomes (`LegHeld::{Held, Refused, Gone,
Ended, PastGroups, NoRoom}`). The first leg begins the row (`begin_get` with one leg); every
later leg adds to it (`owe_leg`).

Because the groups' legs are held in later holds, the asker holds a leg of its own until the
issue ends (@ `` get's asker is held by its `LegAsk` and ended in the hold the walk ends in ``).
The last leg takes over that count (`owe_leg`'s `takes_asker`, which needs a second walk to
the next face up to know a leg is the last), or `end_asker_in` ends it in whichever hold finds
nothing left. Around this:
- `unsent_leg` is called at four sites;
- `answer_leg` answers a leg refused by the egress gate at two sites;
- `get_outcome` is read at five sites.

zenoh-pico counts the Finals once, registers once and sends once.

**F2. Two records of one debt.** The row keeps the count `legs: u16` and the column `owed: L`.
Every transition writes both:
- `owe_leg` adds to both;
- `answer_leg_of` and `unsent_leg` take from both;
- `lose_face_legs` takes the column's part, then calls `end_legs` on the count;
- `end_legs` alone sets `GetEnd::Answered`.

The count is the column's total plus the asker's leg (F1). zenoh-pico keeps one count.

**F3. Seven entries into a row's debt or end.** They are `end_leg` (the asker), `answer_leg` and
`answer_leg_from` (a Final), `unsent_leg`, `lose_face_legs`, `forget_face_legs` and
`time_out_get`, plus `cancel_get` through `retire_next_get_of`. Four of them walk every pending
get (`lose_face_legs`, `forget_face_legs`, `next_expired_get` and `retire_next_get_of`), and
`settle_get_due` walks them a fifth time to set the next due time.

**F4. Two walks hand an end out.**
- `hand_out_ended_gets` (@ `fn hand_out_ended_gets(&self) -> bool {`) hands out each get its
  answer or its deadline ended: what it held, then its timeout. It retires each through
  `cancel_get`.
- `retire_gets_by` (@ `fn retire_gets_by(&self, ender: GetsEnder, joins: bool) {`) retires the
  gets a token, an owner or the close picks. Each one is marked and retired, then dropped or
  joined.

Both walks begin a call under the lock, make it with no lock held, and drop the row or let the
last call drop it. Expiry is a third walk, before the first (`SessionState::time_out_gets` then
`next_expired_get`).

## 3. Target

**T1. A get's debt is its column, owed whole in one hold.** The issue plans every leg its reach
takes:
- the session's own queryables, or a snapshot's own tokens;
- each link that is up;
- each group, owing its members' count;
- the router.

It begins the row with that column whole (`begin_get` takes the column). The leg count is
derived and not stored, as U6-2b ruled, and the asker has no leg of its own. The row ends
`Answered` when the column owes nothing (`LegColumn::is_empty`).

The writes happen after the hold, as the links' writes already do (`GetSend::told`). What a write
did not deliver is taken back in one hold after the writes. That one correction also covers a
group whose members changed between the plan and the write: it is owed the members written.

A Final can arrive only after its Request is written, and its bit is owed before that, as
zenoh-pico counts its Finals before it sends.

**T2. One transition over the column.** `settle_leg(handle, at, Settle)`, where `Settle` is one of
`Final { member }`, `Unsent` or `Lost`, is the one write of a row's debt. It replaces
`end_leg`, `end_legs`, `answer_leg`, `answer_leg_from`, `unsent_leg` and `lose_face_legs`'s
per-row part. `forget_face_legs` stays the one walk a face that leaves makes.

**T3. One end walk.** One walk of the pending gets picks:
- the rows that ended;
- the standing rows past their deadline (they are timed out as the walk reads them);
- the rows a token, an owner or the close names.

It hands what a row held when its end hands it, then the row's timeout reply when the row was
told by reply. It retires the row with its mark, then drops it or joins its call. It lowers the
next due time as it passes, so `next_expired_get`, `time_out_gets` and `settle_get_due`'s own
walk go. A cancellation and the close run the same walk with their picks, and join where they
join today. This is zenoh-pico's one filter, with the calls kept out of the lock as wz's rule
requires.

## 4. Steps

| step | what | bodies | est. twin (B) | depends on |
|---|---|---|---:|---|
| **G1** | the legs owed whole in one plan hold; the count, the asker's leg, `end_asker_in` and `owe_leg`'s `takes_asker` go; `hold_leg`'s six outcomes become the plan's one outcome; `get_outcome` is read once, after the write's report | `get_on` 8,963, `hold_leg` 3,109, `end_asker_in` 142, `unsent_leg` 236 (12,450) | -3,500 to -6,000 | none |
| **G2** | `settle_leg` the one write of the column; `end_legs` goes, the end read as `is_empty` in one place | `answer_leg_of` 259, `unsent_leg`, `lose_face_legs`, `end_legs`, `owe_leg` (about 900 of lines) | -300 to -700 | G1 |
| **G3** | the one end walk: expiry, hand-out of the ended and retirement by picks; takes in H3's second step | `hand_ended_gets` 2,273, `retire_gets_by` and its closure 1,940, `make_get_call` 753, `cancel_get`'s closures 138, the expiry walk | -600 to -1,500 | G2 |

The three steps together are estimated at -4,400 to -8,200 B of the 20,643 B.

**What this leaves:**
- The reply-in excess (3,776 B) stays with its owners:
  - by ruling, the held replies remain one pool (U6-2);
  - the door's copies (`marshal_reply`, `keep_copy`) are `docs/design/d3-one-call-path.md` 2.5's;
  - the Response's read inside `DirectSink::response` is AX-2b's.
- The issue's door half (`get_family`, 3,590 B against zenoh-pico's `z_get`) is U2 G1's.

**G1's three questions, answered from the code at `b48f09e6a8`:**
1. *A group's member count in the plan hold.* The group's face and its member count are read off
   the session's own state, `core.engine.groups`, under the session's hold
   (@ `None => opts.remote_finals(group.member_count()),`); the group's send place is taken
   for the write alone (@ `let written = group.zip(place.tx()).is_some_and(|(group, tx)| {`).
   So the plan hold owes each reachable group its members' count. The count can change between
   the plan and the group's own hold (a member joins or leaves), so that hold reads it again, as it
   does today, and, where the group's bit is still owed, takes the leg back and owes the count it
   writes, in the same hold, before it writes. A group the walk finds gone, or with no member, or
   whose write is refused, is taken back there. A fallback group (a get addressed to one node) is
   owed in the plan and taken back in the hold after the links' writes where a link took the get
   (@ `let linked = issued > 0;`).
2. *The router role's leg.* It is already held in the plan hold
   (@ `face: registry::ROUTER_FACE,`) and written after it (`route_get`, `route_snapshot`);
   it is the last only through `links_last`. Under G1 it is one more leg of the plan, with no
   `last`.
3. *The builds that write no plan.* `wz_plans` is set where `threads && !one_lock && !send_lock`
   (`crates/wz-capi-coop/build.rs` @ `println!("cargo:rustc-cfg=wz_plans");`), so the twin
   (the send-lock form), the one-lock form, a build of one thread and `wz_dial_alone` write no
   plan; `wz_face_places` names the send places and is set with or without it. Where no plan is
   written, `Legs::own` writes the leg inside the plan hold
   (`crates/wz-capi-coop/src/engine/replay.rs` @ `let took = super::send_through(wire, self.tx, own)?;`),
   and a Final is read only under the session's lock, so a leg owed just before its write in that
   hold is owed before any answer can come, as a planned leg is. What these forms need is that a
   leg taken back inside the plan hold ends nothing: the take-back takes the leg's bit alone, and
   the row's end is read once, at the end of each hold that changed it
   (`SessionTables::settle_get`, below), so no leg of the walk ends the get before the walk
   owed the rest.

**The shape G1 writes, from these answers.** `SessionTables` keeps the column and no count:
- `begin_get` begins a standing row that owes nothing;
- `owe_leg` owes a face's leg;
- `unsent_leg` takes a leg back and ends nothing;
- `settle_get` ends the row answered when its column owes nothing, read once at the end of the
  plan hold, of the hold after the links' writes and of each group's hold;
- a Final (`answer_leg`, `answer_leg_from`) and a lost face (`lose_face_legs`) end the row
  when its column owes nothing, as they do today when the count reaches zero: after the plan hold
  nothing is owed that the column does not already hold.

`hold_leg` loses `LegEntry::last` and `LegHeld::Ended` (no leg is held after the row's first
hold), and `end_asker_in` and `owe_leg`'s `takes_asker` go.

## 5. Tests

G1 to G3 change no behaviour. The existing tests stand:
- `crates/wz-capi-coop/src/tests/get.rs`'s `a_get_is_answered_and_ends_with_its_final`,
  `a_gets_leg_carries_the_id_of_its_row` and `a_get_of_one_peer_holds_the_session_once_for_its_links`;
- `local_query.rs`'s `a_get_for_the_session_alone_is_answered_by_its_own_queryables_inside_the_call`;
- the cancellation tests of U6-5;
- `session_tables/tests.rs`'s expiry tests (`next_expired_get`, `time_out_get`).

Each step adds tests that pin what the replaced structure kept. Each is named with the change
that turns it red.

| step | test | red if |
|---|---|---|
| G1 | a get to two links whose first Final comes before the second Request is written stands until the second Final | the row is begun with less than the whole plan |
| G1 | a get whose every write is refused is refused once, with the write's error, and is never handed an end | the correction ends it `Answered` |
| G1 | a group whose members changed between the plan and the write owes the members written | the plan's count stands |
| G1 | a get that reaches nobody leaves no row | a row is begun |
| G2 | a stray Final changes no get | `Final` takes from a face that owes nothing |
| G2 | a lost face ends the get whose last leg it was, and only that one | `Lost` ends a get another face still owes |
| G3 | a timed-out `Latest` get hands what it held, then its timeout, in one walk, and under `Discard` hands its timeout alone | the order or the policy is lost |
| G3 | a cancel picked while the walk hands out another get hands nothing after it | the walk hands a cancelled row its held replies |
| G3 | after a walk the due time is the earliest standing deadline | the walk leaves a retired row's deadline |

## 6. Order and overlaps

- **Order:** G1, then G2, then G3, each from origin/main at its start. Each is measured on the
  twin against the same base by the coordinator; the cooperative cells build no get (section 7).
- **Branches that touch the same files:**
  - The unlanded `m2b2` and `apibase` branches change `reply_hold.rs`; none of G1 to G3 does.
  - `nrt-s2` changes `session_tables.rs`, but only the declarations' retraction; G2 touches the
    get rows of the same file, so the second to land merges.
- **Other lanes:**
  - D3 2.5 and AX-2b own the reply-in residue.
  - AX-2a' (the reader's log of owed Finals) does not touch the get's row.

## 7. G1 measured, and G2 and G3 estimated again

The coordinator measured G1 with `size_ledger_gate.py --measure` on every case, base
`b48f09e6a8` against head `f476c03ca1`.

**The cooperative cells build no get.** `pico-client-coop-nostd`, its `-on-use` form and
`pico-peer-coop` were byte for byte the same (sessions 73,266, 78,972 and 99,585). Their
features are `os-host,link-udp,single-thread` (`-on-use` adds `tables-on-use`) and
`os-host,link-udp,peer` (`scripts/lib/capability_cost_gate.py` @
`"os-host,link-udp,peer", 1_208_400,`), built with no default features. None of them names
`query`, which alone turns on `wz-capi-coop/query` (`crates/wz-capi-pico/Cargo.toml` @
`query = ["wz-capi-coop?/query"]`). So `ask_legs`, `hold_leg` and the pending-get rows are
not in those images: their job table reads `doors/query-get` 0 for wz. G1, G2 and G3 reach the
twin (`pico-api-coop-nostd`) alone. Section 6 named peer-coop as a second measurement; that was
wrong, and no estimate here holds for a cooperative cell. The same table reads 807 B of
`doors/query-get` on the zenoh-pico side of peer-coop, a reference built with its query plane;
that is the ledger's own question and not this design's.

**The twin: total -185 B, sessions -490 B.** The area rows split each body by the source its line
table names, so a body whose inlined callees changed moves bytes between areas. The other areas
moved +305 B: codec +244 (`lent_request` +193 and `lent_layout` +12 inlined into `get_on`,
`sce_forge_runtime::storage` +39 inlined into `finals_of`), language +74 and transport +38,
less driver -33 and doors -18. No other code grew: the 17 bodies that changed sum to -185 B, the
total's change.

| body | base | head | change |
|---|---:|---:|---:|
| `Session::get_on` (now holding `next_face_on` and `GroupFace::ask`) | 8,963 | 9,603 | +640 |
| `Session::next_face_on` (inlined, one caller left) | 761 | 0 | -761 |
| `GroupFace::ask` (inlined) | 385 | 0 | -385 |
| `Session::hold_leg` | 3,109 | 2,617 | -492 |
| `SessionTables::unsent_leg` (inlined) | 236 | 0 | -236 |
| `SessionTables::end_legs` | 144 | 0 | -144 |
| `Session::end_asker_in` | 142 | 0 | -142 |
| `sent_wire` (inlined) | 79 | 0 | -79 |
| `GroupFace::finals_of` (new, two callers) | 0 | 564 | +564 |
| `SessionTables::owe_leg` (out of line, two callers) | 0 | 325 | +325 |
| `ControlParts::lose_face` | 535 | 686 | +151 |
| `SessionTables::settle_get` | 0 | 142 | +142 |
| `Session::settle_issue` | 0 | 117 | +117 |
| `Reach::face` (out of line) | 0 | 116 | +116 |
| two drop glues of `GroupRowHold` | 26 | 30 | +4 |
| `SessionTables::answer_leg_of` | 259 | 254 | -5 |

**Why the estimate missed.** Section 4 took G1's bound from the bodies it touched (12,450 B) and
expected a third to a half of it to go. What G1 removes is the asker's bookkeeping alone:
`hold_leg`'s last-leg and ended arms, `end_asker_in`, `end_legs` and the count, about
1,400 B with `get_on`'s own share. The rest of `get_on` is the walk itself (the links' sends,
the query's options, the key's resolution), which G1 keeps. And G1 wrote back about 1,200 B:
`finals_of` (564), `owe_leg` out of line (325), `settle_get` and `settle_issue` (259) and
`lose_face`'s settle (151). Inside `get_on` the bytes of `get_legs`, the column's operations
inlined at each use, went from 750 to 1,329 B: the issue now keeps seven columns of the same type
(`planned`, `took`, `ended`, `answered`, `untaken`, `link_ended` and `groups_owed`), each
with its own inlined copies of `owe`, `take` and `next_owed`.

**What this says for the next steps.** The rule the estimate should have used is the bytes of the
bodies a step deletes or merges, less the bodies it writes, not a share of the bodies it touches.
Read that way, at head `f476c03ca1`, on the twin alone:

| step | what it deletes or merges | est. twin (B) | coop cells |
|---|---|---:|---:|
| **G1b** | the issue's seven columns become one record of each leg's outcome, so the column's operations are inlined once (`get_legs` 1,329 B inside `get_on`), and `finals_of` is read once in the group's write hold with the plan owing the group's bit alone | -400 to -900 | 0 |
| **G2** | `owe_leg` 325, `settle_get` 142, `answer_leg_of` 254 and the inlined `unsent_leg` each look the row up and test that it stands (`slot_map` 29 to 41 B and `session_tables` 56 to 76 B a body); one `settle_leg` keeps one look-up | -150 to -350 | 0 |
| **G3** | `hand_ended_gets` 2,273, `retire_gets_by` and its closures 1,940 and the expiry walk each walk the table (`slot_map` 105 to 134 B and `session_tables` 49 to 322 B a walk); one walk keeps one | -200 to -600 | 0 |

Each is still measured on its own against one base and reverted if the twin does not shrink.
G1 itself shrank the twin by 185 B; the cooperative cells' size excess lies outside the get.

## 8. G1b, G2 and G3 as written

Lane `sz-get`, branch `sz-get-1210`, from `66025eb6bf`. Each step is measured on the twin by the
coordinator against the commit before it; the cooperative cells build no get (section 7).

**G1b (`6554f24b43`, `d3c4da5d23`), withdrawn by `ad744736f7`.** The issue's columns of the
same type became one record, `get_legs::LegOutcomes`: one set of bits per outcome of a leg, its
marks, takes and walk out of line once (`LegOutcomes::next`), and `GetSend` kept the record in
one cell instead of three columns. Measured on the twin against `66025eb6bf` it grew by 295 B:
the out-of-line walk itself (115 B), `GetSend`'s send (101 and 31 B), the drop of a group's row
hold (30 B) and the session (18 B). With one word to a column (`LEG_FACES` fits in 64 bits) the
inlined walk of a column is a few instructions at each use, cheaper than a call into a shared walk
that must also select the outcome's word; the record moved the column's bytes rather than removing
them. So G1b is reverted as section 7 requires, and the issue keeps its columns. A column record
pays only where the columns span several words, which the twin's leg count does not reach.

*What G1b kept, and why.* Section 7 also planned to read `GroupFace::finals_of` once, in the
group's write hold, with the plan owing the group's bit alone. That part was not done: the plan
hold owes a group the member count it reads there, and that count is what refuses a group past the
groups the row's column counts (`LegHeld::PastGroups`) and a group with no member, in the same
hold, before any Final can come. Owing the bit alone would move both refusals after the write,
where a Final of another leg can already have ended the get. So `finals_of` stays in the plan
hold, and the group's hold reads it again as section 4 says.

**G2 (`bbdb8dfb19`, `1851639c68`).** `SessionTables::settle_leg(handle, LegSettle)` is the one
out-of-line write of a get's column: `Owe`, `Unsent`, `Final`, `Lost` and `Whole` each look
the row up once and read the end in one place (an empty column ends the get answered).
`owe_leg`, `unsent_leg`, `answer_leg`, `answer_leg_from` and `settle_get` are its arms by
name; `answer_leg_of` goes; `lose_face_legs` settles each row through it. A loss takes the
face's bit whatever the get's end, so the face that takes the place next is owed nothing of it.
Measured on the twin against `d3c4da5d23`, with G1b under it: -722 B. Its measure without G1b
under it is the revert's (`ad744736f7`) read with it.

**G3 (`9e42a21a3b`, `6705ff405b`, `26f0d3aec7`, `9fec812107`).** Two steps:
- *The table's walk.* `SessionTables::next_get(cursor, GetPick)` reads the ended gets
  (`GetPick::Ended`) and an asker's or every get (`GetPick::Of`) by one body, and reads no row
  while no ended get is owed. `time_out_gets(now)` times the due gets out and sets the due time
  to the earliest deadline of a get that still stands in one walk; `next_expired_get`,
  `settle_get_due`, `next_ended_get` and `next_get_of` go.
- *The engine's walk.* `Session::retire_gets_by` ends every walk: `GetsEnder::Ended` hands out
  the ended gets (what each held, one reply a hold, then its timeout) by the body that cancels an
  owner's gets, a token's one get and the close's. The next get is found in the hold that ended
  the one before (`next_get_to_end`, out of line), so no walk takes the session once more only to
  find none; a cancellation of one get takes the session once instead of twice. The room a held
  reply is copied into lies in `hand_held_of`'s own frame, which a cancellation and the close never
  take. `hand_out_ended_gets`, `cancel_next_get` and `ending_gets` go; the cancellation's hold is
  `unreleased`, which reaches the same session `live` and then `unreleased` did, in one take.
Measured on the twin against `1851639c68`: -1,180 B.

| step | test | red if |
|---|---|---|
| G2 | `a_faces_loss_takes_its_bit_from_an_ended_get_and_ends_no_get_another_face_owes` | `Lost` keeps an ended get's bit, or ends a get another face owes |
| G3 | `after_the_gets_time_out_the_due_time_is_the_earliest_standing_deadline` | the walk reads the deadline of a get no longer standing |
| G3 | `a_cancellation_takes_the_session_once_for_each_get_it_ends` (red on `6705ff405b`: 2 takes for 1) | the walk takes the session again after its last get |

The policy of what a get held at its deadline stays pinned end to end by
`wz-capi-pico`'s `a_latest_get_its_deadline_ends_hands_what_it_held_as_the_policy_says`.

## 9. The row begun once, and the groups counted where they are written

Row A4 of `docs/design/api-one-body-per-job.md` as it stood after G3: `hold_leg` began the row
with the first leg and held each leg after it, the plan hold counted every group's members, and the
group's write counted them again. Section 8 kept the first count, as a Final of another leg could
end the get before its groups were asked.

**The structure.** Each row is the deletion of a walk or of a hold:

| what | before | now |
|---|---|---|
| the row | `hold_leg` per leg, its answer one of `LegHeld`'s kinds, the row begun by whichever leg came first | `Session::begin_issue`, once, in the first hold; a leg is `SessionTables::owe_leg` alone |
| the groups | walked and counted in the first hold, counted again in the write's | counted once, in the hold that writes to them |
| what holds the get until then | the groups' Finals | one leg of the issue's own, `registry::ISSUE_PLACE`: the last place of the get's column |
| the end of the issue | a take-back hold, a hold for each group, and the end read in each | one loop: each round takes back the legs no link took, asks one group, and the last reads the end (`Session::settle_issue`) |
| the request | a build of face places took a plan's slot for it, copied its entry, gave each face a ticket and told every face what it was owed under the take; a build of the send lock held that lock and walked the faces for what they were owed around the decision | decided under the session's lock alone (`Session::decided`) and written after it to each face, which is told what it is owed ahead of it, as a put's leg is (`Session::own_after_take`) |
| the links | `next_face_on` for each face and once more past the last, each wire found again | one walk, `FaceWires::up_wires_on`, the body that reads a put's faces; `next_face_on`, `FaceWires::up_wire`, `TransportState::next_up_face` and `next_group_to_ask` go |

**What the mark costs.** One place of the column: `LEG_FACES` counts it, so the column takes one
bit more and no row a word more while the places fit the word they filled. It is owed where the
session joined a group the get may reach, and let go of in the last round. A get of links alone
owes it never and takes no hold for it.

**What stays.** A member that joined between the first hold and the write is owed its Final, and one
that left is not, as both are read in the hold that writes. A link's leg is one Final whatever the
link, so it was never counted twice; it is still owed before the request leaves, as its answer can
come before the writer takes the session again.

| test | red if |
|---|---|
| `a_get_of_the_group_handed_out_between_its_issues_holds_is_answered_by_the_member` | the issue's own leg is not owed: the row owes nothing and is retired before its group is asked |
| `a_get_of_the_group_a_member_joins_before_its_write_is_owed_the_joined_members_final` | the members are counted in the first hold |
| `a_get_of_the_group_a_member_leaves_before_its_write_ends_with_the_members_left` | the members are counted in the first hold |
| `a_get_of_two_faces_finds_both_in_one_walk` | the faces are walked again for each face after the first |
| `a_get_takes_no_slot_of_the_plans` | the request is decided through a plan |
| `a_get_sent_while_no_face_is_owed_walks_no_face` | the decision walks the faces for what they are owed |
| `a_gets_leg_to_a_face_that_went_before_its_write_is_taken_back_by_place` | the write waits for a held face's place before it goes to a free one |
| `a_get_cancelled_between_its_links_and_its_groups_asks_no_group` | a round asks a group for a get that no longer stands |

**The targets.** Bytes, absolute: `get_on` 5,600, the DLL image (`pdef`) 472,400 and the API image
(`api`) 579,400. Instructions, of one get at 8 B (both threads), in the two builds a get is
read in:

| build | W before this section | W at `88889e5ef4` | target (P) | to close |
|---|---:|---:|---:|---:|
| the default build | 15,134 | 14,077 | 11,841 | 2,236 |
| the release profile of the package | 17,810 | 16,866 | 11,837 | 5,029 |

Bytes at `88889e5ef4`, against `71ca538fb1`: `pdef` 468,323 (-3,612), `api` 575,186 (-3,356),
the shipped profile -1,740 and the image without a heap 0, with no RAM moved in any: both image
targets are met. `get_on` reads 8,180 in `pdef` and 7,991 in `api`, where it now holds what
`hold_leg`, the groups' round and the settling were bodies for: 2,580 over its target, which is
this row's next step.

**What the package's build alone pays.** Of the 2,789 instructions between the two builds' gets,
by the functions the two profiles name; the rest is in functions under the profiles' first lines:

| order | where | package | default | only there because of | to read |
|---|---|---:|---:|---|---|
| 1 | the read's turn: `lead_read`, `step_lent` and the seat, against `pump` | 1,062 | 477 | `concurrent-reads`: a pass claims the face, stands up, turns it and gives its row back | what a pass of one face with no read waiting need not write |
| 2 | a frame's head: `dispatch_datagram`, `admit_head_in_place`, `frame_in_place` | 586 | 286 | `reassembly-router`: the rejoining stage is chosen at each frame | the stage chosen by a fragment alone |
| 3 | the frame's records: `walk_lent` and its record closure | 512 | 260 | `push-runs`: the walk that knows Pushes by their bytes | a frame that opens with no Push walked by the plain body |
| 4 | a row found: `SpanCols::place` and `find`, against `find_row` | 386 | 135 | tables in the region its caller lends | the get's row found once a message |
| 5 | a reply held: `RunRef::copy_into` and the hand, against `lend_whole` | 329 | 90 | `advanced-source-retention`: a reply's bytes may lie along a chain | a part in one slice copied by the plain copy, an empty one not asked |
| 6 | the socket's batch: `StreamFlow::receive` | 649 | 441 | `app-transport` (`OneOf`) and `handshake-sieve` | the sieve asked by a link still opening |

Each layer's target is what zenoh-pico pays there (`docs/design/op-cost-declare-get-open.md` 15.1).
The W column is that section's reading by layer, 14,584 in all; the two builds above are not read by
layer. The last column is what a step is estimated to take off, so the layers' targets, and not the
estimates, are what the operation is held to:

| layer | W, last by layer | target (P) | what closes it | estimate |
|---|---:|---:|---|---:|
| the door | 745 | 172 | the request written once where the engine reads it (step 12) | -300 |
| the issue around the send | 2,058 | 1,339 | this section | to be read at its tip |
| the request's send | 2,619 | 2,148 | the send path (steps 8 and 9) | -450 a frame, -300 |
| the read's socket, frame walk and turn | 2,858 | 2,467 | the link's due a kept word (step 14) | -150 |
| the decode of the reply and the Final | 1,849 | 1,599 | the response's own chain hook (step 15) | -150 |
| the reply and the Final handed | 3,728 | 3,400 | the Final ends and hands in one hold (step 13) | -250 |
| K2, in the two layers above and the read | | 0 | the clock of a record and of a frame's head handed down from the read's own | -148 |
| **an operation** | **14,584** | **11,836** | | |

The layers sum to W 13,857 and P 11,125; the rest of each operation (W 727, P 711) is in none of
them. K2 is the receive side's own step and is not part of
this section.

## 10. The query paired with zenoh-pico's, work by work

Read on 2026-12-20 at `f6f971d20c` (three queued items merged), the several-thread form, profile
`host-peer-admin`, one get of 8 B between two peers: the asking side 12,188.8 instructions against
10,368.9 (+1,820), the answering side 10,606.0 against 8,872.4 (+1,734). No code changes with it.

**How the rows are made.** A row is a body with everything it calls, less the bodies another row names,
so the rows of a side add up to its line. The calls are those of the raw profiles of main at
`86d4150f2f`; the totals of `f6f971d20c` are laid over them (wz's sends -78 and -153, its turn +8 a
side, `read_request` +12; zenoh-pico's allocator -27 and -4). The paced loop (155.0) is in the
program's row on both arms of the asking side. An instruction count in the text under the tables is the
raw profile's. A lane is the one that holds the work today; **none** is work no lane holds.

### 10.1 The asking side, an operation

| work | zenoh-pico | Ir | wz | Ir | over | lane |
|---|---|---:|---|---:|---:|---|
| program (send pacing, the callback that ends the operation) | `op_get`, `on_reply_final` | 821 | the same | 834 | +13 | none: the probe |
| the get's door | `z_get`, `z_get_with_parameters_substr`, `z_get_options_default` | 178 | `order_get`, `stated_by`, `write_defaults`, `z_get` | 520 | +342 | **none** |
| the query made and registered | `_z_query` without its send: `_z_unsafe_register_pending_query`, `_z_n_msg_make_query`, `_z_string_copy` | 1,207 | `issue_order` without its send: `take_span_slot`, `KeySpace::kept`, `faces_reached`, `settle_leg` | 1,275 | +68 | **none**; `faces_reached` (167) session |
| the Request sent | `_z_send_n_msg` | 1,859 | `send_by_passes`, `push_within`, `RequestWriter::write_layout` | 2,406 | +547 | send |
| the turn and the wait | `_zp_unicast_read_task_fn`, `_z_socket_wait_readable`, `_z_executor_spin` | 853 | `pump`, `row_turn`, `seat_wait`, `wait_rows`, `poll_on` | 1,087 | +234 | drive |
| two reads of the socket, two Frames walked | `_z_unicast_process_messages` without its messages | 1,335 | `StreamFlow::receive`, `walk_lent`, `walk_read`, `take_held` | 1,445 | +110 | link |
| the Response read | `_z_network_message_decode` | 1,230 | `lend_view::<ResponseRead>`, `read_response`, `walk_chain_with`, `ChainAdmit::admit` | 1,741 | +511 | **none** |
| the Final read | `_z_response_final_decode` | 96 | `lend_view::<ResponseFinalView>` | 269 | +173 | **none** |
| the get matched, the reply's key made | `_z_handle_network_message`, `_z_trigger_query_reply_partial` | 376 | `hand_reply`, `decode_responder_ext_body`, `PublicationBody::lent` | 485 | +109 | **none** |
| the reply kept until the Final | `_z_trigger_query_reply_partial_inner` | 1,159 | `admit_to`, `HeldReply::keep` | 490 | -669 | **none** |
| the Final counted, the reply handed, the row removed | `_z_trigger_reply_final` | 1,410 | `end_held`, `retire_gets_by`, `take_get`, `next_to_end`, `call_pinned`, `marshal_reply` | 1,792 | +382 | **none** |
| unknown | | 0 | | 0 | 0 | |
| **the line** | | **10,524** | | **12,344** | **+1,820** | |

### 10.2 The answering side, a query

| work | zenoh-pico | Ir | wz | Ir | over | lane |
|---|---|---:|---|---:|---:|---|
| the turn and the wait | `_zp_unicast_read_task_fn`, `_z_socket_wait_readable`, `_z_executor_spin` | 819 | `pump`, `row_turn`, `seat_wait`, `wait_rows`, `poll_on` | 1,237 | +418 | drive |
| one read of the socket, one Frame walked | `_z_unicast_process_messages` without its message | 486 | `StreamFlow::receive`, `walk_lent`, `walk_read`, `take_held` | 787 | +301 | link |
| the Request read | `_z_network_message_decode` | 792 | `lend_view::<RequestRead>`, `read_request`, `walk_chain_with`, `ChainAdmit::admit`, `QueryView::read_with` | 1,496 | +704 | **none** |
| the queryable matched, the query made, called and let go | `_z_trigger_queryables`, `_z_queryable_cache_data_clear`, `_z_rc_decrease_strong` | 2,044 | `DirectSink::request`, `pin_request`, `pin_walk`, `run_peer_queryable`, `call_pinned` | 1,573 | -471 | **none** |
| program | `on_query` | 35 | the same | 40 | +5 | none: the probe |
| the reply's payload made | `z_bytes_copy_from_buf` | 497 | `Block::with_room`, `slice_from` | 368 | -129 | **none** |
| the reply's door and its bookkeeping (776 with the key's alias and the options' defaults, section 11) | `z_query_reply`, `_z_send_reply` | 752 | `send_reply` 579, `reply_query` with `write_at_query_place` 556 | 1,135 | +383 | **none** |
| the reply and the Final sent | `_z_send_n_msg`, twice | 3,147 | `Answer::send_to`, twice: `dispatch_reply_parts`, `push_within` | 3,842 | +695 | send |
| the Final's bookkeeping, the query dropped | `_z_query_clear` without its send | 395 | `end_answer` with `write_at_query_place` | 327 | -68 | **none** |
| unknown | | -5 | | 0 | +5 | |
| **a query past the first 400** | | **8,962** | | **10,805** | **+1,843** | |
| the first 400 queries, some read several at a time, and the idle run taken off | | -90 | | -199 | -109 | |
| **the line** | | **8,872** | | **10,606** | **+1,734** | |

### 10.3 What the tables say

| | asking | answering |
|---|---:|---:|
| the sends (send lane) | +547 | +695 |
| the turn and the wait (drive lane) | +234 | +418 |
| the socket and the Frame (link lane) | +110 | +301 |
| the messages read (no lane) | +684 | +704 |
| the rest no lane holds | +232 | -285 |
| the program, what is unknown, the first 400 queries | +13 | -99 |
| **the line** | **+1,820** | **+1,734** |

- **The send is a part of the gap.** A put reads 2,081 against 2,072 because its head is prebuilt: its
  encoding is 164 against 524. Outside the encoding a message costs wz about 1,100 and zenoh-pico about
  850, in a put, a Request and a reply alike, and a Request and a reply have no prebuilt head to pay for
  it. A Request pays 307 more in the passes over the faces (`send_by_passes` 236, its closure 71), and
  the reply and the Final 451 in preparing the writer before the first byte is written.
- **The messages read are the largest share no lane holds.** The walk of the extension chain is 930
  against `_z_msg_ext_decode_iter`'s 502 on the asking side (+428) and 698 against 323 on the answering
  side (+375), two entries a message on both sides.
- **A reply's life is not a loss.** Matched, kept, counted and handed, it costs 2,767 against 2,945: what
  its end costs over zenoh-pico (+382) is less than what its keep saves (-669). Section 9 stands.
- **The get's door** (+342) has one body already (`order_get`, 268 of its own). **The reply's door**
  (+383) has two, `send_reply` and `Session::reply_query`, and is the next to read.

### 10.4 The wz functions with no pair

Their instructions are in the rows above and are not to be added. Own instructions alone, calls left out.

| what they do | asking | answering |
|---|---|---|
| the reader's seat taken and given back | `seat_wait` 289 | `seat_wait` 362 |
| the passes over the faces around a send | `send_by_passes` 236 and its closure 71 | `told_owes` 26, `let_go_called` 22, `taken_called` 12, `group_at` 16 |
| the legs of a get as bits | `settle_leg` 149, `count_bits` 36, `first_bit_from` 30, `set_bit` 13 | |
| a link's own times and held bytes | `take_held` 110, `due_ms` 49 | `take_held` 55 |
| a delivery counted, a callback entered | `Deliveries::enter` and `leave` 69, `InCallback` 45 | `InCallback` 45 |
| a key's facts read | | `KeyFacts::of` 45 at the match, 45 at the reply |
| a key's text checked to be UTF-8 | `from_utf8` 58 | `from_utf8` 58 |
| the chain's rule and the hook beside its walk | `RuleScan` 34, `ChainAdmission::show` 34 | `RuleScan` 39, `ChainAdmission::show` 34 |
| an identity's rank found by counting bits in software | 54, in `ChainAdmit::admit` | in `ChainAdmit::admit`, not read apart |
| the body of an extension read a second time | `decode_responder_ext_body` 40, the ZInt it reads 25 | |

### 10.5 The one structure: an extension entry judged and read once, in the arm of its identity

**What zenoh-pico does.** `_z_msg_ext_decode_iter` reads an entry and hands it to the message's one
function, which switches on the identity and in that arm reads the body into the message or refuses
(`vendor/zenoh-pico/src/protocol/codec/network.c` @
`z_result_t _z_response_decode_extension(_z_msg_ext_t *extension, void *ctx) {`). One read of the
identity, one of the body. Its same work is 2,803 B in the whole image
(`docs/size/steps/codec-parity.md`, the paragraph on zenoh-pico's same work).

**What wz does.** The identity is looked up in a table of bits, its rank counted, its repeat and its flag
judged; the body's reader is searched by the identity and reads the body to judge it; the entry is shown to a
hook, moved into the slot of its rank, and its body is read again from there by the delivery.

**What goes.** Bytes are the symbols of main at `c83f2b1a01`, the same on api and pdef.

| body | B |
|---|---:|
| `ChainAdmit::admit`: the judgement apart from the read | 1,695 |
| `walk_chain_with`, two instances: one walk stays | 1,833 |
| `chain::read_body`, four instances: the read that only judges | 306 |
| `RuleScan::next`, `after`, `close` | 169 |
| `ChainAdmission::show`, `admitted`, `refuse` | 224 |
| `decode_source_info_payload`, `decode_responder_ext_body`: the second read | 474 |
| **together** | **4,701** |

The arms that replace them are not in this sum. Estimates, none measured: at zenoh-pico's cost the walk gives
back 428 and 375 instructions, and the second read of the responder 65 more on the asking side; at its
bytes, 1,900 B.

**No new design comes with it.** It is `codec-rx-C2` and `C2W` of the register, with the body handed over by
the codec. All of these bodies but 698 B are the codec runtime's, so it is taken in SCE and reaches wz by the
pin; wz then deletes its 698 B. Two things the first try showed must hold:

- **One walk for every chain of an entry codec.** The pin that handed the bodies over made one walk a chain, 15
  in the api image, and grew it by 14,128 B. The arms have to be a choice of one type by the identity's number,
  since a function handed to the walk, as zenoh-pico does it, is a pointer the stack bound does not follow.
- **The second readers go with it.** While the delivery reads the body from the slot, the work is added and not
  moved. The owned paths, which no hook reaches, read the same two bodies and have to read by the codec first.

Until then no wz step here takes the chain's share. What is left of the messages read once the chain is taken
out (+256 asking, +329 answering) is the view filled, lent and checked: `lend_view` and `read_response` or
`read_request`, which `docs/size/steps/codec-one-form.md` section 3 (R1) already deletes.

## 11. The reply's door, line by line

One reply, host-peer-admin, several threads, main at `86d4150f2f`, instructions a query, the send left out.
zenoh-pico's side is 776, not the 752 of section 10.2: the alias of the key (16) and the options' defaults (8)
were not counted there. wz's is 1,135, so the door is **+359**.

| work | zenoh-pico | Ir | wz | Ir | diff |
|---|---|---:|---|---:|---:|
| the arguments read, the reply described | `z_query_reply` 63, `_z_send_reply` 90, `_z_n_msg_make_reply_ok_put` 63, the key's alias 16, options 8 | 240 | `send_reply` 212, `Session::reply_query` 178, `SendParts::of` 36, `take_moved_bytes` 30, three small ones 21 | 477 | +237 |
| the link's place, its locks | none here: 152 in `_z_send_n_msg` | 0 | `write_at_query_place` 270 | 270 | +270 |
| the key admitted | `_z_keyexpr_intersects` | 47 | `admit_reply` 53, `KeyFacts::of` 45 | 98 | +51 |
| the query's row found | a pointer | 0 | the plane's lock and unlock | 10 | +10 |
| the session reached | `_z_session_weak_upgrade_if_open` 72, the count given back 17 | 89 | `ReachEngine::reach` 54, given back 12 | 66 | -23 |
| what was moved in, freed | `z_bytes_drop`, two | 400 | `Block::drop` | 214 | -186 |
| **together** | | **776** | | **1,135** | **+359** |

zenoh-pico takes its two locks inside the send, 152 for one message. Set beside wz's place and locks, the door
is +207 and the send of section 10 is 152 the more.

### 11.1 Why wz does what zenoh-pico does not

| work only wz does | why |
|---|---|
| the session's lock under the send lock | policy: the place is checked under the session's lock, the link's room waited for without it, so a full link holds no reader of another |
| `answer_wire`, the link's generation compared | a place is used again by another link; a reply to the link that left is dropped and counted (`note_stale`) |
| the query's row found by generation and id, then marked by `raise` | a query kept past its callback is answered from any thread, with no pointer into the session |
| `raised`, the hold on the link's replies | the replies of a call and its Final leave in one send |
| `fits` | the bound `MAX_REPLY_PAYLOAD_BYTES`; zenoh-pico has none |
| `group_at` and the group's closure | a query that came over a group is answered on it; zenoh-pico has one transport |
| `SendingOn` | a droppable put reads which send holds the lock |
| the branch to the session's own get | local delivery; zenoh-pico has the same branch |

### 11.2 The same thing done in two layers

- **The key's facts**, read at the match and again at each reply. They serve one question, whether a key
  intersects itself. zenoh-pico does not ask it: two equal texts intersect
  (`vendor/zenoh-pico/src/session/keyexpr.c` @ `bool _z_keyexpr_intersects(`).
- **The reply's record**, written four times: `QueryAnswer`, then `AnswerOf` beside `query::Answer`, then
  `ReplyParts`, then the writer. zenoh-pico writes one `_z_zenoh_message_t`.
- **The session closed**, asked four times: the handle's mark, `reply_query`, and `live_held` before and
  after the lock. They are not one check: an ended session is still reached by its handle, and only the mark
  gives `_Z_ERR_SESSION_CLOSED`. Together they are a few instructions.

### 11.3 The body that stays and the bodies that go

`Session::reply_query` stays. It has three callers in the api image: the C door, the admin space, and the
responder a handler writes into. `send_reply` stays as the C door of the three kinds.

Bytes are main at `c83f2b1a01`, nostd / pdef / api. Nostd links no query. A body with no symbol is compiled into its
caller, and its bytes are inside that one's.

| body that goes | nostd | pdef | api |
|---|---:|---:|---:|
| `KeyFacts::intersects_itself`, the facts each responder kept | - | in `admit_reply` 148 | in `admit_reply` 148 |
| `query::Answer`, `ReplyTo` and its `StagesReplies` | - | in `send_reply` 3,136 | in `reply_query` 1,386 |
| `Route::reply`, `QueryMarshal::reply`, `QueryMarshal::session_closed` | - | in `send_reply` 3,136 | in `send_reply` 1,591 |
| `QueryResponder::over`, `of_facts`: `borrowing` is their one body | - | no symbol | no symbol |

### 11.4 The probe: the whole list gone at once

Branch `probe-reply-door-1220`, `816bf76c20`: 77 lines added, 218 gone. Measured against `c83f2b1a01`:

| image | flash | RAM | symbols |
|---|---:|---:|---|
| nostd | 0 | 0 | |
| pdef | -288 | 0 | `send_reply` -245, `admit_reply` -48 |
| api | -96 | 0 | `admit_reply` -48, `reply_query` -43, `send_reply` +5 |

Instructions were not measured, and the verdict does not wait for them. What the list can give back is at most
`KeyFacts::of` 45 and the 34 of `admit_reply` beside its comparison, 79 together; half of the +359 is 180,
and half of the +207 is 104. **The probe stops here**, below half.

**Not to be repeated.** The branch does not land: deleting the bodies of 11.3 is worth 79 instructions, 288 B on
pdef and 96 on api at most, and no smaller part of the list is worth its own step. What is left of the
door is in 11.5; its locks are `docs/size/steps/session-holds.md`.

The four records are three now, and the compiler had already folded the one that went, which is why its lines are gone
and the image hardly moves. Compiling `reply_query` into its callers, to fold the next one, made three copies
of it: +1,240 B on api.

### 11.5 What holds the rest

- **The place and its locks, 270 beside 152.** Of it 58 is letting the session's lock go (`LiveCore::drop`,
  a `CoreGuard::drop` of 43 in it) and 38 is taking the two. It is the hold every send takes, not the reply's.
- **The record between the door and the writer, about 60 in `reply_query`** (its lines that read
  `QueryAnswer` and write `ReplyParts`; an estimate). One record from the door to the writer deletes
  `QueryAnswer`, `ReplyFrom` and `AnswerOf`, and changes `SessionApi::reply_query` for its three
  engines. `ReplyParts` cannot say two things the answer says: the query's own QoS is wanted, and the
  responder's clock is to stamp it. Both have to be settled before the door writes it.

Both with the probe are at most some 140 of the 359 before anything is taken from the locks.
