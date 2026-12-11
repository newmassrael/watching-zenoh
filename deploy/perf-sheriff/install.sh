#!/usr/bin/env bash
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#
# Installs the performance sheriff (docs/pico-perf-matrix.md section 7) as a systemd user timer on this
# machine: the environment file the units read, the two units, and the timer enabled. The machine is any
# one with a clone the sheriff may move (its own, not a session's), its base worktree (bx-wt new perf-base,
# from the clone), and `bx` and `bx-wt`, which measure on the fleet and submit to the landing queue; nothing
# here names a host.
#
# Usage:
#   bash deploy/perf-sheriff/install.sh --clone DIR [--receipts DIR] [--base-wt DIR]
#                                       [--host ALIAS --host-reason TEXT] [--bx PATH] [--every SPAN]
#                                       [--dry-run]
#   bash deploy/perf-sheriff/install.sh --uninstall [--dry-run]
#
#   --clone        the sheriff's clone; it must have run the one-time hook setup
#                  (docs/agent-reference.md: core.hooksPath)
#   --receipts     where readings are kept (WZ_PERF_RECEIPTS); without it, perf_landings.py's default
#   --base-wt      the worktree commits are measured in (WZ_PERF_BASE_WT); without it, the clone's
#                  .claude/worktrees/perf-base
#   --host         the measurement machine a sampled board goes to (WZ_PERF_HOST), with its reason
#                  (--host-reason, BX_HOST_REASON); without it, bx chooses among them
#   --bx           bx; without it, the one on PATH, else ~/.local/bin/bx. bx-wt is looked for beside it
#   --every        the time between the end of one reading and the next (systemd time span; 1h)
#   --dry-run      says what it would write and run, and changes nothing
#
# Exit codes: 0 installed (or removed); 2 usage, or a precondition above that does not hold.

set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
config="${XDG_CONFIG_HOME:-$HOME/.config}"
units="$config/systemd/user"
envdir="$config/wz-perf-sheriff"
clone="" receipts="" base_wt="" host="" host_reason="" bx_bin="" every="" dry=0 uninstall=0

die() {
    echo "perf-sheriff install: $*" >&2
    exit 2
}

while (( $# )); do
    case "$1" in
        --clone) clone="${2:?--clone takes a directory}"; shift 2 ;;
        --receipts) receipts="${2:?--receipts takes a directory}"; shift 2 ;;
        --base-wt) base_wt="${2:?--base-wt takes a directory}"; shift 2 ;;
        --host) host="${2:?--host takes an alias}"; shift 2 ;;
        --host-reason) host_reason="${2:?--host-reason takes a text}"; shift 2 ;;
        --bx) bx_bin="${2:?--bx takes a path}"; shift 2 ;;
        --every) every="${2:?--every takes a time span}"; shift 2 ;;
        --dry-run) dry=1; shift ;;
        --uninstall) uninstall=1; shift ;;
        *) die "unknown argument $1 (see the header of $0)" ;;
    esac
done

act() {
    if (( dry )); then
        printf 'would run:'
        printf ' %q' "$@"
        printf '\n'
    else
        "$@"
    fi
}

put() {
    # put PATH CONTENT: writes a file, or says what it would write.
    if (( dry )); then
        printf 'would write %s:\n%s\n' "$1" "$2"
    else
        mkdir -p "$(dirname "$1")"
        printf '%s\n' "$2" >"$1"
    fi
}

if (( uninstall )); then
    act systemctl --user disable --now wz-perf-sheriff.timer || true
    act rm -f "$units/wz-perf-sheriff.timer" "$units/wz-perf-sheriff.service" \
        "$units/wz-perf-sheriff.timer.d/every.conf" "$envdir/env"
    act systemctl --user daemon-reload
    exit 0
fi

[[ -n "$clone" ]] || die "--clone is required"
clone="$(cd "$clone" 2>/dev/null && pwd)" || die "--clone: no such directory"
[[ "$(git -C "$clone" rev-parse --show-toplevel 2>/dev/null)" == "$clone" ]] \
    || die "$clone is not the top of a git clone"
[[ -f "$clone/deploy/perf-sheriff/run.sh" ]] || die "$clone holds no deploy/perf-sheriff/run.sh"
[[ "$(git -C "$clone" config core.hooksPath || true)" == ".githooks" ]] \
    || die "$clone has not run the one-time hook setup (docs/agent-reference.md)"
base_dir="${base_wt:-$clone/.claude/worktrees/perf-base}"
[[ -d "$base_dir" ]] || die "no base worktree at $base_dir (make it once from the clone: bx-wt new perf-base)"
if [[ -n "$host" && -z "$host_reason" ]]; then
    die "--host takes its reason with --host-reason (BX_HOST_REASON)"
fi
if [[ -n "$host" && ! "$host" =~ ^[A-Za-z0-9_.-]+$ ]]; then
    die "--host $host is no machine alias"
fi

if [[ -z "$bx_bin" ]]; then
    bx_bin="$(command -v bx || true)"
    [[ -n "$bx_bin" || ! -x "$HOME/.local/bin/bx" ]] || bx_bin="$HOME/.local/bin/bx"
fi
[[ -n "$bx_bin" && -x "$bx_bin" ]] || die "no bx (name it with --bx)"
[[ -x "$(dirname "$bx_bin")/bx-wt" ]] || die "no bx-wt beside $bx_bin"
python="$(command -v python3 || true)"
[[ -n "$python" ]] || die "no python3 on PATH"

path="$(dirname "$bx_bin"):$(dirname "$python"):/usr/local/bin:/usr/bin:/bin"
env_text="WZ_PERF_SHERIFF_CLONE=$clone
PATH=$path"
if [[ -n "$receipts" ]]; then
    env_text+="
WZ_PERF_RECEIPTS=$receipts"
fi
if [[ -n "$base_wt" ]]; then
    env_text+="
WZ_PERF_BASE_WT=$base_wt"
fi
if [[ -n "$host" ]]; then
    env_text+="
WZ_PERF_HOST=$host
BX_HOST_REASON=$host_reason"
fi
put "$envdir/env" "$env_text"
act mkdir -p "$units"
act install -m 0644 "$here/wz-perf-sheriff.service" "$here/wz-perf-sheriff.timer" "$units/"
if [[ -n "$every" ]]; then
    put "$units/wz-perf-sheriff.timer.d/every.conf" "[Timer]
OnUnitInactiveSec=
OnUnitInactiveSec=$every"
else
    act rm -f "$units/wz-perf-sheriff.timer.d/every.conf"
fi
act systemctl --user daemon-reload
act systemctl --user enable --now wz-perf-sheriff.timer

# A user manager stops with the user's last session unless the user lingers; the sheriff then
# reads only while someone is logged in. Enabling it takes the machine's administrator.
if [[ "$(loginctl show-user "$USER" -p Linger --value 2>/dev/null || true)" != "yes" ]]; then
    echo "perf-sheriff install: $USER does not linger, so the timer runs only while $USER is logged in;" \
        "the machine's administrator enables it with: loginctl enable-linger $USER"
fi
