# The slot profile's host node and MCU acceptor on the cooperative engine

Status: design, 2026-12-19.

Three rows of `docs/design/second-engine-callers.md` (section 2) move onto the cooperative engine
before stage 4 of the one-engine replacement can delete the second engine: I1
(`deploy/host-slot-node`), I2 (the declared nodes, `deploy/nodes/*.toml` and
`deploy/nodes/generated/slot-*.rs`) and I4 (`crates/wz-mcu-session-acceptor` and the image
`deploy/mcu-session-acceptor`). This note is the design of that move, with no code: for each row,
what judges it today, the cooperative engine's body that does the same work and where it does not
reach, which step of the allocator-less engine (`deploy/size-steps/register/NH-coop.toml`,
`docs/c-abi-no-heap-pools.md` section 10.7) its allocator-less form waits on, the bodies the move
deletes, and its bytes. Rows 2.4 and 2.5 are what I1 and I4 need of the cooperative engine that it
does not do yet. Section 3 states how the two capabilities these rows carry pass to the cooperative
engine's names; neither is deleted. Line numbers are of origin/main at 9b311bf509.

## 1. The rule and the ruling

The owner's ruling of 2026-12-19 keeps one engine, the cooperative one, with every place reserved
when a session opens and nothing allocated after it: on an MCU a static region, on a host one grant
of the operating system at the open. A row that alone covers a platform or a capability moves; a
move rewrites the caller over a body the cooperative engine already has and deletes the second
engine's body it called. No row here adds a type to the engine.

## 2. The rows

### 2.1 I1, `deploy/host-slot-node`

**What judges it today.**

| lane or gate | command | the lines it reads |
|---|---|---|
| no-allocator link proof | `scripts/lib/no_allocator_link_gate.py` row `host-slot-node` (`:692`): three builds, `linux-x86_64`, `linux-x86_64-get-batching`, `linux-x86_64-tls`, status `gated` | a link with no `#[global_allocator]` succeeds |
| Layer C1st (ABI stamp) | `scripts/run-ci.sh:18374-18441` (`_c1st_node_build`, legs `build-declared-node`, `call-doors`), `scripts/lib/abi_stamp_gate.py:79`, `:104`, `:142` | the node's stamp and its doors |
| Layer C1sp (cross platforms) | `scripts/lib/lanes.toml:610-620`; `run-ci.sh:18549-18610` | the package builds for Linux, Android and QNX Neutrino |
| Layer Z (zenohd interop) | `run-ci.sh:25500-25522` (legs `host-slot-node.tls`, `host-slot-node.tls-control`, `ztls`) | `crates/wz-integration-tests/tests/it/files/wz_fixed_memory_tls_zenohd_interop.rs` |
| the out-of-band channel | `run-ci.sh:15830-15837` | `deploy/host-slot-node/tests/control_channel.rs` |
| the kit's responder | `scripts/kit-lane.sh:1685-1687` (`host-slot-node` with `get`) | the responder the kit's client asks |
| the size images | `scripts/lib/capi_library_build.py:173` (`host-slot-node`, level `size`) | none: no case of `deploy/size_ledger.json` links it |

**The cooperative engine's body for the same work, and where it does not reach.**

| work of the node | the cooperative engine's body | where it does not reach |
|---|---|---|
| a client that dials one router | `wz-capi-coop`'s open over the host's links, `wz-capi-pico` with `os-host` (`crates/wz-capi-pico/Cargo.toml:250-272`; the links `src/coop_host.rs:26`) | |
| up to `accepts` sessions on a TCP port | `listen` (`crates/wz-capi-coop/Cargo.toml:513`; pico's `peer`, `crates/wz-capi-pico/Cargo.toml:297`) | |
| `get` | `query` (`crates/wz-capi-coop/Cargo.toml:1490`) | |
| `tls/` | `tls-mbedtls` (`crates/wz-capi-coop/Cargo.toml:1246`; pico `:1969`) | |
| queryables that answer from documents | the queryable of the port (`queryable`, `crates/wz-capi-pico/Cargo.toml:421`); the documents are the front end's (`wz_session_mcu::slot_node::install_documents`, `crates/wz-session-mcu/src/slot_node.rs:574`, writes them the same way) | |
| no allocator | none yet | `wz-capi-coop` imports `alloc` (`crates/wz-capi-coop/src/lib.rs:91-98`); the runtime's `faces`, `once_rows`, `pump_rows`, `transport` and `dial` are built only with `alloc` (`crates/wz-runtime-coop/src/lib.rs:357-398`); the host library links the host's heap as its global allocator (`crates/wz-capi-pico/Cargo.toml:236-239`, `dep:wz-cdylib-runtime` `:252`) |
| peers held by their zid (decision D7, `role = "peer"`), a commander's lifecycle verbs, a connect list | none | `wz_session_mcu::connect_manager::ConnectManager` (`crates/wz-session-mcu/src/connect_manager.rs:1430`) and `ControlledOpener` (`:821`) are named by no `wz-capi-*` crate (2.4). The engine's peer slots (`crates/wz-capi-coop/src/engine.rs:7968`, `zext_config_set_peer_slots`, `crates/wz-capi-pico/src/config.rs:942`) give a zid its links and do not hold or dial it |
| the out-of-band channel | the line reader is the engine's neither: `wz_session_mcu::control_port` (`crates/wz-runtime-posix/src/control.rs:6`) answers through `node_opening`'s contract (`crates/wz-session-mcu/src/node_opening.rs:76`) | no implementer of that contract over the cooperative engine (the row above) |

**What its allocator-less form waits on.** NH-coop's step 5 (`docs/c-abi-no-heap-pools.md` 10.7:
the host families into their adapters, then `extern crate alloc` off `wz-capi-coop`), and two
things that no NH-coop step names: the runtime modules above leaving `feature = "alloc"`, and the
three stores (`chunks`, `byte_cells`, `link_cells`) that 10.5 keeps on the heap under the ruling
of 2026-12-17 (`docs/c-abi-no-heap-pools.md:1534-1535`). Until those land, the node on the
cooperative engine reserves its places at the open from the host's heap, and its rows of the link
proof are `pending` with that reason, as the gate's heap rows already are (`:284`, `:342`).

**The bodies the move deletes.** `deploy/host-slot-node`'s session code (its two front ends'
`SlotStack`, `PumpSlots` and `pump_task_cell_bytes` uses: `src/main.rs:70`, `:102-127`;
`src/bin/declared_node.rs:46-58`, `:405-441`; `src/tls.rs:19`, `:61`, `:302`);
`wz_runtime_posix::slot::PosixStack` and `WindowsStack` (`crates/wz-runtime-posix/src/slot.rs:30`,
`:35`); and the slot modules only these nodes name: `slot_active`, `slot_group`,
`slot_publisher`, `slot_querier`, `slot_replay` and `slot_schedule` of `wz-session-mcu`. The
slot modules the Zephyr image shares (`slot_node`, `slot_client`, `slot_dial`, `slot_getter`,
`slot_host`, `slot_plane`) go with `ZEPHYR-coop`.

**Bytes and RAM.** Not measured: no case of the size ledger links the node, and its build is a lane.
The moved node's bytes are the pico library's in the profile its declaration states, which the
images `pico-client-coop-nostd` and `pico-api-coop-nostd` measure; RAM is that library's
reservation at the open (`docs/c-abi-no-heap-pools.md` section 5).

### 2.2 I2, the declared nodes

**What judges them today.** `no_allocator_link_gate.py:710` (`declared-node`, one build per
declaration, status `gated`); Layer C1st's `package-node` and `package-node-file`
(`run-ci.sh:18496-18508`); Layer C1sp's packaging per platform (`run-ci.sh:18549-18610`); Layer M's
group fixture `wz-declared-node-slot-group` (`run-ci.sh:23488-23489`); Layer Z's interop tests
`wz_declared_{node,publisher,querier,server,commander}_zenohd_interop.rs` and
`wz_declared_group_pico_interop.rs`, and the token witness (`.github/workflows/ci.yml:3366-3371`);
`scripts/lib/wz_node.py --selftest` (`run-ci.sh:4394`) and its validation of every declaration
against `TARGETS` (`scripts/lib/wz_node.py:782-830`).

**The cooperative engine's body, and where it does not reach.** The same as I1's, for each word of
the vocabulary: a dialled endpoint, a TCP listener, a group (`multicast-transport`,
`crates/wz-capi-pico/Cargo.toml:307`), publishers and subscribers, queryables, queriers and
tokens (`liveliness`, `:424`). The cooperative group carries the kinds the slot target refuses on a
group (`wz_node.py:825-830`: a queryable's reply, a querier's Request, a token's answer), so the
target's refusals shrink. What does not reach is I1's: the allocator, the peers by zid and the
commander's verbs (the `commander` endpoint, `wz_node.py:791`; 2.4). The workload the generated files
state (`wz_session_mcu::slot_publisher::{Process, Fill}`, `slot_replay::{Timing, Mutation}`,
e.g. `deploy/nodes/generated/slot-server.rs:65-72`) is driven by the front end through the port's
put, as the slot interpreter drives the slot session's.

**What its allocator-less form waits on.** I1's.

**The bodies the move deletes.** The generated files' references to the slot modules, with the
modules (I1); the files themselves are generated again for the new target (section 3) and kept.

**Bytes and RAM.** Not measured, as I1.

### 2.3 I4, `wz-mcu-session-acceptor`

**What judges it today.**

| lane or gate | command | the lines it reads |
|---|---|---|
| Layer C1n | `run-ci.sh:15999-16126`; `.github/workflows/ci.yml:6820` | the host tests `host_acceptor_e2e`, `host_acceptor_moving_clock_e2e`, `host_acceptor_reassembly_e2e`, `host_acceptor_reassembly_timeout_e2e`, `host_acceptor_reassembly_ooo_e2e`, `host_acceptor_fixed_e2e`, over lwIP's loopback; clippy in each form |
| Layer Q.4 | `run-ci.sh:22467-22634` | the QEMU image on mps2 (thumbv7m), on the microbit (thumbv6m, the slim receive pool) and on mps2 with `fixed-memory` |
| no-allocator link proof | `no_allocator_link_gate.py:284` (heap, `pending`), `:314` (`fixed-memory`, `gated`) | |
| the feature legs | `scripts/lib/nondefault_test_legs.toml:6291-6294`; `scripts/lib/feature_surface_rows.toml:107-111`, `:1065-1069` | |

**The cooperative engine's body, and where it does not reach.** The acceptor is the listening
role: `listen` with `udp-listen` (`crates/wz-capi-coop/Cargo.toml:513`, `:524`), whose
session answers the crafted peer's InitSyn and OpenSyn as the second engine's `SessionRole::Acceptor`
does (`crates/wz-mcu-session-acceptor/src/lib.rs:677`), and reassembly with `reassembly-router`
(`:313`). Its links are lwIP's through `os-lwip` (`crates/wz-capi-pico/Cargo.toml:214-227`;
`src/coop_host.rs:310-336`, `IpLinks` over `LwipDatagram` and `LwipTcpDial`), the port of the
register rows `LWIP-coop-1` and `LWIP-coop-1b`. Where it does not reach:

- a Cortex-M0 (`thumbv6m-none-eabi`): the runtime's `faces`, `once_rows`, `pump_rows`,
  `transport` and `dial` need `target_has_atomic = "ptr"` (`crates/wz-runtime-coop/src/lib.rs:357-398`),
  which `thumbv6m-none-eabi` does not set, and `wz-capi-coop`'s engine names `transport`
  (`crates/wz-capi-coop/src/engine.rs:192`): 2.5;
- a listener over lwIP: gap G3 of `docs/design/coop-os-lwip-port.md` section 3 states the `tcp/`
  one's; whether `os-lwip`'s links (`src/coop_host.rs:330-336`) answer a `udp/` listen under
  `udp-listen` is not established here, and the acceptor's e2e is the test that would establish it;
- no allocator: I1's.

**What its allocator-less form waits on.** I1's three, and the os-lwip port in its form with no
heap (`os-lwip` names `wz-link-lwip/alloc`, `crates/wz-capi-pico/Cargo.toml:220`).

**The bodies the move deletes.** The crate's fixed form (`AcceptorStatics`,
`crates/wz-mcu-session-acceptor/src/fixed.rs:136`; `run_acceptor_e2e_fixed`, `:210`, its
`PumpSlots` use `:143`, `:171`) and the drive of its heap form through `owned_actions` and
`OwnedPump` (`src/lib.rs:74`, `:751-771`); the topology and the crafted peer stay. The heap form's
other caller, `deploy/mcu-freertos-demo` (`Cargo.toml:89`), moves with `LWIP-coop`;
`owned_session.rs` goes when its last caller does (census rows C4, I5, I7).

**Bytes and RAM.** Not measured: no case of the size ledger links the image. The second engine's
slot of the image is not recorded either (`deploy/session_slot_bytes.json` holds
`mcu-admin-node` and `zephyr-admin-node` only).

### 2.4 Peers held by their zid, and the lifecycle verbs

I1's `role = "peer"` and `commander` endpoints and the Zephyr and lwIP admin images hold peers by
their zid (decision D7, `docs/session-lifecycle-intent.md`) and answer `session/open/<peer>`
and the other verbs. The body is `wz_session_mcu::connect_manager::ConnectManager`
(`crates/wz-session-mcu/src/connect_manager.rs:1430`), under the reference monitor of
`wz_session_core::lifecycle_monitor`, asked through `node_opening::NodeOpening`
(`crates/wz-session-mcu/src/node_opening.rs:33`, decided by `open_verdict` `:76`), whose node
implementation is `ControlledOpener` (`connect_manager.rs:821`). This row moves no body: the
manager stays the one body, and the cooperative engine becomes a dialer it drives.

**What judges it today.** The crate's own tests in each form, `dial`, `lifecycle-verbs`,
`adminspace-fixed` (`scripts/lib/nondefault_test_legs.toml:9961-9994`); the images that link it,
`mcu-admin-node` and `mcu-admin-node-fixed` (`deploy/mcu-admin-node/src/fixed.rs:188`, `:220`;
`scripts/lib/no_allocator_link_gate.py:342`, `:361`), `zephyr-admin-node`, and I1's commander
(`run-ci.sh:25603`, `slot-subject`; `wz_declared_commander_zenohd_interop.rs`).

**The seam, and the cooperative engine's bodies behind it.** The manager is generic over
`connect_manager::Dialer` (`connect_manager.rs:164-220`), which its two dialers today implement
over the second engine (`dial::UdpDialer`, `crates/wz-session-mcu/src/dial.rs:320`, and
`slot_dial::SlotDialer`). Each of the trait's calls has a body in the cooperative engine already:

| `Dialer` | the cooperative engine's body |
|---|---|
| `dial(endpoint)` | `Session::attach_face` (`crates/wz-capi-coop/src/engine/faces_added.rs:652`): a face of its own beside the dial role's, dialled once, which is what the manager's retry schedule wants |
| `dial_for(endpoint, node)`, `VERIFIES_NODES = true` | `Session::attach_face_for` (`faces_added.rs:661`): the link closes at the InitAck when another zid answers, as upstream's `open_transport_unicast_with_zid`; the autoconnect already dials scouted nodes so (`crates/wz-capi-coop/src/scout/autoconnect.rs:196-202`, `:240-245`) |
| `established`, `remote` | the session's peers by zid, `wz_capi_port::each_peer` (`crates/wz-capi-port/src/peers.rs:44`), as the autoconnect reads them (`autoconnect.rs:204-210`) |
| `ended` | a face that lost its link is gone (`faces_added.rs:646-648`) |
| `hang_up` | none public: the engine's one body of a face's loss is `lose_face_link` (`crates/wz-capi-coop/src/engine.rs:14032`, `:14354`), reached only from a read and the session's close |

**Where it does not reach.**
- `ControlledOpener`, `Policy for ControlledOpener` and its `NodeOpening` are built only with
  `all(feature = "adminspace-fixed", feature = "session-slot")` (`connect_manager.rs:820`, `:827`,
  `:851`, `:860`); `admin_fixed`, which serves the verbs in-band, too (`crates/wz-session-mcu/src/lib.rs:262`).
  `session-slot` names the second engine's slot profile
  (`crates/wz-session-mcu/Cargo.toml:120`: `wz-runtime-coop/session-slot`), so a build of the
  cooperative engine has neither. The manager itself is not gated so: `pub mod connect_manager` is
  `feature = "dial"` (`lib.rs:245`), which `wz-capi-coop`'s dependency already names
  (`crates/wz-capi-coop/Cargo.toml:141-148`), and `ConnectManager::in_static_store`
  (`connect_manager.rs:1470`) takes the store the image declares.
- A face held by the manager is ended only by a public call the engine does not have (`hang_up`
  above).
- The verbs are answered in-band by a queryable the program declares through the port
  (`queryable`) and decides with `node_opening::open_verdict`; out-of-band, by
  `control_port` (`crates/wz-runtime-posix/src/control.rs:6`), which reads the same contract.

**The path, with no new type.** (a) `impl Dialer for &Session<L, C, Abi>` in `wz-capi-coop`, under
the feature that names `dep:wz-session-mcu` with `listen`: `type Session = u64` (the face's id
`attach_face` returns), each call the body of the table. (b) `hang_up`: a public method of the
session that ends the face of an id through `lose_face_link` and lets its link go, as the session's
close does for every face. (c) The four gates of `ControlledOpener` from `session-slot` to
`adminspace-fixed` alone, so the one opener serves both engines while the second one stands, and
`admin_fixed`'s gate the same where its in-band answer reads nothing of the slot. Then I1's peers and
commander run over the manager on the cooperative engine, and the second engine's dialers go with it
(2.1's deletes).

**What its allocator-less form waits on.** I1's, and `connect_manager`'s own `alloc` use: its
heap constructor `ConnectManager::new` is `not(feature = "session-slot")` and boxes the store
(`connect_manager.rs:1458-1465`); an allocator-less build calls `in_static_store`.

**The bodies the move deletes.** None of the manager's. `dial::UdpDialer` and
`slot_dial::SlotDialer` go with their last callers (2.1 and `ZEPHYR-coop`, `LWIP-coop`).

**Bytes and RAM.** Not measured: none of the four images builds `dial`, `adminspace-fixed` or
`listen` (the pico library's `peer`), and the images that link the manager are lanes'.

### 2.5 The cooperative engine on a Cortex-M0

**What `crates/wz-session-core/src/lib.rs:1272` blocks.** Only the module that the comment
there stands over, `deferred_fire`, gated on `feature = "deferred-fire"` alone (`:1290`), whose
`alloc::sync::Arc` ARMv6-M has no compare-and-swap for. No crate of the cooperative engine names
`deferred-fire` (`wz-capi-coop`, `wz-runtime-coop`, `wz-capi-pico`, `wz-session-mcu`
Cargo.toml): it blocks nothing of the engine.

**What blocks the engine.** The runtime builds its unicast modules `faces`, `once_rows`,
`pump_rows`, `transport` and `dial` only with `target_has_atomic = "ptr"`
(`crates/wz-runtime-coop/src/lib.rs:357-398`), which `thumbv6m-none-eabi` does not set (it has no
compare-and-swap; `scripts/lib/no_allocator_link_gate.py:2364` holds `target_has_atomic = "32"`
false there too), and `wz-capi-coop`'s engine names `wz_runtime_coop::transport`
(`crates/wz-capi-coop/src/engine.rs:192`). The read-modify-writes outside the modules' tests are
these:

| module | the operation | the atomic it names |
|---|---|---|
| `faces` | `compare_exchange` (`faces.rs:1608`, `:1619`), `fetch_add` (`:1865`), `swap` (`:1964`), `fence` (`:1650` and on) | `crate::atomic::{AtomicU32, AtomicBool, fence}` (`faces.rs:49`); `crate::atomic` gives `AtomicU32` and `fence` only with `target_has_atomic = "32"` and no polyfill beside them (`crates/wz-runtime-coop/src/atomic.rs:104-106`) |
| `once_rows` | `compare_exchange` (`once_rows.rs:258`) | `core::sync::atomic::AtomicPtr` (`once_rows.rs:17`), not `crate::atomic::AtomicPtr`, which has the polyfill (`atomic.rs:97-100`) |
| `pump_rows` | `fetch_add` (`pump_rows.rs:73`) | `core::sync::atomic::AtomicUsize` (`pump_rows.rs:18`); `crate::atomic` has no `AtomicUsize` |
| `transport`, `dial` | none | gated with the others |

`crate::atomic` is the runtime's one place for the choice (`atomic.rs:1-60`: the standard type
where the target has the operation, `portable-atomic` under the image's critical section where it
has not), and `portable-atomic` is already its dependency under `alloc`
(`crates/wz-runtime-coop/Cargo.toml:121`, `:744`). `wz-capi-coop` has the same choice
(`crates/wz-capi-coop/src/atomic.rs:11-27`), and refuses only `advanced`'s columns by name on such a
target (`crates/wz-capi-coop/src/engine/column.rs:16-20`).

**Where M0 images are built today, and on which engine.** None on the cooperative one: no lane
builds `wz-capi-coop` or `wz-capi-pico` for `thumbv6m-none-eabi` (`scripts/lib/lane_forms.toml:123`
builds `wz-session-core` alone for it). The second engine's:
- `mcu-session-acceptor`, heap form, `microbit-slim`: Layer Q.4 (`run-ci.sh:22578-22598`), link proof
  `pending` (`no_allocator_link_gate.py:291-296`); the pump of `OwnedPump` (2.3).
- `mcu-session-acceptor-fixed`, `microbit-fixed`, the slot profile: link proof `gated`
  (`no_allocator_link_gate.py:333-339`).
Beside them, with no session engine: `mcu-qemu-demo` (`wz` with `runtime-coop` alone,
`deploy/mcu-qemu-demo/Cargo.toml:134`; Q.1 and Q.2, `run-ci.sh:22294-22340`; link proof `:488`),
`mcu-noheap-probe` (`wz-session-core` alone, `:281`) and `mcu-link-noalloc-probe` (`:271`).
So I4's `microbit` rows are the only M0 sessions, and they are the second engine's.

**The path, with no new type.** (a) The three modules name their atomics through `crate::atomic`,
which gains the polyfill lines beside the ones it has for `AtomicU32` and `fence` and an
`AtomicUsize` pair of the same shape (aliases, as `AtomicU8` and `AtomicPtr` are); a target with
the operations builds the same code. (b) The five gates drop `target_has_atomic = "ptr"`. (c) A check
of `wz-runtime-coop`, then `wz-capi-coop`, for `thumbv6m-none-eabi` names what else refuses;
that check is the step's first measurement, not a claim here. (d) I4's `microbit` rows build over
the cooperative engine (2.3).

**What its allocator-less form waits on.** I4's.

**The bodies the move deletes.** None here; it opens 2.3's deletes on the M0 rows.

**Bytes and RAM.** Not measured. The four images are of targets with the native operations, on which
(a) and (b) select the same types; the step's size verdict says whether it is so.

## 3. The two capabilities, under the cooperative engine's names

Neither is deleted; each keeps its id and changes what builds it.

- **The artifact and role `declared-node`** (`deploy/wz-config.toml:979-990`, `:1018-1022`).
  The id, the role, its facts lists (`node_id`, `declaration_sha256`) and its input (`node`) stay.
  What changes is the row's `package`, `manifest` and `os`: the node becomes a program over the
  pico library's cooperative engine (`wz-capi-pico` with `os-host`), whose host is the same list
  of systems (`crates/wz-capi-pico/Cargo.toml:230-231`: Linux, Android, QNX Neutrino, macOS,
  Windows), so `os` can grow. The package that builds it is the existing `deploy/host-slot-node`
  with its front ends rewritten (2.1), renamed only when the slot profile is gone. The readers of
  the row (`scripts/lib/wz_package.py:2356`, `:2890`; `abi_stamp_gate.py:104`) read the id and
  need no change.
- **The node declaration's target `slot`** (`scripts/lib/wz_node.py:147`, `TARGETS` `:782`). The
  target is the owner's decision of 2026-10-25 (`docs/target-build-contract.md:798-801`: the
  generated node targets the slot profile), which the ruling of 2026-12-19 overtakes. The path: a
  target `coop` beside `slot` in `TARGETS`, its image the package above, its `endpoint_limits`
  the engine's build limits, its `group_kinds` the cooperative group's, and its refusals what the
  engine does not build (2.1); every declaration under `deploy/nodes` names `coop` and is
  generated again; then `slot` is removed with the slot profile. The owner restates the decision of
  2026-10-25 for the new target.

## 4. What no step owns yet

1. The runtime's unicast modules built only with `alloc` (`crates/wz-runtime-coop/src/lib.rs:357-398`)
   and the three stores NH-coop keeps on the heap (`docs/c-abi-no-heap-pools.md:1534-1535`): the
   coordinator handed both to NH-coop. The `target_has_atomic = "ptr"` half of the first is 2.5.

## 5. The steps

1. This note and its register row (`deploy/size-steps/register/SLOT-coop.toml`).
2. 2.5 (a) to (c): the runtime's atomics through `crate::atomic`, the five gates without
   `target_has_atomic = "ptr"`, and the checks for `thumbv6m-none-eabi`.
3. 2.4 (a) to (c): the cooperative session as a `Dialer`, its `hang_up`, and the opener's gates.
4. The target `coop` in `wz_node.py` and the declarations generated for it, beside `slot`.
5. I1's and I2's front ends over the pico library's engine, their peers and commander over 2.4; the
   `declared-node` row's package builds them; the link-proof rows `host-slot-node` and
   `declared-node` `pending` with the reason of 2.1 until section 4's item lands. Deletes I1's and
   I2's bodies (2.1, 2.2) and `slot`.
6. After `LWIP-coop` and section 4's item: I4's acceptor, with its `microbit` rows (2.5), as a
   listening session of the cooperative engine over `os-lwip`. Deletes I4's bodies (2.3).

Each step measures the four images (`scripts/size-verdict.sh`). Steps 2 and 3 change code the four
images build only where their features are on (2.5 selects the same types on their targets; 2.4's
features are off in them), steps 4 and 5 change no code of the pico library, and step 6 reaches only
`os-lwip`'s, which no image of the four builds.
