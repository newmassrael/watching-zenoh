#!/usr/bin/env bash
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#
# R5007 (no register item) -- wz-builds.sh: the builds of this tree's own programs that a test reads as a fixture and a lane
# builds too, stated once: scripts/run-ci.sh sources this, and scripts/build-wz-fixture.sh, the
# recipe of those fixtures (scripts/lib/fixtures.toml, store "cargo"), runs the same functions. So
# a test run by itself and the lane that runs it read one product, built by one command, in one
# target directory, where cargo's own fingerprint decides whether anything is built again.
#
# The caller has run wz_artifact_root_init (scripts/lib/artifact-root.sh), so WZ_ARTIFACTS names
# the artifact root, and runs from the checkout's root.

# wz_build_package <package> <target dir> [<features>]: a binary package of the workspace with its
# default features and `<features>` (a comma list), into a target directory of its own, so no build
# of the same package at another feature set is replaced by it.
wz_build_package() {
    local -a features=()
    [[ -n "${3:-}" ]] && features=(--features "$3")
    (cd crates && cargo build -p "$1" "${features[@]}" --target-dir "$2" --quiet)
}

# wz_fixture_features: the features a test asks a package fixture for (`WZ_FIXTURE_FEATURES`, a
# comma list), each once and sorted, so one set has one spelling and one directory.
wz_fixture_features() {
    local -a words=()
    IFS=',' read -r -a words <<<"${WZ_FIXTURE_FEATURES// /}"
    [[ ${#words[@]} -gt 0 ]] || return 0
    printf '%s\n' "${words[@]}" | sed '/^$/d' | LC_ALL=C sort -u | paste -sd, -
}

# wz_package_fixture_dir <package>: the target directory of the form of a package fixture asked for:
# crates/target/fixtures/<package> for its default features, and for a set of features the same
# name with the first 12 hex digits of the set's SHA-256 after a `+`.
wz_package_fixture_dir() {
    local features digest
    features="$(wz_fixture_features)"
    if [[ -z "$features" ]]; then
        echo "$WZ_ARTIFACTS/crates/target/fixtures/$1"
        return 0
    fi
    digest="$(printf '%s' "$features" | sha256sum)"
    echo "$WZ_ARTIFACTS/crates/target/fixtures/$1+${digest:0:12}"
}

# wz_build_declared_node <node> <dir>: the node `<node>` declares, packaged for this host by
# `wz_package.py` as a deployer receives it, into `<dir>` (its executable at `<dir>/bin/declared-node`).
# The packager refuses a directory that holds anything, so the last package is removed first; cargo's
# fingerprint keeps the build itself from running again.
wz_build_declared_node() {
    rm -rf "$2"
    python3 scripts/lib/wz_package.py --platform linux-x86_64-glibc --artifact declared-node \
        --node "$1" --out "$2"
}

# wz_build_hold_a_listener <target dir>: the `hold_a_listener` example of a pico build that listens
# (`os-host` with `peer`), the node a client-only build and the real zenoh-pico dial (Layer C1co,
# `crates/wz-integration-tests/tests/it/files/pico_dials_a_wz_listener.rs`). In the multi-threaded
# arm so its read task accepts. The node is the one its clients dial, so it answers their
# Interests: a client's publisher sends only once the node has answered its write filter's
# Interest, and zenoh-pico's `z_pub` waits on that answer for ever. The answer is the session's
# `interest-answer` policy, off in zenoh-pico's own session
# (`vendor/zenoh-pico/src/session/interest.c` @ `// Nothing to do on unicast`), so the build states
# it on (`WZ_POLICY_INTEREST_ANSWER`) with the `interest-answer` feature that carries it.
wz_build_hold_a_listener() {
    (cd crates && WZ_POLICY_INTEREST_ANSWER=on cargo build -p wz-capi-pico --no-default-features \
        --features os-host,peer,multi-thread,link-udp,query,queryable,liveliness,interest-answer \
        --example hold_a_listener --target-dir "$1" --quiet)
}

# wz_build_dial_a_listener <target dir>: the `dial_a_listener` example, the wz session that dials a
# zenoh-pico node that listens (Layer C1co,
# `crates/wz-integration-tests/tests/it/files/wz_pico_abi_dials_a_pico_listener.rs`), in the
# multi-threaded arm so its read task advances the session.
wz_build_dial_a_listener() {
    (cd crates && cargo build -p wz-capi-pico --no-default-features \
        --features os-host,multi-thread,link-udp,query \
        --example dial_a_listener --target-dir "$1" --quiet)
}

#
# The pico twin of C1bl. R311y391 made pico's `z_open(listen=unixpipe/..)` REJECT at
# bind (a single-connection acceptor cannot feed the mesh loop); R311y392 made the
# acceptor multi-client, so `BoundListener::supports_mesh_multi_peer` flipped `true`
# and `drive_listen`'s guard no longer rejects -> z_open returns Z_OK, a listening pico
# session over unixpipe. This lane's discriminator flipped with it (now asserts Z_OK;
# RED if the guard's verdict is reverted). `transport-link-unixpipe` is a SUPERSET
# feature (not a zenoh-pico-native link -- real pico has no unixpipe; the north star is
# a composable superset of zenoh-full + zenoh-pico), off-default: without it the
# `unixpipe/` scheme still parses but bind_locator returns a feature-gated Unsupported
# at bind. This is the ONLY lane compiling the unixpipe_listen_multiclient
# discriminator + reaching a real BoundListener::Unixpipe through the pico C ABI. Step
# 1 runs it under an EXPLICIT transport-link-unixpipe; step 2 clippy-gates the same
# feature `--all-targets`. R311y406 — steps 3+4 are the pico quic-listen cert twin:
# `quic_listen_cert` (z_open(listen=quic/) + the native Z_CONFIG_TLS_LISTEN_* cert keys
# binds) under transport-link-quic + clippy gate.
#
# R311y413 — HOSTED on ci.yml's feature-gates job.
#
# R2275 (item 615): the two test arms used to end in `| grep -qE`, which threw the run's output
# away on success AND on failure — the lane printed nothing at all (SILENT in hosted run
# 33568402673, jobs 6 and 22, and at every local observation), and a red gave the reader a bare
# rc with no libtest line to look at. The words of the cooperative engine's reference build of
# the pico drop-in, from the reference header `$1`: its features (`wz_config.py --features pico
# --engine coop`) with the host's secure channel, rustls (`transport-link-tls`), in the place of
# the Mbed TLS one that the header's `Z_FEATURE_LINK_TLS` maps to (`tls-mbedtls`, the channel of
# the MCU images): a host's tls/ link is rustls's (docs/design/tokio-engine-exit.md, decision 3).
# Layers E and Z build one artifact path from it, so the two name one channel; a header without
# the link names neither.
pico_coop_reference_features() {
    local words head feature
    # Not `features`: shellcheck reads one name across every function, and other lanes hold the
    # feature list in a string of that name.
    local -a listed kept=()
    words="$(python3 scripts/lib/wz_config.py --features pico --engine coop "$1")" || return 1
    head="${words%%--features *}"
    if [[ "$head" == "$words" ]]; then
        echo "$words"
        return 0
    fi
    IFS=, read -ra listed <<< "${words#*--features }"
    for feature in "${listed[@]}"; do
        [[ "$feature" == tls-mbedtls ]] && feature=transport-link-tls
        kept+=("$feature")
    done
    local IFS=,
    echo "${head}--features ${kept[*]}"
}

# The pico C library of zenoh-pico's reference header, the build the drop-in legs of Layers E, E5,
# E10, M, S and Z link (`PicoLibraryForm::Reference` in wz-integration-tests), in its own directory
# (`pico_library_dir reference`): its features with the host's secure channel
# (`pico_coop_reference_features`), the policies zenoh-pico built from the header runs
# (`--env pico`), and the C library's crate without `std` (`pico_nostd_args`). The lanes build
# one artifact path from this one line, so none replaces the build another links with one at
# another feature set. Run from the checkout's root.
pico_build_coop_reference() {
    local reference_header coop_features reference_env nostd_args
    local -a coop_lib_args
    nostd_args="$(pico_nostd_args)" || return 1
    reference_header="$WZ_ARTIFACTS/target/zenoh-pico-build/zenohpico/include/zenoh-pico/config.h"
    coop_features="$(pico_coop_reference_features "$reference_header")" || return 1
    reference_env="$(python3 scripts/lib/wz_config.py --env pico "$reference_header")" || return 1
    read -ra coop_lib_args <<< "$(pico_lib_args "$coop_features")"
    # shellcheck disable=SC2086 # the cargo arguments, policies and limits are words on purpose
    (cd crates && env $reference_env cargo build -p wz-capi-pico-lib "${coop_lib_args[@]}" \
        $nostd_args --target-dir "$(pico_library_dir reference)" --quiet) || return 1
    wz_library_leaves_nothing "$(pico_library_dir reference)/$(rust_host_triple)/capi-nostd/libwz_capi_pico.so"
}

# wz_library_leaves_nothing <library>: a C library a program links leaves it no symbol to define
# (`shipped_names.py --imports`): every strong symbol it leaves undefined is one a library it needs
# defines. A link-time hook of a crate of its graph that no crate implements (`critical-section`'s)
# would refuse every program that links it, so a build that leaves one is refused where it is made.
wz_library_leaves_nothing() {
    python3 scripts/lib/shipped_names.py --imports "$1"
}

# The directory under the artifact root a form of the pico C library is built into, by the word a
# lane states it with (`WZ_PICO_LIBRARY_FORM`, `PicoLibraryForm` in wz-integration-tests, which
# reads the same directories): `reference`, the build of the reference header
# (`pico_build_coop_reference`), and `default`, the C library's crate with its default features
# (`pico_build_default`). Each its own, so a leg never reads one where its lane built the other.
pico_library_dir() {
    case "$1" in
        reference) echo "$WZ_ARTIFACTS/crates/target/wz-capi-pico-coop" ;;
        default) echo "$WZ_ARTIFACTS/crates/target/wz-capi-pico-default-nostd" ;;
        *)
            echo "pico_library_dir: '$1' names no form of the pico C library" >&2
            return 1
            ;;
    esac
}

# The pico C library with its default features, the build a program that names no feature gets,
# into its own directory (`pico_library_dir default`). It has no `std` form: the C library's crate
# without `std` (`pico_nostd_args`). Run from the checkout's root.
pico_build_default() {
    local nostd_args target
    nostd_args="$(pico_nostd_args)" || return 1
    target="$(pico_library_dir default)" || return 1
    # shellcheck disable=SC2086 # the cargo arguments are words on purpose
    (cd crates && cargo build -p wz-capi-pico-lib $nostd_args --target-dir "$target" --quiet) || return 1
    wz_library_leaves_nothing "$target/$(rust_host_triple)/capi-nostd/libwz_capi_pico.so"
}

# The directory under the artifact root wz's pico C library of one of zenoh-pico's header arms is
# built into (`pico_build_arm`), by the suffix build-zenoh-pico-cli.sh gives that arm's CMake
# directory: `st`, `default`, `local`, `mcdecl`, `reth`, `integration`. Each its own, because
# each build is `libwz_capi_pico.so` (`PicoHeaderArm` in wz-integration-tests reads the same).
pico_arm_dir() {
    case "$1" in
        st | default | local | mcdecl | reth | integration)
            echo "$WZ_ARTIFACTS/crates/target/wz-capi-pico-$1-coop"
            ;;
        *)
            echo "pico_arm_dir: '$1' names no header arm of zenoh-pico" >&2
            return 1
            ;;
    esac
}

# wz's pico C library of one header arm (`pico_arm_dir`), the build a program compiled against
# that arm's headers links: pico's arms differ in the size of structs a C program allocates, so a
# program links the build of its own arm. The features are the ones the arm's config.h states
# (`wz_config.py --features pico`, on the cooperative engine), the environment the policies and
# limits zenoh-pico built from that header runs (`--env pico`), and the C library's crate without
# `std` (`pico_nostd_args`), the one form the library has. The header is the zenoh-pico
# fixture's. Run from the checkout's root.
pico_build_arm() {
    local target header features arm_env nostd_args
    local -a lib_args
    target="$(pico_arm_dir "$1")" || return 1
    nostd_args="$(pico_nostd_args)" || return 1
    header="$WZ_ARTIFACTS/target/zenoh-pico-build-$1/zenohpico/include/zenoh-pico/config.h"
    features="$(python3 scripts/lib/wz_config.py --features pico --engine coop "$header")" || return 1
    arm_env="$(python3 scripts/lib/wz_config.py --env pico "$header")" || return 1
    read -ra lib_args <<<"$(pico_lib_args "$features")"
    # shellcheck disable=SC2086 # the cargo arguments, policies and limits are words on purpose
    (cd crates && env $arm_env cargo build -p wz-capi-pico-lib "${lib_args[@]}" $nostd_args \
        --target-dir "$target" --quiet) || return 1
    wz_library_leaves_nothing "$target/$(rust_host_triple)/capi-nostd/libwz_capi_pico.so"
}

# The cargo words that build the pico C library (`wz-capi-pico-lib`) from the words of a build of
# the ABI crate (`--no-default-features --features a,b`, as `wz_config.py --features pico`
# prints them): each feature named through the library's dependency on the ABI crate (`abi/`).
pico_lib_args() {
    local word next="" lib_words=()
    # shellcheck disable=SC2086 # the cargo arguments are words on purpose
    for word in $1; do
        if [[ "$next" == features ]]; then
            word="abi/${word//,/,abi/}"
            next=""
        elif [[ "$word" == --features ]]; then
            next=features
        fi
        lib_words+=("$word")
    done
    echo "${lib_words[*]}"
}

# The cargo words that build the cooperative engine's pico C library, which has no `std` form
# (docs/win-budget/std-heap.md, S1): the `capi-nostd` profile and its configuration, for the
# host's own target, so it lands in `<target dir>/<host>/capi-nostd/`, where
# wz-integration-tests looks for it (`pico_cdylib_candidates`).
# A profile that unwinds cannot build it. Run from `crates/`.
pico_nostd_args() {
    local host
    host="$(rust_host_triple)" || return 1
    echo "--profile capi-nostd --config .cargo/capi-nostd.toml --target $host"
}

# The host's own target triple, as rustc names it: the directory under a target directory that a
# build naming the host as its target (`--target`) puts its products in.
rust_host_triple() {
    local host
    host="$(rustc -vV | sed -n 's/^host: //p' | tr -d '\r')"
    if [[ -z "$host" ]]; then
        echo "  rustc named no host target" >&2
        return 1
    fi
    echo "$host"
}

# THE ZENOH-C ABI'S LIBRARY (wz-capi-c) in the forms the lanes and the tests read. Every form is
# one file name, `libwz_capi_c.so`, so each has a target directory of its own: in one directory
# they would replace each other, and which form a test read would depend on the order the lanes
# ran in.

# The instruments of the observation plane, and the other doors whose C consumers link the oracle
# form, ride on every oracle form. They add doors under wz's own `wz_capi_c_` prefix and no type,
# so no arm's layout moves, and the symbol census, which counts only upstream's four prefixes,
# does not see them. `layout-doors` is the report the footprint legs read the library's types
# through.
WZ_CAPI_C_PLANE="clock-source,event-ring,supervision,resource-snapshot,identity-make,lifecycle-doors,switch-doors,segment-sender,rx-callback-offload,time-base,e2e-sender,config-verdict,group,layout-doors"

# wz_capi_c_engine: the engine of the oracle form. The caller names it in `WZ_CAPI_C_ENGINE`
# (tokio or coop); unnamed, it is the cooperative engine, the one Layer C1cc compares the drop-in
# on, so a test run by name reads the form its lane reads.
wz_capi_c_engine() {
    echo "${WZ_CAPI_C_ENGINE:-coop}"
}

# wz_capi_c_oracle_header: the zenoh-c configuration header whose arm the oracle form is built in.
# It is the prefix the caller names (`WZ_ZENOH_C_PREFIX`), else the `zenoh-c` fixture's. That is
# the prefix the twice-and-diff tests compile and compare against (`zenoh_c_locations`), because
# the oracle's headers decide the struct sizes a program is compiled against.
wz_capi_c_oracle_header() {
    echo "${WZ_ZENOH_C_PREFIX:-$WZ_ARTIFACTS/target/zenoh-c}/include/zenoh_configure.h"
}

# wz_capi_c_over_default: what the oracle form adds to the crate's default features, as a comma
# list: the arm's features, then the plane. The capability-doors test reads this list.
#
# The arm has TWO axes, not one (R311y540 measured the second): `Z_FEATURE_UNSTABLE_API` moves 2
# of the types wz declares and `Z_FEATURE_SHARED_MEMORY` moves 8, so reading only the first would
# build the wrong library the moment a lane is pointed at an SHM oracle, and the failure would be
# a SIZE mismatch, a corrupted caller frame rather than a link error. The rule is the
# declaration's (deploy/wz-config.toml, the zenoh-c rows that name a macro), read by
# `wz_config.py --drop-in-features c`, which a consumer that builds the drop-in for its own
# installed zenoh-c calls too. It ADDS the arm's features to the default, which sits at the
# origin of both axes (open-debt item 616; `zenoh_c_archive_arm.py` holds the rule to every arm).
# A missing header is a failure: the oracle it belongs to was asked for first.
wz_capi_c_over_default() {
    local header arm
    header="$(wz_capi_c_oracle_header)"
    if [[ ! -f "$header" ]]; then
        echo "wz-builds: no zenoh-c configuration header at $header to choose the arm by" >&2
        return 1
    fi
    arm="$(python3 scripts/lib/wz_config.py --drop-in-features c "$header")" || return 1
    arm="${arm#--features }"
    arm="${arm//wz-capi-c\//}"
    echo "${arm:+$arm,}$WZ_CAPI_C_PLANE"
}

# wz_capi_c_oracle_words: the cargo words of the oracle form: the engine's, then the features over
# the default.
wz_capi_c_oracle_words() {
    local engine over engine_words=""
    engine="$(wz_capi_c_engine)"
    over="$(wz_capi_c_over_default)" || return 1
    case "$engine" in
        tokio) ;;
        coop) engine_words="$(python3 scripts/lib/wz_config.py --default-on-engine c coop)" || return 1 ;;
        *)
            echo "wz-builds: WZ_CAPI_C_ENGINE='$engine' names no engine of the zenoh-c ABI (tokio or coop)" >&2
            return 1
            ;;
    esac
    echo "${engine_words:+$engine_words }--features $over"
}

# wz_capi_c_oracle_dir: the target directory of the oracle form, named by its engine and a digest
# of its cargo words, so each form has a directory of its own and the same form finds its
# directory again.
wz_capi_c_oracle_dir() {
    local words digest
    words="$(wz_capi_c_oracle_words)" || return 1
    digest="$(printf '%s' "$words" | sha256sum)"
    echo "$WZ_ARTIFACTS/crates/target/fixtures/wz-capi-c-oracle/$(wz_capi_c_engine)-${digest:0:12}"
}

# wz_build_capi_c_oracle: the oracle form, and beside it `capabilities-on`, the features it adds
# to the default, which the capability-doors test reads.
wz_build_capi_c_oracle() {
    local words dir
    words="$(wz_capi_c_oracle_words)" || return 1
    dir="$(wz_capi_c_oracle_dir)" || return 1
    echo "  wz-capi-c oracle form: $words"
    # shellcheck disable=SC2086 # the cargo words are words on purpose
    (cd crates && cargo build -p wz-capi-c $words --target-dir "$dir" --quiet) || return 1
    wz_library_leaves_nothing "$dir/debug/libwz_capi_c.so" || return 1
    wz_capi_c_over_default >"$dir/capabilities-on"
}

# wz_build_capi_c_default <target dir>: the crate's default features and no other, zenoh-c's own
# default build, the form a claim about a capability left off is read from.
wz_build_capi_c_default() {
    (cd crates && cargo build -p wz-capi-c --target-dir "$1" --quiet) || return 1
    wz_library_leaves_nothing "$1/debug/libwz_capi_c.so"
}

# wz_build_capi_c_lifecycle <target dir>: the default with the two doors a lifecycle client calls,
# both off by default.
wz_build_capi_c_lifecycle() {
    (cd crates && cargo build -p wz-capi-c --features lifecycle-doors,identity-make \
        --target-dir "$1" --quiet) || return 1
    wz_library_leaves_nothing "$1/debug/libwz_capi_c.so"
}
