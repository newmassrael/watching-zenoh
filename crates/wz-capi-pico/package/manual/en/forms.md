# One library or two

A package is in one of two forms, which its name and the `form` of its `manifest.json` state. Both
are built from the same sources and the same profile, and a program is written the same for both.

- The one library (`form` `single`): `wz_capi_pico-1.dll` holds everything this manual describes, zenoh-pico's API,
  the session engine and every `zext_*` door.
- Two libraries (`form` `split`, `-split` in the package's name): `wz_capi_pico.dll` is the core
  under the name of its link, with no major (zenoh-pico's API, the engine, the doors of the core and the extension interface
  `zext_interface_*`), and `zext_pico.dll` holds the doors of the additional features
  (`zext_e2e_*`, `zext_stream_supervisor_*`, the instance keys, the replay cache, the message
  catalog and payloads, and `zext_additional_interface`). The additional library needs the core
  and reaches it only through its C API: `release\lib\` and `debug\lib\` hold both import libraries,
  and a program links both, the core's first:

  ```
  cl /std:c11 /DZENOH_WINDOWS /I include my_program.c release\lib\wz_capi_pico.lib release\lib\zext_pico.lib
  ```

  and runs with both DLLs beside it or on its `PATH`. Across the two: a handle is opaque to the
  library that did not make it; each library frees what it allocated (a refusal string a door of
  the additional library writes is the core's, dropped with `z_string_drop`; storage the program
  hands a door stays the program's); no object of a C runtime crosses between them; and
  `zext_additional_interface` (declared in `include/zext_spi.h`, beside `include/zext.h`) says which
  version of the extension interface the additional library needs and whether the core answers it. The additional library is not loaded at all over
  a core of another major version of the interface, whose door of the interface's major (`zext_interface_major_1` for major 1) it
  does not find.

A release carries the one library only. The split form is built to compare against, and no release
carries it.
