#!/usr/bin/env bash
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#
# Build a variant of the tree's build image from scripts/image/ (docs/build-image.md), so that the
# same inputs give the same OCI index digest on any machine that runs this:
#
#     bash scripts/image/build.sh [--variant NAME] [--twice] [--print-lock-line] [--out DIR]
#
#   --variant NAME     the variant (scripts/lib/image_lock.py VARIANTS, its directory under
#                      scripts/image/); the one bx.toml's [image] select names when not given
#   --twice            build a second time from nothing and fail when the two index digests
#                      differ, naming the blobs that do (image_lock.py --oci-diff)
#   --print-lock-line  print, last, the line scripts/image/image.lock takes for this image
#   --out DIR          where the results are written; $WZ_ARTIFACTS/target/image/<variant> when
#                      not given (scripts/lib/artifact-root.sh)
#
# It writes DIR/image.oci.tar (an OCI layout whose one entry is the image index), DIR/digest and
# DIR/lock-line. It pushes nothing: the record store takes the image from the main branch's
# workflow (.github/workflows/image.yml).
#
# What fixes the bytes, besides the Containerfile's own pins:
#   * BuildKit at one release and digest (BUILDKIT_IMAGE), in a builder of its own: its version
#     decides how layers are packed and compressed;
#   * SOURCE_DATE_EPOCH, the archive snapshot's moment, with rewrite-timestamp, so no file time and
#     no config time is the build's;
#   * no provenance or SBOM attestation, which record the build's time and host;
#   * BUILDKIT_MULTI_PLATFORM=1, so a one-platform build is still an image index, the object a lock
#     line names (bx RFC 0034, 4.1.1);
#   * a build context holding only the variant's own files (image_lock.py --context), so nothing
#     else of the checkout reaches the image;
#   * an emptied builder store and --no-cache, so a second build pulls and runs every step again
#     instead of reusing the first.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
BUILDKIT_IMAGE="docker.io/moby/buildkit:v0.34.2@sha256:c5f8862f52499773af85bc07695b2379ef08e8002352b0df2c4864c91d78dabe"
BUILDER="wz-image-buildkit-v0.34.2"
PLATFORM="linux/amd64"

twice=0
print_line=0
out=""
variant=""
while (($# > 0)); do
    case "$1" in
    --variant)
        if (($# < 2)); then
            echo "build.sh: --variant names a variant" >&2
            exit 2
        fi
        variant="$2"
        shift
        ;;
    --twice) twice=1 ;;
    --print-lock-line) print_line=1 ;;
    --out)
        if (($# < 2)); then
            echo "build.sh: --out names a directory" >&2
            exit 2
        fi
        out="$2"
        shift
        ;;
    -h | --help)
        echo "usage: bash scripts/image/build.sh [--variant NAME] [--twice] [--print-lock-line] [--out DIR]"
        exit 0
        ;;
    *)
        echo "build.sh: unknown argument $1" >&2
        exit 2
        ;;
    esac
    shift
done

for tool in docker python3; do
    if ! command -v "$tool" >/dev/null 2>&1; then
        echo "build.sh: $tool is not on PATH; the image is built with docker buildx" >&2
        exit 2
    fi
done
if ! docker buildx version >/dev/null 2>&1; then
    echo "build.sh: docker has no buildx plugin; the image is built with docker buildx" >&2
    exit 2
fi

lock=(python3 "$ROOT/scripts/lib/image_lock.py")
of_variant=()
if [[ -n "$variant" ]]; then
    of_variant=(--variant "$variant")
fi
select_key="$("${lock[@]}" --select-key "${of_variant[@]}")"
name="${select_key##* }"
recipe="$("${lock[@]}" --recipe-hash "${of_variant[@]}")"
args_text="$("${lock[@]}" --build-args "${of_variant[@]}")"
context_text="$("${lock[@]}" --context "${of_variant[@]}")"
build_args=()
while IFS= read -r arg; do
    build_args+=(--build-arg "$arg")
done <<<"$args_text"

if [[ -z "$out" ]]; then
    # shellcheck source=scripts/lib/artifact-root.sh
    source "$ROOT/scripts/lib/artifact-root.sh"
    wz_artifact_root_init "$ROOT" || exit 2
    out="$WZ_ARTIFACTS/target/image/$name"
fi
mkdir -p "$out"

ctx="$(mktemp -d)"
trap 'rm -rf "$ctx"' EXIT
while IFS= read -r rel; do
    cp "$ROOT/$rel" "$ctx/"
done <<<"$context_text"

if ! docker buildx inspect "$BUILDER" >/dev/null 2>&1; then
    docker buildx create --name "$BUILDER" --driver docker-container \
        --driver-opt "image=$BUILDKIT_IMAGE" >/dev/null
fi
docker buildx inspect --bootstrap "$BUILDER" >/dev/null

# One build from nothing into the OCI layout $1; prints the index digest it holds. The builder's
# store is emptied first, the base image too, so a build reuses nothing of the one before it.
build() {
    local dest="$1"
    rm -f "$dest"
    docker buildx prune --builder "$BUILDER" --all --force >&2 || return 1
    docker buildx build \
        --builder "$BUILDER" \
        --platform "$PLATFORM" \
        --no-cache \
        --provenance=false \
        --sbom=false \
        --build-arg BUILDKIT_MULTI_PLATFORM=1 \
        "${build_args[@]}" \
        --file "$ctx/Containerfile" \
        --output "type=oci,dest=$dest,rewrite-timestamp=true" \
        "$ctx" >&2 || return 1
    "${lock[@]}" --oci-digest "$dest"
}

echo "build.sh: [$select_key] recipe $recipe" >&2
digest="$(build "$out/image.oci.tar")"
echo "build.sh: built $digest" >&2
if ((twice)); then
    second="$(build "$out/second.oci.tar")"
    if [[ "$second" != "$digest" ]]; then
        echo "build.sh: NOT REPRODUCIBLE: the same inputs built $digest, then $second" >&2
        "${lock[@]}" --oci-diff "$out/image.oci.tar" "$out/second.oci.tar" >&2
        exit 1
    fi
    rm -f "$out/second.oci.tar"
    echo "build.sh: built again from nothing: the same digest" >&2
fi
line="$select_key $recipe $digest"
printf '%s\n' "$digest" >"$out/digest"
printf '%s\n' "$line" >"$out/lock-line"
if ((print_line)); then
    printf '%s\n' "$line"
fi
