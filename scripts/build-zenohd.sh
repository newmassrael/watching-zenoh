#!/usr/bin/env bash
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#
# build-zenohd.sh — provision the zenoh-full REFERENCE router (zenohd v1.5.0)
# for wz <-> zenohd cross-impl interop tests (tests/wz_to_zenohd_router.rs,
# run-ci Layer Z).
#
# Every other interop test pairs wz with zenoh-PICO (the embedded C impl).
# zenohd is the canonical Rust router: dialing it as a client and completing
# the handshake + routing a Put through it is the ultimate wire-parity check.
# zenohd is NOT a wz dependency, so this script provisions it on demand.
#
# It is built from a SOURCE TREE that names the pin: ZENOHD_SRC, else the store's sealed
# clone of the pinned tag or a cargo git checkout that names it, else a shallow clone of the
# tag made once into the store. The same rule on every machine (the block that picks it says
# why). The tree's version is asserted to equal ZENOHD_VERSION, so a tree that resolves a
# different zenoh fails fast instead of silently building a divergent router.
#
# WHAT is built is scripts/lib/zenohd_recipe.json: each command, its features and the files it
# leaves, run and keyed by the store (scripts/lib/zenohd_recipe.py). This script picks the
# source and takes the lock; no command here makes a product, and an edit of it makes no
# router again.
#
# Override the pinned version with ZENOHD_VERSION=x.y.z.
#
# Output: target/zenohd/zenohd
#
# R3978 — WHERE IT IS BUILT, and why that is not the checkout. A source-tree
# oracle is built once per MACHINE, in the store `scripts/lib/oracle_store.py`
# derives (`$WZ_ORACLE_STORE`, else `~/.cache/watching-zenoh/oracles`): the
# clone, cargo's target dir and the installed product all live there, keyed by
# version and by the digest of the recipe above. `target/zenohd*` is a copy of the
# product, made by `oracle_store.py materialize`, which run-ci also calls before
# its lanes. A build machine runs this repository in several checkout slots and
# a developer's machine in several worktrees; each used to clone and build the
# same oracle again, or ran its interop lanes with none (the module docstring
# has the measurement). Only an oracle that answers with the pin is published.
#
# Built with the pinned zenoh release's OWN toolchain, to avoid any
# newer-rustc incompatibility; it must already be installed. Re-runs are
# idempotent: a product the store holds is copied and nothing is built, and a
# build that failed is gone on with in the store's target dir, which goes once
# the product is published.

set -euo pipefail

# `--under-lock`: this run is the one the script started of itself inside the store's lock (below).
UNDER_LOCK=0
case "$#:${1:-}" in
    0:) ;;
    1:--under-lock) UNDER_LOCK=1 ;;
    *)
        echo "usage: build-zenohd.sh (what to build is told by the variables above)" >&2
        exit 2
        ;;
esac

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
# The oracle is a PRODUCT of this checkout, installed where the artifact root
# puts products (scripts/lib/artifact-root.sh): `$WZ_ARTIFACTS` is the checkout
# unless WZ_ARTIFACT_ROOT is set, in which case nothing is written into the
# checkout. The store and its cargo target directories are outside it either way.
# shellcheck source=scripts/lib/artifact-root.sh
source "$ROOT/scripts/lib/artifact-root.sh"
wz_artifact_root_init "$ROOT" || exit 2
INSTALL_DIR="$WZ_ARTIFACTS/target/zenohd"
ZENOHD_VERSION="${ZENOHD_VERSION:-1.10.2}"

# R2229 (open-debt item 579) — the toolchain that release pins, DERIVED from the
# tree being built (R2231), which states it in `rust-toolchain.toml`. A second
# constant beside `ZENOHD_VERSION` went out of step with it, and an API asked for
# it can name another tree's and answers nothing to a machine that is not logged
# in. An unreadable file is a hard error and not a default channel: "build it with
# whatever rustc is around" is the incompatibility the pin exists to prevent.
zenohd_toolchain() {
    local tree="$1" channel
    channel="$(sed -n 's/^[[:space:]]*channel[[:space:]]*=[[:space:]]*"\([^"]*\)".*/\1/p' \
        "$tree/rust-toolchain.toml" | head -1)"
    if [[ -z "$channel" ]]; then
        echo "build-zenohd: $tree/rust-toolchain.toml names no channel, so the toolchain" \
             "zenoh $ZENOHD_VERSION pins is not known" >&2
        exit 1
    fi
    printf '%s' "$channel"
}

# The variants: a router with one feature zenoh's `default` set leaves out, each installed
# apart, so that the stock oracle every other test uses stays as its release makes it. The
# recipe states what each is made of and why it is needed. One oracle a run.
#
# vsock is used ONLY by the host-only wz vsock ACCEPTOR interop
# (wz_vsock_acceptor_zenohd_interop) on a vsock-capable host (AF_VSOCK loopback).
if [[ "${ZENOHD_UNIXPIPE:-0}" -eq 1 ]]; then
    INSTALL_DIR="$WZ_ARTIFACTS/target/zenohd-unixpipe"
elif [[ "${ZENOHD_VSOCK:-0}" -eq 1 ]]; then
    INSTALL_DIR="$WZ_ARTIFACTS/target/zenohd-vsock"
elif [[ "${ZENOHD_SHM:-0}" -eq 1 ]]; then
    INSTALL_DIR="$WZ_ARTIFACTS/target/zenohd-shm"
elif [[ "${ZENOHD_STATS:-0}" -eq 1 ]]; then
    INSTALL_DIR="$WZ_ARTIFACTS/target/zenohd-stats"
fi

# R3978 — where the store keeps the clone (STORE_SRC), derived by the module the readers use, so
# the two cannot name different places.
ORACLE_DIR="${INSTALL_DIR#"$WZ_ARTIFACTS"/}"
ORACLE_STORE="$ROOT/scripts/lib/oracle_store.py"
eval "$(python3 "$ORACLE_STORE" paths "$ORACLE_DIR")"

# Copy the store's product when it has one. 0: done; 1: this oracle needs a
# build; anything else from the store is a failure and stops the script.
take_from_store() {
    local rc=0
    python3 "$ORACLE_STORE" materialize "$ORACLE_DIR" >&2 || rc=$?
    case "$rc" in
        0) return 0 ;;
        3) return 1 ;;
        *) echo "build-zenohd: the oracle store failed (rc=$rc)" >&2; exit 1 ;;
    esac
}
if take_from_store; then
    echo "build-zenohd: $ORACLE_DIR copied from the store; nothing built" >&2
    exit 0
fi
# One build per version at a time on this machine: two checkouts asking for the
# same oracle at once build it once, and the second copies what the first made.
# The lock is held by a process of the store, which takes it with what the host
# has (`oracle_store.locked`; only Linux has a `flock` program), around a run of
# this script that asks the store again above before it builds.
if [[ "$UNDER_LOCK" -eq 0 ]]; then
    exec python3 "$ORACLE_STORE" with-lock bash "$ROOT/scripts/build-zenohd.sh" --under-lock
fi

# R2665 (open-debt item 758) — A SOURCE TREE THAT CANNOT NAME THE PIN CANNOT
# PRODUCE AN ORACLE, so it is refused HERE rather than after a build.
#
# The defect this closes was diagnosed twice and both diagnoses were wrong. It is
# not "the variants build off-pin" — the version assert below proves they do not
# — and it is not "a poisoned cache entry is restored without being read", which
# is what `ensure_zenohd_at_pin.py` was built for: that reader runs, rebuilds
# from the pinned source, and lands on the SAME answer, which is why four
# consecutive hosted runs reduced to one step.
#
# WHAT IS ACTUALLY TRUE, measured: `zenohd/src/main.rs` @ `const GIT_VERSION`
# takes its string from the `git-version` crate's `git_version!` macro, which
# shells out to `git describe` AT BUILD TIME. A cargo git checkout is a detached
# worktree cargo materialises by commit, and cargo does not fetch tags into it —
# measured on this machine: `git tag` lists ZERO there while the same tree's
# `Cargo.toml` says the pinned version. So that tree IS the pin and CANNOT SAY
# so, and the oracle's identity ends up a function of BUILD ORDER: an oracle
# built before `oracles/future-stamp`'s git dependency materialises the checkout
# gets the tag clone and answers the version, one built after gets the checkout
# and answers the short sha.
#
# ⚠ THE PREDICATE IS THE BUILD'S OWN, not a plausible substitute, and the
# difference is load-bearing. `git-version` 0.3.9 documents its default as
# `args = ["--always", "--dirty=-modified"]` — note the ABSENCE of `--tags`, so
# only ANNOTATED tags count. A check written with `--tags` would accept a tree
# whose pin tag is lightweight, the build would still fall through to the sha,
# and this same red would come back having passed its own gate.
#
# The predicate lives in `ensure_zenohd_at_pin.names_the_pin`, whose --selftest
# drives it over git trees it makes (open-debt item 768); here it is only asked.
zenohd_names_the_pin() {
    python3 "$ROOT/scripts/lib/ensure_zenohd_at_pin.py" --names-the-pin "$1" "$ZENOHD_VERSION"
}

# No register item -- THE SOURCE IS THE PIN, ON EVERY MACHINE.
#
# Which tree an oracle was built from used to depend on what the machine held. A machine with
# a cargo git checkout of zenoh took that checkout first; cargo fetches no tags into it, so it
# cannot name the pin (R2665 above), and the script stopped there unless the clone was opted
# into -- even on a machine whose store already held the sealed clone of the pinned tag.
# Measured 2026-12-04: one build machine of the fleet had such a checkout and refused every
# Layer Qa, Qza and Qzp run sent to it, while the machine beside it built the same oracle; the
# lane's verdict was a function of where bx placed it.
#
# The rule now, the same everywhere:
#   1. ZENOHD_SRC, when set, is the tree, and it must name the pin: a tree asked for by name
#      that cannot is refused rather than passed over.
#   2. Otherwise the first tree that names the pin, in this order: the store's sealed clone of
#      the pinned tag, then each cargo git checkout that carries zenohd. A tree that cannot
#      name the pin is passed over and said so, not fatal.
#   3. Otherwise a shallow clone of the pinned tag, made once into the store and sealed only
#      once it names the pin. This was once opt-in so that a developer's
#      machine would not pay a clone; since R3978 a checkout cannot be used anyway, and the
#      clone is made once per machine, so the opt-in bought nothing but the divergence.
# Each tree it may take is outside this repository: zenohd_names_the_pin holds it to a checkout
# whose git describe names the upstream tag, which no directory of this repository does.
# lane-digest: outside ZH candidate candidates c -- the source is a checkout of the upstream tag
ZH=""
if [[ -n "${ZENOHD_SRC:-}" ]]; then
    if [[ ! -f "$ZENOHD_SRC/zenohd/Cargo.toml" ]]; then
        echo "build-zenohd: ZENOHD_SRC=$ZENOHD_SRC has no zenohd/Cargo.toml" >&2
        exit 1
    fi
    ZH="$(cd "$ZENOHD_SRC" && pwd)"
    if ! zenohd_names_the_pin "$ZH"; then
        echo "build-zenohd: ZENOHD_SRC=$ZH cannot name the pin (git describe says" \
             "'$(git -C "$ZH" describe --always --dirty=-modified 2>/dev/null || echo '?')'," \
             "pin is $ZENOHD_VERSION), so an oracle built from it would report a commit" \
             "sha and the store would refuse it." >&2
        exit 1
    fi
else
    candidates=()
    [[ -f "$STORE_SRC/.oracle-key" ]] && candidates+=("$STORE_SRC")
    for c in "${CARGO_HOME:-$HOME/.cargo}"/git/checkouts/zenoh-*/*/zenohd/Cargo.toml; do
        [[ -f "$c" ]] && candidates+=("$(cd "$(dirname "$c")/.." && pwd)")
    done
    for candidate in ${candidates[@]+"${candidates[@]}"}; do
        if zenohd_names_the_pin "$candidate"; then
            ZH="$candidate"
            break
        fi
        echo "build-zenohd: $candidate cannot name the pin (git describe says" \
             "'$(git -C "$candidate" describe --always --dirty=-modified 2>/dev/null || echo '?')'," \
             "pin is $ZENOHD_VERSION); not used" >&2
    done
    if [[ -z "$ZH" ]]; then
        echo "build-zenohd: cloning zenoh $ZENOHD_VERSION into the store" >&2
        rm -rf "$STORE_SRC"
        mkdir -p "$(dirname "$STORE_SRC")"
        git clone --depth 1 --branch "$ZENOHD_VERSION" \
            https://github.com/eclipse-zenoh/zenoh "$STORE_SRC"
        if ! zenohd_names_the_pin "$STORE_SRC"; then
            echo "build-zenohd: the clone of tag $ZENOHD_VERSION does not name it" \
                 "(git describe says '$(git -C "$STORE_SRC" describe --always --dirty=-modified)')" >&2
            exit 1
        fi
        python3 "$ORACLE_STORE" seal-source
        ZH="$STORE_SRC"
    fi
fi

# R2231 — the toolchain is resolved HERE, once `$ZH` names the tree this build
# will use, so the compiler and the source come from one place.
TOOLCHAIN="$(zenohd_toolchain "$ZH")"
# A build machine is given the channel scripts/lib/upstream_releases.json records for the pin
# (`[tools.rust-upstream-zenoh]` in bx.toml), and the store is keyed by it before there is a tree
# to ask, so the tree read above must declare that one.
python3 "$ROOT/scripts/lib/upstream_release_distance.py" \
    --agrees "eclipse-zenoh/zenoh@$ZENOHD_VERSION" "$TOOLCHAIN" || exit 1
if ! rustup toolchain list 2>/dev/null | grep -q "^$TOOLCHAIN"; then
    echo "build-zenohd: toolchain $TOOLCHAIN not installed" >&2
    echo "  run: rustup toolchain install $TOOLCHAIN" >&2
    echo "  (a build machine is given it by bx-provision: [tools.rust-upstream-zenoh] in bx.toml)" >&2
    exit 1
fi

# R311pj — assert the tree's version matches the pinned ZENOHD_VERSION, so one that resolves a
# different zenoh fails fast here rather than silently building a divergent reference router.
checkout_version="$(grep -m1 '^version' "$ZH/Cargo.toml" | cut -d'"' -f2)"
echo "build-zenohd: source = $ZH (version $checkout_version)" >&2
if [[ "$checkout_version" != "$ZENOHD_VERSION" ]]; then
    echo "build-zenohd: checkout version $checkout_version != pinned ZENOHD_VERSION=$ZENOHD_VERSION" >&2
    exit 1
fi

# R3978 — the oracle is made in a staging directory of the store by the recipe's steps, published
# from there (refused unless it answers with the pin), and copied into this checkout the way every
# other checkout of this machine gets it.
DEST="$(python3 "$ORACLE_STORE" stage "$ORACLE_DIR")"
trap 'rm -rf "$DEST"' EXIT
python3 "$ORACLE_STORE" build "$ORACLE_DIR" "$DEST" --source "$ZH" --toolchain "$TOOLCHAIN"
python3 "$ORACLE_STORE" publish "$ORACLE_DIR" "$DEST"
if ! take_from_store; then
    echo "build-zenohd: $ORACLE_DIR was published but the store has no product for it" >&2
    exit 1
fi
