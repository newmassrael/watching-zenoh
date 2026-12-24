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
# Two sources (R311pe fresh-clone reproducibility + R311pj source convergence,
# debt ③):
#   A. A SOURCE TREE that names the pin: ZENOHD_SRC, else the store's sealed
#      clone of the pinned tag or a cargo git checkout that names it, else a
#      shallow clone of the tag made once into the store. The same rule on every
#      machine (the block that picks it says why). The tree's version is asserted
#      to equal ZENOHD_VERSION, so a tree that resolves a different zenoh fails
#      fast instead of silently building a divergent router.
#   B. Only with ZENOHD_FORCE_CRATES_IO=1: `cargo install zenohd@<ver> --locked`,
#      a release build from the published, Cargo.lock-pinned source, with no
#      plugin cdylib and no examples (a reproducibility self-test).
#      Reproducibility caveat: the pinned toolchain must already be installed —
#      the rustup check below hard-errors with the install hint if it is not.
#
# Override the pinned version with ZENOHD_VERSION=x.y.z.
#
# Output: target/zenohd/zenohd
#
# R3978 — WHERE IT IS BUILT, and why that is not the checkout. A source-tree
# oracle is built once per MACHINE, in the store `scripts/lib/oracle_store.py`
# derives (`$WZ_ORACLE_STORE`, else `~/.cache/watching-zenoh/oracles`): the
# clone, cargo's target dir and the installed product all live there, keyed by
# version and by this script's digest. `target/zenohd*` is a copy of the
# product, made by `oracle_store.py materialize`, which run-ci also calls before
# its lanes. A build machine runs this repository in several checkout slots and
# a developer's machine in several worktrees; each used to clone and build the
# same oracle again, or ran its interop lanes with none (the module docstring
# has the measurement). Only an oracle that answers with the pin is published.
#
# Built with the pinned zenoh release's OWN toolchain, to avoid any
# newer-rustc incompatibility. Re-runs are idempotent: a product the store
# holds is copied and nothing is built, the build is incremental in the
# store's target dir, and the crates.io install is a no-op when the version is
# already installed.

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

# R2229 (open-debt item 579) — the toolchain that release pins, DERIVED.
#
# It used to be a second hand-maintained constant beside `ZENOHD_VERSION`, and
# moving the version meant remembering to move it too: 1.5.0 pins channel
# 1.85.0 and 1.10.0 pins 1.97.1, so the pair going out of step builds the new
# router with the old compiler and reports whatever that produces. That is the
# open-debt item 47 class — one fact in two places, with nothing measuring the
# gap — and this round hit it while moving the very pin it describes.
#
# The release states its own answer in `rust-toolchain.toml`, so that is what
# is read. The fallback is NOT a default channel: an unreadable file is a hard
# error, because "build it with whatever rustc is around" is exactly the
# incompatibility the pin exists to prevent.
# R2231 (open-debt item 579) — THE SOURCE TREE IS ASKED FIRST, and this is a
# correctness fix, not a convenience one.
#
# R2229 introduced this derivation reading GitHub's contents API. That fails on
# the hosted runner: `gh` needs `GH_TOKEN`, the build step's env carries only
# the then opt-in to the clone, so the call runs unauthenticated, returns nothing, and
# the hard error below fires. MEASURED on run 33399557876 — and it takes the
# WHOLE cross-impl job with it, so hosted Layer Z never runs at all. Layer Z was
# being read as "red because of the config surface" while it was not executing.
#
# ⛔ The fix is NOT to hand the step a token. This script CLONES the pinned tag
# (the path every machine without a tree that names the pin takes) and builds from that tree, so
# the toolchain fact is already on disk beside the source it belongs to. Asking
# an API instead lets the two disagree — the same "two identities" trap
# `upstream_feature_census.py::upstream_anchors` documents for the feature table,
# where the installed answer outranks a live checkout for exactly this reason.
# The API stays as the fallback for the crates.io path, which has no tree.
zenohd_toolchain() {
    local tree="${1:-}"
    local raw=""
    if [[ -n "$tree" && -r "$tree/rust-toolchain.toml" ]]; then
        raw="$(cat "$tree/rust-toolchain.toml")"
    fi
    [[ -n "$raw" ]] || \
    raw="$(gh api "repos/eclipse-zenoh/zenoh/contents/rust-toolchain.toml?ref=$ZENOHD_VERSION" \
        --jq .content 2>/dev/null | base64 -d 2>/dev/null || true)"
    local channel
    channel="$(sed -n 's/^[[:space:]]*channel[[:space:]]*=[[:space:]]*"\([^"]*\)".*/\1/p' <<<"$raw" | head -1)"
    if [[ -z "$channel" ]]; then
        echo "build-zenohd: cannot read the toolchain zenoh $ZENOHD_VERSION pins" >&2
        echo "  (repos/eclipse-zenoh/zenoh/contents/rust-toolchain.toml?ref=$ZENOHD_VERSION)." >&2
        echo "  Set ZENOHD_TOOLCHAIN=<channel> to override, but do not guess: building" >&2
        echo "  the reference router with the wrong rustc is what this pin prevents." >&2
        exit 1
    fi
    printf '%s' "$channel"
}
# ⚠ TOOLCHAIN is resolved further down, AFTER `$ZH` names the source tree — the
# tree has to exist before it can be asked. The `rustup` availability check moved
# with it, since it has nothing to check until then.

# R311y392 — the unixpipe-enabled variant. zenoh's `default` feature set OMITS
# transport_unixpipe (zenoh/Cargo.toml), and `cargo install` (source B) cannot add
# a dependency feature, so a unixpipe zenohd requires a SOURCE build with
# `--features zenoh/transport_unixpipe`. It is installed to a SEPARATE target so the
# default oracle's "one identity" (used by every other Layer Z test) is unchanged;
# the wz<->zenohd unixpipe interop test points WZ_ZENOHD_UNIXPIPE_BIN at it. Enable
# with ZENOHD_UNIXPIPE=1 (which also implies a source build, which every machine takes).
#
# R311y400 — the vsock-enabled variant, the SAME pattern: zenoh's `default` also
# OMITS transport_vsock, so a vsock zenohd needs a SOURCE build with
# `--features zenoh/transport_vsock`, installed to target/zenohd-vsock/. Enable with
# ZENOHD_VSOCK=1. Used ONLY by the host-only wz vsock ACCEPTOR interop
# (wz_vsock_acceptor_zenohd_interop) on a vsock-capable host (AF_VSOCK loopback);
# NOT provisioned in hosted CI (the runner has no vsock_loopback), so unlike the
# unixpipe oracle its Layer Z leg SKIPs rather than FAILs when absent.
#
# The two variants are mutually exclusive (one oracle identity per build); the
# shared VARIANT_FEATURE / VARIANT_NAME carry the selected transport feature so the
# build + storage-skip + source-B-reject logic below stays single-path.
VARIANT_FEATURE=""
VARIANT_NAME=""
if [[ "${ZENOHD_UNIXPIPE:-0}" -eq 1 ]]; then
    INSTALL_DIR="$WZ_ARTIFACTS/target/zenohd-unixpipe"
    VARIANT_FEATURE="--features zenoh/transport_unixpipe"
    VARIANT_NAME="transport_unixpipe"
elif [[ "${ZENOHD_VSOCK:-0}" -eq 1 ]]; then
    INSTALL_DIR="$WZ_ARTIFACTS/target/zenohd-vsock"
    VARIANT_FEATURE="--features zenoh/transport_vsock"
    VARIANT_NAME="transport_vsock"
# R311y505 — the SHARED-MEMORY-enabled variant, the same pattern a third time, and
# the reason it is needed is a measurement that could not be made without it.
#
# wz puts a UNIT ext at establishment id 0x2 (`extshm::SHM_ESTABLISHMENT_EXT_ID`)
# while zenoh declares `Shm = zextzbuf!(0x2, false)` (`transport/init.rs:152`), and
# the inventory called that WIRE-INCOMPATIBLE. Whether the two actually collide
# turns on zenoh's extension identity being `eid = header & !FLAG_Z` — encoding
# bits INCLUDED — which makes wz's 0x02 and zenoh's 0x42 different extensions.
# zenoh relies on that itself (`QoS = zextunit!(0x1)` beside
# `QoSLink = zextz64!(0x1)`).
#
# The STOCK oracle cannot decide it: `shared-memory` is absent from zenoh's
# `default` set (zenoh/Cargo.toml:34-46) and zenohd's default is `zenoh/default`,
# so the stock binary has no `Shm` ext compiled in AT ALL. Pointing wz at it proves
# only that an unknown UNIT is skippable — a real result, but not the collision
# question, and reading it as such would be the "a foreign CLI can hide the
# property" trap. This variant is the oracle that HAS the extension.
elif [[ "${ZENOHD_SHM:-0}" -eq 1 ]]; then
    INSTALL_DIR="$WZ_ARTIFACTS/target/zenohd-shm"
    VARIANT_FEATURE="--features zenoh/shared-memory"
    VARIANT_NAME="shared-memory"
# The STATS variant, the same pattern a fourth time. zenoh's `stats` feature is
# not in its `default` set:
#   `zenoh/Cargo.toml` @ `stats = ["zenoh-stats", "zenoh-transport/stats"]`
# and a router built without it keeps no stats registry, so its tables never read
# `stats/filters` and its metrics leg serves the build-info document alone:
#   `zenoh/src/net/routing/dispatcher/tables.rs` @ `config.stats.filters().iter().map(|f| &*f.key),`
#   `zenoh/src/net/runtime/adminspace.rs` @ `#[cfg(not(feature = "stats"))]`
# The stock oracle can therefore show no effect of that key at all; this one is
# what a `stats/filters` leg compares wz's per-key payload family with.
elif [[ "${ZENOHD_STATS:-0}" -eq 1 ]]; then
    INSTALL_DIR="$WZ_ARTIFACTS/target/zenohd-stats"
    VARIANT_FEATURE="--features zenoh/stats"
    VARIANT_NAME="stats"
fi

# R3978 — the store's paths for this oracle (STORE_SRC, STORE_BUILD,
# STORE_PRODUCT), derived by the module the readers use, so the two cannot name
# different places.
ORACLE_DIR="${INSTALL_DIR#"$WZ_ARTIFACTS"/}"
ORACLE_STORE="$ROOT/scripts/lib/oracle_store.py"
eval "$(python3 "$ORACLE_STORE" paths "$ORACLE_DIR")"
BUILD_DIR="$STORE_BUILD"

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
# Source B (crates.io) is taken only when asked, with ZENOHD_FORCE_CRATES_IO=1: it yields no
# plugin cdylib and no examples, so a lane fed by it SKIPs legs that a source tree runs.
# Each tree it may take is outside this repository: zenohd_names_the_pin holds it to a checkout
# whose git describe names the upstream tag, which no directory of this repository does.
# lane-digest: outside ZH candidate candidates c -- the source is a checkout of the upstream tag
ZH=""
if [[ "${ZENOHD_FORCE_CRATES_IO:-0}" -ne 1 ]]; then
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
fi


# The reference router is built as its release says, whichever lane asks for it: a sanitizer lane's
# flags would reach cargo here, which this toolchain refuses, and a product made with any flags of
# the caller's would be kept as the reference under a key that does not name them.
unset RUSTFLAGS CARGO_ENCODED_RUSTFLAGS CARGO_BUILD_RUSTFLAGS CARGO_BUILD_TARGET

# R2231 — the toolchain is resolved HERE, once `$ZH` names the tree this build
# will use, so the compiler and the source come from one place. On the crates.io
# path `$ZH` is empty and `zenohd_toolchain` falls through to the API, which is
# the only answer available there. The `rustup` availability check moved down
# with it: it had nothing to check before `$TOOLCHAIN` existed.
TOOLCHAIN="${ZENOHD_TOOLCHAIN:-$(zenohd_toolchain "$ZH")}"
# A build machine is given the channel scripts/lib/upstream_releases.json records for the pin
# (`[tools.rust-upstream-zenoh]` in bx.toml), so the tree read above must declare that one. A
# channel ZENOHD_TOOLCHAIN names is the caller's own and is not held to the record.
if [[ -z "${ZENOHD_TOOLCHAIN:-}" ]]; then
    python3 "$ROOT/scripts/lib/upstream_release_distance.py" \
        --agrees "eclipse-zenoh/zenoh@$ZENOHD_VERSION" "$TOOLCHAIN" || exit 1
fi
if ! rustup toolchain list 2>/dev/null | grep -q "^$TOOLCHAIN"; then
    echo "build-zenohd: toolchain $TOOLCHAIN not installed" >&2
    echo "  run: rustup toolchain install $TOOLCHAIN" >&2
    echo "  (a build machine is given it by bx-provision: [tools.rust-upstream-zenoh] in bx.toml)" >&2
    exit 1
fi

if [[ -n "$ZH" ]]; then
    # R311pj — assert the checkout's version matches the pinned ZENOHD_VERSION so
    # a cargo cache that later resolves a different zenoh fails fast here rather
    # than silently building a divergent reference router. Build --release so
    # source A and source B yield the SAME profile (one oracle identity).
    checkout_version="$(grep -m1 '^version' "$ZH/Cargo.toml" | cut -d'"' -f2)"
    echo "build-zenohd: source = $ZH (version $checkout_version)" >&2
    if [[ "$checkout_version" != "$ZENOHD_VERSION" ]]; then
        echo "build-zenohd: checkout version $checkout_version != pinned ZENOHD_VERSION=$ZENOHD_VERSION" >&2
        echo "  set ZENOHD_VERSION=$checkout_version, or ZENOHD_FORCE_CRATES_IO=1 for the crates.io path." >&2
        exit 1
    fi
    # R2109 (open-debt item 514) — the reference DOCUMENT, installed beside the
    # reference BINARY. `DEFAULT_CONFIG.json5` is the upstream statement of what
    # a key an operator's file omits resolves to, and the wz leg that grades
    # `mode`'s silence against it needs the file itself: a constant transcribed
    # into a wz source is a fact about a file somebody read once. It travels with
    # this provisioning rather than off a machine-local checkout path so it has
    # ONE identity with the binary (the same pinned tree built it) and so it
    # survives the hosted cache, which restores $INSTALL_DIR and not $BUILD_DIR.
    # Only a source tree carries it -- the published crate does not -- which is
    # the same split the plugin cdylib and the examples already have.
    DEFAULT_CONFIG_SRC="$ZH/DEFAULT_CONFIG.json5"
    # R2164 — the same argument as the line above, for a different consumer, and
    # it is here because a CACHE HIT made the argument load-bearing rather than
    # tidy. `upstream_feature_census.py --upstream` grades wz's capability table
    # against what upstream DECLARES, so its input is the pinned zenoh manifest.
    # R2162 wired that arm into Layer Z on the premise that the lane which builds
    # zenohd has the source; the hosted lane RESTORES $INSTALL_DIR from a cache
    # and then never runs this script at all, so on every cache hit the source
    # was absent and the arm could not read its denominator.
    #
    # So the census's input is provisioned the way the reference DOCUMENT above
    # already is: derived from the SAME tree that produced the binary, installed
    # BESIDE it, and therefore travelling through the cache that restores
    # $INSTALL_DIR. That gives it ONE identity with the oracle -- grading the
    # table against a checkout while the interop runs against a different binary
    # is the two-identities trap R2109 avoided here first.
    ZENOH_MANIFEST_SRC="$ZH/zenoh/Cargo.toml"
    echo "build-zenohd: building zenohd (release, +$TOOLCHAIN)${VARIANT_NAME:+ [+$VARIANT_NAME]} ..." >&2
    # shellcheck disable=SC2086  # VARIANT_FEATURE is an intentional word-split flag
    CARGO_TARGET_DIR="$BUILD_DIR" cargo "+$TOOLCHAIN" build -p zenohd --release \
        $VARIANT_FEATURE --manifest-path "$ZH/Cargo.toml"
    SRC_BIN="$BUILD_DIR/release/zenohd"
    # R311wo (A10) — also build the storage-manager plugin (cdylib) from the SAME
    # checkout, so its ABI-compat hash (zenoh version + rustc) matches the zenohd
    # binary and zenohd loads it via `--plugin`. The storage replication interop
    # test (wz_zenohd_storage_replication.rs) needs it. Only source A can produce
    # the cdylib: `cargo install` (source B) yields binaries, not the plugin .so,
    # so a crates.io build leaves it absent and the interop test SKIPs.
    # A transport variant (unixpipe / vsock) is a transport-only interop oracle — it
    # does NOT need the storage-manager plugin (the A10 storage test uses the default
    # oracle), so skip the extra cdylib build for it.
    if [[ -n "$VARIANT_FEATURE" ]]; then
        SO_SRC=""
        REST_SO_SRC=""
        EXT_EXAMPLES_SRC=""
        CORE_EXAMPLES_SRC=""
        # R2862 — the shared-memory variant ALSO builds upstream's own SHM
        # publisher and subscriber. zenohd relays an SHM buffer but never MAKES
        # one, so without these no process on this machine writes a payload
        # through upstream's metadata segment, and a wz reader of that segment
        # would be graded against nothing but wz's own writer. They are the
        # examples upstream ships for exactly this, behind the features their
        # manifest requires (`required-features = ["shared-memory", "unstable"]`).
        #
        # R3042 — and the QUERY plane's pair, `z_queryable_shm` (replies through a
        # buffer of its own provider) and `z_get_shm` (sends the value of its query
        # through one). Upstream's receive path maps the buffers of a reply and of a
        # query's value exactly as it does a push's, and `zenohd` makes none of them
        # either, so wz's reply path read against nothing but wz's own writer until
        # these existed. They measured two defects at once.
        if [[ "$VARIANT_NAME" == "shared-memory" ]]; then
            echo "build-zenohd: building zenoh SHM examples (z_pub_shm, z_sub_shm, z_queryable_shm, z_get_shm) ..." >&2
            CARGO_TARGET_DIR="$BUILD_DIR" cargo "+$TOOLCHAIN" build \
                -p zenoh-examples --example z_pub_shm --example z_sub_shm \
                --example z_queryable_shm --example z_get_shm \
                --features shared-memory,unstable \
                --release --manifest-path "$ZH/Cargo.toml"
            SHM_EXAMPLES_SRC="$BUILD_DIR/release/examples"
        fi
    else
        echo "build-zenohd: building zenoh-plugin-storage-manager (release) ..." >&2
        CARGO_TARGET_DIR="$BUILD_DIR" cargo "+$TOOLCHAIN" build \
            -p zenoh-plugin-storage-manager --release --manifest-path "$ZH/Cargo.toml"
        SO_SRC="$BUILD_DIR/release/libzenoh_plugin_storage_manager.so"
        # R311y501 — and the REST plugin cdylib, the foreign oracle for §5.26
        # (rest-http-bridge / rest-sse-subscribe). zenohd accepts
        # `--rest-http-port` UNCONDITIONALLY — the flag is a zenohd CLI option,
        # not a capability probe — but without this `.so` it dies at startup with
        # "Plugin load failure: Library file 'libzenoh_plugin_rest.so' not found".
        # So the flag's presence in `--help` is NOT evidence the oracle exists;
        # only this build is. Same source tree as zenohd itself, so its
        # ABI-compat hash matches and the auto-load (search_dirs includes
        # `current_exe_parent`) resolves it beside the installed binary.
        echo "build-zenohd: building zenoh-plugin-rest (release) ..." >&2
        CARGO_TARGET_DIR="$BUILD_DIR" cargo "+$TOOLCHAIN" build \
            -p zenoh-plugin-rest --release --manifest-path "$ZH/Cargo.toml"
        REST_SO_SRC="$BUILD_DIR/release/libzenoh_plugin_rest.so"
        # R311y442 — also build the zenoh-ext ADVANCED-PUBSUB example binaries from
        # the SAME checkout. They are the only foreign counterparty the `@adv` legs
        # can have: zenohd is a router and holds no AdvancedCache, and zenoh-pico
        # has no advanced-pubsub plane at all, so the cache only exists inside an
        # APPLICATION built on zenoh-ext — which is what these examples are.
        # `zenoh-ext-examples` depends on zenoh-ext with `unstable`, and that is
        # load-bearing rather than incidental: `Query::_reply_sample` only honours
        # `_anyke` under `zenoh/unstable` (`zcondfeat!`), so a build without it
        # would refuse every `@adv` reply regardless of what the querier sent and
        # the oracle would "fail" identically for a conformant and a broken wz.
        # Only source A can produce them, exactly as for the plugin cdylib above.
        # R311y445 — z_view_size joins them, for the GROUP-MEMBERSHIP family. Its
        # sibling z_member is unusable as an oracle: it builds `Config::default()`
        # with no CommonArgs, so it cannot be pointed at a zenohd with `-e` and
        # would depend on multicast scouting. z_view_size takes the full CommonArgs
        # AND prints a decisive verdict ("Established view size of N with members:"
        # vs "Failed to establish view size of N"), which is what lets a leg assert
        # that a FOREIGN implementation actually decoded wz's Join/KeepAlive.
        echo "build-zenohd: building zenoh-ext examples (z_advanced_pub/sub, z_view_size) ..." >&2
        CARGO_TARGET_DIR="$BUILD_DIR" cargo "+$TOOLCHAIN" build \
            -p zenoh-ext-examples --example z_advanced_pub --example z_advanced_sub \
            --example z_view_size \
            --release --manifest-path "$ZH/Cargo.toml"
        EXT_EXAMPLES_SRC="$BUILD_DIR/release/examples"
        # R311y841 — the CORE `zenoh-examples` query pair, for the same reason
        # the ext pair above exists: the counterparty a leg needs does not exist
        # in any oracle already provisioned. zenohd is a router and declares no
        # queryable of its own, and zenoh-pico's `z_queryable` hardcodes the
        # DEFAULT `complete = false` (`_Z_QUERYABLE_COMPLETE_DEFAULT`,
        # `session/queryable.h:42`) with no flag to change it — so neither can
        # play a COMPLETE queryable, which is precisely what a `QueryTarget`
        # route selects on. `z_queryable --complete` and `z_get --target` are the
        # only foreign binaries in existence that can drive both sides of that
        # decision. Same source-A-only constraint as the ext examples.
        #
        # R2200 (open-debt item 558) — `z_pub` joins them, and for a reason the
        # query pair's does not cover: it is the only publisher in any oracle
        # this tree provisions that can be told WHICH PRIORITY to publish at.
        # zenoh-pico's `z_pub` takes `k:v:e:m:l:n:a` and nothing else
        # (`vendor/zenoh-pico/examples/unix/c11/z_pub.c:118`), and
        # `z_advanced_pub --help` has no priority flag either. This one has no
        # priority FLAG, but it has `--cfg`, and `qos/publication` is a real
        # config path -- MEASURED against a live router: two `z_pub`s under
        # `qos/publication:[{"key_exprs":[..],"config":{"priority":..}}]` put
        # priority 1 and priority 6 fragment chains on ONE link, which is the
        # precondition every per-channel reassembly witness needs and which
        # nothing else here can produce.
        #
        # The LIVELINESS pair joins them for the same reason: `z_sub_liveliness` is the only foreign
        # watcher of a token that says, in its own words, that a token appeared and that it was
        # dropped, and `z_get_liveliness` the only foreign asker of the tokens alive now. zenohd
        # routes tokens and declares none, and zenoh-pico's liveliness (which wz is also held to)
        # is not the upstream router-side behaviour a node that declares a token has to meet: a
        # fixed-memory node's token is judged by these two, which share no code with wz.
        echo "build-zenohd: building zenoh core examples (z_queryable, z_get, z_pub, z_sub_liveliness, z_get_liveliness) ..." >&2
        CARGO_TARGET_DIR="$BUILD_DIR" cargo "+$TOOLCHAIN" build \
            -p zenoh-examples --example z_queryable --example z_get --example z_pub \
            --example z_sub_liveliness --example z_get_liveliness \
            --release --manifest-path "$ZH/Cargo.toml"
        CORE_EXAMPLES_SRC="$BUILD_DIR/release/examples"
    fi
else
    # A transport variant CANNOT come from source B: `cargo install` builds the
    # published binary and cannot add `zenoh/$VARIANT_NAME`, so a crates.io zenohd has
    # no such transport. Require a source build.
    if [[ -n "$VARIANT_FEATURE" ]]; then
        echo "build-zenohd: a variant build (zenoh/$VARIANT_NAME) needs a SOURCE build" >&2
        echo "  (crates.io cannot add a dependency feature). Unset ZENOHD_FORCE_CRATES_IO and re-run." >&2
        exit 1
    fi
    # Source B — deterministic crates.io install (fresh-clone reproducible).
    # --locked pins to the published Cargo.lock; --root keeps the install tree
    # in this oracle's build dir in the store, beside the source builds'.
    echo "build-zenohd: ZENOHD_FORCE_CRATES_IO=1; installing" >&2
    echo "  zenohd@$ZENOHD_VERSION from crates.io (release, +$TOOLCHAIN, --locked) ..." >&2
    cargo "+$TOOLCHAIN" install "zenohd@$ZENOHD_VERSION" --locked \
        --root "$BUILD_DIR/cargo-install" --bin zenohd
    SRC_BIN="$BUILD_DIR/cargo-install/bin/zenohd"
    # No plugin cdylib from `cargo install`; the A10 interop test SKIPs without it.
    SO_SRC=""
    REST_SO_SRC=""
    # Nor the zenoh-ext examples: `cargo install` publishes zenohd's binaries only.
    EXT_EXAMPLES_SRC=""
    # Nor the core zenoh examples, for the same reason.
    CORE_EXAMPLES_SRC=""
    # Nor DEFAULT_CONFIG.json5 (R2109): it lives at the repo root, not inside
    # any published crate, so the crates.io path has no copy to install.
    DEFAULT_CONFIG_SRC=""
    # Nor the manifest the capability census reads (R2164): the published crate
    # carries a Cargo.toml, but not the workspace that gives `cargo metadata` the
    # feature table this grades against.
    ZENOH_MANIFEST_SRC=""
fi

# R3978 — a source-tree oracle is installed into a staging directory of the
# store and published from there; the checkout gets a copy of the product. A
# crates.io oracle is NOT published: it has neither plugin nor example, and a
# store entry of it would hand every other checkout of this machine the partial
# oracle under the key of the full one. It goes straight to the checkout, with
# no key file, so the next materialize replaces it once the store has the full
# one.
if [[ -n "$ZH" ]]; then
    DEST="$(python3 "$ORACLE_STORE" stage "$ORACLE_DIR")"
    trap 'rm -rf "$DEST"' EXIT
else
    DEST="$INSTALL_DIR"
    rm -f "$DEST/.oracle-key"
fi
mkdir -p "$DEST"
install -m 0755 "$SRC_BIN" "$DEST/zenohd"
echo "build-zenohd: installed -> $DEST/zenohd" >&2
"$DEST/zenohd" --version 2>&1 | tail -1 >&2
if [[ -n "$SO_SRC" && -f "$SO_SRC" ]]; then
    install -m 0755 "$SO_SRC" "$DEST/libzenoh_plugin_storage_manager.so"
    echo "build-zenohd: installed -> $DEST/libzenoh_plugin_storage_manager.so" >&2
else
    echo "build-zenohd: storage-manager plugin NOT provisioned (source B / crates.io);" >&2
    echo "  the wz<->zenohd storage replication interop test will SKIP." >&2
fi
# R311y506 — INSTALL the REST plugin cdylib. R311y501 built it and assigned
# `REST_SO_SRC`, but no install step was ever written, so the variable was dead
# (shellcheck SC2034, a Layer 0 red that had been reported as a lint) and the
# `.so` never reached the oracle directory. The copy present on this machine was
# placed there by hand, which is why the §5.26 legs passed while a FRESH clone
# would have paid for the build and then had zenohd die at startup with exactly
# the "Library file 'libzenoh_plugin_rest.so' not found" the build comment above
# warns about. The lint was pointing at the defect, not at style.
if [[ -n "$REST_SO_SRC" && -f "$REST_SO_SRC" ]]; then
    install -m 0755 "$REST_SO_SRC" "$DEST/libzenoh_plugin_rest.so"
    echo "build-zenohd: installed -> $DEST/libzenoh_plugin_rest.so" >&2
else
    echo "build-zenohd: REST plugin NOT provisioned (variant / source B);" >&2
    echo "  a zenohd started with --rest-http-port will fail to load it." >&2
fi
if [[ -n "$EXT_EXAMPLES_SRC" ]]; then
    for ex in z_advanced_pub z_advanced_sub z_view_size; do
        install -m 0755 "$EXT_EXAMPLES_SRC/$ex" "$DEST/$ex"
        echo "build-zenohd: installed -> $DEST/$ex" >&2
    done
else
    echo "build-zenohd: zenoh-ext examples NOT provisioned (variant or source B);" >&2
    echo "  the wz<->zenoh-ext advanced-pubsub interop legs cannot run." >&2
fi
if [[ -n "${SHM_EXAMPLES_SRC:-}" ]]; then
    for ex in z_pub_shm z_sub_shm z_queryable_shm z_get_shm; do
        install -m 0755 "$SHM_EXAMPLES_SRC/$ex" "$DEST/$ex"
        echo "build-zenohd: installed -> $DEST/$ex" >&2
    done
elif [[ "${VARIANT_NAME:-}" == "shared-memory" ]]; then
    echo "build-zenohd: zenoh SHM examples NOT provisioned;" >&2
    echo "  the wz<->zenoh SHM payload interop legs cannot run." >&2
fi
if [[ -n "$DEFAULT_CONFIG_SRC" && -f "$DEFAULT_CONFIG_SRC" ]]; then
    # 0644, not 0755: this one is a document, and the only reader is a test that
    # parses it.
    install -m 0644 "$DEFAULT_CONFIG_SRC" "$DEST/DEFAULT_CONFIG.json5"
    echo "build-zenohd: installed -> $DEST/DEFAULT_CONFIG.json5" >&2
else
    echo "build-zenohd: DEFAULT_CONFIG.json5 NOT provisioned (source B / crates.io);" >&2
    echo "  the wz leg that grades an unstated \`mode\` against upstream cannot run." >&2
fi
if [[ -n "$ZENOH_MANIFEST_SRC" && -f "$ZENOH_MANIFEST_SRC" ]]; then
    # cargo's OWN answer, stored unedited. The census asks cargo rather than
    # parsing `zenoh/Cargo.toml` because the manifest does not mention the
    # implicit feature cargo synthesises for an optional dependency, so a
    # hand-shaped subset here would reintroduce exactly the denominator error
    # that choice exists to avoid. `--no-deps` keeps it to the workspace's own
    # packages; measured 196 KB beside a 15 MB binary, against 29 MB for the
    # source tree it is derived from.
    if cargo "+$TOOLCHAIN" metadata --format-version=1 --no-deps \
        --manifest-path "$ZENOH_MANIFEST_SRC" \
        > "$DEST/zenoh-cargo-metadata.json"; then
        chmod 0644 "$DEST/zenoh-cargo-metadata.json"
        echo "build-zenohd: installed -> $DEST/zenoh-cargo-metadata.json" >&2
    else
        # A partial file would be read as a denominator. Refuse loudly instead:
        # this script's whole job is provisioning, and half-provisioning is the
        # state every gate downstream is worst at noticing.
        rm -f "$DEST/zenoh-cargo-metadata.json"
        echo "build-zenohd: \`cargo metadata\` on $ZENOH_MANIFEST_SRC FAILED;" >&2
        echo "  refusing to install a partial capability denominator." >&2
        exit 1
    fi
else
    echo "build-zenohd: zenoh-cargo-metadata.json NOT provisioned (source B /" >&2
    echo "  crates.io); Layer Z's capability-feature census has no denominator" >&2
    echo "  and will FAIL rather than grade a table it could not read." >&2
fi
if [[ -n "$CORE_EXAMPLES_SRC" ]]; then
    for ex in z_queryable z_get z_pub z_sub_liveliness z_get_liveliness; do
        install -m 0755 "$CORE_EXAMPLES_SRC/$ex" "$DEST/zenoh_$ex"
        echo "build-zenohd: installed -> $DEST/zenoh_$ex" >&2
    done
else
    echo "build-zenohd: zenoh core examples NOT provisioned (variant or source B);" >&2
    echo "  the wz<->zenoh QueryTarget interop legs cannot run." >&2
fi

# Publish the staged oracle (refused unless it answers with the pin), then copy
# it into this checkout the way every other checkout of this machine gets it.
if [[ "$DEST" != "$INSTALL_DIR" ]]; then
    python3 "$ORACLE_STORE" publish "$ORACLE_DIR" "$DEST"
    if ! take_from_store; then
        echo "build-zenohd: $ORACLE_DIR was published but the store has no product for it" >&2
        exit 1
    fi
fi

