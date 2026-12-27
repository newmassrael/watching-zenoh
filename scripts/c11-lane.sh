#!/usr/bin/env bash
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#
# c11-lane.sh -- Layer Bc: the C11 emission of wz's SCE sources, compiled for a
# microcontroller with no C library, weighed, and held to the vectors its
# documents state.
#
#     bash scripts/c11-lane.sh            judge the tree
#     bash scripts/c11-lane.sh --record   write the figures measured into the budget
#
# WHY. wz is to generate Rust and C11 from one source set (docs/zenoh-logic-as-sce-kinds.md,
# section 5, items 1 and 5). Until this lane the C11 half was emitted and judged by
# nothing but its exit status (Layer B's Layer 1); no lane compiled it, linked it or
# ran it (section 9 of that document). The structure is SCE's own C11 gate (SCE ADR
# 0110, vendor/sce/scripts/gates/c11-mcu.sh) applied to wz's documents:
#
#   1. GENERATE. Every document under sources/ but the statecharts (codecs, algorithms,
#      buffer pools, event schemas, links, the feature model), with the standard
#      documents they import, as ONE set: `sce-codegen orchestrate -l c11 --deploy
#      deploy/codec_node.yaml`. One set because a node is built from one source set
#      under one deployment: a deployment is a property of the set (SCE refuses
#      `generate --with-imports --deploy` for that reason), its cross-document
#      validators (links, reassembly) judge the set together, and C11 holds every list
#      in an array of the capacity the deployment gives it. The statecharts are a second
#      set, generated without the deployment: deploy/codec_node.yaml is the one statement
#      of what the codec node places, and it places no machine (the node's generated
#      code is the codec set, out/wz-codecs/node.rs), while a deployed set places each of
#      its statecharts as `generate --deploy` places one, refusing one the deployment
#      does not name. Both sets write into one directory, and no file may be written by
#      both. The generator refuses a whole set when it refuses one document, so a
#      document deploy/c11/refusals.tsv declares refused by the generator is left out of
#      its set and generated alone, with that set's arguments, where it must be refused
#      with the declared words. The statecharts' set is generated as one variant: every
#      feature a statechart of it conditions an element on, with each feature it requires
#      (`--features`, SCE ADR 0057 section 6), which by the model's monotonicity holds every
#      element of every variant. A generic document is in neither set: its arguments bind
#      one document and a set refuses them (SCE ADR 0166, D6), so each instance is generated
#      alone, at every member of its parameter's class.
#   2. COMPILE. A unit with a translation unit of its own (`<unit>.c`, a statechart's
#      machine) is compiled as SCE's own gate compiles a machine: that file, with SCE
#      ADR 0110 D3's flags exactly (Cortex-M4, -ffreestanding -nostdlib -Werror); its
#      functions have external linkage, so every one is compiled and judged. The
#      saved-state unit (`*_saved`) is not: a deployment that does not persist does
#      not link it, and it is the one unit that may use the hosted library (D2). A
#      header-only unit (a codec, an algorithm, a schema, a pool) is its header alone,
#      as its own translation unit, with D3's flags and every inline function kept
#      (-fkeep-inline-functions -fkeep-static-functions): without them it compiles to
#      nothing and nothing is judged. The engine every machine of a program runs on (SCE
#      ADR 0224) is SCE's own source: each unit of it is compiled once, with D3's flags,
#      into one archive, as that gate does.
#   3. FREESTANDING. A unit's object is linked with the engine's archive, from which the
#      linker takes the units the object's tables and doors name, as a deployment's does.
#      What it then holds, those units of the engine among it, may leave undefined only the
#      four memory functions every C environment supplies (SCE ADR 0110 D1), what libgcc of the
#      same multilib defines, and the seams: the functions SCE's runtime headers
#      declare for a core to call and a deployment to define (D2), read as the SCE
#      gate links them, from SCE's MCU board (backends/c/mcu/seams.c): what that file
#      defines that a header of SCE's runtime declares, as the compiler's own
#      -aux-info reads both. Any other undefined symbol is a call into a hosted
#      library and fails, named.
#   4. WEIGH. .text, .rodata, .data and .bss of each unit's object against
#      deploy/c11/footprint.tsv, in both directions, by the compiler that file names. A
#      figure moves only by a commit that re-records it and says what the bytes bought.
#      A header-only unit's figure is its own share: its object less the object of the
#      headers it includes, which hold every inline function of theirs whether the unit
#      calls it or not. Each header of SCE's runtime the units reach has its own share in
#      a row of its own, so a runtime header that grows moves one row, and a unit that
#      starts to include one moves by what it calls and not by the header. A machine's
#      figure is its whole object: it is compiled with no function kept, so what it holds
#      of the runtime is what an image that links it pays, but for the engine, which an
#      image holds once however many machines it links: that is one row, the units of it
#      the machines link between them.
#   5. VECTORS. A document's <sce:test-vector> rows are emitted as <unit>_test.h. Each
#      is compiled with the host's cc and run; every row must hold, and the number of
#      rows the sidecar runs must be the number the document states, so a sidecar that
#      runs nothing is not a pass.
#
# A document the generator refuses, a unit that does not compile and a unit that calls
# something hosted are each a failure unless deploy/c11/refusals.tsv names it with what
# it gives. A named one that passes, or fails with other words, fails too: the table
# only shrinks by the fix it waits for.
#
# The compiler is Arm's build of the release SCE pins
# (vendor/sce/scripts/install_arm_gnu_toolchain.sh, ARM_GNU_TOOLCHAIN_REV), installed by
# scripts/install-arm-gnu-toolchain.sh: the budget's figures are that build's. A machine
# without it, or without the pinned sce-codegen, ends "could not run" (exit 3), which
# the lane's caller turns into a failure when WZ_BC_REQUIRE is set.
#
# Exit: 0 the tree holds; 1 it does not; 3 could not run.

set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"
# shellcheck source=scripts/lib/artifact-root.sh
source "$ROOT/scripts/lib/artifact-root.sh"
wz_artifact_root_init "$ROOT" >/dev/null || exit 3
# shellcheck source=scripts/lib/sce-codegen-oracle.sh
source "$ROOT/scripts/lib/sce-codegen-oracle.sh"

RECORD=0
case "${1:-}" in
    "") ;;
    --record) RECORD=1 ;;
    *) echo "c11-lane: unknown argument '$1' (none, or --record)" >&2; exit 2 ;;
esac

SCE="$ROOT/vendor/sce"
DEPLOY="deploy/codec_node.yaml"
BUDGET="deploy/c11/footprint.tsv"
REFUSALS="deploy/c11/refusals.tsv"
OUT="$(wz_artifact_dir target/c11-lane)"
GEN="$OUT/generated"
CHARTS_GEN="$OUT/charts"
OBJ="$OUT/obj"
HOST="$OUT/host"
REPORT="$OUT/report.md"

cannot_run() { echo "c11-lane: could not run: $1" >&2; exit 3; }
fail() { echo "c11-lane: FAIL: $1" >&2; exit 1; }

# ── the toolchain: Arm's build of the release SCE pins ──────────────────────────
INSTALLER="$SCE/scripts/install_arm_gnu_toolchain.sh"
[[ -f "$INSTALLER" ]] || cannot_run "vendor/sce holds no scripts/install_arm_gnu_toolchain.sh (submodule not checked out?)"
REV="$(sed -n 's/^ARM_GNU_TOOLCHAIN_REV="\(.*\)"$/\1/p' "$INSTALLER")"
[[ -n "$REV" ]] || fail "$INSTALLER states no ARM_GNU_TOOLCHAIN_REV=\"...\" line"
TOOLCHAIN="${ARM_GNU_TOOLCHAIN_ROOT:-$HOME/.local/share/arm-gnu-toolchain/$REV}"
GCC="$TOOLCHAIN/bin/arm-none-eabi-gcc"
NM="$TOOLCHAIN/bin/arm-none-eabi-nm"
AR="$TOOLCHAIN/bin/arm-none-eabi-ar"
SIZE="$TOOLCHAIN/bin/arm-none-eabi-size"
[[ -x "$GCC" && -x "$NM" && -x "$AR" && -x "$SIZE" ]] \
    || cannot_run "Arm GNU Toolchain $REV is not installed at $TOOLCHAIN; run: bash scripts/install-arm-gnu-toolchain.sh"
GCC_VERSION="$("$GCC" --version | sed -n '1p')"
[[ "$GCC_VERSION" == *"Arm GNU Toolchain $REV"* ]] \
    || cannot_run "$GCC is '$GCC_VERSION', not Arm GNU Toolchain $REV"
HOST_CC="${CC:-cc}"
command -v "$HOST_CC" >/dev/null 2>&1 || cannot_run "no host C compiler '$HOST_CC' to run the document vectors with"

# ── the generator: the pinned sce-codegen ───────────────────────────────────────
rc=0
sce_codegen_ensure "Layer Bc" || rc=$?
case "$rc" in
    0) ;;
    2) cannot_run "the pinned sce-codegen is unavailable (see the line above)" ;;
    *) fail "the pinned sce-codegen could not be built" ;;
esac
CODEGEN="$(sce_codegen_binary "$WZ_SCE_DIR")"

# SCE ADR 0110 D3's flags, exactly; a header-only unit adds every inline function kept
# (see the header).
TARGET_FLAGS=(-mcpu=cortex-m4 -mthumb -mfloat-abi=hard -mfpu=fpv4-sp-d16)
D3_FLAGS=("${TARGET_FLAGS[@]}" -std=c11 -ffreestanding -nostdlib -Os -ffunction-sections -fdata-sections
          -Wall -Wextra -Wpedantic -Werror)
KEEP_FLAGS=(-fkeep-inline-functions -fkeep-static-functions)
# The checkout's and the artifact root's absolute paths, mapped away. A unit that reaches
# assert() carries __FILE__ in .rodata, so without this a figure measured the length of the
# directory the tree was checked out in: the pools' .rodata moved by one byte between two
# worktrees whose names differ by one character, and a hosted runner's path is another.
PATH_FLAGS=("-ffile-prefix-map=$ROOT/=" "-ffile-prefix-map=$WZ_ARTIFACTS/=")
RUNTIME_ROOTS=("$SCE/backends/c/runtime/include" "$SCE/backends/c/forge-runtime/include")
INCLUDES=(-I "${RUNTIME_ROOTS[0]}" -I "${RUNTIME_ROOTS[1]}" -I "$GEN")

rm -rf "$OUT"
mkdir -p "$GEN" "$CHARTS_GEN" "$OBJ" "$HOST" "$OUT/refused" "$OUT/control" "$OUT/engine"

FAILURES=()
MEASURED=()
OUT_OF_BAND=()
UNMEASURED=()
COMPILED=0
REFUSED_AS_DECLARED=0
CALLS_AS_DECLARED=0
GENERATION_REFUSED=0

# ── the declared refusals ───────────────────────────────────────────────────────
# Keyed by a unit, or by a document's path for one the generator refuses.
declare -A REFUSED_WHERE REFUSED_WORDS
while IFS=$'\t' read -r unit where words _cause; do
    [[ -z "$unit" || "$unit" == \#* ]] && continue
    REFUSED_WHERE["$unit"]="$where"
    REFUSED_WORDS["$unit"]="$words"
done < "$REFUSALS"

# The standard documents the documents given import, read from their own imports.
standard_imports() {
    python3 - "$@" <<'PY'
import sys
import xml.etree.ElementTree as ET
seen = set()
for path in sys.argv[1:]:
    for node in ET.parse(path).iter():
        src = node.get("src") or ""
        if node.tag.endswith("}import") and src.startswith("sce:std/"):
            seen.add(src)
print("\n".join(sorted(seen)))
PY
}

# The statecharts among the documents given, one per line: the documents whose root states
# `sce:kind="statechart"`.
statecharts() {
    python3 - "$@" <<'PY'
import sys
import xml.etree.ElementTree as ET
for path in sys.argv[1:]:
    if ET.parse(path).getroot().get("{http://sce.dev/ext}kind") == "statechart":
        print(path)
PY
}

# The instances of each generic among the documents given, one line an instance: the document,
# then the `NAME=TYPE` arguments that make it, tab-separated. A generic is instantiated at every
# member of its type parameters' classes (SCE ADR 0166: a document accepted for `$W` of
# `unsigned` is accepted at each of `uint8` to `uint64`), so the lane judges every instance a
# build can make. A generic with a parameter whose arguments are no finite list here (a class
# that is not numeric, a bound, an algorithm) is printed as `!<document>\t<what>`.
generic_instances() {
    python3 - "$@" <<'PY'
import itertools
import sys
import xml.etree.ElementTree as ET
SCE = "{http://sce.dev/ext}"
UNSIGNED = ("uint8", "uint16", "uint32", "uint64")
SIGNED = ("int8", "int16", "int32", "int64")
MEMBERS = {"unsigned": UNSIGNED, "signed": SIGNED, "integer": UNSIGNED + SIGNED,
           "float": ("float32", "float64")}
for path in sys.argv[1:]:
    params, unlisted = [], []
    for node in ET.parse(path).getroot():
        tag = node.tag[len(SCE):] if node.tag.startswith(SCE) else ""
        if tag == "type-param":
            classes = (node.get("of") or "").split()
            if not classes or any(c not in MEMBERS for c in classes):
                unlisted.append(f"type parameter {node.get('name')} of '{node.get('of') or ''}'")
                continue
            members = [t for t in MEMBERS[classes[0]] if all(t in MEMBERS[c] for c in classes)]
            params.append([f"{node.get('name')}={t}" for t in members])
        elif tag in ("bound-param", "algorithm-param"):
            unlisted.append(f"{tag} {node.get('name')}")
    if unlisted:
        print("!" + path + "\t" + "; ".join(unlisted))
    elif params:
        for args in itertools.product(*params):
            print("\t".join((path,) + args))
PY
}

# The variant a set of the statecharts given is generated as, comma-separated: every feature an
# element of one of them is conditioned on (`sce:requires`), with each feature it requires in the
# model they import. Nothing when none imports a feature model; an error when they import more than
# one, since the one selection is held to each statechart's own model.
chart_features() {
    python3 - "$@" <<'PY'
import os
import sys
import xml.etree.ElementTree as ET
sys.path.insert(0, "scripts/lib")
from sce_feature_model import condition_names
SCE = "{http://sce.dev/ext}"
models, read = set(), set()
for path in sys.argv[1:]:
    root = ET.parse(path).getroot()
    imported = [n.get("src") for n in root.iter(SCE + "import") if n.get("kind") == "feature-model"]
    if not imported:
        continue
    models.update(os.path.normpath(os.path.join(os.path.dirname(path), src)) for src in imported)
    for node in root.iter():
        if node.get(SCE + "requires") is not None:
            read.update(condition_names(node.get(SCE + "requires")))
if not models:
    sys.exit(0)
if len(models) > 1:
    sys.exit("the statecharts import more than one feature model: " + ", ".join(sorted(models)))
(model,) = models
requires = {n.get("name"): (n.get("requires") or "").split()
            for n in ET.parse(model).getroot().iter(SCE + "feature")}
selected, todo = set(), sorted(read)
while todo:
    name = todo.pop()
    if name in selected:
        continue
    if name not in requires:
        sys.exit(f"{model} declares no feature '{name}', which a statechart's condition reaches")
    selected.add(name)
    todo.extend(requires[name])
print(",".join(sorted(selected)))
PY
}

# Generate the documents given as one set, with the standard documents they import, into
# the directory $1, its standard error into the file $2, under the deployment $3 (none when
# empty), as the variant $4 of its statecharts (`chart_features`; none when empty). Returns
# the generator's status.
generate_set() {
    local into="$1" errf="$2" deploy="$3" features="$4" doc
    shift 4
    local args=() standard=()
    mapfile -t standard < <(standard_imports "$@")
    for doc in "$@" "${standard[@]}"; do
        [[ -n "$doc" ]] && args+=(--document "$doc")
    done
    if [[ -n "$deploy" ]]; then
        args=(--deploy "$deploy" "${args[@]}")
    fi
    if [[ -n "$features" ]]; then
        args=(--features "$features" "${args[@]}")
    fi
    sce_codegen_spawn "$CODEGEN" "$WZ_SCE_DIR" "$errf" \
        orchestrate -l c11 --input-root sources --output-dir "$into" "${args[@]}"
}

# ── 1. generate the set ─────────────────────────────────────────────────────────
mapfile -t SOURCES < <(LC_ALL=C ls sources/*/*.scxml)
(( ${#SOURCES[@]} > 0 )) || fail "no document under sources/"
declare -A IS_SOURCE IS_CHART IS_GENERIC
while IFS= read -r doc; do
    [[ -n "$doc" ]] && IS_CHART["$doc"]=1
done < <(statecharts "${SOURCES[@]}")
INSTANCES=()
while IFS= read -r line; do
    [[ -z "$line" ]] && continue
    if [[ "$line" == '!'* ]]; then
        doc="${line#!}"
        doc="${doc%%$'\t'*}"
        IS_GENERIC["$doc"]=1
        FAILURES+=("$doc: a generic whose instances this lane cannot list: ${line#*$'\t'}")
    else
        IS_GENERIC["${line%%$'\t'*}"]=1
        INSTANCES+=("$line")
    fi
done < <(generic_instances "${SOURCES[@]}")
CHARTS=()
for doc in "${SOURCES[@]}"; do
    [[ -n "${IS_CHART[$doc]+x}" ]] && CHARTS+=("$doc")
done
CHART_FEATURES=""
if (( ${#CHARTS[@]} > 0 )); then
    CHART_FEATURES="$(chart_features "${CHARTS[@]}")" || fail "the variant of the statecharts' set could not be read"
fi
# DOCUMENTS is every document generated, NODE_DOCUMENTS and CHART_DOCUMENTS its two sets.
DOCUMENTS=()
NODE_DOCUMENTS=()
CHART_DOCUMENTS=()
for doc in "${SOURCES[@]}"; do
    IS_SOURCE["$doc"]=1
    if [[ -n "${IS_GENERIC[$doc]+x}" ]]; then
        [[ -z "${REFUSED_WHERE[$doc]+x}" ]] \
            || FAILURES+=("$doc: a generic, whose instances are generated alone, and $REFUSALS names the document")
        continue
    fi
    deploy="$DEPLOY"
    features=""
    if [[ -n "${IS_CHART[$doc]+x}" ]]; then
        deploy=""
        features="$CHART_FEATURES"
    fi
    if [[ "${REFUSED_WHERE[$doc]:-}" != generate ]]; then
        DOCUMENTS+=("$doc")
        if [[ -n "$deploy" ]]; then
            NODE_DOCUMENTS+=("$doc")
        else
            CHART_DOCUMENTS+=("$doc")
        fi
        continue
    fi
    # Declared refused by the generator: generated alone, with the arguments its set takes.
    alone="$OUT/refused/$(basename "$doc" .scxml)"
    mkdir -p "$alone"
    rc=0
    [[ -z "$features" ]] || features="$(chart_features "$doc")" || fail "the variant of $doc could not be read"
    generate_set "$alone" "$alone.stderr" "$deploy" "$features" "$doc" >"$alone.stdout" || rc=$?
    case "$rc" in
        0)
            FAILURES+=("$doc: generates, and $REFUSALS still names it as refused by the generator; remove its row so it joins the set")
            ;;
        125 | 126)
            cat "$alone.stderr" >&2
            fail "the generation of $doc could not be judged (sce_codegen_spawn returned $rc)"
            ;;
        *)
            got="$(python3 scripts/lib/first_error.py --generator "$alone.stderr")"
            if [[ "$got" == "${REFUSED_WORDS[$doc]}" ]]; then
                GENERATION_REFUSED=$((GENERATION_REFUSED + 1))
            else
                cat "$alone.stderr" >&2
                FAILURES+=("$doc: refused by the generator with other words than $REFUSALS declares: got '$got', declared '${REFUSED_WORDS[$doc]}'")
            fi
            ;;
    esac
done
(( ${#NODE_DOCUMENTS[@]} > 0 )) || fail "every document under sources/ but the statecharts is declared refused"
mapfile -t STANDARD < <(standard_imports "${DOCUMENTS[@]}")
rc=0
generate_set "$GEN" "$OUT/generate.stderr" "$DEPLOY" "" "${NODE_DOCUMENTS[@]}" >"$OUT/generate.stdout" || rc=$?
if (( rc != 0 )); then
    cat "$OUT/generate.stderr" >&2
    fail "the C11 generation of the set exited $rc"
fi
if (( ${#CHART_DOCUMENTS[@]} > 0 )); then
    rc=0
    generate_set "$CHARTS_GEN" "$OUT/generate-charts.stderr" "" "$CHART_FEATURES" "${CHART_DOCUMENTS[@]}" \
        >"$OUT/generate-charts.stdout" || rc=$?
    if (( rc != 0 )); then
        cat "$OUT/generate-charts.stderr" >&2
        fail "the C11 generation of the statecharts exited $rc"
    fi
    for made in "$CHARTS_GEN"/*; do
        [[ -e "$made" ]] || continue
        [[ ! -e "$GEN/$(basename "$made")" ]] \
            || fail "$(basename "$made") is written by both the node's set and the statecharts'"
        cp "$made" "$GEN/"
    done
fi

# Each instance of a generic, generated alone, as `wz-codegen-build`'s `emit_instance`
# generates the Rust one. Only its units are taken: each run writes a source map of its own.
declare -A INSTANCE_OF
n=0
for line in "${INSTANCES[@]}"; do
    IFS=$'\t' read -r -a fields <<<"$line"
    doc="${fields[0]}"
    args=()
    for arg in "${fields[@]:1}"; do
        args+=(--type-arg "$arg")
    done
    n=$((n + 1))
    into="$OUT/instances/$n"
    mkdir -p "$into"
    rc=0
    sce_codegen_spawn "$CODEGEN" "$WZ_SCE_DIR" "$into.stderr" \
        generate -l c11 --input-root sources --output-dir "$into" "${args[@]}" "$doc" >"$into.stdout" || rc=$?
    if (( rc != 0 )); then
        cat "$into.stderr" >&2
        fail "the C11 generation of $doc at ${fields[*]:1} exited $rc"
    fi
    for made in "$into"/*.h "$into"/*.c; do
        [[ -e "$made" ]] || continue
        name="$(basename "$made")"
        [[ ! -e "$GEN/$name" ]] || fail "$name is written by an instance of $doc and by another unit"
        cp "$made" "$GEN/"
        case "$name" in *.h) INSTANCE_OF["${name%.h}"]="$doc" ;; esac
    done
done

UNITS=()
declare -A IS_UNIT
for header in "$GEN"/*.h; do
    [[ -e "$header" ]] || continue
    unit="$(basename "$header" .h)"
    case "$unit" in *_test | *_saved) continue ;; esac
    UNITS+=("$unit")
    IS_UNIT["$unit"]=1
done
(( ${#UNITS[@]} > 0 )) || fail "the generation wrote no header into $GEN"
# Every translation unit the generator wrote is a unit's, but the saved-state one (D2).
for source in "$GEN"/*.c; do
    [[ -e "$source" ]] || continue
    unit="$(basename "$source" .c)"
    case "$unit" in *_saved) continue ;; esac
    [[ -n "${IS_UNIT[$unit]+x}" ]] \
        || FAILURES+=("$(basename "$source"): a translation unit with no header of its name, which no unit compiles")
done

# ── what may stay undefined in a freestanding object ────────────────────────────
LIBGCC="$("$GCC" "${TARGET_FLAGS[@]}" -print-libgcc-file-name)"
[[ -f "$LIBGCC" ]] || cannot_run "the toolchain names no libgcc for ${TARGET_FLAGS[*]} ($LIBGCC)"
declare -A ALLOWED=([memcpy]=1 [memset]=1 [memmove]=1 [memcmp]=1)
while read -r sym; do
    ALLOWED["$sym"]=1
done < <("$NM" -g --defined-only "$LIBGCC" 2>/dev/null | awk 'NF == 3 { print $3 }')
# The seams: what SCE's board defines (the definitions its gate links a machine with)
# that a header of SCE's runtime declares, each as the compiler read it.
BOARD_SEAMS="$SCE/backends/c/mcu/seams.c"
[[ -f "$BOARD_SEAMS" ]] || fail "vendor/sce holds no backends/c/mcu/seams.c, the seams SCE's gate links a machine with"
"$GCC" "${D3_FLAGS[@]}" "${INCLUDES[@]}" -I "$SCE/backends/c/mcu" -fsyntax-only -aux-info "$OBJ/seams.aux" \
    "$BOARD_SEAMS" >"$OBJ/seams.log" 2>&1 \
    || { cat "$OBJ/seams.log" >&2; fail "SCE's board seams ($BOARD_SEAMS) do not compile with D3's flags"; }
mapfile -t SEAMS < <(python3 - "$OBJ/seams.aux" "$BOARD_SEAMS" \
    "$SCE/backends/c/runtime/include" "$SCE/backends/c/forge-runtime/include" <<'PY'
import os
import re
import sys
aux, board, *roots = sys.argv[1:]
board = os.path.realpath(board)
roots = [os.path.realpath(r) + os.sep for r in roots]
# "/* <file>:<line>:<N|O><C|F> */ <declaration>": C a declaration, F a definition.
line_re = re.compile(r"^/\* (.+):\d+:[NO]([CF]) \*/ (.*?)\b([A-Za-z_]\w*) \(")
declared, defined = set(), set()
with open(aux, encoding="utf-8") as f:
    for line in f:
        m = line_re.match(line)
        if not m or "static" in m.group(3).split():
            continue
        path, kind, name = os.path.realpath(m.group(1)), m.group(2), m.group(4)
        if kind == "F" and path == board:
            defined.add(name)
        elif kind == "C" and any(path.startswith(r) for r in roots):
            declared.add(name)
print("\n".join(sorted(defined & declared)))
PY
)
[[ ${#SEAMS[@]} -gt 0 && -n "${SEAMS[0]}" ]] \
    || fail "$BOARD_SEAMS defines no function a header of SCE's runtime declares; the seams could not be read"
for sym in "${SEAMS[@]}"; do
    ALLOWED["$sym"]=1
done

# ── the engine of every machine ─────────────────────────────────────────────────
# SCE ADR 0224: one archive for a program, a unit for each feature a document may use. Its
# row in the budget has the name SCE's build gives the library.
ENGINE_ROW="sce_c_engine"
ENGINE_ARCHIVE="$OUT/engine/lib$ENGINE_ROW.a"
ENGINE_OBJECTS=()
for source in "$SCE"/backends/c/runtime/engine/*.c; do
    [[ -e "$source" ]] || fail "vendor/sce holds no unit of the engine a machine runs on (backends/c/runtime/engine)"
    object="$OUT/engine/$(basename "$source" .c).o"
    "$GCC" "${D3_FLAGS[@]}" "${PATH_FLAGS[@]}" "${INCLUDES[@]}" -c "$source" -o "$object" >"$object.log" 2>&1 \
        || { cat "$object.log" >&2; fail "the engine's $(basename "$source") does not compile with D3's flags"; }
    ENGINE_OBJECTS+=("$object")
done
"$AR" rcs "$ENGINE_ARCHIVE" "${ENGINE_OBJECTS[@]}" || fail "the engine's archive could not be written"
# The units of the engine a link took, as its map names the archive's members, one a line.
engine_units() {
    sed -n "s/.*lib$ENGINE_ROW\.a(\([^)]*\)\.o).*/\1/p" "$1" | LC_ALL=C sort -u
}

# ── the budget ──────────────────────────────────────────────────────────────────
TOLERANCE="$(sed -n 's/^# tolerance: \([0-9][0-9]*\)$/\1/p' "$BUDGET")"
MEASURED_WITH="$(sed -n 's/^# measured-with: \(.*\)$/\1/p' "$BUDGET")"
[[ -n "$TOLERANCE" ]] || fail "$BUDGET states no '# tolerance: <bytes>' line"
declare -A WANT
while IFS=$'\t' read -r unit text rodata data bss; do
    [[ -z "$unit" || "$unit" == \#* ]] && continue
    WANT["$unit"]="$text $rodata $data $bss"
done < "$BUDGET"

# ── the weighing ────────────────────────────────────────────────────────────────
# The bytes of the objects given: ".text .rodata .data .bss".
weigh() {
    "$SIZE" -A -d "$@" |
        awk '$1 ~ /^\.text/ { t += $2 } $1 ~ /^\.rodata/ { r += $2 }
             $1 ~ /^\.data/ { d += $2 } $1 ~ /^\.bss/ { b += $2 }
             END { printf "%d %d %d %d\n", t, r, d, b }'
}

# The headers under the directories $3.. that the compiler's account of a file's includes
# (the file $1, as -H writes it: a dot for each level, then the path) reads from the second
# level to the level $2, one a line, each named as it is included. The first level is the
# header weighed, which the file includes and nothing else.
headers_in() {
    local account="$1" deepest="$2" dots path root
    shift 2
    while read -r dots path; do
        if [[ "$dots" == ..* && "$dots" != *[!.]* ]] && (( ${#dots} <= deepest )); then
            for root in "$@"; do
                if [[ "$path" == "$root/"* ]]; then
                    printf '%s\n' "${path#"$root/"}"
                    break
                fi
            done
        fi
    done < "$account"
}

# WEIGHED: the bytes of the headers $@ as one translation unit with every inline function
# kept, nothing for none. A header may hold no declaration of its own, and no unit's fault
# is judged here, so the compiler warns of nothing.
declare -A HEADERS_WEIGHED=()
WEIGHED=""
weigh_headers() {
    local key="$*" stem
    WEIGHED="0 0 0 0"
    (( $# > 0 )) || return 0
    if [[ -z "${HEADERS_WEIGHED[$key]+x}" ]]; then
        stem="$OBJ/headers-${#HEADERS_WEIGHED[@]}"
        printf '#include "%s"\n' "$@" > "$stem.c"
        "$GCC" "${D3_FLAGS[@]}" "${PATH_FLAGS[@]}" "${KEEP_FLAGS[@]}" -w "${INCLUDES[@]}" \
            -c "$stem.c" -o "$stem.o" >"$stem.log" 2>&1 \
            || { sed -n '1,20p' "$stem.log" >&2; fail "the headers '$key' do not compile for the target as one translation unit"; }
        HEADERS_WEIGHED["$key"]="$(weigh "$stem.o")"
    fi
    WEIGHED="${HEADERS_WEIGHED[$key]}"
}

# OWN: the own share of the header that the translation unit $1 is, whose object weighs $2:
# less the headers it includes. Each header of the runtime it reaches, at any level, joins
# RUNTIME_HEADERS, whose rows are weighed after the units.
declare -A RUNTIME_HEADERS=()
OWN=""
own_share() {
    local src="$1" account="$1.includes" name includes=() whole=() held=()
    "$GCC" "${D3_FLAGS[@]}" -w "${INCLUDES[@]}" -H -fsyntax-only "$src" >/dev/null 2>"$account" \
        || { sed -n '1,20p' "$account" >&2; fail "what $src includes could not be read"; }
    mapfile -t includes < <(headers_in "$account" 2 "${RUNTIME_ROOTS[@]}" "$GEN" "$OUT/control")
    while read -r name; do
        RUNTIME_HEADERS["$name"]=1
    done < <(headers_in "$account" 200 "${RUNTIME_ROOTS[@]}")
    weigh_headers "${includes[@]}"
    read -r -a whole <<<"$2"
    read -r -a held <<<"$WEIGHED"
    OWN="$((whole[0] - held[0])) $((whole[1] - held[1])) $((whole[2] - held[2])) $((whole[3] - held[3]))"
}

# The instrument, before a figure of it is read: of two headers, one including the other,
# each one's own share is the section its function is compiled to.
printf '#ifndef WZ_C11_CONTROL_INNER_H\n#define WZ_C11_CONTROL_INNER_H\nstatic inline int wz_c11_control_inner(int a) { return a * 7 + 1; }\n#endif\n' \
    > "$OUT/control/wz_c11_control_inner.h"
printf '#include "wz_c11_control_inner.h"\nstatic inline int wz_c11_control_outer(int a) { return wz_c11_control_inner(a) ^ (a << 5); }\n' \
    > "$OUT/control/wz_c11_control_outer.h"
INCLUDES+=(-I "$OUT/control")
for name in outer inner; do
    src="$OUT/control/$name.c"
    printf '#include "wz_c11_control_%s.h"\n' "$name" > "$src"
    "$GCC" "${D3_FLAGS[@]}" "${KEEP_FLAGS[@]}" -w "${INCLUDES[@]}" -c "$src" -o "$OUT/control/$name.o"
    want="$("$SIZE" -A -d "$OUT/control/$name.o" | awk -v s=".text.wz_c11_control_$name" '$1 == s { print $2 }')"
    own_share "$src" "$(weigh "$OUT/control/$name.o")"
    [[ -n "$want" && "$OWN" == "$want 0 0 0" ]] \
        || fail "the weighing reads the own share of a header of one function of '$want' bytes as '$OWN'"
done

# Hold the row $1 to its budget: it weighs $2 (".text .rodata .data .bss"), and the report
# says $3 after the verdict.
hold_row() {
    local row="$1" note="$3" verdict="within budget" text rodata data bss wt wr wd wb name got want pair
    read -r text rodata data bss <<<"$2"
    MEASURED+=("$row"$'\t'"$text"$'\t'"$rodata"$'\t'"$data"$'\t'"$bss")
    for pair in "text $text" "rodata $rodata" "data $data" "bss $bss"; do
        read -r name got <<<"$pair"
        if (( got < -TOLERANCE )); then
            FAILURES+=("$row: its .$name is $got bytes, less than the headers it includes hold")
        fi
    done
    if [[ -z "${WANT[$row]+x}" ]]; then
        UNMEASURED+=("$row")
        verdict="unmeasured"
    else
        read -r wt wr wd wb <<<"${WANT[$row]}"
        for pair in "text $text $wt" "rodata $rodata $wr" "data $data $wd" "bss $bss $wb"; do
            read -r name got want <<<"$pair"
            if (( got > want + TOLERANCE || got < want - TOLERANCE )); then
                OUT_OF_BAND+=("$row .$name is $got, budget $want (band $((want - TOLERANCE))..$((want + TOLERANCE)))")
                verdict="out of budget"
            fi
        done
    fi
    printf '| %s | %d | %d | %d | %d | %s%s |\n' "$row" "$text" "$rodata" "$data" "$bss" "$verdict" "$note" >> "$REPORT"
}

{
    printf '# Layer Bc: the C11 emission of the SCE sources\n\n'
    printf -- '- Compiler: %s\n' "$GCC_VERSION"
    printf -- "- Flags: \`%s\`; a header-only unit adds \`%s\`\n" "${D3_FLAGS[*]}" "${KEEP_FLAGS[*]}"
    printf -- "- Sets: %d documents under deployment \`%s\` and %d statechart(s) under none, with %d standard document(s); %d document(s) left out as refused by the generator or generic\n" \
        "${#NODE_DOCUMENTS[@]}" "$DEPLOY" "${#CHART_DOCUMENTS[@]}" "${#STANDARD[@]}" "$(( ${#SOURCES[@]} - ${#DOCUMENTS[@]} ))"
    printf -- "- The statecharts' variant: %s\n" "${CHART_FEATURES:-as written, none imports a feature model}"
    printf -- "- Instances of generic documents, each generated alone: %d\n" "${#INSTANCES[@]}"
    printf -- "- Seams a unit may leave undefined (\`%s\` defines, SCE's runtime declares): %s\n\n" \
        "${BOARD_SEAMS#"$ROOT"/}" "${SEAMS[*]}"
    printf '| Unit | .text | .rodata | .data | .bss | verdict |\n|---|---|---|---|---|---|\n'
} > "$REPORT"

declare -A ENGINE_LINKED=()
for unit in "${UNITS[@]}"; do
    obj="$OBJ/$unit.o"
    log="$OBJ/$unit.log"
    if [[ -f "$GEN/$unit.c" ]]; then
        src="$GEN/$unit.c"
        flags=("${D3_FLAGS[@]}" "${PATH_FLAGS[@]}")
    else
        src="$OBJ/$unit.c"
        printf '#include "%s.h"\n' "$unit" > "$src"
        flags=("${D3_FLAGS[@]}" "${PATH_FLAGS[@]}" "${KEEP_FLAGS[@]}")
    fi
    declared_where="${REFUSED_WHERE[$unit]:-}"
    rc=0
    "$GCC" "${flags[@]}" "${INCLUDES[@]}" -c "$src" -o "$obj" >"$log" 2>&1 || rc=$?

    # ── 2. a unit that does not compile ──
    if (( rc != 0 )); then
        got="$(python3 scripts/lib/first_error.py --c "$log")"
        if [[ -n "$declared_where" ]]; then
            want="$declared_where"$'\t'"${REFUSED_WORDS[$unit]}"
            if [[ "$got" == "$want" ]]; then
                REFUSED_AS_DECLARED=$((REFUSED_AS_DECLARED + 1))
                printf '| %s | | | | | refused as declared |\n' "$unit" >> "$REPORT"
                continue
            fi
            FAILURES+=("$unit: refused with other words than $REFUSALS declares: got '${got//$'\t'/: }', declared '${want//$'\t'/: }'")
        else
            FAILURES+=("$unit: does not compile for the target with SCE ADR 0110 D3's flags: ${got//$'\t'/: }")
            sed -n '1,20p' "$log" >&2
        fi
        printf '| %s | | | | | does not compile |\n' "$unit" >> "$REPORT"
        continue
    fi
    if [[ -n "$declared_where" && "$declared_where" != undefined ]]; then
        FAILURES+=("$unit: compiles, and $REFUSALS still names it as refused; remove its row")
    fi
    COMPILED=$((COMPILED + 1))

    # ── 3. freestanding ──
    # A partial link: what the unit and the engine's units it names leave to an image stays
    # undefined in it, and nothing else of the archive is taken.
    linked="$OBJ/$unit.linked.o"
    if ! "$GCC" "${TARGET_FLAGS[@]}" -nostdlib -r -Wl,-Map="$OBJ/$unit.map" -o "$linked" "$obj" "$ENGINE_ARCHIVE" >>"$log" 2>&1; then
        sed -n '1,20p' "$log" >&2
        FAILURES+=("$unit: does not link with the engine")
        printf '| %s | | | | | does not link |\n' "$unit" >> "$REPORT"
        continue
    fi
    mapfile -t engine < <(engine_units "$OBJ/$unit.map")
    for name in "${engine[@]}"; do
        ENGINE_LINKED["$name"]=1
    done
    hosted=()
    while read -r sym; do
        [[ -z "${ALLOWED[$sym]+x}" ]] && hosted+=("$sym")
    done < <("$NM" -u "$linked" | awk '{ print $NF }' | LC_ALL=C sort -u)
    calls=""
    (( ${#engine[@]} == 0 )) || calls="; the engine's ${engine[*]}"
    if (( ${#hosted[@]} > 0 )); then
        if [[ "$declared_where" == undefined && "${hosted[*]}" == "${REFUSED_WORDS[$unit]}" ]]; then
            CALLS_AS_DECLARED=$((CALLS_AS_DECLARED + 1))
            calls+="; calls ${hosted[*]} as declared"
        elif [[ "$declared_where" == undefined ]]; then
            FAILURES+=("$unit: calls other hosted symbols than $REFUSALS declares: got '${hosted[*]}', declared '${REFUSED_WORDS[$unit]}'")
        else
            FAILURES+=("$unit: calls what no freestanding image has: ${hosted[*]}")
        fi
    elif [[ "$declared_where" == undefined ]]; then
        FAILURES+=("$unit: calls nothing hosted, and $REFUSALS still names it as calling '${REFUSED_WORDS[$unit]}'; remove its row")
    fi

    # ── 4. weigh ──
    figures="$(weigh "$obj")"
    if [[ ! -f "$GEN/$unit.c" ]]; then
        own_share "$src" "$figures"
        figures="$OWN"
    fi
    hold_row "$unit" "$figures" "$calls"
done

# The engine, once for them all: the units of it the machines link between them.
declare -A IS_ENGINE_ROW=()
if (( ${#ENGINE_LINKED[@]} > 0 )); then
    mapfile -t engine < <(printf '%s\n' "${!ENGINE_LINKED[@]}" | LC_ALL=C sort)
    objects=("${engine[@]/#/$OUT/engine/}")
    IS_ENGINE_ROW["$ENGINE_ROW"]=1
    hold_row "$ENGINE_ROW" "$(weigh "${objects[@]/%/.o}")" "; ${#engine[@]} of its ${#ENGINE_OBJECTS[@]} units: ${engine[*]}"
fi

# Each header of the runtime, its own share. Weighing one may reach another, which the
# units reached through it, so the set is whole before the first.
mapfile -t HEADER_ROWS < <(printf '%s\n' "${!RUNTIME_HEADERS[@]}" | LC_ALL=C sort)
(( ${#RUNTIME_HEADERS[@]} > 0 )) || HEADER_ROWS=()
declare -A IS_HEADER_ROW=()
for header in "${HEADER_ROWS[@]}"; do
    IS_HEADER_ROW["$header"]=1
    src="$OBJ/runtime-${#IS_HEADER_ROW[@]}.c"
    printf '#include "%s"\n' "$header" > "$src"
    weigh_headers "$header"
    own_share "$src" "$WEIGHED"
    hold_row "$header" "$OWN" ""
done

# A budget row or a refusal whose unit the set no longer has names nothing, and nor does a
# row of a runtime header no unit reaches, or the engine's where no unit links it.
# Membership is read from the set, not from a pipe into `grep -q`: under pipefail a grep that stops at its
# first match leaves the writer a SIGPIPE and the pipe reads as "absent".
for unit in "${!WANT[@]}"; do
    [[ -n "${IS_UNIT[$unit]+x}" || -n "${IS_HEADER_ROW[$unit]+x}" || -n "${IS_ENGINE_ROW[$unit]+x}" ]] \
        || FAILURES+=("$BUDGET holds a row for '$unit', which the set does not generate or include")
done
for unit in "${!REFUSED_WHERE[@]}"; do
    if [[ "${REFUSED_WHERE[$unit]}" == generate ]]; then
        [[ -n "${IS_SOURCE[$unit]+x}" ]] \
            || FAILURES+=("$REFUSALS names the document '$unit', which is not under sources/")
    else
        [[ -n "${IS_UNIT[$unit]+x}" ]] \
            || FAILURES+=("$REFUSALS names '$unit', which the set does not generate")
    fi
done

# ── 5. the document vectors, on the host ────────────────────────────────────────
VECTOR_UNITS=0
VECTOR_ROWS=0
for sidecar in "$GEN"/*_test.h; do
    [[ -e "$sidecar" ]] || continue
    unit="$(basename "$sidecar" _test.h)"
    doc=""
    for candidate in "${DOCUMENTS[@]}"; do
        [[ "$candidate" == */"$unit".scxml ]] && { doc="$candidate"; break; }
    done
    [[ -n "$doc" || -z "${INSTANCE_OF[$unit]+x}" ]] || doc="${INSTANCE_OF[$unit]}"
    [[ -n "$doc" ]] || { FAILURES+=("$unit: a vector sidecar of no document of the set"); continue; }
    stated="$(grep -c '<sce:test-vector[ >]' "$doc" || true)"
    # A row reports a failure in a line it opens with its document's line number
    # (`sce_forge_test_vector_line(.., <line>u)`), one number per row.
    runs="$( { grep -oE 'sce_forge_test_vector_line\([^)]*, [0-9]+u\)' "$sidecar" || true; } | LC_ALL=C sort -u | wc -l)"
    if (( runs != stated )); then
        FAILURES+=("$unit: the document states $stated vector(s) and its sidecar runs $runs")
        continue
    fi
    prog="$HOST/$unit"
    printf '#include <stdio.h>\n#include "%s.h"\n#include "%s_test.h"\nint main(void) {\n    int failures = test_vector_%s();\n    printf("%%d\\n", failures);\n    return failures != 0;\n}\n' \
        "$unit" "$unit" "$unit" > "$prog.c"
    # A failed row's line goes through the log seam; the host's definition is SCE's own.
    if ! "$HOST_CC" -std=c11 -Wall -Wextra -Wpedantic -Werror "${INCLUDES[@]}" "$prog.c" \
        "$ROOT/vendor/sce/backends/c/runtime/posix/log.c" -o "$prog" >"$prog.log" 2>&1; then
        sed -n '1,20p' "$prog.log" >&2
        FAILURES+=("$unit: its vector sidecar does not compile on the host")
        continue
    fi
    rc=0
    "$prog" >"$prog.out" 2>&1 || rc=$?
    if (( rc != 0 )); then
        cat "$prog.out" >&2
        FAILURES+=("$unit: $(tail -n 1 "$prog.out") of its $runs document vector(s) failed")
        continue
    fi
    VECTOR_UNITS=$((VECTOR_UNITS + 1))
    VECTOR_ROWS=$((VECTOR_ROWS + runs))
done

{
    printf "\n- Compiled freestanding: %d, of which %d call what \`%s\` declares; refused as it declares: %d unit(s), %d document(s) by the generator\n" \
        "$COMPILED" "$CALLS_AS_DECLARED" "$REFUSALS" "$REFUSED_AS_DECLARED" "$GENERATION_REFUSED"
    printf -- '- Document vectors held on the host: %d row(s) of %d document(s)\n' "$VECTOR_ROWS" "$VECTOR_UNITS"
} >> "$REPORT"

if (( RECORD )); then
    {
        sed -n '/^#/p' "$BUDGET" | sed "s|^# measured-with: .*$|# measured-with: $GCC_VERSION|"
        printf '%s\n' "${MEASURED[@]}" | LC_ALL=C sort
    } > "$BUDGET.new"
    mv "$BUDGET.new" "$BUDGET"
    echo "c11-lane: recorded ${#MEASURED[@]} row(s) into $BUDGET with $GCC_VERSION; read the diff and say in the commit what the bytes bought"
fi

if (( ${#FAILURES[@]} > 0 )); then
    printf '  [Bc] %s\n' "${FAILURES[@]}" >&2
    fail "${#FAILURES[@]} finding(s); the report is $REPORT"
fi
if (( ! RECORD )); then
    if (( ${#UNMEASURED[@]} > 0 )); then
        fail "$BUDGET holds no figures for: ${UNMEASURED[*]}; measure them with --record and say in the commit what was measured"
    fi
    if (( ${#OUT_OF_BAND[@]} > 0 )); then
        printf '  [Bc] %s\n' "${OUT_OF_BAND[@]}" >&2
        printf '  [Bc] running %s; the budget was measured with %s\n' "$GCC_VERSION" "$MEASURED_WITH" >&2
        fail "a unit's cost on the target is outside its budget; re-record with --record if the change is meant"
    fi
fi
echo "Bc: $COMPILED unit(s) compiled with no C library and weighed, $CALLS_AS_DECLARED calling what is declared, $REFUSED_AS_DECLARED refused as declared, $GENERATION_REFUSED document(s) refused by the generator as declared, $VECTOR_ROWS document vector(s) of $VECTOR_UNITS document(s) held, ${#HEADER_ROWS[@]} runtime header(s) weighed apart, ${#ENGINE_LINKED[@]} of the engine's ${#ENGINE_OBJECTS[@]} unit(s) linked"
