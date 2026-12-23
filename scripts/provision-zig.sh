#!/usr/bin/env bash
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#
# Provision the one C compiler the C ABI baseline gate reads the package's headers with
# (scripts/lib/capi_abi_baseline_gate.py, docs/design/capi-abi-baseline.md): zig 0.16.0, the
# release archive of ziglang.org pinned by its SHA-256 (the hashes ziglang.org publishes in
# https://ziglang.org/download/index.json), unpacked in this checkout's products
# (target/zig-0.16.0) where the gate looks first. One pinned compiler keeps a baseline the same
# bytes on every machine. Idempotent: a tree that already holds the pinned version is left as it is.
#
# ZIG_PREFIX=<dir> installs it in <dir> instead, writing nothing outside it: bx's tool store does so
# for `[tools.zig]` in bx.toml, whose entry the landing's `abi-file` action runs with
# (scripts/abi-file.sh).
#
# Linux and macOS on x86_64 and aarch64.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
# A product of this checkout, under the artifact root (scripts/lib/artifact-root.sh); the gate
# reads it there under the same rule.
# shellcheck source=scripts/lib/artifact-root.sh
source "$ROOT/scripts/lib/artifact-root.sh"
wz_artifact_root_init "$ROOT" || exit 2

VERSION=0.16.0
DEST="${ZIG_PREFIX:-$WZ_ARTIFACTS/target/zig-$VERSION}"

if [[ -x "$DEST/zig" ]] && [[ "$("$DEST/zig" version 2>/dev/null)" == "$VERSION" ]]; then
    echo "provision-zig: zig $VERSION already in $DEST"
    exit 0
fi

case "$(uname -s)-$(uname -m)" in
    Linux-x86_64) host=x86_64-linux sha=70e49664a74374b48b51e6f3fdfbf437f6395d42509050588bd49abe52ba3d00 ;;
    Linux-aarch64) host=aarch64-linux sha=ea4b09bfb22ec6f6c6ceac57ab63efb6b46e17ab08d21f69f3a48b38e1534f17 ;;
    Darwin-x86_64) host=x86_64-macos sha=0387557ed1877bc6a2e1802c8391953baddba76081876301c522f52977b52ba7 ;;
    Darwin-arm64) host=aarch64-macos sha=b23d70deaa879b5c2d486ed3316f7eaa53e84acf6fc9cc747de152450d401489 ;;
    *)
        echo "provision-zig: no pinned zig $VERSION archive for $(uname -s) $(uname -m)" >&2
        exit 2
        ;;
esac

name="zig-$host-$VERSION"
# A store prefix is built in place, everything under it: the archive is fetched into a directory
# inside it and unpacked over it. The checkout's copy is made beside the destination and renamed
# into place, so a tree never holds half a compiler.
if [[ -n "${ZIG_PREFIX:-}" ]]; then
    mkdir -p "$DEST"
    work="$(mktemp -d "$DEST/.zig-XXXXXX")"
else
    mkdir -p "$(dirname "$DEST")"
    work="$(mktemp -d "$(dirname "$DEST")/.zig-XXXXXX")"
fi
trap 'rm -rf "$work"' EXIT
curl -sSfL --retry 3 --max-time 300 -o "$work/$name.tar.xz" \
    "https://ziglang.org/download/$VERSION/$name.tar.xz"
if command -v sha256sum >/dev/null 2>&1; then
    got="$(sha256sum "$work/$name.tar.xz" | cut -d' ' -f1)"
else
    got="$(shasum -a 256 "$work/$name.tar.xz" | cut -d' ' -f1)"
fi
if [[ "$got" != "$sha" ]]; then
    echo "provision-zig: $name.tar.xz has SHA-256 $got, the pinned one is $sha" >&2
    exit 1
fi
if [[ -n "${ZIG_PREFIX:-}" ]]; then
    tar -xJf "$work/$name.tar.xz" -C "$DEST" --strip-components=1
else
    tar -xJf "$work/$name.tar.xz" -C "$work"
    rm -rf "$DEST"
    mv "$work/$name" "$DEST"
fi
if [[ "$("$DEST/zig" version)" != "$VERSION" ]]; then
    echo "provision-zig: $DEST/zig does not report $VERSION" >&2
    exit 1
fi
echo "provision-zig: zig $VERSION installed in $DEST"
