#!/usr/bin/env bash
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#
# regen-transport-models.sh -- write the transport chart's TLA+ modules under
# docs/formal/transport with the sce-codegen of the SCE revision wz pins
# (docs/formal/transport/README.md). The judge refuses a module written at
# another revision, so a pin move runs this in its own commit; the modules are
# never edited by hand. bx runs it as the action `formal-transport-models`.
#
# Two variants, one per setting of the preset axis `lease-expiry-close`, each
# as its module, its flat module and the module of its assumptions.
set -euo pipefail

repo_root="$(git rev-parse --show-toplevel)"
cd "$repo_root"

# shellcheck source=scripts/lib/sce-codegen-oracle.sh
source scripts/lib/sce-codegen-oracle.sh
sce_codegen_ensure "regen-transport-models" || {
    echo "regen-transport-models: the sce-codegen of the pinned revision is not available" >&2
    exit 1
}
bin="$(sce_codegen_binary "$WZ_SCE_DIR")"

# Without the schemas the generator reads the document unvalidated.
export SCE_SCHEMAS_DIR="$WZ_SCE_DIR/schemas"

doc="sources/session/proposed/transport.scxml"
out="docs/formal/transport"
features=(face-departures session-multicast session-unicast-accept transport-keepalive
          rx-control rx-push rx-response)
slots=(--queue-slots 1 --delayed-slots 2)

tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT

write_variant() {
    local module="$1"
    shift
    "$bin" model --features "$@" --module "$module" "${slots[@]}" "$doc" >"$tmp/$module.tla"
    "$bin" model --flat --features "$@" --module "$module" "${slots[@]}" "$doc" \
        >"$tmp/${module}Flat.tla"
    "$bin" model --assumptions --features "$@" --module "$module" "${slots[@]}" "$doc" \
        >"$tmp/${module}Assumptions.tla"
}

write_variant TransportChart "${features[@]}"
write_variant TransportChartLeaseClose "${features[@]}" lease-expiry-close

# Every module is written before any replaces the tree's, so a refusal leaves none half moved. bx
# runs the action in a copy of its inputs alone, which holds no directory of its outputs.
mkdir -p "$out"
mv "$tmp"/*.tla "$out"/
echo "regen-transport-models: wrote $(cd "$out" && echo TransportChart*.tla)"
