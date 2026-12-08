# The package

What each file of the package is, and which package a program takes: one width of Windows and one
threading arm.

## Width

The library is made for one width of Windows, which the package's name (`windows-x64` or
`windows-x86`) and the `target` of its `manifest.json` (`x86_64-pc-windows-msvc` or
`i686-pc-windows-msvc`) both state. A 64-bit program links the x64 package and a 32-bit program
the x86 one; a program cannot load a library of the other width. The packages of one profile are
made from the same commit and carry the same headers.

## Threading arm

The library is made in each of zenoh-pico's two threading arms, each in packages of its own whose
name says its profile: `host-peer-ext-admin`, the multi-threaded arm, and
`host-peer-ext-admin-st`, the single-threaded one ([Threads and callbacks](threads.md)). The two
arms give the types a program allocates other sizes, so a program links the package of the arm
whose headers it compiles against, and the library of one arm in place of the other's is a program
reading its own memory wrongly. Both have one file name; `build-statement.json` says which arm a
package is, and the packaging script's `--verify` holds its `config.h` and its library to that
arm.
<!-- arm: multi-threaded -->

This package is the multi-threaded arm (`host-peer-ext-admin`).
<!-- arm: end -->
<!-- arm: single-threaded -->

This package is the single-threaded arm (`host-peer-ext-admin-st`).
<!-- arm: end -->

## Files

| Path | What it is |
|---|---|
| `release/bin/wz_capi_pico-1.dll` | the optimised library |
| `release/lib/wz_capi_pico.lib` | its import library, which a program links |
| `include/zenoh-pico.h`, `include/zenoh-pico/` | zenoh-pico's own headers, with the `config.h` of this library's build |
| `include/zext.h` | the declarations of the library's own doors |
| `include/zext/` | the headers `zext.h` includes, one per domain of those doors |
| `include/zext_spi.h` | the interface between the library and an extension library, which `zext.h` does not include |
| `examples/` | C programs that use the library, each a complete exchange that checks itself |
| `config/` | a message catalog sample and the schemas of the catalog and of the run-time configuration |
| `build-statement.json` | what this build is: every capability with whether it is in, every limit and policy value |
| `RELEASE-NOTES.md` | what this release carries, and the facts of this build |
| `manual.html` | this manual |
| the licence files `README.md` names | the licence of the library |
| `THIRD-PARTY-NOTICES.md`, `licenses/` | the packages the library links, and their licence texts |
| `manifest.json` | the size and SHA-256 of every other file of the package |

The package carries the release build of the library alone. A program built in Visual Studio's Debug
configuration links and runs it as a Release one does: the library links no C runtime of Visual
Studio's, so a program's own runtime, debug or not, is never the library's. A debugger reads the
library's symbols (`.pdb`), which are kept apart from the package with the build that made it.

## Without Rust's standard library

The library is built without Rust's standard library, the one way it is built and the library a
release carries: `-nostd` in the package's name and `nostd` in the `stdlib` of its
`manifest.json` say so. It is built over the system's own calls (Winsock, the Win32 locks, threads
and clocks, the system's random number generator), takes its memory from the process heap, and
does not unwind, so a panic inside it ends the process.
