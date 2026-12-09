#!/usr/bin/env bash
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#
# build-wz-fixture.sh -- the recipe of the test fixtures that are builds of this tree's own
# programs (scripts/lib/fixtures.toml, store "cargo"):
#
#   bash scripts/build-wz-fixture.sh package <package>     a workspace binary, default features
#   bash scripts/build-wz-fixture.sh hold-a-listener       the listening pico node (Layer C1co)
#   bash scripts/build-wz-fixture.sh dial-a-listener       the dialing pico session (Layer C1co)
#   bash scripts/build-wz-fixture.sh pico-library <form>   the pico C library, reference|default
#
# Each runs the build scripts/lib/wz-builds.sh states, the one the lanes of scripts/run-ci.sh run,
# into the target directory those lanes read. Cargo's fingerprint is the key: a build whose inputs
# have not moved builds nothing, and cargo's lock of the target directory keeps two from building
# it at once. Run through `python3 scripts/lib/fixtures.py ensure <name>`, which holds the tree to
# the products the declaration names.

set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"
# shellcheck source=scripts/lib/artifact-root.sh
source scripts/lib/artifact-root.sh
wz_artifact_root_init "$ROOT" || exit 2
# shellcheck source=scripts/lib/wz-builds.sh
source scripts/lib/wz-builds.sh

refuse() {
    echo "build-wz-fixture: $*" >&2
    echo "  usage: build-wz-fixture.sh package <package> | hold-a-listener | dial-a-listener |" >&2
    echo "         pico-library reference|default" >&2
    exit 2
}

case "${1:-}" in
    package)
        [[ -n "${2:-}" ]] || refuse "package names no package"
        wz_build_package "$2" "$WZ_ARTIFACTS/crates/target/fixtures/$2"
        ;;
    hold-a-listener)
        wz_build_hold_a_listener "$WZ_ARTIFACTS/crates/target/fixtures/hold-a-listener"
        ;;
    dial-a-listener)
        wz_build_dial_a_listener "$WZ_ARTIFACTS/crates/target/fixtures/dial-a-listener"
        ;;
    pico-library)
        case "${2:-}" in
            reference) pico_build_coop_reference ;;
            default) pico_build_default ;;
            *) refuse "pico-library names no form: '${2:-}'" ;;
        esac
        ;;
    *)
        refuse "'${1:-}' is no fixture this recipe builds"
        ;;
esac
