#!/usr/bin/env bash
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#
# unit-memory.sh --out FILE [--all] [--samples N] [--part PART ...] -- measure what each unit of
# Layer FM holds (scripts/formal/unit_memory.py), with the judge of the SCE revision wz pins and the
# tools that judge installs, as the lane has them (`layer_fm_formal_models` of scripts/run-ci.sh).
# `bx --command formal-unit-memory` runs it; FILE is then the record to commit as
# docs/formal/unit-memory.json.
set -euo pipefail

repo_root="$(git rev-parse --show-toplevel)"
cd "$repo_root"

# shellcheck source=scripts/lib/sce-codegen-oracle.sh
source scripts/lib/sce-codegen-oracle.sh
sce_codegen_ensure "formal-unit-memory" || {
    echo "formal-unit-memory: the sce-codegen of the pinned revision is not available" >&2
    exit 1
}
bin="$(sce_codegen_binary "$WZ_SCE_DIR")"
"$bin" formal install --tool tlc
"$bin" formal install --tool apalache

python3 scripts/formal/unit_memory.py --bin "$bin" "$@"
