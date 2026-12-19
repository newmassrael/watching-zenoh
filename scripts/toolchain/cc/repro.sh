#!/usr/bin/env bash
# The pinned compiler built from its recipe on this machine, and the manifest of what it installed, to be compared with
# another machine's (`bx --host <machine> --command cc-repro`, bx.toml; docs/design/pinned-host-cc.md, "The same bytes
# on every machine"). The install is made under a directory of this run's own, so two runs build under two paths, and
# is removed at the end; what stays is target/cc-repro/manifest and its one-line digest, written only when the install
# and its own checks passed.
set -euo pipefail
root=$(cd "$(dirname "$0")/../../.." && pwd)
# shellcheck source=scripts/lib/artifact-root.sh
source "$root/scripts/lib/artifact-root.sh"
wz_artifact_root_init "$root" || exit 2
out="$WZ_ARTIFACTS/target/cc-repro"
rm -rf -- "$out"
at=$(mktemp -d)
trap 'rm -rf -- "$at"' EXIT
bash "$root/scripts/toolchain/cc/install.sh" "$at/prefix" "$at"
mkdir -p "$out"
python3 "$root/scripts/lib/cc_manifest.py" "$at/prefix" > "$out/manifest"
python3 "$root/scripts/lib/cc_manifest.py" --digest "$at/prefix" > "$out/digest"
cat "$out/digest"
