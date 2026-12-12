# A pinning repository's pico C library

This directory is what a repository that pins wz writes to ship the pico C library under its own
name (`pinned_pico` here):

```
Cargo.toml            the workspace: one member, library/, and wz excluded from its members
Cargo.lock            wz's lock, kept to the library's graph (below)
rust-toolchain.toml   wz's toolchain
.cargo/config.toml    one key: fetch git sources with the git program
library/Cargo.toml    the library's crate, depending on wz's crates by path under wz/
library/build.rs      one call
library/src/lib.rs    three items
wz/                   wz, the repository's submodule (not carried in this tree)
```

Everything else of the build is wz's and is read from the pinned checkout by path; nothing is
copied (docs/design/capi-library-shipping.md, section 5).

Put wz under the workspace's root: cargo names a path dependency outside the root by its absolute
path in every crate's `-C metadata`, so the library's bytes would differ with the directory it is
built in.

This tree does not carry `wz/` here (a link to the checkout's own root would be a cycle for tools
that follow links); `python3 scripts/lib/pinning_layout.py --lay-out examples/pinned-library DIR`
lays the directory out at `DIR` with `wz` a link to this checkout, and wz's gate builds it there and
in a second place and holds the two libraries to the same bytes (`pinned_library_gate.py --run`).

## Building it

From the repository's root, with the pinned toolchain and Python 3 with wz's Kconfig interpreter:

```sh
wz=$(cargo metadata --format-version 1 --manifest-path Cargo.toml \
     | python3 -c 'import json, pathlib, sys; m = json.load(sys.stdin); print(next(pathlib.Path(p["manifest_path"]).parents[2] for p in m["packages"] if p["name"] == "wz-capi-pico"))')
python3 "$wz/scripts/lib/capi_library_build.py" --print --manifest-path Cargo.toml \
    --crate wz-example-pinned-library --target x86_64-unknown-linux-gnu \
    "$wz/configs/profiles/host-peer-ext-admin.conf" > build.txt
env $(tail -n +2 build.txt) sh -c "$(head -n 1 build.txt)"
```

The first line of `build.txt` is the cargo command: wz's profile and flags
(`crates/.cargo/capi-nostd.toml`), the ship rule that keeps every path of the build out of the
library, the target and the presets' features named through `abi/`. The other lines are the
presets' limits and policies, which the build reads from its environment.

The Windows package of the library is wz's packager with this crate named:

```sh
python "$wz/scripts/lib/pico_windows_package.py" --build OUT --profile host-peer-ext-admin \
    --library pinned_pico --crate wz-example-pinned-library --manifest-path Cargo.toml --form single \
    --product-version 0.1.0 \
    --license-file LICENSE --notice-name "Pinned Pico" --spdx-id LicenseRef-pinned-pico \
    --copyright "Copyright (c) 2026 the maker of Pinned Pico"
```

The licence is the maker's to give: the packager ships the files `--license-file` names (one or
more) and no licence of its own, writes the SPDX expression and the copyright line into the
licence tags of every text it ships, and names the library in the notices as `--notice-name` says.
It makes no package without them.

`--product-version` names the DLL by the library's own version, here `pinned_pico-0_1.dll`
(`<name>-<major>.dll` from 1.0 on, `<name>-0_<minor>.dll` before it), and the DLL's version resource
states that version; without it the DLL is named by wz's ABI major (`pinned_pico-1.dll`). It is the
version in `Cargo.toml`, which the package's name and its release tag carry, and another is refused.
The manifest states the ABI major and revision the library is of apart from it.

## What it may not hold

`scripts/lib/pinned_library_gate.py --lint` holds this directory to the files above, the workspace to
its one member with wz under its root, the build script to its one call, the root to its three items
and `.cargo/config.toml` to its one key: a
profile, a patch table, a build or target setting or a linker script here would be a second
definition of wz's, which drifts.

## Fetching wz by git

A repository that pins wz by git (`git = "<wz>", rev = "<commit>"`) has cargo fetch the repository
and every submodule of the commit, recursively. cargo's built-in git did that for wz in one process
that held 20 GB for 25 minutes before any build began; the git program fetches the same in a
fraction of the memory, so `.cargo/config.toml` says `net.git-fetch-with-cli = true` (the
environment's `CARGO_NET_GIT_FETCH_WITH_CLI=true` says the same). The submodules are fetched all the
same, SCE's own among them, though the library reads only `vendor/sce`; wz's proof of this directory
(`pinned_library_gate.py --run-git`) builds from a depth-1 snapshot of the commit with only that
submodule, and a repository can pin such a snapshot the same way.

## The toolchain

The library is wz's only when its compiler is, so `rust-toolchain.toml` names the channel of wz's
own `rust-toolchain.toml` and moves with the pin, as the lock does. It is what makes every cargo and
rustc run in the repository that toolchain, wz's `capi_library_build.py` among them, which reads
`rustc -vV` from here and refuses another release. Without the file, the machine's default toolchain
answers, and the build is refused. `scripts/lib/pinned_library_gate.py --lint` holds this file to
wz's channel.

## The lock

The library is wz's only when its graph is, so `Cargo.lock` holds the versions wz's own
`crates/Cargo.lock` holds. A pinning repository starts its lock from wz's, and starts it again the
same way whenever it moves its pin:

```sh
cp "$wz/crates/Cargo.lock" Cargo.lock
cargo metadata --format-version 1 > /dev/null
```

cargo keeps the version the seeded lock gives every package the crate reaches and drops the rest.
It resolves the lock with the crate's own features alone, which is why the manifest's `wz-lock`
feature names `wz-capi-pico`'s `pinning-lock`, the feature of the ABI crate that reaches every
other one: it is never built, and without it the packages a preset's features bring would be
missing from the lock and resolved at their newest versions on every build, with nothing written
down. The list of the ABI crate's features is wz's, so the line stays
`wz-lock = ["abi/pinning-lock"]` across pin moves. The printed build is `--locked`, so a lock that
has drifted fails the build; `capi_library_build.py` also refuses a crate whose `wz-lock` does not name
`pinning-lock`, and a graph whose registry versions are not wz's. A package wz patches (`[patch.crates-io]`) cannot
reach a pinning repository, and a build that needs one is refused.
