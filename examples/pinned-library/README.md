# A pinning repository's pico C library

This directory is what a repository that pins wz writes to ship the pico C library under its own
name (`pinned_pico` here): `Cargo.toml`, `build.rs` (one call) and `src/lib.rs` (three items).
Everything else of the build is wz's and is read from the pinned checkout by path; nothing is
copied (docs/design/capi-library-shipping.md, section 5).

## Building it

From this directory, with the pinned toolchain and Python 3 with wz's Kconfig interpreter:

```sh
wz=$(cargo metadata --format-version 1 --manifest-path Cargo.toml \
     | python3 -c 'import json, pathlib, sys; m = json.load(sys.stdin); print(next(pathlib.Path(p["manifest_path"]).parents[2] for p in m["packages"] if p["name"] == "wz-capi-pico"))')
python3 "$wz/scripts/lib/capi_library_build.py" --print --manifest-path Cargo.toml \
    --crate wz-example-pinned-library --target x86_64-unknown-linux-gnu \
    "$wz/configs/profiles/host-peer-ext.conf" > build.txt
env $(tail -n +2 build.txt) sh -c "$(head -n 1 build.txt)"
```

The first line of `build.txt` is the cargo command: wz's profile and flags
(`crates/.cargo/capi-nostd.toml`), the ship rule that keeps every path of the build out of the
library, the target and the presets' features named through `abi/`. The other lines are the
presets' limits and policies, which the build reads from its environment.

The Windows package of the library is wz's packager with this crate named:

```sh
python "$wz/scripts/lib/pico_windows_package.py" --build OUT --profile host-peer-ext \
    --library pinned_pico --crate wz-example-pinned-library --manifest-path Cargo.toml --form single
```

## What it may not hold

`scripts/lib/pinned_library_gate.py --lint` holds this directory to the files above, the build
script to its one call and the root to its three items: a profile, a patch table, a cargo
configuration or a linker script here would be a second definition of wz's, which drifts.

`Cargo.lock` is generated, and it resolves the versions `crates/Cargo.lock` resolves:
`capi_library_build.py` refuses a graph whose versions differ, since the library is wz's only
when its graph is.
