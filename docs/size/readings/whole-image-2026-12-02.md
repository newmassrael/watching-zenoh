# The whole image by cause, 2026-12-02

A reading of the API twin (`pico-api-coop-nostd`) and the client (`pico-client-coop-nostd`)
against zenoh-pico on the 2026-12-02 integration tree: where the twin's excess over zenoh-pico
(about 2.1 times) comes from, by area, by job and by cause, and the structural replacements ranked
by the bytes each could take back. Nothing was built or run for it; it reads the size ledger's
explain reports, the symbol tables (`nm -S --size-sort -C`) and the line-annotated disassembly
(`objdump -d -l -C`) of the two images of that tree. Its ranking (section 6) is what the
structural lanes D1 to D8 were opened from; their steps are rows of `deploy/size_register.toml`,
where the ranking's items are steps folded into the lanes that carry them.

## 0. Findings

1. **The excess comes with the features.** Built in the same form, the client is 1.086 times
   zenoh-pico (+14.8 KB). The features the twin adds to the client (peer, multi-thread, multicast,
   query, queryable, liveliness, advanced, connectivity, scout, unstable-api) cost wz +403.3 KB and
   zenoh-pico +109.8 KB, 3.67 times; 293.5 KB of the twin's +308.3 KB excess is that increment
   (section 2).
2. **Monomorphisation is not the cause.** Copies of one source function come to 9.1 KB in the
   whole twin (the explain report's generic table, section 5).
3. **Inlined helpers are part of it.** The bytes of wz helpers inlined into two or more bodies,
   less the largest copy, are 68.5 KB; taking each out of line would return about 47 KB (section
   5). The lock's release, the allocator's entry and `slot_map::find` are the largest.
4. **Safety checks are not the cause.** Panic call sites number 70 in the twin, about 0.7 KB.
5. **The largest cause is the same work done by another structure (cause 4).** Grouped by job,
   six jobs of wz (receive and delivery, the multicast group, declarations, get and query, open
   and close, put) hold 299 KB; the zenoh-pico bodies doing the same work hold about 71 KB. The
   228 KB between them is 74% of the 308 KB excess (section 4).
6. **Feature and form differences (cause 3) are small.** The feature sets are equal switch by
   switch (section 1.2). The form differences are the open-time assembly, the no-heap cells and
   wz's own `zext_*` doors (1.4 KB), about 15 KB together, plus the multicast form (a group beside
   the unicast faces, several groups), whose share is mixed into the group engine and was not
   measured apart.
7. **Every replacement together likely leaves the twin above 1.0.** The ten replacements of
   section 6 sum to about 218 KB at their middle estimates; they overlap on bodies, so 150 to
   190 KB is the reading, which leaves the twin at 400 to 440 KB, 1.42 to 1.56 times. The rest is
   either the contracts wz keeps above zenoh-pico's or the cost of the logic written in Rust
   (section 7).

## 1. Inputs and method

### 1.1 The ruler

The ruler is the ledger's function bytes, an alias counted once. The 2026-12-02 ruling's new ruler
(the stripped file's ALLOC sections, zenoh-pico built with its public API alone exported, LTO and
section garbage collection) was not yet measured; under it zenoh-pico's unreached internal
functions go, so its bytes are likely to fall and every ratio here to grow.

### 1.2 Are the feature sets the same

The twin's wz features, resolved from the `host-peer` profile
(`scripts/lib/pico_windows_package.py` `resolve_profile`), are `advanced, connectivity,
link-udp, liveliness, liveliness-get, multi-thread, multicast-transport, os-host, peer, query,
queryable, scout, unstable-api`; the zenoh-pico switches `wz_config.pico_reference` gives for
them set UNSTABLE_API, CONNECTIVITY, ADVANCED_PUBLICATION and SUBSCRIPTION, QUERY, QUERYABLE,
LIVELINESS, MULTI_THREAD, SCOUTING, MULTICAST_TRANSPORT, LINK_UDP_MULTICAST and UNICAST,
UNICAST_PEER, MATCHING, RX_CACHE and BATCHING to 1 and MULTICAST_DECLARATIONS,
LOCAL_SUBSCRIBER and QUERYABLE and ADMIN_SPACE to 0. Switch by switch they do the same work; three
things differ:

- **Storage form.** The twin is `CONFIG_WZ_TABLE_MEMORY_AT_OPEN=y` (tables taken at open);
  zenoh-pico allocates as it uses. The 2026-12-02 ruling (item 5) counts the no-heap cells of a
  like-for-like case of the zenoh-pico preset as form excess.
- **Multicast form.** A zenoh-pico session has one transport, unicast or multicast
  (`vendor/zenoh-pico/include/zenoh-pico/net/session.h` @ `_z_transport_t _tp;`); wz keeps a group as a group face beside the unicast
  ones (`deploy/wz-config.toml`, the `Z_FEATURE_MULTICAST_TRANSPORT` row's note) and can join
  several.
- **wz's own doors.** The twin holds `zext_session_step` 620, `zext_redeclare` 370,
  `zext_session_step_report` 226, `zext_get_to_peer` 142, `zext_config_drive` 33 and
  `zext_callbacks_refused` 8, 1,399 B.

### 1.3 Five causes, and how each is read

| cause | method |
|---|---|
| (1) monomorphisation | bodies grouped by their path with generic arguments taken off; every copy but the largest is a duplicate (the explain report's table and a reconstruction from the disassembly) |
| (2) inlined helpers | each instruction of `objdump -l` given to (body, source file, inlined function); a (module, function) inlined into two or more bodies counts its copies but the largest (gross); less a call's cost (6 B a body) it is the estimate of what one body returns (net) |
| (3) feature and form | the differences of 1.2 found by owning module and body name |
| (4) structure | wz's bodies doing one job (a name pattern) against the zenoh-pico files doing it (the explain report's file table) |
| (5) residue | what the four do not explain; mostly the reconstruction's difference below |

The reconstruction from the line table matches the ledger as a whole (590,400 B against 590,148 B)
but not area by area (sessions -17,079, driver +12,526, heap +2,839, language +3,617, doors
-3,422, codec +799, transport -290, keyexpr +1,010): the ledger gives inlined language runtime to
the innermost caller outside the runtime in the DWARF chain, the reconstruction to the preceding
line of the same body, so runtime code inlined behind the allocator's entry goes to driver.

## 2. The excess comes from the features

### 2.1 Increment by area (twin less client)

| area | wz increment | zenoh-pico increment | times |
|---|---:|---:|---:|
| sessions | 183,768 | 27,620 | 6.65 |
| doors | 90,140 | 42,161 | 2.14 |
| driver | 52,409 | 10,038 | 5.22 |
| codec | 29,304 | 1,267 | 23.1 |
| language | 24,951 | 14,457 | 1.73 |
| transport | 18,412 | 13,295 | 1.38 |
| heap | 2,632 | 0 | - |
| keyexpr | 1,725 | 949 | 1.82 |
| **total** | **403,341** | **109,787** | **3.67** |

### 2.2 By job (the ledger's job table)

| job | wz twin | zenoh-pico twin | twin excess | wz increment | zenoh-pico increment | increment excess |
|---|---:|---:|---:|---:|---:|---:|
| session | 188,917 | 54,576 | +134,341 | 136,287 | 26,781 | +109,506 |
| multicast | 52,154 | 10,598 | +41,556 | 51,574 | 10,513 | +41,061 |
| doors | 52,844 | 26,222 | +26,622 | 26,930 | 7,714 | +19,216 |
| codec | 60,401 | 36,890 | +23,511 | 28,783 | 1,321 | +27,462 |
| system | 25,506 | 4,403 | +21,103 | 20,393 | 1,395 | +18,998 |
| tasks | 24,932 | 10,534 | +14,398 | 12,537 | 6,430 | +6,107 |
| advanced | 43,775 | 29,361 | +14,414 | 43,719 | 26,992 | +16,727 |
| links | 18,310 | 6,712 | +11,598 | 9,073 | 153 | +8,920 |
| text | 17,392 | 10,041 | +7,351 | 12,343 | 661 | +11,682 |
| unicast | 23,449 | 17,268 | +6,181 | 9,354 | 5,186 | +4,168 |
| scouting | 9,194 | 3,197 | +5,997 | 9,194 | 2,869 | +6,325 |
| heap | 5,649 | 1,521 | +4,128 | 2,632 | 0 | +2,632 |
| collections | 47,528 | 45,722 | +1,806 | 30,948 | 8,704 | +22,244 |
| machines | 1,585 | 0 | +1,585 | 833 | 0 | +833 |
| keyexpr | 11,479 | 14,439 | -2,960 | 1,708 | 949 | +759 |
| connectivity | 7,033 | 10,324 | -3,291 | 7,033 | 10,119 | -3,086 |
| **total** | | | **+308,340** | | | **+293,554** |

- zenoh-pico's codec hardly grows with the features (+1.3 KB): it compiles every message's codec
  whatever its switches; wz links the codecs its build uses. So wz's codec wins in the client
  (0.89) and loses in the twin (1.66); over one message set it is 60.9 KB against 36.7 KB.
- zenoh-pico's collections grow 8.7 KB with the features: `_z_list`, `_z_hashmap` and their kin
  are one `void*` code every feature shares. wz grows a typed copy for each kind of table, 30.9 KB.
- The system increment (+19.0 KB) is multi-thread: wz implements its locks (`wz_host_sync`) and
  inlines take and release at each site; zenoh-pico calls libc's pthread, which lies outside the
  image and is not counted.

## 3. By area (twin)

Each area's rows divide the reconstruction exclusively; zenoh-pico's counterpart is the files of
its explain table that do the same work.

| area | wz | zenoh-pico | excess | the largest rows |
|---|---:|---:|---:|---|
| sessions | 244,012 | 55,128 | +188,884 (4.43) | the group engine 32,943 against 0; receive and delivery (`pump`, `pump_turn`, `drive_link`, `look`, `deliver`, `DirectSink::hand_*`, `drain_*_replies`) 42,318 against 8,143; inlined helpers 23,472; the collections' modules (`slot_map`, `row_pool`, `key_arena`, `runtime_cell`, `id_map`) 17,187, which zenoh-pico does in language; the open-time assembly (`CoopEngine::assemble` 5,025, `PartsAt::init` 3,201, the arena, `lend_session`) 9,858 |
| doors | 122,675 | 61,195 | +61,480 (2.00) | advanced 38,471 against 23,813; the port layer `wz_capi_port` 9,277 against 0 (zenoh-pico's `api.c` calls `_z_*` directly); the C doors' bodies 55,683 against 37,382 (query and get 10,683 of them); inlined helpers 12,227; `zext_*` 1,399 |
| driver | 72,689 | 26,087 | +46,602 (2.79) | tasks and executor (`wz_runtime_coop::faces`, `transport::state`, `driver_loop`, `session_drive`) 19,298 against 6,959; links 17,368 against 6,531; the allocator's entry and its surroundings 11,263 against 0; inlined helpers 11,947 (the lock's release in 72 bodies 3,164, `__rust_dealloc` at 84 sites 1,402) |
| codec | 60,910 | 36,707 | +24,203 (1.66) | extension admission 7,157 against 1,238; the hand-written lent writers (`lent_*`, `tx_buf::encode`, `frame_encode`, `handshake_encode`) 13,647 against 8,144; the generated codecs and their reads 21,563 against 19,213; inlined helpers 7,806 |
| transport | 39,028 | 27,246 | +11,782 (1.43) | unicast establishment and life 14,324 against 9,580; the receive in place and reassembly 7,422 against 4,545; send 6,611 against 3,952; the SCE machines 954 against 0 |
| heap | 5,649 | 1,521 | +4,128 (3.71) | form alone: wz's no-heap cells (`link_cells`, `byte_cells`, `object_slot`, `process_pool`, `kept`) against the picolibc malloc zenoh-pico's image links |
| keyexpr | 11,334 | 14,439 | -3,105 | the SCE-generated matcher 5,205 and the hand-written canonisation 5,094: no replacement |
| language | 33,851 | 59,485 | -25,634 | zenoh-pico's collections and buffers (`slice.h`, `intmap.h`, `iobuf.c`, `bytes.c`, `list.c`, the hashmap template); wz does that work in sessions: the win is the areas' boundary |

The client (`pico-client-coop-nostd`) read the same way: wz 186,807 against 172,021, +14,786
(1.086); sessions +32,736 (the collections 9,627, the open-time assembly 5,100, a long tail of
`decide_alone`, `row_turn`, `next_peer`, `admit_key`), doors +13,501 (the port layer 2,806
against 0), transport +6,665, driver +4,231; declarations and put (-2,705) and open and close
(-2,064) already under zenoh-pico.

## 4. By job: the bodies that do the same work

| job | wz bodies (twin) | wz | client | zenoh-pico | zenoh-pico (about) | times |
|---|---|---:|---:|---|---:|---:|
| receive and delivery | `pump` 13,339; `deliver`'s closure 7,618; `drive_link` 6,207; `pump_turn` 5,328; `look` 5,237; `hand_lent_push_held` 4,205; `link_wait` 3,359; `drain_query_replies` 3,244; `dispatch_record_but_samples` 3,006; `drain_declare_replies` 3,000; `read_control_in_place` 2,874 | 97,607 | 27,324 | `_zp_unicast_read_task_fn` 1,300; `_z_handle_network_message` 746; `_z_handle_request` 471; `_z_trigger_subscriptions_impl`; `_z_trigger_queryables`; `_z_unicast_handle_fragment_inner` 825 | 12,700 | 7.7 |
| multicast group | `GroupStep::step`'s closure 12,027; `TransportState::open_group` 10,587; `Core::join_group` 8,433; `group_turn` 6,002; `GroupPlace::step` 5,223 | 70,560 | 56 | `_z_multicast_handle_transport_message`; `_z_listen_udp_multicast`; `_z_multicast_transport_create`; lease and join | 10,598 | 6.7 |
| open and close | `close` 5,808; `open_links` 5,774; `assemble` 5,025; `lend_session` 4,604; `PartsAt::init` 3,201; `place_link_session` 2,963; `z_open` 3,954 | 41,858 | 18,454 | `_z_open_connect_locator`; `_z_new_transport`; `_z_unicast_handshake_open`; `_z_session_init`; `_z_open` | 15,200 | 2.8 |
| declarations | `declare_row` 11,690; `undeclare_row` 3,657; `declare_entity` 2,992; `announce_row` 1,648 | 38,323 | 17,209 | `_z_register_subscriber`; `_z_register_queryable`; `_z_interest_send_decl_*`; `interest.c`, `resource.c` | 19,000 | 2.0 |
| get and query | `get_on` 7,039; `get_door` 4,128; `hold_leg` 2,375; `call_queryables` 1,494; `make_get_call` 1,270 | 36,448 | 1 | `_z_query`; `_z_trigger_query_reply_partial_inner`; the doors' query and get 5,018 | 8,000 | 4.6 |
| put | `put_on_faces` 5,549; `decide_put` 1,834; `write_n_msg` 1,728; `lay_push` 1,367 | 14,474 | 9,966 | `_z_publisher_put_impl`; `_z_transport_tx_send_n_msg`; `_z_push_body_encode` | 5,500 | 2.6 |
| **total** | | **299,270** | | | **about 71,000** | **4.2** |

Receive and delivery differs most. Its cause is the read of `docs/c-abi-architecture.md`
section 8: each face read where it lies (no round), a read slot on every row of the table that any
thread tries and takes, and on top of it each face's look, due word, quiet end, owed debt and
deferred handshake. zenoh-pico keeps one read task on its one transport, decodes a message and
hands it to the one switch of `_z_handle_network_message`. The frames agree: 28 stack frames of
1 KiB or more in the twin, 5 in the client, the largest `Core::join_group`'s and
`drain_declare_replies`' at 4,096 B, and the moves of large values (`ptr::write` inlined 12.2 KB
in 110 bodies) come from here.

## 5. By cause (twin)

| cause | bytes | reading |
|---|---:|---|
| (1) monomorphisation | 9,122 | the explain report's generic copies; the largest `core::ptr::drop_glue` in 30 copies and `bounded::drop_row` in 14 |
| (2) inlined helpers | 68,514 gross, about 47,200 returned | `wz_host_sync::unlock` in 72 bodies 3,164; `slot_map::find` in 44, 2,069; `face_table::next` in 31, 1,700; `slot_map::next_place` in 27, 1,445; `bounded::rows` in 72, 1,630; the allocator's entry in 162 bodies 4,377 |
| (2') language runtime inlined | 177,500 (zenoh-pico 2,800) | standard library code the ledger gives the caller's area; mostly the logic itself in Rust (`Option`, `?`, `ptr::write`, `drop_glue`), not a cause of its own, but rows with Drop, moves of large values and error types with payloads grow it (S11) |
| safety checks | about 700 | 70 panic and bounds call sites |
| (3) feature and form | about 15,400 and the group's share | the open-time assembly 9,858; the no-heap cells 4,128; `zext_*` 1,399 |
| (0) area boundary | 0 (cancels) | the collections in sessions +17.2 KB, text in driver -4.1 KB, language -25.6 KB |
| (4) structure | about 234,000 | the (4) rows of section 3, close to section 4's 228 KB by job |

## 6. The replacements, ranked

Twin / client bytes, estimated. Each item is a step of the register, folded into the lane that
took it.

| item | replacement | areas | estimate (twin / client) | the lane that carries it |
|---|---|---|---:|---|
| S1 | the receive and delivery rebuilt in zenoh-pico's shape: one reader a session, a decoded view handed by one switch on its kind to the L3 tables, the callbacks called outside the lock; the read slot, the look, the due word, the debts and the deferred handshake of each face go | sessions, driver, transport | 50-70 KB / 5-10 KB | D1 (`docs/design/receive-one-reader.md`) |
| S2 | multicast as the session's one transport in the zenoh-pico preset, group or unicast; a group a face on the same dispatch with a row of SN and lease a peer; `GroupStep`, `GroupPlace` and the group turn's engine go; a group beside unicast and several groups a wz switch, off in the preset | sessions, driver, transport, codec | 35-50 KB / 0 | D2 (`docs/design/d2-multicast-one-transport.md`) |
| S3 | the engine, port and door layers folded: the L4 doors call L3; the port's trait layer gone from the release build; the doors' marshals and copies lent views for the call; the engine's per-face books one L3 table | doors, sessions | 25-45 KB / 8-15 KB | D3 (`docs/design/d3-one-call-path.md`) |
| S4 | declarations broadcast once and replayed on an Interest (`_z_interest_replay_declare`'s shape), not announced, settled, told and replayed per face | sessions, doors | 10-20 KB / 0-3 KB | D4 (`docs/design/declarations-sent-once.md`) |
| S5 | the open-time assembly a layout the build writes; the remaining Rust allocations to places in rows | sessions, heap, driver | 8-15 KB / 5-8 KB | D5 (`docs/design/session-laid-out-by-build.md`) |
| S6 | one session lock, out of line, the host's mutex on POSIX | driver, every area's inlining | 8-15 KB / 0-1 KB | D6 (`docs/design/one-lock.md`) |
| S7 | the collections' core not generic: one core over (base, stride, count) and thin typed shells | sessions, language | 8-15 KB / 0-3 KB | D7 (`docs/design/d7-one-body-helpers.md`) and the table core of `docs/design/sessions-remainder.md` P8 |
| S8 | one codec write path: the hand-written lent writers or the generated ones, extension admission in the generated walk | codec | 8-14 KB / 2-5 KB | `docs/size/steps/codec-parity.md` and D7's G steps |
| S9 | advanced built on the L3 primitives (subscriber, liveliness, querier) as zenoh-pico builds it | doors | 6-10 KB / 0 | `docs/design/edge-doors-scouting-links-advanced.md` AV2, AV3 |
| S10 | the leaves: one link table, one locator and endpoint grammar, scout one function over the session's links | driver, sessions, doors | 8-15 KB / 2-4 KB | `docs/design/edge-doors-scouting-links-advanced.md` LK1, LK3, SW2 and `docs/size/steps/b1-read-turn.md` B1b2 |
| S11 | fewer moves, drops and error conversions: rows plain data with no Drop, a refusal a byte, large values by reference | every area | 10-20 KB (weak) / 2-5 KB | D8 (`docs/design/d8-rust-residue.md`) |
| S12 | build policy, not a design: `opt-level = "s"` on cold crates or an inline limit | every area | at most 47 KB / 9.7 KB | step img-S12: measured first, both sides at the size level (below) |

S12's plan (coordinator, 2026-12-10, option (a) then (b)): first a measurement with nothing shipped
changed, both sides built at the size level, the twin and the client at `opt-level = "s"` and their
zenoh-pico references at `-Os`, beside today's `capi-nostd` (`opt-level =
3`, fat LTO, the cold crates at `"s"`) and `Release` (`-O3`). It is
`capability_cost_gate.py --measure --level size pico-api-coop-nostd pico-client-coop-nostd`. CMake's
`MinSizeRel` is not the reference's `-Os`: zenoh-pico's CMake at the pin has no branch for it and
compiles it at `-O0` after that type's flag (`vendor/zenoh-pico/CMakeLists.txt` @
`if(CMAKE_BUILD_TYPE MATCHES "RELEASE" OR "Release")`), so the gate replaces the `-O3` of its
Release branch. The ratio of each pair says what a
build policy is worth on its own. Where the gain is measured, the structural step follows: the cold
bodies split out of the crates that share them with hot ones, so a crate's level is the level of the
work it holds. No step drops a cold crate's work.

S12's reading (2026-12-11, `size-verdict.sh` at `9ec4f67d6a`, the wz side alone): the ABI crate
`wz-capi-pico` at `"s"` takes 7,837 bytes off the client and 52,475 off the twin; the core crates
at `"s"` 2,573 and 5,979; the whole library at `"s"` 9,452 and 64,572. Of the twin's 52,475,
44,877 are other crates' generic code (the engine's `Session`, the session core, the cooperative
runtime, the advanced plane) instantiated over the ABI crate's callbacks and platform, 6,727 the ABI
crate's own code and 2,892 its exports. A generic is compiled at the level of the crate that
instantiates it, and the ABI crate instantiates nearly all of the library, so the crate boundary
cannot divide cold work from hot: the level is the image's. The structural step is therefore a level
for each image, not for each crate: two profiles, `capi-nostd` (speed) and `capi-nostd-size` (every
crate at `"s"`), in `crates/.cargo/capi-nostd.toml`, and one table of which image takes which,
`IMAGES` of `scripts/lib/capi_library_build.py`, which every build of the C library and the size
gate's references read, and whose `--check` holds the MCU workspaces' own `release` profiles to it.
Every image of a device was already at `"s"`. Every host image is held by speed cells: the client's
form is arm W of the host performance matrix and of its instruction counts (`perf_matrix.py`
`SHAPE_CASES`), and the twin stands for the Windows DLL, so neither moves to the size level until
those cells are measured at it. Both sides of a move are built at it: a case's zenoh-pico reference
is built at the C level of the case's level.

S1 to S10 sum to about 218 KB (twin) at their middle estimates; S1, S3 and S4 shrink the engine's
bodies together and S1 and S2 the receive's, so 150 to 190 KB is the reading.

## 7. What stays open

- **Weak estimates.** S1 and S3 assume each job falls to twice zenoh-pico's counterpart; nothing
  narrows them before their designs. S11 and S12 cannot be read without a build.
- **The reconstruction's limits.** The area division is rebuilt from the line table; its
  differences from the ledger stay in each area's residue. Section 4's zenoh-pico side adds the
  files and bodies the explain report shows.
- **The group's form not separated.** Inside the group engine's 70.6 KB, the share of "a group
  beside unicast, several groups" and the share of the same work built another way were not
  divided; a case built with one group and no unicast would divide them.
- **The distance to 1.0.** After every replacement the twin reads 1.42 to 1.56. The rest is the
  contracts wz keeps above zenoh-pico's (a row callback's lifetime, the callback handed back on a
  refusal, per-member declaration scope, mandatory extension refusal, concurrent reads from other
  threads) and the cost of logic written in Rust (2'). Whether the zenoh-pico preset turns the
  first off by switch is the owner's ruling; it agrees with the 2026-11-30 closure
  (`docs/size/readings/closure-2026-11-30.md`): per job the bar is parity.
- **The ruler moves.** Under the 2026-12-02 ruling's new reference build every ratio here is
  likely to grow; the replacements' target bytes are set again after it is measured.

## 8. Three questions after the ranking

### 8.1 Code the preset never runs

The workload is the programs `scripts/lib/pico_upstream_programs.py` runs on Linux (the API tests,
the other test programs, the C11 and C99 examples), with every macro and `static inline` body of
zenoh-pico's headers expanded into the roots; the call graph takes direct calls and jumps, code
addresses taken, function pointers in data and `.init_array`. Bytes no export the workload calls
reaches are a lower bound:

| | twin | client |
|---|---:|---:|
| function bytes (reconstruction) | 604,983 | 193,695 |
| exports / the workload calls | 812 / 540 | 443 / 245 |
| bytes no called export reaches | **18,373 (3.0%)** | **9,367 (4.8%)** |
| of them the doors and the port (D3) | 14,827 | 8,335 |

97% of the image is reached by calls from the exports the programs call: the generality the
compiler does not cut is not in unused exports but in branches of reached bodies that never run,
which only an instrumented run measures. The twin's `zext_session_step`, its report and
`zext_redeclare` (about 2.3 KB) are not called by any zenoh-pico program; whether they belong to
the zenoh-pico preset's contract is the contract switches' table to say. The client has no
workload of its own (no registered profile, a single-thread build), and no program drives the
error paths (full tables, refused messages and extensions, link loss, lease expiry, a dial's next
address, an aborted fragmented send).

### 8.2 Bytes that exist only for a stronger contract

The lines that would go with each contract, every place they are inlined, counted; the forms used
with a contract (per-face columns, containers) are not, so this is what turning a switch off
removes at once.

| contract | twin | client | the designs' estimate, forms included |
|---|---:|---:|---|
| typed refusals and the callback handed back | 2,077 | 799 | D3-1: 3-8 KB |
| generation-checked handles | 1,648 | 781 | 1.6-2.1 KB |
| undeclare waits for the call, the callback thread's register | 1,244 | 435 | D1.6: 1-3 KB; D3: about 1 KB |
| per-member declaration scope (`MemberDeclarations`) | 883 | 0 | 7-10 KB |
| reads from other threads: the read slot of each face, its try, `held_elsewhere`, `link_wait` | 363 (at most 3,583) | 61 | D1.5: 10-20 KB / 3-6 KB |
| a group beside unicast (the functions that join the two families; wider with the group engine) | 6,328 (14,456) | 40 | S2: 35-50 KB |
| **total (strict, overlaps removed)** | **12,420** | **2,026** | |

Turning the contracts off returns 12 to 24 KB of the twin, 2 KB of the client, 4 to 8% of the
excess. The designs' larger estimates are the share of the forms the contracts are written in,
which the structural lanes (D1, D2) remove. zenoh-pico refuses too (`_Z_ERR_*`) and scopes a
write filter by (declaration id, peer); the stronger share is the generation check.

### 8.3 The language's cost

Units built in the same structure read 0.57 to 1.23 against zenoh-pico: the generated codecs and
their reads 1.12 (twin), the codec runtime 1.23, the client's codec area 0.89, the twin's keyexpr
0.79, the client's declarations and put 0.83, its open and close 0.57, destructors 1.19. The cost
only Rust has (bounds checks at most 5.4 KB, panic and format 0.7 KB, the allocator's shim 2.4 KB,
`Cell` and `RefCell` flags 1.8 KB, the net of drops about 3.7 KB) is about 14 KB of the twin
(2.4% of the image) and 2.5 KB of the client. The twin's 2.1 is not the language's; it is
section 4's structures.
