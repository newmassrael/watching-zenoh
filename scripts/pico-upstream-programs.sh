#!/usr/bin/env bash
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#
# zenoh-pico's own API tests and example programs against the pico C ABI library without `std`,
# on this Linux host: the run the Platform workflow's `pico-upstream-windows` job makes of the
# release DLL, made here of the same profile's POSIX library (`wz-capi-pico-lib` over `os-host`,
# the `capi-nostd` profile), so a red of that job can be read on a developer's machine first.
#
#   scripts/pico-upstream-programs.sh [<profile>] [-- <runner options>]
#
# <profile> is a registered profile (configs/profiles/), `host-peer-ext-admin` when none is given: the
# one the release package is built from. The runner options are those of
# scripts/lib/pico_upstream_programs.py (`--sets tests,c11`, `--sets scripts` for zenoh-pico's
# test scripts alone, `--only c11/z_sub`, `--no-control`).
#
# The runner provides what the run builds over, each by the script that owns its pin, so a slot
# that holds none of them gives the verdict a provisioned one gives: the pinned kconfiglib
# (scripts/provision-kconfiglib.sh), the stock zenohd at the pin (scripts/build-zenohd.sh), unless
# WZ_ZENOHD_BIN names one, and, where zenoh-pico built as the same build has the tls/ link, the
# Mbed TLS 3 (scripts/install-mbedtls.sh) in WZ_MBEDTLS_PREFIX, else under the artifact root.
# zenoh-pico itself is built from the pinned submodule as the same build, by the runner, with cmake.
#
# Exit status: the runner's (0 every scenario passed, 1 one failed or was not measured, 2 a
# refusal).

set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$root"
profile="host-peer-ext-admin"
if [ "$#" -gt 0 ] && [ "$1" != "--" ]; then
    profile="$1"
    shift
fi
if [ "$#" -gt 0 ] && [ "$1" = "--" ]; then
    shift
fi

if [ ! -f vendor/zenoh-pico/CMakeLists.txt ]; then
    echo "pico-upstream-programs: vendor/zenoh-pico is empty; run git submodule update --init vendor/zenoh-pico" >&2
    exit 2
fi

exec python3 scripts/lib/pico_upstream_programs.py --host-library "$profile" \
    ${WZ_ZENOHD_BIN:+--zenohd "$WZ_ZENOHD_BIN"} ${WZ_MBEDTLS_PREFIX:+--mbedtls "$WZ_MBEDTLS_PREFIX"} "$@"
