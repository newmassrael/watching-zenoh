#!/usr/bin/env bash
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#
# How long a datagram send that may not wait holds its thread while Zephyr's stack has no packet
# left: the image of deploy/zephyr-app with CONFIG_WZ_APP_SEND_WAIT, built for mps2/an385 and booted
# under QEMU on a clock that counts instructions. It is built on the pinned Zephyr with the patch
# queue (deploy/zephyr-patches), whose 0004 is what it holds: without that patch the send comes back a
# second later and the verdict is FAIL.
#
#   scripts/zephyr-send-wait-witness.sh <dir>    builds in <dir>/build; exit 0 = the send came back at
#                                                once, 1 = it did not, or nothing was built or booted
#
# The Zephyr workspace is WZ_ZEPHYR_VENV's and WZ_ZEPHYR_BASE's (default ~/zephyrproject), the patched
# tree's home WZ_ZEPHYR_QUEUE_HOME (default ~/.cache/wz/zephyr-queue), as scripts/mcu-speed.sh has them.
# Layer Qz runs it; a machine is asked for the toolchain by a command line that names the lane, so a
# run of its own names it in <dir> (target/Qz-send-wait).
set -uo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

die() {
    echo "zephyr-send-wait-witness: $*" >&2
    exit 1
}

[[ -n "${1:-}" ]] || die "usage: scripts/zephyr-send-wait-witness.sh <dir>"
dir="$(mkdir -p "$1" && cd "$1" && pwd -P)" || die "no directory $1"
venv="${WZ_ZEPHYR_VENV:-$HOME/zephyrproject/.venv}"
# The physical path, never one through a link (the reason is written at `_qz_toolchain` in
# scripts/run-ci.sh).
base="$(cd "${WZ_ZEPHYR_BASE:-$HOME/zephyrproject/zephyr}" && pwd -P)" || die "no Zephyr tree"
base="$(python3 "$ROOT/scripts/lib/zephyr_patch_queue.py" --materialize "$base" \
    "${WZ_ZEPHYR_QUEUE_HOME:-$HOME/.cache/wz/zephyr-queue}")" \
    || die "the pin with the patch queue could not be made (above)"

if ! (
    # shellcheck source=/dev/null  # created by scripts/provision-zephyr.sh
    . "$venv/bin/activate" || exit 1
    export ZEPHYR_BASE="$base"
    cd "$ROOT" && west build -b mps2/an385 -d "$dir/build" deploy/zephyr-app -- -DCONFIG_WZ_APP_SEND_WAIT=y
) >"$dir/build.log" 2>&1; then
    tail -n 60 "$dir/build.log" >&2
    die "the image did not build ($dir/build.log)"
fi

console="$dir/console.log"
timeout 60 bash "$ROOT/scripts/qemu-arm.sh" -cpu cortex-m3 -machine mps2-an385 -nographic -net none \
    -kernel "$dir/build/zephyr/zephyr.elf" >"$console" 2>&1 &
qemu=$!
# The image idles behind its verdict: the machine is stopped once the line is there, or with it.
while kill -0 "$qemu" 2>/dev/null && ! grep -qE '^ZEPHYR-WZ-SEND (PASS|FAIL)' "$console"; do
    sleep 0.1
done
kill "$qemu" 2>/dev/null
wait "$qemu" 2>/dev/null
sed 's/^/    | /' "$console"
grep -qE '^ZEPHYR-WZ-SEND PASS[[:space:]]*$' "$console" \
    || die "a send that may not wait held its thread, or the image gave no verdict"
echo "zephyr-send-wait-witness: PASS on $base"
