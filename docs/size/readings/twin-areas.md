# The API twin's driver area body by body, and the peer and twin designs' estimates by area (twin-areas)

Status: a reading and a design, 2026-11-28, on main `3a90edd788`, with steps TD1, TD2, TD3 and TD5
landed beside it, TD4 read by line (section 6), and the TL steps read against the code (section
9.5). Nothing here was built, run or measured by this lane: every current figure is a
reading named in section 1, every expected figure an estimate that says its basis. It extends
`docs/c-abi-architecture.md` (sections 1 to 5), `docs/size/steps/peer-proportion.md`,
`docs/size/steps/peer-rows.md`, `docs/c-abi-migration/feat-mcast.md`, `docs/c-abi-migration/base-driver.md` and `docs/c-abi-migration/arch-l0-driver.md`, and changes
none of them.

The closure table of 2026-11-28 (`docs/size/readings/closure.md` on its branch) holds two gaps
this note closes: the API twin's driver area (`pico-api-coop-nostd`, 5.544 against zenoh-pico,
144,627 B against 26,087) had no body-by-body design, the existing driver designs being written
for the client case; and the peer and twin designs priced each step whole, so the per-area rows
of those cases read "not estimated by area" and their whole-case ratios could not be traced to
the areas. Section 3 reads the driver area by job and body, section 4 designs its steps, section 7
splits every counted step of both cases by area.

## 1. Readings

| what | source | how read |
|---|---|---|
| the twin's driver area by owner, file and body | the size ledger's explain report of `pico-api-coop-nostd` (`size_ledger_gate.py --explain`, `size-ledger/explain-pico-api-coop-nostd.json` under the cost gate's target), zenoh-pico pin `6a881c21dad1`, run on 2026-11-28 | the driver area's `owners` (bytes by the owner of each source line), `files`, `symbols` (bytes of each body in the area) and `generics`; the zenoh-pico side's `owners` (its files) and `symbols` |
| each feature's bytes by area | the per-feature report of the same case (`size_ledger_gate.py --per-feature`, schema 2) of the same day, the chain from `pico-client-coop-nostd` to the twin's thirty features | each step's `wz_added` and `pico_added` by area |
| one body's bytes in every area | the explain report's `symbols` of every area, one body name summed across them | the share of a step's bodies each area holds (section 7.1) |
| the ledger rows | `deploy/size_ledger.json`, 2026-11-27 | the current figure of each area |

The two reports are of one tree: the per-feature chain ends on a driver area of 141,842 B, the
explain report's figure to the byte. That tree predates `docs/c-abi-migration/feat-mcast.md`'s F4 (it still links
`HeldSession::build` and `MulticastSessionPlace::leave`, which F4 removed) and is 2,785 B under
the ledger's row of 2026-11-27 (144,627). Body figures below are that tree's; ratios are on the
ledger's row, as the closure table reads them.

Bytes are each side's in the area as the ledger places them (each byte by the owner of its source
line, an inlined line in its own owner's area): a body named below counts only what of it lies in
the driver area. The driver owners on the wz side are `wz_runtime_coop`, `wz_runtime_posix`,
`wz_host_sync`, `wz_session_mcu`, `wz_node_time` and four modules of `wz_session_core`
(`link`, `driver_loop`, `byte_cells`, `entropy`); on zenoh-pico's, `src/runtime`,
`src/link`, `src/system` and their headers.

## 2. The driver area by feature

The chain's steps, driver area only (wz adds, zenoh-pico adds, excess):

| step | wz | zenoh-pico | excess | owning design |
|---|---:|---:|---:|---|
| the client base (`os-host,link-udp`) | 22,810 | 16,049 | 6,761 | `docs/c-abi-migration/base-driver.md`, `docs/c-abi-migration/arch-l0-driver.md`, driver-diet |
| `scout` | 12,584 | 4 | 12,580 | `docs/c-abi-migration/feat-conn-scout.md`; TD2 here |
| `peer` | 14,666 | 507 | 14,159 | `docs/size/steps/peer-proportion.md`, `docs/size/steps/peer-rows.md` |
| `multicast-transport` | 43,798 | 4,637 | 39,161 | `docs/c-abi-migration/feat-mcast.md`, `docs/c-abi-migration/mcast-tx1.md`; TD1, TD3 here |
| `query`, `queryable`, `liveliness`, `liveliness-get` | 9,324 | 75 | 9,249 | `docs/c-abi-migration/feat-query.md`; their lock sites TD4 |
| `advanced` (with `unstable-api`) | 5,040 | 389 | 4,651 | `docs/c-abi-migration/feat-adv.md`; its lock sites TD4 |
| `connectivity` | 6,153 | 22 | 6,131 | `docs/c-abi-migration/feat-conn-scout.md`; its lock sites TD4 |
| `multi-thread` | 12,192 | 4,404 | 7,788 | TD4, TD5 here |
| the host profile's behaviours (sixteen capabilities, below) | 15,275 | 0 | 15,275 | contract of the profile: each a switch, off in the zenoh-pico preset |
| **total** | **141,842** | **26,087** | **115,755** | |

The behaviours, driver bytes each: `udp-listen` 7,268, `advanced-node-clock` 2,456,
`tx-stream-owed` 1,827, `dial-in-flight` 957, `tx-held-wait` 724, `accept-cookie` 596,
`dial-address-reader` 452, `link-admission` 359, `advanced-source-retention` 274, `tx-probe`
129, `multicast-locator-keys` 94, `handshake-regions` 82, `tx-expiry-run` 34,
`tx-fragment-credit` 26, `query-replies-with-final` 9, `config-limits` -12. The twin's profile
(`configs/profiles/host-peer.conf`) kept each on as the package library does until D-API-1
(`docs/c-abi-migration/api-size.md` section 4.1, 2026-11-28): the twin is now the zenoh-pico preset with the package's
four switches, which turns them off, and each is a row of its own over it.

## 3. The driver area by job, body by body

Owner view (B in the area), with the bodies that hold the most of each job (body view, driver bytes
only), against the zenoh-pico files of the same job.

| job | wz owners, B | largest bodies, driver B | zenoh-pico | wz B | pico B | verdict | step |
|---|---|---|---|---:|---:|---|---|
| J1 the host lock and threads | `wz_host_sync` 25,311, `::unix` 960, `::in_place` 814, the rest 80 | the read thread's start (`CoopEngine::start_reader`'s closure 2,206, `run_body` 1,081), `SessionDrive::close` 1,048, `z_declare_link_events_listener` 951, `z_declare_transport_events_listener` 789, `CoopEngine::deliver`'s closure 706, `LinkRooms::for_held` 656, `CancellationToken::cancel` 616, `tell_raw` 610, `zext_session_step` 590; 152 bodies in all, 54 of the engine and 88 of the doors | `src/system/unix/system.c` (`_z_mutex_*`, `_z_condvar_*`, `_z_task_*`, clock, sleep, random), `src/system/common/platform.c` | 27,165 | 3,412 | shape: inline copy (a lock's take and release, one exchange each, inlined into every body that holds the typed lock, and each exit path of a body its own release); work: the read thread's record and start | TD4, TD5 |
| J2 the group's transmit stage and the MCU group loop | `wz_session_mcu::group_drive::stage` 19,984 and its sub-owners 964, `::group_drive` 4,846 | `Core::join_group` 7,940 (of 18,325 in all areas), `GroupTxStage::take_front` 4,031, `GroupPump::step` 3,326, `GroupTxStage::push_deferred` 2,189, `StageQueue::wait_for_room` 1,355, `Lanes::queue` 1,291, `MulticastSessionPlace::leave` 1,160, `multicast_tx::push_frame` 1,019, `HeldSession::build` 766, `GroupTxStage::stage` 646, `offer` (two copies) 1,020 | none in this area: its transmit is `src/transport/common/tx.c`, the transport area | 25,794 | 0 | shape: a second transmit pipeline beside the links' writer (`docs/c-abi-migration/feat-mcast.md` row E) and the MCU image's group loop held in the engine (row D); attribution: transmit work a crate the ledger places in the driver area | F4 (landed after the reading), F5, F7 |
| J3 the group's sockets | `wz_runtime_posix::multicast` 8,966 and its sub-owners 969, `::group` 324, `wz_runtime_coop::group_transport` 369 | `bind_joined` 2,606, `Plan::resolve` 2,084, `bind_sender` 1,975, `HostGroupReceive::await_input` 1,042, `Plan::fill_unspecified` 977, `HostGroupReceive::receive` 813, `Plan::pin_link_egress` 625 | `src/link/transport/udp/udp_multicast_posix.c` 3,188, `src/link/multicast/udp.c` 891, `udp_multicast.h` 10 | 10,628 | 4,089 | shape: the plan resolved twice a join (each socket its own `Plan::resolve` and its own reading of the link's default interface); work: the IPv6 arm and the `#bind=`, `#ttl=`, `#dscp=` keys (D1, a switch) | TD3 |
| J4 the interface table | `wz_runtime_posix::interfaces` 4,518 and its sub-owners 137 | `InterfaceTable::read` 1,188, `interface_indices_of_address` 857, `unicast_addresses_of_interface` 727, `unicast_addresses_of_multicast_interfaces` 406 | (inside `__get_ip_from_iface`, J3's file) | 4,655 | 0 | shape: moved by value (every question copies the host's list into a table of owned rows, a `String` a row, to read it once; the scout's question already walks the list where it lies) | TD2 |
| J5 the scout's socket | `wz_runtime_posix::scouting` 1,650 | `scout::window_hellos` 2,926 (of 11,905 in all areas) | (in `src/link`, J9) | 1,650 | 0 | the scout step's own | `docs/c-abi-migration/feat-conn-scout.md` |
| J6 the faces: the read, the supervisor, each link's session | `wz_runtime_coop::faces` 12,413, `::transport::state` 4,691, `::session_drive` 1,757, `wz_session_core::driver_loop` 1,424, `::link` 1,322, `::face_send` 374, `::sync` 262, the rest 204 | `CoopEngine::drive_link` 2,403, `link_wait` 2,104, `place_link_session` 1,779, `accept_links` 1,472, `face_turn` 973, `LinkSupervisor::read_node` 912, `step_pump` 787, `Core::end_links` 692, `walk_lent_payload` 510, `read_control_in_place` 436 | its read and lease tasks are in the transport area (`src/transport/unicast/read.c`, `lease.c`) | 22,447 | 0 | shape: overlapping layers (`docs/c-abi-migration/arch-l0-driver.md` section 2: the life, the link and the face each kept); work: each face a session of its own (contract, `docs/size/steps/peer-proportion.md` section 6) | `docs/c-abi-migration/arch-l0-driver.md` 6b, `docs/size/steps/peer-rows.md` R2, R4, F5 |
| J7 the runtime: executor, timers, clock | `wz_runtime_coop::executor` 4,200 and its sub-owners 200, `::time` 411, `::const_layout` 395, `::runtime_impl` 202, `::timer` 107, the rest 181 | `Taking::take` 1,247, `RuntimeTables::runtime` 1,212, `ExecutorState::run_among` 1,209, `claim_among` 528, `drop_among` 341, `TaskStore::try_new` 303 | `src/runtime/background_executor.c` 3,160, `include/zenoh-pico/runtime/executor.h` 2,537, `src/runtime/executor.c` 1,073, the headers 320 | 5,696 | 7,090 | shape: over-generalization (a table of many cells whose open adds a cell a group, in a form whose read steps every group itself and spawns nothing) | **TD1 (landed)** |
| J8 kept values, link cells, critical sections | `wz_runtime_coop::kept` 4,091, `::cs` 3,675, `::link_cells` 2,371, `wz_session_core::byte_cells` 2,082, the rest 29 | `Shared::last_placed` 1,155, `CountKind::try_with_local` (the UDP port's reads) 1,012, `heap_link_buffers` 690, `CountKind::with_local` (the port's book) 537 | none (`z_malloc`, `free`) | 12,248 | 0 | work: the no-heap contract (the cells a session lends); shape: four types' drop paths (`docs/c-abi-migration/base-driver.md` S3, read as no copy to fold) | the client's lanes; T-LINK |
| J9 the links: UDP, TCP, the listeners, the dial, the endpoint text | `wz_runtime_coop::udp_link` 4,886, `::ip_stack` 4,782, `::link_storage` 3,949, `::stream_link` 3,088, `::locator_text` 2,516, `::dial` 961, `wz_runtime_posix::net` 5,621, `::stream` 1,676, sub-owners and the rest 1,357 | `IpLinks`' open 2,338, `IpUdpListener::accept` 1,575, `Dial::answer_on` 1,351, `StreamDriver::tx_slot_send` 1,347, `StreamDriver::recv_with` 1,262, `dial::dial_step` 1,150, `UdpDriver<PortPeer>::recv_with` 1,064, `dial::begin` 910, `LinkPlace::stream` 725, `StreamDriver::write_owed` 716 | `src/link/endpoint.c` 3,154, `tcp_posix.c` 1,562, `udp_posix.c` 1,497, `link.c` 1,468, `unicast/udp.c` 789, `unicast/tcp.c` 771, the configs, addresses and `network.c` 2,255 | 28,836 | 11,496 | work: `udp-listen`'s port (7,268), `tx-stream-owed`, `dial-in-flight`, `dial-address-reader` (switches); shape: the client's (`docs/c-abi-migration/base-driver.md` section 1) | T-LINK (`docs/size/win-budget/size.md` 9); `docs/c-abi-migration/base-driver.md` S2, S5, S6 |
| J10 the node clock | `wz_node_time` 2,115 | `ze_declare_advanced_publisher` 733, `NodeHlc::for_node_by` 711, `PicoSessionHandle::new` 510 | none | 2,115 | 0 | work: `advanced-node-clock` (a switch) | contract of the profile |
| J11 the platform's entropy, clock and waits | `wz_runtime_posix` 561, `wz_session_core::entropy` 39 | `IdleWait::wait` 363, `PosixWaits::wait_ready` 265 | (in J1's `system.c`) | 600 | 0 | same work | - |
| **total** | | | | **141,842** | **26,087** | | |

Three jobs carry 66,887 B, 58 % of the excess: the lock (J1, +23,753), the group's transmit (J2,
+25,794) and the links (J9, +17,340). J7 is under zenoh-pico's already (its background executor is the
larger), and TD1 takes most of what remains of it.

## 4. Steps of the driver area

Estimates are bytes of the twin's driver area. "Receive" is the instruction count a delivered
message costs on `pico-client-coop-nostd` (`docs/size/win-budget/ir-receive.md`): the owner's
ruling holds it, and a step that moves it up is not landed.

| step | job | change | estimate, B | receive | lane, state |
|---|---|---|---:|---|---|
| **TD1** | J7 | the runtime of every form whose read steps its faces and its groups itself (`not(wz_round)`) is `RuntimeForm::Taskless`, a build that joins groups too: since `docs/c-abi-migration/feat-mcast.md`'s F4 the read builds and steps each group's session in its row of the read slots' table (`GroupPump`), and no group is a task there; the cells the open added for groups (`RuntimeForm::Opening`), the walks of many cells and the store that takes memory while the open lasts are the round form's alone | -3,500 to -4,500 (`Taking::take`, `run_among`, `claim_among`, `drop_among`, `TaskStore::try_new::<false>`, most of `RuntimeTables::runtime`); language -100 to -300; two allocations of the open fewer (the added cells' table and its `Taking` box) | none: the read never passes over the runtime's cells in this form | this lane, **landed** (section 6) |
| TD2 | J4 | each question of the host's interfaces answered by a walk of `getifaddrs`' list where the system holds it, as the scout's question already is (`walk_multicast_interface_addresses`), the rule one function of the walked entries for the host's list and for a table alike; `InterfaceTable` stays the form a test or a caller that keeps rows reads, and the package build makes none | -1,500 to -2,500; language -300 to -800 (the rows' `String`s and the table's growth and drop); the allocations of a join's plan, one a row, gone | none: an open and a join only | this lane, **landed** (section 6.2); it takes the host's half of `lang-rt.md` L7 (names read as bytes), which `peer-rest-1128` carries on an older form of the file |
| TD3 | J3 | one plan a group: the group's join resolves its locator's keys and the link's default interface once (`Plan::resolve`, `with_link_default_iface`) and makes both sockets from that plan, where `bind_joined` and `bind_sender` each resolve their own | -1,500 to -3,000 | none: a join only | this lane, **landed** (section 6.3) |
| TD4 | J1 | the typed lock's take and release at the doors out of line: a door enters the session through one non-generic body that takes the session's lock and one that lets it go (`docs/c-abi-architecture.md` P7, one session lock at the façade), where 88 door bodies each inline the exchange and a release on each exit path; the engine's sites on the read keep their exchange in line (`docs/c-abi-migration/base-driver.md` section 2: the receive's 2,586 kept on purpose) | -6,000 to -10,000, read by line before it is promised: the owner view gives 25,311 B to `wz_host_sync` over 152 bodies and does not split them by site | none: no door is on the read; the read's sites are not touched | read by line (section 6.5): 505 sites, about 17,700 B; the step is `docs/c-abi-migration/arch-l4-facade.md`'s door entry, this lane's design in 6.5 |
| TD5 | J1 | the free thread record found by one word of the pool, not by a walk of its 64 records: the line read (section 6.4) found `start_reader`'s 2,371 bytes to be one copy, not one a body type, and 1,981 of them the walk of `take_record` unrolled over the pool's constant 64 records, an exchange each | -1,700 to -1,900 | none: once at the read's start | this lane, **landed** (section 6.4) |
| F4 (landed after the reading) | J2 | one shell for a group (`docs/c-abi-migration/feat-mcast.md` section 7) | driver share about -2,760 of its -8,000 to -15,000 | a group's: one sink fewer | `docs/c-abi-migration/feat-mcast.md` |
| F5 | J2 | `Core::join_group` built in place | driver share about -3,650 | none | `docs/c-abi-migration/feat-mcast.md` |
| F7 | J2 | the group's send through the links' writer | driver share about -4,370 | none | `docs/c-abi-migration/mcast-tx1.md` section 9 |
| F6, R2, R4, R5, R6 (`docs/size/steps/peer-proportion.md`, `docs/size/steps/peer-rows.md`) | J6, J9 | as their designs | driver shares about -3,500 together (section 7.3) | as their designs | their lanes |
| the client's (driver-diet, `docs/c-abi-migration/base-driver.md` 3, `docs/c-abi-migration/arch-l0-driver.md` 4) | J6, J9 | as their designs, on the bodies the twin shares | -2,600 to -3,900 | as their designs | their lanes |

**Expected.** The other lanes' driver shares (section 7.3, -14,445 at their mids) and the
client's (-3,268) and this note's TD1 to TD5 (-17,750) put the area at about 109,200 B, **4.18**
(3.81 to 4.55) against 26,087. What is left, and why:

- **The host profile's behaviours, 15,275 B**: contract of the profile (section 2); the
  zenoh-pico preset turns them off, which reads the area at about 93,900, 3.60.
- **The group's transmit stage that D2 keeps, and the rest of J2 after F4, F5 and F7, about
  12,000**: `docs/c-abi-migration/feat-mcast.md` section 4.1 rules a send that never blocks the session on a full
  socket (D2) contract; the stage's bytes beyond it are F7's, measured after it lands.
- **The read's lock sites and the threads, about 14,000 of J1 after TD4 and TD5**: contract with
  `threads` (the read beside the program's calls, each value's lock), `docs/size/steps/peer-rows.md` section 8.3.
- **The faces' sessions and the links, about 40,000 of J6, J8 and J9** after the lanes'
  steps: the per-face sessions (contract of the architecture), the no-heap cells (contract) and the
  link layer's form, which lane T-LINK owns and no lane has broken into body-level steps at the
  twin's scale. That is the largest remaining gap of the area, and the next reading this lane
  asks for is T-LINK's at the twin's scale (the UDP port, the listeners, the dial with
  `dial-in-flight` on).

## 5. The steps' order

TD1 first: one function of the engine's runtime form, no file another open lane holds a change
of, and the step `docs/c-abi-migration/feat-mcast.md` section 7 left unclaimed ("the executor's bodies row D lists
are not what this step takes out"). TD2 next, then TD3 over its walks; TD4 with
`docs/c-abi-migration/arch-l4-facade.md`'s F4 to F10, as the doors' entry into L3 is the body the lock's take moves
into; TD5 after a line reading of `start_reader`.

## 6. TD1 and TD2, as landed

### 6.1 TD1

`RuntimeTables::form` (`crates/wz-capi-coop/src/engine.rs`) chose `RuntimeForm::Opening` for
every build with `group`, the read form included. In that form the read builds a group's session
in its row of the read slots' table (`GroupFace::join` and `GroupPump::new` of
`crates/wz-capi-coop/src/engine/group.rs`, both `not(wz_round)`), reads only the runtime's clock
(`GroupPump`'s `runtime.clock()`) and spawns nothing; `Core::run_tasks` is the round form's.
So the twin linked the opening table (`ExecutorState::opening_in`, `Taking`, the walks of many
cells) for a table nothing is placed in, and its open allocated the added cells' table.

- The form is `Taskless` wherever the read steps its faces (`not(wz_round)`), with or without
  groups; `Opening` stays the round form's with groups, `Reserved` and `ForOne` its forms
  without.
- The seal of the opening table after the open (`core.local.runtime().seal()`) is the round
  form's: a table of no cell has nothing to seal.
- A config past the build's `MAX_TASKS` groups is refused as before (`Core::join_groups`): the
  arena's plan holds a set of tables and a receive buffer for at most that many
  (`crate::arena`'s `least(groups, caps::MAX_TASKS)`), whatever the runtime's form.

Tests (`crates/wz-capi-coop/src/tests/direct_runtime.rs`, now compiled in every read form,
`not(wz_round)`):

- `a_session_that_joins_groups_whose_read_steps_them_opens_a_runtime_of_no_cell` (`group`): the
  form for any count of groups is `Taskless`, and the runtime the tables of a config that names
  two groups are for refuses a spawn, counted, and runs nothing. Red if `form` returns `Opening`
  for the read form again (the line `if cfg!(not(wz_round))` moved below the `group` arm).
- The two tests of the file before it now run in `group` builds too, so a listening build with
  groups is held to a runtime of no cell as well.

### 6.2 TD2

`crates/wz-runtime-posix/src/interfaces.rs`: the three questions a group's sockets ask
(`unicast_addresses_of_multicast_interfaces`, `unicast_addresses_of_interface`,
`interface_indices_of_address`) read `InterfaceTable::read`, which copied every entry of the
host's list into a row with an owned `String` name and asked each interface's index of the
system, and then answered from the rows. Each is now a walk of the host's list where it lies
(`HostList`, as `walk_multicast_interface_addresses` already was), and each rule is one function
of the walked entries (`*_in`), which `InterfaceTable`'s methods call over its rows' entries, so
the rule a table made for a test is held to is the host's. An entry of the host's list asks its
index of the system only when a question reads it (`Entry::interface_index`), for an entry that
holds the address asked; a name is compared as the bytes the system wrote.

Tests: the table tests of the file (`a_link_reads_every_unicast_address_of_the_multicast_interfaces`,
`a_named_interface_answers_with_its_addresses_or_why_not`,
`an_address_selects_the_index_of_every_interface_that_holds_it`) now hold the shared rule
functions; `the_hosts_list_answers_each_question_as_its_table_does` holds each question's walk
of the host's list to the table read from it (red if a walk reads an entry otherwise than the
table, or asks the index of another entry than the one that holds the address).

The three rule functions first took `entries: impl Iterator<Item = Entry<'_>>`, an anonymous
lifetime in an argument's `impl Trait`, which the pinned compiler refuses (E0658,
`anonymous_lifetime_in_impl_trait`); each now names it (`fn ..<'a>(entries: impl Iterator<Item =
Entry<'a>>, ..)`). The verification of section 8 did not see it: `interfaces`, `multicast` and
`scouting` are compiled only with `host-multicast` (`crates/wz-runtime-posix/src/lib.rs`), not a
default of the crate, and the commands named no feature, so they built neither module and their
filters ran no test. The package library (`pico-api-coop-nostd`) was the first build to compile
them; the commands of section 8 now name the feature, as the non-default tests gate's row
`wz-runtime-posix|hook|host-multicast|` does.

### 6.3 TD3

`crates/wz-runtime-posix/src/multicast.rs`: a group's join (`join` of `crates/wz-capi-coop/src/host_group.rs`)
made its joined socket by `bind_joined` and its sender by `bind_sender`, and each resolved the
locator's keys (`Plan::resolve`), the hop limit, the link's `multicast-link-requires-iface` rule
and the link's default interface (`with_link_default_iface`, a walk of the host's interfaces since
TD2) for itself; the sender's `#bind=` was read only after the group was joined. Now:

- `Plan::for_link` is the link's rule and default interface, one function both forms of a link
  socket call.
- `LinkPlan::resolve` is everything a link's two sockets are made by, resolved once before either
  exists: the plan of the keys with the link's interface, the hop limit and the address the sender
  binds (`egress_local_addr`), so every refusal a key gives (`#iface=`, `#join=`, `#bind=`,
  `#ttl=`, the rule) comes before any membership.
- `bind_link` makes the joined socket (`joined_on`) and the sender (`sent_from`, the half of
  `bind_sender` after its plan) from that one plan, the sender aimed at the joined socket's port
  when the link named port 0; `host_group::join` calls it and marks the sender with `#dscp=` as
  before. Both sockets stand on the same interface whatever the host's table says between the two,
  which two readings did not promise.
- `bind_joined` and `bind_sender` stay the public forms of one socket (the scouting forms and
  their tests); the twin no longer instantiates them.

Tests (`multicast.rs`):

- `a_links_plan_holds_its_interface_hops_and_sender_address`: red if the link plan reads the
  sender's address otherwise than from the plan both sockets are made by (the line
  `let local = plan.egress_local_addr(cfg.bind, cfg.iface)?;` of `LinkPlan::resolve`).
- `a_links_refusals_come_before_either_socket`: the rule, a `#join=` and a `#bind=` of the other
  family and a hop limit past a byte, each refused by `LinkPlan::resolve` and by `bind_link` as a
  plan error; red if `bind_link` makes its joined socket before it resolves the sender's address
  (on a host that cannot join on the loopback the `#bind=` case then answers the membership's
  error).
- `a_links_sender_is_made_from_the_links_plan`: bound to the address the plan filled, leaving by
  it, loopback and hop limit applied, aimed at the group on the port handed; red if `sent_from`
  reads a key of its own.
- `a_link_to_an_address_that_is_no_group_is_refused_by_the_kernel` now holds `bind_link` to the
  same membership error as `bind_joined`.

Expected on the twin: one `Plan::resolve` (2,084 B in all areas on the section 1 reading) and one
reading of the default interface instead of two, `bind_joined` (2,606) and `bind_sender` (1,975)
replaced by `bind_link` and `sent_from`: -1,500 to -3,000 in the driver area, as section 4 said.
The port-0 branch moved from `host_group::join` unchanged; no test joins a group (the host may
have no multicast route), so it is held by the group tests that run on Layer M.

### 6.4 TD5: the premise read by line, and the step it turned into

Section 4 read `start_reader`'s 2,206 driver bytes as the read task's body moved into the thread
record once a `start_reader` copy. The line read refutes that: the twin's library (the cost
gate's `pico-api-coop-nostd` build of integration l, `objdump -d -l` of
`libwz_capi_pico.so`) has one `start_reader` (2,371 bytes in all areas), and 1,331 of them are
`core/src/slice/iter/macros.rs` and 650 `core/src/sync/atomic.rs`: `take_record`'s
`pool.iter().find(..compare_exchange..)` over `PROCESS.records`, whose length is the constant
`THREADS` (64), unrolled into 64 exchanges at the one place a spawn is compiled. The move of the
body is a few dozen bytes; `run_body` is the read task's own work inlined (its 1,117 driver bytes
are the faces' read), not a wrapper.

So TD5 is the pool's form (`crates/wz-host-sync/src/lib.rs`):

- `ThreadPool` is the records and one word, `taken`, bit `i` set from the take of `records[i]`
  until its last end lets go. `take_record` reads the lowest clear bit and sets it by one
  exchange of the word (a retry only when another take moved the word), and reads no record but
  the one it takes.
- A record's `holders` still says which ends hold it (the handle, the thread); the last
  `let_go` clears the record's bit, through the pool's word and the record's index that the take
  wrote, as it writes the body and its run. The allocator's occupancy and the record's ends are
  two facts of two layers, as a block's count and its allocator's map are.
- The process's words keep the section, the pool's word and the first record in the head's 128
  bytes (asserted), and assert that `THREADS` records have a bit each.

Tests: `a_take_answers_the_lowest_free_record_and_the_last_end_gives_it_back` (a pool of three:
the lowest free record is taken, both ends hold it, a bit stays set while one end holds the
record, a full pool refuses, the record given back is taken again; red if `let_go` clears the
bit before its last end, or never, or if `take_record` ignores the word);
`a_full_pool_refuses_a_thread_and_its_records_come_back` now counts free records by the word, so
it holds the give-back of a joined and of a detached thread through it;
`the_process_section_lies_on_the_page_of_the_first_thread_record` reads the first record in the
pool.

Expected on the twin: `start_reader` from 2,371 to about 450 bytes (the walk's 1,981 for a loop of
some 60), -1,700 to -1,900 in the driver area; no receive instruction moves (a spawn is once a
read task). A spawn reads one word instead of up to 64, which matters only to a process that
starts many threads.

### 6.5 TD4 read by line

The same `objdump -d -l` read of the twin's library, every instruction placed by its source line:
`wz-host-sync`'s lines hold 17,679 bytes, of which 16,537 are four lines of `RawLock`: the
take's `try_lock` exchange and its branch to `lock_contended` (`lib.rs` 177 and 178, 6,306 bytes)
and the release's swap and its branch to `wake_waiter` (238 and 239, 9,480). They lie in 128
functions at 231 take sites and 274 release sites (a release on each exit path), about 35 bytes a
site. By the function they are inlined in:

| holder | take sites | release sites | functions |
|---|---:|---:|---:|
| the doors of `wz_capi_pico` | 68 | 74 | 40 |
| the engine's `CoopEngine` bodies (the doors' entries and the read's) | 64 | 88 | 29 |
| the extension planes (`wz_ext_*`) | 28 | 26 | 11 |
| the engine's other bodies | 25 | 23 | 17 |
| the `extern "C"` doors | 18 | 26 | 15 |
| `wz_capi_port` | 18 | 20 | 5 |
| the read task (`run_body`) | 0 | 8 | 1 |
| the rest (drops, the condition variable, the critical section) | 10 | 9 | 10 |

A call to an out-of-line take or release is about 8 bytes at its site against about 35 inline,
so the doors', the extensions' and `wz_capi_port`'s 278 sites hold about 7,500 bytes of the step;
the engine's 200 sites hold about 7,000 more, of which only the read's sites must stay in line (`docs/c-abi-migration/base-driver.md`
section 2). The design (`docs/c-abi-migration/arch-l4-facade.md` P7, one session lock at the façade): `RawLock` gains
`lock_outlined` and `unlock_outlined`, each `#[inline(never)]` and non-generic, and the typed
lock a guard form whose take and drop call them; a door enters the session through the façade's
one entry, which takes that form, and the read keeps `lock` and `unlock` in line. Estimate -6,000
to -9,000 in the driver area; receive instructions unchanged (no read site moves); a door's call
about 4 instructions more (a call and its return each way). What main measures before it lands:
the receive count of `ir-receive.md` (must not move), the put's count on `pico-client-coop-nostd`
(the price, to state), and the explain report's `wz_host_sync` owner line of the twin (21,816 B
on the integration l reading), read again after the façade's entry is the doors' one path, since
the sites move with `docs/c-abi-migration/arch-l4-facade.md`'s F4 to F10.

Read again on 2026-12-06 (the C API's cooperative build, no-std): every take and release of
`RawLock` is a call of its one body already (289 takes, 332 releases), so TD4's out-of-line form
is in place and the read's sites are calls too. Merging the holds a body takes more than once (136
takes past the first, in 54 bodies, about 2.7 KB at most) is not a step: most are different locks,
and the rest let the session go so a program's callback runs with no lock held, as zenoh-pico's
do. Nor is the system job's remainder: the atomic words (`runtime_cell`, `portable_atomic`,
`core::sync`) are counted to their own owners where zenoh-pico's are counted in their callers'
files, and the futex wait and sleep are libc's on zenoh-pico's side, which is the owner's ruling
on what each side counts, not code to take out.

## 7. The peer and twin designs' estimates by area

### 7.1 How a step is split

A design names the bodies its step changes. Each such body's bytes are read in every area of the
explain report (section 1), and the step's estimate is split in the proportion its named bodies
hold in each area; a step the ledger's rules place in one area whole (a codec step, a language
step, a door step) is that area's. The shares used:

| step | named bodies (all areas, B) | share by area |
|---|---|---|
| on-use storage over `runtime-plan` | `docs/size/steps/peer-proportion.md` G2's owners (18,723) | sessions 78 %, language 17 %, driver 5 % |
| W1 `accept-cookie` off | the feature's per-feature row (11,180) | transport 41 %, sessions 33 %, codec 18 %, driver 5 %, language 3 % |
| W2 `link-admission` off | the feature's per-feature row (4,828) | transport 66 %, sessions 23 %, driver 7 %, language 4 % |
| W6, R6 the held operations | `HeldOperation`'s 25 bodies (22,905) | sessions 80 %, language 7 %, doors 5 %, driver 5 %, transport 3 % |
| F1 | the executor's bodies and `RuntimeTables::runtime` | driver 94 %, sessions 6 % |
| F4 (peer) the accepting turn | `Turn::run` (1,336) | transport |
| F5 (peer), R2 | `face_turn` (6,950) | sessions 70 %, driver 14 %, language 11 %, transport 5 % |
| R1 | `fragment_in_place` (2,962) | transport 67 %, sessions 24 %, driver 9 % |
| R3, F3 (peer-proportion) | `RegistryOf<ManyHolders>::new`, `lend_set`, `pool_rows` (7,780) | sessions 77 to 80 %, language 20 to 23 % |
| R4 | `place_link_session` (4,811) | sessions 45 %, driver 37 %, transport 17 %, language 1 % |
| R5 | `TellGroups`, `publish_to_groups_on`, `put_plain_groups_leg`, `read_groups`, `step_groups`, `step_group` (10,618) | sessions 74 %, language 9 %, driver 6 %, doors 5 %, transport 4 %, codec 2 % |
| R7 | `write_wire` (9,260) | transport 54 %, codec 43 %, sessions 2 %, driver 1 % |
| F6 (peer-proportion) | `UdpDriver<PortPeer<..>>`'s 33 bodies (3,699) | driver 82 %, sessions 12 %, language 6 % |
| `docs/c-abi-migration/feat-mcast.md` F2b | the codec's heap encoders | codec |
| `docs/c-abi-migration/feat-mcast.md` F3 | the sink chain (the design's own words: sessions, transport) | sessions 67 %, transport 33 % |
| `docs/c-abi-migration/feat-mcast.md` F4 | the MCU loop's bodies and `GroupPump::step` (24,589) | sessions 47 %, driver 24 %, transport 19 %, codec 7 %, language 2 %, doors 1 % |
| `docs/c-abi-migration/feat-mcast.md` F5 | `Core::join_group` (18,325) | sessions 51 %, driver 43 %, language 3 %, doors 2 %, transport 1 % |
| `docs/c-abi-migration/feat-mcast.md` F7 | the stage's 54 bodies and the framer's 21 (44,827) | driver 38 %, transport 37 %, codec 12 %, sessions 8 %, language 5 % |
| `docs/c-abi-migration/feat-mcast.md` F8b | the stage's containers | language |
| `codec-scale.md` 6, `lang-rt.md` 6, `docs/c-abi-migration/arch-l4-facade.md` 4 | their areas | codec; language; doors |

A step's split is the share its named bodies hold today, not a reading of the step built: a step
that moves code between areas (an inlined helper going out of line) moves the split with it. Each
split is read again on the explain report after the step lands.

### 7.2 `pico-peer-coop`: `docs/size/steps/peer-rows.md` 8.2's steps by area

The steps counted, each at its range and mid, split by area (B):

| step | estimate (mid) | sessions | doors | transport | driver | keyexpr | codec | language |
|---|---|---:|---:|---:|---:|---:|---:|---:|
| on-use storage over runtime-plan (heap-native N3c) | 12,000 to 16,000 (14,000) | 10,920 |  |  | 700 |  |  | 2,380 |
| W1 accept-cookie off | 7,000 to 9,000 (8,000) | 2,640 |  | 3,280 | 400 |  | 1,440 | 240 |
| W6 face-send-places off | 3,000 to 5,000 (4,000) | 3,200 | 200 | 120 | 200 |  |  | 280 |
| F1 (landed) | 2,500 to 2,700 (2,650) | 159 |  |  | 2,491 |  |  |  |
| F4 accepting turn (landed) | 1,500 to 2,500 (2,000) |  |  | 2,000 |  |  |  |  |
| W2 link-admission off | 1,500 to 2,300 (1,900) | 437 |  | 1,254 | 133 |  |  | 76 |
| F5 read of many faces | 0 to 3,000 (1,500) | 1,050 |  | 75 | 210 |  |  | 165 |
| R1 | 800 to 1,500 (1,150) | 276 |  | 770 | 104 |  |  |  |
| R2 | 500 to 1,500 (1,000) | 700 |  | 50 | 140 |  |  | 110 |
| R3 | 3,000 to 6,000 (4,500) | 3,600 |  |  |  |  |  | 900 |
| R4 | 1,500 to 3,500 (2,500) | 1,125 |  | 425 | 925 |  |  | 25 |

| area | wz today | zenoh-pico | ratio today | steps, mid | wz after | ratio after |
|---|---:|---:|---:|---:|---:|---:|
| sessions | 99,761 | 30,392 | 3.282 | 24,107 | 75,654 | 2.489 |
| doors | 48,736 | 19,616 | 2.485 | 200 | 48,536 | 2.474 |
| transport | 29,584 | 16,863 | 1.754 | 7,974 | 21,610 | 1.282 |
| driver | 50,060 | 16,560 | 3.023 | 5,303 | 44,757 | 2.703 |
| keyexpr | 8,147 | 13,490 | 0.604 | 0 | 8,147 | 0.604 |
| codec | 35,504 | 35,547 | 0.999 | 1,440 | 34,064 | 0.958 |
| language | 36,126 | 46,674 | 0.774 | 4,176 | 31,950 | 0.685 |
| **total** | **307,918** | **179,142** | **1.719** | **43,200** | **264,718** | **1.478** (1.423 to 1.533) |

The whole is the closure table's 1.478 to the third decimal: the split moves no byte. Read by
area, the steps leave the peer's sessions at 2.49, its doors at 2.47 (no counted step is a door
step: the peer's doors are the client's, `docs/c-abi-migration/arch-l4-facade.md` and `docs/c-abi-migration/base-doors.md`), its driver
at 2.70 and its transport at 1.28. TD2 (section 4) adds -1,500 to -2,500 to the peer's driver and
-300 to -800 to its language (the scout's interface questions), which reads the case at 1.463
and its driver at 2.58.

### 7.3 `pico-api-coop-nostd`: the counted steps by area

The steps the closure table counts for the twin (`docs/size/steps/peer-rows.md` 8.2's three groups, and
`codec-scale.md` 6, `lang-rt.md` 6 and `docs/c-abi-migration/arch-l4-facade.md` 4), with `docs/c-abi-migration/feat-mcast.md`'s F4 at its
section 7 range (-8,000 to -15,000), which section 7 of that note puts under its section 3 range
because the latter counted F5's open and the executor's bodies:

| step | estimate (mid) | sessions | doors | transport | driver | keyexpr | codec | language |
|---|---|---:|---:|---:|---:|---:|---:|---:|
| pp F3 the plan lend | 4,000 to 7,000 (5,500) | 4,235 |  |  |  |  |  | 1,265 |
| pp F4 accepting turn (landed) | 1,500 to 2,500 (2,000) |  |  | 2,000 |  |  |  |  |
| pp F6 one UDP driver (landed) | 1,500 to 2,500 (2,000) | 240 |  |  | 1,640 |  |  | 120 |
| R6 held set as data | 4,500 to 6,000 (5,250) | 4,198 | 263 | 158 | 263 |  |  | 368 |
| mcast F2b | 2,500 to 5,000 (3,750) |  |  |  |  |  | 3,750 |  |
| mcast F3 | 3,000 to 6,000 (4,500) | 3,015 |  | 1,485 |  |  |  |  |
| mcast F4 (landed; section 7 range) | 8,000 to 15,000 (11,500) | 5,405 | 115 | 2,185 | 2,760 |  | 805 | 230 |
| mcast F5 | 5,000 to 12,000 (8,500) | 4,335 | 170 | 85 | 3,655 |  |  | 255 |
| mcast F7 | 8,000 to 15,000 (11,500) | 920 |  | 4,255 | 4,370 |  | 1,380 | 575 |
| mcast F8b | 1,500 to 2,500 (2,000) |  |  |  |  |  |  | 2,000 |
| R1 | 500 to 1,200 (850) | 204 |  | 569 | 77 |  |  |  |
| R2 | 500 to 1,500 (1,000) | 700 |  | 50 | 140 |  |  | 110 |
| R3 | 5,000 to 10,000 (7,500) | 6,000 |  |  |  |  |  | 1,500 |
| R4 | 2,000 to 4,000 (3,000) | 1,350 |  | 510 | 1,110 |  |  | 30 |
| R5 | 4,000 to 8,000 (6,000) | 4,440 | 300 | 240 | 360 |  | 120 | 540 |
| R7 | 5,000 to 9,000 (7,000) | 140 |  | 3,780 | 70 |  | 3,010 |  |
| codec-scale 6 | 27,000 to 40,000 (33,525) |  |  |  |  |  | 33,525 |  |
| lang-rt 6 | 13,600 to 19,500 (16,550) |  |  |  |  |  |  | 16,550 |
| arch-l4-facade 4 | 5,750 to 11,500 (8,625) |  | 8,625 |  |  |  |  |  |

| area | wz today | zenoh-pico | ratio today | steps, mid | wz after | ratio after |
|---|---:|---:|---:|---:|---:|---:|
| sessions | 298,980 | 55,128 | 5.423 | 35,182 | 263,798 | 4.785 |
| doors | 180,147 | 61,195 | 2.944 | 9,473 | 170,674 | 2.789 |
| transport | 64,341 | 27,246 | 2.361 | 15,317 | 49,024 | 1.799 |
| driver | 144,627 | 26,087 | 5.544 | 14,445 | 130,182 | 4.990 |
| keyexpr | 9,253 | 14,439 | 0.641 | 0 | 9,253 | 0.641 |
| codec | 71,938 | 36,707 | 1.960 | 42,590 | 29,348 | 0.800 |
| language | 72,672 | 59,485 | 1.222 | 23,543 | 49,129 | 0.826 |
| **total** | **841,958** | **280,287** | **3.004** | **140,550** | **701,408** | **2.502** (2.368 to 2.637) |

The closure table reads 2.472 for the same steps; the difference, +0.030, is F4's range read
from `docs/c-abi-migration/feat-mcast.md` section 7 rather than section 3 (8,500 B at the mids). With this note's
driver steps and the client's driver steps on the twin's shared bodies (section 4: -16,103 to
-25,933 driver, -400 to -1,100 language), the twin reads **2.425** (2.272 to 2.578), its driver
**4.18**.

By area after every counted step: codec 0.80 and language 0.83 win; keyexpr is held (0.64);
transport 1.80, doors 2.79, driver 4.18 and sessions 4.79 stay above 1. The sessions area is the
largest remaining gap of the twin in bytes (263,798 against 55,128): the feature planes' contract
and form, which `docs/c-abi-migration/feat-query.md`, `docs/c-abi-migration/feat-adv.md` and `docs/c-abi-migration/feat-conn-scout.md` price whole and this
note does not split (their steps are not among those the closure table counts); the next split
this table asks for is theirs.

## 8. Verification (the main session's)

This lane built and ran nothing. For TD1:

- `cargo test -p wz-capi-coop direct_runtime` in a build with `group` and without `threads`
  (the read form), and in the default build: the file's three tests (two without `group`);
  the group tests (`tests::group`, `group` with `app-transport` and `threads`), which open
  groups on the read form's runtime, unchanged, `a_group_past_the_task_cells_is_refused_for_want_of_a_task`
  among them;
- clippy of `wz-capi-coop` with `group` and without, and with `threads` (the round form keeps
  `Opening` and its seal);
- the explain report of `pico-api-coop-nostd` before and after: the driver row and the
  `wz_runtime_coop::executor` owner line (4,200 on this reading); the step is read again if the
  area does not fall by at least 3,000;
- the per-feature report again, so the sections 2 and 7 figures are read from main's tree.

For TD2: `cargo test -p wz-runtime-posix --features host-multicast interfaces` (the unix tests
read the host's own list), clippy of `wz-runtime-posix` with `host-multicast` (and with
`host-multicast,scout-group-socket`), and the explain report's `wz_runtime_posix::interfaces` owner line
(4,518 on this reading) in `pico-api-coop-nostd` and `pico-peer-coop`.

For TD3: `cargo test -p wz-runtime-posix --features host-multicast multicast` (the three new tests and the no-group test run
on any host; none joins a group), `cargo test -p wz-capi-coop host_group` with `group-host`, clippy of
both crates (`wz-runtime-posix` with `host-multicast`); the explain report's `bind_joined`, `bind_sender` and `Plan::resolve` bodies (gone
from the twin) and `bind_link`'s, against -1,500 at least in the driver area.

For TL2: `cargo test -p wz-runtime-coop --features alloc,session-unicast link_cells`, the same for
`link_storage` and `sync`, and once more with `session-unicast-accept` added (the pooled
`LinkRx`): the crate's defaults compile none of the three modules, `cargo test -p wz-capi-coop` in the default build and with `threads`
(every open now lends to an `OnLent` kind; `redial_heap`, `redial_wait` and `dial_in_flight`
are the wrapped stacks), clippy of both crates, and the explain report's driver area of
`pico-api-coop-nostd` (the bodies section 9.3 names for TL2).

For TD5: `cargo test -p wz-host-sync` (the pool's tests run real threads), clippy of
`wz-host-sync` on unix and on the Windows target the lanes build it for; the explain report's
`start_reader` body (2,206 B in the driver area), against -1,500 at least.

## 9. The faces' sessions, links and cells at the twin's scale (J6, J8, J9)

Section 4 left about 40,000 bytes of J6, J8 and J9 after the counted steps with no body-level
design: the per-face sessions, the no-heap cells and the link layer's form, which lane T-LINK owns
(`docs/size/win-budget/size.md` section 9) and designed at the client's scale. This section reads them
at the twin's.

### 9.1 Reading

The explain report of `pico-api-coop-nostd` made at 12:12 on 2026-11-28 in the checkout of
integration l (`4ce2cad823`, the vb-16 cost gate's target), a tree with T-LINK's closed set
(`ip_link`, steps 1 to 3 of `size.md` 9.2) and `docs/c-abi-migration/feat-mcast.md`'s F4: driver 135,190 against
26,087. The three jobs by owner line: J6 24,555, J8 13,385, J9 29,947, together 67,887 against
zenoh-pico's 11,496 (its link files; its read and lease tasks, `unicast/read.c` 1,010 and
`unicast/lease.c` 626, lie in its transport area).

zenoh-pico's per-face cost is one value each: the transport holds its link by one pointer and one
pair of buffers for all its peers (`vendor/zenoh-pico/include/zenoh-pico/transport/transport.h`
@ `_z_link_t *_link;`, @ `_z_wbuf_t _wbuf;`), a peer's row holds its socket by value (same file
@ `_z_sys_net_socket_t _socket;`), and a link is opened from its locator read once
(`vendor/zenoh-pico/src/link/link.c` @
`z_result_t _z_open_link(_z_link_t *zl, const _z_string_t *locator, const _z_config_t *session_cfg) {`)
into that value through its record of functions (`vendor/zenoh-pico/include/zenoh-pico/link/link.h`
@ `_z_f_link_open _open_f;`). Nothing counts a link: it lives as long as the value holding it.

### 9.2 What the twin holds a face's link as, body by body

Bodies are their driver bytes, grouped by the owner holding most of their lines.

| what | bodies, driver B | form or work |
|---|---|---|
| the link in a counted cell, and the handles on it | `CoopEngine::place_link_session` 2,334 (the cell's claim, the variant written, the handles of the pump, the session's sink, the face's wait and the gates cloned out of it); `link_cells` owner 2,963 in 62 bodies (`head_in` 148, `heap_head` 56, `hold` and `let_go` for two count kinds, `OneFace` and `Atomic`, 212); the drops of `IpDial` and the cells' heads | **form**: `OneFace`'s own statement (`crates/wz-runtime-coop/src/link_cells.rs` @ `pub enum OneFace {}`) is that every handle on such a cell lies in the one value a face keeps its link's parts in (`FaceHeld`), reached by one thread at a time: a count whose every holder lies in one owner is that owner's field |
| two sources for every cell and buffer | `CountKind::Cells`, `Buffers`, `Ports` are `Option`s (a table the session lent, or the heap while it lent none), `RxBuffer` and `TxBuffer` are `Owned` or `Lent` (`crates/wz-runtime-coop/src/link_storage.rs` @ `pub enum RxBuffer<F: CellFlag = Cell<bool>> {`), matched at each access: `own_link_buffers` 321, `TxLender::acquire` 389, the stream's `tx_slot_send` 1,320 and the datagram's 423, `tx_slot_abort` 214 and 115, `copied_send` 188, `IpLink::waits_for_buffer` 438, `byte_cells` owner 3,402 | **form**: the storage moment is a preset axis (`docs/size/steps/heap-native.md` section 9, the owner's ruling of 2026-11-27), so each build has one source and carries the other's arm |
| the open of a link | `CoopEngine::open_links` 2,915, `IpLinks::begin_initiator` 2,407, `Dial::answer_on` 1,222, `dial::begin` 910, `dial_step` 1,150, `IpListener::accept` 847, `LinkPlace::tcp` 634, the locator text (`socket_addr_v6` 512, `ipv6_groups` 470, `socket_addr_v4` 313, the numbers and ports 211) | **form** in most part against zenoh-pico's `endpoint.c` 3,154, `link.c` 1,468 and the configs and addresses 2,048; **work** of `dial-in-flight` and `dial-address-reader` (switches) inside it |
| each face's session behind locks of its own | the session's actions over critical sections (`cs` owner 3,337: `read_control_in_place` 455, `SessionActionsBinding`'s 439, the actions' smaller bodies 400), `kept` owner 3,654 (`Shared::last_placed` of the engine 629, of the runtime 204; `RuntimeTables::runtime` 1,212 is TD1's) | **form**: the kernel and the link state of a face's session each lie behind a shared handle locked on its own (`docs/size/steps/peer-rows.md` section 2.1), inside a face the read holds whole |
| the faces' turn | `drive_link` 2,382, `link_wait` 2,244, `accept_links` 1,654, `face_turn` 884, `step_pump` 859, `end_links` 679, `wait_for_slots` 472, `send_leg_alone` 462 | designed: `docs/c-abi-migration/arch-l0-driver.md` 6b, `docs/size/steps/peer-rows.md` R2, R4, R8; not this section's |
| the links' own I/O | the stream's `recv_with` 1,262, `write_owed` 685, `wait_for_room` 494; the datagram's receive 1,265; the `udp/` port: `IpUdpListener::accept` 2,043, the port's reads 1,002 and book 538, `PortPeer`'s drop 315 | **work**, and in the port's case the `udp-listen` switch (section 10) |

### 9.3 The structure

Four steps, each a change of what a face holds and none of what a face does. Estimates are the
twin's driver area; each is read on the explain report after it lands.

| step | change | bodies it takes | estimate, B | receive |
|---|---|---|---:|---|
| **TL1** one link value a face, held by its row | where the build closes its link set (`ClosedSet`, the direct read), the face's row in the read slots' table holds its `IpLink` by value, written in place by the variant's maker as `ip_link` writes it into a cell now; the pump, the session's sends, the face's wait and the supervisor reach it as a borrow of the row for the turn they run in (the session's actions take the link as a parameter of the call, `TxRoute` and `SessionLinkActions` keyed on the link's type as `size.md` 9.6 keyed them on the sink, not holding a handle). `ClosedLink`, the closed set's `heap_link` claim and its two refusals, the `OneFace` count kind and its `hold` and `let_go` go; the open set (`OpenSet`, the round form and the stacks a program extends) keeps its counted cells | `place_link_session`'s claim and clones, `link_cells`' `OneFace` half, the cell's offset sum at each call on the link (`link_cells::value_at`), the handles' drops | -2,500 to -4,500 | lower: each call on the link loses the cell's load and offset |
| **TL2** a cell's source is the preset's type | `CountKind::Cells`, `Buffers` and `Ports` name the preset's source, not an `Option` of a table and the heap; `RxBuffer` and `TxBuffer` are the source's buffer, not a sum of both; the axis (`table-memory`, proposed in `docs/c-abi-migration/contract-switches.md` section 1; `docs/size/steps/heap-native.md` section 9) decides it once a build. Which arm each preset keeps is the axis owner's: a package build (`at-open`) its lent tables, the zenoh-pico preset (`on-use`) what `docs/size/steps/heap-native.md` lays for it | `own_link_buffers`, `heap_link_buffers`, the `Owned` arms of every buffer access, `TxLender::acquire`'s refusal of a table not lent, `heap_head` or `head_in` (one of the two a preset) | -1,500 to -3,000 | lower: one arm a buffer access |
| **TL3** a link opened from its plan, once | the endpoint read once into T-OPEN's `LinkPlan` (`size.md` section 8, lane T-LINK's dependency): the kind, the address or the host text, the keys, a `Copy` value; `IpLink::open_in(row, plan)` makes the variant in the row (TL1) as zenoh-pico's `_z_open_link` fills its `_z_link_t`; `open_links`, `begin_initiator` and `Dial::answer_on` read the plan, not the locator text, and the listener's accept writes the accepted variant in its row the same way | the locator text read in each of the three, `LinkPlace::tcp`'s second placing, the dial's endpoint copies (`docs/c-abi-migration/arch-l0-driver.md` 6b-3 is the life's half) | -1,500 to -3,000 | none: an open only |
| **TL4** a face's session as fields of its row | the session kernel and the link state of a face, each behind a shared handle locked on its own (`R::Shared`, a critical section's lock where `threads` is on), are fields of the face's row where the read holds the row whole (`FaceHeld`), as TL1 makes the link one; `docs/size/steps/peer-rows.md` section 5.5's row data is the end of the same road, and this step its locks' half | the critical sections inside the session's actions (`cs` owner's share in them), the handles' counts and drops (`kept`), the clones at the session's placing | -800 to -1,500 here, more in sessions | lower: no lock a call inside a face the read holds |

TL1 first (TL2 and TL4 are its pattern applied to the buffers and the session; TL3 writes into the
place TL1 makes). Together -6,300 to -12,000 (mid about -9,150). With the steps of section 4 and
the switches of section 10 off in the zenoh-pico preset (the driver bytes of `udp-listen`,
`tx-stream-owed`, `dial-in-flight`, `dial-address-reader`, `link-admission` and
`accept-cookie`, 11,459 together), J6, J8 and J9 of the preset read about 37,000 to 44,000
(the section 4 shares in these jobs, about 6,000 to 7,500, part of them in the reading's tree
already, so the upper end) against zenoh-pico's 11,496 and its 1,636 of read and lease: still
about 2.8 to 3.4 times. What remains
past these steps is the faces' turn (designed, `docs/c-abi-migration/arch-l0-driver.md`, `docs/size/steps/peer-rows.md`) and the
session a face is (contract of the architecture, `docs/size/steps/peer-proportion.md` section 6); this section
names no further step there.

### 9.4 What each step must hold

- TL1: the closed set's tests of `ip_stack` (`closed_links_are_read_as_the_stacks_one_type`,
  `a_closed_link_in_a_lent_cell_gives_it_back_whole`) rewritten over a row: a variant written in
  its row is read and sent through as itself, and a row given back drops its variant once; the open
  set's tests unchanged. Red if a face reads a link another row holds, or a dropped row's link is
  read again.
- TL2: a build of each storage moment links no body of the other's source (a cost-gate row: the
  `Owned` arm's bodies absent from the package twin, the lent arm's from a preset that lays none);
  the buffer tests of `link_storage` per moment.
- TL3: an endpoint whose text is refused is refused by the plan before any socket (as TD3 holds a
  group's keys); the dial and accept tests of `faces` and `ip_stack` over plans.
- TL4: the direct engine's tests with `threads` (the read and the doors on two threads), since the
  row's hold replaces the session's own locks there.

### 9.5 The steps read against the code

Read by line on `twin-areas-1128` before any of them was written.

**TL1: the premise is false as stated; the step is a redesign of the link's handle.** A face is
two parts (`crates/wz-capi-coop/src/engine/direct.rs` @ `pub(super) struct DirectFace`): `slot`,
the read's (`DirectSlot`: the pump, the records, the Router), and `site`, the send place every
send holds, from any thread (`DirectSite`, the wire's parts in `FaceHeld`). The link is reached
from both: the read's pump through `PumpFields::link` in the slot, a send through the site's wire,
its actions and their sink (`OpenedLink::sink`). With `threads` a door's send holds the site on
the caller's thread while the read holds the slot on its own, and both reach the same link, which
its own cells (of the session's lock kind) keep sound today. A link held by value in the read
slot's row would be borrowed by a door out of a value the read holds `&mut`. Its by-value home is
the face itself, which both parts reach by `&`: written by `place_link_session` with the slot
held and the site empty, dropped by `DirectSlot::drop_link` after the pump is dropped and the
site emptied, the order `drop_link` keeps now (`drop_pump`, then `empty_site`).

The handles the step replaces are typed in the shared session drive, not in the engine:
`OpenedLink::sink` (`CellRc<P::Sink, N>`, `crates/wz-runtime-coop/src/session_drive.rs`),
`SharedPump::share`, `PumpFields::link`, the gates' `gated_link`, the wire's `into_dyn(link)`
(`crates/wz-runtime-coop/src/transport/state.rs` @ `pub fn place_wire`) and the actions' sink
(the runtime's `Sink`, `CoopRuntime<Clock, SinkOf<T>, Lock>`). The same types serve the open set
(`OpenSet`), the MCU nodes (`wz-session-mcu` over `OpenSetLinks`) and every other stack. So the
step is a kind of handle beside `CellRc` (a pointer into the face's place that counts nothing,
its life the face's order above), named by `LinkSet::Pump` for `ClosedSet`, with those types
generic over the handle; not a change of the engine alone, and not one to write without a
compiler at hand. Its stages, each a commit that builds:

- TL1a: `OpenedLink`, `SharedPump`, `PumpFields`, the gates and `Wire` generic over the handle,
  every stack still giving `CellRc`: no byte moves, the seam only.
- TL1b: the face's place for its link (`DirectFace`), and `ClosedSet`'s handle a pointer into it;
  `heap_link`'s claim and `ClosedLink` go for the closed set, the open set keeps its cells.
  `OneFace` stays: the actions' cell (`ActionsCell`) is counted by it until TL4.

**TL3 and TL4 wait on TL1b.** TL3 writes the link into the place TL1b makes; the plan it reads is
not there yet: `crates/wz-runtime-coop/src/dial.rs` @ `pub struct LinkPlan<'a>` is the dial's
text and the reader its stack picks, not a `Copy` value of the kind, the address and the keys.
TL4 makes the session's kernel and the link's state (the halves of `ActionsCell`, one cell with
the actions, counted as the session's lock kind counts a link's parts) fields of the same place.

**TL2: the premise holds, and the axis is a type already.** The on-use preset's kind is
`OnHeap<K>` (`crates/wz-runtime-coop/src/link_cells.rs`) under the lock kind `LinksOnHeap<K>`
(`crates/wz-runtime-coop/src/sync.rs`): its sources have one arm (`HeapCells`, `HeapBuffers`,
whose `Rx` is a `Vec<u8>`). The at-open kinds (`OneTask`, `OneFace`) keep `Option` sources whose
`None` is the heap (`head_in` to `heap_head`; `heap_link_buffers` to `own_link_buffers` and the
`Owned` arms of `RxBuffer` and `TxBuffer`), which a session of the C ABI never reaches: its open
lends the buffers and the cells before any link opens (`crates/wz-capi-coop/src/engine.rs` @
`links.lend_buffers(lent.transport.links);`). The step is `OnHeap`'s mirror: a kind and a lock kind
whose cells and buffers are the lent table's alone (a link before the lend refused, as one past the
table is), which the C ABI's at-open form names; the plain kinds keep both arms for the stacks
whose sessions lend nothing (the MCU nodes, the runtime's own tests).

TL2 as landed: `CellSource::ORIGIN` (`CellOrigin::Heap`, `TableOrHeap`, `Table`) replaces the
`LENDS` flag, and `head_of` picks the maker by it when the build is compiled, a source of a table
alone through `lent_head` (out of line, the table's claim and no maker of the heap). `LentCells`
and `LentBuffers` (`Rx` `LinkRx`, `Tx` `LinkTxStore`: no `RxBuffer` or `TxBuffer` sum) are the
sources of `OnLent<K>`, whose ports and groups are `K`'s, under the lock kind `LinksLent<K>`
(`crates/wz-runtime-coop/src/sync.rs`). The C ABI's at-open form names them
(`crates/wz-capi-coop/src/form.rs` `SessionLock`, `crates/wz-capi-coop/src/lib.rs` `LinkCount`),
the open hands the plan's tables to them (`lent_from`'s `LentBuffers::lent`, the cells as
`LentCells`), and the three test stacks that wrap the host's links (`Refusals`,
`SlowRefusals`, `SlowDials`) hand the cells and their size on as they hand the buffers, since a
link of theirs opened in no cell is now refused, not placed on the heap. Tests:
`a_lent_source_makes_no_cell_of_the_heap` (`link_cells`; red if `head_of` makes a `Table`
source's cell as `TableOrHeap`), `the_lent_source_opens_a_link_of_the_tables_alone`
(`link_storage`; red if `LentBuffers::buffers` falls back on a link's own),
`a_kind_whose_links_parts_are_the_lent_tables_is_its_kind_in_all_else` (`sync`). The link_storage
test sits in that file's `tests` module, which holds the test tables and imports the sources; the
router stand-in's test (`the_router_stand_ins_link_lends_its_session_a_slot_of_its_batch`,
`crates/wz-capi-coop/src/tests.rs`) binds its CONTROL of links as they come with the stand-in's
own kind (`RouterLinks`, a heap-profile session that lends its links nothing) and holds, where the
open lends the tables, that the engine's kind bound outside an open is refused `Exhausted`: the
stand-in is a session of the runtime's heap profile, not of the C ABI's open, so the refusal is
not the stand-in's to meet. Expected:
the twin's driver area loses `own_link_buffers`, `heap_link_buffers`, the `Owned` arms of every
buffer access and `head_in`'s heap arm (section 9.3's -1,500 to -3,000); `heap_head` stays while
anything of the build calls `CellRc::try_on_heap`. Receive Ir: one arm a buffer access, so lower or
equal.

## 10. The host profile's behaviours as contract-switches rows

Section 2's sixteen behaviours (15,275 driver bytes of the twin) each have a row of
`docs/c-abi-migration/contract-switches.md` (branch `contract-rows-1128`, `a605a9b7b2`), with its
evidence, its switch and what breaks if it is off. What the twin adds to each row is its driver
figure, read from the per-feature report of section 1 (each step's `wz_added` in the driver
area, the twin's chain), which several rows hold as "to measure". The proposals below are for
that note's owner to merge into the rows' cost and recommendation columns; the owner's column
stays the owner's.

| row | capability | twin driver B | what breaks if off (the row's reading, short) | recommendation |
|---|---|---:|---|---|
| C21 | `udp-listen` | 7,268 | a `udp/` endpoint to listen on is refused by name and a peer that dials `udp/` is not accepted, where zenoh listens on unicast UDP | on in the host profiles, off in the zenoh-pico preset, as the row; the figure is the port (`IpUdpListener::accept` 2,043, the port's reads 1,002 and book 538, `PortPeer`'s drop 315) and the largest of the sixteen; section 9's TL1 leaves the port's shared count (`Atomic`) as it is, since several faces read one port |
| C18 | `advanced-node-clock` | 2,456 | an advanced publisher stamps from the system clock, two puts in one tick are not ordered by the stamp, `trusted-only` holds nothing back | on wherever `advanced` is (zenoh stamps from the session's HLC), off in the preset; the figure is `wz_node_time` (J10) |
| C5 | `tx-stream-owed` | 1,827 | a frame is written whole by a send that waits for its stream, so one slow stream holds the caller and, with one thread, every link | on in the package (zenoh's link write is its own task), off in the preset; the row's 2,429 + 179 is the client's reading of the bodies whole, the twin's the feature's driver bytes alone |
| C6 | `dial-in-flight` | 957 | an unanswered connect holds the open or a redial for the system's whole connect timeout | on in the package, off in the preset |
| C4 | `tx-held-wait` | 724 | a droppable message that finds its conduit or session held is dropped at once under every queue profile | on in the package (zenoh waits up to `wait_before_drop`), off in the preset; the row's "to measure (M14)" reads 724 in the driver area of the twin |
| C25 | `accept-cookie` | 596 | each accept is held by its link's session until the OpenSyn, bounded by `MAX_ACCEPT_PENDING`, and the InitAck carries an empty cookie | on in the package (zenoh's acceptor is stateless), off in the preset; the driver holds 596 of the row's 7,000 to 9,000, the rest in transport, sessions and codec (section 7.1, W1's split) |
| C7 | `dial-address-reader` | 452 | every host text goes to the C library's resolver, whose grammar then decides what an address is | on in the package, off in the preset |
| C23 | `link-admission` | 359 | two nodes that dial each other hold two faces and deliver each sample twice | on in the package (zenoh keeps one transport a node), off in the preset; C24 (the dial role standing by, `read_node` 481 in section 9.2's reading) is proposed as part of this switch, which the twin's figure would then carry |
| C17 | `advanced-source-retention` | 274 | a source keeps its row until the subscriber goes or a new source takes the oldest row | on wherever `advanced` is (the owner's ruling of 2026-11-27), off in the preset |
| C1 | `tx-probe` | 129 | a listener whose faces outnumber its slots sends to each face in turn under the session, the slowest holding every other | on in the package, off in the preset; the row's "to measure" reads 129 in the twin's driver area (its bytes are in the transport and sessions areas) |
| C10 | `multicast-locator-keys` | 94 | `#ttl=`, `#bind=` and `#dscp=` on a group endpoint are refused by name | on in the package, off in the preset; after TD3 its `#bind=` refusal is part of the one link plan, so the figure does not grow with it |
| C8 | `handshake-regions` | 82 | neither region extension read or written; a peer that states a region gets no bound | on in the package, off in the preset |
| C2 | `tx-expiry-run` | 34 | a kept expiry never closes the session, and a statement of `TX_EXPIRY_CLOSE_AFTER` is refused | on in the package, off in the preset; the row's "to measure" reads 34 in the driver area |
| C3 | `tx-fragment-credit` | 26 | a chain cut after some fragments left sends no stop fragment, and no budget bounds a session's fragments | on in the package, off in the preset; 26 in the driver area, its share of the row's 1,302 lies in transport |
| C14 | `query-replies-with-final` | 9 | each reply leaves as made and the Final after the callbacks, perhaps in a later frame; no wire contract broken | on in the package, off in the preset; its bytes are not the driver's |
| C9 | `config-limits` | -12 | a config that states `ZEXT_CONFIG_LIMITS_KEY` is refused at its open, each session opened at the preset's bound | on in the package, off in the preset; -12 is the layout's noise, its bytes are the doors' (`docs/c-abi-migration/base-doors.md` W1) |

None of the sixteen reads as form on the twin: each figure is the behaviour's own work as the
switch gates it, so no step of this note moves them, and the like-for-like reading stays on the
zenoh-pico preset (section 4's "Expected"). No row's recommendation changes with this reading;
three rows' cost cells gain a figure where they read "to measure" (C1, C2, C4).
