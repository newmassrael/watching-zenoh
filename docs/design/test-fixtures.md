# Test fixtures: a test provides what it needs, and the lanes use the same door

Status: in progress, 2026-12-14.

Steps A to D are in place for the zenoh-pico oracle and the zenohd routers, the shared-memory
variant included. Step E (choosing less than a lane) is the design of section E.

## 1. The defect

A test that talks to a foreign implementation found it at a path of the tree and, when nothing was
there, panicked with a step for someone else to run ("run scripts/build-zenoh-pico-cli.sh first",
"storage-manager plugin missing ... run scripts/build-zenohd.sh"). The lane that owned the test
built the artifact in a step of its own, or declined when the step had not run. That had three
consequences:

1. One test could not be run by name. Checking six Layer E tests meant running the whole lane.
2. A product built from the same inputs was built again in each worktree and each bx slot.
   `scripts/mcu-speed.sh` refused with "no zenohd at <worktree>/target/zenohd/zenohd" even though
   another worktree of the same machine held that router at the pin.
3. A subagent may not run a lane. So a test that could not provide its own artifact could not be
   judged outside a lane by anyone, and a lane run on a machine without the artifact declined and
   passed having run nothing. `run-ci.sh` now ends such a run on exit 5 (`lane_decline_read.py`,
   `NOWORK_EXIT`). The fixture structure removes the decline itself.

## 2. The structure (textbook: Bazel `data` dependencies, a content-addressed store)

- **A. Declaration.** `scripts/lib/fixtures.toml` names each fixture and gives:
  - its recipe;
  - the inputs that decide what the recipe makes: tracked files, submodule source states, the tools
    it runs, and the variables it reads;
  - the tree paths its consumers read.

  It reuses the existing stores rather than stating their keys a second time. The zenohd routers
  are declared with `store = "oracle"`: `scripts/lib/oracle_store.py` keys them (pinned version,
  toolchain and the steps of `zenohd_recipe.json` that make each), builds them under its lock, and
  copies them into the tree.
- **B. Content-addressed store.** A fixture kept by this program lives at
  `<oracle store>/fixtures/<name>/<key>/`. The key is the sha256 of a manifest of its inputs, so
  every worktree and every bx slot of a machine shares it (`bx.toml` `[view] shared`).
  - An entry is built **in place** under a lock of its key, by the recipe run with
    `WZ_ARTIFACT_ROOT` at the entry. It is built in place because a CMake build records its own
    absolute paths.
  - An entry is read only once its marker holds the key. The marker is written last, so an
    unfinished build is started over.
  - Its products are linked into the tree, at the artifact root, at the paths the consumers
    already read.
  - A fixture built from another's products (`requires`) carries that one's key in its manifest,
    as an action carries its inputs' digests, and the store links that one's products into the
    entry at their paths before the recipe runs and removes the links after it. A store fixture
    cannot require one its store does not key (oracle, cargo).
- **C. A test asks.** `wz_codegen_build::ensure_fixture(name)` runs
  `python3 scripts/lib/fixtures.py ensure <name>` once per process and name. Every resolver of a
  fixture's product calls it first. A fixture that cannot be made fails the test with the reason;
  it is never a skip.
- **D. A lane asks through the same program.**
  - `run-ci.sh` calls `_runci_fixture` at the head of each lane that reads a fixture, and
    `_runci_fixture_unless_named` where a variable may name the caller's own copy.
  - A product still absent after that is a failure (`_pico_fixture_lacks`,
    `_zenohd_fixture_lacks`), not a decline.
  - `build-zenoh-pico-cli.sh` and `install-mbedtls.sh` hand a direct call to the store, so no
    caller can write through a link into an entry that other trees read.

## 3. Inventory

| Fixture | Kept by | Recipe and inputs | Products | Read by |
|---|---|---|---|---|
| `zenoh-pico` | fixture store | `build-zenoh-pico-cli.sh`, `install-mbedtls.sh`, `vendored-oracle.sh`, `artifact-root.sh`; `vendor/zenoh-pico` state; cc, cmake, tar; CC, CFLAGS, LDFLAGS | `target/zenoh-pico-cli{,-mcdecl,-reth,-nofrag}`, `target/zenoh-pico-build{,-st,-default,-local,-mcdecl,-reth,-nofrag,-integration}`, `target/mbedtls` | the pico resolvers of wz-integration-tests, `zenoh_pico_build_root` and `mbedtls_prefix` (wz-codegen-build); lanes C1bp, C1cc, C1cd, C1co, Epico, Ewire, Ero, E, E2, E5, E6*, E7*, E8*, E9 to E15, M, Z, the link-QoS lane |
| `zenohd` | oracle store | `build-zenohd.sh` with `oracle_store.py`, `zenohd_recipe.json`, `zenohd_recipe.py`, `oracle_pin_gate.py`, `ensure_zenohd_at_pin.py`, `upstream_release_distance.py`, `upstream_releases.json` | `target/zenohd/zenohd`, plus the plugins and examples a source build installs beside it | `zenohd_binary`, the example and plugin resolvers, the capi-c example resolvers; lanes Ewirez, M, Z, E5z, C1cd, Qa, Qza, Qzp; `mcu-speed.sh` |
| `zenohd-unixpipe`, `-vsock`, `-shm`, `-stats` | oracle store | the same, with `ZENOHD_<VARIANT>=1` | `target/zenohd-<variant>/zenohd` | their resolvers; Layer Z legs. vsock declines only on a host without `vsock_loopback` |
| `sce-codegen` | oracle store (`sce_codegen_store_entry`) | `build-sce.sh`, `sce-codegen-oracle.sh`, `sce-codegen-store.sh`, `artifact-root.sh` | located by `sce_codegen_binary` (the store entry, else the checkout's build) | `link_emitter_b6.rs`; codegen build scripts (`sce_codegen_ensure`) |
| RocksDB engine | `rocksdb_engine.py` store | `build-rocksdb-engine.sh` | the store entry | the non-default test legs; already per machine |
| `zenoh-c` | fixture store | `install-zenoh-c.sh` (the published archive, arm `unstable-shm`, and the tag's source, each held to the pin's SHA-256), `zenoh-c-oracle.pin`, `artifact-root.sh`; the version and checksum overrides keyed, a handed-in archive or source and the proxies passed unkeyed (`passes`) | `target/zenoh-c` (headers, `libzenohc.so`), `target/zenoh-c-ref` (the source tree and examples) | `zenoh_c_oracle`, `zenoh_c_prefix` and `zenoh_c_shared_library` (a named `WZ_ZENOH_C_PREFIX` with `WZ_ZENOH_C_EXAMPLES` or `WZ_ZENOH_C_REF` first); `zenoh-c-fixture.sh` for lanes M, C1cc, C1cd, C1ce, `install-zenoh-c-arm.sh`, `check-capi-c-opaque-arms.sh`, `pico-compare.sh`; the Python readers through `zenoh_c_archive_arm.oracle_prefix`/`oracle_source` |
| `zenoh-c-unstable` | fixture store, requires `zenoh-c` | `install-zenoh-c-arm.sh unstable` (built from the `zenoh-c` fixture's source, staged in the entry), `zenoh-c-oracle-arm.sh`, `artifact-root.sh`, `upstream_release_distance.py`, `upstream_releases.json`; the `zenoh-c` key; cc, cmake, rustup; CC, CFLAGS, LDFLAGS | `target/zenoh-c-unstable` | lane C1ce (a named `WZ_ZENOH_C_UNSTABLE_PREFIX` first); a direct `install-zenoh-c-arm.sh unstable` asks the store |
| `zenoh-c-opaque-tables` | fixture store, requires `zenoh-c` | `zenoh-c-opaque-tables.sh` (zenoh-c's generator crate built from the `zenoh-c` fixture's source, staged in the entry, in the four ABI arms, with the toolchain release that source names, installed by `install-rust-toolchain.sh` where the account lacks it), `artifact-root.sh`; the `zenoh-c` key; RUSTFLAGS | `target/zenoh-c-opaque` (the four `<arm>.stderr` tables) | `check-capi-c-opaque-arms.sh` (lane C1cc with `WZ_C1CC_OPAQUE_ARMS`, the nightly api-compat-c step; a named `WZ_ZENOH_C_REF` has that tree's tables written by the same recipe); `wz-verify capi_c_abi_provenance` and its hold |
| `wz-ap-demo`, `wz-e2e-*` | cargo store, located (`build-wz-fixture.sh package <package> --where`) | `build-wz-fixture.sh package <package>`: the default features and the form the test names (`WZ_FIXTURE_FEATURES`, a comma list, sorted and made unique) | `target/fixtures/<package>/debug/<package>` for the default form, `<package>+<first 12 of the list's sha256>/` for another, with the list in `features` beside it | `workspace_binary` (a lane's build in `target/{debug,release}` first), `workspace_binary_with` and `wz_ap_demo_binary_with` (the form a test states, never the lane's build); `feature_closure.py` reads the forms tests state (`DEMO_FEATURES`) as builds CI makes |
| `wz-hold-a-listener`, `wz-dial-a-listener` | cargo store | `build-wz-fixture.sh hold-a-listener|dial-a-listener` | `target/fixtures/{hold,dial}-a-listener/debug/examples/...` | the two C1co listener tests (a named `WZ_PICO_*_BIN` first); lane C1co |
| `wz-capi-pico-reference`, `-default` | cargo store, the reference form requires `zenoh-pico` | `build-wz-fixture.sh pico-library <form>` | `target/wz-capi-pico-coop`, `target/wz-capi-pico-default-nostd` | `wz_capi_pico_cdylib_of`; an unstated `WZ_PICO_LIBRARY_FORM` reads the reference form |
| `wz-capi-pico-arm-<arm>` (`st`, `default`, `local`, `mcdecl`, `reth`, `integration`) | cargo store, requires `zenoh-pico` | `build-wz-fixture.sh pico-arm <arm>`: `pico_build_arm`, the features and policies the arm's config.h states | `target/wz-capi-pico-<arm>-coop` | `PicoHeaderArm::wz_cdylib` (`wz_fixture`); lanes E, M and Z ask for it in place of their own builds |
| `wz-declared-node-slot-group` | cargo store | `build-wz-fixture.sh declared-node slot-group` (`wz_package.py --artifact declared-node`) | `target/fixtures/declared-node/slot-group/bin/declared-node` | `wz_declared_group_pico_interop.rs`; lane M's `group-package` leg |
| `pico-forms` | cargo store | `pico-additional-forms.sh` (default feature list), `artifact-root.sh`, `wz_config.py` | `target/pico-forms/{single,split}/...`, `target/pico-forms/include` | `pico_additional_split_wire.rs`; lane Epico |
| `wz-capi-c-oracle` | cargo store, located (`build-wz-fixture.sh capi-c oracle --where`) | `build-wz-fixture.sh capi-c oracle`: the arm read from the oracle's header (`WZ_ZENOH_C_PREFIX`, else the `zenoh-c` fixture, made first) by `wz_config.py --drop-in-features c`, the engine `WZ_CAPI_C_ENGINE` (coop unless named), the observation plane; `wz-builds.sh` | `target/fixtures/wz-capi-c-oracle/<engine>-<digest of the cargo words>/debug/libwz_capi_c.{so,a}` and `capabilities-on` beside the profile | `wz_capi_c_cdylib`, `wz_capi_c_staticlib`, `wz_capi_c_capabilities_on`; lanes C1cc (coop, and tokio for the capability doors), C1ce, C1cd, M (tokio) |
| `wz-capi-c-default`, `wz-capi-c-lifecycle` | cargo store | `build-wz-fixture.sh capi-c default|lifecycle` | `target/fixtures/wz-capi-c-{default,lifecycle}/debug/libwz_capi_c.so` | `wz_capi_c_default_cdylib`, `wz_capi_c_lifecycle_cdylib` (a named `WZ_CAPI_C_LIFECYCLE_LIB` first); lanes C1cc, Z |
| `wz-plugin-example`, `wz-volume-example` | cargo store, located (`build-wz-fixture.sh cdylib <package> --where`) | `build-wz-fixture.sh cdylib <package>` | `target/fixtures/<package>/debug/lib<package>.so` (`.dylib` on macOS) | the plugin loader tests of the zenoh crate and the volume host tests of wz-storage-volumes, `wz_plugin_dynamic_loading_pico.rs`, `apfull_dynamic_volume_pico_interop.rs`; lanes C1bp, C1bv, E14 |
| `wz-capi-c-release` | cargo store | `build-wz-fixture.sh capi-c release`: the default features, release profile | `target/fixtures/wz-capi-c-release/release/libwz_capi_c.so` | `wz_capi_c_release_cdylib` (the throughput differential); lane P |

## 4. What is left, in order

1. **zenoh-c.** Done: the `zenoh-c` fixture, keyed by the installer, the pin and the overrides
   that move what it unpacks. `install-zenoh-c.sh` with neither location named asks the store for
   it, and the lanes M, C1cc, C1cd and C1ce ask before reading, so their declines on an absent
   oracle are failures now. The hosted jobs cache the store entry, not a home-directory install.
   The tests read the oracle through `zenoh_c_oracle` and fail on an absent one; the `unstable`
   arm C1ce measures against is the `zenoh-c-unstable` fixture.
2. **Binaries cargo builds.** Done for the default-feature binaries, the C1co examples and the two
   pico library forms (store `cargo`): the recipe is `scripts/build-wz-fixture.sh`, which runs the
   build `scripts/lib/wz-builds.sh` states and `run-ci.sh` sources, so a lane and a test build one
   thing in one target directory and cargo's fingerprint is the key. Each fixture has a target
   directory of its own, so a test's build never waits on the `cargo test` that runs it. A
   test that needs a binary at a non-default feature set declares that form as a fixture of its
   own (a package fixture is built in the form a test names, above, and Layer M's seven demo
   builds are gone). The example plugin and volume a test loads are fixtures too, so the tests
   that load them no longer step over their subject on a tree where nobody built it. Such a
   library is linked by nothing, so its sources are in no dep-info: the test declares them
   (`data_dir`) beside the fixture it asks for.
3. **Decline classes.** Done for `_runci_skip`: its first word is the class, and the helper and
   `lane_decline_read --audit` (the static gate, script and port) both refuse any other word.
   - environment: hardware, a kernel module, a privilege, a host tool of the machine;
   - not-asked: the caller did not ask for the work (an opt-in, a resume, `--skip-codegen`);
   - legs: the lane's own legs said they ran nothing.

   There is no class for what the tree can build: that is a fixture the lane asks for, and its
   absence afterwards is a failure. So M's absent zenohd, C1ce's absent `unstable` arm and FM's
   absent formal tools (the lane now always runs the pinned, idempotent installer) fail. Left: the
   `_*_unavailable` helpers, which decline on host tools under a `WZ_*_REQUIRE` arming, state
   their class the same way. The sce-codegen of `link_emitter_b6.rs` is the `sce-codegen` fixture,
   and a provenance the test cannot read fails it. The two pico library forms of `pico_additional_split_wire.rs` are
   the `pico-forms` fixture, so `WZ_PICO_FORMS_REQUIRE` is gone. An in-tree recipe (oracle,
   cargo) runs under a lock of its name in the tree, since it replaces its products in place.
4. **The zenoh-c ABI's library.** Done for the oracle form (the oracle's arm and the named
   engine), the default form, the lifecycle form and the release form the throughput
   differential reads (lane P), each in a target directory of its own, so the lanes no longer
   restore a shared path after them.
5. **What a C library leaves its program.** Done: each recipe of wz's C libraries (the zenoh-c
   ABI's oracle, default, lifecycle and release forms, the pico library's reference, default and arm forms)
   reads the library it made with `shipped_names.py --imports`, and any other ELF is held to the
   same rule by `--check`. A strong symbol the library leaves undefined must be bound to a symbol
   version of a library it needs (`elf_facts.unbound_imports`); any other refuses every program
   that links it, so the fixture fails where it is made, with the symbol named. The symbols a
   library leaves to its program on purpose are its row of `deploy/library_imports.json`, and a
   library with no row is refused. First found: the zenoh-c ABI's tokio form with
   `identity-make` left `critical-section`'s hooks, through wz-tls-rustls pulling in the
   cooperative runtime; that crate's identity material is now apart from its channel. Which crate
   may link which, and which link-time hooks a crate needs and another provides, is the crate-layer
   lane's, which extends this table.

## 5. Network fixtures: a test that needs a network states it and runs in its own

### The defect

Layer M's legs meet on IPv4 groups (224.0.0.224 to .241, 239.x) and an IPv6 group, and every one
of them runs on whatever network the host happens to have. On the workstation that ran the lane on
2026-12-09, 40 of 70 legs failed with a Scout or a datagram that never arrived. Hosted runners
behave differently, and the hosted run that reached Layer M (main, 74b76f7324) passed three of
the same legs. Measured there, with nothing of wz involved: a socket joined to 224.0.0.224 and sent
to that group on the same port received nothing in 2 s. `ip route get 224.0.0.224` leaves by the
wired interface, which shares its subnet with a wireless one. So the verdict a leg gives is a
verdict on the host's routing and filtering, not on wz. A test run by name inherits the same host,
so an agent cannot judge such a test outside a lane, or inside one.

`moved-scouting-socket-both-ends` belongs here too. Its first arm pins a fact about
`IP_MULTICAST_ALL`: a wildcard-bound socket receives a group that another socket on the same
device holds. That fact depends on every group sitting on one device, so it is red on the hosted
run, where the groups are not.

### The structure

This is the textbook answer, the same one as the artifact fixtures: a hermetic test environment,
declared by the test. Bazel's sandboxed network and the `requires-network` tag are the model.
zenoh-pico's own CI makes the same move by hand (`ip link set lo multicast on` before its
tests).

- **A network is declared once.** `scripts/lib/fixtures.toml` gains `[[network]]` tables. Each
  gives a name, the function of `scripts/lib/netns-topology.sh` that builds it, and the
  capabilities it needs. `fixtures.py --check` holds each declared function to that script, and
  holds each name a test asks for to the declaration. A network is not content-addressed: it is
  built for each run and torn down after it.
- **The topology has one author.** `netns-topology.sh` already builds the sandbox (`bwrap`, its
  own user and network namespace, `lo` multicast on, a dummy default-route device) and the veth
  pairs of `NetnsPair`. A profile is a function there, and `netns_fixture_exec <network> --
  <command>` runs a command in a fresh stack built by it. Under `bwrap` it needs no sudo. With
  `sudo -n` it uses a named `ip netns` and steps down to the tree's owner, the way
  `NetnsPair::test_inside` already does. It sets `WZ_NET_FIXTURE=<network>`, and inside the
  sandbox `WZ_NETNS_SANDBOX=1`, so that `NetnsPair` builds its pair inside that stack.
- **The test enters it itself.** The door is `wz_codegen_build::enter_network(network,
  &libtest_name!(test), fixtures)`, beside `ensure_fixture`, in the crate every test crate
  already reaches. When `WZ_NET_FIXTURE` already names the network, it returns `Here` and the
  body runs. Otherwise it makes the store fixtures the test lists, then re-runs the same test
  binary on that one test (`--exact <libtest name> --ignored --nocapture`) under
  `netns_fixture_exec`, and fails unless the child ran exactly one test and passed it. A `skip:`
  line counts as not passed, the rule `rerun_tests_inside` already holds. The outer call then
  returns `RanInChild`, and the test returns without running its body a second time.
- **A stack of its own has no route out**, so what a recipe fetches is made before it. A fixture
  whose recipe reaches past the machine says so (`fetches = true`, held by `fixtures.py --check`
  to the text of its script inputs: zenoh-c's download, zenohd's clone, the Mbed TLS archive the
  zenoh-pico build fetches). Inside a network (`WZ_NET_FIXTURE`
  set) a missing one is a failure that names where it is made: the door's list, or in the base
  network the lane's `_runci_fixture` leg. A recipe that builds from the tree and its submodules
  (the SCE) runs inside a network as anywhere, and a fixture cargo builds from this
  tree (store `cargo`) builds offline (`CARGO_NET_OFFLINE`), from the tree and the local
  registry; neither is listed. A test that lists `wz-test-clock` runs on a clock of its own
  there, lists every fixture it reads, and builds none inside.
- **The stack has its own `/sys`.** The sandbox mounts a sysfs of its network namespace, so a
  test that lists the host's devices (`/sys/class/net`) sees the stack's (`wzhost0`), not the
  machine's. A `--net` fixture whose mount fails exits 4; a plain sandbox only warns.
- **No network is a FAIL, on Linux.** The test fails with the reason: no `bwrap`, a policy that refuses a
  user namespace, or no non-interactive sudo. `netns_topology_probe` already words this, and it is
  never a skip. The lane stops probing for it: Layer M's `netns_wrap`, the `netns.probe`
  absence leg and its `environment` decline go away, because each leg is the test itself.

### Profiles

| network | built by | what the stack holds | capabilities |
|---|---|---|---|
| `isolated` (the base) | `netns_net_isolated` | `lo` alone, up, no multicast flag and no route off it. Every test a guarded leg runs through cargo runs here (`_runci_isolated_runner` of `scripts/lib/guarded-test.sh` gives cargo the runner), and a door asked for from it is a fresh stack of its own network | NET_ADMIN |
| `multicast-loopback` | `netns_net_multicast_loopback` | the default-route device `wzhost0` (a dummy, multicast on) carries `224.0.0.0/4` and `ff00::/8`, so every group is on one device, the one an unpinned sender and an unpinned or listed join both use; `lo` multicast on for a program pinned to it | NET_ADMIN |
| `device-beside-loopback` | `netns_net_device_beside_loopback` | `lo` up and `wzdev0` (a dummy, up, with no address and no route): a device a socket can be bound to (`SO_BINDTODEVICE`) that the loopback's traffic never reaches | NET_ADMIN |
| `scouting-interfaces` | `netns_net_scouting_interfaces` | the stack of `multicast-loopback`, `wzhost0` holding `fd00:250:255::1` as well, and `wzbare0` (a dummy, up, multicast on, no IPv4 address): the devices a node is told to scout by, by name or by address | NET_ADMIN |
| `multicast-loopback`, with the test's own pairs | the same, then the test's own `NetnsPair` | the above, plus the namespaces and veth pairs the test builds inside it, with the stack's privilege: the sandbox's capabilities (`WZ_NETNS_SANDBOX=1`), or `sudo -n` where the stack is a named namespace. Not a network of its own: what it adds is built by the test, so no second declaration names it | NET_ADMIN, SYS_ADMIN |
| `multicast-loopback`, with raw sockets | the same | the above, the stack's own `lo` carrying the raw frames; a raw socket is allowed by the stack's privilege, as the pairs are: `CAP_NET_RAW` in the sandbox, `sudo -n` per program where the stack is a named namespace. Not a network of its own, for the same reason | NET_ADMIN, NET_RAW |

Measured on the first tests in it (N2, by name, on the host where Layer M failed): the
groups were first routed to `lo`. A wz scouting responder then saw no Scout, because a scouting
socket joins on the interfaces it lists, and those leave the loopback out, while the sender left by
`lo`. Routed to the default-route device, the join and the send meet. The
`IP_MULTICAST_ALL` arm of `scouting_socket_move_loopback` was red in the network and on the
hosted run, and the network was not why: it pinned a leak that wz no longer has, since a link
socket clears `IP_MULTICAST_ALL` (`wz_dgram_dest::ask_destination`) and a scouting socket binds
its group. It now asserts that neither socket hears another group on a shared port; binding the
scouting socket to the wildcard, or leaving the option on, turns its arm red.

### Which test needs which network (Layer M, 2026-12-09)

| leg(s) | test (crate) | network |
|---|---|---|
| responder-multicast | scouting_responder_multicast (wz-runtime-tokio) | multicast-loopback |
| moved-scouting-socket-both-ends | scouting_socket_move_loopback (wz-runtime-tokio), `IP_MULTICAST_ALL` arm | multicast-loopback |
| multicast-pubsub-loopback(.qos), compressing-group, router-group-face(-stats, -meter), multicast-iface, v6-multicast-membership | multicast_pubsub_loopback (wz-runtime-tokio) | multicast-loopback; IPv6 group; one case reads its device with `ip route get` and one builds a namespace (`+pairs`) |
| host-multicast-roundtrip, demo.scouting-active | multicast_host_roundtrip (wz-runtime-tokio) | multicast-loopback |
| router-hat-answers-a-scout | wz_router_hat_answers_a_scout (wz-integration-tests) | multicast-loopback (`IP_MULTICAST_ALL`) |
| zenohd-to-wz-config-router-scout, scout-to-zenohd, zenohd-to-wz-scout, zenohd-to-wz-router-scout | zenohd_scouts_wz_*_interop, wz_scout_zenohd_interop | multicast-loopback; zenohd is the test's child, so it is in the same stack |
| wz-publisher-to-pico-multicast-zsub, wz-subscriber-from-pico-multicast, group-package.executable, mgrp, pico.mcdecl, pico-multicast-peer-test-on-wz | the pico multicast interop tests | multicast-loopback |
| wz-router-hat-multicast-(ingress-)(federation-)pico-interop, -reach-pico-zsub, departure-witnessed-by-pico, router-lists-a-pico-multicast-member | the router-hat multicast tests | multicast-loopback |
| router-group-put-stays-out-of-its-peer-region, client-multicast-peer-sessions-in-one-process, sessions-file-zenohd-client-group-peer, router-multicast-group-in-its-node-registry / -snapshot | the zenohd group tests and the router registry tests | multicast-loopback |
| zenoh-c-multicast-group-on-wz, zenoh-c-multicast-member-cap | zenoh_c_peer_multicast_on_wz_capi, zenoh_c_multicast_max_sessions_twice_and_diff | multicast-loopback |
| multicast-locator-flag-installs-its-memberships | wz_multicast_locator_flag_installs_its_memberships | multicast-loopback (IPv6 groups) |
| pico-to-wz-join-across-a-namespace, scout-fan-out-reaches-a-second-interface, datagram-link-lost-at-a-failed-write, multicast-ttl-on-the-wire-vs-zenohd, group-session-re-joins-a-re-attached-device | the five `*_netns*` files (eight tests, the ttl file's calibration half among them) | multicast-loopback, with the test's own pairs |
| Layer Z: pico-zscout-legs-hold-in-a-namespace-with-no-default-route-against-a-zenohd; Layer C1cc: the-scouting-legs-hold-in-a-namespace-with-no-default-route | the two no-default-route witnesses, which re-run legs of their files in a namespace they build | multicast-loopback, with the test's own pairs |
| pico-raweth-scenario-on-wz | pico_raweth_on_wz_capi (three tests) | multicast-loopback, with raw sockets. pico_open_failure_on_wz_capi stays out: its `reth/` case is a failed open on both libraries (the test refuses a case the real library opens), so it is no raw-socket leg |
| two-c-abi-peers-share-a-group | `files::groups::` system tests (wz-capi-c) | multicast-loopback |
| cooperative-groups-on-the-host-s-sockets(-one-thread, -pipeline) | `host_group::` unit tests of the library and of its test module (wz-capi-coop) | multicast-loopback |
| group-links-on-one-port-read-their-own-groups, a-member-s-datagram-reaches-another-from-its-own-port | `multicast::tests::` and `group::tests::` unit tests (wz-runtime-posix) | multicast-loopback |
| a-pico-c-abi-session-joins-the-group-its-connect-names | connect_group_roundtrip (wz-capi-pico) | multicast-loopback |
| quic_e2e (Layer C1bd) | a_listen_iface_bind_decides_whether_a_loopback_quic_dial_connects (wz-runtime-tokio) | device-beside-loopback |
| Layer Z: pico-zscout-source-on-wz-capi-matches-the-real-pico-against-a-zenohd, pico-zscout-source-on-wz-capi-reports-every-zenohd-on-the-group | the two zscout legs of pico_c_examples_on_wz_capi_dropin; the no-default-route witness re-runs them in its own stack of the same network | multicast-loopback |
| Layer Z: pico-upstream-api-tests-on-wz, pico-local-delivery-upstream-tests-on-wz | the routed upstream pico programs, which open a default-config client that scouts (all but connectivity, which dials the locator it is handed), and the source-info and admin-space programs under the control (`WZ_PICO_API_ORACLE`) | multicast-loopback |
| Layer Z: wz-gossip-autoconnect-zenohd-interop | the six legs with a third-party zenohd peer, whose flooded locators are its non-loopback ones | multicast-loopback |
| Layer C1cc: the legs of zenoh_c_scouting_twice_and_diff | every test of the file: a node that scouts, one that is found, and one a gossiped listener introduces, whose locators are the stack's non-loopback ones | multicast-loopback |
| Layer C1cc: a-node-scouting-by-an-interface-list-or-name, -on-an-ipv6-group-by-an-ipv6-interface | the two tests of that file that name the interface | scouting-interfaces |
| Layer Z: quic-acceptor-iface | wz_quic_acceptor_honours_listen_iface_against_zenohd | device-beside-loopback |
| clippy.*, demo.*, group-package(.dir), pico.coop-reference, admin-probe.* | builds and checks | none |

This table was read from each test's source (the groups it names, and whether it builds a
`NetnsPair`, opens a raw socket or reads `IP_MULTICAST_ALL`). A test that runs in a profile
states the profile in its own code, so the table is checked by `fixtures.py --check` (step N6),
not kept by hand.

### Steps

1. **N1** (done). The `multicast-loopback` profile and `netns_fixture_exec` in `netns-topology.sh`.
   The `[[network]]` declaration and its check in `fixtures.py`, with selftest. The Rust door
   `wz_codegen_build::network`, with unit tests: the inside/outside decision, the refusal of an
   undeclared name, a child that skipped or ran nothing, and a host with no privilege.
2. **N2** (done, measured by name). The four wz-runtime-tokio scouting tests enter the profile,
   including the `IP_MULTICAST_ALL` arm, and pass in it.
3. **N3** (done for these rows, measured by name). The multicast-loopback rows of wz-runtime-tokio,
   wz-integration-tests (each listing the store fixtures it reads), wz-capi-c's scouting tests,
   wz-capi-pico's `connect_group_roundtrip` and wz-ap-demo's scout role, and the library unit
   tests of wz-capi-coop (`host_group::`) and wz-runtime-posix (`multicast::tests::`,
   `group::tests::`), whose crates take wz-codegen-build as a development dependency. Their
   Layer M legs stay as they are, because the test does the entering. The ignored test of
   `group::tests::` had no leg; it has one now. The Windows host's group test
   (`windows/group.rs`) enters none: the profile is a Linux network namespace.
4. **N4** (done). The tests that build their own pairs enter `multicast-loopback` and build
   them in its stack: the five `*_netns*` files of Layer M and the two no-default-route
   witnesses of Layers Z and C1cc. The three lanes' namespace probes, their `netns_wrap`, the
   `netns.probe` legs and their declines are gone. A lane that wraps nothing still asks a
   machine that can make the stack: `runci_plan.py` gives the `userns-netns` capability to a
   lane whose function runs a test a door lets in, read from how it selects the test
   (`wz_test_args`, a `--lib` filter, the test's name) and from the doors themselves
   (`fixtures.network_doors`, which also refuses a door that names no test by
   `libtest_name!`).
5. **N5** (done). The raweth legs enter `multicast-loopback` and open their raw sockets in its
   stack, with its privilege. Layer M's `sudo`/sandbox probe for them, its `reth_wrap` and its
   two declines are gone, and so is the test's own skip without sudo.
6. **N6.** Enforced by running, not by reading: no static reader can tell a test that opens a
   group from one that parses a group's endpoint or drives a transport of its own (of the 18
   files under `crates/*/tests` that name a group and enter no network, most do the latter). So
   every test a guarded leg runs runs in `isolated`, where a group has no route and no device
   but `lo` is there: a test that opens one without a door fails at the call, and one that does
   not passes, with no list to keep. A door leaves the base stack for a fresh stack of its network
   (in a sandbox by `unshare`, a mount namespace with it for the stack's `/sys`; otherwise as
   from anywhere). A lane with a guarded leg asks `userns-netns` (`runci_plan.py`).
   Measured, by name in the base stack before it was the default: the 18 files' tests pass there
   but the pico ABI's open that scouts (a scout with no route to its group failed at once, inside
   its budget), which has since moved to a scouting group of the test's, and nine of `wz_reads_a_stock_zenohd_config`
   and `apfull_router_reconcile_pico_interop`, which failed on the ambient `wz-ap-demo` build's
   features before they reached the network, so the base stack has not judged them yet; a group pinned to `lo` (`#iface=lo`, an
   interface address of 127.0.0.1) is carried by the stack's own `lo`, so those tests need no door.
   Not covered: a test binary a leg runs by itself rather than through cargo.

## 6. E. Choosing less than a lane

### Today's unit

`verify-once.sh` runs the units of `bx --checks ci` whose digest D(L, t) moved
(`lane_digest.py`). The digest covers:
- the lane's spec;
- its environment;
- every input the dispatch analysis attributes to the lane.

`wz-plan` is the Rust port of that planner, and `wz-plan parity` holds the two equal. The smallest
thing judged is a lane, so a change that one test reads runs every test of its lane.

### The finer unit

A test unit is (crate, test target, test name, form), where the form is the feature set and the
lane environment the lane runs it in. Its digest is

    T(u, t) = H(form, toolchain, C(target, t), Ffile(u, t), K(u, t))

- **C(target, t)** is the compile closure of the test target: the files rustc read, which is the
  dep-info rustc already writes (`target/<profile>/deps/*.d`), not a hand-kept list. The closure
  is shared by every test of the target.
- **Ffile(u, t)** is the module file the test is defined in. `tests/it` is one binary with a
  module per file, so a change to one test file moves only the tests of that file, while a change
  to the library moves all of them.
- **K(u, t)** is the keys of the fixtures the test asks for: `fixtures.py key <name>` for this
  store, and the oracle store's key for the routers. The tests that ask for a fixture are found the
  way `crossimpl_corpus.py` finds foreign artifacts: by the named resolvers a test calls, which is
  why every resolver goes through `ensure_fixture`.
- **Runtime-read files.** A file a test opens at run time by path is not in dep-info. Like a Bazel
  `data` dependency, it is declared. A static gate holds each runtime path a test names (the
  `checkout_root().join(...)` and `artifact(...)` calls) to a declaration, and refuses the
  undeclared one.

### What the key holds besides the files

The dep-info file list alone is not a sound key: the same files compile to another test under
another compiler, configuration or environment. T(u, t) therefore holds, with the files:

- **the toolchain**: `rustc -vV` (release, commit hash, host, LLVM version), not the
  `rust-toolchain.toml` text alone, since a channel name resolves to different compilers;
- **the configuration**: the active features and `--cfg` of every unit of the closure as cargo
  resolved them (the form names the requested features; unification decides the rest);
- **the build environment**: the variables rustc read (`# env-dep:` lines of the dep-info, which
  hold `env!`/`option_env!` reads) and the ones cargo passes to every unit (`RUSTFLAGS`,
  `CARGO_ENCODED_RUSTFLAGS`, the target, the profile);
- **build scripts' declarations**: each build script's `rerun-if-changed` paths and
  `rerun-if-env-changed` variables with their values, as cargo records them in the script's
  output, and a build script that declares nothing is keyed by its whole package directory, as
  cargo itself reruns it;
- **the lock's share**: the `Cargo.lock` entries of the closure's packages (name, version,
  source, checksum), not the whole lock.

A file the result depends on by its existence, not its contents (a search path, a glob, an
`include!` directory, a test that lists a directory) moves the result when a file appears, and
no recorded file changed. Such a dependency is recorded as an existence dependency: the listing
of the directory (names, sorted) is part of the key. A test that reads one without declaring it
is refused by the gate below, in the same way as an undeclared runtime read.

### Runtime reads: the gate, first

Before any key leaves a test unit out, every file a test reads at run time is declared, the
way a Bazel test reads its `data` through its runfiles. The test asks for it through one
resolver, `wz_codegen_build::data("<tree path>")` (a file) or `data_dir("<tree path>")` (a
directory, an existence dependency), which returns its path in the checkout; the literal is the
declaration, so the reader of the key finds it in the source and nothing is kept apart from the
test. A static gate refuses, in test code, a path into the checkout built any other way
(`checkout_root()`, `env!("CARGO_MANIFEST_DIR")` joined with a path, a relative path opened
from the test's directory) and a `data` argument that is not a literal. A product of the tree
is read through `ensure_fixture` (its key is the fixture's), and a scratch directory a test
makes for itself is no read of the tree.

Built so far:

- **The resolver.** `crates/wz-codegen-build/src/data.rs`: `data` and `data_dir` take a
  `&'static str`, refuse a path that is not written from the tree's root (`..`, `.`, a leading
  `/`) and fail the test when the checkout holds no such file or directory.
- **The gate.** `wz-verify runtime_read_gate` (`tools/wz-verify/wz-verify/src/gates/`), run in
  Layer C0 with its selftest. It reads
  every `.rs` file under `crates/` and `deploy/` but build scripts and the resolver's own crate,
  and refuses `env!("CARGO_MANIFEST_DIR")` outside an `include!` family macro or a `concat!` of
  literals, `var("CARGO_MANIFEST_DIR")`, `checkout_root()`, an `fs` open of a relative literal,
  and a `data` call whose argument is not one literal naming a file (a directory for `data_dir`)
  of the tree; a path inside a submodule is held by its gitlink. At its commit it found 31 sites;
  the commits after it move each to a declaration.
- **The reader.** `lane_graph.py` and `wz-plan`'s `rust_items` list the literal of each
  `data("..")` and `data_dir("..")` call (not a method of the same name), and `named_reach`
  follows it from the tree's root, so a lane's key holds the file a declaration names; a
  dependency's test-only declaration counts only where its tests are built.

Declared wider than read, which is safe and costs only reruns:

- A test that asks cargo about the workspace's graph (`cargo tree`, a package built by
  `wz_package.py`) declares `data_dir("crates")`: the graph is read from every member's manifest
  and the lock. A declaration of the graph alone would narrow it.
- The protocol facts of `deploy/wz-config.toml` name files across the crates, and their test
  declares `crates` whole.

Not yet held:

- A declared Python script (`scripts/lib/wz_node.py`) is keyed with the modules it imports from
  its own directory, transitively, and not with the files those modules open; a declared shell
  script is keyed as a file, not with the scripts it sources.
- Python and shell tests under `scripts/` read the tree through their own roots; the gate reads
  Rust only.

### First step: a test lane in parts of one call each

The leg ledger already cuts Layer C0 into parts whose digest reads their own legs alone
(`runci_plan.LEG_PARTED`, `leg_slice`). A test lane whose legs are independent `cargo test`
calls is cut the same way: each leg is a part, a unit of its own (`<lane>:<leg>`), and its key
holds the closure of the crate its call tests, in the feature set it names, and nothing another
leg builds. Layer C1ay is the first such lane (51 legs: the router suite in each feature set,
the session core's counters and retry schedule, the demo's binaries, the clippy forms). A change
to the session core alone moves the legs that build it, and a change to the demo moves only the
demo's legs; before, either reran the whole lane.

This is the unit E narrows below: a leg is one cargo call, the finer unit one test of it. The
remaining test lanes join `LEG_PARTED` one at a time, each after reading that no leg of it uses a
product another leg made without `--after` naming it.

### Second step: a call is keyed by the targets it compiles

A package a call builds itself was keyed whole, its `tests`, `examples` and `benches` with it,
whatever the call compiled. A call now carries its targets (`Ask.targets`, `_targets_of`): the
ones its words name (`--lib`, `--test <target>`, `--bins`, `--examples`), else its subcommand's
own set (`cargo test`: library, binaries, tests and examples; `build`, `check`, `clippy`,
`doc`, `run`: library and binaries). `lane_graph.untargeted` leaves out the files below those
three directories that belong to no target the package's builds compile: the whole directory of
a kind no target of is named, else the places of each target of the kind not named (`tests/u.rs`,
`tests/u/` for `tests/u/main.rs`, a declared `[[test]]` path). What a kept source names is kept
(a `mod` of either kind, a `#[path]`, a string, a declared run-time read), so a module two test
targets share stays with the one compiled. `--all-targets`, a word the reader cannot read (a
variable that may expand to any target), and a target named by a pattern leave every target in.

In C1ay the session core's legs run `--lib`, so a change to that crate's integration tests no
longer reruns them, and the demo's build legs no longer read the demo's tests. A leg whose test
arguments come through `WZ_TEST_ARGS` (`scripts/lib/test_target.sh`) reads the test target of
the file the `wz_test_args` before it names: the target `tests/<name>.rs` is, or the merged
target whose `files/` holds `<name>.rs`. A conditional `wz_test_args`, one of another crate or
one with a computed word leaves every target in.

A call that compiles no target that links the package's dev-dependencies (`Ask.dev`) builds
neither them nor the package's test-only code: `cargo build`, `check`, `clippy`, `doc` or `run`
of the library and binaries, with no test, example or bench target and no test or bench profile.
Its key leaves out the root's dev-dependencies (`feature_closure`) and reads the root as a
dependency is read (`test_free`: no `tests`, `examples` or `benches`, no test-only module,
each source without its test-only items). `cargo test` and `cargo bench` of any target, a
profile the reader cannot read and every target leave both in.

### Third step (design): the tests of a module

A leg part is the smallest unit a plan selects today. Within one test target every test shares
the target's compile closure, so the only finer distinction a key can make is the module file
that defines a test (Ffile above): a change that touches only some module files of a target
moves only the tests those files define. Everything else the target reads (its root, a module
another file names, the library, a dependency, a fixture) moves every test of the target, as
the leg's key does now.

**Which module file is private to its tests.** Rust's privacy rule makes the narrowing sound
without a build: an item that is not `pub` in any form (`pub`, `pub(crate)`, `pub(super)`,
`pub(in ..)`) is visible only in its own module and that module's descendants. A module file F
of a test target is *private* when:
- it declares no item in a `pub` form;
- it exports no macro: no `#[macro_export]` and no `#[macro_use]` on the `mod` that loads it, so
  a `macro_rules!` in F reaches only F's own later text and F's children;
- no kept file names it except by the one `mod` that loads it (`lane_graph` already lists the
  strings, `#[path]` and `include!` targets a file names);
- it is not the target's root.

A change confined to private files P moves exactly the tests whose path starts with the module
path of a file of P (`files::t::` for `tests/it/files/t.rs` under `tests/it/main.rs`). The
prefix also covers F's descendants, which may name F's private items through `super`. A
run-time read declared with `data("..")` in F, and a fixture asked for in F (K above), belong to
F's tests when no other file of the closure names them, and to the whole target when another
file does. A file that is not private, or a change of anything else the leg reads, falls back
to the whole leg. The scanner is `lane_graph.rust_scan`; it gains the `pub`-form and macro reads,
and its Rust port in `wz-plan` gains them too.

**What a plan returns.** The selection is unchanged: `select` and `plan_for_diff` return the
moved units as today, keyed by the same digests, so every reader of today's units keeps working
and bx unit names stay `<lane>:<part>`. `lane_digest.narrow(root, base, head, unit)` then says,
for one moved unit, which of its tests the change moves: `(package, target, module path
prefix)` filters, or None for the whole unit (`--tests UNIT` prints one
`<package>|<target>|<prefix>` line each, and the reason on stderr). It narrows only where every
file whose row differs between the two records is a private module file of a test target under
a package's `tests/`, and nothing else of the record differs (spec, env, gitlinks, lock, the
set of input files). For each such file it also requires that both trees read it as private,
that no text the unit runs and no glob of its entry names it, and that no other Rust input names
it by a string. It must not be a target's root. Every test target that loads it must load it
through `plain_mods` sources, so the module path is read from the file's place
(`lane_graph.module_of`), and a `cargo test` of the unit must run that target. The analysis
records those calls (`Analysis.why["tests"]`). A module's prefix holds its descendants', so a
descendant's filter is dropped. Module files under `src/` (the `#[cfg(test)] mod tests;` files)
are not narrowed yet: a library build of a dependent compiles them too, under another `cfg`.
The filters do not go into the plan line as a field: bx refuses a plan line with a field it does
not know (`PlannedUnit` is `deny_unknown_fields`). Step 3 carries them in the unit's argv
(`runci_plan.py --layer L --part P --tests ...`), which the planner turns into
`WZ_<LANE>_PART_TESTS`.

**Running only those tests.** `verify-once.sh` gives a narrowed part its filters through the
environment, as it gives the part itself (`WZ_<LANE>_PART`): `WZ_<LANE>_PART_TESTS`, one
`<package>|<target>|<prefix>` per line. `_runci_guarded_test` (`scripts/lib/guarded-test.sh`, judged by
`scripts/lib/test_legs.py`), the one door every guarded leg goes through, appends the prefixes of its package and target to the
libtest filter. A leg with a prefix that matches none of its tests is a decline, not a pass. The
leg's own words (its features, `WZ_TEST_ARGS`) are unchanged, so the tests run in the leg's form.

**Receipts.** Each test a narrowed run ran is recorded by the id `<unit> :: <name>`. <name> is
the name `test_legs` already writes (`<package>|<target>|<test path>`), so the test records
(`deploy/test-sets`), a test-case receipt and the red-verification lane's test-case rows name
one test the same way. The key of a test-case receipt is the part's digest with every private
file of P replaced by the file that defines the test (and its own `data` and fixture keys). A
part is passed at a tree when its digest has a pass, or when every test its last whole run
listed has a test-case pass at its own key. The second form is what lets a narrowed run stand
for the part. A test the listing gains since that run has no receipt, so the part runs whole.

**Order of work.**
1. Privacy reading in `rust_scan` and `wz-plan`, red first on each rule.
2. The filters (`narrow`, `--tests`), with the existing part digest unchanged.
3. The filters in the unit's argv and `WZ_<LANE>_PART_TESTS` in `_runci_guarded_test` and
   `test_legs`. `verify-once.sh --plan` shows them. A leg that already passes libtest a filter
   of its own runs the tests both select, not either.
4. Each form leg of the non-default table a unit of its own (below, "A form leg is a unit").
5. Narrowed receipts in `gate_ledger` and the second pass form.

Step 3 as built: `gate_ledger.py units --narrow-base` appends `--tests <filter>` to a moved unit's
argv, and `narrowings` prints them; `runci_plan.py --layer L --tests ...` hands them to the lane
as `WZ_<LANE>_PART_TESTS` (`runci_plan.tests_key`), dropping one the caller's environment held.
`_runci_guarded_test` reads that key of the layer it runs in. `test_legs.py --narrow` keeps, of
what the leg's own listing selects, the tests of its package and of a target a filter names whose
path the filter's prefix starts. A leg's own filter already narrowed that listing, so the result is
the tests both select. The leg then runs them by name with `--exact` in its own form, its own
filters dropped (libtest ORs filters, so keeping them would run the whole filter again). Its
verdict reads the narrowed listing. A leg that lists none of them prints a SKIP. A leg whose package
is not one word of its command runs whole. A narrowed leg leaves no names for the layer's record.
`verify-once.sh --narrow` runs the moved lanes so and writes no receipt; `--plan --narrow` prints
the filters.

Step 5 as built: the second pass form needs no key per test. A narrowed run's receipt sits at the
unit's digest at head and carries `narrowed`: the unit's digest at the merge base (`from`, read with
head's declaration, as `narrow` compared the two) and the filters it ran. `narrow` returned filters
only because every input the two digests differ in is a private module file of a test target, so
every test outside the filters read the same inputs at `from`. Its pass is therefore a pass of the
unit when a pass stands at `from`, itself whole or narrowed, and `gate_ledger.stood` reads it so
wherever a receipt is read (`receipts`, `line_verdict`); with no pass there it reads as
unmeasured, with why, and a chain that returns to a digest it left stands on nothing. A narrowed
failure is a failure. `verify-once.sh --narrow` records the receipts with `record --narrow-base`
and pends no test record, since a narrowed leg prints no names for its layer's.
Steps 1 and 2 touch `lane_graph`, `lane_digest` and `wz-plan`. Steps 3 and 5 touch
`runci_plan`, `test_legs`, `guarded-test.sh`, `verify-once.sh` and `gate_ledger`.

**A form leg is a unit.** A leg of the non-default table (`scripts/lib/nondefault_test_legs.toml`,
Layer C1bnl) builds its package in one feature form and runs its tests there. The lane is one unit
today, so a change that moves any form's input moves the whole lane, and the change tier cannot
afford it: the lane runs at night. The night reds of that lane that the red-verification lane
collected were all of one kind: a fix that moved the input of one form, whose leg runs only at
night (a group build alone, one thread with shared key ids, tables on use, the open plan,
on-use with listen, the app transport's listen without value locks, a build without default
features or threads, the read-team plan, a query without the send lock). Choosing legs by hand
into the change tier answers one red and misses the next. The structure is the one this design
already has for parts: each leg is a part of the lane (`INPUT_PARTED`, as `C1bz` parts by
member), its digest the inputs of that leg alone: the cargo closure of its package under its
feature set (`lane_graph.feature_closure`), the sources its filter's tests are in, and the table
row itself. The change tier runs a leg whose digest the change moved; the night run sweeps every
leg, moved or not. What a leg costs is paid once per input set: a leg whose inputs did not move has
its pass at its digest from an earlier run, by the per-lane landing ruling of 2026-12-10. The red
test of this step is a change that moves the input of one form only (a source under that form's
feature, or its row) and selects that leg, and no other leg of the lane, in the change tier.

As built (step 4). `runci_plan.LEG_TABLE_PARTED` names C1bnl, a lane of `INPUT_PARTED` whose part
is the legs of one build, those of one package and one set of tokens (`row_table.legs_by_part`), which
so compile once: 1,225 legs were 990 builds on 2026-12-27. It is named by the first of them
(`row_table.leg_part`): the package and twelve hex digits of the SHA-256 of the leg's
name, which stays when the leg's rows change. `nondefault_legs.py parts` lists them and
`--only-part` plans the legs of one; run-ci.sh hands the part key to the gate as `WZ_LEGS_PART`,
which refuses it with shards. `lane_digest._leg_narrow` (and `Digester::leg_narrow` in wz-plan)
keys a part by the leg's name and row in place of the table's blob (`LEG_ROWS`), so a row of one
leg moves that leg alone, and by what the leg's build reads (`_leg_reach`): the packages its
form compiles (`feature_closure`, which drops the optional dependencies the form does not turn
on), a dependency without its tests (`test_free`), the package's own tests, and the files a test
declares it reads at run time, whatever package holds them. So a change to a crate's tests moves
the legs of that crate and of no crate that depends on it. Of those packages' sources it leaves
out the modules a `cfg` of a feature the form leaves off gates (`gated_off`): the file a
`#[cfg(feature = "..")] mod name;` loads and the files below it, and a file that opens with such a
`#![cfg]`, as most test files do. It errs to keeping: a feature counts as on when any edge of the
build asks for it (`feature_sets`), a `cfg` this reader cannot decide is met, and a file another
source loads or names stays. A `mod` only a macro's expansion spells is not seen, so this is a
selection the night sweep holds, as the C1bzr part's is.

### How it fits the current pieces

- **lane_digest.py.** A lane whose spec runs `cargo test` with a name filter (the `wz_test_args`
  legs of `run-ci.sh`) is split into its test units. The lane's digest is then the set of
  T(u, t), plus the digest of whatever else the lane does (builds, scripts), so a lane with no test
  legs keeps today's D(L, t). `select` returns test units as well as lanes; `plan_for_paths`
  answers "which tests does this path move".
- **gate_ledger.py receipts.** These are kept per test unit, under T(u, t). A lane is passed at t
  when every unit of it has a pass at its digest and its non-test part has a pass at its own digest.
  A decline is a unit with no pass, so the rule that a lane which ran nothing is not a pass carries
  over unchanged.
- **verify-once.sh.** It runs only the moved units: `cargo test -p <crate> --test <target>
  <name> --exact`, one call per target, all moved names together, inside the lane's form. A
  lane's setup (its fixtures, its demo builds) runs once for its moved units. `--only-red` becomes
  "the units whose latest verdict at their digest is a failure".
- **wz-plan.** It ports the same split, and parity covers the unit list and T(u, t).

The dep-info closure is an over-approximation of what a test reads, which is safe: it can run a
test that did not need to run, never skip one that did. The one under-approximation is the
runtime-read file, which is why it has to be declared and gated before E is turned on.
