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
| session | +1,253 | `link_facts` 733 (new; 695 of it in `CoopEngine::place_link_session`); `face_read::walk` 286 (new); `capi_coop::engine` +287, `session_tables` +161, `arena` +148, `wireexpr_resolve` +87; against `registry` -439, `direct` -217, `region` -95 | the link's facts copied at placement (K4a); the read's turn split while both forms stand: `face_turn` 1,077 -> 3,653, `life_turn` 1,061, `carry_look` 535, `LinkRx::serve` 877 (new) against `pump_turn` -2,936, `hand_lent_push` -2,148 (now `hand_push` 2,359) | U1 K4a `7df5cd5d51`, `3baa8916c6`; S1d `1051427537`, S1f-1 `bed495856d`, S1g `77b53cada1`, `1a14496735`, `34666f8b35` | (a), with one (b) inside it (section 3, B1) | S1g's remaining commit deletes `face_turn`, `life_turn`, `DirectFaces`, `DirectSlot`; S3 deletes `CoopEngine` and `Core` (u1-one-session-core.md 5.7, 5) |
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
