# The sessions remainder: what the coop cases carry over zenoh-pico, by body and by step

Status: reference, 2026-12-22.

Read on the coordinator's reading of main at `dda08e6d88` (size ledger `--explain`, the four cases
of `docs/size/readings/size-closure-ledger.md` section 5): every byte is a body of that reading, and
every range an estimate.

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
`group-receive-as-link-receive.md` D4r); "none" is a body no step names. pico is zenoh-pico's body of the same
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

### 4a. P1, P2 and P5: the port's contract

The three change the port's contract, so the lane that changes it (U) took them, in the order P2,
P1, P5; the C ABI's surface changed in none. P1's order (`EntityOrder`) was named in 99 files of
ten crates, most of them its constructors at the doors, which a constructor of the ask kept as they
were. Two of P5's three parts stood before it began: every ABI reads a document by one reading
(`OpenPlan::resolve`), and the close ends every face's link by one take
(`wz-capi-coop/src/engine.rs` @ `fn end_links(&mut self) {`); what P5 took was the open's own
bodies (4e).

### 4b. P4, P6 and P7 read against the bodies (2026-12-08)

Read on the client's and the peer's line readings of section 1 and on the Windows x64 library
`host-peer-admin` (its PDB, the api form). Section 4's ranges for the three are above what their
bodies hold:

| | bodies read | client | peer | api x64 | what is left to take |
|---|---|---:|---:|---:|---|
| P4 | `resolve_parts` (one copy in every image), `settle_parts`, `resolve_parts_lent`, `_apart`, `admit_key`, `declare_keyexpr_on`/`_where`, `keyexpr_row_by_id`, `keyexpr_row_at`, `acquire_keyexpr` | 2,927 | 3,318 | 4,692 | -300 to -800 api, -200 to -500 client: the resolver's three bodies one, the own table's id search once. `read_declare` (4,042 B in the api) is the Declare's decode, not a holder's walk, and is not P4's |
| P6 | `engine::replay` (`told_of` 3,295, `delta` 2,381, `send_to` 1,838, ...) and the group face's | 1,173 | 2,658 | 13,199 | the one tell (`session-tasks-system-job-ceilings.md` CP-B1), which waits on U1 K4 and L3 E1 (`face-site-out-of-session-record.md` 8.8); read against the code in 4c |
| P7 | `session_turn` 8,909, `pump` 5,800, `dial_besides` 1,377 | 666 | 4,344 | 16,086 | E2a and E2b built; E2d read to the line at -300 to -1,500 api (its 6), T2-2 built at -446; T2-4 0 to -300, T2-5 0 in the api. The rest is the accept, the link life and the tickers' work (`read-turn-over-due-rows.md` 5) |

So the client's sum of section 4 falls by 4,600 to 6,300 B, and P6 is the one large share of
the three, behind the U lane's K4. P4 and P6 were withdrawn once what they name was built (section
5), and P7 folded into the read turn's steps (`e2d-T2-3` to `e2d-T2-5`).

### 4c. The tell's prerequisites (2026-12-08)

U1 K4 was done (`link_driver` gone, `u1-one-session-core.md` 5.14) and L3 E1's first steps had
landed. CP-B1 as written had lost its premise: the tell is no longer one copy per send sink, and
U3's one link body leaves one instance of each body in the api, so a `&mut dyn SendTo` deletes
none of them. What P6 named was the plan path copying each change twice (`told_of` 3,295 B, a
`Delta` read under the lock into the plan's `Told`, and `Told::delta` 2,381 B, the `Told` read
back into a `Delta` for the send). L3 E1's rest edits the bodies P1 and P2 edit, so the
coordinator ruled on 2026-12-08 that one lane holds them: P2, P1 and L3 E1's rest in that order,
then the change kept in one form, the plan's, sent by one body that reads it (`Told::delta`
deleted), in place of CP-B1 as written; T2-4 last.

### 4e. P5's open read to the line (2026-12-08)

Read by `size_ledger_gate.py --explain --bodies --lines` on the client (`pico-client-coop-nostd`)
and the api twin (`pico-api-coop-nostd`). The lent policy is gone, so every open of these cases is
a region's.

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

The steps: P5-3a made the region's lend and the on-use form's count a body each (0 B, each build
compiles one form). P5-3b, each table made at the place the plan laid out for it, read again on the
client (2026-12-10), would take only the refusal's path and the bump's calls (-200 to -400 B) and
break the plan's contract that the arena is the sum of its rows' spans in any order a layer lends
them (`ArenaPlan`). It was taken in the form that keeps that contract (P5b, 2026-12-11): the lender
stays and each thing the open lends goes through it once, to the one that keeps it. The receive
pool's heads are written by the claims that take them (a head of zero bytes is a free buffer's),
the links are lent their records by the lend itself, the runtime's span is the lender's last table,
and the places of the engine's own use (the lookup's sockets, the kept Requests) are spans, not
tables of one buffer claimed for good. P5-3c, the region named by the build rather than found by
comparison (api -700 to -1,000), is part of P5.

Not P5's: `open_links` and `place_link_session` (A5, S1), and the tokio factory (T7).

### 4f. P2 and P1 as landed, and L3 E1's rest under one ruling (2026-12-09)

- **P2.** The published word of a filter's row (`FilterVerdicts`) keeps, beside `HOLDS_BACK`, what
  makes a plain put not plain (`NODE`, `NO_WAY`, `WANTED_HERE`, and `WAY_LOCAL` for a bare put),
  written by the one walk that publishes the verdicts whenever what they are read off moved
  (`VerdictInputs`). `put_on_links` reads the word once with nothing taken (`CoopEngine::way_of`)
  and answers a put held back or not plain there. A plan is a flag of the row, forgotten when a
  hold moved the links' generation, the peers' writes or the subscribers' epoch (`PlanInputs`), so
  no put compares an epoch.
- **P1.** An entity order carries the row's ask (`wz-capi-port/src/declare_request.rs`), and
  `CoopEngine::declare_row` makes it in one call with no match by kind. The two port methods
  `declare_entity_on_wire` and `declare_entity_on_link_set` stay two: both are thin forwards to
  one `declare_on` (`wz-capi-coop/src/engine.rs` @
  `self.declare_on(keyexpr, wire, Naming::Given { retraction }, links, order)`), so one method
  deletes no byte and would rewrite about 200 callers, most of them tests.
- **L3 E1's rest.** The coordinator ruled on 2026-12-09 that the write filters keep a table of
  their own: a filter's row keeps columns no entity row reads (its Interest's name, its counts
  and listeners, its facts, schema, verdict and plain way), so one table would size every entity
  row as a filter's and change what a `FilterId` names. The second match in `declare_entity_on`
  (`session_tables.rs` @ `EntityAsk::WriteFilter {`) is the line between the two tables and
  stays. What a declaration of either table does is one body already: the key's admission
  (`fn admit_key<`) and the numbering and holds (`fn number_and_hold(`) are out of line, and only
  the row's write is a body per row type. A filter's undeclaration takes its matching listeners
  off first and drops its row in place (`fn discard_write_filter(`).
- **`local_declares` by kind.** The four scans of the one table are one out-of-line scan
  (`fn own_reach(`) that reads the plane's kind off each row; no judged image links it, so it is
  0 B in each.

P2 landed at +6 B on the client (api twin -421, `pico-default` -87) against an estimate of -800 to
-1,500: the estimate counted the decision inlined twice, and at P2's parent `decide_put` already
stood out of line, so that share was not P2's to take. The client's +6 was repaid by writing the
walk's words with one store a place (`publish_rows`, client -182). P1 landed at +698 B on the client
and +714 on the api twin (`pico-default` -13), against -3,700 to -6,000 and -5,500 to -8,800: the
growth is in `declare_row`, which made the row's callback in two steps
(`ListenerAsk::try_make`, then `EntityCallback::into_listener`) and refused a kind the build keeps
no row of a second time under the lock; P1r and the fold of section 5 repaid it.

## 5. Order, and the first step

By client bytes over effort: P8's first step (one file, no contract), then P4 in the session
core; P2, P1 and P5 in the U lane, in that order (section 4a); P6 and P7 with their lanes, P3
when T9 lands. Every step of this note is landed, withdrawn or folded; its state, receipt and
delta are its `rem-*` row of `docs/size/README.md`.

**P8a, the on-use table's growth one body.** In `pico-client-coop-nostd-on-use` the slot map's
`add_free_slot` was three bodies of 374, 374 and 370 B, one per row type (`KeyexprRow`,
`SubscriberRow`, `WriteFilterRow` over `on_use::HeapKey`), where the client's, whose set lends
the rows, is one body (`add_free_span_slot`). The columns a growable table keeps itself
(`OwnSlots`) now grow through the row's size and the `None` writer, so one body serves every row
type.

**P8 and P4, nothing past what is built (2026-12-10).** The table core takes no row type in any
body left (`find_row`, `next_row`, `SpanCols::place`, `add_free_span_slot`, `take_span_slot`, the
`RawSlots` bodies and `row_pool.rs`'s `RawRows`): the slot map's 2,674 B on the client are the
typed faces at each call (about 60 B at each) and a row's own write, no second copy of the core.
Every wire form resolves through one body (`resolve_rows`), over the own table's rows, and a
declaration is found by id in one body per key. Both steps are withdrawn; P8's rest is the face
table's walks (about 300 B on the client, 1,274 B on the peer), read when the peer's sessions are
taken.

**P1r, P1's growth repaid: an unbuilt kind refused once, the row's callback made in one match
(2026-12-10).** The client's port states queryables and liveliness, which the client's engine keeps
no row of, so the refusal of a kind the build does not keep was live code twice: in `declare_on`
before the lock and again under it in `declare_row`, where the order's callback was made into the
parts of a row by kind, the refused order kept to be let go of after the lock and the key step's
hold given back. `declare_on` now narrows the port's order once, by type, to the kinds this build
keeps (`built_ask`: a kind the build keeps no row of names `Infallible`, so its arm is no code
under the lock and its order is let go of before the session is taken), and under the lock the
program's callback is made into the row's in one match where the tables write the row, the key
carried beside it (`ListenerAsk::carrying`). Read: client -118, api twin -1,377, `pico-default`
-600; the api twin far over the estimate, since there the parts were a value of every kind, each
kind's drop and move inlined under the lock.

**The refused ask folded into its order (2026-12-10).** After P1r three values a refused
declaration hands back were let go of after the lock, each of its own type and with its drop
inlined. The tables now hand back a refused listener's ask whole (`declare_listener_on` answers
`Refused<ListenerAsk<C>>`), the key carried in the ask from the order's narrowing on, and the
declaration puts it back into the order it was taken from, so the order and the refused ask are
one value let go of once.

**P1b, a declaration's row built in its slot: withdrawn (2026-12-10).** The 171 B of
`Vacant::insert` in `declare_row` are the write filter's row (`put_filter` is inlined there; an
entity's row is written by `write_listener`, out of line). Read on the machine code, `declare_row`
writes that row field by field through the slot's pointer once the slot is taken and the row
numbered: about thirty stores and no copy of a row built in the frame. Writing it in its slot takes
nothing: the compiler already does.

**U1, a listener's row read once as it is undeclared (2026-12-10).** `undeclare_listener` found
the row's slot four or five times (for the filter a matching listener is counted on, for whether a
reader apart from the tables was told the row, for the table and quota its retraction is owed
under, to read the row, and again where the row stood refused). `undeclare_retracted` now takes a
`before` read of the row in its one look, before the row is retired, and hands it back with the
answer whether or not the row went (`ListenerGoing`). Same behaviour, same order: the reader is
told before the row is retired. Read: client -359, `pico-default` -50, api twin +38; on the api
twin the one find left, inlined with the rest, grew where the slot lend is read for it, which is
the merged body's layout, not a read the step added, and the step is kept for the client, whose
ratchet it serves.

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
