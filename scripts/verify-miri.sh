#!/usr/bin/env bash
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#
# verify-miri.sh -- the interpreter's lane of the measured verification, the command `miri` of
# scripts/verify.sh, whose header says what a UNIT, a TEST and each variable is:
#
#   bash scripts/verify-miri.sh [UNIT...] [-- TEST...]
#
# It is a program of its own because each unit is keyed by all its program names, and the coverage
# gate, the C programs and the resolution of the C library's profile name most of the tree.

set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
plan_py="$here/lib/miri_units.py"
# shellcheck source=scripts/lib/verify-units.sh
source "$here/lib/verify-units.sh"

interpret() {
    toolchain miri rust-src
    select_args "$@"
    read_units miri none "${named[@]}"
    # Strict provenance: a pointer made from an integer has none, and a read through it is refused,
    # so a place is reached only from a pointer that carries the provenance of what it points into;
    # a unit `test_lane` reads as permissive runs without it.
    local -x MIRIFLAGS="-Zmiri-ignore-leaks -Zmiri-strict-provenance"
    case "${WZ_MIRI_BORROWS:-stacked}" in
        stacked) ;;
        tree) MIRIFLAGS+=" -Zmiri-tree-borrows" ;;
        *)
            echo "verify.sh: WZ_MIRI_BORROWS is stacked or tree, not '${WZ_MIRI_BORROWS}'" >&2
            exit 2
            ;;
    esac
    echo "verify.sh: miri -- MIRIFLAGS=$MIRIFLAGS"
    # The interpreter's standard library, built once into a directory of this lane's own and handed
    # to every unit. Left to each `cargo miri test`, each unit checks the shared default one, and
    # a build of it by another run on the machine refuses this one ("a concurrent sysroot build
    # with different settings").
    local sysroot
    if ! sysroot="$(cd "$repo_root/crates" && MIRI_SYSROOT="$build_home/miri-sysroot" \
        cargo "+$channel" miri setup --print-sysroot)" || [[ -z "$sysroot" ]]; then
        echo "verify.sh: the interpreter's standard library did not build" >&2
        return 1
    fi
    local -x MIRI_SYSROOT="$sysroot"
    test_lane miri cargo "+$channel" miri test --locked --target-dir "$build_home/miri"
}

interpret "$@"
