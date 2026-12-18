# The sessions area's "rest" cell, body by body: a map of its work and its owners

Status: reading, 2026-12-18, lane `rx-deliver-1218`. Nothing was built, run or measured by this
lane. Every figure is read from the explain report of main `40e52bfc` that the coordinating session
ran for `pico-api-coop-nostd`, `pico-client-coop-nostd` and `pico-peer-coop` (`size_ledger_gate.py
--explain --lines '.'`, zenoh-pico pin `6a881c21dad1`), bytes given as api / client / peer. Every
estimate is marked as one. The register's families and steps are read at origin/main `4ef2afe75a`.

The cell is `sessions` / `rest`, kind `unread`: the sessions area's bytes that no family of
`deploy/size_register.toml` places. Its reading in `deploy/size-steps/readings` is of `59a1f16e3d`
(2026-12-15): wz 17,288 / 3,914 / 7,998 against zenoh-pico 1,080 / 716 / 716, the largest cell no
step reads. That reading is older than the families. Read by the families main holds now, the same
cell of `40e52bfc` is wz 3,362 / 721 / 849 against zenoh-pico 0. The cell's bytes did not go: twelve
families read them now, and the reading shows that at its next refresh.

## 1. Method

- **A body's family** is `size_register_gate.py`'s `family_of`: the first family whose areas hold
  `sessions` and one of whose patterns matches the body's name (a wz name read by
  `size_ledger_gate.generic_key`); no match is `rest`. A body's bytes are those the report places
  in the sessions area.
- **The cell of 12-15** is the bodies of `40e52bfc` that the families of `59a1f16e3d` leave in
  `rest`: wz 15,976 / 2,760 / 5,975 (119 / 51 / 72 bodies), zenoh-pico 966 / 638 / 638. It is short
  of the reading's 17,288 / 3,914 / 7,998 by the bytes `59a1f16e3d` to `40e52bfc` moved.
- **Where a body is now** is `family_of` with the families of origin/main.
- **An owner** is a step of `deploy/size-steps/register/` not landed, folded or withdrawn whose
  `deletes` names the body (its type and method, or its trait and method). A lane is read as alive
  only from its branch or worktree in this clone; one with neither is said so, not judged.

## 2. Where the cell's bodies are now

| family (kind) | wz | zenoh-pico | wz named by a step | wz bodies (largest, B) | zenoh-pico bodies (largest, B) |
|---|---:|---:|---:|---|---|
| `rest` (unread) | 3,362 / 721 / 849 (21) | 0 | 182 / 131 / 131 | `Telling::read_row` 1,269, `ListenerGate::tell` 467, `StatePlaces::faces` 297 | - |
| `connectivity` (P) | 3,037 / 0 / 0 (2) | 100 / 0 / 0 | 2,706 / 0 / 0 | `Session::tell_faces` 2,706, `z_info_links` 331 | `z_info_links` 48, `z_info_transports` 20 |
| `publish-tx` (P) | 2,765 / 666 / 666 (26) | 79 / 79 / 79 | 809 / 0 / 0 | `RequestLeg::send_on` 590, `Session::send_by_passes` 570, `Session::wait_links_room` 181 | `z_internal_sample_check` 59, `_z_push_body_encode` 17 |
| `scouting` (P) | 2,257 / 0 / 2,257 (10) | 0 | 1,949 / 0 / 1,949 | `scout_port::open` 840, `Scouting::step` 487, `Scouting::begin` 302 | - |
| `open-close` (PM) | 1,350 / 470 / 1,027 (14) | 220 / 220 / 220 | 79 / 8 / 31 | `session::place_session` 396, `FaceLinks::take_row` 306, `OpenError::from` 152 | `_z_session_weak_upgrade_if_open` 133, `z_session_drop` 50 |
| `read-turn` (P) | 1,177 / 593 / 614 (20) | 0 | 0 | `RowRecord::hand` 281, `LentRecords::take_record_apart` 155, `drive::unit_out_of_step` 119 | - |
| `query` (P) | 1,094 / 0 / 0 (8) | 196 / 129 / 129 | 294 / 0 / 0 | `direct::keep_final` 271, `Session::end_hold` 255, `ResponseWriter::write_layout` 229 | `_z_err_encode` 77, `_z_flush_pending_queries` 67 |
| `text` (P) | 290 / 0 / 81 (2) | 0 | 0 | `pico_time_range::parse` 169, `integer_text::read_signed` 121 | - |
| `tasks` (P) | 199 / 0 / 0 (3) | 0 | 0 | `zp_start_read_task` 163, `zp_read_task_is_running` 31 | - |
| `payload` (P) | 186 / 0 / 0 (4) | 0 | 46 / 0 / 0 | `bytes::lend_runs` 87, `object_slot::give_back_lent` 46 | - |
| `peers` (P) | 180 / 114 / 154 (6) | 0 | 112 / 84 / 124 | `FaceLinks::lose_link` 93, `LinkRooms::take_place` 38 | - |
| `lease` (P) | 43 / 27 / 27 (1) | 0 | 0 | `Timing::settle_ledger` 43 | - |
| `inbound` (P) | 33 / 166 / 297 (5) | 0 | 0 | `pull::lend_view` 232 (peer), `drive::refuse_frame` 12 | - |
| `declare` (PM) | 3 / 3 / 3 (2) | 364 / 203 / 203 | 0 | `SlotObserverOf::declarations_of_record`'s closures | `z_subscriber_keyexpr` 170, `z_publisher_id` 59, `z_subscriber_id` 59 |
| `matching` (P) | 0 | 7 / 7 / 7 | 0 | - | `z_publisher_get_matching_status` 7 |
| total | 15,976 / 2,760 / 5,975 | 966 / 638 / 638 | 6,177 / 223 / 2,235 | | |

zenoh-pico's 966 B were all placed by other families since: no zenoh-pico body of the sessions area
is left in `rest`.

## 3. What is left in `rest`, and where it belongs

| body | wz | read as | the family it belongs to | why |
|---|---:|---|---|---|
| `<SessionState as Telling>::read_row` | 1,269 / 0 / 0 | the faces' row reader (`wz-capi-coop/src/engine/told.rs` 872 B by line, the group members' 355 and `multicast_dispatch.rs` 243) | `connectivity` | the row reader of the faces' tell and of a listener's history (`sessions-map.md` section 4.1); the family's patterns name `session_tables::told::`, not the engine's `told` |
| `ListenerGate::tell` | 467 / 0 / 0 | a listener called with a told row (`face_listener_rows.rs` 401, `connectivity.rs` 221 by line) | `connectivity` | `face_listener_rows` is no family's pattern |
| `ListenerGate::retire` | 269 / 0 / 0 | a listener let go | `connectivity` | as above |
| `StatePlaces::faces` | 297 / 0 / 0 | the listener gates and the face plane's order written at the open (`face_listener_rows.rs` 211, `face_plane.rs` 78 by line) | `connectivity` | its bytes are the gates' |
| `DirectFace::lookup_turn` | 233 / 0 / 233 | the dial walk's lookup | `scouting` | the family names `look_up::` and `Lookup::`, not the turn |
| `zp_read`, `zp_spin_once` | 0 / 97 / 99 | the program's read and spin | `tasks` | zenoh-pico's side of the family names them, wz's does not |
| `push::put::leg_outcome` | 0 / 131 / 0 | a put leg's outcome | `publish-tx` | the family's `put_leg` does not match `put::leg` |
| `EntityHandle::key_loan`, `LentDeclaration::lay` | 124 / 0 / 0 | a declared entity's key | `declare` | - |
| `process_limits::snapshot::take` | 46 / 0 / 0 | the limits read at an open | `open-close` | - |
| the engine's own: `Session::standing` 171 / 151 / 151, `router_among` 155 / 143 / 146, `Placer::vacant` 87, `Session::look_input` 51, `Shared::last_placed_retiring` 46 / 26 / 26, `Session::order_of` 44, `Order::hold` 39, `Session::with_places` 36 / 35 / 35, `StateRegion` 28, `Session::close_row` 0 / 7 / 0 | 657 / 493 / 517 | the session's rows, its standing and its lock | stays `rest` | work of no one job |

Two groups of bodies a family reads belong to another job:

- `<RequestLeg as LegAfterTake>::send_on` 590 / 0 / 0 and `::on_no_link` 58 / 0 / 0 are a get's
  request legs, placed in `publish-tx` by its pattern `LegAfterTake`, the trait a put's legs take
  too. They are `query`'s.
- `ReachEngine::fan_ended` 130, `ReachEngine::reach` 42, `reach::clear_row` 70 and
  `reach::let_go_unfilled` 11 (api) are placed in `publish-tx`; `engine::reach` serves a get's
  replies too, so their family is to be read from their callers, not here.

With those moves the cell is wz 657 / 493 / 517 against zenoh-pico 0, and `connectivity` takes
2,302 / 0 / 0 more. The patterns are the register's to change; this map proposes them and changes
none.

## 4. The owners

| family | wz from the cell | rows naming a body (owner, status) | named (B) | lane in this clone |
|---|---:|---|---:|---|
| `connectivity` and the 2,302 of section 3 | 5,339 / 0 / 0 | OL-8f `tell_faces` (`ws-conn-1216`, not-started) | 2,706 | `ws-conn-1216`: no branch, no worktree |
| `publish-tx` | 2,765 / 666 / 666 | WP-4 `send_by_passes`, `wait_links_room` (`perf-tx-struct-1215`); GQ-2 `on_no_link` (`perf-tx`) | 809 | `perf-tx-struct-1215` last 2026-12-16 |
| `scouting` | 2,257 / 0 / 2,257 | OL-8i `Scouting::step`, `begin` (`preset-scout` on main; taken over by `rx-deliver-1218`, `scout-one-look.md`); WW-S `scout_port::open`, `drain` (`unowned`); WS-3 `Taker::take` (`ws-text-scout-1216`) | 1,949 | `rx-deliver-1218` alive |
| `open-close` | 1,350 / 470 / 1,027 | OL-8j `end_with_links` (`ws-conn-1216`); PR-2 `let_go_links` | 79 / 8 / 31 | `ws-conn-1216`: none |
| `read-turn` | 1,177 / 593 / 614 | none | 0 | - |
| `query` | 1,094 / 0 / 0 (1,742 with the request legs) | OL-8j `write_layout`, `end_held` (`ws-conn-1216`) | 294 | `ws-conn-1216`: none |
| `rest` left | 657 / 493 / 517 | OI-Z `Placer::vacant` (`session-open-s1c-1216`, branch); DT-7 `order_of` (`decl-table-1218`); l3-W1, l3-W2 `look_input` (`l3-readturn`) | 182 / 131 / 131 | - |
| the other six | 934 / 310 / 562 | WW-P1 `give_back_lent`; PR-2 `lose_link`; WW-ROW-R4 the faces' `OnLink` | 158 / 84 / 124 | - |

The steps that name `rest` in their `families` with no body of it named are `ws-conn-1216`'s OL-4b
(2,000 to 3,000), OL-5 (3,000 to 6,000) and OL-8j (1,758 to 1,790), and `own-kernel-1217`'s OK-2 to
OK-4b (0 to 326 together). OL-4b and OL-5 cut across every family; their bytes are counted inside
the families, not added to this cell.

One body, one row, was broken once: `send_by_passes` was named by WP-4 and OL-8d; OL-8d names it no
more, as WP-4's design names the structure that replaces it (`win-peer.md` section 5.4) and OL-8d
is a budget. S1R-8's `let_go_link` is `DirectFace::let_go_link`, not `Session::let_go_links`,
which `s1-link-life-owner.md` keeps as the read's let-go and PR-2 alone names. A second comes with
the scout's branch (`scout-rx-1218`), whose OL-8i names `Taker::take` as WS-3 does.

## 5. The largest works no live step names

The causes are hypotheses read from the line table and the source at `40e52bfc`; nothing was
measured.

### 5.1 The faces' tell and their listeners, 5,339 / 0 / 0 against zenoh-pico 100 here

`connectivity` with the 2,302 of section 3, only in the api image (the client and the peer build no
connectivity listener). Named: `tell_faces` 2,706, by OL-8f, whose lane has no branch and no
worktree in this clone; the coordinating session withdrew its companion row-view step OL-2d on
2026-12-18. `sessions-map.md` section 4.1 reads the work body by body:

- the row reader `read_row` is written three times, out of line (743 by line) and inlined into
  `tell_faces` (839) and `connectivity::declare_listener` (760);
- a listener's history asks for one row per lock and per walk (`announced_face_link_at`);
- `ListenerGate::tell` and `retire` each take a listener out of its slot under the gate's lock and
  drop it there (`face_listener_rows.rs` 200 to 206 and 233 to 238 by line, 177 and 162 B).

Hypothesis (estimate): one out-of-line row reader called by the tell and by a history read as one
walk under one hold, about -1,500 to -2,000 (section 4.1 of `sessions-map.md`), and one take of a
listener out of its slot for the tell and the retire, about -150 to -250. Together about -1,650 to
-2,250 on the api image, 0 on the others.

### 5.2 A put's and a get's sending, 2,765 / 666 / 666 against zenoh-pico 79

Named 809, the largest body by two rows of two lanes (section 4). Unnamed: a get's request legs 648
(section 3), the batch's buffer `EncodeBuf::append` 175, the region a link's send lends
(`TxRegion::lend`, `discard`, `lend_clear`: 284 / 224 / 224) and the reach of a fan (`reach`, 253
in api). `links-map.md` reads the same work (TX) as owned by no live step. Hypothesis: `TxRegion`'s
three bodies are one record's life, lend and end, written apart where one body with the end as its
argument would do; about -100 to -150 on each image. Not estimated further here: the TX work is
`links-map.md`'s.

### 5.3 The read turn's records, 1,177 / 593 / 614 against zenoh-pico 0 here

Named by no row. `RowRecord::hand` 281 and `RowRecord::new` 56 / 26 / 26 hand a row's record to
its reader; `LentRecords::take_record_apart` 155 / 136 / 136, `drive::unit_out_of_step` 119 / 122 /
122, `drive::end_unread` and `drive::control_unit` read one unit of the turn. zenoh-pico reads the
same in `_z_handle_network_message` and `_z_unicast_handle_message`, which its transport area holds.
No hypothesis here: the read turn's work is `b1-read-turn.md`'s, and these are the bodies its rows
do not name yet.

## 6. What the map does not say

- The figures of the 12-15 reading are not read again: the bodies are `40e52bfc`'s.
- Section 3 proposes family patterns; it changes no ceiling and no reading.
- Whether a lane is alive is read from this clone's branches and worktrees only.

## 7. The cell read again for OL-8j, 2026-12-18

Read from the explain reports of main `3123ff3d5f` with the families as the register holds them
after the patterns of section 3 landed: the sessions `rest` cell is 2,055 / 1,122 / 1,146 B (api,
client, peer) against zenoh-pico's 0, thirteen bodies, each the work of a family its patterns did
not name. Named by these patterns (`deploy/size_register.toml`), they leave the cell at 0 / 7 / 0:

| body | api / client / peer (sessions) | family | why |
|---|---:|---|---|
| `Session::order_of` | 555 / 555 / 555 | `declare` | the one order every door hands the tables' declaration |
| `face::write_end` | 422 / - / - | `text` | a face's locator text, either end, as the faces' rows write it |
| `Session::walk_read` | 227 / 185 / 185 | `read-turn` | the one walk of a link's records |
| `Session::read_dialled` | 192 / - / - | `text` | the dialled endpoint's text, lent |
| `Session::standing` | 171 / 151 / 151 | `declare` | the row an entity's word names |
| `engine::router_among` | 155 / 143 / 146 | `matching` | whether a peer is a router, for the answer and a write filter's rule |
| `Session::read_listen` | 113 / - / - | `text` | a listened endpoint's text |
| `Session::look_input` | 51 / - / - | `read-turn` | the read's look at a link's input |
| `kept::Shared::last_placed_retiring` | 46 / 26 / 26 | `open-close` | the last hold of a placed session let go of |
| `face_plane::Order::hold` | 39 / - / - | `connectivity` | a change of a face held for its watchers |
| `Session::with_places` | 36 / 35 / 35 | `open-close` | the session's places, lent |
| `region::StateRegion::place` | 28 / - / 28 | `open-close` | the session's state placed in its region |
| `RuntimeTables::laid_runtime` | 20 / 20 / 20 | `open-close` | the runtime laid in its tables |

The same patterns move these bodies' bytes of the transport and driver areas too (`look_input`
1,576 B of api transport, `laid_runtime` 268 B of each case's driver, `write_end` 222 of api driver,
`walk_read`, `read_dialled`, `standing`, `router_among`, `with_places`, `last_placed_retiring`),
and no body of any other family. So OL-8j, REST to its bound, has no body left to delete: its
estimate's `ResponseWriter::write_layout` and `RequestWriter::write_layout` are the codec area's
now, and `end_held` and `end_with_links` are not in the cell. It is withdrawn by this reading; the
bodies' bytes are their families' cells', counted by the steps that reach those.
