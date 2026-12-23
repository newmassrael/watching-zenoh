# Size closure ledger: what grew between the 11-30 base and int-1130b

Status: attribution, 2026-11-30. Nothing here was built by the lane that wrote it; every figure is
a difference of two size-ledger explain runs read from their JSON (owner by owner, body by body):

- base: wz `6a816b6cd1` with SCE `9f512361c4c`, the reading the 11-30 ceilings and ratchets were
  set from (sessions 50,359, transport 20,289 for `pico-client-coop-nostd`; codec 64,308 for
  `pico-api-coop-nostd`);
- now: `int-1130b` at `ffa3b2f461` with the codec lane's `2d77638545` (C1cs run J).

Each grown job is classed (a) a structural step whose later step takes it back, (b) an accidental
growth fixed at its owner, or (m) bytes moved between jobs by a change of owner, the total not
grown. A ceiling, ratchet or budget is moved by none of the rows below.

## 1. pico-client-coop-nostd

Areas over their ratchet: sessions 50,359 -> 51,796 (+1,437), transport 20,289 -> 21,020 (+731).

| job | over | owner bodies (bytes now, change) | cause | lane, commits | class | when it comes back |
|---|---:|---|---|---|---|---|
| session | +1,253 | `link_facts` 733 (new; 695 of it in `CoopEngine::place_link_session`); `face_read::walk` 286 (new); `capi_coop::engine` +287, `session_tables` +161, `arena` +148, `wireexpr_resolve` +87; against `registry` -439, `direct` -217, `region` -95 | the link's facts copied at placement (K4a); the read's turn split while both forms stand: `face_turn` 1,077 -> 3,653, `life_turn` 1,061, `carry_look` 535, `LinkRx::serve` 877 (new) against `pump_turn` -2,936, `hand_lent_push` -2,148 (now `hand_push` 2,359) | U1 K4a `7df5cd5d51`, `3baa8916c6`; S1d `1051427537`, S1f-1 `bed495856d`, S1g `77b53cada1`, `1a14496735`, `34666f8b35` | (a), with one (b) inside it (section 3, B1) | S1g's remaining commit deletes `face_turn`, `life_turn`, `DirectFaces`, `DirectSlot`; S3 deletes `CoopEngine` and `Core` (docs/design/one-session-core.md 5.7, 5) |
| unicast | +1,243 | `session_actions` 5,296 (+1,003; 1,193 of it in `place_link_session`, 482 before); `session_core::link` 400 (new; 326 in `place_link_session`); `unicast_link` +131; `chain_staging` +100; `session_timeouts` +60 | the placement writes the link's half in place with its facts and its intents (K4b), resolves its place (K4c, K4e) and places the actions in the face row (S1e); the driver's defaults the facts read (`link.rs`); the link machine compiled by the SCE pin, its effects inlined into `process_event` (+398) where `sce_effect_*` and `sce_enter_5` were bodies (-679) | U1 K4b `a9b798cf36`, K4c `56f25258b2`, K4e `b8940155a2`, S1e `61edeaedc2`; SCE pin `08a844299f` | (a) and (m): the machine's bytes moved from the machines job (5,163 -> 760) | S1e's rest and S1g (the link session one column of the face row, `place_link_session`'s slot half gone); the `link.rs` share with B1 |
| links | +339 | `link_ends` of `StreamDriver` 68, `UdpDriver` 62, `IpLink` 21 (new); `runtime_impl` +186 (`RuntimeTables::runtime` 66 -> 199); `link_storage` +109; `executor` +80 | the ends the placement copies (B1); the runtime's values written where they stay (H6b); the link held in its row by generation | U1 K4a; heap-parity H6b `53f10826ec`; U3 TL1a `9a5e2f5a92` | (b) for the 151 B of ends, (a) for the rest | B1's fix; H14 (tasks named by slot, `RuntimeInner`, `TaskStore`, `SetOwner` in the region) |
| doors | +691 | `wz_capi_pico` (crate root) 1,160 in 60 bodies (new), of which `__rust_dealloc` 70 inlined calls 649 B; `os::no_std_host` 1,036 -> 185 | the host allocator's methods made one body each, so each site keeps the shim's call, whose lines named `lib.rs` (the macro) and so a door's family, `other` +566 | edge-parity Y1 `3a8aebcf76` | (m), fixed: `605f344e7d` | at once: the shim's lines are `os/no_std_host.rs`'s, the system job's, as before Y1 |
| collections | +504 | `core::ptr` 437 -> 1,101: `drop_in_place::<CoopEngine>` 600, `RuntimeInner` 206, `TaskStore` 95, `SetOwner` 31, `KeptSample` 56 (new); `drop_glue::<ActionsCell>` 285 (new) against `drop_in_place::<ActionsCell>` -88; `bounded` +112; against `tx_buf` -329 | the destructors became their types' own bodies, as heap-parity H3 and H5 state ("Moves"), out of `kept::Shared::last_placed` (1,150 -> 48, heap job) and the releases; the face's actions placed in its row | heap-parity H3 `3521924476`, H5 `8058a9f6a8`; U1 S1e `61edeaedc2` | (m) for H3, H5 (heap 5,663 -> 4,333); (a) for the actions' drop | H10 (the session held by its owner alone: the engine's last-holder drop goes), H14, H8 (`CellRc` out of the closed set) |
| multicast | +23 | `sce_forge_runtime::membership` +15, `datagram_peer` +8 | regenerated code at the new SCE pin | SCE pin `08a844299f` | (m) | read with the SCE pin's next move |
| keyexpr | +10 | `keyexpr_match::generated::key_facts` +14 | as above | SCE pin | (m) | as above |

Transport on use (`-on-use`, 19,853 -> 20,606) is the unicast row's owners again.

## 2. pico-api-coop-nostd

| job | over | owner bodies (change) | cause | lane, commits | class | when it comes back |
|---|---:|---|---|---|---|---|
| codec (area ratchet) | +1,879 | `sce_forge_runtime::chain` +2,101 (`walk_chain_with` instantiated for `()` 2,289 and for `ChainAdmission` 1,354, where one `walk_chain` 545 stood), `records` +421, `table` +249; `ext_admit` +1,420 (`show_query` 369 -> 2,195, `show` 1,308 -> 2,241); `network_message::request_read` +718, `response_read` +445; `wz_codecs::query_ext_body` +655, `query_value_zbuf` +532; against `lent_layout` -2,435, `sce_forge_runtime::reader` -2,293, `ext_view` -804, `codec` -729, `view` -529 | the generated readers walk each chain through a generic of the visitor, one copy per visitor type; the lent Query and reply read their extensions as decoded | SCE pin `08a844299f` (c195a42bf6a); L3 parity `f38eaa0a50`, `43ff7745fe`, `5b9a31f759` (merged into U1's lane at `843c2c1965`) | (b) in the generated code (two instantiations of one walk), SCE's to fold; (a) for L3 parity's moves | the SCE session (one walk over a dyn visitor, or one visitor type); the codec lane's next step |
| unicast | +1,496 | `link_life` +678, `session_actions` +569, `session_core::link` +312, `chain_staging` +237, `reassembly_dispatch` +160, `unicast_link` +129, `session_fsm_unicast` +126 | as the client's unicast row, and the life looked through one `FaceLook` | U1 K4a to K4e, S1e, S1f-1; SCE pin | (a), (m), and B1 | as the client's |
| links | +983 | `stream_link` +445, `link_storage` +433, `runtime_impl` +219, `cs` +90, `executor` +80, `group_transport` +74; against `interfaces` -553, `ip_stack` -288, `multicast` -273 (and `kept` -1,783, `link_cells` -312 in the heap job) | the link held in its row by generation; H6b; the interfaces answered in one walk (`each_interface`, a closure per question, `interfaces::keep` inlined 4 times, 605 B) | U3 TL1a `9a5e2f5a92`; heap-parity H6b; edge-parity T2 `2e72b6409e` | (a); T2's `keep` copies (b), net smaller | H8, H13; T2's `keep` out of line by its lane |
| doors | +4,006 | `wz_capi_pico` (crate root) 18 -> 3,556 against `os::no_std_host` 3,695 -> 250: the shim's inlined calls, counted in each door family by the name of the body they lie in (other +2,009, query-get, advanced, connectivity, session, pubsub, payload, keyexpr, liveliness); `wz_capi_pico::query` +575 (`QueryMarshal::write_deferred_copy` 335, H6a) | as the client's doors row; H6a | edge-parity Y1 `3a8aebcf76`; heap-parity H6a | (m), fixed: `605f344e7d`; (a) for H6a | at once; H7 |
| scouting | +428 | `scouting_host` +236, `scouting` +132 (`ScoutingCompiled::sce_deliver` 845 new), `wz_codecs::scout` +83 | the scouting machine compiled; the mandatory extension taken by the preset | SCE pin; codec-parity `7767f39a42` | (m) | the machines job fell with it |
| keyexpr | +35 | generated key facts | SCE pin | | (m) | |

## 3. Accidental growth

| id | what | bytes (client; api) | owner | fixed by |
|---|---|---:|---|---|
| B1 | a build with no reader of a link's ends copies them at every placement: `LinkFacts::of` reads the driver's `link_ends` (three `link_ends` bodies, the `HeldLinkEnds` copy, the ends' lock in `PlacedFacts`); the proven key is read by the core's own identity check and stays. The client's readers of the ends (`FaceLinkRow`, the admin space, the stats labels) are all behind `connectivity`, `transport-stats` or the admin crate | 151 in bodies, the rest of the copy inside the 1,036 B `link_facts::of` copy (to be read) | `wz-session-core` `link_facts.rs` | not fixed: a feature of the session core that its readers name (`visit_link_ends`, `with_link_ends`, `link_endpoints_all`, `LinkSeed::open`, `FaceLinkRow` and their callers in `wz-capi-coop`, `wz-capi-port`, `wz-capi-core`, `wz-runtime-coop`, `wz-runtime-tokio`, `wz-admin`), a change across seven crates and the feature census, for the main session to plan |
| B2 | `process_pool::give_back` inlined at every release, slot drop and payload block's return once H12 removed `Reserved::give_back`, the body they called | 1,072 in 10 copies; 1,466 in 14 | `wz-capi-pico` `process_pool.rs` | `1e8ba85707`: one body out of line |
| B3 | the allocator shim's inlined calls owned by `lib.rs` (the doors) instead of the heap they call | 1,160; 3,538 (moved, not grown) | `wz-capi-pico` `lib.rs` | `605f344e7d`: the macro defined in `os/no_std_host.rs` |

## 4. What to measure

- C1cs on the merge of this branch: doors and `doors/other` back under their ceilings on both cases
  (the client's doors at about 25,870 B against 26,341); the heap job down by about 700 B on the
  client and 1,100 B on the twin; the inline-copies rows of `process_pool::give_back`,
  `object_slot::give_back_laid` and `object_slot::drop` read again.
- The client's system job takes the shim's 1,166 B back: 4,468 + 1,166 = about 5,634 against its
  ceiling 5,599, so about 35 B over. Y1 itself grew the allocator's owners (crate root and
  `os::no_std_host`) by 309 B on the client (1,036 -> 1,345) and 111 B on the twin (3,695 -> 3,806)
  between the two readings, other lanes' allocation sites changing in the same interval: Y1 is
  for edge-parity to read again by line (a site's call of the shim with the layout's two words
  against the folded `malloc` call it replaced) before the system job's ceiling is judged.
- The sessions and transport ratchets of the client stay over until S1g and B1: the table's (a)
  rows are the U1 lane's transitional bodies, and the main session decides whether the ratchet waits
  for them or the step is held.
- B1's bytes, read by building the client with the ends not copied, before the feature is
  planned.

## 5. main at `dda08e6d88` against the recorded readings (2026-12-08)

Status: attribution, 2026-12-08. The four coop cases were read on main at `dda08e6d88` by the
coordinator (size-ledger `--explain`, log `20261208T073340Z-size-read-1208`); the curve of the
client case below is the same gate's `--explain` of each first-parent commit of main from
`5c303e783d` on, read with that commit's own gate and rules (a commit that does not build is
skipped, so an interval names the first-parent points on each side). Nothing here moves a
ceiling, a ratchet or a reading, and nothing here was read with `--write`.

### 5.1 Each area against its recorded reading

The recorded reading is the `reading` of the area row in `deploy/size_ledger.json` at
`dda08e6d88`, with the date it states: the client's sessions, doors, transport, driver and heap
are the reading of `6a816b6cd1` (section 1), written on 2026-11-30 by `5c303e783d`; the dates
11-26, 11-27 and 11-28 are older rows that commit did not rewrite.

| case | area | recorded reading (date) | dda08e6d88 | change |
|---|---|---:|---:|---:|
| `client-coop-nostd` | sessions | 50,359 (2026-11-30) | 69,385 | +19,026 |
| `client-coop-nostd` | doors | 34,767 (2026-11-30) | 32,899 | -1,868 |
| `client-coop-nostd` | transport | 20,289 (2026-11-30) | 20,020 | -269 |
| `client-coop-nostd` | driver | 21,922 (2026-11-30) | 25,513 | +3,591 |
| `client-coop-nostd` | keyexpr | 10,088 (2026-11-26) | 9,149 | -939 |
| `client-coop-nostd` | codec | 31,798 (2026-11-26) | 30,618 | -1,180 |
| `client-coop-nostd` | language | 17,953 (2026-11-26) | 8,920 | -9,033 |
| `client-coop-nostd` | heap | 5,663 (2026-11-30) | 2,373 | -3,290 |
| `client-coop-nostd-on-use` | sessions | 56,987 (2026-11-30) | 75,956 | +18,969 |
| `client-coop-nostd-on-use` | doors | 34,799 (2026-11-30) | 32,896 | -1,903 |
| `client-coop-nostd-on-use` | transport | 19,853 (2026-11-30) | 19,672 | -181 |
| `client-coop-nostd-on-use` | driver | 23,076 (2026-11-28) | 25,883 | +2,807 |
| `client-coop-nostd-on-use` | keyexpr | 8,006 (2026-11-28) | 9,139 | +1,133 |
| `client-coop-nostd-on-use` | codec | 27,405 (2026-11-28) | 30,621 | +3,216 |
| `client-coop-nostd-on-use` | language | 5,631 (2026-11-28) | 7,058 | +1,427 |
| `client-coop-nostd-on-use` | heap | 5,602 (2026-11-30) | 3,401 | -2,201 |
| `peer-coop` | sessions | 72,640 (2026-11-30) | 96,585 | +23,945 |
| `peer-coop` | doors | 41,022 (2026-11-30) | 36,883 | -4,139 |
| `peer-coop` | transport | 27,415 (2026-11-30) | 22,855 | -4,560 |
| `peer-coop` | driver | 37,694 (2026-11-30) | 41,575 | +3,881 |
| `peer-coop` | keyexpr | 8,147 (2026-11-27) | 9,149 | +1,002 |
| `peer-coop` | codec | 35,504 (2026-11-27) | 32,804 | -2,700 |
| `peer-coop` | language | 36,126 (2026-11-27) | 15,470 | -20,656 |
| `peer-coop` | heap | 7,143 (2026-11-30) | 2,601 | -4,542 |
| `api-coop-nostd` | sessions | 225,099 (2026-11-30) | 258,950 | +33,851 |
| `api-coop-nostd` | doors | 124,259 (2026-11-30) | 122,620 | -1,639 |
| `api-coop-nostd` | transport | 39,613 (2026-11-30) | 34,629 | -4,984 |
| `api-coop-nostd` | driver | 82,199 (2026-11-30) | 67,779 | -14,420 |
| `api-coop-nostd` | keyexpr | 9,253 (2026-11-27) | 9,770 | +517 |
| `api-coop-nostd` | codec | 64,308 (2026-11-30) | 58,247 | -6,061 |
| `api-coop-nostd` | language | 33,043 (2026-11-30) | 29,157 | -3,886 |
| `api-coop-nostd` | heap | 11,131 (2026-11-30) | 4,520 | -6,611 |

The case totals of these areas: client 192,839 -> 198,877 (+6,038), on use 181,359 -> 204,626
(+23,267), peer 265,691 -> 257,922 (-7,769), api 588,905 -> 585,672 (-3,233). Sessions grew in
every case (+19,026, +18,969, +23,945, +33,851) and driver in the three small cases (+3,591,
+2,807, +3,881); language, heap, transport and codec fell in most.

Against the job ceilings: the client's (set 2026-11-30) are over in session 57,933 / 43,728
(+14,205), links 16,837 / 8,813 (+8,024), text 7,609 / 5,180 (+2,429), doors 27,965 / 26,341
(+1,624; doors/session +1,384, doors/other +731), tasks 12,004 / 10,690 (+1,314) and other 37 / 0;
the api's (set 2026-12-08, rebased 2026-12-07) are over in session 204,917 / 200,476 (+4,441),
collections +4,002, text +1,757, scouting +1,494, tasks +749, multicast +482, unicast +312, links
+196 and five jobs by 60 B or less. The client's links job is the driver rows below and the
transmit ring (`tx_ring`, a sessions owner of the links job); its session job is the sessions
rows.

### 5.2 Client sessions, +19,026, by cause

The owner rules that changed between `6a816b6cd1` and `dda08e6d88` (`byte_cells` driver ->
heap; new rows for `wz_cdylib_runtime`, `wz_platform`, `wz_capi_pico::process_pool`,
`wz_capi_pico::object_slot`, `wz_runtime_coop::kept`, `wz_runtime_coop::link_cells`) move no
byte into or out of sessions, so no part of this growth is (m).

| first-parent point | sessions | change | owner bodies (change) | cause, commits | class |
|---|---:|---:|---|---|---|
| reading, `6a816b6cd1` | 50,359 | | | | |
| 0, `5c303e783d` | 52,110 | +1,751 | as sections 1 to 3 | U1 K4a to K4e, S1d to S1g (sections 1 to 3) | (a), as classed there |
| 48, `1fbc65f32f` | 52,482 | +372 | let-go and lent-record steps | `5b008d7b49`, `55e2ccb67c` | (a) |
| 144, `e8a7889f6f` | 58,217 | +5,735 | `capi_coop::engine` +2,454 (`put_on_links` 2,654 -> 4,249, `decide_alone` 667 -> 1,631, `drive_link` +814, `declare_row` +672), `slot_map` +1,282, `session_tables` +978, `face_table` +446 | entity link sets in the session tables and a write per link of its set (`4068911970`, `0d869a242a`, `cb7b0187b2`), each face's record in its face table place (`5fe7384434`), a column's place for each reach (`550404e881`) | (a) |
| 192, `1832ca3af9` | 60,298 | +2,081 | `face_turn` 3,081 -> `row_turn` 3,644, `pump` 2,794 (new), `hand_lent_push_held` 2,246 against `DirectSink::hand_push` -2,231 | the read's turn onto rows, the gate table with what places links (`a25f5c9dc5`) | (a): S1g's step; its rest returned at 256 |
| 256, `9a5d58cd8d` | 58,729 | -1,569 | `slot_map` -934, `key_arena` -841 | | (a) returned |
| 300, `72b8a0ad0c` | 61,322 | +2,593 | `capi_coop::engine` +1,346, `endpoint` 997 (new) | one endpoint reader (`fda02bde7f`), a link's Interest in its own arm (`ee9eca88b5`) | (a) |
| 306, `32c836d01b` | 68,645 | +7,323 | `slot_map` +3,757, `session_tables` +2,276, `image` 455 (new), `lend_session` 3,603 -> 3,091 | D5.2, rows at fixed offsets behind one handle (`002c82aa54`, `76c4638e75`, `db2eb46481`, `110b6feac9`, `3072d8db54`) | (b): `docs/design/region-rows-at-fixed-offsets.md` section 5 accepts the step only on a net decrease of every build of the size matrix, estimated -0.6 to -1.5 KB on the client; it landed at +7,323. Repaid at its owner by D5.3 and the slot map's shared find (`a1848b8bea`, `a7b7fe4fbf`, `f4739414de`, `2e10da956f`): `slot_map` 10,783 at point 375 is 5,873 now, under point 0's 6,071; `session_tables` 12,411 -> 10,426 |
| 312, `9a7fdf3507` | 69,425 | +780 | `endpoint` +514 | | (a) |
| 344, `91f2812b88` | 69,176 | -249 | | | |
| 375, `612f1c7e1f` | 74,857 | +5,681 | `put_legs::{closure}` 3,430 (new), `put_on_links` +2,204, `send_on_links` +1,394, `room_wait` 294 (new) | a blocking send waits for its room by one function, unheld, in every form (`bbb7971172`, `45975019b5`, `aea7744ffa`, `42e3ec8c97`); the transmit probe on in every build (`b6d4248780`) | (a): correctness of the blocking send and a build decision, with no later step that names these bytes (5.5); `put_legs`'s closure is 2,349 now |
| 450, `d271cf3f1d` | 69,876 | -4,981 | | D5.3, the one-body steps of the group and the key hold | (a) returned |
| 508, `a334e8ac8b` | 66,799 | -3,077 | | | (a) returned |
| 857, `ac26aa86c0` | 68,743 | +1,944 | `send_place` 2,419 (new), `tx_ring` 2,242 (new) | D4a, one send place (`92800158b6`), a transmit ring per link (`52aacab783`, `60dcf52f99`, `5e5e3ff1ba`) | (a), with no later step that names these bytes (5.5) |
| now, `dda08e6d88` | 69,385 | +642 | | | |

By owner, point 0 to now (+17,275): `capi_coop::engine` +5,557, `session_tables` +3,079,
`send_place` +2,419, `tx_ring` +2,242, `endpoint` +1,511, `face_table` +780, `face_rejoin` +734
(a link's fragments rejoined in zenoh-pico's shape, `c968e89ef0`), `room_wait` +705, `chunks`
+478, `image` +457, `filter_verdicts` +385; against `arena` -758, `key_arena` -668,
`registry` -516, `link_facts` -513, `due_word` -406, `one_thread_lock` -358. No (b) is open in
it: the one (b), D5.2's, is repaid in `slot_map` and two thirds repaid in `session_tables`
(+2,276 landed, +3,079 net over every later step of the table, which are (a)).

### 5.3 Client driver, +3,591, by cause

Point 0 reads 18,299 under its own rules and 20,657 under the reading's: `byte_cells` and the
host shim's bodies (1,953 B) are heap's since, 405 B doors'. So from the reading's tree to point 0
the content fell 1,265 B and the rules moved 2,358 B out (m). From point 0 to now, +7,214, over
the first-parent points 0 18,299, 144 19,864, 192 20,312, 256 27,008, 337 27,588, 375 29,936,
450 27,840, 508 27,839, 857 25,483, now 25,513:

| points | change | owner bodies (change) | cause, commits | class |
|---|---:|---|---|---|
| 192 -> 256 | +6,696 | `erased_socket` +1,760, `faces` +1,535, `link_region` +948, `udp_link` +572, `link_body` +543 against `ip_link` -567 | U3, one closed set of concrete link types (merge `3fa3119cf4`) | (a): U3's C1 and C2 (`docs/design/closed-link-set.md` section 4) are estimated at -1,000 to -1,900 |
| 337 -> 375 | +2,348 | `stream_link` +1,020, `faces` +446, `link_region` +313, `erased_socket` +130 | a stream owes what it does not take, in every build (`90e4ab3e0c`), and the blocking send's room (5.2, point 375) | (a) |
| 375 -> 450 | -2,096 | | the one-body steps | (a) returned |
| 508 -> 857 | -2,356 | `no_std_host` -2,091, `wz_cdylib_runtime` +1,743 (`reported_at` 1,055), `host_sync::raw` -1,223, `stream_link` -487, `ip_stack` -365 | the no-std runtime moved to its crate (`505669978b`), a panic's report written with no `core::fmt` (`829d5c4186`) | (m) for the move; (a) for the report, against language, which fell 17,953 -> 8,920 |
| the rest | +2,622 | | 0 -> 192 (+2,013) and the small steps between | not read body by body |

### 5.4 What the remaining deletion steps return

| case | S1g | S3 (D3-8): `Core`, `CoreLock` | S3: `SessionApi`, `Tickers` bodies | `KeyHolds` (stays, a seam) | of S3, in sessions | T7, T9 |
|---|---:|---:|---:|---:|---:|---:|
| `client-coop-nostd` | 0 | 0 to 4,635 | 0 to 0 | 386 | 0 to 3,861 | 0 |
| `client-coop-nostd-on-use` | 0 | 0 to 4,910 | 0 to 0 | 363 | 0 to 4,105 | 0 |
| `peer-coop` | 0 | 0 to 5,732 | 0 to 0 | 376 | 0 to 4,610 | 0 |
| `api-coop-nostd` | 0 | 0 to 13,669 | 0 to 3,325 | 552 | 0 to 14,694 | 0 |

- S1g returns 0: `face_turn`, `life_turn`, `DirectFaces` and `DirectSlot` have no body on
  main (docs/design/one-session-core.md 5.7, 5.13).
- S3 is D3-8's (docs/design/one-call-path.md 6, 11.11). The upper end is every body of `Core` and
  `CoreLock` and of the engine's `SessionApi` and `Tickers` impls on main, by area; the lower
  end is 0, since merging `Core` into the engine (S3b) moves its bodies to another name, and
  `SessionDrive` and most `SessionApi` forwards are inlined and have none. The api-one-body-per-job
  note judges S3 by bytes (A5, A7): only a body that is gone counts.
- T7 (`wz-capi-core`) and T9 (`wz-runtime-tokio`) return 0: neither owns a byte in any of the
  four cases (docs/design/tokio-engine-exit.md 3; T2e took both crates out of the pico build).

### 5.5 What no design step returns

Each area over its reading, less what S3 can return in it (its upper end, then 0). "No design
step" here means none of the four steps of 5.4; most of the sessions bodies are named by a step of
another note, which `docs/design/sessions-remainder.md` maps body by body:

| case | area | over the reading | bound to S3 (at most) | bound to no step |
|---|---|---:|---:|---:|
| `client-coop-nostd` | sessions | +19,026 | 3,861 | 15,165 to 19,026 |
| `client-coop-nostd` | driver | +3,591 | 505 | 3,086 to 3,591 |
| `client-coop-nostd-on-use` | sessions | +18,969 | 4,105 | 14,864 to 18,969 |
| `client-coop-nostd-on-use` | driver | +2,807 | 505 | 2,302 to 2,807 |
| `client-coop-nostd-on-use` | keyexpr | +1,133 | 0 | 1,133 to 1,133 |
| `client-coop-nostd-on-use` | codec | +3,216 | 8 | 3,208 to 3,216 |
| `client-coop-nostd-on-use` | language | +1,427 | 83 | 1,344 to 1,427 |
| `peer-coop` | sessions | +23,945 | 4,610 | 19,335 to 23,945 |
| `peer-coop` | driver | +3,881 | 632 | 3,249 to 3,881 |
| `peer-coop` | keyexpr | +1,002 | 0 | 1,002 to 1,002 |
| `api-coop-nostd` | sessions | +33,851 | 14,694 | 19,157 to 33,851 |
| `api-coop-nostd` | keyexpr | +517 | 0 | 517 to 517 |

Summed by area over the four cases:

| area | bound to no step, summed over the four cases |
|---|---:|
| sessions | 68,521 to 95,791 |
| driver | 8,637 to 10,279 |
| keyexpr | 2,652 to 2,652 |
| codec | 3,208 to 3,216 |
| language | 1,344 to 1,427 |

The sessions remainder is what new design must take: 68,521 to 95,791 B over the four cases, of
which the client's is 15,165 to 19,026, mostly the (a) rows of 5.2 that name no later step
(`capi_coop::engine`'s blocking-send legs, the entity link sets, the send place and the transmit
ring). The driver's is U3's remainder past C1 and C2 and the stream's owing. Keyexpr, codec and language grew only on
use and in the peer, against readings of 11-27 and 11-28, older than the rest.

### 5.6 The Windows all-doors library at `88c2ab6ef5` (hosted run 47994178989)

Read from the log of the run's x64 single package job (147233381186), whose step 9 grades
`pico-release-windows-x64` and step 10 the doors, and from the all-doors DLL's PDB of that run and
of run 47740171324 at `bcdccde0ca` (2026-12-07), built by the same compiler. The x86 single job of
the run had not ended when this was written.

**The compiler moved.** The runner's MSVC is 19.52.37029 (Visual Studio 18 2026, CMake 4.5.1); every
row read on 2026-12-03 was read with 19.44.35216 (Visual Studio 17 2022, CMake 4.2.1). zenoh-pico's
x64 text as the same build fell 438,686 -> 429,598 (-9,088), which alone takes the all-doors DLL's
reading of 2026-12-03, 1,889,081, from 4.3063 to 4.3973, under the row's 4.4140.

**Locks, by D9 rule 11.** Of the 46 lines that fail, 43 are door rows locked at their budget from a
19.44 reading. 25 of them hold their lock at the 19.52 reading and printed the row it sets; those
rows are locked again from it (`5c9a9d5ee9`): the reading moves, the budget and the verdict stand.
18 doors add more than their budget at 19.52 and print no row as a lock. The all-doors DLL carries every
capability (the owner's ruling of 2026-12-03, `090e313620`) and its size is held by a ratchet only
(the ruling of 2026-11-28, D9 rule 10), so the coordinator, deciding for the owner, held each of the
18 as a ratchet at its 19.52 reading, the form a door over its budget takes until it is within it
(`pico_host_ceiling.py`'s rule): `9186badc92` writes the row run 47994178989's job 147233381186
printed for each ("the row this reading sets", at `88c2ab6ef5`), budgets unchanged, so each refuses
growth and prints its distance to its budget. Door bytes now, budget, over, and the same door read on
2026-12-07:

| door | 12-08 | budget | over | 12-07 |
|---|---:|---:|---:|---:|
| e2e-receiver | 94,312 | 77,445 | +16,867 | 78,716 |
| e2e-sender | 97,564 | 81,135 | +16,429 | 82,660 |
| message-catalog | 145,476 | 129,593 | +15,883 | 131,404 |
| get-options | 4,496 | 1,612 | +2,884 | 4,620 |
| tls-mbedtls | 252,284 | 250,424 | +1,860 | 251,784 |
| open-declared | 3,500 | 1,985 | +1,515 | 3,452 |
| proto-text | 103,332 | 102,062 | +1,270 | 101,108 |
| segment-sender | 57,520 | 56,371 | +1,149 | 59,856 |
| publication-options | 10,944 | 10,054 | +890 | 11,328 |
| link-event-cause | 2,308 | 1,476 | +832 | 2,304 |
| supervision | 4,852 | 4,109 | +743 | 4,900 |
| object-pool | 6,244 | 5,720 | +524 | 5,380 |
| resource-snapshot | 22,928 | 22,464 | +464 | 27,812 |
| keyexpr-on-links | 880 | 542 | +338 | 532 |
| instance-key | 106,772 | 106,650 | +122 | 109,748 |
| link-settings | 5,804 | 5,732 | +72 | 6,000 |
| redeclare | 1,676 | 1,612 | +64 | 1,556 |
| encoding-parts | 248 | 230 | +18 | 248 |

Fourteen of the eighteen were over their budget on 2026-12-07 already. What grew most since is the
three doors of `wz-app-frame`'s end-to-end protection: the all-doors PDB reads `wz_app_schema::e2e_profile`
+8,751 (`read_expect` 2,634 new, `Profile::from_tree` +1,902), `wz_app_frame::e2e_frame` +5,432
(`resolve_header` 2,505 new), `e2e_receiver` +1,416, `e2e_stream_sender` +1,318: the checks of
2026-12-07 (`4f1d44b21c`, `2f6481c9e3`, `592d2f4982`, `80c9940bcb`, `00ee52dac6`, `4d6350837d`,
`de767e03d7`) and the judging of a config's `zext/e2e` (`dfcd60fab0`). Class (a), new work of
the door; a budget moves only by the owner's ruling (D9 rule 9), so the e2e lane either takes the
bytes back or proposes the budgets again with these bodies.

What the three end-to-end doors add, read from the run's kept libraries (`host-peer-admin` and
the same library with each door, their PDBs, code by procedure): e2e-receiver 78,374 B of code,
e2e-sender 80,136, message-catalog 120,594. Each carries a reader of the end-to-end profile
document at run time: `wz_app_schema::e2e_profile` 22,046 B (message-catalog 32,354), the JSON5
tree parser and lexer 7,189, `json_doc`'s pointer reads 4,805, `text_out`'s refusal texts 3,323;
34,040 B of the receiver's code and 43,756 of the catalog's, which reads a second document beside
it, the segment profile (`SegmentProfile::from_tree` and its readers, 4,582). Each door's
constructor is one body in a library of that door alone (`zext_e2e_receiver_new` 17,324,
`zext_e2e_sender_new` 15,144, `zext_message_catalog_new` 16,486), the profile's reader
(`Profile::from_tree`, 10,397 where it is out of line) inlined into its one caller. In the all-doors DLL,
which carries the three, the reader is already one body (`Profile::from_tree` 10,397,
`zext_e2e_receiver_new` 2,285, `zext_e2e_sender_new` 1,564 in its PDB), so the all-doors DLL counts it
once and each door's row counts it whole. Moving the reader out of line in a door's own library
moves its bytes from the constructor to `from_tree` and returns nothing, and the catalog holds
one reader of each document, not two of one. What could come back, as estimates, none read:

| step | deletes | est. B |
|---|---|---:|
| the profile handed in its compiled form, read by no JSON5 reader (`docs/design/e2e-compiled-profile.md`) | the run-time reader | -30,000 to -40,000 per door row; in the all-doors DLL only where it does not keep the JSON door, the owner's |
| the frame's own bodies read by line (`logical_value` 6,199, `resolve` 5,987, `zext_e2e_receiver_judge` 5,178, `StreamSender::with_profile` 5,583) | not known before the reading | not estimated |

What grew between the two runs is the e2e commits of 2026-12-07 named above and the refusals said
in pieces with no `core::fmt` (`d787465750`, `1c961a1750`, `67f3681d3a`, `9428048876`), which
add `text_out`'s writers (2,784 B in each door) to take `core::fmt` out: class (a). The run of
2026-12-07 kept no libraries, so no body of that growth is read against its owner.

The transfer doors' rows grew by the library under them: transfer-receiver 825,537 -> 855,461
(+29,924), of which the base library +12,556 (the IOCP driver), e2e-receiver's door +15,596 and its
own +1,772 (24,452 -> 26,224 over e2e-receiver's library); transfer-sender 837,137 -> 867,373
(+30,236): base +12,556, e2e-sender +14,904, its own +2,776 (32,108 -> 34,884). Its own share is the
transfer refusals said in pieces (`1c961a1750`, `transfer_sender.rs`). No (b) is read in either.
The growth is the owner's features (the e2e of 2026-12-07, every capability in the all-doors DLL) and the
IOCP driver's structure, class (a), so both rows are relocked at these readings (run 47994178989,
job 147233381186, `88c2ab6ef5`), with no margin added by hand (the coordinator's ruling).

Two ratchet rows of behaviours over the like-for-like library also read over: transfer-receiver
1.9913 over 1.9697 and transfer-sender 2.0190 over 1.9974 (set 2026-12-07 at 19.52), the same
`wz-app-frame` growth through the end-to-end doors each implies.

**The all-doors DLL, +172,980.** Text 1,809,881 (2026-12-07, 4.2130) -> 1,982,861 (4.6156), of which
+150,392 is code by the PDB's procedures: `wz_session_core` +42,906, `wz_capi_coop` +26,064,
`wz_capi_pico` +24,280, `wz_runtime_posix` +17,622 (its `windows` module +16,063: the IOCP
driver), `wz_app_schema` +11,863, `wz_app_frame` +11,793, `core` +9,916, `wz_ext_pubsub` +5,160,
against `wz_capi_port` -3,612. By the job's rows: the doors the all-doors DLL carries add 100,684 more
over their library than on 2026-12-07 (config-document +31,064, app-transport +17,116,
e2e-receiver +15,596, e2e-sender +14,904, message-catalog +14,072, message-payload +9,324,
replay-cache +6,292); the 24 behaviours read for the first time add 64,376 over the twin, all but
`reassembly-router` carried by the all-doors DLL (`090e313620`, `0c9a23c4b0`), by the owner's ruling of
2026-12-03 that the package carries every capability and its policy turns each on. The row is a
ratchet with no win target (D9 rule 10): no budget or row move clears it, so the bytes come back or
the owner decides. The behaviours are the owner's ruling, the doors' growth (a) and the (b) below;
this note moves no row.

**(b), fixed at its owner.** `wz_capi_pico::config_policy::apply_document` is one body of 11,760 B,
new in this window (`3e405a8d7b`, `4ea497624c`, `3f691209ff`, `dfcd60fab0`). Its inline sites
are 95 of `try_fold`, 101 closures and six of `next_locator`: the document's values
(`Written::values`, each row and the locators of its list read again by the JSON5 lexer) went to
the all-or-none write as an `impl Iterator + Clone`, which `ConfigState::insert_each` and
`ConfigEntries::insert_each` walk at each step (the limits key, a key named twice, each key's plan,
the write), each walk a copy of the lexer's chain in the body. `fc04b92c72` lists the values once
and hands the write the list's iterator; its bytes are the next hosted run's reading. Not read:
`wz_session_core::group_step`'s `read_one` closure, 9,920 -> 14,165 (+4,245), and app-transport's
+17,116, which needs the explain of the two kept libraries (the 2026-12-07 run kept none).

**The owner's ruling of 2026-12-08: the x86 doors and both all-doors rows relocked.** The run's x86
single job (147233381282) ended after this section was first written. Of its failing rows, 27
hold their lock at the 19.52 reading and were relocked from the row each printed (`a9fd4bf47f`);
18 doors read over their bound: 16 doors locked at a budget that add more than it at 19.52, and
the two transfer rows over their ratchets (transfer-receiver 2.4141 over 2.3365, door 23,568 ->
25,088; transfer-sender 2.4311 over 2.3581, door 29,112 -> 30,508; both set 2026-12-07 at 19.52).
The two all-doors rows read over their ratchets too: x86 5.4714 over 5.1879, x64 4.6157 over 4.3063
(both set 2026-12-03 at 19.44). The owner ruled each of these 20 rows relocked at the row the run
printed for it ("the row this reading sets": job 147233381282 for x86, 147233381186 for x64), with
no margin added by hand: a door's budget stands, its row a ratchet at its 19.52 reading that
refuses growth and prints its distance to the budget, as the x64 doors above.

The basis: the x64 attribution of this section, the same run (the end-to-end doors' work of
2026-12-07 and the IOCP driver, class (a); no (b) is read in a door's row), and the compiler,
19.44.35216 -> 19.52.37029. The x86 growth cannot be split between the two: every x86 row but the
transfer pair was last read on 2026-12-03 with 19.44, and the run kept no x86 library of
2026-12-07 to read against, so the x86 rows take the x64 attribution and nothing below is read on
x86 by body. The all-doors row's x64 reading includes `apply_document`'s 11,760 B, the (b) above,
read at `88c2ab6ef5` before its fix (`fc04b92c72`): the next reading after that fix is the one
that tells whether the row tightens.

| door | door B, 19.52 | budget | over | door B, 2026-12-03 at 19.44 |
|---|---:|---:|---:|---:|
| e2e-receiver | 84,868 | 67,814 | +17,054 | 66,160 |
| e2e-sender | 85,100 | 70,516 | +14,584 | 68,796 |
| message-catalog | 124,540 | 111,615 | +12,925 | 108,892 |
| segment-sender | 49,604 | 46,367 | +3,237 | 45,236 |
| get-options | 4,028 | 1,202 | +2,826 | 1,172 |
| publication-options | 10,096 | 9,107 | +989 | 8,884 |
| open-declared | 2,716 | 1,866 | +850 | 1,820 |
| supervision | 5,224 | 4,416 | +808 | 4,308 |
| link-event-cause | 1,936 | 1,251 | +685 | 1,220 |
| declarations-synced-event | 14,964 | 14,437 | +527 | 14,084 |
| redeclare | 1,620 | 1,276 | +344 | 1,244 |
| object-pool | 5,320 | 5,068 | +252 | 4,944 |
| link-settings | 5,524 | 5,294 | +230 | 5,164 |
| keyexpr-on-links | 648 | 632 | +16 | 616 |
| encoding-parts | 212 | 197 | +15 | 192 |
| config-drive | 80 | 78 | +2 | 76 |

### 5.7 Bodies kept because their preset's upstream does the same (2026-12-09)

Two rows of the 2026-12-09 repayment list stay in their builds: each is a behaviour the preset's
upstream has, and the property it keeps is one a program sees, so neither moves behind a switch
and neither is cut. The coordinator's ruling of 2026-12-09 keeps both on this ground.

| body | bytes, as the list reads them | what upstream does (pinned 1.10.2) | the property kept | where wz keeps it |
|---|---:|---|---|---|
| the keep-alive turn beside the read (`lease-beside-read`) | about 2,800 | zenoh sends a keep-alive from each link's transmit task (`io/zenoh-transport/src/unicast/universal/link.rs` @ `async fn tx_task(`, the send after `io/zenoh-transport/src/unicast/universal/link.rs` @ `let message: TransportMessage = KeepAlive.into();`), a task apart from the one that calls the callbacks; zenoh-pico runs its keep-alive, lease and read as tasks of one executor (`vendor/zenoh-pico/src/net/session.c` @ `tasks[_Z_TRANSPORT_TASK_KEEP_ALIVE] = _zp_unicast_keep_alive_task_fn;`) | a session whose callback blocks still sends its keep-alives, so its peer does not close the link at the lease's end | the zenoh-c preset alone (`crates/wz-capi-c/Cargo.toml` `os-host`); the pico preset leaves it off, as zenoh-pico's one executor does |
| the blocking send's chain kept in the send place | about 5,200 (`send_place`) | zenoh waits for room fragment by fragment, a deadline per fragment (`io/zenoh-transport/src/common/pipeline.rs` @ `deadline.on_next_fragment();`); zenoh-pico takes the transmit lock and waits for it under `Z_CONGESTION_CONTROL_BLOCK` (`vendor/zenoh-pico/src/transport/common/tx.c` @ `static z_result_t _z_transport_tx_send_n_msg(_z_transport_common_t *ztc, const _z_network_message_t *n_msg,`) | a blocking put of a message larger than a batch is sent whole or not at all, its fragments in order and none of another message between them | every coop build (`wz-capi-coop` `engine/direct.rs`, `send_place_is_free`) |

The upstream paths are of the zenoh tree `upstream_root()` resolves
(`scripts/lib/upstream_citation_anchor_gate.py`) and of `vendor/zenoh-pico`.
