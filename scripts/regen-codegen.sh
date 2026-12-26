#!/usr/bin/env bash
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#
# regen-codegen.sh — regenerate the committed generated Rust under out/**
# from the SCXML sources (R311y22). This is the ONLY supported way to
# refresh out/**; manual edits there are forbidden (SSoT-downstream).
#
# A commit carries the sources alone: the landing queue derives out/** on every candidate that
# changes what this reads (`[actions.regen-codegen]` in bx.toml), so two branches that each change
# a document never meet in a generated file. Run it to build and test against the new tree before
# that (`bx --actions -- regen-codegen` runs it on a build machine and keeps the result, which is
# the one the landing takes when its inputs are the same). The CI Layer B2 regen-diff gate fails where
# main's out/** is stale vs the SCXML.
#
# Requires the codegen toolchain (vendor/sce's sce-codegen links libxml2);
# install libxml2-dev (Linux) / libxml2 (macOS brew) / libxml2 vcpkg
# (Windows). Consumers building the wz stack do NOT need this — that is
# the whole point of committing out/**.
set -euo pipefail

repo_root="$(git rev-parse --show-toplevel)"
cd "$repo_root"

# Every leg of the regeneration runs the vendored sce-codegen binary, at the pin this tree carries: one
# of another vendor/sce would write out/** from that one's templates, and the
# result is committed. See scripts/lib/sce-codegen-oracle.sh.
# shellcheck source=scripts/lib/sce-codegen-oracle.sh
source scripts/lib/sce-codegen-oracle.sh

# The generator and the xtask are laid in the copy of the bx action by the actions that make them, once
# for the fleet, and the action compiles nothing: it holds the memory of a generation and not of a build, and
# in an account with nothing compiled the xtask alone was 12 to 14 minutes of a landing. The one that
# finds none laid stops here. A call outside it takes what is laid too, or builds.
sce_codegen_take regen-codegen || exit 1

# `--where` names the checkout's own build where the store it is given holds none.
if ! xtask="$(WZ_ORACLE_STORE="$repo_root/products/xtask" bash scripts/build-xtask.sh --where 2>/dev/null)" \
    || [[ "$xtask" != "$repo_root"/products/* ]]; then
    if [[ -n "${BX_ACTION:-}" ]]; then
        echo "regen-codegen: products/xtask holds no build of this tree's pin; the action of that name" \
            "makes it, and $BX_ACTION names it in its inputs" >&2
        exit 1
    fi
    xtask="$(bash scripts/build-xtask.sh)" || {
        echo "regen-codegen: refusing to regenerate — the xtask could not be built" >&2
        exit 1
    }
fi

echo "regen-codegen: regenerating out/** via xtask (codegen SSOT)"
"$xtask" regen

# No list of what changed: asking git for one reads the tree's ignore and attribute files, which
# what is generated does not depend on, and a run under bx names its own changes.
echo "regen-codegen: done"
