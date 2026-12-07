<!--
SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
-->

# pico C ABI library for Windows

This package holds `wz_capi_pico-1.dll`, a library that exports zenoh-pico's C API (`z_*`, `zp_*`)
with a session engine of its own behind it, and extension doors of its own (`zext_*`). A program
written for zenoh-pico compiles against the headers of this package and links this library in
place of zenoh-pico's.

The library is made for one width of Windows, which the package's name (`windows-x64` or
`windows-x86`) and the `target` of its `manifest.json` (`x86_64-pc-windows-msvc` or
`i686-pc-windows-msvc`) both state. A 64-bit program links the x64 package and a 32-bit program
the x86 one; a program cannot load a library of the other width. The packages of one profile are
made from the same commit and carry the same headers.

The library is made in each of zenoh-pico's two threading arms, each in packages of its own whose
name says its profile: `host-peer-ext-admin`, the multi-threaded arm, and
`host-peer-ext-admin-st`, the single-threaded one ("Threads and callbacks"). The two arms give the
types a program allocates other sizes, so a program links the package of the arm whose headers it
compiles against, and the library of one arm in place of the other's is a program reading its own
memory wrongly. Both have one file name; `build-statement.json` says which arm a package is, and
the packaging script's `--verify` holds its `config.h` and its library to that arm.
<!-- arm: multi-threaded -->

This package is the multi-threaded arm (`host-peer-ext-admin`).
<!-- arm: end -->
<!-- arm: single-threaded -->

This package is the single-threaded arm (`host-peer-ext-admin-st`).
<!-- arm: end -->

The `-1` in the DLL's file name is the major version of the library's ABI. A program built
against this package runs with any library of the same major whose revision is the package's or
later; a library of another major has another file name, so the two install side by side and a
program never loads the wrong one. The import library keeps the name without the major
(`wz_capi_pico.lib`) and records the DLL's full name, so a program links it the same whatever the
major. `zext_version_info` tells a running program which library it is on (`zext/version.h`).

## What is in the package

| Path | What it is |
|---|---|
| `release/bin/wz_capi_pico-1.dll` | the optimised library |
| `release/lib/wz_capi_pico.lib` | its import library, which a program links |
| `debug/bin/`, `debug/lib/` | the same two files of the debug build |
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

The debug and release libraries have the same file name, so a program takes one directory pair,
`release\` or `debug\`, for both its link and its run.

## Building a program

From the Visual Studio command prompt of the package's width, in the package directory: "x64 Native
Tools Command Prompt" for the x64 package, "x86 Native Tools Command Prompt" for the x86 one
(`vcvarsall.bat x64` or `vcvarsall.bat x86`):

```
cl /std:c11 /DZENOH_WINDOWS /I include my_program.c release\lib\wz_capi_pico.lib
```

* `ZENOH_WINDOWS` selects zenoh-pico's Windows platform header, as zenoh-pico's own Windows build
  does.
* Compile with MSVC's `cl`. zenoh-pico's Windows header names an inline function `__asm__`, which a
  compiler in GNU mode reads as a keyword. The package's own test compiles every example with `cl`.
* Compile against THIS package's `include\` and no other zenoh-pico installation.
  `include\zenoh-pico\config.h` states the switches this library was built with (its unstable API,
  its threading arm, its planes and sizes), which decide the size of every type a program
  allocates. A program compiled against another `config.h` allocates structs of another size, and
  the library writes past them.
* A program that calls a `zext_*` door includes `zext.h` after `zenoh-pico.h`. A program that
  does not include it is portable to zenoh-pico.

## One library or two

A package is in one of two forms, which its name and the `form` of its `manifest.json` state. Both
are built from the same sources and the same profile, and a program is written the same for both.

* The one library (`form` `single`): `wz_capi_pico-1.dll` holds everything above, zenoh-pico's API,
  the session engine and every `zext_*` door.
* Two libraries (`form` `split`, `-split` in the package's name): `wz_capi_pico.dll` is the core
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
  a core of another major version of the interface, whose `zext_interface_major_<n>` it does not
  find.

A release carries the one library only. The split form is built to compare against, and no release
carries it.

## Without Rust's standard library

The library is built without Rust's standard library, the one way it is built and the library a
release carries: `-nostd` in the package's name and `nostd` in the `stdlib` of its
`manifest.json` say so. It is built over the system's own calls (Winsock, the Win32 locks, threads
and clocks, the system's random number generator), takes its memory from the process heap, and
does not unwind, so a panic inside it ends the process.

## Running a program

Put `wz_capi_pico-1.dll` beside the program's executable or on its `PATH`. The symbols of each
build (`.pdb`) are not in the package: they are kept with the build that made it, and a crash dump
is read against them there. The one library imports the system's own DLLs and the Universal C
runtime's API sets alone, which Windows carries since Windows 10, and no DLL of Visual Studio's
(`vcruntime140.dll`), so it loads without the Visual C++ Redistributable. An x86 package's
library runs in a 32-bit program, which a 64-bit Windows runs.

## Threads and callbacks

The library's engine is the cooperative one: a session moves only when it is stepped, as a
zenoh-pico session does. zenoh-pico has two arms, and so does this library. In the single-threaded
arm the program steps the session itself with `zp_read` and `zp_spin_once`, and every callback
runs inside those calls. In the multi-threaded arm the session is stepped by its read task: a thread
`z_open` starts unless the open's options set `auto_start_read_task` to false, and which
`zp_start_read_task` and `zp_stop_read_task` start and stop. A program written for one arm links a
build of that arm: the two arms differ in the size of types a program allocates.
<!-- arm: multi-threaded -->

This package is the multi-threaded arm (its `config.h` defines `Z_FEATURE_MULTI_THREAD` 1). The
read task reads, keeps the lease and runs every callback;
while it is stopped the session reads nothing and sends no keep-alive, and a put still writes, on
the caller's thread. A callback runs with no lock of the library held, so it may call into the
session; what it shares with the program's own thread the program locks, or it reads samples
through a ring or fifo channel and pulls them with the channel's `try_recv`. The order a program
with its own scheduler calls the
run API in is written in `zext/session.h`, in the section "the periodic run API", and
`examples\periodic.c` runs it. A program that opens its session without the read task steps it
itself, once a cycle or more, with `zext_session_step`, whose bound is how long the step may wait
for input; `examples\periodic_step.c` does, on a time base the program moves (`zext_time_base_*`).
<!-- arm: end -->
<!-- arm: single-threaded -->

This package is the single-threaded arm (its `config.h` defines `Z_FEATURE_MULTI_THREAD` 0). The
library starts no thread: the program's own loop reads what arrived with `zp_read`, keeps the lease
with `zp_send_keep_alive` (and a group's with `zp_send_join`) and runs what is due with
`zp_spin_once`, and every callback runs on the program's thread inside one of those calls. A
session that dials waits in `z_open` for the far end's answer, so a second session of the same
thread can never give it: two sessions that talk to each other are two processes, or two threads
each stepping its own session. zenoh-pico's mutex, condition variable and task doors and the read
and lease task doors are declared in the multi-threaded arm alone, and so are the library's own
doors that step a session in place of the read task (`zext_session_step`, `zext_config_set_drive`),
which this build does not have: here the program steps every session itself.
<!-- arm: end -->

A build on the cooperative engine (`os-host`) hands a put to the session's own subscribers
inside the put, as zenoh-pico does. A subscriber's callback is called with no lock of the library
held, so it may run on two threads at once, and a put made inside a subscriber's callback that
reaches that same subscriber calls the callback again from inside itself, before the put returns,
as zenoh-pico's recursion does. The order of the callbacks is `zext/handles.h`'s section "callbacks".

A liveliness subscriber declared with history is handed the tokens the session already knows
inside the declaration, before its peers are asked for the rest, as zenoh-pico's is: on the
declaring thread, one at a time with no lock of the library held, every one of them whatever their
number, and from inside a callback as well.

## The library's own doors in this build

Every door is declared in `zext.h` with its arguments, its results and its refusals; a door of a
capability this build does not have is declared there too and does not link. The capabilities of
this build are listed in `RELEASE-NOTES.md` and `build-statement.json`. Its extension doors:

| Capability | Doors | What they do |
|---|---|---|
| app-transport | `zext_transport_*`, `zext_config_set_transport` | a network stack the program supplies, in place of the system's sockets |
| config-document | `zext_config_apply_document`, `zext_config_apply_file` | a configuration document handed to a config as text or as a file: the mode, endpoints and scouting, and the profile, policies and limits a session opens under, chosen at run time |
| e2e-sender | `zext_e2e_sender_*` | end-to-end protection of a message: a frame built under a profile, a counter per stream |
| e2e-receiver | `zext_e2e_receiver_*` | the receiving judge of protected frames: a verdict per frame, the payload always handed on |
| e2e-sender-demux | options of `zext_e2e_receiver_new` | the judge kept one per sender, keyed by the frame's sender identity |
| e2e-supervision | `zext_stream_supervisor_*` | a deadline per periodic stream, a loss told once, error counts |
| transfer-sender | `zext_transfer_sender_*` | a message larger than one frame cut into segments, each protected as a frame of its own on one stream of an end-to-end sender, and put on a publisher or handed to the program |
| transfer-receiver | `zext_transfer_receiver_*`, `zext_closure_transfer*` | the frames of such a message judged, its segments joined in storage the program lends, and the program told of each transfer completed or let go |
| instance-key | `zext_instance_keyer_*` | the instance of a message read from fields of its payload, a last value per instance |
| message-catalog | `zext_message_catalog_*` | a deployment's messages declared once as JSON5, and the senders, receivers and supervision rows made from it |
| message-payload | `zext_payload_schema_*`, `zext_message_payload_*` | a catalog message's payload set and read by field path under `.proto` files read at run time, its protobuf bytes encoded and decoded |
| replay-cache | `zext_replay_publisher_*`, `zext_replay_subscriber_*` | what each publisher last sent, replayed to a subscriber that arrives later |
| replay-cache | `zext_declare_declaration_listener`, `zext_declaration_listener_*` | the declarations a session's peers make and retract, told to the program |
| shared-key-ids | `zext_config_set_key_ids`, `zext_config_set_key_wire_form` | key ids every node of a deployment shares, used with no declaration first |
| switch-doors | `zext_link_set_from_slots`; the `links` member of the options of `zext_declare_publisher`, `zext_declare_subscriber`, `zext_declare_queryable`, `zext_liveliness_declare_token`, `zext_liveliness_declare_subscriber`, `zext_declare_querier`, `zext_get` and `zext_put` | an entity, a get or a put limited to a set of the session's links, each the upstream call with its options struct as one more argument, refused with `ZEXT_ERR_POLICY_OFF` until a config states `entity-link-restriction` on (`zext_config_set_policy`) |
| keyexpr-on-links | `zext_declare_keyexpr`, `zext_keyexpr_get_link_set` | a key expression declared to the nodes behind a set of links only, and the set a declared key was told to, read back; with switch-doors |
| matching-links | `zext_publisher_get_matching_links`, `zext_querier_get_matching_links` | where a publisher's or a querier's key is matched and routed, link by link |
| link-set-reads | `zext_publisher_get_link_set`, `zext_subscriber_get_link_set`, `zext_queryable_get_link_set`, `zext_querier_get_link_set`, `zext_liveliness_token_get_link_set` | the set each entity was declared on, read back; with switch-doors |
| entity-link-table | `zext_config_set_entity_links` | a config's table of rows that gives an entity declared with no set the set of the first row whose key includes its key, lent by the program or stated by the config's document (`zext/entity-links`); with switch-doors |
| publish-retry | the `retry` member of the options of `zext_put`, `zext_delete`, `zext_publisher_put` and `zext_publisher_delete` | a put or a delete, on a session or through a declared publisher, with a bounded retry for links that have no room; refused with `ZEXT_ERR_POLICY_OFF` until a config states `publisher-admission-retry` on (`zext_config_set_policy`), and with `ZEXT_ERR_UNSUPPORTED` on a link where the put is a chain of fragments longer than its queue |
| key-set-closed | `zext_config_set_key_set` | the closed key set a program lays out for the sessions a config opens: a session whose `key-set` policy resolves `closed` takes a peer's message, a key a peer declares, a reply and a local declaration only as the set admits them, a declaration outside it refused with `ZEXT_ERR_KEY_OUTSIDE_SET` and one in a role the set does not declare with `ZEXT_ERR_KEY_ROLE_UNDECLARED` |
| token-state | `zext_liveliness_token_get_state` | where a liveliness token stands with the peers of the links it may use: pending, opening, active or closed, and the links that hold it, named by the slots of a `zext_link_set_t` |
| conformance-digest | `zext_conformance_digest` | the digest of this build's configuration, equal to `build-statement.json`'s `digest` |
| capability-query | `zext_capability_present` | whether this build has a capability, asked by its stable id (`ZEXT_CAP_*`, declared in every build) |
| config-policy | `zext_config_set_policy`, `zext_config_set_profile` | one policy, or the profile, of the sessions a config opens, stated from code |
| device-requires | `zext_config_get_device_requires` | what an open of a config would ask of the operating system |
| time-base | `zext_time_base_*`, `zext_config_set_time_base` | a time the program supplies in place of the system's clock, which the timers of a session opened from a config naming it run on, for a session run in a simulation |
| (every build) | `zext_session_redeclare` | declarations re-sent |
| get-to-peer | the `destination` member of `zext_get`'s options | a get addressed to one node |
| (every build) | `zext_version_info` | which library a program runs on: its ABI major and revision, the switches that decide its types' layout, and its engine, to compare with what the program was compiled against (`ZEXT_ABI_MAJOR`, `ZEXT_ABI_REVISION`, `ZEXT_LAYOUT`) |
| (multi-threaded arm) | `zext_session_step` | one step of a session opened without its read task, made on the program's own cycle, and what it left: when the session is next due, the links up, what was not sent |
| (multi-threaded arm) | `zext_config_set_drive` | a session the application drives: no read task, every call into the program's transport on the thread that opened it, an open that waits for nothing |

A door whose options hold members of several capabilities (`zext_put`, `zext_delete`,
`zext_publisher_put`, `zext_publisher_delete`, `zext_declare_publisher`, `zext_get`) is in a build
with any one of them, and answers `ZEXT_ERR_UNSUPPORTED` for a member, set, of one this build
does not have.

Each door returns zenoh-pico's result codes, and the library's own, which lie outside their range
and are each named in `zext/errors.h`: `ZEXT_ERR_POLICY_OFF` (-9), a call the build's policy does
not allow, `ZEXT_ERR_UNSUPPORTED` (-10), a call this engine or build does not do, and
`ZEXT_ERR_NOT_FOUND` (-11), a look-up that found nothing; `zext_session_step`
answers `ZEXT_ERR_READ_TASK_RUNS` (-18) while the session's read task runs, and a session the
application drives answers `ZEXT_ERR_APP_DRIVEN` (-19) to a start of the read task,
`ZEXT_ERR_NOT_DRIVE_THREAD` (-20) to a step or a close off its drive thread and
`ZEXT_ERR_STEP_REENTERED` (-21) to a step from inside a step or a transport call; `z_open` answers
`ZEXT_ERR_NO_OWNED_ADDRESS` (-22) for a zid to derive from the node's own address with none
stated (below); a declaration a closed key set refuses answers `ZEXT_ERR_KEY_OUTSIDE_SET` (-33)
or `ZEXT_ERR_KEY_ROLE_UNDECLARED` (-34). A door that refuses a text
it reads (a profile, a catalog) writes why into the `z_owned_string_t` it is handed, which the
program drops. The message payload's doors answer a refused call with `ZEXT_ERR_PAYLOAD_PATH`
(-41), `_TYPE` (-42), `_RANGE` (-43), `_ABSENT` (-44) or `_WIRE` (-45), and write its sentence
into the `z_owned_string_t *refusal` each takes last (NULL asks for none).

## Configuration

A session is configured as zenoh-pico configures it: `z_config_default`, then `zp_config_insert`
with zenoh-pico's keys (`Z_CONFIG_MODE_KEY`, `Z_CONFIG_CONNECT_KEY`, `Z_CONFIG_LISTEN_KEY`, ...).
The library's own files are in `config\`:

* `message-catalog.sample.json5`: a message catalog of two nodes, a protected and supervised
  periodic message and an event message with a replay depth and a segment profile. Every name and
  value in it is made up. It is the catalog the library's own tests read, and the package's test
  reads it through `zext_message_catalog_new` of the library it ships with. A program passes the
  text of its own catalog to that door.
* `message-catalog.schema.json`: the shape of a catalog, with the words of each refusal.
* `config.schema.json`: the policies and limits a stage after the build may decide, the shape
  of the `zext` member of a configuration document (next section). Their values in this build are
  in `build-statement.json`.

## Choosing policies and limits at run time

One library serves every profile: the policies and limits of a session are chosen when it opens,
by a configuration document handed to its config before `z_open`:

```c
z_owned_session_t session;
z_owned_config_t config;
z_config_default(&config);
zp_config_insert(z_config_loan_mut(&config), Z_CONFIG_CONNECT_KEY, "tcp/192.0.2.1:7447");
z_result_t rc = zext_config_apply_document(z_config_loan_mut(&config),
    "{ zext: { profile: \"standard\", policies: { \"entity-timestamp-opt-in\": \"on\" } } }");
if (rc != Z_OK) { /* refused: the config is as it was */ }
z_open(&session, z_config_move(&config), NULL);
```

The document is the zenoh JSON5 document a zenoh-c program opens with, so one file configures
both. A program hands its text to `zext_config_apply_document`, or the file itself to
`zext_config_apply_file`:

```c
z_config_default(&config);
z_result_t rc = zext_config_apply_file(z_config_loan_mut(&config), "C:\\deploy\\node.json5");
```

The path is UTF-8 (opened through Windows' wide API, so a name outside ASCII opens the file it
names) and a relative one is resolved against the process's current directory, which a program
started by another tool may not share with the file: pass an absolute path. The file's name ends
in `.json5` or `.json`, the names zenoh reads as JSON5 (a YAML file zenoh would read is refused
here), it may start with one byte order mark, and it holds at
most `ZEXT_CONFIG_FILE_MOST_BYTES` (1 MiB). A path that is not UTF-8 or names no such file answers
`Z_EINVAL`, a file that cannot be read `ZEXT_ERR_SYSTEM_GENERIC`, a larger one
`ZEXT_ERR_CONFIG_INVALID_VALUE`; otherwise the file door answers what the text door answers for its
text.

zenoh's members of the document are written to zenoh-pico's keys when the door is called, as
`zp_config_insert` writes them, so a key holds the last value either door wrote: insert after the
document what the program overrides.

| Document member | Key |
|---|---|
| `mode` (`client` or `peer`) | `Z_CONFIG_MODE_KEY` |
| `connect/endpoints`, each locator in place of those the key held, dialled in the order named | `Z_CONFIG_CONNECT_KEY` |
| `listen/endpoints` (at most one) | `Z_CONFIG_LISTEN_KEY` |
| `connect/timeout_ms`, `connect/exit_on_failure` | `Z_CONFIG_CONNECT_TIMEOUT_KEY`, `Z_CONFIG_CONNECT_EXIT_ON_FAILURE_KEY` |
| `listen/timeout_ms`, `listen/exit_on_failure` | `Z_CONFIG_LISTEN_TIMEOUT_KEY`, `Z_CONFIG_LISTEN_EXIT_ON_FAILURE_KEY` |
| `scouting/timeout` | `Z_CONFIG_SCOUTING_TIMEOUT_KEY` |
| `scouting/multicast/enabled`, `scouting/multicast/address` | `Z_CONFIG_MULTICAST_SCOUTING_KEY`, `Z_CONFIG_MULTICAST_LOCATOR_KEY` (`udp/<address>`) |
| `timestamping/enabled` | `Z_CONFIG_ADD_TIMESTAMP_KEY` |

A value zenoh lets differ by mode (`{ router: ..., peer: ..., client: ... }`) is read for the
session's mode: the document's, else the config's, else `client`. A member zenoh has that a
pico session has no counterpart of (`routing`, `transport`, `plugins`, ...) is stepped over.
`examples\config_file.json5` and `examples\config_file_application.json5` (a session over the
program's transport) are two such files.

A second document replaces what the first's `zext` member stated. The members of `zext`, whose
every name and value `config\config.schema.json` lists:

* `profile`: a named set of policy values the session starts from. `standard` states every
  policy at upstream's behaviour, whatever this build's defaults are. `fixed-keys` is
  `standard` but for a deployment whose nodes share one dictionary of key ids and send no
  declarations: keys go by id, a peer that echoes no handshake cookie opens, the zid starts
  with the node's own address, the write filter asks nothing, a query on an id outside the
  dictionary is answered at once and a reconnect replays declarations in turns. A document that
  names it states the key ids and `owned-address` beside it (example below).
* `owned-address`: the node's own IPv4 address, which heads a zid derived from the address
  (`zid-derivation` `address-ports`); a session that only dials, states no zid and no
  `owned-address` under that policy is refused by `z_open` with `ZEXT_ERR_NO_OWNED_ADDRESS`.
* `policies`: a policy's id mapped to one of its values' ids, over the profile.
* `limits`: a session limit's id mapped to a whole number or `"unbounded"`, over the build's.
* `key-ids`: the key ids every node of the deployment shares (the shared-key-ids capability).
* `version`: the version of the document's format, `1`; a document that states another is
  refused.
* `transport`: what the links of the session open on, `"system"` (the system's sockets, as when
  nothing is stated) or `"application"`, the transport the program hands the config
  (`zext_config_set_transport`); `z_open` refuses a config whose document states `"application"` and
  that was handed none, and a library without that door refuses the document.

A dialling node of a fixed-keys deployment, in a library with the shared-key-ids and
config-document capabilities (the address and the keys are made up):

```c
zp_config_insert(z_config_loan_mut(&config), Z_CONFIG_CONNECT_KEY, "tcp/192.0.2.1:7447");
z_result_t rc = zext_config_apply_document(z_config_loan_mut(&config),
    "{ zext: { profile: \"fixed-keys\", \"owned-address\": \"192.0.2.7\","
    "  \"key-ids\": { dictionary: [ { id: 7, key: \"lab/rig/speed\" } ] } } }");
```

A session's policies are composed lowest first: this build's defaults, the profile
(`zext_config_set_profile`'s, else the document's), the document's `policies`, then each
`zext_config_set_policy` statement. A config handed no document opens under this build's defaults.

The door checks the document when it is handed, as the open will compose it, and answers
`ZEXT_ERR_CONFIG_INVALID_VALUE` (-89), leaving the config with what it held before, for: text
that is no JSON5 object; a `zext` member that is not an object, that names a member other than
these four, or that names one twice; a profile, a policy, a value or a limit this build does
not have; a value of a policy that this build's domain leaves out; a policy or a limit only the
build decides; a limit of a runtime rather than of a session; a limit's value that is neither a
whole number nor `"unbounded"`; a refused part of `key-ids`; a name zenoh's configuration does
not have, or a member stated twice; `mode` `router`; more than one locator for the session's
mode; an `id` or a `namespace` other than `null`; a scouting interface other than `auto`. Values
the config's keys have no room for answer `ZEXT_ERR_CONFIG_FAILED_INSERT` (-95), the config again as
it was. A NULL config or text answers `ZEXT_ERR_NULL`. The code is the whole answer: the door names no reason. `examples\profiles.c`
hands it four refused documents and checks that each leaves the config as it was.

## Joining a multicast group

Every member of a multicast group states one batch size in its Join, and zenoh-pico and zenohd
take no member whose Join states another. A session of this library states 2,048 bytes, the
`Z_BATCH_MULTICAST_SIZE` of its `config.h` and zenoh-pico's when built with its CMake defaults,
so it joins a group of such programs as it opens. A zenohd's group states the lesser of its
`transport/link/tx/batch_size` and 8,192, which is 8,192 at its defaults, and a zenoh-pico built
with its `make` states 8,192 too. To join one of those groups, a session states the same before
`z_open`, up to this build's value of `PICO_MULTICAST_BATCH_BYTES` in `build-statement.json`
(8,192):

```c
zp_config_insert(z_config_loan_mut(&config), ZEXT_CONFIG_LIMITS_KEY,
                 "PICO_MULTICAST_BATCH_BYTES=8192");
```

A session that states another batch than the group's members is not heard by them and does not
hear them.

## Examples

<!-- arm: multi-threaded -->
Each example is one C file that exchanges between sessions of one process, over the loopback
or, in `own_transport.c` and `pico_app_transport.c`, over a stack the program implements, and
exits 0 when every check held. An example whose comment states `expect-line:` lines prints each as
a line of its output, and the package's test holds its run to them. Every example but
`pico_app_transport.c` includes
`example_common.h` from the same directory. Build one as above, for instance
`cl /std:c11 /DZENOH_WINDOWS /I include examples\e2e.c release\lib\wz_capi_pico.lib`.

| File | What it shows |
|---|---|
| `config_file.c` | a session configured from one file (`zext_config_apply_file`), whose path is its first argument (`examples\config_file.json5`), a port the program inserts after it, two files refused, and a sample to that session |
| `profiles.c` | publication, subscription and a query under the build's defaults, then under two profiles chosen when the sessions open (`zext_config_apply_document`), and the documents the library refuses |
| `transports.c` | tcp, udp and a multicast group over the system's sockets; the group is joined only when `ZEXT_EXAMPLE_GROUP_IFACE` names an interface in `#iface=` form (on Windows, an adapter's interface GUID) |
| `own_transport.c` | the same three over a network stack of the program's own, registered with `zext_transport_*`: the guide to plugging in a TCP/IP stack that is not the system's, with partial sends, would-blocks, an asynchronous connect and a refused one |
| `pico_app_transport.c` | the same three over a transport the program supplies, with partial sends and would-blocks injected |
| `batching.c` | batching on and off, and a flush |
| `e2e.c` | end-to-end protection across a session: a sender, a receiver and its verdicts |
| `supervision.c` | supervision of a periodic stream that stops |
| `periodic.c` | a program's own periodic task over the run API |
| `periodic_step.c` | a session opened without its read task and stepped by the program each cycle (`zext_session_step`), its timers on a time the program moves one period per cycle (`zext_time_base_*`) |
| `keyed.c` | a keyed topic: two instances of one message on one key expression, told apart by a field of the payload, with the last value of each |
| `history.c` | history for a late subscriber: the last frames a publisher sent, replayed oldest first, then the live ones, each judged by an end-to-end receiver |
| `redial.c` | a client whose link is lost: the node it dialled closes, a new node listens on the same port, and the client dials it by itself, its put and its subscription going on over the new link |
<!-- arm: end -->
<!-- arm: single-threaded -->
The example is one C file of the single-threaded arm, run as two processes on one port, since a
session of one thread that dials waits in `z_open` for an answer only another process can give.
Each process exits 0 when every check of its role held, and the package's test runs the two and
holds both to it. Build it as above, for instance
`cl /std:c11 /DZENOH_WINDOWS /I include examples\pico_coop_single_thread.c release\lib\wz_capi_pico.lib`,
then run `pico_coop_single_thread listen <port>` and, beside it, `pico_coop_single_thread dial <port>`.

| File | What it shows |
|---|---|
| `pico_coop_single_thread.c` | a listening session with a subscriber and a queryable, and a client of it that puts, steps its session in its own loop (`zp_read`, `zp_send_keep_alive`, `zp_spin_once`) and gets until the answer says the put arrived |
<!-- arm: end -->

## Checking the package

`manifest.json` lists every other file with its size and SHA-256. In PowerShell,
`Get-FileHash -Algorithm SHA256 release\bin\wz_capi_pico-1.dll` prints the hash to compare. The
packaging script's `--verify` checks every file of an extracted package at once, and reports a
file that differs, one that is missing and one the manifest does not list.

## Where a release's packages are

A release of the library (a `v<version>` tag) carries four packages, x64 and x86 of each threading
arm (`host-peer-ext-admin` and `host-peer-ext-admin-st` in the name), each the one library without
Rust's standard library (`-nostd` in the name), as assets of its GitHub release, each zip with its
`.zip.sha256`, and one `SHA256SUMS` naming the four. `sha256sum -c SHA256SUMS`
in the download directory (or `Get-FileHash -Algorithm SHA256` of a zip, compared with its line)
checks that a download is the zip

## Licence

<!-- licence: name --> is under `<!-- licence: spdx -->`: <!-- licence: files -->. The packages it
links keep their own licences: `THIRD-PARTY-NOTICES.md`.
