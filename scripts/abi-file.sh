#!/usr/bin/env bash
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#
# Files the pending records of the pico C ABI a commit carries (docs/abi/pending/*.toml) with the
# revision and ids the register gives them on THIS tree, and writes the baselines from the headers
# as filed. The bx action `abi-file` runs it on every queue candidate, before `file-round`
# (bx.toml); the design is docs/design/abi-revision-at-landing.md and the filing is
# `scripts/lib/abi_register.py file`, whose docstring states it.
#
# The numbers are a function of the candidate's tree, as the ledger round's is (scripts/file-round.sh):
# the integrator can run this again on a rebased candidate and get the numbers right for the new base.
#
# A candidate with no pending record changes nothing and needs no tool. One with a record needs the
# pinned zig, which bx installs and places this action by (`[tools.zig]` in bx.toml, its directory
# put first on PATH here), readelf, and the pinned kconfiglib, which this script provisions as the
# lanes do. The baseline gate is armed (WZ_C0_REQUIRE), so an absent tool is a refusal: nothing is
# written and the queue returns the item. Everything the tools write (the kconfiglib venv, zig's
# caches) goes to a scratch directory removed at exit, never to the checkout or the home directory.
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

shopt -s nullglob
records=(docs/abi/pending/*.toml)
shopt -u nullglob
if [[ ${#records[@]} -eq 0 ]]; then
    echo "abi-file: no pending record; nothing to file"
    exit 0
fi

# The pin is the gate's own constant, the one place it is written; bx reads the same line.
zig_version="$(sed -n 's/^ZIG_VERSION = "\([0-9.]*\)"$/\1/p' scripts/lib/capi_abi_baseline_gate.py)"
if [[ -z "$zig_version" ]]; then
    echo "abi-file: no ZIG_VERSION in scripts/lib/capi_abi_baseline_gate.py" >&2
    exit 2
fi
PATH="$HOME/.local/share/zig/$zig_version:$PATH"
export PATH

scratch="$(mktemp -d "${TMPDIR:-/tmp}/wz-abi-file.XXXXXX")"
trap 'rm -rf "$scratch"' EXIT
export WZ_ARTIFACT_ROOT="$scratch/artifacts"
export ZIG_GLOBAL_CACHE_DIR="$scratch/zig-cache"
export ZIG_LOCAL_CACHE_DIR="$scratch/zig-cache"
export PIP_NO_CACHE_DIR=1
if ! bash scripts/provision-kconfiglib.sh; then
    echo "abi-file: the pinned kconfiglib could not be provisioned; nothing is filed" >&2
    exit 2
fi

export WZ_C0_REQUIRE=1
python3 -I -B scripts/lib/abi_register.py file
