# The sessions remainder: what the coop cases carry over zenoh-pico, by body and by step

Status: design, 2026-12-08, on the coordinator's reading of main at `dda08e6d88` (size ledger
`--explain`, the four cases of `docs/size/readings/size-closure-ledger.md` section 5). Size lane. Nothing here was
built or measured by this note: every byte is a body of that reading, and every range an estimate.

## 1. The reading, by job

Each case's sessions bodies (wz) and zenoh-pico's (pico) of the same build, split by the job the
body does, read off its name first and its owner second (`put`, `send`, `write` ... is the send;
`declare`, `register`, `resource`, `interest`, `keyexpr` ... the declarations; `open`,
`endpoint`, `locator`, `close` ... the open; `look`, `turn`, `pump`, `handle`, `trigger` ... the
receive; `filter`, `verdict`, `matching` the write filter; the rest is "other"). The split is a
reading aid, not an owner rule: the ledger's areas and jobs are unchanged. wz / pico:

| case | declare | send | open | receive | filter | other | sessions |
|---|---:|---:|---:|---:|---:|---:|---:|
| client-nostd | 22,298 / 9,192 | 16,735 / 4,554 | 10,557 / 5,487 | 7,417 / 3,925 | 4,728 / 3,040 | 7,650 / 1,310 | 69,385 / 27,508 |
| client-nostd-on-use | 23,464 / 9,192 | 16,590 / 4,554 | 10,548 / 5,487 | 7,502 / 3,925 | 5,006 / 3,040 | 12,846 / 1,310 | 75,956 / 27,508 |
| peer | 22,945 / 9,192 | 15,847 / 4,693 | 17,584 / 5,809 | 15,727 / 3,925 | 4,700 / 3,040 | 19,782 / 3,733 | 96,585 / 30,392 |
| api-nostd | 54,599 / 18,050 | 33,233 / 8,383 | 29,467 / 6,644 | 44,604 / 9,608 | 5,227 / 3,426 | 91,820 / 10,306 | 258,950 / 56,417 |

The client carries 41,877 B over zenoh-pico in sessions, and its other areas make most of that back
(section 5.1 of the ledger). zenoh-pico's send is two rows of its sessions (`_z_write` 328,
`_z_send_declare` 76) and the rest is its transport's; wz's send place and transmit ring are
sessions owners, so the send's gap is partly an owner line, not code zenoh-pico does not have.

## 2. The largest bodies

### 2.1 The client, 30 bodies (35,663 B of 69,385)

The step column names the written step whose "deletes" names the body (`api-one-body-per-job.md`
section 3: A1 to A7, SP1 to SP3, H3 to H7, K1x, E2x; `link-tx-ring.md` LK2-U S5;
`d4r-group-receive.md` D4r); "none" is a body no step names. pico is zenoh-pico's body of the same
work in the same build.

| # | body | B | job | step | pico |
|---:|---|---:|---|---|---|
| 1 | `declare_row` | 4,641 | declare | A1 (H5, H6) | `_z_register_subscriber` 657, `_z_register_subscription` 623, `_z_declare_subscriber` 178 |
| 2 | `engine::lend_session` | 2,238 | open | A5 | `_z_session_init` 369 |
| 3 | `put_legs::{closure}` | 2,233 | send | A3 | `_z_write` 328 (the three rows of the put) |
| 4 | `assemble` | 1,995 | open | A5 | `_z_open` 353, `_z_open_locators` 427 |
| 5 | `undeclare_row` | 1,879 | declare | A1 (H5, H6) | `_z_undeclare_subscriber` 473 |
| 6 | `put_on_links` | 1,781 | send | A3 | as row 3 |
| 7 | `decide_put` | 1,532 | send | A3 | as row 3 |
| 8 | `hand_lent_push_held` | 1,354 | send | A2 | `_z_trigger_subscriptions_impl` 1,527, shared with the receive |
| 9 | `write` | 1,187 | send | LK2-U S5 | - (transport area: `_z_send_n_msg`) |
| 10 | `look` | 1,058 | receive | E2x, A2 | `_z_handle_network_message` 635 |
| 11 | `declare_filter_matching_listener` | 995 | filter | A1 (H5, H6) | `_z_write_filter_create` 895 |
| 12 | `declare_keyexpr_on` | 983 | declare | K1x | `_z_declare_resource` 273, `_z_register_resource_inner` 621 |
| 13 | `admit_listener` | 940 | declare | A1 (H5, H6) | inside `_z_register_subscription` |
| 14 | `unwatch_filter` | 870 | filter | A1 (H5, H6) | `_z_write_filter_session_unregister` 311, `_z_write_filter_clear` 241 |
| 15 | `send_on_links` | 855 | send | LK2-U S5 | - (transport area) |
| 16 | `send_as` | 848 | send | LK2-U S5 | - (transport area) |
| 17 | `place_link_session` | 834 | open | A5 | `_z_open_connect_locator` 1,138 |
| 18 | `look` | 824 | receive | E2x, A2 | as row 10 |
| 19 | `dispatch_declare_record` | 798 | declare | K1x | `_z_interest_process_declares` 693 |
| 20 | `session_tables::admit_key` | 783 | declare | K1x | inside `_z_register_resource_inner` |
| 21 | `chain_from` | 773 | send | LK2-U S5 | - (transport area: fragmentation) |
| 22 | `row_turn` | 761 | receive | E2x, A2 | `_z_handle_request` 538 |
| 23 | `declare_entity` | 748 | declare | A1 (H5, H6) | `_z_declare_subscriber` 178 |
| 24 | `open_links` | 737 | open | A5 | `_z_open_locators` 427 |
| 25 | `close` | 688 | open | A5 (S3c) | `_z_session_close` 62, `_z_session_clear` 98 |
| 26 | `drive::fragment_in_face` | 682 | receive | D4r | - (transport area: defragmentation) |
| 27 | `call_pinned::{closure}` | 677 | other | A2 | - (a callback called in place) |
| 28 | `replay::declared_value` | 671 | declare | A6 | `_z_interest_replay_declare` 324 |
| 29 | `declare_filtered` | 656 | filter | A1 (H5, H6) | `_z_declare_publisher` 266 |
| 30 | `publish_verdicts` | 642 | filter | H5 | `_z_write_filter_callback` 487 |

### 2.2 The api twin, 30 bodies (106,619 B of 258,950)

| # | body | B | job | step |
|---:|---|---:|---|---|
| 1 | `get_on` | 7,496 | other | A4, H3 |
| 2 | `declare_row` | 7,068 | declare | A1 (H5, H6) |
| 3 | `open_links` | 6,645 | open | A5 |
| 4 | `put_on_faces` | 5,903 | send | A3 |
| 5 | `session_turn` | 4,988 | receive | E2x |
| 6 | `group_look` | 4,949 | receive | E2x |
| 7 | `assemble` | 4,397 | open | A5 |
| 8 | `read_one::{closure}` | 4,391 | other | D1, D2, D5 |
| 9 | `look` | 4,354 | receive | E2x, A2 |
| 10 | `pump` | 4,340 | receive | E2x |
| 11 | `tell_faces` | 4,009 | other | A6 |
| 12 | `engine::lend_session` | 3,871 | open | A5 |
| 13 | `write_leg` | 3,864 | receive | SP1-SP3 |
| 14 | `replay::told_of` | 3,471 | declare | A6 |
| 15 | `look` | 3,175 | receive | E2x, A2 |
| 16 | `hold_leg` | 3,102 | declare | SP1-SP3 |
| 17 | `declare_entity` | 2,799 | declare | A1 (H5, H6) |
| 18 | `close` | 2,745 | open | A5 (S3c) |
| 19 | `response` | 2,533 | send | A4 |
| 20 | `delta` | 2,375 | declare | A6 |
| 21 | `call_pinned` | 2,348 | other | A2 |
| 22 | `hand_ended_gets` | 2,237 | other | A4, H3 |
| 23 | `undeclare_row` | 2,158 | declare | A1 (H5, H6) |
| 24 | `hand_lent_push_held` | 2,122 | send | A2 |
| 25 | `join_group` | 2,097 | other | D1, D2, D5 |
| 26 | `request` | 1,971 | send | A4 |
| 27 | `write_plan` | 1,950 | receive | SP1-SP3 |
| 28 | `step_group` | 1,941 | other | D1, D2, D5 |
| 29 | `direct::build_answered_join` | 1,673 | other | D1, D2, D5 |
| 30 | `decide_put` | 1,647 | send | A3 |

## 3. What the written steps name, and what is named by none

The bodies each written step names, by case (B; a step returns a part of these, section 4):

| step | client | on use | peer | api |
|---|---:|---:|---:|---:|
| A1 (H5, H6) | 15,000 | 16,381 | 14,810 | 21,997 |
| A3 | 5,803 | 5,789 | 4,603 | 8,211 |
| A5 | 6,757 | 6,623 | 11,592 | 17,844 |
| A5 (S3c) | 699 | 872 | 739 | 2,853 |
| A5 (H7 residue) | 3,391 | 3,208 | 4,554 | 5,128 |
| K1x | 8,564 | 8,167 | 9,526 | 9,896 |
| LK2-U S5 | 6,825 | 6,683 | 6,681 | 9,239 |
| A2 | 2,537 | 2,143 | 2,531 | 6,079 |
| E2x, A2 | 4,707 | 4,371 | 8,641 | 12,728 |
| E2x | 410 | 400 | 3,228 | 14,277 |
| A6 | 2,713 | 3,487 | 4,600 | 24,446 |
| A4, H3 | 175 | 167 | 343 | 20,270 |
| A4 | 0 | 0 | 0 | 4,505 |
| SP1-SP3 | 0 | 0 | 0 | 8,916 |
| D1, D2, D5 | 164 | 164 | 1,626 | 27,325 |
| D4r | 685 | 685 | 685 | 637 |
| H5 | 642 | 701 | 642 | 912 |

What no step names, and its largest owners:

| case | named by a step | named by none | largest owners of the none |
|---|---:|---:|---|
| client-nostd | 59,072 | 10,313 | `capi_coop::engine` 2,568, `session_core::slot_map` 2,072, `capi_coop::engine::direct` 817, `session_core::face_table` 634, `session_core::publish_options` 529 |
| client-nostd-on-use | 59,841 | 16,115 | `session_core::on_use` 5,087, `capi_coop::engine` 2,569, `session_core::slot_map` 1,515, `capi_coop::engine::direct` 1,220, `session_core::session_tables` 583 |
| peer | 74,801 | 21,784 | `capi_coop::engine` 5,359, `session_core::slot_map` 2,522, `session_core::row_pool` 1,785, `capi_coop::engine::direct` 1,757, `session_core::scouting_host::window` 1,562 |
| api-nostd | 195,263 | 63,687 | `capi_coop::engine` 13,715, `capi_coop::engine::direct` 7,798, `session_core::slot_map` 3,953, `session_core::face` 2,988, `session_core::row_pool` 2,737 |

So the remainder of `docs/size/readings/size-closure-ledger.md` 5.5, which subtracted only S1g, S3, T7 and T9, is not
unowned work: 85 % of the client's sessions (59,072 of 69,385 B) and 75 % of the api twin's lie in
bodies a written step names. Three things keep it from coming back:

1. **Owners.** A6 (the tell and the replay), E1 and E2 are unowned in
   `api-one-body-per-job.md` section 3; A3, A5 and K1x name a lane that has not taken them.
2. **The steps work inside the layers.** The steps read so far took a part of their estimate:
   H7 read -1,369 B against -1,500 to -2,500; A1d read +733 B and was withdrawn; A1f read +148 B on
   the client and was withdrawn; B2 read +233 and +1,313 B and was refused; H3's second step is held
   at about -100 B. Each moved code between the three layers a call crosses (the port's
   `SessionApi`, `CoopEngine` and its `Core`, `SessionTables` and the slot map), where the
   layers themselves are what costs: A1's line reading of `declare_row` found 3,697 of its 8,401 B
   (44 %) to be the order taken apart and made again between them.
3. **Order.** LK2-U S5 (the send place over the link's ring, 6,825 B named on the client) waits on
   T9; T9 itself returns 0 B (`docs/size/readings/size-closure-ledger.md` 5.4).

## 4. The structure that takes it

Each proposal removes a layer or a second copy of one fact, and supersedes the diets of the written
step it names. The estimates are the bodies named, less what zenoh-pico's body of the same work
costs as a floor, at the share A1's line reading found to be the layers' (25 to 45 %) where no
better reading exists; the client first, the api twin's from the cited notes.

| | change | supersedes | client B named | est. client | est. api twin |
|---|---|---|---:|---:|---:|
| P1 | a declaration crosses two layers: the door hands the ask the row keeps (`EntityAsk` as the port's order), the tables admit it in place under the one take; `CoopEngine::declare_row`'s per-kind match and `declare_entity_on`'s second one go | A1c', A1c, A1e' | 15,000 | -3,700 to -6,000 | -5,500 to -8,800 |
| P2 | the put's way a fact of its publisher's row, decided where it changes (a declaration, a peer's declaration the filter counts, a link up or down, a group joined) and read by the put as one word; the per-put decision, its `Asked` protocol and the plan's epoch check go | A3 | 5,803 | -3,000 to -4,300 | -4,600 to -6,000 |
| P3 | the send place is the link's ring: one record of the open batch | LK2-U S5 (after T9) | 6,825 | -2,000 to -3,000 | -2,500 to -4,000 |
| P4 | one table of declared keys with an id column and one resolve body | K1x | 8,564 | -2,500 to -3,500 | -3,500 to -5,000 |
| P5 | the open a plan of the build (D5), the close a Close per face under the one lock, the endpoint kept in one form | A5, S3c, H7's residue | 10,847 | -3,000 to -4,500 | -13,000 to -19,000 |
| P6 | the tell and the replay one walk over the face rows | A6 | 2,713 | -800 to -1,200 | -10,000 to -14,000 |
| P7 | one read turn: the session's own work due rows of the tasks job | E2x, A2 | 5,117 | -1,500 to -2,500 | -6,000 to -10,000 |
| P8 | the table core's growth and walks one body per job, generic over no row type (the residue named by none: `slot_map`, `face_table`, `row_pool`) | B2 (refused as diets) | 2,706 | -300 to -800 | -1,500 to -3,000; on use -700 to -1,100 |

The client's range sums to -16,800 to -25,300 B against its sessions 19,026 B over the reading
and 41,877 B over zenoh-pico. At the share the steps read so far (section 3, point 2), about half
that. P1, P2 and P5 change the port's contract (`wz_capi_port::EntityOrder` is named in about 100
files of ten crates), so each is its lane's, with the C ABI's surface unchanged.

### 4b. P4, P6 and P7 read against the bodies (2026-12-08)

Read before any of the three was written, on the client's and the peer's line readings of this
note's section 1 (`1fbc65f32f`, `d271cf3f1d`) and on the Windows x64 library `host-peer-admin`
of run 47994178989 (`88c2ab6ef5`, its PDB, the api form the release ships). Section 4's ranges
for the three are above what their bodies hold:

| | bodies read | client | peer | api x64 | what is left to take |
|---|---|---:|---:|---:|---|
| P4 | `resolve_parts` (one copy in every image), `settle_parts`, `resolve_parts_lent`, `_apart`, `admit_key`, `declare_keyexpr_on`/`_where`, `keyexpr_row_by_id`, `keyexpr_row_at`, `acquire_keyexpr` | 2,927 | 3,318 | 4,692 | -300 to -800 api, -200 to -500 client: the resolver's three bodies one, the own table's id search once. `read_declare` (4,042 B in the api) is the Declare's decode, not a holder's walk, and is not P4's |
| P6 | `engine::replay` (`told_of` 3,295, `delta` 2,381, `send_to` 1,838, ...) and the group face's | 1,173 | 2,658 | 13,199 | the one tell (`core-parity-2.md` CP-B1), which waits on U1 K4 and L3 E1 (`e2d-face-site-steps.md` 8.8); read against the code in 4c |
| P7 | `session_turn` 8,909, `pump` 5,800, `dial_besides` 1,377 | 666 | 4,344 | 16,086 | E2a and E2b built; E2d read to the line at -300 to -1,500 api (its 6), T2-2 built at -446; T2-4 0 to -300, T2-5 0 in the api. The rest is the accept, the link life and the tickers' work (`e2-one-read-turn.md` 5) |

So the client's sum of section 4 falls by 4,600 to 6,300 B, and P6 is the one large share of
the three, behind the U lane's K4.

### 4a. For the U lane: P1, P2 and P5

The three change the port's contract, so they are taken by the lane that changes it (U, after its
S3 A and B). Each is a lane's work in the order below, and each lands at a net decrease of the
four cases' Windows rows and the client's, read on the run that lands it; the C ABI's surface does
not change in any of them. Bytes are the client's (`pico-client-coop-nostd`) and the api twin's,
estimates over the bodies named in section 2.

1. **P2, the put's way in the publisher's row** (-3,000 to -4,300 client; -4,600 to -6,000 api).
   Scope: `wz-capi-coop/src/engine.rs` (`decide_put`, `put_legs`, the `Asked` of the put and
   the plan's epoch check, `epoch_reads`/`epoch_parts`), `wz-session-core`'s publisher row
   (`session_tables.rs`) with a word the put reads, and the four places that change it: a
   declaration, a peer's declaration a write filter counts (`pubsub.rs`), a link up or down
   (`link_life.rs`), a group joined. Contract: none of the port's types changes; the put's
   order (`EntityOrder`) is untouched. It is first because it changes one crate pair and no
   port type, and P1's row layout reads the word it adds.
2. **P1, a declaration in two layers** (-3,700 to -6,000 client; -5,500 to -8,800 api). Scope:
   `wz_capi_port::EntityOrder` (`wz-capi-port/src/declare_request.rs`) carries the
   `EntityAsk` the row keeps (`wz-session-core/src/session_tables.rs`, `EntityAsk` and
   `declare_entity_on`), so `CoopEngine::declare_row`'s per-kind match and the second match in
   `declare_entity_on` go; `declare_entity_on_wire`/`_link_set` in `wz-capi-port/src/engine.rs`,
   `wz-capi-core/src/engine_port.rs` and `drive/router_node/engine.rs` take the one order. The
   type is named in 99 files of ten crates (`wz-capi-coop` 68, `wz-capi-c` 8, `wz-capi-pico`
   6, `wz-capi-core`, `wz-capi-port` and `wz-ext-pubsub` 4 each, `wz-zenoh` 2, one each in
   `wz-fuzz`, `wz-session-core` and `wz-tls-mbedtls`); most are its constructors at the doors,
   which a constructor of the ask keeps as they are. Supersedes A1c', A1c and A1e'.
3. **P5, the open as a plan of the build** (-3,000 to -4,500 client; -13,000 to -19,000 api).
   Scope: `wz-open-plan` (`open_plan.rs`, `open_facilities.rs`, `node_role.rs`) as the one
   plan, the build's, that `wz-capi-coop/src/open_plan.rs`, `wz-capi-core/src/open_plan.rs` and
   `wz-zenoh`'s `coop_engine` read in place of their own walks; the close a Close per face under
   the one lock; the endpoint kept in one form (H7's residue). It is last because its api share
   rests on A5 and S3c, which are U's own S3 steps, and its client share is the smallest per file.

   Read against main `495fc4b2d2` (2026-12-08), two of the three stand already and close here.
   One plan: every ABI reads a document by one reading, `OpenPlan::resolve`
   (`wz-capi-c/src/session.rs` @ `let plan = OpenPlan::resolve::<E>(role, stated, document.as_deref(), STANDS_IN_FOR)?;`,
   `wz-zenoh/src/api/session/coop_engine.rs` @ `OpenPlan::resolve_under::<ZenohCoop>(role, stated,`),
   and two factories make an engine's config of it, the cooperative engine's
   (`wz-capi-coop/src/open_plan.rs` @ `pub fn of(plan: OpenPlan, choices: CoopChoices) -> Result<Self, PlanNotOpened> {`)
   and the tokio engine's (`wz-capi-core/src/open_plan.rs` @ `impl IntoArguments for OpenPlan {`),
   which goes with that engine (`tokio-engine-exit.md` T7); no walk is written twice, and the
   config written field by field (H7's residue) is a diet, not a body to delete. The close: one
   take ends every face's link, with a Close where the dialect tells peers so
   (`wz-capi-coop/src/engine.rs` @ `fn end_links(&mut self) {`, its
   `.end_faces(&mut self.session.faces, tells_peers, drain, |face| {`), S3c's; what the close
   keeps beside it is its work with no lock held. What is left of P5 is the open's own bodies,
   read in 4e.

P8's later steps (the walks of `face_table` and `row_pool` as one body) and P4, P6, P7 stay
this lane's, in the order of section 5.

### 4c. K4, L3 E1 and CP-B1 read against the code (2026-12-08)

The prerequisites of P6, read on main at `cc88cb55ae`, with the bodies of the api x64 library of
section 4b (`88c2ab6ef5`, its PDB).

| step | state on main | what is left, with its bodies | files it edits | est. B, api / client |
|---|---|---|---|---|
| U1 K4 | done: K4a to K4e (`7df5cd5d51`, `a9b798cf36`, `56f25258b2`, `f62ab4d566`, `b8940155a2`), `link_driver` gone (`u1-one-session-core.md` 5.14) | nothing | | 0 |
| L3 E1 | E1a (one declaration of every kind of the one table, `l3-parity.md` 11) and E1k (`57119d9ba5`, the key step and the entity under one take) landed | the write filter a kind of the one relation (its `WriteFilters` table, `put_filter`, the replay's `DeclaredTable::Interests` lap), the key's holds counted once, `local_declares` by kind. Bodies: `CoopEngine::declare_row` 7,687, `CoopEngine::declare_entity` 3,292, `SessionTables::undeclare_row` 2,173, `admit_listener` 1,252, `undeclare_row_as` 1,372, `undeclare_slot` 255 (16,031; client 7,984 B of lines) | `session_tables.rs` (`EntityAsk`, `declare_entity_on`, `WriteFilterRow` and its table), `wz-capi-coop/src/engine.rs` (`declare_row`, `undeclare_row_as`, the put's reads of the filter row), `engine/replay.rs` (the filter's lap) | -3,000 to -6,000 / -1,000 to -2,500 |
| CP-B1 as written | its premise is gone: the tell is no longer one copy per send sink. U3's one link body leaves one instance of each body in the api (`Delta`'s `send_to` 1,838, `fan_out` 366, `Legs::tell` 715, `Legs::own` 471) | a `&mut dyn SendTo` deletes none of them | | about 0 |
| P6's bytes now | | the plan path copies each change twice: `told_of` 3,295 (a `Delta` read under the lock into the plan's `Told`) and `Told::delta` 2,381 (the `Told` read back into a `Delta` for the send, `engine/direct.rs` and `replay.rs`); then `declared_value` 994, `kept_ask` 444, `Scan::at` 351, the sends; `LinkTexts::copied` 1,579 is the faces' texts, not the tell's | `engine/replay.rs`, `engine/plan.rs`, `engine/direct.rs` (the plan's send) | the one form of a change: -2,000 to -3,500 / 0 (the client builds no plan) |

Overlap with the U lane. L3 E1's rest edits the bodies P1 and P2 edit. P1 rewrites `EntityAsk`,
`declare_entity_on` and `CoopEngine::declare_row`'s per-kind match. P2 adds the put's word to the
write filter's row, the publisher row that E1 folds into the one relation. Written beside them, the
same bodies would be written twice. The tell's one form edits none of P1's or P2's files but
`engine/direct.rs`'s plan send, which neither names. T2-4 (`e2d-face-site-steps.md` 8.8) edits
`wz-runtime-coop/src/faces.rs` alone and waits on none of these.

Order, as the coordinator ruled on 2026-12-08: one lane holds the overlapping bodies, so P2, P1
and L3 E1's rest go in that order in it (the write filter a kind of the relation, the key's holds
counted once, `local_declares` by kind); then the change kept in one form, the plan's, sent by
one body that reads the plan (`Told::delta` deleted, `Delta`'s send kept where no plan is built),
in place of the CP-B1 row as written; T2-4 last. By bytes, the largest first.


### 4d. P2 read to the line, and its build (2026-12-08)

Read on the client's line reading at `d271cf3f1d` and on the api x64 PDB of section 4b. Where
each part of a put's answer is decided today:

| fact | where it is read | holder |
|---|---|---|
| the filter holds the put back | under the first leg's take (`decide_put`, `holds_back_in`), and with nothing taken for a put dropped behind a holder (`dropped_held_back`) | `FilterVerdicts`, published by every hold as it lets go (`Core::publish_verdicts`) |
| a plain put is not plain here (addressed to a node, a bare put of a row with no way, a session-local subscriber that wants it) | under the first leg's take, per put | none: read off the row and the subscribers each time |
| a bare put is sent from its plan | under the take, by the send epoch (`Core::send_epoch`: the links' generation, the peers' writes and the local subscribers' epoch, summed per put) against the row's epoch | the row (`WriteFilterRow::planned`) |

Bodies: client `put_legs::{closure#0}` 3,260 (the leg with `decide_put` inlined), `put_on_links`
1,251, `publish_verdicts` 1,072, `decide_alone` 1,021 (the take of its own, `decide_put` inlined
again), `keep_plan` 255; api `put_on_faces` 7,912, `decide_put` 1,536, `publish_verdicts` 917,
`put_on_links` 348, `decide_alone` 333.

The build, one fact one holder:

1. **The word is the put's way.** The published word of a filter's row (`FilterVerdicts`) keeps,
   beside `HOLDS_BACK`, what makes a plain put not plain: `NODE` (the row is addressed to one
   node), `NO_WAY` (the row keeps no plain way), `WANTED_HERE` (a subscriber of the session
   matches the row's key under the `local_subscriber` policy, `Core::wanted_here`) and the way's
   own destination (`WAY_LOCAL`) for a bare put; `FilterVerdicts::way` reads them for what the
   put brings. The one walk that publishes the verdicts writes them whenever what they are read
   off moved (`VerdictInputs`, which now holds the router's speaking for the session: the router's
   case is written into the word). Keeping a filter's node moves them, as keeping its way did.
2. **The put is answered before its legs.** `put_on_links` reads the word once, with nothing
   taken (`CoopEngine::way_of`): held back or not plain is answered there, and no leg asks again.
   A row the word names no more, and a closed session, are left to the take, which answers as
   before. `decide_put` keeps the key, the plan and the facts the legs send; its `published` and
   `first` parameters and its three first-leg checks go, with `dropped_held_back` and the dropped
   legs' check. `Asked` stays as what the legs answer (the key a put went on, or its drop), and its
   first leg alone plans the way.
3. **A plan stands until what it stands on moves.** The walk forgets every row's plan when a hold
   moved the links' generation, the peers' writes or the session's subscribers' epoch
   (`PlanInputs`, compared once a hold as it lets go), so a plan is a flag of the row and the put
   compares no epoch: `Core::send_epoch` and the row's epoch go. It holds because a put decides at
   the start of its take, where the session is as the last hold left it, and keeps its plan under
   that take (`CoopEngine::keep_plan`).

Estimate: client -800 to -1,500 (the second inlined decision and the per-put epoch and checks,
less the walk's new bits), api -500 to -1,200; read on the lane's landing. Tests: the word read
back for each thing a put brings (`session_tables/tests.rs`, a row addressed to a node among
them); a plan forgotten and planned again (the row's test); `tests/plain_put.rs`'s counts read
again (a put held back takes the session no time, a bare put of a row with no way none, a plan
stands across puts); a put a subscriber of the session wants answered `NotPlain` with nothing
taken (`tests/local.rs`).


### 4e. P5's open read to the line (2026-12-08)

Read on main `495fc4b2d2` by `size_ledger_gate.py --explain --bodies --lines`, the client
(`pico-client-coop-nostd`) and the api twin (`pico-api-coop-nostd`), each byte at the line
its owner is read from. The lent policy is gone (`wz-capi-coop/build.rs` @ `fn table_policy() -> TablePolicy {`:
region or on use), so every open of these cases is a region's.

| body | client | api | where its bytes are |
|---|---:|---:|---|
| `lend_session` | 2,950 | 4,661 | the tables lent one by one through the arena's lender (`TransportRows::lent_from`, `PlaceRows::lent_from`, the places' `claimed_place`, `TableLender`'s spans and `finish`), then each written at the engine's place |
| `assemble` | 2,398 | 4,864 | on the api, choosing the region: `OpenRegions::region_of` unrolled over the build's shapes (`arena.rs` @ `for held in self.regions.as_ref() {`: 351 + 271 + 172 + 60 + 51 + 42 B) and `PlanShape::of` (209 B); the rest the config, the links and the parts made at the open |
| the open's other bodies | 920 | 2,660 | `engine_of` (364, 1,475), `assemble`'s closures (556, 671), on the api `OpenHold`'s drop (302) and a table of the links' cells (212) |
| `open_links`, `place_link_session` | 2,918 | 10,980 | the dial and the link's session, A5's and S1's, not P5's |

Three walks run at every open over what the build fixed when it was compiled:

1. **The region chosen by comparison.** An api build lays out a region for each shape it opens
   (the client, the listener, the udp listener of each kind, the group, each under every layout
   `held-publish-drop` allows: `wz-capi-pico/src/session.rs` @ `const fn preset_layouts(`), five on the
   twin, and the open compares its config's shape with each in turn. About 1,100 B of the api's
   `assemble`; nothing on the client, whose one shape is one comparison.
2. **The tables lent one by one.** The region's plan was laid out by `ArenaRegion::of` when the
   build was compiled, every table's rows counted, yet the open lends each table again through the
   lender's bump in the plan's order, each lend with a refusal of its own and the lender's
   `finish` asked twice. The plan already holds what the lend recomputes; a lend that disagreed
   with it would be the open's fault, not the config's.
3. **Two forms in one body.** `lend_session` (425 lines) and `assemble` (826) carry the region's
   and the on-use form side by side, 64 `cfg`s of `wz_on_use` between them; neither form reads
   as one body.

The structure that takes them, in steps that each land at a net decrease or at none:

- **P5-3a, one body per form.** `lend_session` becomes the region's lend and the on-use form's
  count, each a body of its own, `OpenHold` and `assemble` likewise, what both do in shared
  helpers. 0 B (each build compiles one form); it is what the next steps change in one place.
- **P5-3b, each table at the place the plan laid out for it.** The region's plan keeps every
  table's offset beside its rows, laid out by the same `const fn`; the open makes each table over
  its place in the block, and the lender, its per-table refusals and `finish` leave the region's
  open: the one refusal left is the block's reservation. Estimate: client -600 to -1,000, api
  -900 to -1,500 (the lender, `claimed_place`'s refusals and the refusal plumbing of
  `lend_session`).
- **P5-3c, the region named by the build, not found.** The build knows which shape each kind of
  open is (its regions are laid out from the same `const fn` as the shape of a config,
  `PlanShape::of`), so the open asks the one region of its shape by its place in the build's set
  and compares that one alone. Estimate: api -700 to -1,000; client 0.

Not P5's: `open_links` and `place_link_session` (A5, S1), and the tokio factory (T7).

**P5-3b read again on the client (2026-12-10).** P5-3a is built (`c4ad2c6eb6`: the region's
lend and the on-use count are a body each). On the client's line reading at `20c11d7f0e`
`lend_session` is 2,835 B. About 1,250 B of it is the lend: the transport's, the state's and the
places' `lent_from` (`arena.rs`, about 400 B), the lender's typed faces inlined (`bounded.rs`
`TableLender::table`, `byte_cells_of`, `counted_cells_of`, about 300 B), the cell table's
record read back (`byte_cells.rs` `at_record`, about 180 B), a copy of the entity rows
handed by value (`ArenaPlan::entities`, 123 B) and the refusal of a place lent no buffer
(`claimed_place`, 112 B). The lender's own bodies (`lend_stride` 187, `cells_record` 200,
`zeroed_span` 101) are shared with the lends after the plan's tables (the peers' pools, the face
sets, the group members) and stay. A table made at its place still lays its record and is still
made of its rows, so what P5-3b takes on the client is the refusal's path and the bump's calls:
-200 to -400 B, under 4e's -600 to -1,000. It changes the plan's contract that the arena is the
sum of its rows' spans in any order a layer lends them (`ArenaPlan`): every table's offset is
then the plan's, and a layer lends in the plan's order alone.

**P5b, P5-3b in the form that keeps the plan's contract (2026-12-11).** The lender stays and each
thing the open lends goes through it once, to the one that keeps it:

- The receive pool's heads are written by the claims that take them (`byte_cells.rs` @
  `pub fn claim(&self) -> Option<CountedBuf<F>> {`), where the pool's making wrote them all in a
  loop inlined into `lend_session` (205 B there): a head of zero bytes is a free buffer's, and
  the lender's span is zero. A holder that lets a buffer go reads its head before its count.
- The links are lent their records by the lend itself (`engine/open/region.rs` @
  `fn lend_links(`), and the engine's handle on the receive pool is written there, so neither
  crosses the open in `LentBeside`.
- The runtime's span is the lender's last table (`bounded.rs` @ `pub fn span(`), where the
  arena's bump was inlined again with a refusal of its own.
- The places of the engine's own use, the lookup's sockets and the kept Requests, are spans
  (`HandlePlace::lent_from`), not tables of one buffer claimed for good: the claim, its refusal
  and the table's record leave the open and the plan.

On the client's frames these bodies hold 205, 77 and about 100 B, and the moves of the links'
tables through `assemble`.

### 4f. P2 and P1 as landed, and L3 E1's rest under one ruling (2026-12-09)

Read on main after both landed, before the bytes of either were read.

- **P2** landed as `ca92585465`, the three steps of 4d whole: the filter's word carries the
  put's way, `put_on_links` answers the put before any take, and the per-put epoch is gone.
- **P1** landed as `1254e6cc66`: an entity order carries the row's ask
  (`wz-capi-port/src/declare_request.rs`), and `CoopEngine::declare_row` makes it in one call
  with no match by kind. The two port methods `declare_entity_on_wire` and
  `declare_entity_on_link_set` stay two, closed here: both of the cooperative engine's are thin
  forwards to one `declare_on` (`wz-capi-coop/src/engine.rs` @
  `self.declare_on(keyexpr, wire, Naming::Given { retraction }, links, order)`), so one method
  deletes no byte and would rewrite about 200 callers, most of them tests.
- **L3 E1's rest.** The coordinator ruled on 2026-12-09 that the write filters keep a table of
  their own: a filter's row keeps columns no entity row reads (its Interest's name, its counts
  and listeners, its facts, schema, verdict and plain way), so one table would size every entity
  row as a filter's and change what a `FilterId` names. Under that ruling the second match
  in `declare_entity_on` (`session_tables.rs` @ `EntityAsk::WriteFilter {`) is the line between
  the two tables and stays, though 4a's item 2 named it to go. What a declaration of either table
  does is one body already: the key's admission (`fn admit_key<`) and the numbering and holds
  (`fn number_and_hold(`) are out of line, and only the row's write is a body per row type, as
  its size makes it. A filter's undeclaration is not a copy of an entity's: it takes its matching
  listeners off first and drops its row in place (`fn discard_write_filter(`).
- **What was left**, `local_declares` by kind: `local_declares` and `local_matches` scanned
  the one table of entities with a closure per plane, four scans in all; they read one out-of-line
  scan (`fn own_reach(`) that reads the plane's kind off each row and the origin only where it is
  asked. Read by the explain of the lane at `cb148545b8` on the client and the api twin
  (`size_ledger_gate.py --explain`): their frames hold `put_filter` and `discard_write_filter`
  but none of `own_reach`, `local_declares` or `local_matches`, so neither image links the scan
  and the step is 0 B in both; it is one scan in place of four in the code, and bytes only where
  a build links the scan.

P2's bytes, read by `scripts/size-verdict.sh --base 122eaa1f58 --head ca92585465` (its parent
against it), the three judged images:

| image | parent | P2 | delta | what moved |
|---|---:|---:|---:|---|
| client (`nostd`) | 209,623 | 209,629 | +6 | the walk inlined in the hold's let-go (`CoreGuard`'s drop 27 -> 948, `publish_verdicts` 642 -> 0): +279 for the word's new reads; `put_on_links` +215; `decide_put` -298, the first leg -147, `decide_alone` -20 |
| api twin (`api`) | 635,324 | 634,903 | -421 | `put_on_links` +184, the walk +12; `decide_put` -343, `put_on_faces` -227, `decide_alone` -19 |
| `pico-default` (`pdef`) | 520,083 | 519,996 | -87 | the walk +262, `put_on_links` +184; `decide_put` -369, `put_on_faces` -122 |

So P2 landed at +6 B on the client, against 4d's -800 to -1,500. 4d counted the decision twice
inlined (`put_legs` and `decide_alone`), read at `d271cf3f1d`; at P2's parent `decide_put`
stood out of line already (1,532 B on the client), so that share was taken before P2 and was not
P2's to take. What P2 took is the decision's per-put checks (-298 to -369) and the legs' (-122 to
-227); what it added is the word's reads in the walk (+12 on the api twin, +262 and +279
on the other two) and the answer before the take in `put_on_links` (+184 to +215). The client's +6
is that sum with a few small moves (-34 B). Every symbol: `size-receipts/diff/59c7307fbb10-d8f8b200a3f2-{nostd,api,pdef}.txt`.

The client's +6 was repaid by `9b68e3fec0`, the walk's words written by one store a place
(`publish_rows`: one pass over the places, the row's word or `0`, where it was three loops each
with a store of its own), read by `--base 0802996c60 --head 9b68e3fec0`: client -182 (the walk,
inlined in the let-go, -198; a shared `core::panicking::panic` now linked, +16), api -63, `pdef`
-100 (`publish_verdicts` alone). Its estimate held on the client (-150 to -250); on the api and
`pdef` it was -150 to -500, counting the plain ways' walk (`FilterWays::publish`) a second copy,
which neither image moved.

P1's bytes, read the same way (`--base 1254e6cc66^ --head 1254e6cc66`):

| image | parent | P1 | delta | what moved |
|---|---:|---:|---:|---|
| client (`nostd`) | 209,762 | 210,460 | +698 | `CoopEngine::declare_row` 4,827 -> 5,471 (+644), `declare_filtered` +26, `declare_entity` +25 |
| api twin (`api`) | 635,130 | 635,844 | +714 | `declare_row` 7,620 -> 8,231 (+611), `declare_entity` +39, the doors' orders +3 to +24 each; the order's drop glue is a new name for the old one (+178, -182) |
| `pico-default` (`pdef`) | 520,236 | 520,223 | -13 | `declare_row` -315, `declare_entity` +244, the doors' orders +8 to +16 |

So P1 landed at +698 B on the client and +714 B on the api twin, against 4a's -3,700 to -6,000
and -5,500 to -8,800. The growth is in `declare_row`, which inlines the tables' declaration
(`declare_entity_on`, before and after). In it the row's callback is made in two steps where it
was made in one: the order's callback is made into the row's by kind (`ListenerAsk::try_make`,
each kind's maker answering a `Result` that hands the order back), then made into the row's
listener (`EntityCallback::into_listener`); and the refusal of a kind the build keeps no row of,
which `declare_on` makes before the lock already, is carried again under it (the `unbuilt`
order, the hold given back). Read on the lane's frames (client): `try_make` 122 B,
`into_listener` 69 B, the refusal under the lock about 100 B; the rest of the +644 is to be read
against the parent's frames before the repayment is written.

## 5. Order, and the first step

By client bytes over effort: P8's first step (one file, no contract), then P4 in the session
core; P2, P1 and P5 in the U lane, in that order (section 4a); P6 and P7 with their lanes, P3
when T9 lands.

**P8a, the on-use table's growth one body.** In `pico-client-coop-nostd-on-use` the slot map's
`add_free_slot` is three bodies of 374, 374 and 370 B, one per row type (`KeyexprRow`,
`SubscriberRow`, `WriteFilterRow` over `on_use::HeapKey`), where the client's, whose set lends
the rows, is one body (`add_free_span_slot`, 137 B) and three calls of 27 B. The columns a table
of the growable policies keeps itself (`OwnSlots`) grow by their row type's push. P8a grows them
through the row's size and the `None` writer, as `add_free_span_slot` does for the lent ones, so
one body serves every row type. Estimate: on use -700 to -750 B; 0 in the other three cases, which
lend their rows. Read on the four cases at the landing; it lands at a net decrease of every one.

**P8 read against the slot map as built (2026-12-10).** P8a is built (`72f35e6606`: the on-use
columns grow by their rows' size and writer, one body), and the take of a slot, the insert's slot
and the walk's step are one body each for every row type (`d5dda9fd15`, `8c54c61f58`,
`53203a4d23`, `a4fc4a85a9`). The table core is now what P8 names: `find_row`, `next_row`,
`SpanCols::place`, `find` and `next`, `add_free_span_slot`, `take_span_slot` and the
`RawSlots` bodies take no row type, and the pooled rows' core (`row_pool.rs` `RawRows`:
`step`, `find`, `find_id`, `detach`, `retain`, `clear`) takes none either. On the client's
line reading at `2333f1fd17` the slot map's lines come to 2,674 B in more than fifteen bodies,
and none of them is a second copy of the core: they are the typed faces at each call (a lend's
columns and core, about 60 B at each of eight calls; a walk's call and its row's `Some`, about
60 B at each of eight; a lookup's call of the shared find), and the move of a row into its slot
(`Vacant::insert`, 171 B in `declare_row`, a row built before its slot is taken). The first
is the price of the call a shared body is reached by; the second is the declaration's, which
builds its row before it takes the slot (P1, `EntityAsk` admitted in place). So P8 holds no
client bytes of its own past what is built; its rest is the face table's walks, about 300 B on the
client and 1,274 B on the peer, and the pooled tables' faces on the peer (2,691 B in 25 bodies),
read when the peer's sessions are taken.

**P4 read against the resolver as built (2026-12-10).** What 4b left to take is built: every
wire form resolves through one body (`7b45a2e3b4`, `resolve_parts` inlined into its forms'
doors and `resolve_rows` out of line, the one body the three named bodies were), over the own
table's rows rather than its policies (`234013b8b2`, `d86c451920`), and a declaration is found
by id in one body per key (`b89e4a150c`). On the client at `2333f1fd17` the resolver's lines
are 1,050 B in nine bodies, `resolve_rows` 400 of them; the rest are its doors' calls. So P4
holds no step past what is built.

**P1r, P1's growth repaid: an unbuilt kind refused once, the row's callback made in one
match (2026-12-10).** Read on the client's lines at `20c11d7f0e`, and on `ec247bdbcb^`
(5,283 B): the client's port states queryables and liveliness, which the client's engine
keeps no row of, so the refusal of a kind the build does not keep is live code twice, once in
`declare_on` before the lock (`entity_table(kind).is_none()`) and once under it in
`declare_row`, where the order's callback is made into the parts of a row by kind
(`ListenerAsk::try_make`, each maker answering a `Result`), the refused order kept to be let
go of after the lock (`unbuilt`) and the key step's hold given back; the tables then match the
kind again to make the row of the parts (`declare_listener_on`'s maker). On the client's lines
the arm that takes the made ask and the refusal under the lock are about 150 B (`engine.rs`
@ `Ok(ask) => ask,` 101 B, the hold given back 12 B, the `unbuilt` drop 40 B), beside the
makers' moves. The structure that takes it: `declare_on` narrows the port's order once, by
type, to the kinds this build keeps (`built_ask`: a kind the build keeps no row of names
`Infallible`, so its arm is no code under the lock and its order is let go of before the
session is taken), and under the lock the program's callback is made into the row's in one
match where the tables write the row, the key carried beside it (`ListenerAsk::carrying`) and
handed back with a refusal; the parts (`RowParts`) and the second refusal are gone.

P1's +644 read to the line (client, `1254e6cc66^` 4,827 B against `1254e6cc66` 5,471 B, which
4f left to read): `engine.rs` +304, of it the hold given back in the refusal under the lock
155 B (`if let Some(own) = &stepped.own {`) and the arm that makes the ask 88 B; the session
core +203 (the tables' declaration of the made ask); `row_callback.rs` +151 (`try_make` and
`into_listener`); the slot map -24. `ec247bdbcb` then took `into_listener` and the row's
write into the tables (`row_callback.rs` 151 -> 15, the session core -371) and added the parts'
step and the drop of each refused value after the lock (`engine.rs` +445, net +65). What P1r
takes is the engine's share of both: the second refusal with its hold, and the parts.

P1r's bytes, read by `scripts/size-verdict.sh --base 1afeb1c8b5 --head ae78dd62fd`: client
212,893 -> 212,775 (-118: `declare_row` -176, `declare_entity` +58, the narrowing of the order
inlined there where the table check was), api twin 599,675 -> 598,298 (-1,377: `declare_row`
-1,343, the parts' drop glue -223, `declare_entity` +188), `pico-default` 485,283 -> 484,683
(-600: `declare_row` -456, `declare_entity` -145). The client's share is under the estimate,
the api twin's far over it: there the parts were a value of every kind, each kind's drop and
move inlined under the lock.

**The refused ask folded into its order (2026-12-10).** After P1r three values a refused
declaration hands back were let go of after the lock, each of its own type and each with its drop
inlined: the order the key step refused (`unmade`), the callback and key the tables refused
(`unwritten`), and a row taken back (`refused`). The tables now hand back a refused listener's ask
whole (`declare_listener_on` answers `Refused<ListenerAsk<C>>`), the key carried in the ask from
the order's narrowing on (`built_ask`), and the declaration puts it back into the order it was
taken from, so the order and the refused ask are one value let go of once. Read by
`scripts/size-verdict.sh --base be7caf3a57 --head 794b3ae193`: client -110 (`declare_entity`
-101, `declare_row` -9), api twin -311 (`declare_row` -290, `declare_entity` -21),
`pico-default` -123 (`declare_row`), over the estimate of -40 to -80: the key carried in the ask
from the narrowing on also took the separate move of the key into the order in `declare_entity`. Estimate:
client -150 to -300, api twin about 0 (its engine keeps every kind the port states, so neither
refusal is code there and only the parts' step goes). Built on `sessionsback-p8-1210`.

The 171 B of `Vacant::insert` in `declare_row` that P1b names below is the write filter's row
(`put_filter` is inlined into `declare_row`); an entity's row is written by
`write_listener`, out of line, and its insert is the 46 B in that body.

**P1b withdrawn, read on the machine code (2026-12-10).** The client's `declare_row` at
`200d58a73c` (5,133 B, disassembled by its address range) writes the write filter's row field by
field through the slot's pointer once the slot is taken (`take_span_slot`) and the row numbered
(`number_and_hold`): about thirty stores, the zeroed columns among them, and no copy of a row
built in the frame. The few values read off the stack there are fields computed before the take
(the key, the schema, the Interest's name), not a row moved. So the 171 B are the row's write
itself, and writing it "in its slot" takes nothing: the compiler already does.

**P1b, a declaration's row built in its slot (after P5).** `declare_row` builds the entity's
row in its own frame and then takes the slot and moves the row in (`Vacant::insert`): on the
client at `2333f1fd17` the move is 171 B of `declare_row` and 46 B of another declaration's
body (`slot_map.rs` @ `place.write(Some(row));`). Taking the slot first and writing each of
the row's fields where it lies leaves no row in the frame and no move. This is the declaration's
share of `docs/size/steps/size-steps.md` SS-10 (J11, a row written in its slot and read where it
lies), whose slot take is built (`d5dda9fd15`, `53203a4d23`); what is left is the declaration's
write. Estimate: client -100 to -250. Taken after P5-3b.

**U1, a listener's row read once as it is undeclared (2026-12-10).** The client's undeclaration
at `bdeb1a7968` is not one body: `undeclare_retracted` 1,318, `SessionTables::undeclare_row` 651
(`undeclare_listener` inlined), `read_matching` 311, the engine's `undeclare_row_as` 303 and
`take_entity` 88. `undeclare_listener` found the row's slot four or five times: for the filter a
matching listener is counted on, for whether a reader apart from the tables was told the row, for
the table and quota its retraction is owed under, in `undeclare_retracted` to read the row, and
once more where the row stood refused, to tell it again; each find is the slot map's lookup
inlined (`slot_map.rs` 1742, 2275, 2277, 1766). Now `undeclare_retracted` takes a `before` read
of the row in its one look, before the row is retired, and hands it back with the answer whether
or not the row went (`ListenerGoing`: the filter, the table, the quota, and the row's place where
it was told, which a refused row is told again from). Same behaviour, same order: the reader is
told before the row is retired. Estimate: client -150 to -300. Built on `sessionsback-u1-1210`.

Read by `scripts/size-verdict.sh --base 2077422432 --head f84427586e`: client -359, `pico-default`
-50, api twin +38. In every image `undeclare_retracted` now lies inlined in its one caller,
`SessionTables::undeclare_row` (client -1,318 / +1,143, `pico-default` -1,507 / +1,457, api twin
-1,611 / +1,649); the client's further -184 is `declare_row` and `declare_filtered`. The api twin's
lines, base against head (2,542 B against 2,580): the finds the step removes went (`subscriber`'s
`get_in` -39, the slot map's `at` and `lend` -68, the call and its lend -18), and the answer's
making shrank (-67); but the one find left, inlined with the rest, grew where the slot
lend is read for it (`slot_map.rs` `SlotsMut::read` and `lend`, +286) and the row's retire took
its loop inline (`row_callback.rs` `retire`, +61). That growth is the merged body's code
layout, not a read the step added: the api twin's undeclaration reads the row once where it read
it five times, so its +38 stands, and the step is kept for the client, whose ratchet it serves.

**E1, the established link's bounds settled from one batch (2026-12-11).** The client's
`tx_queue_shape` is 441 B, a body of its own because an established link asks for it twice: once
where the send limits are settled, for the lane bound a probe reads, and once for the link's
queue. Each asks anew what the settle has just worked out, the negotiated batch
(`negotiated_batch_mtu`: the peer's capabilities under the facts' lock, the link's facts, the
advertisement), which `rx_pool_shape` asked a fourth time. The settle now answers the shape over
the batch its loop left, the reliable class's, and `enter_established` hands that one shape to the
link's queue and its batch to the receive pool. Same values, same order of the link's calls.
Estimate: client -250 to -350, every other case near it.

**E2, a link's kind asked of it alone (2026-12-11).** The client's constants hold two subjects of
504 B each (`LinkProto::subject`, `UDP` and `TCP`), the interface and certificate names of which
are empty, for one reader: a link's placement copies its kind into the link's words
(`link_facts.rs` `place`), and reads it out of the whole subject. The link now answers its kind by
itself (`BoxedLinkDriver::link_kind`), whose default still reads the subject, so a driver that
names only a subject is unchanged; a cooperative link answers it from its flow, and a datagram
link's proved key is none without the subject being asked. An image that reads a subject for its
names (the connectivity plane, the interceptors) keeps them. Estimate: client -900 to -1,050, an
image that reports its links about 0. Read over both cases: client -1,069, api twin -1,095,
`pico-default` -1,070.

**E3, a wait told to no link ends where it is made (2026-12-11).** A read's wait is carried out
of the wait into the pass after it so that the pass's first look tells each link what it found
(`LinkSupervisor::seen`), and one no look told is told at the pass's end under a take of its own
(`Session::end_wait`, 94 B on the client, and what carries it there). Where the dial role's face is
the only face no link is told anything, so there the wait's buffer now goes back to the reader's
room where the wait ends, and the pass is handed none. Beside it, `PosixTcpSocket::learn_ends` is
190 B in each of its two inlined copies, most of it the two addresses moved out of `name_of`'s
answer past its error's two conversions: `name_of` writes the address where the socket keeps it.
Estimate: client -200 to -400, the socket's share alone in the others.

**E4, an endpoint's metadata read in one walk (2026-12-11).** The runtime's one reading of an
endpoint's text (`locator_text::reading`, 870 B on the client, which links no reader of
`?metadata` keys beside it) walks the `?metadata` span three times: once for its form
(`pairs_well_formed`), once for a band or class the build refuses, once for the first key no
reader knows, each walk a cut of the span at `;` of its own, in line. One walk over the pairs now
reads the three, the form still judged over every pair before a band is refused. Estimate: -100
to -250 in each case that dials.

**E5, a body both looks inlined made once (2026-12-11).** On the client's frames the open's look
and the read's look (`Session::open_links`, `Session::look`) each carry the ledger's settle
inlined (`settle_ledger`, 112 and 98 B: the walk of the faces' replay turns and the ledger's
`settle`) and the arming of the face's life after a look (`after_look`, 69 and 75 B). The
socket's receive and `name_of` each carry the zeroed room of an address (`RawAddr::empty`, 73 B
each), and `RawAddr::of` zeroes one more. Each is now one body out of line, and `RawAddr::of`
writes its address over the empty room. Same values, same order. Estimate: client -150 to -250,
every case that reads a datagram near it.

**E6, a socket's failure read by one body (2026-12-11).** The erased socket's calls each map the
socket's failure into the fault the link acts on (`erased_socket.rs` `datagram_fault`,
`stream_fault`), and each call carried the reading inlined: on the client's frames 107 B in each
of the datagram's two receives and 64 B in its send (the cause, and the datagram lost by the
stack's rows of codes, `LossRows::lost`), and 30 to 36 B in each of the stream's write, read and
connect. Each reading is now one body per socket type, out of line. Same fault for the same
failure. Estimate: client -150 to -250, every case with a datagram link near it.

## 6. What this note does not claim

No range here is a reading. Section 1's split by name is approximate by a few hundred bytes a
job. The pico column pairs a body with zenoh-pico's body of the same work where one exists; where
zenoh-pico does the work in its transport, the row says so.
