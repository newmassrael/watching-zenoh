# The Zephyr admin node on the cooperative engine

Status: design, 2026-12-19.

Stage 3 of the one-engine ruling of 2026-12-19: the images of
`deploy/zephyr-admin-node`, and the hardware verdicts of the T2G kit that rest on them, move onto
the cooperative engine of the C libraries (`wz-capi-pico`'s `os-zephyr`, the form
`deploy/zephyr-capi-pico` already builds), after which the image's own bodies and the second
engine's bodies only it calls are deleted. This note writes no code and designs no trait and no
type. It states which second-engine bodies each form of the image calls, what the cooperative
engine has for each duty of the image and where it does not reach (file and line only), what each
verdict of the image is made of and the command that gives it again on the cooperative engine,
and what is deleted and what each case is held to. The atomic store does not parse it. Lines are
of the tree at `062472e6fe`. The lwIP host is stage 2's (`docs/design/coop-os-lwip-port.md`,
gaps G1 to G8 there); this note cites it and does not repeat it.

## 1. The forms of the image and the second-engine bodies each calls

`deploy/zephyr-admin-node/rust` is one staticlib built in eight forms, chosen by Kconfig
(`deploy/zephyr-admin-node/CMakeLists.txt:80-199` for Zephyr's sockets, `:201-` for lwIP) into the
features of `rust/Cargo.toml`. Each form is one node body of the image's, over one body of the
second engine. None calls `SessionPump`, `RouterSessionTask` or `group_drive`
(`git grep` of the three in `deploy/zephyr-admin-node` and in the `wz-session-mcu` modules
below matches nothing); every one calls `session_drive` or `owned_session`.

| form (features) | node body of the image | second-engine bodies it calls |
|---|---|---|
| heap admin node (`heap`, `Cargo.toml:44`; lwIP `net-lwip-mac` `:116` or Zephyr sockets `net-zephyr-sockets` `:95`) | `rust/src/lib.rs:333` `run`, `:367` `AdminNode::new` | `wz_session_mcu::admin_node::AdminNode` (`crates/wz-session-mcu/src/admin_node.rs:52-55`: `owned_session`, `session_drive::{SessionDriveConfig, SessionRole}`), `wz::runtime_coop::owned_session::OwnedSetLinks` (`lib.rs:43`), `session_runtime` (`lib.rs:45`), `admin_host` (`:83`), `connect_manager` (`:91`) |
| heap client node (`client-node`, `:81`) | `lib.rs:504` `run_client`, `:531` `ClientNode::new` | `wz_session_mcu::client_node::ClientNode` (`client_node.rs:30-31`, `:255-256`: `owned_session::{owned_actions, spawn_owned_session}`, `session_drive::SessionLinks`) |
| fixed node over lwIP datagrams (`fixed-memory`, `:167`) | `rust/src/fixed_node.rs:385` `run` | `wz::session_lwip::slot_node::SlotAdminNode` (`fixed_node.rs:61`), `session_host::SessionHost` (`:60`), `datagram::{lwip_ip_stack, LwipBody, LwipPump}`, `listener::SessionListener`, `connect_manager`, `admin_fixed`, `admin_host`, `app_layer` (`:49-62`); `session_drive::{pump_task_cell_bytes, PumpSlots}` (`:42`); `session_slot` (`:68`), `slot_observer` (`:72`); `slot_dial::EventsOf` (`:76`) |
| fixed node over lwIP streams (`fixed-tcp`, `:192`) | `rust/src/fixed_tcp.rs:504` `run`, `:476` `AcceptingAdminNode::new` | `wz_session_mcu::slot_admin::AcceptingAdminNode` (`:65`), `slot_dial::SessionFactory` (`:66`), `slot_host::SessionHost` (`:67`), `run_arena` (`:64`), `connect_manager`, `admin_fixed`, `admin_host`, `app_layer` (`:55-63`); `wz_session_lwip::stream::{LwipTcpDial, LwipTcpListen, LwipTcpStack}` (`:53`); `ip_stack::IpAcceptor`, `session_drive::{pump_task_cell_bytes, PumpSlots, SlotStack}`, `session_runtime`, `stream_link`, `udp_link` (`:34-38`); `session_slot`, `slot_observer` (`:45`, `:49`) |
| fixed admin node over Zephyr's TLS (`fixed-admin`, `:255`) | `rust/src/fixed_admin.rs:653` `AcceptingAdminNode::new` | the same `slot_admin`, `slot_dial`, `slot_host`, `run_arena`, `connect_manager`, `admin_fixed`, `admin_host`, `app_layer` (`:71-81`); `ip_stack::IpTlsAcceptor`, `session_drive::PumpSlots` (`:52-55`); `session_slot`, `slot_observer` (`:63`, `:67`) |
| fixed client (`fixed-client`, `:207`; `subscribe` `:222`, `batching` `:278`, `heap-storage` `:92`) | `rust/src/fixed_client.rs:187` | `wz_session_mcu::slot_node` (`:53-56`), `slot_client::Listening` (`:50`), `slot_dial` (`:51`), `run_arena` (`:57`); `session_drive::pump_task_cell_bytes`, `stream_link::NoDial` (`:43-45`); `session_slot` (`:48`) |
| fixed getter (`get`, `:227`) | `rust/src/fixed_get.rs` | `wz_session_mcu::slot_getter` (`:21`), `app_layer::GetError` (`:20`) |
| fixed client over TLS or DTLS (`tls` `:234`, `dtls` `:244`) | `rust/src/fixed_tls.rs`, `fixed_dtls.rs` | `ip_stack::IpStack` (`fixed_tls.rs:20`), `dtls_slot::DtlsStack` and `stream_link` (`fixed_dtls.rs:21-22`) |

The board's own pieces are no engine's and are shared with the cooperative image already:
`rust/src/mac_cyt4bf.rs` (compiled by `deploy/zephyr-capi-pico/rust/src/lib.rs:42-44` and
`deploy/zephyr-pico-compare/rust/src/lib.rs:33` through `#[path]`), `src/trng_cat1c.c`,
`src/clock_cat1c.c` and `boards/kit_t2g_b_h_lite/eth0_rmii_pins.c` (compiled by
`deploy/zephyr-capi-pico/CMakeLists.txt:80-92`). `mac_lan865x.rs` and `spi_cyt4bf.rs` are the
second interface's and the probe's (section 2, D8).

## 2. Each duty of the image on the cooperative engine

The cooperative engine's Zephyr port is `crates/wz-capi-pico/src/coop_host.rs:222-302`
(`zephyr_host`): its links are `IpLinks<ZephyrUdpSocket, ZephyrTcpDial, NoDial, NoGroups,
LinkCount>` (`:233-239`), its clock, random source and wall clock Zephyr's (`:257-263`).

| duty | where the image does it | on the cooperative engine |
|---|---|---|
| D1 a session dialled over `udp/` and `tcp/` | `slot_dial`, `owned_session` (section 1) | has: `coop_host.rs:244-256` (`ZephyrUdpSocket`, `ZephyrTcpDial`), `deploy/zephyr-capi-pico` |
| D2 a session accepted on `udp/` | `listener::SessionListener`, `slot_admin` | has: `crates/wz-capi-pico/Cargo.toml:232` `peer`, `:1376` `udp-listen` (`crates/wz-capi-coop/Cargo.toml:513`, `:524`) over `ZephyrUdpSocket`'s bind (`crates/wz-runtime-zephyr/src/net.rs:817`, `:828`) |
| D3 a session accepted on `tcp/` | `LwipTcpListen` (`fixed_tcp.rs:53`) | not reached: `ZephyrTcpDial`'s listener is `NoListen` (`crates/wz-runtime-zephyr/src/stream.rs:470`) though `ZephyrTcpListener` implements `StreamListen` (`:534`, `:580`); the lwIP twin is stage 2's G3 |
| D4 upstream's admin space under the node's zid: GET of its sessions and links (HW.1, HW.4) | `wz-session-mcu`'s `admin_host`, `admin_status` | not reached: the engine's admin space is built with `std` (`crates/wz-capi-coop/Cargo.toml:1383-1397`: `std`, `wz-admin`, `wz-host-net`), which `os-zephyr` has not (`crates/wz-capi-pico/Cargo.toml:153-162`); the C library's `admin-space` is pico's `@/<zid>/pico/**` (`:914-918`) |
| D5 a write of `connect/endpoints` that dials what it names (HW.2, HW.3) | `admin_host::host_connect_writes_fixed` (`fixed_node.rs:53`) | the body is written, under `std` alone: `crates/wz-capi-coop/src/admin_space/config.rs:86`, `:92` (D4) |
| D6 `status/connect` and a group refused as `multi_link_group` (HW.5, HW.6) | `crates/wz-session-mcu/src/admin_status.rs:141`, `:467` | not reached: no key `status/connect` in `wz-capi-coop` or `wz-capi-pico`; the refusal's word is the core's (`crates/wz-session-core/src/transport_refusal.rs:343`) |
| D7 the lifecycle verbs and their sealed commands (`fixed-admin`) | `wz-session-mcu`'s `admin_fixed`, `connect_manager::Commanders` (`fixed_admin.rs:278-333`) | not reached: the verdict is the core's (`crates/wz-session-core/src/lifecycle_node.rs:4-15`, `sealed-commands` `crates/wz-session-core/Cargo.toml:1432`) and only `wz-session-mcu` binds it (`crates/wz-session-mcu/Cargo.toml:86-110`); no caller in `wz-capi-coop`, `wz-capi-pico` or `wz-capi-port` |
| D8 the secure channel: a `tls/` listener and dial, a `dtls/` dial | `fixed_admin.rs:82-84`, `fixed_tls.rs`, `fixed_dtls.rs` over Zephyr's Mbed TLS | not reached: `tls-mbedtls` is a host's (`crates/wz-capi-coop/Cargo.toml:1246-1253`: `host-sys`, `vendored`; `crates/wz-capi-pico/Cargo.toml:1904`: `os-host`), `link-dtls` follows it (`crates/wz-capi-coop/Cargo.toml:1276`, `crates/wz-capi-pico/Cargo.toml:1933`) |
| D9 lwIP on the onboard MAC (every HARDWARE row, section 3) | `net_lwip.rs`, `wz-session-lwip` | stage 2 (`docs/design/coop-os-lwip-port.md`, G1 to G8); on Zephyr's own stack the same MAC is `deploy/zephyr-eth-wzmac`, which `deploy/zephyr-capi-pico` builds |
| D10 the transmit pool and the receive pool: frames encoded and lent in place in non-cacheable slots (HW.26 to HW.35) | `tx-pool`, `rx-pool` (`Cargo.toml:128`, `:136`) over `wz-link-lwip` | not reached: over Zephyr's stack the driver copies each received frame into a packet (`deploy/zephyr-eth-wzmac/wz_zeth_driver.c:98` `net_pkt_write`); over lwIP it is stage 2 |
| D11 a second interface, 10BASE-T1S (HW.8 to HW.25, a BUILT row) | `mac_lan865x.rs` as lwIP's second netif | not reached: the port binds every interface of one stack (`coop_host.rs:265-273`) and no Zephyr driver of the LAN865x is in the tree |
| D12 the console lines the verdicts read: READY and `stack: peak N of M bytes` (HW.0, HW.7) | `fixed_node.rs:474`, `:482-494` (`StackWatch`); `lib.rs:402`, `:411` | the C library prints none: the program prints its READY line (`deploy/zephyr-pico-compare/src/main.c:103`, a client's), and the memory report is another line (`deploy/zephyr-common/Kconfig.wz:188`); the verdict reads `STACK_PREFIX` (`scripts/lib/admin_node_verdict.py:506`) |
| D13 the clients' query, subscription and get (`zephyr-client-fixed*`) | `slot_node`, `slot_getter` | has: the C library's `queryable`, `query` (`crates/wz-capi-pico/Cargo.toml:353-356`), the program of `deploy/zephyr-capi-pico`; kit keys `zephyr-wz-pico-queryable` and `-st` (`scripts/kit-lane.sh`, `image_spec`) |
| D14 the QEMU board (`mps2/an385`, Layer Qza) | the heap admin node over Zephyr's sockets | not reached: `deploy/zephyr-capi-pico/boards` holds the kit's overlay alone, and its MAC feature is the kit's (`deploy/zephyr-capi-pico/rust/src/lib.rs:12-17`) |

## 3. The verdicts and how each is given again

The board table (`deploy/zephyr-boards.json`) holds nine rows of the app. A row is HARDWARE only
when a ledger entry quotes a run that printed every step it names, with the image's sha256
(`deploy/zephyr-admin-node/HARDWARE_VERDICT.md:1-22`, `:226-258`), and
`scripts/lib/zephyr_board_table_gate.py` reads that entry. The steps are one program,
`scripts/lib/admin_node_verdict.py` (`qemu` mode `:2225`, `board` mode `:2247`); the stream steps
are `scripts/lib/admin_node_stream_steps.py`.

| row (`link`) | grade | steps | record | the form |
|---|---|---|---|---|
| `ethernet-qemu-lan9118`, `mps2/an385` | QEMU | HW.0 to HW.7 under QEMU | Layer Qza (`scripts/run-ci.sh:30662-`) | heap admin node, Zephyr sockets |
| `rmii-dp83825i` | HARDWARE | HW.0 to HW.7 | Round 3098 | heap admin node, lwIP |
| `rmii-dp83825i-tx-pool` | HARDWARE | HW.26 to HW.30 | Round 3270 | heap admin node, lwIP, `tx-pool` |
| `rmii-dp83825i-rx-pool` | HARDWARE | HW.31 to HW.35 | Round 3270 | heap admin node, lwIP, `rx-pool` |
| `rmii-dp83825i-fixed` | HARDWARE | HW.0 to HW.7, HW.26 to HW.35 | Round 4362 | fixed node, lwIP datagrams, both pools (kit key `zephyr-fixed`) |
| `rmii-dp83825i-fixed-tcp` | HARDWARE | HW.0 to HW.7, HW.36 to HW.44 | Round 4341 | fixed node, lwIP streams (kit key `zephyr-fixed-tcp`) |
| `mikrobus-spi-probe`, `10base-t1s`, `zeth-sockets-client-fixed` | BUILT | (HW.0 to HW.25 named by the T1S row) | Layer Qzb (`scripts/run-ci.sh:30833-`) | probe, T1S, fixed client |

The kit's other images (`zephyr-client-fixed`, `-batching`, `-get`, `-tls`, `zephyr-client-heap`,
`zephyr-admin-fixed-tls`) are held by `scripts/kit-lane.sh`'s rows of the stack gate, the resource
budget (`deploy/resource_budget.json`), the text budget (`deploy/text_budget.json`) and the compare
matrix (`deploy/upstream_parity.json`, read by `scripts/lib/pico_ceiling_gate.py`), built kitless
by Layer Qzk (`scripts/run-ci.sh:30969-`).

The commands that give each again, on the cooperative engine:

- **HW.0 to HW.7, the onboard port:** `scripts/kit-lane.sh run <key>` of a node image, which runs
  `admin_node_verdict.py board --node <locator> --host <address> --console <capture> --zenohd
  <zenohd>` (`scripts/kit-lane.sh:1441`, `:1516`). A key of `APP=zephyr-capi-pico` with its program
  is the form `image_spec` already has (`zephyr-wz-pico-queryable`); no node key of that app exists,
  and the steps cannot hold before D4, D5, D6 and D12 are reached: HW.1 to HW.6 are answers of the
  admin space and its write.
- **HW.26 to HW.35, the pools:** `scripts/kit-lane.sh run` of a node image with `POOLS="tx rx"`;
  they read frames lent in place, so they wait on D10.
- **HW.36 to HW.44, the stream:** the same over `tcp/` (`NODE_LOCATOR="tcp/..."`); they wait on D3.
- **The QEMU row:** `bash scripts/run-ci.sh --layer Qza`, which builds `deploy/zephyr-admin-node`
  for `mps2/an385` (`scripts/run-ci.sh:30694`); on the cooperative engine the app it builds is
  `deploy/zephyr-capi-pico`, which waits on D14.
- **The BUILT rows and the kitless images:** `bash scripts/run-ci.sh --layer Qzb` and `--layer
  Qzk`; a row whose `app` is `zephyr-capi-pico` is built by the same lane.
- **The table:** `python3 scripts/lib/zephyr_board_table_gate.py` over the new rows, each citing a
  ledger entry of its own run with the image's and the launcher's sha256; the old rows' records
  stay what they are, the records of images no longer built.

## 4. What is deleted, and what each case is held to

Deleted when every row of section 3 holds on the cooperative engine:

- **The image's own Rust**, 4,112 lines: `rust/src/lib.rs` (992), `fixed_admin.rs` (735),
  `fixed_tcp.rs` (554), `fixed_node.rs` (523), `fixed_client.rs` (473), `net_lwip.rs` (406),
  `fixed_get.rs` (146), `fixed_dtls.rs` (89), `net_zephyr.rs` (83), `fixed_tls.rs` (69),
  `channel_arena.rs` (42), with `lwip-port/`, the overlays of the forms and `wz_axes.cmake`. The
  board's pieces of section 1 stay, as the cooperative image compiles them.
- **`wz_session_mcu::client_node`** (557 lines): this image is its one caller outside its crate
  (`git grep` of `wz_session_mcu::client_node`).
- **The rest of the second engine this image calls has other callers**, which stage 4 waits on as
  well: `slot_admin` (486 lines: `wz-session-lwip`, `deploy/mcu-admin-node`,
  `deploy/zephyr-admin-loopback`), `slot_host` (347), `slot_dial` (450), `slot_node` (2,388),
  `slot_client` (1,034: `deploy/host-slot-node`, `deploy/zephyr-admin-loopback`), `slot_getter`
  (977: `deploy/host-slot-node`), `admin_node` (967), `connect_manager` (4,041), `admin_fixed`
  (2,071), `admin_host` (695), `admin_status` (863), `app_layer` (795, also `wz-capi-coop`'s
  tests, `crates/wz-capi-coop/src/tests.rs:67`), `run_arena` (104), `decision_log` (214); in
  `wz-runtime-coop`, `owned_session.rs` (1,104), `session_drive.rs` (8,169), `session_runtime.rs`
  (1,297), `dtls_slot.rs` (598); in `wz-session-core`, `session_slot` (803) and `slot_observer`
  (6,087). `wz-session-mcu` is not deleted whole by any image's move: `wz-capi-coop` names its
  `group_drive` (11 uses), and `cargo tree -p wz-capi-pico -e normal -i wz-session-mcu` finds it in
  the default form and in none built `--no-default-features --features os-zephyr`.

Bytes and RAM:

- **`nostd`, `pdef`, `api`, `ship` (the landing's verdict):** target 0, flash and RAM. None links
  the image's own code; `wz_session_mcu::client_node` is reached by no form of `wz-capi-pico`
  (`wz-capi-coop` names `group_drive` alone). Measured: none, as no step has a tip.
- **The node images on the cooperative engine (HW.0 to HW.7, HW.26 to HW.44):** no measurement.
  No such image exists before D4 to D12, and zenoh-pico has no node of this surface to hold it to
  (its admin space is `Z_FEATURE_ADMIN_SPACE`'s read-only documents, off in the compare image,
  `deploy/zephyr-capi-pico/CMakeLists.txt:36-48`). Its target is the image it replaces: the fixed
  node's committed figures, static chain 10,304 bytes and peak stack 13,736 over datagrams, 11,160
  and 13,240 over streams (`deploy/resource_budget.json`, `zephyr-fixed`, `zephyr-fixed-tcp`), and
  RAM no larger; neither has a text row.
- **The client images:** the cooperative image is `zephyr-wz-pico-queryable` and `-st`, which have
  no committed text or resource row, and the compare run (`deploy/upstream_parity.json`, run
  `20261031T063515`) predates them: no measurement. Its target is the compare matrix's reference,
  zenoh-pico's single-threaded arm (text 144,844, flash 146,464, RAM 115,316 in that run), and the
  fixed client's own figures it replaces (text row 142,448, static chain 1,936, peak stack 2,608,
  `deploy/text_budget.json`, `deploy/resource_budget.json`).
- **The secure-channel images (`zephyr-client-fixed-tls`, `zephyr-admin-fixed-tls`):** no
  measurement, as D8 is not reached.

## 5. The steps

1. **The client images on the cooperative engine.** The client rows of the kit (`zephyr-client-fixed`,
   `-batching`, `-get`, `zephyr-client-heap`) are given by `zephyr-wz-pico-queryable` and `-st`
   with the program's query, subscription and get (D13), measured by `scripts/kit-lane.sh compare`
   and held by the compare matrix. Deletes `fixed_client.rs`, `fixed_get.rs`, the heap client
   (`lib.rs:504-`) and `wz_session_mcu::client_node`.
2. **The node on Zephyr's stack.** D4, D5, D6, D12 and D2 reached for `os-zephyr`; a node key of
   `APP=zephyr-capi-pico` in `image_spec`; the QEMU row (D14) and HW.0 to HW.7 on the kit over
   Zephyr's stack, recorded as new rows. Deletes the heap admin node (`lib.rs:333-465`) and
   `net_zephyr.rs`.
3. **The node on lwIP.** After stage 2's port: HW.0 to HW.7, HW.26 to HW.35 (D10) and HW.36 to
   HW.44 (D3) on the onboard MAC, recorded as new rows. Deletes `fixed_node.rs`, `fixed_tcp.rs`,
   `net_lwip.rs`, `lwip-port/`.
4. **The secure channel.** D7 and D8 for `os-zephyr`, then `zephyr-admin-fixed-tls` and
   `zephyr-client-fixed-tls` again. Deletes `fixed_admin.rs`, `fixed_tls.rs`, `fixed_dtls.rs`,
   `channel_arena.rs`, and with the last form the image's Rust crate whole.

The T1S and probe rows (D11) are BUILT and hold no hardware verdict; whether they move or go is the
coordinator's decision, as is the order of steps 2 to 4.
