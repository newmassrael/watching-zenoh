# Size steps: the client cases' areas broken into body-level steps, and every cell above 1 after them

Status: design, 2026-11-28, lane size-steps. Nothing was built, run or measured by this lane. It
breaks `docs/size/win-budget/text.md` section 10 into ordered steps per area for `pico-client-coop-nostd`
(D12) and its on-use twin `pico-client-coop-nostd-on-use`. It also gives the structure, or the
contract, for each cell that `docs/size/readings/closure.md` (branch closure-table) leaves above 1 after every design.
It changes no other design note.

Basis: the size ledger's `--explain` of the two client cases, read 2026-11-28 by the main session
(zenoh-pico pin `6a881c21da`); the body tables of `docs/c-abi-migration/base-sessions.md` 2, `docs/c-abi-migration/base-doors.md` 2 to 4,
`docs/c-abi-migration/base-transport.md` 1 and `docs/c-abi-migration/base-driver.md` 1 (2026-11-27 readings); the step tables of
`docs/c-abi-migration/arch-l0-driver.md` 4, `docs/c-abi-migration/arch-l4-facade.md` 4 and `docs/c-abi-migration/arch-l3-rows.md` 6. A figure with no source is
this note's estimate and is marked so.

Owner ruling applied (2026-11-28): the win target is zenoh-pico's own preset bundle
(`configs/zenoh-pico_defconfig`) on Linux and on Windows: the client and peer cases,
`pico-api-coop-nostd`, `pico-api-windows-x64` and `pico-api-windows-x86`. The all-doors DLL rows and
the single-door rows are a ratchet (never grow) and a budget per door, not win targets (section 7).

## 1. The reading

| area | D12 | on use | zenoh-pico | D12 over | on use over |
|---|---:|---:|---:|---:|---:|
| sessions | 62,759 | 69,336 | 27,508 | +35,251 | +41,828 |
| doors | 39,190 | 39,904 | 19,034 | +20,156 | +20,870 |
| transport | 20,125 | 20,276 | 13,951 | +6,174 | +6,325 |
| driver | 23,849 | 23,103 | 16,049 | +7,800 | +7,054 |
| keyexpr | 7,998 | 7,996 | 13,490 | -5,492 | -5,494 |
| codec | 28,361 | 28,358 | 35,440 | -7,079 | -7,082 |
| language | 9,573 | 5,284 | 45,028 | -35,455 | -39,744 |
| seven areas | 191,855 | 194,257 | 170,500 | +21,355 | +23,757 |

These figures differ from the committed ratchet rows of `deploy/size_ledger.json` (transport
25,102 there). Main reads the four cases with `--measure` again before any step below is judged.
The on-use twin differs from D12 mainly in `wz_session_core::on_use` (+9,846 B in sessions:
per-type drops and counted constructors of the first-use columns), less `key_arena` (-2,941),
`arena` (-663) and `region` (-350).

Under the 2026-11-27 ruling the storage moment is a preset axis: at-open (D12) in the package, on
use in the zenoh-pico preset. So the like-for-like case is the on-use twin. D12's lay-out at open
(about 4,000 B of sessions, `docs/c-abi-migration/base-sessions.md` 2.1) is contract C28 of
`docs/c-abi-migration/contract-switches.md` and is not charged against the twin.

## 2. Method: bound each job at zenoh-pico's same job

`text.md` 10.2 bounds components that do not line up with the jobs `docs/c-abi-migration/base-sessions.md` 2 measured
on both libraries. For example, S1's bound is 3,000 against "about 2,800" in pico, but pico's
declaration, key and write-filter jobs read 9,767 B on the same build (3,057 + 1,858 + 4,852).
A bound below pico's own job is either a structure wz has not described or a misreading, and a
lane cannot check it at its landing. This note therefore bounds each job at zenoh-pico's same
job, read on the same reading:

- a **job bound** is the pico column of the body table, plus any contract named for that job;
- a job pico counts in another area gets bound 0 in this area. It is moved to the layer that
  owns it, by code where the module is in the wrong layer, or by a ledger rule (the owner's) where
  only the classification differs;
- the job bounds sum to zenoh-pico's area by construction, so an area whose every job lands under
  its bound is at or under 1;
- each step lands with its job's ledger row held under its bound (the per-owner rows of
  `text.md` 10.5). A step's estimate tells only the order of the steps. The bound is what a
  landing is judged by.

Where the designed steps' estimates do not reach the bound, the table says so in its "left"
column. That remainder is the work of this note's added structures (marked **new**).

## 3. Sessions (D12 62,759, on use 69,336, against 27,508)

### 3.1 Jobs, bounds and steps

| job | wz bodies (2026-11-28) | wz | pico job | bound | steps, in order | expected | left |
|---|---|---:|---:|---:|---|---:|---:|
| J0 generated key-expression code placed in sessions | `out/wz-session-core/` `keyexpr_chunk_kind` 513, `keyexpr_shape` 435, `keyexpr_relation` 291, `keyexpr_chunk_end` 208 (placed by the out tree's crate), `key_facts` 610 (placed through `session_tables`) | 2,057 | 0 (pico's keyexpr) | 0 | **SS-0 (new, no lane needed)**: the gate places a generated file by the module whose `include!` names it (here `keyexpr_match::generated`, which `deploy/size_ledger.json` already rules keyexpr), ahead of the module the bodies beginning in it share. Today the gate falls back to the crate when no body begins in the file, and `key_facts` is placed by the `session_tables` bodies its functions were merged into | -2,057 (keyexpr +2,057, still 0.74) | 0 |
| J1 open, arena, assembly, zid, endpoints | `assemble` 3,539, `lend_session` 3,323, `open_links` 902, `z_open` 486, `engine_of` 450, `OpenEndpoints::write_into` 423, `session_zid`, `kept_span` | about 12,000 | 4,351 | 4,351; D12 +4,000 (C28) | SO-1 the line reading `docs/c-abi-migration/base-sessions.md` 3.1 asks for (`objdump -d -l --inlines` of `assemble` and `lend_session`), cell M-OPEN, main's; SO-2 (T-OPEN, S3) the `Core` written where it lies: each layer's rows (`TransportRows`, `SessionRows`, `PlaceRows`) initialised in their region places by one out-of-line maker each, not built in the frame and moved into `engine_of`; SO-3 one cold unwind of a partly made `SessionLent` for every refusal after `lend_session`, in place of a drop at each refusal; SO-4 (S10) the open plane over `&mut SessionPlane`, generic only in the one call that makes the link stack | -3,000 to -4,500 | D12 0 to +1,500; on use +3,000 to +4,500 |
| J2 a subscriber's declaration and undeclaration | `SessionTables::undeclare_subscriber` 1,918, `Declaring::declare::<Subscriber>` 1,444, `Declaring::keyed` 1,032, `declare_subscriber_on_wire` 924, the engine's `undeclare_subscriber` 760 | 6,078 | 3,057 | 3,057 | SS-3 (T-DECL, S1; with `docs/c-abi-migration/arch-l4-facade.md` F4 to F6, branch t-decl landing F6's filtered half): one `declare(kind, key, row)` and one `undeclare(kind, handle)` over `EntityKind` facts, reached through `RawSlots` (the untyped face of `slot_map.rs`), so neither the kind nor the storage policy (`Region`, `OnUse`) makes a copy | J2 to J4 together -3,500 to -5,000 | J2 to J4 +900 to +2,400 |
| J3 a key's declaration and its holds | `declare_keyexpr_where` 1,190, `SessionKeys::key` 614, `KeySpace::key` 437, `key_arena`'s lines in 27 bodies (3,075 in all) | about 3,950 | 1,858 | 1,858 | SS-1 B1 S-KEY (branch base-sd); SS-3's key arm: one lookup body from a key's text to its row, not generic over the policy | in SS-3; B1 -300 to -800 | in SS-3 |
| J4 write filters and matching listeners | `declare_write_filter` 2,003, `undeclare_write_filter_quietly` 820, `read_matching` 632, `declare_filter_matching_listener` 587, `undeclare_matching_listener` 511 and 351 | 4,904 | 4,852 | 4,852 | SS-2 B2 (branch base-sd); SS-3's filter arm | B2 -150 to -300 | in SS-3 |
| J5 a peer's declarations, the replay | `dispatch_iteration_event_with_local` 1,013, `replay::told` 981, `take_control_of_event` 763, `apply_undeclared` 405 | about 4,200 | 5,355 | 5,355 | none; S7 may not grow it | 0 | won by 1,149 |
| J6 the receive and the delivery (hot) | `DirectSink::event` 2,012, `deliver` closure 917, `hand_row_by_row` closure 776, `pin_subscribers` 441 | about 6,840 | 5,986 | 5,986 | **SS-7 (new)**: one delivery form. A pinned fan-out of one row is the fan-out of N rows with N = 1, so `hand_row_by_row` is removed and `deliver` calls the row's callback from the same pinned walk; `docs/c-abi-migration/arch-l4-facade.md` F7 removes the second indirect call | -300 to -700 | 0 to +550 |
| J7 the put (hot) | `put_on_links` 2,249, `decide_alone` 501, `send_on_links` 361, `plain_put_params`, `live_to_publish`, `write_push` | about 4,890 | 535 | 535 | **SS-4 (new, with `docs/c-abi-migration/arch-engine-own.md` section 6)**: S9 applied to the put. A build of one face (`faces::OneFace`, a client) has no set of faces to choose among, and no other face to hand a dropped publish to (policy C31). Its put is the face's batch write, chosen by a `const` of the build, and `put_on_links` with its hand-off is compiled only where the face set is a table | -2,500 to -3,500; instructions per put lower | +850 to +1,850 |
| J8 a face's link life and dial, in the engine | `link_turn` 2,695, `drive_link` 1,028, `place_link_session` 658, `close` 827, the dial row's bodies | about 6,200 | 180 | 180 | SS-6: `docs/c-abi-migration/arch-l0-driver.md` 6b-2 to 6b-6 (the life read by L2, one carrier), then S10: the face plane over `&mut SessionPlane`, returning a `PlaneVerdict` its one generic caller carries out | -1,500 to -2,750 | +3,300 to +4,500, see 3.2 |
| J9 transport jobs written in session-core modules | `link_life` 2,055, `chain_staging` 876, `unicast_transport` 270, `datagram_peer` 278, `session_init_params` 254, `peer_init_caps` 232, `session_timeouts` 197 | about 4,160 | 0 (pico's transport) | 0 | SS-9: these modules are L2 by `c-abi-architecture.md` 3 and 5.6 (a face's link lifecycle). Named transport by the rules of `deploy/size_ledger.json`, as `drive` and `unicast_rx` are already (D9 ruling, 2026-11-28, built; section 8). The case's total does not move | -4,160 (transport +4,160) | 0 here; section 5 takes them |
| J10 extension admission | `ext_admit::judge_entry` 989, `read_chain` 404, `read_declare` 426, `read_push`, `read_interest`, `read_oam` | 2,499 | 0 (pico's codec, 911) | 0 | SS-8a: C33, the rules zenoh-pico's reader lacks, moved to `ext_body_rules` behind the capability `ext-body-rules`, off in the preset (built); SS-8b: `ext_admit`, now only the reading zenoh-pico also does, named codec by a ledger rule beside `ext_chain` and `ext_view`, and `ext_body_rules` left in sessions (D9 split, built; section 8) | -600 to -989, then -1,500 to the codec | 0 |
| J11 the slot map's inlined lines | `slot_map`'s lines in 54 bodies (5,975), largest in `declare_write_filter` 459, `undeclare_write_filter_quietly` 456, `Declaring::declare` 390, `deliver` 371 | 5,975 | 14 | 14 | **SS-10 (new, T-ROWS, S2)**: a row written in its slot and read where it lies. `insert_with_row` writes the row in place (it exists); `insert` returning `CapacityFull<T>` and `remove` returning `Removal<T>` move whole rows by value through every caller, and each caller inlines the move and the free list's bookkeeping. The typed face keeps `get`, `pin` and in-place writes, and the cold `take_free` / `retire` stay one body in `Core` (already out of line) | -1,500 to -2,500 | +3,500 to +4,500, in J2 to J4's bound once their rows are written in place |
| J12 the rest | `wireexpr_resolve` 1,059, `pinned` 904, `in_place` 818, `declare::subscriber` 791, `id_map` 716, `locator_grammar` 622, `sample` 489, `runtime_cell` 434, `registry` 403, `publish_options` 394, `encoding_hint` 391, `region` 350, `one_thread_lock` 339 | about 7,700 | about 5,400 (`session.c`, `utils.c`, `resource.c` rest) | 5,400 | S7 (T-DECL's remote plane) for `declare::subscriber`, `id_map`, `wireexpr_resolve`; D10 for `locator_grammar` (section 4); `docs/c-abi-migration/arch-l3-rows.md` D7 for `registry` | -1,000 to -2,000 | +300 to +1,300 |

### 3.2 What the steps reach, and what is still missing

The estimates above sum to -21,000 to -29,000 of the +35,251 (D12), SS-9's 4,160 included. That
leaves the area at 34,000 to 42,000 (1.23 to 1.52). The bounds sum to 27,508. The difference is
J1's contract (C28, D12 only), C30 (the generation-checked handle, 1,600 to 2,100 over sessions and
doors, an owner's decision), and form that the estimates do not reach: J8 above all (a face's life
written in six bodies of the engine where pico's link life is 180 B in its sessions and the rest in
its transport) and J11.

Added structure for J8, **SS-11 (new)**: a client's face is the session's one link. Its life is a
field of the transport value (the `UnicastLink` of 6b-6), stepped by the read task's one call.
`link_turn`, `drive_link` and `place_link_session` stop being three bodies of the engine over
`L, C`: they become one `turn(&mut Transport, input, now) -> Effects` in L2 (counted in transport)
and a 200 to 400 B effect carrier in L0. That is the form pico writes as `_zp_unicast_read` plus
`_z_unicast_handle_frame`. Expected: J8 to 300 to 500 B in sessions (-5,700) and +1,500 to +2,500
in transport. It waits on 6b-6.

With SS-11 the sessions area reaches 28,300 to 36,300 by estimate (1.03 to 1.32). The
remaining form is J1's SO-2 to SO-4 and J11 to J12 above their middle estimates; each lands under
its job bound or is red at its landing.

### 3.3 The on-use twin's own steps

| step | bodies | expected | note |
|---|---|---:|---|
| OU-1 one untyped drop of a first-use column, **built** (`c3b51a94b4`) | `bounded::drop_row::<FaceTables>` 798, `drop_glue::<SessionTables<_, OnUse>>` 793 | -600 to -1,200 | The walk over the rows was one body already (`bounded::drop_rows`); what each column type carried was the drop around it: its base, the walk's call, and the give-back with its size and count checks. `on_use::drop_column(rows, from, to, count, &RowFacts)` is now that one body, out of line, and the drop of a `FirstUse` and of its iterator hand it the column's words and a static `RowFacts` of their type (size, alignment, the row's drop or none), so the drop glue of a table of columns (`FaceTables`, `SessionTables<_, OnUse>`) makes one call a column. Tests: `on_use::tests::every_value_of_a_column_is_dropped_once` (unchanged) and `one_body_drops_every_columns_values_where_they_lie` (values of no bytes dropped once each at a place aligned for them, by the column and by its iterator; no walk for a type with no drop). D12 keeps no first-use column, so only the on-use twin moves; a session's drop is not on the receive path, so its instructions do not move. This does not repeat the stopped S3 of `docs/c-abi-migration/base-driver.md`: those were four values each with its own drop; here one column body drops rows of any type |
| OU-2 (new) counted sets built by one constructor | `registry::counted::count_set` 749, `RegistryOf::counted` 258, `CountedIds::<HeapKey, 16>` 263 | -500 to -800 | the counted form is the region form with each column's count read at first use (heap-native 2.2). Its constructor is the region form's lender over `OnUse`'s source, not a second maker. Not started: no step lands before its constructor is written as the region lender over `OnUse`'s source (heap-native 2.2), which this lane has not designed |
| OU-3 (new) `SlotMap::counted` one body | four copies of 250 B (`Keyexpr`, `Subscriber`, `WriteFilter`, `MatchingListener`) | -600 to -750 | the constructor writes `Core` and an empty column, so it needs no type: one `counted_core(rows)`. **Held** (2026-11-28): the premise holds (the value it writes is two `FirstUse` of no rows and a `Core`, none of it typed), but the body as written folds to a few compares and stores, so the 250 B a copy are not its own work; which inlined code they carry needs the disassembly of one copy (`objdump -d -l --inlines` of `SlotMap::<_, _, _, OnUse>::counted` in the on-use twin) before a step is written |

## 4. Doors (D12 39,190, on use 39,904, against 19,034)

| job | wz (2026-11-28, by file) | wz | pico job | bound | steps, in order | expected | left |
|---|---|---:|---:|---:|---|---:|---:|
| D-A export shells | 256 `z_*`/`zp_*` exports, 14,321 B; 130 of them at most 16 B | 14,321 | in `api.c` 12,315 with the marshals | 3,100 (256 at about 12 B) | DS-3 (T-DOORS, D8): each export a tail call into one of nine marshals with its `&'static DoorFacts`; D9 options defaults as images (today 250 B in 8 exports) | -7,000 to -9,000, with D-B | see D-B |
| D-B nine marshals | the bodies the exports call: `declare_subscriber_with` 1,315, `open_request` 1,358, `clone_sample_marshal` 1,150, `publisher_write` 775, `session_write` 702, `key_from` 728, `kept_with` 882 | inside D-A and the files | in `api.c` | 3,200 | DS-2: F4 to F10 (`docs/c-abi-migration/arch-l4-facade.md` 4); F6 (branch t-decl) is the declare marshal | -1,750 to -3,200 | together with D-A +1,500 to +3,500 |
| D-C bytes and serialization | `bytes` 5,458, `serde` 1,906, `string_array` 545 | 7,909 | 5,304 (`serialization.c` 4,886, its header 418) | 5,304 | DS-4 (D3): one chain type for `z_bytes`, its writer and its reader; the serializer writes into the chain's tail, not through `ByteBuf::reserve` | -2,000 to -2,600 | 0 |
| D-D the doors' growth path | `os::no_std_host` 1,374 (`RawVecInner::finish_grow` and the global allocator's shims), +643 on use | 1,374 | 0 | 0 | **DS-5 (new)**: a door's buffer (`ByteBuf`) takes its blocks from the process pool's chain (`Block::with_room`) and never grows a `Vec`, so no `RawVec` grow body is linked in the doors | -900 to -1,374 | 0 |
| D-E encodings | `encoding` 1,380 | 1,380 | 1,386 | 1,386 | none | 0 | 0 |
| D-F configuration, endpoints | `config` 1,182, `endpoint` 889 (and `locator_grammar` 622 in sessions) | 2,071 | about 800 (`zp_config_insert`) | 800 | DS-1 C9 (`config-limits` off in the preset); DS-6 D10: one locator reader; the door's config keys read by the driver's reader | -1,600 to -2,300 | 0 |
| D-G objects and their pools | `process_pool` 1,386, `object_slot` 1,128, `abi` 762, `ffi::boundary` 846, `ffi` 765 | 4,887 | about 1,200 (`_Z_OWNED_FUNCTIONS_*`) and pico's `_z_rc_*` in its language area | 1,200 plus about 1,800 no-heap contract | D2's `TypeFacts` pool (move, drop, check, null, take, give back as one body per operation) | -1,000 to -1,700 | 0 to +700 |
| D-H handlers, clocks, platform | `handlers` 1,108, `os::unix` 545, `platform` 470, `zid` 445 | 2,568 | 0 here: pico's `_z_fifo_mt_*` in language, `system.c` in driver | 0 | DS-8: by a ledger rule `handlers` goes to language, `os::*` and `platform` to driver, as pico's same files lie (D9 ruling, built) | -2,568 (language +1,108, driver +1,460) | 0 |
| D-I the port's vocabulary | `wz_capi_port` 1,036, `held_key` 276, `peers` 100 | 1,412 | 0 | 0 | F9, F10, F11 (`docs/c-abi-migration/arch-l4-facade.md`) | -800 to -1,400 | 0 |
| D-J matching, write filter, refusals | `matching` 943, `write_filter` 687, `refusal` 98 | 1,728 | in `api.c` | in D-B's bound | F2, F6; D11 (the refusal as a load from `static [i8; N]`) | -400 to -700 | in D-B |

Sum: -18,400 to -24,500 against +20,156. The doors reach 0.84 to 1.12 by estimate, and at most 1
when each lands under its job bound. DS-8 moves +1,460 into the driver, which section 6 counts.

## 5. Transport (D12 20,125, on use 20,276, against 13,951)

| job | wz (2026-11-28) | wz | pico job | steps, in order | expected |
|---|---|---:|---:|---|---:|
| T1 the machines' runtime | `sce_rust_runtime::engine` 2,918, `microstep` 969, `tables` 429, `event_queue` 357, `state_set` 251, the rest 450 | 5,374 | 0 (straight-line handshake, in T3) | TS-1 S-SCE: the rows walker of `text.md` 10.4 (draft ADR, an SCE session, then a pin move) | -3,000 to -4,000 |
| T2 to T5 receive, control, fragments, timers | `drive` 4,017, `reassembly_dispatch` 2,174, `transport_timers` 891, `unicast_rx` 194 | 7,276 | 5,930 (T2 to T5 of `docs/c-abi-migration/base-transport.md` 1) | TS-3 B4a, B4b (rejoin into one chain per reliability); TS-4 B2, B5 | -560 to -1,100 |
| T6 to T9 send | `session_actions` 4,607, `tx_buf` 1,086, `tx_lease` 653 | 6,346 | 3,948 | TS-2 B3a to B3d (a frame written in place into the batch slot) | -640 to -1,105 |
| T10, T11 network messages and engine lines inside the transport's writers | inside `session_actions` (`dispatch_declare_lent`'s writer 1,177 and others) | about 3,500 | 0 (pico's codec and sessions) | **TS-5 (new)**: the declare, push and interest writers are `lent_*` codec bodies called by the dispatch, not written inline in it, so their lines are counted in codec (`lent_push`, `lent_control` are codec already) | -1,700 to -3,000 (codec +, still under 1) |
| J9 from sessions (SS-9) | `link_life` and kin | +4,160 | 0 | SS-11 makes J8 and J9 one L2 `turn` | +1,500 to +2,500 net of SS-11 |

With SS-9 and SS-11 the area is 20,125 + 4,160 + 2,000 - (5,900 to 9,200) = 17,100 to 20,400
(1.23 to 1.46). The rest is form only S-SCE beyond its estimate can take. The rows walker's
acceptance (`text.md` 10.4) is "at most the step function's less 4 KB". This note asks its ADR
for a bound of the client's three machines at 1,400 B text plus rodata, which is pico's handshake
(873) plus its fragment and lease bodies (about 500). Without SS-9 the area is 15,000 to 16,300
(1.07 to 1.17). The recommendation was SS-9 only after TS-1 and SS-11; the D9 ruling of 2026-11-28 takes it now,
so the transport row carries J9 from that ruling's re-reading on, and TS-1 and SS-11 are what
bring it back under 1.

## 6. Driver (D12 23,849, on use 23,103, against 16,049)

| step | bodies | expected | lane |
|---|---|---:|---|
| DR-1 driver-diet (integration l) | closed links' receive entries | -903 | driver-diet |
| DR-2 L0 6b-2 to 6b-6 | `faces` 2,431, `session_drive` 1,151, `ip_link` 1,136, `link_cells` 1,095 (in part) | -1,300 to -2,750 | arch-l0-driver |
| DR-3 S2, S5, S6 | `udp_link` 1,233, `stream_link` 2,122, the dial's writes into cells | -1,400 to -2,200 | base-driver |
| DR-4 the lock in line only at the receive, **built** (`a03559fd9c`) | `wz_host_sync` 2,067 (the typed lock inlined at 52 door sites, `docs/c-abi-migration/base-driver.md` 1) | -300 to -800 (cap 1,767) | `RawLock::lock_called` and `unlock_called` (`#[inline(never)]`), `in_place::Mutex::with_called` and `std_lock::Mutex::with_called`; `wz_capi_port::sync::Lock::with` takes the lock through them. Tests in `in_place.rs` (the lock held for the closure and let go; poisoned, and let go, when the closure panics under std) |
| DR-5 (new) one owner of a link's buffers | `link_storage` 2,000 (`own_link_buffers` 288), `kept` 1,364 | -800 to -1,300 | new, after heap-native's 3c |

DR-4: `size.md` 3.4 measured the lock taken out of line at every site, and the receive cost 3,020
instructions a message against 2,759. The receive takes the lock at one or two sites. With
`#[inline(always)]` on a receive-only acquire and `#[inline(never)]` on the doors' acquire, the
doors call one 120 to 200 B body and the receive keeps its inline path, so its instructions are
unchanged.

DR-5: a link's receive and transmit buffers are taken through its kind's source (heap-native 7.20).
`own_link_buffers` and `kept`'s four drop paths become one lend and one give-back over the
source's span.

Sum: -5,900 to -9,050 against +7,800, plus DS-8's +1,460. The area reaches 0.93 to 1.12 (D12)
by estimate.

## 7. Cells above 1 after every design

### 7.1 The 16 size-ledger area cells

| case | areas | added structure | contract left |
|---|---|---|---|
| `pico-client-coop-nostd` and its on-use twin | sessions, doors, transport, driver | sections 3 to 6 (SS-0, SS-4, SS-7, SS-10, SS-11, OU-1 to OU-3, DS-5, TS-5, DR-4, DR-5), each landing under its job bound | D12: C28 (about 4,000, the package's storage moment); C30 (owner) |
| `pico-peer-coop` | sessions, doors, transport, driver | **PR-1 (new)**: the accepting face and the dialling face run one unicast session body, with the role a value of the face's row and not a second instance. Today the accept's handshake is a second set of step bodies (`docs/size/steps/peer-proportion.md` 6, about 10,000). **PR-2 (new)**: the face table's per-face transmit state (C27) is a row of the transport table (P1), so the peer adds rows, not a second session's code. **PR-3**: the client's steps above, shared code | C27 (each face its own sequence numbers and lease): what remains is its rows' bytes, not code. C22, C23, C25 off in the preset when ruled |
| `pico-api-coop-nostd` | sessions, doors, transport | its features' switches, as ruled (C10 to C26, C66 to C72), and the client's steps | the switches' behaviours, off in the preset |
| `pico-api-coop-nostd` | driver (144,627 against 26,087) | **AD-1 (new, a reading first)**: the twin's driver by body, as `docs/c-abi-migration/base-driver.md` 1 did (read 2026-12-09: `docs/c-abi-migration/arch-api-driver.md`, which also designs AD-6, landed at -284); **AD-2** and **AD-5**: withdrawn by the reading by line (AD-1b): the image holds one link stack, so a driver table that keeps a second stack's bodies out removes none; **AD-3**: the group's open, its parts read and its design open (`docs/c-abi-migration/arch-api-driver.md` 2); **AD-4**: under `multi-thread`, one lock a session at the façade (`c-abi-architecture.md` 4: "one session lock") in place of a lock per value, the per-value locks kept only where C26 is on | C26 (`face-send-places`) where ruled on; no estimate before AD-1 |
| `pico-api-coop-nostd` | the multicast and advanced planes across the areas (read 2026-12-09: multicast 61,452 against 13,010, advanced 59,126 against 29,928) | **MC-1**: the group's halves built where the session keeps them (`docs/c-abi-migration/arch-api-mcast.md` 3); **MC-2**: AD-3; **MC-3**: the group's walk read against zenoh-pico's by job; **AV-1**: `m2b-1209`'s structure kept and its growth (+15,675) taken back (`docs/c-abi-migration/arch-api-adv.md` 3); **AV-2**: `docs/c-abi-migration/advanced-as-kind.md` 10 read again on AV-1's tip; **AV-3**: the `_time` text by integers below 2^41 ms | R5 and F7 for the group's turn and send; the advanced subscriber's work beside zenoh-pico's |

### 7.2 The host ceiling rows (38)

| rows | under the 2026-11-28 ruling | what this note gives |
|---|---|---|
| `pico-api-windows-x64`, `pico-api-windows-x86` | win target | **WN-1 (new)**: an area reading of the DLL. The gate reads DWARF line tables; the same sources built for `x86_64-pc-windows-gnu` and `i686-pc-windows-gnu` give them, and the section 1 areas of the DLL are read against the MSVC build's total. **WN-2**: what is Windows-only in those areas (the `.pdata`/`.xdata` unwind entries are not `.text`; the CRT shims; `windows-sys` imports) becomes steps. The Linux twin's steps carry over at the DLL's scale |
| `pico-api-coop-nostd` | win target | 7.1 |
| `pico-default` | the crate's default build carries every `zext_*` door (814 exports), so it is not the preset bundle; ratchet only, like the all-doors rows (owner-delegated ruling, 2026-11-28): it may not grow | ratchet |
| `pico-release-windows-x64`, `-x86` | ratchet, never grow | none needed |
| the 32 single-door rows (16 doors, x64 and x86) | a budget per door, proposed with reasons, approved by the owner, then a gate row each | `docs/c-abi-migration/arch-win-ext.md` 7 (7.3 below) |

### 7.3 Door budgets

The budget of each extension door is the ext-doors lane's: `docs/c-abi-migration/arch-win-ext.md` section 7 (its
readings in 7.1, the budgets proposed for the owner's approval in 7.2, the steps in 7.3) holds them,
one gate row each. The eight doors of 7.2 were approved as their targets on 2026-11-28 (bytes
over `pico-api-windows-WIDTH`); the eight with steps get budgets the same way. Until a door
reaches its budget its row is a ratchet at its reading, refusing growth; once it reaches it, the
row locks at the budget. This note proposes none.

### 7.4 The std row (text, parity preset, std)

It is contract until the owner rules on `std-heap.md` 1 (whether the C libraries have a std form
at all). Proposed row for `docs/c-abi-migration/contract-switches.md` section 3:

| id | behaviour | absent in zenoh-pico | bytes (source) | switch | default per preset | off: what changes | depends on | breaks if off | recommendation | owner ruling |
|---|---|---|---|---|---|---|---|---|---|---|
| C73 (proposed) | a C library built over Rust `std` (its allocator, its threads and its I/O in place of the platform layer) | zenoh-pico has no std form: its platform layer is `src/system/` alone (`vendor/zenoh-pico/src/system/unix/system.c` @ `z_result_t _z_task_init(`) | 864,298 against 505,302 (`c-abi-architecture.md` 9.1, **stale**); the excess over the nostd form is `std-heap.md` 3.1's S1 to S3 | none; proposed axis `CONFIG_WZ_LIBRARY_RUNTIME` (`nostd`, `std`) | `nostd` in the zenoh-pico preset and the package; `std` only where a program links Rust's std beside the library | the parity preset is read on the nostd form | `std-heap.md` SH1 to SH3 | none of zenoh-pico's tests: they run on the nostd library | `nostd` everywhere the pico ABI is built; the std form, if kept, is not compared with zenoh-pico | |

### 7.5 The all-doors DLL's growth under one build statement

The all-doors rows (`pico-release-windows-x64`, `-x86`) state the build they were read from, the
digest of what the build statement says the DLL compiles (`wz_config.build_digest`: the
capabilities and layout switches on, the limits and policies set apart), and the landing whose build
they measure (`pico_host_ceiling.py`: a DLL of another build is another library, and its row is
locked again from it; an entry the catalogue gains off, at its default or at zenoh-pico's own value
is no other build). Platform run 48121151063 at
`04501dcc43` read x64 2,081,465 B against the row's 1,982,861 and x86 1,901,208 against 1,814,056.
Between the green run 48069704321 (`e940ec1b2a`) and that run, the statement moved from 99
capabilities on to 103: `a724fba5e0` (merge `4f1e2e40ac`) turned `config-e2e`, `log-sink` and
`session-groups` on in the host profiles, as the ruling that the all-doors DLL carries every door asks.
The rows are locked again at that run's reading, naming that landing. What grew in the same run
beside the doors is growth of one library, and these steps take it back. Bytes are function code
summed from the two runs' PDBs (`S_*PROC32` code size, names with their generic arguments and impl
numbers removed, so a moved body nets out); the DLL text adds the read-only data and unwind entries
beside them.

The three doors `a724fba5e0` turned on are the all-doors DLL's own work and were locked into the rows
(+29,110 B on x64, +23,342 on x86: `SessionE2e::make` 7,300, the send and receive rows' sort 4,376,
`session_groups` 3,971, `read_groups` 2,846, the group bodies the doors bring into the DLL), held
by the doors' own budgets (`docs/c-abi-migration/arch-win-ext.md` 7). The steps below are growth
the rows owe. Their bytes at each width, their landing and the lane that takes each back are written
in one place, the table-level `owed` of `deploy/pico_host_ceiling.json` (schema 2, read through
`scripts/lib/pico_host_ceiling.py --view --json`), and each all-doors row names the steps it owes by
id in its `owes`; this table names the bodies.

The bodies are read from three PDBs of the all-doors DLL: run 48069704321 at `e940ec1b2a`, run
48121151063 at `04501dcc43` and run 49127693343 at `e79d4bd392`. A body owes what it carries at
`e79d4bd392` over `e940ec1b2a`, at most what it grew by at `04501dcc43`; the rest of its growth
is paid. A body that was split or renamed is followed to its new names and read as their sum.
Bytes here are x64; `owed` states both widths, read the same way off the x86 PDBs of the same runs.

| step | still owed at `e79d4bd392` | paid by `e79d4bd392` | a door's, by its pair |
|---|---|---|---|
| WR-1 | `apply_document`, now `apply_document`, `write_document` and `judge_document`, +2,435 of +3,498; `open_on_coop`, now `place_session` and its closure, `session_links` and `open_placed`, +2,409; `DocumentRows::read`, now `read` and `read_e2e`, +758; `IpLinks::open_group` +1,407; the unnamed rest 930 | an address's text form 1,779 and the Windows socket's `Debug` form 1,573 (neither has a body), `open_request` 1,332, `apply_document` 795, a face's `Debug` form 120 | a face's `Debug` form 745 (`log-sink`: 0 to 745); `open_request` 1,045 (`session-groups`: 2,335 to 4,481, +2,146, more than the 1,045 it still grew by); `DocumentRows::read` 1,060 (`config-e2e`: 7,689 to 8,749); `apply_document` 268 (`config-e2e`: 6,777 to 7,045) |
| WR-3 | `OpenHold::face_slots` and `group_table` 1,043 of 2,051, `next_group_member`, now `Session::next_group_member`, +1,059; the unnamed rest 2,225 | `face_slots` and `group_table` 1,008; `end_links` +33 (now `end_links` and `region::lend_links`, 2,289 against 4,163) | `SessionState::look` 1,060 (`log-sink`: 6,284 to 7,686, +1,402, more than the 1,060 it grew by, so all of it) |
| WR-4 | `message_catalog` moved to `wz-app-frame`, +239 of +879 net; the bodies of the table below | drop glue +1,652 (25,019 against 26,115); `message_catalog` 640 | |

A door's pair is the like-for-like library and the same library with the door on, whose readings
are `pico-api-windows-x64` and `pico-api-windows-x64-with-DOOR`, read off the libraries the failed
size step of Platform run 48910193904 at `bee2a18dd9` kept; the column gives the body's code in
each of their two PDBs. What a pair shows a body gains with the door on is held by
that door's `door_bytes` and leaves `owed`, at most what the body still owes; the body's source is
the same, the door pulls the code in. No x86 pair has been read: where the pair covers the whole
of what a body still owes at x64 (a face's `Debug` form, `open_request`, `look`) the body's x86
bytes leave as well; where it covers part (`DocumentRows::read`, `apply_document`) the x86 bytes
stay in `owed` until an x86 pair is read.

WR-2 is no step. `TransportRefusal`'s text form (899) has no body at `e79d4bd392`. The four
`diag` bodies (`diag::log<ToRing>` 477, `diag::flush<ToRing>` 478, `diag::__write` 132,
`diag::enabled<ToRing>` 14 at `04501dcc43`; 545, 570, 131 and 14, 1,260 in all, at `e79d4bd392`)
are the `log-sink` door's: the like-for-like library `pico-api-windows-x64` reads has none of them,
and the same library with `log-sink` on has all four (477, 478, 131, 14), so the door's
`door_bytes` (`pico-api-windows-x64-with-log-sink`, 23,228 on 2026-12-14) holds them, and they
entered the release with the door in `a724fba5e0`.

The growth no step names a body of is +19,337 net on x64 (+11,934 on x86) between `e940ec1b2a`
and `04501dcc43`: WR-4's rest, the unnamed rests of WR-1 and WR-3, and door bodies outside the
four named above. Each body of it over 500 B, with the landing it is owed to. A body whose source no
landing of the range changed, and which compiles only with a door on (it holds `diag_*!` calls,
which `log-sink` compiles, or the door's fields), is the door's; a body that went out of line
beside a caller that shrank is the landing that changed either.

| body | x64 (x86) | at `e79d4bd392` | landing | how it is read |
|---|---:|---|---|---|
| `JoinedPorts::port_of` | +2,027 (+1,358) | 1,990 | `4280b1c118` (WR-1) | out of line from `AppLinks::open_group`, which fell by 2,161 (1,455): net -134; the one landing that changed `group_transport.rs` |
| `AppLinks::open_group` | -2,161 (-1,455) | 1,900 | `4280b1c118` (WR-1) | the caller `port_of` left |
| the engine's `link_wait` | +1,258 (+1,530) | 4,650 | `ddb5c7d86d` (WR-3) | its source changed there |
| `ScoutWindow::datagram` | +874 (+700) | no body | `a724fba5e0`, `log-sink` | source unchanged; inlines `not_taken`'s five `diag_*!` calls |
| the engine's `group_leg` | +816 (+749) | no body | WR-3 | source unchanged; out of line as `engine/direct.rs` moved |
| `wireexpr_resolve::resolve_rows` | +805 (+736) | 747 | `d86c451920` | source changed there; the module nets -873 (-677) with the bodies it replaced |
| `ScoutMembers::open` | +787 (+5,165) | no body (`open_asker` 3,430) | `a724fba5e0`, `log-sink` | source unchanged; `diag_warn!`, `diag_debug!` |
| `ScoutMembers::drain` | +669 (+503) | no body | `a724fba5e0`, `log-sink` | source unchanged; two `diag_debug!` |
| `DocumentRows`'s `Clone` | +662 (+675) | 1,508 | `a724fba5e0`, `config-e2e` and `session-groups` | source unchanged; its fields under those two features |
| the scout's `send` | +648 (+614) | no body | `a724fba5e0`, `log-sink` | source unchanged; inlines `ScoutMembers::send`'s `diag_debug!` |
| `fmt::builders`' `write_str` | +646 (+525) | no body | `a724fba5e0`, `log-sink` | absent in the like-for-like library, 646 with `log-sink` |
| the open's `state_parts` | +624 (+701) | no body | `ceb534f30a` (WR-3) | its source changed there |
| the engine's `open_links` | +618 (+389) | 1,810 | `ddb5c7d86d` (WR-3) | its source changed there |
| the engine's `declare_row` | +612 (+88) | 3,937 | `b0ca5ef6d3`, `ddb5c7d86d` | its source changed in both |
| `char::escape_debug_ext` | +602 (+554) | 566 | `a724fba5e0`, `log-sink` | absent in the like-for-like library, 589 with `log-sink` |
| the multicast group's `Debug` form | +573 (+413) | 531 | `a724fba5e0`, `log-sink` | absent in the like-for-like library, 523 with `log-sink` |
| `direct::lend_face_rows` | -853 (-953) | no body | WR-3 | inlined as the engine moved |
| `GroupTable::lent_in` | -985 (-761) | no body | WR-3 | inlined as the engine moved |
| the engine's `dues` | -1,033 (-1,109) | no body | `ddb5c7d86d`, `edda12d00a` (WR-3) | its source changed in both |

These sum to +6,593: `log-sink` +4,799, `config-e2e` and `session-groups` +662, WR-1 -134,
WR-3 +445, `b0ca5ef6d3` and `ddb5c7d86d` +612, `d86c451920` +209. The other +12,744 are 223
bodies under 500 B each; by module over 300 B: the engine +3,270 (690 of it in bodies that grow
with `log-sink`), `wireexpr_resolve` -1,082 (`d86c451920`), `core::fmt` +1,063 (`log-sink`), the
pico session +805 (`4280b1c118`, `dd482188e4`, `b455ed02d8`), `config_policy` +597 (`4280b1c118`,
`b455ed02d8`), the faces +583 (`35dfdb4f29`, `dd482188e4`), `declare` +525, the pico `pubsub`
+445 (`b0ca5ef6d3`), `scouting_host` +443 (382 with `log-sink`), `driver_loop` +435,
`advanced_cache` +408, `json5_lex` +405, `link_settings` +377, `multicast` +363, `core::option`
+345 (`log-sink`), `group_transport` +334 (`4280b1c118`), `raw_vec` +321, the pico `config` +320
(`4280b1c118`, `b455ed02d8`). A module no landing of the range changed grew by what it inlines.

Each step lands with the all-doors rows locked again lower from a reading of the same statement and
its id taken out of `owed` and of the rows' `owes`; until then the rows' grade prints, beside the bound, the ratio each
reads once every item is taken back. The x64 and x86 bytes are the same bodies compiled for each
width.

Read again on main at `8ec2845f7a` against `bdb818ed19`, each the DLL `scripts/size-verdict.sh`
links on Linux for x64 (`ship`) by rustc 1.100 with the capabilities both have, a body owing
what it carries over `e940ec1b2a`, at most what it grew by (the 1.97 reading of `04501dcc43`
less the compiler's move that `bdb818ed19` built by both compilers reads):

| step | paid | still owed (x64) |
|---|---|---|
| WR-1 | `DocumentRows::read` and its readers, now `config_members`' walk, 20,051 to 17,413; the group's open (`IpLinks::open_group`, `AppLinks::open_group`, `JoinedPorts`) 11,767 to 9,737 | `apply_document`, `write_document` and `judge_document` 2,706 (9,538); `place_session`, its closures, `session_links` and `open_placed` 2,233 (14,482) |
| WR-3 | `group_leg` 1,436 to none; `state_parts` 569 to none; `open_links` 9,682 to 1,793; `end_links` 4,926 to 2,248 with `lend_links` | `OpenHold::face_slots` and `group_table` 812; `link_wait` 372 (4,505); `Session::next_group_member` 199 (839) |
| WR-4 | `message_catalog` 23,217 to 11,099; the engine's `declare_row` 8,905 to 3,894; drop glue 26,970 to 19,294; `resolve_rows`' module 889 to 867 | none: it left `owed` |

WR-1's and WR-3's bytes in `owed` stay as read on Windows, as no x86 reading was made, and the
all-doors rows keep their ratio until a Windows reading of the same statement locks them lower.

Read again at `b5c4cdd4ab` against `e940ec1b2a` built by the same compiler (rustc 1.100,
`e940ec1b2a` with its denied lints as warnings, as `scripts/size-verdict.sh` builds a base under
the head's toolchain): each side the x64 DLL of `host-peer-ext-admin` linked by
`scripts/lib/ship_image.py`'s `link()` as `scripts/size-verdict.sh` hands it to a tree (`build
--profile host-peer-ext-admin`), a body's bytes its `.text` pieces in the link's map. The tip is
read whole and with the three doors `e940ec1b2a` did not carry turned off (`--only` the profile's
capabilities less `config-e2e`, `log-sink` and `session-groups`): what a body loses with them off
is the doors' by their pair, the same target and compiler with those switches apart. A body whose
name is gone and whose code went into a successor is read with that successor, each byte once.

| body at `b5c4cdd4ab` | `e940ec1b2a` | `b5c4cdd4ab` | doors off | read as |
|---|---:|---:|---:|---|
| `apply_document`, `write_document`, `judge_document` | 6,807 | 7,303 | 4,536 | -2,271; the doors' 2,767 by their pair |
| `place_session`, its closures, `session_links`, `open_placed` | 13,927 | 14,831 | 13,362 | -565; at `e940ec1b2a` `open_on_coop` 12,044, its closure 146, `app_links_on` 465, and `with_drive_thread` 298, `with_entity_links` 156, the links' `both` 605 and `clock_moves` 213, which have no body now |
| `Session::next_group_member` | 660 | 383 | 383 | -277 |
| `OpenHold::face_slots`, `group_table` | 1,705 | 812 | 812 | -893; at `e940ec1b2a` `direct::lend_face_rows` 782 and `GroupTable::lent_in` 923, so their -1,838 in the table above leaves WR-3's rest, counted here |
| `link_wait` | 4,998 | 4,537 | 4,537 | -461; at `e940ec1b2a` `link_wait` 3,965 and `dues` 1,033, inlined into it |
| the group's `open_group` bodies | 11,602 | 9,371 | 8,229 | -3,373 |

The unnamed rests of WR-1 (930) and WR-3 (2,225) have no body to read and are judged whole: by the
same reading, the all-doors DLL's code with the three doors off is 1,460,942 B at `b5c4cdd4ab` against
1,554,473 at `e940ec1b2a` (-93,531; 1,505,491 with the doors on). WR-1 and WR-3 are paid. Their ids
leave `owed` and the rows' `owes` in the commit that locks the all-doors rows lower from a Windows
reading of this tree.

## 8. Order, and what needs no other lane

1. **SS-0**, built (`fed551d2ff`): the gate places a generated source by its `include!` site (no
   other lane). Expected on both client cases: sessions -2,057, keyexpr +2,057 (still under 1);
   the unicast link and session machines keep transport by two owner rules naming their modules,
   which their bodies' functions placed there before. Main re-reads the four cases; the peer and
   API cases' other machines (`scouting`, `peer_connection`, `multicast_peer` and the rest) move to
   the module that includes them, which main reads before it moves a row.
2. OU-1 to OU-3 (on use; after heap-native's N5 rows are re-read, no file of another open lane);
   DS-5; DR-4. DR-4 built (`a03559fd9c`); OU-1 built (`c3b51a94b4`); OU-3 held for its
   disassembly and OU-2 not started (3.3); DS-5 waits on base-sd, which edits
   `wz-capi-pico/src/bytes.rs`.
3. SS-10 (T-ROWS), then SS-3 with t-decl's F6, then SS-4 with `docs/c-abi-migration/arch-engine-own.md` section 6.
4. SS-11 and DR-2 after 6b-6; SS-7 with F7.
5. TS-1 after the SCE ADR and the pin move; TS-5; SS-9 last, after TS-1 and SS-11.
6. The ledger rules SS-8b, SS-9 and DS-8: **D9 ruling** (owner-delegated to main, 2026-11-28, on
   the principle "the same work in the area zenoh-pico counts it in"), built in one commit of
   `deploy/size_ledger.json`. The case totals do not move; the affected area rows (sessions,
   transport, codec, doors, language, driver) of all four cases are re-read once in that
   integration, and that re-reading is this ruling's, not a ratchet loosened. Rules:
   `link_life`, `chain_staging`, `unicast_transport`, `datagram_peer`, `session_init_params`,
   `peer_init_caps`, `session_timeouts` (all `wz_session_core::`) transport;
   `wz_capi_pico::handlers` language; `wz_capi_pico::os` and `wz_capi_pico::platform` driver.
   **SS-8b is split (owner ruling, 2026-11-28).** The first commit moved `ext_admit` to the codec
   whole; the principle covers only work zenoh-pico also does, and the rules of contract switch C33
   (`docs/c-abi-migration/contract-switches.md`, "extension body rules zenoh-pico's reader does not have") have no area
   zenoh-pico counts them in. So `ext_admit` was split in two, and the codec rule now names only
   the first half:
   - **`wz_session_core::ext_admit`, codec.** The reading zenoh-pico also does, each part cited in
     its source by the zenoh-pico file and needle it matches: the chain walk that reads past an
     extension that is not mandatory and refuses an unknown mandatory one
     (`src/protocol/codec/ext.c`, `_z_msg_ext_skip_non_mandatory`), and the typed readers of a
     timestamp (a length of at most sixteen, `_z_id_decode_as_slice`), a Request's target (at
     most 2), a responder, an undeclaration's scope (16 bits), a source info and a Query's
     encoding, each read within the extension's length, so fields that run past it are refused.
   - **`wz_session_core::ext_body_rules`, sessions (the crate's own area, no rule moves it).** The
     rules zenoh-pico's reader does not have, behind the capability `ext-body-rules`
     (`CONFIG_WZ_CAP_EXT_BODY_RULES`, `upstream_off = ["zenoh-pico"]`, abis core and pico; on in a
     build that names nothing and in the three host profiles, off in `configs/zenoh-pico_defconfig`
     once regenerated): the reserved encoding refused, a timestamp stack read, a zid held to an id
     (not empty, not zero), a suffix held to UTF-8, a schema held to 255 bytes, and the bytes a
     body's fields leave over refused. The first five are zenoh 1.10.2's readers'; the last is
     neither upstream's and is wz's own. `ext_admit` asks each where its fact is read through one
     trait, `AddedRules`, whose set the build chooses: `ext_body_rules::BodyRules` with the
     feature, `ext_admit::PicoReader` (which adds nothing) without it.
   Built as `47d8c68d07` (the split, the capability and its manifests) and `173052ef70` (the
   ledger row `wz_session_core::ext_body_rules` sessions beside `ext_admit` codec). What the tests
   hold: with the feature, `ext_body_rules::tests` (each rule refuses what zenoh refuses and
   zenoh-pico reads, the reserved identities are 0x60 to 0x7F, the stack rule is of its declared
   extension and screened, the bytes left over are refused); without it,
   `ext_admit::tests::without_the_added_rules` (the screen is the body rules' alone, and every one
   of those messages is admitted as zenoh-pico admits it), run by a new leg of
   `nondefault-tests-gate.sh` at the zenoh-pico preset's session-core features; in both builds,
   the rest of `ext_admit::tests` (the reading both upstreams share). Expected effect: the
   zenoh-pico preset cases carry none of `ext_body_rules` (`judge_entry` 989 B less the stack
   reader, the zid, UTF-8 and schema checks and the left-over test), and the receive's
   instructions do not grow there: the screen passes the reserved encoding and the stack with no
   call. Main re-reads the affected area rows once, after this lands. One rule goes the other way
   and is not part of this ruling: zenoh-pico refuses a responder's or a source info's entity id,
   and a source info's sequence number, past 32 bits (`_z_zint32_decode`, `_z_source_info_decode`),
   which wz reads as zenoh does; the zenoh-pico preset admits them.

Measurement cells this note adds: M-OPEN (the line reading of `assemble` and `lend_session`), and
the per-job ledger rows (one per job of sections 3 to 6, the bound as its ratchet) once the gate can
name a job's bodies.
