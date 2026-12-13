#!/usr/bin/env bash
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#
# Installs the red sheriff (docs/design/red-lifecycle.md 5) as a systemd user timer on this machine:
# the environment file the units read, the two units, and the timer enabled. The machine is any one
# with a clone the sheriff may move (its own, not a session's), `gh` logged in to a user that reads
# the repository's Actions, and `bx` that submits to the landing queue; nothing here names a host.
#
# Usage:
#   bash deploy/red-sheriff/install.sh --clone DIR [--repo OWNER/NAME] [--gh PATH] [--bx PATH]
#                                      [--every SPAN] [--dry-run]
#   bash deploy/red-sheriff/install.sh --uninstall [--dry-run]
#
#   --clone   the sheriff's clone; it must have run the one-time hook setup
#             (docs/agent-reference.md: core.hooksPath and the merge drivers)
#   --repo    OWNER/NAME; without it the sheriff reads origin's
#   --gh/--bx the programs; without them, the ones on PATH (bx also ~/.local/bin/bx)
#   --every   the time between the end of one reading and the next (systemd time span; 1h)
#   --dry-run says what it would write and run, and changes nothing
#
# Exit codes: 0 installed (or removed); 2 usage, or a precondition above that does not hold.

set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
config="${XDG_CONFIG_HOME:-$HOME/.config}"
units="$config/systemd/user"
envdir="$config/wz-red-sheriff"
clone="" repo="" gh_bin="" bx_bin="" every="" dry=0 uninstall=0

die() {
    echo "red-sheriff install: $*" >&2
    exit 2
}

while (( $# )); do
    case "$1" in
        --clone) clone="${2:?--clone takes a directory}"; shift 2 ;;
        --repo) repo="${2:?--repo takes OWNER/NAME}"; shift 2 ;;
        --gh) gh_bin="${2:?--gh takes a path}"; shift 2 ;;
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
    act systemctl --user disable --now wz-red-sheriff.timer || true
    act rm -f "$units/wz-red-sheriff.timer" "$units/wz-red-sheriff.service" \
        "$units/wz-red-sheriff.timer.d/every.conf" "$envdir/env"
    act systemctl --user daemon-reload
    exit 0
fi

[[ -n "$clone" ]] || die "--clone is required"
clone="$(cd "$clone" 2>/dev/null && pwd)" || die "--clone: no such directory"
[[ "$(git -C "$clone" rev-parse --show-toplevel 2>/dev/null)" == "$clone" ]] \
    || die "$clone is not the top of a git clone"
[[ -f "$clone/deploy/red-sheriff/run.sh" ]] || die "$clone holds no deploy/red-sheriff/run.sh"
[[ "$(git -C "$clone" config core.hooksPath || true)" == ".githooks" ]] \
    || die "$clone has not run the one-time hook setup (docs/agent-reference.md)"
git -C "$clone" config merge.wz-red-lanes.driver >/dev/null \
    || die "$clone has no merge driver wz-red-lanes (python3 scripts/lib/merge_drivers.py --install)"
if [[ -n "$repo" && ! "$repo" =~ ^[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+$ ]]; then
    die "--repo $repo is not OWNER/NAME"
fi

gh_bin="${gh_bin:-$(command -v gh || true)}"
[[ -n "$gh_bin" && -x "$gh_bin" ]] || die "no gh (name it with --gh)"
if [[ -z "$bx_bin" ]]; then
    bx_bin="$(command -v bx || true)"
    [[ -n "$bx_bin" || ! -x "$HOME/.local/bin/bx" ]] || bx_bin="$HOME/.local/bin/bx"
fi
[[ -n "$bx_bin" && -x "$bx_bin" ]] || die "no bx (name it with --bx)"
"$gh_bin" auth status >/dev/null 2>&1 || die "$gh_bin is not logged in (gh auth login)"
python="$(command -v python3 || true)"
[[ -n "$python" ]] || die "no python3 on PATH"

path="$(dirname "$gh_bin"):$(dirname "$bx_bin"):$(dirname "$python"):/usr/local/bin:/usr/bin:/bin"
env_text="WZ_SHERIFF_CLONE=$clone
PATH=$path"
if [[ -n "$repo" ]]; then
    env_text+="
WZ_SHERIFF_REPO=$repo"
fi
put "$envdir/env" "$env_text"
act mkdir -p "$units"
act install -m 0644 "$here/wz-red-sheriff.service" "$here/wz-red-sheriff.timer" "$units/"
if [[ -n "$every" ]]; then
    put "$units/wz-red-sheriff.timer.d/every.conf" "[Timer]
OnUnitInactiveSec=
OnUnitInactiveSec=$every"
else
    act rm -f "$units/wz-red-sheriff.timer.d/every.conf"
fi
act systemctl --user daemon-reload
act systemctl --user enable --now wz-red-sheriff.timer

# A user manager stops with the user's last session unless the user lingers; the sheriff then
# reads only while someone is logged in. Enabling it takes the machine's administrator.
if [[ "$(loginctl show-user "$USER" -p Linger --value 2>/dev/null || true)" != "yes" ]]; then
    echo "red-sheriff install: $USER does not linger, so the timer runs only while $USER is logged in;" \
        "the machine's administrator enables it with: loginctl enable-linger $USER"
fi
