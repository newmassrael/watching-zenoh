# Building a program

The compiler, the switches and the headers a program is built with, and how it runs.

## Compiling and linking

From the Visual Studio command prompt of the package's width, in the package directory: "x64 Native
Tools Command Prompt" for the x64 package, "x86 Native Tools Command Prompt" for the x86 one
(`vcvarsall.bat x64` or `vcvarsall.bat x86`):

```
cl /std:c11 /DZENOH_WINDOWS /I include my_program.c release\lib\wz_capi_pico.lib
```

- `ZENOH_WINDOWS` selects zenoh-pico's Windows platform header, as zenoh-pico's own Windows build
  does.
- Compile with MSVC's `cl`. zenoh-pico's Windows header names an inline function `__asm__`, which a
  compiler in GNU mode reads as a keyword. The package's own test compiles every example with `cl`.
- A program that calls a `zext_*` door includes `zext.h` after `zenoh-pico.h`. A program that
  does not include it is portable to zenoh-pico.

> Warning: Compile against THIS package's `include\` and no other zenoh-pico installation.
> `include\zenoh-pico\config.h` states the switches this library was built with (its unstable API,
> its threading arm, its planes and sizes), which decide the size of every type a program
> allocates. A program compiled against another `config.h` allocates structs of another size, and
> the library writes past them.

## Running a program

Put `wz_capi_pico-1.dll` beside the program's executable or on its `PATH`. The symbols of each
build (`.pdb`) are not in the package: they are kept with the build that made it, and a crash dump
is read against them there. The one library imports the system's own DLLs and the Universal C
runtime's API sets alone, which Windows carries since Windows 10, and no DLL of Visual Studio's
(`vcruntime140.dll`), so it loads without the Visual C++ Redistributable. An x86 package's
library runs in a 32-bit program, which a 64-bit Windows runs.

## The ABI major in the file name

The `-1` in the DLL's file name is the major version of the library's ABI. A program built
against this package runs with any library of the same major whose revision is the package's or
later; a library of another major has another file name, so the two install side by side and a
program never loads the wrong one. The import library keeps the name without the major
(`wz_capi_pico.lib`) and records the DLL's full name, so a program links it the same whatever the
major. [Checking the library a program runs on](compatibility.md) says how a program tells which
library it is on.
