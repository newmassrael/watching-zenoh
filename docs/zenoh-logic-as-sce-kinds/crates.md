# Census slices by crate

Status: reference, 2026-12-18.

Every crate under `crates/` is either read by a census slice or left out with a
reason. A crate that is in neither place is a crate the census has not looked at,
and nobody can tell from the slices alone. `scripts/lib/logic_census_coverage_gate.py`
holds this table to the tracked tree: a crate with no row, a row naming no crate,
a slice that does not name its crate, and an exclusion without a reason are each
a failure. The files of the crates a slice reads are held one level down, in
`files.md`.

The `Where` column holds the slices that read the crate (`S1, S2`), or
`excluded: <kind>`, where the kind is one of `test`, `build`, `binding`,
`example`, `analyzer`, `measurement` and `facade`.

| Crate | Where | Reason |
|---|---|---|
| `freertos-sys` | excluded: binding | FFI declarations of the FreeRTOS kernel; the scheduler it binds is the platform, and S9 reads the wz runtime over it. |
| `lwip-sys` | excluded: binding | FFI declarations of lwIP; S9 reads the wz session and links over it. |
| `wz` | excluded: facade | The top-level facade: re-exports and the preset feature catalogue, no logic of its own. |
| `wz-abi-stamp` | excluded: build | Writes and reads the ABI stamp an artifact carries as an ELF note; no protocol runs through it. |
| `wz-access-control` | S6 | |
| `wz-admin` | S6 | |
| `wz-analyze` | excluded: analyzer | The analyzer's offline reports; its place in the migration is the open point of section 8. |
| `wz-ap-demo` | S10 | |
| `wz-ap-demo-app` | S10 | |
| `wz-app-frame` | S10, S11 | |
| `wz-app-schema` | S10, S11 | |
| `wz-auth` | S6 | |
| `wz-capi-c` | S8 | |
| `wz-capi-coop` | S7 | |
| `wz-capi-dissect` | excluded: analyzer | The C ABI of the analyzer's dissection; follows `wz-capture`. |
| `wz-capi-open-table` | excluded: facade | The host's library that makes an open table and tells it as text: its C boundary over `wz-capi-pico`'s `open_table::tool`, no logic of its own; S7 reads that module. |
| `wz-capi-pico` | S7, S12 | |
| `wz-capi-pico-ext` | excluded: binding | The doors of `wz-capi-pico`'s additional features compiled again as a library of their own over the core library's C ABI: its sources are `wz-capi-pico`'s door files, which S12 reads there, an import declaration of the core with the helpers that run a call in it (`src/core_view.rs`) and the boundary helpers over it (`src/ffi.rs`). |
| `wz-capi-pico-lib` | excluded: facade | The zenoh-pico C ABI's cdylib and staticlib: it links `wz-capi-pico`'s exports and the runtime a library without `std` needs (`abi::c_library_runtime!`), no logic of its own; S7 and S12 read `wz-capi-pico`. |
| `wz-capi-port` | S7, S12 | |
| `wz-capi-replay` | excluded: analyzer | The C ABI of capture replay; follows `wz-replay`. |
| `wz-capture` | excluded: analyzer | The analyzer (pcap reading, dissection, flow verdicts); its place in the migration is the open point of section 8. |
| `wz-cdylib-build` | excluded: build | Build-script helper that links the C ABI libraries. |
| `wz-cdylib-runtime` | S7 | |
| `wz-codecs` | S9 | |
| `wz-command-seal` | S6 | |
| `wz-codecs-test-support` | excluded: test | Helpers for the generated codecs' tests. |
| `wz-codegen-build` | excluded: build | The build-script door that spawns `sce-codegen`; it produces the generated code and holds none of the protocol. |
| `wz-conformance-build` | excluded: build | Builds the conformance proformas into the test suite. |
| `wz-conformance-suite` | excluded: test | The conformance requirements and proformas, read and held to their formats. |
| `wz-conformance-ut` | excluded: test | The conformance suite's upper tester: the test management protocol's rules, apart from any implementation. |
| `wz-conformance-ut-c` | excluded: test | The conformance suite's upper tester above a C program of an implementation's API family; it links no implementation. |
| `wz-conformance-lt` | excluded: test | The conformance suite's lower tester system adapter: the test link and what the lower tester asks of it; it links no implementation. |
| `wz-conformance-run` | excluded: test | The conformance suite's executor: selects, checks and runs one test case at a time, live or from a record; it links no implementation. |
| `wz-decl-build` | excluded: build | Build-script helper that writes the declaration's Rust outputs into `OUT_DIR`; it reads the declaration and holds none of the protocol. |
| `wz-dgram-dest` | S9 | |
| `wz-driver-tokio` | S7 | |
| `wz-e2e-admin-probe` | excluded: test | An end-to-end test binary. |
| `wz-e2e-declare-observer` | excluded: test | An end-to-end test binary. |
| `wz-e2e-harness` | excluded: test | Scaffolding shared by the end-to-end test binaries. |
| `wz-e2e-liveliness` | excluded: test | An end-to-end test binary. |
| `wz-e2e-liveliness-token` | excluded: test | An end-to-end test binary. |
| `wz-e2e-pubsub` | excluded: test | An end-to-end test binary. |
| `wz-e2e-queryable` | excluded: test | An end-to-end test binary. |
| `wz-e2e-silent-peer` | excluded: test | An end-to-end test binary. |
| `wz-e2e-zget` | excluded: test | An end-to-end test binary. |
| `wz-eth-lan865x` | S9 | |
| `wz-eth-mac-cyt4bf` | S9 | |
| `wz-eth-mac-lan9118` | S9 | |
| `wz-ext-pubsub` | S6, S10 | |
| `wz-footprint-probe` | excluded: measurement | The binary Layer F measures the codec catalog on: calls of the facade's public API under the facade's own features, no logic of its own. |
| `wz-fuzz` | excluded: test | Fuzz targets over the C ABI and over the network ingress, with the packages of its own workspace (`coop-engine`, `pico-ext`, `session-heap`, `session-slot`): harnesses that drive the doors and the decoders, no logic of their own. |
| `wz-heap` | S3, S9 | |
| `wz-host-interop-tests` | excluded: test | Router interop tests for macOS and Windows hosts. |
| `wz-host-file` | S9 | |
| `wz-host-net` | S9 | |
| `wz-host-sync` | S9 | |
| `wz-host-test-support` | excluded: test | The host's free ports and TLS fixtures for the tests of either engine, and what a harness that feeds a session shares with the next; names no engine and pulls in no tokio. |
| `wz-integration-tests` | excluded: test | The merged integration test binaries. |
| `wz-keyexpr-match` | S2, S6 | |
| `wz-library-abi` | S10 | |
| `wz-library-host` | S10 | |
| `wz-link-cause` | S9 | |
| `wz-link-lwip` | S9 | |
| `wz-link-quic` | S9 | |
| `wz-mcu-clock` | S9 | |
| `wz-mcu-multicast-e2e` | S9 | |
| `wz-mcu-session-acceptor` | S9 | |
| `wz-mcu-stack` | excluded: measurement | Paints and reads back the stack of the bare-metal binaries; a measurement, not protocol. |
| `wz-mesh-client` | S10 | |
| `wz-msvc-asan-probe` | excluded: test | The control of the C library's DLL under AddressSanitizer on Windows: a DLL of one global with the library's own entry, whose read past that global the sanitizer must report, in a workspace of its own; no logic of its own. |
| `wz-msvc-runtime` | excluded: binding | The C runtime symbols an MSVC-target library without `std` links in place of Visual Studio's (the memory functions, the stack probe, the DLL entry and the image's initializers it runs, x86's 64-bit helpers): the platform's floor under the pico C library, no protocol runs through it. |
| `wz-node-time` | S7, S9 | |
| `wz-oa-tc6` | S9 | |
| `wz-open-plan` | S4, S5, S7, S10 | |
| `wz-own` | S9 | |
| `wz-package-face` | S10 | |
| `wz-package-slot` | S10 | |
| `wz-packet-fixtures` | excluded: test | Checksum arithmetic for hand-laid test packets. |
| `wz-packet-socket` | S9 | |
| `wz-platform` | S7 | |
| `wz-plugin-abi` | S10 | |
| `wz-plugin-example` | excluded: example | An example plugin of the plugin ABI. |
| `wz-quic` | S9 | |
| `wz-replay` | excluded: analyzer | Capture replay; its place in the migration follows `wz-capture`. |
| `wz-rest` | S10 | |
| `wz-router-core` | S4, S5, S10 | |
| `wz-routing-graph` | S4 | |
| `wz-runtime-coop` | S5, S7, S10, S12 | |
| `wz-runtime-core` | S9 | |
| `wz-runtime-freertos` | S9 | |
| `wz-runtime-posix` | S9 | |
| `wz-runtime-tokio` | S2, S4, S5, S10, S12 | |
| `wz-runtime-tokio-test-support` | excluded: test | Helpers for the tokio runtime's tests. |
| `wz-runtime-zephyr` | S9 | |
| `wz-session-control` | S7 | |
| `wz-session-core` | S1, S2, S3, S5, S6, S7, S10, S11, S12 | |
| `wz-session-core-test-support` | excluded: test | Helpers for the session core's tests. |
| `wz-session-lwip` | S9 | |
| `wz-session-mcu` | S5, S10 | |
| `wz-session-wire-fixtures` | excluded: test | Wire fixtures for the session tests. |
| `wz-shm-host` | S5 | |
| `wz-spi-scb` | S9 | |
| `wz-statechart-bridge` | S9 | |
| `wz-storage` | S6 | |
| `wz-storage-filesystem` | S5 | |
| `wz-storage-host` | S6 | |
| `wz-storage-volumes` | S5 | |
| `wz-switchboard-codegen` | S10 | |
| `wz-switchboard-example` | excluded: example | An example of the switchboard. |
| `wz-switchboard-schema` | S10 | |
| `wz-test-clock` | excluded: test | The clock a test runs a real program on: its keeper, and the C library that answers the program's reads of the time; it holds none of the protocol. |
| `wz-test-panics` | excluded: test | The panic hook that ends a test process when a thread that is no test's panics. |
| `wz-tls-mbedtls` | S9 | |
| `wz-tls-pem` | S9 | |
| `wz-tls-record` | S9 | |
| `wz-tls-rustls` | S9 | |
| `wz-volume-abi` | S10 | |
| `wz-volume-example` | excluded: example | An example storage volume of the volume ABI. |
| `wz-workload` | S10 | |
| `wz-zenoh` | S6 | |
| `wz-zenoh-buffers` | S6 | |
| `wz-zenoh-codec` | S6 | |
| `wz-zenoh-collections` | S6 | |
| `wz-zenoh-config` | S6 | |
| `wz-zenoh-core` | S6 | |
| `wz-zenoh-ext` | S6 | |
| `wz-zenoh-keyexpr` | S6 | |
| `wz-zenoh-macros` | S6 | |
| `wz-zenoh-protocol` | S6 | |
| `wz-zenoh-result` | S6 | |
| `wz-zenoh-runtime` | S6 | |
| `wz-zenoh-shm` | S6 | |
| `wz-zenoh-sync` | S6 | |
| `wz-zenoh-task` | S6 | |
| `wz-zenoh-util` | S6 | |
| `zenoh-pico-sys` | excluded: binding | FFI bindings to the vendored zenoh-pico, used as the wire-interop oracle. |
| `zephyr-sys` | excluded: binding | FFI declarations of Zephyr; S9 reads the wz runtime over it. |
