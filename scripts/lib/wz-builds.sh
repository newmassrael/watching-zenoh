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

# wz_build_package <package> <target dir>: a binary package of the workspace with its default
# features, into a target directory of its own, so no lane's build of the same package at another
# feature set is replaced by it.
wz_build_package() {
    (cd crates && cargo build -p "$1" --target-dir "$2" --quiet)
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
        $nostd_args --target-dir "$(pico_library_dir reference)" --quiet)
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
    (cd crates && cargo build -p wz-capi-pico-lib $nostd_args --target-dir "$target" --quiet)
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
