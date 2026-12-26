#!/usr/bin/env bash
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#
# verify-codegen.sh — drive sce-codegen across all supported backends
# for a watching-zenoh SCXML source, optionally body-diffing against
# an SCE-upstream fixture that should emit body-equivalent generated
# code (after stem normalization per the watching-zenoh symbol naming
# convention; see sources/README.md "Symbol naming convention").
#
# Usage:
#   scripts/verify-codegen.sh <scxml> [<sce-upstream-fixture>]
#
# Verification layers:
#
#   Layer 1 — emit-success: each backend runs to exit 0 and writes ≥1
#             file. Catches codegen regressions ("Python statechart not
#             supported", missing template, malformed SCXML, etc.).
#
#   Layer 2 — body-golden (only if upstream fixture supplied): the
#             per-backend emit-tree of the watching-zenoh source is
#             body-equivalent to the emit-tree of the SCE-upstream
#             fixture AFTER STEM NORMALIZATION and RFC §5.O
#             traceability-anchor strip.
#
#             R39 closure of the R31-R38 stale carry: previously this
#             layer reported MISMATCH whenever the input/upstream pair
#             had different file stems (the wz convention). That was a
#             misclassification — the body content matched, only the
#             filename + per-language-cased symbol differed. The R39
#             normalization fix extracts each side's file stem and
#             substitutes ALL its case variants
#             (snake_case / PascalCase / camelCase / SCREAMING_SNAKE_CASE)
#             with a canonical __STEM__ placeholder in BOTH filenames
#             AND file contents, then byte-diffs the normalized trees.
#             True body match → `golden=match`. True semantic
#             divergence → `golden=mismatch`.
#
#             Caveat — Layer 2 is structurally tautological for body-
#             byte-identical SCXML inputs: same SCXML body + same SCE
#             codegen = same output by construction. Layer 2's actual
#             job is to catch the case where a wz author accidentally
#             diverges the SCXML body from the SCE fixture without an
#             audit-traced rationale. The real interop validation is
#             Layer 3 (below).
#
#   Layer 3 — wire-interop (active since R42, integrated R48):
#             wz-emitted encoder produces wire bytes for a logical
#             message; zenoh-pico's own `_z_*_encode` (via the
#             zenoh-pico-sys FFI bridge) produces wire bytes for the
#             same logical message; the two byte sequences MUST be
#             byte-equivalent. This is the ONLY layer that proves
#             real wire interop.
#
#             Per-codec Layer 3 tests live in
#             `crates/wz-integration-tests/tests/layer3_<stem>.rs`.
#             For each input SCXML this script runs the matching
#             layer3 test via cargo test if one exists; codecs
#             without a paired layer3 test report `layer3=skip` and
#             are listed in the carry-forward (R47b expansion).
#
# RFC §5.O traceability anchors (source-hash + SCE-MAP) are *required*
# to differ between two SCXML inputs with different paths or byte
# contents — that is their job (Round 15 finding). Stripping them
# before diff yields the body-equivalence check that the byte-golden
# acceptance gate semantically intends.
#
# Backends: rust, cpp, kotlin, go, c11, python. Vendor pin 11f1032d
# closes the Python statechart 6th-backend parity gap (R30 bump).
#
# Exit codes:
#   0  all backends emit-success, or are refused in the words UNLOWERED_ON states for the stem;
#      Layer 2 body-match where it ran.
#   1  one or more backends fail emit, OR Layer 2 body-mismatch.
#   2  usage error (missing input, missing fixture, sce-codegen
#      binary not built).
#
# See sources/README.md "Symbol naming convention (architectural
# decision — R39)" for the wz-stem rationale and the Layer 2/3
# distinction.

set -uo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
# The library says which binary to run (the machine's oracle store's build of this vendor/sce
# state, else the checkout's, where scripts/build-sce.sh writes it under the artifact-root rule),
# and how to read the stamp beside it.
# shellcheck source=scripts/lib/sce-codegen-oracle.sh
source "$ROOT/scripts/lib/sce-codegen-oracle.sh"
SCE_CODEGEN="$(sce_codegen_binary "$ROOT/vendor/sce")"

if [[ $# -lt 1 || $# -gt 2 ]]; then
    echo "usage: $0 <scxml> [<sce-upstream-fixture>]" >&2
    exit 2
fi

INPUT="$1"
UPSTREAM="${2:-}"

if [[ ! -f "$INPUT" ]]; then
    echo "verify-codegen: input not found: $INPUT" >&2
    exit 2
fi
if [[ -n "$UPSTREAM" && ! -f "$UPSTREAM" ]]; then
    echo "verify-codegen: upstream fixture not found: $UPSTREAM" >&2
    exit 2
fi
if [[ ! -x "$SCE_CODEGEN" ]]; then
    echo "verify-codegen: $SCE_CODEGEN not built. run scripts/build-sce.sh" >&2
    exit 2
fi

# REFUSE a binary from another revision — do not rebuild one here. This script
# is called once per codec (21 times from Layer B), so repairing would be the
# caller's job done 21 times; Layer B calls `sce_codegen_ensure` before the
# loop. But it is also a script a developer runs by hand, and every verdict it
# prints is a claim about the pinned SCE. A foreign binary makes those verdicts
# claims about a different one — measured at R114 as spurious rust+cpp
# mismatches on msg_del/query/request. See scripts/lib/sce-codegen-oracle.sh.
_vc_want="$(sce_codegen_source_token "$ROOT/vendor/sce" || true)"
_vc_have="$(sce_codegen_stamped_token "$(sce_codegen_stamp_of "$SCE_CODEGEN")" || true)"
if [[ -n "$_vc_want" && "$_vc_have" != "$_vc_want" ]]; then
    echo "verify-codegen: sce-codegen is not the pinned build." >&2
    echo "  built from: ${_vc_have:-<unstamped, predates the provenance gate>}" >&2
    echo "  tree pins:  $_vc_want" >&2
    echo "  run: bash scripts/build-sce.sh" >&2
    exit 2
fi

BACKENDS=("rust" "cpp" "kotlin" "go" "c11" "python")

# The backends a document is known to be refused on, by name, for a construct SCE does not lower
# there yet: a stem, the backends, and the words of the refusal, which is SCE's own statement of
# why (`generate/unsupported-feature`, exit 7). A listed backend passes only when it is refused
# with exactly those words; one that emits, or fails any other way, is a failure, so the entry
# goes the day SCE lowers the construct there and cannot hide another fault meanwhile.
#
#   take_generation -- the table it writes is a `map<record, uint64>` it takes `inout`, and SCE
#             lowers a map in an algorithm on Rust and C11 only (`ALGORITHM_MAP_BACKENDS` in
#             vendor/sce/sce-build/src/forge/codegen_matrix.rs; docs/adr/0108, D10). wz builds
#             it for Rust; C11 emits too.
#   request -- its Query arm is crossed by a build without `request-query` (`unbuilt="cross"`,
#             vendor/sce/docs/adr/0072, the amendment of 2026-12-15), and the C++ printer prints no
#             crossing yet (`prints_crossed_arm` in vendor/sce/sce-build/src/forge/generator.rs).
#   network_message -- it imports `request`, whose refusal it carries.
declare -A UNLOWERED_ON=(
    [take_generation]="cpp kotlin go python"
    [request]="cpp"
    [network_message]="cpp"
)
declare -A UNLOWERED_BECAUSE=(
    [take_generation]="does not lower a map or a set in an algorithm yet (docs/adr/0108, D10)"
    [request]="is crossed by a build without its feature (unbuilt=\"cross\"), which has no Cpp lowering yet"
    [network_message]="is crossed by a build without its feature (unbuilt=\"cross\"), which has no Cpp lowering yet"
)

# sce-codegen Go backend wants an import-path prefix; supply a stable
# dummy so fixtures without explicit imports still emit cleanly.
GO_MOD_PREFIX="watching-zenoh/verify"

WORK="$(mktemp -d -t sce-verify-XXXXXX)"
trap 'rm -rf "$WORK"' EXIT

# Extract the file stem (basename without `.scxml` extension).
extract_stem() {
    local path="$1"
    local base
    base="$(basename "$path")"
    echo "${base%.scxml}"
}

# Print one stem per line for each `<sce:import src="X.scxml">`
# directive in the supplied SCXML file (1 level — does not recurse
# into the imported codecs). Each import contributes its own stem to
# the per-pair stem set for normalize_tree because the generator emits
# `use super::<stem>::<PascalStem>` references in the consumer's
# output. Without the import stems, codecs with imports (msg_put,
# ext_entry, etc.) cannot reach golden=match even when bodies are
# semantically equivalent.
extract_import_stems() {
    local path="$1"
    grep -oE 'src="[^"]+\.scxml"' "$path" \
        | sed -E 's|src="||; s|\.scxml"||; s|.*/||'
}

# Print the 4 case variants of a snake_case stem (one per line):
#   snake_case / PascalCase / camelCase / SCREAMING_SNAKE_CASE.
# Order of emission matters only for legibility; the substitution loop
# in normalize_tree applies all four against each file. The variants
# are mutually substring-free for typical zenoh-pico-style names
# (snake has no uppercase; Pascal/camel have no underscores; SCREAMING
# has no lowercase), so substitution order is irrelevant.
stem_variants() {
    local snake="$1"
    local -a parts
    IFS=_ read -ra parts <<< "$snake"
    local pascal=""
    for p in "${parts[@]}"; do
        pascal+="${p^}"
    done
    local camel="${pascal,}"
    local screaming="${snake^^}"
    printf '%s\n%s\n%s\n%s\n' "$snake" "$pascal" "$camel" "$screaming"
}

emit() {
    local label="$1" backend="$2" scxml="$3"
    shift 3
    # The rest are the instance's arguments (`--type-arg W=uint8` ...), named in the output
    # directory so each instance of a generic is emitted and counted apart.
    local -a instance_args=("$@")
    local out
    out="$WORK/$label/$backend$(instance_dir "${instance_args[@]}")"
    mkdir -p "$out"

    local stderr_file="$out/.stderr"
    local extra_args=()
    if [[ "$backend" == "go" ]]; then
        extra_args+=("--go-module-prefix" "$GO_MOD_PREFIX")
    fi
    # R3011 — the C++ backend is emitted WITHOUT clang-format. From the SCE pin
    # of R3008 on, generating C++ formats it by default and refuses to run
    # unless clang-format 19 (the pinned major) is on the host, because the
    # formatter is an input to the bytes. The runner this layer runs on is
    # ubuntu-22.04, which has no clang-format 19 to install, so every one of
    # the sixty-six stems failed its cpp emit on a tool this layer does not
    # judge: wz builds no C++, and what is compared here is that the six
    # backends emit and that the input emits what the upstream fixture does,
    # both sides through the same templates. `--no-format` is SCE's own
    # opt-out ("emit C++ exactly as the templates produce it"), and it holds
    # on both sides of the golden compare, so a whitespace-only difference
    # that a formatter would have hidden is visible here rather than excused.
    if [[ "$backend" == "cpp" ]]; then
        extra_args+=("--no-format")
    fi
    # SCE ADR 0077 section 7 (the pins of 85f794fa03 and 78e443084b): a document states a list's
    # bound only where the protocol does, so most codec lists now state none, and two backends
    # refuse such a codec unless told how it is held. Rust judges a frame past a profile's
    # capacity by the codec's VIEW, so it generates with views (`--views`), as `xtask regen`
    # generates the whole set. C11 holds every list in an array of its capacity, so it reads the
    # capacities of the Node deployment (`--deploy deploy/codec_node.yaml`), the file `xtask
    # regen` writes the Rust deployment from. Without them the rust and c11 emits of every codec
    # with an unbounded list exited 7 and 3, on both sides of the golden compare alike.
    if [[ "$backend" == "rust" ]]; then
        extra_args+=("--views")
    fi
    if [[ "$backend" == "c11" ]]; then
        extra_args+=("--deploy" "$ROOT/deploy/codec_node.yaml")
    fi

    # NAME THE WORKSPACE ROOT AND ITS RESOURCES; do not let them be discovered.
    #
    # sce-codegen resolves the root as `--workspace-root` -> an environment variable
    # of its own -> `CARGO_MANIFEST_DIR/..` (baked in when the binary was compiled)
    # -> a walk up from the cwd, and its templates and schemas on paths of their own. Each
    # of those is a fact about the MACHINE rather than about this repository. The
    # door names all three from the vendored checkout this script already runs
    # the binary out of, and refuses a run that did not validate against the XSD
    # (codes 125 and 126, which the table below prints as a failed emit).
    local code=0
    sce_codegen_spawn "$SCE_CODEGEN" "$ROOT/vendor/sce" "$stderr_file" \
        generate \
        --language "$backend" \
        --output-dir "$out" \
        "${extra_args[@]}" \
        "${instance_args[@]}" \
        "$scxml" \
        >/dev/null || code=$?
    echo "$code"
}

# The directory suffix of an instance's arguments: empty for a document that is no generic.
instance_dir() {
    local suffix="" arg
    for arg in "$@"; do
        [[ "$arg" == --* ]] && continue
        suffix+=".${arg//=/-}"
    done
    printf '%s' "$suffix"
}

# The members of a numeric class of a type parameter (vendor/sce docs/adr/0166, D2): the classes
# whose members are finite, at each of which SCE itself judges a generic (D4). Nothing for any
# other class.
class_members() {
    case "$1" in
        unsigned) echo "uint8 uint16 uint32 uint64" ;;
        signed) echo "int8 int16 int32 int64" ;;
        integer) echo "uint8 uint16 uint32 uint64 int8 int16 int32 int64" ;;
        float) echo "float32 float64" ;;
        *) return 1 ;;
    esac
}

# INSTANCES: one line per instance of the input to emit, each the generate arguments that name it.
# A document that is no generic is one instance of no arguments. A generic generates nothing of its
# own (docs/adr/0166, D6), so it is verified at every member of each of its type parameters'
# numeric classes, every combination of them, as SCE judges it at each (D4). A generic that also
# takes a bound or an algorithm, or a type parameter of a class with no finite members, names no
# instance this script can choose, and is refused by name.
declare -a INSTANCES=()
instances_of() {
    local doc="$1"
    local -a params
    mapfile -t params < <(grep -oE '<sce:type-param[^>]*>' "$doc")
    if [[ ${#params[@]} -eq 0 ]]; then
        if grep -qE '<sce:(bound|algorithm)-param' "$doc"; then
            echo "verify-codegen: $doc takes a bound or an algorithm as a parameter, which names no instance to verify" >&2
            return 1
        fi
        INSTANCES=("")
        return 0
    fi
    if grep -qE '<sce:(bound|algorithm)-param' "$doc"; then
        echo "verify-codegen: $doc takes a bound or an algorithm as a parameter, which names no instance to verify" >&2
        return 1
    fi
    local -a combos=("")
    local p name class members member combo
    for p in "${params[@]}"; do
        name="$(sed -nE 's/.*name="([^"]*)".*/\1/p' <<<"$p")"
        class="$(sed -nE 's/.*of="([^"]*)".*/\1/p' <<<"$p")"
        if ! members="$(class_members "$class")"; then
            echo "verify-codegen: $doc's type parameter $name is of '${class:-no class}', whose members are not finite: no instance to verify" >&2
            return 1
        fi
        local -a next=()
        for combo in "${combos[@]}"; do
            for member in $members; do
                next+=("${combo:+$combo }--type-arg $name=$member")
            done
        done
        combos=("${next[@]}")
    done
    INSTANCES=("${combos[@]}")
}

count_emitted() {
    local dir="$1"
    find "$dir" -type f ! -name ".stderr" | wc -l
}

# hold_document_digest <side> <backend> <dir>
#
# A unit of an importable document (an enum, an event schema, an algorithm) carries the digest of
# the document it was generated from (vendor/sce docs/adr/0174, D2). It is that document's
# identity, not a byte the templates write: the two sides of the golden compare are two documents,
# so their digests differ by design. Each side's digest is held to its own document instead: SCE
# defines it as the head of the source hash of a file generated from the document alone
# (vendor/sce/sce-build/src/forge/document_digest.rs), which is the `source-hash` header of every
# backend run here except c11, whose run folds the `--deploy` file into its header. A c11 unit is
# held to the identity its side's other backends read from their headers. Once held, normalize_tree
# masks the literal and the rest of the file is compared as before. A backend that also names a unit
# by the digest (Kotlin's `SCE_DOCUMENT_DIGEST_<16 hex>`) carries the same identity in that name, so
# the name's hex is held and masked like the literal. On a failure DIGEST_NOTE says which file and
# returns 1.
declare -A DOCUMENT_ID=()
DIGEST_NOTE=""
hold_document_digest() {
    local side="$1" backend="$2" dir="$3"
    local f digest header want
    local -a files
    mapfile -d '' -t files < <(find "$dir" -type f ! -name ".stderr" -print0)
    for f in "${files[@]}"; do
        while IFS= read -r digest; do
            if [[ "$backend" == "c11" ]]; then
                want="${DOCUMENT_ID[$side]:-}"
            else
                header="$(sed -n 's/.*source-hash: \([0-9a-f]\{64\}\).*/\1/p' "$f" | head -n 1)"
                want="${header:+0x${header:0:16}}"
                if [[ -n "$want" && -z "${DOCUMENT_ID[$side]:-}" ]]; then
                    DOCUMENT_ID[$side]="$want"
                fi
            fi
            if [[ -z "$want" ]]; then
                DIGEST_NOTE="$(basename "$f"): no identity of the $side document to hold $digest to"
                return 1
            fi
            if [[ "$digest" != "$want" ]]; then
                DIGEST_NOTE="$(basename "$f"): document digest $digest is not $want"
                return 1
            fi
        done < <(grep -E 'SCE_DOCUMENT_DIGEST|SceDocumentDigest' "$f" \
            | grep -oE '0x[0-9a-f]{16}|(SCE_DOCUMENT_DIGEST|SceDocumentDigest)_[0-9a-f]{16}' \
            | sed -E 's/^(SCE_DOCUMENT_DIGEST|SceDocumentDigest)_/0x/')
    done
    return 0
}

# normalize_tree <dir> <stem1> [<stem2> ...]
#
#   Step 1. Rename each emit file's basename, substituting all 4 case
#           variants of EACH supplied stem with `__STEM__`.
#   Step 2. In each emit file's content, substitute all 4 case
#           variants of EACH supplied stem with `__STEM__`.
#   Step 3. Strip RFC §5.O traceability anchors (source-hash + SCE-MAP)
#           and the wall-clock `generated-at` epoch, and mask the
#           document digest, which hold_document_digest has held to its
#           own document first.
#   Step 4. Mask SCXML line-number embeds:
#             - `SCXML L<N>:` → `SCXML L<L>:` (test-vector messages,
#                                              "at " and "@" forms)
#             - `_l<N>(`     → `_l<L>(`     (test fn name suffix)
#             - `sce_forge_test_vector_line(.., <N>u)` → `(.., <L>u)`
#               (the C11 test-vector sidecar, which passes the line to
#               its log seam as an argument instead of writing it into
#               a message, so the `SCXML L<N>:` form never reaches it)
#             - `report.differs(<N>U,` → `report.differs(<L>U,`, and
#               `report.failed(` alike (the C++ test-vector sidecar,
#               which hands the line to its caller's report)
#           These differ between wz and SCE inputs because wz adds a
#           5-line SPDX header block, shifting every subsequent line.
#
# The CALLER passes BOTH the wz-side stem AND the SCE-side stem so
# every cross-mention (e.g., a template comment that hardcodes
# `KeepAlive` as a prose example happens to match the wz Pascal
# variant of `keep_alive`) is normalized symmetrically on both trees.
# After normalize_tree runs identically on both <input> and <upstream>
# emit trees, the two trees can be byte-diffed and a match indicates
# body-equivalent codegen (modulo the by-design stem + anchor +
# epoch + line-number differences).
normalize_tree() {
    local dir="$1"
    shift
    local -a stems=("$@")

    # Collect variants for ALL stems (union of 4-variant sets), then
    # sort by length DESCENDING so substituting a shorter variant
    # can't corrupt a longer one (e.g., the wz stem `close` is a
    # suffix of the SCE stem `codec_variant_session_close`; if `close`
    # substitutes first, `codec_variant_session___STEM__` results and
    # the longer SCE-stem pattern no longer matches anywhere).
    local -a variants_unsorted=()
    for stem in "${stems[@]}"; do
        local -a one
        mapfile -t one < <(stem_variants "$stem")
        variants_unsorted+=("${one[@]}")
    done
    local -a variants
    mapfile -t variants < <(
        printf '%s\n' "${variants_unsorted[@]}" \
            | awk '{ print length, $0 }' \
            | sort -k1,1nr -k2 -u \
            | cut -d' ' -f2-
    )

    # Step 1: rename file basenames (collect list first so mv during
    # iteration doesn't trip the find traversal).
    local -a files
    mapfile -d '' -t files < <(find "$dir" -type f ! -name ".stderr" -print0)
    for f in "${files[@]}"; do
        local d
        d="$(dirname "$f")"
        local b
        b="$(basename "$f")"
        local new_b="$b"
        for v in "${variants[@]}"; do
            new_b="${new_b//$v/__STEM__}"
        done
        if [[ "$b" != "$new_b" ]]; then
            mv "$f" "$d/$new_b"
        fi
    done

    # Step 2 + 3 + 4: substitute variants in content + strip anchors +
    # mask line numbers, all in one sed invocation per file.
    mapfile -d '' -t files < <(find "$dir" -type f ! -name ".stderr" -print0)
    for f in "${files[@]}"; do
        local -a sed_args=()
        for v in "${variants[@]}"; do
            sed_args+=(-e "s|${v}|__STEM__|g")
        done
        sed_args+=(
            -e 's/source-hash: [0-9a-f]\{64\}/source-hash: <STRIPPED>/'
            -e 's/SCE-MAP: [^"[:space:]]\{1,\}:[0-9]\{1,\}/SCE-MAP: <STRIPPED>/'
            -e 's/generated-at: [0-9]\{1,\}/generated-at: <STRIPPED>/'
            -e '/SCE_DOCUMENT_DIGEST\|SceDocumentDigest/s/0x[0-9a-f]\{16\}/<DOCUMENT_DIGEST>/g'
            -e 's/\(SCE_DOCUMENT_DIGEST\|SceDocumentDigest\)_[0-9a-f]\{16\}/\1_<DOCUMENT_DIGEST>/g'
            -e 's/SCXML L[0-9]\{1,\}:/SCXML L<L>:/g'
            -e 's/_l[0-9]\{1,\}(/_l<L>(/g'
            -e 's/__STEM__L[0-9]\{1,\}(/__STEM__L<L>(/g'
            -e 's/\(sce_forge_test_vector_line([^)]*, \)[0-9]\{1,\}u)/\1<L>u)/g'
            -e 's/\(report\.\(differs\|failed\)(\)[0-9]\{1,\}U,/\1<L>U,/g'
        )
        sed -i "${sed_args[@]}" "$f"

        # Step 5: collapse multi-line continuations (`\n` followed by
        # an indented continuation) into single-space joins. SCE
        # codegen line-wraps long-identifier statements
        # (`std::variant<...>` after the SCE Pascal stem expansion,
        # `let x =\n    very::long::call(...)` after stem expansion).
        # Post stem-normalize, both wz and SCE bodies are
        # semantically identical; only the WRAP DECISION differs (made
        # before normalize from the pre-normalize identifier length).
        # The collapse normalizes both sides to a single-line form, so
        # bytewise diff catches real semantic divergence and ignores
        # cosmetic wrap differences. Layer 2 is body equivalence, not
        # literal byte equality.
        sed -i ':a;N;$!ba;s/\n[ \t]\{1,\}/ /g' "$f"

        # Step 6: sort consecutive `#include` lines within each file.
        # SCE cpp/c11 codegen emits includes in alphabetical order of
        # the SOURCE filename (pre-normalize). wz uses short stems
        # (`timestamp.h`, `encoding.h`, `ext_entry.h`) while SCE uses
        # long stems (`codec_zenoh_timestamp.h`, etc.). After Step 1's
        # stem normalize they all become `__STEM__.h`, but the LINE
        # ORDER reflects the pre-normalize alphabetical sort — so the
        # multiset of include lines is identical, but the SEQUENCE is
        # not. Sorting each include block normalizes the sequence too,
        # making Layer 2 robust to per-import alphabetical ordering.
        # Only `#include` lines are sorted (cpp/c11); other languages'
        # `use`/`import` directives are untouched (Rust `use` order
        # can be semantically meaningful; SCE templates emit them in
        # a deterministic order that already matches across pairs).
        # Implementation uses perl (universally available on Linux);
        # mawk lacks `asort` and POSIX awk lacks deterministic block
        # sorting without external piping.
        perl -e '
            my @out; my @block; my $in = 0;
            while (<>) {
                chomp;
                if (/^#include /) { push @block, $_; $in = 1; next; }
                if ($in) { push @out, sort @block; @block = (); $in = 0; }
                push @out, $_;
            }
            push @out, sort @block if $in;
            print "$_\n" for @out;
        ' "$f" > "$f.tmp" && mv "$f.tmp" "$f"
    done
}

# The differences of the listing `diff -rq` wrote to $1: each pair of files that differ compared a
# word a line, as normalize_tree has joined a body into lines too long to read a difference in.
differences() {
    local line a b
    while IFS= read -r line; do
        printf '%s\n' "$line"
        if [[ "$line" == "Files "*" and "*" differ" ]]; then
            a="${line#Files }"
            a="${a%% and *}"
            b="${line##* and }"
            b="${b% differ}"
            diff -U3 --label input --label upstream \
                <(tr -s '[:space:]' '\n' <"$a") <(tr -s '[:space:]' '\n' <"$b") || true
        fi
    done <"$1"
}

# What each row that is not a pass left, printed under the table: the generator's words whole, and
# the first lines of the differences. A log is all that is kept of a run, and a note holds neither.
DETAILS="$WORK/details"
: >"$DETAILS"

n_pass=0
n_fail=0
n_unlowered=0
n_diff_match=0
n_diff_mismatch=0

printf "verify-codegen: input    = %s\n" "$INPUT"
printf "verify-codegen: upstream = %s\n" "${UPSTREAM:-<none>}"
printf "verify-codegen: sce      = %s (vendor pin)\n" "$SCE_CODEGEN"
echo

INPUT_STEM="$(extract_stem "$INPUT")"
instances_of "$INPUT" || exit 1
if [[ -n "$UPSTREAM" && -n "${INSTANCES[0]}" ]]; then
    echo "verify-codegen: $INPUT is a generic; an upstream fixture is compared with a document that is none" >&2
    exit 2
fi
UPSTREAM_STEM=""
if [[ -n "$UPSTREAM" ]]; then
    UPSTREAM_STEM="$(extract_stem "$UPSTREAM")"
fi

# Collect the full stem set for normalize_tree: root stem + 1-level
# imports of each side. The union is applied to BOTH trees so import-
# stem references in either side's emit (e.g., `super::timestamp::`
# on wz vs `super::codec_zenoh_timestamp::` on SCE) normalize to a
# common __STEM__ placeholder.
declare -a ALL_STEMS=("$INPUT_STEM")
mapfile -t -O ${#ALL_STEMS[@]} ALL_STEMS < <(extract_import_stems "$INPUT")
if [[ -n "$UPSTREAM" ]]; then
    ALL_STEMS+=("$UPSTREAM_STEM")
    mapfile -t -O ${#ALL_STEMS[@]} ALL_STEMS < <(extract_import_stems "$UPSTREAM")
fi

printf "%-8s | %-12s | %-7s | %s\n" backend status files note
printf "%-8s-+-%-12s-+-%-7s-+-%s\n" "--------" "------------" "-------" "----"

for instance in "${INSTANCES[@]}"; do
for be in "${BACKENDS[@]}"; do
    # Word-split on purpose: an instance is its generate arguments, none holding a space.
    # shellcheck disable=SC2086
    set -- $instance
    in_dir="$WORK/input/$be$(instance_dir "$@")"
    code_in=$(emit input "$be" "$INPUT" "$@")
    files_in=$(count_emitted "$in_dir")
    note=""
    if [[ -n "$instance" ]]; then
        note="${instance//--type-arg /}"
    fi

    unlowered_here=0
    if [[ " ${UNLOWERED_ON[$INPUT_STEM]:-} " == *" $be "* ]]; then
        unlowered_here=1
    fi
    if [[ "$unlowered_here" -eq 1 ]]; then
        # Known to be refused here: the refusal, in SCE's words, is the pass.
        if [[ "$code_in" -eq 7 ]] \
                && grep -qF "${UNLOWERED_BECAUSE[$INPUT_STEM]}" "$in_dir/.stderr"; then
            layer1="unlowered"
            n_unlowered=$((n_unlowered+1))
        elif [[ "$code_in" -eq 0 ]]; then
            layer1="EMITS"
            n_fail=$((n_fail+1))
            note="${note:+$note; }SCE lowers it here now: drop $be from UNLOWERED_ON[$INPUT_STEM]"
        else
            layer1="fail($code_in)"
            n_fail=$((n_fail+1))
            note="${note:+$note; }not the refusal UNLOWERED_BECAUSE[$INPUT_STEM] names"
        fi
        if [[ "$layer1" == fail* ]]; then
            { echo "verify-codegen: $be, exit $code_in:"; cat "$in_dir/.stderr"; } >>"$DETAILS"
        fi
    elif [[ "$code_in" -eq 0 && "$files_in" -gt 0 ]]; then
        layer1="ok"
        n_pass=$((n_pass+1))
    else
        layer1="fail($code_in)"
        n_fail=$((n_fail+1))
        if [[ -s "$in_dir/.stderr" ]]; then
            note="${note:+$note; }stderr: $(head -1 "$in_dir/.stderr" | cut -c1-50)"
            { echo "verify-codegen: $be, exit $code_in:"; cat "$in_dir/.stderr"; } >>"$DETAILS"
        fi
    fi

    layer2=""
    if [[ -n "$UPSTREAM" && "$layer1" == "ok" ]]; then
        code_up=$(emit upstream "$be" "$UPSTREAM")
        files_up=$(count_emitted "$WORK/upstream/$be")
        if [[ "$code_up" -ne 0 || "$files_up" -eq 0 ]]; then
            # Two trees of which one was not written are not compared, so this is no match.
            layer2="up:fail($code_up)"
            n_fail=$((n_fail+1))
            note="${note:+$note; }the upstream fixture did not emit"
            {
                echo "verify-codegen: $be, the upstream fixture $UPSTREAM, exit $code_up, $files_up file(s):"
                cat "$WORK/upstream/$be/.stderr"
            } >>"$DETAILS"
        elif ! hold_document_digest input "$be" "$in_dir" \
                || ! hold_document_digest upstream "$be" "$WORK/upstream/$be"; then
            layer2="DIGEST"
            n_diff_mismatch=$((n_diff_mismatch+1))
            note="${note:+$note; }$DIGEST_NOTE"
        else
            # Apply ALL involved stems (root + 1-level imports of
            # both sides) to BOTH trees so cross-mentions and import
            # stem references normalize symmetrically. See
            # normalize_tree + extract_import_stems docstrings.
            normalize_tree "$in_dir" "${ALL_STEMS[@]}"
            normalize_tree "$WORK/upstream/$be" "${ALL_STEMS[@]}"
            # `-w` (ignore all whitespace including newlines): SCE
            # codegen emits long-identifier statements as single-line
            # for short stems (`crc16_ccitt::crc16_ccitt(...)`) and
            # multi-line wrap for long stems
            # (`AlgorithmCrc16::algorithm_crc16(\n    ...args)`). Post
            # stem-normalize both forms are semantically the same
            # `__STEM__::__STEM__(args)` body; the wrap decision was
            # made pre-normalize from the longer SCE-stem identifier
            # length. -w correctly classifies this as match. Layer 2
            # is about body equivalence, not literal byte equality
            # (literal byte equality is wire-bytes territory — Layer 3).
            if LC_ALL=C diff -wrq \
                    --exclude=".stderr" \
                    "$in_dir" "$WORK/upstream/$be" \
                    >"$WORK/$be.diff" 2>&1; then
                layer2="match"
                n_diff_match=$((n_diff_match+1))
            else
                layer2="MISMATCH"
                n_diff_mismatch=$((n_diff_mismatch+1))
                note="${note:+$note; }diff: $(head -1 "$WORK/$be.diff" | cut -c1-50)"
                {
                    echo "verify-codegen: $be, the first 40 lines of the difference:"
                    differences "$WORK/$be.diff" | sed -n '1,40p'
                } >>"$DETAILS"
            fi
        fi
    fi

    status="$layer1"
    if [[ -n "$layer2" ]]; then
        status="$layer1/$layer2"
    fi
    printf "%-8s | %-12s | %-7s | %s\n" "$be" "$status" "$files_in" "$note"
done
done

echo
printf "verify-codegen: emit pass=%d fail=%d" "$n_pass" "$n_fail"
if [[ "$n_unlowered" -gt 0 ]]; then
    printf " unlowered=%d" "$n_unlowered"
fi
if [[ -n "$UPSTREAM" ]]; then
    printf " | golden match=%d mismatch=%d" "$n_diff_match" "$n_diff_mismatch"
fi
echo
cat "$DETAILS"

# Layer 3 — wire-interop against zenoh-pico. For each input SCXML
# this script invokes the matching `layer3_<stem>.rs` cargo test in
# wz-integration-tests. The test (if it exists) constructs a logical
# message, encodes via both wz codegen output and zenoh-pico FFI,
# and byte-compares. Codecs without a paired layer3 test report
# `layer3=skip` — see R47b carry in atomic changelog for the
# expansion plan.
INPUT_STEM_FOR_LAYER3="$(extract_stem "$INPUT")"
# `wz_test_args` sets the `cargo test` arguments of the file wherever the crate keeps it
# (`tests/layer3_<stem>.rs`, or a module of a merged executable) and fails when there is none.
# shellcheck source=scripts/lib/test_target.sh
source "$ROOT/scripts/lib/test_target.sh"
# shellcheck source=scripts/lib/build-evidence.sh
source "$ROOT/scripts/lib/build-evidence.sh"
# shellcheck source=scripts/lib/guarded-test.sh
source "$ROOT/scripts/lib/guarded-test.sh"
if wz_test_args wz-integration-tests "layer3_${INPUT_STEM_FOR_LAYER3}" 2>/dev/null; then
    if _runci_guarded_test "verify-codegen layer3 ${INPUT_STEM_FOR_LAYER3}" cargo test -p wz-integration-tests \
            "${WZ_TEST_ARGS[@]}" \
            >"$WORK/layer3.log" 2>&1; then
        n_layer3_pass=$(grep -oE "[0-9]+ passed" "$WORK/layer3.log" \
            | awk '{print $1}' | head -1)
        printf "verify-codegen: layer 3 (wire-interop): pass (tests=%s)\n" \
            "${n_layer3_pass:-?}"
    else
        printf "verify-codegen: layer 3 (wire-interop): FAIL (see %s)\n" \
            "$WORK/layer3.log"
        wz_build_evidence "$WORK/layer3.log" 10
        exit 1
    fi
else
    printf "verify-codegen: layer 3 (wire-interop): skip (no %s)\n" \
        "tests/layer3_${INPUT_STEM_FOR_LAYER3}.rs"
fi

if [[ "$n_fail" -gt 0 || "$n_diff_mismatch" -gt 0 ]]; then
    exit 1
fi
exit 0
