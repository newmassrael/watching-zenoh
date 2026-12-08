# Checking a package

How to check that a package, or a download of one, is whole.

## The manifest

`manifest.json` lists every other file with its size and SHA-256. In PowerShell,
`Get-FileHash -Algorithm SHA256 release\bin\wz_capi_pico-1.dll` prints the hash to compare. The
packaging script's `--verify` checks every file of an extracted package at once, and reports a
file that differs, one that is missing and one the manifest does not list.

## A release's downloads

A release of the library (a `v<version>` tag) carries four packages, x64 and x86 of each threading
arm (`host-peer-ext-admin` and `host-peer-ext-admin-st` in the name), each the one library without
Rust's standard library (`-nostd` in the name), as assets of its GitHub release, each zip with its
`.zip.sha256`, and one `SHA256SUMS` naming the four. `sha256sum -c SHA256SUMS`
in the download directory (or `Get-FileHash -Algorithm SHA256` of a zip, compared with its line)
checks that a download is the zip.
