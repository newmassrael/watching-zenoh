<!--
SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
-->

# pico C ABI library for Windows

This package holds `<!-- library: dll -->`, a library that exports zenoh-pico's C API (`z_*`, `zp_*`)
with a session engine of its own behind it, and extension doors of its own (`zext_*`). A program
written for zenoh-pico compiles against the headers of this package and links this library in
place of zenoh-pico's.

**Open `manual.html`**, the manual of this package: how a program is built, run, threaded and
configured, what each door of the library does, and the reference of every declaration of its
headers, made from the headers themselves. It is one file that needs no network, in English and in
Korean (the button at its top right switches).
<!-- arm: multi-threaded -->

This package is the multi-threaded arm (`host-peer-ext-admin`): its `config.h` defines
`Z_FEATURE_MULTI_THREAD` 1, and a session is stepped by its read task.
<!-- arm: end -->
<!-- arm: single-threaded -->

This package is the single-threaded arm (`host-peer-ext-admin-st`): its `config.h` defines
`Z_FEATURE_MULTI_THREAD` 0, and the program steps every session itself.
<!-- arm: end -->

## What is in the package

| Path | What it is |
|---|---|
| `manual.html` | the manual of the library |
| `release/bin/<!-- library: dll -->` | the optimised library |
| `release/lib/wz_capi_pico.lib` | its import library, which a program links |
| `include/zenoh-pico.h`, `include/zenoh-pico/` | zenoh-pico's own headers, with the `config.h` of this library's build |
| `include/zext.h` | the declarations of the library's own doors |
| `include/zext/` | the headers `zext.h` includes, one per domain of those doors |
| `include/zext_spi.h` | the interface between the library and an extension library, which `zext.h` does not include |
| `examples/` | C programs that use the library, each a complete exchange that checks itself |
| `config/` | a message catalog sample and the schemas of the catalog and of the run-time configuration |
| `build-statement.json` | what this build is: every capability with whether it is in, every limit and policy value |
| `RELEASE-NOTES.md` | what this release carries, and the facts of this build |
| <!-- licence: files --> | the licence of the library |
| `THIRD-PARTY-NOTICES.md`, `licenses/` | the packages the library links, and their licence texts |
| `manifest.json` | the size and SHA-256 of every other file of the package |

## Building a program

From the Visual Studio command prompt of the package's width, in the package directory:

```
cl /std:c11 /DZENOH_WINDOWS /I include my_program.c release\lib\wz_capi_pico.lib
```

Compile against this package's `include\` and no other zenoh-pico installation: its `config.h`
decides the size of every type a program allocates. Put `<!-- library: dll -->` beside the program or
on its `PATH`. The manual's "Building a program" says why each switch is there.

The DLL's file name carries the version it is named by, which "This build" in `RELEASE-NOTES.md`
states, and the import library records that name, so a program loads the library it was linked
against and never one of a version that may break it. Named by the library's version, it is
`<name>-<major>.dll` from 1.0 on and `<name>-0_<minor>.dll` before it, since before 1.0 each minor
may break the one before; named by the ABI major, it is `<name>-<major>.dll`. Libraries of
different names install side by side.

## Licence

<!-- licence: name --> is under `<!-- licence: spdx -->`: <!-- licence: files -->. The packages it
links keep their own licences: `THIRD-PARTY-NOTICES.md`.
