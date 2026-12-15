<!--
SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
-->

# Release notes: pico C ABI library for Windows

## What this release carries

- The pico C ABI library for one width of Windows, its release build with its import library (the
  symbols, `.pdb`, are kept apart): `x86_64-pc-windows-msvc` in the x64 package,
  `i686-pc-windows-msvc` in the x86 one. "This build" below names the target of this package. A
  program of Visual Studio's Debug configuration links it as a Release one does; no debug build of
  the library ships.
- The library in the one form a release carries: a single library that links no language's
  standard library, runs over the system's own calls, takes its memory from the process heap and
  ends the process on a fault it cannot recover from. Its file name carries the version it is named by ("This build",
  "File name"): the library's, `<name>-<major>.dll` from 1.0 on and `<name>-0_<minor>.dll` before
  it, or the ABI major, `<name>-<major>.dll`; "ABI" states the ABI major and revision apart.
<!-- build: carries -->
- The usage notes, the configuration documents of the capabilities this build has (`README.md`
  lists them), the licence of the library and the notices of every package it links.
<!-- build: examples -->

## How it was checked

Before this package was published, the workflow that built it extracted the zip, held every file
to `manifest.json`, then, with MSVC's `cl` of the package's width, compiled the static assertions
that each type a program allocates holds what the library writes into it, and compiled every
example and a package check program against the package's own headers and import library, in
Visual Studio's Release and Debug configurations, and ran each.
<!-- build: checked -->

## Known limits

<!-- build: limits -->
- The library and its import library are not code-signed.
- The library is linked with `/Brepro`, so its image carries no build time. Whether two builds of
  one commit give the same bytes has not been measured.
