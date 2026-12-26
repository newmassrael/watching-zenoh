#!/usr/bin/env bash
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#
# Install one Rust toolchain, a release or a dated nightly, as rustup's minimal profile lays it out,
# into a directory of its own.
#
#   RUSTUP_HOME=<dir> CARGO_HOME=<dir> bash scripts/install-rust-toolchain.sh <release> <prefix> [<toolchain file>]
#   RUSTUP_HOME=<dir> CARGO_HOME=<dir> bash scripts/install-rust-toolchain.sh <release> <prefix> --component <name>...
#
# <release> is MAJOR.MINOR.PATCH or nightly-YYYY-MM-DD. <toolchain file> is a rust-toolchain.toml that names <release>: the components and targets it lists
# are installed too. rustup reads the file itself, as it does where cargo starts, so the list is
# written in that file and nowhere else. `--component` names the components instead, for a toolchain
# whose file is read by builds that need none of them.
#
# This is the install of three tools of bx.toml, `rust-upstream-zenoh` (the bare release),
# `rust-pinned` (this tree's own, with its toolchain file) and `rust-nightly` (the nightly of the fuzz
# targets and the verification lanes, with those lanes' components): bx copies this script to the machine
# (`install_inputs`), sets the two homes to directories under the install's scratch and hands it the
# tool-store entry as <prefix>. bx links that entry at
# ~/.rustup/toolchains/<release>-x86_64-unknown-linux-gnu, where the account's rustup proxy finds
# the release installed: `cargo +<release>` (scripts/build-zenohd.sh) and a cargo started in a
# checkout whose rust-toolchain.toml names the release (this tree, and zenoh-c's CMake build,
# scripts/install-zenoh-c-arm.sh) both run it and install nothing.
#
# WHY A RUSTUP OF ITS OWN. The account's rustup home is shared by every run of the machine and
# is not safe against two installs at once, and the rustup bx gives a build machine is a musl
# build that takes musl for its host and refuses to install the gnu toolchain ("may not be able
# to run on this system", bx RFC 0069 4.2.1). So a rustup-init pinned by release and digest is
# fetched into a private home, installs the one release for the gnu host, and only the release's
# directory is kept: its rustc finds its standard library beside itself, so it runs with no
# rustup at all.
#
# The digest is the one static.rust-lang.org publishes beside rustup-init
# (`rustup/archive/<rev>/<triple>/rustup-init.sha256`). The host is the one bx.toml links the
# entry under; another machine is refused rather than given a toolchain it cannot run.
#
# What it needs and does not install: curl, sha256sum, and network access to static.rust-lang.org.
set -euo pipefail

RUSTUP_INIT_REV="1.29.1"
RUSTUP_INIT_SHA256="dda7234360b7f578ca8b0ddcb80145646fa61a67c1720a5abc7051b35c9fcb71"
HOST="x86_64-unknown-linux-gnu"

refuse() {
    echo "install-rust-toolchain: $1" >&2
    exit 2
}

usage="usage: $0 <release> <prefix> [<toolchain file> | --component <name>...]"
[[ $# -ge 2 ]] || refuse "$usage"
release="$1"
prefix="$2"
shift 2
toolchain_file=""
components=()
if [[ "${1:-}" == "--component" ]]; then
    shift
    [[ $# -ge 1 ]] || refuse "$usage"
    components=("$@")
elif [[ $# -eq 1 && -n "$1" ]]; then
    toolchain_file="$1"
elif [[ $# -ne 0 ]]; then
    refuse "$usage"
fi

[[ "$release" =~ ^([0-9]+\.[0-9]+\.[0-9]+|nightly-[0-9]{4}-[0-9]{2}-[0-9]{2})$ ]] \
    || refuse "the release is MAJOR.MINOR.PATCH (1.97.1) or a dated nightly (nightly-2026-06-07), never a channel that moves: got '$release'"
[[ -d "$prefix" ]] || refuse "the prefix $prefix is not a directory"
if [[ -n "$toolchain_file" ]]; then
    # The name rustup looks for: under any other it would read nothing, or a file of a directory above.
    [[ "${toolchain_file##*/}" == "rust-toolchain.toml" && -f "$toolchain_file" ]] \
        || refuse "the toolchain file is a rust-toolchain.toml that is there: got '$toolchain_file'"
    toolchain_dir="$(cd "$(dirname "$toolchain_file")" && pwd)"
fi
[[ -n "${RUSTUP_HOME:-}" && -n "${CARGO_HOME:-}" ]] \
    || refuse "RUSTUP_HOME and CARGO_HOME must name the install's own directories, never the account's"
[[ "$(uname -s) $(uname -m)" == "Linux x86_64" ]] \
    || refuse "the toolchain is installed for $HOST, and this machine is $(uname -s) $(uname -m)"
for tool in curl sha256sum; do
    command -v "$tool" >/dev/null 2>&1 || refuse "'$tool' is not installed; see the header of this script"
done

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

init="$work/rustup-init"
curl -fsSL --retry 3 --retry-all-errors -o "$init" \
    "https://static.rust-lang.org/rustup/archive/$RUSTUP_INIT_REV/$HOST/rustup-init"
echo "$RUSTUP_INIT_SHA256  $init" >"$init.sha256"
sha256sum -c --quiet "$init.sha256" \
    || refuse "rustup-init $RUSTUP_INIT_REV does not have the SHA-256 this script pins"
chmod +x "$init"

# `--default-toolchain none`: the private home holds the one release named below and nothing
# else. The host and the release are named in full, so the directory copied out is the one
# installed.
RUSTUP_INIT_SKIP_PATH_CHECK=yes "$init" -y --no-modify-path --profile minimal \
    --default-toolchain none --default-host "$HOST"
rustup="$(cd "$CARGO_HOME" && pwd)/bin/rustup"
if [[ -n "$toolchain_file" ]]; then
    # With no toolchain named, rustup installs the one the directory's file names, whole. A caller's
    # RUSTUP_TOOLCHAIN would be taken before the file.
    RUSTUP_HOME="$(cd "$RUSTUP_HOME" && pwd)"
    export RUSTUP_HOME
    (cd "$toolchain_dir" && env -u RUSTUP_TOOLCHAIN "$rustup" toolchain install --no-self-update)
else
    "$rustup" toolchain install "$release-$HOST" --profile minimal --no-self-update \
        "${components[@]/#/--component=}"
fi

installed="$RUSTUP_HOME/toolchains/$release-$HOST"
[[ -x "$installed/bin/rustc" && -x "$installed/bin/cargo" ]] \
    || refuse "rustup installed no rustc and cargo under $installed${toolchain_file:+; $toolchain_file names another release}"
cp -a "$installed/." "$prefix/"
"$prefix/bin/rustc" --version
