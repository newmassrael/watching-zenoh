#!/usr/bin/env bash
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#
# build-wz-fixture.sh -- the recipe of the test fixtures that are builds of this tree's own
# programs (scripts/lib/fixtures.toml, store "cargo"):
#
#   bash scripts/build-wz-fixture.sh package <package>     a workspace binary, its default features
#                                                          and WZ_FIXTURE_FEATURES (a comma list)
#   bash scripts/build-wz-fixture.sh package <package> --where   where that form is
#   bash scripts/build-wz-fixture.sh cdylib <package>      a workspace package's shared library, its
#                                                          default features, which a test loads
#   bash scripts/build-wz-fixture.sh cdylib <package> --where   where that library is
#   bash scripts/build-wz-fixture.sh hold-a-listener       the listening pico node (Layer C1co)
#   bash scripts/build-wz-fixture.sh dial-a-listener       the dialing pico session (Layer C1co)
#   bash scripts/build-wz-fixture.sh pico-library <form>   the pico C library, reference|default
#   bash scripts/build-wz-fixture.sh pico-arm <arm>        the pico C library of a header arm,
#                                                          st|default|local|mcdecl|reth|integration
#   bash scripts/build-wz-fixture.sh capi-c <form>         the zenoh-c ABI's library,
#                                                          default|lifecycle|release|oracle
#   bash scripts/build-wz-fixture.sh capi-c oracle --where where the oracle form is
#   bash scripts/build-wz-fixture.sh declared-node <node>  the packaged node a declaration names
#   bash scripts/build-wz-fixture.sh upper-tester <id>     the conformance suite's upper tester <id>
#
# Each but `package` and `cdylib` runs the build scripts/lib/wz-builds.sh states, the one the lanes
# of scripts/run-ci.sh run, into the target directory those lanes read; those two are a test's
# alone, so their build is stated here. Cargo's fingerprint is the key: a build whose inputs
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

# wz_build_package <package> <target dir> [<features>]: a package of the workspace with its
# default features and `<features>` (a comma list), into a target directory of its own, so no build
# of the same package at another feature set is replaced by it.
wz_build_package() {
    local -a features=()
    [[ -n "${3:-}" ]] && features=(--features "$3")
    # The guard is for macOS' own bash (3.2), which reads an empty array as unset.
    (cd crates && cargo build -p "$1" ${features[@]+"${features[@]}"} --target-dir "$2" --quiet)
}

# wz_fixture_features: the features a test asks a package fixture for (`WZ_FIXTURE_FEATURES`, a
# comma list), each once and sorted, so one set has one spelling and one directory. None asked for is
# the package's defaults.
wz_fixture_features() {
    local -a words=()
    local asked="${WZ_FIXTURE_FEATURES:-}"
    IFS=',' read -r -a words <<<"${asked// /}"
    [[ ${#words[@]} -gt 0 ]] || return 0
    printf '%s\n' "${words[@]}" | sed '/^$/d' | LC_ALL=C sort -u | paste -sd, -
}

# wz_package_fixture_dir <package>: the target directory of the form of a package fixture asked for:
# target/fixtures/<package> for its default features, and for a set of features the same
# name with the first 12 hex digits of the set's SHA-256 after a `+`.
wz_package_fixture_dir() {
    local features digest
    features="$(wz_fixture_features)"
    if [[ -z "$features" ]]; then
        echo "$WZ_ARTIFACTS/target/fixtures/$1"
        return 0
    fi
    # macOS before 15 has no sha256sum.
    digest="$(printf '%s' "$features" | { sha256sum 2>/dev/null || shasum -a 256; })"
    echo "$WZ_ARTIFACTS/target/fixtures/$1+${digest:0:12}"
}

# wz_host: the kind of host this runs on, which decides how cargo names what it builds.
wz_host() {
    case "$(uname -s)" in
        Darwin) echo macos ;;
        MINGW* | MSYS* | CYGWIN*) echo windows ;;
        *) echo elf ;;
    esac
}

# wz_program_file <package>: the file name cargo gives the binary of <package>, for this host.
wz_program_file() {
    case "$(wz_host)" in
        windows) echo "$1.exe" ;;
        *) echo "$1" ;;
    esac
}

# wz_cdylib_file <package>: the file name cargo gives the shared library of <package>, for this host.
wz_cdylib_file() {
    case "$(wz_host)" in
        macos) echo "lib${1//-/_}.dylib" ;;
        windows) echo "${1//-/_}.dll" ;;
        *) echo "lib${1//-/_}.so" ;;
    esac
}

# wz_say_where <path>: `<path>` as the programs that ask for it open it. This shell's own spelling
# of a Windows path (`/d/a/...`) is one no native program reads.
wz_say_where() {
    if [[ "$(wz_host)" == windows ]]; then
        cygpath -m "$1"
    else
        echo "$1"
    fi
}

refuse() {
    echo "build-wz-fixture: $*" >&2
    echo "  usage: build-wz-fixture.sh package <package> [--where] | cdylib <package> [--where] |" >&2
    echo "         hold-a-listener | dial-a-listener |" >&2
    echo "         pico-library reference|default | pico-arm <arm> |" >&2
    echo "         capi-c default|lifecycle|release|oracle [--where] |" >&2
    echo "         declared-node <node> | upper-tester <id>" >&2
    exit 2
}

# ensure_zenoh_c: the zenoh-c oracle, which a caller that names one (`WZ_ZENOH_C_PREFIX`) has.
ensure_zenoh_c() {
    [[ -n "${WZ_ZENOH_C_PREFIX:-}" ]] || python3 scripts/lib/fixtures.py ensure zenoh-c >/dev/null
}

case "${1:-}" in
    package)
        [[ -n "${2:-}" ]] || refuse "package names no package"
        # The form is the caller's (`WZ_FIXTURE_FEATURES`), so where it is depends on it.
        dir="$(wz_package_fixture_dir "$2")"
        if [[ "${3:-}" == --where ]]; then
            wz_say_where "$dir/debug/$(wz_program_file "$2")"
            exit 0
        fi
        [[ -z "${3:-}" ]] || refuse "package takes --where or nothing after its name, not '$3'"
        features="$(wz_fixture_features)"
        wz_build_package "$2" "$dir" "$features"
        printf '%s\n' "$features" >"$dir/features"
        ;;
    cdylib)
        [[ -n "${2:-}" ]] || refuse "cdylib names no package"
        dir="$WZ_ARTIFACTS/target/fixtures/$2"
        if [[ "${3:-}" == --where ]]; then
            wz_say_where "$dir/debug/$(wz_cdylib_file "$2")"
            exit 0
        fi
        [[ -z "${3:-}" ]] || refuse "cdylib takes --where or nothing after its name, not '$3'"
        wz_build_package "$2" "$dir"
        ;;
    hold-a-listener)
        wz_build_hold_a_listener "$WZ_ARTIFACTS/target/fixtures/hold-a-listener"
        ;;
    dial-a-listener)
        wz_build_dial_a_listener "$WZ_ARTIFACTS/target/fixtures/dial-a-listener"
        ;;
    pico-library)
        case "${2:-}" in
            reference) pico_build_coop_reference ;;
            default) pico_build_default ;;
            *) refuse "pico-library names no form: '${2:-}'" ;;
        esac
        ;;
    pico-arm)
        # The arm is refused by pico_arm_dir when it names none.
        pico_build_arm "${2:-}"
        ;;
    capi-c)
        case "${2:-}" in
            default) wz_build_capi_c_default "$WZ_ARTIFACTS/target/fixtures/wz-capi-c-default" ;;
            lifecycle) wz_build_capi_c_lifecycle "$WZ_ARTIFACTS/target/fixtures/wz-capi-c-lifecycle" ;;
            release) wz_build_capi_c_release "$WZ_ARTIFACTS/target/fixtures/wz-capi-c-release" ;;
            oracle)
                # Its engine and its arm are the caller's (`WZ_CAPI_C_ENGINE`, `WZ_ZENOH_C_PREFIX`),
                # so where it is depends on them, and the fixture is located by asking.
                if [[ "${3:-}" == --where ]]; then
                    dir="$(wz_capi_c_oracle_dir)"
                    echo "$dir/debug/libwz_capi_c.so"
                    exit 0
                fi
                [[ -z "${3:-}" ]] || refuse "capi-c oracle takes --where or nothing, not '$3'"
                # The arm is read from the oracle's header, so an oracle the caller does not name
                # is made first.
                ensure_zenoh_c
                wz_build_capi_c_oracle
                ;;
            *) refuse "capi-c names no form: '${2:-}'" ;;
        esac
        ;;
    declared-node)
        [[ -n "${2:-}" ]] || refuse "declared-node names no node"
        wz_build_declared_node "$2" "$WZ_ARTIFACTS/target/fixtures/declared-node/$2"
        ;;
    upper-tester)
        # The headers its program is compiled against are the oracle's, by the caller's own prefix.
        case "${2:-}" in
            zenoh-c | wz-zenoh-c) ensure_zenoh_c ;;
        esac
        wz_build_upper_tester "${2:-}"
        ;;
    *)
        refuse "'${1:-}' is no fixture this recipe builds"
        ;;
esac
