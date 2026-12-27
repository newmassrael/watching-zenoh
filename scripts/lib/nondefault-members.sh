#!/usr/bin/env bash
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#
# R2133 (no register item) -- the workspace members that have a feature their default build leaves
# off, and the set each is built in to reach that code. The census of the tests only a feature build reaches
# (`nondefault-tests-census.sh`) lists the tests of these.
#
# It builds nothing. Whether that code compiles, and lints clean, is Layer C1bf's verdict: it
# clippies every member with every target at its largest feature sets (`allfeat_clippy_plan`),
# which holds each command this file ran while it was a gate of Layer C1cn.
#
# The set comes from cargo's own metadata, since a list by hand shuts its eyes on the next
# `[features]` block: a feature is non-default when it is outside the TRANSITIVE closure of
# `default`, since a default feature that enables another already reaches it.
#
# Usage:
#   nondefault-members.sh --list-members
#       one `<package> <tier>` line for each:
#         all-targets  it builds with every feature on
#         sets         it is built once for each set its manifest declares under
#                      `[package.metadata.wz-docs]`, since it refuses a combination of its features
#         excluded     no build of it with every feature on exists (`excluded` below)
# Exit: 0 printed; 1 the members could not be derived, or a row of `excluded` names none; 2 usage.
set -uo pipefail

# `wz` is the facade crate, and a vendored dependency refuses every build of it with all features:
# `sce-rust-runtime` carries a `compile_error!` reading "`no_std` and `http-send` are mutually
# exclusive: tokio/reqwest are std-coupled" (SCE Protocol-Synthesis RFC section 5.J.2). Leaving out
# the no_std half of the features, or the REST bridge, met the same error when each was tried, so no
# small set stands in the way. Its `domain-*` bundles are built one by one
# (`domain-bundles-gate.sh`), and Layer C1bf builds the sets its manifest declares.
excluded="wz"

if [[ "${1:-}" == "--list-members" && $# -eq 1 ]]; then
    :
else
    echo "nondefault-members: usage: nondefault-members.sh --list-members" >&2
    exit 2
fi

cd "$(dirname "$0")/../../crates" || exit 1

# The crates that HAVE a non-default feature, straight from cargo metadata.
read -r -d '' derive_py <<'PY'
import json
import sys

meta = json.load(sys.stdin)
for pkg in sorted(meta["packages"], key=lambda p: p["name"]):
    feats = pkg["features"]
    reach, stack = set(), list(feats.get("default", []))
    while stack:
        name = stack.pop().split("/")[0].lstrip("?")
        if name in reach:
            continue
        reach.add(name)
        if name in feats:
            stack.extend(feats[name])
    if set(feats) - reach - {"default"}:
        print(pkg["name"])
PY

meta_json="$(cargo metadata --no-deps --format-version 1 2>/dev/null)"
mapfile -t with_nondefault < <(python3 -c "$derive_py" <<<"$meta_json")
# The members whose manifest declares feature sets (tier 4).
read -r -d '' sets_py <<'PY'
import json
import sys

meta = json.load(sys.stdin)
for pkg in sorted(meta["packages"], key=lambda p: p["name"]):
    docs = (pkg.get("metadata") or {}).get("wz-docs") or {}
    if docs.get("feature-sets"):
        print(pkg["name"])
PY
with_sets=" $(python3 -c "$sets_py" <<<"$meta_json" | tr '\n' ' ')"
if [[ ${#with_nondefault[@]} -eq 0 ]]; then
    echo "nondefault-members: FAIL -- cargo metadata named no crate with a non-default" \
         "feature: either the derivation is dead or every feature of the workspace is on" \
         "by default" >&2
    exit 1
fi

# An exclusion that outlives its reason would attach to a crate that later gains a feature.
for named in $excluded; do
    if [[ " ${with_nondefault[*]} " != *" $named "* ]]; then
        echo "nondefault-members: FAIL -- \`excluded\` names $named, which has no non-default" \
             "feature or is no member: drop the row" >&2
        exit 1
    fi
done

for pkg in "${with_nondefault[@]}"; do
    if [[ " $excluded " == *" $pkg "* ]]; then
        echo "$pkg excluded"
    elif [[ "$with_sets" == *" $pkg "* ]]; then
        echo "$pkg sets"
    else
        echo "$pkg all-targets"
    fi
done
