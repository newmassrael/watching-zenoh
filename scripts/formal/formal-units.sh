#!/usr/bin/env bash
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#
# formal-units.sh <file> -- write the product of bx.toml's action `formal-units` to <file>: the
# units of Layer FM, as the judge of the SCE revision wz pins lists them for the models of this
# tree (`sce-codegen formal models --list`, read by scripts/lib/formal_units.py). bx runs it and
# keeps what it writes by what the action reads (bx docs/rfc/0105); a planner has it laid with
# `bx --product formal-units --at <commit> --into <dir>`.
set -euo pipefail

if [[ $# -ne 1 ]]; then
    echo "usage: bash scripts/formal/formal-units.sh <product file>" >&2
    exit 2
fi
out="$1"

repo_root="$(git rev-parse --show-toplevel)"
cd "$repo_root"

# shellcheck source=scripts/lib/sce-codegen-oracle.sh
source scripts/lib/sce-codegen-oracle.sh
sce_codegen_ensure "formal-units" || {
    echo "formal-units: the sce-codegen of the pinned revision is not available" >&2
    exit 1
}
bin="$(sce_codegen_binary "$WZ_SCE_DIR")"

python3 scripts/lib/formal_units.py product --bin "$bin" --out "$out"
