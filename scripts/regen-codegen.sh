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
# Requires the codegen toolchain (the xtask pulls sce-build -> libxml2);
# install libxml2-dev (Linux) / libxml2 (macOS brew) / libxml2 vcpkg
# (Windows). Consumers building the wz stack do NOT need this — that is
# the whole point of committing out/**.
set -euo pipefail

repo_root="$(git rev-parse --show-toplevel)"
cd "$repo_root"

# The statechart/buffer-pool regen leg shells the vendored sce-codegen binary
# (the codec leg runs codec-gen, below). Ensure it is built AT THE PIN THIS
# TREE CARRIES — an existence test was not enough: a binary left over from an
# older vendor/sce rev regenerates out/** from that rev's templates, and the
# result is committed. See scripts/lib/sce-codegen-oracle.sh.
# shellcheck source=scripts/lib/sce-codegen-oracle.sh
source scripts/lib/sce-codegen-oracle.sh

# Both generators are laid in the copy of the bx action by the two actions that make them, once for
# the fleet, and the action holds the memory of a generation and not of their build: the one that
# finds none laid stops here. A call outside it takes what is laid too, or builds.
codec_gen_laid() {
    WZ_ORACLE_STORE="$repo_root/products/codec-gen" bash scripts/build-codec-gen.sh --where 2>/dev/null
}
WZ_CODEC_GEN="$(codec_gen_laid)" || WZ_CODEC_GEN=""
# `--where` names the checkout's own build where the store it is given holds none.
[[ "$WZ_CODEC_GEN" == "$repo_root"/products/* ]] || WZ_CODEC_GEN=""
sce_laid=1
sce_codegen_use_product || sce_laid=0
if [[ "${BX_ACTION:-}" == regen-codegen && ( -z "$WZ_CODEC_GEN" || "$sce_laid" == 0 ) ]]; then
    echo "regen-codegen: products/sce-codegen or products/codec-gen holds no build of this tree's pin;" \
        "the actions of those names make them, and this one names both in its inputs" >&2
    exit 1
fi
if [[ "$sce_laid" == 0 ]]; then
    sce_codegen_ensure "regen-codegen" || {
        echo "regen-codegen: refusing to regenerate — the sce-codegen oracle is not at the pinned revision" >&2
        exit 1
    }
fi

# The codec leg runs `codec-gen`, the xtask's one module that links SCE's library, kept built for the
# pin (scripts/build-codec-gen.sh), so the xtask below is compiled without that library, whose
# compile was most of a regeneration's time.
if [[ -z "$WZ_CODEC_GEN" ]] && ! WZ_CODEC_GEN="$(bash scripts/build-codec-gen.sh)"; then
    echo "regen-codegen: refusing to regenerate — codec-gen could not be built" >&2
    exit 1
fi
export WZ_CODEC_GEN

echo "regen-codegen: regenerating out/** via xtask (codegen SSOT)"
# Cargo's own lines are left in: they are the progress of a build that takes long enough on one
# core for a remote run that prints nothing to be ended as hung. `--release`, because a release
# build is not incremental and so is the one a compiler cache serves.
cargo run --release --no-default-features --manifest-path xtask/Cargo.toml -- regen

# No list of what changed: asking git for one reads the tree's ignore and attribute files, which
# what is generated does not depend on, and a run under bx names its own changes.
echo "regen-codegen: done"
