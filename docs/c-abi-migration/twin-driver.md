# The API twin's `peer` and `multi-thread` features, body by body

Status: reference, 2026-12-22.

What `peer` and `multi-thread` add to the API twin (`pico-api-coop-nostd`), every area of both, read
by job against zenoh-pico (sections 1 to 4), the steps that took the shape out (section 5: all
landed but W4, priced and not written) and the structure's next steps read by line (section 8: M4,
P3, the accept). Every current figure is a reading named in section 1 or 8, every expected figure an
estimate that says its basis. It extends `docs/size/readings/twin-areas.md`,
`docs/size/steps/peer-proportion.md`, `docs/size/steps/peer-rows.md` and `arch-l0-driver.md`;
`multicast-transport` and `advanced` are other notes'.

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

Main measured W1 to S1 on `eed3b96b49` against `7dad16d25`: the twin 658,075 to 643,859 B
(-14,216), the put's reading 0.82 to 0.79, and `pico-client-coop-nostd` +220, which was R3b-2's
`give_back` linked into the client; R3b-2n gives each set back only in the lent form of a build that
adds faces, taking those bytes back, and S1r repaired the two reds that measure found. R3b-1z and
W4g landed after it. The commits hold each step's code and tests.

## 7. Verification

Each step is judged by main's `size_ledger_gate.py --per-feature` and `--explain` of the twin
against the base, `pico-client-coop-nostd` not up and its receive Ir unchanged; a step that does
not shrink the twin is reverted.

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
