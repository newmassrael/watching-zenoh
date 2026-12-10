# The API twin's peer and multi-thread features, body by body (twin-driver)

Status: a reading and a design, 2026-11-28, on integration m `cd4e64b41a`, with steps W1, W2,
W3, W5, R3b-1, R3b-2, S1, W4a, R3b-1z and W4g landed beside it, R3b-2 narrowed by R3b-2n and S1 repaired
by S1r after main's measure (section 6), W4's count priced and not written (section 8.3), and the
structure's steps read by line and designed (section 8).
Nothing here was built, run or measured by this lane: every current
figure is a reading named in section 1 or 8, every expected figure an estimate that says its basis. It
extends `docs/size/readings/twin-areas.md` (which read the twin's driver area by job on an older tree),
`docs/size/steps/peer-proportion.md`, `docs/size/steps/peer-rows.md` and `arch-l0-driver.md`, and changes none of them. The
lane's subject, as the main session scoped it: what `peer` and `multi-thread` add to the API twin
(`pico-api-coop-nostd`), every area of both; `multicast-transport` and `advanced` are other
lanes' (the group as a face of the one session, and the advanced plane).

## 1. Readings

| what | source | how read |
|---|---|---|
| each feature's bytes by area | main's per-feature report of `pico-api-coop-nostd` on `cd4e64b41a` (`size_ledger_gate.py --per-feature`) | each step's `wz_added`, `pico_added` and `excess` |
| each feature's bodies | the chain's kept libraries of the same run (`shipped/pico-client-coop-nostd+N` under the cost gate's target: `+3` scout, `+4` peer, `+11` connectivity, `+12` multi-thread) | `nm -S --defined-only -C` of each, a body's name folded over its generic arguments, the step's library less the one before it: whole bodies, every area |
| a body's split by area | main's explain report of the twin on the same tree (driver 90,735 against 26,087) | the body's bytes in each area's `symbols` |
| a body by line | the twin's unstripped library of the same run (`capability-cost/pico-api-coop-nostd`) | `objdump -d` of the body, `addr2line -i` of each instruction, its bytes to the innermost frame outside the Rust library, as the ledger places an inlined line |

A body that moves between steps (inlined into a caller in one, out of line in the next) shows as a
loss beside a gain; section 3 and 4 name each such pair and read the pair, not either half.

## 2. What the two features add

Bytes the step adds on each side, and the excess (wz less zenoh-pico):

| area | `peer` wz | zenoh-pico | excess | `multi-thread` wz | zenoh-pico | excess |
|---|---:|---:|---:|---:|---:|---:|
| sessions | 21,303 | 149 | 21,154 | 19,622 | 3,010 | 16,612 |
| driver | 15,480 | 507 | 14,973 | 12,222 | 4,404 | 7,818 |
| transport | 2,169 | 2,912 | -743 | 3,114 | 1,449 | 1,665 |
| language | 2,520 | 224 | 2,296 | 2,307 | 1,507 | 800 |
| codec | 1,088 | 0 | 1,088 | -36 | 7 | -43 |
| doors | 331 | 0 | 331 | 1,270 | 753 | 517 |
| keyexpr | -39 | 0 | -39 | -6 | 5 | -11 |
| **total** | **42,852** | **3,792** | **39,060** | **38,493** | **11,135** | **27,358** |

## 3. `peer`, by job

Whole-body growth from `+3` to `+4` (every area), with the twin's split of the same body where it
says more (se sessions, dr driver):

| job | bodies, B | kind | whose |
|---|---|---|---|
| P1 the read over the faces a listener accepts | `read_direct` +3,707 (in the twin it lies in the read task's body and in `zext_session_step`, section 4), `face_turn` +2,321 (twin se 3,276, dr 884), `drive_link` +1,903 (se 5,054, dr 2,104), `wait_for_slots` 1,682 (se 1,461, dr 324), `wait_on_faces` +1,003 | **work**: a listener's read tries every row around its wait where the dial role keeps one slot (`read_faces`' two arms), and a put waits for a link's outbound slot (`tx-probe`, C1); **shape** in part: the wait for a slot is written twice (W3) | this lane: W3 |
| P2 the listener and the accept | `accept_links` (twin se 1,614, dr 1,596), `IpListener::accept` 668, `PosixTcpListener::accept` 400, `net::poll_on` 350, `LendInto::on` 654, `IpLink::waits_for_buffer` 392, `tx_slot_spare` 302, `TxLender::acquire` 336, `place_link_session` +429 | **work** of the accepting end; zenoh-pico's peer adds 507 B to its driver area in all; the line reading of `accept_links` is the next reading this lane asks for before a step is priced | this lane: W4, read first |
| P3 each face's session and tables, lent from the peer pools | `lend_session` +2,106, `PeerPools::lent` 1,427, `assemble` +1,149, `lend_set` 1,082, `DirectFaces::lent_in` 847, `FaceTables::give_back` 547, `push_unpeered` 488, `PeerTables::init_in` 451, `Core::remove_face` 429, `Registry::add_face` 338, `row_pool`'s `detach`, `reserve`, `retain`, `find_id`, `take`, `next_raw`, `find` 1,617 | **contract** (each face a session of its own, `docs/size/steps/peer-proportion.md` section 6) in a **form** the face rows replace | `docs/size/steps/peer-rows.md` (its R steps) |
| P4 the remote tables lent, not laid in the region | `dispatch_iteration_event_with_local` +1,990 against -1,182, `undeclare_entity` +1,907 against -1,907, `apply_undeclared` +857 against -529, `resolve_parts` and `own_append` +862 against -726 | **moved**: the same walks over the peer pools' `Lent` storage in place of the region's; net +1,272, the lent form's walk the larger | `docs/size/steps/peer-rows.md` |
| P5 link admission and the dial role standing by | `LinkSupervisor::node_is_held` 1,004 (dr 481), `read_node` 611 (dr 440), `owing_waits` 227 | **work** of `link-admission` (C23, C24): a switch's | `contract-switches.md` |
| P6 the accepting handshake | `encode_init_into` 774 against `write_init` -536, `send_open_lent` 488 | **work**: the InitAck and the acceptor's Open | none |

## 4. `multi-thread`, by job

Whole-body growth from `+11` to `+12`:

| job | bodies, B | kind | whose |
|---|---|---|---|
| M1 the read task | `run_body` of the read task +6,405 against `read_direct` -6,646 | **moved**: the read's body is the task's | none |
| M2 the faces' walk twice | `read_faces::<TASK>` made for each reader: the read task's (`true`, in its body) and a program's step (`false`): `zext_session_step` 2,288, of which about 1,750 the walk (`read_faces` 412, `faces_due_us` 366, `read_ends` 247, `wait_or_await_group` 117, the walk's closures and the slots' takes); the task's copy holds the same lines (`read_faces` 555, `faces_due_us` 422, `read_ends` 247, `wait_or_await_group` 144) | **shape**: one walk, two copies, which differ in two branches (a held slot waited behind, the quiet read after a turn) | this lane: **W1** |
| M3 bodies out of line because their caller is made twice | `accept_links` 3,349, `step_pump` 1,300, `run_due_tickers` 1,265, `DirectSlot::tell_facts` 942 | **moved**: inlined into the one walk without `threads`, called from both walks with it | falls with W1 or stays a call |
| M4 a publish's legs, one send place a face | `put_on_links::{closure#1}` 4,142 (a face's leg, `put_leg` with `decide_put` inlined), `publish_alone` 1,369, `send_leg_alone` 1,001, `LinkLeg::send_to` 602, `DirectSlot::pay_site` 470, `try_leg` 466, `tx_slot_claimable` 415, `empty_site` 385, `send_through` 379, `hold_faces` 337, `DirectSlot::let_go` 223, against `put_on_links` -2,285 | **contract** of the threaded form (`face-send-places`: a put holds one face's send place at a time, a blocking put waits with that place alone held, `docs/size/steps/peer-rows.md` section 8.3); **shape** in part: `decide_put` is inlined whole into each leg (`#[inline(always)]`, the put path's instructions), four legs in the twin | the groups' legs (`put_plain_groups_leg` 1,446, `publish_to_groups_on` 1,400, `publish_to_groups` 234) go with the group made a face of the session (the twin-sessions lane); the faces' legs' wait is W3 |
| M5 a release waited for, a body a kind | `wait_until_let_go` 326 three times (a subscriber's, a liveliness subscriber's, a queryable's; a get's is inlined into its caller) | **shape**: one wait over a generic table probe and a generic `settled` that is always the same call | this lane: **W2** |
| M6 the threaded form's own work | `PosixWaits::wait_ready` 265 and `wake` 131, `lent_head::<Atomic>` 132, `SiteSend::drop` 178, `FacesMark`'s drop 145, `z_condvar_init` 116, `zp_read_task_is_running` and `zp_lease_task_is_running` 145 each | **work**: zenoh-pico's `multi-thread` adds 4,404 to its driver area (its tasks, mutexes and condition variables) | none |

## 5. Steps

Estimates are the twin's bytes; "receive" is the instruction count a delivered message costs on
`pico-client-coop-nostd` (`docs/size/win-budget/ir-receive.md`), which builds neither `threads` nor
`listen`.

| step | job | change | estimate, B | receive | state |
|---|---|---|---:|---|---|
| **W1** | M2 | the reader a parameter of the walk: `read_faces(task, most_ms)` with `task` the read task's flag, out of line where `threads` builds both readers (`cfg_attr(feature = "threads", inline(never))`); without `threads` one reader calls it, as before | -1,200 to -1,800 (sessions about -1,300, driver about -250: the slots' takes and releases of the second copy) | none: a build without `threads` has one reader and the same body; the twin's read task makes one call more a read, not a message | **landed** (section 6) |
| **W2** | M5 | one wait for a row's release: `wait_until_let_go(&dyn Fn(&CoopTables) -> bool)` inlined (one delivery where no call runs on another thread, the probe then read by nothing), its loop one body out of line (`wait_for_let_go`), the `settled` probe the one call it always was | -300 to -600 (sessions): three bodies of 326 to one, against three probes of a few tens of bytes | none: no undeclaration is on the read | **landed** (section 6) |
| W3 | P1, M4 | one wait for an outbound slot: `wait_for_slots` (a fan-out sent again after each wait) and `wait_alone` (one face's leg sent again with nothing of the session held) one loop over what is sent again, as data (`Again::Fan`, `Again::Alone`): the wait with nothing held, the session taken to read the clock and have the links write what they owe, the send again, the links' waits read for the next pass | -500 to -800: the loop's own lines `wait_alone` repeats inlined in `send_leg_alone` (`owing_waits` 265, `write_owed_now` 95, `fanned` 65, the wait's bound 65, of its 820; section 8.1) | none: the client builds neither `listen` nor `threads` | **landed** (section 6) |
| W4 | P2 | the accept: the face table keeps the count of its handshakes under way, written where a face's phase moves and where a face leaves, where `takes_a_face` counts them by a fold at each accept | about +0: the fold's 215 B against six writers of a face's phase, 30 to 50 B each (section 8.3) | none | priced (section 8.3): not written, as it would not shrink the twin |
| W4a | P2 | the untold departures counted only for a full face table: `full_for_untold` takes the count as a closure, asked once the table is past `max_faces` | about 0: the walk's lines stay, behind the fullness test | none; an accept below `max_faces` walks no face for the count (`connectivity`) | **landed** (section 6) |
| W4g | P2 | the face table's growth on an accept: the free places up to the one an accept reaches join the walk by one `push` each, in place of `Vec::resize_with` over a room the open reserved (`ReservedRows::reach`) | -400 to -650: `resize_with` 360 and `extend_trusted` 353 of `accept_links` (section 8.3), against a loop of a few tens of bytes and, at most, `push`'s growth path if the table did not link it already | none: the client's table is the dial role's alone (`OneRow`) | **landed** (section 6) |
| W5 | M4 | one decision of a put where the legs are sent apart: `decide_put` out of line under `wz_face_places`, inlined whole elsewhere | -2,000 to -2,500: four copies, 3,493 B in all, to one of about 950 and four calls (section 8.1) | none: a build without `wz_face_places` inlines it as before | **landed** (section 6) |
| S1 | M4 | the put decided once, each face's leg the send alone: one take of the session decides the put, names its leg and marks the faces that are up in a column of the face table; each of those faces is then sent the leg with its own send place held and nothing of the session; the groups' leg stays its own | -3,000 to -4,000 beyond W3 and W5 (section 8.1) | none on the receive; a put of a session of n faces takes the session once, not n times | **landed** (section 6) |
| R3b-1 | P3 | a pooled table's head names its first row by the row's index plus one, `NO_ROW` (zero) for none, so a pooled table of no rows is zero bytes: the premise of a set made as its zero bytes | about 0 (+0 to +30: a wrapping add or sub at four out-of-line bodies of `RawRows`, one copy each) | none on the client, whose one face keeps no shared pool; one `sub` a lookup by id in a pooled table elsewhere | **landed** (section 6) |
| R3b-1z | P3 | a set is its zero bytes: the peer's tables of the lent policy `ZeroEmpty` (`ZeroTables`), a lent set made by its row written zero and its rows lent | -450 to -550: `PeerTables::init_in`, 539 B (section 8.2), out for one call of `memset`; `write_unpeered` and `push_unpeered` stay (the gets, the key arena) | none: the open alone | **landed** (section 6) |
| R3b-2 | P3 | the sets let go of by `FaceTables::give_back` over each where faces beside the dial role's come and go and the arena holds their rows (the lent form, R3b-2n), their drop glue gone; dropped, as before, on use and in a build of the dial role's face alone | -400 to -700 in the twin (section 8.2) | none | **landed** (section 6) |

What is left, and why: P3 is read by line in section 8.2 (a set's life, R3b-1 and R3b-2; the
relations' operations, the work of shared rows without a heap) and P4 stays `docs/size/steps/peer-rows.md`'s
R3b; P5 is a switch's (`link-admission`); M4's contract part is the threaded form's, its shape
W5 and S1 (section 8.1), and its groups' legs the group's; M6 is the work zenoh-pico's
`multi-thread` does too.

## 6. Steps as landed

| step | commit | what it did | what its tests hold |
|---|---|---|---|
| W1 | `e4c75fa416` | `CoopEngine::read_faces` (`crates/wz-capi-coop/src/engine/direct.rs`) takes its reader as a parameter (`task`), not as a const generic, and `held_elsewhere` with it; `#[cfg_attr(feature = "threads", inline(never))]` makes it one body where the read task (`read_on_task`) and a program's read (`read_direct`, the step's and `zp_read`'s) both call it. A build without `threads` has one caller and the attribute is off there, so its walk is inlined as before | no branch is new: the two branches the reader decides are held as they were. `tests::direct_receive::a_read_from_a_callback_reads_nothing` and `a_read_from_a_callback_of_the_sessions_own_put_reads_nothing` (a program's read, inside a callback and from the session's own put, reads nothing, as before); `tests::step::a_session_without_its_read_task_round_trips_by_its_steps_alone` and `a_step_is_refused_while_the_read_task_runs` (a program's step); `tests::listen_host::the_read_tasks_stop_ends_a_quiet_read_within_one_wait_bound` (the read task's quiet read after a turn: red if `read_on_task` passed `false`, as no quiet read would be entered); `tests::a_put_another_thread_makes_inside_a_read_tasks_callback_is_sent_and_both_return` |
| W2 | `283e3babb3` | `CoopEngine::wait_until_let_go` (`crates/wz-capi-coop/src/engine.rs`) takes its table probe as `&dyn Fn(&CoopTables) -> bool` and no `settled` probe (every caller passed `self.releases().settled()`, now read in the loop); it is inlined whole, one delivery where every call runs on the caller's thread (the probe then read by nothing, so a build without `threads` links no probe), and its loop is `wait_for_let_go`, one body out of line for the subscriber's, the liveliness subscriber's, the queryable's and the get's release | no branch is new. `tests::local::an_undeclare_on_another_thread_waits_for_the_running_call` (red if the loop returned while the probe still finds the row); `tests::closure_drops::a_queryable_undeclared_while_a_query_owes_it_a_call_is_let_go_of_after_it` and `a_liveliness_subscriber_undeclared_while_a_token_owes_it_a_call_is_let_go_of_after_it` (each kind's probe); `tests::local_query::a_queryable_that_undeclares_itself_inside_an_own_get_is_let_go_of_before_the_get_returns` (the delivering thread returns at once) |
| W5 | `61ca2909e2` | `CoopEngine::decide_put` (`crates/wz-capi-coop/src/engine.rs`) is `#[cfg_attr(wz_face_places, inline(never))]` and `#[cfg_attr(not(wz_face_places), inline(always))]`: one body where each face's leg is sent apart, called by a face's leg (`put_leg`), the take of its own (`decide_alone`) and the groups' two legs (`publish_to_groups_on`, `put_plain_groups_leg`); a build without `wz_face_places` (the client, the zenoh-pico preset's peer) inlines it whole as before | no branch is new, and no test tells a body called from one inlined: these hold the decision's behaviour across the change, and the explain report holds its size. `tests::plain_put`'s `a_put_looks_its_write_filters_row_up_once` (one lookup of the filter's row a put), `a_bare_put_reads_the_send_epoch_once`, `a_put_with_options_asks_its_filter_under_its_own_take`, `the_puts_of_a_publisher_at_one_send_epoch_are_written_from_its_plan`; `tests::group`'s `a_bare_put_through_its_filter_reaches_the_group_the_plain_way` and `a_put_on_an_empty_key_is_refused_on_the_groups_leg` (the groups' legs' decisions) |
| W3 | `6a8fe6d321` | `CoopEngine::wait_for_slots` (`crates/wz-capi-coop/src/engine.rs`) takes what it sends again as data, `Again` (`#[cfg(feature = "listen")]`): `Fan { put, tx }`, the fan-out from the face it stopped at under the session, and `Alone { leg, alone, place }` (`not(wz_round)`), one face's leg over the wire its held place holds; one loop serves both: the wait with nothing held, the session taken (a fan-out marked as the session's holder, as before), the clock read and the links' owed writes made, the send again (a leg alone with the session let go of, and the session taken again for the clock and the links' waits), the links' waits read for the next pass. `wait_alone` is gone, and `send_leg_alone` reads a leg's first wait (the clock and the links' waits under a take of the session) before it hands the leg to the loop, which is where `wait_alone`'s first pass read it. The order of takes, marks, waits and sends is each kind's as before | no branch is new: each arm is the body of the loop it replaces. `tests::tx_pool::a_blocking_publish_waits_for_a_slot_a_slow_link_holds_and_a_droppable_one_does_not` (`threads`, `listen`, `tx-probe`: a blocking put by options, sent alone, finds no slot, waits, counted by `Takes::slot_waits_begun` and `slot_wakes`, and is delivered after; red if the `Alone` arm returned before its send again, or sent again with no wait while a link holds the slot) and `a_droppable_publish_of_one_thread_is_dropped_while_a_slow_link_holds_the_slot` (`threads` off: the `Fan` arm) |

| R3b-1 | `a546b0deb1` | `RawRows` (`crates/wz-session-core/src/row_pool.rs`) keeps a pooled table's first row as its index plus one, `NO_ROW` (zero) while it holds none; `first_row` and `set_first_row` are the one translation, and `NIL`, the chain's and the free list's end, wraps to and from `NO_ROW` through it, so `append`, `start`, `find_id` and `detach` read the chain as before. `BARE` and `DENSE` stay apart from every such word (a row's index plus one is at most `MAX_POOL_ROWS`, below `BARE`). The chain's links and the free list keep `NIL` | `row_pool::tests::an_empty_pooled_head_is_zero_bytes` (new: attached and after its last row goes back a pooled head is `(0, 0)`; with rows its first is `1` for row 0, red under the old word; a head of zero bytes takes rows of the pool and none of an own span); every other `row_pool` test (the walks, detach, split off, the other form read as none) holds the chain's behaviour |
| R3b-2 | `bf13a6e981` | `registry::let_go` (`crates/wz-capi-coop/src/engine/registry.rs`), the one body of the registry's drop, drops the application's tables as before and then, where the arena holds the sets' rows (`not(wz_on_use)`), gives each set back (`FaceTables::give_back`: its gets cleared, `forget_peer`) and leaves the sets undropped, so no drop glue of a set is compiled; on use it drops them, as each table keeps its allocation | `registry::tests::a_registry_let_go_gives_back_every_row_its_faces_held` (new, `listen` or `group`: three faces' declarations hold three rows of the shared pools and their keys; after `let_go` the pools hold none and the key arena none; red if a set were left holding its rows); `a_dropped_registry_gives_back_the_keys_of_its_faces` (the drop as a whole) |
| S1 | `2cce8bcc1c` | `CoopEngine::put_on_links` (`crates/wz-capi-coop/src/engine.rs`) sends a put's faces through `put_on_faces` where each face's leg is sent apart (`wz_face_places`). One take of the session, asked at its own place `DECIDING` (`crates/wz-capi-coop/src/engine/direct.rs`: no face's and no group's, so a droppable put behind any send, a groups' among them, tries the session again and is dropped on no face there), answers the put (`decide_put`), names its leg (`leg_of`, or the plan's key, which `WriteFilterRow::planned_put` now names on the sender's own text, `crates/wz-session-core/src/session_tables.rs`, so the leg outlives the take; `PlannedPut::key_on` is gone), keeps the plan of a first bare put, and numbers itself and marks each face it finds up (`mark_faces_up`: `DirectFaces::next_put` and the face table's column `DirectFace::up_at_take`, zeroed where a face's place is given a link). The session is let go of and `on_face_legs` sends each face whose column holds the take's number or a later one its leg alone (`send_leg_alone`; a droppable put's place tried by `try_leg`, a blocking one's waited for; the column read again with the place held). The groups' leg stays its own (`on_groups_leg`), and a session none of whose faces may be up takes nothing for them (`DirectFaces::any_awake`). `put_leg`, `publish_alone`, `alone_run`, `send_on_links`, `fan_out_leg`, `fan_out_in`, `publish_through`, `publish_on`, `Again::Fan` and `FaceTx::wait_for_room` are compiled only where the faces share one send place or the dial role's is the only one; that form's `on_faces` and `on_publish_legs`, and `FaceTx::reaches` and `holds`, are gone where each face keeps its own. A blocking put no longer waits for its link's room before its send: the send waits itself with the face's place held and nothing of the session, as a planned plain put sent alone already did | `tests::listen::a_listeners_put_takes_the_session_once_and_is_dropped_on_a_held_face_alone` (new; `threads`, a debug build, not `host-sys`, `wz_face_places`: a listener with two clients, one face's place held by the test's thread under `NoFaceWait`; a droppable put takes the session once, answers `Err(HeldConduit)`, and the free face's client hears it once and the held one's none; a blocking put after it takes the session once and both hear it; red if a put takes the session for each face, a droppable leg waits for the held place, or a leg reaches the held face); `tests::plain_put::a_plain_put_through_a_write_filter_marks_its_send_on_each_face` (restated: no face's send marked where each face's leg is sent alone, one elsewhere); `session_tables::tests::a_plain_way_is_planned_at_one_epoch_for_its_heads_key_alone` (the plan's key lies on the text the sender gave: red if named on the row's). Held as they were: `tests::plain_put`'s take counts (one take a put on a session of one face), `tests::group`'s (one take a put of a member whose dial role rests), `tests::direct_receive::a_publish_hands_each_face_a_leg_of_its_own` and `tests::one_thread`'s leg counts (through the seams, now a take's marks and `on_face_legs`), `tests::congestion::stalled_link` (a droppable put inside a blocking one's wait for room), `tests::tx_pool` (a blocking put sent alone waits for a slot) |
| W4a | `4b30c1b9e9` | `full_for_untold` (`crates/wz-capi-coop/src/engine/told.rs`) takes the count of the departures untold as a closure and asks it only of a table past `max_faces`, so `Core::full_for_untold`'s walk of the faces is made at the accept of a full table alone; the rule stays the one function | `engine::told::tests::a_table_with_room_counts_no_untold_departure` (new: a table with room asks no count, a full one asks it once; red if the rule counted before it read the table full); `a_table_is_full_for_its_untold_departures_only_when_they_fill_it` (the rule, as before) |
| R3b-2n | `4267cd7046` | `registry::let_go` (`crates/wz-capi-coop/src/engine/registry.rs`) gives each set back only in the lent form of a build that adds faces (`all(wz_lent, any(feature = "listen", feature = "group"))`), where `give_back` is linked anyway as the body that empties a face's set as the face goes (`Registry::let_go` of a face, `remove_accepted_faces`); elsewhere it drops the sets, as before R3b-2. Main's measure of `eed3b96b49` read `pico-client-coop-nostd` +220 B; read in the code: in a build of the dial role's face alone `remove_accepted_faces` zips the sets past the dial role's with `HeldPlaces::past_dial_mut`, an empty `[FaceId; 0]` there, so its loop and its `give_back` are compiled out, and R3b-2 linked `give_back` (`gets.clear`, `PeerTables::forget_peer`, which also makes each table and stage ready for a next face) for the let-go alone, in place of the one set's drop glue | no branch is new: each arm is one the forms took before (`bf13a6e981`'s give-back where faces come and go, the drop elsewhere). `registry::tests::a_registry_let_go_gives_back_every_row_its_faces_held` (`listen` or `group`: the give-back arm, as before); `a_dropped_registry_gives_back_the_keys_of_its_faces` (every lent build: the give-back arm with `listen` or `group`, the drop arm with `runtime-plan` alone; red in either if a set's keys stayed in the key arena), its comment now naming both arms |
| S1r | `63237e2b43`, `fbd1ce38da` | the two reds main read on `eed3b96b49`. `DirectFaces::next_put` (`crates/wz-capi-coop/src/engine/direct.rs`) numbers a take by `saturating_add(1)`: `clippy::arithmetic_side_effects`, denied outside tests, refused the plain add; at the word's end the number stays at its last, above the zero of a link placed after a take, where a wrap would read zero and send that link a put it was not up for. `asked_tests` (`crates/wz-capi-coop/src/engine.rs`) read `Asked::stops` in a test built in every form, while `stops` is built only where a leg after the first asks it (`any(not(wz_face_places), feature = "group")`): a build with `face-send-places` and `listen` and no `group` (`--no-default-features --features std,listen,face-send-places`, and the non-default tests gate's `std,key-matching-listener,face-send-places,listen,query,queryable`) failed with E0599. The stops asserts are now one test under that cfg | `asked_tests::the_first_leg_answers_the_put` (every form: the first leg's answer stands, a later one changes nothing); `a_put_answered_unsent_stops_the_legs_after_it` (where `stops` is built: a put no leg answered and a sent put stop nothing, a held-back or not-plain one stops every later leg; red if a sent put stopped the legs after it or an unsent one did not). `next_put` is held by S1's tests as before (`tests::listen::a_listeners_put_takes_the_session_once_and_is_dropped_on_a_held_face_alone`); no test reaches 2^64 takes |
| R3b-1z | `05d0223ef8` | `ZeroTables` (`crates/wz-session-core/src/bounded.rs`) names a policy each of whose tables a peer writes is `ZeroEmpty`: its ids tables and pooled sequences, its key handle, its epoch and its room to compose in; `Region` and `Lent` are such policies (`PooledRows`, whose zero head is R3b-1's `NO_ROW`, `PooledIdMap` and `ComposeRow` now say `ZeroEmpty`). The peer's side, its remote subscribers, queryables and tokens and `PeerTables` say `ZeroEmpty` for every `ZeroTables` policy, where they said it of `Region` alone. `push_unpeered` (`crates/wz-capi-coop/src/engine/registry.rs`), where every lent set is made, writes its row zero and makes the set by `FaceTables::rowless_over_zero`, now built wherever the tables are not taken on use, so `PeerTables::init_in` and the tables' `Default`s are not linked by the lent open; `rowless_in` stays the on-use form's. A table of a shared pool made over zero bytes and handed no space reads a pool as its own where `Self::new`'s reads none: the one such set is the dial role's in a session that dials nothing, whose peer never writes | `peer_tables::lent_tests::lent_peer_tables_of_zero_bytes_are_the_tables_init_in_writes` (new: tables of the lent policy made from zeroed bytes and lent their rows take the bytes `init_in`'s take, stage one reply and one `Final` and refuse the next, and, with the declarations, hold a subscriber in a row of the session's pool and match it; red if a zero head took no row of its pool, the compose row read as lent, or a bound stayed at zero); `registry::tests::a_lent_set_over_zero_bytes_holds_its_empty_peer_to_the_sessions_limits` (new, `wz_lent`: red if `rowless_over_zero` left the peer at the zero quota, admitting no alias); `a_session_that_dials_nothing_keeps_its_one_set_for_the_face_that_comes` (the unpeered set of no rows, held as before) and `a_registry_let_go_gives_back_every_row_its_faces_held` (sets made over zero bytes take and give back pool rows) |
| W4g | `0ff8ef0bf2` | `ReservedRows::reach` (`crates/wz-runtime-coop/src/faces.rs`) joins the free places before the place an accept or an attach reaches to the walk by one `push` of `TablePlace::free` each, while the walk is not past that place, where it resized the vector: the room for every place is reserved by `with_dial` and `reach` refuses a place past it first, so no push allocates, as no resize did | no branch is new. `faces::tests::a_table_of_many_faces_walks_its_places_up_to_the_last_face_held` (a face put at place 4 makes the walk five places long, the reserved room unchanged, the last place put; red if the loop stopped one place short, `<` for `<=`, as the put at 4 would find no place, or if a push grew the room); `a_table_of_many_faces_keeps_each_face_at_its_place` |

Expected on main's measure against `cd4e64b41a`: W1 the twin's sessions area -1,000 to -1,500 and
driver -150 to -300 (`zext_session_step` down to its door's own part, about 500 of 2,288, the
walk one body); W2 the twin's sessions area -300 to -600. Neither moves `pico-client-coop-nostd`
(no `threads`: one reader, and the release wait one delivery, as before) nor its receive Ir. W5:
the twin -2,000 to -2,500 (`decide_put` one body of about 950 where four copies held 3,493);
W3 -500 to -800 (`wait_alone`'s loop machinery). Neither moves `pico-client-coop-nostd`, which
builds neither `listen` nor `wz_face_places`, nor its receive Ir. A step that does not shrink
the twin is reverted, and this section says why.

R3b-1 is the representation the zero set needs and shrinks nothing itself: about 0 (+0 to +30 B
where shared pools are linked). R3b-2: the twin -400 to -700 (`drop_from` 779 of `registry::let_go`'s
1,019 is the sets' drop glue, against a loop of one `give_back` call); the zenoh-pico preset's
peer the same kind of bytes; the client, whose `give_back` was not linked before (it removes no
face), trades its one set's drop glue for `give_back`'s body, the same releases: -100 to +100, the
case main reads first. Neither moves a receive.

S1: the twin -3,000 to -4,000 (section 8.1: a face's leg past its decision, about 3,050, `publish_alone` 1,369, `alone_run`, `send_on_links`, `fan_out_in` and the `Fan` arm of `wait_for_slots`, against `put_on_faces`, one body of about 1,500 with `mark_faces_up` and the column's two reads). `pico-client-coop-nostd` and the zenoh-pico preset's peer build no `wz_face_places` and keep `put_leg`; their one change is the plan's key named on the put's own text, the same instructions: 0 B. W4a: about 0 B in the twin (the count's walk moves behind the fullness test), 0 B in the client, which builds no `listen`. Neither moves a receive.

Main's measure of `eed3b96b49` against main `7dad16d25`: the twin 658,075 to 643,859 B
(-14,216), the put's reading 0.82 to 0.79; `pico-client-coop-nostd` 182,670 to 182,890 (+220),
which R3b-2n reads as R3b-2's `give_back` linked into the client (row above), outside the -100 to
+100 R3b-2 expected for it. Expected of R3b-2n: the client -220 B against `eed3b96b49`, back to
main's let-go; the rest of the lane builds nothing new into it (W1's reader a constant there, W2's
wait one delivery, W5's decision inlined as before, W3 and S1 behind `listen` and
`wz_face_places` but for the plan's key, named on the put's text with the same instructions, and
R3b-1's pools not linked there), so 0 B against main. The twin and the zenoh-pico preset's peer
build `listen`, the give-back arm: unchanged. S1r: 0 B (a saturating add where a plain one stood,
in the twin alone; a test's cfg). Neither moves a receive.

R3b-1z: the twin -450 to -550 (`PeerTables::init_in`, 539 B on `cd4e64b41a`, out with the
`Default`s it inlines, for one `memset` call of the set's bytes in `push_unpeered`;
`rowless_over_zero` is `rowless_in` less its call of `init_in`). `pico-client-coop-nostd`
(`os-host,link-udp`: neither `runtime-plan`, `listen` nor `group`) is the region's form, whose
one set was made over the region's zero bytes already (`placed`): 0 B. The zenoh-pico preset's
peer as the twin. No receive moves; a lent open writes each set's bytes zero once where it wrote
each table's empty fields.

W4g: the twin -400 to -650 (`resize_with` 360 and `extend_trusted` 353 inlined in
`accept_links` on `cd4e64b41a`, out, for a loop of a load, a compare, the push's capacity test and
two stores; `RawVec::grow_one` of the place's type, which `with_dial`'s push may link already,
in at most). `pico-client-coop-nostd`: 0 B (its table is `OneRow`, no `reach`). The zenoh-pico
preset's peer as the twin. No receive moves.

## 7. Verification (the main session's)

This lane built and ran nothing. For W1 and W2:

- `cargo test --manifest-path crates/Cargo.toml -p wz-capi-coop --lib --features listen,query,queryable,liveliness,local-subscriber,local-queryable`
  (the default features carry `threads`: both readers, and the release waited for on other
  threads); the tests named in section 6 among them;
- `cargo test --manifest-path crates/Cargo.toml -p wz-capi-coop --lib --no-default-features --features std`
  (one reader, the release one delivery);
- `cargo clippy --manifest-path crates/Cargo.toml -p wz-capi-coop --features listen,group,query,queryable,liveliness,local-subscriber,local-queryable --all-targets -- -D warnings`,
  and the same with `--no-default-features --features std` (`task` is read only under
  `threads`, passed on to `held_elsewhere` in every build);
- the explain report of `pico-api-coop-nostd`: `zext_session_step` and the read task's
  `run_body` (one walk between them), `read_faces` as a body of its own, and the three
  `wait_until_let_go` copies gone for one `wait_for_let_go`; and `pico-client-coop-nostd`
  unchanged.

For W5 and W3:

- `cargo test --manifest-path crates/Cargo.toml -p wz-capi-coop --lib --features listen,group,app-transport,query,queryable,liveliness,local-subscriber,local-queryable`
  (the defaults carry `threads` and `face-send-places`: `wz_face_places`, one
  decision body, both arms of the wait); `tests::plain_put`, `tests::group` and `tests::tx_pool`
  among them;
- `cargo test --manifest-path crates/Cargo.toml -p wz-capi-coop --lib --no-default-features --features std,listen`
  (no `threads`: the decision inlined, the `Fan` arm alone reached, `tx_pool`'s one-thread test),
  with the open question above of whether a set without the defaults builds the crate;
- `cargo clippy --manifest-path crates/Cargo.toml -p wz-capi-coop --features listen,group,query,queryable,liveliness,local-subscriber,local-queryable --all-targets -- -D warnings`,
  and the same with `--no-default-features --features std,listen` and with
  `--no-default-features --features std` (no `listen`: no `Again` and no loop);
- the explain report of `pico-api-coop-nostd`: `decide_put` one body, gone from
  `put_on_links::{closure#1}`, `decide_alone`, `publish_to_groups_on` and
  `put_plain_groups_leg`; `wait_alone` gone from `send_leg_alone`; `pico-client-coop-nostd`
  unchanged.

For R3b-1 and R3b-2:

- `cargo test --manifest-path crates/Cargo.toml -p wz-session-core --lib row_pool`
  (`an_empty_pooled_head_is_zero_bytes` among them);
- `cargo test --manifest-path crates/Cargo.toml -p wz-capi-coop --lib --features listen,group,query,queryable,liveliness,local-subscriber,local-queryable registry::tests`
  (`a_registry_let_go_gives_back_every_row_its_faces_held`,
  `a_dropped_registry_gives_back_the_keys_of_its_faces`), and the crate's whole `--lib` run
  with the same features, whose sessions drop their registries at each close;
- `cargo clippy --manifest-path crates/Cargo.toml -p wz-session-core --all-targets -- -D warnings`;
  `cargo clippy --manifest-path crates/Cargo.toml -p wz-capi-coop --features listen,group,query,queryable,liveliness,local-subscriber,local-queryable --all-targets -- -D warnings`,
  and the crate's on-use set (`tables-on-use`), where `let_go` drops the sets;
- the explain report: `registry::let_go` without `drop_from` in the twin and the peer preset,
  and the client's case.

For S1 and W4a:

- `cargo test --manifest-path crates/Cargo.toml -p wz-capi-coop --lib --features listen,group,app-transport,query,queryable,liveliness,local-subscriber,local-queryable`
  (the defaults carry `threads`, `tx-held-wait` and `face-send-places`:
  `wz_face_places`, `put_on_faces`); `tests::listen`, `tests::plain_put`, `tests::group`,
  `tests::direct_receive`, `tests::congestion` and `tests::tx_pool` among them;
- `cargo test --manifest-path crates/Cargo.toml -p wz-capi-coop --lib --features listen,connectivity engine::told`
  (W4a's two tests; `told` is a module of `connectivity`, its rule of `listen`);
- `cargo test --manifest-path crates/Cargo.toml -p wz-session-core --lib a_plain_way_is_planned_at_one_epoch_for_its_heads_key_alone`;
- `cargo test --manifest-path crates/Cargo.toml -p wz-capi-coop --lib --no-default-features --features std,listen`
  (the faces share one send place: `put_leg` and the `Fan` arm), with the open question above;
- `cargo clippy --manifest-path crates/Cargo.toml -p wz-capi-coop --features listen,group,query,queryable,liveliness,local-subscriber,local-queryable --all-targets -- -D warnings`;
  the same with `--features listen,query,queryable` (no `group`: `Asked::stops` not built), with
  `--features group` (no `listen`: no `Then`, no probe), with `--no-default-features --features std,listen,face-send-places`
  (each face's place, one thread), with `--no-default-features --features std,listen` and with
  `--no-default-features --features std` (the dial role's face alone);
  `cargo clippy --manifest-path crates/Cargo.toml -p wz-session-core --all-targets -- -D warnings`;
- the explain report of `pico-api-coop-nostd`: `put_on_links::{closure#1}`, `publish_alone`,
  `send_on_links` and `fan_out_in` gone, `put_on_faces` one body; `pico-client-coop-nostd`
  unchanged.

For R3b-2n and S1r:

- `cargo test --manifest-path crates/Cargo.toml -p wz-capi-coop --lib --features listen,group,query,queryable,liveliness,local-subscriber,local-queryable registry::tests`
  (the give-back arm: `a_registry_let_go_gives_back_every_row_its_faces_held`,
  `a_dropped_registry_gives_back_the_keys_of_its_faces`);
- `cargo test --manifest-path crates/Cargo.toml -p wz-capi-coop --lib --features runtime-plan registry::tests`
  (the lent form of the dial role's face alone: the drop arm, `a_dropped_registry_gives_back_the_keys_of_its_faces`;
  the non-default tests gate's `engine::decl_watch::` leg builds a superset of these features);
- `cargo test --manifest-path crates/Cargo.toml -p wz-capi-coop --lib --no-default-features --features std,key-matching-listener,face-send-places,listen,query,queryable asked_tests`
  (where E0599 was: `the_first_leg_answers_the_put` alone) and
  `cargo test --manifest-path crates/Cargo.toml -p wz-capi-coop --lib asked_tests` (the defaults
  build no `wz_face_places`, taking no face past the dial role's: both tests);
- `cargo clippy --manifest-path crates/Cargo.toml -p wz-capi-coop --features listen,group,query,queryable,liveliness,local-subscriber,local-queryable --all-targets -- -D warnings`
  (`next_put`), the same with `--no-default-features --features std,listen,face-send-places`,
  with `--features runtime-plan` and with `--no-default-features --features std`;
- the explain report of `pico-client-coop-nostd`: no `give_back` or `forget_peer` in
  `registry::let_go`, the case at main's bytes; the twin's `registry::let_go` as at `eed3b96b49`.

For R3b-1z:

- `cargo test --manifest-path crates/Cargo.toml -p wz-session-core --lib peer_tables::lent_tests`
  and the same with `--features peer-row-pools,codec-declare,declare-subscriber` (the shared
  pools and the declaration: `lent_peer_tables_of_zero_bytes_are_the_tables_init_in_writes`
  whole); `cargo test --manifest-path crates/Cargo.toml -p wz-session-core --lib row_pool`;
- `cargo test --manifest-path crates/Cargo.toml -p wz-capi-coop --lib --features listen,group,query,queryable,liveliness,local-subscriber,local-queryable registry::tests`
  (`a_lent_set_over_zero_bytes_holds_its_empty_peer_to_the_sessions_limits` among them), the same
  with `--features runtime-plan` (the dial role's face alone, lent), and the crate's whole `--lib`
  run with the first features (every lent open makes its sets this way);
- `cargo clippy --manifest-path crates/Cargo.toml -p wz-session-core --all-targets -- -D warnings`
  and with `--features peer-row-pools`; `cargo clippy --manifest-path crates/Cargo.toml -p wz-capi-coop --features listen,group,query,queryable,liveliness,local-subscriber,local-queryable --all-targets -- -D warnings`,
  with `--features runtime-plan`, with `--features tables-on-use` (`rowless_in` alone) and with
  `--no-default-features --features std` (the region form: `rowless_over_zero` as before);
- the explain report of `pico-api-coop-nostd` and `pico-client-coop-nostd`: no
  `PeerTables::init_in`, `push_unpeered` calling `memset` and `rowless_over_zero`.

For W4g:

- `cargo test --manifest-path crates/Cargo.toml -p wz-runtime-coop --lib faces::tests` (the two
  tests in section 6 among them), and `cargo clippy --manifest-path crates/Cargo.toml -p wz-runtime-coop --all-targets -- -D warnings`
  with the crate's default features and with `--features listen`;
- the explain report of `pico-api-coop-nostd`: no `resize_with` or `extend_trusted` over
  `TablePlace` in `accept_links`.

## 8. The structure first: the legs, the sets and the accept, read by line

Read on the twin's unstripped library of main's run on `cd4e64b41a` (the cost gate's
`capability-cost/pico-api-coop-nostd`), the same tree as section 2: each body's instructions
attributed by `addr2line -i` to every frame in their chain, so a line counts in each function it
is inlined from (inclusive, as section 1's last row reads a body by line). Every figure below is
that reading; every expected figure an estimate with its basis.

### 8.1 M4: a publish's legs

| body | B | of it, `decide_put` inlined | the rest, by frame |
|---|---:|---:|---|
| `put_on_links::{closure#1}` (a face's leg, `put_leg`) | 4,142 | 1,087 | `leg_of` 327, `wait_for_room` 175, `fan_out_leg` 142, the plan's lookup (`planned_put` 265 with the decision's) |
| `decide_alone` | 806 | 660 | the take of its own |
| `publish_to_groups_on` | 1,400 | 828 | `publish_to_groups` 168 |
| `put_plain_groups_leg` | 1,446 | 918 | `put_on_groups` 120 |
| `publish_alone` | 1,369 | 0 | `alone_run` 354 (the walk for whether the face is up), `leg_of` 288, `publish_to_groups` 258 |
| `send_leg_alone` | 1,001 | 0 | `wait_alone` 820 inlined: `owing_waits` 265, `write_owed_now` 95, `fanned` 65, the wait's bound 65, `send_alone` 83 |
| `wait_for_slots` | 2,107 | 0 | `fan_out_in` 927 (the send again), `owing_waits` 287, `write_owed_now` 96, `fanned` 73, the wait's bound 65 |

What it says. A face's leg is one take of the session, one decision of the put and one naming of
its key, then the send: the decision is written four times (each face's leg, the take of its own
for a put no leg answered, and the groups' two legs), the send three ways (under the session through
`send_on_links`, with the session let go of through `publish_alone` and `send_leg_alone`, and the
groups'), and the wait for an outbound slot twice. None of this is the contract of
`face-send-places`, which asks only that a put hold one face's send place at a time and wait for a
face's room with that place alone held (`docs/size/steps/peer-rows.md` section 8.3).

- **W5, one decision body.** `decide_put` is `#[inline(always)]` because the put's path is the
  one a message takes each time. Where the legs are sent apart (`wz_face_places`), every leg takes
  a face's send place and the session's lock around it, and the call is one among those takes; where
  they are not (the client, the zenoh-pico preset's peer: no `threads`, no `face-send-places`),
  two copies are compiled and the call would be on a put that takes no other lock. So the attribute
  follows the form: out of line under `wz_face_places`, inlined whole elsewhere. Expected: the
  twin -2,000 to -2,500 (3,493 in four copies to one body of about 950, its frame and four calls);
  the client and the peer preset unchanged; no receive.
- **W3, one wait.** What a publish sends again after a wait is data of the loop: `Again::Fan` (the
  fan-out from the face it stopped at, under the session, through what the publish holds of the
  faces) or `Again::Alone` (one face's leg over the one wire its held place holds, with nothing of
  the session). The loop is one body: the wait with nothing held, the session taken to read the
  clock and have the links write what they owe, the send again, the links' waits read under the
  session for the next pass; a fan-out marks the publish as the session's holder while it holds the
  session, as now, and a leg sent alone is not marked, as now. The first reading of a leg sent alone
  (the clock and the links' waits, under a take of the session) moves to `send_leg_alone`, where its
  send stopped. The sequence of takes, waits and sends is each form's as before. Expected: -500 to
  -800 (`wait_alone`'s own lines, above).
- **S1, the put decided once, the face only an index (designed).** One take of the session decides
  the put (`decide_put` with `first`), names its leg (`leg_of`: its key is the put's, borrowed from
  the caller, not from the session, so the leg outlives the take, as `publish_alone` already uses it)
  and reads the faces that are up into a set of places; the session is let go of. Each face of the
  set then holds its own send place (a try for a droppable put, `try_leg`'s rule; a wait otherwise),
  sends the leg over its wire with nothing of the session (`send_alone`), and lets go. The groups'
  leg is sent under the one take. What goes: `put_leg`'s take and decision a face, `publish_alone`,
  `alone_run`'s walk a face, and the under-the-session send of the threaded form; what stays:
  `send_on_links` for the forms whose faces share one send place and for the operations. Lock order
  is unchanged (no place is held while the session is taken, and the session is not held while a
  place is), and a face whose link went down between the take and its turn holds no link in its
  place, so its try finds none, as a face with no link is passed over now. Two behaviours move, and
  main reads them before the step lands: a publish of n faces takes the session once, not n times
  (the tests that count takes, `Takes::core`, count one), and a droppable publish meets a held
  session before any face's place, where it met each face's place first (`live_to_publish` with no
  leg's place, whose rule is the one the take of its own uses now). Expected beyond W3 and W5: -3,000
  to -4,000 (the leg's 3,050 past its decision, `publish_alone` 1,369, `send_leg_alone`'s first
  part, `try_leg`'s copy of the closure, against one decision-and-naming body and one send of a leg
  over a held place, about 2,500 together). Receive: none.

### 8.2 P3: each face's set

| body | B | what it is |
|---|---:|---|
| `lend_session` | 4,574 | the open's lend of every table, `Registry::new` and the spares' reservation inlined (the peer step's +2,106) |
| `assemble` and its closure | 6,925 | the open's making of the engine from what was lent |
| `DirectFaces::lent_in` | 931 | the read slots' table lent |
| `lend_set` | 1,023 | a set written (`push_rowless` 590: `keep_rows_in` 562, the pools' spans attached) and lent its lines (`lend` 331, the compose row 176) |
| `push_unpeered` | 500 | a set written with no pools' rows: `keep_keys_in` 387 |
| `PeerTables::init_in` | 539 | a set's peer tables written field by field, each `Default` |
| `FaceTables::give_back` | 645 | a set emptied for the next face: its rows back to the pools |
| `registry::let_go` | 1,019 | the application's tables' and the sets' drop glue (`drop_from` 779) |
| the row pools' bodies | about 1,900 | `detach` 365, `find_id` 259, `reserve` 241, `retain` 236, `take` 190, `next_raw` 190, `find` 184, `step` 170, `lent_pool` 151 |

Three kinds. **Once a session**: the open's composition by table (`lend_session`, `assemble`,
`lent_in`, `PeerPools::lent`), the lent storage's form, which one walk of a description takes
where the region form already lends the registry's own tables by `lend_region` over their lines.
**A set's life**: about 3,700 B to make a set as a value field by field, attach it, lend it, empty
it and drop it. **The relations' operations**: the row pools, the work of rows shared by faces
without a heap; zenoh-pico's peer adds 149 B to its sessions because its declarations are `malloc`
lists, which no wz case may compile (no heap): **contract** of the no-heap build.

- **R3b-1, a set is its zero bytes (designed).** The region form makes a set over its place's zero
  bytes (`FaceTables::rowless_over_zero`, `Peer: ZeroEmpty`): its tables of no rows are all zero
  bytes. The lent form writes each table's `Default` field by field (`init_in`, `write_unpeered`)
  because the lent policy's tables are not said to be zero bytes when empty: `ZeroEmpty` is held by
  `SubscriberPeer<Region>`, and by `ReplyStage<P>` and `FinalStage<P>` only where `P: ZeroSeqs`.
  The premise to read before a line is written: whether `Lent` can be `ZeroSeqs` (a lent sequence of
  no rows as all zero bytes) and whether a `LentKeys` of none and each remote table's free marks are
  zero. Where they are, a set is made by its place written zero (by nothing where the arena's memory
  is said zero, `ArenaMemory::reserves_zeroed`) and its lines lent: `init_in`, `write_unpeered`'s
  writes and `push_unpeered` go. Expected: -700 to -1,100; the client's one set is made the same
  way, so it moves by the same kind of bytes, less (one set). Receive: none.
- **R3b-2, the sets let go of by one walk (designed).** A face's going empties its set where it lies
  (`give_back`: its gets ended, its peer's rows back to the pools); the registry's drop then drops
  every set by its drop glue, field by field. Where what the drop does past `give_back` is only the
  keys handed back to the key arena (`a_dropped_registry_gives_back_the_keys_of_its_faces` holds
  that), the sets are let go of by `give_back` over each and kept in `ManuallyDrop` rows, so no
  drop glue of a set is compiled. The premise to read: every field of a set whose drop does more than
  `forget_peer` and `clear` do. Expected: -400 to -700. Receive: none.
- **The two premises, read (2026-11-28).** R3b-1's is false for the form the twin and the peer
  preset build (shared pools, `peer-row-pools`): `Lent` is `ZeroSeqs`
  (`crates/wz-session-core/src/bounded.rs` @ `unsafe impl ZeroSeqs for Lent {}`), but each remote
  table's rows are a chain in the session's pools whose empty head is `NIL`, `u16::MAX`
  (`crates/wz-session-core/src/row_pool.rs` @ `const NIL: u16 = u16::MAX;`), not zero, and
  `ZeroEmpty` is said of the region policy's remote tables alone. What would make it hold is the
  chains' heads read as a row's index plus one, zero for none, in `row_pool`: a change of the
  pools' representation, with its own tests, before R3b-1; neither is written here. R3b-2's holds
  where a set's rows are the arena's (the lent and region forms): `FaceTables::give_back` runs
  `PeerTables::forget_peer`, which clears every table and stage of the set, and each remote table's
  drop is the same release (`crates/wz-session-core/src/declare/subscriber.rs` @
  `impl<P: Storage> Drop for RemoteSubscriberPeer<P> {`, its queryables' and tokens' twins), so a
  set given back holds nothing its drop would let go of. It does not hold where the tables take
  their memory on use: a set given back keeps each table's own allocation for the next face, which
  only its drop gives back. So R3b-2 is a let-go of the storage form's: the sets given back, then
  forgotten, where the arena holds their rows; dropped, as now, on use. Held, when it lands, by
  `registry::tests`' `a_dropped_registry_gives_back_the_keys_of_its_faces` and a test that the
  pools are as full after a registry with faces is dropped as before it was made.
- **R3b-3**: `docs/size/steps/peer-rows.md` section 7.6's R3b. Its first premise now holds on this tree
  (`FaceToken` lies in `crates/wz-session-core/src/declare/liveliness_subscriber.rs`); it is read
  again after R3b-1 and R3b-2, which leave a set as its rows' heads and its own stages.

- **S1, read again before a line (2026-11-28).** Two facts the design above did not name. A
  droppable put whose one take finds the session held reads its holder with no leg's place
  (`live_to_publish(true, None)`), and `Holder::room(None)` answers a send on any place as
  `Room::Held`, the whole put dropped: behind another put's groups' send (`Holder::Sending` at
  `GROUPS_LEG`) the put would be dropped on every face, where each face's leg now finds that send
  on another place and tries the session again. So the take of a droppable put names a place no
  face and no group holds (a constant beside `GROUPS_LEG`, below the three holders' marks), which
  answers a send on any place as `Room::Free` and a step as `Room::Stepping`; and the groups' leg
  stays a leg of its own (`on_groups_leg`), its drop on the groups alone, with the faces' take
  skipped when no face is past rest, so a session whose one transport is a group still takes the
  session once a put (`tests::group`). The faces that are up are read under the take
  (`Core::up_wires_at`, the session's record of each life), so the legs need that set after the
  take: a column of the face table written under it, as `KeptSend::by` is a column for an
  operation's hold, not a list of its own; which column is S1's first reading.
  With one face, the tests that count takes (`tests::plain_put`, `tests::group`) count what
  they count now; a blocking put by options (`decide_alone` and then the leg's take) counts one
  take where it counts two. Landed (section 6), with that first reading answered: the column is
  `DirectFace::up_at_take`, the number of the last take that found the face up, zeroed where the
  face's place is given a link, so a link placed after a take is passed over by that take's put;
  and the wait of a blocking put for its link's room before its send went, the send waiting itself
  with the face's place held and nothing of the session.

### 8.3 The accept (W4, read)

`accept_links` 3,349: `Core::take_face` 2,018 inlined (`takes_a_face` 984, `faces_full` 769,
`push_face` 642, `vacant_place` 447, `full_for_untold` 428), `take_link` 679, `next_accepted`
384, and the face table's growth (`resize_with` 360 and `extend_trusted` 353 over `TablePlace`).
The folds, 761 in all, are two walks of the face table at each accept
(`crates/wz-capi-coop/src/engine/faces_added.rs` @ `fn takes_a_face(&mut self) -> bool {`, the faces
in their handshake; `crates/wz-capi-coop/src/engine/told.rs` @ `pub(super) fn full_for_untold(&self) -> bool {`,
under `connectivity`, the departures untold). Each is a count the table can keep, written where a
face's life enters and leaves its handshake and where a departure is owed and told: W4's step,
-500 to -800, whose risk is that every move of a life must write it (a count kept wrong admits or
refuses a face), so its test drives a face through each of those moves and reads the count against
the walk's. Why a table bounded by the plan grows on an accept is read in the code before it is
priced.

Read again (2026-11-28): a face's phase has more than one writer, so a count of the handshakes
under way kept by the table is written at each. The engine tells a face's life its inputs at five
places (`crates/wz-capi-coop/src/engine/faces_added.rs` @ `face.life.input(LinkInput::Taken, now_us)`,
the dial's `LinkInput::Open` and `LinkInput::DialPending` there, `crates/wz-capi-coop/src/engine.rs`
@ `let effects = face.life.input(input, now_us);` and `crates/wz-capi-coop/src/engine/direct.rs`
@ `let effects = record.life.input(input, now_us);`), and the session core's `carry` tells it
more through the engine's `LinkIo::life`, inside the last two. A face leaves the table by
`Core::remove_face` and by `drop_face` (`let_go_if_spent`). So the count is the phase read
before and after each of the three input sites, written where it moved, and taken out with a face
removed in its handshake; its test drives a face through a taken link, a dial, a handshake that
ends up, one that times out and one whose face is removed, and reads the count against the walk.
The untold departures' fold is read only where the table is full (`full_for_untold` is false
below `max_faces`), a smaller step of the same kind. It landed as W4a (section 6); the count of
the handshakes under way, written at the three input sites, is the step after it.

Priced (2026-11-29), and not written. The fold the count would replace is `takes_a_face`'s walk
of the face table for the handshakes of taken links under way: about 215 B of its 984, the rest
`faces_full`'s 769. The count would be written wherever a face's phase can move into or out of
`Handshaking` and wherever a face leaves the table, which in the twin's form is six places in two
crates: the accept's first input (`take_link`), the attach's (`attach_face`), each look at a
life with what `carry` tells it inside (`drive_link`, where `DirectLinkIo::take_out` can also
remove the face), the close of every face (`LinkSupervisor::end_faces`, generic in
`wz-runtime-coop`, which would need a way to tell the table), `Core::remove_face` and
`drop_face` by `let_go_if_spent`. Each is a read of the phase before and after (a face looked up
again, its state compared) and an add or a sub, 30 to 50 B: 180 to 300 B against 215. The step
would not shrink the twin, and a writer missed would admit or refuse a face, so it is not written.

The table's growth on an accept, read (2026-11-29): the walk of the face table runs to the last
place held, the places past it reserved by `ReservedRows::with_dial` and outside the vector's
length, so an accept at a place past the walk lengthens the vector to it; it grows nothing, the
room being reserved. `resize_with` was the form of that lengthening, and its reserve and extend
bodies were linked for it: W4g (section 6) lengthens it by one push a place.
