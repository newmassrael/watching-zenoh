#!/usr/bin/env bash
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#
# regen-transport-models.sh -- write the TLA+ modules of the proposed charts, the
# transport's (docs/formal/transport) and a group member's (docs/formal/group-tokens),
# with the sce-codegen of the SCE revision wz pins. The modules are never edited by
# hand: the landing queue runs this as the action `formal-transport-models` on each
# candidate that moves a document, what it imports or the pin.
#
# A chart is written as its module, its flat module and the module of its
# assumptions, the transport's once per setting of the preset axis
# `lease-expiry-close`.
set -euo pipefail

repo_root="$(git rev-parse --show-toplevel)"
cd "$repo_root"

# shellcheck source=scripts/lib/sce-codegen-oracle.sh
source scripts/lib/sce-codegen-oracle.sh
sce_codegen_take regen-transport-models || exit 1
bin="$(sce_codegen_binary "$WZ_SCE_DIR")"

# The feature model the transport's document imports. The generator refuses a selection that leaves out what one
# of its features requires there, so the script names what the chart is modelled with and the model
# gives the rest: a manifest that gains an implication moves no line here.
feature_model="sources/features/wz-session-core.scxml"
features=(face-departures session-multicast session-unicast-accept transport-keepalive
          rx-control rx-push rx-response)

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

# The features given and every feature they require in the model, one line, by name.
with_required() {
    python3 -I - "$feature_model" "$@" <<'PY'
import sys
import xml.etree.ElementTree

model, pending = sys.argv[1], sys.argv[2:]
requires = {
    feature.get("name"): (feature.get("requires") or "").split()
    for feature in xml.etree.ElementTree.parse(model).getroot().iter("{http://sce.dev/ext}feature")
}
held = set()
while pending:
    name = pending.pop()
    if name not in requires:
        sys.exit(f"regen-transport-models: {model} holds no feature '{name}'")
    if name not in held:
        held.add(name)
        pending += requires[name]
print(*sorted(held))
PY
}

# The options that select the features given.
select_features() {
    local held names
    held="$(with_required "$@")"
    read -ra names <<<"$held"
    selected=(--features "${names[@]}")
}

# The modules of one chart: where they go, their name, the document, and what the generator is told of
# it beside. The first three are written out in each call: scripts/lib/derive_outputs_gate.py reads
# them there.
written=()
write_chart() {
    local out="$1" module="$2" doc="$3"
    shift 3
    local args=("$@" --module "$module" "$doc")
    mkdir -p "$tmp/$out"
    write_module "$tmp/$out/$module.tla" "${args[@]}"
    write_module "$tmp/$out/${module}Flat.tla" --flat "${args[@]}"
    write_module "$tmp/$out/${module}Assumptions.tla" --assumptions "${args[@]}"
    written+=("$out/$module.tla" "$out/${module}Flat.tla" "$out/${module}Assumptions.tla")
}

select_features "${features[@]}"
write_chart docs/formal/transport TransportChart sources/session/proposed/transport.scxml \
    "${selected[@]}" --queue-slots 1 --delayed-slots 2
select_features "${features[@]}" lease-expiry-close
write_chart docs/formal/transport TransportChartLeaseClose sources/session/proposed/transport.scxml \
    "${selected[@]}" --queue-slots 1 --delayed-slots 2
write_chart docs/formal/group-tokens MemberChart sources/session/proposed/group_member.scxml

# Every module is written before any replaces the tree's, so a refusal leaves none half moved. bx
# runs the action in a copy of its inputs alone, which holds no directory of its outputs.
for path in "${written[@]}"; do
    mkdir -p "${path%/*}"
    mv "$tmp/$path" "$path"
done
echo "regen-transport-models: wrote ${written[*]}"
