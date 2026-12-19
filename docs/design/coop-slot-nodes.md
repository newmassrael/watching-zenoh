# The slot profile's host node and MCU acceptor on the cooperative engine

Three rows of `docs/design/second-engine-callers.md` (section 2) move onto the cooperative engine
before stage 4 of the one-engine replacement can delete the second engine: I1
(`deploy/host-slot-node`), I2 (the declared nodes, `deploy/nodes/*.toml` and
`deploy/nodes/generated/slot-*.rs`) and I4 (`crates/wz-mcu-session-acceptor` and the image
`deploy/mcu-session-acceptor`). This note is the design of that move, with no code: for each row,
what judges it today, the cooperative engine's body that does the same work and where it does not
reach, which step of the allocator-less engine (`deploy/size-steps/register/NH-coop.toml`,
`docs/c-abi-no-heap-pools.md` section 10.7) its allocator-less form waits on, the bodies the move
deletes, and its bytes. Section 3 states how the two capabilities these rows carry pass to the
cooperative engine's names; neither is deleted. Line numbers are of origin/main at 9b311bf509.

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
| peers held by their zid (decision D7, `role = "peer"`), a commander's lifecycle verbs, a connect list | none | `wz_session_mcu::connect_manager::ConnectManager` (`crates/wz-session-mcu/src/connect_manager.rs:1430`) and `ControlledOpener` (`:821`) are named by no `wz-capi-*` crate. The engine's peer slots (`crates/wz-capi-coop/src/engine.rs:7968`, `zext_config_set_peer_slots`, `crates/wz-capi-pico/src/config.rs:942`) give a zid its links and do not hold or dial it |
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
commander's verbs (the `commander` endpoint, `wz_node.py:791`). The workload the generated files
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
  which ARMv6-M lacks (`crates/wz-session-core/src/lib.rs:1272`), and `wz-capi-coop`'s engine names
  `transport` (`crates/wz-capi-coop/src/engine.rs:192`). No step of NH-coop or LWIP-coop names it;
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

## 3. The two capabilities, under the cooperative engine's names

Neither is deleted; each keeps its id and changes what builds it.

- **The artifact and role `declared-node`** (`deploy/wz-config.toml:979-990`, `:1018-1022`).
  The id, the role, its facts lists (`node_id`, `declaration_sha256`) and its input (`node`) stay.
  What changes is the row's `package`, `manifest` and `os`: the node becomes a program over the
  pico library's cooperative engine (`wz-capi-pico` with `os-host`), whose host is the same list
  of systems (`crates/wz-capi-pico/Cargo.toml:230-231`: Linux, Android, QNX Neutrino, macOS,
  Windows), so `os` can grow. The package that builds it is the existing `deploy/host-slot-node`
  with its front ends rewritten (2.1), renamed only when the slot profile is gone. The consumers of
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

These are the places sections 2 and 3 find that no register row names; each is a question for the
coordinator, not a step written here.

1. The runtime's unicast modules built only with `alloc` and `target_has_atomic = "ptr"`
   (`crates/wz-runtime-coop/src/lib.rs:357-398`). NH-coop reads `wz-capi-coop` alone.
2. The three stores NH-coop keeps on the heap (`docs/c-abi-no-heap-pools.md:1534-1535`): an
   allocator-less image needs them reserved at the open.
3. A node that holds peers by their zid and answers lifecycle verbs on the cooperative engine
   (2.1): the census row C9.
4. The cooperative engine on a Cortex-M0 (2.3).

## 5. The steps

1. This note and its register row (`deploy/size-steps/register/SLOT-coop.toml`).
2. The target `coop` in `wz_node.py` and the declarations generated for it, beside `slot`.
3. I1's and I2's front ends over the pico library's engine; the `declared-node` row's package
   builds them; the link-proof rows `host-slot-node` and `declared-node` `pending` with the reason
   of 2.1 until section 4's items 1 and 2 land. Deletes I1's and I2's bodies (2.1, 2.2) and `slot`.
4. After `LWIP-coop` and section 4's items: I4's acceptor as a listening session of the
   cooperative engine over `os-lwip`. Deletes I4's bodies (2.3).

Each step measures the four images (`scripts/size-verdict.sh`); steps 2 and 3 reach no image of the
four (the pico library's code does not change), and step 4 reaches only `os-lwip`'s, which no image
of the four builds.
