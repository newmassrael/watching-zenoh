# The layers of the workspace and the hooks of its programs

Status: reference, 2026-12-10.

The table is `deploy/crate_layers.toml`; the gate is
`scripts/lib/crate_layer_gate.py` (`--check`, `--selftest`, `--hook-of SYMBOL`). Nothing here
was built; the findings are the gate's reading of the manifests, of `cargo tree` for each form
and of the sources.

## 1. What went wrong, and why it is a class

A C program linked against the zenoh-c library of the tokio engine with the identity door
(`identity-make`) found `_critical_section_1_0_acquire` and `_release` undefined. The door reads
back a certificate and a key. To do so it named the whole rustls channel crate and the POSIX
port's file reader. Each of the two names the cooperative runtime, which takes a
`critical-section` section unless its program states that one context of execution reaches it
(`single-context`). The tokio form states nothing, links no implementation, and a `cdylib` links
with the two symbols undefined: the C program's linker is the first to say so.

No step of that chain was wrong locally. What was missing is a rule about the whole, of three
parts, each the textbook one:

- **Layers.** Dependencies point from the less stable to the more stable, so the workspace is a
  stack and an edge goes down (the Acyclic and the Stable Dependencies Principles). A crate that
  only reads a file stands below every runtime and cannot reach one.
- **Hooks are chosen by the program.** What a program has exactly one of (an allocator, a panic
  handler, a critical section, a kernel's functions) is needed by libraries and filled by the
  program's last crate, as Rust does for `#[global_allocator]`, `#[panic_handler]` and
  `critical_section::set_impl!`. A library states the need; it never fills it, and never waives
  it for the program.
- **Features only add.** Cargo unifies a crate's features over the graph, so a feature that
  refuses another (a `compile_error!` on a union) breaks the program in which two dependents that
  each chose well meet.

## 2. The layers

Bottom first; an edge inside a layer is a `[[peer]]` row of the table. A runtime-free layer reaches
no async runtime (`runtimes` of the table) through any crate, with every feature on. A layer that
chooses is a program's last crate: it alone may fill a hook or waive a need. A build-only crate is
named only as a build-dependency.

| rank | layer | kind | members |
|---:|---|---|---|
| 0 | `sys` | runtime-free | `lwip-sys`, `freertos-sys`, `zephyr-sys`, `zenoh-pico-sys`, `wz-host-sync`, `wz-dgram-dest`, `wz-link-cause`, `wz-own` |
| 1 | `provider` | runtime-free | `wz-msvc-runtime`, `wz-cdylib-runtime` |
| 2 | `foundation` | runtime-free | `wz-codecs`, `wz-keyexpr-match`, `wz-runtime-core`, `wz-abi-stamp`, `wz-heap`, `wz-command-seal`, `wz-quic`, `wz-switchboard-schema`, `wz-workload`, `wz-tls-pem`, `wz-library-abi`, `wz-plugin-abi`, `wz-volume-abi`, `wz-platform`, `zenoh-result` |
| 3 | `core` | runtime-free | `wz-session-core` |
| 4 | `service` | runtime-free | `wz-session-control`, `wz-app-schema`, `wz-app-frame`, `wz-node-time`, `wz-ext-pubsub`, `wz-routing-graph`, `wz-access-control`, `wz-router-core`, `wz-auth`, `wz-admin`, `wz-storage`, `wz-capture`, `wz-tls-record`, `wz-statechart-bridge`, `wz-open-plan`, `wz-capi-port` |
| 5 | `host` | runtime-free | `wz-shm-host`, `wz-host-net`, `wz-packet-socket`, `wz-library-host`, `wz-storage-filesystem`, `wz-storage-volumes` |
| 6 | `runtime` |  | `wz-runtime-coop` |
| 7 | `driver` |  | `wz-runtime-posix`, `wz-runtime-zephyr`, `wz-runtime-freertos`, `wz-tls-rustls`, `wz-tls-mbedtls`, `wz-link-quic`, `wz-link-lwip`, `wz-driver-tokio`, `wz-eth-mac-lan9118`, `wz-eth-mac-cyt4bf`, `wz-oa-tc6`, `wz-eth-lan865x`, `wz-spi-scb`, `wz-mcu-clock`, `wz-mcu-stack` |
| 8 | `engine` |  | `wz-session-mcu`, `wz-session-lwip`, `wz-capi-coop`, `wz-runtime-tokio` |
| 9 | `preset` |  | `zenoh-collections`, `zenoh-buffers`, `zenoh-keyexpr`, `zenoh-macros`, `zenoh-protocol`, `zenoh-codec`, `zenoh-runtime`, `zenoh-core`, `zenoh-shm`, `zenoh-sync`, `zenoh-task`, `zenoh-util`, `zenoh-config`, `zenoh`, `zenoh-ext` |
| 10 | `abi` |  | `wz-capi-c`, `wz-capi-pico` |
| 11 | `application` |  | `wz`, `wz-rest`, `wz-storage-host`, `wz-mesh-client`, `wz-analyze`, `wz-ap-demo-app`, `wz-switchboard-example` |
| 12 | `artifact` | chooses | `wz-capi-pico-lib`, `wz-capi-open-table`, `wz-capi-pico-ext`, `wz-capi-dissect`, `wz-capi-replay`, `wz-replay`, `wz-plugin-example`, `wz-volume-example`, `wz-ap-demo` |
| 13 | `test` | chooses | `wz-codecs-test-support`, `wz-session-core-test-support`, `wz-runtime-tokio-test-support`, `wz-host-test-support`, `wz-packet-fixtures`, `wz-session-wire-fixtures`, `wz-integration-tests`, `wz-host-interop-tests`, `wz-mcu-session-acceptor`, `wz-mcu-multicast-e2e`, `wz-e2e-harness`, `wz-e2e-pubsub`, `wz-e2e-queryable`, `wz-e2e-zget`, `wz-e2e-liveliness`, `wz-e2e-liveliness-token`, `wz-e2e-declare-observer`, `wz-e2e-silent-peer`, `wz-e2e-admin-probe`, `wz-conformance-suite`, `wz-conformance-ut`, `wz-conformance-ut-c` |
| 14 | `tool` | build-only | `wz-cdylib-build`, `wz-codegen-build`, `wz-conformance-build`, `wz-decl-build`, `wz-switchboard-codegen` |

The table agrees with `tools/wz-verify`'s `layer_direction_gate` (the server layer above the
session core; `wz-platform` and `wz-heap` below it). `zenoh-result` stands in the foundation
layer and not with its family: it is an error type over `anyhow` and names nothing of the family,
and the shared-memory host layer stands on it.

## 3. The hooks

| hook | needed by (when the need holds) | filled by | counted by |
|---|---|---|---|
| `critical-section` | `wz-runtime-coop` (waived by `single-context`); `wz-platform` without `std` or `os-sys`; `wz-mcu-clock`; `portable-atomic` with `critical-section` on a 32-bit embedded target | `critical-section/std`, `cortex-m/critical-section-single-core`, `posix_image_no_heap!`, `zephyr_image!`, `zephyr_image_no_heap!`; `wz-platform/image-stand-in` in tests only | the gate |
| `wz-os` | `wz-platform` without `std` or `os-sys` (its kernel arm) | the image's C glue (`wz_os_zephyr.c`, `CONFIG_WZ_OS`); `wz-platform/image-stand-in` in tests only | the gate |
| `wz-pico-board` | `wz-capi-pico` with `os-zephyr` | the image's C glue (`wz_pico_os_zephyr.c`, `CONFIG_WZ_PICO_OS`) | the gate |
| `global-allocator` | every crate with `alloc` | `c_library_runtime!`, `zephyr_image!`, an image's own `#[global_allocator]` | rustc |
| `panic-handler` | every program without `std` | `c_library_runtime!`, `posix_image_no_heap!`, the Zephyr macros, an image's own | rustc |

A need's `unless` is a form of the crate that takes another path (the host's own lock under
`std`), which any crate may select. Its `waived_by` is a statement about the whole program, which
only the program may make. The two hooks rustc counts are in the table for the rule that a library's own code fills
neither; they name no symbol, since rustc's names for them are its own.

## 4. The findings

On `origin/main` with the identity material split from the channel (`wz-tls-rustls`'s
`channel` feature), the gate found 33: 1 repaid (R1), 32 held by `[[accepted]]` rows
with the item that repays them. A row whose finding is gone fails as STALE, so the list only falls.

| item | rule | findings | what it is | repaid by |
|---|---|---:|---|---|
| R1 | UNFILLED | 1 | `wz-capi-c` with `identity-make`, tokio form: the door's file reader (`wz-runtime-posix::file`) links the cooperative runtime, whose section nothing fills | repaid: the reader is `wz-host-file`, in the host layer, and the door names it |
| D1 | CHOSEN-BELOW | 6 | `single-context` is a crate feature, turned on by the defaults of `wz-capi-coop`, `wz-capi-c`, `wz-capi-pico` and `zenoh` and by `wz-mesh-client`'s choice of the engine: the statement holds for every runtime of the program, not only the engine's. `zenoh` cannot leave the choice to its program: upstream's opens a session with the default features, and an engine without the feature takes a critical section that program does not link; `zenoh-ext`'s default is upstream's, which turns `zenoh`'s on | the section a type of each runtime (`sync.rs`'s `LockKind` gains it, chosen by the runtime's owner): the cells `src/cs.rs` guards, the tasks' (`executor.rs`), the timers', the held gates' and the links', are generic over it, the wakers' vtables with them; the `critical-section` one stays an image's and the engine names the one that takes no lock; and the feature removed |
| D2 | UPWARD, RUNTIME | 4 | `wz-shm-host` stands on `zenoh-shm` and `zenoh-core`, which link tokio through `zenoh-runtime`; with shared memory on, `wz-runtime-coop` links tokio | a segment layer below the engines that names no runtime |
| T | EXCLUSIVE | 3 | `runtime-tokio` against the MCU platforms of `wz` | the tokio exit (its lane owns `wz-runtime-tokio`) |
| D3 | EXCLUSIVE | 2 | `wz-capi-c`'s `os-host` refuses `transport_serial` and `transport_unixpipe` | the cooperative engine carrying the two links |
| D4 | EXCLUSIVE | 13 | `wz-capi-pico` carries its program's selections (host, Zephyr or lwIP on FreeRTOS, the threads arm of its header, the TLS backend) and what a platform cannot carry as refusals | the platform a port the artifact fills; a capability a platform lacks refused by the build key at the artifact |
| D5 | EXCLUSIVE | 1 | `wz-tls-mbedtls`'s heap and session-slot forms | the slot form a type its caller chooses |
| D6 | EXCLUSIVE | 3 | the facade `wz` selects the platform and the C ABI preset | the facade only re-exporting; the artifact names the platform and the preset |

The items D1 to D6 are debts for the register; T is the tokio exit's.

## 5. The last evidence: the built library

The gate reads what will be built. What was built is read by
`scripts/lib/shipped_names.py --imports`, against `deploy/library_imports.json`: a built C
library leaves its program only the symbols its row states. The two tables meet in the hook
symbols: a symbol a row leaves to the program is one of a `[[hook]]`'s `symbols`
(`crate_layer_gate.py --hook-of` names it), and the form of that library states who fills it.
Once both tables are on main the gate asserts the inclusion.

## 6. Another workspace

The gate takes the table by path (`--table`), and the table names its workspace's manifest from the
root it names, relative to the table's own directory. A repository that builds a library of these
crates writes a table of its own (its layers over its own crates, the hooks it needs, its forms),
and runs `crate_layer_gate.py --check --table <its table>` with this repository's `scripts/lib`.

## 7. What the gate does not see

- A public item a feature removes (`#[cfg(not(feature = ...))]` on a `pub` item): additivity of
  the public surface needs the surface of each form, which is rustdoc's JSON of a build, not a
  reading of the sources. The gate holds the refusals (`compile_error!`) and leaves this to a
  lane that builds.
- A cfg atom a target triple does not answer is unknown, and a fill under it counts as filled: a
  form names its target where that matters.
- A hook filled inside a macro is seen where the program expands a macro the table names; a macro
  of another name that fills one is the program's own code to the gate and is not counted.
