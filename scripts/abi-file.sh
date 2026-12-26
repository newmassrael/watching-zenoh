#!/usr/bin/env bash
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#
# Files the pending records of the C ABIs a commit carries (docs/abi/pending/*.toml; the families
# are abi_register.py's) with the revision and rows each family's register gives them on THIS tree,
# and writes the pico baselines from the headers as filed. The bx action `abi-file` runs it on
# every queue candidate, before `file-round` (bx.toml); the design is
# docs/design/abi-revision-at-landing.md and the filing is `scripts/lib/abi_register.py file`,
# whose docstring states it.
#
# The numbers are a function of the candidate's tree, as the ledger round's is (scripts/file-round.sh):
# the integrator can run this again on a rebased candidate and get the numbers right for the new base.
#
# A candidate with no pending record changes nothing and runs no tool: the filer is asked first,
# with the system's python3. One with a record needs the pinned zig and the pinned kconfiglib, both
# tools of bx.toml (`[tools.zig]`, `[tools.kconfiglib]`) that bx places this action by and
# `bx-provision` installs, and readelf. Nothing is installed here and no network is reached: an
# absent tool refuses, and the baseline gate is armed (WZ_C0_REQUIRE), so the queue returns the item
# with nothing written. The filer runs with the kconfiglib environment's interpreter, so the gate
# it starts imports kconfiglib from there. zig's caches go to a scratch directory removed at exit,
# never to the checkout or the home directory.
#
# Usage: bash scripts/abi-file.sh
#
# Exit codes: 0 filed (or nothing pending); 1 the filing refused; 2 usage or a tool missing.
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$repo_root"

if [[ $# -ne 0 ]]; then
    echo "abi-file: no argument is taken (see the header of scripts/abi-file.sh)" >&2
    exit 2
fi

pending="$(python3 -I -B scripts/lib/abi_register.py --pending)"
if [[ -z "$pending" ]]; then
    echo "abi-file: no pending record; nothing to file"
    exit 0
fi
echo "abi-file: pending record(s): ${pending//$'\n'/ }"

# Each pin is read from the one place it is written, the line bx reads too.
zig_version="$(sed -n 's/^ZIG_VERSION = "\([0-9.]*\)"$/\1/p' scripts/lib/capi_abi_baseline_gate.py)"
kconfig_version="$(sed -n 's/^kconfiglib==\([0-9.]*\).*$/\1/p' scripts/requirements-kconfig.txt)"
if [[ -z "$zig_version" || -z "$kconfig_version" ]]; then
    echo "abi-file: no pin of zig or kconfiglib could be read; nothing is filed" >&2
    exit 2
fi
zig_dir="$HOME/.local/share/zig/$zig_version"
kconfig_python="$HOME/.local/share/kconfiglib/$kconfig_version/bin/python"
if [[ ! -x "$zig_dir/zig" || ! -x "$kconfig_python" ]]; then
    echo "abi-file: this machine lacks the pinned zig $zig_version or kconfiglib $kconfig_version" >&2
    echo "          (bx.toml [tools.zig], [tools.kconfiglib]; bx-provision installs them)." >&2
    echo "          Nothing is filed." >&2
    exit 2
fi
PATH="$zig_dir:$PATH"
export PATH

scratch="$(mktemp -d "${TMPDIR:-/tmp}/wz-abi-file.XXXXXX")"
trap 'rm -rf "$scratch"' EXIT
mkdir -p "$scratch/artifacts"
export WZ_ARTIFACT_ROOT="$scratch/artifacts"
export ZIG_GLOBAL_CACHE_DIR="$scratch/zig-cache"
export ZIG_LOCAL_CACHE_DIR="$scratch/zig-cache"
export WZ_C0_REQUIRE=1
"$kconfig_python" -I -B scripts/lib/abi_register.py file

# Each generated file is an output of the action, and one that is absent here is one bx takes away from the
# candidate with a filing that passed.
generated="$(python3 -I -B scripts/lib/abi_register.py --generated)"
[[ -n "$generated" ]] || { echo "abi-file: no family names a generated file" >&2; exit 1; }
while IFS= read -r path; do
    if [[ ! -f "$path" ]]; then
        echo "abi-file: $path is an output of the filing and is not in its result" >&2
        exit 1
    fi
done <<<"$generated"
