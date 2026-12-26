#!/usr/bin/env bash
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#
# zenoh-pico's own API tests and example programs against the pico C ABI library without `std`,
# on this Linux host: the run the Platform workflow's `pico-upstream-windows` job makes of the
# all-doors DLL, made here of the same profile's POSIX library (`wz-capi-pico-lib` over `os-host`,
# the `capi-nostd` profile), so a red of that job can be read on a developer's machine first.
#
#   scripts/pico-upstream-programs.sh [<profile>] [-- <runner options>]
#   scripts/pico-upstream-programs.sh --prebuilt <dir> [-- <runner options>]
#
# <profile> is a registered profile (configs/profiles/), `host-peer-ext-admin` when none is given: the
# one the package is built from; or the path, from where this is run, of a profile kept
# outside this tree (`<ID>.conf`, scripts/lib/profile_input.py). The runner options are those of
# scripts/lib/pico_upstream_programs.py (`--sets tests,c11`, `--sets scripts` for zenoh-pico's
# test scripts alone, `--only c11/z_sub`, `--no-control`). `--build-into <dir>` among them builds the
# library and the programs into <dir> and plays nothing; the second form then plays them from there,
# building none, as many runs of it at once as `--part K/N` parts them into.
#
# The runner provides what the run builds over, each by the script that owns its pin, so a slot
# that holds none of them gives the verdict a provisioned one gives: the pinned kconfiglib
# (scripts/provision-kconfiglib.sh), the stock zenohd at the pin (scripts/build-zenohd.sh), unless
# WZ_ZENOHD_BIN names one, and, where zenoh-pico built as the same build has the tls/ link, the
# Mbed TLS 3 (scripts/install-mbedtls.sh) in WZ_MBEDTLS_PREFIX, else under the artifact root.
# zenoh-pico itself is built from the pinned submodule as the same build, by the runner, with cmake.
#
# Exit status: the runner's (0 every scenario of the host passed, 1 the library failed one, 2 a
# refusal, 3 none failed and one could not be measured).

set -euo pipefail

from="$PWD"
root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$root"
profile="host-peer-ext-admin"
prebuilt=""
if [ "${1:-}" = "--prebuilt" ]; then
    if [ "$#" -lt 2 ] || [ "$2" = "--" ]; then
        echo "pico-upstream-programs: --prebuilt names the directory a run with --build-into made" >&2
        exit 2
    fi
    prebuilt="$2"
    shift 2
elif [ "$#" -gt 0 ] && [ "$1" != "--" ]; then
    profile="$1"
    shift
    case "$profile" in
        /*) ;;
        *.conf) profile="$from/$profile" ;;
    esac
fi
if [ "$#" -gt 0 ] && [ "$1" = "--" ]; then
    shift
fi

if [ ! -f vendor/zenoh-pico/CMakeLists.txt ]; then
    echo "pico-upstream-programs: vendor/zenoh-pico is empty; run git submodule update --init vendor/zenoh-pico" >&2
    exit 2
fi

if [ -n "$prebuilt" ]; then
    exec python3 scripts/lib/pico_upstream_programs.py --prebuilt "$prebuilt" \
        ${WZ_ZENOHD_BIN:+--zenohd "$WZ_ZENOHD_BIN"} "$@"
fi
# A build plays nothing, so the runner takes no router for one.
router="${WZ_ZENOHD_BIN:-}"
for option in "$@"; do
    case "$option" in
        --build-into | --build-into=*) router="" ;;
    esac
done
exec python3 scripts/lib/pico_upstream_programs.py --host-library "$profile" \
    ${router:+--zenohd "$router"} ${WZ_MBEDTLS_PREFIX:+--mbedtls "$WZ_MBEDTLS_PREFIX"} "$@"
