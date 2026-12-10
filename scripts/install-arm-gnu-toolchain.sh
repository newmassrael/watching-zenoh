#!/usr/bin/env bash
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#
# install-arm-gnu-toolchain.sh -- install the Arm GNU Toolchain release Layer Bc compiles
# and weighs the C11 emission with (scripts/c11-lane.sh), from Arm's tarball, admitted by its
# pinned SHA-256.
#
#     bash scripts/install-arm-gnu-toolchain.sh
#
# The release and the digest of each archive are scripts/arm-gnu-toolchain.pins, the one file
# this reads besides itself: bx builds [tools.arm-gnu-toolchain] from a copy that holds its
# install_inputs and nothing else, so an install that reached into a submodule failed on every
# machine that built it. The pins are SCE's (its C11 gate weighs its units with the same
# compiler, SCE ADR 0110 D4), and Layer C0 holds the copy to them (scripts/lib/sce_pin_copies.py).
#
# The tarball unpacks to ARM_GNU_TOOLCHAIN_ROOT, by default
# ~/.local/share/arm-gnu-toolchain/<release>, where the lane looks. A root that already holds
# Arm's build of the release is left as it is. Needs curl, tar, xz and sha256sum, and access to
# developer.arm.com.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
# shellcheck source=scripts/arm-gnu-toolchain.pins
source "$ROOT/scripts/arm-gnu-toolchain.pins"
[[ -n "${ARM_GNU_TOOLCHAIN_REV:-}" && ${#ARM_GNU_TOOLCHAIN_SHA256[@]} -gt 0 ]] || {
    echo "install-arm-gnu-toolchain: the pins name no release or no digest" >&2
    exit 2
}

ARM_GNU_TOOLCHAIN_ROOT="${ARM_GNU_TOOLCHAIN_ROOT:-$HOME/.local/share/arm-gnu-toolchain/$ARM_GNU_TOOLCHAIN_REV}"
GCC="$ARM_GNU_TOOLCHAIN_ROOT/bin/arm-none-eabi-gcc"
# What Arm's build of the release names itself in `--version`; a distribution's build of the same
# compiler does not, so this tells the two apart.
BUILD_NAME="Arm GNU Toolchain $ARM_GNU_TOOLCHAIN_REV"

if [[ -x "$GCC" ]] && "$GCC" --version 2>/dev/null | grep -qF "$BUILD_NAME"; then
    echo "$BUILD_NAME is already installed at $ARM_GNU_TOOLCHAIN_ROOT"
    exit 0
fi

case "$(uname -s)-$(uname -m)" in
    Linux-x86_64) host="x86_64" ;;
    Linux-aarch64) host="aarch64" ;;
    *)
        echo "install-arm-gnu-toolchain: no archive is pinned for $(uname -s) $(uname -m)" >&2
        exit 1
        ;;
esac
archive="arm-gnu-toolchain-$ARM_GNU_TOOLCHAIN_REV-$host-arm-none-eabi.tar.xz"
sum=""
for entry in "${ARM_GNU_TOOLCHAIN_SHA256[@]}"; do
    [[ "${entry%% *}" == "$archive" ]] && sum="${entry#* }"
done
if [[ -z "$sum" ]]; then
    echo "install-arm-gnu-toolchain: the pins hold no SHA-256 for $archive" >&2
    exit 1
fi

for tool in curl tar xz sha256sum; do
    command -v "$tool" >/dev/null 2>&1 || {
        echo "install-arm-gnu-toolchain: '$tool' is not installed" >&2
        exit 2
    }
done

# Two releases' files in one tree would be neither, so a root holding anything else is refused.
if [[ -d "$ARM_GNU_TOOLCHAIN_ROOT" && -n "$(ls -A "$ARM_GNU_TOOLCHAIN_ROOT")" ]]; then
    echo "install-arm-gnu-toolchain: $ARM_GNU_TOOLCHAIN_ROOT holds something other than $BUILD_NAME; remove it first" >&2
    exit 1
fi

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
url="https://developer.arm.com/-/media/Files/downloads/gnu/$ARM_GNU_TOOLCHAIN_REV/binrel/$archive"
echo "installing $BUILD_NAME ($archive) in $ARM_GNU_TOOLCHAIN_ROOT"
curl -fsSL --retry 3 --retry-all-errors -o "$work/$archive" "$url"
echo "$sum  $work/$archive" | sha256sum -c --quiet - || {
    echo "install-arm-gnu-toolchain: $archive does not match its pinned SHA-256; nothing was unpacked" >&2
    exit 1
}
mkdir -p "$ARM_GNU_TOOLCHAIN_ROOT"
tar -xJf "$work/$archive" -C "$ARM_GNU_TOOLCHAIN_ROOT" --strip-components=1

# The postcondition: the compiler runs here and names Arm's build, and the size reader the lane
# weighs with is beside it.
"$GCC" --version | grep -qF "$BUILD_NAME" || {
    echo "install-arm-gnu-toolchain: $GCC does not run here, or names another build than $BUILD_NAME" >&2
    exit 1
}
[[ -x "$ARM_GNU_TOOLCHAIN_ROOT/bin/arm-none-eabi-size" ]] || {
    echo "install-arm-gnu-toolchain: $ARM_GNU_TOOLCHAIN_ROOT holds no bin/arm-none-eabi-size" >&2
    exit 1
}
echo "$BUILD_NAME installed at $ARM_GNU_TOOLCHAIN_ROOT"
