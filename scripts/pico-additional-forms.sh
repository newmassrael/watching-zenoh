#!/usr/bin/env bash
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#
# Build the pico C ABI library in its two forms from one feature list, on Linux, for the
# differential test that holds them to one wire (docs/capi-pico-additional-library.md):
#
#   scripts/pico-additional-forms.sh [<wz-capi-pico features>]
#
# The features are those of the library beyond its default build (a comma list), the additional
# features among them; by default the ones the differential scenario runs
# (crates/wz-capi-pico/tests/c/additional_split_scenario.c). Under the artifact root
# (scripts/lib/artifact-root.sh), in target/pico-forms:
#
#   single/libwz_capi_pico.so       the one library: the core and the doors
#   split/libwz_capi_pico.so        the core alone (`--cfg wz_additional_apart`)
#   split/libzext_pico.so    the doors as a library of their own, which needs the core
#   include/                        zenoh-pico's headers with the config.h of this feature list's
#                                   arm, zext.h and zext_spi.h: one set for both forms, which share
#                                   the arm
#   features                        the feature list, one line
#
# The doors' library is built with the features of that list it declares (the doors and the arm of
# the C types they read), over its defaults, which are the arm of the core's default build. Each
# form's exports are read back before the script ends: the core alone exports none of the doors,
# and the doors' library exports them and nothing of the core's. And the headers state what the
# library exports: the functions zext.h and zext_spi.h (the interface the doors' library calls the
# core through, which zext.h does not include) declare under this list's config.h (zext-declared,
# one per line) are the zext_ exports of the one library, and of the core and the doors' library
# together, no more and no fewer. Exit 0 when both forms were built and read back so; non-zero,
# with the reason, otherwise.

set -u

features="${1:-call-cause,e2e-sender,e2e-receiver,replay-cache,time-base}"
# shellcheck source=scripts/lib/artifact-root.sh
source "$(dirname "$0")/lib/artifact-root.sh"
wz_artifact_root_init "$PWD" || exit 2
out="$WZ_ARTIFACTS/target/pico-forms"
build="$out/build"
py="$(command -v python3 || command -v python || true)"
if [ -z "$py" ]; then
    echo "pico-additional-forms: no python to read cargo's reports" >&2
    exit 2
fi

fail() {
    echo "pico-additional-forms: $1" >&2
    exit 1
}

rm -rf "$out/single" "$out/split" "$out/include"
mkdir -p "$out/single" "$out/split" "$out/include" "$build"

# The headers zenoh-pico's own build installs, named by cargo's report of that build: the same
# text for every arm but config.h, which is rendered for this list below (as the Windows package
# takes them, scripts/lib/pico_windows_package.py).
report="$(mktemp)"
(cd crates && cargo build --message-format=json-render-diagnostics -p zenoh-pico-sys \
    --target-dir "$build") > "$report" || fail "the pico headers did not build"
inc="$("$py" - "$report" <<'PY'
import json, os, sys
found = set()
for line in open(sys.argv[1], encoding="utf-8"):
    if not line.startswith("{"):
        continue
    msg = json.loads(line)
    if msg.get("reason") == "build-script-executed" and "zenoh-pico-sys" in msg.get("package_id", ""):
        found.add(os.path.join(msg["out_dir"], "include"))
if len(found) != 1:
    sys.exit(f"cargo reported {len(found)} zenoh-pico-sys build(s), not one")
print(found.pop())
PY
)" || fail "the build named no single pico header arm"
rm -f "$report"

# The library is the C library's crate, `wz-capi-pico-lib`, each feature named through its
# dependency on the ABI crate (`abi/`), built as it is packaged: without `std`, by the `capi-nostd`
# profile and its configuration, for the host's own target (crates/.cargo/capi-nostd.toml).
host_triple="$(rustc -vV | sed -n 's/^host: //p' | tr -d '\r')"
[ -n "$host_triple" ] || fail "rustc named no host target"
lib_dir="$build/$host_triple/capi-nostd"
nostd_args=(--profile capi-nostd --config .cargo/capi-nostd.toml --target "$host_triple")

# The one library: the core and the doors.
core_features=()
if [ -n "$features" ]; then
    core_features=(--features "abi/${features//,/,abi/}")
fi
(cd crates && cargo build -p wz-capi-pico-lib ${core_features[@]+"${core_features[@]}"} \
    "${nostd_args[@]}" --target-dir "$build") || fail "the one library did not build"
cp "$lib_dir/libwz_capi_pico.so" "$out/single/" || fail "the one library is not where cargo builds it"

# The core alone: the same crate and features, with the doors left to the other library. Built after
# the one library into the same directory, so it replaces that file, which was copied out above. The
# cfg is the ABI crate's, which `cargo rustc` would give only to the library's own crate, so it is
# given to every crate of the target through a configuration whose array cargo joins with the one
# the form without `std` names.
apart_args=(--config "target.'cfg(unix)'.rustflags = ['--cfg', 'wz_additional_apart']")
(cd crates && cargo build -p wz-capi-pico-lib ${core_features[@]+"${core_features[@]}"} \
    "${nostd_args[@]}" "${apart_args[@]}" --target-dir "$build") || fail "the core alone did not build"
cp "$lib_dir/libwz_capi_pico.so" "$out/split/" || fail "the core alone is not where cargo builds it"

# The doors' library, linked to the core just built: the features of the list it declares, built as
# the core is, without `std`, by the same profile and configuration, and with the core's flags, so
# the crates both link are compiled once.
ext_features="$( (cd crates && cargo metadata --format-version 1 --no-deps) | "$py" -c '
import json, sys
features = [f for f in sys.argv[1].split(",") if f]
meta = json.load(sys.stdin)
ext = next(p for p in meta["packages"] if p["name"] == "wz-capi-pico-ext")
declared = set(ext["features"]) - {"default"}
print(",".join(f for f in features if f in declared))
' "$features")" || fail "the doors' library's features could not be read"
ext_args=()
if [ -n "$ext_features" ]; then
    ext_args=(--features "$ext_features")
fi
(cd crates && WZ_CAPI_PICO_CORE_DIR="$lib_dir" cargo build -p wz-capi-pico-ext \
    ${ext_args[@]+"${ext_args[@]}"} "${nostd_args[@]}" "${apart_args[@]}" --target-dir "$build") \
    || fail "the doors' library did not build"
cp "$lib_dir/libzext_pico.so" "$out/split/" || fail "the doors' library is not where cargo builds it"

# One header set for both forms: the installed tree with the config.h of this list's arm.
cp -R "$inc"/. "$out/include"/ || fail "the pico headers could not be copied"
"$py" scripts/lib/wz_config.py --pico-config-h "$features" > "$out/include/zenoh-pico/config.h" \
    || fail "the header of the arm did not render"
"$py" scripts/lib/capi_headers.py stage "$out/include" "$out/include/zenoh-pico/config.h" \
    || fail "zext.h and its zext/ headers could not be staged"
echo "$features" > "$out/features"

# Read each form's exports back: a door is in the one library and in the doors' library, never in
# the core alone, and the doors' library exports nothing of the core's.
exports() { nm -D --defined-only "$1" | awk '{print $NF}'; }
has() { exports "$1" | grep -qx "$2"; }
door=zext_e2e_sender_new
has "$out/single/libwz_capi_pico.so" "$door" || fail "the one library does not export $door"
has "$out/split/libzext_pico.so" "$door" || fail "the doors' library does not export $door"
has "$out/split/libzext_pico.so" zext_additional_interface \
    || fail "the doors' library does not export zext_additional_interface"
if has "$out/split/libwz_capi_pico.so" "$door"; then
    fail "the core alone exports $door: the doors were not left out"
fi
has "$out/split/libwz_capi_pico.so" zext_interface_major_3 \
    || fail "the core alone does not export the extension interface"
if has "$out/split/libzext_pico.so" z_open; then
    fail "the doors' library exports z_open: it carries the core"
fi
# The headers state what the library exports. zext.h declares a door only under the macro of its
# capability in config.h, so preprocessed with this arm's config.h it names the library's zext_
# functions: one the library leaves out and the header declares fails a program at its link rather
# than at its compile, and one the header leaves out is an export no program can call. The
# interface the doors' library calls the core through is declared apart, in zext_spi.h, which a
# program does not include and zext.h does not either: its functions are exports too, so the
# two headers together are what the library exports.
pp="$build/zext-preprocessed.c"
printf '#include <zenoh-pico.h>\n#include "zext.h"\n#include "zext_spi.h"\n' \
    | "${CC:-cc}" -E -P -DZENOH_LINUX -I "$out/include" -x c - > "$pp" \
    || fail "zext.h and zext_spi.h did not preprocess under the arm's config.h"
"$py" - "$pp" > "$out/zext-declared" <<'PY' || fail "the functions the zext headers declare could not be read"
import re, sys
text = open(sys.argv[1], encoding="utf-8").read()
# Every brace body, innermost first, so what is left is the file scope.
while True:
    text, n = re.subn(r"\{[^{}]*\}", " @ ", text)
    if not n:
        break
# A body after a parameter list was a definition: it ends its statement and exports nothing.
text = re.sub(r"\)\s*@", ") @definition;", text)
names = set()
for stmt in text.split(";"):
    stmt = " ".join(stmt.split())
    if not stmt or stmt.startswith("typedef") or "@definition" in stmt:
        continue
    # The first zext_ name before a parameter list is the declarator; one after "(*" is a pointer.
    found = re.search(r"\b(zext_\w+)\s*\(", stmt)
    if found and not stmt[: found.start()].rstrip().endswith("(*"):
        names.add(found.group(1))
for name in sorted(names):
    print(name)
PY
# One byte order for the sort and the comparison, the order Python sorts the declared names in.
zext_exports() { grep -h '^zext_' "$@" | LC_ALL=C sort -u; }
same_as_declared() {
    local missing extra
    missing="$(LC_ALL=C comm -23 "$out/zext-declared" "$2" | tr '\n' ' ')"
    extra="$(LC_ALL=C comm -13 "$out/zext-declared" "$2" | tr '\n' ' ')"
    [ -z "$missing" ] || fail "zext.h or zext_spi.h declares what $1 does not export: $missing"
    [ -z "$extra" ] || fail "$1 exports what neither zext.h nor zext_spi.h declares: $extra"
}
exports "$out/single/libwz_capi_pico.so" > "$build/single.exports"
exports "$out/split/libwz_capi_pico.so" > "$build/core.exports"
exports "$out/split/libzext_pico.so" > "$build/ext.exports"
zext_exports "$build/single.exports" > "$build/single.zext"
zext_exports "$build/core.exports" "$build/ext.exports" > "$build/split.zext"
same_as_declared "the one library" "$build/single.zext"
same_as_declared "the core and the doors' library" "$build/split.zext"
rm -f "$pp" "$build"/single.* "$build"/core.exports "$build"/ext.exports "$build"/split.zext

echo "pico-additional-forms: both forms of [$features] in $out"
