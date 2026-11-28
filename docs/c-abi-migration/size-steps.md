# Size steps: the client cases' areas broken into body-level steps, and every cell above 1 after them

Status: design, 2026-11-28, lane size-steps. Nothing was built, run or measured by this lane. It
breaks `docs/win-budget/text.md` section 10 into ordered steps per area for `pico-client-coop-nostd`
(D12) and its on-use twin `pico-client-coop-nostd-on-use`. It also gives the structure, or the
contract, for each cell that `closure.md` (branch closure-table) leaves above 1 after every design.
It changes no other design note.

Basis: the size ledger's `--explain` of the two client cases, read 2026-11-28 by the main session
(zenoh-pico pin `6a881c21da`); the body tables of `base-sessions.md` 2, `base-doors.md` 2 to 4,
`base-transport.md` 1 and `base-driver.md` 1 (2026-11-27 readings); the step tables of
`arch-l0-driver.md` 4, `arch-l4-facade.md` 4 and `arch-l3-rows.md` 6. A figure with no source is
this note's estimate and is marked so.

Owner ruling applied (2026-11-28): the win target is zenoh-pico's own preset bundle
(`configs/zenoh-pico_defconfig`) on Linux and on Windows: the client and peer cases,
`pico-api-coop-nostd`, `pico-api-windows-x64` and `pico-api-windows-x86`. The release DLL rows and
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

Under the 2026-11-27 ruling the storage moment is a preset axis: at-open (D12) in the release, on
use in the zenoh-pico preset. So the like-for-like case is the on-use twin. D12's lay-out at open
(about 4,000 B of sessions, `base-sessions.md` 2.1) is contract C28 of
`contract-switches.md` and is not charged against the twin.

## 2. Method: bound each job at zenoh-pico's same job

`text.md` 10.2 bounds components that do not line up with the jobs `base-sessions.md` 2 measured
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
| J1 open, arena, assembly, zid, endpoints | `assemble` 3,539, `lend_session` 3,323, `open_links` 902, `z_open` 486, `engine_of` 450, `OpenEndpoints::write_into` 423, `session_zid`, `kept_span` | about 12,000 | 4,351 | 4,351; D12 +4,000 (C28) | SO-1 the line reading `base-sessions.md` 3.1 asks for (`objdump -d -l --inlines` of `assemble` and `lend_session`), cell M-OPEN, main's; SO-2 (T-OPEN, S3) the `Core` written where it lies: each layer's rows (`TransportRows`, `SessionRows`, `PlaceRows`) initialised in their region places by one out-of-line maker each, not built in the frame and moved into `engine_of`; SO-3 one cold unwind of a partly made `SessionLent` for every refusal after `lend_session`, in place of a drop at each refusal; SO-4 (S10) the open plane over `&mut SessionPlane`, generic only in the one call that makes the link stack | -3,000 to -4,500 | D12 0 to +1,500; on use +3,000 to +4,500 |
| J2 a subscriber's declaration and undeclaration | `SessionTables::undeclare_subscriber` 1,918, `Declaring::declare::<Subscriber>` 1,444, `Declaring::keyed` 1,032, `declare_subscriber_on_wire` 924, the engine's `undeclare_subscriber` 760 | 6,078 | 3,057 | 3,057 | SS-3 (T-DECL, S1; with `arch-l4-facade.md` F4 to F6, branch t-decl landing F6's filtered half): one `declare(kind, key, row)` and one `undeclare(kind, handle)` over `EntityKind` facts, reached through `RawSlots` (the untyped face of `slot_map.rs`), so neither the kind nor the storage policy (`Region`, `OnUse`) makes a copy | J2 to J4 together -3,500 to -5,000 | J2 to J4 +900 to +2,400 |
| J3 a key's declaration and its holds | `declare_keyexpr_where` 1,190, `SessionKeys::key` 614, `KeySpace::key` 437, `key_arena`'s lines in 27 bodies (3,075 in all) | about 3,950 | 1,858 | 1,858 | SS-1 B1 S-KEY (branch base-sd); SS-3's key arm: one lookup body from a key's text to its row, not generic over the policy | in SS-3; B1 -300 to -800 | in SS-3 |
| J4 write filters and matching listeners | `declare_write_filter` 2,003, `undeclare_write_filter_quietly` 820, `read_matching` 632, `declare_filter_matching_listener` 587, `undeclare_matching_listener` 511 and 351 | 4,904 | 4,852 | 4,852 | SS-2 B2 (branch base-sd); SS-3's filter arm | B2 -150 to -300 | in SS-3 |
| J5 a peer's declarations, the replay | `dispatch_iteration_event_with_local` 1,013, `replay::told` 981, `take_control_of_event` 763, `apply_undeclared` 405 | about 4,200 | 5,355 | 5,355 | none; S7 may not grow it | 0 | won by 1,149 |
| J6 the receive and the delivery (hot) | `DirectSink::event` 2,012, `deliver` closure 917, `hand_row_by_row` closure 776, `pin_subscribers` 441 | about 6,840 | 5,986 | 5,986 | **SS-7 (new)**: one delivery form. A pinned fan-out of one row is the fan-out of N rows with N = 1, so `hand_row_by_row` is removed and `deliver` calls the row's callback from the same pinned walk; `arch-l4-facade.md` F7 removes the second indirect call | -300 to -700 | 0 to +550 |
| J7 the put (hot) | `put_on_links` 2,249, `decide_alone` 501, `send_on_links` 361, `plain_put_params`, `live_to_publish`, `write_push` | about 4,890 | 535 | 535 | **SS-4 (new, with `arch-put.md`)**: S9 applied to the put. A build of one face (`faces::OneFace`, a client) has no set of faces to choose among, and no other face to hand a dropped publish to (policy C31). Its put is the face's batch write, chosen by a `const` of the build, and `put_on_links` with its hand-off is compiled only where the face set is a table | -2,500 to -3,500; instructions per put lower | +850 to +1,850 |
| J8 a face's link life and dial, in the engine | `link_turn` 2,695, `drive_link` 1,028, `place_link_session` 658, `close` 827, the dial row's bodies | about 6,200 | 180 | 180 | SS-6: `arch-l0-driver.md` 6b-2 to 6b-6 (the life read by L2, one carrier), then S10: the face plane over `&mut SessionPlane`, returning a `PlaneVerdict` its one generic caller carries out | -1,500 to -2,750 | +3,300 to +4,500, see 3.2 |
| J9 transport jobs written in session-core modules | `link_life` 2,055, `chain_staging` 876, `unicast_transport` 270, `datagram_peer` 278, `session_init_params` 254, `peer_init_caps` 232, `session_timeouts` 197 | about 4,160 | 0 (pico's transport) | 0 | SS-9: these modules are L2 by `c-abi-architecture.md` 3 and 5.6 (a face's link lifecycle). Name them transport by the rules of `deploy/size_ledger.json` (the owner's), as `drive` and `unicast_rx` are already. The case's total does not move | -4,160 (transport +4,160) | 0 here; section 5 takes them |
| J10 extension admission | `ext_admit::judge_entry` 989, `read_chain` 404, `read_declare` 426, `read_push`, `read_interest`, `read_oam` | 2,499 | 0 (pico's codec, 911) | 0 | SS-8a: C33, each `BodyRule` zenoh-pico's reader lacks behind a capability off in the preset (ruled 2026-11-27); SS-8b: `ext_admit` named codec by a ledger rule, beside `ext_chain` and `ext_view` | -600 to -989, then -1,500 to the codec | 0 |
| J11 the slot map's inlined lines | `slot_map`'s lines in 54 bodies (5,975), largest in `declare_write_filter` 459, `undeclare_write_filter_quietly` 456, `Declaring::declare` 390, `deliver` 371 | 5,975 | 14 | 14 | **SS-10 (new, T-ROWS, S2)**: a row written in its slot and read where it lies. `insert_with_row` writes the row in place (it exists); `insert` returning `CapacityFull<T>` and `remove` returning `Removal<T>` move whole rows by value through every caller, and each caller inlines the move and the free list's bookkeeping. The typed face keeps `get`, `pin` and in-place writes, and the cold `take_free` / `retire` stay one body in `Core` (already out of line) | -1,500 to -2,500 | +3,500 to +4,500, in J2 to J4's bound once their rows are written in place |
| J12 the rest | `wireexpr_resolve` 1,059, `pinned` 904, `in_place` 818, `declare::subscriber` 791, `id_map` 716, `locator_grammar` 622, `sample` 489, `runtime_cell` 434, `registry` 403, `publish_options` 394, `encoding_hint` 391, `region` 350, `one_thread_lock` 339 | about 7,700 | about 5,400 (`session.c`, `utils.c`, `resource.c` rest) | 5,400 | S7 (T-DECL's remote plane) for `declare::subscriber`, `id_map`, `wireexpr_resolve`; D10 for `locator_grammar` (section 4); `arch-l3-rows.md` D7 for `registry` | -1,000 to -2,000 | +300 to +1,300 |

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
| OU-1 (new) one untyped drop walk of a first-use column | `bounded::drop_row::<FaceTables>` 798, `drop_glue::<SessionTables<_, OnUse>>` 793 | -900 to -1,200 | a column drops its rows by one body given the row's drop function and stride, as `take_column` already takes them by one body (`heap-native.md` 7.37). This does not repeat the stopped S3 of `base-driver.md`: those were four values each with its own drop; here one column body walks rows of any type |
| OU-2 (new) counted sets built by one constructor | `registry::counted::count_set` 749, `RegistryOf::counted` 258, `CountedIds::<HeapKey, 16>` 263 | -500 to -800 | the counted form is the region form with each column's count read at first use (heap-native 2.2). Its constructor is the region form's lender over `OnUse`'s source, not a second maker |
| OU-3 (new) `SlotMap::counted` one body | four copies of 250 B (`Keyexpr`, `Subscriber`, `WriteFilter`, `MatchingListener`) | -600 to -750 | the constructor writes `Core` and an empty column, so it needs no type: one `counted_core(rows)` |

## 4. Doors (D12 39,190, on use 39,904, against 19,034)

| job | wz (2026-11-28, by file) | wz | pico job | bound | steps, in order | expected | left |
|---|---|---:|---:|---:|---|---:|---:|
| D-A export shells | 256 `z_*`/`zp_*` exports, 14,321 B; 130 of them at most 16 B | 14,321 | in `api.c` 12,315 with the marshals | 3,100 (256 at about 12 B) | DS-3 (T-DOORS, D8): each export a tail call into one of nine marshals with its `&'static DoorFacts`; D9 options defaults as images (today 250 B in 8 exports) | -7,000 to -9,000, with D-B | see D-B |
| D-B nine marshals | the bodies the exports call: `declare_subscriber_with` 1,315, `open_request` 1,358, `clone_sample_marshal` 1,150, `publisher_write` 775, `session_write` 702, `key_from` 728, `kept_with` 882 | inside D-A and the files | in `api.c` | 3,200 | DS-2: F4 to F10 (`arch-l4-facade.md` 4); F6 (branch t-decl) is the declare marshal | -1,750 to -3,200 | together with D-A +1,500 to +3,500 |
| D-C bytes and serialization | `bytes` 5,458, `serde` 1,906, `string_array` 545 | 7,909 | 5,304 (`serialization.c` 4,886, its header 418) | 5,304 | DS-4 (D3): one chain type for `z_bytes`, its writer and its reader; the serializer writes into the chain's tail, not through `ByteBuf::reserve` | -2,000 to -2,600 | 0 |
| D-D the doors' growth path | `os::no_std_host` 1,374 (`RawVecInner::finish_grow` and the global allocator's shims), +643 on use | 1,374 | 0 | 0 | **DS-5 (new)**: a door's buffer (`ByteBuf`) takes its blocks from the process pool's chain (`Block::with_room`) and never grows a `Vec`, so no `RawVec` grow body is linked in the doors | -900 to -1,374 | 0 |
| D-E encodings | `encoding` 1,380 | 1,380 | 1,386 | 1,386 | none | 0 | 0 |
| D-F configuration, endpoints | `config` 1,182, `endpoint` 889 (and `locator_grammar` 622 in sessions) | 2,071 | about 800 (`zp_config_insert`) | 800 | DS-1 C9 (`config-limits` off in the preset); DS-6 D10: one locator reader; the door's config keys read by the driver's reader | -1,600 to -2,300 | 0 |
| D-G objects and their pools | `process_pool` 1,386, `object_slot` 1,128, `abi` 762, `ffi::boundary` 846, `ffi` 765 | 4,887 | about 1,200 (`_Z_OWNED_FUNCTIONS_*`) and pico's `_z_rc_*` in its language area | 1,200 plus about 1,800 no-heap contract | D2's `TypeFacts` pool (move, drop, check, null, take, give back as one body per operation) | -1,000 to -1,700 | 0 to +700 |
| D-H handlers, clocks, platform | `handlers` 1,108, `os::unix` 545, `platform` 470, `zid` 445 | 2,568 | 0 here: pico's `_z_fifo_mt_*` in language, `system.c` in driver | 0 | DS-8: by a ledger rule (owner's) `handlers` goes to language, `os::*` and `platform` to driver, as pico's same files lie | -2,568 (language +1,108, driver +1,460) | 0 |
| D-I the port's vocabulary | `wz_capi_port` 1,036, `held_key` 276, `peers` 100 | 1,412 | 0 | 0 | F9, F10, F11 (`arch-l4-facade.md`) | -800 to -1,400 | 0 |
| D-J matching, write filter, refusals | `matching` 943, `write_filter` 687, `refusal` 98 | 1,728 | in `api.c` | in D-B's bound | F2, F6; D11 (the refusal as a load from `static [i8; N]`) | -400 to -700 | in D-B |

Sum: -18,400 to -24,500 against +20,156. The doors reach 0.84 to 1.12 by estimate, and at most 1
when each lands under its job bound. DS-8 moves +1,460 into the driver, which section 6 counts.

## 5. Transport (D12 20,125, on use 20,276, against 13,951)

| job | wz (2026-11-28) | wz | pico job | steps, in order | expected |
|---|---|---:|---:|---|---:|
| T1 the machines' runtime | `sce_rust_runtime::engine` 2,918, `microstep` 969, `tables` 429, `event_queue` 357, `state_set` 251, the rest 450 | 5,374 | 0 (straight-line handshake, in T3) | TS-1 S-SCE: the rows walker of `text.md` 10.4 (draft ADR, an SCE session, then a pin move) | -3,000 to -4,000 |
| T2 to T5 receive, control, fragments, timers | `drive` 4,017, `reassembly_dispatch` 2,174, `transport_timers` 891, `unicast_rx` 194 | 7,276 | 5,930 (T2 to T5 of `base-transport.md` 1) | TS-3 B4a, B4b (rejoin into one chain per reliability); TS-4 B2, B5 | -560 to -1,100 |
| T6 to T9 send | `session_actions` 4,607, `tx_buf` 1,086, `tx_lease` 653 | 6,346 | 3,948 | TS-2 B3a to B3d (a frame written in place into the batch slot) | -640 to -1,105 |
| T10, T11 network messages and engine lines inside the transport's writers | inside `session_actions` (`dispatch_declare_lent`'s writer 1,177 and others) | about 3,500 | 0 (pico's codec and sessions) | **TS-5 (new)**: the declare, push and interest writers are `lent_*` codec bodies called by the dispatch, not written inline in it, so their lines are counted in codec (`lent_push`, `lent_control` are codec already) | -1,700 to -3,000 (codec +, still under 1) |
| J9 from sessions (SS-9) | `link_life` and kin | +4,160 | 0 | SS-11 makes J8 and J9 one L2 `turn` | +1,500 to +2,500 net of SS-11 |

With SS-9 and SS-11 the area is 20,125 + 4,160 + 2,000 - (5,900 to 9,200) = 17,100 to 20,400
(1.23 to 1.46). The rest is form only S-SCE beyond its estimate can take. The rows walker's
acceptance (`text.md` 10.4) is "at most the step function's less 4 KB". This note asks its ADR
for a bound of the client's three machines at 1,400 B text plus rodata, which is pico's handshake
(873) plus its fragment and lease bodies (about 500). Without SS-9 the area is 15,000 to 16,300
(1.07 to 1.17). The recommendation is SS-9 only after TS-1 and SS-11 have landed; until then J9
stays in sessions.

## 6. Driver (D12 23,849, on use 23,103, against 16,049)

| step | bodies | expected | lane |
|---|---|---:|---|
| DR-1 driver-diet (integration l) | closed links' receive entries | -903 | driver-diet |
| DR-2 L0 6b-2 to 6b-6 | `faces` 2,431, `session_drive` 1,151, `ip_link` 1,136, `link_cells` 1,095 (in part) | -1,300 to -2,750 | arch-l0-driver |
| DR-3 S2, S5, S6 | `udp_link` 1,233, `stream_link` 2,122, the dial's writes into cells | -1,400 to -2,200 | base-driver |
| DR-4 (new) the lock in line only at the receive | `wz_host_sync` 2,067 (the typed lock inlined at 52 door sites, `base-driver.md` 1) | -1,500 to -1,900 | new |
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
| `pico-client-coop-nostd` and its on-use twin | sessions, doors, transport, driver | sections 3 to 6 (SS-0, SS-4, SS-7, SS-10, SS-11, OU-1 to OU-3, DS-5, TS-5, DR-4, DR-5), each landing under its job bound | D12: C28 (about 4,000, the release's storage moment); C30 (owner) |
| `pico-peer-coop` | sessions, doors, transport, driver | **PR-1 (new)**: the accepting face and the dialling face run one unicast session body, with the role a value of the face's row and not a second instance. Today the accept's handshake is a second set of step bodies (`peer-proportion.md` 6, about 10,000). **PR-2 (new)**: the face table's per-face transmit state (C27) is a row of the transport table (P1), so the peer adds rows, not a second session's code. **PR-3**: the client's steps above, shared code | C27 (each face its own sequence numbers and lease): what remains is its rows' bytes, not code. C22, C23, C25 off in the preset when ruled |
| `pico-api-coop-nostd` | sessions, doors, transport | its features' switches, as ruled (C10 to C26, C66 to C72), and the client's steps | the switches' behaviours, off in the preset |
| `pico-api-coop-nostd` | driver (144,627 against 26,087) | **AD-1 (new, a reading first)**: the twin's driver by body, as `base-driver.md` 1 did; **AD-2**: one socket driver table for unicast udp, the group and the scout (S6 applied to the three: one `dyn` entry set for each link kind, a scout socket the group driver's instance); **AD-3**: the listener's accept through the dial's row (6b-3); **AD-4**: under `multi-thread`, one lock a session at the façade (`c-abi-architecture.md` 4: "one session lock") in place of a lock per value, the per-value locks kept only where C26 is on | C26 (`face-send-places`) where ruled on; no estimate before AD-1 |

### 7.2 The host ceiling rows (38)

| rows | under the 2026-11-28 ruling | what this note gives |
|---|---|---|
| `pico-api-windows-x64`, `pico-api-windows-x86` | win target | **WN-1 (new)**: an area reading of the DLL. The gate reads DWARF line tables; the same sources built for `x86_64-pc-windows-gnu` and `i686-pc-windows-gnu` give them, and the section 1 areas of the DLL are read against the MSVC build's total. **WN-2**: what is Windows-only in those areas (the `.pdata`/`.xdata` unwind entries are not `.text`; the CRT shims; `windows-sys` imports) becomes steps. The Linux twin's steps carry over at the DLL's scale |
| `pico-api-coop-nostd` | win target | 7.1 |
| `pico-default` | the crate's default build carries every `zext_*` door (814 exports), so it is not the preset bundle; this note reads it as a ratchet like the release rows, **for the owner to confirm** | ratchet |
| `pico-release-windows-x64`, `-x86` | ratchet, never grow | none needed |
| the 32 single-door rows (16 doors, x64 and x86) | a budget per door, proposed with reasons, approved by the owner, then a gate row each | 7.3 |

### 7.3 Door budgets, proposed

A door's budget is its bytes over its base row (`pico-api-windows-WIDTH`), from the
contract-switches rows' readings (`deploy/pico_host_ceiling.json`), less the middle estimate of
its designed step (`arch-win-ext.md` 5) where it has one. Without a designed step the budget is
its reading held as a ratchet. Reason: the door's work is what the door contract names, and no
lane has read what more it could give up. The x86 budget is the door's x86 reading less its step
scaled by 0.9, as `closure.md` 4 scales the x86 reductions. The ruling counts eight extension
doors; the ceiling holds sixteen door rows a width, so the table gives one budget a row.

| door | x64 now | step | proposed x64 | proposed x86 | reason |
|---|---:|---|---:|---:|---|
| `remote-declaration-watch` | 16,792 | none | 16,792 | 16,516 | a zid per event: one table lookup and a field; no designed step |
| `e2e-sender` | 76,092 | D3 -8,000 | 68,092 | 59,468 | the profile's counters and checksum; D3 shares the framing with the receiver |
| `e2e-receiver` | 73,468 | D3 -8,000 | 65,468 | 58,356 | the judge's state machine per stream |
| `e2e-sender-demux` | 74,136 | D3 -8,000 | 66,136 | 59,028 | the receiver plus a demux table |
| `instance-key` | 111,508 | D1, D3 -20,000 | 91,508 | 79,432 | field paths into a payload; D1 shares the path reader |
| `e2e-supervision` | 9,444 | none | 9,444 | 8,496 | deadlines per stream on the timer wheel |
| `replay-cache` | 168,052 | D5, D3 -35,500 | 132,552 | 122,234 | a ring per publisher and the late-joiner replay |
| `message-catalog` | 124,636 | D2, D3 -28,000 | 96,636 | 81,496 | the catalog as data, read once |
| `message-payload` | 250,948 | D1 to D4 -55,000 | 195,948 | 170,360 | schema-typed fields; the largest by its schema reader |
| `app-transport` | 61,852 | none | 61,852 | 57,180 | a program-supplied link behind the driver's one table |
| `time-base` | 40,691 | none | 40,691 | 33,301 | a program-supplied clock under every timer |
| `shared-key-ids` | 23,436 | none | 23,436 | 18,968 | a fixed dictionary of key ids |
| `config-policy` | 28,696 | none | 28,696 | 25,324 | policies and profiles stated by a config |
| `conformance-digest` | 176 | none | 176 | 148 | one constant |
| `config-document` | 54,384 | none | 54,384 | 46,680 | a JSON5 reader |
| `device-requires` | 40,312 | none | 40,312 | 28,760 | the open's needs written as text |

The readings are 2026-11-25 (**stale**) except `time-base` (2026-11-27). Main re-reads them before
the owner approves.

### 7.4 The std row (text, parity preset, std)

It is contract until the owner rules on `std-heap.md` 1 (whether the C libraries have a std form
at all). Proposed row for `contract-switches.md` section 3:

| id | behaviour | absent in zenoh-pico | bytes (source) | switch | default per preset | off: what changes | depends on | breaks if off | recommendation | owner ruling |
|---|---|---|---|---|---|---|---|---|---|---|
| C73 (proposed) | a C library built over Rust `std` (its allocator, its threads and its I/O in place of the platform layer) | zenoh-pico has no std form: its platform layer is `src/system/` alone (`vendor/zenoh-pico/src/system/unix/system.c` @ `z_result_t _z_task_init(`) | 864,298 against 505,302 (`c-abi-architecture.md` 9.1, **stale**); the excess over the nostd form is `std-heap.md` 3.1's S1 to S3 | none; proposed axis `CONFIG_WZ_LIBRARY_RUNTIME` (`nostd`, `std`) | `nostd` in the zenoh-pico preset and the release; `std` only where a program links Rust's std beside the library | the parity preset is read on the nostd form | `std-heap.md` SH1 to SH3 | none of zenoh-pico's tests: they run on the nostd library | `nostd` everywhere the pico ABI ships; the std form, if kept, is not compared with zenoh-pico | |

## 8. Order, and what needs no other lane

1. **SS-0**: the gate places a generated source by its `include!` site (no other lane). Main
   re-reads the four cases; the sessions and keyexpr ratchets move together, and the case's
   total does not move.
2. OU-1 to OU-3 (on use; after heap-native's N5 rows are re-read, no file of another open lane);
   DS-5; DR-4.
3. SS-10 (T-ROWS), then SS-3 with t-decl's F6, then SS-4 with `arch-put.md`.
4. SS-11 and DR-2 after 6b-6; SS-7 with F7.
5. TS-1 after the SCE ADR and the pin move; TS-5; SS-9 last, after TS-1 and SS-11.
6. The ledger rules SS-8b, SS-9 and DS-8 are the owner's and are asked together.

Measurement cells this note adds: M-OPEN (the line reading of `assemble` and `lend_session`), and
the per-job ledger rows (one per job of sections 3 to 6, the bound as its ratchet) once the gate can
name a job's bodies.
