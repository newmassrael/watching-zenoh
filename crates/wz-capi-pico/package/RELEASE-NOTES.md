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
- The library in the one form a release carries: a single library, built without Rust's standard
  library, on the cooperative engine over the system's own calls, its memory from the process heap
  and a panic ending the process. Its file name carries the version it is named by ("This build",
  "File name"): the library's, `<name>-<major>.dll` from 1.0 on and `<name>-0_<minor>.dll` before
  it, or the ABI major, `<name>-<major>.dll`; "ABI" states the ABI major and revision apart.
<!-- arm: multi-threaded -->
- zenoh-pico's API as zenoh-pico's own headers declare it, for this library's build: the
  multi-threaded arm, the unstable API, publication and subscription, queries and queryables,
  liveliness, scouting, unicast and multicast transports over tcp and udp, the advanced publisher
  and subscriber, and connectivity events.
- The library's own extension functions of the build's profile, `host-peer-ext-admin`: a transport
<!-- arm: end -->
<!-- arm: single-threaded -->
- zenoh-pico's API as zenoh-pico's own headers declare it, for this library's build: the
  single-threaded arm, the unstable API, publication and subscription, queries and queryables,
  liveliness, scouting, unicast and multicast transports over tcp and udp, the advanced publisher
  and subscriber, and connectivity events.
- The library's own extension functions of the build's profile, `host-peer-ext-admin-st`: a transport
<!-- arm: end -->
  the program supplies; the policies and limits of a session chosen when it opens, by a
  configuration document;
  end-to-end protection, its receiving judge and a judge per sender; supervision of periodic
  streams; message instances; the message catalog; the replay cache and the declaration watch;
  key ids shared by every node of a deployment; and a time base the program supplies, whose time
  the timers of a session run on in place of the system's clock. `README.md` lists their functions.
- The examples of the C API, a message catalog sample, the usage notes, the licence of the
  library and the notices of every package it links.

## How it was checked

Before this package was published, the workflow that built it extracted the zip, held every file
to `manifest.json`, then, with MSVC's `cl` of the package's width, compiled the static assertions
that each type a program allocates holds what the library writes into it, and compiled every
example and a package check program against the package's own headers and import library, in
Visual Studio's Release and Debug configurations, and ran each. The check program holds the library to the
conformance digest of `build-statement.json` and reads `config\message-catalog.sample.json5`
through it.

## Known limits

<!-- arm: multi-threaded -->
- Sessions run on the cooperative engine and are stepped by their read task, as in zenoh-pico's
  multi-threaded arm. zenoh-pico's single-threaded arm, where the program steps the session with
  `zp_read` and `zp_spin_once` and callbacks run inside its calls, is a build of its own, the
  release's packages of `host-peer-ext-admin-st`: `README.md`, "Threads and callbacks".
<!-- arm: end -->
<!-- arm: single-threaded -->
- Sessions run on the cooperative engine and are stepped by the program, as in zenoh-pico's
  single-threaded arm: `zp_read`, `zp_send_keep_alive` and `zp_spin_once` on the program's own
  thread, every callback inside those calls, and no thread the library starts. zenoh-pico's
  multi-threaded arm, stepped by its read task, is a build of its own, the release's packages of
  `host-peer-ext-admin`; so are the library's own functions that step a session in place of that task
  (`zext_session_step`, `zext_config_set_drive`): `README.md`, "Threads and callbacks".
<!-- arm: end -->
- Gossip, which a session told of a node by a peer uses to dial it, is not in this build: the pico
  C API never starts it, and zenoh-pico has no such plane. Its peers are found by scouting and the
  endpoints the program configures.
- A session joins a multicast group at a batch of 2,048 bytes, zenoh-pico's CMake default. A
  zenohd's group and one of zenoh-pico built by its `make` state 8,192, which a session joins only
  where its config states `PICO_MULTICAST_BATCH_BYTES=8192` (`ZEXT_CONFIG_LIMITS_KEY`):
  `README.md`, "Joining a multicast group".
- The library and its import library are not code-signed.
- The library is linked with `/Brepro`, so its image carries no build time. Whether two builds of
  one commit give the same bytes has not been measured.
