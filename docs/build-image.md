# The build image

Status: reference, 2026-12-13.

The build image is the environment this tree's builds run in: one Ubuntu root filesystem holding
the Rust toolchain `rust-toolchain.toml` pins and the C toolchains, build systems and linters the lanes
build and lint with. A commit names the image by digest, so the same commit builds with the same
programs on every machine: a build host of the fleet, a slot of `bx --checks ci`, and a hosted job.

## 1. Why an image

The same commit read different bytes in different places. Layer C1cs (`capability_cost_gate.py`,
`size` and `nm` of the C ABI binaries) measured offsets that differed by about a kilobyte between
a hosted runner and a build machine. Two causes stood behind that:

1. **The toolchain.** A hosted runner builds on Ubuntu 22.04 (gcc 11) and the build machines on
   24.04 (gcc 13.3), and only one of them has mold. The C parts of the binaries (zenoh-pico, the
   C shims of the crates) are compiled by whichever compiler the machine has.
2. **The paths.** The build path and the cargo home end up in `.rodata` as panic locations and C
   `__FILE__` strings. Layer Q removes them with `footprint_remap_rustflags` (`scripts/run-ci.sh`);
   C1cs does not.

The image removes the first cause for every lane that runs in it. The second is a property of the
lane, not of the environment, and stays with the lane: a run in the image under two different
checkout paths still differs until C1cs remaps its paths as Layer Q does.

Provisioning a machine by hand cannot do what the image does. A machine's packages move with every
upgrade, two machines are never upgraded at the same moment, and a hosted runner's image is rolled
out by its provider. A digest does not move.

## 2. What it holds

The build variant (below) holds build tools only (`scripts/image/build/packages.list` and
`scripts/image/build/Containerfile`):

- the Rust toolchain of `rust-toolchain.toml` with all of its components and targets;
- gcc and g++ with the 32-bit mode (`gcc-multilib`), clang and libclang (bindgen), binutils, mold;
- the bare-metal ARM toolchain and newlib (Layers G, C2m and Q build with them);
- cmake, ninja, make, pkg-config, perl, python3 with venv and PyYAML, git, jq, curl, file, xz, zstd;
- strace and bubblewrap (Layer C1st), libpcap's headers (Layers C1bs, C1bn), the -dev libraries the
  RocksDB engine and the codegen driver build against, and the locale sources the pico C ABI's time
  tests make a comma-radix locale from (Layer C1bnl);
- shellcheck and actionlint at the versions `scripts/lint-binaries.pins` states, which Layer 0's job reads too.

It does not hold the oracles (zenohd, zenoh-c, the zenoh-pico CLI, the Zephyr SDK), the emulators
(qemu) or the adjudicators (valgrind, protoc, tcpdump). They stay the machines' tools, declared in
`bx.toml` `[tools.*]` and provisioned by the repository's own scripts, and a unit that needs one runs on
the machine (`image = "none"`).

**The list is held, both ways.** `scripts/lib/image_lock.py --check` (Layer C0) compares the build
variant's packages with every package a lane names: each hosted job's list under `.github/apt-packages/`, the
lane tables of `scripts/lib/runci_plan.py` (`LANE_PACKAGES`, and the package that provides each
program of `LANE_COMMANDS`). A package a lane names is in the image or left out by name with the
reason (`NOT_IN_IMAGE`); a package of the image is named by a lane or has a reason of its own
(`IMAGE_ONLY`); a reason that outlived its subject fails.

## 3. Reproducible

Two builds of the same inputs give the same OCI index digest, on any machine. The record store's
reconciler builds it again before it accepts an image, so this is a condition of the image being
used at all, not a nicety. What could make two builds differ, and what fixes it:

| Source | Fixed by |
| --- | --- |
| the base image | `FROM ubuntu:24.04@sha256:...` (an index digest) |
| the packages | apt reads one snapshot of the archive (`snapshot.ubuntu.com`, `APT_SNAPSHOT`), so every version is the one that moment had |
| downloaded binaries | rustup-init, shellcheck and actionlint are checked against a sha256 before they are used |
| the toolchain | `rust-toolchain.toml` is a recipe input; rustup installs exactly its channel, components and targets |
| file and config times | `SOURCE_DATE_EPOCH` is the snapshot's moment, and BuildKit's `rewrite-timestamp` clamps every file time of the new layers to it |
| what a step leaves behind | apt lists and caches, dpkg and apt logs, `-old` files, the ldconfig auxiliary cache and Python bytecode are removed in the step that made them; perl's hash order is fixed while packages configure |
| the account | its password age is dated at the snapshot, and the account tools' backups are removed |
| BuildKit | one release at one digest, in a builder of its own: its version decides how layers are packed and compressed |
| attestations | none: provenance records the build's time and host |
| the shape | `BUILDKIT_MULTI_PLATFORM=1` makes a one-platform build an image index, the object a lock line names |
| the build context | only the files the Containerfile copies, copied with a fixed mode |

`bash scripts/image/build.sh --twice` builds twice from an emptied builder and fails when the digests
differ, naming the blobs that do; `--variant <name>` builds another variant than the build one.

Stage 1 is `linux/amd64` only. An index with an `arm64` manifest beside it is the same lock line
with a different digest; rustup-init and the lint binaries then need a digest per architecture.

## 4. The lock

`scripts/image/image.lock` is the lock bx RFC 0034 (4.1.1) reads, in the format that RFC states,
one line a variant:

    noble build <recipe sha256> sha256:<OCI image index digest>

`bx.toml` declares it (`[image] lock`, `select = ["noble", "build"]`, `repository = "images/watching-zenoh"`).
The middle column is the **recipe hash** of the line's variant: the sha256 of a manifest of that
variant's inputs, defined by `image_lock.py --recipe-manifest --variant <name>` and never by hand.

**Variants.** The variants are `VARIANTS` of `scripts/lib/image_lock.py`, each with a directory of
its own under `scripts/image/` (its `Containerfile` and `packages.list`) and the files it shares:
`build.sh`, which builds every variant (it holds the BuildKit pin and the export options), is an
input of each. The build variant (`noble build`) also takes `rust-toolchain.toml` and the values of
the two lint pins of `scripts/lint-binaries.pins` (the values, not the file). A variant's hash
is taken over its own inputs alone, so a change to one variant's recipe moves that variant's line
and no other, and a change to a shared file moves every variant that shares it. Every tracked file
under `scripts/image/` is an input of a variant or the lock; Layer C0 fails an unclassified one, a
line for no variant, and two lines for one.

### The reference variant

`noble reference` is an environment another tree picks by its own declaration (its own `[image]`
naming the lock's `noble reference` line), for example to build the reference C implementation a
consumer's parity census compares against. **The list is the contract**: what that tree relies on
is `scripts/image/reference/packages.list` with the versions its Containerfile holds, so a package
goes in or out of it by that tree's need, never by this tree's lanes. It holds:

- gcc and g++ at exactly `13.3.0-6ubuntu2~24.04.1` (the Containerfile installs `gcc-13` and `g++-13`
  at that version beside the unversioned names, and fails the build when the snapshot gives
  another);
- python3, clang-format-18, cmake, ninja-build, bubblewrap, git, make and ca-certificates.

It has the build variant's base image and archive snapshot, so a package both install is the same
version in both. The package census (Layer C0) holds the build variant alone: no lane of this tree
runs in the reference variant, and bx.toml's `select` naming it is a finding. Its recipe hash and
lock line are held as the build variant's are, and it has no line until it is built.

A lock with no line for the selection is no image: what names it runs on the machine or the runner,
and says so. That is the state until the first image is built and the record store holds it.

Layer C0 fails a line whose recipe column is not its variant's recipe: a change to a variant's input
writes that variant's new line in the same commit.

## 5. Where it is used

**Hosted CI.** The `image` job of `ci.yml` reads the lock (`image_lock.py --container`) and outputs a
`container:` value: `<repository>@<digest>`, where the repository is the hosted copy the record
store's reconciler makes byte for byte (`vars.WZ_IMAGE_REPOSITORY`, for example
`ghcr.io/<owner>/<name>`), or empty. A job whose `container:` is an empty string runs on its
runner (the runner treats an empty container string as no container), so a job prepared for the
image runs as before until the lock and the variable both name one, and the `image` job's notice
says which. The jobs moved in stage 1: `capability-cost` (Layers C1cs and C1tw). Its runner-only provisioning
steps carry `if: needs.image.outputs.container == ''`, and in the image a step checks instead that the
image holds the job's apt list and the pinned toolchain (`image_lock.py --in-image`).

**The fleet.** `bx` runs a unit or an action in the image it names, else its platform's, else the
tree's `[image]` (RFC 0034, 4.4 and 4.5). `[platform.linux]` says `image = "none"`, so nothing runs in
the image unless it names the image itself: what is added later stays on the machine until it is
moved by name. A unit of `[checks.ci]` names it only when the hosted job of its lane runs in it:
`scripts/lib/runci_plan.py` reads that from the hosted workflows and writes the tree's `[image]` on
that unit's plan line. So a line in the lock moves exactly the lanes the hosted workflow moved, in
both places at once, and the plan line of every other unit is what it was.

### The order to move the rest

1. Layer 0 (fmt, shellcheck, actionlint): everything it runs is in the image.
2. The static gates of Layer C0: python3, PyYAML and git.
3. The crate builds and lints without oracles (the feature-gate, isolated-crate, non-default and
   clippy jobs): the toolchain, the -dev libraries and cmake for the RocksDB engine.
4. Footprint (Layer Q) once qemu is decided: it boots what it measures.
5. Last, the lanes with oracles (E, Z, the Zephyr lanes, the dissection adjudicators): each needs
   its oracle as a tool the unit can reach from inside the image, or stays on the machine.

## 6. Homes and the account

- `RUSTUP_HOME=/opt/rustup` is fixed and the image's: whatever `HOME` a run has (the hosted
  container's, bx's `/tmp/home`), rustup finds the same toolchain. `RUSTUP_TOOLCHAIN` is not set; the
  tree's `rust-toolchain.toml` chooses.
- `/opt/cargo/bin` holds rustup's proxies and is first on `PATH`. `CARGO_HOME` is not set: cargo's
  registry and git caches go to `$HOME/.cargo` of whoever runs. The image is never written, its digest
  does not depend on any crate, and the caches are the runner's to keep (bx's build caches, the
  hosted rust-cache).
- `RUSTUP_AUTO_INSTALL=0` (rustup 1.28.1 and later): a toolchain, component or target the image
  lacks is an error, not a download, because such a download means the image is not the tree's.
- The default account is uid 1001, the hosted runner's, so a hosted job in the image writes the
  workspace the runner checked out. bx runs a unit under its own account and home.

## 7. Changing the image

1. Change the recipe: `scripts/image/`, `rust-toolchain.toml`, or `scripts/lint-binaries.pins`.
2. Build each variant whose recipe moved with the script on a build machine:
   `bash scripts/image/build.sh --variant <name> --twice --print-lock-line`. It fails unless the two
   builds agree.
3. Commit the line it prints into `scripts/image/image.lock` with the change, in place of that
   variant's line. Layer C0 fails the change
   until the line is the recipe's.
4. Once it lands, dispatch `.github/workflows/image.yml` on main (`gh workflow run image.yml --ref
   main`; a push does not start it, since two builds hold a runner longer than a push run may). It
   builds the same recipe twice on a hosted runner and fails unless it gets the digest of the line,
   then hands the image to the record store's incoming repository (`incoming/images/watching-zenoh`)
   with its OIDC token.
5. The record store's reconciler checks the image against the lock line, signs it with the fleet's
   key, moves it under `images/`, and copies it byte for byte to the hosted registry.

## 8. Not done in stage 1

- The record store's OIDC token service and its copy to the hosted registry belong to bx. Until they
  serve this repository the push step names no target (`vars.WZ_IMAGE_INCOMING` is empty) and says
  so on every run.
- `[image] trust`: the trust store and policy that verify the reconciler's signature (bx RFC 0033,
  4.3) come with the first lock line. A fleet that requires signatures refuses an unsigned image.
- C1cs's own paths (cause 2 above).
- Layer C1cs measured with gcc 11 on the runner and with gcc 13.3 in the image are different
  readings: the commit that writes the first line re-reads the cost budgets C1cs holds.
