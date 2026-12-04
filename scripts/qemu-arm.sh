#!/usr/bin/env bash
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#
# scripts/qemu-arm.sh [--icount-shift N] <qemu-system-arm arguments>
#
# The one way the tree starts qemu-system-arm: the lanes of run-ci.sh, the cargo runners of the
# deploy crates and the integration tests that boot an image. It adds the guest's clock to the
# arguments it is given and execs QEMU, so a caller states what to boot and never how time passes.
# docs/deterministic-tests.md section 12 is the design; scripts/lib/qemu_guest_clock_gate.py
# refuses a start of QEMU anywhere else.
#
# Without -icount the guest's clock is the host's: an image's work takes longer in guest time when
# the host is loaded, and a deadline in the image fires on one run and not on the next. Under
# -icount each guest instruction advances the guest's clock by 2^shift ns, so the time the image
# measures over its own work is a count of the instructions it ran, the same on every run.
#
# The shift is the largest at which the guest runs at least as fast as its board at one instruction
# a cycle (2^shift ns <= one period of the board's clock), so a deadline the board meets is met here
# and interrupts arrive about as often per instruction as on the board. A machine whose clock is not
# in the table below is refused: a new machine states its clock before it is booted.
#
# A CLOSED guest (no network, or `-net none` / `-nic none`) runs with align=off,sleep=off: an idle
# guest jumps to its next deadline, so its whole timeline is a function of the image and its
# arguments, and the host's load changes how long the run takes and nothing the guest sees.
#
# An OPEN guest (any other -nic / -netdev / -net) has a peer on the host that keeps real time. It
# runs with align=on,sleep=on: QEMU holds the guest's clock to the host's (it waits when the guest
# runs ahead), and an idle guest waits in real time. The guest then is its board talking to a real
# peer: its work takes the instructions it takes at the board's rate, and a lease it holds a silent
# peer to expires in the peer's real time. A host too loaded to emulate the board's rate leaves the
# guest's clock behind the host's, so the guest's deadlines fire late and never early; the peer's
# deadline on a guest the host starves is the direction that stays open.
#
# --icount-shift N replaces the derived shift (the clock-interrupt probe sweeps it). A caller that
# passes -icount or -rtc itself is refused: the clock is decided here only.
set -euo pipefail

# The core clock of each machine in MHz. mps2-an385/an386/an500: Zephyr's mps2_base.dtsi
# (clock-frequency 25000000); mps2-an505: Zephyr's mps2_an521-common.dtsi, the same FPGA family
# (25000000); microbit: Zephyr's nrf51822.dtsi (16000000).
declare -A BOARD_MHZ=([mps2-an385]=25 [mps2-an386]=25 [mps2-an500]=25 [mps2-an505]=25 [microbit]=16)

die() {
    echo "qemu-arm.sh: $*" >&2
    exit 2
}

shift_override=""
if [[ "${1:-}" == "--icount-shift" ]]; then
    [[ "${2:-}" =~ ^[0-9]+$ ]] || die "--icount-shift needs a number"
    shift_override="$2"
    shift 2
fi

machine="" open=0 prev=""
for arg in "$@"; do
    case "$prev" in
        -machine | -M) machine="${arg%%,*}" ;;
        -nic | -netdev | -net) [[ "$arg" == "none" ]] || open=1 ;;
    esac
    case "$arg" in
        -icount | -icount=* | -rtc | -rtc=*) die "$arg is decided here, not by the caller" ;;
    esac
    prev="$arg"
done
[[ -n "$machine" ]] || die "no -machine given"

mhz="${BOARD_MHZ[$machine]:-}"
[[ -n "$mhz" ]] || die "machine $machine has no clock in BOARD_MHZ"
shift_n=0
while (( (2 ** (shift_n + 1)) * mhz <= 1000 )); do
    shift_n=$((shift_n + 1))
done
shift_n="${shift_override:-$shift_n}"

if [[ "$open" -eq 1 ]]; then
    clock=(-icount "shift=$shift_n,align=on,sleep=on")
else
    clock=(-icount "shift=$shift_n,align=off,sleep=off")
fi

exec qemu-system-arm "$@" "${clock[@]}" -rtc clock=vm
