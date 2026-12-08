# pico C ABI library

A library that exports zenoh-pico's C API (`z_*`, `zp_*`) with a session engine of its own behind
it, and extension doors of its own (`zext_*`). A program written for zenoh-pico compiles against the
headers of this package and links this library in place of zenoh-pico's.

## Where to start

::: cards
- [The package](package.md) What each file of the package is, and which package a program takes.
- [Building a program](build.md) The compiler, the switches and the headers a program is built with.
- [Threads and callbacks](threads.md) How a session moves in each threading arm, and where callbacks run.
- [Configuration](config.md) Configuring a session, and choosing its policies and limits when it opens.
- [The library's own doors](doors.md) What each extension door does, and the result codes it answers.
- [Reference](ref-zext.md) Every declaration of the headers, with its documentation.
:::

## What this manual is

The guide pages describe how a program uses the library. The reference pages are made from the
headers themselves, each declaration with the comment that documents it, so they hold exactly what
the headers of this package declare. The capability table and the revision history are made from
the register of the library's ABI, which numbers every change.

> Note: A door of a capability this build does not have is declared in the headers too, and does
> not link. Which capabilities this build has is stated by `build-statement.json` and
> `RELEASE-NOTES.md`, and a running program asks with `zext_capability_present`.
