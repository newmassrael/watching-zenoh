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

doc="sources/session/proposed/transport.scxml"
out="docs/formal/transport"
features=(face-departures session-multicast session-unicast-accept transport-keepalive
          rx-control rx-push rx-response)
slots=(--queue-slots 1 --delayed-slots 2)

tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT

# One module, through the door every spawn of the generator takes (its workspace, templates and
# schemas named, a run that skipped the XSD refused); its stderr is shown when it fails.
write_module() {
    local into="$1"
    shift
    sce_codegen_spawn "$bin" "$WZ_SCE_DIR" "$tmp/model.err" model "$@" >"$into" || {
        local rc=$?
        cat "$tmp/model.err" >&2
        echo "regen-transport-models: sce-codegen model $* exited $rc" >&2
        exit 1
    }
}

write_variant() {
    local module="$1"
    shift
    local args=(--features "$@" --module "$module" "${slots[@]}" "$doc")
    write_module "$tmp/$module.tla" "${args[@]}"
    write_module "$tmp/${module}Flat.tla" --flat "${args[@]}"
    write_module "$tmp/${module}Assumptions.tla" --assumptions "${args[@]}"
}

write_variant TransportChart "${features[@]}"
write_variant TransportChartLeaseClose "${features[@]}" lease-expiry-close

# Every module is written before any replaces the tree's, so a refusal leaves none half moved. bx
# runs the action in a copy of its inputs alone, which holds no directory of its outputs.
mkdir -p "$out"
mv "$tmp"/*.tla "$out"/
echo "regen-transport-models: wrote $(cd "$out" && echo TransportChart*.tla)"
