# Checking the library a program runs on

How a program built against one revision of the library tells, at run time, which library it is on.

## The numbers

A program sees two numbers of the library: `ZEXT_ABI_MAJOR`, which names the library's file, and
`ZEXT_ABI_REVISION`, which moves with every addition to the library's own surface and every change
of it. A door, a member or a constant says the revision it arrived in ("since revision N"), so a
program that needs it tests one number at compile time:

```c
#if ZEXT_ABI_REVISION >= 11
/* zext_version_info is declared */
#endif
```

The [revision history](revisions.md) says what each revision added or changed, and the
[capabilities](capabilities.md) page lists every capability by its stable id.

## At run time

`zext_version_info` tells a running program which library it is on: its ABI major and revision,
the switches that decide its types' layout, and its engine, to compare with what the program was
compiled against (`ZEXT_ABI_MAJOR`, `ZEXT_ABI_REVISION`, `ZEXT_LAYOUT`). The comment of
`zext_version_info` in the reference shows the check a program makes before it opens a session.
Whether the library has a capability is asked by its stable id with `zext_capability_present`
(`ZEXT_CAP_*`, declared in every build).
