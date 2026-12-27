# The Windows packages of the zenoh-pico C ABI library

Status: reference, 2026-12-22.

`scripts/lib/pico_windows_package.py` builds the pico C ABI library for Windows and stages it as a zip
with a manifest; the composite action `.github/actions/pico-windows-package` builds a package and then
tests it from its own zip. The Platform workflow's `package-windows` job (zenoh-pico's multi-threaded
arm) and `package-windows-single-thread` job (its single-threaded arm) run that action on every push
that touches what a package is made from; `.github/workflows/release.yml` runs the same action on a
`v*` tag, one row per width (`x64`, `x86`) and arm, so the steps are written once. No step of
those jobs is soft.

## What a package holds

**One form.** The library without Rust's standard library (`os-host`, the `capi-nostd` profile),
as one DLL; the C library has no `std` form (`docs/size/win-budget/std-heap.md`, S1).
`package-windows` also builds the split form, the core and the additional library
(`wz-capi-pico-ext`) apart; the set check (`--release`, below) refuses a set that holds one. Each
package's `README.md` says which form it holds.

**Two threading arms.** zenoh-pico's multi-threaded and single-threaded arms give a program's types
other sizes, so a program is built for one of them, and there is a library of each
(`pico_windows_package.py` RELEASE_PROFILES): `host-peer-ext-admin`, and `host-peer-ext-admin-st`,
the same library with the multi-threaded arm off and the doors that need it left out. The two have
the same DLL name; a package's zip name carries its profile, and `--verify` holds each package to
its arm, read from its build statement, its `config.h` and the door of that arm its DLLs export.

**Its name.** `wz-capi-pico-<version>-<profile>-windows-<arch>-nostd-<commit>.zip`, with a
`.zip.sha256` beside it; `<version>` is `version` under `[workspace.package]` in `Cargo.toml` and
`<commit>` the first ten digits of the commit it was built from. The workflow on a `v*` tag
(`v<version>` or `v<version>-<suffix>`) is read from the tagged tree, and a tag that names another
version than `Cargo.toml` is refused by `--release` after the packages are built.

**Its layout.** The DLL's code is laid out by the plan of its own build, which a Linux host makes
(`pico_windows_package.py --plan`, docs/design/rss-parity.md section 7.7): the two workflows make the
plans in a job the package jobs wait for. The manifest's `layout` states the plan's digest, how many of its
lines name a function of the DLL, and how many functions the DLL has that the traced library has not.
`--release` refuses a package laid out by anything else. The DLL's bytes are those of the commit and the plan:
the release workflow keeps its plans as long as the packages' symbols.

The size rows of `deploy/pico_host_ceiling.json` are graded by the Platform rows, not by
`release.yml`; what they hold is `docs/upstream-parity.md` D9 rule 10.

## Checking a set of packages

1. That each zip is intact: in the directory that holds them, `sha256sum -c SHA256SUMS`
   (`shasum -a 256 -c SHA256SUMS` on macOS; in PowerShell, `Get-FileHash -Algorithm SHA256 <zip>`
   and compare with its line).
2. That a package holds what its manifest says: from a checkout of the commit,
   `python3 scripts/lib/pico_windows_package.py --verify <zip>` re-hashes every file of the package
   against its `manifest.json` and names a file that differs, is missing or is not listed, and says
   when its build statement, its `config.h` and its DLLs' exports do not name one threading arm. It
   runs on any host.
3. That the set is whole: from a checkout of the tag, with the four zips and their `.zip.sha256`
   files in one directory, `python3 scripts/lib/pico_windows_package.py --release <dir> <tag>` checks
   one package of every threading arm and width in the one-DLL form and none of another, each built in
   its profile's arm, each matching its `.zip.sha256` and its manifest, built from the tagged commit
   with no uncommitted change, of the version the tag names, and writes `<dir>/SHA256SUMS`.

What this does not prove: the digests are written by the same workflow that built the packages, so
they show a file is intact, not who made it. The packages are not signed.
