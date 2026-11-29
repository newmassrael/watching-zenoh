# Lane client-l2: the client case's base under zenoh-pico, by layer

Status: the design of the lane and its steps C1 to C3; C4 waits on S2 and B1. The lane takes the client base of the plan
`twin-budget.md` (the case `pico-client-coop-nostd`) and, under the owner's ruling of 2026-11-29
(`twin-budget.md` section 3.0: one structure per layer, structure before trims), the parts of it no
lane in flight owns: the doors that carry the session's work, the sessions bodies the transport and
open lanes do not own, and B16 (the client's link life as the compiled machine's actions). The
branch is `client-l2-1128`, from main `93f372edb8` with client-transport-1128 (`89666501f0`) and
open-next-1128 (`9a5c2f69df`) merged. Nothing here was built, run or measured by this lane: every
byte figure is **read** from main's explain run named below or is an **estimate** marked "est.".

## 1. The reading

Main's `size_ledger_gate.py --explain pico-api-coop-nostd pico-client-coop-nostd` on int-1128m
`cd4e64b41a` (schema 6, zenoh-pico `6a881c21dad1`), the client's half. Bytes of a body are its
whole body summed over the areas its line tables split it into ("whole"), or its bytes in one area
where the area is named. The totals are main's on `93f372edb8`.

| area | wz | zenoh-pico | excess |
|---|---:|---:|---:|
| sessions | 49,263 | 27,508 | +21,755 |
| doors | 35,432 | 19,034 | +16,398 |
| transport | 27,069 | 13,951 | +13,118 |
| driver | 22,198 | 16,049 | +6,149 |
| keyexpr | 9,661 | 13,490 | -3,829 |
| codec | 30,108 | 35,440 | -5,332 |
| language | 8,939 | 45,028 | -36,089 |
| **total** | **182,670** | **170,500** | **+12,170** |

### 1.1 By family, whole bodies, every area

The families are the work a program asks for; each sums the bodies of both sides whose names are
that work (the patterns are in the lane's reading script, not committed). Read, not estimated.

| family | wz bodies (whole) | wz | zenoh-pico bodies | zenoh-pico | excess |
|---|---|---:|---|---:|---:|
| the open | `assemble` 3,681 and its closure 591, `lend_session` 3,952, `z_open` 2,943, `open_request` 1,683, `open_links` 1,059, `last_placed` 826, `kept_text` 783, `engine_of` 482, `write_into` 423, `write_text` 363, `kept_span` 269, `keep_plan` 259, `session_zid` 252 | 18,444 | `_z_open_connect_locator` 1,418, `_z_session_init` 881, `z_open` 549, `_z_open_locators` 447, `_z_open` 430, `_z_config_client` 239, the rest | 7,031 | +11,413 |
| a subscriber | `undeclare_entity` 1,907, `declare_subscriber_on_wire` 1,942, `declare_subscriber_with` 1,315, `undeclare_subscriber` 827, `pin_subscribers` 514, `admit_subscriber` 408 | 6,976 | `_z_register_subscriber` 671, `_z_undeclare_subscriber` 483, `_z_register_subscription` 623, the doors | 2,360 | +4,616 |
| a publisher and its filter | `declare_write_filter` 1,581, `z_declare_publisher` 1,593, `undeclare_write_filter_quietly` 838, `keep_write_filter_plain` 541, `WriteFilter::retract` 330 | 5,176 | `_z_write_filter_create` 1,054, `_z_write_filter_callback` 516, `_z_write_filter_session_unregister` 311, `_z_declare_publisher` 266, `z_declare_publisher` 223 | 3,303 | +1,873 |
| a declared key | `z_declare_keyexpr` 903, `DeclaredKeyexpr::kept_with` 882, `declare_keyexpr_where` 934, `acquire_keyexpr` 417 | 3,697 | `_z_register_resource_inner` 888, `_z_declare_resource` 310, `_z_declared_keyexpr_*` | 2,746 | +951 |
| the close | `SessionDrive::close` 1,112, `end_links` | 1,524 | `_z_session_clear`, `_z_session_close`, the cancellation tokens | 1,964 | -440 |

The open is the largest family of the base by a factor of two over the next. Its doors' share is
`z_open` 2,331 B of doors (2,183 of them lines of `wz_capi_pico::session`: `open_on_coop`, inlined,
one caller) and `open_request` 1,258 of doors (702 of `session`, 352 of `process_pool`).

### 1.2 The doors area, by file

| file | wz | what zenoh-pico counts for the same work, and where |
|---|---:|---|
| `bytes.rs` | 5,343 | its payload bodies in `language` (`src/collections/bytes.c` 3,125, `bytes.h` 1,242, `arc_slice.h` 1,228): the attribution of `twin-budget.md` 2.4, a ledger rule |
| `keyexpr.rs` | 5,027 | its key views and `_z_declared_keyexpr_*` in `keyexpr` (the area wz wins by 3,829) |
| `pubsub.rs` | 5,001 | `_z_write_filter_*`, `_z_write` in `sessions`; the sample copies in `sessions` |
| `session.rs` | 3,426 | `_z_open`, `_z_session_init`, `_z_config_client` in `sessions` |
| `serde.rs` | 1,906 | `src/api/serialization.c` 4,886 in `doors` (wz smaller) |
| (no source line) | 1,603 | |
| `encoding.rs` | 1,380 | `src/api/encoding.c` 1,386 in `doors` |
| `process_pool.rs` | 1,318 | none: `z_malloc` (no-heap, ruled) |
| `config.rs`, `endpoint.rs` | 2,082 | `_z_str_intmap_*` in `language`, `_z_locator_from_string` in `driver` |
| the rest | 8,346 | |

zenoh-pico's doors are `src/api/api.c` 12,315, `serialization.c` 4,886, `encoding.c` 1,386.
`base-doors.md` sections 2 to 4 read the same split at an earlier tree: most of the area's excess
is work zenoh-pico counts in another area, so a door that is moved, not removed, moves area and
not the total. The ruling's L4 asks for doors that validate and translate to a session command;
the bytes that leave the total are the session work a door holds that is data of the build, or
that the session holds again.

## 2. Who owns what of the base

| part | read bytes | owner | state |
|---|---:|---|---|
| the engine's open (`assemble`, `lend_session`, `engine_of`, `open_links`, the regions) | about 12,000 of the open's 18,444 | open-next (N1 to N6, H1) | in flight; merged here at `9a5c2f69df` |
| transport bodies, the open's refusal by row (B3d, S1, R1 to R3) | | client-transport | in flight; merged here at `89666501f0` |
| the declare and undeclare families, the slot core, the remote tables (`undeclare_entity` 1,907, `slot_map` 6,129, `session_tables` 5,933) | about 14,000 of sessions | twin-tables (B6), `c-abi-l3-tables.md` | the ruling ranks B6 second |
| the receive walk and its sink (`DirectSink::event` 2,329, `engine::direct` 5,512) | | twin-sessions (B2: one walk, one sink) | in flight |
| the put (`put_on_links` 2,708, `decide_alone`, `send_on_links`) | | landed lanes (arch-put, W5, S1) | structure final; trims only |
| the statechart runtime (`sce_rust_runtime` 4,608 of transport) | | B1, the follow-up to SCE ADR 0159 (SCE) | owner's order: compiled machines before the doors |
| `wz_capi_pico::bytes` | 5,343 | a ledger rule (`twin-budget.md` 2.4, section 7 item 3) | the owner's |
| **the open's door half** (`z_open`, `open_request`) | 4,626 whole | **this lane** (C1, C2) | C1 and C2 landed (section 5) |
| **the entity doors' prologue** | glue, about 40 to 80 a door (`base-doors.md` 7.1) | **this lane** (C3) | after B6's declare body |
| **the link's life as the compiled machine's actions** (`link_life` 2,133, `UnicastLink::input` 1,579, `session_actions` 4,529, `drive` 4,081) | 12,322 of transport | **this lane** (B16, C4) | after B1 |

## 3. The structure, for this lane's parts

L4 (the ruling): a door validates its arguments once, translates them to one command of the
session, maps the result to its preset's codes. For the open, what `z_open` holds beyond that:

1. **The preset's numbers, computed per open from values the build fixes.** A build whose config
   states neither a policy nor a limit (no `config-policy`, no `config-limits`: the zenoh-pico
   preset, `OPENS_BY_REGION`) opens every session under `opening_policy()` and
   `opening_limits()`: `resolve_open` composes nothing over them (`PolicyStatements::compose_into`
   is `Ok(())` there, and `state_over` is compiled out). Yet `open_request` writes both into its
   `OpenRequest` (a `SessionPolicy` and a `SessionLimits` of `SESSION_LIMIT_WORDS` words), returns
   it through memory from its out-of-line frame, and `open_on_coop` reads them back and computes
   from them, at run time, every number the engine's `CoopConfig` takes from the preset: the batch
   (`pico_unicast_batch`), the lease, the keepalive, the link's receive (`pico_link_rx`), the
   transmit queue and the sequence width (`pico_link_policy`), the session's timeouts, the
   connect and socket timeouts, and `PicoSessionExt::new` takes the two values again. Every one of
   those is a `const fn` of the two (`SessionLimits::pico_*`, `TxQueueConf::pico_of_snapshot`,
   `KeepAliveConf::pico`, `SessionTimeouts::from_build`, `Quota::most`). The structure: the open's
   snapshots are data the build fixes, carried as nothing where the build fixes them, so every number
   the door hands the engine from them is a constant of the build.
2. **The links, the regions, the arena's memory and the plan chosen in the door.** These are the
   preset's choices (zenoh-pico's link set, its regions); in the target they are the preset's one
   description, which the session's open reads (`CoopEngine::assemble` already takes them as its
   arguments). Moving them into one preset value is an area move unless the value is a constant.
   C2 (`1ccf906915`) holds the regions, the memory and the plan as one static of constants,
   `PRESET_OPEN`; the links stay values each open makes, their sockets the session's, their type
   the build's (`HostLinks`) and their receive capacity a constant of a region build since C1.

B16 (L2): `UnicastLink::input` (1,579 whole) is the link's life written as a dispatcher over the
machine's events beside the machine's interpreted tables; with the machines compiled (B1), the
life's actions are the compiled machine's transition bodies, and the dispatcher, the binding
(`SessionActionsBinding`, 846 in two bodies) and the per-machine runtime copies leave together.
It is priced by line only against B1's printed form, which is SCE's to produce.

## 4. Steps, in the ruling's order for this lane

| step | layer | what | expected (est.) | needs |
|---|---|---|---|---|
| C1 | L4, memory | the open's snapshots as the build's data (`OpenSnapshots`): zero-sized where the build opens by region, read as `opening_policy()` and `opening_limits()`; the snapshots `resolve_open` composed elsewhere | client doors -150 to -400 (the two values' write in `open_request`, their read in `z_open`, the numbers folded to constants), sessions 0; open Ir -40 to -120 (one `SessionLimits` and one `SessionPolicy` written and read less); receive Ir 0 | none: built here |
| C2 | L4 | the preset's choices (regions, memory, plan) one constant description the session's open reads (`PRESET_OPEN`); the links stay values of each open | client 0, twin 0 (section 5) | C1's measure: known |
| C3 | L4 | the entity doors' prologue (`base-doors.md` 7.1): one non-generic body that reads the session and the key in zenoh-pico's order | client -50 to -100, twin -150 to -300 | the order of zenoh-pico's checks read door by door (section 6); not B6, whose doors' diff touches no prologue |
| C4 | L2 | B16: the link's life as the compiled machine's actions | priced against B1's printed form | S2 (`sce-seam.md` section 8, the decisions) and B1 (SCE, the bodies); section 7 |

C1's test: `open_snapshot_tests` in `wz-capi-pico` `session.rs`:
`a_region_build_opens_under_the_snapshots_its_config_resolves_to` (region builds: what
`resolve_open` composes for an empty config and for a config that names endpoints and a mode is
what `OpenSnapshots` reads; red if a source of a policy or a limit is added to the open of a region
build without the cfg of `OpenSnapshots`, or if `OpenSnapshots::policy` or `limits` answer
another value than the build's opening ones), and `a_build_that_states_snapshots_opens_under_what_it_stated`
(other builds: the values handed are the values read; red if `OpenSnapshots` reads the build's
constants there).

## 5. Landed

| commit | step | what | tests |
|---|---|---|---|
| `69fab84797` | the design | sections 1 to 4 | none |
| `002b0bf59e` | C1 | `OpenSnapshots` in `wz-capi-pico` `session.rs`: `OpenRequest` carries the snapshots as one value, zero-sized in a build without `engine-tokio`, `config-policy` and `config-limits`, whose `policy()` and `limits()` are `opening_policy()` and `opening_limits()`; the pair `resolve_open` composed in every other build. `open_on_coop` and `open_on_tokio` read the two from it | `open_snapshot_tests::a_region_build_opens_under_the_snapshots_its_config_resolves_to` (red if `OpenSnapshots` is not zero-sized there, or reads other values than `resolve_open` composes for an empty config and one naming a mode and an endpoint); `a_build_that_states_snapshots_opens_under_what_it_stated` (red if the stating builds read the build's constants) |
| `f8e22aa75d` | the client case's build | `LinkPhase` imported in `wz-capi-coop` `engine::direct` under `any(feature = "listen", feature = "group")`, the cfg of both its reads; every build without either (the client case, `wz-capi-coop` alone, `wz-capi-pico` with `os-host,link-udp`) failed on the unused import under `-D warnings` | none of its own: the builds that failed |
| `9eec72646b` | C3, the prologue | `declaration_prologue` and `OnClosed` in `wz-capi-pico` `session.rs`: the publisher, the querier and the declared key (`OnClosed::Declare`), the subscriber, the liveliness token and subscriber and the advanced subscriber (`OnClosed::Refuse`) read the session and the key through it; no door's codes or order move | `session_place_tests::a_declaration_reads_the_session_then_the_key` (red if the key is judged before a refused close, or a close is refused under `Declare`); `open_session_handle_tests::a_declaration_on_no_session_is_refused_as_null_before_its_key` (red if the key is judged first) |
| `e066a327f7` | C3, the queryable | the queryable's door reads through the prologue and then takes its place (`queryable_place`, `QueryableTaken`), the key before the place as in zenoh-pico's `_z_register_queryable`: a refused key on a session with no place left answers the key's code where it answered `Z_ERR_SYSTEM_OUT_OF_MEMORY` | `query.rs` `tests::a_queryable_judges_its_key_before_it_takes_a_place` (red if the place is taken before the key: no key then answers out of memory) |
| `88b8b898bd` | C3, the gets' handle | `open_session_handle` built under `cfg(feature = "query")`, the cfg of its two callers (`z_get`, `z_liveliness_get`), its two tests gated the same; the client case failed on it as dead code | none of its own: the build that failed |
| `1ccf906915` | C2 | `PRESET_OPEN` in `wz-capi-pico` `session.rs`: the build's arena memory (`PRESET_MEMORY`: the host's pages on a host, the allocator elsewhere) and the plan over each stack of links (`preset_plan`: the regions alone, or before the config's rows where a config may state a policy or a limit), one static the open reads; `open_on_coop` decides none of it | `preset_open_tests::an_open_over_the_hosts_links_reads_the_builds_memory_and_regions` (red if `PRESET_MEMORY` names the allocator on a host or the pages off one, or `preset_plan` another plan than the config admits); `an_open_over_the_programs_transport_reads_its_own_regions` (`app-transport`; red if the program's transport is handed the host's regions) |

**C1, measured by main at `002b0bf59e`.** `pico-api-coop-nostd`: 651,212 B against main's
658,075 (-6,863); the figure holds the two merged lanes' steps (client-transport, open-next) as well
as C1, so C1's share is not read apart from it. `pico-client-coop-nostd` did not build at
`002b0bf59e` (the import `f8e22aa75d` fixes).

**C1 and C3 together, measured by main at `88b8b898bd`.** Against main's base (182,670 client,
658,075 twin): `pico-client-coop-nostd` 178,921 (-3,749), `pico-api-coop-nostd` 650,318
(-7,757); every test and clippy arm green. The figures hold C1, C3 (`9eec72646b`, `e066a327f7`,
`88b8b898bd`), `f8e22aa75d` and the two lanes merged into this branch (open-next at
`9a5c2f69df`, client-transport at `89666501f0`); no step's share is read apart from the rest.
The twin moved -894 from `002b0bf59e` to here, which bounds what C3 and `f8e22aa75d` took there
together. Neither case grew.

**C2, expected, not measured.** `PRESET_OPEN` is an immutable static of constants, so the door's
loads of it fold to the values `open_on_coop` wrote before: client 0, twin 0 (within 16 B either
way, the order of the door's stores), every area; open, receive and declaration Ir 0. What does
not fold here is the memory's own answer: `OpenStorage::memory` is a `&'static dyn ArenaMemory`
the engine keeps and calls through (`SessionArena::of_bytes_after` asks `reserves_zeroed` at
run time, `give_arena_back` calls `release`), so a build of one memory still carries both arms of
the arena's zeroing. Making the memory a type of the build, as the links and the clock are, is
the arena's change (`wz-capi-coop` `arena.rs`, `engine.rs`, `state_places.rs`), in the open's
engine half that open-next owns; it is read here, not taken.

**C1, expected for the client, not measured.** `pico-client-coop-nostd` and
`pico-api-coop-nostd` (both region builds): doors -150 to -400 (`open_request` no longer writes a
`SessionPolicy` and a `SessionLimits` into its result; `z_open` reads neither back and folds `pico_unicast_batch`, `pico_lease_ms`,
`pico_keep_alive`, `pico_link_rx`, `pico_link_policy`, `pico_session_timeouts` and the two
timeouts to constants of the build); other areas 0. Open Ir -40 to -120 (one write and one read of
the two values less); receive Ir 0 (no receive body is touched). The tokio engine's arm and the
builds that state a policy or a limit: 0 (the same two values, carried in one field).

**C3, expected, not measured.** Each door on the prologue holds one call and one refusal branch
where it held two of each: client doors -50 to -100, twin -150 to -300 (the seven and the
queryable), other areas 0; the prologue's body is one copy. Open and receive Ir 0 (no open or receive body is
touched); a declaration's Ir about 0.

## 6. C3, read: the order each declaration door checks in

Read on this branch's tree at `91070bebff` against zenoh-pico `6a881c21dad1`. The columns are each
door's steps in its order; "closed" is what a closed session answers at the door.

| door | before the session | session | closed | key | place |
|---|---|---|---|---|---|
| `z_declare_publisher` | out null; the options' encoding spent | 1 | left to the declaration | 2 | 3 |
| `z_declare_subscriber`, background | out null; callback null; the closure spent | 1 | `_Z_ERR_SESSION_CLOSED` | 2 | 3 |
| `z_declare_queryable`, background | out null; callback null | 1 | `_Z_ERR_SESSION_CLOSED` | **3** | **2** |
| `z_liveliness_declare_token` | out null | 1 | `_Z_ERR_SESSION_CLOSED` | 2 | 3 |
| `z_liveliness_declare_subscriber`, background | out null and callback null; the closure spent | 1 | `_Z_ERR_SESSION_CLOSED` | 2 | 3 |
| `ze_declare_advanced_subscriber`, background | the closure spent | 1 | `_Z_ERR_SESSION_CLOSED` | 2 | 3 |
| `z_declare_querier` | out nulled; the options' encoding spent | 1 | left to the declaration | 2 | 3 |
| `z_declare_keyexpr` | out null | 1 | left to the declaration | 2 | 3 (a process pool's) |

zenoh-pico's doors check neither at the door: a loaned key was judged where it was made, and a
closed session is met inside the declaration, where `_z_register_resource` takes the session's
lock only if it is open (a key whose prefix is declared on the wire), and the token's declaration
again after its message is sent. So zenoh-pico fixes no order between the session and the key, and
the codes each wz door answers are the contract its tests hold (`closed_session_declarations`:
the publisher on a declared key of a closed session answers its filter's `Z_ERR_GENERIC`). What
zenoh-pico does fix is the key before the place: every `_z_register_*` declares the key before it
registers the entity, whose allocation is the out-of-memory refusal. The queryable is the one wz
door that took its place first.

So the prologue is one body out of line, `declaration_prologue` in `session.rs`: the session as
`session_handle` reads it, a closed one refused or left to the declaration as the door says
(`OnClosed`), then the key by `outbound_keyexpr`. Seven doors whose order matched moved onto it
with no code changed; the queryable moved in a commit of its own, its order made the key's before
the place's. The gets (`z_get`, `z_liveliness_get`) are not on it: each counts its closure in the
session between the two reads.

## 7. C4, read: what of the link's life leaves, and with what

`UnicastLink::input` (`link_life.rs`) is a match on the machine's state and the input that
chooses the event, with the walk's numbers (the endpoint row, the dial's stage, the deadlines, the
role) held and judged in Rust; `drive` raises the event, the binding's actions record a duty bit
each (`LinkBinding`, `DutyOutbox`), and `carry` reads the bits back and calls the owner's
`LinkIo`. Two moves take it apart, and neither is this lane's alone:

- the decisions: S2 of `sce-seam.md` (section 8) moves the walk's numbers and the choice of the
  event into `unicast_link.scxml`; it needs no SCE change, and the lane `sce-s2` holds it;
- the bodies: with the machine compiled (B1, the follow-up to SCE ADR 0159), a transition's actions
  are its own code, so an action can call the owner's `LinkIo` where it now records a bit.

C4 is what is left once both stand: the duty bits, `Effects` and `carry`'s dispatch go, the action
bodies call `LinkIo` directly, and `input` hands the machine the input. It is priced against B1's
printed form of `unicast_link` after S2, which neither branch holds yet.
