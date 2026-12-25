# L3 sessions: one owner per session fact, mapped by body

Status: in progress, 2026-12-18.

Owner ruling of 2026-12-15: the session layer's structural replacement goes
before every other lane, judged by "cost ignored, the longest-term correct, textbook final
structure". The structure is not designed again here: it is `docs/c-abi-architecture.md` (P1 one
fact one owner, P3 the session region and its slot maps, L3 one table set, L4 a thin facade),
`docs/design/declarations-sent-once.md`, `one-call-path.md`, `entity-relation.md` and the
`docs/c-abi-migration` notes it names, and, for the declarations,
`docs/size/steps/s2-one-declaration-writer.md`. This note maps where the sessions area's excess
lies today by the fact each body works on and the layer whose code holds it, and fixes each
step's acceptance before its code.

## 1. The reading

`size_ledger_gate.py --explain --bodies 'wz_capi_coop::engine|wz_session_core::session_tables'
--lines 'wz_capi_coop::engine::Session<|SessionTables<|SlotObserverOf<|CoreGuard<|SessionState<'
pico-client-coop-nostd pico-api-coop-nostd`, run by the coordinator on `1df3cdd872` (origin/main,
2026-12-15). Sessions area: client 55,594 B against zenoh-pico 27,004 (2.06), api 192,564 against
55,451 (3.47). The same day's run of all four cases read on-use 65,248 against 27,004 (2.42) and
peer 73,505 against 29,888 (2.46).

Method. Each listed body counts its sessions-area bytes (the owners of its lines that the ledger's
rules place in `sessions`), parted by the crate of the line: `wz_session_core` is L3, `wz_capi_coop`
is the cooperative engine (`deploy/fact_owners.json` places the crate in L0; the ledger's rules
place all of it in `sessions`). A body is given to the fact its function works on (its name, and
for the large ones its lines). The listed bodies hold 45,370 B of the client's 55,594 and 159,557 B
of the api's 192,564; the rest are bodies outside the two modules the filter names (the put's send
place 1,458, endpoint text, the runtime cells), which no step below claims.

## 2. The map

Bytes are sessions-area bytes, L3 / engine. "zenoh-pico" is the size register's family of the same
job in the sessions area (`docs/size/README.md`, read 2026-12-10), client / api, a reference for
scale and not a cut of the same bodies.

| fact | owner | held now | client L3 / engine | api L3 / engine | zenoh-pico family | folded by |
|---|---|---|---:|---:|---|---|
| F1 the session's own declarations: the row, the key step, the admission, the refusal taken back, the undeclaration and the holds it gives back | L3 | L3: `SessionTables::declare` 3,116, `undeclare_row` 1,272, `declare_keyexpr_on` 701, `admit_listener` 654, `admit_key` 604, `declare_own` 462, `write_listener` 325, `number_and_hold` 306; engine: `Session::declare_row` 2,075 (1,460 its own lines), `declare_filtered` 468, `declare_entity` + `declare_on` 378, `remove_row` 466, `declare_filter_matching_listener` 714, `unwatch_filter` 322, `acquire_keyexpr_on_links` 302, `undeclare_row_as` 276, `key` 237, `unwatch` 177, `release_keyexpr` 136, `give_back_refused` 98, `let_go_of_keyexpr` 87, `retract_keyexpr` 86, `take_entity` 73 | 11,368 / 5,983 | 16,723 / 12,749 | declare 4,763 / 5,544 | L3-1 |
| F2 what each face's peer holds of them, and the writer that tells it the difference (the replay, the transfer, the groups' tell) | L3 | L3: the told sets (`session_tables::told`); engine: `replay::at_once::tell_rows` 1,209, `send_change` 323, `transfer` 316, `at_once::send` 269, `tell_keys` 262, `declared` 239, `retracted` 195; api adds `answer_owed` 1,357, `declared_value` 611, `OwedSend::send_to` 327, `group::tell_group` 889 (section 4: `tell_faces` and `settle_groups`, first read here, are not F2) | 1,222 / 1,751 | 3,602 / 8,802 | interest-replay 5,824 / 8,092 | L3-2 |
| F3 which faces a put goes to: the write filters' verdicts and the plan of a put | L3 (the verdicts and the plan), L2 (each face's send) | L3: `planned_put`, `keep_plan`, `judge_filter`, `filter_verdicts` (in the bodies below); engine: `put_on_dial` 1,423, `decide_put` 1,403, `let_go_moved` 994 (`publish_verdicts_at`), `put_on_links` 644, `next_peer` 388, `pin_walk` 325, `keep_write_filter_plain` 295, `read_matching` 264, `write_filter_active` 213; api `put_on_faces` 2,961 | 2,147 / 4,509 | 3,987 / 8,644 | publish-tx 518 / 534, matching 2,848 / 3,227 | L3-3 |
| F4 what a peer declared, and the delivery of what it sends to the session's rows | L3 | L3: `dispatch_declare_record` 1,083, `RemoteDeclTable::apply_declared` 357 and `apply_undeclared` 281, `PinReach::reaches` 393; engine: `hand_lent_push_held` 1,287, `deliveries::hand` 571, `take_record_apart` 343, `call_pinned` 154 | 3,043 / 1,643 | 5,213 / 3,329 | inbound 2,903 / 3,143 | L3-4 |
| F5 a get, its legs, its replies; a query and its answers | L3 | api only: L3 9,749, engine `get_on` 6,379, `retire_gets_by` 2,838, `hand_reply` 1,698, `pin_request` 1,691, `run_peer_queryable` 1,226 | - | 9,749 / 10,933 | query 1,174 / 15,871 | L3-5 |
| F6 a group's members and its step | L2 (the group a face of the one transport) | api only: `group_step` 3,542, `join_group` 1,937, `build_answered_join` 1,248, `note_member` 1,029, `retract_member` 929 | - | 4,230 / 6,502 | multicast 0 / 83 | twin-sessions' lane |
| F7 the open and the close, the region | L0 (the region's reservation), L3 (its rows' plan) | engine: `assemble` 2,047, `open::region::lend_session` 815, `open_links` 592, `close` 494 | 315 / 5,019 | 1,545 / 10,318 | open-close 2,374 / 3,266 | not L3 (section 3) |
| F8 a face's read and its link's life | L0 / L2 | engine: `direct::look` 909 and 870, `place_link_session` 781, `row_turn` 631, `link_wait` 387, `engine_of` 378; L3 crate: `drive::fragment_in_face` 729; api `look` 5,872, `pump` 3,748, `session_turn` 3,147 | 2,181 / 5,128 | 5,828 / 23,964 | read-turn 0 / 3, peers 2,633 / 2,924 | not L3 (section 3) |

What the rows say:

- F1 is the largest fact held by both layers: the client's 17,351 B against zenoh-pico's 4,763 for the
  family. The engine's half is not a second table: it is the declaration's protocol run outside the
  tables, which carries the declaration across the boundary in values of its own (`NameAsk` built in
  `declare_row`, 220 B on that one line; `KeyNamed`, `RowMade`, `RowOrder`, `FilterAsk`,
  `StatedNaming`), asks the tables to take back what it then refuses (`untell_named`,
  `take_back_row`, `give_back_refused`) and removes a row by its own bodies over the tables'
  (`remove_row`, `take_entity`, `unwatch_filter`, `let_go_of_keyexpr`, `retract_keyexpr`).
- F2's state is L3's already (the told sets); its writer is the engine's. F3's verdicts are judged by
  the engine over L3's rows (`publish_verdicts_at`).
- F7 and F8 are not L3 facts. They are in the sessions area because the ledger's rules place the whole
  of `wz_capi_coop` there, while the fact register places the crate in L0. Moving them to the crate
  of their layer changes the area of their bytes and not the image; it is section 3's question, not a
  step of this lane.

## 3. The engine's driver and transport code, counted in its layer's area

The ledger's rules placed every module of `wz_capi_coop` in `sessions`, while
`deploy/fact_owners.json` places the crate in L0 and names in it the facts of the read task, the
wait set, the region and the stack. Facts F7 and F8 were read as session excess they are not. By the
coordinator's decision of 2026-12-15 the ledger counts the engine's modules in the area of their layer,
in a commit before L3-1, so that a step's reading is not mixed with a change of the rule:

- driver (L0): the region (`arena`, `held_memory`, `image`), the stack and the host's links
  (`look_up`, `tls`, `quic`, `host_group`, `host_serial`, `host_unixpipe`), the read task, its
  seat and its waits (`engine::{seat, leader_seat, owners, runtime_variable, path_tasks,
  push::repeats, room_wait, owed, parked, driven}`);
- transport (L2): the read of each face's link session with its dials and its handshakes
  (`engine::direct`, the facts link-lifecycle and link-session), the faces and what their links
  said (`engine::{faces_added, standing, transport}`), the groups (`engine::group`) and the
  keep-alives (`engine::{lease_task, lease_turn, keep_alive_judge}`), where zenoh-pico counts its
  read and lease tasks, its peers and its multicast (`src/transport`).

What stays in `sessions` is the engine's session work: `engine` itself (the declarations, the open's
assembly of the tables, the close), `engine::{replay, told, registry, push, open, ...}`. A module is
placed whole, so a body of session work in a moved module (`group::tell_group`, the group's tell of
the declarations) counts in transport until its step moves it into L3, where it counts in sessions.
The ledger's `transition` named each moved rule, its `rebased` record written from one build of
that commit, until a hosted run had read both boundaries.

The same rule places the session core's multicast session in transport (coordinator, 2026-12-15): the
group's member table and its rows (`multicast_dispatch`, `multicast_peer_rows`, `member_row`), the
machines of the group's session and of each member (`session_fsm_multicast`, `multicast_peer`), the
group's step (`group_step`) and the scope of each member's declarations (`multicast_member_scope`),
beside their receive, send, JOIN and counters, which transport already counted. They are L2 code
that lies in the L3 crate; zenoh-pico counts the same work in `src/transport/multicast`. F6's
remainder in sessions is read again on that boundary.

F1 overlaps the unmerged branches `pico-declare-hold` and `pico-declare-send` (2026-12-13/14). Their
own size receipts read them growing: from main at `6e81be7263` to `10c3141d24` nostd +683, pdef
+2,471, api +2,092, then -187, -1,198 and -736 at `7b260fc2f1`. Taken by cherry-pick onto main they
grew each image (section 4), so L3-1 is built from main and takes none of them.

## 4. Steps and their acceptance

Each step builds the new body and deletes the old path on the same branch, keeps every existing test
green, and writes a red-first test for each moved behaviour. Acceptance is read by the coordinator on
the step's tip against its merge base: the size verdict's four images (nostd, pdef, api, ship) each at
or below the base, and the sessions area's explain as stated. A step whose reading does not fall is
not landed; its bodies are read by line and fixed.

L3-1's acceptance is set by the structure it builds, not by a margin over its base: the engine's half
of F1 is the declaration's protocol run outside the tables, so the step that moves it holds no more
of it in the engine than the door. A branch that carries the old split over in new places (the
unmerged branches of section 3, taken by cherry-pick on 2026-12-15 at `ff1921d35f`, grew each
image: nostd +640, pdef +100, api +216, ship +1,924) is not the step.

| step | structure | deletes | accepted when |
|---|---|---|---|
| L3-1 | F1 in L3: `SessionTables::declare(order)` and `SessionTables::undeclare(row)` are the declaration's and the undeclaration's one body each (key step, admission, row, a refusal taken back inside, holds given back, the retraction owed in the told sets and answered by value); the engine keeps one door each: the closing check, the lock, the order handed over whole, the sends of what L3 answers, and what is let go of after the lock | engine: `declare_row`, `declare_on`, `declare_filter_on`, the per-kind `declare_entity`/`declare_filtered` bodies as separate builders of an order, `Declarations::{remove_row, take_back_row, take_entity, unwatch_filter, let_go_of_keyexpr, give_back_refused, retract_keyexpr}`, `RowOrder`, `FilterAsk`, `RowMade`, `NameAsk`, `KeyNamed`, `StatedNaming`; L3: `untell_named` and `give_back_named` as entries the engine calls, `undeclare_entity`/`undeclare_retracted` as separate entries | the engine's F1 bytes one door each of a few hundred B (client 5,983 now, api 12,749): client sessions -5,000 B or more (49,582 to at most 44,582 on the rebased rows of section 3), api -10,000 or more (155,986 to at most 145,986), on-use and peer sessions -5,000 or more each; the four images each at or below the base |
| L3-2 | F2's writer in L3: one `write_owed(at, sink)` over the told sets, the engine its caller where a take is let go and a face comes up | `replay::at_once::{tell_rows, send, declared, retracted}`, `send_change`, the api's `tell_faces`, `answer_owed`, `settle_groups`' telling | client sessions -800 or more, api -3,000 or more; set once L3-1 is read |
| L3-3 | F3's judgement in L3: `judge_filters` and the put's plan in the tables; the engine sends each face's leg | `publish_verdicts_at`'s judgement, `decide_put`'s reading of the rows, the per-form `put_on_*` walks | set after L3-2 |
| L3-4 | F4: one record hand from L3's dispatch to the rows' callbacks | `take_record_apart`, the engine's per-kind hands | set after L3-3 |
| L3-5 | F5 (api): the get one row with its legs in L3 | the engine's holders of a get | set after L3-4 |

The figures of L3-2 onward are fixed again on the tip that L3-1 leaves, before their code.

L3-2 is held as a debt (coordinator, 2026-12-15). Read by its bodies, F2 is below zenoh-pico's
family in both images: about 2,700 B on the client against 5,824 and about 5,500 on the api against
8,092. The api's `tell_faces` (3,529, the connectivity watchers' hand-out of the faces' changes)
and `settle_groups` (1,208, the groups' open) were first read into its row and are not F2. Both
images are built `wz_told_at_once`, so the kept form's `write_owed` is in neither. The one
writer of both forms (`write_declared` beside `write_owed` in `wz-session-control`, the
at-once walk deleted from the engine) is kept on the branch `l3-2a-writer` at `2b3ed2100e`.
It deletes a second path at about neutral bytes, so it waits until F1 is done.

The lanes (coordinator, 2026-12-15): this lane carries L3-1 and L3-2; L3-3 goes with the put's
structure (perf-tx-struct-1215), L3-4 with the receive's (perf-rx-struct-1215), and L3-5 with the
get's (sz-get-1215). What L3-1 and L3-2 are judged by together is the area against zenoh-pico's
family: F1 and F2 now 20,324 B on the client against zenoh-pico's 10,587 (declare 4,763,
interest-replay 5,824), and 41,876 on the api against 13,636; the target is at or below
zenoh-pico's, the structure's estimate about 9,000 on the client. L3-1 is built in this order,
each step deleting an old path whole: (a) the undeclaration one body (`SessionTables::undeclare`
with `settle`, the engine's `undo` and `tell_gone`), a key's hold given back and a filter's
going by the same body; (b) the declaration one body, the order handed to the tables; (c) the key
step and the admission each one body inside L3.

Folded on 2026-12-16 (b), (c) and the refusal given back by key: built over (a), they grew every
image. By symbol, on nostd, pdef, api and ship, the declaring bodies read +2,093, +2,825, +3,012 and
+4,289 and the give-back +338, +301, +336 and +801, because `declare_row` took the engine's
branches in as one more body per order form and deleted none of the same size. Only (a) is kept, on
its own branch. (b) is designed again from the relation of rows, with the order's forms gone first.

(b1), the first step of (b), takes the order's naming forms away first. The door hands the tables
one `DeclareOrder` whose key is stated as its caller states it (`KeyStated`: the caller's
declaration, or the entity's own cut with its hold, its announcement and its key gate), and the
tables cut and measure the key inside the take (`DeclareOrder::cut`). What a refusal before the
key step is read at (closed, a rule the build does not read, a kind it keeps no row of) is the
tables' (`DeclareOrder::refused`), and so is the retraction an entity's kind names
(`RowAsk::retract`). Deleted: `StatedNaming`, `KeyNaming`, `OwnKey`, the engine's
`refused_at` and `RowOrder::retraction`. Left for the next steps of (b): `RowOrder`,
`FilterAsk` and `RowMade`, whose parts the take still reads in the engine (a filter's Interest
asked by the session's peers, a subscriber hosted by the router, a liveliness subscriber's
history), and `declare_row` itself, which goes when they do.

(b2) takes the engine's two answer forms away: a write filter's order carries the Interest it
asks and whether it asks only while some peer is a router (`routed`, read under the take), so
`FilterAsk` goes; the declaration answers the tables' `Made` beside the entity, so `RowMade`
goes.

(b3) hands the tables' own order: each door makes the `DeclareOrder` (`Session::order_of`) and the
tables' `RowAsk`, an entity's ask in the door's place, which the door lets go of past the lock,
or a write filter's (`filter_row`), whose order carries beside the row its router rule and how
the caller's key names it for the groups. `RowOrder` and its readers go. Left of (b):
`declare_row` as the engine's one door, whose take still reads the router's hosting, the
liveliness subscriber's history, the aggregates and the matching listeners off the order; the
next step answers those from the tables' `Made` and leaves the door the lock and the sends.

(b4) takes a write filter's Interest into the tables: the order states how the Interest names the
key and when the faces are asked it (`Asking`: never, always, or while some peer is a router,
read under the take through `router_among`), and the tables decide whether the row asks
(`write-filter-scope`, then the router rule) and answer the name each group is asked by
(`Made::interest`). `routed` and `named` leave `RowAsk`, and the engine's own read of the
group scope goes, as does `entity_table`: whether a declaration moves a matching listener is
read off the row's table once it stands. `order_of` is one out-of-line body for the three doors.
Left of (b): the router's hosting, the liveliness subscriber's history and the aggregates, which
the take still reads off the entity's ask.

(b5) takes the take's reads of the entity's order away: the declaration answers what the row
keeps beside its callback (`Made::listener`: kind, origin, completeness, history), which the
router's hosting (`hosted_as`) and the liveliness subscriber's history read once the row stands,
and the tables ask the session beside them (`DeclareSide`, the engine's `TakeSide`) whether a
router is a peer and which aggregate an entity stands on, marking the subscriber untold or the
publisher's filter unasked themselves. Deleted: the engine's `listener` read, its `hosted`,
`subscribed` and `asks_now` reads and its aggregate lookup under the take. `name_key` is
out of line again, a body apart from the row's. A write filter declared on a caller's key names
its Interest as the wire names the key, to the faces and to the groups alike: the order's ask
says only whether one is asked and whether its answer is aggregated.

The boundary with the declarations' telling (decl-sync, 2026-12-17): the tables' side of rows,
keys, admission and retraction is this lane's; telling a made row to the links (`replay`,
`at_once`, `told`, `owed`, `write_retraction`) is decl-sync's, and the seam is one call
into `told_now`, `retracted` or `owe_face`, whose inside this lane does not change. Read on
the size ledger's explain of 2026-12-17, the telling bodies inside the declarations' family are
110 B on the api, 79 on the peer and 82 on the client, and wz is below zenoh-pico in the
interest-replay family (api 3,209 against 7,301; peer and client 2,477 and 2,509 against 5,173):
L3-1's bytes are in the tables' side.
