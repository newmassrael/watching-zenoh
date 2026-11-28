# The API twin's peer and multi-thread features, body by body (twin-driver)

Status: a reading and a design, 2026-11-28, on integration m `cd4e64b41a`, with steps W1 and W2
landed beside it (section 6). Nothing here was built, run or measured by this lane: every current
figure is a reading named in section 1, every expected figure an estimate that says its basis. It
extends `twin-areas.md` (which read the twin's driver area by job on an older tree),
`peer-proportion.md`, `peer-rows.md` and `arch-l0-driver.md`, and changes none of them. The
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
| P3 each face's session and tables, lent from the peer pools | `lend_session` +2,106, `PeerPools::lent` 1,427, `assemble` +1,149, `lend_set` 1,082, `DirectFaces::lent_in` 847, `FaceTables::give_back` 547, `push_unpeered` 488, `PeerTables::init_in` 451, `Core::remove_face` 429, `Registry::add_face` 338, `row_pool`'s `detach`, `reserve`, `retain`, `find_id`, `take`, `next_raw`, `find` 1,617 | **contract** (each face a session of its own, `peer-proportion.md` section 6) in a **form** the face rows replace | `peer-rows.md` (its R steps) |
| P4 the remote tables lent, not laid in the region | `dispatch_iteration_event_with_local` +1,990 against -1,182, `undeclare_entity` +1,907 against -1,907, `apply_undeclared` +857 against -529, `resolve_parts` and `own_append` +862 against -726 | **moved**: the same walks over the peer pools' `Lent` storage in place of the region's; net +1,272, the lent form's walk the larger | `peer-rows.md` |
| P5 link admission and the dial role standing by | `LinkSupervisor::node_is_held` 1,004 (dr 481), `read_node` 611 (dr 440), `owing_waits` 227 | **work** of `link-admission` (C23, C24): a switch's | `contract-switches.md` |
| P6 the accepting handshake | `encode_init_into` 774 against `write_init` -536, `send_open_lent` 488 | **work**: the InitAck and the acceptor's Open | none |

## 4. `multi-thread`, by job

Whole-body growth from `+11` to `+12`:

| job | bodies, B | kind | whose |
|---|---|---|---|
| M1 the read task | `run_body` of the read task +6,405 against `read_direct` -6,646 | **moved**: the read's body is the task's | none |
| M2 the faces' walk twice | `read_faces::<TASK>` made for each reader: the read task's (`true`, in its body) and a program's step (`false`): `zext_session_step` 2,288, of which about 1,750 the walk (`read_faces` 412, `faces_due_us` 366, `read_ends` 247, `wait_or_await_group` 117, the walk's closures and the slots' takes); the task's copy holds the same lines (`read_faces` 555, `faces_due_us` 422, `read_ends` 247, `wait_or_await_group` 144) | **shape**: one walk, two copies, which differ in two branches (a held slot waited behind, the quiet read after a turn) | this lane: **W1** |
| M3 bodies out of line because their caller is made twice | `accept_links` 3,349, `step_pump` 1,300, `run_due_tickers` 1,265, `DirectSlot::tell_facts` 942 | **moved**: inlined into the one walk without `threads`, called from both walks with it | falls with W1 or stays a call |
| M4 a publish's legs, one send place a face | `put_on_links::{closure#1}` 4,142 (a face's leg, `put_leg` with `decide_put` inlined), `publish_alone` 1,369, `send_leg_alone` 1,001, `LinkLeg::send_to` 602, `DirectSlot::pay_site` 470, `try_leg` 466, `tx_slot_claimable` 415, `empty_site` 385, `send_through` 379, `hold_faces` 337, `DirectSlot::let_go` 223, against `put_on_links` -2,285 | **contract** of the threaded form (`face-send-places`: a put holds one face's send place at a time, a blocking put waits with that place alone held, `peer-rows.md` section 8.3); **shape** in part: `decide_put` is inlined whole into each leg (`#[inline(always)]`, the put path's instructions), four legs in the twin | the groups' legs (`put_plain_groups_leg` 1,446, `publish_to_groups_on` 1,400, `publish_to_groups` 234) go with the group made a face of the session (the twin-sessions lane); the faces' legs' wait is W3 |
| M5 a release waited for, a body a kind | `wait_until_let_go` 326 three times (a subscriber's, a liveliness subscriber's, a queryable's; a get's is inlined into its caller) | **shape**: one wait over a generic table probe and a generic `settled` that is always the same call | this lane: **W2** |
| M6 the threaded form's own work | `PosixWaits::wait_ready` 265 and `wake` 131, `lent_head::<Atomic>` 132, `SiteSend::drop` 178, `FacesMark`'s drop 145, `z_condvar_init` 116, `zp_read_task_is_running` and `zp_lease_task_is_running` 145 each | **work**: zenoh-pico's `multi-thread` adds 4,404 to its driver area (its tasks, mutexes and condition variables) | none |

## 5. Steps

Estimates are the twin's bytes; "receive" is the instruction count a delivered message costs on
`pico-client-coop-nostd` (`docs/win-budget/ir-receive.md`), which builds neither `threads` nor
`listen`.

| step | job | change | estimate, B | receive | state |
|---|---|---|---:|---|---|
| **W1** | M2 | the reader a parameter of the walk: `read_faces(task, most_ms)` with `task` the read task's flag, out of line where `threads` builds both readers (`cfg_attr(feature = "threads", inline(never))`); without `threads` one reader calls it, as before | -1,200 to -1,800 (sessions about -1,300, driver about -250: the slots' takes and releases of the second copy) | none: a build without `threads` has one reader and the same body; the twin's read task makes one call more a read, not a message | **landed** (section 6) |
| **W2** | M5 | one wait for a row's release: `wait_until_let_go(&dyn Fn(&CoopTables) -> bool)` inlined (one delivery where no call runs on another thread, the probe then read by nothing), its loop one body out of line (`wait_for_let_go`), the `settled` probe the one call it always was | -300 to -600 (sessions): three bodies of 326 to one, against three probes of a few tens of bytes | none: no undeclaration is on the read | **landed** (section 6) |
| W3 | P1, M4 | one wait for an outbound slot: `wait_for_slots` (a fan-out sent again after each wait) and `wait_alone` (one face's leg sent again) are one loop (the session taken to read the clock and the links' waits, the wait with nothing held, the owed writes, the pass again) over the send it repeats | -600 to -1,000, read by line first | none | designed; read by line before it is written |
| W4 | P2 | the accept: `accept_links` read by line in the twin (3,349 B, as much in sessions as in driver) against the listener's own `IpListener::accept` and `PosixTcpListener::accept` | not priced: the reading names the step | none | the next reading |

What is left, and why: P3 and P4 are `peer-rows.md`'s face rows (about 9,000 B of sessions);
P5 is a switch's (`link-admission`); M4's contract part is the threaded form's, and its groups'
legs the group's; M6 is the work zenoh-pico's `multi-thread` does too.

## 6. Steps as landed

| step | commit | what it did | what its tests hold |
|---|---|---|---|
| W1 | `e4c75fa416` | `CoopEngine::read_faces` (`crates/wz-capi-coop/src/engine/direct.rs`) takes its reader as a parameter (`task`), not as a const generic, and `held_elsewhere` with it; `#[cfg_attr(feature = "threads", inline(never))]` makes it one body where the read task (`read_on_task`) and a program's read (`read_direct`, the step's and `zp_read`'s) both call it. A build without `threads` has one caller and the attribute is off there, so its walk is inlined as before | no branch is new: the two branches the reader decides are held as they were. `tests::direct_receive::a_read_from_a_callback_reads_nothing` and `a_read_from_a_callback_of_the_sessions_own_put_reads_nothing` (a program's read, inside a callback and from the session's own put, reads nothing, as before); `tests::step::a_session_without_its_read_task_round_trips_by_its_steps_alone` and `a_step_is_refused_while_the_read_task_runs` (a program's step); `tests::listen_host::the_read_tasks_stop_ends_a_quiet_read_within_one_wait_bound` (the read task's quiet read after a turn: red if `read_on_task` passed `false`, as no quiet read would be entered); `tests::a_put_another_thread_makes_inside_a_read_tasks_callback_is_sent_and_both_return` |
| W2 | `283e3babb3` | `CoopEngine::wait_until_let_go` (`crates/wz-capi-coop/src/engine.rs`) takes its table probe as `&dyn Fn(&CoopTables) -> bool` and no `settled` probe (every caller passed `self.releases().settled()`, now read in the loop); it is inlined whole, one delivery where every call runs on the caller's thread (the probe then read by nothing, so a build without `threads` links no probe), and its loop is `wait_for_let_go`, one body out of line for the subscriber's, the liveliness subscriber's, the queryable's and the get's release | no branch is new. `tests::local::an_undeclare_on_another_thread_waits_for_the_running_call` (red if the loop returned while the probe still finds the row); `tests::closure_drops::a_queryable_undeclared_while_a_query_owes_it_a_call_is_let_go_of_after_it` and `a_liveliness_subscriber_undeclared_while_a_token_owes_it_a_call_is_let_go_of_after_it` (each kind's probe); `tests::local_query::a_queryable_that_undeclares_itself_inside_an_own_get_is_let_go_of_before_the_get_returns` (the delivering thread returns at once) |

Expected on main's measure against `cd4e64b41a`: W1 the twin's sessions area -1,000 to -1,500 and
driver -150 to -300 (`zext_session_step` down to its door's own part, about 500 of 2,288, the
walk one body); W2 the twin's sessions area -300 to -600. Neither moves `pico-client-coop-nostd`
(no `threads`: one reader, and the release wait one delivery, as before) nor its receive Ir. A
step that does not shrink the twin is reverted, and this section says why.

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
